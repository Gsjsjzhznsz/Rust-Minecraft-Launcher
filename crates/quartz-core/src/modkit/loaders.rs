//! Modloader 元数据获取（对标 FCL / 参照实现 的安装器数据源）：
//! - Fabric / Quilt：官方 meta API（profile/json 即可直接当版本 JSON 使用）；
//! - Forge / NeoForge：maven-metadata.xml 版本列表 + 官方 installer 下载；
//! - OptiFine：BMCLAPI 版本列表与下载（官方站点广告墙不可直连）。
//!
//! 安装编排（写版本 JSON / 下载库 / 跑 installer）在 instance::install_loader。

use crate::error::{Error, Result};
use crate::meta::http_client;
use serde::{Deserialize, Serialize};

pub use crate::modkit::LoaderVersion;

/// FCL `ComponentVersionList` 风格内存缓存（5 分钟 TTL）：按 URL 缓存元数据文本，
/// 避免反复展开同一 MC 版本的 Fabric / Quilt / Forge / NeoForge / OptiFine 列表时重复拉网。
const LOADER_META_CACHE_TTL_SECS: u64 = 300;

fn loader_meta_cache() -> &'static std::sync::Mutex<std::collections::HashMap<String, (std::time::Instant, String)>> {
    static CACHE: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, (std::time::Instant, String)>>,
    > = std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

async fn fetch_cached_text_fast(url: &str) -> Result<String> {
    if let Ok(guard) = loader_meta_cache().lock() {
        if let Some((at, text)) = guard.get(url) {
            if at.elapsed() < std::time::Duration::from_secs(LOADER_META_CACHE_TTL_SECS) {
                return Ok(text.clone());
            }
        }
    }
    let client = http_client();
    let text = crate::mirror::get_text_fast(&client, url).await?;
    if let Ok(mut guard) = loader_meta_cache().lock() {
        if guard.len() >= 128 {
            guard.retain(|_, (at, _)| {
                at.elapsed() < std::time::Duration::from_secs(LOADER_META_CACHE_TTL_SECS)
            });
        }
        guard.insert(url.to_string(), (std::time::Instant::now(), text.clone()));
    }
    Ok(text)
}


// ---------------------------------------------------------------------------
// Fabric / Quilt（Fabric meta API v2、Quilt meta API v3）
// ---------------------------------------------------------------------------

pub const FABRIC_META: &str = "https://meta.fabricmc.net/v2";
pub const QUILT_META: &str = "https://meta.quiltmc.org/v3";

/// 某个 MC 版本可用的 loader 版本列表（stable 优先排序）。
pub async fn list_fabric_loaders(mc_version: &str) -> Result<Vec<LoaderVersion>> {
    list_meta_loaders(
        "Fabric",
        mc_version,
        &format!("{FABRIC_META}/versions/loader/{mc_version}"),
    )
    .await
}

pub async fn list_quilt_loaders(mc_version: &str) -> Result<Vec<LoaderVersion>> {
    list_meta_loaders(
        "Quilt",
        mc_version,
        &format!("{QUILT_META}/versions/loader/{mc_version}"),
    )
    .await
}

/// 官方 profile JSON（可直接写为版本 JSON 的完整启动定义，含 inheritsFrom）。
pub async fn fabric_profile_json(mc_version: &str, loader: &str) -> Result<String> {
    profile_json(&format!(
        "{FABRIC_META}/versions/loader/{mc_version}/{loader}/profile/json"
    ))
    .await
}

pub async fn quilt_profile_json(mc_version: &str, loader: &str) -> Result<String> {
    profile_json(&format!(
        "{QUILT_META}/versions/loader/{mc_version}/{loader}/profile/json"
    ))
    .await
}

/// `/versions/loader/{mc_version}` 在 Fabric v2 / Quilt v3 下返回数组元素形如
/// `{ "loader": { "version": "...", "stable": true }, "intermediary": { ... }, "launcherMeta": { ... } }`，
/// 而全局 `/versions/loader` 返回扁平 `{ "version": "...", "stable": true }`。
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum MetaLoaderEntry {
    Nested { loader: RawLoaderMeta },
    Flat(RawLoaderMeta),
}

#[derive(Debug, Deserialize)]
struct RawLoaderMeta {
    version: String,
    #[serde(default)]
    stable: Option<bool>,
}

fn parse_meta_loaders(json: &str) -> Result<Vec<LoaderVersion>> {
    let entries: Vec<MetaLoaderEntry> = serde_json::from_str(json)?;
    let mut list: Vec<LoaderVersion> = entries
        .into_iter()
        .map(|entry| {
            let raw = match entry {
                MetaLoaderEntry::Nested { loader } => loader,
                MetaLoaderEntry::Flat(loader) => loader,
            };
            let stable = raw.stable.unwrap_or_else(|| {
                let lower = raw.version.to_ascii_lowercase();
                !lower.contains("beta") && !lower.contains("alpha") && !lower.contains("pre")
            });
            LoaderVersion {
                version: raw.version,
                stable,
            }
        })
        .collect();
    list.sort_by_key(|a| std::cmp::Reverse(a.stable));
    Ok(list)
}

