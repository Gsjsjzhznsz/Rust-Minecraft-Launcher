//! 纯 Rust 实现 `binarypatcher`（Forge / NeoForge 1.13–1.21）与
//! `PROCESS_MINECRAFT_JAR`（NeoForge 26.x+ `NFPATCHBUNDLE001`）：
//! - 传统模式：解压 `data/client.lzma`（LZMA1 → ZIP），解析每条 `.binpatch`（v1），
//!   校验 clean `.class` 的 Adler-32，应用 GDiff（`0xD1 0xFF 0xD1 0xFF 0x04`）。
//! - 新版 NeoForge 26.x+ 模式：解压 `data/client.lzma`（LZMA1 → `NFPATCHBUNDLE001` 二进制包），
//!   直接基于原版 `minecraft.jar` 校验 Adler-32、应用 GDiff 修改并注入新增文件（含 `META-INF/neoforge.mods.toml`），
//!   剔除签名文件（`META-INF/*.SF|RSA|DSA|EC`），保留原版 `MANIFEST.MF` 与所有未修改资源。

use crate::error::{Error, Result};
use crate::modkit::forge_native::jarsplitter::forge_fixed_datetime;
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read, Write};
use std::path::Path;
use zip::write::SimpleFileOptions;
use zip::CompressionMethod;

const GDIFF_MAGIC: [u8; 5] = [0xD1, 0xFF, 0xD1, 0xFF, 0x04];
const NF_PATCH_BUNDLE_MAGIC: &[u8; 16] = b"NFPATCHBUNDLE001";

#[derive(Debug, Clone)]
pub struct BinPatchEntry {
    pub version: u8,
    pub obf_name: String,
    pub srg_name: String,
    pub exists: bool,
    pub input_checksum: u32,
    pub patch_bytes: Vec<u8>,
}

#[derive(Debug, Clone, Default)]
pub struct BinPatchReport {
    pub total_patches: usize,
    pub patched_existing: usize,
    pub added_new: usize,
    pub checksum_matched: usize,
    pub checksum_mismatched: usize,
    pub failed_classes: Vec<String>,
}

/// 标准 Adler-32（与 `java.util.zip.Adler32` 一致，按 zlib NMAX=5552 分块加速）。
pub fn adler32(data: &[u8]) -> u32 {
    const MOD_ADLER: u32 = 65521;
    const NMAX: usize = 5552;
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for chunk in data.chunks(NMAX) {
        for &byte in chunk {
            a += byte as u32;
            b += a;
        }
        a %= MOD_ADLER;
        b %= MOD_ADLER;
    }
    (b << 16) | a
}

/// 解压 LZMA1（`.lzma` / LZMA_ALONE）字节流。
pub fn decompress_lzma1(input: &[u8]) -> Result<Vec<u8>> {
    let stream = liblzma::stream::Stream::new_lzma_decoder(u64::MAX)
        .map_err(|e| Error::Other(format!("初始化 LZMA1 解码器失败: {e}")))?;
    let mut dec = liblzma::read::XzDecoder::new_stream(Cursor::new(input), stream);
    let mut out = Vec::new();
    dec.read_to_end(&mut out)
        .map_err(|e| Error::Other(format!("解压 client.lzma 失败: {e}")))?;
    Ok(out)
}

/// 解析单条 `.binpatch` 二进制记录（Forge v1 格式）。
pub fn parse_binpatch(data: &[u8]) -> Result<BinPatchEntry> {
    let mut pos = 0usize;
    let version = read_u8(data, &mut pos)?;
    if version != 1 {
        return Err(Error::Other(format!("不支持的 binpatch 版本: {version}")));
    }
    let obf_name = read_modified_utf8(data, &mut pos)?;
    let srg_name = read_modified_utf8(data, &mut pos)?;
    let exists = read_u8(data, &mut pos)? != 0;
    let input_checksum = if exists {
        read_u32_be(data, &mut pos)?
    } else {
        0
    };
    let patch_len = read_u32_be(data, &mut pos)? as usize;
    if pos + patch_len > data.len() {
        return Err(Error::Other(format!(
            "binpatch({srg_name}) 长度越界: need {}, have {}",
            patch_len,
            data.len() - pos
        )));
    }
    let patch_bytes = data[pos..pos + patch_len].to_vec();
    Ok(BinPatchEntry {
        version,
        obf_name,
        srg_name,
        exists,
        input_checksum,
        patch_bytes,
    })
}

