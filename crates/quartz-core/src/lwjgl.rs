//! LWJGL3-for-Android pack 管理：在线下载移植版类与原生库。
//!
//! v0.2.51 起来源 = 本仓预发行版 runtime-assets 的
//! `quartz-lwjgl3-android-arm64.zip`（scripts/build_lwjgl33_pack.py 构建，
//! 提取自 FCL 1.3.5.0 的 LWJGL 3.3.3 组件集）。
//!
//! 为何弃用 PojavLauncher gladiolus APK（v0.2.50 及之前）：其
//! `lwjgl-glfw-classes.jar` 缺 GLFW 3.4 API —— MC 26.2 的
//! `GLX._initGlfw` 调 `GLFW.glfwPlatformSupported(int)` 直接
//! NoSuchMethodError（launch-1796310489 实机崩溃）。FCL 组件集经字节码
//! 比对：GLFW.class 含全套 GLFW 3.4 API（`glfwPlatformSupported` /
//! `glfwGetPlatform` / `glfwInitHint`，纯 Java 实现），12 个 native 方法
//! 中 11 个与 quartz-bridge 现有 JNI 导出逐一对应（CallbackBridge 4 个
//! 一致），Functions 表 dlsym 的 pojav* C 符号与桥 #[export_name] 同名，
//! 桥依赖的 keyDownBuffer/mouseDownBuffer/internalChangeMonitorSize/
//! internalWindowSizeChanged 全部在位 —— 唯一新增
//! `nativeInitializeGLFWNativeBridge()V` 由桥 no-op 导出（见 quartz-bridge）。
//!
//! 包内容（构建脚本契约自检后落盘）：
//! - `lwjgl-glfw-classes.jar`：官方 LWJGL 3.3.3 七 jar 合并（core +
//!   glfw/opengl（Android GLFW 实现）+ openal + stb + tinyfd + freetype +
//!   **vulkan（r4 起，类 only）**），Multi-Release（META-INF/versions 保留）。
//!   其 `org.lwjgl.glfw.GLFW`
//!   静态初始化会 `System.loadLibrary("pojavexec")` 并经
//!   `Library.loadNative` 以 `libpojavexec.so` 作为 Functions 表载体
//!   （pojavInit/pojavCreateContext/... 均由 quartz-bridge 导出），
//!   启动时整体替换版本 JSON 里的 org.lwjgl:* 类路径（Mojang 分发的
//!   natives-linux 为 glibc 构建，bionic 无法加载）。vulkan 类 only 的
//!   原因：MC 26.2 的 PreferredGraphicsApi.getBackendsToTry 无条件类加载
//!   com.mojang.blaze3d.vulkan.VulkanBackend，缺 org.lwjgl.vulkan.* 即
//!   NoClassDefFoundError 实机崩（launch-1796398912）；类补齐后真初始化
//!   无 bionic liblwjgl_vulkan.so 时 UnsatisfiedLinkError 由 MC 的
//!   tryLoadingVulkan / backend try 循环兜住回落 OpenGL —— 与桌面
//!   「无 Vulkan 运行时」同语义（桌面 MC 每份安装必带 lwjgl-vulkan.jar）。
//! - `natives/`（bionic 构建，装入 java.library.path 与 LD_LIBRARY_PATH）：
//!   `liblwjgl.so` / `liblwjgl_opengl.so` / `liblwjgl_stb.so` /
//!   `liblwjgl_tinyfd.so` / `libfreetype.so` / `libopenal.so` +
//!   `libjnidispatch.so`（默认取 JNA 5.17.0 配套构建 —— MC 26.x 的 jna
//!   版本；老 MC 启动时按 classpath 的 jna 版本经 [`jna_dir_for`] 注入
//!   `jna.boot.library.path`，见壳层 game_bridge）。
//! - `jna/<ver>/libjnidispatch.so`：JNA 5.13.0–5.19.1 逐版本 bionic 构建
//!   （jna.jar 自带的是 glibc 构建，bionic 拒载 → oshi/JNA 全线失败；
//!   版本错配则报「Incompatible JNA native library」—— 26.2 实机
//!   Expected 7.0.4 Found 6.1.6 即 gladiolus 包只带旧版所致）。
//! - `libpojavexec.so` **不在包内**：由壳层显示桥（quartz-bridge Rust
//!   重构版）启动前落位覆盖（见壳层 game_bridge::ensure_bridge_lib）。

