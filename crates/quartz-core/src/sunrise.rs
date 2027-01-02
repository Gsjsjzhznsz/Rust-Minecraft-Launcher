//! Sunrise 26.3 完整集成：自动下载游戏（piston-meta 官方源，sha1 钉住）+
//! 自动修补（驱动 sunrise-prepare 官方 CLI 协议）+ 启动参数装配。
//!
//! Sunrise（github.com/sunrise-org/sunrise，Horizon 的接棒项目）是 Minecraft
//! Java 26.3 的完整 Rust 重写。完整仓库以 git submodule 形式 vendor 在
//! `third_party/sunrise`；接入后 Quartz 的 Rust 原生线（无 JIT、无 Java 运行时）
//! 即为真 26.3：官方世界生成、原版协议联机、1.8–26.2 存档升级。
//!
//! 本模块与官方 sunrise-launcher 的管线字节级对齐（协议见其 src/preparer.rs 与
//! sunrise-prepare 的 usage 文本），分三段：
//!
//! 1) **下载**（[`ensure_store`]）：research-lock 钉住的版本 JSON
//!    （`piston-meta.mojang.com/v1/packages/<manifest_sha1>/26.3.json`，sha1 校验，
//!    兼容官方「仅资产索引重签发」（accepted_manifest_sha1 / libraries digest））→
//!    client/server jar（sha1 双重校验：research-lock 钉住值）→
//!    asset index + 全部对象（`resources.download.minecraft.net/<h2>/<sha1>`，
//!    含约 380 MB 音效）→ libraries（复用 [`crate::meta`] 的规则过滤与任务推导）。
//!    全部落成官方 launcher 目录布局（`minecraft/versions|libraries|assets`），
//!    复用 [`crate::download::DownloadTask`] 的断点续传 / 并发 / 哈希校验 / 进度事件。
//!
//! 2) **修补**（[`prepare`]）：驱动 `sunrise-prepare`（CI 从 submodule 产出的
//!    官方二进制，或 [`PrepareOptions::prepare_bin`] 指定），按官方协议执行：
//!    `needs --json`（server jar / JDK 需求探测）→
//!    `--prepare --server-jar --minecraft-dir`（Java exporter 数据生成）→
//!    `sounds`（音效拷贝，失败不致命：游戏无声）→
//!    `missing-extras --json` / `extras --json`（资源包/全景图/字体/语言）→
//!    `data-file --json`（sunrise-data.bin）→ `--check`（完整性校验）。
//!    修补产物：`<root>/.local/sunrise-client/26.3/`。
//!    注：exporter 跑在 JDK 25 上（java-runtime-epsilon，[`ensure_java_runtime`]
//!    可自动拉取：桌面/CI 用 Mojang 官方源；Android 用 Termux openjdk-25 deb
//!    （bionic aarch64，targetSdk 28 放行 exec，2026-12-07 用户裁定 termux
//!    方案，见 [`crate::termux_jdk`]）；iOS 沙盒禁 exec → 明确报错走 CI
//!    预修补导入。
//!
//! 3) **启动**（[`launch_command`]）：装配官方 Launch API v0.1.1 命令行
//!    （`--resources <修补产物> --game-dir --home --width --height` +
//!    `SUNRISE_HOME`），由 shell 以独立进程运行（桌面直接 spawn；移动端引擎
//!    进程内接线为下一阶段，见 docs/SUNRISE.md）。

use crate::download::{DownloadTask, ExecSummary, HashSpec, ProgressEvent, Source};
use crate::error::{Error, Result};
use crate::model::{AssetIndex, VersionJson};
use crate::rules::RuntimeCtx;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use tokio::sync::mpsc;

// ---------------------------------------------------------------------------
// research-lock 钉住值（与 third_party/sunrise/research-lock.json 同步；
// 运行时若能读到该文件则以文件为准 —— 见 [`pins`]）
// ---------------------------------------------------------------------------

/// 上游钉住的 Minecraft 版本（年份版本号，无 "1." 前缀）。
pub const VANILLA_VERSION: &str = "26.3";
/// 2026-11-25 重签发的版本 JSON sha1（含 Mojang 安全修复后的 lwjgl-freetype 3.4.3-mojang-2.15.0）。
pub const MANIFEST_SHA1: &str = "8696584e8d2da5726487597e6c5777480387ec22";
pub const CLIENT_SHA1: &str = "e877b6a07acd633fb3bb475002175cec036e7b87";
pub const SERVER_SHA1: &str = "33680f5f2ac32864d6d7cf5e56a705fdb3e05f4c";
/// 版本 JSON 中 library 下载项的排序 sha1 集合摘要（内容级校验，重签发兼容）。
pub const LIBRARIES_SHA256: &str =
    "a7cd2a4fa972711a8a4c8e16a2032614e71b842ab3eb462caf63f6e0224262d3";
/// exporter JVM 使用的 Mojang JDK 组件（Java 25）。
pub const JAVA_COMPONENT: &str = "java-runtime-epsilon";
pub const JAVA_MAJOR: u32 = 25;
/// 旧版 lwjgl-freetype（安全修复前）的 manifest，上游拒绝。
pub const REJECTED_MANIFEST_NOTE: &str =
    "pre-8696584e manifests pin lwjgl-freetype 3.4.3 (security-replaced)";

/// piston-meta 版本 JSON 直链（sha1 即路径的一部分，天然防篡改）。
pub fn version_json_url(manifest_sha1: &str) -> String {
    format!("https://piston-meta.mojang.com/v1/packages/{manifest_sha1}/{VANILLA_VERSION}.json")
}

/// Mojang Java 运行时产品索引。与上游 sunrise-prepare 的 RUNTIMES 常量
/// 一致：路径段 2ec0cc96… 是 Mojang 的历史资源键，**不是**文件的内容
/// sha1（实测该 URL 内容 sha1 为 0d928e40…，且会随运行时更新被 Mojang
/// 原地重签发）。research-lock 的 java_index_sha1 是内容校验钉住值，
/// 拿它拼 URL 会 404（CI 首跑实锤）。索引顶层键为平台（linux /
/// mac-os / mac-os-arm64 / windows-x64 …），本实现按条目内的 manifest
/// url + files[].downloads.raw sha1 逐文件校验，不依赖索引自身 sha1。
pub const JAVA_RUNTIMES_URL: &str =
    "https://launchermeta.mojang.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";

/// 资产对象 CDN（官方）。
pub const RESOURCES_BASE: &str = "https://resources.download.minecraft.net";

/// research-lock 钉住值集合。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pins {
    pub version: String,
    pub manifest_sha1: String,
    pub accepted_manifest_sha1: Vec<String>,
    pub client_sha1: String,
    pub server_sha1: String,
    pub libraries_sha256: String,
    pub java_component: String,
    pub java_major: u32,
}

impl Default for Pins {
    fn default() -> Self {
        Self {
            version: VANILLA_VERSION.into(),
            manifest_sha1: MANIFEST_SHA1.into(),
            accepted_manifest_sha1: Vec::new(),
            client_sha1: CLIENT_SHA1.into(),
            server_sha1: SERVER_SHA1.into(),
            libraries_sha256: LIBRARIES_SHA256.into(),
            java_component: JAVA_COMPONENT.into(),
            java_major: JAVA_MAJOR,
        }
    }
}

/// 读取钉住值：优先运行时可达的 research-lock.json（env /
/// `<game_root>/sunrise/prepare/research-lock.json` / 开发树 submodule 路径），
/// 读不到则回落到编译期常量。保证「引用完整仓库」的同时，CI 精简包也能离线工作。
pub fn pins() -> Pins {
    for path in research_lock_candidates() {
        if let Ok(text) = std::fs::read_to_string(&path) {
            if let Some(p) = parse_pins(&text) {
                return p;
            }
        }
    }
    Pins::default()
}

fn research_lock_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(p) = std::env::var("QUARTZ_SUNRISE_RESEARCH_LOCK") {
        if !p.trim().is_empty() {
            out.push(PathBuf::from(p));
        }
    }
    out.push(dir().join("prepare/research-lock.json"));
    if let Ok(manifest_dir) = std::env::var("CARGO_MANIFEST_DIR") {
        out.push(Path::new(&manifest_dir).join("../../third_party/nclr-horizon/research-lock.json"));
        out.push(Path::new(&manifest_dir).join("../../third_party/sunrise/research-lock.json"));
    }
    out
}

/// 从 research-lock.json 文本解析 minecraft.* 钉住段。
pub fn parse_pins(text: &str) -> Option<Pins> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let m = v.get("minecraft")?;
    Some(Pins {
        version: m.get("version")?.as_str()?.to_string(),
        manifest_sha1: m.get("manifest_sha1")?.as_str()?.to_string(),
        accepted_manifest_sha1: m
            .get("accepted_manifest_sha1")
            .and_then(|a| a.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|s| s.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default(),
        client_sha1: m.get("client_sha1")?.as_str()?.to_string(),
        server_sha1: m.get("server_sha1")?.as_str()?.to_string(),
        libraries_sha256: m.get("libraries_sha256")?.as_str()?.to_string(),
        java_component: m
            .get("java_component")
            .and_then(|s| s.as_str())
            .unwrap_or(JAVA_COMPONENT)
            .to_string(),
        java_major: m.get("java_major").and_then(|n| n.as_u64()).unwrap_or(25) as u32,
    })
}

// ---------------------------------------------------------------------------
// 目录布局（与官方 launcher store 一致，供 --minecraft-dir 直接消费）
// ---------------------------------------------------------------------------

/// Sunrise 集成根：<game_root>/sunrise/。
pub fn dir() -> PathBuf {
    crate::paths::game_root().join("sunrise")
}

/// Sunrise 引擎游戏数据目录：<game_root>/sunrise/game/。
pub fn game_dir() -> PathBuf {
    dir().join("game")
}

/// 判断给定目录是否为 Sunrise 引擎的 `--game-dir`。
pub fn is_game_dir(path: &Path) -> bool {
    path == game_dir()
}

/// 官方布局 store（--minecraft-dir 指向这里）：
/// 直接复用启动器主 Java 版的 `.minecraft`（iOS 为 `minecraft`）仓库，
/// 既可零重复下载直接复用已装 Java 26.3，也能让 Sunrise 下载的 26.3 自动出现在 Java 版本列表。
pub fn store_dir() -> PathBuf {
    crate::paths::minecraft_dir()
}

/// 旧版独立 Sunrise store 路径（`<game_root>/sunrise/minecraft/`），用于无损迁移复用与垃圾清理识别。
pub fn legacy_store_dir() -> PathBuf {
    dir().join("minecraft")
}

fn merge_move_non_clobber(src: &Path, dst: &Path, moved: &mut usize) {
    let Ok(rd) = std::fs::read_dir(src) else {
        return;
    };
    let _ = std::fs::create_dir_all(dst);
    for entry in rd.flatten() {
        let sp = entry.path();
        let dp = dst.join(entry.file_name());
        if sp.is_dir() {
            if !dp.exists() {
                if std::fs::rename(&sp, &dp).is_ok() {
                    *moved += 1;
                    continue;
                }
            }
            merge_move_non_clobber(&sp, &dp, moved);
        } else if !dp.exists() {
            if std::fs::rename(&sp, &dp).is_ok() {
                *moved += 1;
            } else if std::fs::copy(&sp, &dp).is_ok() {
                let _ = std::fs::remove_file(&sp);
                *moved += 1;
            }
        }
    }
    let _ = std::fs::remove_dir(src);
}

/// 将旧版 `<game_root>/sunrise/minecraft/` 中的 26.3 版本、资产与依赖库无损迁移至共享 `.minecraft/`。
/// 绝不覆盖目标已存在的较新文件，幂等且可安全重复调用。
pub fn migrate_legacy_store_if_needed() -> usize {
    let legacy = legacy_store_dir();
    let shared = store_dir();
    if !legacy.is_dir() || legacy == shared {
        return 0;
    }
    let mut moved = 0usize;
    for sub in [
        format!("versions/{VANILLA_VERSION}"),
        "assets/indexes".to_string(),
        "assets/objects".to_string(),
        "libraries".to_string(),
    ] {
        let src = legacy.join(&sub);
        if src.is_dir() {
            let dst = shared.join(&sub);
            merge_move_non_clobber(&src, &dst, &mut moved);
        }
    }
    // 清理已经迁空的旧目录壳
    for empty in ["versions", "assets", ""] {
        let p = if empty.is_empty() {
            legacy.clone()
        } else {
            legacy.join(empty)
        };
        let _ = std::fs::remove_dir(&p);
    }
    if moved > 0 {
        #[cfg(not(test))]
        crate::eventlog::event(
            "SUNRISE",
            &format!(
                "已将旧版 sunrise/minecraft 中的 {} 项 26.3 资产无损迁移至共享游戏仓库 {}",
                moved,
                shared.display()
            ),
        );
    }
    moved
}

pub fn version_dir() -> PathBuf {
    store_dir().join("versions").join(VANILLA_VERSION)
}

pub fn version_json_path() -> PathBuf {
    version_dir().join(format!("{VANILLA_VERSION}.json"))
}

pub fn client_jar_path() -> PathBuf {
    version_dir().join(format!("{VANILLA_VERSION}.jar"))
}

pub fn server_jar_path() -> PathBuf {
    dir()
        .join("server-jars")
        .join(format!("{VANILLA_VERSION}.jar"))
}

pub fn assets_dir() -> PathBuf {
    store_dir().join("assets")
}

pub fn asset_index_path(id: &str) -> PathBuf {
    assets_dir().join("indexes").join(format!("{id}.json"))
}

pub fn libraries_dir() -> PathBuf {
    store_dir().join("libraries")
}

/// 修补产物（--output 默认值）：`<root>/.local/sunrise-client/26.3/`。
pub fn resources_dir() -> PathBuf {
    dir().join(".local/sunrise-client").join(VANILLA_VERSION)
}

/// 修补完整性的 stamp 文件（含上游 OUTPUT_VERSION）。
pub fn prepare_stamp_path() -> PathBuf {
    resources_dir().join("sunrise-prepare.json")
}

/// 游戏资源清单（修补完成的标志文件）。
pub fn resources_manifest_path() -> PathBuf {
    resources_dir().join("sunrise-resources.json")
}

/// Mojang JDK 安装目录（exporter JVM 用，桌面/CI）。
pub fn java_runtime_dir() -> PathBuf {
    dir().join("java").join(JAVA_COMPONENT)
}

/// 注：为遵守 Mojang EULA / Usage Guidelines，已移除预修补 Mojang 资产包
/// （`sunrise-prepared-26.3.tar.xz`）的在线分发链路；所有游戏资源均由用户设备
/// 从 Mojang 官方端点直连下载并在本地完成 prepare（或由用户自行本地导入）。

/// Rust 26.3 双引擎核心选项：同时支持 Horizon（深度整合版，默认）与 Sunrise（原版经典）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Rust26Engine {
    #[default]
    Horizon,
    Sunrise,
}

impl Rust26Engine {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Horizon => "horizon",
            Self::Sunrise => "sunrise",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Horizon => "Horizon 26.3",
            Self::Sunrise => "Sunrise 26.3",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "sunrise" | "classic" => Self::Sunrise,
            _ => Self::Horizon,
        }
    }

    pub fn android_subdir(self) -> &'static str {
        match self {
            Self::Horizon => "sunrise-engine",
            Self::Sunrise => "sunrise-engine-classic",
        }
    }

    pub fn ios_subdir(self) -> &'static str {
        match self {
            Self::Horizon => "engine",
            Self::Sunrise => "engine-classic",
        }
    }
}

const ENGINE_CHOICE_FILE: &str = "engine-choice.txt";

/// 读取当前选中的 Rust 26.3 引擎核心（默认 Horizon）。
pub fn active_engine() -> Rust26Engine {
    let p = dir().join(ENGINE_CHOICE_FILE);
    std::fs::read_to_string(&p)
        .map(|s| Rust26Engine::parse(&s))
        .unwrap_or_default()
}

/// 持久化选中的 Rust 26.3 引擎核心。
pub fn set_active_engine(engine: Rust26Engine) -> Result<Rust26Engine> {
    let root = dir();
    std::fs::create_dir_all(&root)?;
    std::fs::write(root.join(ENGINE_CHOICE_FILE), engine.as_str())?;
    Ok(engine)
}

/// Android Horizon 26.3 原生引擎包（libsunrise_native.so + libsunrise_prepare.so + libsunrise_kit.tar.xz + horizon-wasm-std/）。
pub const ANDROID_ENGINE_URL: &str = "https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/download/runtime-assets/sunrise-android-arm64.zip";
/// Android Sunrise 26.3 经典引擎包。
pub const ANDROID_SUNRISE_CLASSIC_URL: &str = "https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/download/runtime-assets/sunrise-classic-android-arm64.zip";

/// Android 下载态指定引擎目录（位于应用内部私有 filesDir/<subdir>，允许 dlopen/exec）。
pub fn android_engine_dir_for(engine: Rust26Engine) -> Option<PathBuf> {
    crate::paths::internal_files_root().map(|p| p.join(engine.android_subdir()))
}

/// Android 下载态当前选中引擎目录。
pub fn android_engine_dir() -> Option<PathBuf> {
    android_engine_dir_for(active_engine())
}

/// Android Horizon 动态引擎版本戳。
pub const ANDROID_ENGINE_VERSION: &str = "2026.12.31-horizon-26.3-debrand-input";
/// Android Sunrise 经典动态引擎版本戳。
pub const ANDROID_SUNRISE_CLASSIC_VERSION: &str = "2026.12.31-sunrise-26.3-extras";
const ANDROID_ENGINE_VERSION_FILE: &str = "engine-version.txt";

fn android_engine_up_to_date_for(dir: &Path, engine: Rust26Engine) -> bool {
    if !dir.join("libsunrise_native.so").is_file() {
        return false;
    }
    let expected = match engine {
        Rust26Engine::Horizon => {
            if !dir.join("horizon-wasm-std").join("manifest.json").is_file() {
                return false;
            }
            ANDROID_ENGINE_VERSION
        }
        Rust26Engine::Sunrise => {
            if !dir.join("sunrise-wasm-std.wasm").is_file() {
                return false;
            }
            ANDROID_SUNRISE_CLASSIC_VERSION
        }
    };
    match std::fs::read_to_string(dir.join(ANDROID_ENGINE_VERSION_FILE)) {
        Ok(v) => v.trim() == expected,
        Err(_) => false,
    }
}

/// 判断 Android 当前选中的 Rust 26.3 原生引擎是否已就绪。
pub fn android_engine_installed() -> bool {
    let engine = active_engine();
    if engine == Rust26Engine::Horizon {
        if let Some(lib_dir) = crate::paths::native_lib_dir() {
            if lib_dir.join("libsunrise_native.so").is_file() {
                return true;
            }
        }
    }
    if let Some(eng_dir) = android_engine_dir_for(engine) {
        if android_engine_up_to_date_for(&eng_dir, engine) {
            return true;
        }
    }
    false
}

fn fmt_mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
}

/// 确保指定 Android 原生引擎已就绪：按需从 runtime-assets 在线下载解压（带实时进度与任务中心上报）。
pub async fn ensure_android_engine_for_with_progress<F>(
    client: &reqwest::Client,
    engine: Rust26Engine,
    mut on_progress: F,
) -> Result<PathBuf>
where
    F: FnMut(u64, Option<u64>),
{
    if engine == Rust26Engine::Horizon {
        if let Some(lib_dir) = crate::paths::native_lib_dir() {
            if lib_dir.join("libsunrise_native.so").is_file() {
                return Ok(lib_dir);
            }
        }
    }
    let dst = android_engine_dir_for(engine).ok_or_else(|| {
        Error::Other("sunrise: 未注入 internal_files_root，无法定位引擎下载目录".into())
    })?;
    if android_engine_up_to_date_for(&dst, engine) {
        return Ok(dst);
    }
    std::fs::create_dir_all(&dst)?;
    let (url, stamp, label) = match engine {
        Rust26Engine::Horizon => (ANDROID_ENGINE_URL, ANDROID_ENGINE_VERSION, "Horizon 26.3"),
        Rust26Engine::Sunrise => (ANDROID_SUNRISE_CLASSIC_URL, ANDROID_SUNRISE_CLASSIC_VERSION, "Sunrise 26.3"),
    };
    let task_id = "rustmc-engine-android";
    let tasks = crate::game::TaskSystem::global();
    tasks.begin(task_id, "runtime", &format!("下载 {label} Android 引擎"));
    let mut last_emit = std::time::Instant::now() - std::time::Duration::from_secs(1);
    let bytes = match crate::mirror::get_bytes_with_progress(client, url, |done, total| {
        on_progress(done, total);
        let finished = total.map(|t| done >= t).unwrap_or(false);
        if finished || last_emit.elapsed() >= std::time::Duration::from_millis(180) {
            last_emit = std::time::Instant::now();
            let (pct, stage) = match total {
                Some(t) if t > 0 => (
                    (done as f64 / t as f64 * 90.0).min(90.0),
                    format!("下载 {label} 引擎 {} / {}", fmt_mb(done), fmt_mb(t)),
                ),
                _ => (10.0, format!("下载 {label} 引擎 {}", fmt_mb(done))),
            };
            tasks.update(task_id, &stage, pct);
        }
    })
    .await
    {
        Ok(b) => b,
        Err(e) => {
            tasks.fail(task_id, &e.to_string());
            return Err(e);
        }
    };
    tasks.update(task_id, &format!("解压 {label} Android 引擎…"), 95.0);
    if let Err(e) = extract_android_engine_zip(&bytes, &dst) {
        tasks.fail(task_id, &e.to_string());
        return Err(e);
    }
    std::fs::write(dst.join(ANDROID_ENGINE_VERSION_FILE), stamp)?;
    tasks.finish(task_id, &format!("{label} Android 引擎已就绪"));
    crate::eventlog::event(
        "INST",
        &format!("{label} Android 引擎已下载并解压至 {}", dst.display()),
    );
    Ok(dst)
}