/// 应用标准 GDiff 补丁（`0xD1 0xFF 0xD1 0xFF 0x04`）。
pub fn apply_gdiff(base: &[u8], patch: &[u8]) -> Result<Vec<u8>> {
    if patch.len() < 5 || patch[..5] != GDIFF_MAGIC {
        return Err(Error::Other("GDiff 魔数不匹配".into()));
    }
    let mut pos = 5usize;
    let mut out = Vec::with_capacity(base.len().max(patch.len()));

    loop {
        if pos >= patch.len() {
            break;
        }
        let op = patch[pos];
        pos += 1;
        match op {
            0 => break,
            1..=246 => {
                let len = op as usize;
                copy_slice(patch, &mut pos, len, &mut out)?;
            }
            247 => {
                let len = read_u16_be(patch, &mut pos)? as usize;
                copy_slice(patch, &mut pos, len, &mut out)?;
            }
            248 => {
                let len = read_u32_be(patch, &mut pos)? as usize;
                copy_slice(patch, &mut pos, len, &mut out)?;
            }
            249 => {
                let off = read_u16_be(patch, &mut pos)? as usize;
                let len = read_u8(patch, &mut pos)? as usize;
                copy_base(base, off, len, &mut out)?;
            }
            250 => {
                let off = read_u16_be(patch, &mut pos)? as usize;
                let len = read_u16_be(patch, &mut pos)? as usize;
                copy_base(base, off, len, &mut out)?;
            }
            251 => {
                let off = read_u16_be(patch, &mut pos)? as usize;
                let len = read_u32_be(patch, &mut pos)? as usize;
                copy_base(base, off, len, &mut out)?;
            }
            252 => {
                let off = read_u32_be(patch, &mut pos)? as usize;
                let len = read_u8(patch, &mut pos)? as usize;
                copy_base(base, off, len, &mut out)?;
            }
            253 => {
                let off = read_u32_be(patch, &mut pos)? as usize;
                let len = read_u16_be(patch, &mut pos)? as usize;
                copy_base(base, off, len, &mut out)?;
            }
            254 => {
                let off = read_u32_be(patch, &mut pos)? as usize;
                let len = read_u32_be(patch, &mut pos)? as usize;
                copy_base(base, off, len, &mut out)?;
            }
            255 => {
                let off = read_u64_be(patch, &mut pos)? as usize;
                let len = read_u32_be(patch, &mut pos)? as usize;
                copy_base(base, off, len, &mut out)?;
            }
        }
    }
    Ok(out)
}

/// `binarypatcher` 扩展选项（覆盖 Forge 1.21+ `--data --unpatched` 与 Forge 26.x+ `--store --marker`）。
#[derive(Debug, Clone, Default)]
pub struct BinPatchOptions {
    pub include_data: bool,
    pub include_unpatched: bool,
    pub store: bool,
    pub marker: Option<String>,
    pub strict_checksum: bool,
}

/// 等价 `binarypatcher --clean <clean_jar> --output <output_jar> --apply <patch_lzma>`。
pub fn apply_binpatches(
    clean_jar: &Path,
    patch_lzma: &Path,
    output_jar: &Path,
    strict_checksum: bool,
) -> Result<BinPatchReport> {
    apply_binpatches_with_options(
        clean_jar,
        patch_lzma,
        output_jar,
        &BinPatchOptions {
            strict_checksum,
            ..Default::default()
        },
    )
}