use crate::error::{Error, Result};
use crate::instance::DownloadProgress;
use crate::paths;
use std::path::PathBuf;

/// 运行时包（约 10MB；jar 与 natives 由构建脚本保证单一来源配对）。
const PACK_URL: &str = "https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/download/runtime-assets/quartz-lwjgl3-android-arm64.zip";

/// JNA 版本专用目录清单（与包内容同步；build_lwjgl33_pack.py 构建）。
pub const JNA_VERSIONS: &[&str] = &[
    "5.13.0", "5.14.0", "5.15.0", "5.16.0", "5.17.0", "5.18.0", "5.19.1",
];

/// 默认 jnidispatch 对应的 JNA 版本（包内 `natives/libjnidispatch.so` 那份，
/// 与构建脚本 DEFAULT_JNA 同步；r1 包漏带该条目时提取经此版本条目回落）。
pub const DEFAULT_JNA_VERSION: &str = "5.17.0";

/// 包内成员清单：(包内路径, 落盘相对路径)。
///
/// 注意：`libpojavexec.so` **不在包内** —— 由 quartz-bridge 落位覆盖
/// （见壳层 game_bridge::ensure_bridge_lib）。r1 包漏带默认份
/// `natives/libjnidispatch.so`（构建脚本漏写，实机全量提取失败），r2 起由
/// 构建脚本写入；提取侧保留 `jna/{DEFAULT_JNA_VERSION}` 条目回落兑底。
const PACK_MEMBERS: &[(&str, &str)] = &[
    ("lwjgl-glfw-classes.jar", "lwjgl-glfw-classes.jar"),
    ("natives/liblwjgl.so", "natives/liblwjgl.so"),
    ("natives/liblwjgl_opengl.so", "natives/liblwjgl_opengl.so"),
    ("natives/liblwjgl_stb.so", "natives/liblwjgl_stb.so"),
    ("natives/liblwjgl_tinyfd.so", "natives/liblwjgl_tinyfd.so"),
    ("natives/libfreetype.so", "natives/libfreetype.so"),
    ("natives/libopenal.so", "natives/libopenal.so"),
    ("natives/libjnidispatch.so", "natives/libjnidispatch.so"),
];

/// 安装目录：runtime_dir()/lwjgl3/（classes.jar 与 natives/）。
pub fn install_dir() -> PathBuf {
    paths::runtime_dir().join("lwjgl3")
}

/// 当前 pack 修订版。历史：
/// - 1：初始版（jar 为 gladiolus APK 原样，内嵌 META-INF/**.sha1）。
/// - 2：jar 去 .sha1（checkHash 降噪，消「Incompatible Java and native
///   library versions」ERROR）。
/// - 3：**整包更换** —— gladiolus 合并 jar 缺 GLFW 3.4 API（MC 26.2
///   NoSuchMethodError 崩溃），换 FCL 1.3.5.0 组件集（jar + natives +
///   逐 JNA 版本 libjnidispatch），154MB APK 下载降为包体积 ZIP。
/// - 4：合并 jar 补入 vulkan 模块类（FCL `lwjgl-vulkan.jar`，2754 类
///   only）：MC 26.2 `PreferredGraphicsApi.getBackendsToTry` 无条件类加载
///   `VulkanBackend`，其 <clinit> 引用 `org.lwjgl.vulkan.
///   VkPhysicalDeviceProperties2`，缺失即 NoClassDefFoundError 实机崩
///   （launch-1796398912）—— 旧假设「tryLoadingVulkan 是 catch-WARN、
///   缺类无害」被证伪（类加载先于 try 循环）。桌面 MC 每份安装必带
///   lwjgl-vulkan.jar，补类即对齐桌面语义。
///
/// 老设备上已安装的 1–3 版 pack 无法就地升级（jar 内容变更必须成对
/// 更换），[`upgrade_in_place`] 直接清空旧包，启动链 ensure_lwjgl_pack
/// 随即在线重下新包（约 10MB，带进度）。
/// - 5：**组件集整体升级 FCL LWJGL 3.4.1** —— MC 26.2
///   `KeyboardHandler.setup` 引用 `org.lwjgl.glfw.GLFWPreeditCallbackI`
///   （GLFW 3.4 IME 绑定），3.3.3 组件集无此类 → 实机 NoClassDefFoundError
///   崩溃（launch-1796446345）；且下一步必碰 `GLFW.glfwSetPreeditCallback`
///   （3.3.3 亦无 → NoSuchMethodError）。FCL 3.4.1 集含全套 Preedit/IME
///   回调类 + setter 的 Java 实现（FCL 桩，Functions 表无新增 pojav* 符号）；
///   桥侧同步 no-op stub 3.4.1 新增 JNI native（GLFW
///   internalGetGamepadDataPointer + CallbackBridge 4 个 gamepad/notify）。
///   pojavexec/CallbackBridge 钩子机制两版本字节级比对同源。
pub const PACK_REVISION: u32 = 5;