/// 确保当前选中 Android 原生引擎已就绪。
pub async fn ensure_android_engine_with_progress<F>(
    client: &reqwest::Client,
    on_progress: F,
) -> Result<PathBuf>
where
    F: FnMut(u64, Option<u64>),
{
    ensure_android_engine_for_with_progress(client, active_engine(), on_progress).await
}

/// 确保 Android Sunrise 原生引擎已就绪：优先复用随包内置，否则从 runtime-assets 在线下载解压。
pub async fn ensure_android_engine(client: &reqwest::Client) -> Result<PathBuf> {
    ensure_android_engine_with_progress(client, |_, _| {}).await
}

/// iOS Sunrise 26.3 原生引擎包（libsunrise_embed.dylib）。
/// 从 IPA 中剥离，首次点击启动时由 runtime-assets 预发行版在线下载到 `<game_root>/sunrise/engine`。
pub const IOS_ENGINE_URL: &str = "https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/download/runtime-assets/sunrise-ios-arm64.zip";
/// iOS Sunrise 26.3 经典原生引擎包。
pub const IOS_SUNRISE_CLASSIC_URL: &str = "https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/download/runtime-assets/sunrise-classic-ios-arm64.zip";

/// Sunrise 26.3 纯派生结构表包（QZT1 格式，由官方 sunrise-prepare 在 CI 产出，
/// 严格剥离全部 Mojang 版权素材，仅含方块/碰撞/注册表等派生元数据，供 iOS/Android
/// 无 JIT 纯 C++17 引擎与用户设备本地下载的 client.jar + assets 合并装配）。
pub const TABLES_BUNDLE_URL: &str = "https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/download/runtime-assets/sunrise-tables-26.3.qzt";
/// XZ 压缩后的纯派生结构表包（118 MB → ~1.6 MB，下载后流式解压为本地 QZT1）。
pub const TABLES_BUNDLE_XZ_URL: &str = "https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/download/runtime-assets/sunrise-tables-26.3.qzt.xz";

/// 设备本地缓存的 Quartz QZT1 派生表包路径。
pub fn tables_bundle_path() -> PathBuf {
    dir().join("tables").join(format!("sunrise-tables-{VANILLA_VERSION}.qzt"))
}

fn is_valid_qzt_header(head: &[u8]) -> bool {
    head.len() >= 16 && (&head[..4] == b"QZT1" || &head[..6] == b"HZR3v1")
}

fn has_valid_qzt_file(path: &Path) -> bool {
    use std::io::Read;
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    let mut head = [0u8; 16];
    f.read_exact(&mut head).is_ok() && is_valid_qzt_header(&head)
}

fn decompress_qzt_xz_to_file(xz_bytes: &[u8], dst_part: &Path) -> Result<()> {
    use std::io::{Cursor, Read, Write};
    let mut dec = liblzma::read::XzDecoder::new(Cursor::new(xz_bytes));
    let mut head = [0u8; 16];
    dec.read_exact(&mut head).map_err(|e| {
        Error::Other(format!("sunrise: 解压派生表包头部失败：{e}"))
    })?;
    if !is_valid_qzt_header(&head) {
        return Err(Error::Other(
            "sunrise: 解压后的派生表包魔数无效（期望 QZT1），请检查 runtime-assets 发布状态".into(),
        ));
    }
    let mut out = std::fs::File::create(dst_part)?;
    out.write_all(&head)?;
    std::io::copy(&mut dec, &mut out).map_err(|e| {
        Error::Other(format!("sunrise: 流式解压派生表包失败：{e}"))
    })?;
    out.flush()?;
    Ok(())
}

/// 确保派生结构表包已缓存到本地（优先下载 XZ 压缩包并流式解压，失败时回退未压缩 QZT1；带实时进度与任务中心上报）。
pub async fn ensure_tables_bundle_with_progress<F>(
    client: &reqwest::Client,
    mut on_progress: F,
) -> Result<PathBuf>
where
    F: FnMut(u64, Option<u64>),
{
    let dst = tables_bundle_path();
    if dst.is_file() && has_valid_qzt_file(&dst) {
        return Ok(dst);
    }
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = dst.with_extension("qzt.part");
    let task_id = "rustmc-tables-26-3";
    let tasks = crate::game::TaskSystem::global();
    tasks.begin(task_id, "runtime", "下载 Rust 26.3 派生结构表（QZT1）");
    let mut last_emit = std::time::Instant::now() - std::time::Duration::from_secs(1);

    match crate::mirror::get_bytes_with_progress(client, TABLES_BUNDLE_XZ_URL, |done, total| {
        on_progress(done, total);
        let finished = total.map(|t| done >= t).unwrap_or(false);
        if finished || last_emit.elapsed() >= std::time::Duration::from_millis(150) {
            last_emit = std::time::Instant::now();
            let (pct, stage) = match total {
                Some(t) if t > 0 => (
                    (done as f64 / t as f64 * 85.0).min(85.0),
                    format!("下载压缩表包 {} / {}", fmt_mb(done), fmt_mb(t)),
                ),
                _ => (10.0, format!("下载压缩表包 {}", fmt_mb(done))),
            };
            tasks.update(task_id, &stage, pct);
        }
    })
    .await
    {
        Ok(xz_bytes) => {
            tasks.update(task_id, "流式解压派生结构表…", 92.0);
            let tmp_clone = tmp.clone();
            let res = tokio::task::spawn_blocking(move || {
                decompress_qzt_xz_to_file(&xz_bytes, &tmp_clone)
            })
            .await
            .map_err(|e| Error::Other(format!("sunrise: 解压任务异常：{e}")))?;
            if let Ok(()) = res {
                std::fs::rename(&tmp, &dst)?;
                tasks.finish(task_id, "派生结构表已就绪");
                return Ok(dst);
            }
            let _ = std::fs::remove_file(&tmp);
            eprintln!("[sunrise] WARN: XZ 派生表包解压失败，回退未压缩 QZT1 下载: {:?}", res.err());
        }
        Err(e) => {
            eprintln!("[sunrise] WARN: XZ 派生表包下载失败，回退未压缩 QZT1 下载: {e}");
        }
    }

    last_emit = std::time::Instant::now() - std::time::Duration::from_secs(1);
    let bytes = match crate::mirror::get_bytes_with_progress(client, TABLES_BUNDLE_URL, |done, total| {
        on_progress(done, total);
        let finished = total.map(|t| done >= t).unwrap_or(false);
        if finished || last_emit.elapsed() >= std::time::Duration::from_millis(180) {
            last_emit = std::time::Instant::now();
            let (pct, stage) = match total {
                Some(t) if t > 0 => (
                    (done as f64 / t as f64 * 95.0).min(95.0),
                    format!("下载未压缩表包 {} / {}", fmt_mb(done), fmt_mb(t)),
                ),
                _ => (15.0, format!("下载未压缩表包 {}", fmt_mb(done))),
            };
            tasks.update(task_id, &stage, pct);
        }
    })
    .await
    {
        Ok(b) => b,
        Err(e) => {
            tasks.fail(task_id, &e.to_string());
            return Err(e);
        }
    };
    if !is_valid_qzt_header(&bytes) {
        let err = "sunrise: 下载的派生表包魔数无效（期望 QZT1），请检查 runtime-assets 发布状态";
        tasks.fail(task_id, err);
        return Err(Error::Other(err.into()));
    }
    std::fs::write(&tmp, &bytes)?;
    std::fs::rename(&tmp, &dst)?;
    tasks.finish(task_id, "派生结构表已就绪");
    Ok(dst)
}

/// 确保派生结构表包已缓存到本地（优先下载 XZ 压缩包 ~1.6 MB 并流式解压，失败时回退未压缩 QZT1）。
pub async fn ensure_tables_bundle(client: &reqwest::Client) -> Result<PathBuf> {
    ensure_tables_bundle_with_progress(client, |_, _| {}).await
}

/// iOS Sunrise 动态引擎版本戳：升级引擎 ABI 或 gameplay-facts 契约时递增，
/// 使设备上缓存的旧版 `libsunrise_embed.dylib` 自动重新下载。
pub const IOS_ENGINE_VERSION: &str = "2026.12.31-horizon-26.3-debrand-input";
pub const IOS_SUNRISE_CLASSIC_VERSION: &str = "2026.12.31-sunrise-26.3-extras";

const IOS_ENGINE_VERSION_FILE: &str = "engine-version.txt";

/// Sunrise `mod-content` 缓存契约版本戳：当 `gameplay-facts.json` schema 变更（例如
/// 新增 `sound type identity` 字段）时递增，自动清理旧缓存以避免启动报契约错误，
/// 无需重新下载 `libsunrise_embed.dylib`。
const IOS_MOD_CONTENT_CACHE_VERSION: &str = "2026.12.30-nclr-horizon-26.3";
const IOS_MOD_CONTENT_CACHE_VERSION_FILE: &str = ".quartz-mod-content-version";

/// 若 `<home>/.horizon-cache/mod-content` 存在且版本戳过期（或缺失），删除之以便
/// Sunrise 启动时重新生成与当前引擎 ABI 匹配的 `gameplay-facts.json`。
fn clear_stale_mod_content_cache(home: &Path, force: bool) -> bool {
    let cache_root = home.join(".horizon-cache");
    let mod_content = cache_root.join("mod-content");
    let stamp = cache_root.join(IOS_MOD_CONTENT_CACHE_VERSION_FILE);
    let up_to_date = std::fs::read_to_string(&stamp)
        .map(|v| v.trim() == IOS_MOD_CONTENT_CACHE_VERSION)
        .unwrap_or(false);
    if !force && up_to_date {
        return false;
    }
    let mut cleared = false;
    if mod_content.exists() {
        let _ = std::fs::remove_dir_all(&mod_content);
        cleared = true;
    }
    let _ = std::fs::create_dir_all(&cache_root);
    let _ = std::fs::write(&stamp, IOS_MOD_CONTENT_CACHE_VERSION);
    if cleared {
        crate::eventlog::event(
            "INST",
            &format!(
                "已清理过期 Sunrise mod-content 缓存（{}），下次启动将按新契约重建 gameplay-facts.json",
                mod_content.display()
            ),
        );
    }
    cleared
}

/// iOS 下载态指定引擎目录（`<game_root>/sunrise/engine` 或 `engine-classic`）。
pub fn ios_engine_dir_for(engine: Rust26Engine) -> PathBuf {
    dir().join(engine.ios_subdir())
}

/// iOS 下载态当前选中引擎目录。
pub fn ios_engine_dir() -> PathBuf {
    ios_engine_dir_for(active_engine())
}

fn ios_engine_up_to_date_for(dir: &Path, engine: Rust26Engine) -> bool {
    if !dir.join("libsunrise_embed.dylib").is_file()
        || !dir.join("sunrise-wasm-std.wasm").is_file()
        || !dir.join("horizon-wasm-std.wasm").is_file()
    {
        return false;
    }
    let expected = match engine {
        Rust26Engine::Horizon => {
            if !dir.join("horizon-wasm-std").join("manifest.json").is_file() {
                return false;
            }
            IOS_ENGINE_VERSION
        }
        Rust26Engine::Sunrise => IOS_SUNRISE_CLASSIC_VERSION,
    };
    match std::fs::read_to_string(dir.join(IOS_ENGINE_VERSION_FILE)) {
        Ok(v) => v.trim() == expected,
        Err(_) => false,
    }
}

#[cfg(test)]
fn ios_engine_up_to_date(dir: &Path) -> bool {
    ios_engine_up_to_date_for(dir, Rust26Engine::Horizon)
}

/// 判断 iOS 当前选中的 Rust 26.3 动态引擎是否已下载且为当前版本。
pub fn ios_engine_installed() -> bool {
    let engine = active_engine();
    ios_engine_up_to_date_for(&ios_engine_dir_for(engine), engine)
}

/// 确保指定 iOS 动态引擎已下载解压（带实时进度与任务中心上报）。
pub async fn ensure_ios_engine_for_with_progress<F>(
    client: &reqwest::Client,
    engine: Rust26Engine,
    mut on_progress: F,
) -> Result<PathBuf>
where
    F: FnMut(u64, Option<u64>),
{
    let dst = ios_engine_dir_for(engine);
    let home = dir().join("home");
    if ios_engine_up_to_date_for(&dst, engine) {
        let _ = clear_stale_mod_content_cache(&home, false);
        return Ok(dst);
    }
    std::fs::create_dir_all(&dst)?;
    let (url, stamp, label) = match engine {
        Rust26Engine::Horizon => (IOS_ENGINE_URL, IOS_ENGINE_VERSION, "Horizon 26.3"),
        Rust26Engine::Sunrise => (IOS_SUNRISE_CLASSIC_URL, IOS_SUNRISE_CLASSIC_VERSION, "Sunrise 26.3"),
    };
    let task_id = "rustmc-engine-ios";
    let tasks = crate::game::TaskSystem::global();
    tasks.begin(task_id, "runtime", &format!("下载 {label} iOS 引擎"));
    let mut last_emit = std::time::Instant::now() - std::time::Duration::from_secs(1);
    let bytes = match crate::mirror::get_bytes_with_progress(client, url, |done, total| {
        on_progress(done, total);
        let finished = total.map(|t| done >= t).unwrap_or(false);
        if finished || last_emit.elapsed() >= std::time::Duration::from_millis(180) {
            last_emit = std::time::Instant::now();
            let (pct, stage) = match total {
                Some(t) if t > 0 => (
                    (done as f64 / t as f64 * 90.0).min(90.0),
                    format!("下载 {label} 引擎 {} / {}", fmt_mb(done), fmt_mb(t)),
                ),
                _ => (10.0, format!("下载 {label} 引擎 {}", fmt_mb(done))),
            };
            tasks.update(task_id, &stage, pct);
        }
    })
    .await
    {
        Ok(b) => b,
        Err(e) => {
            tasks.fail(task_id, &e.to_string());
            return Err(e);
        }
    };
    tasks.update(task_id, &format!("解压 {label} iOS 引擎…"), 95.0);
    if let Err(e) = extract_ios_engine_zip(&bytes, &dst) {
        tasks.fail(task_id, &e.to_string());
        return Err(e);
    }
    std::fs::write(dst.join(IOS_ENGINE_VERSION_FILE), stamp)?;
    let _ = clear_stale_mod_content_cache(&home, true);
    tasks.finish(task_id, &format!("{label} iOS 引擎已就绪"));
    crate::eventlog::event(
        "INST",
        &format!(
            "{label} iOS 引擎（{stamp}）已下载并解压至 {}",
            dst.display()
        ),
    );
    Ok(dst)
}

/// 确保当前选中 iOS 动态引擎已下载解压。
pub async fn ensure_ios_engine_with_progress<F>(
    client: &reqwest::Client,
    on_progress: F,
) -> Result<PathBuf>
where
    F: FnMut(u64, Option<u64>),
{
    ensure_ios_engine_for_with_progress(client, active_engine(), on_progress).await
}

/// 确保 iOS Sunrise 动态引擎已下载解压至 `<game_root>/sunrise/engine/libsunrise_embed.dylib`。
/// 若设备上残留无版本戳或旧版本戳的 dylib，会自动重新下载最新引擎包覆盖。
pub async fn ensure_ios_engine(client: &reqwest::Client) -> Result<PathBuf> {
    ensure_ios_engine_with_progress(client, |_, _| {}).await
}

fn extract_ios_engine_zip(bytes: &[u8], dst: &Path) -> Result<()> {
    use std::io::Read as _;
    let cursor = std::io::Cursor::new(bytes);
    let mut archive = zip::ZipArchive::new(cursor)
        .map_err(|e| Error::Other(format!("Sunrise iOS 引擎压缩包损坏：{e}")))?;
    let mut got_dylib = false;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| Error::Other(format!("读取压缩包条目失败：{e}")))?;
        if entry.is_dir() {
            continue;
        }
        let entry_name = entry.name().replace('\\', "/");
        let Some(base) = Path::new(&entry_name)
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_string)
        else {
            continue;
        };
        let is_wasm_std_member = entry_name.starts_with("horizon-wasm-std/")
            && !base.is_empty()
            && !base.contains("..");
        if !is_wasm_std_member
            && !matches!(
                base.as_str(),
                "libsunrise_embed.dylib" | "sunrise-wasm-std.wasm" | "horizon-wasm-std.wasm"
            )
        {
            continue;
        }
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf)?;
        let out_path = if is_wasm_std_member {
            let sub = dst.join("horizon-wasm-std");
            std::fs::create_dir_all(&sub)?;
            sub.join(&base)
        } else {
            dst.join(&base)
        };
        let tmp_path = out_path
            .parent()
            .unwrap_or(dst)
            .join(format!(".{base}.tmp"));
        std::fs::write(&tmp_path, &buf)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let _ = std::fs::set_permissions(&tmp_path, std::fs::Permissions::from_mode(0o755));
        }
        std::fs::rename(&tmp_path, &out_path)?;
        if base == "libsunrise_embed.dylib" {
            got_dylib = true;
        }
    }
    if !got_dylib {
        return Err(Error::Other(
            "Sunrise iOS 引擎包中缺少 libsunrise_embed.dylib".into(),
        ));
    }
    Ok(())
}

fn extract_android_engine_zip(bytes: &[u8], dst: &Path) -> Result<()> {
    use std::io::Read as _;
    let cursor = std::io::Cursor::new(bytes);
    let mut archive = zip::ZipArchive::new(cursor)
        .map_err(|e| Error::Other(format!("Sunrise 引擎压缩包损坏：{e}")))?;
    let mut got_native = false;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| Error::Other(format!("读取压缩包条目失败：{e}")))?;
        if entry.is_dir() {
            continue;
        }
        let entry_name = entry.name().replace('\\', "/");
        let Some(base) = Path::new(&entry_name)
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_string)
        else {
            continue;
        };
        let is_wasm_std_member = entry_name.starts_with("horizon-wasm-std/")
            && !base.is_empty()
            && !base.contains("..");
        if !is_wasm_std_member
            && !matches!(
                base.as_str(),
                "libsunrise_native.so"
                    | "libsunrise_prepare.so"
                    | "libsunrise_kit.tar.xz"
                    | "sunrise-wasm-std.wasm"
                    | "horizon-wasm-std.wasm"
            )
        {
            continue;
        }
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf)?;
        let out_path = if is_wasm_std_member {
            let sub = dst.join("horizon-wasm-std");
            std::fs::create_dir_all(&sub)?;
            sub.join(&base)
        } else {
            dst.join(&base)
        };
        let tmp_path = out_path
            .parent()
            .unwrap_or(dst)
            .join(format!(".{base}.tmp"));
        std::fs::write(&tmp_path, &buf)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let _ = std::fs::set_permissions(&tmp_path, std::fs::Permissions::from_mode(0o755));
        }
        std::fs::rename(&tmp_path, &out_path)?;
        if base == "libsunrise_native.so" {
            got_native = true;
        }
    }
    if !got_native {
        return Err(Error::Other(
            "Sunrise 引擎包中缺少 libsunrise_native.so".into(),
        ));
    }
    Ok(())
}

/// sunrise-prepare / sunrise-game 二进制的搜索目录。
pub fn bin_dir() -> PathBuf {
    dir().join("bin")
}

/// 文件夹导入的固定落位目录（用户经文件 App / adb 把桌面修补产物放进来）：
/// `<game_root>/sunrise-import/`。
pub fn import_dir() -> PathBuf {
    dir().join("import")
}

/// 导入桌面/CI 修补产物到 `<game_root>/sunrise/.local/sunrise-client/26.3`。
///
/// 2026-12-07 起 Android 可在设备端直接修补（Termux openjdk-25 + APK 内置
/// sunrise-prepare，见 [`ensure_prepare_kit`]）；本函数仍是 iOS（沙盒禁 exec）
/// 与「不想下载 JDK」场景的备选：桌面端修补完成后把
/// `<game_root>/sunrise/.local/sunrise-client/` 目录同步到设备
/// `sunrise/import/sunrise-client/`（文件 App / adb push），本函数将其递归
/// 并入正式目录，校验 `sunrise-resources.json` 清单与 stamp 齐备后置位
/// status()。已存在的目标文件跳过不覆盖（重传只补缺口）。
pub fn import_prepared(source: &std::path::Path) -> std::result::Result<ImportReport, String> {
    use std::path::PathBuf;
    // 候选源：<source>/26.3、<source>/sunrise-client/26.3、<source> 本身。
    let candidates = [
        source.join(VANILLA_VERSION),
        source.join("sunrise-client").join(VANILLA_VERSION),
        source.to_path_buf(),
    ];
    let src = candidates
        .iter()
        .find(|c| {
            c.join("horizon-resources.json").is_file() || c.join("sunrise-resources.json").is_file()
        })
        .ok_or_else(|| {
            format!(
                "导入目录中找不到 horizon-resources.json / sunrise-resources.json（查找过 {} 的 26.3 / sunrise-client/26.3 / 本身）",
                source.display()
            )
        })?;
    let stamp_ok =
        src.join("horizon-prepare.json").is_file() || src.join("sunrise-prepare.json").is_file();
    let dest = resources_dir();
    std::fs::create_dir_all(&dest).map_err(|e| format!("创建目标目录失败：{e}"))?;
    let mut files = 0u64;
    let mut skipped = 0u64;
    let mut stack = vec![src.to_path_buf()];
    while let Some(from) = stack.pop() {
        let entries =
            std::fs::read_dir(&from).map_err(|e| format!("读目录 {} 失败：{e}", from.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("遍历目录失败：{e}"))?;
            let path = entry.path();
            let rel = path
                .strip_prefix(src)
                .map_err(|e| format!("相对路径解析失败：{e}"))?;
            let to = dest.join(rel);
            if path.is_dir() {
                std::fs::create_dir_all(&to)
                    .map_err(|e| format!("创建目录 {} 失败：{e}", to.display()))?;
                stack.push(path);
            } else if to.is_file() {
                skipped += 1;
            } else {
                if let Some(parent) = to.parent() {
                    std::fs::create_dir_all(parent)
                        .map_err(|e| format!("创建目录 {} 失败：{e}", parent.display()))?;
                }
                std::fs::copy(&path, &to)
                    .map_err(|e| format!("复制 {} 失败：{e}", path.display()))?;
                files += 1;
            }
        }
    }
    let imported = PathBuf::from("imported");
    Ok(ImportReport {
        source: src.display().to_string(),
        dest: dest.display().to_string(),
        files_copied: files,
        files_skipped: skipped,
        stamp_present: stamp_ok,
        _imported_marker: imported,
    })
}

