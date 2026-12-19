//! CurseForge 聚合内容生态：搜索 / 项目 / 版本文件 / 安装（参照实现 双平台下载页同款）。
//!
//! 对标 参照实现 `game/download/addon/platform/curseforge`（CurseForgeAPI.kt +
//! CurseForgeSearcher.kt）：官方源 `api.curseforge.com/v1` 需 x-api-key；
//! MCIM 公共镜像 `mod.mcimirror.top/curseforge/v1` 免 key（参照实现 MCIMMirror.kt
//! 同款镜像位）。本模块默认镜像优先 + 官方兜底（官方在无 key 时自然失败回退），
//! 策略档位（自动/官方/镜像）由 [`crate::settings`] 的 addon_source 控制。
//!
//! - 搜索：`/mods/search`，classId + categoryId + searchFilter + gameVersion +
//!   sortField + modLoaderType + index + pageSize（参照实现 toCurseForgeRequest 同构）；
//! - 项目：`/mods/{id}`；版本文件：`/mods/{id}/files`；
//! - 下载：downloadUrl 的 edge.forgecdn.net 宿主替换为 MCIM CDN（参照实现
//!   REPLACE_MIRROR_HOLDERS 同款），再走 [`crate::mirror`] 候选策略；
//! - 安装：模组/资源包/光影 = 文件落对应目录；存档（worlds）= zip 解压到
//!   saves/（CF 存档为压缩包，参照实现 同语义）；文件名已存在则跳过。

// CF REST API v1 的 JSON 字段为 camelCase（downloadCount / gameVersions 等），
// 与 参照实现 CurseForgeData.kt 的 @SerialName 同款处理：模型字段保留 API 原名。
#![allow(non_snake_case)]

use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// CurseForge 官方 API（需 x-api-key；参照实现 内置 key，本项目不内置第三方凭据）。
pub const OFFICIAL_API: &str = "https://api.curseforge.com/v1";
/// MCIM 公共镜像（免 key；mcim-rust-api 项目的 CurseForge 代理）。
pub const MCIM_API: &str = "https://mod.mcimirror.top/curseforge/v1";
/// MCIM CDN（替换 edge.forgecdn.net 的文件下载宿主；v0.2.39 起归一到
/// mirror::MCIM_CDN —— 双源易漂移）。
pub use crate::mirror::MCIM_CDN;
/// CurseForge 文件 CDN 宿主。
pub const FORGECDN_HOST: &str = "https://edge.forgecdn.net";
/// CurseForge 分页单页最大返回数量（参照实现 CURSEFORGE_MAX_PAGE_SIZE 同款）。
pub const MAX_PAGE_SIZE: u32 = 50;

/// 资源大类 → CurseForge classId（参照实现 CurseForgeClassID 枚举同款）。
pub fn class_id_for(kind: &str) -> Option<i64> {
    match kind {
        "mod" => Some(6),
        "modpack" => Some(4471),
        "resourcepack" => Some(12),
        "saves" => Some(17),
        "shaderpack" => Some(6552),
        _ => None,
    }
}

/// 排序字段 → CurseForge sortField 码（参照实现 PlatformSortField.curseforge 同款映射）。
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

/// 加载器名 → CurseForge modLoaderType 码（参照实现 CurseForgeModLoader 枚举同款）。
pub fn loader_code_for(loader: &str) -> Option<i64> {
    match loader {
        "forge" => Some(1),
        "fabric" => Some(4),
        "quilt" => Some(5),
        "neoforge" => Some(6),
        _ => None,
    }
}

/// 按设置档位返回 API 基址候选（镜像优先 / 仅官方）。
pub fn api_bases() -> Vec<String> {
    let addon_source = crate::settings::load()
        .addon_source
        .unwrap_or_else(|| "auto".into());
    let official = OFFICIAL_API.to_string();
    let mirror = MCIM_API.to_string();
    if addon_source == "official" {
        vec![official]
    } else {
        // auto / mirror：镜像优先（参照实现 MirrorPriority.MIRROR_FIRST 同款）
        vec![mirror, official]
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
    /// 1=release 2=beta 3=alpha（参照实现 PlatformReleaseType 同款语义）
    #[serde(default)]
    pub releaseType: i64,
    #[serde(default)]
    pub gameVersions: Vec<String>,
    #[serde(default)]
    pub dependencies: Vec<CfDependency>,
    #[serde(default)]
    pub isAlternate: bool,
}

/// FileFingerprint 等可选接口暂未用到，按需扩展。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CfFileResp {
    #[serde(default)]
    pub data: Vec<CfFile>,
}

// ---------------------------------------------------------------------------
// 网络操作
// ---------------------------------------------------------------------------