/// pack 修订版标记文件路径。
fn revision_file() -> PathBuf {
    install_dir().join("pack-revision")
}

/// 读取已安装 pack 的修订版号（无标记视为 1 —— 初始版）。
fn installed_revision() -> u32 {
    std::fs::read_to_string(revision_file())
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok())
        .unwrap_or(1)
}

/// 就地升级老版本 pack。
///
/// 修订版 < 4 的旧包缺 vulkan 模块类（MC 26.2 VulkanBackend 类加载实机
/// 崩溃）且 jar 内容变更无法原地打补丁 —— 直接清空旧安装目录，返回
/// true 表示「已清理，待重下」。启动链 ensure_lwjgl_pack 见
/// is_installed()==false 会阻塞在线下载新包（约 10MB，进度照常上报）。
/// 幂等：修订版 >= 当前值或本就未安装时直接返回 false。
pub fn upgrade_in_place() -> bool {
    if !classes_jar().exists() {
        return false;
    }
    if installed_revision() >= PACK_REVISION {
        return false;
    }
    let dir = install_dir();
    match std::fs::remove_dir_all(&dir) {
        Ok(_) => {
            log_debug(&format!(
                "旧版 LWJGL pack（修订版 {old} < {PACK_REVISION}，缺 vulkan 类/MC 26.2 崩溃）已清理，启动时重下 v{PACK_REVISION}",
                old = installed_revision(),
            ));
            // remove 后 installed_revision 读不到标记，上面日志里的 old 已捕获
            true
        }
        Err(e) => {
            log_debug(&format!("旧版 pack 清理失败（保留原样）：{e}"));
            false
        }
    }
}

/// 合并类 jar 路径（启动时替换 org.lwjgl:* 类路径）。
pub fn classes_jar() -> PathBuf {
    install_dir().join("lwjgl-glfw-classes.jar")
}

/// 原生库目录（java.library.path / LD_LIBRARY_PATH 注入）。
pub fn natives_dir() -> PathBuf {
    install_dir().join("natives")
}

/// 按 JNA 版本返回专用 libjnidispatch 目录（jna.boot.library.path 注入点）。
///
/// MC 26.x 的 jna 5.17.0 期望 JNI 7.0.4；gladiolus 旧包只带 6.1.6（1.20.4
/// 时代）—— 版本错配时 oshi/JNA 全线报错（非致命但脏日志 + 崩溃报告缺
/// 硬件信息）。包内按 JNA 版本逐目录携带配套 bionic 构建；壳层从
/// classpath 解析出 jna 版本后调本函数注入 `jna.boot.library.path`。
/// 未收录的版本返回 None（回落 natives_dir 的默认构建）。
pub fn jna_dir_for(jna_version: &str) -> Option<PathBuf> {
    if !JNA_VERSIONS.contains(&jna_version) {
        return None;
    }
    let dir = install_dir().join("jna").join(jna_version);
    dir.join("libjnidispatch.so").exists().then_some(dir)
}

/// 是否已安装（类 jar + 清单内全部 so 逐一判定）。
/// 注意：libpojavexec.so 不在判定内 —— 它由壳层显示桥在启动前落位覆盖
/// （quartz-bridge Rust 重构版）。完整性逐项校验：老版本安装的包可能缺
/// 后加的条目，缺任一文件即判未安装 → 触发重新下载。
pub fn is_installed() -> bool {
    if !classes_jar().exists() {
        return false;
    }
    PACK_MEMBERS
        .iter()
        .all(|(_, rel)| match rel.strip_prefix("natives/") {
            Some(sub) => natives_dir().join(sub).exists(),
            None => install_dir().join(rel).exists(),
        })
        && JNA_VERSIONS.iter().all(|v| {
            install_dir()
                .join("jna")
                .join(v)
                .join("libjnidispatch.so")
                .exists()
        })
}