/// 设备端纯 C++17 无 JIT 全量装配（Quartz 自研 `native/hzr-cpp`，零第三方 NCLR 代码）：
/// 1) 校验本地已缓存的 Quartz `QZT1` 派生结构表包（由官方 `sunrise-prepare` 产出，不含任何 Mojang 版权素材）；
/// 2) 全部在原生 C++17 引擎内完成：SHA-256 拆包校验、用户设备官方 `client.jar` 与 `assets/objects`
///    SHA-1 解包提取、worldgen 19 包合成、完整性校验、原子目录切换以及 Sunrise 26.3 清单与流体补丁
///    （无需 JDK、无需 `exec`、零 JIT，iOS/Android/桌面通用）。
pub fn prepare_device_no_jit<F: Fn(usize, usize)>(on_progress: F) -> Result<()> {
    let bundle = tables_bundle_path();
    if !bundle.is_file() {
        return Err(Error::Other(format!(
            "sunrise: 找不到本地派生表包（{}），请先完成派生表下载或导入",
            bundle.display()
        )));
    }
    on_progress(0, 3);
    let _stats = prepare_from_hzr3_bundle_cpp(&bundle)?;
    on_progress(3, 3);
    Ok(())
}

/// 纯 C++17 端到端 HZR3 资源包装配入口（iOS / Android 通用）：
/// 当设备已有预打包 `ship.hzr3` 时，解包、SHA-256 校验、NBT 恢复、JAR/资产库提取、
/// 派生表重建、完整性校验与原子切换 100% 在原生 C++17 引擎内完成。
pub fn prepare_from_hzr3_bundle_cpp(bundle_hzr3: &Path) -> Result<crate::hzr_cpp::AssembledStats> {
    let _ = migrate_legacy_store_if_needed();
    let client_jar = client_jar_path();
    if !client_jar.is_file() {
        return Err(Error::Other(format!(
            "sunrise: 找不到官方 client.jar（{}），请先完成官方资产下载",
            client_jar.display()
        )));
    }
    let assets_root = assets_dir();
    let objects_dir = assets_root.join("objects");
    let index_path = resolve_asset_index_path(&assets_root)?;
    let out = resources_dir();
    let stats = crate::hzr_cpp::assemble_bundle_clean(
        bundle_hzr3,
        &client_jar,
        &index_path,
        &objects_dir,
        &out,
    )
    .map_err(|e| Error::Other(format!("C++ HZR3 装配失败：{e}")))?;
    crate::hzr_cpp::write_sunrise_manifests_and_compat(&out, VANILLA_VERSION)
        .map_err(|e| Error::Other(format!("C++ 写入 Sunrise 清单失败：{e}")))?;
    let _ = ensure_prepared_compat(&out)?;
    Ok(stats)
}

/// Vanilla 26.3 流体状态定义表，与上游 `VanillaBlockBehaviourExporter.java` 及
/// `sunrise_world::fluid_definitions::load` 校验规则完全一致。
pub fn vanilla_fluid_state_definitions() -> serde_json::Value {
    serde_json::json!({
        "minecraft:empty": {
            "properties": {},
            "default": { "id": "minecraft:empty" }
        },
        "minecraft:flowing_water": {
            "properties": {
                "falling": ["true", "false"],
                "level": ["1", "2", "3", "4", "5", "6", "7", "8"]
            },
            "default": {
                "id": "minecraft:flowing_water",
                "properties": { "falling": "false", "level": "1" }
            }
        },
        "minecraft:water": {
            "properties": {
                "falling": ["true", "false"]
            },
            "default": {
                "id": "minecraft:water",
                "properties": { "falling": "false" }
            }
        },
        "minecraft:flowing_lava": {
            "properties": {
                "falling": ["true", "false"],
                "level": ["1", "2", "3", "4", "5", "6", "7", "8"]
            },
            "default": {
                "id": "minecraft:flowing_lava",
                "properties": { "falling": "false", "level": "1" }
            }
        },
        "minecraft:lava": {
            "properties": {
                "falling": ["true", "false"]
            },
            "default": {
                "id": "minecraft:lava",
                "properties": { "falling": "false" }
            }
        }
    })
}

/// 检查已修补资源目录中的 `block-behaviours.json`，若缺少 `fluid_state_definitions`
///（旧版 `hzr-device` 导出产物在升级 Sunrise 26.3 引擎后会触发
/// `fluid_state_definitions Missing: re-run sunrise-prepare`），原地补齐并写回。
/// 返回 `Ok(true)` 表示已补齐，`Ok(false)` 表示已存在或文件尚不存在。
pub fn ensure_fluid_state_definitions(resources_root: &Path) -> Result<bool> {
    let path = resources_root.join("block-behaviours.json");
    if !path.is_file() {
        return Ok(false);
    }
    let raw = std::fs::read_to_string(&path)?;
    // 快速路径：已经包含 fluid_state_definitions 时避免整份 10MB JSON 反序列化
    if raw.contains("\"fluid_state_definitions\"") {
        return Ok(false);
    }
    let mut doc: serde_json::Value = serde_json::from_str(&raw)
        .map_err(|e| Error::Other(format!("解析 block-behaviours.json 失败：{e}")))?;
    let Some(obj) = doc.as_object_mut() else {
        return Ok(false);
    };
    if obj.contains_key("fluid_state_definitions") {
        return Ok(false);
    }
    obj.insert(
        "fluid_state_definitions".to_string(),
        vanilla_fluid_state_definitions(),
    );
    let tmp = path.with_extension("json.tmp");
    let bytes = serde_json::to_vec(&doc).map_err(|e| Error::Other(e.to_string()))?;
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, &path)?;
    Ok(true)
}

/// 将旧版 `creative-inventory.json`（schema 3，`tabs[].items`）原地升级为
/// Sunrise 26.3 `sunrise-items::creative_catalog::Catalog` 要求的 schema 4
///（`tabs[].build` + `operator_build` + `item_features` + `potion_features`）。
pub fn ensure_creative_inventory_schema4(resources_root: &Path) -> Result<bool> {
    let path = resources_root.join("creative-inventory.json");
    if !path.is_file() {
        return Ok(false);
    }
    let raw = std::fs::read_to_string(&path)?;
    let mut doc: serde_json::Value = serde_json::from_str(&raw)
        .map_err(|e| Error::Other(format!("解析 creative-inventory.json 失败：{e}")))?;
    let Some(obj) = doc.as_object_mut() else {
        return Ok(false);
    };
    let tab_needs_items_backfill = |t: &serde_json::Value| -> bool {
        let has_build_items = t
            .get("operator_build")
            .or_else(|| t.get("build"))
            .and_then(|v| v.as_array())
            .is_some_and(|a| !a.is_empty());
        let has_legacy_items = t
            .get("items")
            .and_then(|v| v.as_array())
            .is_some_and(|a| !a.is_empty());
        has_build_items && !has_legacy_items
    };
    let already_v4 = obj.get("schema").and_then(|v| v.as_u64()) == Some(4)
        && obj.contains_key("item_features")
        && obj.contains_key("potion_features")
        && obj.get("tabs").and_then(|t| t.as_array()).is_some_and(|tabs| {
            tabs.iter()
                .all(|t| t.get("build").is_some() && !tab_needs_items_backfill(t))
        });
    if already_v4 {
        return Ok(false);
    }

    let make_row = |raw_item: &str| -> serde_json::Value {
        let snbt = if raw_item.trim_start().starts_with('{') {
            raw_item.to_string()
        } else {
            format!("{{count:1,id:\"{raw_item}\"}}")
        };
        serde_json::json!({
            "visibility": "PARENT_AND_SEARCH_TABS",
            "kind": "stack",
            "snbt": snbt,
        })
    };

    if let Some(tabs) = obj.get_mut("tabs").and_then(|t| t.as_array_mut()) {
        for tab in tabs {
            let Some(tobj) = tab.as_object_mut() else {
                continue;
            };
            if tobj.contains_key("build") {
                // Horizon 26.3 客户端仍读取 schema 3 的 `items` / `permissions_only`；
                // 若此前升级到 schema 4 时被移除了 `items`，这里从 `operator_build` / `build` 无损回填，
                // 让 Sunrise 26.3 与 Horizon 26.3 共用同一份 creative-inventory.json 时原版分类都可见。
                let has_legacy_items = tobj
                    .get("items")
                    .and_then(|v| v.as_array())
                    .is_some_and(|a| !a.is_empty());
                if !has_legacy_items {
                    let src_rows = tobj
                        .get("operator_build")
                        .and_then(|v| v.as_array())
                        .filter(|a| !a.is_empty())
                        .or_else(|| tobj.get("build").and_then(|v| v.as_array()))
                        .cloned()
                        .unwrap_or_default();
                    if !src_rows.is_empty() {
                        let normal_snbts: std::collections::HashSet<String> = tobj
                            .get("build")
                            .and_then(|v| v.as_array())
                            .into_iter()
                            .flatten()
                            .filter_map(|r| r.get("snbt").and_then(|s| s.as_str()).map(str::to_string))
                            .collect();
                        let has_op = tobj
                            .get("operator_build")
                            .and_then(|v| v.as_array())
                            .is_some_and(|a| !a.is_empty());
                        let mut restored_items = Vec::with_capacity(src_rows.len());
                        let mut restored_perms = Vec::new();
                        for row in &src_rows {
                            if let Some(snbt) = row.get("snbt").and_then(|s| s.as_str()) {
                                let idx = restored_items.len();
                                restored_items.push(serde_json::Value::String(snbt.to_string()));
                                if has_op && !normal_snbts.contains(snbt) {
                                    restored_perms.push(serde_json::Value::from(idx as u64));
                                }
                            }
                        }
                        if !restored_items.is_empty() {
                            tobj.insert("items".to_string(), serde_json::Value::Array(restored_items));
                            if !restored_perms.is_empty() && !tobj.contains_key("permissions_only") {
                                tobj.insert(
                                    "permissions_only".to_string(),
                                    serde_json::Value::Array(restored_perms),
                                );
                            }
                        }
                    }
                }
                continue;
            }
            // 保留原始 `items` 与 `permissions_only`（不 remove），确保 Horizon 26.3 与 Sunrise 26.3 双引擎兼容。
            let items: Vec<String> = tobj
                .get("items")
                .and_then(|v| v.as_array().cloned())
                .unwrap_or_default()
                .into_iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect();
            let perm_set: std::collections::HashSet<usize> = tobj
                .get("permissions_only")
                .and_then(|v| v.as_array().cloned())
                .unwrap_or_default()
                .into_iter()
                .filter_map(|v| v.as_u64().map(|n| n as usize))
                .collect();
            let mut build_rows = Vec::new();
            let mut op_rows: Option<Vec<serde_json::Value>> = None;
            if perm_set.is_empty() {
                for item in &items {
                    build_rows.push(make_row(item));
                }
            } else {
                let mut all = Vec::with_capacity(items.len());
                for (i, item) in items.iter().enumerate() {
                    let row = make_row(item);
                    if !perm_set.contains(&i) {
                        build_rows.push(row.clone());
                    }
                    all.push(row);
                }
                op_rows = Some(all);
            }
            tobj.insert("build".to_string(), serde_json::Value::Array(build_rows));
            if let Some(op) = op_rows {
                tobj.insert("operator_build".to_string(), serde_json::Value::Array(op));
            }
        }
    }
    obj.insert("schema".to_string(), serde_json::Value::from(4));
    obj.entry("item_features".to_string())
        .or_insert_with(|| serde_json::json!({}));
    obj.entry("potion_features".to_string())
        .or_insert_with(|| serde_json::json!({}));

    let tmp = path.with_extension("json.tmp");
    let bytes = serde_json::to_vec(&doc).map_err(|e| Error::Other(e.to_string()))?;
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, &path)?;
    Ok(true)
}

/// 启动前一次性补齐旧版设备端导出的全部 Sunrise 26.3 资源兼容项。
/// 历史版本 `prepare_device_no_jit` 曾把 `assets/`（而非 `assets/objects/`）传给 `hzr-device`，
/// 导致索引资产（标题背景全景图 `panorama_0..5.png`、多语言、字体等）全部未命中，回落为
/// `client.jar` 里的 1×1 占位图。启动前检测到 `panorama_0.png` 缺失或为占位图（< 1 KB）时，
/// 直接从 `minecraft/assets/objects/` 按 `asset-index.json` 补齐。
fn ensure_indexed_assets_restored(resources_root: &Path) -> Result<bool> {
    let pano0 = resources_root
        .join("assets/minecraft/textures/gui/title/background/panorama_0.png");
    let pack_meta = resources_root.join("assets/pack.mcmeta");
    let zh_cn = resources_root.join("assets/minecraft/lang/zh_cn.json");
    let pano_missing = match std::fs::metadata(&pano0) {
        Ok(m) => m.len() < 1024,
        Err(_) => true,
    };
    let needs_restore = pano_missing || !pack_meta.is_file() || !zh_cn.is_file();
    if !needs_restore {
        return Ok(false);
    }
    let assets_root = assets_dir();
    let objects_dir = assets_root.join("objects");
    if !objects_dir.is_dir() {
        return Ok(false);
    }
    let index_path = {
        let local = resources_root.join("asset-index.json");
        if local.is_file() {
            local
        } else {
            match resolve_asset_index_path(&assets_root) {
                Ok(p) => p,
                Err(_) => return Ok(false),
            }
        }
    };
    let Ok(text) = std::fs::read_to_string(&index_path) else {
        return Ok(false);
    };
    let Ok(doc) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Ok(false);
    };
    let Some(objects) = doc.get("objects").and_then(|v| v.as_object()) else {
        return Ok(false);
    };
    let mut restored = 0usize;
    for (key, meta) in objects {
        let wanted = key == "pack.mcmeta"
            || key.starts_with("minecraft/textures/gui/title/background/")
            || key.starts_with("minecraft/lang/")
            || key.starts_with("minecraft/font/")
            || key.starts_with("minecraft/resourcepacks/");
        if !wanted {
            continue;
        }
        let Some(hash) = meta.get("hash").and_then(|v| v.as_str()) else {
            continue;
        };
        if hash.len() < 2 {
            continue;
        }
        let src = objects_dir.join(&hash[..2]).join(hash);
        if !src.is_file() {
            continue;
        }
        let dst = resources_root.join("assets").join(key);
        if let Some(parent) = dst.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if std::fs::copy(&src, &dst).is_ok() {
            restored += 1;
        }
    }
    Ok(restored > 0)
}

/// 兼容补丁：将 `<resources>/biome-parameters/*.json` 同步到
/// `<resources>/worldgen/biome_parameters/*.json`（对应官方 `sunrise-prepare::worldgen_tables`）。
/// 缺此目录会导致 `GeneratorData::load` 的 multi-noise `presets` 为空，创建世界时崩溃/失败。
fn ensure_worldgen_biome_parameters(resources_root: &Path) -> Result<bool> {
    let src_dir = resources_root.join("biome-parameters");
    if !src_dir.is_dir() {
        return Ok(false);
    }
    let dst_dir = resources_root.join("worldgen").join("biome_parameters");
    let mut copied = 0usize;
    let rd = std::fs::read_dir(&src_dir).map_err(|e| {
        Error::Other(format!(
            "sunrise: 读取 {} 失败：{e}",
            src_dir.display()
        ))
    })?;
    for entry in rd.flatten() {
        let src = entry.path();
        if !src.is_file() || src.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Some(name) = src.file_name() else {
            continue;
        };
        let dst = dst_dir.join(name);
        if dst.is_file() {
            continue;
        }
        std::fs::create_dir_all(&dst_dir).map_err(|e| {
            Error::Other(format!(
                "sunrise: 创建 {} 失败：{e}",
                dst_dir.display()
            ))
        })?;
        std::fs::copy(&src, &dst).map_err(|e| {
            Error::Other(format!(
                "sunrise: 复制 {} -> {} 失败：{e}",
                src.display(),
                dst.display()
            ))
        })?;
        copied += 1;
    }
    Ok(copied > 0)
}

fn infer_sound_type_identity(sound_tail: &[u8]) -> &'static str {
    let s = std::str::from_utf8(sound_tail).unwrap_or("");
    let break_pat = "\"break\":{\"id\":\"";
    let id = if let Some(pos) = s.find(break_pat) {
        let rest = &s[pos + break_pat.len()..];
        rest.split("\"").next().unwrap_or("")
    } else {
        ""
    };
    if id.contains("bamboo_wood") {
        "bamboo_wood"
    } else if id.contains("cherry_wood") {
        "cherry_wood"
    } else if id.contains("nether_wood") {
        "nether_wood"
    } else if id.contains(".stem.") || id.contains("_stem.") {
        "stem"
    } else if id.contains(".wood.") {
        "wood"
    } else {
        "other"
    }
}

/// 兼容补丁：为旧版 `<resources>/gameplay-facts.json` 中缺少 `sound.identity` 的方块状态
/// 原地流式补齐 `"identity":"<type>"`（低内存占用，适配 iOS 57MB 文件），
/// 避免新版 Sunrise 26.3 启动报 `block state 0 is missing its sound type identity`。
pub fn ensure_gameplay_facts_sound_identity(resources_root: &Path) -> Result<bool> {
    use std::io::{BufReader, BufWriter, Read as _, Write as _};

    let path = resources_root.join("gameplay-facts.json");
    if !path.is_file() {
        return Ok(false);
    }

    // 快速探测前 4 KiB：若首个 `"sound":{` 后已含 `"identity"`，直接跳过（<1ms）。
    {
        let mut f = std::fs::File::open(&path)?;
        let mut probe = vec![0u8; 4096];
        let n = f.read(&mut probe)?;
        let head = &probe[..n];
        const NEEDLE: &[u8] = b"\"sound\":{";
        if let Some(pos) = head.windows(NEEDLE.len()).position(|w| w == NEEDLE) {
            let after = &head[pos + NEEDLE.len()..head.len().min(pos + NEEDLE.len() + 120)];
            if after.windows(10).any(|w| w == b"\"identity\"") {
                return Ok(false);
            }
        } else {
            return Ok(false);
        }
    }

    let tmp = resources_root.join("gameplay-facts.json.tmp");
    const NEEDLE: &[u8] = b"\"sound\":{";
    const LOOKAHEAD: usize = 384;
    let mut reader = BufReader::with_capacity(64 * 1024, std::fs::File::open(&path)?);
    let mut writer = BufWriter::with_capacity(64 * 1024, std::fs::File::create(&tmp)?);
    let mut buf: Vec<u8> = Vec::with_capacity(128 * 1024);
    let mut chunk = [0u8; 64 * 1024];
    let mut patched_count: usize = 0;

    loop {
        let n = reader.read(&mut chunk)?;
        let eof = n == 0;
        if n > 0 {
            buf.extend_from_slice(&chunk[..n]);
        }

        let mut cursor = 0usize;
        let limit = if eof {
            buf.len()
        } else {
            buf.len().saturating_sub(LOOKAHEAD)
        };

        while cursor < limit {
            let slice = &buf[cursor..];
            if let Some(rel) = slice.windows(NEEDLE.len()).position(|w| w == NEEDLE) {
                let match_start = cursor + rel;
                if !eof && match_start >= limit {
                    break;
                }
                let match_end = match_start + NEEDLE.len();
                writer.write_all(&buf[cursor..match_end])?;
                let tail_end = buf.len().min(match_end + 320);
                let tail = &buf[match_end..tail_end];
                let check_end = tail.len().min(48);
                if !tail[..check_end].windows(10).any(|w| w == b"\"identity\"") {
                    let ident = infer_sound_type_identity(tail);
                    writer.write_all(b"\"identity\":\"")?;
                    writer.write_all(ident.as_bytes())?;
                    writer.write_all(b"\",")?;
                    patched_count += 1;
                }
                cursor = match_end;
            } else {
                writer.write_all(&buf[cursor..limit])?;
                cursor = limit;
            }
        }

        if cursor > 0 {
            buf.drain(..cursor);
        }
        if eof {
            if !buf.is_empty() {
                writer.write_all(&buf)?;
                buf.clear();
            }
            break;
        }
    }
    writer.flush()?;
    drop(writer);

    if patched_count == 0 {
        let _ = std::fs::remove_file(&tmp);
        return Ok(false);
    }

    std::fs::rename(&tmp, &path)?;
    // 同步清理 home/.horizon-cache/mod-content，迫使引擎基于补齐后的 vanilla gameplay-facts.json 重建合并缓存。
    let mod_content_cache = dir().join("home").join(".horizon-cache").join("mod-content");
    if mod_content_cache.exists() {
        let _ = std::fs::remove_dir_all(&mod_content_cache);
    }
    crate::eventlog::event(
        "INST",
        &format!(
            "已为旧版 gameplay-facts.json 补齐 {} 条 sound.identity 字段并刷新 mod-content 缓存",
            patched_count
        ),
    );
    Ok(true)
}

