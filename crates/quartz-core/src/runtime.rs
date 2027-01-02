//! JVM 运行时 pack 管理（M0 启动链路）：下载 / 解包 / 校验 Pojav android-openjdk 产物。
//!
//! 平台硬性约束（为什么这样设计）：
//! 1. Android 10（API 29）起，`targetSdk >= 29` 的应用禁止对应用主目录中的文件
//!    调用 `exec()`（W^X 限制）；同时 `/storage/emulated/0`（FUSE）挂载为 noexec。
//!    因此壳层 APK 固定 `targetSdk 28`（Pojav/Termux 同款方案），且 JVM pack
//!    必须安装在 [`paths::runtime_dir`]（壳层注入的内部私有目录，可 exec）。
//! 2. 游戏文件（.minecraft）仍在公共标准目录（授权后 `/storage/emulated/0/Quartz/files`），
//!    与 JVM pack 分离 —— 数据可浏览/可迁移，运行时可执行。
//! 3. pack 来源：PojavLauncherTeam/android-openjdk-build-multiarch
//!    「JRE17 for Android」（OpenJDK GPL-2 with Classpath Exception），
//!    tarball 顶层无包装目录（`./bin/java` ...），bin/java 为 Android 原生 ELF
//!    （interpreter /system/bin/linker64，API 21+，NDK r21 构建）。
//! 4. 该 2021 构建在 Android 12+（API 31+）上必须配合壳层的 tagged-pointer
//!    兼容层（LD_PRELOAD shim：进程早期 mallopt(M_BIONIC_SET_HEAP_TAGGING_LEVEL,
//!    NONE)，源码 scripts/tagfix/quartz_tagfix.c，编入 apps/shell-tauri
//!    include_bytes）：否则 GC 线程 scudo CHECK -> SIGABRT（退出码 134）。
//!    壳层在 spawn java 时注入，pack 内容无需改动。
//!
//! Java 版本覆盖（与参照实现 Jre 枚举逐位对齐：8/17/21/25）：
//! - Java 25 —— MC 1.20.5+ 新档（1.21.x 实际要求 Java 21，25 为下代预留）
//! - Java 21 —— MC 1.20.5+（1.20.5–1.21.x）
//! - Java 17 —— MC 1.13–1.20.4
//! - Java 8  —— MC <= 1.12（JDK8 老布局：libjvm 在 lib/<arch>/server/）
//!
//! 来源：17 = Pojav 官方 jre17-ec28559；8/21/25 = 参照实现 APK 内置包合并
//! （universal + bin-arm64 → 顶层 bin/java 单包，见 scripts/assets_release.py）。
//!
//! v0.2.59 iOS 内置 JRE 优先：17/21 pack 改为构建期随 ipa/tipa 内置（CI
//! ios.yml 解包到 <bundle>/jres/jre<major>，AltStore/SideStore 导入重签时
//! 连带签名）。为什么必须内置：运行期从 GitHub release 下载解包到 Documents
//! 的 dylib 无人签名 —— 重签通道只覆盖 ipa 内已有 Mach-O，dlopen 时 AMFI
//! 直接拒绝（实机事故：dlopen libjli.dylib code signature invalid）。
//!
//! v0.2.67 iOS「在线下载 JRE」重新开放（用户问：Pojav 系列都支持，为什么
//! 不能在线下载）—— 崩溃根因不是「下载」本身而是「下载的无签名 Mach-O」：
//! CI ios.yml 现把 ldid 伪签后的 jres 原样上传 release（jre<major>-ios-
//! arm64-presigned.tar.xz，每个 Mach-O 已带完整 ad-hoc 签名），设备侧下载
//! 解包后 dlopen 合法（AMFI 验的是「有签名且完整」而非「谁签的」，与随包
//! 伪签同语义）—— 但仅限 TrollStore 渠道（AltStore/SideStore 运行期无重
//! 签，其签名校验还要求团队匹配，ad-hoc 伪签不夠，仍走随包内置）。下载后
//! 逐 Mach-O 校验 LC_CODE_SIGNATURE，缺签即回滚报错，杜绝「装了必崩」。
//! 另加本地导入入口（Pojav 式）：import_local_pack 解包用户自备的
//! tar.xz/zip（同样签名校验），落位 runtime_dir()/jre<major>。

use crate::error::{Error, Result};
use crate::instance::DownloadProgress;
use crate::paths;
use std::path::{Path, PathBuf};

/// pack 下载源：「JRE17 for Android」（tag jre17-ec28559，官方 GitHub Release）。
const RELEASE_BASE: &str =
    "https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/download/runtime-assets";

/// 单个运行时 pack 的下载清单条目（size 为预校验的精确字节数，进度条确定性）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeSpec {
    pub java_major: u32,
    pub arch: &'static str,
    pub file: &'static str,
    pub size: u64,
}

impl RuntimeSpec {
    pub fn url(&self) -> String {
        format!("{RELEASE_BASE}/{}", self.file)
    }
}

/// 按目标 Java 主版本 + 设备架构返回 pack 清单；无收录来源时返回 None。
/// 收录：17 三架构（Pojav 官方）+ 8/21/25 arm64（参照实现 APK 内置合并包，
/// 与本壳层 APK 的 aarch64 单架构一致）。
pub fn spec_for(java_major: u32, arch: &str) -> Option<RuntimeSpec> {
    let (arch, file, size): (&'static str, &'static str, u64) = match (java_major, arch) {
        (17, "arm64") => ("arm64", "jre17-arm64-20210825-release.tar.xz", 38_065_004),
        (17, "arm") => ("arm", "jre17-arm-20210914-release.tar.xz", 37_378_360),
        (17, "x86_64") => ("x86_64", "jre17-x86_64-20210825-release.tar.xz", 39_230_848),
        (21, "arm64") => ("arm64", "jre21-arm64.tar.xz", 25_647_852),
        (25, "arm64") => ("arm64", "jre25-arm64.tar.xz", 38_476_076),
        (8, "arm64") => ("arm64", "jre8-arm64.tar.xz", 13_850_488),
        _ => return None,
    };
    Some(RuntimeSpec {
        java_major,
        arch,
        file,
        size,
    })
}

/// iOS pack（M-i1 可启动）：PojavLauncherTeam/android-openjdk-build-multiarch
/// 同源 iOS aarch64 构建（与 Amethyst/Prisma 的 assets.angelauramc.dev 分发
/// 完全一致，本仓 runtime-assets 收编字节同源副本）。
///
/// 布局与 Android 同约定（tar 顶层 `./` 无包装目录），关键差异：
/// - JVM 装载不 exec bin/java（iOS 沙盒 W^X 禁 exec），走 dlopen
///   lib/libjli.dylib → JLI_Launch（QuartzIosBridge.m），因此校验目标是
///   dylib 而非可执行文件；
/// - JDK9+ 布局 lib/libjli.dylib + lib/server/libjvm.dylib；JDK8 老布局
///   lib/jli/libjli.dylib + lib/server/libjvm.dylib（与 Android JDK8 同理）。
pub fn spec_for_ios(java_major: u32) -> Option<RuntimeSpec> {
    let (file, size): (&'static str, u64) = match java_major {
        8 => ("jre8-ios-arm64-20260712-release.tar.xz", 27_531_764),
        17 => ("jre17-ios-arm64-20260708-release.tar.xz", 21_921_500),
        21 => ("jre21-ios-arm64-20260708-release.tar.xz", 24_063_052),
        25 => ("jre25-ios-arm64-20260710-release.tar.xz", 24_420_952),
        _ => return None,
    };
    Some(RuntimeSpec {
        java_major,
        arch: "ios-aarch64",
        file,
        size,
    })
}

