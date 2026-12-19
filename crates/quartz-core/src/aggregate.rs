//! 双聚合搜索引擎（对标 Prisma `ZL2AggregatedSearchService` + FCL `DownloadPage.searchAggregated`）：
//!
//! 1. **Java MC 聚合引擎**（[`search_java`]）：并行聚合 **Modrinth + CurseForge**，支持
//!    模组 / 整合包 / 资源包 / 光影；
//! 2. **Rust MC 聚合引擎**（[`search_rust`]）：并行聚合 **NCLR (`.hmod` WASM) +
//!    Horizon (`.hmod`) + Sunrise (`.smod`)**，专为 Rust MC 模组生态提供免 JIT / 原生筛选。
//!
//! 共同策略（吸收 Prisma Task428 & FCL 四项成熟细节）：
//! - **并发查询**：`tokio::join!` 并行拉取各源；
//! - **单源失败降级**：任一源失败时照常返回其余可用源结果并附带 `warnings`，仅全部源失败才报错；
//! - **交错合并 + 归一化去重**：按字母数字归一化 `slug` / `title` 双键去重，跨平台采用
//!   7 天更新窗口保守策略（两源更新时间相差 ≤7 天视为同一工程去重；超窗或无时间则均保留）；
//! - **来源保真**：每条结果携带真实 `source_platform`（`modrinth` / `curseforge` / `nclr` /
//!   `horizon` / `sunrise`），点击「版本列表」或「快速下载」精准路由到对应源。

use crate::curseforge::{self, CfProject, CfSearchQuery};
use crate::error::{Error, Result};
use crate::modrinth::{self, SearchHit, SearchQuery};
use crate::native_mods::{self, NativeRegistry, NativeSearchHit, NativeSearchQuery};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// 跨平台保守合并窗口：7 天（与 Prisma `kAme428MergeWindowSeconds` / FCL / PCL 同值）。
const MERGE_WINDOW_SECS: i64 = 7 * 24 * 3600;

/// 统一聚合结果项（超集兼容 `SearchHit` + `NativeSearchHit`，并额外附带 `source_platform`）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct AggregatedHit {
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
    /// 真实所属平台：`modrinth` / `curseforge` / `sunrise` / `horizon` / `nclr`
    pub source_platform: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package_format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jit_requirement: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jit_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jit_note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct AggregatedSearchResp {
    pub hits: Vec<AggregatedHit>,
    pub total_hits: u64,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub per_source_totals: BTreeMap<String, u64>,
}

#[derive(Debug, Clone, Default)]
pub struct JavaAggregateQuery {
    pub query: String,
    pub kind: String,
    pub categories: Vec<String>,
    pub loader: Option<String>,
    pub game_version: Option<String>,
    pub sort: String,
    pub offset: u32,
    pub limit: u32,
}

#[derive(Debug, Clone, Default)]
pub struct RustAggregateQuery {
    pub query: String,
    pub kind: String,
    pub categories: Vec<String>,
    pub loader: Option<String>,
    pub game_version: Option<String>,
    pub sort: String,
    pub offset: u32,
    pub limit: u32,
}

/// 仅保留字母数字并转小写，用于跨平台 slug / 标题去重（Prisma `ame428_normalizeKey` 同算法）。
pub(crate) fn normalize_key(value: &str) -> Option<String> {
    let key: String = value
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect();
    if key.is_empty() {
        None
    } else {
        Some(key)
    }
}