fn ensure_horizon_manifest_aliases(resources_root: &Path) -> bool {
    let mut changed = false;
    let sr = resources_root.join("sunrise-resources.json");
    let hr = resources_root.join("horizon-resources.json");
    if sr.is_file() && !hr.is_file() {
        if std::fs::copy(&sr, &hr).is_ok() {
            changed = true;
        }
    } else if hr.is_file() && !sr.is_file() {
        if std::fs::copy(&hr, &sr).is_ok() {
            changed = true;
        }
    }
    let sp = resources_root.join("sunrise-prepare.json");
    let hp = resources_root.join("horizon-prepare.json");
    if !hp.is_file() && (sr.is_file() || hr.is_file()) {
        if std::fs::write(&hp, "{\n  \"output_version\": 5\n}\n").is_ok() {
            changed = true;
        }
    }
    if !sp.is_file() && (sr.is_file() || hr.is_file()) {
        if std::fs::write(&sp, "{\n  \"output_version\": 9\n}\n").is_ok() {
            changed = true;
        }
    }
    changed
}

pub fn ensure_prepared_compat(resources_root: &Path) -> Result<bool> {
    let m = ensure_horizon_manifest_aliases(resources_root);
    let a = ensure_fluid_state_definitions(resources_root)?;
    let b = ensure_creative_inventory_schema4(resources_root)?;
    let c = ensure_indexed_assets_restored(resources_root)?;
    let d = ensure_worldgen_biome_parameters(resources_root)?;
    let e = ensure_gameplay_facts_sound_identity(resources_root)?;
    Ok(m || a || b || c || d || e)
}

fn resolve_asset_index_path(assets_root: &Path) -> Result<PathBuf> {
    let ver_json = version_json_path();
    if let Ok(text) = std::fs::read_to_string(&ver_json) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(id) = v
                .get("assetIndex")
                .and_then(|a| a.get("id"))
                .and_then(|s| s.as_str())
            {
                let p = assets_root.join("indexes").join(format!("{id}.json"));
                if p.is_file() {
                    return Ok(p);
                }
            }
        }
    }
    let indexes = assets_root.join("indexes");
    if let Ok(rd) = std::fs::read_dir(&indexes) {
        for entry in rd.flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) == Some("json") {
                return Ok(p);
            }
        }
    }
    Err(Error::Other(format!(
        "sunrise: 找不到 Mojang 资源索引 JSON（{}）",
        indexes.display()
    )))
}

/// 导入结果报告。
#[derive(Debug, Clone, serde::Serialize)]
pub struct ImportReport {
    pub source: String,
    pub dest: String,
    pub files_copied: u64,
    pub files_skipped: u64,
    pub stamp_present: bool,
    #[serde(skip)]
    _imported_marker: std::path::PathBuf,
}

/// 上游 sunrise-prepare 的 parity exporter 源（root 相对路径，key() 哈希输入；
/// Android kit / CI 均按此布局打包材料）。
pub const PARITY_SOURCES: &str = "mods/sunrise/src/test/java";

/// 确保修补 root 材料（research-lock.json + mods/sunrise/src/test/java）就位。
///
/// 上游 sunrise-prepare 的一切入口（needs/probe/prepare）都要求 `--root` 树
/// 里有 research-lock.json（`Lock::read`）与 parity exporter 源
/// （`exporters::key` 哈希输入，jdk 缺失时据此现场 javac 编译）。
///
/// Android（v0.2.66 移动端修补，Termux 方案）：CI 在构建 APK 时把这两个
/// 材料从 submodule 打成 `libsunrise_kit.tar.xz` 随 jniLibs 分发（与
/// sunrise-prepare 二进制同源同 commit），安装后落位 nativeLibraryDir；
/// 本函数按 kit sha1 stamp 在首次修补（或 APK 更新后）解包到 [`dir`]，
/// 并同步一份 research-lock 到 `prepare/`（quartz [`pins`] 读它优先于
/// 编译期常量）。
///
/// 桌面/CI（2026-12-08 修复，CI 实锤：root 缺 research-lock.json →
/// needs 退出码 1，且 stderr 被吞无从定位）：从来源树把材料幂等落位到
/// [`dir`] —— 来源优先级：`QUARTZ_SUNRISE_KIT_SRC`（显式指定一棵 submodule
/// checkout）→ `<game_root>/../third_party/sunrise`（CI/开发树惯例布局）
/// → 编译期 dev 树路径。材料已在且与源同 sha1 则放行；找不到源时明确
/// 指引「CI 预构建产物导入」（免材料免 JDK 路线）。
pub fn ensure_prepare_kit() -> Result<()> {
    #[cfg(target_os = "android")]
    {
        use sha1::Sha1;
        use sha2::Digest as _;
        let mut candidates = Vec::new();
        if let Some(lib_dir) = crate::paths::native_lib_dir() {
            candidates.push(lib_dir.join("libsunrise_kit.tar.xz"));
        }
        if let Some(eng_dir) = android_engine_dir() {
            candidates.push(eng_dir.join("libsunrise_kit.tar.xz"));
        }
        let Some(kit) = candidates.into_iter().find(|p| p.is_file()) else {
            return Err(Error::Other(
                "sunrise: 修补材料包 libsunrise_kit.tar.xz 未就绪，请先点击一键配置在线下载 Sunrise 引擎包".into(),
            ));
        };
        // kit 内容随每次 APK 构建变化：以 kit 的 sha1 为 stamp，变更即重解包
        let data = std::fs::read(&kit)?;
        let want = hex::encode(Sha1::digest(&data));
        let stamp = dir().join("prepare").join("kit-sha1.txt");
        if stamp.is_file()
            && std::fs::read_to_string(&stamp)
                .map(|t| t.trim() == want)
                .unwrap_or(false)
        {
            return Ok(());
        }
        // 干净解包：上游删改 parity 文件后，旧 kit 残留会污染 exporter key 哈希
        let _ = std::fs::remove_dir_all(dir().join("mods"));
        let _ = std::fs::remove_file(dir().join("research-lock.json"));
        // 解包进度旁路（extract_tar_xz 的 try_send 到已关闭通道即静默丢弃）
        crate::runtime::extract_tar_xz(&kit, &dir(), mpsc::channel(1).0)?;
        std::fs::create_dir_all(dir().join("prepare"))?;
        std::fs::write(&stamp, &want)?;
        // 单一事实源：让 quartz pins() 跟随 APK 内置 kit（而非编译期常量）
        let _ = std::fs::copy(
            dir().join("research-lock.json"),
            dir().join("prepare").join("research-lock.json"),
        );
        #[cfg(not(test))]
        crate::eventlog::event(
            "APP",
            &format!("sunrise 修补材料包已解包（kit sha1 {want}）"),
        );
        Ok(())
    }
    #[cfg(not(target_os = "android"))]
    ensure_prepare_materials_host()
}

/// 桌面/CI 的修补材料落位（[`ensure_prepare_kit`] 的非 Android 分支）。
fn ensure_prepare_materials_host() -> Result<()> {
    let sources = prepare_material_sources();
    if stage_prepare_materials(&dir(), &sources)? {
        // 变更事件里给出实际命中的来源树（与 Android kit 解包事件同语义）
        if let Some(src) = sources
            .iter()
            .find(|s| s.join("research-lock.json").is_file())
        {
            #[cfg(not(test))]
        crate::eventlog::event(
                "APP",
                &format!("sunrise 修补材料已落位（源 {}）", src.display()),
            );
        }
    }
    Ok(())
}

/// 修补材料来源树候选（桌面/CI）。
fn prepare_material_sources() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(p) = std::env::var("QUARTZ_SUNRISE_KIT_SRC") {
        if !p.trim().is_empty() {
            out.push(PathBuf::from(p));
        }
    }
    // CI：QUARTZ_GAME_ROOT=<workspace>/qz-root → 同级 third_party/sunrise；
    // 开发树：qz-root 与 third_party/ 同级，同样命中。
    if let Some(parent) = crate::paths::game_root().parent() {
        out.push(parent.join("third_party/sunrise"));
    }
    // 编译期 dev 树（开发构建同树运行时命中；发行二进制路径不存在则被跳过）
    out.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../third_party/sunrise"));
    out
}

/// 材料落位核心（root 与来源树显式传入，测试无环境变量竞态）。
/// 返回是否发生落位/更新（false = 幂等放行）。
fn stage_prepare_materials(root: &Path, sources: &[PathBuf]) -> Result<bool> {
    const LOCK: &str = "research-lock.json";
    let lock_dst = root.join(LOCK);
    let parity_dst = root.join(PARITY_SOURCES);
    if lock_dst.is_file() && parity_dst.is_dir() {
        // 幂等：材料齐且与第一个可用源同 sha1 → 放行；源 lock 已更新（上游
        // 重签发）→ 重新落位；无源可比对 → 材料已在，放行。
        let Some(src_lock) = sources
            .iter()
            .find(|s| s.join(LOCK).is_file())
            .map(|s| s.join(LOCK))
        else {
            return Ok(false);
        };
        if let (Ok(a), Ok(b)) = (file_sha1_hex(&src_lock), file_sha1_hex(&lock_dst)) {
            if a == b {
                return Ok(false);
            }
        }
    }
    let Some(src) = sources
        .iter()
        .find(|s| s.join(LOCK).is_file() && s.join(PARITY_SOURCES).is_dir())
    else {
        return Err(Error::Other(
            "sunrise: 修补材料不全（research-lock.json + mods/sunrise/src/test/java）\
             —— 开发树/CI 设 QUARTZ_SUNRISE_KIT_SRC 指向 third_party/sunrise，\
             发行环境走「一键完成」的 CI 预构建产物导入（免材料免 JDK）"
                .into(),
        ));
    };
    std::fs::create_dir_all(root)?;
    std::fs::copy(src.join(LOCK), &lock_dst)?;
    copy_tree(&src.join(PARITY_SOURCES), &parity_dst)?;
    // 单一事实源：pins() 优先读 prepare/research-lock.json（与 Android kit 同语义）
    std::fs::create_dir_all(root.join("prepare"))?;
    let _ = std::fs::copy(&lock_dst, root.join("prepare").join(LOCK));
    Ok(true)
}

/// 小文件 sha1（材料幂等比对用）。
fn file_sha1_hex(p: &Path) -> Result<String> {
    use sha1::Digest as _;
    let data = std::fs::read(p)?;
    Ok(hex::encode(sha1::Sha1::digest(&data)))
}

/// 目录递归复制（符号链接按普通文件拷贝，避免逃逸）。
fn copy_tree(src: &Path, dst: &Path) -> Result<()> {
    std::fs::create_dir_all(dst)?;
    for e in std::fs::read_dir(src)? {
        let e = e?;
        let from = e.path();
        let to = dst.join(e.file_name());
        if from.is_dir() {
            copy_tree(&from, &to)?;
        } else {
            std::fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 下载计划
// ---------------------------------------------------------------------------

/// 版本 JSON 的 sha1 校验结果分类（对齐上游 accepted_manifest 语义）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManifestAccept {
    Pinned,
    AcceptedReissue,
    LibrariesDigestMatch,
    Rejected,
}

/// 按 research-lock 语义校验版本 JSON 文本。
pub fn accept_manifest(pins: &Pins, text: &str) -> ManifestAccept {
    use sha1::Sha1;
    use sha2::{Digest as _, Sha256};
    let sha1_hex = hex::encode(Sha1::digest(text.as_bytes()));
    if sha1_hex.eq_ignore_ascii_case(&pins.manifest_sha1) {
        return ManifestAccept::Pinned;
    }
    if pins
        .accepted_manifest_sha1
        .iter()
        .any(|s| s.eq_ignore_ascii_case(&sha1_hex))
    {
        return ManifestAccept::AcceptedReissue;
    }
    // 内容级校验：按上游 tools/lab.py libraries_digest —— library 下载项
    //（artifact 与各 classifier 的 "path sha1"，排序逐行）的 sha256。
    if let Ok(vj) = serde_json::from_str::<VersionJson>(text) {
        let mut lines: Vec<String> = Vec::new();
        for lib in &vj.libraries {
            if let Some(dls) = &lib.downloads {
                if let Some(a) = &dls.artifact {
                    lines.push(format!("{} {}", a.path, a.sha1));
                }
                if let Some(classifiers) = &dls.classifiers {
                    for c in classifiers.values() {
                        lines.push(format!("{} {}", c.path, c.sha1));
                    }
                }
            }
        }
        lines.sort();
        let digest = hex::encode(Sha256::digest(lines.join("\n").as_bytes()));
        if digest.eq_ignore_ascii_case(&pins.libraries_sha256) {
            return ManifestAccept::LibrariesDigestMatch;
        }
    }
    ManifestAccept::Rejected
}

/// 拉取并校验版本 JSON，写入官方布局 store。本地已存在且校验通过直接复用，免重复联网。
pub async fn fetch_version_json(client: &reqwest::Client) -> Result<(VersionJson, ManifestAccept)> {
    let _ = migrate_legacy_store_if_needed();
    let pins = pins();
    let path = version_json_path();
    if let Ok(local_text) = tokio::fs::read_to_string(&path).await {
        let accept = accept_manifest(&pins, &local_text);
        if accept != ManifestAccept::Rejected {
            if let Ok(vj) = serde_json::from_str::<VersionJson>(&local_text) {
                return Ok((vj, accept));
            }
        }
    }
    let url = version_json_url(&pins.manifest_sha1);
    let text = crate::mirror::get_text(client, &url).await?;
    let accept = accept_manifest(&pins, &text);
    if accept == ManifestAccept::Rejected {
        return Err(Error::Other(format!(
            "sunrise: 版本 JSON 校验失败（sha1 不在钉住/接受列表，libraries digest 也不匹配；{REJECTED_MANIFEST_NOTE}）"
        )));
    }
    let vj: VersionJson = serde_json::from_str(&text)?;
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    tokio::fs::write(&path, &text).await?;
    Ok((vj, accept))
}

/// 拉取资产索引并展开为全部对象下载任务（官方布局 assets/objects/<h2>/<sha1>）。
/// 本地已存在且 SHA-1 匹配时直接复用，免重复联网。
pub async fn fetch_asset_index_and_tasks(
    client: &reqwest::Client,
    vj: &VersionJson,
) -> Result<Vec<DownloadTask>> {
    let Some(meta) = &vj.asset_index else {
        return Err(Error::Other("sunrise: 版本 JSON 缺少 assetIndex".into()));
    };
    let path = asset_index_path(&meta.id);
    if let Ok(local_text) = tokio::fs::read_to_string(&path).await {
        let sha_ok = match &meta.sha1 {
            Some(expected) => HashSpec::sha1(expected.clone()).matches(local_text.as_bytes()),
            None => !local_text.is_empty(),
        };
        if sha_ok {
            if let Ok(index) = serde_json::from_str::<AssetIndex>(&local_text) {
                return Ok(asset_object_tasks(&index));
            }
        }
    }
    let text = crate::mirror::get_text(client, &meta.url).await?;
    if let Some(expected) = &meta.sha1 {
        if !HashSpec::sha1(expected.clone()).matches(text.as_bytes()) {
            return Err(Error::Other(format!(
                "sunrise: 资产索引 sha1 不匹配（期望 {expected}）"
            )));
        }
    }
    let index: AssetIndex = serde_json::from_str(&text)?;
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    tokio::fs::write(&path, &text).await?;
    Ok(asset_object_tasks(&index))
}

/// 资产索引 → 下载任务（纯函数，便于离线测试）。
pub fn asset_object_tasks(index: &AssetIndex) -> Vec<DownloadTask> {
    let mut tasks = Vec::with_capacity(index.objects.len());
    for (name, obj) in &index.objects {
        let h2 = obj.hash.get(..2).unwrap_or_default().to_string();
        tasks.push(DownloadTask {
            source: Source::Url(format!("{RESOURCES_BASE}/{h2}/{}", obj.hash)),
            dest: assets_dir().join("objects").join(&h2).join(&obj.hash),
            hash: Some(HashSpec::sha1(obj.hash.clone())),
            size: Some(obj.size),
            label: format!("sunrise:asset:{name}"),
        });
    }
    tasks
}

/// 组装 client/server jar 下载任务（sha1 校验用 research-lock 钉住值 —— 上游语义：
/// 版本 JSON 内 sha1 仅参考，钉住值才是权威）。
pub fn jar_tasks(vj: &VersionJson, with_server: bool) -> Vec<DownloadTask> {
    let pins = pins();
    let mut tasks = Vec::new();
    if let Some(client) = vj.downloads.get("client") {
        tasks.push(DownloadTask {
            source: Source::Url(client.url.clone()),
            dest: client_jar_path(),
            hash: Some(HashSpec::sha1(pins.client_sha1.clone())),
            size: client.size,
            label: "sunrise:client-jar".into(),
        });
    }
    if with_server {
        if let Some(server) = vj.downloads.get("server") {
            tasks.push(DownloadTask {
                source: Source::Url(server.url.clone()),
                dest: server_jar_path(),
                hash: Some(HashSpec::sha1(pins.server_sha1.clone())),
                size: server.size,
                label: "sunrise:server-jar".into(),
            });
        }
    }
    tasks
}

/// 库下载任务（规则过滤后，复用 meta 推导）。
pub fn library_tasks(vj: &VersionJson) -> Vec<DownloadTask> {
    // exporter JVM 与官方 launcher 同样按 host 平台过滤；桌面/CI 直接用本机，
    // 移动端整包场景由上层以桌面 ctx 预生成（本函数不感知宿主差异）。
    let (os, arch) = host_mojang_ctx();
    let ctx = RuntimeCtx::new(&os, &arch);
    crate::meta::collect_library_tasks(vj, &ctx, &libraries_dir())
        .into_iter()
        .map(|mut t| {
            t.label = format!("sunrise:{}", t.label);
            t
        })
        .collect()
}

/// Mojang 语义的 (os, arch)：linux/windows/osx + x86_64/arm64（移动端按桌面等价映射）。
fn host_mojang_ctx() -> (String, String) {
    let arch = host_arch_str();
    match crate::platform::host_os() {
        crate::platform::HostOs::Windows => ("windows".into(), arch),
        crate::platform::HostOs::Macos => ("osx".into(), arch),
        // Android/iOS 上跑 exporter 走下载好的 JDK（linux-arm64/mac-os 布局），
        // 库文件本身平台无关，按等价桌面语义取即可。
        crate::platform::HostOs::Linux | crate::platform::HostOs::Android => ("linux".into(), arch),
        crate::platform::HostOs::Ios => ("osx".into(), "arm64".into()),
        _ => ("linux".into(), arch),
    }
}

fn host_arch_str() -> String {
    if cfg!(target_arch = "aarch64") {
        "arm64".into()
    } else if cfg!(target_arch = "x86") {
        "x86".into()
    } else {
        "x86_64".into()
    }
}

/// store 完整性校验标记：下载并逐文件校验全部通过后落盘，避免后续重复全量检验。
pub fn store_verified_path() -> PathBuf {
    dir().join("store-verified.json")
}

/// 快速判断 store 是否已完成下载与校验（免去重复联网与 5000+ 文件重检）。
pub fn is_store_verified(with_server: bool, with_libraries: bool) -> bool {
    let Ok(text) = std::fs::read_to_string(store_verified_path()) else {
        return false;
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
        return false;
    };
    let pins = pins();
    let manifest_ok = v
        .get("manifestSha1")
        .and_then(|s| s.as_str())
        .map(|s| s.eq_ignore_ascii_case(&pins.manifest_sha1))
        .unwrap_or(false);
    let server_ok = !with_server || v.get("withServer").and_then(|b| b.as_bool()).unwrap_or(false);
    let libs_ok = !with_libraries || v.get("withLibraries").and_then(|b| b.as_bool()).unwrap_or(false);
    manifest_ok
        && server_ok
        && libs_ok
        && version_json_path().is_file()
        && client_jar_path().is_file()
        && (!with_server || server_jar_path().is_file())
        && assets_dir().join("objects").is_dir()
}

fn mark_store_verified(with_server: bool, with_libraries: bool) {
    let pins = pins();
    let payload = serde_json::json!({
        "manifestSha1": pins.manifest_sha1,
        "withServer": with_server,
        "withLibraries": with_libraries,
    });
    if let Ok(bytes) = serde_json::to_vec(&payload) {
        let p = store_verified_path();
        if let Some(parent) = p.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(p, bytes);
    }
}

/// 一次性完成：版本 JSON → client(/server) jar → 资产索引 → 全部对象 → (可选 libraries)。
/// 进度事件经 mpsc 上报（与 download::execute 的语义一致）。
pub async fn ensure_store(
    client: &reqwest::Client,
    with_server: bool,
    concurrency: usize,
    events: mpsc::Sender<ProgressEvent>,
) -> Result<ExecSummary> {
    ensure_store_with_opts(client, with_server, true, concurrency, events).await
}

/// 按需下载 store（iOS 无 JIT 本地导出仅需 client.jar + assets，无需 server.jar 与 libraries）。
pub async fn ensure_store_with_opts(
    client: &reqwest::Client,
    with_server: bool,
    with_libraries: bool,
    concurrency: usize,
    events: mpsc::Sender<ProgressEvent>,
) -> Result<ExecSummary> {
    let _ = migrate_legacy_store_if_needed();
    let (vj, _accept) = fetch_version_json(client).await?;
    let asset_tasks = fetch_asset_index_and_tasks(client, &vj).await?;
    let mut tasks = jar_tasks(&vj, with_server);
    if with_libraries {
        tasks.extend(library_tasks(&vj));
    }
    tasks.extend(asset_tasks);
    let plan = crate::download::DownloadPlan::new(tasks);
    let summary = crate::download::execute(&plan, client, concurrency, events).await?;
    if summary.failed > 0 {
        let _ = std::fs::remove_file(store_verified_path());
        crate::eventlog::warn(
            "DL",
            &format!(
                "sunrise store 下载存在 {} 个失败任务（将于下次重试）",
                summary.failed
            ),
        );
    } else {
        mark_store_verified(with_server, with_libraries);
    }
    Ok(summary)
}

// ---------------------------------------------------------------------------
// 修补（sunrise-prepare 驱动，协议与官方 launcher 的 preparer.rs 一致）
// ---------------------------------------------------------------------------

/// 修补步骤标签（与官方 UI 的 PrepareStep 顺序一致）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PrepareStep {
    Needs,
    Files,
    Java,
    Prepare,
    Sounds,
    Extras,
    DataFile,
    Check,
}

/// `needs --json` 的结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct NeedsReport {
    /// 是否需要 server jar（无已校验的可复用导入）。
    pub server_jar: bool,
    /// 是否需要 JDK（未随发行包携带 exporter）。
    pub jdk: bool,
}