/// 带完整 CLI 开关的 `binarypatcher`（支持 `--data`、`--unpatched`、`--store`、`--marker`）。
pub fn apply_binpatches_with_options(
    clean_jar: &Path,
    patch_lzma: &Path,
    output_jar: &Path,
    options: &BinPatchOptions,
) -> Result<BinPatchReport> {
    let strict_checksum = options.strict_checksum;
    // 1. 读入 clean_jar 所有条目（保留原始顺序以便 --data/--unpatched 输出）
    let clean_file = std::fs::File::open(clean_jar)
        .map_err(|e| Error::Other(format!("binarypatcher 无法打开 clean jar: {e}")))?;
    let mut clean_zip = zip::ZipArchive::new(clean_file)
        .map_err(|e| Error::Other(format!("clean jar 不是有效 ZIP: {e}")))?;
    let mut clean_order: Vec<String> = Vec::with_capacity(clean_zip.len());
    let mut clean_entries: HashMap<String, Vec<u8>> = HashMap::with_capacity(clean_zip.len());
    for i in 0..clean_zip.len() {
        let mut entry = clean_zip.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_string();
        let mut bytes = Vec::with_capacity(entry.size() as usize);
        entry.read_to_end(&mut bytes)?;
        clean_order.push(name.clone());
        clean_entries.insert(name, bytes);
    }

    // 2. 解压 patch_lzma → ZIP
    let lzma_bytes = std::fs::read(patch_lzma)
        .map_err(|e| Error::Other(format!("无法读取 binpatch 文件: {e}")))?;
    let patch_zip_bytes = decompress_lzma1(&lzma_bytes)?;
    let mut patch_zip = zip::ZipArchive::new(Cursor::new(patch_zip_bytes))
        .map_err(|e| Error::Other(format!("client.lzma 解压后不是有效 ZIP: {e}")))?;

    if let Some(p) = output_jar.parent() {
        std::fs::create_dir_all(p)?;
    }
    let mut out_zip = zip::ZipWriter::new(std::fs::File::create(output_jar)?);
    let comp = if options.store {
        CompressionMethod::Stored
    } else {
        CompressionMethod::Deflated
    };
    let opts = SimpleFileOptions::default()
        .compression_method(comp)
        .last_modified_time(forge_fixed_datetime());

    let mut report = BinPatchReport::default();
    let mut handled_classes: HashSet<String> = HashSet::new();

    for i in 0..patch_zip.len() {
        let mut entry = patch_zip.by_index(i)?;
        if entry.is_dir() || !entry.name().ends_with(".binpatch") {
            continue;
        }
        let mut raw = Vec::new();
        entry.read_to_end(&mut raw)?;
        let bp = parse_binpatch(&raw)?;
        report.total_patches += 1;

        let class_path = format!("{}.class", bp.srg_name);
        handled_classes.insert(class_path.clone());
        let patched_bytes = if bp.exists {
            let Some(base) = clean_entries.get(&class_path) else {
                if strict_checksum {
                    return Err(Error::Other(format!(
                        "binarypatcher 缺少基类: {class_path}"
                    )));
                }
                report.failed_classes.push(class_path);
                continue;
            };
            let actual = adler32(base);
            if actual == bp.input_checksum {
                report.checksum_matched += 1;
            } else {
                report.checksum_mismatched += 1;
                if strict_checksum {
                    return Err(Error::Other(format!(
                        "binarypatcher Adler-32 不匹配 ({class_path}): expected=0x{:08x}, actual=0x{:08x}",
                        bp.input_checksum, actual
                    )));
                }
            }
            if bp.patch_bytes.is_empty() {
                // 空补丁表示该类在补丁包中被删除/跳过，官方 binarypatcher 不写入输出 JAR
                continue;
            }
            match apply_gdiff(base, &bp.patch_bytes) {
                Ok(b) => {
                    report.patched_existing += 1;
                    b
                }
                Err(e) => {
                    if strict_checksum {
                        return Err(e);
                    }
                    report.failed_classes.push(class_path);
                    continue;
                }
            }
        } else {
            let b = apply_gdiff(&[], &bp.patch_bytes)?;
            report.added_new += 1;
            b
        };

        out_zip.start_file(&class_path, opts)?;
        out_zip.write_all(&patched_bytes)?;
    }

    // 3. 若开启 --unpatched 或 --data，补齐未修改类及非 .class 资源（剔除数字签名文件）
    if options.include_unpatched || options.include_data {
        for name in clean_order {
            let is_class = name.ends_with(".class");
            if is_class {
                if !options.include_unpatched || handled_classes.contains(&name) {
                    continue;
                }
            } else {
                if !options.include_data || is_jar_signature_file(&name) {
                    continue;
                }
            }
            if let Some(bytes) = clean_entries.get(&name) {
                out_zip.start_file(&name, opts)?;
                if name.eq_ignore_ascii_case("META-INF/MANIFEST.MF") {
                    out_zip.write_all(&strip_manifest_digests(bytes))?;
                } else {
                    out_zip.write_all(bytes)?;
                }
            }
        }
    }

    // 4. 若指定 --marker（如 Forge 26.x+ `.forge_patched_minecraft`），写入 0 字节标记文件
    if let Some(marker) = &options.marker {
        if !marker.is_empty() {
            out_zip.start_file(marker, opts)?;
        }
    }

    out_zip.finish()?;
    Ok(report)
}

