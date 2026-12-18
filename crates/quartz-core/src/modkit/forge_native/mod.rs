//! 通用纯 Rust Forge / NeoForge 免 JIT 注入引擎。
//!
//! 整合 6 个标准处理器：
//! 1. `MCP_DATA`（解包 `mcp_config.zip` / `neoform.zip` 映射）
//! 2. `DOWNLOAD_MOJMAPS`（拉取 Mojang 官方映射）
//! 3. `MERGE_MAPPING`（合并 TSRG2 + ProGuard 映射）
//! 4. `jarsplitter`（拆分 `client.jar` → `slim.jar` + `extra.jar`）
//! 5. `class_renamer`（纯 Rust JVM 字节码重命名，等价 `AutoRenamingTool`）
//! 6. `binarypatcher`（纯 Rust LZMA1 + BINPATCH v1 + GDiff + Adler-32 补丁注入）

pub mod binpatch;
pub mod class_renamer;
pub mod jarsplitter;
pub mod mappings;

use crate::error::{Error, Result};
use crate::modkit::forge_installer::{
    inspect_installer_zip, maven_coord_to_path, unpack_installer_without_jvm, InstallerKind,
    ModernInstallProfile,
};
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
    /// 纯 Rust JVM 字节码重命名（零 JVM；若后续存在 GDiff 严格 Adler-32 补丁可能因常量池布局差异不匹配）。
    PureRust,
    /// 免 JIT 混合模式：其余 5 步 100% 纯 Rust，仅 `AutoRenamingTool` 用 `java -Xint`（纯解释执行、零 JIT）
    /// 保证与 ASM `ClassWriter` 常量池字节布局 100% 一致，使 `binarypatcher` 通过 100% Adler-32 严格校验。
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

    let libs_dir = mc_dir.join("libraries");
    let vdir = mc_dir.join("versions").join(&profile.version);
    let data_dir = vdir.join("installer-data");
    let mc_jar = mc_dir
        .join("versions")
        .join(&profile.minecraft)
        .join(format!("{}.jar", profile.minecraft));

    // 仅拉取纯 Rust 处理器实际读取的输入库（如 mcp_config.zip / neoform.zip）；
    // 游戏运行期库由上层并发下载计划负责，避免串行阻塞。
    let need_art_jar = matches!(rename_strategy, RenameStrategy::ZeroJitJvm(_));
    for lib in &unpack.required_libraries {
        let lower = lib.coord.to_ascii_lowercase();
        let needed = lower.contains("mcp_config")
            || lower.contains("neoform")
            || (need_art_jar && lower.contains("autorenamingtool"));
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
            .map(|a| resolve_arg(a, &profile, &libs_dir, &data_dir, &mc_jar))
            .collect();

        let jar_lower = proc.jar.to_ascii_lowercase();
        let task_name = find_flag(&resolved_args, "--task").unwrap_or_default();

        if jar_lower.contains("installertools") && task_name == "MCP_DATA" {
            let input = req_flag(&resolved_args, "--input")?;
            let output = req_flag(&resolved_args, "--output")?;
            let key = find_flag(&resolved_args, "--key").unwrap_or("mappings");
            mappings::extract_mcp_data(Path::new(input), key, Path::new(output))?;
            report.executed_processors.push("MCP_DATA".into());
        } else if jar_lower.contains("installertools") && task_name == "DOWNLOAD_MOJMAPS" {
            let mc_ver = find_flag(&resolved_args, "--version").unwrap_or(&profile.minecraft);
            let output = req_flag(&resolved_args, "--output")?;
            download_mojmaps(client, mc_dir, mc_ver, Path::new(output)).await?;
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
                    let map_set = match &cached_merged_mappings {
                        Some(m) => m.clone(),
                        None => mappings::parse_tsrg(&std::fs::read_to_string(names_p)?)?,
                    };
                    let r = class_renamer::rename_jar(
                        Path::new(input),
                        Path::new(output),
                        &map_set,
                        src_fix,
                    )?;
                    report.renamed_classes = r.renamed_classes;
                    report.executed_processors.push("class_renamer".into());
                }
                RenameStrategy::ZeroJitJvm(java_bin) => {
                    let jar_rel = maven_coord_to_path(&proc.jar)?;
                    let jar_path = libs_dir.join(&jar_rel);
                    let java_bin = java_bin.clone();
                    let args_owned = resolved_args.clone();
                    let output_cmd = tokio::task::spawn_blocking(move || {
                        std::process::Command::new(&java_bin)
                            .arg("-Xint")
                            .arg("-jar")
                            .arg(&jar_path)
                            .args(&args_owned)
                            .output()
                    })
                    .await
                    .map_err(|e| Error::Other(format!("AutoRenamingTool(-Xint) 任务异常: {e}")))??;
                    if !output_cmd.status.success() {
                        return Err(Error::Other(format!(
                            "AutoRenamingTool(-Xint) 退出码 {}: {}",
                            output_cmd.status.code().unwrap_or(-1),
                            String::from_utf8_lossy(&output_cmd.stderr)
                        )));
                    }
                    report
                        .executed_processors
                        .push("AutoRenamingTool(-Xint)".into());
                }
            }
        } else if jar_lower.contains("binarypatcher") {
            let clean = req_flag(&resolved_args, "--clean")?;
            let output = req_flag(&resolved_args, "--output")?;
            let apply = req_flag(&resolved_args, "--apply")?;
            let bp = binpatch::apply_binpatches(
                Path::new(clean),
                Path::new(apply),
                Path::new(output),
                strict_binpatch_checksum,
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

async fn download_mojmaps(
    client: &reqwest::Client,
    mc_dir: &Path,
    mc_version: &str,
    output: &Path,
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
    std::fs::write(output, bytes)?;
    Ok(())
}

fn resolve_arg(
    raw: &str,
    profile: &ModernInstallProfile,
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
        // 复用已下载的 mcp_config.zip 与 client-mappings.txt（仅纯输入文件，不含任何处理器产物）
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
        println!("slim_classes={} extra_entries={} renamed_classes={}", report.slim_classes, report.extra_entries, report.renamed_classes);
        let bp = report.binpatch_report.as_ref().unwrap();
        println!(
            "binpatch (on pure-rust srg, strict=true): total={} patched={} added={} adler_match={} adler_mismatch={} failed={}",
            bp.total_patches, bp.patched_existing, bp.added_new, bp.checksum_matched, bp.checksum_mismatched, bp.failed_classes.len()
        );
        assert_eq!(bp.checksum_matched, 1408);
        assert_eq!(bp.checksum_mismatched, 0);

        // 分别计时各个阶段（单阶段精确微基准）
        let t_split = std::time::Instant::now();
        let slim_path = rust_mc.join("libraries/net/minecraft/client/1.20.1-20230612.114412/client-1.20.1-20230612.114412-slim.jar");
        let extra_path = rust_mc.join("libraries/net/minecraft/client/1.20.1-20230612.114412/client-1.20.1-20230612.114412-extra.jar");
        let srg_path = rust_mc.join("libraries/net/minecraft/client/1.20.1-20230612.114412/client-1.20.1-20230612.114412-srg.jar");
        let merged_path = rust_mc.join("libraries/de/oceanlabs/mcp/mcp_config/1.20.1-20230612.114412/mcp_config-1.20.1-20230612.114412-mappings-merged.txt");
        let merged = mappings::parse_tsrg(&std::fs::read_to_string(&merged_path).unwrap()).unwrap();
        let _ = jarsplitter::split_jar(&rust_mc.join("versions/1.20.1/1.20.1.jar"), &slim_path, &extra_path, &merged.class_set()).unwrap();
        let dt_split = t_split.elapsed().as_secs_f64();

        let t_rename = std::time::Instant::now();
        let _ = class_renamer::rename_jar(&slim_path, &srg_path, &merged, true).unwrap();
        let dt_rename = t_rename.elapsed().as_secs_f64();

        let t_bp = std::time::Instant::now();
        let patch_lzma_b = rust_mc.join("versions/1.20.1-forge-47.3.0/installer-data/client.lzma");
        let client_out = rust_mc.join("libraries/net/minecraftforge/forge/1.20.1-47.3.0/forge-1.20.1-47.3.0-client.jar");
        let _ = binpatch::apply_binpatches(&srg_path, &patch_lzma_b, &client_out, true).unwrap();
        let dt_bp = t_bp.elapsed().as_secs_f64();
        println!("STAGE_TIMINGS: jarsplitter={dt_split:.3}s class_renamer={dt_rename:.3}s binarypatcher={dt_bp:.3}s");

        // 单独验证纯 Rust binarypatcher 对官方 srg.jar 的字节级保真度
        let official_srg = official_mc.join("libraries/net/minecraft/client/1.20.1-20230612.114412/client-1.20.1-20230612.114412-srg.jar");
        let patch_lzma = rust_mc.join("versions/1.20.1-forge-47.3.0/installer-data/client.lzma");
        let rust_patched_from_official_srg = Path::new("/tmp/forge-bench/rust-patched-from-official-srg.jar");
        let bp_exact = binpatch::apply_binpatches(&official_srg, &patch_lzma, rust_patched_from_official_srg, true).unwrap();
        println!(
            "binpatch (on official srg, strict=true): total={} patched={} added={} adler_match={} adler_mismatch={}",
            bp_exact.total_patches, bp_exact.patched_existing, bp_exact.added_new, bp_exact.checksum_matched, bp_exact.checksum_mismatched
        );
    }
}