/// 在候选基址上依次尝试 GET，第一个成功者返回 JSON（镜像失效自动回退官方）。
async fn get_json<T: serde::de::DeserializeOwned>(
    client: &reqwest::Client,
    path: &str,
    query: &[(&str, String)],
) -> Result<T> {
    let key = crate::settings::load()
        .curseforge_api_key
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty());
    let mut last_err: Option<Error> = None;
    for base in crate::mirror::order_by_health(api_bases()) {
        // 官方 API 无 key 必然 403，跳过避免浪费一次往返。
        if base.starts_with(OFFICIAL_API) && key.is_none() {
            last_err = Some(Error::Other("未配置 CurseForge API Key".into()));
            continue;
        }
        // MCIM 镜像已在冷却期且无官方 key 时直接快速失败（0ms 降级，不阻塞聚合搜索）。
        if base == MCIM_API && crate::mirror::is_host_cooling(&base) && key.is_none() {
            return Err(Error::Other("CurseForge MCIM 镜像冷却中（快速降级）".into()));
        }
        let timeout_secs = if base == MCIM_API { 3 } else { 6 };
        let mut req = client
            .get(format!("{base}{path}"))
            .timeout(std::time::Duration::from_secs(timeout_secs));
        if base.starts_with(OFFICIAL_API) {
            if let Some(k) = &key {
                req = req.header("x-api-key", k);
            }
        }
        req = req.query(query);
        match req.send().await {
            Ok(resp) => match resp.error_for_status() {
                Ok(resp) => match tokio::time::timeout(
                    std::time::Duration::from_secs(timeout_secs),
                    resp.json::<T>(),
                )
                .await
                {
                    Ok(Ok(parsed)) => {
                        crate::mirror::mark_host_ok(&base);
                        return Ok(parsed);
                    }
                    Ok(Err(e)) => {
                        crate::mirror::mark_host_failed(&base);
                        last_err = Some(e.into());
                    }
                    Err(_) => {
                        crate::mirror::mark_host_failed(&base);
                        last_err = Some(Error::Other("CurseForge 响应体读取超时".into()));
                    }
                },
                Err(e) => {
                    crate::mirror::mark_host_failed(&base);
                    last_err = Some(e.into());
                }
            },
            Err(e) => {
                crate::mirror::mark_host_failed(&base);
                last_err = Some(e.into());
            }
        }
    }
    Err(Error::Other(format!(
        "CurseForge 请求失败（镜像与官方源均已尝试）：{}",
        last_err
            .map(|e| e.to_string())
            .unwrap_or_else(|| "未知错误".into())
    )))
}

/// 搜索请求（参照实现 CurseForgeSearchRequest 同构字段）。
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