/// 剥离 `META-INF/MANIFEST.MF` 中逐条目的签名摘要段（保留主节 `Manifest-Version` / `Main-Class` 等）。
pub(crate) fn strip_manifest_digests(bytes: &[u8]) -> Vec<u8> {
    if let Some(pos) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
        return bytes[..pos + 4].to_vec();
    }
    if let Some(pos) = bytes.windows(2).position(|w| w == b"\n\n") {
        return bytes[..pos + 2].to_vec();
    }
    bytes.to_vec()
}

/// 判断是否为 JAR 数字签名文件（修改 JAR 内容后必须剔除，保留 `MANIFEST.MF`）。
pub(crate) fn is_jar_signature_file(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("META-INF/") else {
        return false;
    };
    if rest.contains('/') {
        return false;
    }
    let upper = rest.to_ascii_uppercase();
    upper.ends_with(".SF")
        || upper.ends_with(".RSA")
        || upper.ends_with(".DSA")
        || upper.ends_with(".EC")
}

/// 等价 NeoForge 26.x+ `installertools --task PROCESS_MINECRAFT_JAR --input <mc_jar> --output <out> --apply-patches <client.lzma>`。
///
/// 解析 LZMA1 解压后的 `NFPATCHBUNDLE001` 补丁包：
/// - `op & 0x01`: client 侧生效
/// - `op & 0x08`: `1` = 修改已有条目（`input_adler32: u32 BE` + `data_len: u32 BE` + GDiff），
///                `0` = 新增条目（无校验和，`data_len: u32 BE` + 原始字节）。
pub fn apply_neoforge_patch_bundle(
    input_jar: &Path,
    patch_lzma: &Path,
    output_jar: &Path,
    strict_checksum: bool,
) -> Result<BinPatchReport> {
    apply_neoforge_patch_bundle_with_mc_version(input_jar, patch_lzma, output_jar, strict_checksum, None)
}