/// 修补选项。
#[derive(Debug, Clone, Default)]
pub struct PrepareOptions {
    /// sunrise-prepare 二进制路径；缺省按 env `QUARTZ_SUNRISE_PREPARE` →
    /// `bin_dir()/sunrise-prepare[.exe]` → PATH 顺序查找。
    pub prepare_bin: Option<PathBuf>,
    /// JDK home（needs.jdk=true 时必需；缺省用 [`java_runtime_dir`]）。
    pub java_home: Option<PathBuf>,
    /// --root（缺省 [`dir`]）。
    pub root: Option<PathBuf>,
    /// SUNRISE_PREPARE_JOBS（并行度；缺省跟随 CPU）。
    pub jobs: Option<u32>,
    /// 是否执行 sounds / extras / data-file / check（完整 = true）。
    pub complete: bool,
}

/// 修补结果汇总。
#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PrepareReport {
    pub needs: NeedsReport,
    pub prepared: bool,
    pub sounds_ok: bool,
    pub extras_ok: bool,
    pub data_file_ok: bool,
    pub check_ok: bool,
    /// 失败步骤（完整流程未走完时给出明确缺口）。
    pub failed_step: Option<PrepareStep>,
    pub error: Option<String>,
}

/// 查找 sunrise-prepare 二进制。
pub fn find_prepare_bin(explicit: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = explicit {
        if p.is_file() {
            return Some(p.to_path_buf());
        }
        let exe = p.join(exe_name("sunrise-prepare"));
        if exe.is_file() {
            return Some(exe);
        }
    }
    if let Ok(p) = std::env::var("QUARTZ_SUNRISE_PREPARE") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }
    let bundled = bin_dir().join(exe_name("sunrise-prepare"));
    if bundled.is_file() {
        return Some(bundled);
    }
    // Android（v0.2.66 移动端修补）：CI 以 libsunrise_prepare.so 把
    // sunrise-prepare 打进 APK jniLibs，安装后落位 nativeLibraryDir
    // （可 exec，targetSdk 28 与 JVM pack 同约束）。
    #[cfg(target_os = "android")]
    {
        if let Some(lib_dir) = crate::paths::native_lib_dir() {
            let cand = lib_dir.join("libsunrise_prepare.so");
            if cand.is_file() {
                return Some(cand);
            }
        }
        if let Some(eng_dir) = android_engine_dir() {
            let cand = eng_dir.join("libsunrise_prepare.so");
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    which_sunrise("sunrise-prepare")
}

fn exe_name(base: &str) -> String {
    if cfg!(windows) {
        format!("{base}.exe")
    } else {
        base.to_string()
    }
}

fn which_sunrise(name: &str) -> Option<PathBuf> {
    let name = exe_name(name);
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let cand = dir.join(&name);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

/// 运行 needs --json（不落盘、不修改状态）。
pub async fn probe_needs(opts: &PrepareOptions) -> Result<NeedsReport> {
    // needs 的第一件事就是 Lock::read(root)（读 root/research-lock.json），
    // 先把修补材料落位（幂等），否则全新 root 上 needs 必失败。
    ensure_prepare_kit()?;
    let bin = find_prepare_bin(opts.prepare_bin.as_deref()).ok_or_else(|| {
        Error::Other("sunrise: 未找到 sunrise-prepare（请安装 bin/ 下的官方二进制）".into())
    })?;
    let root = opts.root.clone().unwrap_or_else(dir);
    let out = run_capture_json(
        &bin,
        &[
            "needs".to_string(),
            "--root".to_string(),
            root.display().to_string(),
            "--json".to_string(),
        ],
        &java_env(opts),
    )
    .await?;
    Ok(NeedsReport {
        server_jar: out
            .get("server_jar")
            .and_then(|b| b.as_bool())
            .unwrap_or(true),
        jdk: out.get("jdk").and_then(|b| b.as_bool()).unwrap_or(false),
    })
}

/// 叠加 JAVA_HOME/PATH/LD_LIBRARY_PATH/SUNRISE_PREPARE_JOBS 的环境表。
fn java_env(opts: &PrepareOptions) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    if let Some(home) = opts
        .java_home
        .clone()
        .or_else(|| java_runtime_dir().is_dir().then_some(java_runtime_dir()))
    {
        env.insert("JAVA_HOME".into(), home.display().to_string());
        if let Some(bin) = home.join("bin").to_str() {
            let path = std::env::var_os("PATH")
                .map(|p| format!("{bin}:{}", p.to_string_lossy()))
                .unwrap_or_else(|| bin.to_string());
            env.insert("PATH".into(), path);
        }
        // Android（Termux openjdk，v0.2.66）：JDK 自带库 + 依赖 .so 同装在
        // <jdk>/lib（libz.so.1 / libandroid-spawn / libasound…）；
        // libandroid-spawn 自身依赖的 libc++_shared.so 在壳层 nativeLibraryDir
        // —— 两条都给，java/javac 由 sunrise-prepare spawn，继承本表。
        #[cfg(target_os = "android")]
        {
            let mut entries = vec![home.join("lib").display().to_string()];
            if let Some(lib_dir) = crate::paths::native_lib_dir() {
                entries.push(lib_dir.display().to_string());
            }
            if let Some(existing) = std::env::var_os("LD_LIBRARY_PATH") {
                let existing = existing.to_string_lossy().into_owned();
                if !existing.is_empty() {
                    entries.push(existing);
                }
            }
            env.insert("LD_LIBRARY_PATH".into(), entries.join(":"));
        }
    }
    if let Some(jobs) = opts.jobs {
        env.insert("SUNRISE_PREPARE_JOBS".into(), jobs.to_string());
    }
    env
}

/// 完整修补流程。行级进度经 `on_line` 回调（原始 stdout 行，供 UI 日志）。
pub async fn prepare<F: FnMut(&str) + Send>(
    opts: &PrepareOptions,
    mut on_line: F,
) -> Result<PrepareReport> {
    let mut report = PrepareReport::default();
    let root = opts.root.clone().unwrap_or_else(dir);
    let root_str = root.display().to_string();
    let store_str = store_dir().display().to_string();

    // 0) 修补材料落位（root/research-lock.json + parity 源；幂等）——
    //    上游 needs/prepare 都以此为前提
    ensure_prepare_kit()?;

    // 1) needs 探测
    on_line("[quartz] sunrise-prepare needs ...");
    report.needs = match probe_needs(opts).await {
        Ok(n) => n,
        Err(e) => {
            report.failed_step = Some(PrepareStep::Needs);
            report.error = Some(e.to_string());
            return Ok(report);
        }
    };
    on_line(&format!(
        "[quartz] needs: server_jar={} jdk={}",
        report.needs.server_jar, report.needs.jdk
    ));

    // 2) 前置校验：store / JDK
    if !version_json_path().is_file() || !client_jar_path().is_file() {
        report.failed_step = Some(PrepareStep::Files);
        report.error = Some(
            "sunrise: store 未就绪 —— 请先完成下载（--minecraft-dir 需要 versions/26.3 与 assets/objects）"
                .into(),
        );
        return Ok(report);
    }
    if report.needs.jdk && !java_env(opts).contains_key("JAVA_HOME") {
        report.failed_step = Some(PrepareStep::Java);
        report.error = Some(format!(
            "sunrise: exporter 需要 JDK {JAVA_MAJOR}（{JAVA_COMPONENT}）—— 桌面/CI 走 Mojang 官方源；Android 先点「补装 JDK 25」（Termux 构建，约 118 MB）再修补；iOS 请用 CI 预修补产物"
        ));
        return Ok(report);
    }

    let Some(bin) = find_prepare_bin(opts.prepare_bin.as_deref()) else {
        report.failed_step = Some(PrepareStep::Files);
        report.error = Some("sunrise-prepare 未找到".into());
        return Ok(report);
    };

    // 3) 主修补：--prepare --server-jar --minecraft-dir（官方布局 store 已就绪）
    //    --prepare 是上游 import 阶段的唯一开关（Options.import）：漏传时上游
    //    跳过 import 直接 verify()，必报「manifest.json is missing: prepare
    //    with --prepare first」（CI run 48012557980 实锤，自首版起缺失）。
    let mut args = vec![
        "--prepare".to_string(),
        "--root".to_string(),
        root_str.clone(),
        "--minecraft-dir".to_string(),
        store_str.clone(),
    ];
    if report.needs.server_jar && server_jar_path().is_file() {
        args.push("--server-jar".to_string());
        args.push(server_jar_path().display().to_string());
    }
    on_line("[quartz] sunrise-prepare --prepare ...");
    report.prepared = match run_streaming(&bin, &args, &java_env(opts), &mut on_line).await {
        Ok(()) => true,
        Err(e) => {
            report.failed_step = Some(PrepareStep::Prepare);
            report.error = Some(e.to_string());
            return Ok(report);
        }
    };

    if !opts.complete {
        return Ok(report);
    }

    // 4) sounds（失败不致命：游戏无声）
    on_line("[quartz] sunrise-prepare sounds ...");
    let sounds_args = vec![
        "sounds".to_string(),
        "--root".to_string(),
        root_str.clone(),
        "--minecraft-dir".to_string(),
        store_str.clone(),
    ];
    report.sounds_ok = run_streaming(&bin, &sounds_args, &java_env(opts), &mut on_line)
        .await
        .is_ok();

    // 5) extras：missing-extras 探测 → 有缺口则补
    let resources_str = resources_dir().display().to_string();
    let missing = run_capture_json(
        &bin,
        &[
            "missing-extras".to_string(),
            "--json".to_string(),
            "--output".to_string(),
            resources_str.clone(),
            "--root".to_string(),
            root_str.clone(),
        ],
        &java_env(opts),
    )
    .await;
    let missing_kinds: Vec<String> = missing
        .as_ref()
        .ok()
        .and_then(|v| v.get("missing").and_then(|m| m.as_array()).cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|k| k.as_str().map(String::from))
        .collect();
    let need_extras = match &missing {
        Ok(_) => !missing_kinds.is_empty(),
        Err(_) => true, // 探测失败时直接尝试补齐
    };
    if need_extras {
        on_line("[quartz] sunrise-prepare extras ...");
        let mut extras_args = vec![
            "extras".to_string(),
            "--json".to_string(),
            "--output".to_string(),
            resources_str.clone(),
            "--root".to_string(),
            root_str.clone(),
            "--minecraft-dir".to_string(),
            store_str.clone(),
        ];
        if !missing_kinds.is_empty() {
            extras_args.push("--only".to_string());
            extras_args.push(missing_kinds.join(","));
        }
        report.extras_ok = run_streaming(&bin, &extras_args, &java_env(opts), &mut on_line)
            .await
            .is_ok();
    } else {
        report.extras_ok = true;
    }

    // 6) data-file（可选产物）
    on_line("[quartz] sunrise-prepare data-file ...");
    report.data_file_ok = run_capture_json(
        &bin,
        &[
            "data-file".to_string(),
            "--json".to_string(),
            "--output".to_string(),
            resources_str.clone(),
            "--root".to_string(),
            root_str.clone(),
        ],
        &java_env(opts),
    )
    .await
    .is_ok();

    // 7) --check 完整性
    on_line("[quartz] sunrise-prepare --check ...");
    report.check_ok = run_streaming(
        &bin,
        &["--check".to_string(), "--root".to_string(), root_str],
        &java_env(opts),
        &mut on_line,
    )
    .await
    .is_ok();
    if !report.check_ok && report.failed_step.is_none() {
        report.failed_step = Some(PrepareStep::Check);
    }
    Ok(report)
}

/// 子进程运行：stdout 逐行回调（{"message": ...} 解析为人类可读），
/// stderr 尾随收集；退出码非 0 报错。
async fn run_streaming<F: FnMut(&str)>(
    bin: &Path,
    args: &[String],
    env: &BTreeMap<String, String>,
    on_line: &mut F,
) -> Result<()> {
    use tokio::io::{AsyncBufReadExt, BufReader};
    let mut cmd = tokio::process::Command::new(bin);
    cmd.args(args)
        .current_dir(bin.parent().unwrap_or(Path::new(".")))
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    for (k, v) in env {
        cmd.env(k, v);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| Error::Other(format!("sunrise: 启动 {} 失败：{e}", bin.display())))?;
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let err_task = tokio::spawn(async move {
        let mut tail = String::new();
        let mut lines = BufReader::new(stderr).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if tail.len() < 16 * 1024 {
                tail.push_str(&line);
                tail.push('\n');
            }
        }
        tail
    });
    let mut out_lines = BufReader::new(stdout).lines();
    while let Ok(Some(line)) = out_lines.next_line().await {
        let human = json_message_of(&line).unwrap_or_else(|| line.clone());
        on_line(&human);
    }
    let status = child.wait().await?;
    let tail = err_task.await.unwrap_or_default();
    if !status.success() {
        let code = status.code().unwrap_or(-1);
        return Err(Error::Other(format!(
            "sunrise-prepare 退出码 {code}：{}",
            tail.lines().rev().take(8).collect::<Vec<_>>().join(" | ")
        )));
    }
    Ok(())
}