/// iOS 预伪签 pack（v0.2.67 在线下载链的唯一入口）：CI ios.yml 每次构建
/// 把 ldid 伪签后的 jres 原样上传 release —— 下载链与上游原始包（
/// [`spec_for_ios`]，无签名，已封死）同布局，差别只在 Mach-O 已带完整
/// ad-hoc 签名。size 未知（随构建变动）填 0：下载端以 HTTP
/// content-length 为准，空间预留走兜底（见 download_and_install）。
pub fn spec_for_ios_presigned(java_major: u32) -> Option<RuntimeSpec> {
    if !matches!(java_major, 8 | 17 | 21 | 25) {
        return None;
    }
    Some(RuntimeSpec {
        java_major,
        arch: "ios-aarch64",
        file: match java_major {
            8 => "jre8-ios-arm64-presigned.tar.xz",
            17 => "jre17-ios-arm64-presigned.tar.xz",
            21 => "jre21-ios-arm64-presigned.tar.xz",
            _ => "jre25-ios-arm64-presigned.tar.xz",
        },
        size: 0,
    })
}

/// 将 Minecraft 版本清单声明的原始 Java 大版本号映射到本启动器收录的 LTS 运行时：
/// - `<= 8`（如 Java 7/8）→ 8
/// - `9..=17`（如 MC 1.17/1.17.1 声明的 Java 16，或 Java 11/15）→ 17
/// - `18..=21`（如 Java 18/19/20/21）→ 21
/// - `>= 22`（如 Java 22/23/24/25/26+）→ 25
pub fn normalize_java_major(raw: u32) -> u32 {
    match raw {
        0..=8 => 8,
        9..=17 => 17,
        18..=21 => 21,
        _ => 25,
    }
}

/// 按当前平台路由 pack 收录（UI specAvailable / 下载入口统一走这里）。
pub fn spec_available(java_major: u32) -> bool {
    let java_major = normalize_java_major(java_major);
    if crate::platform::host_os() == crate::platform::HostOs::Ios {
        // v0.2.67：iOS 预伪签在线包（TrollStore 渠道）；随包内置仍是首选
        spec_for_ios_presigned(java_major).is_some()
    } else {
        spec_for(java_major, crate::platform::host_arch()).is_some()
    }
}

/// JVM pack 安装目录（v0.2.59 单源化）。
/// - iOS：bundle 内置优先（<bundle>/jres/jre<major>，随包签名 —— 运行期下载
///   的 dylib 无签名 AMFI 必拒，见模块头注释），未命中回退
///   runtime_dir()/jre<major>（运行期下载落点，TrollStore 渠道语义）；
/// - 其他平台：runtime_dir()/jre<major>。
pub fn install_dir(java_major: u32) -> PathBuf {
    let java_major = normalize_java_major(java_major);
    #[cfg(target_os = "ios")]
    if let Some(bundle_root) = bundle_jres_root() {
        if let Some(dir) = bundle_install_dir(Some(&bundle_root), java_major, |p| p.exists()) {
            return dir;
        }
    }
    paths::runtime_dir().join(format!("jre{java_major}"))
}

/// 内置 JRE 装载根（iOS）：应用包 resourcePath/jres（QuartzIosBridge.m 的
/// `quartz_ios_bundle_path_c` 直解 NSBundle.mainBundle.resourcePath）。未内置
/// （旧包 / ObjC 桥缺席）返回 None。
#[cfg(target_os = "ios")]
pub fn bundle_jres_root() -> Option<PathBuf> {
    use std::ffi::{c_char, c_int};
    extern "C" {
        fn quartz_ios_bundle_path_c(out_buf: *mut c_char, out_len: c_int) -> c_int;
    }
    let mut buf = [0u8; 1024];
    let rc =
        unsafe { quartz_ios_bundle_path_c(buf.as_mut_ptr() as *mut c_char, buf.len() as c_int) };
    if rc != 0 {
        return None;
    }
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    let s = std::str::from_utf8(&buf[..end]).ok()?;
    if s.is_empty() {
        None
    } else {
        Some(PathBuf::from(s).join("jres"))
    }
}

/// 内置 pack 安装目录判定（平台无关纯函数，供 install_dir 与单测共用）：
/// bundle 根下 jre<major> 存在且 [`ios_jli_paths`] 任一命中（libjli 单点判定
/// —— 完整性由 CI 打包步骤 `test -f lib/libjli.dylib` + verify_install 兼
/// 口径兜底）。`exists` 注入化使单测无需真机 bundle 即可覆盖命中/未命中。
#[cfg(any(target_os = "ios", test))]
fn bundle_install_dir(
    bundle: Option<&Path>,
    java_major: u32,
    exists: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    let bundle = bundle?;
    let dir = bundle.join(format!("jre{java_major}"));
    if ios_jli_paths(java_major)
        .iter()
        .any(|p| exists(&dir.join(p)))
    {
        Some(dir)
    } else {
        None
    }
}

/// JVM 可执行文件：install_dir()/bin/java。
pub fn java_bin(java_major: u32) -> PathBuf {
    install_dir(java_major).join("bin/java")
}

/// JVM libjvm.so 相对路径：JDK8 老布局为 lib/<arch>/server/（arm64 构建即
/// lib/aarch64/server/），JDK9+ 为 lib/server/。is_installed/verify_install
/// 两个路径都接受（防 8/17 装在同一目录语义混乱）。
fn jvm_lib_paths(java_major: u32) -> [&'static str; 2] {
    if java_major == 8 {
        ["lib/aarch64/server/libjvm.so", "lib/server/libjvm.so"]
    } else {
        ["lib/server/libjvm.so", "lib/aarch64/server/libjvm.so"]
    }
}

/// iOS libjli.dylib 相对路径：JDK9+ 为 lib/，JDK8 老布局为 lib/jli/。
fn ios_jli_paths(java_major: u32) -> [&'static str; 2] {
    if java_major == 8 {
        ["lib/jli/libjli.dylib", "lib/libjli.dylib"]
    } else {
        ["lib/libjli.dylib", "lib/jli/libjli.dylib"]
    }
}

/// iOS libjvm.dylib 相对路径：iOS 构建统一 lib/server/（个别裁剪包平铺
/// lib/ 也接受）。QuartzIosBridge.m 的探测/装载路径与此逐位对齐。
fn ios_jvm_paths() -> [&'static str; 2] {
    ["lib/server/libjvm.dylib", "lib/libjvm.dylib"]
}

/// 是否已安装（平台感知）：
/// - Android/桌面：bin/java + libjvm.so 双重判定，防半截解包；
/// - iOS：libjli.dylib + libjvm.dylib（dlopen 装载目标，与 ObjC 桥同口径）。
pub fn is_installed(java_major: u32) -> bool {
    let java_major = normalize_java_major(java_major);
    if crate::platform::host_os() == crate::platform::HostOs::Ios {
        let dir = install_dir(java_major);
        ios_jli_paths(java_major)
            .iter()
            .any(|p| dir.join(p).exists())
            && ios_jvm_paths().iter().any(|p| dir.join(p).exists())
    } else {
        java_bin(java_major).exists()
            && jvm_lib_paths(java_major)
                .iter()
                .any(|p| install_dir(java_major).join(p).exists())
    }
}

/// 从 release 元文件读 JAVA_VERSION（不 spawn 进程，纯文件读取）。
pub fn installed_version(java_major: u32) -> Option<String> {
    let java_major = normalize_java_major(java_major);
    let text = std::fs::read_to_string(install_dir(java_major).join("release")).ok()?;
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("JAVA_VERSION=\"") {
            return Some(v.trim_end_matches('"').to_string());
        }
    }
    None
}

