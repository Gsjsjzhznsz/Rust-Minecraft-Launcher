//! 整合包格式识别与统一安装计划（参照实现 `game/download/modpack/install/ModpackImporter.kt`
//! + `game/download/modpack/platform/PackPlatform.kt` 1:1 架构）。
//!
//! 四格式识别（与 参照实现 支持矩阵一致）：
//! - [`PackFormat::Modrinth`] —— `modrinth.index.json`（.mrpack 标准格式）
//! - [`PackFormat::CurseForge`] —— `manifest.json`（projectID/fileID 清单）
//! - [`PackFormat::MultiMc`] —— `instance.cfg` + `mmc-pack.json`
//! - [`PackFormat::Mcbbs`] —— `mcbbs.packmeta` / `pack.mcmeta` 带 addons
//!
//! 安装能力分层：
//! - Modrinth：全量安装（索引文件下载 + overrides，已有管线）
//! - MultiMc / MCBBS：纯 overrides 解压即可完整安装（无远程文件依赖）
//! - CurseForge：overrides 可装；文件清单需 CurseForge API/MCIM 镜像解析
//!   （参照实现 走 mcimirror.top；本项目接入排期中，失败信息给出明确缺口）

use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::Path;

/// 整合包格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PackFormat {
    Modrinth,
    CurseForge,
    MultiMc,
    Mcbbs,
}

impl PackFormat {
    pub fn label(self) -> &'static str {
        match self {
            PackFormat::Modrinth => "Modrinth (.mrpack)",
            PackFormat::CurseForge => "CurseForge (manifest.json)",
            PackFormat::MultiMc => "MultiMC (instance.cfg)",
            PackFormat::Mcbbs => "MCBBS (mcbbs.packmeta)",
        }
    }
}

/// 识别出的整合包元信息（建实例用）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackMeta {
    pub format: PackFormat,
    pub name: String,
    pub mc_version: String,
    /// ("fabric", "0.15.11") / ("forge", "47.2.0") / ("quilt", ...) / ("neoforge", ...)
    pub loader: Option<(String, String)>,
    /// CurseForge 清单里待解析的文件数（projectID/fileID 对）。
    pub remote_files: u64,
}

/// zip 内文本文件读取（不存在返回 None）。
fn read_zip_entry<R: Read + std::io::Seek>(
    zip: &mut zip::ZipArchive<R>,
    name: &str,
) -> Option<String> {
    let mut entry = zip.by_name(name).ok()?;
    let mut text = String::new();
    entry.read_to_string(&mut text).ok()?;
    Some(text)
}

/// MultiMC mmc-pack.json 组件模型（最小字段）。
#[derive(Debug, Deserialize)]
struct MmcPack {
    #[serde(default)]
    components: Vec<MmcComponent>,
}

#[derive(Debug, Deserialize)]
struct MmcComponent {
    uid: String,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    #[allow(dead_code)]
    important: Option<bool>,
}

/// MCBBS packmeta addons 模型。
#[derive(Debug, Deserialize)]
struct McbbsMeta {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    #[allow(dead_code)]
    version: Option<String>,
    #[serde(default)]
    addons: Vec<McbbsAddon>,
}

#[derive(Debug, Deserialize)]
struct McbbsAddon {
    id: String,
    #[serde(default)]
    version: Option<String>,
}