/// 解析 ISO8601 UTC 时间戳为秒级 Unix 时间（`YYYY-MM-DDTHH:MM:SS...`），失败返回 `None`。
pub(crate) fn parse_iso8601_secs(s: &str) -> Option<i64> {
    let bytes = s.as_bytes();
    if bytes.len() < 19 || bytes[4] != b'-' || bytes[7] != b'-' || bytes[13] != b':' || bytes[16] != b':' {
        return None;
    }
    let year: i64 = s.get(0..4)?.parse().ok()?;
    let month: i64 = s.get(5..7)?.parse().ok()?;
    let day: i64 = s.get(8..10)?.parse().ok()?;
    let hour: i64 = s.get(11..13)?.parse().ok()?;
    let min: i64 = s.get(14..16)?.parse().ok()?;
    let sec: i64 = s.get(17..19)?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Howard Hinnant civil-from-days inverse (UTC days since 1970-01-01)
    let y = year - if month <= 2 { 1 } else { 0 };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = month + if month > 2 { -3 } else { 9 };
    let doy = (153 * m + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(days * 86400 + hour * 3600 + min * 60 + sec)
}

fn add_if_distinct(
    item: AggregatedHit,
    merged: &mut Vec<AggregatedHit>,
    seen: &mut HashMap<String, Option<i64>>,
    use_time_window: bool,
) {
    let slug_key = normalize_key(&item.slug).map(|k| format!("slug:{k}"));
    let title_key = normalize_key(&item.title).map(|k| format!("title:{k}"));

    let hit_key = slug_key
        .as_ref()
        .filter(|k| seen.contains_key(*k))
        .or_else(|| title_key.as_ref().filter(|k| seen.contains_key(*k)));

    let modified = parse_iso8601_secs(&item.date_modified);
    if let Some(k) = hit_key {
        if use_time_window {
            let existing = seen.get(k).copied().flatten();
            match (existing, modified) {
                (Some(e), Some(m)) if (e - m).abs() <= MERGE_WINDOW_SECS => return,
                _ => {
                    // 更新时间差超 7 天或时间缺失：保守双源保留
                    merged.push(item);
                    return;
                }
            }
        } else {
            return;
        }
    }

    if let Some(k) = slug_key {
        seen.insert(k, modified);
    }
    if let Some(k) = title_key {
        seen.insert(k, modified);
    }
    merged.push(item);
}

fn interleave_merge(lists: Vec<Vec<AggregatedHit>>, use_time_window: bool) -> Vec<AggregatedHit> {
    let max_len = lists.iter().map(|l| l.len()).max().unwrap_or(0);
    let total_cap: usize = lists.iter().map(|l| l.len()).sum();
    let mut merged = Vec::with_capacity(total_cap);
    let mut seen: HashMap<String, Option<i64>> = HashMap::new();
    let mut iters: Vec<std::vec::IntoIter<AggregatedHit>> =
        lists.into_iter().map(|l| l.into_iter()).collect();

    for _ in 0..max_len {
        for it in &mut iters {
            if let Some(item) = it.next() {
                add_if_distinct(item, &mut merged, &mut seen, use_time_window);
            }
        }
    }
    merged
}

fn from_modrinth(h: SearchHit) -> AggregatedHit {
    AggregatedHit {
        project_id: h.project_id,
        slug: h.slug,
        title: h.title,
        description: h.description,
        categories: h.categories,
        display_categories: h.display_categories,
        icon_url: h.icon_url,
        downloads: h.downloads,
        author: h.author,
        date_modified: h.date_modified,
        source_platform: "modrinth".to_string(),
        package_format: None,
        jit_requirement: None,
        jit_label: None,
        jit_note: None,
        homepage: None,
    }
}

fn from_curseforge(p: CfProject) -> AggregatedHit {
    let cats: Vec<String> = p.categories.into_iter().map(|c| c.name).collect();
    AggregatedHit {
        project_id: p.id.to_string(),
        slug: p.slug,
        title: p.name,
        description: p.summary,
        categories: cats.clone(),
        display_categories: cats,
        icon_url: p.logo.map(|l| l.url).filter(|u| !u.is_empty()),
        downloads: p.downloadCount.max(0) as u64,
        author: p.authors.into_iter().next().map(|a| a.name).unwrap_or_default(),
        date_modified: p.dateModified,
        source_platform: "curseforge".to_string(),
        package_format: None,
        jit_requirement: None,
        jit_label: None,
        jit_note: None,
        homepage: p.links.websiteUrl.filter(|u| !u.is_empty()),
    }
}

fn from_native(h: NativeSearchHit) -> AggregatedHit {
    let jit_req = match h.jit_requirement {
        native_mods::JitRequirement::None => "none",
        native_mods::JitRequirement::NativeBuild => "native_build",
        native_mods::JitRequirement::HorizonLegacy => "horizon_legacy",
        native_mods::JitRequirement::Required => "required",
    };
    AggregatedHit {
        project_id: h.project_id,
        slug: h.slug,
        title: h.title,
        description: h.description,
        categories: h.categories,
        display_categories: h.display_categories,
        icon_url: h.icon_url,
        downloads: h.downloads,
        author: h.author,
        date_modified: h.date_modified,
        source_platform: h.source.as_str().to_string(),
        package_format: Some(h.package_format),
        jit_requirement: Some(jit_req.to_string()),
        jit_label: Some(h.jit_label),
        jit_note: Some(h.jit_note),
        homepage: h.homepage,
    }
}

/// 将 Modrinth 常见分类 slug 映射到 CurseForge `categoryId`（仅针对常见大类，未命中时 CF 自动回退无分类搜索）。
fn map_modrinth_cat_to_cf(kind: &str, slug: &str) -> Option<String> {
    if kind != "mod" {
        return None;
    }
    let id = match slug {
        "technology" => "412",
        "magic" => "419",
        "adventure" => "422",
        "decoration" => "424",
        "equipment" => "434",
        "food" => "436",
        "library" => "421",
        "mobs" => "411",
        "optimization" => "423",
        "storage" => "420",
        "transportation" => "414",
        "utility" => "5191",
        "worldgen" => "406",
        _ => return None,
    };
    Some(id.to_string())
}


/// FCL `RemoteModCache` 风格内存搜索缓存（3 分钟 TTL，上限 128 条）：
/// 切 tab / 返回再进入 / 重复筛选毫秒级命中，零重复请求。
const SEARCH_CACHE_TTL_SECS: u64 = 180;
const SEARCH_CACHE_MAX_ENTRIES: usize = 128;

fn java_search_cache() -> &'static std::sync::Mutex<HashMap<String, (std::time::Instant, AggregatedSearchResp)>> {
    static CACHE: std::sync::OnceLock<
        std::sync::Mutex<HashMap<String, (std::time::Instant, AggregatedSearchResp)>>,
    > = std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

fn java_search_cache_key(q: &JavaAggregateQuery, limit: u32) -> String {
    format!(
        "{}|{}|{}|{}|{}|{}|{}|{}",
        q.kind,
        q.query.trim(),
        q.categories.join(","),
        q.loader.as_deref().unwrap_or(""),
        q.game_version.as_deref().unwrap_or("").trim(),
        q.sort,
        q.offset,
        limit
    )
}

/// **Java MC 聚合搜索**：并行查询 CurseForge + Modrinth，交错合并 + 7 天窗口去重 + 单源失败降级。
pub async fn search_java(
    client: &reqwest::Client,
    q: &JavaAggregateQuery,
) -> Result<AggregatedSearchResp> {
    let limit = q.limit.clamp(1, 50);
    let cache_key = java_search_cache_key(q, limit);
    if let Ok(guard) = java_search_cache().lock() {
        if let Some((at, resp)) = guard.get(&cache_key) {
            if at.elapsed() < std::time::Duration::from_secs(SEARCH_CACHE_TTL_SECS) {
                return Ok(resp.clone());
            }
        }
    }
    let mr_query = SearchQuery {
        query: q.query.clone(),
        project_type: q.kind.clone(),
        loaders: q.loader.iter().cloned().collect(),
        categories: q.categories.clone(),
        game_versions: q
            .game_version
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| vec![s.to_string()])
            .unwrap_or_default(),
        index: if q.query.trim().is_empty() && (q.sort.is_empty() || q.sort == "relevance") {
            "downloads".to_string()
        } else if q.sort.is_empty() {
            "relevance".to_string()
        } else {
            q.sort.clone()
        },
        offset: q.offset,
        limit,
    };

    let cf_cats: Vec<String> = q
        .categories
        .iter()
        .find_map(|c| map_modrinth_cat_to_cf(&q.kind, c))
        .into_iter()
        .collect();
    let cf_query = CfSearchQuery {
        query: q.query.clone(),
        kind: q.kind.clone(),
        categories: cf_cats,
        loader: q.loader.clone(),
        game_version: q
            .game_version
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string()),
        sort: if q.query.trim().is_empty() && (q.sort.is_empty() || q.sort == "relevance") {
            "downloads".to_string()
        } else if q.sort.is_empty() {
            "relevance".to_string()
        } else {
            q.sort.clone()
        },
        offset: q.offset,
        limit,
    };

    // 并行查询 CurseForge 与 Modrinth；一旦 Modrinth 先返回成功，最多再给 CurseForge
    // 1.2 秒宽限，超时立即降级展示 Modrinth（避免慢/失效镜像拖死整页 8–15 秒）。
    let cf_fut = curseforge::search(client, &cf_query);
    let mr_fut = modrinth::search(client, &mr_query);
    tokio::pin!(cf_fut);
    tokio::pin!(mr_fut);

    let (cf_res, mr_res) = tokio::select! {
        mr = &mut mr_fut => {
            let cf = if mr.is_ok() {
                match tokio::time::timeout(std::time::Duration::from_millis(2500), &mut cf_fut).await {
                    Ok(res) => res,
                    Err(_) => Err(Error::Other("CurseForge 响应超时，已快速降级".into())),
                }
            } else {
                (&mut cf_fut).await
            };
            (cf, mr)
        }
        cf = &mut cf_fut => {
            let mr = (&mut mr_fut).await;
            (cf, mr)
        }
    };

    let mut warnings = Vec::new();
    let mut per_source_totals = BTreeMap::new();
    let mut cf_hits = Vec::new();
    let mut mr_hits = Vec::new();
    let mut cf_err = None;
    let mut mr_err = None;

    match cf_res {
        Ok(resp) => {
            let total = resp.pagination.totalCount.max(0) as u64;
            per_source_totals.insert("curseforge".to_string(), total);
            cf_hits = resp.data.into_iter().map(from_curseforge).collect();
        }
        Err(e) => {
            cf_err = Some(e.to_string());
            warnings.push("CurseForge 暂时不可用，已降级展示 Modrinth 结果".to_string());
        }
    }

    match mr_res {
        Ok(resp) => {
            per_source_totals.insert("modrinth".to_string(), resp.total_hits);
            mr_hits = resp.hits.into_iter().map(from_modrinth).collect();
        }
        Err(e) => {
            mr_err = Some(e.to_string());
            warnings.push("Modrinth 暂时不可用，已降级展示 CurseForge 结果".to_string());
        }
    }

    if let (Some(ce), Some(me)) = (cf_err, mr_err) {
        return Err(Error::Other(format!(
            "Java 聚合搜索失败（CurseForge 与 Modrinth 均不可达）：CF={ce}；MR={me}"
        )));
    }

    let total_hits: u64 = per_source_totals.values().sum();
    // FCL / Prisma 策略：CurseForge 前置交错 + 7 天更新窗口去重
    let hits = interleave_merge(vec![cf_hits, mr_hits], true);
    let result = AggregatedSearchResp {
        hits,
        total_hits,
        warnings,
        per_source_totals,
    };
    // 仅缓存无降级警告的完整结果，避免把瞬态单源失败长期缓存
    if result.warnings.is_empty() {
        if let Ok(mut guard) = java_search_cache().lock() {
            if guard.len() >= SEARCH_CACHE_MAX_ENTRIES {
                guard.retain(|_, (at, _)| {
                    at.elapsed() < std::time::Duration::from_secs(SEARCH_CACHE_TTL_SECS)
                });
                if guard.len() >= SEARCH_CACHE_MAX_ENTRIES {
                    guard.clear();
                }
            }
            guard.insert(cache_key, (std::time::Instant::now(), result.clone()));
        }
    }
    Ok(result)
}