/// 安装完整性校验（平台感知）：
/// - Android/桌面：bin/java / libjvm.so / release 三要素；
/// - iOS：libjli.dylib / libjvm.dylib / release 三要素（bin/java 不可 exec，
///   不作为校验目标）。
pub fn verify_install(java_major: u32) -> Result<String> {
    let java_major = normalize_java_major(java_major);
    let ios = crate::platform::host_os() == crate::platform::HostOs::Ios;
    let dir = install_dir(java_major);
    if ios {
        let jli_ok = ios_jli_paths(java_major)
            .iter()
            .any(|p| dir.join(p).exists());
        let jvm_ok = ios_jvm_paths().iter().any(|p| dir.join(p).exists());
        if !jli_ok || !jvm_ok {
            return Err(Error::Other(format!(
                "JRE pack 不完整（缺少 {}）",
                if jli_ok {
                    dir.join(ios_jvm_paths()[0]).display().to_string()
                } else {
                    dir.join(ios_jli_paths(java_major)[0]).display().to_string()
                }
            )));
        }
    } else {
        if !java_bin(java_major).exists() {
            return Err(Error::Other(format!(
                "JRE pack 不完整（缺少 {}）",
                dir.join("bin/java").display()
            )));
        }
        if !jvm_lib_paths(java_major)
            .iter()
            .any(|p| dir.join(p).exists())
        {
            return Err(Error::Other(
                "JRE pack 不完整（缺少 lib*/server/libjvm.so）".to_string(),
            ));
        }
    }
    Ok(installed_version(java_major).unwrap_or_else(|| format!("{java_major}")))
}

/// 下载 + 解包 + 权限修正 + 校验，一步到位（幂等：重装会先清空目标目录）。
///
/// 进度经 mpsc 上报（复用 [`DownloadProgress`]）：
/// - stage `runtime-download`：字节级进度（current/total/percent 有效）；
/// - stage `runtime-extract`：条目计数进度（total=0，UI 显示计数不显示百分比）；
/// - stage `done`：完成。
pub async fn download_and_install(
    client: &reqwest::Client,
    java_major: u32,
    arch: &str,
    progress: tokio::sync::mpsc::Sender<DownloadProgress>,
) -> Result<PathBuf> {
    let java_major = normalize_java_major(java_major);
    // v0.2.59 内置 JRE 直通（iOS）：随包内置 pack 已随 ipa/tipa 导入重签
    // （AMFI 拒绝运行期下载的无签名 dylib —— dlopen code signature invalid
    // 实机事故根因，见模块头注释）。内置命中且就位时直接复用，杜绝运行期
    // 下载。
    //
    // v0.2.67 重新开放 iOS 在线下载：不再硬报错，落到下方通用链路改用
    // [`spec_for_ios_presigned`]（CI 预伪签包）+ 解包后逐 Mach-O 签名校验
    //（[`verify_dir_signed`]，缺签即回滚）。AltStore/SideStore 渠道运行期无
    // 重签仍需随包内置 —— 签名校验失败时的报错文案会点明这一点。
    #[cfg(target_os = "ios")]
    if crate::platform::host_os() == crate::platform::HostOs::Ios {
        if let Some(bundle_root) = bundle_jres_root() {
            let bundled = bundle_root.join(format!("jre{java_major}"));
            if is_installed(java_major) && install_dir(java_major) == bundled {
                let _ = progress
                    .send(DownloadProgress {
                        stage: "done".into(),
                        current: 1,
                        total: 1,
                        percent: 100.0,
                        file: "内置 JRE（随包签名）".into(),
                        done: true,
                        error: None,
                    })
                    .await;
                return Ok(bundled);
            }
        }
    }

    // 平台路由：iOS 走 iOS 预伪签 pack（v0.2.67：下载/解包/签名校验与桌面
    // 共链路；arch 参数在 iOS 上无意义 —— pack 收录按 os 细分而非 arch；
    // 桌面/Android 维持原 arm64/arm/x86_64 口径）。
    let ios = crate::platform::host_os() == crate::platform::HostOs::Ios;
    let spec = if ios {
        spec_for_ios_presigned(java_major).ok_or_else(|| {
            Error::Other(format!(
                "暂无 Java {java_major}（iOS）的运行时 pack 下载源（收录：8/17/21/25）"
            ))
        })?
    } else {
        spec_for(java_major, arch).ok_or_else(|| {
            Error::Other(format!(
                "暂无 Java {java_major}（{arch}）的运行时 pack 下载源（收录：8/21/25 arm64、17 三架构）"
            ))
        })?
    };

    let jres = paths::runtime_dir();
    std::fs::create_dir_all(&jres)?;

    // 存储空间前置检查：pack 下载 + 解包副本（xz 展开约 2 倍 + 余量）。
    // 空间不足当场报可行动错误，避免下到一半 ENOSPC（v8 加固）。
    // 预伪签包 size 未知（0）→ 预留 300MB 解包余量兜底。
    let reserve = if spec.size > 0 {
        spec.size * 2
    } else {
        300 * 1024 * 1024
    };
    crate::space::ensure_free(&jres, reserve + 100 * 1024 * 1024, "下载 Java 运行时")
        .map_err(crate::error::Error::Other)?;

    // ---- ① 下载（.qz-part 临时名，完成后改名；镜像回退见 mirror 模块） ----
    let part = jres.join(format!("{}.qz-part", spec.file));
    let resp = crate::mirror::get_stream(client, &spec.url()).await?;
    let total = resp.content_length().unwrap_or(spec.size);
    let mut downloaded: u64 = 0;
    let mut file = std::fs::File::create(&part)
        .map_err(|e| Error::Other(crate::error::io_context(&e, &part)))?;
    let mut last = tokio::time::Instant::now() - tokio::time::Duration::from_secs(1);
    let mut stream = resp;
    while let Some(chunk) = crate::mirror::next_chunk(&mut stream).await? {
        std::io::Write::write_all(&mut file, &chunk)
            .map_err(|e| Error::Other(crate::error::io_context(&e, &part)))?;
        downloaded += chunk.len() as u64;
        let now = tokio::time::Instant::now();
        if now.duration_since(last) >= tokio::time::Duration::from_millis(120) {
            last = now;
            let percent = if total > 0 {
                ((downloaded as f64 / total as f64) * 100.0).clamp(0.0, 100.0)
            } else {
                0.0
            };
            let _ = progress.try_send(DownloadProgress {
                stage: "runtime-download".into(),
                current: downloaded,
                total,
                percent,
                file: spec.file.into(),
                done: false,
                error: None,
            });
        }
    }
    std::io::Write::flush(&mut file)?;
    drop(file);
    if total > 0 && downloaded != total {
        return Err(Error::Other(format!(
            "运行时包下载不完整（{downloaded}/{total} 字节），请重试"
        )));
    }

    // ---- ② 解包（CPU/IO 密集，放阻塞线程池） ----
    let staging = jres.join(format!(".jre{java_major}.staging"));
    let _ = std::fs::remove_dir_all(&staging);
    let progress2 = progress.clone();
    let part2 = part.clone();
    let staging2 = staging.clone();
    tokio::task::spawn_blocking(move || extract_tar_xz(&part2, &staging2, progress2))
        .await
        .map_err(|e| Error::Other(format!("解包线程崩溃：{e}")))??;

    // ---- ②′ 签名校验（iOS，v0.2.67）：预伪签链路的最后一道闸 —— 解包后
    // 逐 Mach-O 验 LC_CODE_SIGNATURE，缺签即回滚报错（防重演 v0.2.59
    // 「装了必崩」事故：宁可当场失败，不产出 dlopen 必挂的运行时）。
    // 非 iOS 平台树里没有 Mach-O，检查空过零成本。
    if ios {
        if let Err(e) = verify_dir_signed(&staging) {
            let _ = std::fs::remove_dir_all(&staging);
            let _ = std::fs::remove_file(&part);
            return Err(Error::Other(format!(
                "{e}\n提示：AltStore/SideStore 渠道请使用随包内置 JRE（导入 ipa/tipa 时已重签）；\
                 TrollStore 渠道请重试下载 —— release 上的预伪签包每个 Mach-O 都应带 ad-hoc 签名。"
            )));
        }
    }

    // ---- ③ 落位（原子改名）+ 清理下载缓存 ----
    let final_dir = install_dir(java_major);
    if final_dir.exists() {
        std::fs::remove_dir_all(&final_dir)?;
    }
    std::fs::rename(&staging, &final_dir)?;
    let _ = std::fs::remove_file(&part);

    // ---- ④ 校验 ----
    let version = verify_install(java_major)?;
    let _ = progress
        .send(DownloadProgress {
            stage: "done".into(),
            current: total,
            total,
            percent: 100.0,
            file: format!("jre{java_major}（{version}）"),
            done: true,
            error: None,
        })
        .await;
    Ok(final_dir)
}

