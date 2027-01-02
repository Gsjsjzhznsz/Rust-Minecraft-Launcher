//! 模组智能管理：Modrinth 批量查新与一键升级（含旧版备份）+ 启动前依赖与 MC 版本冲突预检。
//!
//! 1. **批量查新**：对 `mods/*.jar` 计算 SHA-1，一次请求 Modrinth `POST /v2/version_files/update`
//!    获取可升级清单（含新版本号、下载链接、变更日志与校验值）。
//! 2. **一键升级**：下载新版 `.jar` 校验 SHA-1，旧版自动备份至 `mods/.backup/<ts>/` 后原子替换。
//! 3. **启动前预检**：解析 `fabric.mod.json`、`META-INF/mods.toml` 与 `META-INF/neoforge.mods.toml`，
//!    在 JVM 启动前拦截缺失前置模组、重复 Mod ID 与 MC 版本不兼容。

use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};

/// Modrinth 批量查新结果条目。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModUpdateItem {
    pub file_name: String,
    pub current_sha1: String,
    pub project_id: String,
    pub latest_version_id: String,
    pub latest_version_number: String,
    pub latest_file_name: String,
    pub download_url: String,
    pub latest_sha1: String,
    pub file_size: u64,
    pub changelog: String,
    pub date_published: String,
}

/// 批量升级执行摘要。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModUpdateApplySummary {
    pub updated: Vec<String>,
    pub failed: Vec<String>,
    pub backup_dir: String,
}

/// 启动前单个缺失前置记录。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MissingModDependency {
    pub mod_id: String,
    pub mod_name: String,
    pub file_name: String,
    pub required_mod_id: String,
    pub version_range: String,
}

/// 启动前 MC 版本不兼容记录。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModMcVersionConflict {
    pub mod_id: String,
    pub mod_name: String,
    pub file_name: String,
    pub expected_mc: String,
    pub actual_mc: String,
}

/// 单个已解析模组摘要。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedModInfo {
    pub file_name: String,
    pub mod_id: String,
    pub name: String,
    pub version: String,
    pub loader: String,
}

/// 启动前模组依赖与版本冲突预检报告。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModPreflightReport {
    pub ok: bool,
    pub total_jars: usize,
    pub parsed_mods: usize,
    pub missing_dependencies: Vec<MissingModDependency>,
    pub version_conflicts: Vec<ModMcVersionConflict>,
    pub duplicate_mod_ids: Vec<String>,
    pub mods: Vec<ParsedModInfo>,
}

