//! CurseForge 聚合内容生态：免 Key 镜像 + 官方直连双路引擎（参考 Prisma2 `CurseForgeAPI.m`
//! Task162/169/171/211 + FCL `CurseForgeRemoteModRepository`）。
//!
//! 关键设计：
//! - **免 Key 开箱即用**：无有效 API Key（含占位垃圾 key 过滤）时，无论设置档位如何均强制
//!   走免 Key 的 MCIM 公共镜像（`mod.mcimirror.top/curseforge/v1`，不带 `x-api-key` 头）；
//!   配置了合法 Key 时，支持官方 API（`api.curseforge.com/v1`）与镜像按健康/测速并行竞速；
//! - **网关错误自愈**：识别 MCIM 偶发 HTTP 200 + `{"error":...,"code":500}` 假成功载荷，
//!   自动瞬态重试 1 次，不静默返回空列表；
//! - **参数规范**：搜索必传 `gameId=432` 与 `sortOrder=desc`，自动剥离快照/构建哈希后缀
//!   （如 `26.3-0a78cefc` → `26.3`）；
//! - **全套 CDN 镜像**：覆盖 `edge.forgecdn.net` / `mediafilez.forgecdn.net` /
//!   `media.forgecdn.net` → MCIM CDN，失败自动回退官方 CDN。

#![allow(non_snake_case)]

use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Minecraft 在 CurseForge 的固定 gameId。
pub const MINECRAFT_GAME_ID: &str = "432";
/// CurseForge 官方 API（需 x-api-key）。
pub const OFFICIAL_API: &str = "https://api.curseforge.com/v1";
/// CurseTools 公共免 Key 镜像（CurseForge REST API v1 全接口兼容，响应快且稳定）。
pub const CURSE_TOOLS_API: &str = "https://api.curse.tools/v1";
/// MCIM 公共镜像（免 key 备用；mcim-rust-api 项目的 CurseForge 代理）。
pub const MCIM_API: &str = "https://mod.mcimirror.top/curseforge/v1";
/// MCIM CDN（替换 forgecdn 宿主）。
pub use crate::mirror::MCIM_CDN;
/// CurseForge 主 CDN 宿主。
pub const FORGECDN_HOST: &str = "https://edge.forgecdn.net";
/// CurseForge 其他常见 CDN 宿主（Prisma2 `PLMirrorCenter.m` 同表）。
const FORGECDN_HOSTS: &[&str] = &[
    "https://edge.forgecdn.net",
    "https://mediafilez.forgecdn.net",
    "https://media.forgecdn.net",
];
/// CurseForge 分页单页最大返回数量。
pub const MAX_PAGE_SIZE: u32 = 50;

/// 判定是否为占位/垃圾 API Key（Prisma2 Task211 同表：CI 未配置 secret 时可能展开为
/// `NULL` / `nil` / `((void *)0)`，带着它请求官方必 403 且阻断免 key 镜像回退）。
pub fn is_placeholder_api_key(raw: &str) -> bool {
    let k = raw.trim();
    k.is_empty()
        || k.eq_ignore_ascii_case("null")
        || k.eq_ignore_ascii_case("nil")
        || k == "(nil)"
        || k == "0"
        || k == "((void *)0)"
        || k.starts_with("((void")
        || k == "CONFIG_CURSEFORGE_API_KEY"
}

/// 读取有效的 CurseForge API Key（剔除占位垃圾 key）。
pub fn configured_api_key() -> Option<String> {
    crate::settings::load()
        .curseforge_api_key
        .map(|k| k.trim().to_string())
        .filter(|k| !is_placeholder_api_key(k))
}