pub fn apply_neoforge_patch_bundle_with_mc_version(
    input_jar: &Path,
    patch_lzma: &Path,
    output_jar: &Path,
    strict_checksum: bool,
    mc_version: Option<&str>,
) -> Result<BinPatchReport> {
    let raw_patch = std::fs::read(patch_lzma)
        .map_err(|e| Error::Other(format!("无法读取 NeoForge 补丁包: {e}")))?;
    let bundle = if raw_patch.starts_with(NF_PATCH_BUNDLE_MAGIC) {
        raw_patch
    } else {
        decompress_lzma1(&raw_patch)?
    };

    if bundle.len() < 21 || &bundle[..16] != NF_PATCH_BUNDLE_MAGIC {
        return Err(Error::Other(
            "NeoForge 补丁包魔数不匹配（预期 NFPATCHBUNDLE001）".into(),
        ));
    }
    let mut pos = 16usize;
    let entry_count = read_u32_be(&bundle, &mut pos)? as usize;
    let _header_flags = read_u8(&bundle, &mut pos)?;

    let mut modifications: HashMap<String, (u32, Vec<u8>)> = HashMap::with_capacity(entry_count);
    let mut additions: Vec<(String, Vec<u8>)> = Vec::new();
    let mut addition_paths: HashSet<String> = HashSet::new();
    let mut deletions: HashSet<String> = HashSet::new();
    let mut report = BinPatchReport::default();

    for _ in 0..entry_count {
        let op = read_u8(&bundle, &mut pos)?;
        let path = read_modified_utf8(&bundle, &mut pos)?;
        let is_client = (op & 0x01) != 0;
        let action = (op >> 3) & 0x03; // 0 = ADD, 1 = MODIFY, 2 = DELETE
        let is_modify = action == 1;
        let is_delete = action == 2;

        let expected_adler = if is_modify {
            read_u32_be(&bundle, &mut pos)?
        } else {
            0
        };
        let data_len = read_u32_be(&bundle, &mut pos)? as usize;
        if pos + data_len > bundle.len() {
            return Err(Error::Other(format!(
                "NFPATCHBUNDLE001({path}) 长度越界: need {}, have {}",
                data_len,
                bundle.len() - pos
            )));
        }
        let payload = &bundle[pos..pos + data_len];
        pos += data_len;

        if !is_client {
            continue;
        }
        report.total_patches += 1;
        if is_delete {
            deletions.insert(path);
        } else if is_modify {
            modifications.insert(path, (expected_adler, payload.to_vec()));
        } else {
            addition_paths.insert(path.clone());
            additions.push((path, payload.to_vec()));
        }
    }

    let in_file = std::fs::File::open(input_jar)
        .map_err(|e| Error::Other(format!("PROCESS_MINECRAFT_JAR 无法打开原版 JAR: {e}")))?;
    let mut in_zip = zip::ZipArchive::new(in_file)
        .map_err(|e| Error::Other(format!("原版 JAR 不是有效 ZIP: {e}")))?;

    if let Some(p) = output_jar.parent() {
        std::fs::create_dir_all(p)?;
    }
    let mut out_zip = zip::ZipWriter::new(std::fs::File::create(output_jar)?);
    let opts = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(forge_fixed_datetime());

    for i in 0..in_zip.len() {
        let mut entry = in_zip.by_index(i)?;
        let name = entry.name().to_string();
        if entry.is_dir() {
            out_zip.add_directory(&name, opts)?;
            continue;
        }
        if is_jar_signature_file(&name) || deletions.contains(&name) || addition_paths.contains(&name) {
            continue;
        }

        let mut bytes = Vec::with_capacity(entry.size() as usize);
        entry.read_to_end(&mut bytes)?;

        if let Some((expected_adler, patch_bytes)) = modifications.remove(&name) {
            let actual = adler32(&bytes);
            if actual == expected_adler {
                report.checksum_matched += 1;
            } else {
                report.checksum_mismatched += 1;
                if strict_checksum {
                    return Err(Error::Other(format!(
                        "PROCESS_MINECRAFT_JAR Adler-32 不匹配 ({name}): expected=0x{:08x}, actual=0x{:08x}",
                        expected_adler, actual
                    )));
                }
            }
            let patched = match apply_gdiff(&bytes, &patch_bytes) {
                Ok(b) => {
                    report.patched_existing += 1;
                    b
                }
                Err(e) => {
                    if strict_checksum {
                        return Err(e);
                    }
                    report.failed_classes.push(name);
                    continue;
                }
            };
            out_zip.start_file(&name, opts)?;
            out_zip.write_all(&patched)?;
        } else {
            out_zip.start_file(&name, opts)?;
            if name.eq_ignore_ascii_case("META-INF/MANIFEST.MF") {
                out_zip.write_all(&strip_manifest_digests(&bytes))?;
            } else {
                out_zip.write_all(&bytes)?;
            }
        }
    }

    if !modifications.is_empty() {
        let mut missing: Vec<String> = modifications.into_keys().collect();
        missing.sort();
        if strict_checksum {
            return Err(Error::Other(format!(
                "PROCESS_MINECRAFT_JAR 缺少 {} 个待补丁原版文件（首个: {}）",
                missing.len(),
                missing[0]
            )));
        }
        report.failed_classes.extend(missing);
    }

    let has_mods_toml = addition_paths.contains("META-INF/neoforge.mods.toml");
    for (path, bytes) in additions {
        out_zip.start_file(&path, opts)?;
        out_zip.write_all(&bytes)?;
        report.added_new += 1;
    }
    if !has_mods_toml {
        if let Some(mc_ver) = mc_version {
            let toml = format!(
                "modLoader=\"minecraft\"\nlicense=\"Minecraft EULA\"\n[[mods]]\nmodId=\"minecraft\"\nversion=\"{mc_ver}\"\ndisplayName=\"Minecraft\"\nauthors=\"Mojang Studios\"\ndescription=\"\"\n"
            );
            out_zip.start_file("META-INF/neoforge.mods.toml", opts)?;
            out_zip.write_all(toml.as_bytes())?;
            report.added_new += 1;
        }
    }

    out_zip.finish()?;
    Ok(report)
}

