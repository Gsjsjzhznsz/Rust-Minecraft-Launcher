//! Sunrise (`.smod`)、Horizon (`.hmod`) 与 NCLR (`.hmod` WASM) 原生/WASM 模组源。
//!
//! - **Sunrise** (`sunrise-org/sunrise-mods`): `https://sunrise-org.github.io/sunrise-mods/v2/index.signed`
//!   （4 行 minisign 头部 + schema v2 JSON）。包含内容模组（`kind == "mod"`，无需 JIT 直接加载）
//!   与原生 Rust 源码模组（`kind == "native-mod"`，运行无需 JIT，但需在桌面/CI 编译为原生库）。
//! - **Horizon** (`horizon-rust/horizon-mods`): `https://horizon-rust.github.io/horizon-mods/index.json`
//!   （schema v1 JSON）。包含 WASM `.hmod`（`kind == "mod"`，无需 JIT，iOS `pulley64` 解释器直跑）、
//!   原生 Rust `.hmod`（`kind == "native-mod"`，运行无需 JIT，需桌面/CI 编译）、资源包、光影、数据包。
//! - **NCLR** (`NativeCraftLauncherRust/NCLR-ModRegistry`):
//!   `https://raw.githubusercontent.com/NativeCraftLauncherRust/NCLR-ModRegistry/index/index/root.json`
//!   （签名信封 `payload` 为 unpadded base64url JSON → 指向 `catalogJson.path` 与 `revocations.path`）。
//!   专为 iOS/iPadOS 无 JIT 场景发布的 Horizon API 0.2 `.hmod` WASM 模组。

use crate::download::HashSpec;
use crate::error::{Error, Result};
use crate::modrinth::{GalleryItem, InstallProgress, InstallReport, ProjectVersion, VersionFile};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const SUNRISE_INDEX_URL: &str = "https://sunrise-org.github.io/sunrise-mods/v2/index.signed";
pub const SUNRISE_SITE_BASE: &str = "https://sunrise-org.github.io/sunrise-mods/";
pub const SUNRISE_WASM_AOT_INDEX_URL: &str =
    "https://raw.githubusercontent.com/Gsjsjzhznsz/sunrise-aot-mods/main/wasm-aot-index.json";
pub const HORIZON_INDEX_URL: &str = "https://horizon-rust.github.io/horizon-mods/index.json";
pub const NCLR_INDEX_BASE: &str = "https://nclauncher.top/api/v1/registry/";
pub const NCLR_ROOT_URL: &str = "https://nclauncher.top/api/v1/registry/root.json";

/// 索引内存缓存有效期（避免搜索/打开详情时反复拉取 1–3MB 索引）。
const CACHE_TTL: Duration = Duration::from_secs(300);

// ---------------------------------------------------------------------------
// 公共模型
// ---------------------------------------------------------------------------

/// 原生/WASM 模组源枚举。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeRegistry {
    Sunrise,
    SunriseAot,
    Horizon,
    Nclr,
}

impl NativeRegistry {
    pub fn parse(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "sunrise" | "smod" => Ok(Self::Sunrise),
            "sunrise_aot" | "sunrise-aot" | "aot" => Ok(Self::SunriseAot),
            "horizon" | "hmod" => Ok(Self::Horizon),
            "nclr" => Ok(Self::Nclr),
            other => Err(Error::Other(format!("未知原生模组源：{other}"))),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sunrise => "sunrise",
            Self::SunriseAot => "sunrise_aot",
            Self::Horizon => "horizon",
            Self::Nclr => "nclr",
        }
    }
}

/// 模组运行对 JIT 的依赖级别（面向 iOS 无 JIT 约束清晰标注）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JitRequirement {
    /// 无需 JIT（纯内容 `.smod` / Sunrise SDK WASM / 资源包 / 光影 / 数据包，iOS/Android 可直跑）。
    None,
    /// 原生 Rust 源码包，需在桌面端或 CI 预编译（在 iOS/Android 移动端不会执行代码，无物品与界面）。
    NativeBuild,
    /// Horizon v0.2 旧版 WASM ABI（`horizon::host`），与 Sunrise 26.3 哈希接口不兼容，启动时会被拒绝。
    HorizonLegacy,
    /// 需要 JIT（Java `.jar` 模组依赖 JVM）。
    Required,
}

impl JitRequirement {
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "移动端直跑",
            Self::NativeBuild => "仅桌面编译",
            Self::HorizonLegacy => "Horizon v1 兼容桥",
            Self::Required => "需要 JIT",
        }
    }

    pub fn note(self) -> &'static str {
        match self {
            Self::None => "无需 JIT 与编译，可在 iOS / Android 及全平台 Sunrise 26.3 直接运行",
            Self::NativeBuild => {
                "原生 Rust 源码模组（需桌面端或 CI 预编译为原生库），在 iOS/Android 移动端不会执行代码（无物品与界面）"
            }
            Self::HorizonLegacy => {
                "基于 Horizon v1 WASM 接口（horizon::host），由 Sunrise 26.3 内置 Horizon v1 兼容桥在移动端加载（无需 JIT）"
            }
            Self::Required => "Java 字节码模组，在 iOS 上运行需要 JIT 支持",
        }
    }
}

/// 供前端直接展示的搜索命中项（字段与 `modrinth::SearchHit` 超集对齐）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct NativeSearchHit {
    pub project_id: String,
    pub slug: String,
    pub title: String,
    pub description: String,
    pub categories: Vec<String>,
    pub display_categories: Vec<String>,
    pub icon_url: Option<String>,
    pub downloads: u64,
    pub author: String,
    pub date_modified: String,
    /// 所属源（sunrise / horizon / nclr）
    pub source: NativeRegistry,
    /// 原始类型（mod / native-mod / resourcepack / shader / shaderpack / datapack）
    pub raw_kind: String,
    /// 映射到启动器分区（mod / resourcepack / shaderpack）
    pub launcher_kind: String,
    /// 封装格式说明（如 `.smod (内容)` / `.hmod (WASM)` / `.hmod (NCLR WASM)`）
    pub package_format: String,
    pub jit_requirement: JitRequirement,
    pub jit_label: String,
    pub jit_note: String,
    pub homepage: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct NativeSearchResp {
    pub hits: Vec<NativeSearchHit>,
    pub total_hits: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct NativeProjectDetail {
    pub project_id: String,
    pub slug: String,
    pub title: String,
    pub description: String,
    pub body: String,
    pub icon_url: Option<String>,
    pub gallery: Vec<GalleryItem>,
    pub downloads: u64,
    pub source: NativeRegistry,
    pub raw_kind: String,
    pub package_format: String,
    pub jit_requirement: JitRequirement,
    pub jit_label: String,
    pub jit_note: String,
    pub homepage: Option<String>,
}

#[derive(Debug, Clone)]
pub struct NativeSearchQuery {
    pub query: String,
    /// 启动器分区：`mod` / `resourcepack` / `shaderpack`
    pub kind: String,
    pub categories: Vec<String>,
    /// 可选类型/JIT 过滤：`jit_free`（仅无需 JIT 直跑） / `native_build` / `wasm` / `content`
    pub loader: Option<String>,
    pub game_version: Option<String>,
    pub index: String,
    pub offset: u32,
    pub limit: u32,
}

/// 规范化后的单项目内部记录（用于缓存检索、详情、版本列表与下载）。
#[derive(Debug, Clone)]
pub struct NormalizedProject {
    pub hit: NativeSearchHit,
    pub body: String,
    pub gallery: Vec<GalleryItem>,
    pub tags: Vec<String>,
    pub versions: Vec<NormalizedVersion>,
}

#[derive(Debug, Clone)]
pub struct NormalizedVersion {
    pub version: ProjectVersion,
    pub mirrors: Vec<String>,
}

// ---------------------------------------------------------------------------
// 内存缓存
// ---------------------------------------------------------------------------

struct CachedIndex {
    fetched_at: Instant,
    projects: Vec<NormalizedProject>,
}

fn cache_map() -> &'static Mutex<HashMap<NativeRegistry, CachedIndex>> {
    static CACHE: OnceLock<Mutex<HashMap<NativeRegistry, CachedIndex>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn get_cached(source: NativeRegistry) -> Option<Vec<NormalizedProject>> {
    let guard = cache_map().lock().ok()?;
    let entry = guard.get(&source)?;
    if entry.fetched_at.elapsed() < CACHE_TTL {
        Some(entry.projects.clone())
    } else {
        None
    }
}

fn put_cached(source: NativeRegistry, projects: Vec<NormalizedProject>) {
    if let Ok(mut guard) = cache_map().lock() {
        guard.insert(
            source,
            CachedIndex {
                fetched_at: Instant::now(),
                projects,
            },
        );
    }
}

// ---------------------------------------------------------------------------
// 工具函数
// ---------------------------------------------------------------------------

/// 无外部依赖的 unpadded/padded base64url 解码（用于 NCLR `root.json` payload）。
pub fn decode_base64url(input: &str) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf: u32 = 0;
    let mut bits: u8 = 0;
    for b in input.bytes() {
        if b == b'=' || b.is_ascii_whitespace() {
            continue;
        }
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => {
                return Err(Error::Other(format!(
                    "无效的 base64url 字节：0x{b:02x}"
                )));
            }
        };
        buf = (buf << 6) | (val as u32);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xff) as u8);
        }
    }
    Ok(out)
}