/// CurseForge manifest.json（最小字段；字段名与 manifest 实际 camelCase 对齐）。
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfManifest {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    minecraft: Option<CfMinecraft>,
    #[serde(default)]
    files: Vec<CfFileRef>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfMinecraft {
    #[serde(default)]
    version: Option<String>,
    #[serde(default, rename = "modLoaders")]
    modloaders: Vec<CfModloader>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfModloader {
    id: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfFileRef {
    #[serde(default)]
    #[allow(dead_code)]
    project_id: u64,
    #[serde(default)]
    #[allow(dead_code)]
    file_id: u64,
}

/// 识别整合包格式并解析元信息（参照实现 ModpackImporter 的 format-probe 步骤 1:1）。
pub fn detect_format(mrpack_path: &Path) -> Result<PackMeta> {
    let file = std::fs::File::open(mrpack_path)?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file))?;

    // ① Modrinth：modrinth.index.json
    if let Some(text) = read_zip_entry(&mut zip, "modrinth.index.json") {
        let index: crate::modkit::mrpack::MrpackIndex = serde_json::from_str(&text)
            .map_err(|e| Error::Other(format!("modrinth.index.json 解析失败：{e}")))?;
        if index.game != "minecraft" {
            return Err(Error::Other(format!("不支持的整合包游戏：{}", index.game)));
        }
        let loader = index
            .dependencies
            .get("fabric-loader")
            .map(|v| ("fabric".to_string(), v.clone()))
            .or_else(|| {
                index
                    .dependencies
                    .get("quilt-loader")
                    .map(|v| ("quilt".to_string(), v.clone()))
            })
            .or_else(|| {
                index
                    .dependencies
                    .get("forge")
                    .map(|v| ("forge".to_string(), v.clone()))
            })
            .or_else(|| {
                index
                    .dependencies
                    .get("neoforge")
                    .map(|v| ("neoforge".to_string(), v.clone()))
            });
        return Ok(PackMeta {
            format: PackFormat::Modrinth,
            name: index.name,
            mc_version: index
                .dependencies
                .get("minecraft")
                .cloned()
                .ok_or_else(|| Error::Other("整合包缺少 minecraft 版本依赖".into()))?,
            loader,
            remote_files: 0,
        });
    }

    // ② CurseForge：manifest.json
    if let Some(text) = read_zip_entry(&mut zip, "manifest.json") {
        let m: CfManifest = serde_json::from_str(&text)
            .map_err(|e| Error::Other(format!("manifest.json 解析失败：{e}")))?;
        let mc_ref = m.minecraft.as_ref();
        let mc = mc_ref
            .and_then(|x| x.version.clone())
            .ok_or_else(|| Error::Other("manifest.json 缺少 minecraft.version".into()))?;
        let loader = mc_ref
            .map(|x| x.modloaders.clone())
            .unwrap_or_default()
            .into_iter()
            .find_map(|ml| parse_cf_modloader(&ml.id));
        return Ok(PackMeta {
            format: PackFormat::CurseForge,
            name: m.name.unwrap_or_else(|| "CurseForge 整合包".into()),
            mc_version: mc,
            loader,
            remote_files: m.files.len() as u64,
        });
    }

    // ③ MultiMC：instance.cfg + mmc-pack.json
    if read_zip_entry(&mut zip, "instance.cfg").is_some() {
        let mut name = "MultiMC 整合包".to_string();
        if let Some(cfg) = read_zip_entry(&mut zip, "instance.cfg") {
            for line in cfg.lines() {
                if let Some(rest) = line.strip_prefix("name=") {
                    name = rest.trim().to_string();
                }
            }
        }
        let mut mc_version = String::new();
        let mut loader = None;
        if let Some(text) = read_zip_entry(&mut zip, "mmc-pack.json") {
            let pack: MmcPack = serde_json::from_str(&text)
                .map_err(|e| Error::Other(format!("mmc-pack.json 解析失败：{e}")))?;
            for c in &pack.components {
                match c.uid.as_str() {
                    "net.minecraft" => mc_version = c.version.clone().unwrap_or_default(),
                    "net.fabricmc.fabric-loader" => {
                        loader = Some(("fabric".into(), c.version.clone().unwrap_or_default()))
                    }
                    "org.quiltmc.quilt-loader" => {
                        loader = Some(("quilt".into(), c.version.clone().unwrap_or_default()))
                    }
                    "net.minecraftforge" => {
                        loader = Some(("forge".into(), c.version.clone().unwrap_or_default()))
                    }
                    "net.neoforged" => {
                        loader = Some(("neoforge".into(), c.version.clone().unwrap_or_default()))
                    }
                    _ => {}
                }
            }
        }
        if mc_version.is_empty() {
            return Err(Error::Other("mmc-pack.json 缺少 net.minecraft 组件".into()));
        }
        return Ok(PackMeta {
            format: PackFormat::MultiMc,
            name,
            mc_version,
            loader,
            remote_files: 0,
        });
    }

    // ④ MCBBS：mcbbs.packmeta 或带 addons 的 pack.mcmeta
    for probe in ["mcbbs.packmeta", "pack.mcmeta"] {
        if let Some(text) = read_zip_entry(&mut zip, probe) {
            if let Ok(meta) = serde_json::from_str::<McbbsMeta>(&text) {
                if !meta.addons.is_empty() {
                    let mc = meta
                        .addons
                        .iter()
                        .find(|a| a.id == "game" || a.id == "minecraft")
                        .and_then(|a| a.version.clone())
                        .ok_or_else(|| Error::Other(format!("{probe} 缺少 game addon 版本")))?;
                    let loader = meta.addons.iter().find_map(|a| match a.id.as_str() {
                        "fabric" => Some(("fabric".into(), a.version.clone().unwrap_or_default())),
                        "forge" => Some(("forge".into(), a.version.clone().unwrap_or_default())),
                        "quilt" => Some(("quilt".into(), a.version.clone().unwrap_or_default())),
                        "neoforge" => {
                            Some(("neoforge".into(), a.version.clone().unwrap_or_default()))
                        }
                        _ => None,
                    });
                    return Ok(PackMeta {
                        format: PackFormat::Mcbbs,
                        name: meta.name.unwrap_or_else(|| "MCBBS 整合包".into()),
                        mc_version: mc,
                        loader,
                        remote_files: 0,
                    });
                }
            }
        }
    }

    Err(Error::Other(
        "无法识别整合包格式：缺少 modrinth.index.json / manifest.json / instance.cfg / mcbbs.packmeta \
         （支持 Modrinth / CurseForge / MultiMC / MCBBS 四格式，与 参照启动器 同款）"
            .into(),
    ))
}

/// CurseForge modloader id 解析：`fabric-0.15.11` / `forge-47.2.0` / `neoforge-20.4.237`。
pub fn parse_cf_modloader(id: &str) -> Option<(String, String)> {
    let (kind, ver) = id.split_once('-')?;
    let kind = match kind {
        "fabric" => "fabric",
        "forge" => "forge",
        "quilt" => "quilt",
        "neoforge" | "neo-forge" => "neoforge",
        _ => return None,
    };
    if ver.is_empty() {
        return None;
    }
    Some((kind.to_string(), ver.to_string()))
}

/// 提取 overrides/ 目录到实例目录（MultiMC / MCBBS / CurseForge 共用；
/// 参照实现 ModpackInstaller overrides 覆盖语义一致：实例目录内同名文件以包为准）。
/// 返回解压文件数。
pub fn extract_overrides<R: Read + std::io::Seek>(
    zip: &mut zip::ZipArchive<R>,
    dest_dir: &Path,
) -> Result<u64> {
    let mut n = 0u64;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let Some(path) = entry.enclosed_name() else {
            continue;
        };
        let rel = path
            .strip_prefix("overrides")
            .or_else(|_| path.strip_prefix(".minecraft"))
            .or_else(|_| path.strip_prefix("minecraft"))
            .ok();
        let Some(rel) = rel else {
            continue;
        };
        if rel.as_os_str().is_empty() {
            continue;
        }
        let dest = dest_dir.join(rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&dest)?;
            continue;
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut out = std::fs::File::create(&dest)?;
        std::io::copy(&mut entry, &mut out)?;
        n += 1;
    }
    Ok(n)
}