/// **Rust MC 聚合搜索**：并行查询 NCLR (`.hmod` WASM) + Horizon (`.hmod`) + Sunrise (`.smod`)，
/// 交错合并 + 归一化去重 + 单源失败降级。
pub async fn search_rust(
    client: &reqwest::Client,
    q: &RustAggregateQuery,
) -> Result<AggregatedSearchResp> {
    let limit = q.limit.clamp(1, 500);
    let mk_query = || NativeSearchQuery {
        query: q.query.clone(),
        kind: if q.kind.is_empty() {
            "mod".to_string()
        } else {
            q.kind.clone()
        },
        categories: q.categories.clone(),
        loader: q.loader.clone(),
        game_version: q
            .game_version
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string()),
        index: if q.sort.is_empty() {
            "relevance".to_string()
        } else {
            q.sort.clone()
        },
        offset: q.offset,
        limit,
    };

    let q_aot = mk_query();
    let q_nclr = mk_query();
    let q_horizon = mk_query();
    let q_sunrise = mk_query();

    let (aot_res, nclr_res, horizon_res, sunrise_res) = tokio::join!(
        native_mods::search(client, NativeRegistry::SunriseAot, &q_aot),
        native_mods::search(client, NativeRegistry::Nclr, &q_nclr),
        native_mods::search(client, NativeRegistry::Horizon, &q_horizon),
        native_mods::search(client, NativeRegistry::Sunrise, &q_sunrise),
    );

    let mut warnings = Vec::new();
    let mut per_source_totals = BTreeMap::new();
    let mut lists: Vec<Vec<AggregatedHit>> = Vec::new();
    let mut errors: Vec<String> = Vec::new();

    for (label, key, res) in [
        ("Sunrise AOT", "sunrise_aot", aot_res),
        ("NCLR", "nclr", nclr_res),
        ("Horizon", "horizon", horizon_res),
        ("Sunrise", "sunrise", sunrise_res),
    ] {
        match res {
            Ok(resp) => {
                per_source_totals.insert(key.to_string(), resp.total_hits);
                lists.push(resp.hits.into_iter().map(from_native).collect());
            }
            Err(e) => {
                errors.push(format!("{label}={e}"));
                warnings.push(format!("{label} 模组源暂时不可用，已展示其余可用源结果"));
            }
        }
    }

    if lists.is_empty() {
        return Err(Error::Other(format!(
            "Rust MC 聚合搜索失败（NCLR / Horizon / Sunrise 均不可达）：{}",
            errors.join("；")
        )));
    }

    let total_hits: u64 = per_source_totals.values().sum();
    // 原生源之间同 slug 去重（NCLR / Horizon / Sunrise 交错）
    let hits = interleave_merge(lists, false);
    Ok(AggregatedSearchResp {
        hits,
        total_hits,
        warnings,
        per_source_totals,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_hit(slug: &str, title: &str, plat: &str, date: &str) -> AggregatedHit {
        AggregatedHit {
            project_id: format!("{plat}:{slug}"),
            slug: slug.to_string(),
            title: title.to_string(),
            description: String::new(),
            categories: Vec::new(),
            display_categories: Vec::new(),
            icon_url: None,
            downloads: 100,
            author: "tester".to_string(),
            date_modified: date.to_string(),
            source_platform: plat.to_string(),
            package_format: None,
            jit_requirement: None,
            jit_label: None,
            jit_note: None,
            homepage: None,
        }
    }

    #[test]
    fn normalize_key_strips_punctuation() {
        assert_eq!(normalize_key("Sodium-Extra!"), Some("sodiumextra".into()));
        assert_eq!(normalize_key("  ---  "), None);
    }

    #[test]
    fn interleave_dedups_within_7_day_window_and_keeps_diverged() {
        let cf = vec![
            dummy_hit("sodium", "Sodium", "curseforge", "2026-12-10T10:00:00Z"),
            dummy_hit("lithium", "Lithium", "curseforge", "2026-10-01T00:00:00Z"),
        ];
        let mr = vec![
            dummy_hit("sodium", "Sodium", "modrinth", "2026-12-12T10:00:00Z"),
            dummy_hit("lithium", "Lithium", "modrinth", "2026-12-12T00:00:00Z"),
            dummy_hit("iris", "Iris Shaders", "modrinth", "2026-12-14T00:00:00Z"),
        ];
        let merged = interleave_merge(vec![cf, mr], true);
        // sodium: 2 days apart -> deduplicated (keeps CF first)
        assert_eq!(merged.iter().filter(|h| h.slug == "sodium").count(), 1);
        assert_eq!(merged[0].source_platform, "curseforge");
        // lithium: >7 days apart -> conservative keep both
        assert_eq!(merged.iter().filter(|h| h.slug == "lithium").count(), 2);
        // iris: unique -> kept
        assert_eq!(merged.iter().filter(|h| h.slug == "iris").count(), 1);
    }

    #[test]
    fn rust_interleave_merges_three_sources() {
        let nclr = vec![dummy_hit("jei", "JEI", "nclr", "")];
        let horizon = vec![
            dummy_hit("jei", "JEI", "horizon", ""),
            dummy_hit("minimap", "Minimap", "horizon", ""),
        ];
        let sunrise = vec![dummy_hit("better-sky", "Better Sky", "sunrise", "")];
        let merged = interleave_merge(vec![nclr, horizon, sunrise], false);
        assert_eq!(merged.len(), 3);
        assert_eq!(merged[0].source_platform, "nclr");
        assert_eq!(merged[1].source_platform, "sunrise");
        assert_eq!(merged[2].source_platform, "horizon");
    }
}