/// 运行查询类子命令（needs/missing-extras/data-file --json），解析最后一行 JSON。
async fn run_capture_json(
    bin: &Path,
    args: &[String],
    env: &BTreeMap<String, String>,
) -> Result<serde_json::Value> {
    let mut cmd = tokio::process::Command::new(bin);
    cmd.args(args)
        .current_dir(bin.parent().unwrap_or(Path::new(".")))
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().await?;
    if !out.status.success() {
        // 2026-12-08 CI 实锤：stderr 被吞导致 needs 退出码 1 无从定位 ——
        // 把 stderr 尾部带进错误（上游查询类命令的错误/缺口日志都在 stderr）。
        let tail = String::from_utf8_lossy(&out.stderr);
        let tail = tail
            .lines()
            .rev()
            .take(8)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join(" | ");
        return Err(Error::Other(format!(
            "sunrise-prepare {} 退出码 {}：{}",
            args.first().map(String::as_str).unwrap_or("?"),
            out.status.code().unwrap_or(-1),
            if tail.is_empty() {
                "(无 stderr 输出)".into()
            } else {
                tail
            }
        )));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines().rev() {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(line.trim()) {
            if v.is_object() {
                return Ok(v);
            }
        }
    }
    Err(Error::Other("sunrise-prepare: 未输出 JSON 结果".into()))
}

/// {"message": "..."} 行 → 人类可读文本（owned，避免借用局部 Value）。
fn json_message_of(line: &str) -> Option<String> {
    let trimmed = line.trim();
    if trimmed.starts_with('{') && trimmed.ends_with('}') {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(trimmed) {
            if let Some(m) = v.get("message").and_then(|m| m.as_str()) {
                return Some(m.to_string());
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Mojang Java 运行时（exporter JVM，桌面/CI）
// ---------------------------------------------------------------------------

/// 确保主机平台的 JDK 25（java-runtime-epsilon）就绪。
/// Android：Mojang 无分发 → Termux openjdk-25 deb（bionic aarch64，含 javac，
/// 见 [`crate::termux_jdk`]，2026-12-07 用户裁定 termux 方案）；
/// iOS：沙盒禁 exec 未签名二进制 → 明确报错走 CI 预修补导入。
pub async fn ensure_java_runtime(
    client: &reqwest::Client,
    events: mpsc::Sender<ProgressEvent>,
) -> Result<PathBuf> {
    let dest = java_runtime_dir();
    let marker = dest.join(".quartz-ok");
    if marker.is_file() {
        return Ok(dest);
    }
    #[cfg(target_os = "android")]
    {
        return crate::termux_jdk::ensure(client, events).await;
    }
    #[cfg(not(target_os = "android"))]
    {
        let os_key = java_runtime_platform();
        if os_key.is_empty() {
            return Err(Error::Other(
                "sunrise: 当前平台没有 Mojang Java 运行时分发 —— 修补产物走「一键完成」\
                 的 CI 预构建产物路线（免 JDK）；后备：桌面修补后导入；设备端 Rust \
                 exporter（参考 NCLR hzr-export）为后续方向"
                    .into(),
            ));
        }
        let text = crate::mirror::get_text(client, JAVA_RUNTIMES_URL).await?;
        let v: serde_json::Value = serde_json::from_str(&text)?;
        let entry = v
            .get(&os_key)
            .and_then(|o| o.get(&pins().java_component))
            .and_then(|c| c.as_array())
            .and_then(|a| a.first())
            .ok_or_else(|| {
                Error::Other(format!("sunrise: 运行时索引缺少 {os_key}/{JAVA_COMPONENT}"))
            })?;
        let manifest_url = entry
            .get("manifest")
            .and_then(|m| m.get("url"))
            .and_then(|u| u.as_str())
            .ok_or_else(|| Error::Other("sunrise: 运行时条目缺 manifest url".into()))?;
        let manifest_text = crate::mirror::get_text(client, manifest_url).await?;
        let manifest: serde_json::Value = serde_json::from_str(&manifest_text)?;
        let (tasks, exec_files) = java_runtime_tasks(&manifest, &dest)?;
        if tasks.is_empty() {
            return Err(Error::Other("sunrise: 运行时 manifest 无可下载文件".into()));
        }
        let plan = crate::download::DownloadPlan::new(tasks);
        // v0.2.66：不再钉死 8 并发 —— 统一走 settings 生效并发（自动数百量级）。
        let summary = crate::download::execute(
            &plan,
            client,
            crate::settings::effective_download_concurrency(),
            events,
        )
        .await?;
        if summary.failed > 0 {
            return Err(Error::Other(format!(
                "sunrise: Java 运行时下载失败（{} 个文件）",
                summary.failed
            )));
        }
        mark_executable(&exec_files).await;
        tokio::fs::write(&marker, b"ok\n").await?;
        Ok(dest)
    }
}

/// Mojang 运行时平台键（索引顶层键）；空 = 无分发。与上游 sunrise-prepare
/// install_runtime 的映射一致：linux 的 aarch64 无官方分发（Android 走
/// Termux），mac arm64 用独立键 mac-os-arm64，windows 键必带架构后缀
/// （顶层没有裸 "windows" 键）。
fn java_runtime_platform() -> String {
    match (crate::platform::host_os(), std::env::consts::ARCH) {
        (crate::platform::HostOs::Linux, "x86_64") => "linux".into(),
        (crate::platform::HostOs::Linux, "x86") => "linux-i386".into(),
        (crate::platform::HostOs::Macos, "aarch64") => "mac-os-arm64".into(),
        (crate::platform::HostOs::Macos, "x86_64") => "mac-os".into(),
        (crate::platform::HostOs::Windows, "x86_64") => "windows-x64".into(),
        (crate::platform::HostOs::Windows, "aarch64") => "windows-arm64".into(),
        (crate::platform::HostOs::Windows, "x86") => "windows-x86".into(),
        _ => String::new(),
    }
}

/// 从 Mojang 运行时 manifest 组装下载任务。注意 manifest.files 是
/// 「路径 → 条目」字典（不是数组，与 version JSON 的 libraries 不同）；
/// 条目 type=="file" 且 downloads.raw 提供 url/sha1/size；executable==true
/// 的（bin/java、bin/javac…）落盘后要补执行位。返回（下载任务，需 chmod
/// 的文件）。
fn java_runtime_tasks(
    manifest: &serde_json::Value,
    dest: &Path,
) -> Result<(Vec<DownloadTask>, Vec<PathBuf>)> {
    let files = manifest
        .get("files")
        .and_then(|f| f.as_object())
        .ok_or_else(|| Error::Other("sunrise: 运行时 manifest 缺 files".into()))?;
    let mut tasks = Vec::new();
    let mut exec_files = Vec::new();
    for (path, f) in files {
        let ftype = f.get("type").and_then(|t| t.as_str()).unwrap_or("");
        if ftype != "file" {
            continue;
        }
        let raw = f.get("downloads").and_then(|d| d.get("raw"));
        let url = raw.and_then(|r| r.get("url")).and_then(|u| u.as_str());
        let sha1 = raw.and_then(|r| r.get("sha1")).and_then(|s| s.as_str());
        let size = raw.and_then(|r| r.get("size")).and_then(|s| s.as_u64());
        let (Some(url), Some(sha1)) = (url, sha1) else {
            continue;
        };
        tasks.push(DownloadTask {
            source: Source::Url(url.to_string()),
            dest: dest.join(path),
            hash: Some(HashSpec::sha1(sha1)),
            size,
            label: format!("sunrise:jdk:{path}"),
        });
        if f.get("executable")
            .and_then(|e| e.as_bool())
            .unwrap_or(false)
        {
            exec_files.push(dest.join(path));
        }
    }
    Ok((tasks, exec_files))
}

/// manifest 以 "executable": true 标记 bin/java 等可执行文件；下载器只落
/// 文件不动权限位，这里统一补 +x，否则 exporter JVM 无法 exec（上游
/// runtime_in 直接跑 <home>/bin/java）。
#[cfg(unix)]
async fn mark_executable(files: &[PathBuf]) {
    use std::os::unix::fs::PermissionsExt;
    for p in files {
        if let Ok(meta) = tokio::fs::metadata(p).await {
            let mut perm = meta.permissions();
            perm.set_mode(perm.mode() | 0o755);
            let _ = tokio::fs::set_permissions(p, perm).await;
        }
    }
}
#[cfg(not(unix))]
async fn mark_executable(_files: &[PathBuf]) {}

// ---------------------------------------------------------------------------
// 状态 & 启动
// ---------------------------------------------------------------------------

/// 集成状态（UI 直读）。
#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SunriseStatus {
    /// 钉住版本（"26.3"）。
    pub version: String,
    /// 版本 JSON 已落盘。
    pub version_json_ok: bool,
    /// client jar 已落盘。
    pub client_jar_ok: bool,
    /// server jar 已落盘。
    pub server_jar_ok: bool,
    /// 资产对象：已就绪 / 总数（读索引 + 目录探测，轻量）。
    pub assets_ready: u64,
    pub assets_total: u64,
    /// 未就绪资产名单（最多 3 个逻辑名，用于 UI/事件日志直接展示哪个文件缺失）。
    pub missing_examples: Vec<String>,
    /// 修补产物存在（sunrise-resources.json）。
    pub prepared: bool,
    /// 修补 stamp 的 OUTPUT_VERSION（有则显示）。
    pub prepare_output_version: Option<String>,
    /// sunrise-prepare 二进制可用。
    pub prepare_bin_ok: bool,
    /// sunrise-game 二进制可用。
    pub game_bin_ok: bool,
}

/// 轻量状态探测（无网络）。
pub fn status() -> SunriseStatus {
    let pins = pins();
    let mut st = SunriseStatus {
        version: pins.version.clone(),
        version_json_ok: version_json_path().is_file(),
        client_jar_ok: client_jar_path().is_file(),
        server_jar_ok: server_jar_path().is_file(),
        prepare_bin_ok: find_prepare_bin(None).is_some(),
        game_bin_ok: find_game_bin(None).is_some(),
        ..Default::default()
    };
    // 资产计数：读索引 JSON，逐对象 stat（约数千次，移动端可承受；失败即 0）。
    if let Some(index_id) = asset_index_id_on_disk() {
        if let Ok(text) = std::fs::read_to_string(asset_index_path(&index_id)) {
            if let Ok(index) = serde_json::from_str::<AssetIndex>(&text) {
                st.assets_total = index.objects.len() as u64;
                st.assets_ready = index
                    .objects
                    .iter()
                    .filter(|(name, o)| {
                        let h2 = o.hash.get(..2).unwrap_or_default();
                        let ok = assets_dir()
                            .join("objects")
                            .join(h2)
                            .join(&o.hash)
                            .is_file();
                        if !ok && st.missing_examples.len() < 3 {
                            st.missing_examples.push((*name).clone());
                        }
                        ok
                    })
                    .count() as u64;
            }
        }
    }
    st.prepared = resources_manifest_path().is_file();
    if let Ok(text) = std::fs::read_to_string(prepare_stamp_path()) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            st.prepare_output_version = v
                .get("output_version")
                .or_else(|| v.get("OUTPUT_VERSION"))
                .and_then(|s| s.as_str())
                .map(String::from);
        }
    }
    st
}

fn asset_index_id_on_disk() -> Option<String> {
    let idx_dir = assets_dir().join("indexes");
    for entry in std::fs::read_dir(idx_dir).ok()? {
        let Ok(entry) = entry else { continue };
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.ends_with(".json") {
            return Some(name.trim_end_matches(".json").to_string());
        }
    }
    None
}

/// 查找 sunrise-game 二进制（env QUARTZ_SUNRISE_GAME → bin_dir → PATH）。
pub fn find_game_bin(explicit: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = explicit {
        if p.is_file() {
            return Some(p.to_path_buf());
        }
    }
    if let Ok(p) = std::env::var("QUARTZ_SUNRISE_GAME") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }
    let bundled = bin_dir().join(exe_name("sunrise-game"));
    if bundled.is_file() {
        return Some(bundled);
    }
    which_sunrise("sunrise-game")
}

/// 启动参数（官方 Launch API v0.1.1）。
#[derive(Debug, Clone)]
pub struct LaunchOptions {
    /// 二进制；缺省按 [`find_game_bin`] 查找。
    pub game_bin: Option<PathBuf>,
    pub width: u32,
    pub height: u32,
    /// 额外参数（如 --headless / 账号参数）。
    pub extra_args: Vec<String>,
}

impl Default for LaunchOptions {
    fn default() -> Self {
        Self {
            game_bin: None,
            width: 1280,
            height: 720,
            extra_args: Vec::new(),
        }
    }
}

/// 装配 sunrise-game 启动命令（不执行）。
pub fn launch_command(opts: &LaunchOptions) -> Result<std::process::Command> {
    let bin = find_game_bin(opts.game_bin.as_deref()).ok_or_else(|| {
        Error::Other("sunrise: 未找到 sunrise-game（请安装 bin/ 下的官方二进制）".into())
    })?;
    if !resources_manifest_path().is_file() {
        return Err(Error::Other(
            "sunrise: 修补产物不存在 —— 请先完成修补/导入 .local/sunrise-client/26.3".into(),
        ));
    }
    let home = dir().join("home");
    let game_dir = dir().join("game");
    std::fs::create_dir_all(&home)?;
    std::fs::create_dir_all(&game_dir)?;
    let _ = sync_active_account(&game_dir);
    let _ = sync_sunrise_mods(&game_dir);
    let session_file = write_sunrise_session_file(&home);
    let mut cmd = std::process::Command::new(bin);
    cmd.current_dir(&home)
        .env("SUNRISE_HOME", &home)
        .arg("--resources")
        .arg(resources_dir())
        .arg("--game-dir")
        .arg(&game_dir)
        .arg("--home")
        .arg(&home)
        .arg("--width")
        .arg(opts.width.to_string())
        .arg("--height")
        .arg(opts.height.to_string());
    if let Some(ref session_path) = session_file {
        cmd.arg("--session-file").arg(session_path);
    }
    cmd.args(&opts.extra_args);
    Ok(cmd)
}


// ---------------------------------------------------------------------------
// Sunrise 账号同步与高级选项读写（options.txt / sunrise-graphics.txt / sunrise-extras.txt）
// ---------------------------------------------------------------------------

/// 将启动器当前选中账号的用户名同步写入 `<game_dir>/sunrise-player.txt`。
/// Sunrise 原生从该文件读取玩家名（当未传 `--name`/`--session-file` 时）。
/// 返回写入的用户名（无选中账号时返回 None）。
pub fn sync_active_account(game_dir: &Path) -> Option<String> {
    let acc = crate::auth::active_account().ok().flatten()?;
    let name = acc.username.trim();
    if name.is_empty() {
        return None;
    }
    let _ = std::fs::create_dir_all(game_dir);
    let _ = std::fs::write(game_dir.join("horizon-player.txt"), format!("{name}\n"));
    Some(name.to_string())
}

/// 为当前选中的微软账号生成 Sunrise 一次性会话文件（`<home>/sunrise-session.json`）。
/// Sunrise 通过 `--session-file` 或 `SUNRISE_SESSION_FILE` 读取该文件（要求 Unix 0o600 权限且
/// 120s 内新鲜），读取后引擎会立即删除。非微软账号或令牌无效时清理旧文件并返回 `None`。
pub fn write_sunrise_session_file(home: &Path) -> Option<PathBuf> {
    let path = home.join("sunrise-session.json");
    let _ = std::fs::remove_file(&path);
    let acc = crate::auth::active_account().ok().flatten()?;
    write_sunrise_session_file_for_account(home, &acc)
}

fn write_sunrise_session_file_for_account(
    home: &Path,
    acc: &crate::auth::Account,
) -> Option<PathBuf> {
    if !matches!(acc.kind, crate::auth::AccountKind::Microsoft) {
        return None;
    }
    let name = acc.username.trim();
    let token = acc.access_token.trim();
    let uuid = acc.uuid.trim();
    if name.is_empty() || token.is_empty() || token == "0" || uuid.is_empty() {
        return None;
    }
    let _ = std::fs::create_dir_all(home);
    let path = home.join("sunrise-session.json");
    let mut payload = serde_json::json!({
        "name": name,
        "uuid": uuid,
        "access_token": token,
        "user_type": "msa",
    });
    if let Some(xuid) = crate::auth::microsoft::extract_xuid_from_jwt(token) {
        if let Some(obj) = payload.as_object_mut() {
            obj.insert("xuid".into(), serde_json::Value::String(xuid));
        }
    }
    let text = serde_json::to_string(&payload).ok()?;
    std::fs::write(&path, text).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).ok()?;
    }
    Some(path)
}

/// Sunrise 引擎高级选项（直接映射上游三份配置文件：`options.txt`、`sunrise-graphics.txt`、`sunrise-extras.txt`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SunriseOptions {
    // ---- options.txt（原版 26.3 选项）----
    pub render_distance: u32,
    pub simulation_distance: u32,
    pub max_fps: u32,
    pub vsync: bool,
    pub fov: u32,
    pub gui_scale: u32,
    pub graphics_preset: String,
    pub clouds: String,
    pub particles: u8,
    pub smooth_lighting: bool,
    pub entity_shadows: bool,
    pub mipmap_levels: u32,
    pub gamma: f64,
    pub lang: String,

    // ---- sunrise-graphics.txt（Sunrise 专属渲染与性能）----
    pub preset: String,
    pub lod_distance: u32,
    pub far_detail: String,
    pub resolution_scale: u32,
    pub dynamic_resolution: bool,
    pub target_fps: u32,
    pub cave_culling: bool,
    pub gpu_culling: String,
    pub entity_culling: String,
    pub particle_culling: String,
    pub leaf_culling: String,
    pub workers: u32,
    pub parallel_tick: String,
    pub fxaa: bool,
    pub taa: bool,
    pub upscaling: String,
    pub frame_generation: String,
    pub hdr: String,
    pub battery_mode: bool,
    pub batch_translucent: bool,
    pub shadow_cache: bool,
    pub sky: bool,
    pub fog: bool,
    pub weather: bool,
    pub animated_textures: bool,
    pub picked_shader_pack: String,

    // ---- sunrise-extras.txt（Sunrise 便捷扩展）----
    pub fullbright: bool,
    pub dynamic_lights: bool,
    pub hide_block_particles: bool,
    pub sort: bool,
    pub mouse_tweaks: bool,
    pub pregen: bool,

    // ---- 只读扫描字段：shaderpacks/ 目录可用光影列表 ----
    #[serde(default)]
    pub available_shader_packs: Vec<String>,
}

impl Default for SunriseOptions {
    fn default() -> Self {
        Self {
            render_distance: 12,
            simulation_distance: 12,
            max_fps: 120,
            vsync: true,
            fov: 70,
            gui_scale: 0,
            graphics_preset: "fancy".into(),
            clouds: "true".into(),
            particles: 0,
            smooth_lighting: true,
            entity_shadows: true,
            mipmap_levels: 4,
            gamma: 0.5,
            lang: "zh_cn".into(),

            preset: "custom".into(),
            lod_distance: 0,
            far_detail: "full".into(),
            resolution_scale: 100,
            dynamic_resolution: false,
            target_fps: 60,
            cave_culling: true,
            gpu_culling: "off".into(),
            entity_culling: "off".into(),
            particle_culling: "off".into(),
            leaf_culling: "off".into(),
            workers: 0,
            parallel_tick: "off".into(),
            fxaa: false,
            taa: false,
            upscaling: "native".into(),
            frame_generation: "off".into(),
            hdr: "off".into(),
            battery_mode: false,
            batch_translucent: true,
            shadow_cache: false,
            sky: true,
            fog: true,
            weather: true,
            animated_textures: true,
            picked_shader_pack: String::new(),

            fullbright: false,
            dynamic_lights: false,
            hide_block_particles: false,
            sort: false,
            mouse_tweaks: false,
            pregen: false,

            available_shader_packs: Vec::new(),
        }
    }
}

fn parse_kv_file(path: &Path) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    if let Ok(text) = std::fs::read_to_string(path) {
        for line in text.lines() {
            if let Some((k, v)) = line.split_once(':') {
                map.insert(k.trim().to_string(), v.trim().to_string());
            }
        }
    }
    map
}

/// 非破坏性更新 `key:value` 文本文件：保留原有未知行、键位绑定和顺序，仅更新/追加给定键。
fn update_kv_file(path: &Path, updates: &[(&str, String)]) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let existing = std::fs::read_to_string(path).unwrap_or_default();
    let update_map: BTreeMap<&str, &str> =
        updates.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut out_lines: Vec<String> = Vec::new();

    for line in existing.lines() {
        if let Some((k, _)) = line.split_once(':') {
            let kt = k.trim();
            if let Some(new_v) = update_map.get(kt) {
                if seen.insert(kt.to_string()) {
                    out_lines.push(format!("{kt}:{new_v}"));
                }
                continue;
            }
        }
        out_lines.push(line.to_string());
    }
    for (k, v) in updates {
        if !seen.contains(*k) {
            out_lines.push(format!("{k}:{v}"));
        }
    }
    let mut content = out_lines.join("\n");
    if !content.is_empty() {
        content.push('\n');
    }
    std::fs::write(path, content)?;
    Ok(())
}

fn parse_bool(map: &BTreeMap<String, String>, key: &str, default: bool) -> bool {
    match map.get(key).map(String::as_str) {
        Some("true") => true,
        Some("false") => false,
        _ => default,
    }
}

fn parse_u32(map: &BTreeMap<String, String>, key: &str, default: u32) -> u32 {
    map.get(key)
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(default)
}

fn scan_shader_packs(game_dir: &Path) -> Vec<String> {
    let dir = game_dir.join("shaderpacks");
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || name.ends_with(".disabled") || name.ends_with(".txt") {
                continue;
            }
            if e.path().is_dir() || name.ends_with(".zip") {
                out.push(name);
            }
        }
    }
    out.sort();
    out
}

/// 读取 `<game_dir>` 下的 Sunrise 高级选项（`options.txt` + `sunrise-graphics.txt` + `sunrise-extras.txt`）。
pub fn load_options(game_dir: &Path) -> SunriseOptions {
    let mut o = SunriseOptions::default();
    let opt = parse_kv_file(&game_dir.join("options.txt"));
    let gfx_path = game_dir.join("horizon-graphics.txt");
    let gfx = if gfx_path.is_file() {
        parse_kv_file(&gfx_path)
    } else {
        parse_kv_file(&game_dir.join("horizon-graphics.txt"))
    };
    let ext_path = game_dir.join("horizon-extras.txt");
    let ext = if ext_path.is_file() {
        parse_kv_file(&ext_path)
    } else {
        parse_kv_file(&game_dir.join("horizon-extras.txt"))
    };

    // options.txt
    o.render_distance = parse_u32(&opt, "renderDistance", o.render_distance).clamp(2, 128);
    o.simulation_distance = parse_u32(&opt, "simulationDistance", o.simulation_distance).clamp(5, 32);
    o.max_fps = parse_u32(&opt, "maxFps", o.max_fps).clamp(10, 260);
    o.vsync = parse_bool(&opt, "enableVsync", o.vsync);
    if let Some(fov_raw) = opt.get("fov").and_then(|v| v.parse::<f64>().ok()) {
        // Vanilla / Sunrise stores fov as (degrees - 70) / 40.
        let deg = (fov_raw * 40.0 + 70.0).round() as i32;
        o.fov = deg.clamp(30, 110) as u32;
    }
    o.gui_scale = parse_u32(&opt, "guiScale", o.gui_scale).min(6);
    if let Some(v) = opt.get("graphicsPreset") {
        if matches!(v.as_str(), "fast" | "fancy" | "fabulous" | "custom") {
            o.graphics_preset = v.clone();
        }
    }
    if let Some(v) = opt.get("renderClouds") {
        if matches!(v.as_str(), "false" | "fast" | "true") {
            o.clouds = v.clone();
        }
    }
    o.particles = parse_u32(&opt, "particles", o.particles as u32).min(2) as u8;
    o.smooth_lighting = parse_bool(&opt, "ao", o.smooth_lighting);
    o.entity_shadows = parse_bool(&opt, "entityShadows", o.entity_shadows);
    o.mipmap_levels = parse_u32(&opt, "mipmapLevels", o.mipmap_levels).min(4);
    if let Some(g) = opt.get("gamma").and_then(|v| v.parse::<f64>().ok()) {
        o.gamma = g.clamp(0.0, 1.0);
    }
    if let Some(l) = opt.get("lang").filter(|s| !s.is_empty()) {
        o.lang = l.clone();
    }

    // sunrise-graphics.txt
    if let Some(v) = gfx.get("preset") {
        if matches!(
            v.as_str(),
            "full_performance" | "performance" | "balanced" | "quality" | "ultra" | "custom"
        ) {
            o.preset = v.clone();
        }
    }
    o.lod_distance = parse_u32(&gfx, "lodDistance", o.lod_distance).min(512);
    if let Some(v) = gfx.get("farDetail") {
        if matches!(v.as_str(), "full" | "reduced") {
            o.far_detail = v.clone();
        }
    }
    o.resolution_scale = parse_u32(&gfx, "resolutionScale", o.resolution_scale).clamp(50, 200);
    o.dynamic_resolution = parse_bool(&gfx, "dynamicResolution", o.dynamic_resolution);
    o.target_fps = parse_u32(&gfx, "targetFps", o.target_fps).clamp(30, 240);
    o.cave_culling = parse_bool(&gfx, "caveCulling", o.cave_culling);
    o.gpu_culling = match gfx.get("gpuCulling").map(String::as_str) {
        Some("true" | "on") => "on".into(),
        Some("auto") => "auto".into(),
        Some("false" | "off") => "off".into(),
        _ => o.gpu_culling,
    };
    o.entity_culling = match gfx.get("entityCulling").map(String::as_str) {
        Some("sync" | "synchronous" | "true") => "sync".into(),
        Some("async" | "asynchronous") => "async".into(),
        Some("off" | "false") => "off".into(),
        _ => o.entity_culling,
    };
    o.particle_culling = match gfx.get("particleCulling").map(String::as_str) {
        Some("sync" | "synchronous") => "sync".into(),
        Some("async" | "asynchronous") => "async".into(),
        Some("off") => "off".into(),
        _ => o.particle_culling,
    };
    if let Some(v) = gfx.get("leafCulling") {
        if matches!(
            v.as_str(),
            "off" | "hidden" | "solid" | "solid_aggressive" | "hollow"
        ) {
            o.leaf_culling = v.clone();
        }
    }
    o.workers = parse_u32(&gfx, "workers", o.workers).min(64);
    if let Some(v) = gfx.get("parallelTick") {
        if matches!(v.as_str(), "off" | "auto" | "on") {
            o.parallel_tick = v.clone();
        }
    }
    o.fxaa = parse_bool(&gfx, "fxaa", o.fxaa);
    o.taa = parse_bool(&gfx, "taa", o.taa);
    if let Some(v) = gfx.get("upscaling") {
        if matches!(
            v.as_str(),
            "native" | "quality" | "balanced" | "performance" | "ultraPerformance"
        ) {
            o.upscaling = v.clone();
        }
    }
    if let Some(v) = gfx.get("frameGeneration") {
        if matches!(v.as_str(), "off" | "fsr3.1" | "metalfx") {
            o.frame_generation = v.clone();
        }
    }
    o.hdr = match gfx.get("hdr").map(String::as_str) {
        Some("true" | "on") => "on".into(),
        Some("auto") => "auto".into(),
        Some("false" | "off") => "off".into(),
        _ => o.hdr,
    };
    o.battery_mode = parse_bool(&gfx, "batteryMode", o.battery_mode);
    o.batch_translucent = parse_bool(&gfx, "batchTranslucent", o.batch_translucent);
    o.shadow_cache = parse_bool(&gfx, "shadowCache", o.shadow_cache);
    o.sky = parse_bool(&gfx, "sky", o.sky);
    o.fog = parse_bool(&gfx, "fog", o.fog);
    o.weather = parse_bool(&gfx, "weather", o.weather);
    o.animated_textures = parse_bool(&gfx, "animatedTextures", o.animated_textures);
    if let Some(v) = gfx.get("pickedShaderPack") {
        o.picked_shader_pack = v.clone();
    }

    // sunrise-extras.txt
    o.fullbright = parse_bool(&ext, "fullbright", o.fullbright);
    o.dynamic_lights = parse_bool(&ext, "dynamicLights", o.dynamic_lights);
    o.hide_block_particles = parse_bool(&ext, "hideBlockParticles", o.hide_block_particles);
    o.sort = parse_bool(&ext, "sort", o.sort);
    o.mouse_tweaks = parse_bool(&ext, "mouseTweaks", o.mouse_tweaks);
    o.pregen = parse_bool(&ext, "pregen", o.pregen);

    o.available_shader_packs = scan_shader_packs(game_dir);
    o
}