/// 壳层导入入口：识别格式 → 分派安装计划。
/// 返回 (格式, 元信息, 说明)；CurseForge 远程文件解析缺口在此显式报错。
pub fn plan_install(mrpack_path: &Path) -> Result<(PackMeta, String)> {
    let meta = detect_format(mrpack_path)?;
    match meta.format {
        PackFormat::Modrinth => Ok((meta, "modrinth-full".to_string())),
        PackFormat::MultiMc | PackFormat::Mcbbs => Ok((meta, "overrides-only".to_string())),
        PackFormat::CurseForge => {
            if meta.remote_files > 0 {
                Err(Error::Other(format!(
                    "CurseForge 整合包已识别（{} 个待解析文件）：文件清单需要 CurseForge API / MCIM 镜像解析，\
                     该数据源正在接入（参照实现 走 mod.mcimirror.top）；可先用 Modrinth 格式整合包",
                    meta.remote_files
                )))
            } else {
                Ok((meta, "overrides-only".to_string()))
            }
        }
    }
}


/// 支持导出的整合包格式（Modrinth `.mrpack` / CurseForge `manifest.json` / MultiMC `mmc-pack.json`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportFormat {
    Modrinth,
    CurseForge,
    MultiMc,
}

impl ExportFormat {
    pub fn parse(raw: Option<&str>) -> Self {
        match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            Some("curseforge") | Some("cf") => Self::CurseForge,
            Some("multimc") | Some("mmc") | Some("prism") => Self::MultiMc,
            _ => Self::Modrinth,
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Modrinth => "mrpack",
            Self::CurseForge | Self::MultiMc => "zip",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Modrinth => "Modrinth (.mrpack)",
            Self::CurseForge => "CurseForge (.zip)",
            Self::MultiMc => "MultiMC (.zip)",
        }
    }
}