/// 搜索项目（classId 必选；分类/加载器/游戏版本/排序可选）。
pub async fn search(client: &reqwest::Client, q: &CfSearchQuery) -> Result<SearchResp> {
    let class_id = class_id_for(&q.kind)
        .ok_or_else(|| Error::Other(format!("不支持的内容类型：{}", q.kind)))?;
    let class_id = class_id.to_string();
    let sort = sort_code_for(&q.sort).to_string();
    let index = q.offset.to_string();
    let limit = q.limit.min(MAX_PAGE_SIZE).to_string();
    let mut query: Vec<(&str, String)> = vec![
        ("classId", class_id),
        ("searchFilter", q.query.trim().to_string()),
        ("sortField", sort),
        // v0.2.42：显式 sortOrder=1（降序）——镜像/官方在缺省时按升序返回，
        // 「最新发布/最近更新/下载量」全部变成最旧优先（用户实测「排序模式异常」，
        // sortField=3 无 sortOrder 返回 2019 年最旧条目，本会话 MCIM 实证）。
        ("sortOrder", "1".into()),
        ("index", index),
        ("pageSize", limit),
    ];
    if q.categories.len() == 1 {
        // CF 搜索一次只接受一个 categoryId（参照实现 同款：多选时取首个）
        if let Some(first) = q.categories.first() {
            query.push(("categoryId", first.clone()));
        }
    }
    if let Some(gv) = q.game_version.as_deref() {
        if !gv.trim().is_empty() {
            query.push(("gameVersion", gv.trim().to_string()));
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

/// 项目版本文件列表（可按游戏版本 / 加载器过滤，参照实现 getVersions 同构）。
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
        if !gv.trim().is_empty() {
            query.push(("gameVersion", gv.trim().to_string()));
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

/// 单文件详情（用于依赖按 fileID 解析）。
pub async fn file_detail(
    client: &reqwest::Client,
    project_id: i64,
    file_id: i64,
) -> Result<CfFile> {
    let resp: CfFileResp =
        get_json(client, &format!("/mods/{project_id}/files/{file_id}"), &[]).await?;
    resp.data
        .into_iter()
        .next()
        .ok_or_else(|| Error::Other("文件不存在".into()))
}

// ---------------------------------------------------------------------------
// 下载与安装
// ---------------------------------------------------------------------------

/// forgecdn 宿主 → MCIM CDN（参照实现 REPLACE_MIRROR_HOLDERS 同款：整段前缀替换，
/// 保留 /files/... 路径）。其余 URL 原样返回。
pub fn map_mcim_mirror(url: &str) -> Vec<String> {
    if let Some(rest) = url.strip_prefix(FORGECDN_HOST) {
        vec![format!("{MCIM_CDN}{rest}"), url.to_string()]
    } else {
        vec![url.to_string()]
    }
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

/// 下载一个 CF 文件到 dest_dir（downloadUrl 走 MCIM 镜像候选；已存在跳过）。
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
    let urls = map_mcim_mirror(&file.downloadUrl);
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
    // 手动候选下载（downloadUrl 非标准源列表，不用 mirror::get_stream）
    let mut last_err: Option<Error> = None;
    let mut bytes: Vec<u8> = Vec::new();
    for u in &urls {
        match client.get(u).send().await {
            Ok(resp) => match resp.error_for_status() {
                Ok(mut resp) => {
                    let mut buf = Vec::new();
                    loop {
                        match crate::mirror::next_chunk(&mut resp).await {
                            Ok(Some(chunk)) => buf.extend_from_slice(&chunk),
                            Ok(None) => break,
                            Err(e) => {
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
                Err(e) => last_err = Some(e.into()),
            },
            Err(e) => last_err = Some(e.into()),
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
        // 存档 zip：解压到 <saves>/<名>/（zip 根即世界目录或含单层目录皆兼容）
        let world_name = filename.trim_end_matches(".zip");
        let world_dir: PathBuf = dest_dir.join(world_name);
        if world_dir.exists() {
            return Ok((world_name.to_string(), true));
        }
        std::fs::create_dir_all(&world_dir)?;
        let cursor = std::io::Cursor::new(&bytes);
        let mut archive = zip::ZipArchive::new(cursor)
            .map_err(|e| Error::Other(format!("存档压缩包打开失败：{e}")))?;
        // zip 根若为单层目录则剥掉（CF 世界包两种形状都兼容）
        let strip_prefix: Option<String> = {
            let names: Vec<String> = (0..archive.len())
                .filter_map(|i| archive.file_names().nth(i).map(|s| s.to_string()))
                .collect();
            let first = names.first().cloned().unwrap_or_default();
            let root = first.split('/').next().unwrap_or("").to_string();
            let all_share_root =
                !root.is_empty() && names.iter().all(|n| n.starts_with(&format!("{root}/")));
            let has_root_level_dat = names.iter().any(|n| n == "level.dat");
            if all_share_root && !names.iter().any(|n| n == "level.dat") {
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
/// （参照实现 DownloadDialog 语义：依赖勾选由 UI 层给出，勾选即安装。）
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
        assert_eq!(class_id_for("nope"), None);
    }

    #[test]
    fn sort_codes_match_reference_platform_sort_field() {
        // 参照实现 PlatformSortField：RELEVANCE="1" DOWNLOADS="6" POPULARITY="2" NEWEST="11" UPDATED="3"
        assert_eq!(sort_code_for("relevance"), 1);
        assert_eq!(sort_code_for("downloads"), 6);
        assert_eq!(sort_code_for("popularity"), 2);
        assert_eq!(sort_code_for("newest"), 11);
        assert_eq!(sort_code_for("updated"), 3);
    }

    #[test]
    fn loader_codes_match_reference() {
        // 参照实现 CurseForgeModLoader：FORGE(1) FABRIC(4) QUILT(5) NEOFORGE(6)
        assert_eq!(loader_code_for("forge"), Some(1));
        assert_eq!(loader_code_for("fabric"), Some(4));
        assert_eq!(loader_code_for("quilt"), Some(5));
        assert_eq!(loader_code_for("neoforge"), Some(6));
        assert_eq!(loader_code_for("liteloader"), None);
    }

    #[test]
    fn mcim_mirror_remaps_forgecdn() {
        // 参照实现 mapMCIMMirrorUrls：https://edge.forgecdn.net -> https://mod.mcimirror.top（保留路径）
        let urls = map_mcim_mirror("https://edge.forgecdn.net/files/4000/100/mod.jar");
        assert_eq!(urls[0], "https://mod.mcimirror.top/files/4000/100/mod.jar");
        assert!(urls[0].starts_with(MCIM_CDN));
        assert_eq!(urls[1], "https://edge.forgecdn.net/files/4000/100/mod.jar");
        let urls = map_mcim_mirror("https://mediafile.forgecdn.net/other.jar");
        assert_eq!(
            urls,
            vec!["https://mediafile.forgecdn.net/other.jar".to_string()]
        );
    }
}