async fn list_meta_loaders(
    loader_name: &str,
    mc_version: &str,
    url: &str,
) -> Result<Vec<LoaderVersion>> {
    let resp = match fetch_cached_text_fast(url).await {
        Ok(text) => text,
        Err(err) => {
            let msg = err.to_string();
            if msg.contains("404 Not Found") || msg.contains("400 Bad Request") {
                return Err(Error::Other(format!(
                    "{loader_name} 暂不支持 Minecraft {mc_version}"
                )));
            }
            return Err(err);
        }
    };
    let list = parse_meta_loaders(&resp)?;
    if list.is_empty() {
        return Err(Error::Other(format!(
            "{loader_name} 暂不支持 Minecraft {mc_version}"
        )));
    }
    Ok(list)
}

async fn profile_json(url: &str) -> Result<String> {
    let text = fetch_cached_text_fast(url).await?;
    // 基本校验：profile 必须声明 inheritsFrom 与 mainClass，否则安装后无法启动
    let v: serde_json::Value = serde_json::from_str(&text)?;
    if v.get("inheritsFrom").is_none() || v.get("mainClass").is_none() {
        return Err(Error::Other(format!(
            "loader profile 不完整（缺少 inheritsFrom/mainClass）：{url}"
        )));
    }
    Ok(text)
}

// ---------------------------------------------------------------------------
// Forge / NeoForge（maven-metadata.xml）
// ---------------------------------------------------------------------------

pub const FORGE_MAVEN: &str = "https://maven.minecraftforge.net";
pub const NEOFORGE_MAVEN: &str = "https://maven.neoforged.net/releases";

/// NeoForge 版本列表（maven-metadata.xml -> versions/version[]）。
pub async fn list_neoforge_versions(mc_version: &str) -> Result<Vec<String>> {
    let url = format!("{NEOFORGE_MAVEN}/net/neoforged/neoforge/maven-metadata.xml");
    let xml = fetch_text(&url).await?;
    let all = parse_maven_versions(&xml)?;
    let out = filter_neoforge_versions(&all, mc_version);
    if out.is_empty() {
        return Err(Error::Other(format!(
            "NeoForge 没有 {mc_version} 的构建（可用版本请看 {url}）"
        )));
    }
    Ok(out)
}

/// 按 MC 版本过滤 NeoForge 构建列表：
/// - 1.21.4 -> 匹配 `21.4.` 前缀；1.21 -> 优先 `21.0.`，否则回落 `21.`；
/// - 26.4（年份制式）-> 匹配 `26.4.` 前缀；
/// - 兼容旧版 `1.20.1-xxx` 前缀。
fn filter_neoforge_versions(all: &[String], mc_version: &str) -> Vec<String> {
    let parts: Vec<&str> = mc_version.split('.').collect();
    let mut prefixes = Vec::new();
    if parts.first() == Some(&"1") && parts.len() >= 2 {
        if parts.len() >= 3 {
            prefixes.push(format!("{}.{}.", parts[1], parts[2]));
        } else {
            prefixes.push(format!("{}.0.", parts[1]));
        }
        prefixes.push(format!("{mc_version}-"));
    } else if parts
        .first()
        .and_then(|p| p.parse::<u32>().ok())
        .map(|y| y >= 26)
        .unwrap_or(false)
    {
        prefixes.push(format!("{mc_version}."));
        prefixes.push(format!("{mc_version}-"));
    } else {
        prefixes.push(format!("{}.", mc_major(mc_version)));
        prefixes.push(format!("{mc_version}."));
        prefixes.push(format!("{mc_version}-"));
    }

    let mut out: Vec<String> = all
        .iter()
        .filter(|v| prefixes.iter().any(|p| v.starts_with(p)))
        .cloned()
        .collect();
    if out.is_empty() && parts.first() == Some(&"1") && parts.len() == 2 {
        let fallback = format!("{}.", parts[1]);
        out = all
            .iter()
            .filter(|v| v.starts_with(&fallback))
            .cloned()
            .collect();
    }
    out
}