/// 导出整合包结果摘要。
#[derive(Debug, Clone, serde::Serialize)]
pub struct ExportMrpackSummary {
    pub output_path: String,
    pub format: ExportFormat,
    pub file_count: usize,
    pub total_bytes: u64,
}

/// 整合包导出配置（兼容 Modrinth / CurseForge / MultiMC 三格式）。
pub struct ExportModpackOptions<'a> {
    pub format: ExportFormat,
    pub mc_version: &'a str,
    pub loader_kind: Option<&'a str>,
    pub loader_version: Option<&'a str>,
    pub pack_name: &'a str,
    pub pack_version: &'a str,
    pub author: &'a str,
    pub summary: &'a str,
    /// 可选白名单条目（如 `["mods/", "config/", "options.txt"]`）；为 `None` 或空时使用默认集合。
    pub include_entries: Option<&'a [String]>,
}

fn write_selected_files<W: std::io::Write + std::io::Seek>(
    zip: &mut zip::ZipWriter<W>,
    opts: zip::write::SimpleFileOptions,
    instance_dir: &Path,
    prefix: &str,
    include_entries: Option<&[String]>,
) -> Result<(usize, u64)> {
    let mut file_count = 0usize;
    let mut total_bytes = 0u64;

    let default_entries: Vec<String> = vec![
        "mods/".into(),
        "config/".into(),
        "resourcepacks/".into(),
        "shaderpacks/".into(),
        "datapacks/".into(),
        "options.txt".into(),
        "servers.dat".into(),
    ];
    let entries: &[String] = match include_entries {
        Some(list) if !list.is_empty() => list,
        _ => &default_entries,
    };

    for raw in entries {
        let trimmed = raw.trim().trim_matches('/').replace('\\', "/");
        if trimmed.is_empty() || trimmed.contains("..") {
            continue;
        }
        let target = instance_dir.join(&trimmed);
        if target.is_dir() {
            let mut stack = vec![target];
            while let Some(cur) = stack.pop() {
                let Ok(rd) = std::fs::read_dir(&cur) else {
                    continue;
                };
                for entry in rd.flatten() {
                    let path = entry.path();
                    if path.is_dir() {
                        stack.push(path);
                    } else if path.is_file() {
                        if let Ok(rel) = path.strip_prefix(instance_dir) {
                            let rel_str = rel.to_string_lossy().replace('\\', "/");
                            let arc_name = format!("{prefix}/{rel_str}");
                            zip.start_file(&arc_name, opts)
                                .map_err(|e| Error::Other(format!("写入 {arc_name} 失败：{e}")))?;
                            let mut f = std::fs::File::open(&path)?;
                            let n = std::io::copy(&mut f, zip)?;
                            file_count += 1;
                            total_bytes += n;
                        }
                    }
                }
            }
        } else if target.is_file() {
            let arc_name = format!("{prefix}/{trimmed}");
            zip.start_file(&arc_name, opts)
                .map_err(|e| Error::Other(format!("写入 {arc_name} 失败：{e}")))?;
            let mut f = std::fs::File::open(&target)?;
            let n = std::io::copy(&mut f, zip)?;
            file_count += 1;
            total_bytes += n;
        }
    }

    Ok((file_count, total_bytes))
}