/// 解包 tar.xz 到目标目录（unpack_in 阻断路径穿越；解包后修正 bin/* 执行位）。
/// v0.2.66：pub —— 壳层「一键获取 CI 修补产物」复用同一解包器。
pub fn extract_tar_xz(
    archive: &Path,
    dest: &Path,
    progress: tokio::sync::mpsc::Sender<DownloadProgress>,
) -> Result<()> {
    let file = std::fs::File::open(archive)?;
    let xz = liblzma::read::XzDecoder::new(std::io::BufReader::new(file));
    let mut tar = tar::Archive::new(xz);
    tar.set_preserve_permissions(true);
    std::fs::create_dir_all(dest)?;
    let mut entries: u64 = 0;
    let mut last = std::time::Instant::now() - std::time::Duration::from_secs(1);
    for entry in tar.entries()? {
        let mut entry = entry?;
        // unpack_in 拒绝绝对路径与 .. 穿越；非法条目直接跳过
        if entry.unpack_in(dest).is_err() {
            continue;
        }
        entries += 1;
        let now = std::time::Instant::now();
        if now.duration_since(last) >= std::time::Duration::from_millis(150) {
            last = now;
            let _ = progress.try_send(DownloadProgress {
                stage: "runtime-extract".into(),
                current: entries,
                total: 0,
                percent: 0.0,
                file: format!("已解包 {entries} 个文件"),
                done: false,
                error: None,
            });
        }
    }
    // 双保险：bin/ 下全部可执行（NDK 构建产物本身带执行位，个别 ROM 解包后丢失）
    ensure_exec_dir(&dest.join("bin"));
    Ok(())
}

/// 递归把目录下普通文件权限设为 rwxr-xr-x（仅 bin/ 一层）。
fn ensure_exec_dir(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if let Ok(_meta) = entry.metadata() {
                    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Mach-O 签名校验 + 本地导入（v0.2.67：iOS 在线下载重新开放 + Pojav 式导入）
// ---------------------------------------------------------------------------

/// Mach-O magic（thin 32/64 与 FAT 两种封装）。
const MH_MAGIC_64: u32 = 0xfeedfacf;
const MH_MAGIC_32: u32 = 0xfeedface;
const FAT_MAGIC: u32 = 0xcafebabe;
const FAT_MAGIC_64: u32 = 0xcafebabf;
/// LC_CODE_SIGNATURE：AMFI 对 dlopen/mmap 的 Mach-O 强制验签的目标。
const LC_CODE_SIGNATURE: u32 = 0x1b;

fn read_u32_le(file: &mut std::fs::File, off: u64) -> std::io::Result<u32> {
    use std::io::{Read, Seek};
    file.seek(std::io::SeekFrom::Start(off))?;
    let mut b = [0u8; 4];
    file.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}

fn read_u32_be(file: &mut std::fs::File, off: u64) -> std::io::Result<u32> {
    use std::io::{Read, Seek};
    file.seek(std::io::SeekFrom::Start(off))?;
    let mut b = [0u8; 4];
    file.read_exact(&mut b)?;
    Ok(u32::from_be_bytes(b))
}

fn read_u64_be(file: &mut std::fs::File, off: u64) -> std::io::Result<u64> {
    use std::io::{Read, Seek};
    file.seek(std::io::SeekFrom::Start(off))?;
    let mut b = [0u8; 8];
    file.read_exact(&mut b)?;
    Ok(u64::from_be_bytes(b))
}

/// thin Mach-O 是否带 LC_CODE_SIGNATURE：64 位头 32 字节（ncmds@16）、32 位头
/// 28 字节（ncmds@16），load command 前两项 cmd/cmdsize 各 4 字节。base 为
/// 该头在文件内的基址（thin 主头 0；FAT slice 为其 entry.offset）。
fn thin_macho_has_signature(
    file: &mut std::fs::File,
    base: u64,
    magic: u32,
) -> std::io::Result<bool> {
    let (header_len, ncmds) = if magic == MH_MAGIC_64 {
        (32u64, read_u32_le(file, base + 16)?)
    } else if magic == MH_MAGIC_32 {
        (28u64, read_u32_le(file, base + 16)?)
    } else {
        return Ok(false);
    };
    // ncmds 上限护栏（防损坏头上的荒谬循环）
    if ncmds > 8192 {
        return Ok(false);
    }
    let mut off = base + header_len;
    for _ in 0..ncmds {
        let cmd = read_u32_le(file, off)?;
        let cmdsize = read_u32_le(file, off + 4)?;
        if cmdsize == 0 {
            return Ok(false); // 损坏 load command
        }
        if cmd == LC_CODE_SIGNATURE {
            return Ok(true);
        }
        off += cmdsize as u64;
    }
    Ok(false)
}

/// 单个文件是否为带签名的 Mach-O：thin（32/64）直接验；FAT（多架构）所有
/// slice 都必须带签名（ldid 伪签覆盖全部 slice，缺一个即可能被 AMFI 命中）。
/// 非 Mach-O（ELF/资源/文本）返回 None（调用方跳过）。
pub fn macho_has_code_signature(path: &Path) -> Option<bool> {
    use std::io::{Read, Seek};
    let mut file = std::fs::File::open(path).ok()?;
    let mut magic_b = [0u8; 4];
    file.read_exact(&mut magic_b).ok()?;
    // thin 头在磁盘上是小端；FAT 头（cafe babe）是大端 —— 双向都试，
    // 否则真机 FAT 包永远落到 None（单测实锤过此坑）
    let magic_le = u32::from_le_bytes(magic_b);
    let magic_be = u32::from_be_bytes(magic_b);
    match magic_le {
        MH_MAGIC_64 | MH_MAGIC_32 => {
            Some(thin_macho_has_signature(&mut file, 0, magic_le).unwrap_or(false))
        }
        _ => {
            if magic_be != FAT_MAGIC && magic_be != FAT_MAGIC_64 {
                return None;
            }
            // FAT 头大端：nfat_arch@4；fat_arch 条目 20 字节（64 位版 32 字节）
            // cputype/cpusubtype 各 4 + offset/size BE + align。
            let magic = magic_be;
            let n = read_u32_be(&mut file, 4).ok()?;
            if n > 64 {
                return Some(false);
            }
            let entry_size: u64 = if magic == FAT_MAGIC_64 { 32 } else { 20 };
            let mut all_signed = true;
            for i in 0..n as u64 {
                let entry = 8 + i * entry_size;
                let slice_off = if magic == FAT_MAGIC_64 {
                    read_u64_be(&mut file, entry + 8).ok()? as u64
                } else {
                    read_u32_be(&mut file, entry + 8).ok()? as u64
                };
                file.seek(std::io::SeekFrom::Start(slice_off)).ok()?;
                let mut sm = [0u8; 4];
                file.read_exact(&mut sm).ok()?;
                let smagic = u32::from_le_bytes(sm);
                match smagic {
                    MH_MAGIC_64 | MH_MAGIC_32 => {
                        if !thin_macho_has_signature(&mut file, slice_off, smagic).unwrap_or(false)
                        {
                            all_signed = false;
                        }
                    }
                    _ => all_signed = false,
                }
            }
            Some(all_signed)
        }
    }
}

/// 递归收集目录下全部普通文件（std 实现，无 walkdir 依赖）。
fn walk_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk_files(&path, out);
        } else if path.is_file() {
            out.push(path);
        }
    }
}