/// Forge 版本列表（promotions 不够全，直接用 metadata 全列表按前缀过滤）。
pub async fn list_forge_versions(mc_version: &str) -> Result<Vec<String>> {
    let url = format!("{FORGE_MAVEN}/net/minecraftforge/forge/maven-metadata.xml");
    let xml = fetch_text(&url).await?;
    let all = parse_maven_versions(&xml)?;
    let out: Vec<String> = all
        .into_iter()
        .filter(|v| v.starts_with(&format!("{mc_version}-")))
        .map(|v| v.trim_start_matches(&format!("{mc_version}-")).to_string())
        .collect();
    if out.is_empty() {
        return Err(Error::Other(format!("Forge 没有 {mc_version} 的构建")));
    }
    Ok(out)
}

/// Forge installer jar 下载地址。
pub fn forge_installer_url(mc_version: &str, forge_version: &str) -> String {
    format!("{FORGE_MAVEN}/net/minecraftforge/forge/{mc_version}-{forge_version}/forge-{mc_version}-{forge_version}-installer.jar")
}

/// NeoForge installer jar 下载地址。
pub fn neoforge_installer_url(neoforge_version: &str) -> String {
    format!("{NEOFORGE_MAVEN}/net/neoforged/neoforge/{neoforge_version}/neoforge-{neoforge_version}-installer.jar")
}

/// 解析 maven-metadata.xml 的 <versions> 列表（轻量字符串解析，无 xml crate 依赖）。
pub fn parse_maven_versions(xml: &str) -> Result<Vec<String>> {
    let start = xml
        .find("<versions>")
        .ok_or_else(|| Error::Other("maven-metadata.xml 缺少 <versions>".into()))?;
    let end = xml
        .find("</versions>")
        .ok_or_else(|| Error::Other("maven-metadata.xml 缺少 </versions>".into()))?;
    let body = &xml[start + "<versions>".len()..end];
    let mut out = Vec::new();
    let mut rest = body;
    while let Some(s) = rest.find("<version>") {
        let after = &rest[s + "<version>".len()..];
        let e = after
            .find("</version>")
            .ok_or_else(|| Error::Other("maven-metadata.xml 版本标记未闭合".into()))?;
        out.push(after[..e].to_string());
        rest = &after[e + "</version>".len()..];
    }
    if out.is_empty() {
        return Err(Error::Other("maven-metadata.xml 没有版本条目".into()));
    }
    Ok(out)
}

/// MC 版本主版本号（"1.21.4" -> "21"，"1.20.1" -> "20"；年份制式
/// "26.3" -> "26"）。
fn mc_major(mc_version: &str) -> String {
    let parts: Vec<&str> = mc_version.split('.').collect();
    if parts.first() == Some(&"1") && parts.len() >= 2 {
        parts[1].to_string()
    } else if let Some(first) = parts.first() {
        if !first.is_empty() && first.chars().all(|c| c.is_ascii_digit()) {
            (*first).to_string()
        } else {
            mc_version.to_string()
        }
    } else {
        mc_version.to_string()
    }
}

async fn fetch_text(url: &str) -> Result<String> {
    fetch_cached_text_fast(url).await
}

// ---------------------------------------------------------------------------
// OptiFine（BMCLAPI：官方站广告墙 + 安装器需 GUI，BMCLAPI 提供直装包）
// ---------------------------------------------------------------------------

/// BMCLAPI OptiFine 版本列表：GET /optifine/{mcVersion}
/// BMCLAPI 实际返回 `[{ _id, mcversion, type, patch, filename, forge }]`（不含 `name`）。
pub async fn list_optifine_versions(mc_version: &str) -> Result<Vec<OptifineEntry>> {
    let url = format!("https://bmclapi2.bangbang93.com/optifine/{mc_version}");
    let text = fetch_text(&url).await?;
    let list = parse_optifine_entries(&text)?;
    if list.is_empty() {
        return Err(Error::Other(format!(
            "BMCLAPI 没有 {mc_version} 的 OptiFine 构建"
        )));
    }
    Ok(list)
}

