//! 通用纯 Rust Forge / NeoForge 免 JIT 注入引擎。
//!
//! 整合全世代标准处理器（覆盖 Forge 1.12.2 / 1.13–1.16.5 / 1.17–1.21 / NeoForge 1.20–26.x+）：
//! 1. `MCP_DATA`（解包 `mcp_config.zip` / `neoform.zip` 映射）
//! 2. `DOWNLOAD_MOJMAPS`（拉取 Mojang 官方映射）
//! 3. `MERGE_MAPPING`（合并 TSRG2 + ProGuard 映射）
//! 4. `jarsplitter`（拆分 `client.jar` → `slim.jar` + `extra.jar`）
//! 5. `class_renamer`（纯 Rust JVM 字节码重命名，等价 `AutoRenamingTool` 与 `SpecialSource`）
//! 6. `binarypatcher`（纯 Rust LZMA1 + BINPATCH v1 + GDiff + Adler-32 补丁注入）
//! 7. `PROCESS_MINECRAFT_JAR`（NeoForge 26.x+ 去混淆架构 `NFPATCHBUNDLE001` 补丁包注入）

pub mod binpatch;
pub mod class_renamer;
pub mod jarsplitter;
pub mod mappings;

use crate::error::{Error, Result};
use crate::modkit::forge_installer::{
    inspect_installer_zip, maven_coord_to_path, unpack_installer_without_jvm, InstallerKind,
    ModernInstallProfile,
};
use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default)]
pub struct NativeInjectReport {
    pub version_id: String,
    pub is_legacy: bool,
    pub executed_processors: Vec<String>,
    pub skipped_cached_processors: usize,
    pub slim_classes: usize,
    pub extra_entries: usize,
    pub renamed_classes: usize,
    pub binpatch_report: Option<binpatch::BinPatchReport>,
}

/// 重命名阶段执行策略。
#[derive(Debug, Clone)]
pub enum RenameStrategy {
    /// 纯 Rust JVM 字节码重命名（零 JVM，精确复现 ASM 9 `ClassWriter(cr, 0)` 常量池布局）。
    PureRust,
    /// 免 JIT 混合模式：其余步骤 100% 纯 Rust，仅重命名器用 `java -Xint`（纯解释执行、零 JIT）。
    ZeroJitJvm(PathBuf),
}

/// 免 JVM/JIT 执行完整 Forge/NeoForge 安装与注入管线。
///
/// - `installer_bytes`：官方 `forge-*-installer.jar` / `neoforge-*-installer.jar` 字节。
/// - `mc_dir`：`.minecraft` 目录（需已包含 `versions/<mc>/<mc>.jar` 与 `versions/<mc>/<mc>.json`）。
/// - `strict_binpatch_checksum`：若为 true，GDiff 基类 Adler-32 不匹配时立即报错。
pub async fn run_forge_installer_native(
    client: &reqwest::Client,
    installer_bytes: &[u8],
    mc_dir: &Path,
    strict_binpatch_checksum: bool,
) -> Result<NativeInjectReport> {
    run_forge_installer_with_strategy(
        client,
        installer_bytes,
        mc_dir,
        RenameStrategy::PureRust,
        strict_binpatch_checksum,
    )
    .await
}