/// 下载 + 安装（幂等；重装先清空）。进度经 mpsc 上报。
pub async fn download_and_install(
    client: &reqwest::Client,
    progress: tokio::sync::mpsc::Sender<DownloadProgress>,
) -> Result<PathBuf> {
    let dir = install_dir();
    let staging = paths::runtime_dir().join(".lwjgl3.staging");
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(staging.join("natives"))?;

    // 存储空间前置检查：约 10MB ZIP + 提取副本（v8 加固）。
    crate::space::ensure_free(&dir, 64 * 1024 * 1024, "下载 LWJGL 安卓包")
        .map_err(crate::error::Error::Other)?;

    // ---- ① 下载运行时包（约 10MB；jar 与 natives 单一来源成对，镜像回退） ----
    let part = paths::runtime_dir().join(".lwjgl3.part");
    let resp = crate::mirror::get_stream(client, PACK_URL).await?;
    let total = resp.content_length().unwrap_or(0);
    let mut cur: u64 = 0;
    let mut stream = resp;
    {
        use tokio::io::AsyncWriteExt;
        let mut out = tokio::io::BufWriter::new(
            tokio::fs::File::create(&part)
                .await
                .map_err(|e| Error::Other(crate::error::io_context(&e, &part)))?,
        );
        let mut last = tokio::time::Instant::now() - tokio::time::Duration::from_secs(1);
        while let Some(chunk) = crate::mirror::next_chunk(&mut stream).await? {
            out.write_all(&chunk)
                .await
                .map_err(|e| Error::Other(crate::error::io_context(&e, &part)))?;
            cur += chunk.len() as u64;
            let now = tokio::time::Instant::now();
            if now.duration_since(last) >= tokio::time::Duration::from_millis(120) {
                last = now;
                let percent = if total > 0 {
                    ((cur as f64 / total as f64) * 100.0).clamp(0.0, 100.0)
                } else {
                    0.0
                };
                let _ = progress.try_send(DownloadProgress {
                    stage: "lwjgl-download".into(),
                    current: cur,
                    total,
                    percent,
                    file: "LWJGL3-Android 运行时包（FCL 3.3.3）".into(),
                    done: false,
                    error: None,
                });
            }
        }
        out.flush().await?;
    }
    if total > 0 && cur != total {
        let _ = std::fs::remove_file(&part);
        return Err(Error::Other(format!(
            "LWJGL 组件源下载不完整（{cur}/{total} 字节），请重试"
        )));
    }

    // ---- ② 提取（阻塞线程池） ----
    let part2 = part.clone();
    let staging2 = staging.clone();
    let files2 = PACK_MEMBERS.len() + JNA_VERSIONS.len();
    tokio::task::spawn_blocking(move || extract_from_zip(&part2, &staging2))
        .await
        .map_err(|e| Error::Other(format!("提取线程崩溃：{e}")))??;
    let _ = std::fs::remove_file(&part);

    // ---- ③ 落位（原子改名） + 修订版标记 ----
    if dir.exists() {
        std::fs::remove_dir_all(&dir)?;
    }
    std::fs::rename(&staging, &dir)?;
    let _ = std::fs::write(revision_file(), PACK_REVISION.to_string());
    if !is_installed() {
        return Err(Error::Other(
            "LWJGL pack 安装不完整（缺 classes.jar 或核心 so）".into(),
        ));
    }
    let _ = progress
        .send(DownloadProgress {
            stage: "done".into(),
            current: 1,
            total: 1,
            percent: 100.0,
            file: format!("LWJGL3-Android（{files2} 个文件，FCL 3.3.3）"),
            done: true,
            error: None,
        })
        .await;
    Ok(dir)
}

/// 提取失败的用户可见错误：附包内实际条目清单（不再盲猜 —— 远端一眼判定
/// 包版本错配/损坏）。
fn missing_entry_err(names: &[String], what: &str) -> Error {
    Error::Other(format!(
        "LWJGL 包内缺少条目：{what}（包损坏或与清单版本错配？包内实际条目：{}）",
        names.join("、")
    ))
}