fn parse_optifine_entries(text: &str) -> Result<Vec<OptifineEntry>> {
    let mut list: Vec<OptifineEntry> = serde_json::from_str(text)?;
    for item in &mut list {
        if item.name.is_empty() {
            item.name = format!("OptiFine {} {}", item.r#type, item.patch)
                .trim()
                .to_string();
        }
    }
    Ok(list)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OptifineEntry {
    #[serde(default)]
    pub name: String,
    #[serde(default, alias = "mcversion")]
    pub mc_version: String,
    #[serde(default)]
    pub r#type: String,
    #[serde(default)]
    pub patch: String,
    #[serde(default, alias = "filename")]
    pub file: String,
}

/// OptiFine 直装包（BMCLAPI /optifine/{mcVersion}/{type}/{patch}/download，
/// 指向 OptiFine jar 本体）。安装（tweaker 版本 JSON 生成）在 instance::install_loader。
pub fn optifine_download_url(mc_version: &str, of_type: &str, patch: &str) -> String {
    format!("https://bmclapi2.bangbang93.com/optifine/{mc_version}/{of_type}/{patch}/download")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_maven_metadata() {
        let xml = r#"<?xml version="1.0"?>
<metadata><versioning><versions>
<version>21.4.47-beta</version><version>21.4.46</version><version>1.20.4-49.0.30</version>
</versions></versioning></metadata>"#;
        let v = parse_maven_versions(xml).unwrap();
        assert_eq!(v, vec!["21.4.47-beta", "21.4.46", "1.20.4-49.0.30"]);
    }

    #[test]
    fn mc_major_extraction() {
        assert_eq!(mc_major("1.21.4"), "21");
        assert_eq!(mc_major("1.20"), "20");
        assert_eq!(mc_major("26.4"), "26");
    }

    #[test]
    fn neoforge_filter_handles_both_1x_and_26x() {
        let all = vec![
            "21.1.100".to_string(),
            "21.4.47-beta".to_string(),
            "26.4.0.9-beta".to_string(),
            "26.4.1.0-beta".to_string(),
        ];
        assert_eq!(filter_neoforge_versions(&all, "1.21.4"), vec!["21.4.47-beta"]);
        assert_eq!(
            filter_neoforge_versions(&all, "26.4"),
            vec!["26.4.0.9-beta", "26.4.1.0-beta"]
        );
    }

    #[test]
    fn forge_url_shape() {
        assert_eq!(FORGE_MAVEN, "https://maven.minecraftforge.net");
        assert_eq!(QUILT_META, "https://meta.quiltmc.org/v3");
        assert_eq!(
            forge_installer_url("1.20.1", "47.2.0"),
            format!("{FORGE_MAVEN}/net/minecraftforge/forge/1.20.1-47.2.0/forge-1.20.1-47.2.0-installer.jar")
        );
        assert_eq!(
            neoforge_installer_url("21.4.47"),
            format!(
                "{NEOFORGE_MAVEN}/net/neoforged/neoforge/21.4.47/neoforge-21.4.47-installer.jar"
            )
        );
    }

    #[test]
    fn parses_fabric_and_quilt_nested_meta_responses() {
        let fabric_26_4 = r#"[
          {"loader":{"separator":".","build":1,"maven":"net.fabricmc:fabric-loader:0.20.1","version":"0.20.1","stable":true},"intermediary":{"version":"0.0.0","stable":true}},
          {"loader":{"separator":".","build":2,"maven":"net.fabricmc:fabric-loader:0.20.2-beta.1","version":"0.20.2-beta.1","stable":false}}
        ]"#;
        let list = parse_meta_loaders(fabric_26_4).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].version, "0.20.1");
        assert!(list[0].stable);
        assert_eq!(list[1].version, "0.20.2-beta.1");
        assert!(!list[1].stable);

        let quilt_v3 = r#"[
          {"loader":{"maven":"org.quiltmc:quilt-loader:0.20.0-beta.9","version":"0.20.0-beta.9","build":9}},
          {"loader":{"maven":"org.quiltmc:quilt-loader:0.26.4","version":"0.26.4","build":1}}
        ]"#;
        let qlist = parse_meta_loaders(quilt_v3).unwrap();
        assert_eq!(qlist.len(), 2);
        assert_eq!(qlist[0].version, "0.26.4");
        assert!(qlist[0].stable);
        assert_eq!(qlist[1].version, "0.20.0-beta.9");
        assert!(!qlist[1].stable);
    }

    #[test]
    fn optifine_entry_parses_bmclapi_and_legacy_shapes() {
        let legacy = r#"[{ "name": "OptiFine HD U I6", "mcVersion": "1.21.4", "type": "HD", "patch": "I6", "file": "OptiFine_1.21.4_HD_U_I6.jar" }]"#;
        let list = parse_optifine_entries(legacy).unwrap();
        assert_eq!(list[0].patch, "I6");
        assert_eq!(list[0].name, "OptiFine HD U I6");

        let bmclapi = r#"[{"_id":"6ab413a21ec4150b21e88b94","patch":"pre1","type":"HD_U_K2","mcversion":"26.2","__v":0,"filename":"preview_OptiFine_26.2_HD_U_K2_pre1.jar","forge":"Forge N/A"}]"#;
        let blist = parse_optifine_entries(bmclapi).unwrap();
        assert_eq!(blist.len(), 1);
        assert_eq!(blist[0].mc_version, "26.2");
        assert_eq!(blist[0].r#type, "HD_U_K2");
        assert_eq!(blist[0].patch, "pre1");
        assert_eq!(blist[0].file, "preview_OptiFine_26.2_HD_U_K2_pre1.jar");
        assert_eq!(blist[0].name, "OptiFine HD_U_K2 pre1");
    }
}