/// 计算文件 SHA-1（小写十六进制）。
pub fn sha1_file_hex(path: &Path) -> Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut hasher = Sha1::new();
    let mut buf = [0u8; 32 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// 扫描 `mods/` 目录下所有已启用 `.jar` 文件。
fn list_enabled_jars(mods_dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(mods_dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        if name.to_ascii_lowercase().ends_with(".jar") {
            out.push(p);
        }
    }
    out.sort();
    out
}

#[derive(Deserialize)]
struct MrUpdateFileHashes {
    sha1: Option<String>,
}

#[derive(Deserialize)]
struct MrUpdateFile {
    url: String,
    filename: String,
    primary: Option<bool>,
    size: Option<u64>,
    hashes: Option<MrUpdateFileHashes>,
}

#[derive(Deserialize)]
struct MrUpdateVersion {
    id: String,
    project_id: String,
    version_number: String,
    #[serde(default)]
    changelog: Option<String>,
    #[serde(default)]
    date_published: Option<String>,
    #[serde(default)]
    files: Vec<MrUpdateFile>,
}

/// 计算 CurseForge 标准 MurmurHash2 Fingerprint（跳过 0x09/0x0a/0x0d/0x20 空白字节，seed = 1）。
pub fn cf_murmur2_hash(bytes: &[u8]) -> u32 {
    const M: u32 = 0x5bd1e995;
    const R: u32 = 24;
    let filtered: Vec<u8> = bytes
        .iter()
        .copied()
        .filter(|b| !matches!(b, 0x09 | 0x0a | 0x0d | 0x20))
        .collect();
    let len = filtered.len();
    let mut h: u32 = 1 ^ (len as u32);
    let mut i = 0;
    while i + 4 <= len {
        let mut k = u32::from_le_bytes([
            filtered[i],
            filtered[i + 1],
            filtered[i + 2],
            filtered[i + 3],
        ]);
        k = k.wrapping_mul(M);
        k ^= k >> R;
        k = k.wrapping_mul(M);
        h = h.wrapping_mul(M);
        h ^= k;
        i += 4;
    }
    let rem = len - i;
    if rem == 3 {
        h ^= (filtered[i + 2] as u32) << 16;
    }
    if rem >= 2 {
        h ^= (filtered[i + 1] as u32) << 8;
    }
    if rem >= 1 {
        h ^= filtered[i] as u32;
        h = h.wrapping_mul(M);
    }
    h ^= h >> 13;
    h = h.wrapping_mul(M);
    h ^= h >> 15;
    h
}

#[derive(Deserialize)]
struct CfFpResp {
    data: Option<CfFpData>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfFpData {
    #[serde(default)]
    exact_matches: Vec<CfFpMatch>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfFpMatch {
    id: u64,
    file: CfFpFile,
    #[serde(default)]
    latest_files: Vec<CfFpFile>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfFpFile {
    id: u64,
    #[serde(default)]
    file_name: String,
    #[serde(default)]
    file_length: u64,
    #[serde(default)]
    download_url: Option<String>,
    #[serde(default)]
    file_date: Option<String>,
    #[serde(default)]
    file_fingerprint: u32,
    #[serde(default)]
    game_versions: Vec<String>,
    #[serde(default)]
    hashes: Vec<CfFpHash>,
}
#[derive(Deserialize)]
struct CfFpHash {
    algo: u8,
    value: String,
}

/// 批量调用 Modrinth `POST /v2/version_files/update` 检查可升级模组，未命中项自动回退 CurseForge Fingerprint 查新。
pub async fn check_mod_updates(
    mods_dir: &Path,
    mc_version: &str,
    loader: Option<&str>,
) -> Result<Vec<ModUpdateItem>> {
    let jars = list_enabled_jars(mods_dir);
    if jars.is_empty() {
        return Ok(Vec::new());
    }

    let mut hash_to_file: HashMap<String, String> = HashMap::new();
    let mut hashes = Vec::with_capacity(jars.len());
    for jar in &jars {
        if let Ok(h) = sha1_file_hex(jar) {
            if let Some(name) = jar.file_name().and_then(|n| n.to_str()) {
                hash_to_file.insert(h.clone(), name.to_string());
                hashes.push(h);
            }
        }
    }
    if hashes.is_empty() {
        return Ok(Vec::new());
    }

    let norm_loader = loader
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty() && !s.contains("原版") && s != "vanilla");
    let loaders: Vec<String> = match norm_loader {
        Some(l) => vec![l],
        None => vec![
            "fabric".into(),
            "neoforge".into(),
            "forge".into(),
            "quilt".into(),
        ],
    };

    let body = serde_json::json!({
        "hashes": hashes,
        "algorithm": "sha1",
        "loaders": loaders,
        "game_versions": [mc_version],
    });

    let client = reqwest::Client::builder()
        .user_agent(format!("QuartzLauncher/{}", env!("CARGO_PKG_VERSION")))
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| Error::Other(format!("初始化 HTTP 客户端失败：{e}")))?;

    let resp = client
        .post("https://api.modrinth.com/v2/version_files/update")
        .json(&body)
        .send()
        .await
        .map_err(|e| Error::Other(format!("Modrinth 批量查新请求失败：{e}")))?;

    if !resp.status().is_success() {
        return Err(Error::Other(format!(
            "Modrinth 批量查新返回 HTTP {}",
            resp.status()
        )));
    }

    let map: HashMap<String, MrUpdateVersion> = resp
        .json()
        .await
        .map_err(|e| Error::Other(format!("解析 Modrinth 查新响应失败：{e}")))?;

    let mut matched_files: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut updates = Vec::new();
    for (old_sha1, ver) in map {
        let Some(old_name) = hash_to_file.get(&old_sha1) else {
            continue;
        };
        matched_files.insert(old_name.clone());
        let primary = ver
            .files
            .iter()
            .find(|f| f.primary.unwrap_or(false))
            .or_else(|| ver.files.first());
        let Some(file) = primary else {
            continue;
        };
        let latest_sha1 = file
            .hashes
            .as_ref()
            .and_then(|h| h.sha1.clone())
            .unwrap_or_default();
        // 已是最新版本则跳过
        if !latest_sha1.is_empty() && latest_sha1.eq_ignore_ascii_case(&old_sha1) {
            continue;
        }
        updates.push(ModUpdateItem {
            file_name: old_name.clone(),
            current_sha1: old_sha1,
            project_id: ver.project_id,
            latest_version_id: ver.id,
            latest_version_number: ver.version_number,
            latest_file_name: file.filename.clone(),
            download_url: file.url.clone(),
            latest_sha1,
            file_size: file.size.unwrap_or(0),
            changelog: ver.changelog.unwrap_or_default(),
            date_published: ver.date_published.unwrap_or_default(),
        });
    }
    // 对 Modrinth 未命中的 Mod，走 CurseForge MurmurHash2 Fingerprint（MCIM 镜像免 key，有官方 key 时优先官方）
    let mut fp_to_info: HashMap<u32, (String, String)> = HashMap::new();
    let mut fps: Vec<u32> = Vec::new();
    for jar in &jars {
        let Some(name) = jar.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if matched_files.contains(name) {
            continue;
        }
        if let Ok(bytes) = std::fs::read(jar) {
            let fp = cf_murmur2_hash(&bytes);
            let sha1 = sha1_file_hex(jar).unwrap_or_default();
            fp_to_info.insert(fp, (name.to_string(), sha1));
            fps.push(fp);
        }
    }
    if !fps.is_empty() {
        let api_key = crate::settings::load().curseforge_api_key;
        let (cf_url, use_key) = match api_key.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
            Some(k) => ("https://api.curseforge.com/v1/fingerprints/432", Some(k)),
            None => ("https://mod.mcimirror.top/curseforge/v1/fingerprints/432", None),
        };
        let mut req = client.post(cf_url).json(&serde_json::json!({ "fingerprints": fps }));
        if let Some(k) = use_key {
            req = req.header("x-api-key", k);
        }
        if let Ok(cf_resp) = req.send().await {
            if cf_resp.status().is_success() {
                if let Ok(parsed) = cf_resp.json::<CfFpResp>().await {
                    if let Some(data) = parsed.data {
                        for m in data.exact_matches {
                            let Some((old_name, old_sha1)) = fp_to_info.get(&m.file.file_fingerprint) else {
                                continue;
                            };
                            let candidate = m
                                .latest_files
                                .iter()
                                .filter(|f| {
                                    f.id != m.file.id
                                        && f.download_url.as_deref().map(|u| !u.is_empty()).unwrap_or(false)
                                        && (mc_version.is_empty()
                                            || f.game_versions.iter().any(|gv| gv == mc_version))
                                })
                                .max_by_key(|f| f.id);
                            if let Some(latest) = candidate {
                                let latest_sha1 = latest
                                    .hashes
                                    .iter()
                                    .find(|h| h.algo == 1)
                                    .map(|h| h.value.clone())
                                    .unwrap_or_default();
                                updates.push(ModUpdateItem {
                                    file_name: old_name.clone(),
                                    current_sha1: old_sha1.clone(),
                                    project_id: format!("cf:{}", m.id),
                                    latest_version_id: latest.id.to_string(),
                                    latest_version_number: latest.file_name.clone(),
                                    latest_file_name: latest.file_name.clone(),
                                    download_url: latest.download_url.clone().unwrap_or_default(),
                                    latest_sha1,
                                    file_size: latest.file_length,
                                    changelog: "CurseForge 更新".into(),
                                    date_published: latest.file_date.clone().unwrap_or_default(),
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    updates.sort_by(|a, b| a.file_name.cmp(&b.file_name));
    Ok(updates)
}

/// 一键批量应用模组更新：旧版自动备份到 `mods/.backup/<timestamp>/`，下载并校验新版后替换。
pub async fn apply_mod_updates(
    mods_dir: &Path,
    items: &[ModUpdateItem],
) -> Result<ModUpdateApplySummary> {
    if !mods_dir.is_dir() {
        return Err(Error::Other(format!("mods 目录不存在：{}", mods_dir.display())));
    }
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let backup_dir = mods_dir.join(".backup").join(format!("{ts}"));
    std::fs::create_dir_all(&backup_dir)?;

    let client = reqwest::Client::builder()
        .user_agent(format!("QuartzLauncher/{}", env!("CARGO_PKG_VERSION")))
        .timeout(std::time::Duration::from_secs(60))
        .build()
        .map_err(|e| Error::Other(format!("初始化下载客户端失败：{e}")))?;

    let mut updated = Vec::new();
    let mut failed = Vec::new();

    for item in items {
        let old_path = mods_dir.join(&item.file_name);
        if !old_path.is_file() {
            failed.push(format!("{}：源文件不存在", item.file_name));
            continue;
        }
        let safe_new_name = Path::new(&item.latest_file_name)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&item.file_name);
        let tmp_path = mods_dir.join(format!(".{safe_new_name}.quartz.tmp"));
        let final_path = mods_dir.join(safe_new_name);

        let dl = async {
            let resp = client
                .get(&item.download_url)
                .send()
                .await
                .map_err(|e| format!("网络失败：{e}"))?;
            if !resp.status().is_success() {
                return Err(format!("HTTP {}", resp.status()));
            }
            let bytes = resp.bytes().await.map_err(|e| format!("读取失败：{e}"))?;
            if !item.latest_sha1.is_empty() {
                let mut h = Sha1::new();
                h.update(&bytes);
                let got = hex::encode(h.finalize());
                if !got.eq_ignore_ascii_case(&item.latest_sha1) {
                    return Err(format!("SHA-1 校验不一致（期望 {}，实际 {got}）", item.latest_sha1));
                }
            }
            std::fs::write(&tmp_path, &bytes).map_err(|e| format!("落盘失败：{e}"))?;
            Ok::<(), String>(())
        }
        .await;

        match dl {
            Ok(()) => {
                // 先备份旧文件，再原子替换
                let bak_dst = backup_dir.join(&item.file_name);
                if let Err(e) = std::fs::rename(&old_path, &bak_dst) {
                    let _ = std::fs::remove_file(&tmp_path);
                    failed.push(format!("{}：备份旧版失败：{e}", item.file_name));
                    continue;
                }
                if let Err(e) = std::fs::rename(&tmp_path, &final_path) {
                    // 回滚旧文件
                    let _ = std::fs::rename(&bak_dst, &old_path);
                    let _ = std::fs::remove_file(&tmp_path);
                    failed.push(format!("{}：替换新版失败：{e}", item.file_name));
                    continue;
                }
                updated.push(format!("{} -> {}", item.file_name, safe_new_name));
            }
            Err(e) => {
                let _ = std::fs::remove_file(&tmp_path);
                failed.push(format!("{}：{e}", item.file_name));
            }
        }
    }

    Ok(ModUpdateApplySummary {
        updated,
        failed,
        backup_dir: backup_dir.to_string_lossy().into_owned(),
    })
}

// ---------------------------------------------------------------------------
// 启动前模组依赖与 MC 版本冲突预检
// ---------------------------------------------------------------------------

struct RawModMeta {
    file_name: String,
    mod_id: String,
    name: String,
    version: String,
    loader: String,
    provides: Vec<String>,
    required_deps: Vec<(String, String)>, // (dep_mod_id, version_range)
    mc_range: Option<String>,
}

fn is_builtin_dep_id(id: &str) -> bool {
    matches!(
        id.to_ascii_lowercase().as_str(),
        "java"
            | "minecraft"
            | "fabricloader"
            | "fabric-loader"
            | "quilt_loader"
            | "forge"
            | "neoforge"
            | "fml"
    )
}

fn parse_fabric_mod_json(file_name: &str, text: &str) -> Option<RawModMeta> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let mod_id = v.get("id")?.as_str()?.trim().to_string();
    if mod_id.is_empty() {
        return None;
    }
    let name = v
        .get("name")
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&mod_id)
        .to_string();
    let version = v
        .get("version")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let mut provides = Vec::new();
    if let Some(arr) = v.get("provides").and_then(|x| x.as_array()) {
        for p in arr {
            if let Some(s) = p.as_str() {
                provides.push(s.trim().to_string());
            }
        }
    }
    let mut required_deps = Vec::new();
    let mut mc_range = None;
    if let Some(deps) = v.get("depends").and_then(|x| x.as_object()) {
        for (k, val) in deps {
            let range = match val {
                serde_json::Value::String(s) => s.clone(),
                serde_json::Value::Array(arr) => arr
                    .iter()
                    .filter_map(|x| x.as_str())
                    .collect::<Vec<_>>()
                    .join(" || "),
                _ => "*".to_string(),
            };
            if k == "minecraft" {
                mc_range = Some(range);
            } else if !is_builtin_dep_id(k) {
                required_deps.push((k.clone(), range));
            }
        }
    }
    Some(RawModMeta {
        file_name: file_name.to_string(),
        mod_id,
        name,
        version,
        loader: "fabric".into(),
        provides,
        required_deps,
        mc_range,
    })
}

/// 轻量级解析 Forge `META-INF/mods.toml` 与 NeoForge `META-INF/neoforge.mods.toml`。
fn parse_forge_mods_toml(file_name: &str, text: &str, is_neoforge: bool) -> Vec<RawModMeta> {
    let mut mods: Vec<RawModMeta> = Vec::new();
    // 依赖块：owner_mod_id -> Vec<(dep_id, range, mandatory)>
    let mut deps_by_owner: HashMap<String, Vec<(String, String, bool)>> = HashMap::new();

    #[derive(PartialEq)]
    enum Section {
        None,
        Mod,
        Dep(String),
    }
    let mut section = Section::None;
    let mut cur_mod_id = String::new();
    let mut cur_display_name = String::new();
    let mut cur_version = String::new();

    let mut cur_dep_id = String::new();
    let mut cur_dep_range = String::new();
    let mut cur_dep_mandatory = true;

    let flush_mod = |mods: &mut Vec<RawModMeta>, id: &mut String, name: &mut String, ver: &mut String| {
        if !id.is_empty() {
            mods.push(RawModMeta {
                file_name: file_name.to_string(),
                mod_id: id.clone(),
                name: if name.is_empty() { id.clone() } else { name.clone() },
                version: ver.clone(),
                loader: if is_neoforge { "neoforge".into() } else { "forge".into() },
                provides: Vec::new(),
                required_deps: Vec::new(),
                mc_range: None,
            });
        }
        id.clear();
        name.clear();
        ver.clear();
    };

    let flush_dep = |owner: &str,
                     deps_by_owner: &mut HashMap<String, Vec<(String, String, bool)>>,
                     dep_id: &mut String,
                     range: &mut String,
                     mandatory: &mut bool| {
        if !dep_id.is_empty() {
            deps_by_owner
                .entry(owner.to_string())
                .or_default()
                .push((dep_id.clone(), range.clone(), *mandatory));
        }
        dep_id.clear();
        range.clear();
        *mandatory = true;
    };

    for raw_line in text.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("[[") && line.ends_with("]]") {
            match &section {
                Section::Mod => flush_mod(&mut mods, &mut cur_mod_id, &mut cur_display_name, &mut cur_version),
                Section::Dep(owner) => flush_dep(
                    owner,
                    &mut deps_by_owner,
                    &mut cur_dep_id,
                    &mut cur_dep_range,
                    &mut cur_dep_mandatory,
                ),
                Section::None => {}
            }
            let inner = &line[2..line.len() - 2].trim();
            if *inner == "mods" {
                section = Section::Mod;
            } else if let Some(rest) = inner.strip_prefix("dependencies.") {
                let owner = rest.trim().trim_matches('"').trim_matches('\'').to_string();
                section = Section::Dep(owner);
                cur_dep_mandatory = true;
            } else {
                section = Section::None;
            }
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            match &section {
                Section::Mod => flush_mod(&mut mods, &mut cur_mod_id, &mut cur_display_name, &mut cur_version),
                Section::Dep(owner) => flush_dep(
                    owner,
                    &mut deps_by_owner,
                    &mut cur_dep_id,
                    &mut cur_dep_range,
                    &mut cur_dep_mandatory,
                ),
                Section::None => {}
            }
            section = Section::None;
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim().trim_matches('"').trim_matches('\'').trim();
        match &section {
            Section::Mod => match key {
                "modId" => cur_mod_id = val.to_string(),
                "displayName" => cur_display_name = val.to_string(),
                "version" => cur_version = val.to_string(),
                _ => {}
            },
            Section::Dep(_) => match key {
                "modId" => cur_dep_id = val.to_string(),
                "versionRange" => cur_dep_range = val.to_string(),
                "mandatory" => cur_dep_mandatory = val.eq_ignore_ascii_case("true"),
                "type" => cur_dep_mandatory = val.eq_ignore_ascii_case("required"),
                _ => {}
            },
            Section::None => {}
        }
    }

    match &section {
        Section::Mod => flush_mod(&mut mods, &mut cur_mod_id, &mut cur_display_name, &mut cur_version),
        Section::Dep(owner) => flush_dep(
            owner,
            &mut deps_by_owner,
            &mut cur_dep_id,
            &mut cur_dep_range,
            &mut cur_dep_mandatory,
        ),
        Section::None => {}
    }

    for m in &mut mods {
        if let Some(dlist) = deps_by_owner.get(&m.mod_id) {
            for (dep_id, range, mandatory) in dlist {
                if !*mandatory {
                    continue;
                }
                if dep_id.eq_ignore_ascii_case("minecraft") {
                    m.mc_range = Some(range.clone());
                } else if !is_builtin_dep_id(dep_id) {
                    m.required_deps.push((dep_id.clone(), range.clone()));
                }
            }
        }
    }
    mods
}

/// 粗粒度 MC 主次版本兼容性判定（如 `1.21.1` 对 `>=1.21`, `~1.21`, `[1.21,1.22)`, `1.20.x`）。
/// 宁可不误报也绝不漏报明显跨大版本冲突（如 1.20.1 模组放进 1.21.4 实例）。
pub fn mc_version_matches_range(actual_mc: &str, range: &str) -> bool {
    let actual = parse_mc_tuple(actual_mc);
    let Some((amaj, amin, apatch)) = actual else {
        return true;
    };
    let r = range.trim();
    if r.is_empty() || r == "*" {
        return true;
    }

    // 处理 OR 列表：`1.21 || 1.21.1`
    if r.contains("||") {
        return r
            .split("||")
            .any(|part| mc_version_matches_range(actual_mc, part));
    }

    // Maven 区间语法：`[1.20.1,1.21)`、`[1.21,)`
    if (r.starts_with('[') || r.starts_with('(')) && (r.ends_with(']') || r.ends_with(')')) {
        let inc_lo = r.starts_with('[');
        let inc_hi = r.ends_with(']');
        let inner = &r[1..r.len() - 1];
        if let Some((lo_s, hi_s)) = inner.split_once(',') {
            let lo_ok = if lo_s.trim().is_empty() {
                true
            } else if let Some(lo) = parse_mc_tuple(lo_s.trim()) {
                if inc_lo {
                    (amaj, amin, apatch) >= lo
                } else {
                    (amaj, amin, apatch) > lo
                }
            } else {
                true
            };
            let hi_ok = if hi_s.trim().is_empty() {
                true
            } else if let Some(hi) = parse_mc_tuple(hi_s.trim()) {
                if inc_hi {
                    (amaj, amin, apatch) <= hi
                } else {
                    (amaj, amin, apatch) < hi
                }
            } else {
                true
            };
            return lo_ok && hi_ok;
        } else if let Some(exact) = parse_mc_tuple(inner.trim()) {
            return (amaj, amin, apatch) == exact;
        }
        return true;
    }

    // Fabric 空格分隔 AND 约束：`>=1.20.1 <1.21`
    for tok in r.split_whitespace() {
        let ok = if let Some(rest) = tok.strip_prefix(">=") {
            parse_mc_tuple(rest).map_or(true, |v| (amaj, amin, apatch) >= v)
        } else if let Some(rest) = tok.strip_prefix("<=") {
            parse_mc_tuple(rest).map_or(true, |v| (amaj, amin, apatch) <= v)
        } else if let Some(rest) = tok.strip_prefix('>') {
            parse_mc_tuple(rest).map_or(true, |v| (amaj, amin, apatch) > v)
        } else if let Some(rest) = tok.strip_prefix('<') {
            parse_mc_tuple(rest).map_or(true, |v| (amaj, amin, apatch) < v)
        } else if let Some(rest) = tok.strip_prefix('~') {
            parse_mc_tuple(rest).map_or(true, |(mj, mn, pt)| {
                amaj == mj && amin == mn && apatch >= pt
            })
        } else if let Some(rest) = tok.strip_prefix('^') {
            parse_mc_tuple(rest).map_or(true, |(mj, mn, pt)| {
                amaj == mj && (amin, apatch) >= (mn, pt)
            })
        } else if tok.ends_with(".x") || tok.ends_with(".*") {
            let prefix = tok.trim_end_matches(".x").trim_end_matches(".*");
            parse_mc_tuple(prefix).map_or(true, |(mj, mn, _)| amaj == mj && amin == mn)
        } else {
            let cleaned = tok.trim_start_matches('=');
            parse_mc_tuple(cleaned).map_or(true, |(mj, mn, pt)| {
                // 若只写两段（如 "1.21"），匹配 1.21.*；写三段则精确匹配
                if cleaned.matches('.').count() == 1 {
                    amaj == mj && amin == mn
                } else {
                    (amaj, amin, apatch) == (mj, mn, pt)
                }
            })
        };
        if !ok {
            return false;
        }
    }
    true
}

fn parse_mc_tuple(s: &str) -> Option<(u32, u32, u32)> {
    let core = s
        .trim()
        .split(['-', '+'])
        .next()?
        .trim();
    let mut parts = core.split('.');
    let major: u32 = parts.next()?.parse().ok()?;
    let minor: u32 = parts.next()?.parse().ok()?;
    let patch: u32 = parts
        .next()
        .and_then(|p| p.parse().ok())
        .unwrap_or(0);
    Some((major, minor, patch))
}

/// 扫描 `mods/*.jar` 并执行启动前模组依赖与 MC 版本冲突预检。
pub fn preflight_mods(mods_dir: &Path, mc_version: &str) -> ModPreflightReport {
    let jars = list_enabled_jars(mods_dir);
    let mut raw_mods: Vec<RawModMeta> = Vec::new();

    for jar in &jars {
        let file_name = jar
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_string();
        let Ok(file) = std::fs::File::open(jar) else {
            continue;
        };
        let Ok(mut zip) = zip::ZipArchive::new(std::io::BufReader::new(file)) else {
            continue;
        };

        let mut parsed_any = false;
        if let Ok(mut entry) = zip.by_name("fabric.mod.json") {
            let mut txt = String::new();
            if entry.read_to_string(&mut txt).is_ok() {
                if let Some(m) = parse_fabric_mod_json(&file_name, &txt) {
                    raw_mods.push(m);
                    parsed_any = true;
                }
            }
        }
        if !parsed_any {
            if let Ok(mut entry) = zip.by_name("META-INF/neoforge.mods.toml") {
                let mut txt = String::new();
                if entry.read_to_string(&mut txt).is_ok() {
                    let ms = parse_forge_mods_toml(&file_name, &txt, true);
                    if !ms.is_empty() {
                        raw_mods.extend(ms);
                        parsed_any = true;
                    }
                }
            }
        }
        if !parsed_any {
            if let Ok(mut entry) = zip.by_name("META-INF/mods.toml") {
                let mut txt = String::new();
                if entry.read_to_string(&mut txt).is_ok() {
                    let ms = parse_forge_mods_toml(&file_name, &txt, false);
                    raw_mods.extend(ms);
                }
            }
        }
    }

    let mut installed_ids: HashSet<String> = HashSet::new();
    let mut seen_counts: HashMap<String, usize> = HashMap::new();
    for m in &raw_mods {
        let low = m.mod_id.to_ascii_lowercase();
        *seen_counts.entry(low.clone()).or_insert(0) += 1;
        installed_ids.insert(low.clone());
        // fabric-api 与 fabric 互通别名
        if low == "fabric-api" {
            installed_ids.insert("fabric".into());
        } else if low == "fabric" {
            installed_ids.insert("fabric-api".into());
        }
        for p in &m.provides {
            installed_ids.insert(p.to_ascii_lowercase());
        }
    }

    let mut duplicate_mod_ids: Vec<String> = seen_counts
        .into_iter()
        .filter_map(|(id, c)| if c > 1 { Some(id) } else { None })
        .collect();
    duplicate_mod_ids.sort();

    let mut missing_dependencies = Vec::new();
    let mut version_conflicts = Vec::new();

    for m in &raw_mods {
        for (req_id, range) in &m.required_deps {
            let low_req = req_id.to_ascii_lowercase();
            // 忽略 Fabric API 子模块（如 fabric-resource-loader-v0）在已装 fabric-api 时的误报
            if low_req.starts_with("fabric-") && installed_ids.contains("fabric-api") {
                continue;
            }
            if !installed_ids.contains(&low_req) {
                missing_dependencies.push(MissingModDependency {
                    mod_id: m.mod_id.clone(),
                    mod_name: m.name.clone(),
                    file_name: m.file_name.clone(),
                    required_mod_id: req_id.clone(),
                    version_range: range.clone(),
                });
            }
        }
        if let Some(mc_range) = &m.mc_range {
            if !mc_version.trim().is_empty() && !mc_version_matches_range(mc_version, mc_range) {
                version_conflicts.push(ModMcVersionConflict {
                    mod_id: m.mod_id.clone(),
                    mod_name: m.name.clone(),
                    file_name: m.file_name.clone(),
                    expected_mc: mc_range.clone(),
                    actual_mc: mc_version.to_string(),
                });
            }
        }
    }

    let mods: Vec<ParsedModInfo> = raw_mods
        .into_iter()
        .map(|m| ParsedModInfo {
            file_name: m.file_name,
            mod_id: m.mod_id,
            name: m.name,
            version: m.version,
            loader: m.loader,
        })
        .collect();

    let ok = missing_dependencies.is_empty()
        && version_conflicts.is_empty()
        && duplicate_mod_ids.is_empty();

    ModPreflightReport {
        ok,
        total_jars: jars.len(),
        parsed_mods: mods.len(),
        missing_dependencies,
        version_conflicts,
        duplicate_mod_ids,
        mods,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn make_jar(path: &Path, entry_name: &str, content: &str) {
        let f = std::fs::File::create(path).unwrap();
        let mut z = zip::ZipWriter::new(f);
        let opts: zip::write::SimpleFileOptions = Default::default();
        z.start_file(entry_name, opts).unwrap();
        z.write_all(content.as_bytes()).unwrap();
        z.finish().unwrap();
    }

    #[test]
    fn mc_version_range_matching_works() {
        assert!(mc_version_matches_range("1.21.1", ">=1.21"));
        assert!(mc_version_matches_range("1.21.1", "[1.21,1.22)"));
        assert!(!mc_version_matches_range("1.21.4", "[1.20.1,1.21)"));
        assert!(!mc_version_matches_range("1.21.4", "1.20.x"));
        assert!(mc_version_matches_range("1.20.4", "1.20.x"));
        assert!(mc_version_matches_range("1.21.1", "1.21.0 || 1.21.1"));
        assert!(!mc_version_matches_range("1.21.4", "~1.20.4"));
    }

    #[test]
    fn preflight_detects_missing_fabric_dep_and_mc_conflict() {
        let dir = std::env::temp_dir().join(format!("qz-mod-pf-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        make_jar(
            &dir.join("iris.jar"),
            "fabric.mod.json",
            r#"{
                "id": "iris",
                "name": "Iris Shaders",
                "version": "1.7.0",
                "depends": {
                    "minecraft": "1.20.4",
                    "sodium": ">=0.5.8",
                    "fabricloader": ">=0.15.0"
                }
            }"#,
        );
        make_jar(
            &dir.join("neoforge-mod.jar"),
            "META-INF/neoforge.mods.toml",
            r#"
[[mods]]
modId="create"
displayName="Create"
version="6.0.0"

[[dependencies.create]]
modId="minecraft"
type="required"
versionRange="[1.21.1,1.22)"

[[dependencies.create]]
modId="flywheel"
type="required"
versionRange="[1.0,)"
"#,
        );

        let report = preflight_mods(&dir, "1.21.4");
        assert!(!report.ok);
        assert_eq!(report.total_jars, 2);
        assert_eq!(report.parsed_mods, 2);
        assert_eq!(report.missing_dependencies.len(), 2);
        assert!(report
            .missing_dependencies
            .iter()
            .any(|d| d.mod_id == "iris" && d.required_mod_id == "sodium"));
        assert!(report
            .missing_dependencies
            .iter()
            .any(|d| d.mod_id == "create" && d.required_mod_id == "flywheel"));
        assert_eq!(report.version_conflicts.len(), 1);
        assert_eq!(report.version_conflicts[0].mod_id, "iris");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cf_murmur2_hash_ignores_whitespace_and_is_deterministic() {
        let a = cf_murmur2_hash(b"hello world\r\n\t");
        let b = cf_murmur2_hash(b"helloworld");
        assert_eq!(a, b);
        assert_ne!(a, 0);
    }

    #[test]
    fn preflight_detects_duplicate_ids_and_forge_mods_toml_conflict() {
        let dir = std::env::temp_dir().join(format!("qz-mod-pf-dup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let toml_v1 = r#"
[[mods]]
modId="jei"
displayName="JEI"
version="15.0.0"

[[dependencies.jei]]
modId="minecraft"
mandatory=true
versionRange="[1.20.1,1.20.2)"
"#;
        make_jar(&dir.join("jei-a.jar"), "META-INF/mods.toml", toml_v1);
        make_jar(&dir.join("jei-b.jar"), "META-INF/mods.toml", toml_v1);

        let report = preflight_mods(&dir, "1.21.4");
        assert!(!report.ok);
        assert!(report.duplicate_mod_ids.contains(&"jei".to_string()));
        assert!(!report.version_conflicts.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