/// 从运行时包提取指定条目到 dest（保持清单相对路径）。
fn extract_from_zip(zip_path: &std::path::Path, dest: &std::path::Path) -> Result<usize> {
    let file = std::fs::File::open(zip_path)?;
    let mut archive = zip::ZipArchive::new(std::io::BufReader::new(file))?;
    let names: Vec<String> = archive.file_names().map(String::from).collect();
    let mut count = 0usize;
    for (entry_path, rel) in PACK_MEMBERS {
        // r1 线上包漏带默认份 libjnidispatch（实机全量「缺少条目」）：按包内
        // 实际条目清单先解析落点 —— 缺失时回落默认 JNA 版本条目（同源同字节，
        // 装机不受影响），其余成员缺失仍硬失败。
        let resolved: String = if *entry_path == "natives/libjnidispatch.so"
            && !names.iter().any(|n| n == entry_path)
        {
            format!("jna/{DEFAULT_JNA_VERSION}/libjnidispatch.so")
        } else {
            (*entry_path).to_string()
        };
        let Ok(mut entry) = archive.by_name(&resolved) else {
            let what = if resolved != *entry_path {
                format!("{entry_path}（回落 {resolved} 亦缺）")
            } else {
                (*entry_path).to_string()
            };
            return Err(missing_entry_err(&names, &what));
        };
        let out_path = dest.join(rel);
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut out_file = std::fs::File::create(&out_path)?;
        std::io::copy(&mut entry, &mut out_file)?;
        count += 1;
    }
    for ver in JNA_VERSIONS {
        let name = format!("jna/{ver}/libjnidispatch.so");
        let Ok(mut entry) = archive.by_name(&name) else {
            return Err(missing_entry_err(&names, &name));
        };
        let out_path = dest.join("jna").join(ver).join("libjnidispatch.so");
        std::fs::create_dir_all(out_path.parent().unwrap())?;
        let mut out_file = std::fs::File::create(&out_path)?;
        std::io::copy(&mut entry, &mut out_file)?;
        count += 1;
    }
    Ok(count)
}

fn log_debug(msg: &str) {
    eprintln!("[quartz-lwjgl] {msg}");
}


// ---------------------------------------------------------------------------
// iOS 游戏核心运行库外置包（LWJGL3 / SDL3 / OpenAL / FreeType / Shaderc / SPIRV-Cross）
// 默认不随 IPA 内置，启动前按需从 runtime-assets 发行版在线下载到沙盒可写目录。
// ---------------------------------------------------------------------------

pub const IOS_CORE_PACK_URL: &str = "https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/download/runtime-assets/quartz-ios-runtime-core-arm64.zip";
pub const IOS_CORE_PACK_REV: u32 = 1;

const IOS_CORE_ANCHORS: &[&str] = &[
    "lwjgl-ios.jar",
    "natives/26.2/liblwjgl.dylib",
    "natives/26.2/libSDL3.dylib",
    "natives/26.2/libopenal_impl.dylib",
    "natives/26.2/libfreetype.dylib",
];

/// iOS 外部游戏核心运行库落盘目录：`runtime_dir()/ios-lwjgl/`。
pub fn ios_core_dir() -> PathBuf {
    paths::runtime_dir().join("ios-lwjgl")
}

/// 判断 iOS 外部核心运行库是否已完整下载。
pub fn is_ios_core_installed() -> bool {
    let dir = ios_core_dir();
    let rev_ok = std::fs::read_to_string(dir.join(".pack-rev"))
        .map(|t| t.trim() == IOS_CORE_PACK_REV.to_string())
        .unwrap_or(false);
    rev_ok && IOS_CORE_ANCHORS.iter().all(|rel| dir.join(rel).is_file())
}