/// 带重命名策略的完整 Forge/NeoForge 免 JIT 安装与注入管线。
pub async fn run_forge_installer_with_strategy(
    client: &reqwest::Client,
    installer_bytes: &[u8],
    mc_dir: &Path,
    rename_strategy: RenameStrategy,
    strict_binpatch_checksum: bool,
) -> Result<NativeInjectReport> {
    let unpack = unpack_installer_without_jvm(installer_bytes, mc_dir)?;
    let mut report = NativeInjectReport {
        version_id: unpack.version_id.clone(),
        is_legacy: unpack.is_legacy,
        ..Default::default()
    };

    if unpack.is_legacy {
        return Ok(report);
    }

    let InstallerKind::Modern { profile, .. } = inspect_installer_zip(installer_bytes)? else {
        return Ok(report);
    };

    // 例如 Forge 1.12.2 (spec=0) 无任何处理器，解包 version.json 与内置 maven/ 通用 JAR 后即完成
    if profile.processors.is_empty() {
        return Ok(report);
    }

    let libs_dir = mc_dir.join("libraries");
    let vdir = mc_dir.join("versions").join(&profile.version);
    let data_dir = vdir.join("installer-data");
    let mc_jar = mc_dir
        .join("versions")
        .join(&profile.minecraft)
        .join(format!("{}.jar", profile.minecraft));

    // 仅拉取纯 Rust 处理器实际读取的输入库（如 mcp_config.zip / neoform.zip），
    // 若使用 ZeroJitJvm 策略，同时拉取重命名器 JAR 及其 classpath 依赖。
    let mut jvm_renamer_coords: HashSet<String> = HashSet::new();
    if matches!(rename_strategy, RenameStrategy::ZeroJitJvm(_)) {
        for proc in &profile.processors {
            if !proc.sides.is_empty() && !proc.sides.iter().any(|s| s == "client") {
                continue;
            }
            let jl = proc.jar.to_ascii_lowercase();
            if jl.contains("autorenamingtool") || jl.contains("specialsource") {
                jvm_renamer_coords.insert(proc.jar.clone());
                for cp in &proc.classpath {
                    jvm_renamer_coords.insert(cp.clone());
                }
            }
        }
    }
    let mut client_referenced_paths: HashSet<String> = HashSet::new();
    for proc in &profile.processors {
        if !proc.sides.is_empty() && !proc.sides.iter().any(|s| s == "client") {
            continue;
        }
        for arg in &proc.args {
            let resolved = resolve_arg(arg, &profile, mc_dir, &libs_dir, &data_dir, &mc_jar);
            if let Ok(rel) = Path::new(&resolved).strip_prefix(&libs_dir) {
                client_referenced_paths.insert(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    for lib in &unpack.required_libraries {
        let lower = lib.coord.to_ascii_lowercase();
        let rel_norm = lib.rel_path.replace('\\', "/");
        let needed = ((lower.contains("mcp_config") || lower.contains("neoform"))
            && client_referenced_paths.contains(&rel_norm))
            || jvm_renamer_coords.contains(&lib.coord);
        if !needed {
            continue;
        }
        let dest = libs_dir.join(&lib.rel_path);
        if dest.is_file() {
            continue;
        }
        if let Some(url) = &lib.url {
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let bytes = crate::mirror::get_bytes(client, url).await?;
            std::fs::write(&dest, &bytes)?;
        }
    }

    let mut cached_merged_mappings: Option<mappings::MappingSet> = None;

    for (idx, proc) in profile.processors.iter().enumerate() {
        if !proc.sides.is_empty() && !proc.sides.iter().any(|s| s == "client") {
            continue;
        }
        if let Some(pending) = unpack.pending_processors.get(idx) {
            if pending.all_outputs_verified {
                report.skipped_cached_processors += 1;
                continue;
            }
        }

        let resolved_args: Vec<String> = proc
            .args
            .iter()
            .map(|a| resolve_arg(a, &profile, mc_dir, &libs_dir, &data_dir, &mc_jar))
            .collect();

        let jar_lower = proc.jar.to_ascii_lowercase();
        let task_name = find_flag(&resolved_args, "--task").unwrap_or_default();

        if jar_lower.contains("installertools") && task_name == "MCP_DATA" {
            let input = req_flag(&resolved_args, "--input")?;
            let output = req_flag(&resolved_args, "--output")?;
            let key = find_flag(&resolved_args, "--key").unwrap_or("mappings");
            mappings::extract_mcp_data(Path::new(input), key, Path::new(output))?;
            report.executed_processors.push("MCP_DATA".into());
        } else if jar_lower.contains("installertools") && task_name == "CREATE_PARENTS" {
            let target = req_flag(&resolved_args, "--target")?;
            if let Some(parent) = Path::new(target).parent() {
                std::fs::create_dir_all(parent)?;
            }
            report.executed_processors.push("CREATE_PARENTS".into());
        } else if jar_lower.contains("installertools") && task_name == "DOWNLOAD_MOJMAPS" {
            let mc_ver = find_flag(&resolved_args, "--version").unwrap_or(&profile.minecraft);
            let output = req_flag(&resolved_args, "--output")?;
            let sanitize = resolved_args.iter().any(|a| a == "--sanitize");
            download_mojmaps(client, mc_dir, mc_ver, Path::new(output), sanitize).await?;
            report.executed_processors.push("DOWNLOAD_MOJMAPS".into());
        } else if jar_lower.contains("installertools") && task_name == "MERGE_MAPPING" {
            let left_p = req_flag(&resolved_args, "--left")?;
            let right_p = req_flag(&resolved_args, "--right")?;
            let output = req_flag(&resolved_args, "--output")?;
            let reverse_right = resolved_args.iter().any(|a| a == "--reverse-right");
            let merge_classes = resolved_args.iter().any(|a| a == "--classes");
            let merge_fields = resolved_args.iter().any(|a| a == "--fields");
            let merge_methods = resolved_args.iter().any(|a| a == "--methods");

            let left_text = std::fs::read_to_string(left_p)?;
            let right_text = std::fs::read_to_string(right_p)?;
            let left = mappings::parse_tsrg(&left_text)?;
            let right = mappings::parse_proguard(&right_text, reverse_right)?;
            let merged =
                mappings::merge_mappings(&left, &right, merge_classes, merge_fields, merge_methods);
            if let Some(p) = Path::new(output).parent() {
                std::fs::create_dir_all(p)?;
            }
            std::fs::write(output, merged.to_tsrg2())?;
            cached_merged_mappings = Some(merged);
            report.executed_processors.push("MERGE_MAPPING".into());
        } else if jar_lower.contains("installertools") && task_name == "PROCESS_MINECRAFT_JAR" {
            let input = req_flag(&resolved_args, "--input")?;
            let output = req_flag(&resolved_args, "--output")?;
            let apply_patches = req_flag(&resolved_args, "--apply-patches")?;
            let input_mappings = find_flag(&resolved_args, "--input-mappings");
            let neoform_data = find_flag(&resolved_args, "--neoform-data");

            let bp = if let Some(mojmaps_path) = input_mappings {
                // NeoForge 21.x（含 21.11）：先用 Mojmaps（+ 可选 neoform TSRG2 参数映射）纯 Rust 重命名原版 JAR，
                // 再对重命名后的 JAR 应用 NFPATCHBUNDLE001 二进制补丁包。
                let moj_text = std::fs::read_to_string(mojmaps_path)?;
                let moj_rev = mappings::parse_mappings_auto(&moj_text, true)?;
                let final_map = if let Some(nf_path) = neoform_data {
                    let nf_map = mappings::parse_tsrg_lzma(Path::new(nf_path))?;
                    mappings::merge_mappings(&nf_map, &moj_rev, true, true, true)
                } else {
                    moj_rev
                };
                let tmp_renamed = Path::new(output).with_extension("renamed.tmp.jar");
                let r = class_renamer::rename_jar_with_options(
                    Path::new(input),
                    &tmp_renamed,
                    &final_map,
                    class_renamer::RenameOptions {
                        src_fix: true,
                        fresh_cp: true,
                        asm6_mode: false,
                        strip_sigs: true,
                    },
                )?;
                report.renamed_classes = r.renamed_classes;
                let mc_ver_opt = if profile.minecraft.is_empty() {
                    None
                } else {
                    Some(profile.minecraft.as_str())
                };
                let res = binpatch::apply_neoforge_patch_bundle_with_mc_version(
                    &tmp_renamed,
                    Path::new(apply_patches),
                    Path::new(output),
                    strict_binpatch_checksum,
                    mc_ver_opt,
                );
                let _ = std::fs::remove_file(&tmp_renamed);
                res?
            } else {
                // NeoForge 26.x+（去混淆时代）：原版 JAR 本身已是 Mojmap，直接应用 NFPATCHBUNDLE001。
                let mc_ver_opt = if profile.minecraft.is_empty() {
                    None
                } else {
                    Some(profile.minecraft.as_str())
                };
                binpatch::apply_neoforge_patch_bundle_with_mc_version(
                    Path::new(input),
                    Path::new(apply_patches),
                    Path::new(output),
                    strict_binpatch_checksum,
                    mc_ver_opt,
                )?
            };
            report.binpatch_report = Some(bp);
            report
                .executed_processors
                .push("PROCESS_MINECRAFT_JAR".into());
        } else if jar_lower.contains("jarsplitter") {
            let input = req_flag(&resolved_args, "--input")?;
            let slim = req_flag(&resolved_args, "--slim")?;
            let extra = req_flag(&resolved_args, "--extra")?;
            let srg_p = req_flag(&resolved_args, "--srg")?;
            let map_set = match &cached_merged_mappings {
                Some(m) => m.clone(),
                None => mappings::parse_tsrg(&std::fs::read_to_string(srg_p)?)?,
            };
            let (slim_c, extra_c) = jarsplitter::split_jar(
                Path::new(input),
                Path::new(slim),
                Path::new(extra),
                &map_set.class_set(),
            )?;
            report.slim_classes = slim_c;
            report.extra_entries = extra_c;
            report.executed_processors.push("jarsplitter".into());
        } else if jar_lower.contains("autorenamingtool") {
            match &rename_strategy {
                RenameStrategy::PureRust => {
                    let input = req_flag(&resolved_args, "--input")?;
                    let output = req_flag(&resolved_args, "--output")?;
                    let names_p = req_flag(&resolved_args, "--names")?;
                    let src_fix = resolved_args.iter().any(|a| a == "--src-fix");
                    let reverse = resolved_args.iter().any(|a| a == "--reverse");
                    let strip_sigs = resolved_args.iter().any(|a| a == "--strip-sigs");
                    let map_set = match &cached_merged_mappings {
                        Some(m) if !reverse => m.clone(),
                        _ => mappings::parse_mappings_auto(
                            &std::fs::read_to_string(names_p)?,
                            reverse,
                        )?,
                    };
                    let fresh_cp = strip_sigs
                        || proc
                            .jar
                            .split(':')
                            .nth(2)
                            .and_then(|v| v.split('.').next())
                            .and_then(|m| m.parse::<u32>().ok())
                            .map(|m| m >= 1)
                            .unwrap_or(false);
                    let r = class_renamer::rename_jar_with_options(
                        Path::new(input),
                        Path::new(output),
                        &map_set,
                        class_renamer::RenameOptions {
                            src_fix,
                            fresh_cp,
                            asm6_mode: false,
                            strip_sigs,
                        },
                    )?;
                    report.renamed_classes = r.renamed_classes;
                    report.executed_processors.push("class_renamer".into());
                }
                RenameStrategy::ZeroJitJvm(java_bin) => {
                    let cp_paths: Vec<PathBuf> = proc
                        .classpath
                        .iter()
                        .filter_map(|c| maven_coord_to_path(c).ok().map(|r| libs_dir.join(r)))
                        .collect();
                    run_zero_jit_jar(
                        java_bin,
                        &libs_dir.join(maven_coord_to_path(&proc.jar)?),
                        &cp_paths,
                        &resolved_args,
                        "AutoRenamingTool",
                    )
                    .await?;
                    report
                        .executed_processors
                        .push("AutoRenamingTool(-Xint)".into());
                }
            }
        } else if jar_lower.contains("specialsource") {
            match &rename_strategy {
                RenameStrategy::PureRust => {
                    let input = req_flag(&resolved_args, "--in-jar")?;
                    let output = req_flag(&resolved_args, "--out-jar")?;
                    let srg_p = req_flag(&resolved_args, "--srg-in")?;
                    let map_set = match &cached_merged_mappings {
                        Some(m) => m.clone(),
                        None => mappings::parse_tsrg(&std::fs::read_to_string(srg_p)?)?,
                    };
                    let r = class_renamer::rename_jar_with_mode(
                        Path::new(input),
                        Path::new(output),
                        &map_set,
                        false,
                        true,
                    )?;
                    report.renamed_classes = r.renamed_classes;
                    report
                        .executed_processors
                        .push("SpecialSource(class_renamer)".into());
                }
                RenameStrategy::ZeroJitJvm(java_bin) => {
                    let cp_paths: Vec<PathBuf> = proc
                        .classpath
                        .iter()
                        .filter_map(|c| maven_coord_to_path(c).ok().map(|r| libs_dir.join(r)))
                        .collect();
                    run_zero_jit_jar(
                        java_bin,
                        &libs_dir.join(maven_coord_to_path(&proc.jar)?),
                        &cp_paths,
                        &resolved_args,
                        "SpecialSource",
                    )
                    .await?;
                    report
                        .executed_processors
                        .push("SpecialSource(-Xint)".into());
                }
            }
        } else if jar_lower.contains("binarypatcher") {
            let clean = req_flag(&resolved_args, "--clean")?;
            let output = req_flag(&resolved_args, "--output")?;
            let apply = req_flag(&resolved_args, "--apply")?;
            let bp_opts = binpatch::BinPatchOptions {
                include_data: resolved_args.iter().any(|a| a == "--data"),
                include_unpatched: resolved_args.iter().any(|a| a == "--unpatched"),
                store: resolved_args.iter().any(|a| a == "--store"),
                marker: find_flag(&resolved_args, "--marker").map(String::from),
                strict_checksum: strict_binpatch_checksum,
            };
            let bp = binpatch::apply_binpatches_with_options(
                Path::new(clean),
                Path::new(apply),
                Path::new(output),
                &bp_opts,
            )?;
            report.binpatch_report = Some(bp);
            report.executed_processors.push("binarypatcher".into());
        } else {
            return Err(Error::Other(format!(
                "暂不支持的纯 Rust 处理器: {} (args={:?})",
                proc.jar, resolved_args
            )));
        }
    }

    Ok(report)
}

fn read_jar_main_class(jar_path: &Path) -> Result<String> {
    let f = std::fs::File::open(jar_path)
        .map_err(|e| Error::Other(format!("无法打开处理器 JAR {}: {e}", jar_path.display())))?;
    let mut zip = zip::ZipArchive::new(f)?;
    let mut mf = zip.by_name("META-INF/MANIFEST.MF")?;
    let mut text = String::new();
    mf.read_to_string(&mut text)?;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("Main-Class:") {
            let mc = rest.trim();
            if !mc.is_empty() {
                return Ok(mc.to_string());
            }
        }
    }
    Err(Error::Other(format!(
        "处理器 JAR 缺少 Main-Class: {}",
        jar_path.display()
    )))
}

async fn run_zero_jit_jar(
    java_bin: &Path,
    jar_path: &Path,
    classpath: &[PathBuf],
    args: &[String],
    label: &str,
) -> Result<()> {
    let java_bin = java_bin.to_path_buf();
    let jar_path = jar_path.to_path_buf();
    let classpath = classpath.to_vec();
    let args_owned = args.to_vec();
    let label_owned = label.to_string();
    let output_cmd = tokio::task::spawn_blocking(move || -> Result<std::process::Output> {
        let mut cmd = std::process::Command::new(&java_bin);
        cmd.arg("-Xint");
        if classpath.is_empty() {
            cmd.arg("-jar").arg(&jar_path);
        } else {
            let main_class = read_jar_main_class(&jar_path)?;
            let sep = if cfg!(windows) { ";" } else { ":" };
            let mut cp_items = Vec::with_capacity(classpath.len() + 1);
            cp_items.push(jar_path.to_string_lossy().into_owned());
            for p in &classpath {
                cp_items.push(p.to_string_lossy().into_owned());
            }
            cmd.arg("-cp").arg(cp_items.join(sep)).arg(main_class);
        }
        cmd.args(&args_owned);
        cmd.output()
            .map_err(|e| Error::Other(format!("启动 {label_owned}(-Xint) 失败: {e}")))
    })
    .await
    .map_err(|e| Error::Other(format!("{label}(-Xint) 任务异常: {e}")))??;
    if !output_cmd.status.success() {
        return Err(Error::Other(format!(
            "{label}(-Xint) 退出码 {}: {}",
            output_cmd.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&output_cmd.stderr)
        )));
    }
    Ok(())
}

async fn download_mojmaps(
    client: &reqwest::Client,
    mc_dir: &Path,
    mc_version: &str,
    output: &Path,
    sanitize: bool,
) -> Result<()> {
    if output.is_file() && std::fs::metadata(output).map(|m| m.len() > 0).unwrap_or(false) {
        return Ok(());
    }
    let vjson_path = mc_dir
        .join("versions")
        .join(mc_version)
        .join(format!("{mc_version}.json"));
    let vjson_text = if vjson_path.is_file() {
        std::fs::read_to_string(&vjson_path)?
    } else {
        let manifest_text = crate::mirror::get_text(
            client,
            "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json",
        )
        .await?;
        let manifest: serde_json::Value = serde_json::from_str(&manifest_text)?;
        let url = manifest["versions"]
            .as_array()
            .and_then(|arr| {
                arr.iter()
                    .find(|v| v["id"].as_str() == Some(mc_version))
                    .and_then(|v| v["url"].as_str())
            })
            .ok_or_else(|| Error::Other(format!("Mojang manifest 找不到 {mc_version}")))?;
        crate::mirror::get_text(client, url).await?
    };
    let vjson: serde_json::Value = serde_json::from_str(&vjson_text)?;
    let url = vjson["downloads"]["client_mappings"]["url"]
        .as_str()
        .ok_or_else(|| Error::Other(format!("{mc_version}.json 缺少 client_mappings")))?;
    let bytes = crate::mirror::get_bytes(client, url).await?;
    if let Some(p) = output.parent() {
        std::fs::create_dir_all(p)?;
    }
    if sanitize {
        let text = String::from_utf8(bytes)
            .map_err(|e| Error::Other(format!("Mojmaps 非 UTF-8: {e}")))?;
        let parsed = mappings::parse_proguard(&text, false)?;
        std::fs::write(output, parsed.to_tsrg1())?;
    } else {
        std::fs::write(output, bytes)?;
    }
    Ok(())
}

fn resolve_arg(
    raw: &str,
    profile: &ModernInstallProfile,
    mc_dir: &Path,
    libs_dir: &Path,
    data_dir: &Path,
    mc_jar: &Path,
) -> String {
    if raw == "{SIDE}" {
        return "client".to_string();
    }
    if raw == "{MINECRAFT_JAR}" {
        return mc_jar.to_string_lossy().into_owned();
    }
    if raw == "{ROOT}" {
        return mc_dir.to_string_lossy().into_owned();
    }
    if raw.contains("{ROOT}") {
        return raw.replace("{ROOT}", &mc_dir.to_string_lossy());
    }
    if raw.starts_with('{') && raw.ends_with('}') {
        let key = &raw[1..raw.len() - 1];
        if let Some(entry) = profile.data.get(key) {
            return resolve_value(&entry.client, libs_dir, data_dir);
        }
    }
    resolve_value(raw, libs_dir, data_dir)
}

fn resolve_value(val: &str, libs_dir: &Path, data_dir: &Path) -> String {
    if val.starts_with('[') && val.ends_with(']') {
        if let Ok(rel) = maven_coord_to_path(&val[1..val.len() - 1]) {
            return libs_dir.join(rel).to_string_lossy().into_owned();
        }
    }
    if val.starts_with('/') {
        let trimmed = val
            .trim_start_matches('/')
            .strip_prefix("data/")
            .unwrap_or(val.trim_start_matches('/'));
        return PathBuf::from(data_dir)
            .join(trimmed)
            .to_string_lossy()
            .into_owned();
    }
    val.trim_matches('\'').to_string()
}

fn find_flag<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.windows(2)
        .find(|w| w[0] == flag)
        .map(|w| w[1].as_str())
}

fn req_flag<'a>(args: &'a [String], flag: &str) -> Result<&'a str> {
    find_flag(args, flag).ok_or_else(|| Error::Other(format!("处理器参数缺少 {flag}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gdiff_roundtrip_and_adler32() {
        let base = b"hello world from quartz launcher";
        assert_eq!(binpatch::adler32(base), 0xcada0c6a);
        // GDiff: copy 6 bytes from 0 ("hello "), insert 4 bytes ("rust"), copy 21 bytes from 11
        let mut patch = vec![0xD1, 0xFF, 0xD1, 0xFF, 0x04];
        patch.extend_from_slice(&[249, 0, 0, 6]); // copy off=0 len=6
        patch.push(4);
        patch.extend_from_slice(b"rust");
        patch.extend_from_slice(&[249, 0, 11, 21]); // copy off=11 len=21
        patch.push(0); // EOF
        let out = binpatch::apply_gdiff(base, &patch).unwrap();
        assert_eq!(out, b"hello rust from quartz launcher");
    }

    #[test]
    fn parses_tsrg_and_proguard_and_merges() {
        let tsrg = "tsrg2 obf srg id\na net/minecraft/src/C_1_ 1\n\ta f_1_ 1\n\tb (La;)V m_1_ 1\n\t\tstatic\n";
        let pg = "com.example.Foo -> a:\n    int bar -> a\n    1:2:void baz(com.example.Foo) -> b\n";
        let left = mappings::parse_tsrg(tsrg).unwrap();
        let right = mappings::parse_proguard(pg, true).unwrap();
        let merged_forge = mappings::merge_mappings(&left, &right, true, false, false);
        assert_eq!(merged_forge.classes.get("a").map(String::as_str), Some("com/example/Foo"));
        assert_eq!(merged_forge.fields["a"]["a"], "f_1_");
        let merged_neo = mappings::merge_mappings(&left, &right, true, true, true);
        assert_eq!(merged_neo.fields["a"]["a"], "bar");
        assert_eq!(merged_neo.methods["a"][&("b".into(), "(La;)V".into())], "baz");
    }

    #[test]
    fn neoforge_patch_bundle_roundtrip() {
        use std::io::{Read, Write};
        let dir = std::env::temp_dir().join(format!("qz-nf-bundle-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let in_jar = dir.join("in.jar");
        let out_jar = dir.join("out.jar");
        let patch_path = dir.join("client.bundle");

        let base_class = b"hello world from mc 26.4";
        {
            let mut z = zip::ZipWriter::new(std::fs::File::create(&in_jar).unwrap());
            let opts = zip::write::SimpleFileOptions::default();
            z.start_file("META-INF/MANIFEST.MF", opts).unwrap();
            z.write_all(b"Manifest-Version: 1.0\n").unwrap();
            z.start_file("META-INF/MOJANGCS.SF", opts).unwrap();
            z.write_all(b"sig").unwrap();
            z.start_file("META-INF/MOJANGCS.RSA", opts).unwrap();
            z.write_all(b"rsa").unwrap();
            z.start_file("net/minecraft/Main.class", opts).unwrap();
            z.write_all(base_class).unwrap();
            z.finish().unwrap();
        }

        let mut gdiff = vec![0xD1, 0xFF, 0xD1, 0xFF, 0x04];
        gdiff.extend_from_slice(&[249, 0, 0, 6]);
        gdiff.push(8);
        gdiff.extend_from_slice(b"neoforge");
        gdiff.push(0);

        let mut bundle = Vec::new();
        bundle.extend_from_slice(b"NFPATCHBUNDLE001");
        bundle.extend_from_slice(&2u32.to_be_bytes());
        bundle.push(0x07);
        bundle.push(0x0f);
        let p1 = b"net/minecraft/Main.class";
        bundle.extend_from_slice(&(p1.len() as u16).to_be_bytes());
        bundle.extend_from_slice(p1);
        bundle.extend_from_slice(&binpatch::adler32(base_class).to_be_bytes());
        bundle.extend_from_slice(&(gdiff.len() as u32).to_be_bytes());
        bundle.extend_from_slice(&gdiff);
        bundle.push(0x05);
        let p2 = b"META-INF/neoforge.mods.toml";
        bundle.extend_from_slice(&(p2.len() as u16).to_be_bytes());
        bundle.extend_from_slice(p2);
        let toml = b"modLoader=\"javafml\"\n";
        bundle.extend_from_slice(&(toml.len() as u32).to_be_bytes());
        bundle.extend_from_slice(toml);
        std::fs::write(&patch_path, &bundle).unwrap();

        let rep = binpatch::apply_neoforge_patch_bundle(&in_jar, &patch_path, &out_jar, true).unwrap();
        assert_eq!(rep.patched_existing, 1);
        assert_eq!(rep.added_new, 1);
        assert_eq!(rep.checksum_matched, 1);
        assert_eq!(rep.checksum_mismatched, 0);

        let mut oz = zip::ZipArchive::new(std::fs::File::open(&out_jar).unwrap()).unwrap();
        assert!(oz.by_name("META-INF/MOJANGCS.SF").is_err());
        assert!(oz.by_name("META-INF/MOJANGCS.RSA").is_err());
        assert!(oz.by_name("META-INF/MANIFEST.MF").is_ok());
        let mut main_out = Vec::new();
        oz.by_name("net/minecraft/Main.class").unwrap().read_to_end(&mut main_out).unwrap();
        assert_eq!(main_out, b"hello neoforge");
        let mut toml_out = Vec::new();
        oz.by_name("META-INF/neoforge.mods.toml").unwrap().read_to_end(&mut toml_out).unwrap();
        assert_eq!(toml_out, toml);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 实机基准对比测试（需先在 /tmp/forge-bench 准备官方对照组，用 --ignored --nocapture 运行）。
    #[tokio::test]
    #[ignore]
    async fn bench_compare_against_official_forge_1_20_1() {
        let installer_path = Path::new("/tmp/forge-bench/forge-installer.jar");
        let official_mc = Path::new("/tmp/forge-bench/official-mc");
        let rust_mc = Path::new("/tmp/forge-bench/rust-mc");
        let _ = std::fs::remove_dir_all(rust_mc);
        std::fs::create_dir_all(rust_mc.join("versions/1.20.1")).unwrap();
        std::fs::copy(
            official_mc.join("versions/1.20.1/1.20.1.json"),
            rust_mc.join("versions/1.20.1/1.20.1.json"),
        )
        .unwrap();
        std::fs::copy(
            official_mc.join("versions/1.20.1/1.20.1.jar"),
            rust_mc.join("versions/1.20.1/1.20.1.jar"),
        )
        .unwrap();
        let mcp_rel = "libraries/de/oceanlabs/mcp/mcp_config/1.20.1-20230612.114412/mcp_config-1.20.1-20230612.114412.zip";
        std::fs::create_dir_all(rust_mc.join(mcp_rel).parent().unwrap()).unwrap();
        std::fs::copy(official_mc.join(mcp_rel), rust_mc.join(mcp_rel)).unwrap();
        let moj_rel = "libraries/net/minecraft/client/1.20.1-20230612.114412/client-1.20.1-20230612.114412-mappings.txt";
        std::fs::create_dir_all(rust_mc.join(moj_rel).parent().unwrap()).unwrap();
        std::fs::copy(official_mc.join(moj_rel), rust_mc.join(moj_rel)).unwrap();

        let installer_bytes = std::fs::read(installer_path).unwrap();
        let client = crate::meta::http_client();
        let t0 = std::time::Instant::now();
        let report = run_forge_installer_native(&client, &installer_bytes, rust_mc, true)
            .await
            .unwrap();
        let elapsed = t0.elapsed();
        println!("=== PURE RUST FORGE 1.20.1-47.3.0 REPORT ({:.3}s) ===", elapsed.as_secs_f64());
        println!("version_id: {}", report.version_id);
        println!("executed_processors: {:?}", report.executed_processors);
        let bp = report.binpatch_report.as_ref().unwrap();
        assert_eq!(bp.checksum_matched, 1408);
        assert_eq!(bp.checksum_mismatched, 0);
    }

    #[tokio::test]
    #[ignore]
    async fn bench_compare_forge_1_16_5_pure_rust() {
        let base = Path::new("/tmp/forge-1165");
        let official = base.join("official");
        let rust_mc = base.join("rust");
        let _ = std::fs::remove_dir_all(&rust_mc);
        std::fs::create_dir_all(rust_mc.join("versions/1.16.5")).unwrap();
        std::fs::copy(official.join("versions/1.16.5/1.16.5.json"), rust_mc.join("versions/1.16.5/1.16.5.json")).unwrap();
        std::fs::copy(official.join("versions/1.16.5/1.16.5.jar"), rust_mc.join("versions/1.16.5/1.16.5.jar")).unwrap();
        let mcp_rel = "libraries/de/oceanlabs/mcp/mcp_config/1.16.5-20210115.111550/mcp_config-1.16.5-20210115.111550.zip";
        std::fs::create_dir_all(rust_mc.join(mcp_rel).parent().unwrap()).unwrap();
        std::fs::copy(official.join(mcp_rel), rust_mc.join(mcp_rel)).unwrap();

        let installer_bytes = std::fs::read(base.join("forge-1.16.5-installer.jar")).unwrap();
        let client = crate::meta::http_client();
        let t0 = std::time::Instant::now();
        let rep = run_forge_installer_native(&client, &installer_bytes, &rust_mc, true)
            .await
            .unwrap();
        let dt = t0.elapsed().as_secs_f64();
        let bp = rep.binpatch_report.as_ref().unwrap();
        println!(
            "=== PURE RUST FORGE 1.16.5 ({dt:.3}s) === procs={:?} slim={} extra={} renamed={} total={} patched={} added={} adler_ok={} adler_bad={} failed={}",
            rep.executed_processors, rep.slim_classes, rep.extra_entries, rep.renamed_classes,
            bp.total_patches, bp.patched_existing, bp.added_new, bp.checksum_matched, bp.checksum_mismatched, bp.failed_classes.len()
        );
    }

    /// 多版本实机对比测试：NeoForge 26.4 + Forge 1.16.5（免 JIT 混合）+ Forge 1.12.2。
    #[tokio::test]
    #[ignore]
    async fn bench_compare_multi_versions() {
        let base = Path::new("/tmp/forge-multi");
        let client = crate::meta::http_client();

        // 1. NeoForge 26.4.0.34-beta (100% PureRust, strict=true)
        {
            let official = base.join("official-neoforge-26.4");
            let rust_mc = base.join("rust-neoforge-26.4");
            let _ = std::fs::remove_dir_all(&rust_mc);
            std::fs::create_dir_all(rust_mc.join("versions/26.4")).unwrap();
            std::fs::copy(official.join("versions/26.4/26.4.json"), rust_mc.join("versions/26.4/26.4.json")).unwrap();
            std::fs::copy(official.join("versions/26.4/26.4.jar"), rust_mc.join("versions/26.4/26.4.jar")).unwrap();

            let installer_bytes = std::fs::read(base.join("neoforge-26.4-installer.jar")).unwrap();
            let t0 = std::time::Instant::now();
            let rep = run_forge_installer_native(&client, &installer_bytes, &rust_mc, true)
                .await
                .unwrap();
            let dt = t0.elapsed().as_secs_f64();
            let bp = rep.binpatch_report.as_ref().unwrap();
            println!(
                "=== NEOFORGE 26.4 ({dt:.3}s) === version={} procs={:?} total={} patched={} added={} adler_ok={} adler_bad={}",
                rep.version_id, rep.executed_processors, bp.total_patches, bp.patched_existing, bp.added_new, bp.checksum_matched, bp.checksum_mismatched
            );
            assert_eq!(bp.checksum_mismatched, 0);
        }

        // 2. Forge 1.16.5-36.2.42 (ZeroJitJvm fallback for SpecialSource -Xint + PureRust MCP_DATA/jarsplitter/binarypatcher, strict=true)
        {
            let official = base.join("official-forge-1.16.5");
            let rust_mc = base.join("rust-forge-1.16.5-xint");
            let _ = std::fs::remove_dir_all(&rust_mc);
            std::fs::create_dir_all(rust_mc.join("versions/1.16.5")).unwrap();
            std::fs::copy(official.join("versions/1.16.5/1.16.5.json"), rust_mc.join("versions/1.16.5/1.16.5.json")).unwrap();
            std::fs::copy(official.join("versions/1.16.5/1.16.5.jar"), rust_mc.join("versions/1.16.5/1.16.5.jar")).unwrap();
            // 仅复制输入库（mcp_config + SpecialSource 及其 classpath），不复制任何处理器输出
            let input_libs = [
                "libraries/de/oceanlabs/mcp/mcp_config/1.16.5-20210115.111550/mcp_config-1.16.5-20210115.111550.zip",
                "libraries/net/md-5/SpecialSource/1.8.5/SpecialSource-1.8.5.jar",
                "libraries/org/ow2/asm/asm-commons/6.1.1/asm-commons-6.1.1.jar",
                "libraries/net/sf/jopt-simple/jopt-simple/4.9/jopt-simple-4.9.jar",
                "libraries/com/google/guava/guava/20.0/guava-20.0.jar",
                "libraries/net/sf/opencsv/opencsv/2.3/opencsv-2.3.jar",
                "libraries/org/ow2/asm/asm-analysis/6.1.1/asm-analysis-6.1.1.jar",
                "libraries/org/ow2/asm/asm-tree/6.1.1/asm-tree-6.1.1.jar",
                "libraries/org/ow2/asm/asm/6.1.1/asm-6.1.1.jar",
            ];
            for rel in &input_libs {
                std::fs::create_dir_all(rust_mc.join(rel).parent().unwrap()).unwrap();
                std::fs::copy(official.join(rel), rust_mc.join(rel)).unwrap();
            }

            let installer_bytes = std::fs::read(base.join("forge-1.16.5-installer.jar")).unwrap();
            let t0 = std::time::Instant::now();
            let rep = run_forge_installer_with_strategy(
                &client,
                &installer_bytes,
                &rust_mc,
                RenameStrategy::ZeroJitJvm(PathBuf::from("java")),
                true,
            )
            .await
            .unwrap();
            let dt = t0.elapsed().as_secs_f64();
            let bp = rep.binpatch_report.as_ref().unwrap();
            println!(
                "=== FORGE 1.16.5 Zero-JIT ({dt:.3}s) === version={} procs={:?} slim={} extra={} total={} patched={} added={} adler_ok={} adler_bad={}",
                rep.version_id, rep.executed_processors, rep.slim_classes, rep.extra_entries,
                bp.total_patches, bp.patched_existing, bp.added_new, bp.checksum_matched, bp.checksum_mismatched
            );
            assert_eq!(bp.checksum_mismatched, 0);
        }

        // 3. Forge 1.12.2-14.23.5.2860 (100% PureRust, 0 processors)
        {
            let official = base.join("official-forge-1.12.2");
            let rust_mc = base.join("rust-forge-1.12.2");
            let _ = std::fs::remove_dir_all(&rust_mc);
            std::fs::create_dir_all(rust_mc.join("versions/1.12.2")).unwrap();
            std::fs::copy(official.join("versions/1.12.2/1.12.2.json"), rust_mc.join("versions/1.12.2/1.12.2.json")).unwrap();
            std::fs::copy(official.join("versions/1.12.2/1.12.2.jar"), rust_mc.join("versions/1.12.2/1.12.2.jar")).unwrap();

            let installer_bytes = std::fs::read(base.join("forge-1.12.2-installer.jar")).unwrap();
            let t0 = std::time::Instant::now();
            let rep = run_forge_installer_native(&client, &installer_bytes, &rust_mc, true)
                .await
                .unwrap();
            let dt = t0.elapsed().as_secs_f64();
            println!(
                "=== FORGE 1.12.2 ({dt:.3}s) === version={} legacy={} procs={:?}",
                rep.version_id, rep.is_legacy, rep.executed_processors
            );
        }
    }

    /// 实机全世代攻克对比测试：Forge 26.4.1 + Forge 1.21.1 + NeoForge 21.11.48（100% PureRust, strict=true）。
    #[tokio::test]
    #[ignore]
    async fn bench_compare_all_remaining_eras() {
        let base = Path::new("/tmp/forge-all");
        let client = crate::meta::http_client();

        // 1. Forge 26.4.1-68.0.0 (binarypatcher:1.3.4 --data --unpatched --store --marker)
        {
            let official = base.join("official-forge-26.4.1");
            let rust_mc = base.join("rust-forge-26.4.1");
            let _ = std::fs::remove_dir_all(&rust_mc);
            std::fs::create_dir_all(rust_mc.join("versions/26.4.1")).unwrap();
            std::fs::copy(official.join("versions/26.4.1/26.4.1.json"), rust_mc.join("versions/26.4.1/26.4.1.json")).unwrap();
            std::fs::copy(official.join("versions/26.4.1/26.4.1.jar"), rust_mc.join("versions/26.4.1/26.4.1.jar")).unwrap();

            let installer_bytes = std::fs::read(base.join("forge-26.4.1-installer.jar")).unwrap();
            let t0 = std::time::Instant::now();
            let rep = run_forge_installer_native(&client, &installer_bytes, &rust_mc, true)
                .await
                .unwrap();
            let dt = t0.elapsed().as_secs_f64();
            let bp = rep.binpatch_report.as_ref().unwrap();
            println!(
                "=== FORGE 26.4.1 ({dt:.3}s) === version={} procs={:?} total={} patched={} added={} adler_ok={} adler_bad={}",
                rep.version_id, rep.executed_processors, bp.total_patches, bp.patched_existing, bp.added_new, bp.checksum_matched, bp.checksum_mismatched
            );
            assert_eq!(bp.checksum_mismatched, 0);
        }

        // 2. Forge 1.21.1-52.0.40 (DOWNLOAD_MOJMAPS --sanitize + AutoRenamingTool --reverse --strip-sigs + binarypatcher --data --unpatched)
        {
            let official = base.join("official-forge-1.21.1");
            let rust_mc = base.join("rust-forge-1.21.1");
            let _ = std::fs::remove_dir_all(&rust_mc);
            std::fs::create_dir_all(rust_mc.join("versions/1.21.1")).unwrap();
            std::fs::copy(official.join("versions/1.21.1/1.21.1.json"), rust_mc.join("versions/1.21.1/1.21.1.json")).unwrap();
            std::fs::copy(official.join("versions/1.21.1/1.21.1.jar"), rust_mc.join("versions/1.21.1/1.21.1.jar")).unwrap();
            // 复用官方已下载的 sanitized mojmaps（避免重复拉外网）
            let moj_rel = "libraries/net/minecraft/client/1.21.1/client-1.21.1-mappings.tsrg";
            std::fs::create_dir_all(rust_mc.join(moj_rel).parent().unwrap()).unwrap();
            std::fs::copy(official.join(moj_rel), rust_mc.join(moj_rel)).unwrap();

            let installer_bytes = std::fs::read(base.join("forge-1.21.1-installer.jar")).unwrap();
            let t0 = std::time::Instant::now();
            let rep = run_forge_installer_native(&client, &installer_bytes, &rust_mc, true)
                .await
                .unwrap();
            let dt = t0.elapsed().as_secs_f64();
            let bp = rep.binpatch_report.as_ref().unwrap();
            println!(
                "=== FORGE 1.21.1 ({dt:.3}s) === version={} procs={:?} renamed={} total={} patched={} added={} adler_ok={} adler_bad={}",
                rep.version_id, rep.executed_processors, rep.renamed_classes, bp.total_patches, bp.patched_existing, bp.added_new, bp.checksum_matched, bp.checksum_mismatched
            );
            assert_eq!(bp.checksum_mismatched, 0);
        }

        // 3. NeoForge 21.11.48 (DOWNLOAD_MOJMAPS + PROCESS_MINECRAFT_JAR --input-mappings --neoform-data --apply-patches)
        {
            let official = base.join("official-neoforge-21.11");
            let rust_mc = base.join("rust-neoforge-21.11");
            let _ = std::fs::remove_dir_all(&rust_mc);
            std::fs::create_dir_all(rust_mc.join("versions/1.21.11")).unwrap();
            std::fs::copy(official.join("versions/1.21.11/1.21.11.json"), rust_mc.join("versions/1.21.11/1.21.11.json")).unwrap();
            std::fs::copy(official.join("versions/1.21.11/1.21.11.jar"), rust_mc.join("versions/1.21.11/1.21.11.jar")).unwrap();
            let moj_rel = "libraries/net/minecraft/client/1.21.11/client-1.21.11-mappings.txt";
            std::fs::create_dir_all(rust_mc.join(moj_rel).parent().unwrap()).unwrap();
            std::fs::copy(official.join(moj_rel), rust_mc.join(moj_rel)).unwrap();
            let nf_rel = "libraries/net/neoforged/neoform/1.21.11-20251209.172050/neoform-1.21.11-20251209.172050-mappings.tsrg.lzma";
            std::fs::create_dir_all(rust_mc.join(nf_rel).parent().unwrap()).unwrap();
            std::fs::copy(official.join(nf_rel), rust_mc.join(nf_rel)).unwrap();

            let installer_bytes = std::fs::read(base.join("neoforge-21.11-installer.jar")).unwrap();
            let t0 = std::time::Instant::now();
            let rep = run_forge_installer_native(&client, &installer_bytes, &rust_mc, true)
                .await
                .unwrap();
            let dt = t0.elapsed().as_secs_f64();
            let bp = rep.binpatch_report.as_ref().unwrap();
            println!(
                "=== NEOFORGE 21.11.48 ({dt:.3}s) === version={} procs={:?} renamed={} total={} patched={} added={} adler_ok={} adler_bad={}",
                rep.version_id, rep.executed_processors, rep.renamed_classes, bp.total_patches, bp.patched_existing, bp.added_new, bp.checksum_matched, bp.checksum_mismatched
            );
            assert_eq!(bp.checksum_mismatched, 0);
        }
    }
}