/// 将指定实例目录打包为 Modrinth（`.mrpack`）、CurseForge（`manifest.json` + `overrides/`）
/// 或 MultiMC/Prism（`instance.cfg` + `mmc-pack.json` + `.minecraft/`）整合包。
pub fn export_modpack(
    instance_dir: &Path,
    cfg: &ExportModpackOptions<'_>,
    out_path: &Path,
) -> Result<ExportMrpackSummary> {
    if !instance_dir.is_dir() {
        return Err(Error::Other(format!(
            "实例目录不存在：{}",
            instance_dir.display()
        )));
    }
    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let file = std::fs::File::create(out_path)?;
    let mut zip = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);

    let pack_version = if cfg.pack_version.trim().is_empty() {
        "1.0.0"
    } else {
        cfg.pack_version.trim()
    };
    let summary_text = if cfg.summary.trim().is_empty() {
        format!("Exported from Quartz Launcher ({})", cfg.mc_version)
    } else {
        cfg.summary.trim().to_string()
    };
    let author = if cfg.author.trim().is_empty() {
        "Quartz Launcher"
    } else {
        cfg.author.trim()
    };

    let mut total_bytes = 0u64;
    let payload_prefix: &str;

    match cfg.format {
        ExportFormat::Modrinth => {
            let mut deps = serde_json::Map::new();
            deps.insert(
                "minecraft".to_string(),
                serde_json::Value::String(cfg.mc_version.to_string()),
            );
            if let (Some(lk), Some(lv)) = (cfg.loader_kind, cfg.loader_version) {
                let key = match lk.to_ascii_lowercase().as_str() {
                    "fabric" => Some("fabric-loader"),
                    "quilt" => Some("quilt-loader"),
                    "forge" => Some("forge"),
                    "neoforge" => Some("neoforge"),
                    _ => None,
                };
                if let Some(k) = key {
                    if !lv.trim().is_empty() {
                        deps.insert(k.to_string(), serde_json::Value::String(lv.trim().to_string()));
                    }
                }
            }
            let index_json = serde_json::json!({
                "formatVersion": 1,
                "game": "minecraft",
                "versionId": pack_version,
                "name": cfg.pack_name,
                "summary": summary_text,
                "files": [],
                "dependencies": deps,
            });
            zip.start_file("modrinth.index.json", opts)
                .map_err(|e| Error::Other(format!("写入 modrinth.index.json 失败：{e}")))?;
            let index_bytes = serde_json::to_vec_pretty(&index_json)?;
            std::io::Write::write_all(&mut zip, &index_bytes)?;
            total_bytes += index_bytes.len() as u64;
            payload_prefix = "overrides";
        }
        ExportFormat::CurseForge => {
            let mut mod_loaders = Vec::new();
            if let (Some(lk), Some(lv)) = (cfg.loader_kind, cfg.loader_version) {
                let prefix = match lk.to_ascii_lowercase().as_str() {
                    "fabric" => Some("fabric"),
                    "quilt" => Some("quilt"),
                    "forge" => Some("forge"),
                    "neoforge" => Some("neoforge"),
                    _ => None,
                };
                if let Some(p) = prefix {
                    if !lv.trim().is_empty() {
                        mod_loaders.push(serde_json::json!({
                            "id": format!("{p}-{}", lv.trim()),
                            "primary": true,
                        }));
                    }
                }
            }
            let manifest_json = serde_json::json!({
                "minecraft": {
                    "version": cfg.mc_version,
                    "modLoaders": mod_loaders,
                },
                "manifestType": "minecraftModpack",
                "manifestVersion": 1,
                "name": cfg.pack_name,
                "version": pack_version,
                "author": author,
                "files": [],
                "overrides": "overrides",
            });
            zip.start_file("manifest.json", opts)
                .map_err(|e| Error::Other(format!("写入 manifest.json 失败：{e}")))?;
            let manifest_bytes = serde_json::to_vec_pretty(&manifest_json)?;
            std::io::Write::write_all(&mut zip, &manifest_bytes)?;
            total_bytes += manifest_bytes.len() as u64;
            payload_prefix = "overrides";
        }
        ExportFormat::MultiMc => {
            let mut components = vec![serde_json::json!({
                "uid": "net.minecraft",
                "version": cfg.mc_version,
                "important": true,
            })];
            if let (Some(lk), Some(lv)) = (cfg.loader_kind, cfg.loader_version) {
                let uid = match lk.to_ascii_lowercase().as_str() {
                    "fabric" => Some("net.fabricmc.fabric-loader"),
                    "quilt" => Some("org.quiltmc.quilt-loader"),
                    "forge" => Some("net.minecraftforge"),
                    "neoforge" => Some("net.neoforged"),
                    _ => None,
                };
                if let Some(u) = uid {
                    if !lv.trim().is_empty() {
                        components.push(serde_json::json!({
                            "uid": u,
                            "version": lv.trim(),
                        }));
                    }
                }
            }
            let mmc_pack = serde_json::json!({
                "formatVersion": 1,
                "components": components,
            });
            let safe_notes = summary_text.replace(['\r', '\n'], " ");
            let instance_cfg = format!(
                "InstanceType=OneSix
name={}
notes={}
",
                cfg.pack_name.replace(['\r', '\n'], " "),
                safe_notes,
            );
            zip.start_file("instance.cfg", opts)
                .map_err(|e| Error::Other(format!("写入 instance.cfg 失败：{e}")))?;
            std::io::Write::write_all(&mut zip, instance_cfg.as_bytes())?;
            total_bytes += instance_cfg.len() as u64;

            zip.start_file("mmc-pack.json", opts)
                .map_err(|e| Error::Other(format!("写入 mmc-pack.json 失败：{e}")))?;
            let mmc_bytes = serde_json::to_vec_pretty(&mmc_pack)?;
            std::io::Write::write_all(&mut zip, &mmc_bytes)?;
            total_bytes += mmc_bytes.len() as u64;
            payload_prefix = ".minecraft";
        }
    }

    let (file_count, payload_bytes) = write_selected_files(
        &mut zip,
        opts,
        instance_dir,
        payload_prefix,
        cfg.include_entries,
    )?;
    total_bytes += payload_bytes;

    zip.finish()
        .map_err(|e| Error::Other(format!("封包 {} 失败：{e}", cfg.format.label())))?;

    Ok(ExportMrpackSummary {
        output_path: out_path.to_string_lossy().into_owned(),
        format: cfg.format,
        file_count,
        total_bytes,
    })
}