/// 下载并解压 iOS 游戏核心运行库（LWJGL / SDL3 / OpenAL 等）到沙盒可写目录。
pub async fn download_and_install_ios_core(
    client: &reqwest::Client,
    progress: tokio::sync::mpsc::Sender<DownloadProgress>,
) -> Result<PathBuf> {
    let dir = ios_core_dir();
    let staging = paths::runtime_dir().join(".ios-lwjgl.staging");
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging)?;

    crate::space::ensure_free(&dir, 96 * 1024 * 1024, "下载 iOS 游戏运行库（LWJGL / SDL3 / OpenAL）")
        .map_err(Error::Other)?;

    let part = paths::runtime_dir().join(".ios-lwjgl.part");
    let resp = crate::mirror::get_stream(client, IOS_CORE_PACK_URL).await?;
    let total = resp.content_length().unwrap_or(0);
    let mut cur: u64 = 0;
    let mut stream = resp;
    {
        use tokio::io::AsyncWriteExt;
        let mut out = tokio::io::BufWriter::new(
            tokio::fs::File::create(&part)
                .await
                .map_err(|e| Error::Other(crate::error::io_context(&e, &part)))?,
        );
        let mut last = tokio::time::Instant::now() - tokio::time::Duration::from_secs(1);
        while let Some(chunk) = crate::mirror::next_chunk(&mut stream).await? {
            out.write_all(&chunk)
                .await
                .map_err(|e| Error::Other(crate::error::io_context(&e, &part)))?;
            cur += chunk.len() as u64;
            let now = tokio::time::Instant::now();
            if now.duration_since(last) >= tokio::time::Duration::from_millis(120) {
                last = now;
                let percent = if total > 0 {
                    ((cur as f64 / total as f64) * 100.0).clamp(0.0, 100.0)
                } else {
                    0.0
                };
                let _ = progress.try_send(DownloadProgress {
                    stage: "lwjgl-download".into(),
                    current: cur,
                    total,
                    percent,
                    file: "iOS 游戏核心运行库（LWJGL / SDL3 / OpenAL）".into(),
                    done: false,
                    error: None,
                });
            }
        }
        out.flush().await?;
    }
    if total > 0 && cur != total {
        let _ = std::fs::remove_file(&part);
        return Err(Error::Other(format!(
            "iOS 游戏运行库下载不完整（{cur}/{total} 字节），请重试"
        )));
    }

    let part2 = part.clone();
    let staging2 = staging.clone();
    tokio::task::spawn_blocking(move || -> Result<()> {
        let file = std::fs::File::open(&part2)?;
        let mut archive = zip::ZipArchive::new(file)
            .map_err(|e| Error::Other(format!("解析 iOS 游戏运行库 ZIP 失败：{e}")))?;
        for i in 0..archive.len() {
            let mut entry = archive
                .by_index(i)
                .map_err(|e| Error::Other(format!("读取 ZIP 条目失败：{e}")))?;
            let Some(rel) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
                continue;
            };
            let out_path = staging2.join(rel);
            if entry.is_dir() {
                std::fs::create_dir_all(&out_path)?;
            } else {
                if let Some(parent) = out_path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                let mut dst = std::fs::File::create(&out_path)?;
                std::io::copy(&mut entry, &mut dst)?;
            }
        }
        Ok(())
    })
    .await
    .map_err(|e| Error::Other(format!("解压 iOS 游戏运行库线程崩溃：{e}")))??;
    let _ = std::fs::remove_file(&part);

    if dir.exists() {
        std::fs::remove_dir_all(&dir)?;
    }
    std::fs::rename(&staging, &dir)?;
    let _ = std::fs::write(dir.join(".pack-rev"), IOS_CORE_PACK_REV.to_string());
    if !is_ios_core_installed() {
        return Err(Error::Other(
            "iOS 游戏核心运行库安装不完整（缺少 lwjgl-ios.jar 或核心 dylib）".into(),
        ));
    }
    let _ = progress
        .send(DownloadProgress {
            stage: "done".into(),
            current: 1,
            total: 1,
            percent: 100.0,
            file: "iOS 游戏核心运行库（LWJGL / SDL3 / OpenAL）".into(),
            done: true,
            error: None,
        })
        .await;
    Ok(dir)
}

/// 删除已安装的 Android LWJGL3 运行库目录。
pub fn delete_installed() -> Result<()> {
    let dir = install_dir();
    if dir.exists() {
        std::fs::remove_dir_all(&dir)?;
    }
    Ok(())
}