fn read_u8(data: &[u8], pos: &mut usize) -> Result<u8> {
    if *pos >= data.len() {
        return Err(Error::Other("二进制流意外 EOF (u8)".into()));
    }
    let v = data[*pos];
    *pos += 1;
    Ok(v)
}

fn read_u16_be(data: &[u8], pos: &mut usize) -> Result<u16> {
    if *pos + 2 > data.len() {
        return Err(Error::Other("二进制流意外 EOF (u16)".into()));
    }
    let v = u16::from_be_bytes([data[*pos], data[*pos + 1]]);
    *pos += 2;
    Ok(v)
}

fn read_u32_be(data: &[u8], pos: &mut usize) -> Result<u32> {
    if *pos + 4 > data.len() {
        return Err(Error::Other("二进制流意外 EOF (u32)".into()));
    }
    let v = u32::from_be_bytes([data[*pos], data[*pos + 1], data[*pos + 2], data[*pos + 3]]);
    *pos += 4;
    Ok(v)
}

fn read_u64_be(data: &[u8], pos: &mut usize) -> Result<u64> {
    if *pos + 8 > data.len() {
        return Err(Error::Other("二进制流意外 EOF (u64)".into()));
    }
    let mut arr = [0u8; 8];
    arr.copy_from_slice(&data[*pos..*pos + 8]);
    *pos += 8;
    Ok(u64::from_be_bytes(arr))
}

fn read_modified_utf8(data: &[u8], pos: &mut usize) -> Result<String> {
    let len = read_u16_be(data, pos)? as usize;
    if *pos + len > data.len() {
        return Err(Error::Other("Modified UTF-8 越界".into()));
    }
    let s = String::from_utf8_lossy(&data[*pos..*pos + len]).into_owned();
    *pos += len;
    Ok(s)
}

fn copy_slice(src: &[u8], pos: &mut usize, len: usize, out: &mut Vec<u8>) -> Result<()> {
    if *pos + len > src.len() {
        return Err(Error::Other("GDiff 字面量拷贝越界".into()));
    }
    out.extend_from_slice(&src[*pos..*pos + len]);
    *pos += len;
    Ok(())
}

fn copy_base(base: &[u8], off: usize, len: usize, out: &mut Vec<u8>) -> Result<()> {
    if off + len > base.len() {
        return Err(Error::Other(format!(
            "GDiff 基类拷贝越界: off={off} len={len} base_len={}",
            base.len()
        )));
    }
    out.extend_from_slice(&base[off..off + len]);
    Ok(())
}