fn resolve_url(base: &str, path: &str) -> String {
    if path.starts_with("http://") || path.starts_with("https://") {
        path.to_string()
    } else {
        format!(
            "{}/{}",
            base.trim_end_matches('/'),
            path.trim_start_matches('/')
        )
    }
}

fn filename_from_url(url: &str, fallback: &str) -> String {
    url.split('?')
        .next()
        .and_then(|u| u.rsplit('/').next())
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback)
        .to_string()
}

/// 根据源与原始类型推导（启动器分区, 包格式标签, JIT 需求级别, 加载器标签）。
pub fn classify_kind(
    source: NativeRegistry,
    raw_kind: &str,
) -> (&'static str, &'static str, JitRequirement, &'static str) {
    match (source, raw_kind) {
        (NativeRegistry::Sunrise, "mod") => (
            "mod",
            ".smod (内容)",
            JitRequirement::None,
            "sunrise-content",
        ),
        (NativeRegistry::Sunrise, "native-mod") => (
            "mod",
            ".smod (原生 Rust)",
            JitRequirement::NativeBuild,
            "sunrise-native",
        ),
        (NativeRegistry::Sunrise, "resourcepack") => {
            ("resourcepack", "资源包", JitRequirement::None, "sunrise")
        }
        (NativeRegistry::Sunrise, "shader" | "shaderpack") => {
            ("shaderpack", "光影包", JitRequirement::None, "sunrise")
        }
        (NativeRegistry::Sunrise, _) => (
            "mod",
            ".smod",
            JitRequirement::NativeBuild,
            "sunrise",
        ),

        (NativeRegistry::Horizon, "mod") => (
            "mod",
            ".hmod (Horizon ABI)",
            JitRequirement::HorizonLegacy,
            "horizon-wasm",
        ),
        (NativeRegistry::Horizon, "native-mod") => (
            "mod",
            ".hmod (原生 Rust)",
            JitRequirement::NativeBuild,
            "horizon-native",
        ),
        (NativeRegistry::Horizon, "resourcepack") => {
            ("resourcepack", "资源包", JitRequirement::None, "horizon")
        }
        (NativeRegistry::Horizon, "shader") => (
            "shaderpack",
            ".hshader",
            JitRequirement::None,
            "horizon-shader",
        ),
        (NativeRegistry::Horizon, "shaderpack") => {
            ("shaderpack", "光影包", JitRequirement::None, "horizon")
        }
        (NativeRegistry::Horizon, "datapack") => (
            "mod",
            "数据包 (.zip)",
            JitRequirement::None,
            "horizon-datapack",
        ),
        (NativeRegistry::Horizon, _) => (
            "mod",
            ".hmod",
            JitRequirement::None,
            "horizon",
        ),

        (NativeRegistry::SunriseAot, _) => (
            "mod",
            ".smod (AOT WASM)",
            JitRequirement::None,
            "sunrise-wasm-aot",
        ),

        (NativeRegistry::Nclr, _) => (
            "mod",
            ".hmod (NCLR Horizon ABI)",
            JitRequirement::HorizonLegacy,
            "nclr-wasm",
        ),
    }
}