/// 将 Sunrise 高级选项非破坏性写回 `<game_dir>` 下三份配置文件。
pub fn save_options(game_dir: &Path, o: &SunriseOptions) -> Result<()> {
    let b = |v: bool| if v { "true".to_string() } else { "false".to_string() };
    let fov_encoded = format!("{:.4}", (o.fov.clamp(30, 110) as f64 - 70.0) / 40.0);
    let gamma_str = format!("{:.2}", o.gamma.clamp(0.0, 1.0));
    let gpu_cull_val = match o.gpu_culling.as_str() {
        "on" | "true" => "true",
        "auto" => "auto",
        _ => "false",
    };
    let hdr_val = match o.hdr.as_str() {
        "on" | "true" => "true",
        "auto" => "auto",
        _ => "false",
    };

    update_kv_file(
        &game_dir.join("options.txt"),
        &[
            ("renderDistance", o.render_distance.clamp(2, 128).to_string()),
            (
                "simulationDistance",
                o.simulation_distance.clamp(5, 32).to_string(),
            ),
            ("maxFps", o.max_fps.clamp(10, 260).to_string()),
            ("enableVsync", b(o.vsync)),
            ("fov", fov_encoded),
            ("guiScale", o.gui_scale.min(6).to_string()),
            ("graphicsPreset", o.graphics_preset.clone()),
            ("renderClouds", o.clouds.clone()),
            ("particles", o.particles.min(2).to_string()),
            ("ao", b(o.smooth_lighting)),
            ("entityShadows", b(o.entity_shadows)),
            ("mipmapLevels", o.mipmap_levels.min(4).to_string()),
            ("gamma", gamma_str),
            ("lang", o.lang.clone()),
        ],
    )?;

    update_kv_file(
        &game_dir.join("horizon-graphics.txt"),
        &[
            ("preset", o.preset.clone()),
            ("lodDistance", o.lod_distance.min(512).to_string()),
            ("farDetail", o.far_detail.clone()),
            (
                "resolutionScale",
                o.resolution_scale.clamp(50, 200).to_string(),
            ),
            ("dynamicResolution", b(o.dynamic_resolution)),
            ("targetFps", o.target_fps.clamp(30, 240).to_string()),
            ("caveCulling", b(o.cave_culling)),
            ("gpuCulling", gpu_cull_val.to_string()),
            ("entityCulling", o.entity_culling.clone()),
            ("particleCulling", o.particle_culling.clone()),
            ("leafCulling", o.leaf_culling.clone()),
            ("workers", o.workers.min(64).to_string()),
            ("parallelTick", o.parallel_tick.clone()),
            ("fxaa", b(o.fxaa)),
            ("taa", b(o.taa)),
            ("upscaling", o.upscaling.clone()),
            ("frameGeneration", o.frame_generation.clone()),
            ("hdr", hdr_val.to_string()),
            ("batteryMode", b(o.battery_mode)),
            ("batchTranslucent", b(o.batch_translucent)),
            ("shadowCache", b(o.shadow_cache)),
            ("sky", b(o.sky)),
            ("fog", b(o.fog)),
            ("weather", b(o.weather)),
            ("animatedTextures", b(o.animated_textures)),
            ("pickedShaderPack", o.picked_shader_pack.clone()),
        ],
    )?;

    let extras_pairs = [
        ("fullbright", b(o.fullbright)),
        ("dynamicLights", b(o.dynamic_lights)),
        ("hideBlockParticles", b(o.hide_block_particles)),
        ("sort", b(o.sort)),
        ("mouseTweaks", b(o.mouse_tweaks)),
        ("pregen", b(o.pregen)),
    ];
    update_kv_file(&game_dir.join("horizon-extras.txt"), &extras_pairs)?;
    let _ = update_kv_file(&game_dir.join("sunrise-extras.txt"), &extras_pairs);
    let _ = std::fs::copy(
        game_dir.join("horizon-graphics.txt"),
        game_dir.join("sunrise-graphics.txt"),
    );

    Ok(())
}

// ---------------------------------------------------------------------------
// 测试（离线，纯函数为主）
// ---------------------------------------------------------------------------

/// Sunrise 模组包（`.smod` / `.hmod`）的移动端兼容性体检结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SunriseModCompat {
    pub badge: &'static str,
    /// `"ok"` | `"warn"` | `"err"`
    pub level: &'static str,
    pub note: &'static str,
}

/// 解析 WASM 二进制的 Import Section（section id = 2），返回 `(module, name)` 列表。
/// 纯 Rust 零额外依赖，避免把整个 wasmparser 拖进 quartz-core。
fn parse_wasm_imports(bytes: &[u8]) -> Option<Vec<(String, String)>> {
    if bytes.len() < 8 || &bytes[0..4] != b"\0asm" {
        return None;
    }
    fn read_uleb(buf: &[u8], pos: &mut usize) -> Option<u32> {
        let mut res: u32 = 0;
        let mut shift = 0u32;
        loop {
            let b = *buf.get(*pos)?;
            *pos += 1;
            res |= ((b & 0x7f) as u32) << shift;
            if b & 0x80 == 0 {
                return Some(res);
            }
            shift += 7;
            if shift >= 35 {
                return None;
            }
        }
    }
    fn read_str(buf: &[u8], pos: &mut usize) -> Option<String> {
        let len = read_uleb(buf, pos)? as usize;
        let slice = buf.get(*pos..(*pos + len))?;
        *pos += len;
        std::str::from_utf8(slice).ok().map(str::to_string)
    }
    let mut pos = 8usize;
    while pos < bytes.len() {
        let sec_id = *bytes.get(pos)?;
        pos += 1;
        let sec_len = read_uleb(bytes, &mut pos)? as usize;
        let sec_end = pos.checked_add(sec_len)?;
        if sec_end > bytes.len() {
            return None;
        }
        if sec_id == 2 {
            let count = read_uleb(bytes, &mut pos)?;
            let mut out = Vec::with_capacity((count as usize).min(256));
            for _ in 0..count {
                let module = read_str(bytes, &mut pos)?;
                let name = read_str(bytes, &mut pos)?;
                let kind = *bytes.get(pos)?;
                pos += 1;
                match kind {
                    0x00 => {
                        let _ = read_uleb(bytes, &mut pos)?;
                    }
                    0x01 => {
                        pos = pos.checked_add(1)?;
                        let flags = *bytes.get(pos)?;
                        pos += 1;
                        let _ = read_uleb(bytes, &mut pos)?;
                        if flags & 1 != 0 {
                            let _ = read_uleb(bytes, &mut pos)?;
                        }
                    }
                    0x02 => {
                        let flags = *bytes.get(pos)?;
                        pos += 1;
                        let _ = read_uleb(bytes, &mut pos)?;
                        if flags & 1 != 0 {
                            let _ = read_uleb(bytes, &mut pos)?;
                        }
                    }
                    0x03 => {
                        pos = pos.checked_add(2)?;
                    }
                    0x04 => {
                        pos = pos.checked_add(1)?;
                        let _ = read_uleb(bytes, &mut pos)?;
                    }
                    _ => return Some(out),
                }
                out.push((module, name));
                if pos > sec_end {
                    return None;
                }
            }
            return Some(out);
        }
        pos = sec_end;
    }
    Some(Vec::new())
}

/// 体检单个 `.smod` / `.hmod` 模组文件（含 `.disabled` 后缀）或解压目录，
/// 区分：纯内容 `.smod`、Sunrise SDK WASM、仅桌面端编译的原生 Rust 源码模组、Horizon 旧版 ABI `.hmod`。
pub fn inspect_sunrise_mod(path: &Path) -> Option<SunriseModCompat> {
    use std::io::Read;
    let file_name = path.file_name()?.to_string_lossy();
    let clean_name = file_name.strip_suffix(".disabled").unwrap_or(&file_name);
    if !path.is_dir() && !is_sunrise_mod_package(clean_name) {
        return None;
    }

    let mut manifest_text = String::new();
    let has_cargo;
    let mut wasm_bytes: Option<Vec<u8>> = None;

    if path.is_dir() {
        for name in ["sunrise-mod.toml", "horizon-mod.toml"] {
            let mf = path.join(name);
            if mf.is_file() {
                if let Ok(t) = std::fs::read_to_string(mf) {
                    manifest_text = t;
                    break;
                }
            }
        }
        has_cargo = path.join("Cargo.toml").is_file();
        let wp = path.join("mod.wasm");
        if wp.is_file() {
            if let Ok(f) = std::fs::File::open(wp) {
                let mut buf = Vec::new();
                let _ = f.take(2 * 1024 * 1024).read_to_end(&mut buf);
                wasm_bytes = Some(buf);
            }
        }
    } else {
        let file = std::fs::File::open(path).ok()?;
        let mut zip = zip::ZipArchive::new(file).ok()?;
        for name in ["sunrise-mod.toml", "horizon-mod.toml"] {
            if let Ok(entry) = zip.by_name(name) {
                let _ = entry.take(64 * 1024).read_to_string(&mut manifest_text);
                break;
            }
        }
        has_cargo = zip.by_name("Cargo.toml").is_ok();
        if let Ok(entry) = zip.by_name("mod.wasm") {
            let mut buf = Vec::new();
            let _ = entry.take(2 * 1024 * 1024).read_to_end(&mut buf);
            wasm_bytes = Some(buf);
        };
    }

    let has_native_section = manifest_text
        .lines()
        .any(|l| l.split('#').next().unwrap_or("").trim() == "[native]");

    if let Some(wasm) = wasm_bytes {
        let imports = parse_wasm_imports(&wasm).unwrap_or_default();
        let is_legacy_horizon = imports.iter().any(|(m, n)| {
            m == "horizon" && (n == "host" || n == "host_reply")
        });
        let has_extra_horizon = imports.iter().any(|(m, n)| {
            m == "horizon" && n != "host" && n != "host_reply"
        });
        if is_legacy_horizon {
            if has_extra_horizon {
                return Some(SunriseModCompat {
                    badge: "Horizon 过渡 ABI",
                    level: "warn",
                    note: "此 .hmod 除 horizon::host 外还导入了扩展 horizon::Host::* 符号，部分接口可能无法在 Sunrise 26.3 兼容桥中映射",
                });
            }
            return Some(SunriseModCompat {
                badge: "Horizon v1 兼容桥",
                level: "ok",
                note: "已通过内置 Horizon ABI v1 兼容桥与 Rust v0 符号归一化支持在 Sunrise 26.3 移动端直接加载",
            });
        }
        return Some(SunriseModCompat {
            badge: "WASM · 移动端可用",
            level: "ok",
            note: "Sunrise SDK WASM 模组，无需 JIT，支持 iOS pulley64 解释器与全平台运行",
        });
    }

    if has_native_section || has_cargo {
        return Some(SunriseModCompat {
            badge: "仅桌面编译",
            level: "warn",
            note: "原生 Rust 源码模组（需桌面端/CI 预编译为原生库），在 iOS/Android 移动端不会执行代码（无物品与界面）",
        });
    }

    if !manifest_text.is_empty() {
        return Some(SunriseModCompat {
            badge: "内容模组 · 移动端可用",
            level: "ok",
            note: "纯内容数据包/材质 .smod，无需 JIT 与编译，可在 iOS/Android 直接生效",
        });
    }

    None
}

/// 从 `.smod` / `.hmod` 归档或解压目录中读取 `sunrise-mod.toml` / `horizon-mod.toml` 的 `id` 字段。
fn extract_sunrise_mod_id(path: &Path) -> Option<String> {
    use std::io::Read;
    let parse_toml_id = |text: &str| -> Option<String> {
        for raw in text.lines() {
            let line = raw.split('#').next().unwrap_or("").trim();
            if line.starts_with('[') {
                // 仅读取顶层键，遇到表头（如 [native] / [wasm]）即停止
                break;
            }
            if let Some((k, v)) = line.split_once('=') {
                if k.trim() == "id" {
                    let val = v.trim().trim_matches(|c| c == '"' || c == '\'').trim();
                    if !val.is_empty()
                        && val
                            .bytes()
                            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
                    {
                        return Some(val.to_string());
                    }
                }
            }
        }
        None
    };

    if path.is_dir() {
        for name in ["sunrise-mod.toml", "horizon-mod.toml"] {
            let mf = path.join(name);
            if mf.is_file() {
                if let Ok(text) = std::fs::read_to_string(mf) {
                    if let Some(id) = parse_toml_id(&text) {
                        return Some(id);
                    }
                }
            }
        }
        return None;
    }

    let file = std::fs::File::open(path).ok()?;
    let mut zip = zip::ZipArchive::new(file).ok()?;
    for name in ["sunrise-mod.toml", "horizon-mod.toml"] {
        if let Ok(entry) = zip.by_name(name) {
            let mut text = String::new();
            let _ = entry.take(64 * 1024).read_to_string(&mut text);
            if let Some(id) = parse_toml_id(&text) {
                return Some(id);
            }
        }
    }
    None
}

fn is_sunrise_mod_package(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".smod") || lower.ends_with(".hmod")
}

fn update_sunrise_mods_txt<F>(game_dir: &Path, mut update: F)
where
    F: FnMut(&mut Vec<String>),
{
    let list_path = game_dir.join("horizon-mods.txt");
    let orig = std::fs::read_to_string(&list_path).unwrap_or_default();
    let mut lines: Vec<String> = orig.lines().map(str::to_string).collect();
    let before = lines.clone();
    update(&mut lines);
    if lines != before {
        let mut out = lines.join("\n");
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        let _ = std::fs::create_dir_all(game_dir);
        let _ = std::fs::write(&list_path, out);
    }
}

fn set_mod_line(lines: &mut Vec<String>, id: &str, enabled: bool, overwrite_existing: bool) {
    let key = format!("mod.{id}:");
    let target = format!("mod.{id}:{}", if enabled { "true" } else { "false" });
    if let Some(pos) = lines.iter().position(|l| l.trim_start().starts_with(&key)) {
        if overwrite_existing {
            lines[pos] = target;
        }
    } else {
        lines.push(target);
    }
}

/// 迁移旧版 `<game_dir>/mods/` 至 `<game_dir>/sunrise-mods/`，并同步 `sunrise-mods.txt`。
///
/// Sunrise 引擎只扫描 `<game_dir>/sunrise-mods/`（且默认关闭所有外部模组，需 `sunrise-mods.txt`
/// 中记录 `mod.<id>:true`）。本函数保证：
/// 1) 此前误装到 `game/mods/` 的 `.smod`/`.hmod` 无损迁入 `game/sunrise-mods/`；
/// 2) `sunrise-mods/` 中未 `.disabled` 的模组若尚未在 `sunrise-mods.txt` 记录，自动写入 `mod.<id>:true`；
/// 3) 启动器中 `.disabled` 的模组在 `sunrise-mods.txt` 中同步为 `mod.<id>:false`。
///
/// 返回迁移的文件数。
pub fn sync_sunrise_mods(game_dir: &Path) -> usize {
    let horizon_mods = game_dir.join("horizon-mods");
    let mut moved = 0usize;
    for legacy_name in ["mods", "sunrise-mods"] {
        let legacy_dir = game_dir.join(legacy_name);
        if legacy_dir.is_dir() {
            let before = moved;
            merge_move_non_clobber(&legacy_dir, &horizon_mods, &mut moved);
            if moved > before {
                #[cfg(not(test))]
                crate::eventlog::event(
                    "RUSTMC",
                    &format!(
                        "已将 {} 个模组从旧目录 game/{legacy_name} 迁移至 game/horizon-mods",
                        moved - before
                    ),
                );
            }
        }
    }

    let Ok(rd) = std::fs::read_dir(&horizon_mods) else {
        return moved;
    };
    let mut active_ids: Vec<String> = Vec::new();
    let mut disabled_ids: Vec<String> = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(base_name) = name.strip_suffix(".disabled") {
            if is_sunrise_mod_package(base_name) || path.is_dir() {
                if let Some(id) = extract_sunrise_mod_id(&path) {
                    disabled_ids.push(id);
                }
            }
        } else if is_sunrise_mod_package(&name)
            || (path.is_dir()
                && (path.join("sunrise-mod.toml").is_file()
                    || path.join("horizon-mod.toml").is_file()))
        {
            if let Some(id) = extract_sunrise_mod_id(&path) {
                active_ids.push(id);
            }
        }
    }

    if !active_ids.is_empty() || !disabled_ids.is_empty() {
        update_sunrise_mods_txt(game_dir, |lines| {
            for id in &active_ids {
                set_mod_line(lines, id, true, false);
            }
            for id in &disabled_ids {
                // 若文件已被重命名为 .disabled，同步禁用状态
                set_mod_line(lines, id, false, true);
            }
        });
    }
    moved
}

/// 在 `sunrise-mods.txt` 中显式更新指定模组文件的启用状态（供启动器禁用/启用按钮调用）。
pub fn set_sunrise_mod_enabled(game_dir: &Path, mod_file_name: &str, enabled: bool) {
    let path = game_dir.join("horizon-mods").join(mod_file_name);
    let Some(id) = extract_sunrise_mod_id(&path) else {
        return;
    };
    update_sunrise_mods_txt(game_dir, |lines| {
        set_mod_line(lines, &id, enabled, true);
    });
}

#[cfg(test)]
mod tests {