/// 规范化 CurseForge `gameVersion`（Prisma2 Task169 同算法）：
/// 实例版本 id 可能带 7~8 位十六进制构建哈希后缀（如 `26.3-0a78cefc`），
/// 传给 CF 精确匹配必空，自动剥掉该后缀；正常版本号原样保留。
pub fn normalize_game_version(v: &str) -> String {
    let trimmed = v.trim();
    if let Some((prefix, suffix)) = trimmed.rsplit_once('-') {
        if !prefix.is_empty()
            && (7..=8).contains(&suffix.len())
            && suffix.chars().all(|c| c.is_ascii_hexdigit())
        {
            return prefix.to_string();
        }
    }
    trimmed.to_string()
}

/// 资源大类 → CurseForge classId。
pub fn class_id_for(kind: &str) -> Option<i64> {
    match kind {
        "mod" => Some(6),
        "modpack" => Some(4471),
        "resourcepack" => Some(12),
        "saves" => Some(17),
        "shaderpack" | "shader" => Some(6552),
        "datapack" => Some(6945),
        _ => None,
    }
}

/// 排序字段 → CurseForge sortField 码。
pub fn sort_code_for(sort: &str) -> i64 {
    match sort {
        "relevance" => 1,
        "downloads" => 6,
        "popularity" => 2,
        "newest" => 11,
        "updated" => 3,
        _ => 1,
    }
}

/// 加载器名 → CurseForge modLoaderType 码。
pub fn loader_code_for(loader: &str) -> Option<i64> {
    match loader {
        "forge" => Some(1),
        "fabric" => Some(4),
        "quilt" => Some(5),
        "neoforge" => Some(6),
        _ => None,
    }
}

/// 按设置档位与 Key 状态返回 API 基址候选：
/// - 无有效 Key：优先免 Key `CURSE_TOOLS_API`，并以 `MCIM_API` 作降级备选（官方无 key 必 403）；
/// - 有有效 Key：`official` 优先官方并保留 `CURSE_TOOLS_API` 兜底；`auto`/`mirror` 依次尝试免 Key 镜像、官方、MCIM。
pub fn api_bases() -> Vec<String> {
    let has_key = configured_api_key().is_some();
    let addon_source = crate::settings::load()
        .addon_source
        .unwrap_or_else(|| "auto".into());
    if !has_key {
        return vec![CURSE_TOOLS_API.to_string(), MCIM_API.to_string()];
    }
    if addon_source == "official" {
        vec![OFFICIAL_API.to_string(), CURSE_TOOLS_API.to_string()]
    } else {
        vec![
            CURSE_TOOLS_API.to_string(),
            OFFICIAL_API.to_string(),
            MCIM_API.to_string(),
        ]
    }
}