// ---------------------------------------------------------------------------
// 1. Sunrise v2 (`v2/index.signed`) 解析
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct SunriseIndex {
    #[serde(default)]
    projects: Vec<SunriseProject>,
    #[serde(default)]
    revoked: Vec<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct SunriseProject {
    id: String,
    #[serde(default)]
    slug: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    authors: Vec<String>,
    #[serde(default)]
    homepage: Option<String>,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    screenshots: Vec<SunriseScreenshot>,
    #[serde(default)]
    categories: Vec<String>,
    #[serde(default)]
    repository: Option<SunriseRepo>,
    #[serde(default)]
    releases: Vec<SunriseRelease>,
    #[serde(default)]
    downloads: u64,
}

#[derive(Debug, Deserialize)]
struct SunriseScreenshot {
    path: String,
    #[serde(default)]
    caption: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SunriseRepo {
    name: String,
}

#[derive(Debug, Deserialize)]
struct SunriseRelease {
    version: String,
    #[serde(default)]
    published: String,
    #[serde(default)]
    sunrise: String,
    file: SunriseFile,
}

#[derive(Debug, Deserialize)]
struct SunriseFile {
    url: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    sha256: String,
}

/// 解析 Sunrise `v2/index.signed`（自动跳过 4 行 minisign 签名头）。
pub fn parse_sunrise_signed_index(raw: &str) -> Result<Vec<NormalizedProject>> {
    let json_start = raw
        .find('{')
        .ok_or_else(|| Error::Other("Sunrise 索引格式无效：未找到 JSON 起点".into()))?;
    let idx: SunriseIndex = serde_json::from_str(&raw[json_start..])
        .map_err(|e| Error::Other(format!("Sunrise 索引解析失败：{e}")))?;

    let revoked_ids: HashSet<String> = idx
        .revoked
        .iter()
        .filter_map(|v| {
            v.as_str()
                .map(ToString::to_string)
                .or_else(|| v.get("id").and_then(|x| x.as_str()).map(ToString::to_string))
                .or_else(|| {
                    v.get("project")
                        .and_then(|x| x.as_str())
                        .map(ToString::to_string)
                })
        })
        .collect();

    let mut out = Vec::with_capacity(idx.projects.len());
    for p in idx.projects {
        if revoked_ids.contains(&p.id) {
            continue;
        }
        let raw_kind = if p.kind.is_empty() {
            "native-mod".to_string()
        } else {
            p.kind.clone()
        };
        let (launcher_kind, pkg_fmt, jit_req, loader_tag) =
            classify_kind(NativeRegistry::Sunrise, &raw_kind);
        let slug = if p.slug.is_empty() {
            p.id.clone()
        } else {
            p.slug.clone()
        };
        let icon_url = p
            .icon
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|s| resolve_url(SUNRISE_SITE_BASE, s));
        let gallery = p
            .screenshots
            .into_iter()
            .map(|s| GalleryItem {
                url: resolve_url(SUNRISE_SITE_BASE, &s.path),
                title: s.caption.clone(),
                description: s.caption,
            })
            .collect();
        let homepage = p
            .homepage
            .filter(|s| !s.is_empty())
            .or_else(|| p.source.filter(|s| !s.is_empty()))
            .or_else(|| {
                p.repository
                    .as_ref()
                    .map(|r| format!("https://github.com/{}", r.name))
            })
            .or_else(|| Some(format!("https://playsunrise.net/mods/{slug}")));

        let mut versions: Vec<NormalizedVersion> = p
            .releases
            .into_iter()
            .rev() // 上游按旧→新排序，反转使最新版本置顶
            .enumerate()
            .map(|(i, rel)| {
                let fallback_name = format!("{slug}-{}.smod", rel.version);
                let filename = filename_from_url(&rel.file.url, &fallback_name);
                let mut hashes = BTreeMap::new();
                if !rel.file.sha256.is_empty() {
                    hashes.insert("sha256".to_string(), rel.file.sha256);
                }
                let mut gvs = vec!["26.3".to_string()];
                if !rel.sunrise.is_empty() && !gvs.contains(&rel.sunrise) {
                    gvs.push(rel.sunrise.clone());
                }
                NormalizedVersion {
                    version: ProjectVersion {
                        id: format!("{}:{}", p.id, rel.version),
                        name: format!("{} {}", p.name, rel.version),
                        version_number: rel.version,
                        changelog: String::new(),
                        game_versions: gvs,
                        loaders: vec![loader_tag.to_string()],
                        date_published: rel.published,
                        featured: i == 0,
                        downloads: p.downloads,
                        files: vec![VersionFile {
                            url: rel.file.url,
                            filename,
                            primary: true,
                            size: rel.file.size,
                            hashes,
                        }],
                        dependencies: Vec::new(),
                    },
                    mirrors: Vec::new(),
                }
            })
            .collect();

        let date_modified = versions
            .first()
            .map(|v| v.version.date_published.clone())
            .unwrap_or_default();
        // 避免空版本列表导致前端异常
        versions.retain(|v| !v.version.files.is_empty());

        let hit = NativeSearchHit {
            project_id: p.id,
            slug,
            title: p.name,
            description: p.summary,
            categories: p.categories.clone(),
            display_categories: p.categories,
            icon_url,
            downloads: p.downloads,
            author: p.authors.first().cloned().unwrap_or_default(),
            date_modified,
            source: NativeRegistry::Sunrise,
            raw_kind,
            launcher_kind: launcher_kind.to_string(),
            package_format: pkg_fmt.to_string(),
            jit_requirement: jit_req,
            jit_label: jit_req.label().to_string(),
            jit_note: jit_req.note().to_string(),
            homepage,
        };
        out.push(NormalizedProject {
            hit,
            body: p.description,
            gallery,
            tags: Vec::new(),
            versions,
        });
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// 2. Horizon (`index.json`) 解析
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct HorizonIndex {
    #[serde(default)]
    projects: Vec<HorizonProject>,
    #[serde(default)]
    revoked: Vec<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct HorizonProject {
    id: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    authors: Vec<String>,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    categories: Vec<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    screenshots: Vec<String>,
    #[serde(default)]
    versions: Vec<HorizonVersion>,
    #[serde(default)]
    downloads: u64,
}

#[derive(Debug, Deserialize)]
struct HorizonVersion {
    version: String,
    #[serde(default)]
    published: String,
    #[serde(default)]
    changelog: String,
    #[serde(default)]
    game: String,
    file: HorizonFile,
}

#[derive(Debug, Deserialize)]
struct HorizonFile {
    #[serde(default)]
    name: String,
    url: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    sha256: String,
}

pub fn parse_horizon_index(raw: &str) -> Result<Vec<NormalizedProject>> {
    let idx: HorizonIndex = serde_json::from_str(raw)
        .map_err(|e| Error::Other(format!("Horizon 索引解析失败：{e}")))?;

    let revoked_ids: HashSet<String> = idx
        .revoked
        .iter()
        .filter_map(|v| {
            v.as_str()
                .map(ToString::to_string)
                .or_else(|| v.get("id").and_then(|x| x.as_str()).map(ToString::to_string))
        })
        .collect();

    let mut out = Vec::with_capacity(idx.projects.len());
    for p in idx.projects {
        if revoked_ids.contains(&p.id) {
            continue;
        }
        let raw_kind = if p.kind.is_empty() {
            "mod".to_string()
        } else {
            p.kind.clone()
        };
        let (launcher_kind, pkg_fmt, jit_req, loader_tag) =
            classify_kind(NativeRegistry::Horizon, &raw_kind);

        let mut versions: Vec<NormalizedVersion> = p
            .versions
            .into_iter()
            .rev()
            .enumerate()
            .map(|(i, v)| {
                let fallback = format!("{}-{}.hmod", p.id, v.version);
                let filename = if !v.file.name.is_empty() {
                    v.file.name
                } else {
                    filename_from_url(&v.file.url, &fallback)
                };
                let mut hashes = BTreeMap::new();
                if !v.file.sha256.is_empty() {
                    hashes.insert("sha256".to_string(), v.file.sha256);
                }
                let gv = if v.game.is_empty() {
                    "26.3".to_string()
                } else {
                    v.game
                };
                NormalizedVersion {
                    version: ProjectVersion {
                        id: format!("{}:{}", p.id, v.version),
                        name: format!("{} {}", p.name, v.version),
                        version_number: v.version,
                        changelog: v.changelog,
                        game_versions: vec![gv],
                        loaders: vec![loader_tag.to_string()],
                        date_published: v.published,
                        featured: i == 0,
                        downloads: p.downloads,
                        files: vec![VersionFile {
                            url: v.file.url,
                            filename,
                            primary: true,
                            size: v.file.size,
                            hashes,
                        }],
                        dependencies: Vec::new(),
                    },
                    mirrors: Vec::new(),
                }
            })
            .collect();
        versions.retain(|v| !v.version.files.is_empty());

        let date_modified = versions
            .first()
            .map(|v| v.version.date_published.clone())
            .unwrap_or_default();
        let gallery = p
            .screenshots
            .into_iter()
            .map(|url| GalleryItem {
                url,
                title: None,
                description: None,
            })
            .collect();
        let homepage = p
            .source
            .filter(|s| !s.is_empty())
            .or_else(|| Some("https://github.com/horizon-rust/horizon-mods".to_string()));

        let hit = NativeSearchHit {
            project_id: p.id.clone(),
            slug: p.id,
            title: p.name,
            description: p.summary,
            categories: p.categories.clone(),
            display_categories: p.categories,
            icon_url: p.icon.filter(|s| !s.is_empty()),
            downloads: p.downloads,
            author: p.authors.first().cloned().unwrap_or_default(),
            date_modified,
            source: NativeRegistry::Horizon,
            raw_kind,
            launcher_kind: launcher_kind.to_string(),
            package_format: pkg_fmt.to_string(),
            jit_requirement: jit_req,
            jit_label: jit_req.label().to_string(),
            jit_note: jit_req.note().to_string(),
            homepage,
        };
        out.push(NormalizedProject {
            hit,
            body: p.description,
            gallery,
            tags: p.tags,
            versions,
        });
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// 3. NCLR (`root.json` -> `catalog.json` + `revocations.json`) 解析
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct NclrRootEnvelope {
    payload: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NclrRootPayload {
    #[serde(default)]
    pub catalog_json: Option<NclrPathRef>,
    #[serde(default)]
    pub revocations: Option<NclrPathRef>,
}

#[derive(Debug, Deserialize)]
pub struct NclrPathRef {
    pub path: String,
}

#[derive(Debug, Deserialize)]
struct NclrCatalog {
    #[serde(default)]
    mods: Vec<NclrProject>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NclrProject {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    description: String,
    #[serde(default, rename = "type")]
    mod_type: String,
    #[serde(default)]
    authors: Vec<NclrAuthor>,
    #[serde(default)]
    category: Option<String>,
    #[serde(default)]
    categories: Vec<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    status: String,
    #[serde(default)]
    icon: Option<NclrIcon>,
    #[serde(default)]
    homepage: Option<String>,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    versions: Vec<NclrVersion>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum NclrAuthor {
    Name(String),
    Obj { name: String },
}

impl NclrAuthor {
    fn as_str(&self) -> &str {
        match self {
            NclrAuthor::Name(s) => s.as_str(),
            NclrAuthor::Obj { name } => name.as_str(),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum NclrIcon {
    Url(String),
    Obj { url: String },
}

impl NclrIcon {
    fn into_url(self) -> String {
        match self {
            NclrIcon::Url(u) => u,
            NclrIcon::Obj { url } => url,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NclrVersion {
    version: String,
    #[serde(default)]
    game_versions: Vec<String>,
    #[serde(default)]
    published_at: String,
    #[serde(default)]
    changelog: String,
    #[serde(default)]
    revoked: bool,
    file: NclrFile,
}

#[derive(Debug, Deserialize)]
struct NclrFile {
    #[serde(default)]
    name: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    sha256: String,
    url: String,
    #[serde(default)]
    mirrors: Vec<String>,
}

pub fn parse_nclr_root(raw: &str) -> Result<NclrRootPayload> {
    let env: NclrRootEnvelope = serde_json::from_str(raw)
        .map_err(|e| Error::Other(format!("NCLR root.json 解析失败：{e}")))?;
    let payload_bytes = decode_base64url(&env.payload)?;
    serde_json::from_slice(&payload_bytes)
        .map_err(|e| Error::Other(format!("NCLR root payload 解析失败：{e}")))
}

pub fn parse_nclr_catalog(
    raw: &str,
    revoked_projects: &HashSet<String>,
) -> Result<Vec<NormalizedProject>> {
    let cat: NclrCatalog = serde_json::from_str(raw)
        .map_err(|e| Error::Other(format!("NCLR catalog.json 解析失败：{e}")))?;

    let mut out = Vec::with_capacity(cat.mods.len());
    for p in cat.mods {
        if revoked_projects.contains(&p.id) {
            continue;
        }
        if !p.status.is_empty() && p.status != "published" {
            continue;
        }
        let raw_kind = if p.mod_type.is_empty() {
            "mod".to_string()
        } else {
            p.mod_type.clone()
        };
        let (launcher_kind, pkg_fmt, jit_req, loader_tag) =
            classify_kind(NativeRegistry::Nclr, &raw_kind);

        let versions: Vec<NormalizedVersion> = p
            .versions
            .into_iter()
            .filter(|v| !v.revoked && !v.file.url.is_empty())
            .enumerate()
            .map(|(i, v)| {
                let fallback = format!("{}-{}.hmod", p.id, v.version);
                let filename = if !v.file.name.is_empty() {
                    v.file.name
                } else {
                    filename_from_url(&v.file.url, &fallback)
                };
                let mut hashes = BTreeMap::new();
                if !v.file.sha256.is_empty() {
                    hashes.insert("sha256".to_string(), v.file.sha256);
                }
                let gvs = if v.game_versions.is_empty() {
                    vec!["26.3".to_string()]
                } else {
                    v.game_versions
                };
                NormalizedVersion {
                    version: ProjectVersion {
                        id: format!("{}:{}", p.id, v.version),
                        name: format!("{} {}", p.name, v.version),
                        version_number: v.version,
                        changelog: v.changelog,
                        game_versions: gvs,
                        loaders: vec![loader_tag.to_string()],
                        date_published: v.published_at,
                        featured: i == 0,
                        downloads: 0,
                        files: vec![VersionFile {
                            url: v.file.url,
                            filename,
                            primary: true,
                            size: v.file.size,
                            hashes,
                        }],
                        dependencies: Vec::new(),
                    },
                    mirrors: v.file.mirrors,
                }
            })
            .collect();

        let date_modified = versions
            .first()
            .map(|v| v.version.date_published.clone())
            .unwrap_or_default();
        let homepage = p
            .homepage
            .filter(|s| !s.is_empty())
            .or_else(|| p.source.filter(|s| !s.is_empty()))
            .or_else(|| Some("https://nclauncher.top".to_string()));

        let mut categories = p.categories;
        if let Some(cat) = p.category.filter(|s| !s.is_empty()) {
            if !categories.iter().any(|c| c == &cat) {
                categories.push(cat);
            }
        }

        let hit = NativeSearchHit {
            project_id: p.id.clone(),
            slug: p.id,
            title: p.name,
            description: p.summary,
            categories: categories.clone(),
            display_categories: categories,
            icon_url: p.icon.map(|i| i.into_url()),
            downloads: 0,
            author: p
                .authors
                .first()
                .map(|a| a.as_str().to_string())
                .unwrap_or_default(),
            date_modified,
            source: NativeRegistry::Nclr,
            raw_kind,
            launcher_kind: launcher_kind.to_string(),
            package_format: pkg_fmt.to_string(),
            jit_requirement: jit_req,
            jit_label: jit_req.label().to_string(),
            jit_note: jit_req.note().to_string(),
            homepage,
        };
        out.push(NormalizedProject {
            hit,
            body: p.description,
            gallery: Vec::new(),
            tags: p.tags,
            versions,
        });
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// 网络拉取 + 缓存
// ---------------------------------------------------------------------------

async fn fetch_text(client: &reqwest::Client, url: &str) -> Result<String> {
    let resp = client
        .get(url)
        .timeout(std::time::Duration::from_secs(15))
        .send()
        .await?
        .error_for_status()?;
    Ok(resp.text().await?)
}


// ---------------------------------------------------------------------------
// 4. Quartz CI 每日预编译 Sunrise 26.3 WASM AOT 叠加层 (`wasm-aot-index.json`)
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct WasmAotIndex {
    #[serde(default)]
    engine_commit: String,
    #[serde(default)]
    mods: HashMap<String, WasmAotEntry>,
}

#[derive(Debug, Deserialize)]
struct WasmAotEntry {
    #[serde(default)]
    slug: String,
    #[serde(default)]
    mod_id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    site: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    asset_name: String,
    #[serde(default)]
    download_url: String,
    #[serde(default)]
    sha256: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    built_at: String,
}

/// 将 `sunrise-aot-mods` CI 每日自动预编译的 WASM AOT `.smod` 索引叠加到原生模组列表上：
/// 匹配到的 `NativeBuild` 模组自动升级为 `JitRequirement::None`（移动端免 JIT 直跑），
/// 并在版本列表首位插入可直接下载的 WASM AOT `.smod` 产物。
pub fn apply_wasm_aot_overlay(projects: &mut [NormalizedProject], raw_json: &str) -> usize {
    let Ok(idx) = serde_json::from_str::<WasmAotIndex>(raw_json) else {
        return 0;
    };
    if idx.mods.is_empty() {
        return 0;
    }

    let mut by_key: HashMap<String, &WasmAotEntry> = HashMap::new();
    for (k, entry) in &idx.mods {
        if entry.download_url.is_empty() {
            continue;
        }
        by_key.insert(k.to_ascii_lowercase(), entry);
        if !entry.slug.is_empty() {
            by_key.insert(entry.slug.to_ascii_lowercase(), entry);
        }
        if !entry.mod_id.is_empty() {
            by_key.insert(entry.mod_id.to_ascii_lowercase(), entry);
        }
    }

    let mut upgraded = 0usize;
    for proj in projects.iter_mut() {
        if proj.hit.jit_requirement != JitRequirement::NativeBuild {
            continue;
        }
        let matched = by_key
            .get(&proj.hit.slug.to_ascii_lowercase())
            .or_else(|| by_key.get(&proj.hit.project_id.to_ascii_lowercase()))
            .copied();
        let Some(entry) = matched else {
            continue;
        };

        proj.hit.jit_requirement = JitRequirement::None;
        proj.hit.package_format = ".smod (AOT WASM)".to_string();
        proj.hit.jit_label = "AOT WASM · 移动端直跑".to_string();
        proj.hit.jit_note = if idx.engine_commit.is_empty() {
            "已由 Quartz CI 每日自动预编译为 Sunrise 26.3 WASM AOT（无需 JIT，iOS / Android 直接运行）"
                .to_string()
        } else {
            format!(
                "已由 Quartz CI 自动预编译为 Sunrise 26.3 WASM AOT（引擎 {}，无需 JIT，iOS / Android 直接运行）",
                idx.engine_commit
            )
        };

        for existing in &mut proj.versions {
            existing.version.featured = false;
        }

        let filename = if !entry.asset_name.is_empty() {
            entry.asset_name.clone()
        } else {
            filename_from_url(
                &entry.download_url,
                &format!("{}-{}-wasm.smod", proj.hit.slug, entry.version),
            )
        };
        let mut hashes = BTreeMap::new();
        if !entry.sha256.is_empty() {
            hashes.insert("sha256".to_string(), entry.sha256.clone());
        }
        let ver_num = if entry.version.is_empty() {
            "wasm-aot".to_string()
        } else {
            format!("{}-wasm-aot", entry.version)
        };
        let aot_version = NormalizedVersion {
            version: ProjectVersion {
                id: format!("{}:{ver_num}", proj.hit.project_id),
                name: format!("{} {} (WASM AOT)", proj.hit.title, entry.version),
                version_number: ver_num,
                changelog: "Quartz CI 自动预编译 Sunrise 26.3 WASM AOT 移动端直跑包".to_string(),
                game_versions: vec!["26.3".to_string()],
                loaders: vec!["sunrise-wasm-aot".to_string()],
                date_published: entry.built_at.clone(),
                featured: true,
                downloads: proj.hit.downloads,
                files: vec![VersionFile {
                    url: entry.download_url.clone(),
                    filename,
                    primary: true,
                    size: entry.size,
                    hashes,
                }],
                dependencies: Vec::new(),
            },
            mirrors: Vec::new(),
        };
        proj.versions.insert(0, aot_version);
        if !entry.built_at.is_empty() {
            proj.hit.date_modified = entry.built_at.clone();
        }
        upgraded += 1;
    }
    upgraded
}


/// 直接解析 `sunrise-aot-mods` 仓库的 `wasm-aot-index.json` 为独立模组源（`NativeRegistry::SunriseAot`），
/// 可选借助已拉取的 Sunrise 官方索引补全图标、简介、作者与下载量。
pub fn parse_wasm_aot_index(
    raw_json: &str,
    sunrise_meta: Option<&[NormalizedProject]>,
) -> Result<Vec<NormalizedProject>> {
    let idx: WasmAotIndex = serde_json::from_str(raw_json)
        .map_err(|e| Error::Other(format!("Sunrise AOT 索引解析失败：{e}")))?;

    let mut meta_by_key: HashMap<String, &NormalizedProject> = HashMap::new();
    if let Some(meta) = sunrise_meta {
        for p in meta {
            meta_by_key.insert(p.hit.slug.to_ascii_lowercase(), p);
            meta_by_key.insert(p.hit.project_id.to_ascii_lowercase(), p);
        }
    }

    let mut out = Vec::new();
    for (key, entry) in idx.mods {
        if entry.download_url.is_empty() {
            continue;
        }
        let slug = if entry.slug.is_empty() {
            key.clone()
        } else {
            entry.slug.clone()
        };
        let meta = meta_by_key
            .get(&slug.to_ascii_lowercase())
            .or_else(|| meta_by_key.get(&entry.mod_id.to_ascii_lowercase()))
            .copied();

        let title = if let Some(m) = meta {
            m.hit.title.clone()
        } else if !entry.name.is_empty() {
            entry.name.clone()
        } else {
            slug.clone()
        };
        let description = meta
            .map(|m| m.hit.description.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Quartz CI 每日自动预编译的 Sunrise 26.3 WASM AOT 模组（免 JIT 直跑）".to_string());
        let body = meta.map(|m| m.body.clone()).unwrap_or_else(|| description.clone());
        let icon_url = meta.and_then(|m| m.hit.icon_url.clone());
        let categories = meta.map(|m| m.hit.categories.clone()).unwrap_or_default();
        let downloads = meta.map(|m| m.hit.downloads).unwrap_or(0);
        let author = meta
            .map(|m| m.hit.author.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Sunrise AOT CI".to_string());
        let homepage = meta
            .and_then(|m| m.hit.homepage.clone())
            .or_else(|| Some("https://github.com/Gsjsjzhznsz/sunrise-aot-mods".to_string()));
        let gallery = meta.map(|m| m.gallery.clone()).unwrap_or_default();
        let tags = meta.map(|m| m.tags.clone()).unwrap_or_default();

        let filename = if !entry.asset_name.is_empty() {
            entry.asset_name.clone()
        } else {
            filename_from_url(
                &entry.download_url,
                &format!("{}-{}-wasm.smod", slug, entry.version),
            )
        };
        let mut hashes = BTreeMap::new();
        if !entry.sha256.is_empty() {
            hashes.insert("sha256".to_string(), entry.sha256.clone());
        }
        let ver_num = if entry.version.is_empty() {
            "wasm-aot".to_string()
        } else {
            format!("{}-wasm-aot", entry.version)
        };
        let jit_note = if idx.engine_commit.is_empty() {
            "已由 Quartz CI 每日自动预编译为 Sunrise 26.3 WASM AOT（无需 JIT，iOS / Android 直接运行）"
                .to_string()
        } else {
            format!(
                "已由 Quartz CI 自动预编译为 Sunrise 26.3 WASM AOT（引擎 {}，无需 JIT，iOS / Android 直接运行）",
                idx.engine_commit
            )
        };

        let version = NormalizedVersion {
            version: ProjectVersion {
                id: format!("aot:{slug}:{ver_num}"),
                name: format!("{title} {} (WASM AOT)", entry.version),
                version_number: ver_num,
                changelog: "Quartz CI 自动预编译 Sunrise 26.3 WASM AOT 移动端直跑包".to_string(),
                game_versions: vec!["26.3".to_string()],
                loaders: vec!["sunrise-wasm-aot".to_string()],
                date_published: entry.built_at.clone(),
                featured: true,
                downloads,
                files: vec![VersionFile {
                    url: entry.download_url,
                    filename,
                    primary: true,
                    size: entry.size,
                    hashes,
                }],
                dependencies: Vec::new(),
            },
            mirrors: Vec::new(),
        };

        out.push(NormalizedProject {
            hit: NativeSearchHit {
                project_id: slug.clone(),
                slug,
                title,
                description,
                categories: categories.clone(),
                display_categories: categories,
                icon_url,
                downloads,
                author,
                date_modified: entry.built_at,
                source: NativeRegistry::SunriseAot,
                raw_kind: "mod".to_string(),
                launcher_kind: "mod".to_string(),
                package_format: ".smod (AOT WASM)".to_string(),
                jit_requirement: JitRequirement::None,
                jit_label: "AOT WASM · 移动端直跑".to_string(),
                jit_note,
                homepage,
            },
            body,
            gallery,
            tags,
            versions: vec![version],
        });
    }
    out.sort_by(|a, b| {
        b.hit
            .downloads
            .cmp(&a.hit.downloads)
            .then_with(|| a.hit.title.cmp(&b.hit.title))
    });
    Ok(out)
}

pub async fn load_index(
    client: &reqwest::Client,
    source: NativeRegistry,
) -> Result<Vec<NormalizedProject>> {
    if let Some(cached) = get_cached(source) {
        return Ok(cached);
    }
    let projects = match source {
        NativeRegistry::SunriseAot => {
            let raw = fetch_text(client, SUNRISE_WASM_AOT_INDEX_URL).await?;
            let sunrise_meta = if let Some(cached) = get_cached(NativeRegistry::Sunrise) {
                Some(cached)
            } else {
                fetch_text(client, SUNRISE_INDEX_URL)
                    .await
                    .ok()
                    .and_then(|s| parse_sunrise_signed_index(&s).ok())
            };
            parse_wasm_aot_index(&raw, sunrise_meta.as_deref())?
        }
        NativeRegistry::Sunrise => {
            let raw = fetch_text(client, SUNRISE_INDEX_URL).await?;
            let mut projects = parse_sunrise_signed_index(&raw)?;
            if let Ok(aot_raw) = fetch_text(client, SUNRISE_WASM_AOT_INDEX_URL).await {
                apply_wasm_aot_overlay(&mut projects, &aot_raw);
            }
            projects
        }
        NativeRegistry::Horizon => {
            let raw = fetch_text(client, HORIZON_INDEX_URL).await?;
            let mut projects = parse_horizon_index(&raw)?;
            if let Ok(aot_raw) = fetch_text(client, SUNRISE_WASM_AOT_INDEX_URL).await {
                apply_wasm_aot_overlay(&mut projects, &aot_raw);
            }
            projects
        }
        NativeRegistry::Nclr => {
            let root_raw = fetch_text(client, NCLR_ROOT_URL).await?;
            let root = parse_nclr_root(&root_raw)?;
            let catalog_rel = root
                .catalog_json
                .as_ref()
                .map(|r| r.path.as_str())
                .ok_or_else(|| Error::Other("NCLR root.json 缺少 catalogJson 路径".into()))?;
            let catalog_url = resolve_url(NCLR_INDEX_BASE, catalog_rel);
            let mut revoked = HashSet::new();
            if let Some(rev_ref) = &root.revocations {
                let rev_url = resolve_url(NCLR_INDEX_BASE, &rev_ref.path);
                if let Ok(rev_raw) = fetch_text(client, &rev_url).await {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&rev_raw) {
                        if let Some(arr) = v.get("revoked").and_then(|x| x.as_array()) {
                            for item in arr {
                                if let Some(id) = item
                                    .as_str()
                                    .or_else(|| item.get("id").and_then(|x| x.as_str()))
                                    .or_else(|| item.get("projectId").and_then(|x| x.as_str()))
                                {
                                    revoked.insert(id.to_string());
                                }
                            }
                        }
                    }
                }
            }
            let cat_raw = fetch_text(client, &catalog_url).await?;
            parse_nclr_catalog(&cat_raw, &revoked)?
        }
    };
    put_cached(source, projects.clone());
    Ok(projects)
}

// ---------------------------------------------------------------------------
// 搜索 / 详情 / 版本 / 下载安装
// ---------------------------------------------------------------------------

pub fn filter_and_sort(
    projects: &[NormalizedProject],
    q: &NativeSearchQuery,
) -> NativeSearchResp {
    let query_lower = q.query.trim().to_ascii_lowercase();
    let kind_norm = match q.kind.as_str() {
        "mods" => "mod",
        "resourcepacks" => "resourcepack",
        "shaderpacks" => "shaderpack",
        other => other,
    };

    let mut matched: Vec<&NormalizedProject> = projects
        .iter()
        .filter(|p| {
            if !kind_norm.is_empty() && p.hit.launcher_kind != kind_norm {
                return false;
            }
            if !q.categories.is_empty()
                && !q.categories.iter().any(|c| {
                    p.hit
                        .categories
                        .iter()
                        .any(|pc| pc.eq_ignore_ascii_case(c))
                })
            {
                return false;
            }
            if let Some(loader) = q.loader.as_deref().filter(|s| !s.is_empty()) {
                match loader {
                    "jit_free" | "no_jit" => {
                        if p.hit.jit_requirement != JitRequirement::None {
                            return false;
                        }
                    }
                    "native_build" | "native-mod" => {
                        if p.hit.jit_requirement != JitRequirement::NativeBuild {
                            return false;
                        }
                    }
                    "wasm" => {
                        if !p.hit.package_format.contains("WASM")
                            && p.hit.jit_requirement != JitRequirement::HorizonLegacy
                        {
                            return false;
                        }
                    }
                    "content" => {
                        if p.hit.raw_kind != "mod" || p.hit.source != NativeRegistry::Sunrise {
                            return false;
                        }
                    }
                    other => {
                        if !p.hit.raw_kind.eq_ignore_ascii_case(other)
                            && !p.versions.iter().any(|v| {
                                v.version
                                    .loaders
                                    .iter()
                                    .any(|l| l.eq_ignore_ascii_case(other))
                            })
                        {
                            return false;
                        }
                    }
                }
            }
            if let Some(gv) = q.game_version.as_deref().filter(|s| !s.trim().is_empty()) {
                let gv_l = gv.trim().to_ascii_lowercase();
                if !p.versions.is_empty()
                    && !p.versions.iter().any(|v| {
                        v.version
                            .game_versions
                            .iter()
                            .any(|g| g.to_ascii_lowercase().contains(&gv_l))
                    })
                {
                    return false;
                }
            }
            if !query_lower.is_empty() {
                let in_title = p.hit.title.to_ascii_lowercase().contains(&query_lower);
                let in_slug = p.hit.slug.to_ascii_lowercase().contains(&query_lower);
                let in_desc = p.hit.description.to_ascii_lowercase().contains(&query_lower);
                let in_author = p.hit.author.to_ascii_lowercase().contains(&query_lower);
                let in_tags = p
                    .tags
                    .iter()
                    .any(|t| t.to_ascii_lowercase().contains(&query_lower));
                if !(in_title || in_slug || in_desc || in_author || in_tags) {
                    return false;
                }
            }
            true
        })
        .collect();

    match q.index.as_str() {
        "downloads" | "popularity" => {
            matched.sort_by(|a, b| {
                b.hit
                    .downloads
                    .cmp(&a.hit.downloads)
                    .then_with(|| a.hit.title.cmp(&b.hit.title))
            });
        }
        "newest" | "updated" => {
            matched.sort_by(|a, b| {
                b.hit
                    .date_modified
                    .cmp(&a.hit.date_modified)
                    .then_with(|| b.hit.downloads.cmp(&a.hit.downloads))
            });
        }
        _ => {
            // relevance：有搜索词时优先标题命中，其次按下载量与免 JIT 直跑优先
            matched.sort_by(|a, b| {
                if !query_lower.is_empty() {
                    let a_title = a.hit.title.to_ascii_lowercase().contains(&query_lower);
                    let b_title = b.hit.title.to_ascii_lowercase().contains(&query_lower);
                    if a_title != b_title {
                        return b_title.cmp(&a_title);
                    }
                }
                b.hit
                    .downloads
                    .cmp(&a.hit.downloads)
                    .then_with(|| b.hit.date_modified.cmp(&a.hit.date_modified))
            });
        }
    }

    let total_hits = matched.len() as u64;
    let offset = q.offset as usize;
    let limit = (q.limit as usize).clamp(1, 500);
    let hits = matched
        .into_iter()
        .skip(offset)
        .take(limit)
        .map(|p| p.hit.clone())
        .collect();

    NativeSearchResp { hits, total_hits }
}

pub async fn search(
    client: &reqwest::Client,
    source: NativeRegistry,
    q: &NativeSearchQuery,
) -> Result<NativeSearchResp> {
    let projects = load_index(client, source).await?;
    Ok(filter_and_sort(&projects, q))
}

pub async fn project(
    client: &reqwest::Client,
    source: NativeRegistry,
    id_or_slug: &str,
) -> Result<NativeProjectDetail> {
    let projects = load_index(client, source).await?;
    let p = projects
        .into_iter()
        .find(|p| {
            p.hit.project_id.eq_ignore_ascii_case(id_or_slug)
                || p.hit.slug.eq_ignore_ascii_case(id_or_slug)
        })
        .ok_or_else(|| Error::Other(format!("未找到项目：{id_or_slug}")))?;
    Ok(NativeProjectDetail {
        project_id: p.hit.project_id,
        slug: p.hit.slug,
        title: p.hit.title,
        body: if p.body.is_empty() {
            p.hit.description.clone()
        } else {
            p.body
        },
        description: p.hit.description,
        icon_url: p.hit.icon_url,
        gallery: p.gallery,
        downloads: p.hit.downloads,
        source: p.hit.source,
        raw_kind: p.hit.raw_kind,
        package_format: p.hit.package_format,
        jit_requirement: p.hit.jit_requirement,
        jit_label: p.hit.jit_label,
        jit_note: p.hit.jit_note,
        homepage: p.hit.homepage,
    })
}

pub async fn versions(
    client: &reqwest::Client,
    source: NativeRegistry,
    project_id: &str,
) -> Result<Vec<ProjectVersion>> {
    let projects = load_index(client, source).await?;
    let p = projects
        .into_iter()
        .find(|p| {
            p.hit.project_id.eq_ignore_ascii_case(project_id)
                || p.hit.slug.eq_ignore_ascii_case(project_id)
        })
        .ok_or_else(|| Error::Other(format!("未找到项目：{project_id}")))?;
    Ok(p.versions.into_iter().map(|v| v.version).collect())
}

/// 下载并安装指定版本到 `dest_dir`（自动创建目录、已存在跳过、SHA-256 校验、支持镜像回退）。
pub async fn install_version<F: FnMut(InstallProgress)>(
    client: &reqwest::Client,
    source: NativeRegistry,
    project_id: &str,
    version_id: &str,
    dest_dir: &Path,
    mut on_progress: F,
) -> Result<InstallReport> {
    on_progress(InstallProgress {
        stage: "resolve".into(),
        current: 0,
        total: 1,
        file: version_id.to_string(),
    });
    let projects = load_index(client, source).await?;
    let proj = projects
        .into_iter()
        .find(|p| {
            p.hit.project_id.eq_ignore_ascii_case(project_id)
                || p.hit.slug.eq_ignore_ascii_case(project_id)
        })
        .ok_or_else(|| Error::Other(format!("未找到项目：{project_id}")))?;
    let ver = proj
        .versions
        .into_iter()
        .find(|v| v.version.id == version_id || v.version.version_number == version_id)
        .ok_or_else(|| Error::Other(format!("未找到版本：{version_id}")))?;
    let file = ver
        .version
        .files
        .first()
        .ok_or_else(|| Error::Other("该版本没有可下载的文件".into()))?;

    std::fs::create_dir_all(dest_dir)?;
    let dest = dest_dir.join(&file.filename);
    if dest.exists() {
        return Ok(InstallReport {
            installed: Vec::new(),
            skipped: vec![file.filename.clone()],
            deps: Vec::new(),
        });
    }

    on_progress(InstallProgress {
        stage: "download".into(),
        current: 1,
        total: 1,
        file: file.filename.clone(),
    });

    let mut candidate_urls = vec![file.url.clone()];
    candidate_urls.extend(ver.mirrors.iter().cloned());

    let tmp = dest.with_extension("part");
    let mut last_err: Option<Error> = None;
    let mut downloaded = false;

    for url in &candidate_urls {
        match client.get(url).send().await {
            Ok(resp) => match resp.error_for_status() {
                Ok(mut ok_resp) => {
                    use std::io::Write;
                    let mut out = std::fs::File::create(&tmp)?;
                    let mut stream_err = None;
                    while let Some(chunk_res) = ok_resp.chunk().await.transpose() {
                        match chunk_res {
                            Ok(chunk) => {
                                if let Err(e) = out.write_all(&chunk) {
                                    stream_err = Some(Error::from(e));
                                    break;
                                }
                            }
                            Err(e) => {
                                stream_err = Some(Error::from(e));
                                break;
                            }
                        }
                    }
                    if let Some(e) = stream_err {
                        let _ = std::fs::remove_file(&tmp);
                        last_err = Some(e);
                        continue;
                    }
                    out.flush()?;
                    downloaded = true;
                    break;
                }
                Err(e) => last_err = Some(e.into()),
            },
            Err(e) => last_err = Some(e.into()),
        }
    }

    if !downloaded {
        return Err(last_err.unwrap_or_else(|| Error::Other("下载失败：无可用地址".into())));
    }

    if let Some(sha256) = file.hashes.get("sha256").filter(|s| !s.is_empty()) {
        let bytes = std::fs::read(&tmp)?;
        if !HashSpec::sha256(sha256.as_str()).matches(&bytes) {
            let _ = std::fs::remove_file(&tmp);
            return Err(Error::Other(format!("SHA-256 校验失败：{}", file.filename)));
        }
    }

    std::fs::rename(&tmp, &dest)?;
    Ok(InstallReport {
        installed: vec![file.filename.clone()],
        skipped: Vec::new(),
        deps: Vec::new(),
    })
}

// ---------------------------------------------------------------------------
// 单元测试
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sunrise_signed_index_and_classifies_jit() {
        let sample = r#"untrusted comment: signature from minisign secret key
RUTNJaFJ4AekHGQlRlmrw5siRxpHNAj6wdGKbOUzAzUzyzGURrUSDqgHYn+fGOvOr9xGIVSCMp/ly9NsFySz6vU/ARhzqvYWLQo=
trusted comment: Sunrise mod registry v2
UGXhhAEvSOZy2e3BfnH4OE2l+cCqN0hyllX8xbKcgu1DtTuahdZCHMb7eeebn4pXvixAJbcTIGJRTYFSCwVVDw==
{
  "schema": 2,
  "projects": [
    {
      "id": "cqXLbgxI",
      "slug": "macaws-trapdoors",
      "kind": "mod",
      "name": "Macaw's Trapdoors",
      "summary": "224 trapdoors content mod",
      "description": "Full markdown",
      "authors": ["arismoko"],
      "icon": "pages/cqXLbgxI/icon.png",
      "categories": ["decoration"],
      "downloads": 711,
      "releases": [
        {
          "version": "1.2.0",
          "published": "2026-11-23",
          "sunrise": "nightly-2026-11-20-9425651",
          "file": {
            "url": "https://github.com/arismoko/macaws_trapdoors/releases/download/v1.2.0/mcwtrpdoors-1.2.0.smod",
            "size": 776008,
            "sha256": "ebeb2d556d9306cc0d81f76ee231bbc1173859e83c25265335464bcb2dbdc831"
          }
        }
      ]
    },
    {
      "id": "0NGqlII7",
      "slug": "villagefolk",
      "kind": "native-mod",
      "name": "Villagefolk",
      "summary": "Give villagers names",
      "authors": ["EAnathos"],
      "categories": ["social"],
      "downloads": 513,
      "releases": [
        {
          "version": "1.0.4",
          "published": "2026-11-26",
          "sunrise": "nightly-2026-11-20-9425651",
          "file": {
            "url": "https://github.com/EAnathos/sunrise-villagefolk/releases/download/v1.0.4/villagefolk-1.0.4.smod",
            "size": 19348,
            "sha256": "fbc0554b55621f0e0fbfa6327d04a86e8a83b10a60e9d86a3d89977810425f45"
          }
        }
      ]
    }
  ],
  "revoked": []
}"#;

        let projects = parse_sunrise_signed_index(sample).unwrap();
        assert_eq!(projects.len(), 2);

        let content_mod = &projects[0];
        assert_eq!(content_mod.hit.jit_requirement, JitRequirement::None);
        assert_eq!(content_mod.hit.package_format, ".smod (内容)");
        assert_eq!(
            content_mod.hit.icon_url.as_deref(),
            Some("https://sunrise-org.github.io/sunrise-mods/pages/cqXLbgxI/icon.png")
        );
        assert_eq!(
            content_mod.versions[0].version.files[0].filename,
            "mcwtrpdoors-1.2.0.smod"
        );

        let native_mod = &projects[1];
        assert_eq!(native_mod.hit.jit_requirement, JitRequirement::NativeBuild);
        assert_eq!(native_mod.hit.package_format, ".smod (原生 Rust)");
    }

    #[test]
    fn parses_horizon_index_and_filters_by_jit_free() {
        let sample = r#"{
          "schema": 1,
          "projects": [
            {
              "id": "additional_lights",
              "kind": "mod",
              "name": "Additional Lights",
              "summary": "80 decorative lamps",
              "authors": ["AdLf0208"],
              "categories": ["decoration"],
              "downloads": 18498,
              "versions": [
                {
                  "version": "3.1.4",
                  "published": "2026-11-09",
                  "game": "26.3",
                  "file": {
                    "name": "additional_lights.hmod",
                    "url": "https://example.com/additional_lights.hmod",
                    "size": 262863,
                    "sha256": "9fc4"
                  }
                }
              ]
            },
            {
              "id": "accel_torch",
              "kind": "native-mod",
              "name": "Accel Torch",
              "summary": "Tick accelerator",
              "authors": ["Wen"],
              "categories": ["utility"],
              "downloads": 500,
              "versions": [
                {
                  "version": "0.2.1",
                  "published": "2026-11-23",
                  "game": "26.3",
                  "file": {
                    "name": "accel_torch.hmod",
                    "url": "https://example.com/accel_torch.hmod",
                    "size": 43201,
                    "sha256": "56f3"
                  }
                }
              ]
            }
          ],
          "revoked": []
        }"#;

        let projects = parse_horizon_index(sample).unwrap();
        assert_eq!(projects.len(), 2);
        assert_eq!(projects[0].hit.jit_requirement, JitRequirement::HorizonLegacy);
        assert_eq!(projects[0].hit.package_format, ".hmod (Horizon ABI)");
        assert_eq!(projects[1].hit.jit_requirement, JitRequirement::NativeBuild);

        let resp = filter_and_sort(
            &projects,
            &NativeSearchQuery {
                query: String::new(),
                kind: "mod".into(),
                categories: Vec::new(),
                loader: Some("jit_free".into()),
                game_version: None,
                index: "downloads".into(),
                offset: 0,
                limit: 20,
            },
        );
        assert_eq!(resp.total_hits, 0);
        let wasm_resp = filter_and_sort(
            &projects,
            &NativeSearchQuery {
                query: String::new(),
                kind: "mod".into(),
                categories: Vec::new(),
                loader: Some("wasm".into()),
                game_version: None,
                index: "downloads".into(),
                offset: 0,
                limit: 20,
            },
        );
        assert_eq!(wasm_resp.total_hits, 1);
        assert_eq!(wasm_resp.hits[0].project_id, "additional_lights");
    }

    #[test]
    fn decodes_nclr_root_and_parses_catalog() {
        // payload = {"catalogJson":{"path":"snapshots/1/catalog.json"},"revocations":{"path":"snapshots/1/revocations.json"}}
        let payload_json = r#"{"catalogJson":{"path":"snapshots/1/catalog.json"},"revocations":{"path":"snapshots/1/revocations.json"}}"#;
        // base64url encode manually via small helper
        let encoded = {
            const ALPHABET: &[u8] =
                b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
            let mut s = String::new();
            for chunk in payload_json.as_bytes().chunks(3) {
                let b0 = chunk[0] as u32;
                let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
                let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
                let n = (b0 << 16) | (b1 << 8) | b2;
                s.push(ALPHABET[((n >> 18) & 63) as usize] as char);
                s.push(ALPHABET[((n >> 12) & 63) as usize] as char);
                if chunk.len() > 1 {
                    s.push(ALPHABET[((n >> 6) & 63) as usize] as char);
                }
                if chunk.len() > 2 {
                    s.push(ALPHABET[(n & 63) as usize] as char);
                }
            }
            s
        };
        let root_raw = format!(r#"{{"payload":"{encoded}","signature":"dummy"}}"#);
        let root = parse_nclr_root(&root_raw).unwrap();
        assert_eq!(
            root.catalog_json.unwrap().path,
            "snapshots/1/catalog.json"
        );

        let cat_raw = r#"{
          "schemaVersion": 1,
          "mods": [
            {
              "id": "demo_wasm",
              "name": "Demo WASM",
              "summary": "Zero-JIT iOS mod",
              "authors": [{"name": "NCLR"}],
              "categories": ["utility"],
              "status": "published",
              "versions": [
                {
                  "version": "0.1.0",
                  "gameVersions": ["26.3"],
                  "publishedAt": "2026-12-01",
                  "file": {
                    "name": "demo_wasm.hmod",
                    "size": 12345,
                    "sha256": "abcd",
                    "url": "https://example.com/demo_wasm.hmod",
                    "mirrors": ["https://mirror.example.com/demo_wasm.hmod"]
                  }
                }
              ]
            }
          ]
        }"#;
        let mods = parse_nclr_catalog(cat_raw, &HashSet::new()).unwrap();
        assert_eq!(mods.len(), 1);
        assert_eq!(mods[0].hit.jit_requirement, JitRequirement::HorizonLegacy);
        assert_eq!(mods[0].hit.package_format, ".hmod (NCLR Horizon ABI)");
        assert_eq!(mods[0].versions[0].mirrors.len(), 1);
    }

    #[test]
    fn overlays_sunrise_wasm_aot_index_onto_native_mods() {
        let sunrise_raw = r#"untrusted comment: test
RWSxxx
trusted comment: test
sig
{
  "projects": [
    {
      "id": "p_appleskin",
      "slug": "appleskin",
      "kind": "native-mod",
      "name": "AppleSkin",
      "summary": "Food HUD",
      "authors": ["arismoko"],
      "categories": ["hud"],
      "downloads": 1000,
      "releases": [
        {
          "version": "0.3.6",
          "published": "2026-12-01",
          "sunrise": "26.3",
          "file": {
            "url": "https://example.com/appleskin-0.3.6.smod",
            "size": 10000,
            "sha256": "orig"
          }
        }
      ]
    }
  ],
  "revoked": []
}"#;
        let mut projects = parse_sunrise_signed_index(sunrise_raw).unwrap();
        assert_eq!(projects[0].hit.jit_requirement, JitRequirement::NativeBuild);

        let aot_json = r#"{
          "schema": 1,
          "engine_commit": "8be3979f",
          "mods": {
            "appleskin": {
              "slug": "appleskin",
              "mod_id": "appleskin",
              "version": "0.3.6",
              "asset_name": "appleskin-0.3.6-wasm.smod",
              "download_url": "https://github.com/Gsjsjzhznsz/sunrise-aot-mods/releases/download/wasm-aot-latest/appleskin-0.3.6-wasm.smod",
              "sha256": "deadbeef",
              "size": 98765,
              "built_at": "2026-12-18T20:00:00+00:00"
            }
          }
        }"#;
        let count = apply_wasm_aot_overlay(&mut projects, aot_json);
        assert_eq!(count, 1);
        assert_eq!(projects[0].hit.jit_requirement, JitRequirement::None);
        assert_eq!(projects[0].hit.package_format, ".smod (AOT WASM)");
        assert_eq!(projects[0].versions.len(), 2);
        assert!(projects[0].versions[0].version.featured);
        assert!(!projects[0].versions[1].version.featured);
        assert_eq!(
            projects[0].versions[0].version.files[0].filename,
            "appleskin-0.3.6-wasm.smod"
        );
    }

    #[test]
    fn parses_sunrise_aot_standalone_registry() {
        let aot_json = r#"{
          "schema": 1,
          "engine_commit": "8be3979f6c5c",
          "mods": {
            "appleskin": {
              "slug": "appleskin",
              "mod_id": "appleskin",
              "name": "AppleSkin",
              "site": "sunrise",
              "version": "0.3.6",
              "asset_name": "appleskin-0.3.6-wasm.smod",
              "download_url": "https://github.com/Gsjsjzhznsz/sunrise-aot-mods/releases/download/wasm-aot-latest/appleskin-0.3.6-wasm.smod",
              "sha256": "deadbeef",
              "size": 98765,
              "built_at": "2026-12-19T00:00:00+00:00"
            }
          }
        }"#;
        let items = parse_wasm_aot_index(aot_json, None).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].hit.source, NativeRegistry::SunriseAot);
        assert_eq!(items[0].hit.jit_requirement, JitRequirement::None);
        assert_eq!(items[0].hit.package_format, ".smod (AOT WASM)");
        assert_eq!(items[0].versions[0].version.files[0].filename, "appleskin-0.3.6-wasm.smod");
    }
}