/// 校验目录内每个 Mach-O 都带代码签名（v0.2.67 iOS 预伪签下载链 / 本地导入
/// 的最后一道闸）：返回 Ok(验过的 Mach-O 数)；有缺签 Mach-O 即 Err（点名前
/// 8 个），调用方回滚，杜绝「装了必崩」（AMFI 对无签名 Mach-O 的 dlopen/
/// mmap 必拒 —— v0.2.59 实机事故根因）。非 Mach-O 文件跳过。
pub fn verify_dir_signed(dir: &Path) -> std::result::Result<usize, String> {
    let mut files = Vec::new();
    walk_files(dir, &mut files);
    let mut macho = 0usize;
    let mut unsigned: Vec<String> = Vec::new();
    for f in &files {
        match macho_has_code_signature(f) {
            Some(true) => macho += 1,
            Some(false) => unsigned.push(f.strip_prefix(dir).unwrap_or(f).display().to_string()),
            None => {}
        }
    }
    if unsigned.is_empty() {
        Ok(macho)
    } else {
        unsigned.sort();
        let list = unsigned
            .iter()
            .take(8)
            .cloned()
            .collect::<Vec<_>>()
            .join("、");
        Err(format!(
            "JRE 包含 {} 个无签名 Mach-O（AMFI dlopen 必拒）：{}{}",
            unsigned.len(),
            list,
            if unsigned.len() > 8 { " …" } else { "" }
        ))
    }
}

/// 从 JRE 解包树的 release 元文件探测 Java 主版本（JAVA_VERSION="25.0.1" →
/// 25；"1.8.0_412" → 8）。release 缺失返回 None（调用方回退文件名探测）。
pub fn detect_java_major(dir: &Path) -> Option<u32> {
    let text = std::fs::read_to_string(dir.join("release")).ok()?;
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("JAVA_VERSION=") {
            let v = v.trim().trim_matches('"');
            let mut it = v.split('.');
            let first = it.next()?;
            if first == "1" {
                // 1.8.0_x → 8
                return it.next()?.parse().ok();
            }
            return first.parse().ok();
        }
    }
    None
}

/// 从源文件名探测 Java 主版本（jre25-xxx → 25；无匹配返回 None）。
fn detect_java_major_from_name(name: &str) -> Option<u32> {
    let lower = name.to_lowercase();
    let idx = lower.find("jre")?;
    let digits: String = lower[idx + 3..]
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    if digits.is_empty() || digits.len() > 2 {
        return None;
    }
    digits.parse().ok()
}

/// 解包 zip 到目标目录（unpack 语义对齐 extract_tar_xz：路径穿越条目跳过、
/// bin/ 执行位双保险、条目计数进度）。Pojav 系列的 JRE 分发多用 zip，本地
/// 导入两种格式通吃。
fn extract_zip(
    archive: &Path,
    dest: &Path,
    progress: &tokio::sync::mpsc::Sender<DownloadProgress>,
) -> Result<()> {
    let file = std::fs::File::open(archive)?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file))
        .map_err(|e| Error::Other(format!("zip 打开失败：{e}")))?;
    std::fs::create_dir_all(dest)?;
    let mut entries: u64 = 0;
    let mut last = std::time::Instant::now() - std::time::Duration::from_secs(1);
    for i in 0..zip.len() {
        let mut entry = zip
            .by_index(i)
            .map_err(|e| Error::Other(format!("zip 条目读取失败：{e}")))?;
        let name = entry.name().to_string();
        if name.starts_with('/') || name.split('/').any(|seg| seg == "..") {
            continue; // 与 tar.unpack_in 同语义：非法条目直接跳过
        }
        let out = dest.join(&name);
        if entry.is_dir() {
            std::fs::create_dir_all(&out)?;
            continue;
        }
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut out_file = std::fs::File::create(&out)?;
        std::io::copy(&mut entry, &mut out_file)?;
        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            if mode & 0o111 != 0 {
                let _ = std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o755));
            }
        }
        entries += 1;
        let now = std::time::Instant::now();
        if now.duration_since(last) >= std::time::Duration::from_millis(150) {
            last = now;
            let _ = progress.try_send(DownloadProgress {
                stage: "runtime-extract".into(),
                current: entries,
                total: 0,
                percent: 0.0,
                file: format!("已解包 {entries} 个文件"),
                done: false,
                error: None,
            });
        }
    }
    ensure_exec_dir(&dest.join("bin"));
    Ok(())
}

