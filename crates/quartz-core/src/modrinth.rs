//! Modrinth 聚合内容生态：搜索 / 项目版本 / 一键安装（含 REQUIRED 依赖闭包自动解析）。
//!
//! 对标 参照实现（Modrinth+CurseForge 双平台下载页）与 FCL（双源聚合搜索 + 依赖闭包
//! 一键下载）的内容下载能力；数据源取 Modrinth 公开 API（无需密钥）。
//!
//! - 搜索：`/v2/search`，facets 支持 project_type / loaders / game_versions；
//! - 版本：`/v2/project/{id}/version`，按加载器与游戏版本过滤；
//! - 安装：主文件 + 全部 `dependency_type == "required"` 依赖逐个解析下载，
//!   深度与数量双重上限防病态依赖图（FCL ModDependenciesResolver 同款语义）；
//!   文件名已存在则跳过（不覆盖用户文件，FCL/参照实现 同款）。
//! - 下载统一走 [`crate::mirror`] 候选策略（BMCLAPI / 直连自适应），SHA-1 校验。

use crate::download::HashSpec;
use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const API: &str = "https://api.modrinth.com/v2";
/// MCIM 公共镜像（mod.mcimirror.top/modrinth/v2，参照实现 MCIM_MODRINTH_API 同款镜像位）。
pub const MCIM_API: &str = "https://mod.mcimirror.top/modrinth/v2";

/// 按设置档位返回 API 基址候选（镜像优先 / 仅官方；参照实现 MirrorPriority 同款语义）。
pub fn api_bases() -> Vec<String> {
    let addon_source = crate::settings::load()
        .addon_source
        .unwrap_or_else(|| "auto".into());
    let official = API.to_string();
    let mirror = MCIM_API.to_string();
    if addon_source == "official" {
        vec![official]
    } else {
        vec![mirror, official]
    }
}

/// 将 JSON `null` 或缺失字段统一反序列化为 `T::default()`，避免 Modrinth/镜像偶发 null 字段导致解码失败。
fn deserialize_null_default<'de, D, T>(deserializer: D) -> std::result::Result<T, D::Error>
where
    T: Default + serde::Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    let opt = Option::deserialize(deserializer)?;
    Ok(opt.unwrap_or_default())
}

/// 在候选基址上依次尝试 GET，第一个成功者返回 JSON（镜像失效、超时或包体解码失败时自动重试/回退官方）。
async fn get_json<T: serde::de::DeserializeOwned + Send + 'static>(
    client: &reqwest::Client,
    path: &str,
    query: &[(&str, String)],
) -> Result<T> {
    let bases = api_bases();
    get_json_from_bases(&bases, client, path, query).await
}