/// 将指定实例目录打包为标准 Modrinth `.mrpack` 整合包（`modrinth.index.json` + `overrides/`）。
pub fn export_mrpack(
    instance_dir: &Path,
    mc_version: &str,
    loader_kind: Option<&str>,
    loader_version: Option<&str>,
    pack_name: &str,
    out_path: &Path,
) -> Result<ExportMrpackSummary> {
    export_modpack(
        instance_dir,
        &ExportModpackOptions {
            format: ExportFormat::Modrinth,
            mc_version,
            loader_kind,
            loader_version,
            pack_name,
            pack_version: "1.0.0",
            author: "",
            summary: "",
            include_entries: None,
        },
        out_path,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_zip(name: &std::path::Path, entries: &[(&str, &str)]) {
        let file = std::fs::File::create(name).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts: zip::write::SimpleFileOptions = Default::default();
        for (n, c) in entries {
            zip.start_file(*n, opts).unwrap();
            std::io::Write::write_all(&mut zip, c.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn detects_modrinth_format() {
        let p = std::env::temp_dir().join(format!("qz-pack-mr-{}.mrpack", std::process::id()));
        build_zip(
            &p,
            &[(
                "modrinth.index.json",
                r#"{"formatVersion":1,"game":"minecraft","versionId":"v","name":"Demo Pack","files":[],"dependencies":{"minecraft":"1.20.4","fabric-loader":"0.15.11"}}"#,
            )],
        );
        let meta = detect_format(&p).unwrap();
        assert_eq!(meta.format, PackFormat::Modrinth);
        assert_eq!(meta.name, "Demo Pack");
        assert_eq!(meta.mc_version, "1.20.4");
        assert_eq!(meta.loader, Some(("fabric".into(), "0.15.11".into())));
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn detects_curseforge_format() {
        let p = std::env::temp_dir().join(format!("qz-pack-cf-{}.zip", std::process::id()));
        build_zip(
            &p,
            &[(
                "manifest.json",
                r#"{"minecraft":{"version":"1.20.1","modLoaders":[{"id":"forge-47.2.0"}]},"name":"CF Pack","files":[{"projectID":1,"fileID":2},{"projectID":3,"fileID":4}]}"#,
            )],
        );
        let meta = detect_format(&p).unwrap();
        assert_eq!(meta.format, PackFormat::CurseForge);
        assert_eq!(meta.loader, Some(("forge".into(), "47.2.0".into())));
        assert_eq!(meta.remote_files, 2);
        // plan_install：有远程文件的 CF 包显式报缺口
        assert!(plan_install(&p).is_err());
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn detects_multimc_format() {
        let p = std::env::temp_dir().join(format!("qz-pack-mmc-{}.zip", std::process::id()));
        build_zip(
            &p,
            &[
                ("instance.cfg", "InstanceType=OneSix\nname=My MultiMC\n"),
                (
                    "mmc-pack.json",
                    r#"{"components":[{"uid":"net.minecraft","version":"1.16.5"},{"uid":"net.fabricmc.fabric-loader","version":"0.14.21"}]}"#,
                ),
                ("overrides/config/opts.txt", "x\n"),
                ("overrides/mods/a.jar", "jar"),
            ],
        );
        let meta = detect_format(&p).unwrap();
        assert_eq!(meta.format, PackFormat::MultiMc);
        assert_eq!(meta.name, "My MultiMC");
        assert_eq!(meta.mc_version, "1.16.5");
        assert!(meta.loader.is_some());
        // overrides-only 安装计划
        let (_, plan) = plan_install(&p).unwrap();
        assert_eq!(plan, "overrides-only");
        // overrides 解压
        let dest = std::env::temp_dir().join(format!("qz-pack-mmc-dest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dest);
        std::fs::create_dir_all(&dest).unwrap();
        let file = std::fs::File::open(&p).unwrap();
        let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file)).unwrap();
        let n = extract_overrides(&mut zip, &dest).unwrap();
        assert_eq!(n, 2);
        assert!(dest.join("config/opts.txt").exists());
        assert!(dest.join("mods/a.jar").exists());
        let _ = std::fs::remove_dir_all(&dest);
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn detects_mcbbs_format() {
        let p = std::env::temp_dir().join(format!("qz-pack-mcbbs-{}.zip", std::process::id()));
        build_zip(
            &p,
            &[(
                "mcbbs.packmeta",
                r#"{"name":"MCBBS Pack","addons":[{"id":"game","version":"1.12.2"},{"id":"forge","version":"14.23.5.2859"}]}"#,
            )],
        );
        let meta = detect_format(&p).unwrap();
        assert_eq!(meta.format, PackFormat::Mcbbs);
        assert_eq!(meta.mc_version, "1.12.2");
        assert_eq!(meta.loader, Some(("forge".into(), "14.23.5.2859".into())));
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn unknown_format_errors() {
        let p = std::env::temp_dir().join(format!("qz-pack-x-{}.zip", std::process::id()));
        build_zip(&p, &[("readme.txt", "nothing")]);
        assert!(detect_format(&p).is_err());
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn cf_modloader_ids() {
        assert_eq!(
            parse_cf_modloader("fabric-0.15.11"),
            Some(("fabric".into(), "0.15.11".into()))
        );
        assert_eq!(
            parse_cf_modloader("forge-47.2.0"),
            Some(("forge".into(), "47.2.0".into()))
        );
        assert_eq!(parse_cf_modloader("bogus-1.0"), None);
        assert_eq!(parse_cf_modloader("forge-"), None);
    }

    #[test]
    fn export_mrpack_roundtrip_detects_modrinth_format() {
        let root = std::env::temp_dir().join(format!("qz-mrpack-exp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let inst = root.join("inst");
        std::fs::create_dir_all(inst.join("mods")).unwrap();
        std::fs::create_dir_all(inst.join("config")).unwrap();
        std::fs::write(inst.join("mods/sodium.jar"), b"fake-jar").unwrap();
        std::fs::write(inst.join("config/sodium.json"), b"{}").unwrap();
        std::fs::write(inst.join("options.txt"), b"fov:0.0
").unwrap();

        let out = root.join("demo.mrpack");
        let summary = export_mrpack(&inst, "1.21.1", Some("fabric"), Some("0.16.5"), "DemoPack", &out).unwrap();
        assert_eq!(summary.file_count, 3);
        let meta = detect_format(&out).unwrap();
        assert_eq!(meta.format, PackFormat::Modrinth);
        assert_eq!(meta.name, "DemoPack");
        assert_eq!(meta.mc_version, "1.21.1");
        let _ = std::fs::remove_dir_all(&root);
    }


    #[test]
    fn export_curseforge_roundtrip_detects_curseforge_format() {
        let root = std::env::temp_dir().join(format!("qz-cf-exp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let inst = root.join("inst");
        std::fs::create_dir_all(inst.join("mods")).unwrap();
        std::fs::create_dir_all(inst.join("config")).unwrap();
        std::fs::create_dir_all(inst.join("saves")).unwrap();
        std::fs::write(inst.join("mods/jei.jar"), b"fake-jar").unwrap();
        std::fs::write(inst.join("config/jei.toml"), b"k=1").unwrap();
        std::fs::write(inst.join("saves/world.dat"), b"world").unwrap();

        let out = root.join("demo-cf.zip");
        let files = vec!["mods/".to_string(), "config/".to_string()];
        let summary = export_modpack(
            &inst,
            &ExportModpackOptions {
                format: ExportFormat::CurseForge,
                mc_version: "1.20.1",
                loader_kind: Some("forge"),
                loader_version: Some("47.2.0"),
                pack_name: "CF Demo",
                pack_version: "2.1.0",
                author: "Tester",
                summary: "CurseForge pack",
                include_entries: Some(&files),
            },
            &out,
        )
        .unwrap();
        assert_eq!(summary.format, ExportFormat::CurseForge);
        assert_eq!(summary.file_count, 2); // saves/ excluded by include_entries
        let meta = detect_format(&out).unwrap();
        assert_eq!(meta.format, PackFormat::CurseForge);
        assert_eq!(meta.name, "CF Demo");
        assert_eq!(meta.mc_version, "1.20.1");
        assert_eq!(meta.loader, Some(("forge".into(), "47.2.0".into())));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn export_multimc_roundtrip_detects_multimc_and_extracts_dot_minecraft() {
        let root = std::env::temp_dir().join(format!("qz-mmc-exp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let inst = root.join("inst");
        std::fs::create_dir_all(inst.join("mods")).unwrap();
        std::fs::write(inst.join("mods/lithium.jar"), b"fake-jar").unwrap();
        std::fs::write(inst.join("options.txt"), b"gamma:1.0
").unwrap();

        let out = root.join("demo-mmc.zip");
        let summary = export_modpack(
            &inst,
            &ExportModpackOptions {
                format: ExportFormat::MultiMc,
                mc_version: "1.21.4",
                loader_kind: Some("fabric"),
                loader_version: Some("0.16.10"),
                pack_name: "MMC Demo",
                pack_version: "1.0.0",
                author: "Tester",
                summary: "MultiMC pack",
                include_entries: None,
            },
            &out,
        )
        .unwrap();
        assert_eq!(summary.format, ExportFormat::MultiMc);
        assert_eq!(summary.file_count, 2);
        let meta = detect_format(&out).unwrap();
        assert_eq!(meta.format, PackFormat::MultiMc);
        assert_eq!(meta.name, "MMC Demo");
        assert_eq!(meta.mc_version, "1.21.4");
        assert_eq!(meta.loader, Some(("fabric".into(), "0.16.10".into())));

        let dest = root.join("extracted");
        std::fs::create_dir_all(&dest).unwrap();
        let file = std::fs::File::open(&out).unwrap();
        let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file)).unwrap();
        let n = extract_overrides(&mut zip, &dest).unwrap();
        assert_eq!(n, 2);
        assert!(dest.join("mods/lithium.jar").exists());
        assert!(dest.join("options.txt").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

}
