//! 纯 Rust 实现 `jarsplitter`：按映射表类集合将 Minecraft `client.jar` 拆分为
//! `slim.jar`（待重命名的游戏类）与 `extra.jar`（资源文件及未映射类）。

use crate::error::{Error, Result};
use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::Path;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime};

/// Forge `jarsplitter` / `binarypatcher` 固定使用的确定性 ZIP 时间戳（1989-11-26 00:00:00）。
pub fn forge_fixed_datetime() -> DateTime {
    DateTime::from_date_and_time(1989, 11, 26, 0, 0, 0).unwrap_or_default()
}

/// 将 `input_jar` 拆分为 `slim_out` 与 `extra_out`。
/// 返回 `(slim_count, extra_count)`。
pub fn split_jar(
    input_jar: &Path,
    slim_out: &Path,
    extra_out: &Path,
    allowed_classes: &HashSet<String>,
) -> Result<(usize, usize)> {
    let infile = std::fs::File::open(input_jar)
        .map_err(|e| Error::Other(format!("jarsplitter 无法打开 {}: {e}", input_jar.display())))?;
    let mut zin = zip::ZipArchive::new(infile)
        .map_err(|e| Error::Other(format!("jarsplitter ZIP 解析失败: {e}")))?;

    if let Some(p) = slim_out.parent() {
        std::fs::create_dir_all(p)?;
    }
    if let Some(p) = extra_out.parent() {
        std::fs::create_dir_all(p)?;
    }

    let mut slim_zip = zip::ZipWriter::new(std::fs::File::create(slim_out)?);
    let mut extra_zip = zip::ZipWriter::new(std::fs::File::create(extra_out)?);

    let opts = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(forge_fixed_datetime());

    let mut slim_count = 0usize;
    let mut extra_count = 0usize;
    let mut buf = Vec::with_capacity(64 * 1024);

    for i in 0..zin.len() {
        let mut entry = zin
            .by_index(i)
            .map_err(|e| Error::Other(format!("jarsplitter 读取条目失败: {e}")))?;
        let name = entry.name().to_string();
        if entry.is_dir() {
            continue;
        }
        buf.clear();
        entry.read_to_end(&mut buf)?;

        let is_slim = name
            .strip_suffix(".class")
            .map(|stem| allowed_classes.contains(stem))
            .unwrap_or(false);

        if is_slim {
            slim_zip.start_file(&name, opts)?;
            slim_zip.write_all(&buf)?;
            slim_count += 1;
        } else {
            extra_zip.start_file(&name, opts)?;
            extra_zip.write_all(&buf)?;
            extra_count += 1;
        }
    }

    slim_zip.finish()?;
    extra_zip.finish()?;
    Ok((slim_count, extra_count))
}