/// 删除已安装的 iOS 游戏核心运行库目录。
pub fn delete_ios_core() -> Result<()> {
    let dir = ios_core_dir();
    if dir.exists() {
        std::fs::remove_dir_all(&dir)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guard() -> std::sync::MutexGuard<'static, ()> {
        crate::runtime::tests::TEST_STATE_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    #[test]
    fn install_layout_follows_runtime() {
        let _guard = guard();
        let root = std::env::temp_dir().join(format!("qz-lw-{}", std::process::id()));
        paths::set_runtime_jres_root(root.clone());
        assert_eq!(classes_jar(), root.join("lwjgl3/lwjgl-glfw-classes.jar"));
        assert_eq!(natives_dir(), root.join("lwjgl3/natives"));
        // jna_dir_for 含文件存在性判定：造出 5.17.0 条目后再断言路径映射
        let j17 = root.join("lwjgl3/jna/5.17.0/libjnidispatch.so");
        std::fs::create_dir_all(j17.parent().unwrap()).unwrap();
        std::fs::write(&j17, b"so").unwrap();
        assert_eq!(jna_dir_for("5.17.0"), Some(root.join("lwjgl3/jna/5.17.0")));
        assert!(!is_installed());
        paths::set_runtime_jres_root(std::env::temp_dir().join("quartz-test-jres"));
    }

    #[test]
    fn manifest_contract() {
        // 关键回归：pojavexec 符号位必须有人提供 —— 包内不再携带（旧 C 桥
        // RegisterNatives 版本错位致 255），改由 Rust 显示桥落位。
        // 此处断言：包内条目不含 pojavexec，但 jar + jnidispatch + 核心模块
        // 必须在（桥的接口契约来源）。
        assert!(PACK_MEMBERS.iter().all(|(p, _)| !p.contains("pojavexec")));
        assert!(PACK_MEMBERS
            .iter()
            .any(|(p, _)| p.ends_with("lwjgl-glfw-classes.jar")));
        assert!(PACK_MEMBERS
            .iter()
            .any(|(p, _)| p.ends_with("libjnidispatch.so")));
        assert!(PACK_MEMBERS
            .iter()
            .any(|(p, _)| p.ends_with("liblwjgl_stb.so")));
        assert!(PACK_MEMBERS
            .iter()
            .any(|(p, _)| p.ends_with("libopenal.so")));
        assert!(PACK_MEMBERS
            .iter()
            .any(|(p, _)| p.ends_with("libfreetype.so")));
        // 逐 JNA 版本目录（jna.boot.library.path 注入点）
        assert!(JNA_VERSIONS.contains(&"5.13.0"));
        assert!(JNA_VERSIONS.contains(&"5.17.0"));
        assert!(JNA_VERSIONS.len() >= 7);
        // 默认份回落版本必须收录（r1 包漏带 natives/libjnidispatch.so 的提取兑底）
        assert!(JNA_VERSIONS.contains(&DEFAULT_JNA_VERSION));
    }

    #[test]
    fn extract_falls_back_to_default_jna_entry() {
        // r1 线上包漏带 natives/libjnidispatch.so（实机全量「缺少条目」）：
        // 提取经 jna/<默认版> 条目回落补齐；其余成员缺失仍硬失败。
        let _guard = guard();
        let root = std::env::temp_dir().join(format!("qz-lw-ext-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        paths::set_runtime_jres_root(root.clone());
        let zip_path = root.join("pack.zip");
        {
            use std::io::Write as _;
            let opts = zip::write::SimpleFileOptions::default();
            let mut z = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
            let mut add = |name: &str, data: &[u8]| {
                z.start_file(name, opts).unwrap();
                z.write_all(data).unwrap();
            };
            add("lwjgl-glfw-classes.jar", b"jar");
            for (p, _) in PACK_MEMBERS {
                if p.starts_with("natives/") && *p != "natives/libjnidispatch.so" {
                    add(p, b"so");
                }
            }
            add(
                &format!("jna/{DEFAULT_JNA_VERSION}/libjnidispatch.so"),
                b"jna-default",
            );
            for ver in JNA_VERSIONS {
                if *ver == DEFAULT_JNA_VERSION {
                    continue; // 默认版条目已加入（回落来源）
                }
                add(&format!("jna/{ver}/libjnidispatch.so"), b"so");
            }
            z.finish().unwrap();
        }
        let dest = root.join("staging");
        std::fs::create_dir_all(&dest).unwrap();
        extract_from_zip(&zip_path, &dest).unwrap();
        assert_eq!(
            std::fs::read(dest.join("natives/libjnidispatch.so")).unwrap(),
            b"jna-default"
        );
        // 普通成员缺失仍硬失败（错误串带包内实际条目清单）
        std::fs::remove_file(&zip_path).unwrap();
        {
            use std::io::Write as _;
            let opts = zip::write::SimpleFileOptions::default();
            let mut z = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
            z.start_file("pack-version", opts).unwrap();
            z.write_all(b"r2\n").unwrap();
            z.finish().unwrap();
        }
        let err = extract_from_zip(&zip_path, &dest).unwrap_err().to_string();
        assert!(err.contains("缺少条目") && err.contains("lwjgl-glfw-classes.jar"));
        let _ = std::fs::remove_dir_all(&root);
        paths::set_runtime_jres_root(std::env::temp_dir().join("quartz-test-jres"));
    }

    #[test]
    fn jna_dir_for_rejects_unknown() {
        assert_eq!(jna_dir_for("4.0.0"), None);
        assert_eq!(jna_dir_for(""), None);
        assert_eq!(jna_dir_for("../../etc"), None);
    }

    #[test]
    fn is_installed_requires_every_member() {
        // 老版本安装的包可能缺后加条目（jna/<ver> 目录、新 so），完整性校验
        // 必须逐项判定；缺任一即触发重新下载。
        let _guard = guard();
        let root = std::env::temp_dir().join(format!("qz-lw-full-{}", std::process::id()));
        paths::set_runtime_jres_root(root.clone());
        let dir = install_dir();
        std::fs::create_dir_all(natives_dir()).unwrap();
        std::fs::write(classes_jar(), b"jar").unwrap();
        for (_, rel) in PACK_MEMBERS {
            if let Some(name) = rel.strip_prefix("natives/") {
                std::fs::write(natives_dir().join(name), b"so").unwrap();
            }
        }
        for v in JNA_VERSIONS {
            let p = dir.join("jna").join(v).join("libjnidispatch.so");
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, b"so").unwrap();
        }
        assert!(is_installed());
        // 拿掉一个 jna 目录即判定未安装（触发重新下载）
        std::fs::remove_file(dir.join("jna/5.17.0/libjnidispatch.so")).unwrap();
        assert!(!is_installed());
        let _ = std::fs::remove_dir_all(&dir);
        paths::set_runtime_jres_root(std::env::temp_dir().join("quartz-test-jres"));
    }

    #[test]
    fn upgrade_in_place_removes_stale_pack() {
        // v0.2.51：修订版 < 3 的旧包（gladiolus 系，缺 GLFW 3.4 API）必须
        // 整体清理触发重下 —— jar↔natives 成对更换无法原地打补丁；
        // v0.2.55：修订版 < 4 再度升级（补 vulkan 类，MC 26.2 崩溃根治）；
        // 修订版 >= 当前值（或未安装）时幂等返回 false。
        let _guard = guard();
        let root = std::env::temp_dir().join(format!("qz-lw-upg-{}", std::process::id()));
        paths::set_runtime_jres_root(root.clone());
        // 未安装 → false
        assert!(!upgrade_in_place());
        // 造一个修订版 2 的旧包（有 classes.jar + pack-revision=2）
        std::fs::create_dir_all(install_dir().join("natives")).unwrap();
        std::fs::write(classes_jar(), b"old-jar").unwrap();
        std::fs::write(revision_file(), "2").unwrap();
        assert!(upgrade_in_place());
        assert!(!classes_jar().exists(), "旧包必须被清理");
        // 当前修订版包：写标记 PACK_REVISION → 幂等 false（jar 已被清，先重建）
        std::fs::create_dir_all(install_dir()).unwrap();
        std::fs::write(classes_jar(), b"new-jar").unwrap();
        std::fs::write(revision_file(), PACK_REVISION.to_string()).unwrap();
        assert!(!upgrade_in_place());
        assert!(classes_jar().exists(), "新版包不得被清理");
        let _ = std::fs::remove_dir_all(install_dir());
        paths::set_runtime_jres_root(std::env::temp_dir().join("quartz-test-jres"));
    }
}