    #[test]
    fn sunrise_options_roundtrip_preserves_unknown_keys() {
        let dir = std::env::temp_dir().join(format!(
            "quartz-sunrise-opts-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("shaderpacks")).unwrap();
        std::fs::write(dir.join("shaderpacks/BSL_v8.zip"), b"pk").unwrap();
        std::fs::write(
            dir.join("options.txt"),
            "key_key.jump:key.keyboard.space\nrenderDistance:8\n",
        )
        .unwrap();

        let mut opts = super::load_options(&dir);
        assert_eq!(opts.render_distance, 8);
        assert_eq!(opts.available_shader_packs, vec!["BSL_v8.zip".to_string()]);

        opts.render_distance = 16;
        opts.fov = 90;
        opts.lod_distance = 128;
        opts.gpu_culling = "auto".into();
        opts.fullbright = true;
        opts.picked_shader_pack = "BSL_v8.zip".into();
        super::save_options(&dir, &opts).unwrap();

        let reloaded = super::load_options(&dir);
        assert_eq!(reloaded.render_distance, 16);
        assert_eq!(reloaded.fov, 90);
        assert_eq!(reloaded.lod_distance, 128);
        assert_eq!(reloaded.gpu_culling, "auto");
        assert!(reloaded.fullbright);
        assert_eq!(reloaded.picked_shader_pack, "BSL_v8.zip");

        let raw = std::fs::read_to_string(dir.join("options.txt")).unwrap();
        assert!(raw.contains("key_key.jump:key.keyboard.space"));
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn ensure_fluid_state_definitions_patches_legacy_behaviour_json() {
        let dir = std::env::temp_dir().join(format!(
            "quartz-sunrise-fluid-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("block-behaviours.json");
        std::fs::write(
            &path,
            r#"{"blocks":[],"states":[],"items":{},"fluids":["minecraft:empty","minecraft:flowing_water","minecraft:water","minecraft:flowing_lava","minecraft:lava"],"fire":{}}"#,
        )
        .unwrap();

        assert!(super::ensure_fluid_state_definitions(&dir).unwrap());
        // Second call is a fast no-op
        assert!(!super::ensure_fluid_state_definitions(&dir).unwrap());

        let doc: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let defs = doc["fluid_state_definitions"].as_object().unwrap();
        assert_eq!(defs.len(), 5);
        assert_eq!(defs["minecraft:empty"]["default"]["id"], "minecraft:empty");
        assert_eq!(defs["minecraft:water"]["default"]["properties"]["falling"], "false");
        assert_eq!(defs["minecraft:flowing_water"]["default"]["properties"]["level"], "1");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ensure_creative_inventory_schema4_upgrades_legacy_v3() {
        let dir = std::env::temp_dir().join(format!(
            "quartz-sunrise-creative-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("creative-inventory.json");
        std::fs::write(
            &path,
            r#"{"schema":3,"tabs":[{"id":"minecraft:building_blocks","type":"CATEGORY","items":["minecraft:stone","{count:1,id:\"minecraft:oak_planks\"}"]},{"id":"minecraft:search","type":"SEARCH"}]}"#,
        )
        .unwrap();

        assert!(super::ensure_creative_inventory_schema4(&dir).unwrap());
        assert!(!super::ensure_creative_inventory_schema4(&dir).unwrap());

        let doc: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(doc["schema"], 4);
        assert!(doc["item_features"].is_object());
        assert!(doc["potion_features"].is_object());
        assert_eq!(doc["tabs"][0]["build"][0]["kind"], "stack");
        assert_eq!(doc["tabs"][0]["build"][0]["visibility"], "PARENT_AND_SEARCH_TABS");
        assert_eq!(doc["tabs"][0]["build"][0]["snbt"], r#"{count:1,id:"minecraft:stone"}"#);
        assert_eq!(doc["tabs"][0]["items"].as_array().unwrap().len(), 2);
        assert_eq!(doc["tabs"][1]["build"].as_array().unwrap().len(), 0);

        // 验证已丢失 `items` 的旧 schema 4 文件会被自动回填，恢复 Horizon 26.3 原版分类
        std::fs::write(
            &path,
            r#"{"schema":4,"item_features":{},"potion_features":{},"tabs":[{"id":"minecraft:building_blocks","type":"CATEGORY","build":[{"visibility":"PARENT_AND_SEARCH_TABS","kind":"stack","snbt":"{count:1,id:\"minecraft:stone\"}"}]}]}"#,
        )
        .unwrap();
        assert!(super::ensure_creative_inventory_schema4(&dir).unwrap());
        assert!(!super::ensure_creative_inventory_schema4(&dir).unwrap());
        let backfilled: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            backfilled["tabs"][0]["items"][0],
            r#"{count:1,id:"minecraft:stone"}"#
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    use super::*;
    use crate::model::AssetObject;
    use serde_json::json;

    fn sample_version_json() -> String {
        json!({
            "id": VANILLA_VERSION,
            "type": "release",
            "mainClass": "net.minecraft.client.main.Main",
            "assetIndex": {
                "id": "99",
                "url": "https://piston-meta.mojang.com/v1/assets/99/index.json",
                "sha1": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                "totalSize": 100
            },
            "libraries": [
                {
                    "name": "org.lwjgl:lwjgl-freetype:3.4.3-mojang-2.15.0",
                    "downloads": {
                        "artifact": {
                            "path": "org/lwjgl/lwjgl-freetype/3.4.3-mojang-2.15.0/lwjgl-freetype-3.4.3-mojang-2.15.0.jar",
                            "url": "https://libraries.minecraft.net/x.jar",
                            "sha1": "1111111111111111111111111111111111111111",
                            "size": 10
                        }
                    }
                }
            ],
            "downloads": {
                "client": {
                    "url": "https://piston-data.mojang.com/client.jar",
                    "sha1": CLIENT_SHA1,
                    "size": 100
                },
                "server": {
                    "url": "https://piston-data.mojang.com/server.jar",
                    "sha1": SERVER_SHA1,
                    "size": 100
                }
            },
            "javaVersion": { "majorVersion": 25, "component": "java-runtime-epsilon" },
            "releaseTime": "2026-11-25T00:00:00+00:00"
        })
        .to_string()
    }

    #[test]
    fn pins_parse_from_research_lock_shape() {
        let text = json!({
            "minecraft": {
                "version": "26.3",
                "manifest_sha1": MANIFEST_SHA1,
                "accepted_manifest_sha1": ["feedface0000000000000000000000000000000000"],
                "client_sha1": CLIENT_SHA1,
                "server_sha1": SERVER_SHA1,
                "libraries_sha256": LIBRARIES_SHA256,
                "java_component": JAVA_COMPONENT,
                "java_major": 25
            }
        })
        .to_string();
        let p = parse_pins(&text).expect("pins");
        assert_eq!(p.version, "26.3");
        assert_eq!(p.accepted_manifest_sha1.len(), 1);
        assert_eq!(p.java_major, 25);
    }

    #[test]
    fn other_text_never_accepted_without_pins() {
        let pins = Pins::default();
        let text = sample_version_json();
        // 该文本的 sha1 与 libraries digest 都对不上钉住值 => 必须拒绝。
        assert_eq!(accept_manifest(&pins, &text), ManifestAccept::Rejected);
    }

    #[test]
    fn version_json_url_contains_sha1_and_year_version() {
        let url = version_json_url(MANIFEST_SHA1);
        assert!(url.contains("/v1/packages/8696584e8d2da5726487597e6c5777480387ec22/26.3.json"));
        assert!(!url.contains("/1."));
    }

    #[test]
    fn asset_object_tasks_build_official_layout() {
        let index = AssetIndex {
            objects: BTreeMap::from([
                (
                    "minecraft/sounds/test.ogg".into(),
                    AssetObject {
                        hash: "abcd000000000000000000000000000000000000".into(),
                        size: 5,
                    },
                ),
                (
                    "pack.mcmeta".into(),
                    AssetObject {
                        hash: "ef12000000000000000000000000000000000000".into(),
                        size: 3,
                    },
                ),
            ]),
        };
        let tasks = asset_object_tasks(&index);
        assert_eq!(tasks.len(), 2);
        let sounds = tasks
            .iter()
            .find(|t| t.label == "sunrise:asset:minecraft/sounds/test.ogg")
            .expect("sounds task");
        assert_eq!(
            match &sounds.source {
                Source::Url(u) => u.clone(),
                _ => String::new(),
            },
            "https://resources.download.minecraft.net/ab/abcd000000000000000000000000000000000000"
        );
        assert!(sounds
            .dest
            .ends_with("objects/ab/abcd000000000000000000000000000000000000"));
        assert_eq!(
            sounds.hash.as_ref().unwrap().value,
            "abcd000000000000000000000000000000000000"
        );
    }

    #[test]
    fn jar_tasks_pin_client_and_server_sha1() {
        let vj: VersionJson = serde_json::from_str(&sample_version_json()).unwrap();
        let tasks = jar_tasks(&vj, true);
        assert_eq!(tasks.len(), 2);
        assert_eq!(tasks[0].hash.as_ref().unwrap().value, CLIENT_SHA1);
        assert_eq!(tasks[1].hash.as_ref().unwrap().value, SERVER_SHA1);
        let no_server = jar_tasks(&vj, false);
        assert_eq!(no_server.len(), 1);
    }

    #[test]
    fn library_tasks_label_prefixed() {
        let vj: VersionJson = serde_json::from_str(&sample_version_json()).unwrap();
        let tasks = library_tasks(&vj);
        assert_eq!(tasks.len(), 1);
        assert!(tasks[0].label.starts_with("sunrise:"));
    }

    #[test]
    fn java_runtime_manifest_is_path_keyed_object() {
        // Mojang epsilon manifest 真实形状：files 是「路径 → 条目」字典
        // （不是数组），executable 标记 bin/java —— 此前按数组解析
        // （as_array → None）必报「运行时 manifest 缺 files」。
        let manifest = json!({
            "files": {
                "bin": { "type": "directory" },
                "bin/java": {
                    "type": "file",
                    "executable": true,
                    "downloads": { "raw": {
                        "url": "https://piston-data.mojang.com/v1/objects/abc/j",
                        "sha1": "abc0000000000000000000000000000000000000",
                        "size": 3
                    }}
                },
                "lib/modules": {
                    "type": "file",
                    "downloads": { "raw": {
                        "url": "https://piston-data.mojang.com/v1/objects/def/m",
                        "sha1": "def0000000000000000000000000000000000000",
                        "size": 9
                    }}
                },
                "release": { "type": "file", "downloads": {} }
            }
        });
        let dest = Path::new("/jdk");
        let (tasks, exec) = java_runtime_tasks(&manifest, dest).expect("tasks");
        assert_eq!(tasks.len(), 2, "directory 与缺 raw 的条目跳过");
        assert!(tasks.iter().all(|t| t.dest.starts_with(dest)));
        assert_eq!(tasks[0].label, "sunrise:jdk:bin/java");
        assert_eq!(
            tasks[0].hash.as_ref().unwrap().value,
            "abc0000000000000000000000000000000000000"
        );
        assert_eq!(exec, vec![dest.join("bin/java")]);
        let (empty, exec_empty) = java_runtime_tasks(&json!({ "files": {} }), dest).expect("empty");
        assert!(empty.is_empty() && exec_empty.is_empty());
        // files 缺失或为数组（错误形状）必须显式报错，不能静默 0 任务。
        assert!(java_runtime_tasks(&json!({ "files": [] }), dest).is_err());
        assert!(java_runtime_tasks(&json!({}), dest).is_err());
    }

    #[test]
    fn java_runtime_url_uses_upstream_resource_key() {
        // 路径段是 Mojang 历史资源键（与上游 sunrise-prepare 的 RUNTIMES
        // 常量一致），不是内容 sha1 —— 拿 research-lock 的 java_index_sha1
        // 拼 URL 会 404（CI 首跑实锤）。
        assert!(JAVA_RUNTIMES_URL.starts_with(
            "https://launchermeta.mojang.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json"
        ));
        assert!(!JAVA_RUNTIMES_URL.contains("8265deaa"));
    }

    #[test]
    fn shared_store_matches_java_layout_and_migrates_legacy() {
        let tmp = std::env::temp_dir().join(format!("quartz_sunrise_shared_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        crate::paths::set_runtime_root(tmp.clone());

        assert_eq!(store_dir(), crate::paths::minecraft_dir());
        assert_eq!(version_json_path(), crate::paths::version_json(VANILLA_VERSION));
        assert_eq!(client_jar_path(), crate::paths::version_jar(VANILLA_VERSION));

        // 模拟旧版 sunrise/minecraft 中的 26.3 文件与资产
        let legacy_ver = legacy_store_dir().join("versions").join(VANILLA_VERSION);
        std::fs::create_dir_all(&legacy_ver).unwrap();
        std::fs::write(legacy_ver.join(format!("{VANILLA_VERSION}.jar")), b"legacy-jar").unwrap();
        std::fs::write(legacy_ver.join(format!("{VANILLA_VERSION}.json")), b"{}").unwrap();

        let moved = migrate_legacy_store_if_needed();
        assert!(moved >= 1, "应成功迁移旧版 26.3 仓库");
        assert_eq!(std::fs::read(client_jar_path()).unwrap(), b"legacy-jar");
        assert!(version_json_path().is_file());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn paths_follow_official_layout() {
        assert!(version_json_path().ends_with("versions/26.3/26.3.json"));
        assert!(client_jar_path().ends_with("versions/26.3/26.3.jar"));
        assert!(resources_dir().ends_with(".local/sunrise-client/26.3"));
        assert!(server_jar_path().ends_with("server-jars/26.3.jar"));
    }

    // ---- 修补材料落位（桌面/CI，2026-12-08 needs 退出码 1 根治）----

    /// 造一棵来源树：research-lock.json + mods/sunrise/src/test/java 子树
    ///（含非 java 文件，验证整树复制）。
    fn make_kit_source(tag: &str, lock_text: &str) -> PathBuf {
        let src = std::env::temp_dir().join(format!("qz-kit-src-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&src);
        let parity = src.join(PARITY_SOURCES).join("dev/sunriselab/parity");
        std::fs::create_dir_all(&parity).unwrap();
        std::fs::write(src.join("research-lock.json"), lock_text).unwrap();
        std::fs::write(parity.join("Export.java"), "class Export {}").unwrap();
        std::fs::write(src.join(PARITY_SOURCES).join("README.txt"), "helper").unwrap();
        src
    }

    fn kit_root(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("qz-kit-root-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        root
    }

    #[test]
    fn prepare_materials_staged_from_source_tree() {
        let src = make_kit_source("stage", "{\"minecraft\":{\"version\":\"26.3\"}}");
        let root = kit_root("stage");
        let staged = stage_prepare_materials(&root, std::slice::from_ref(&src)).expect("stage");
        assert!(staged);
        assert!(root.join("research-lock.json").is_file());
        assert!(root
            .join(PARITY_SOURCES)
            .join("dev/sunriselab/parity/Export.java")
            .is_file());
        // 整树复制：非 java 的 README 也在
        assert!(root.join(PARITY_SOURCES).join("README.txt").is_file());
        // 单一事实源镜像（pins() 优先读）
        assert!(root.join("prepare/research-lock.json").is_file());
        let _ = std::fs::remove_dir_all(&src);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn prepare_materials_idempotent_on_same_lock() {
        let src = make_kit_source("idem", "{\"minecraft\":{\"version\":\"26.3\"}}");
        let root = kit_root("idem");
        assert!(stage_prepare_materials(&root, std::slice::from_ref(&src)).unwrap());
        // 落位后篡改 root 侧 parity 文件：同 lock sha1 → 幂等放行（不动 root）
        let junk = root.join(PARITY_SOURCES).join("README.txt");
        std::fs::write(&junk, "本地改动").unwrap();
        assert!(!stage_prepare_materials(&root, std::slice::from_ref(&src)).unwrap());
        assert_eq!(std::fs::read_to_string(&junk).unwrap(), "本地改动");
        let _ = std::fs::remove_dir_all(&src);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn prepare_materials_restages_when_source_lock_changes() {
        let src = make_kit_source("chg", "{\"minecraft\":{\"version\":\"26.3\"}}");
        let root = kit_root("chg");
        assert!(stage_prepare_materials(&root, std::slice::from_ref(&src)).unwrap());
        let junk = root.join(PARITY_SOURCES).join("README.txt");
        std::fs::write(&junk, "本地改动").unwrap();
        // 源 lock 更新（上游重签发）→ 必须重新落位
        std::fs::write(
            src.join("research-lock.json"),
            "{\"minecraft\":{\"version\":\"26.4\"}}",
        )
        .unwrap();
        assert!(stage_prepare_materials(&root, std::slice::from_ref(&src)).unwrap());
        assert_eq!(
            std::fs::read_to_string(root.join("research-lock.json")).unwrap(),
            "{\"minecraft\":{\"version\":\"26.4\"}}"
        );
        // 重新落位是干净覆盖：root 侧被篡改的 parity 文件回到源内容
        assert_eq!(std::fs::read_to_string(&junk).unwrap(), "helper");
        let _ = std::fs::remove_dir_all(&src);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn prepare_materials_error_when_source_incomplete() {
        // 只有 research-lock.json、无 parity 源 → 明确报错（不静默半落位）
        let src = std::env::temp_dir().join(format!("qz-kit-src-lockonly-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&src);
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("research-lock.json"), "{}").unwrap();
        let root = kit_root("lockonly");
        assert!(stage_prepare_materials(&root, std::slice::from_ref(&src)).is_err());
        // 材料已在且无任何可用源 → 放行（发行环境 CI 产物导入路线不因缺源被卡）
        std::fs::create_dir_all(root.join(PARITY_SOURCES)).unwrap();
        std::fs::write(root.join("research-lock.json"), "{}").unwrap();
        assert!(!stage_prepare_materials(&root, std::slice::from_ref(&src)).unwrap());
        let _ = std::fs::remove_dir_all(&src);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn ensure_worldgen_biome_parameters_syncs_missing_reports() {
        let dir = std::env::temp_dir().join(format!(
            "quartz-sunrise-bp-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let src = dir.join("biome-parameters");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("overworld.json"), r#"{"biomes":[]}"#).unwrap();

        assert!(ensure_worldgen_biome_parameters(&dir).unwrap());
        let dst = dir.join("worldgen").join("biome_parameters").join("overworld.json");
        assert!(dst.is_file());
        assert_eq!(std::fs::read_to_string(&dst).unwrap(), r#"{"biomes":[]}"#);
        // Idempotent on second call
        assert!(!ensure_worldgen_biome_parameters(&dir).unwrap());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ios_engine_version_stamp_rejects_stale_dylib() {
        let dir = std::env::temp_dir().join(format!("qz-ios-eng-ver-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!ios_engine_up_to_date(&dir));
        // 仅有旧 dylib、无版本戳 → 视为过期，强制重新下载
        std::fs::write(dir.join("libsunrise_embed.dylib"), b"fake").unwrap();
        assert!(!ios_engine_up_to_date(&dir));
        // 旧版本戳 → 视为过期
        std::fs::write(dir.join(IOS_ENGINE_VERSION_FILE), "2026.12.01-old").unwrap();
        assert!(!ios_engine_up_to_date(&dir));
        // 匹配当前版本戳但缺少 wasm-std → 视为过期
        std::fs::write(dir.join(IOS_ENGINE_VERSION_FILE), format!("{IOS_ENGINE_VERSION}\n")).unwrap();
        assert!(!ios_engine_up_to_date(&dir));
        // 补齐两个 wasm-std 成员 + NCLR 多版本目录 → 就绪
        std::fs::write(dir.join("sunrise-wasm-std.wasm"), b"std").unwrap();
        std::fs::write(dir.join("horizon-wasm-std.wasm"), b"hstd").unwrap();
        std::fs::create_dir_all(dir.join("horizon-wasm-std")).unwrap();
        std::fs::write(dir.join("horizon-wasm-std").join("manifest.json"), b"{}").unwrap();
        assert!(ios_engine_up_to_date(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clears_stale_mod_content_cache_on_schema_bump() {
        let base = std::env::temp_dir().join(format!(
            "qz-sunrise-mod-content-cache-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let home = base.join("home");
        let facts_dir = home
            .join(".horizon-cache")
            .join("mod-content")
            .join("516a8b69a01bfa12");
        std::fs::create_dir_all(&facts_dir).unwrap();
        let facts = facts_dir.join("gameplay-facts.json");
        std::fs::write(&facts, "{}").unwrap();

        // 首次无版本戳：应清理旧 mod-content 缓存并写入新版本戳
        assert!(clear_stale_mod_content_cache(&home, false));
        assert!(!facts.exists());

        // 若已写入当前版本戳，非强制调用不应再删新建的缓存
        std::fs::create_dir_all(&facts_dir).unwrap();
        std::fs::write(&facts, "{}").unwrap();
        assert!(!clear_stale_mod_content_cache(&home, false));
        assert!(facts.exists());

        // 强制清理（例如新引擎解压后）必须删除
        assert!(clear_stale_mod_content_cache(&home, true));
        assert!(!facts.exists());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn ensure_gameplay_facts_sound_identity_patches_legacy_and_is_idempotent() {
        let dir = std::env::temp_dir().join(format!(
            "qz-sunrise-sound-ident-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("gameplay-facts.json");
        let legacy = r#"{"states":[{"id":0,"sound":{"volume":1.0,"pitch":1.0,"break":{"id":"minecraft:block.stone.break"}}},{"id":1,"sound":{"volume":1.0,"pitch":1.0,"break":{"id":"minecraft:block.wood.break"}}},{"id":2,"sound":{"volume":1.0,"pitch":1.0,"break":{"id":"minecraft:block.bamboo_wood.break"}}},{"id":3,"sound":{"volume":1.0,"pitch":1.0,"break":{"id":"minecraft:block.cherry_wood.break"}}},{"id":4,"sound":{"volume":1.0,"pitch":1.0,"break":{"id":"minecraft:block.nether_wood.break"}}},{"id":5,"sound":{"volume":1.0,"pitch":1.0,"break":{"id":"minecraft:block.stem.break"}}}]}"#;
        std::fs::write(&path, legacy).unwrap();

        assert!(ensure_gameplay_facts_sound_identity(&dir).unwrap());
        let patched = std::fs::read_to_string(&path).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&patched).unwrap();
        let states = parsed["states"].as_array().unwrap();
        assert_eq!(states[0]["sound"]["identity"], "other");
        assert_eq!(states[1]["sound"]["identity"], "wood");
        assert_eq!(states[2]["sound"]["identity"], "bamboo_wood");
        assert_eq!(states[3]["sound"]["identity"], "cherry_wood");
        assert_eq!(states[4]["sound"]["identity"], "nether_wood");
        assert_eq!(states[5]["sound"]["identity"], "stem");

        // 二次调用幂等返回 false
        assert!(!ensure_gameplay_facts_sound_identity(&dir).unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sync_sunrise_mods_migrates_legacy_dir_and_enables_packages() {
        use std::io::Write;
        let dir = std::env::temp_dir().join(format!("qz-sunrise-mods-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let legacy = dir.join("mods");
        std::fs::create_dir_all(&legacy).unwrap();

        let make_zip = |path: &Path, manifest_name: &str, toml: &str| {
            let f = std::fs::File::create(path).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file(manifest_name, opts).unwrap();
            zw.write_all(toml.as_bytes()).unwrap();
            zw.finish().unwrap();
        };

        make_zip(
            &legacy.join("supercam-1.0.3.smod"),
            "sunrise-mod.toml",
            "id = \"supercam\"\nname = \"SuperCam\"\nversion = \"1.0.3\"\n",
        );
        make_zip(
            &legacy.join("equivalent.hmod"),
            "horizon-mod.toml",
            "id = 'equivalent'\nname = 'Equivalent'\nversion = '0.1.0'\n",
        );

        let moved = sync_sunrise_mods(&dir);
        assert_eq!(moved, 2);
        assert!(dir.join("horizon-mods/supercam-1.0.3.smod").is_file());
        assert!(dir.join("horizon-mods/equivalent.hmod").is_file());
        assert!(!legacy.exists());

        let txt = std::fs::read_to_string(dir.join("horizon-mods.txt")).unwrap();
        assert!(txt.contains("mod.supercam:true"), "got: {txt}");
        assert!(txt.contains("mod.equivalent:true"), "got: {txt}");

        set_sunrise_mod_enabled(&dir, "supercam-1.0.3.smod", false);
        let txt2 = std::fs::read_to_string(dir.join("horizon-mods.txt")).unwrap();
        assert!(txt2.contains("mod.supercam:false"), "got: {txt2}");
        assert!(txt2.contains("mod.equivalent:true"), "got: {txt2}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn writes_private_sunrise_session_file_only_for_microsoft_accounts() {
        let dir = std::env::temp_dir().join(format!("qz-sunrise-sess-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let offline = crate::auth::offline_account("Steve");
        assert!(write_sunrise_session_file_for_account(&dir, &offline).is_none());

        let msa = crate::auth::Account {
            kind: crate::auth::AccountKind::Microsoft,
            username: "yiqiuis".into(),
            uuid: "2b0e2205-e913-42b1-9892-3134b107f269".into(),
            access_token: "eyJhbGciOiJSUzI1NiJ9.eyJ4dWlkIjoiMjUzNTQxMjM0NTY3ODkwMSJ9.sig".into(),
            refresh_token: None,
            user_type: Some("msa".into()),
            authlib_server: None,
            skin: None,
            cape_path: None,
        };
        let path = write_sunrise_session_file_for_account(&dir, &msa).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(v["name"], "yiqiuis");
        assert_eq!(v["uuid"], "2b0e2205-e913-42b1-9892-3134b107f269");
        assert_eq!(v["user_type"], "msa");
        assert_eq!(v["xuid"], "2535412345678901");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