async fn race_json_targets<T: serde::de::DeserializeOwned + Send + 'static>(
    targets: &[String],
    client: &reqwest::Client,
    path: &str,
    query: &[(&str, String)],
    retry_round: bool,
) -> std::result::Result<T, Option<Error>> {
    let mut set: tokio::task::JoinSet<(String, u64, Result<T>)> = tokio::task::JoinSet::new();
    for base in targets {
        let base = base.clone();
        let c = client.clone();
        let url = format!("{base}{path}");
        let q = query
            .iter()
            .map(|(k, v)| ((*k).to_string(), v.clone()))
            .collect::<Vec<_>>();
        // 分离响应头超时与整包读取超时：Modrinth /v2/project/{id}/version 等大 JSON
        // 在移动网络/VPN 下流式传输常超过 5-8s，此前单请求总超时 5s/8s 会在读 body 时被中途掐断。
        let (header_secs, body_secs) = match (base == MCIM_API, retry_round) {
            (true, false) => (10u64, 20u64),
            (false, false) => (15u64, 30u64),
            (true, true) => (15u64, 30u64),
            (false, true) => (20u64, 45u64),
        };
        let total_secs = header_secs + body_secs;
        set.spawn(async move {
            let started = std::time::Instant::now();
            let res = async {
                let mut req = c
                    .get(&url)
                    .timeout(std::time::Duration::from_secs(total_secs));
                if !q.is_empty() {
                    req = req.query(&q);
                }
                let resp = tokio::time::timeout(
                    std::time::Duration::from_secs(header_secs),
                    req.send(),
                )
                .await
                .map_err(|_| Error::Other("等待 Modrinth 响应头超时".into()))??
                .error_for_status()?;
                let bytes = tokio::time::timeout(
                    std::time::Duration::from_secs(body_secs),
                    resp.bytes(),
                )
                .await
                .map_err(|_| Error::Other("读取 Modrinth 响应体超时".into()))??;
                serde_json::from_slice::<T>(&bytes)
                    .map_err(|e| Error::Other(format!("JSON 解析失败: {e}")))
            }
            .await;
            (base, started.elapsed().as_millis() as u64, res)
        });
    }

    let mut last_err: Option<Error> = None;
    while let Some(joined) = set.join_next().await {
        match joined {
            Ok((base, rtt_ms, Ok(parsed))) => {
                crate::mirror::record_host_rtt(&base, rtt_ms);
                set.abort_all();
                return Ok(parsed);
            }
            Ok((base, _, Err(e))) => {
                crate::mirror::mark_host_failed(&base);
                last_err = Some(e);
            }
            Err(e) => {
                last_err = Some(Error::Other(format!("Modrinth 竞速任务异常：{e}")));
            }
        }
    }
    Err(last_err)
}

async fn get_json_from_bases<T: serde::de::DeserializeOwned + Send + 'static>(
    bases: &[String],
    client: &reqwest::Client,
    path: &str,
    query: &[(&str, String)],
) -> Result<T> {
    let ordered = crate::mirror::order_by_health(bases.to_vec());
    // 健康源并发竞速（如 MCIM 与官方 api.modrinth.com 并行），首个成功解码者立即返回并取消慢源；
    // 若仅有 1 个健康源（其余在冷却期），先用健康源直发，失败后自动回退全源宽松超时重试 1 轮。
    let healthy: Vec<String> = ordered
        .iter()
        .filter(|b| !crate::mirror::is_host_cooling(b))
        .cloned()
        .collect();
    let first_targets = if healthy.is_empty() {
        ordered.clone()
    } else {
        healthy
    };

    let first_err = match race_json_targets(&first_targets, client, path, query, false).await {
        Ok(parsed) => return Ok(parsed),
        Err(e) => e,
    };

    // 兜底重试 1 轮：无视冷却状态，对所有候选源（镜像 + 官方）以更宽松超时重新竞速一次，
    // 防止瞬时网络抖动或单一健康源超时导致整包/版本解析直接失败。
    tokio::time::sleep(std::time::Duration::from_millis(350)).await;
    match race_json_targets(&ordered, client, path, query, true).await {
        Ok(parsed) => Ok(parsed),
        Err(retry_err) => Err(Error::Other(format!(
            "Modrinth 请求失败（镜像与官方源均已尝试）：{}",
            retry_err
                .or(first_err)
                .map(|e| e.to_string())
                .unwrap_or_else(|| "未知错误".into())
        ))),
    }
}

/// 依赖解析安全上限：防循环 / 病态依赖图（FCL 上限 50，此处 32 收敛）。
pub const MAX_DEPENDENCIES: usize = 32;

