//! 通用纯 Rust Forge / NeoForge 安装器引擎（免 JVM / 免 JIT 预解包与注入）。
//!
//! 能力边界（诚实声明）：
//! - **100% 纯 Rust / 免 JVM** 完成：
//!   1. 解析官方 `installer.jar`（ZIP）内的 `install_profile.json` 与 `version.json`
//!      （同时兼容现代 `spec: 1` Forge 1.13+ / NeoForge，以及旧版 Forge 1.7.10–1.12.2）；
//!   2. 将 `maven/` 内嵌依赖与 `data/` 载荷（`client.lzma`、`binpatch` 等）直接解包落位；
//!   3. 直接写入 `versions/<id>/<id>.json`，并汇总 `version.json` 与 `install_profile.json`
//!      两处所有需要下载的 Maven 库（支持镜像回退）；
//!   4. 对旧版 Forge（1.7.10–1.12.2）：内嵌 universal jar 直接落位，**全程零 Java**；
//!   5. 对现代 Forge / NeoForge：校验 `processors[].outputs` 的 SHA-1 缓存 —— 若产物已存在
//!      且哈希一致则跳过 Java processor；仅对缺失或未匹配的字节码转换处理器（如
//!      `binarypatcher` / `AutoRenamingTool` / `installertools`）返回结构化 `ProcessorPlan`，
//!      便于上层按需调用处理器或明确告知缺少哪一步。

use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Maven 坐标（`group:artifact:version[:classifier][@ext]`）转相对路径。
pub fn maven_coord_to_path(coord: &str) -> Result<String> {
    let (base, ext) = match coord.split_once('@') {
        Some((b, e)) => (b, e),
        None => (coord, "jar"),
    };
    let parts: Vec<&str> = base.split(':').collect();
    if parts.len() < 3 {
        return Err(Error::Other(format!("无效的 Maven 坐标：{coord}")));
    }
    let group_path = parts[0].replace('.', "/");
    let artifact = parts[1];
    let version = parts[2];
    let classifier = parts.get(3).copied();
    let filename = match classifier {
        Some(c) if !c.is_empty() => format!("{artifact}-{version}-{c}.{ext}"),
        _ => format!("{artifact}-{version}.{ext}"),
    };
    Ok(format!("{group_path}/{artifact}/{version}/{filename}"))
}

