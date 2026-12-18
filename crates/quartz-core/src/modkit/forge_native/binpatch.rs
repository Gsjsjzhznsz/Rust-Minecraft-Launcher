//! 纯 Rust 实现 `binarypatcher`：
//! 解压 Forge/NeoForge `data/client.lzma`（LZMA1 → ZIP），解析每条 `.binpatch`（v1），
//! 校验 clean `.class` 的 Adler-32，应用 GDiff（`0xD1 0xFF 0xD1 0xFF 0x04`）生成补丁后的
//! `forge-*-client.jar` / `neoforge-*-client.jar`。

use crate::error::{Error, Result};
use crate::modkit::forge_native::jarsplitter::forge_fixed_datetime;
use std::collections::HashMap;
use std::io::{Cursor, Read, Write};
use std::path::Path;
use zip::write::SimpleFileOptions;
use zip::CompressionMethod;

const GDIFF_MAGIC: [u8; 5] = [0xD1, 0xFF, 0xD1, 0xFF, 0x04];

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

/// 标准 Adler-32（与 `java.util.zip.Adler32` 一致）。
pub fn adler32(data: &[u8]) -> u32 {
    const MOD_ADLER: u32 = 65521;
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &byte in data {
        a = (a + byte as u32) % MOD_ADLER;
        b = (b + a) % MOD_ADLER;
    }
    (b << 16) | a
}

/// 解压 LZMA1（`.lzma` / LZMA_ALONE）字节流。
pub fn decompress_lzma1(input: &[u8]) -> Result<Vec<u8>> {
    let stream = xz2::stream::Stream::new_lzma_decoder(u64::MAX)
        .map_err(|e| Error::Other(format!("初始化 LZMA1 解码器失败: {e}")))?;
    let mut dec = xz2::read::XzDecoder::new_stream(Cursor::new(input), stream);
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

/// 等价 `binarypatcher --clean <clean_jar> --output <output_jar> --apply <patch_lzma>`。
pub fn apply_binpatches(
    clean_jar: &Path,
    patch_lzma: &Path,
    output_jar: &Path,
    strict_checksum: bool,
) -> Result<BinPatchReport> {
    // 1. 读入 clean_jar 所有 .class 字节
    let clean_file = std::fs::File::open(clean_jar)
        .map_err(|e| Error::Other(format!("binarypatcher 无法打开 clean jar: {e}")))?;
    let mut clean_zip = zip::ZipArchive::new(clean_file)
        .map_err(|e| Error::Other(format!("clean jar 不是有效 ZIP: {e}")))?;
    let mut clean_classes: HashMap<String, Vec<u8>> = HashMap::with_capacity(clean_zip.len());
    for i in 0..clean_zip.len() {
        let mut entry = clean_zip.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_string();
        let mut bytes = Vec::with_capacity(entry.size() as usize);
        entry.read_to_end(&mut bytes)?;
        clean_classes.insert(name, bytes);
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
    let opts = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(forge_fixed_datetime());

    let mut report = BinPatchReport::default();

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
        let patched_bytes = if bp.exists {
            let Some(base) = clean_classes.get(&class_path) else {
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