/// 本地导入 JRE pack（Pojav 式，v0.2.67）：用户自备的 tar.xz / zip（经文件
/// App 放进 `<game_root>/jre-import/`，或传入任意路径），解包 → 探测 Java
/// 主版本（release 元文件优先，文件名 jre<major> 兜底）→ 逐 Mach-O 签名校
/// 验（iOS 必需；缺签报错并清理，杜绝「装了必崩」）→ 落位
/// `runtime_dir()/jre<major>` → verify_install。返回最终安装目录。
/// 签名渠道语义见模块头注释：TrollStore 渠道 ad-hoc 伪签即可 dlopen；
/// AltStore/SideStore 渠道请使用随包内置 JRE。
pub fn import_local_pack(
    source: &Path,
    progress: tokio::sync::mpsc::Sender<DownloadProgress>,
) -> Result<PathBuf> {
    if !source.is_file() {
        return Err(Error::Other(format!(
            "导入文件不存在：{}",
            source.display()
        )));
    }
    let name = source
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let lower = name.to_lowercase();
    if !lower.ends_with(".tar.xz") && !lower.ends_with(".txz") && !lower.ends_with(".zip") {
        return Err(Error::Other(format!(
            "不支持的 JRE 包格式：{name}（支持 .tar.xz / .zip —— Pojav 系列的 zis/jre 包或本仓 release 的预伪签 tar.xz）"
        )));
    }
    let jres = paths::runtime_dir();
    std::fs::create_dir_all(&jres)?;

    // 空间预留：解包副本 + 余量（包内为压缩体，按 300MB 树 + 100MB 余量兜底）
    crate::space::ensure_free(&jres, 400 * 1024 * 1024, "导入 Java 运行时")
        .map_err(crate::error::Error::Other)?;

    // ---- ① 解包到 staging ----
    let staging = jres.join(".jre-import.staging");
    let _ = std::fs::remove_dir_all(&staging);
    let src = source.to_path_buf();
    let p2 = progress.clone();
    let s2 = staging.clone();
    let lower2 = lower.clone();
    std::thread::spawn(move || {
        if lower2.ends_with(".zip") {
            extract_zip(&src, &s2, &p2)
        } else {
            extract_tar_xz(&src, &s2, p2)
        }
    })
    .join()
    // JoinError 是 Box<dyn Any + Send>（panic payload），无 Display —— 只区分成败
    .map_err(|_| Error::Other("解包线程崩溃（panic）".into()))??;

    // ---- ② 探测 Java 主版本 ----
    let java_major = detect_java_major(&staging)
        .or_else(|| detect_java_major_from_name(&name))
        .ok_or_else(|| {
            let _ = std::fs::remove_dir_all(&staging);
            Error::Other(
                "无法识别 JRE 包的 Java 大版本（解包树无 release 元文件，文件名也无 jre<major> 前缀）"
                    .into(),
            )
        })?;

    // ---- ③ 签名校验（iOS 必需；缺签即回滚） ----
    if crate::platform::host_os() == crate::platform::HostOs::Ios {
        if let Err(e) = verify_dir_signed(&staging) {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(Error::Other(format!(
                "{e}\n提示：AltStore/SideStore 渠道请使用随包内置 JRE（导入 ipa/tipa 时已重签）；\
                 TrollStore 渠道导入前请先在桌面用 ldid -S 伪签包内全部 Mach-O。"
            )));
        }
    }

    // ---- ④ 落位 + 校验 ----
    let final_dir = install_dir(java_major);
    if final_dir.exists() {
        std::fs::remove_dir_all(&final_dir)?;
    }
    std::fs::rename(&staging, &final_dir)?;
    let version = verify_install(java_major)?;
    // 同步上下文：mpsc 完成事件走 blocking_send（download_and_install 的
    // async 版用 .send().await，语义一致）
    let _ = progress.blocking_send(DownloadProgress {
        stage: "done".into(),
        current: 1,
        total: 1,
        percent: 100.0,
        file: format!("jre{java_major}（{version}，本地导入）"),
        done: true,
        error: None,
    });
    Ok(final_dir)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Mutex;

    /// 跨模块测试共享的全局路径状态锁（paths/lwjgl/renderers 同用）。
    pub(crate) static TEST_STATE_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn normalize_java_major_maps_intermediate_versions_to_lts() {
        assert_eq!(normalize_java_major(7), 8);
        assert_eq!(normalize_java_major(8), 8);
        assert_eq!(normalize_java_major(11), 17);
        assert_eq!(normalize_java_major(16), 17);
        assert_eq!(normalize_java_major(17), 17);
        assert_eq!(normalize_java_major(18), 21);
        assert_eq!(normalize_java_major(20), 21);
        assert_eq!(normalize_java_major(21), 21);
        assert_eq!(normalize_java_major(22), 25);
        assert_eq!(normalize_java_major(24), 25);
        assert_eq!(normalize_java_major(25), 25);
        assert_eq!(normalize_java_major(26), 25);
        assert_eq!(install_dir(16), install_dir(17));
    }

    #[test]
    fn spec_coverage_and_urls() {
        let arm64 = spec_for(17, "arm64").expect("arm64 JRE17 必须有源");
        assert_eq!(arm64.file, "jre17-arm64-20210825-release.tar.xz");
        assert_eq!(
            arm64.url(),
            "https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/download/runtime-assets/jre17-arm64-20210825-release.tar.xz"
        );
        assert!(arm64.size > 30_000_000);

        // arm32 / x86_64 也有源（17）
        assert!(spec_for(17, "arm").is_some());
        assert!(spec_for(17, "x86_64").is_some());
        // v0.2.37 补齐：Java 8/21/25 arm64（参照实现 APK 内置合并包）
        let j21 = spec_for(21, "arm64").expect("arm64 JRE21 必须有源");
        assert_eq!(j21.file, "jre21-arm64.tar.xz");
        assert!(j21.size > 20_000_000 && j21.size < 30_000_000);
        let j25 = spec_for(25, "arm64").expect("arm64 JRE25 必须有源");
        assert_eq!(j25.file, "jre25-arm64.tar.xz");
        let j8 = spec_for(8, "arm64").expect("arm64 JRE8 必须有源");
        assert_eq!(j8.file, "jre8-arm64.tar.xz");
        assert!(j8.size > 10_000_000 && j8.size < 16_000_000);
        // 未收录：8/21/25 的非 arm64 架构、未知架构
        assert!(spec_for(21, "arm").is_none());
        assert!(spec_for(8, "x86_64").is_none());
        assert!(spec_for(17, "riscv").is_none());

        // M-i1：iOS pack 四版本收录（与 runtime-assets 上传件字节级对齐）
        for (major, file, min, max) in [
            (
                8u32,
                "jre8-ios-arm64-20260712-release.tar.xz",
                20_000_000u64,
                30_000_000u64,
            ),
            (
                17,
                "jre17-ios-arm64-20260708-release.tar.xz",
                20_000_000,
                26_000_000,
            ),
            (
                21,
                "jre21-ios-arm64-20260708-release.tar.xz",
                22_000_000,
                28_000_000,
            ),
            (
                25,
                "jre25-ios-arm64-20260710-release.tar.xz",
                22_000_000,
                28_000_000,
            ),
        ] {
            let s = spec_for_ios(major).expect("iOS JRE 必须有源");
            assert_eq!(s.file, file);
            assert_eq!(s.arch, "ios-aarch64");
            assert!(s.size > min && s.size < max, "jre{major} size {}", s.size);
            assert_eq!(
                s.url(),
                format!(
                    "https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/download/runtime-assets/{file}"
                )
            );
        }
        assert!(spec_for_ios(11).is_none());
    }

    #[test]
    fn ios_dylib_layout_candidates() {
        // iOS 校验路径候选：JDK9+ lib/libjli.dylib，JDK8 老布局 lib/jli/
        assert_eq!(ios_jli_paths(17)[0], "lib/libjli.dylib");
        assert_eq!(ios_jli_paths(21)[0], "lib/libjli.dylib");
        assert_eq!(ios_jli_paths(8)[0], "lib/jli/libjli.dylib");
        // libjvm 统一 lib/server/（平铺 lib/ 兜底接受）
        assert_eq!(ios_jvm_paths()[0], "lib/server/libjvm.dylib");
        assert_eq!(ios_jvm_paths()[1], "lib/libjvm.dylib");
    }

    #[test]
    fn jre8_layout_compat() {
        // JDK8 老布局：libjvm 在 lib/aarch64/server/ —— 两个判定路径都能命中
        assert_eq!(jvm_lib_paths(8)[0], "lib/aarch64/server/libjvm.so");
        assert_eq!(jvm_lib_paths(21)[0], "lib/server/libjvm.so");
        let _guard = TEST_STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let root = std::env::temp_dir().join(format!("qz-rt8-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        paths::set_runtime_jres_root(root.clone());
        std::fs::create_dir_all(java_bin(8).parent().unwrap()).unwrap();
        std::fs::write(java_bin(8), b"fake").unwrap();
        std::fs::create_dir_all(install_dir(8).join("lib/aarch64/server")).unwrap();
        std::fs::write(install_dir(8).join("lib/aarch64/server/libjvm.so"), b"fake").unwrap();
        assert!(is_installed(8));
        assert_eq!(verify_install(8).unwrap(), "8");
        std::fs::remove_dir_all(&root).ok();
        paths::set_runtime_jres_root(std::env::temp_dir().join("quartz-test-jres"));
    }

    #[test]
    fn install_dir_follows_runtime_override() {
        let _guard = TEST_STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let root = std::env::temp_dir().join(format!("qz-rt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        paths::set_runtime_jres_root(root.clone());
        assert_eq!(install_dir(17), root.join("jre17"));
        assert_eq!(java_bin(17), root.join("jre17/bin/java"));
        assert!(!is_installed(17));

        // 伪造半截 pack：只有 bin/java，没有 libjvm -> 未安装
        std::fs::create_dir_all(java_bin(17).parent().unwrap()).unwrap();
        std::fs::write(java_bin(17), b"fake").unwrap();
        assert!(!is_installed(17));
        // 补齐 libjvm -> 已安装，release 文件可读版本
        std::fs::create_dir_all(install_dir(17).join("lib/server")).unwrap();
        std::fs::write(install_dir(17).join("lib/server/libjvm.so"), b"fake").unwrap();
        std::fs::write(install_dir(17).join("release"), "JAVA_VERSION=\"17.0.5\"\n").unwrap();
        assert!(is_installed(17));
        assert_eq!(installed_version(17).as_deref(), Some("17.0.5"));
        assert_eq!(verify_install(17).unwrap(), "17.0.5");

        // 缺 release -> 校验兜底返回主版本
        std::fs::remove_file(install_dir(17).join("release")).unwrap();
        assert_eq!(verify_install(17).unwrap(), "17");

        std::fs::remove_dir_all(&root).ok();
        paths::set_runtime_jres_root(std::env::temp_dir().join("quartz-test-jres"));
    }

    #[test]
    fn bundle_install_dir_hit_and_miss() {
        // 平台无关纯函数（exists 注入），不触碰 RUNTIME_* 全局态 —— 无需
        // TEST_STATE_LOCK。
        let bundle_root = Path::new("/bundle/jres");
        // 未命中 ①：bundle 缺席（旧包 / ObjC 桥缺席）
        assert_eq!(bundle_install_dir(None, 17, |_| true), None);
        // 未命中 ②：jre<major> 目录不存在
        assert_eq!(bundle_install_dir(Some(bundle_root), 17, |_| false), None);
        // 未命中 ③：目录在但 libjli 缺失（半截内置包）
        assert_eq!(
            bundle_install_dir(Some(bundle_root), 17, |p| p.ends_with("bin/java")),
            None
        );
        // 命中：JDK9+ 布局 lib/libjli.dylib
        assert_eq!(
            bundle_install_dir(Some(bundle_root), 17, |p| p.ends_with("lib/libjli.dylib")),
            Some(bundle_root.join("jre17"))
        );
        // 命中：JDK8 老布局 lib/jli/libjli.dylib（ios_jli_paths 第二候选）
        assert_eq!(
            bundle_install_dir(Some(bundle_root), 8, |p| p
                .ends_with("lib/jli/libjli.dylib")),
            Some(bundle_root.join("jre8"))
        );
    }

    #[test]
    fn suspicious_root_detection() {
        // paths::is_suspicious_root（纯函数）的代表性路径表：实机事故形态 /
        // 合法沙盒形态 / Windows 桌面形态。
        // ① 实机嵌套污染：Documents 前缀剥除后再 join —— Documents 段两次 +
        //    (Documents, Data) 相邻段，双条件同时命中。
        assert!(paths::is_suspicious_root(Path::new(
            "/var/mobile/Containers/Data/Application/U/Documents/Data/Application/V/Documents/quartz-game"
        )));
        // ② 合法 iOS 沙盒根：Documents 仅一次，后随 quartz-game。
        assert!(!paths::is_suspicious_root(Path::new(
            "/var/mobile/Containers/Data/Application/U/Documents/quartz-game"
        )));
        // ③ Windows 桌面形态：Documents 仅一次、无污染相邻段（开头的
        //    Containers/Data/Application 与 iOS 容器路径同形，但缺 Documents
        //    相邻关系 —— 不得误伤）。
        assert!(!paths::is_suspicious_root(Path::new(
            "C:/Users/a/Documents/quartz-game"
        )));
    }

    // ---- v0.2.67：Mach-O 签名校验 / 预伪签 spec / 本地导入 ----

    /// 合成 thin Mach-O 64 字节流（带/不带 LC_CODE_SIGNATURE）。
    fn thin_macho_bytes(with_sig: bool) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(&MH_MAGIC_64.to_le_bytes());
        b.extend_from_slice(&0x0100_000cu32.to_le_bytes()); // cputype ARM64
        b.extend_from_slice(&0u32.to_le_bytes()); // cpusubtype
        b.extend_from_slice(&2u32.to_le_bytes()); // filetype（值不影响解析）
        b.extend_from_slice(&(if with_sig { 1u32 } else { 0 }).to_le_bytes()); // ncmds
        b.extend_from_slice(&(if with_sig { 16u32 } else { 0 }).to_le_bytes()); // sizeofcmds
        b.extend_from_slice(&0u32.to_le_bytes()); // flags
        b.extend_from_slice(&0u32.to_le_bytes()); // reserved
        if with_sig {
            b.extend_from_slice(&LC_CODE_SIGNATURE.to_le_bytes());
            b.extend_from_slice(&16u32.to_le_bytes()); // cmdsize
            b.extend_from_slice(&0u32.to_le_bytes()); // dataoff
            b.extend_from_slice(&8u32.to_le_bytes()); // datasize
        }
        b
    }

    /// 合成 FAT Mach-O（每个 slice 的签名状态由 slices 给出）。
    fn fat_bytes(slices: &[bool]) -> Vec<u8> {
        let mut body = Vec::new();
        let mut offsets = Vec::new();
        for with in slices {
            offsets.push(8 + 20 * slices.len() + body.len());
            body.extend(thin_macho_bytes(*with));
        }
        let mut b = Vec::new();
        b.extend_from_slice(&FAT_MAGIC.to_be_bytes());
        b.extend_from_slice(&(slices.len() as u32).to_be_bytes());
        for (i, _) in slices.iter().enumerate() {
            b.extend_from_slice(&0x0100_000cu32.to_le_bytes()); // cputype（LE）
            b.extend_from_slice(&0u32.to_le_bytes()); // cpusubtype
            b.extend_from_slice(&(offsets[i] as u32).to_be_bytes()); // offset（BE）
            b.extend_from_slice(&0u32.to_be_bytes()); // size
            b.extend_from_slice(&0u32.to_be_bytes()); // align
        }
        b.extend(body);
        b
    }

    fn write_tmp(name: &str, bytes: &[u8]) -> PathBuf {
        let p = std::env::temp_dir().join(format!("qz-macho-{}-{name}", std::process::id()));
        std::fs::write(&p, bytes).unwrap();
        p
    }

    #[test]
    fn macho_signature_thin() {
        let signed = write_tmp("signed.bin", &thin_macho_bytes(true));
        let unsigned = write_tmp("unsigned.bin", &thin_macho_bytes(false));
        let not_macho = write_tmp("text.bin", b"plain text file");
        assert_eq!(macho_has_code_signature(&signed), Some(true));
        assert_eq!(macho_has_code_signature(&unsigned), Some(false));
        assert_eq!(macho_has_code_signature(&not_macho), None);
        for p in [&signed, &unsigned, &not_macho] {
            std::fs::remove_file(p).ok();
        }
    }

    #[test]
    fn macho_signature_fat_all_slices_required() {
        let ok = write_tmp("fat-ok.bin", &fat_bytes(&[true, true]));
        let bad = write_tmp("fat-bad.bin", &fat_bytes(&[true, false]));
        assert_eq!(macho_has_code_signature(&ok), Some(true));
        assert_eq!(macho_has_code_signature(&bad), Some(false));
        std::fs::remove_file(ok).ok();
        std::fs::remove_file(bad).ok();
    }

    #[test]
    fn verify_dir_signed_counts_and_names() {
        let dir = std::env::temp_dir().join(format!("qz-vdir-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("lib/server")).unwrap();
        std::fs::write(dir.join("lib/server/libjvm.dylib"), thin_macho_bytes(true)).unwrap();
        std::fs::write(dir.join("release"), "JAVA_VERSION=\"21.0.3\"\n").unwrap();
        assert_eq!(verify_dir_signed(&dir).unwrap(), 1);

        std::fs::write(dir.join("lib/libjli.dylib"), thin_macho_bytes(false)).unwrap();
        let err = verify_dir_signed(&dir).unwrap_err();
        assert!(err.contains("1 个无签名"), "{err}");
        assert!(err.contains("lib/libjli.dylib"), "{err}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn presigned_spec_naming_and_coverage() {
        for (major, file) in [
            (8u32, "jre8-ios-arm64-presigned.tar.xz"),
            (17, "jre17-ios-arm64-presigned.tar.xz"),
            (21, "jre21-ios-arm64-presigned.tar.xz"),
            (25, "jre25-ios-arm64-presigned.tar.xz"),
        ] {
            let s = spec_for_ios_presigned(major).expect("预伪签包必须收录 8/17/21/25");
            assert_eq!(s.file, file);
            assert_eq!(s.arch, "ios-aarch64");
            assert_eq!(s.size, 0, "预伪签包 size 走 content-length 兜底");
            assert_eq!(
                s.url(),
                format!(
                    "https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/download/runtime-assets/{file}"
                )
            );
        }
        assert!(spec_for_ios_presigned(11).is_none());
        assert!(spec_for_ios_presigned(26).is_none());
    }

    #[test]
    fn detect_java_major_release_and_name() {
        let dir = std::env::temp_dir().join(format!("qz-detect-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // release 元文件优先：JDK9+ 单段 + JDK8 老式 1.x
        std::fs::write(dir.join("release"), "JAVA_VERSION=\"25.0.1\"\n").unwrap();
        assert_eq!(detect_java_major(&dir), Some(25));
        std::fs::write(dir.join("release"), "JAVA_VERSION=\"1.8.0_412\"\n").unwrap();
        assert_eq!(detect_java_major(&dir), Some(8));
        std::fs::remove_file(dir.join("release")).unwrap();
        assert_eq!(detect_java_major(&dir), None);
        std::fs::remove_dir_all(&dir).ok();

        // 文件名兜底（release 缺失的包）
        assert_eq!(
            detect_java_major_from_name("jre25-ios-arm64-presigned.tar.xz"),
            Some(25)
        );
        assert_eq!(detect_java_major_from_name("ZIS-JRE17-pojav.zip"), Some(17));
        assert_eq!(detect_java_major_from_name("runtime.tar.xz"), None);
        assert_eq!(detect_java_major_from_name("jre1234.zip"), None);
    }

    #[test]
    fn import_local_pack_tarxz_and_zip() {
        let _guard = TEST_STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let root = std::env::temp_dir().join(format!("qz-import-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        paths::set_runtime_jres_root(root.clone());

        // 伪造 JRE 树（桌面口径：bin/java + lib/server/libjvm.so + release）
        let tree = root.join("tree");
        std::fs::create_dir_all(tree.join("bin")).unwrap();
        std::fs::create_dir_all(tree.join("lib/server")).unwrap();
        std::fs::write(tree.join("bin/java"), b"elf").unwrap();
        std::fs::write(tree.join("lib/server/libjvm.so"), b"elf").unwrap();
        std::fs::write(tree.join("release"), "JAVA_VERSION=\"21.0.3\"\n").unwrap();

        // ① tar.xz 导入（真打包 → 真解包 → 落位）
        let txz = root.join("jre21-local.tar.xz");
        let tf = std::fs::File::create(&txz).unwrap();
        let enc = liblzma::write::XzEncoder::new(std::io::BufWriter::new(tf), 1);
        let mut tarb = tar::Builder::new(enc);
        tarb.append_dir_all(".", &tree).unwrap();
        tarb.into_inner().unwrap().finish().unwrap();

        let (tx, mut rx) = tokio::sync::mpsc::channel(64);
        let inst = import_local_pack(&txz, tx).expect("tar.xz 导入应成功");
        assert_eq!(inst, install_dir(21));
        assert_eq!(installed_version(21).as_deref(), Some("21.0.3"));
        assert!(is_installed(21));
        // 完成事件（blocking_send）—— 先排空解包进度事件再等 done
        let mut done_ev = None;
        while let Ok(ev) = rx.try_recv() {
            if ev.done {
                done_ev = Some(ev);
                break;
            }
        }
        let ev = done_ev.expect("必须发出 done 事件");
        assert!(ev.file.contains("本地导入"));

        // ② zip 导入（Pojav 常见格式；带无执行位 bin/java —— 解包后补执行位）
        let zpath = root.join("jre17-local.zip");
        let zf = std::fs::File::create(&zpath).unwrap();
        let mut zw = zip::ZipWriter::new(std::io::BufWriter::new(zf));
        let opts: zip::write::SimpleFileOptions = Default::default();
        zw.start_file("bin/java", opts).unwrap();
        std::io::Write::write_all(&mut zw, b"elf").unwrap();
        zw.start_file("lib/server/libjvm.so", opts).unwrap();
        std::io::Write::write_all(&mut zw, b"elf").unwrap();
        zw.start_file("release", opts).unwrap();
        use std::io::Write as _;
        std::io::Write::write_all(&mut zw, b"JAVA_VERSION=\"17.0.5\"\n").unwrap();
        zw.finish().unwrap().flush().unwrap();

        let (tx2, _rx2) = tokio::sync::mpsc::channel(64);
        let inst2 = import_local_pack(&zpath, tx2).expect("zip 导入应成功");
        assert_eq!(inst2, install_dir(17));
        assert_eq!(installed_version(17).as_deref(), Some("17.0.5"));

        // ③ 未知版本（无 release、文件名无 jre<major>）→ 报错且 staging 清理
        let badtree = root.join("badtree");
        std::fs::create_dir_all(badtree.join("bin")).unwrap();
        std::fs::write(badtree.join("bin/java"), b"elf").unwrap();
        let bad = root.join("mystery.zip");
        let bf = std::fs::File::create(&bad).unwrap();
        let mut bw = zip::ZipWriter::new(std::io::BufWriter::new(bf));
        bw.start_file("bin/java", opts).unwrap();
        std::io::Write::write_all(&mut bw, b"elf").unwrap();
        bw.finish().unwrap().flush().unwrap();
        let (tx3, _rx3) = tokio::sync::mpsc::channel(64);
        assert!(import_local_pack(&bad, tx3).is_err());
        assert!(
            !root.join(".jre-import.staging").exists(),
            "staging 必须清理"
        );

        // ④ 格式拒绝
        let (tx4, _rx4) = tokio::sync::mpsc::channel(64);
        let txt = root.join("jre9.txt");
        std::fs::write(&txt, b"nope").unwrap();
        assert!(import_local_pack(&txt, tx4).is_err());

        std::fs::remove_dir_all(&root).ok();
        paths::set_runtime_jres_root(std::env::temp_dir().join("quartz-test-jres"));
    }
}