// ---------------------------------------------------------------------------
// API 模型（CurseForge REST API v1 JSON 形状）
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CfLogo {
    #[serde(default)]
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CfAuthor {
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CfCategory {
    #[serde(default)]
    pub id: i64,
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CfLinks {
    #[serde(default)]
    pub websiteUrl: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CfProject {
    #[serde(default)]
    pub id: i64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub logo: Option<CfLogo>,
    #[serde(default)]
    pub downloadCount: i64,
    #[serde(default)]
    pub dateCreated: String,
    #[serde(default)]
    pub dateModified: String,
    #[serde(default)]
    pub authors: Vec<CfAuthor>,
    #[serde(default)]
    pub categories: Vec<CfCategory>,
    #[serde(default)]
    pub links: CfLinks,
    #[serde(default)]
    pub classId: Option<i64>,
    #[serde(default)]
    pub slug: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CfPagination {
    #[serde(default)]
    pub index: i64,
    #[serde(default)]
    pub pageSize: i64,
    #[serde(default)]
    pub totalCount: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SearchResp {
    #[serde(default)]
    pub data: Vec<CfProject>,
    #[serde(default)]
    pub pagination: CfPagination,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CfDependency {
    #[serde(default)]
    pub modId: i64,
    /// 1=embedded 2=optional 3=required 4=tool（CF REST 语义）
    #[serde(default)]
    pub relationType: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CfFile {
    #[serde(default)]
    pub id: i64,
    #[serde(default)]
    pub displayName: String,
    #[serde(default)]
    pub fileName: String,
    #[serde(default)]
    pub fileDate: String,
    #[serde(default)]
    pub fileLength: i64,
    #[serde(default)]
    pub downloadUrl: String,
    /// 1=release 2=beta 3=alpha
    #[serde(default)]
    pub releaseType: i64,
    #[serde(default)]
    pub gameVersions: Vec<String>,
    #[serde(default)]
    pub dependencies: Vec<CfDependency>,
    #[serde(default)]
    pub isAlternate: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CfFileResp {
    #[serde(default)]
    pub data: Vec<CfFile>,
}

// ---------------------------------------------------------------------------
// 网络操作
// ---------------------------------------------------------------------------

/// 检测 MCIM 网关假 200 错误 JSON（Prisma2 Task169）：
/// 响应无 `data` 且含 `error` 或 `code` 时视为上游瞬态故障。
fn gateway_error_detail(val: &serde_json::Value) -> Option<String> {
    let obj = val.as_object()?;
    if obj.contains_key("data") || obj.contains_key("pagination") {
        return None;
    }
    if obj.contains_key("error") || obj.contains_key("code") {
        let detail = obj
            .get("detail")
            .and_then(|v| v.as_str())
            .or_else(|| obj.get("error").and_then(|v| v.as_str()))
            .unwrap_or("MCIM 上游网关瞬态错误");
        return Some(detail.to_string());
    }
    None
}

async fn fetch_once<T: serde::de::DeserializeOwned>(
    client: &reqwest::Client,
    base: &str,
    path: &str,
    query: &[(&str, String)],
    api_key: Option<&str>,
    timeout_secs: u64,
) -> std::result::Result<(T, u64), (Error, bool)> {
    let started = Instant::now();
    let mut req = client
        .get(format!("{base}{path}"))
        .header("Accept", "application/json")
        .timeout(Duration::from_secs(timeout_secs));
    if base.starts_with(OFFICIAL_API) {
        if let Some(k) = api_key {
            req = req.header("x-api-key", k);
        }
    }
    if !query.is_empty() {
        req = req.query(query);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| (Error::from(e), false))?
        .error_for_status()
        .map_err(|e| (Error::from(e), false))?;
    let bytes = tokio::time::timeout(Duration::from_secs(timeout_secs), resp.bytes())
        .await
        .map_err(|_| (Error::Other("CurseForge 响应体读取超时".into()), false))?
        .map_err(|e| (Error::from(e), false))?;
    let val: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|e| (Error::Other(format!("CurseForge JSON 解析失败: {e}")), false))?;
    if let Some(detail) = gateway_error_detail(&val) {
        return Err((
            Error::Other(format!("CurseForge 镜像网关错误：{detail}")),
            true,
        ));
    }
    let parsed: T = serde_json::from_value(val)
        .map_err(|e| (Error::Other(format!("CurseForge 模型反序列化失败: {e}")), false))?;
    Ok((parsed, started.elapsed().as_millis() as u64))
}

/// 在候选基址上获取 JSON：
/// - 免 Key 路径：直走 MCIM 镜像（8s 超时，遇网关假 200 自动重试 1 次）；
/// - 有 Key 且多健康候选：按健康/测速顺序依次或快速回退。
async fn get_json<T: serde::de::DeserializeOwned>(
    client: &reqwest::Client,
    path: &str,
    query: &[(&str, String)],
) -> Result<T> {
    let key = configured_api_key();
    let bases = crate::mirror::order_by_health(api_bases());
    let mut last_err: Option<Error> = None;

    // 过滤无 key 时的官方源；若剩余候选全部处于冷却期，不全部跳过，强制探测排在最前的候选以允许恢复。
    let eligible: Vec<String> = bases
        .into_iter()
        .filter(|b| !(b.starts_with(OFFICIAL_API) && key.is_none()))
        .collect();
    if eligible.is_empty() {
        return Err(Error::Other("CurseForge 请求失败：无可用候选源".into()));
    }
    let all_cooling = eligible.iter().all(|b| crate::mirror::is_host_cooling(b));
    let single_candidate = eligible.len() <= 1;

    for base in eligible {
        if !single_candidate && !all_cooling && crate::mirror::is_host_cooling(&base) {
            continue;
        }
        // 移动端/代理高延迟环境下给 CurseForge 更宽松超时（主源 25s，MCIM 备选 15s），
        // 聚合搜索已在前端实现渐进式渲染（Modrinth 秒出，CurseForge 后台合并），无需为速度过早截断。
        let timeout_secs = if base == MCIM_API && !single_candidate {
            15
        } else {
            25
        };
        match fetch_once::<T>(client, &base, path, query, key.as_deref(), timeout_secs).await {
            Ok((parsed, rtt_ms)) => {
                crate::mirror::record_host_rtt(&base, rtt_ms);
                return Ok(parsed);
            }
            Err((err, is_gateway_transient)) => {
                let should_retry = is_gateway_transient || single_candidate;
                if should_retry {
                    tokio::time::sleep(Duration::from_millis(300)).await;
                    match fetch_once::<T>(client, &base, path, query, key.as_deref(), timeout_secs)
                        .await
                    {
                        Ok((parsed, rtt_ms)) => {
                            crate::mirror::record_host_rtt(&base, rtt_ms);
                            return Ok(parsed);
                        }
                        Err((retry_err, _)) => {
                            if !single_candidate {
                                crate::mirror::mark_host_failed(&base);
                            }
                            last_err = Some(retry_err);
                            continue;
                        }
                    }
                }
                crate::mirror::mark_host_failed(&base);
                last_err = Some(err);
            }
        }
    }
    Err(Error::Other(format!(
        "CurseForge 请求失败：{}",
        last_err
            .map(|e| e.to_string())
            .unwrap_or_else(|| "未知错误".into())
    )))
}

/// 搜索请求。
#[derive(Debug, Clone, Default)]
pub struct CfSearchQuery {
    pub query: String,
    pub kind: String,
    pub categories: Vec<String>,
    pub loader: Option<String>,
    pub game_version: Option<String>,
    pub sort: String,
    pub offset: u32,
    pub limit: u32,
}

/// 搜索项目（必带 `gameId=432`、`classId`、`sortOrder=desc`）。
pub async fn search(client: &reqwest::Client, q: &CfSearchQuery) -> Result<SearchResp> {
    let class_id = class_id_for(&q.kind)
        .ok_or_else(|| Error::Other(format!("不支持的内容类型：{}", q.kind)))?;
    let class_id = class_id.to_string();
    let trimmed_q = q.query.trim();
    // 无搜索词且排序为「相关度」时自动改按下载量降序，避免默认展示 Featured 冷门条目。
    let effective_sort = if trimmed_q.is_empty()
        && (q.sort.is_empty() || q.sort == "relevance")
    {
        "downloads"
    } else {
        q.sort.as_str()
    };
    let sort = sort_code_for(effective_sort).to_string();
    let index = q.offset.to_string();
    let limit = q.limit.min(MAX_PAGE_SIZE).to_string();
    let mut query: Vec<(&str, String)> = vec![
        ("gameId", MINECRAFT_GAME_ID.into()),
        ("classId", class_id),
        ("sortField", sort),
        ("sortOrder", "desc".into()),
        ("index", index),
        ("pageSize", limit),
    ];
    if !trimmed_q.is_empty() {
        query.push(("searchFilter", trimmed_q.to_string()));
    }
    if q.categories.len() == 1 {
        if let Some(first) = q.categories.first() {
            query.push(("categoryId", first.clone()));
        }
    }
    if let Some(gv) = q.game_version.as_deref() {
        let norm = normalize_game_version(gv);
        if !norm.is_empty() {
            query.push(("gameVersion", norm));
        }
    }
    if let Some(l) = &q.loader {
        if let Some(code) = loader_code_for(l) {
            query.push(("modLoaderType", code.to_string()));
        }
    }
    get_json(client, "/mods/search", &query).await
}

/// 项目详情。
pub async fn project(client: &reqwest::Client, project_id: i64) -> Result<CfProject> {
    let id = project_id.to_string();
    let resp: CfProjectResp = get_json(client, &format!("/mods/{id}"), &[]).await?;
    Ok(resp.data)
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct CfProjectResp {
    #[serde(default)]
    data: CfProject,
}

/// 项目版本文件列表（可按游戏版本 / 加载器过滤）。
pub async fn versions(
    client: &reqwest::Client,
    project_id: i64,
    game_version: Option<&str>,
    loader: Option<&str>,
) -> Result<Vec<CfFile>> {
    let id = project_id.to_string();
    let mut query: Vec<(&str, String)> = vec![
        ("index", "0".into()),
        ("pageSize", MAX_PAGE_SIZE.to_string()),
    ];
    if let Some(gv) = game_version {
        let norm = normalize_game_version(gv);
        if !norm.is_empty() {
            query.push(("gameVersion", norm));
        }
    }
    if let Some(l) = loader {
        if let Some(code) = loader_code_for(l) {
            query.push(("modLoaderType", code.to_string()));
        }
    }
    let resp: CfFileResp = get_json(client, &format!("/mods/{id}/files"), &query).await?;
    Ok(resp.data)
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct CfSingleFileResp {
    #[serde(default)]
    data: CfFile,
}

/// 单文件详情（用于依赖按 fileID 解析；CF REST v1 `/mods/{id}/files/{fileId}` 返回单对象 `{"data": CfFile}`）。
pub async fn file_detail(
    client: &reqwest::Client,
    project_id: i64,
    file_id: i64,
) -> Result<CfFile> {
    let resp: CfSingleFileResp =
        get_json(client, &format!("/mods/{project_id}/files/{file_id}"), &[]).await?;
    if resp.data.id == 0 && resp.data.downloadUrl.is_empty() && resp.data.fileName.is_empty() {
        return Err(Error::Other("文件不存在".into()));
    }
    Ok(resp.data)
}

// ---------------------------------------------------------------------------
// 下载与安装
// ---------------------------------------------------------------------------

/// forgecdn 宿主（edge / mediafilez / media）：优先官方直连 CDN，失败时回退 MCIM CDN。
/// （MCIM CDN 近期偶发 522/超时，优先官方 CDN 可避免每次下载卡等超时。）
pub fn map_mcim_mirror(url: &str) -> Vec<String> {
    for host in FORGECDN_HOSTS {
        if let Some(rest) = url.strip_prefix(host) {
            return vec![url.to_string(), format!("{MCIM_CDN}{rest}")];
        }
    }
    vec![url.to_string()]
}

/// 安装进度回调载荷。
#[derive(Debug, Clone, Serialize)]
pub struct CfInstallProgress {
    pub stage: String,
    pub current: usize,
    pub total: usize,
    pub file: String,
}

/// 安装报告。
#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub struct CfInstallReport {
    pub installed: Vec<String>,
    pub skipped: Vec<String>,
}

/// 下载一个 CF 文件到 dest_dir（downloadUrl 按健康/测速走 MCIM 镜像候选；已存在跳过）。
/// 存档（kind == "saves"）为 zip 包：解压到 dest_dir/<zip去后缀>/。
async fn download_cf_file<F: FnMut(CfInstallProgress) + Send>(
    client: &reqwest::Client,
    file: &CfFile,
    dest_dir: &Path,
    kind: &str,
    mut on_progress: F,
) -> Result<(String, bool)> {
    if file.downloadUrl.is_empty() {
        return Err(Error::Other(format!("文件 {} 无下载地址", file.id)));
    }
    let urls = crate::mirror::order_by_health(map_mcim_mirror(&file.downloadUrl));
    let filename = if file.fileName.is_empty() {
        format!("cf-{}.bin", file.id)
    } else {
        file.fileName.clone()
    };
    on_progress(CfInstallProgress {
        stage: "download".into(),
        current: 0,
        total: 0,
        file: filename.clone(),
    });
    let mut last_err: Option<Error> = None;
    let mut bytes: Vec<u8> = Vec::new();
    for u in &urls {
        match crate::mirror::get_stream_direct(client, u).await {
            Ok(mut resp) => {
                let mut buf = Vec::new();
                loop {
                    match crate::mirror::next_chunk(&mut resp).await {
                        Ok(Some(chunk)) => buf.extend_from_slice(&chunk),
                        Ok(None) => break,
                        Err(e) => {
                            crate::mirror::mark_host_failed(u);
                            last_err = Some(e);
                            buf.clear();
                            break;
                        }
                    }
                }
                if !buf.is_empty() {
                    bytes = buf;
                    break;
                }
            }
            Err(e) => last_err = Some(e),
        }
    }
    if bytes.is_empty() {
        return Err(Error::Other(format!(
            "下载失败（镜像与官方 CDN 均已尝试）：{}",
            last_err
                .map(|e| e.to_string())
                .unwrap_or_else(|| "未知错误".into())
        )));
    }

    if kind == "saves" {
        let world_name = filename.trim_end_matches(".zip");
        let world_dir: PathBuf = dest_dir.join(world_name);
        if world_dir.exists() {
            return Ok((world_name.to_string(), true));
        }
        std::fs::create_dir_all(&world_dir)?;
        let cursor = std::io::Cursor::new(&bytes);
        let mut archive = zip::ZipArchive::new(cursor)
            .map_err(|e| Error::Other(format!("存档压缩包打开失败：{e}")))?;
        let strip_prefix: Option<String> = {
            let names: Vec<String> = (0..archive.len())
                .filter_map(|i| archive.file_names().nth(i).map(|s| s.to_string()))
                .collect();
            let first = names.first().cloned().unwrap_or_default();
            let root = first.split('/').next().unwrap_or("").to_string();
            let all_share_root =
                !root.is_empty() && names.iter().all(|n| n.starts_with(&format!("{root}/")));
            let has_root_level_dat = names.iter().any(|n| n == "level.dat");
            if all_share_root && !has_root_level_dat {
                Some(root)
            } else if has_root_level_dat {
                None
            } else {
                Some(root)
            }
        };
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i)?;
            let path = entry.name().to_string();
            let path = match &strip_prefix {
                Some(p) => match path.strip_prefix(&format!("{p}/")) {
                    Some(rest) => rest.to_string(),
                    None => continue,
                },
                None => path,
            };
            let out_path = world_dir.join(&path);
            if entry.is_dir() {
                std::fs::create_dir_all(&out_path)?;
            } else {
                if let Some(parent) = out_path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                let mut out = std::fs::File::create(&out_path)?;
                std::io::copy(&mut entry, &mut out)?;
            }
        }
        Ok((world_name.to_string(), false))
    } else {
        let dest = dest_dir.join(&filename);
        if dest.exists() {
            return Ok((filename, true));
        }
        std::fs::write(&dest, &bytes)?;
        Ok((filename, false))
    }
}

/// 安装：本体文件 + 用户勾选的依赖文件，全部落到同一目录。
pub async fn install_files<F: FnMut(CfInstallProgress) + Send>(
    client: &reqwest::Client,
    main: CfFile,
    deps: Vec<CfFile>,
    dest_dir: &Path,
    kind: &str,
    mut on_progress: F,
) -> Result<CfInstallReport> {
    std::fs::create_dir_all(dest_dir)?;
    let mut report = CfInstallReport::default();
    let total = deps.len() + 1;
    for (i, d) in deps.iter().enumerate() {
        on_progress(CfInstallProgress {
            stage: "deps".into(),
            current: i + 1,
            total,
            file: d.fileName.clone(),
        });
        let (name, skipped) = download_cf_file(client, d, dest_dir, kind, &mut on_progress).await?;
        if skipped {
            report.skipped.push(name);
        } else {
            report.installed.push(name);
        }
    }
    on_progress(CfInstallProgress {
        stage: "main".into(),
        current: total,
        total,
        file: main.fileName.clone(),
    });
    let (name, skipped) = download_cf_file(client, &main, dest_dir, kind, &mut on_progress).await?;
    if skipped {
        report.skipped.push(name);
    } else {
        report.installed.push(name);
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn class_ids_match_reference() {
        assert_eq!(class_id_for("mod"), Some(6));
        assert_eq!(class_id_for("modpack"), Some(4471));
        assert_eq!(class_id_for("resourcepack"), Some(12));
        assert_eq!(class_id_for("saves"), Some(17));
        assert_eq!(class_id_for("shaderpack"), Some(6552));
        assert_eq!(class_id_for("shader"), Some(6552));
        assert_eq!(class_id_for("nope"), None);
    }

    #[test]
    fn sort_codes_match_reference_platform_sort_field() {
        assert_eq!(sort_code_for("relevance"), 1);
        assert_eq!(sort_code_for("downloads"), 6);
        assert_eq!(sort_code_for("popularity"), 2);
        assert_eq!(sort_code_for("newest"), 11);
        assert_eq!(sort_code_for("updated"), 3);
    }

    #[test]
    fn loader_codes_match_reference() {
        assert_eq!(loader_code_for("forge"), Some(1));
        assert_eq!(loader_code_for("fabric"), Some(4));
        assert_eq!(loader_code_for("quilt"), Some(5));
        assert_eq!(loader_code_for("neoforge"), Some(6));
        assert_eq!(loader_code_for("liteloader"), None);
    }

    #[test]
    fn placeholder_api_keys_are_rejected() {
        assert!(is_placeholder_api_key(""));
        assert!(is_placeholder_api_key("NULL"));
        assert!(is_placeholder_api_key("nil"));
        assert!(is_placeholder_api_key("((void *)0)"));
        assert!(!is_placeholder_api_key("$2a$10$realKeyExample123456"));
    }

    #[test]
    fn normalize_game_version_strips_build_hash_only() {
        assert_eq!(normalize_game_version("26.3-0a78cefc"), "26.3");
        assert_eq!(normalize_game_version("1.21.4"), "1.21.4");
        assert_eq!(normalize_game_version("1.20.1-1.2.3"), "1.20.1-1.2.3");
    }

    #[test]
    fn gateway_error_json_is_detected() {
        let err_json = serde_json::json!({
            "error": "Internal Server Error",
            "code": 500,
            "detail": "upstream 403"
        });
        assert!(gateway_error_detail(&err_json).is_some());
        let ok_json = serde_json::json!({ "data": [], "pagination": {} });
        assert!(gateway_error_detail(&ok_json).is_none());
    }

    #[test]
    fn mcim_mirror_remaps_all_forgecdn_hosts() {
        for host in FORGECDN_HOSTS {
            let u = format!("{host}/files/4000/100/mod.jar");
            let urls = map_mcim_mirror(&u);
            assert_eq!(urls[0], u);
            assert_eq!(urls[1], "https://mod.mcimirror.top/files/4000/100/mod.jar");
        }
        let other = "https://other.example.com/file.jar";
        assert_eq!(map_mcim_mirror(other), vec![other.to_string()]);
    }

    #[test]
    fn single_file_response_deserializes_object_data() {
        let raw = r#"{"data":{"id":5846880,"fileName":"jei.jar","downloadUrl":"https://edge.forgecdn.net/files/5846/880/jei.jar"}}"#;
        let parsed: CfSingleFileResp = serde_json::from_str(raw).unwrap();
        assert_eq!(parsed.data.id, 5846880);
        assert_eq!(parsed.data.fileName, "jei.jar");
    }
}