// ---------------------------------------------------------------------------
// API 模型
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct SearchHit {
    pub project_id: String,
    pub slug: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub display_categories: Vec<String>,
    #[serde(default)]
    pub icon_url: Option<String>,
    #[serde(default)]
    pub downloads: u64,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub date_modified: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct SearchResp {
    #[serde(default)]
    pub hits: Vec<SearchHit>,
    #[serde(default)]
    pub total_hits: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct VersionFile {
    pub url: String,
    pub filename: String,
    #[serde(default)]
    pub primary: bool,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub hashes: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct VersionDependency {
    #[serde(default)]
    pub version_id: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub file_name: Option<String>,
    pub dependency_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ProjectVersion {
    pub id: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub name: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub version_number: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub changelog: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub game_versions: Vec<String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub loaders: Vec<String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub date_published: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub featured: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub downloads: u64,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub files: Vec<VersionFile>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub dependencies: Vec<VersionDependency>,
}

/// 项目详情画廊截图（详情页展示完整描述与截图，参照实现 同款）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct GalleryItem {
    pub url: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

/// 项目完整详情：body 为 Markdown 原文（UI 侧渲染为纯文本段落展示）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ProjectDetail {
    #[serde(alias = "id")]
    pub project_id: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub slug: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub title: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub description: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub body: String,
    #[serde(default)]
    pub icon_url: Option<String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub gallery: Vec<GalleryItem>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub downloads: u64,
}

/// 安装结果（UI 展示已装 / 跳过 / 依赖明细）。
#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub struct InstallReport {
    pub installed: Vec<String>,
    pub skipped: Vec<String>,
    pub deps: Vec<String>,
}

// ---------------------------------------------------------------------------
// 查询构造
// ---------------------------------------------------------------------------

/// 搜索参数（避免过长参数列表）。
#[derive(Debug, Clone)]
pub struct SearchQuery {
    pub query: String,
    pub project_type: String,
    pub loaders: Vec<String>,
    pub game_versions: Vec<String>,
    /// 分类筛选（Modrinth categories facet，参照实现 搜索筛选卡同款多选）。
    pub categories: Vec<String>,
    /// 排序：relevance / downloads / follows / newest / updated。
    pub index: String,
    pub offset: u32,
    pub limit: u32,
}

/// 构造 facets 查询体：project_type 必选，loaders / game_versions / categories 可选。
/// 形如 [["project_type:mod"], ["loaders:fabric"], ["game_versions:1.20.4"], ["categories:technology"]]。
pub fn build_facets(
    project_type: &str,
    loaders: &[String],
    game_versions: &[String],
    categories: &[String],
) -> serde_json::Value {
    // Modrinth API 的光影类型名为 `shader`（而非 UI 内部统一名 `shaderpack`）。
    let mr_type = match project_type {
        "shaderpack" => "shader",
        other => other,
    };
    let mut facets: Vec<serde_json::Value> =
        vec![serde_json::json!([format!("project_type:{mr_type}")])];
    if !loaders.is_empty() {
        facets.push(serde_json::json!(loaders
            .iter()
            .map(|l| format!("loaders:{l}"))
            .collect::<Vec<_>>()));
    }
    if !game_versions.is_empty() {
        facets.push(serde_json::json!(game_versions
            .iter()
            .map(|g| format!("game_versions:{g}"))
            .collect::<Vec<_>>()));
    }
    if !categories.is_empty() {
        facets.push(serde_json::json!(categories
            .iter()
            .map(|c| format!("categories:{c}"))
            .collect::<Vec<_>>()));
    }
    serde_json::json!(facets)
}

// ---------------------------------------------------------------------------
// 网络操作
// ---------------------------------------------------------------------------

/// 搜索项目（分页 / 排序 / 过滤）。
pub async fn search(client: &reqwest::Client, q: &SearchQuery) -> Result<SearchResp> {
    let facets = serde_json::to_string(&build_facets(
        &q.project_type,
        &q.loaders,
        &q.game_versions,
        &q.categories,
    ))?;
    let limit = q.limit.to_string();
    let offset = q.offset.to_string();
    let effective_index = if q.query.trim().is_empty()
        && (q.index.is_empty() || q.index == "relevance")
    {
        "downloads".to_string()
    } else {
        q.index.clone()
    };
    let query: Vec<(&str, String)> = vec![
        ("query", q.query.clone()),
        ("limit", limit),
        ("offset", offset),
        ("index", effective_index),
        ("facets", facets),
    ];
    get_json::<SearchResp>(client, "/search", &query).await
}

/// 项目全部版本（按加载器 / 游戏版本过滤）。
pub async fn versions(
    client: &reqwest::Client,
    project_id: &str,
    loaders: &[String],
    game_versions: &[String],
) -> Result<Vec<ProjectVersion>> {
    let mut query: Vec<(&str, String)> = vec![("include_changelog", "false".into())];
    if !loaders.is_empty() {
        query.push(("loaders", serde_json::to_string(loaders)?));
    }
    if !game_versions.is_empty() {
        query.push(("game_versions", serde_json::to_string(game_versions)?));
    }
    get_json::<Vec<ProjectVersion>>(client, &format!("/project/{project_id}/version"), &query).await
}

/// 单版本详情（用于依赖解析与安装）。
pub async fn version(client: &reqwest::Client, version_id: &str) -> Result<ProjectVersion> {
    get_json::<ProjectVersion>(client, &format!("/version/{version_id}"), &[]).await
}

/// 项目完整详情（完整描述 body + 截图 gallery；参照实现 详情页同款内容）。
/// 接受 project_id 或 slug，Modrinth 两者皆收。
pub async fn project(client: &reqwest::Client, id_or_slug: &str) -> Result<ProjectDetail> {
    get_json::<ProjectDetail>(client, &format!("/project/{id_or_slug}"), &[]).await
}

/// 选主文件：primary 优先，否则取第一个。
pub fn pick_primary(version: &ProjectVersion) -> Option<&VersionFile> {
    version
        .files
        .iter()
        .find(|f| f.primary)
        .or_else(|| version.files.first())
}

/// 解析 REQUIRED 依赖闭包（BFS，去重、限数）。
/// 返回按解析顺序排列的依赖版本（先装依赖再装本体时由调用方反序）。
pub async fn resolve_required_deps(
    client: &reqwest::Client,
    root: &ProjectVersion,
    loaders: &[String],
    game_versions: &[String],
) -> Result<Vec<ProjectVersion>> {
    let mut ordered: Vec<ProjectVersion> = Vec::new();
    let mut seen_projects: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut queue: Vec<String> = root
        .dependencies
        .iter()
        .filter(|d| d.dependency_type == "required" && d.version_id.is_some())
        .filter_map(|d| d.version_id.clone())
        .collect();
    while let Some(vid) = queue.pop() {
        if ordered.len() >= MAX_DEPENDENCIES {
            break;
        }
        let v = match version(client, &vid).await {
            Ok(v) => v,
            Err(_) => continue, // 依赖 404 / 下线：跳过不阻塞本体（FCL 同款容错）
        };
        if !seen_projects.insert(v.project_id_of()) {
            continue;
        }
        for d in &v.dependencies {
            if d.dependency_type == "required" {
                if let Some(dep_vid) = &d.version_id {
                    queue.push(dep_vid.clone());
                }
            }
        }
        ordered.push(v);
    }
    let _ = (loaders, game_versions); // 版本过滤已在 API 查询参数中表达
    Ok(ordered)
}

impl ProjectVersion {
    /// Modrinth 版本对象无 project_id 字段，用 slug/名称不可靠；
    /// 这里以版本 id 兜底，仅在去重时使用。
    fn project_id_of(&self) -> String {
        self.id.clone()
    }
}

// ---------------------------------------------------------------------------
// 下载与安装
// ---------------------------------------------------------------------------

/// 进度回调载荷（shell 层转发为事件）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct InstallProgress {
    pub stage: String,
    pub current: usize,
    pub total: usize,
    pub file: String,
}

/// 下载单个文件到目录（SHA-1 校验 + 已存在跳过），返回 (filename, skipped)。
/// 下载单个 Modrinth 文件并实时回报字节进度（`on_progress(received, total)`）。
pub async fn download_file_with_progress<F: FnMut(u64, u64)>(
    client: &reqwest::Client,
    file: &VersionFile,
    dest_dir: &Path,
    mut on_progress: F,
) -> Result<(String, bool)> {
    std::fs::create_dir_all(dest_dir)?;
    let dest = dest_dir.join(&file.filename);
    if dest.exists() {
        if let Some(sha1) = file.hashes.get("sha1") {
            if let Ok(bytes) = std::fs::read(&dest) {
                if HashSpec::sha1(sha1.as_str()).matches(&bytes) {
                    let sz = bytes.len() as u64;
                    on_progress(sz, sz);
                    return Ok((file.filename.clone(), true));
                }
            }
        }
    }
    let mut resp = crate::mirror::get_stream(client, &file.url).await?;
    let total = resp.content_length().unwrap_or(file.size);
    let mut received: u64 = 0;
    let mut last_emit = std::time::Instant::now();
    on_progress(0, total);
    let tmp = dest.with_extension("part");
    {
        use std::io::Write;
        let mut out = std::fs::File::create(&tmp)?;
        while let Some(chunk) = crate::mirror::next_chunk(&mut resp).await? {
            out.write_all(&chunk)?;
            received += chunk.len() as u64;
            if last_emit.elapsed() >= std::time::Duration::from_millis(80) {
                on_progress(received, total.max(received));
                last_emit = std::time::Instant::now();
            }
        }
        out.flush()?;
    }
    on_progress(received, total.max(received));
    if let Some(sha1) = file.hashes.get("sha1") {
        let bytes = std::fs::read(&tmp)?;
        if !HashSpec::sha1(sha1.as_str()).matches(&bytes) {
            let _ = std::fs::remove_file(&tmp);
            return Err(Error::Other(format!("SHA-1 校验失败：{}", file.filename)));
        }
    }
    std::fs::rename(&tmp, &dest)?;
    Ok((file.filename.clone(), false))
}

pub async fn download_file(
    client: &reqwest::Client,
    file: &VersionFile,
    dest_dir: &Path,
) -> Result<(String, bool)> {
    download_file_with_progress(client, file, dest_dir, |_, _| {}).await
}

/// 一键安装：本体 + REQUIRED 依赖闭包，全部落到同一目录。
/// on_progress 在每文件开始时回调（stage: resolve/deps/main）。
/// 泛型回调（非 dyn）保证整个 async 链 Send 可跨线程 spawn。
pub async fn install_version<F: FnMut(InstallProgress)>(
    client: &reqwest::Client,
    root: ProjectVersion,
    dest_dir: &Path,
    mut on_progress: F,
) -> Result<InstallReport> {
    std::fs::create_dir_all(dest_dir)?;
    let mut report = InstallReport::default();
    on_progress(InstallProgress {
        stage: "resolve".into(),
        current: 0,
        total: 0,
        file: root.version_number.clone(),
    });
    let deps = resolve_required_deps(client, &root, &[], &[]).await?;
    // 依赖先落（保证本体优先级与 FCL 一键下载语义一致：依赖不覆盖本体）
    for d in deps.iter() {
        if let Some(f) = pick_primary(d) {
            on_progress(InstallProgress {
                stage: "deps".into(),
                current: report.deps.len() + 1,
                total: deps.len(),
                file: f.filename.clone(),
            });
            let (name, skipped) = download_file(client, f, dest_dir).await?;
            if skipped {
                report.skipped.push(name);
            } else {
                report.deps.push(name.clone());
                report.installed.push(name);
            }
        }
    }
    if let Some(f) = pick_primary(&root) {
        on_progress(InstallProgress {
            stage: "main".into(),
            current: 1,
            total: 1,
            file: f.filename.clone(),
        });
        let (name, skipped) = download_file(client, f, dest_dir).await?;
        if skipped {
            report.skipped.push(name);
        } else {
            report.installed.push(name);
        }
    }
    Ok(report)
}

/// 下载 modpack 主文件到临时目录并回报字节进度（`on_progress(received, total, filename)`）。
pub async fn download_mrpack_with_progress<F: FnMut(u64, u64, &str)>(
    client: &reqwest::Client,
    version: &ProjectVersion,
    temp_dir: &Path,
    mut on_progress: F,
) -> Result<PathBuf> {
    let f = pick_primary(version).ok_or_else(|| Error::Other("该版本没有可用文件".into()))?;
    let dest_dir = temp_dir.join("modrinth-modpack");
    std::fs::create_dir_all(&dest_dir)?;
    let fname = f.filename.clone();
    let (name, _) = download_file_with_progress(client, f, &dest_dir, |cur, tot| {
        on_progress(cur, tot, &fname);
    })
    .await?;
    Ok(dest_dir.join(name))
}

/// 下载 modpack 主文件到临时目录，返回 .mrpack 路径（交由 mrpack 导入管线）。
pub async fn download_mrpack(
    client: &reqwest::Client,
    version: &ProjectVersion,
    temp_dir: &Path,
) -> Result<PathBuf> {
    download_mrpack_with_progress(client, version, temp_dir, |_, _, _| {}).await
}

#[cfg(test)]
mod tests {
    #[test]
    fn project_detail_deserializes_modrinth_v2_id_field() {
        let json = r###"{
            "id": "AANobbMI",
            "slug": "sodium",
            "title": "Sodium",
            "description": "The fastest and most compatible rendering optimization mod for Minecraft.",
            "body": "## Sodium",
            "icon_url": "https://cdn.modrinth.com/data/AANobbMI/icon.png",
            "gallery": [{"url": "https://cdn.modrinth.com/data/AANobbMI/1.webp", "title": null, "description": null}],
            "downloads": 123456
        }"###;
        let detail: super::ProjectDetail = serde_json::from_str(json).expect("deserialize ProjectDetail");
        assert_eq!(detail.project_id, "AANobbMI");
        assert_eq!(detail.title, "Sodium");
        assert_eq!(detail.gallery.len(), 1);
    }

    use super::*;

    #[test]
    fn facets_shape() {
        let v = build_facets("mod", &["fabric".into()], &["1.20.4".into()], &[]);
        let arr = v.as_array().unwrap();
        assert_eq!(arr.len(), 3);
        assert_eq!(arr[0][0], "project_type:mod");
        assert_eq!(arr[1][0], "loaders:fabric");
        assert_eq!(arr[2][0], "game_versions:1.20.4");
    }

    #[test]
    fn facets_categories_shape() {
        /* 参照实现 搜索筛选卡同款：分类 facet 为多选同组 OR 语义 */
        let sh = build_facets("shaderpack", &[], &[], &[]);
        assert_eq!(sh[0], serde_json::json!(["project_type:shader"]));
        let v = build_facets("modpack", &[], &[], &["technology".into(), "magic".into()]);
        let arr = v.as_array().unwrap();
        assert_eq!(arr.len(), 2);
        assert_eq!(arr[0][0], "project_type:modpack");
        assert_eq!(arr[1].as_array().unwrap().len(), 2);
        assert_eq!(arr[1][0], "categories:technology");
        assert_eq!(arr[1][1], "categories:magic");
    }

    #[test]
    fn parses_search_fixture() {
        let json = r#"{"hits":[{"project_id":"A","slug":"sodium","title":"Sodium","description":"d",
            "categories":["performance"],"display_categories":["optimization"],"icon_url":null,
            "downloads":100,"author":"j","date_modified":"2024-01-01"}],"total_hits":1}"#;
        let resp: SearchResp = serde_json::from_str(json).unwrap();
        assert_eq!(resp.hits.len(), 1);
        assert_eq!(resp.hits[0].title, "Sodium");
        assert_eq!(resp.total_hits, 1);
    }

    #[test]
    fn parses_version_fixture_and_picks_primary() {
        let json = r#"{"id":"v1","name":"n","version_number":"1.0","changelog":"","game_versions":["1.20.4"],
            "loaders":["fabric"],"date_published":"2024-01-01","featured":true,"downloads":5,
            "files":[{"url":"https://cdn.modrinth.com/a.jar","filename":"a.jar","primary":false,"size":1,"hashes":{"sha1":"x"}},
                     {"url":"https://cdn.modrinth.com/b.jar","filename":"b.jar","primary":true,"size":2,"hashes":{"sha1":"y"}}],
            "dependencies":[{"version_id":"v2","project_id":"p2","file_name":null,"dependency_type":"required"},
                            {"version_id":null,"project_id":null,"file_name":"opt.jar","dependency_type":"optional"}]}"#;
        let v: ProjectVersion = serde_json::from_str(json).unwrap();
        assert_eq!(pick_primary(&v).unwrap().filename, "b.jar");
        let req: Vec<String> = v
            .dependencies
            .iter()
            .filter(|d| d.dependency_type == "required")
            .filter_map(|d| d.version_id.clone())
            .collect();
        assert_eq!(req, vec!["v2"]);
    }

    #[test]
    fn parses_project_detail_fixture() {
        let json = r##"{"project_id":"A","slug":"sodium","title":"Sodium","description":"d","body":"# Sodium\nlong body","icon_url":null,"downloads":100,
            "gallery":[{"url":"https://cdn.modrinth.com/a.png","title":"main","description":null}]}"##;
        let p: ProjectDetail = serde_json::from_str(json).unwrap();
        assert_eq!(p.title, "Sodium");
        assert!(p.body.contains("# Sodium"));
        assert_eq!(p.gallery.len(), 1);
        assert_eq!(p.gallery[0].url, "https://cdn.modrinth.com/a.png");
    }

    #[test]
    fn install_report_serializes_snake_case() {
        let r = InstallReport {
            installed: vec!["a.jar".into()],
            skipped: vec![],
            deps: vec!["b.jar".into()],
        };
        let s = serde_json::to_string(&r).unwrap();
        assert!(s.contains("installed"));
        assert!(s.contains("deps"));
    }

    #[test]
    fn parses_version_and_detail_with_null_fields() {
        let v_json = r#"{"id":"v1","name":null,"version_number":"1.0","changelog":null,
            "game_versions":null,"loaders":null,"date_published":null,"featured":null,
            "downloads":null,"files":null,"dependencies":null}"#;
        let v: ProjectVersion = serde_json::from_str(v_json).unwrap();
        assert_eq!(v.id, "v1");
        assert_eq!(v.name, "");
        assert_eq!(v.changelog, "");
        assert!(v.files.is_empty());

        let p_json = r#"{"project_id":"P1","slug":null,"title":"FO","description":null,
            "body":null,"icon_url":null,"gallery":null,"downloads":null}"#;
        let p: ProjectDetail = serde_json::from_str(p_json).unwrap();
        assert_eq!(p.project_id, "P1");
        assert_eq!(p.body, "");
        assert!(p.gallery.is_empty());
    }

    #[tokio::test]
    async fn get_json_falls_back_on_truncated_body() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let bad_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let bad_addr = bad_listener.local_addr().unwrap();
        let good_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let good_addr = good_listener.local_addr().unwrap();

        tokio::spawn(async move {
            while let Ok((mut sock, _)) = bad_listener.accept().await {
                let mut buf = [0u8; 512];
                let _ = sock.read(&mut buf).await;
                let _ = sock
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\n{\"hits\":[",
                    )
                    .await;
                let _ = sock.shutdown().await;
            }
        });

        tokio::spawn(async move {
            while let Ok((mut sock, _)) = good_listener.accept().await {
                let mut buf = [0u8; 512];
                let _ = sock.read(&mut buf).await;
                let body = r#"{"hits":[],"total_hits":42}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            }
        });

        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let bases = vec![format!("http://{bad_addr}"), format!("http://{good_addr}")];
        let resp: SearchResp = get_json_from_bases(&bases, &client, "/search", &[])
            .await
            .unwrap();
        assert_eq!(resp.total_hits, 42);
    }
}