/// 现代 Forge 1.13+ / NeoForge `install_profile.json`（spec: 1）。
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModernInstallProfile {
    #[serde(default)]
    pub spec: u32,
    #[serde(default)]
    pub profile: String,
    pub version: String,
    #[serde(default)]
    pub minecraft: String,
    #[serde(default)]
    pub json: String,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub data: BTreeMap<String, DataEntry>,
    #[serde(default)]
    pub processors: Vec<ProcessorEntry>,
    #[serde(default)]
    pub libraries: Vec<ProfileLibrary>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct DataEntry {
    pub client: String,
    #[serde(default)]
    pub server: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ProcessorEntry {
    #[serde(default)]
    pub sides: Vec<String>,
    pub jar: String,
    #[serde(default)]
    pub classpath: Vec<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub outputs: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ProfileLibrary {
    pub name: String,
    #[serde(default)]
    pub downloads: Option<ProfileLibraryDownloads>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ProfileLibraryDownloads {
    pub artifact: Option<ProfileArtifact>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ProfileArtifact {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub sha1: String,
    #[serde(default)]
    pub size: u64,
}

/// 旧版 Forge（1.7.10–1.12.2）`install_profile.json`。
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyInstallProfile {
    pub install: LegacyInstallMeta,
    pub version_info: serde_json::Value,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyInstallMeta {
    pub target: String,
    pub path: String,
    #[serde(default)]
    pub file_path: String,
    #[serde(default)]
    pub minecraft: String,
}

/// 解析后的统一安装器计划。
#[derive(Debug, Clone)]
pub enum InstallerKind {
    Legacy {
        profile: LegacyInstallProfile,
    },
    Modern {
        profile: ModernInstallProfile,
        version_json: String,
    },
}

/// 单个待下载库任务（来源合并自 `version.json` 与 `install_profile.json`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequiredLibrary {
    pub coord: String,
    pub rel_path: String,
    pub url: Option<String>,
    pub sha1: Option<String>,
}

/// 需要 JVM 执行的客户端 processor 描述（用于免 JIT 缓存跳过后的精确兜底）。
#[derive(Debug, Clone)]
pub struct PendingProcessor {
    pub jar: String,
    pub classpath: Vec<String>,
    pub args: Vec<String>,
    pub outputs: BTreeMap<String, String>,
    pub all_outputs_verified: bool,
}

/// 纯 Rust 解包阶段的输出报告。
#[derive(Debug, Clone)]
pub struct UnpackReport {
    pub version_id: String,
    pub is_legacy: bool,
    pub extracted_maven_files: usize,
    pub extracted_data_files: usize,
    pub required_libraries: Vec<RequiredLibrary>,
    pub pending_processors: Vec<PendingProcessor>,
}

/// 解析 `installer.jar`（内存字节）为统一 `InstallerKind`。
pub fn inspect_installer_zip(zip_bytes: &[u8]) -> Result<InstallerKind> {
    let cursor = std::io::Cursor::new(zip_bytes);
    let mut archive = zip::ZipArchive::new(cursor)
        .map_err(|e| Error::Other(format!("installer.jar 不是有效 ZIP：{e}")))?;

    let profile_text = read_zip_text(&mut archive, "install_profile.json")?;
    let raw: serde_json::Value = serde_json::from_str(&profile_text)?;

    // 旧版 1.7.10–1.12.2 同时含 `install` 与 `versionInfo`。
    if raw.get("install").is_some() && raw.get("versionInfo").is_some() {
        let profile: LegacyInstallProfile = serde_json::from_value(raw)?;
        return Ok(InstallerKind::Legacy { profile });
    }

    let profile: ModernInstallProfile = serde_json::from_value(raw)?;
    let json_name = profile.json.trim_start_matches('/');
    let version_json = if !json_name.is_empty() {
        read_zip_text(&mut archive, json_name)?
    } else {
        read_zip_text(&mut archive, "version.json")?
    };
    Ok(InstallerKind::Modern {
        profile,
        version_json,
    })
}

/// 免 JVM 执行安装器解包：写出 `versions/<id>/<id>.json`、解包 `maven/` 与 `data/`、
/// 并生成缺失库清单与（现代版）SHA-1 校验后的 `pending_processors`。
pub fn unpack_installer_without_jvm(
    zip_bytes: &[u8],
    mc_dir: &Path,
) -> Result<UnpackReport> {
    let kind = inspect_installer_zip(zip_bytes)?;
    let cursor = std::io::Cursor::new(zip_bytes);
    let mut archive = zip::ZipArchive::new(cursor)
        .map_err(|e| Error::Other(format!("installer.jar 打开失败：{e}")))?;

    let libs_dir = mc_dir.join("libraries");
    let versions_dir = mc_dir.join("versions");
    std::fs::create_dir_all(&libs_dir)?;
    std::fs::create_dir_all(&versions_dir)?;

    match kind {
        InstallerKind::Legacy { mut profile } => {
            let vid = profile.install.target.clone();
            let vdir = versions_dir.join(&vid);
            std::fs::create_dir_all(&vdir)?;

            // 旧版 Forge（如 1.5.2-Forge7.8.1.738 / 1.6.4 / 1.7.2）的 versionInfo 常不带
            // inheritsFrom 与 jar 字段：官方 ClientInstall.java 会把基版本 <mc>.jar 复制为
            // <vid>.jar，并在缺失时沿用基版本的 assetIndex/assets。否则 is_version_playable
            // 因找不到 <vid>.jar 判为不可启动，导致启动回退到原版。
            let base_mc = profile.install.minecraft.trim().to_string();
            let has_inherits = profile
                .version_info
                .get("inheritsFrom")
                .and_then(|v| v.as_str())
                .map(|s| !s.is_empty())
                .unwrap_or(false);
            if !base_mc.is_empty() && !has_inherits {
                let base_jar = versions_dir.join(&base_mc).join(format!("{base_mc}.jar"));
                let target_jar = vdir.join(format!("{vid}.jar"));
                if base_jar.is_file() && !target_jar.is_file() {
                    let _ = std::fs::copy(&base_jar, &target_jar);
                }
                if let Some(obj) = profile.version_info.as_object_mut() {
                    if !obj.contains_key("jar") {
                        obj.insert("jar".to_string(), serde_json::Value::String(base_mc.clone()));
                    }
                    // 若旧版 Forge JSON 缺 assetIndex/assets，从基版本 JSON 继承以保音效与资源完整
                    if !obj.contains_key("assetIndex") || !obj.contains_key("assets") {
                        let base_json_path = versions_dir.join(&base_mc).join(format!("{base_mc}.json"));
                        if let Ok(base_text) = std::fs::read_to_string(&base_json_path) {
                            if let Ok(base_val) = serde_json::from_str::<serde_json::Value>(&base_text) {
                                if !obj.contains_key("assetIndex") {
                                    if let Some(ai) = base_val.get("assetIndex") {
                                        obj.insert("assetIndex".to_string(), ai.clone());
                                    }
                                }
                                if !obj.contains_key("assets") {
                                    if let Some(a) = base_val.get("assets") {
                                        obj.insert("assets".to_string(), a.clone());
                                    }
                                }
                            }
                        }
                    }
                }
            }

            let vjson = serde_json::to_string_pretty(&profile.version_info)?;
            std::fs::write(vdir.join(format!("{vid}.json")), vjson)?;

            // 旧版 Forge universal jar 直接内嵌在 installer 根路径 `file_path`
            let mut extracted_maven_files = 0usize;
            if !profile.install.file_path.is_empty() {
                if let Ok(rel) = maven_coord_to_path(&profile.install.path) {
                    if let Ok(bytes) = read_zip_bytes(&mut archive, &profile.install.file_path) {
                        let dest = libs_dir.join(&rel);
                        if let Some(parent) = dest.parent() {
                            std::fs::create_dir_all(parent)?;
                        }
                        std::fs::write(dest, bytes)?;
                        extracted_maven_files += 1;
                    }
                }
            }

            let required_libraries = collect_libraries_from_version_json(&profile.version_info);
            Ok(UnpackReport {
                version_id: vid,
                is_legacy: true,
                extracted_maven_files,
                extracted_data_files: 0,
                required_libraries,
                pending_processors: Vec::new(),
            })
        }
        InstallerKind::Modern {
            profile,
            version_json,
        } => {
            let vid = profile.version.clone();
            let vdir = versions_dir.join(&vid);
            std::fs::create_dir_all(&vdir)?;
            std::fs::write(vdir.join(format!("{vid}.json")), &version_json)?;

            let data_out_dir = vdir.join("installer-data");
            let mut extracted_maven_files = 0usize;
            let mut extracted_data_files = 0usize;
            for i in 0..archive.len() {
                let Ok(mut entry) = archive.by_index(i) else {
                    continue;
                };
                if entry.is_dir() {
                    continue;
                }
                let name = entry.name().to_string();
                if let Some(rel) = name.strip_prefix("maven/") {
                    let dest = libs_dir.join(rel);
                    if let Some(parent) = dest.parent() {
                        std::fs::create_dir_all(parent)?;
                    }
                    let mut buf = Vec::new();
                    entry.read_to_end(&mut buf)?;
                    std::fs::write(dest, buf)?;
                    extracted_maven_files += 1;
                } else if let Some(rel) = name.strip_prefix("data/") {
                    let dest = data_out_dir.join(rel);
                    if let Some(parent) = dest.parent() {
                        std::fs::create_dir_all(parent)?;
                    }
                    let mut buf = Vec::new();
                    entry.read_to_end(&mut buf)?;
                    std::fs::write(dest, buf)?;
                    extracted_data_files += 1;
                }
            }

            let mut required_libraries = Vec::new();
            let mut seen = std::collections::BTreeSet::new();
            if let Ok(vjson_val) = serde_json::from_str::<serde_json::Value>(&version_json) {
                for lib in collect_libraries_from_version_json(&vjson_val) {
                    if seen.insert(lib.rel_path.clone()) {
                        required_libraries.push(lib);
                    }
                }
            }
            for lib in &profile.libraries {
                let Ok(rel) = maven_coord_to_path(&lib.name) else {
                    continue;
                };
                if !seen.insert(rel.clone()) {
                    continue;
                }
                let art = lib.downloads.as_ref().and_then(|d| d.artifact.as_ref());
                required_libraries.push(RequiredLibrary {
                    coord: lib.name.clone(),
                    rel_path: art
                        .filter(|a| !a.path.is_empty())
                        .map(|a| a.path.clone())
                        .unwrap_or(rel),
                    url: art.filter(|a| !a.url.is_empty()).map(|a| a.url.clone()),
                    sha1: art.filter(|a| !a.sha1.is_empty()).map(|a| a.sha1.clone()),
                });
            }

            // 构建客户端处理器计划，并对 outputs 做 SHA-1 缓存命中检测
            let mut pending_processors = Vec::new();
            for proc in &profile.processors {
                if !proc.sides.is_empty() && !proc.sides.iter().any(|s| s == "client") {
                    continue;
                }
                let all_outputs_verified = !proc.outputs.is_empty()
                    && proc.outputs.iter().all(|(out_key, sha_expr)| {
                        let Some(out_path) =
                            resolve_data_token(out_key, &profile, &libs_dir, &data_out_dir)
                        else {
                            return false;
                        };
                        let expected = sha_expr.trim_matches('\'');
                        let Some(expected_sha) = (if expected.starts_with('{') {
                            profile
                                .data
                                .get(expected.trim_matches(|c| c == '{' || c == '}'))
                                .map(|d| d.client.trim_matches('\'').to_string())
                        } else {
                            Some(expected.to_string())
                        }) else {
                            return false;
                        };
                        file_sha1_hex(&out_path)
                            .map(|h| h.eq_ignore_ascii_case(&expected_sha))
                            .unwrap_or(false)
                    });
                pending_processors.push(PendingProcessor {
                    jar: proc.jar.clone(),
                    classpath: proc.classpath.clone(),
                    args: proc.args.clone(),
                    outputs: proc.outputs.clone(),
                    all_outputs_verified,
                });
            }

            Ok(UnpackReport {
                version_id: vid,
                is_legacy: false,
                extracted_maven_files,
                extracted_data_files,
                required_libraries,
                pending_processors,
            })
        }
    }
}

fn collect_libraries_from_version_json(vjson: &serde_json::Value) -> Vec<RequiredLibrary> {
    let mut out = Vec::new();
    let Some(libs) = vjson.get("libraries").and_then(|v| v.as_array()) else {
        return out;
    };
    for lib in libs {
        if lib.get("clientreq").and_then(|v| v.as_bool()) == Some(false) {
            continue;
        }
        let Some(name) = lib.get("name").and_then(|v| v.as_str()) else {
            continue;
        };
        let art = lib.get("downloads").and_then(|d| d.get("artifact"));
        let rel_path = art
            .and_then(|a| a.get("path"))
            .and_then(|p| p.as_str())
            .filter(|s| !s.is_empty())
            .map(String::from)
            .or_else(|| maven_coord_to_path(name).ok());
        let Some(rel_path) = rel_path else {
            continue;
        };
        let url = art
            .and_then(|a| a.get("url"))
            .and_then(|u| u.as_str())
            .filter(|s| !s.is_empty())
            .map(String::from);
        let sha1 = art
            .and_then(|a| a.get("sha1"))
            .and_then(|s| s.as_str())
            .filter(|s| !s.is_empty())
            .map(String::from);
        out.push(RequiredLibrary {
            coord: name.to_string(),
            rel_path,
            url,
            sha1,
        });
    }
    out
}

fn resolve_data_token(
    token: &str,
    profile: &ModernInstallProfile,
    libs_dir: &Path,
    data_dir: &Path,
) -> Option<PathBuf> {
    let inner = if token.starts_with('{') && token.ends_with('}') {
        let key = &token[1..token.len() - 1];
        profile.data.get(key)?.client.as_str()
    } else {
        token
    };
    if inner.starts_with('[') && inner.ends_with(']') {
        let rel = maven_coord_to_path(&inner[1..inner.len() - 1]).ok()?;
        Some(libs_dir.join(rel))
    } else if inner.starts_with('/') {
        let trimmed = inner.trim_start_matches('/').strip_prefix("data/").unwrap_or(inner.trim_start_matches('/'));
        Some(data_dir.join(trimmed))
    } else {
        None
    }
}

fn file_sha1_hex(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let digest = Sha1::digest(&bytes);
    Some(format!("{digest:x}"))
}

fn read_zip_text(archive: &mut zip::ZipArchive<std::io::Cursor<&[u8]>>, name: &str) -> Result<String> {
    let bytes = read_zip_bytes(archive, name)?;
    String::from_utf8(bytes).map_err(|e| Error::Other(format!("ZIP 条目 {name} 非 UTF-8：{e}")))
}

fn read_zip_bytes(archive: &mut zip::ZipArchive<std::io::Cursor<&[u8]>>, name: &str) -> Result<Vec<u8>> {
    let mut file = archive
        .by_name(name)
        .map_err(|e| Error::Other(format!("installer.jar 缺少 {name}：{e}")))?;
    let mut buf = Vec::new();
    file.read_to_end(&mut buf)?;
    Ok(buf)
}

/// MC 1.5.2 Legacy Forge 启动时 FML 依赖的反混淆数据包。
/// 官方 `http://files.minecraftforge.net/fmllibs/deobfuscation_data_1.5.2.zip` 已失效（404），
/// 在启动前从可用镜像预下载并按 SHA-1 校验落盘至 `<game_dir>/lib/`。
pub const FML_1_5_2_DEOBF_FILE: &str = "deobfuscation_data_1.5.2.zip";
pub const FML_1_5_2_DEOBF_SHA1: &str = "446e55cd986582c70fcf12cb27bc00114c5adfd9";
pub const FML_1_5_2_DEOBF_MIRRORS: &[&str] = &[
    "https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/download/runtime-assets/deobfuscation_data_1.5.2.zip",
    "https://files.prismlauncher.org/fmllibs/deobfuscation_data_1.5.2.zip",
    "https://files.multimc.org/fmllibs/deobfuscation_data_1.5.2.zip",
];

/// 判断版本 ID 是否为需要 `deobfuscation_data_1.5.2.zip` 的 Legacy Forge 1.5.2。
pub fn is_legacy_forge_1_5_2(version_id: &str) -> bool {
    let lower = version_id.to_ascii_lowercase();
    lower.contains("1.5.2") && (lower.contains("forge") || lower.contains("fml"))
}

/// 确保 `<game_dir>/lib/deobfuscation_data_1.5.2.zip` 存在且 SHA-1 匹配。
/// 返回 `Ok(true)` 表示本次已下载修复，`Ok(false)` 表示原本已就绪。
pub async fn ensure_legacy_fml_1_5_2_deobf(
    game_dir: &Path,
    client: &reqwest::Client,
) -> Result<bool> {
    let lib_dir = game_dir.join("lib");
    let dest = lib_dir.join(FML_1_5_2_DEOBF_FILE);
    if file_sha1_hex(&dest)
        .map(|h| h.eq_ignore_ascii_case(FML_1_5_2_DEOBF_SHA1))
        .unwrap_or(false)
    {
        return Ok(false);
    }

    std::fs::create_dir_all(&lib_dir)?;
    let mut last_err = String::new();
    for url in FML_1_5_2_DEOBF_MIRRORS {
        let bytes = match crate::mirror::get_bytes(client, url).await {
            Ok(b) => b,
            Err(e) => {
                last_err = format!("{url}: {e}");
                continue;
            }
        };
        let actual = format!("{:x}", Sha1::digest(&bytes));
        if !actual.eq_ignore_ascii_case(FML_1_5_2_DEOBF_SHA1) {
            last_err = format!(
                "{url}: SHA-1 不匹配（实得 {actual}，期望 {FML_1_5_2_DEOBF_SHA1}）"
            );
            continue;
        }
        let tmp = lib_dir.join(format!(".{FML_1_5_2_DEOBF_FILE}.tmp"));
        std::fs::write(&tmp, &bytes)?;
        std::fs::rename(&tmp, &dest)?;
        return Ok(true);
    }

    Err(Error::Other(format!(
        "无法下载 {FML_1_5_2_DEOBF_FILE}：{last_err}"
    )))
}

/// 将已校验的 `deobfuscation_data_1.5.2.zip` 同步到 pre-1.6 `Minecraft.getAppDir("minecraft")`
/// 实际读取的候选目录（MC 1.5.2 不解析 `--gameDir`，只按 `user.home` 拼接）：
/// - macOS/iOS (`os.name = Mac OS X`): `<home>/Library/Application Support/minecraft/lib/`
/// - Linux/Android: `<home>/.minecraft/lib/`
pub fn sync_legacy_fml_1_5_2_deobf_to_app_dirs(game_dir: &Path, homes: &[PathBuf]) -> Vec<PathBuf> {
    let src = game_dir.join("lib").join(FML_1_5_2_DEOBF_FILE);
    if !file_sha1_hex(&src)
        .map(|h| h.eq_ignore_ascii_case(FML_1_5_2_DEOBF_SHA1))
        .unwrap_or(false)
    {
        return Vec::new();
    }
    let mut synced = Vec::new();
    for home in homes {
        for sub in [
            "Library/Application Support/minecraft/lib",
            ".minecraft/lib",
        ] {
            let dst_dir = home.join(sub);
            let dst = dst_dir.join(FML_1_5_2_DEOBF_FILE);
            let already_ok = file_sha1_hex(&dst)
                .map(|h| h.eq_ignore_ascii_case(FML_1_5_2_DEOBF_SHA1))
                .unwrap_or(false);
            if already_ok {
                synced.push(dst);
                continue;
            }
            if std::fs::create_dir_all(&dst_dir).is_ok() && std::fs::copy(&src, &dst).is_ok() {
                synced.push(dst);
            }
        }
    }
    synced
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    #[test]
    fn converts_maven_coordinates_to_paths() {
        assert_eq!(
            maven_coord_to_path("net.neoforged:neoforge:21.4.47:universal").unwrap(),
            "net/neoforged/neoforge/21.4.47/neoforge-21.4.47-universal.jar"
        );
        assert_eq!(
            maven_coord_to_path("net.minecraftforge:forge:1.20.1-47.2.0:clientdata@lzma").unwrap(),
            "net/minecraftforge/forge/1.20.1-47.2.0/forge-1.20.1-47.2.0-clientdata.lzma"
        );
    }

    #[test]
    fn unpacks_modern_neoforge_profile_without_jvm() {
        let mut buf = Vec::new();
        {
            let mut z = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let opts = SimpleFileOptions::default();
            z.start_file("install_profile.json", opts).unwrap();
            z.write_all(
                br#"{
                  "spec": 1,
                  "profile": "neoforge",
                  "version": "neoforge-26.4.1.0-beta",
                  "minecraft": "26.4",
                  "json": "/version.json",
                  "data": {
                    "BINPATCH": { "client": "/data/client.lzma", "server": "/data/server.lzma" }
                  },
                  "processors": [
                    {
                      "sides": ["client"],
                      "jar": "net.neoforged.installertools:installertools:2.1.0",
                      "classpath": [],
                      "args": ["--task", "MCP_DATA"],
                      "outputs": {}
                    },
                    {
                      "sides": ["server"],
                      "jar": "server-only:tool:1.0",
                      "classpath": [],
                      "args": [],
                      "outputs": {}
                    }
                  ],
                  "libraries": [
                    { "name": "net.neoforged.installertools:installertools:2.1.0" }
                  ]
                }"#,
            )
            .unwrap();
            z.start_file("version.json", opts).unwrap();
            z.write_all(
                br#"{
                  "id": "neoforge-26.4.1.0-beta",
                  "inheritsFrom": "26.4",
                  "mainClass": "cpw.mods.bootstraplauncher.BootstrapLauncher",
                  "libraries": [
                    { "name": "cpw.mods:bootstraplauncher:2.0.2" }
                  ]
                }"#,
            )
            .unwrap();
            z.start_file("maven/cpw/mods/bootstraplauncher/2.0.2/bootstraplauncher-2.0.2.jar", opts)
                .unwrap();
            z.write_all(b"fake-jar").unwrap();
            z.start_file("data/client.lzma", opts).unwrap();
            z.write_all(b"fake-lzma").unwrap();
            z.finish().unwrap();
        }

        let tmp = std::env::temp_dir().join(format!("qz-forge-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let report = unpack_installer_without_jvm(&buf, &tmp).unwrap();
        assert_eq!(report.version_id, "neoforge-26.4.1.0-beta");
        assert!(!report.is_legacy);
        assert_eq!(report.extracted_maven_files, 1);
        assert_eq!(report.extracted_data_files, 1);
        assert_eq!(report.required_libraries.len(), 2);
        assert_eq!(report.pending_processors.len(), 1); // server-only processor filtered out
        assert!(tmp
            .join("versions/neoforge-26.4.1.0-beta/neoforge-26.4.1.0-beta.json")
            .is_file());
        assert!(tmp
            .join("versions/neoforge-26.4.1.0-beta/installer-data/client.lzma")
            .is_file());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn unpacks_legacy_forge_profile_without_jvm() {
        let mut buf = Vec::new();
        {
            let mut z = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let opts = SimpleFileOptions::default();
            z.start_file("install_profile.json", opts).unwrap();
            z.write_all(
                br#"{
                  "install": {
                    "target": "1.12.2-forge-14.23.5.2847",
                    "path": "net.minecraftforge:forge:1.12.2-14.23.5.2847",
                    "filePath": "forge-1.12.2-14.23.5.2847-universal.jar",
                    "minecraft": "1.12.2"
                  },
                  "versionInfo": {
                    "id": "1.12.2-forge-14.23.5.2847",
                    "inheritsFrom": "1.12.2",
                    "libraries": [{ "name": "net.minecraft:launchwrapper:1.12" }]
                  }
                }"#,
            )
            .unwrap();
            z.start_file("forge-1.12.2-14.23.5.2847-universal.jar", opts)
                .unwrap();
            z.write_all(b"universal-jar").unwrap();
            z.finish().unwrap();
        }

        let tmp = std::env::temp_dir().join(format!("qz-legacy-forge-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let report = unpack_installer_without_jvm(&buf, &tmp).unwrap();
        assert!(report.is_legacy);
        assert_eq!(report.extracted_maven_files, 1);
        assert!(report.pending_processors.is_empty());
        assert!(tmp
            .join("libraries/net/minecraftforge/forge/1.12.2-14.23.5.2847/forge-1.12.2-14.23.5.2847.jar")
            .is_file());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn detects_legacy_forge_1_5_2_version_ids() {
        assert!(is_legacy_forge_1_5_2("1.5.2-Forge7.8.1.738"));
        assert!(is_legacy_forge_1_5_2("1.5.2-forge-7.8.1.737"));
        assert!(is_legacy_forge_1_5_2("1.5.2-fml"));
        assert!(!is_legacy_forge_1_5_2("1.5.2"));
        assert!(!is_legacy_forge_1_5_2("1.12.2-forge-14.23.5.2847"));
        assert!(!is_legacy_forge_1_5_2("26.3"));
    }
}
