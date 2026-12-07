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
//! 直接拒绝（实机事故：dlopen libjli.dylib code signature invalid）。运行期
//! 下载链保留：TrollStore 渠道无签名校验可用，且覆盖未内置的 8/25。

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

/// 按当前平台路由 pack 收录（UI specAvailable / 下载入口统一走这里）。
pub fn spec_available(java_major: u32) -> bool {
    if crate::platform::host_os() == crate::platform::HostOs::Ios {
        spec_for_ios(java_major).is_some()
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
    // v0.2.59 内置 JRE 直通（iOS）：随包内置 pack 已随 ipa/tipa 导入重签
    // （AMFI 拒绝运行期下载的无签名 dylib —— dlopen code signature invalid
    // 实机事故根因，见模块头注释）。内置命中且就位时直接复用，杜绝运行期
    // 下载。
    //
    // v0.2.62 收紧：iOS 上 bundle 未命中的版本不再回落原下载链。运行期
    // 下载的 dylib 落在沙盒 Documents 内，任何渠道（AltStore/SideStore/
    // LiveContainer/TrollStore）都不会重签 .app 外的文件 → 下载完成 =
    // dlopen 必崩（code signature invalid，用户报障「Java 版启动直接闪
    // 退」实锤路径）。CI 已内置全部收录版本（8/17/21/25），走到这里的
    // 只剩旧包/自定义构建 —— 明确报错优于静默产出一个必崩的运行时。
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
        return Err(Error::Other(format!(
            "Java {java_major} 未随本包内置：iOS 的 Java 运行时只随 ipa/tipa 分发（系统签名限制，\
             运行期下载的 dylib 无法通过 AMFI 校验，装了也必崩）。请更新 App 至最新版本。"
        )));
    }

    // 平台路由：iOS 走 iOS pack（arch 参数在 iOS 上无意义 —— pack 收录按
    // os 细分而非 arch；桌面/Android 维持原 arm64/arm/x86_64 口径）。
    let ios = crate::platform::host_os() == crate::platform::HostOs::Ios;
    let spec = if ios {
        spec_for_ios(java_major).ok_or_else(|| {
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
    crate::space::ensure_free(&jres, spec.size * 2 + 100 * 1024 * 1024, "下载 Java 运行时")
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
    let xz = xz2::read::XzDecoder::new(std::io::BufReader::new(file));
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

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Mutex;

    /// 跨模块测试共享的全局路径状态锁（paths/lwjgl/renderers 同用）。
    pub(crate) static TEST_STATE_LOCK: Mutex<()> = Mutex::new(());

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
}
