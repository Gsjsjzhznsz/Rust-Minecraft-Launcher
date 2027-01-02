//! 存档管理：Java Gzip NBT `level.dat` 预览、启动前自动备份（自动轮转保留最近 N 份）、
//! 一键回滚与单世界 `datapacks` 启停。

use crate::error::{Error, Result};
use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};

/// 存档列表详情（含 `level.dat` 解析元数据与备份数量）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveWorldInfo {
    pub folder_name: String,
    pub level_name: String,
    pub game_mode: String,
    pub hardcore: bool,
    pub allow_commands: bool,
    pub seed: Option<i64>,
    pub mc_version: String,
    pub last_played_ms: i64,
    pub size_bytes: u64,
    pub backup_count: usize,
    pub datapack_count: usize,
}

/// 存档备份记录。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveBackupInfo {
    pub file_name: String,
    pub created_at_secs: u64,
    pub size_bytes: u64,
}

/// 单世界数据包条目。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveDatapackEntry {
    pub name: String,
    pub disabled: bool,
    pub is_dir: bool,
    pub size_bytes: u64,
}

#[derive(Debug, Default)]
struct LevelDatMeta {
    level_name: Option<String>,
    game_type: Option<i32>,
    hardcore: bool,
    allow_commands: bool,
    seed: Option<i64>,
    mc_version: Option<String>,
    last_played_ms: i64,
}

// ---------------------------------------------------------------------------
// 轻量零依赖 Java NBT 二进制解析器（专用于安全提取 level.dat）
// ---------------------------------------------------------------------------

struct NbtCursor<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> NbtCursor<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }
    fn read_u8(&mut self) -> Option<u8> {
        let b = *self.buf.get(self.pos)?;
        self.pos += 1;
        Some(b)
    }
    fn read_u16(&mut self) -> Option<u16> {
        let s = self.buf.get(self.pos..self.pos + 2)?;
        self.pos += 2;
        Some(u16::from_be_bytes([s[0], s[1]]))
    }
    fn read_i32(&mut self) -> Option<i32> {
        let s = self.buf.get(self.pos..self.pos + 4)?;
        self.pos += 4;
        Some(i32::from_be_bytes([s[0], s[1], s[2], s[3]]))
    }
    fn read_i64(&mut self) -> Option<i64> {
        let s = self.buf.get(self.pos..self.pos + 8)?;
        self.pos += 8;
        Some(i64::from_be_bytes([
            s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
        ]))
    }
    fn read_string(&mut self) -> Option<String> {
        let len = self.read_u16()? as usize;
        let s = self.buf.get(self.pos..self.pos + len)?;
        self.pos += len;
        Some(String::from_utf8_lossy(s).into_owned())
    }
    fn skip(&mut self, n: usize) -> Option<()> {
        if self.pos.checked_add(n)? > self.buf.len() {
            return None;
        }
        self.pos += n;
        Some(())
    }

    fn skip_payload(&mut self, tag: u8, depth: usize) -> Option<()> {
        if depth > 32 {
            return None;
        }
        match tag {
            0 => Some(()),
            1 => self.skip(1),
            2 => self.skip(2),
            3 | 5 => self.skip(4),
            4 | 6 => self.skip(8),
            7 => {
                let len = self.read_i32()?.max(0) as usize;
                self.skip(len)
            }
            8 => {
                let len = self.read_u16()? as usize;
                self.skip(len)
            }
            9 => {
                let elem_tag = self.read_u8()?;
                let len = self.read_i32()?.max(0) as usize;
                for _ in 0..len {
                    self.skip_payload(elem_tag, depth + 1)?;
                }
                Some(())
            }
            10 => {
                loop {
                    let t = self.read_u8()?;
                    if t == 0 {
                        break;
                    }
                    let _name = self.read_string()?;
                    self.skip_payload(t, depth + 1)?;
                }
                Some(())
            }
            11 => {
                let len = self.read_i32()?.max(0) as usize;
                self.skip(len.checked_mul(4)?)
            }
            12 => {
                let len = self.read_i32()?.max(0) as usize;
                self.skip(len.checked_mul(8)?)
            }
            _ => None,
        }
    }

    fn parse_compound(&mut self, path: &str, out: &mut LevelDatMeta, depth: usize) -> Option<()> {
        if depth > 16 {
            return None;
        }
        loop {
            let tag = self.read_u8()?;
            if tag == 0 {
                break;
            }
            let name = self.read_string()?;
            let full = if path.is_empty() {
                name.clone()
            } else {
                format!("{path}.{name}")
            };
            match (tag, full.as_str()) {
                (8, "Data.LevelName") => out.level_name = self.read_string(),
                (3, "Data.GameType") => out.game_type = self.read_i32(),
                (1, "Data.hardcore") => out.hardcore = self.read_u8()? != 0,
                (1, "Data.allowCommands") => out.allow_commands = self.read_u8()? != 0,
                (4, "Data.LastPlayed") => out.last_played_ms = self.read_i64()?,
                (4, "Data.RandomSeed") if out.seed.is_none() => out.seed = self.read_i64(),
                (4, "Data.WorldGenSettings.seed") => out.seed = self.read_i64(),
                (8, "Data.Version.Name") => out.mc_version = self.read_string(),
                (10, "Data") | (10, "Data.Version") | (10, "Data.WorldGenSettings") => {
                    self.parse_compound(&full, out, depth + 1)?;
                }
                _ => self.skip_payload(tag, depth + 1)?,
            }
        }
        Some(())
    }
}

fn parse_level_dat(path: &Path) -> Option<LevelDatMeta> {
    let raw = std::fs::read(path).ok()?;
    let bytes = if raw.len() >= 2 && raw[0] == 0x1F && raw[1] == 0x8B {
        let mut dec = GzDecoder::new(&raw[..]);
        let mut out = Vec::new();
        dec.read_to_end(&mut out).ok()?;
        out
    } else {
        raw
    };
    let mut cur = NbtCursor::new(&bytes);
    let root_tag = cur.read_u8()?;
    if root_tag != 10 {
        return None;
    }
    let _root_name = cur.read_string()?;
    let mut meta = LevelDatMeta::default();
    cur.parse_compound("", &mut meta, 0)?;
    Some(meta)
}

fn game_mode_label(gt: Option<i32>, hardcore: bool) -> String {
    if hardcore {
        return "极限".into();
    }
    match gt {
        Some(0) => "生存".into(),
        Some(1) => "创造".into(),
        Some(2) => "冒险".into(),
        Some(3) => "旁观".into(),
        _ => "未知".into(),
    }
}

fn dir_size(dir: &Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&cur) else {
            continue;
        };
        for ent in rd.flatten() {
            let p = ent.path();
            if p.is_dir() {
                stack.push(p);
            } else if let Ok(m) = ent.metadata() {
                total = total.saturating_add(m.len());
            }
        }
    }
    total
}

fn backups_dir_for(saves_dir: &Path, world_folder: &str) -> PathBuf {
    saves_dir.join(".quartz-backups").join(world_folder)
}

fn validate_single_segment(name: &str) -> Result<()> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.starts_with('.')
    {
        return Err(Error::Other(format!("非法的存档/文件名：{name}")));
    }
    Ok(())
}

/// 列出实例下全部存档详情（含 `level.dat` 预览、备份数、数据包数）。
pub fn list_saves_detailed(saves_dir: &Path) -> Vec<SaveWorldInfo> {
    let Ok(rd) = std::fs::read_dir(saves_dir) else {
        return Vec::new();
    };
    let mut worlds = Vec::new();
    for entry in rd.flatten() {
        let p = entry.path();
        if !p.is_dir() {
            continue;
        }
        let Some(folder_name) = p.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if folder_name.starts_with('.') {
            continue;
        }
        let meta = parse_level_dat(&p.join("level.dat")).unwrap_or_default();
        let backup_count = list_save_backups(saves_dir, folder_name).len();
        let datapack_count = list_save_datapacks(saves_dir, folder_name).len();
        worlds.push(SaveWorldInfo {
            folder_name: folder_name.to_string(),
            level_name: meta.level_name.unwrap_or_else(|| folder_name.to_string()),
            game_mode: game_mode_label(meta.game_type, meta.hardcore),
            hardcore: meta.hardcore,
            allow_commands: meta.allow_commands,
            seed: meta.seed,
            mc_version: meta.mc_version.unwrap_or_default(),
            last_played_ms: meta.last_played_ms,
            size_bytes: dir_size(&p),
            backup_count,
            datapack_count,
        });
    }
    worlds.sort_by(|a, b| {
        b.last_played_ms
            .cmp(&a.last_played_ms)
            .then_with(|| a.folder_name.cmp(&b.folder_name))
    });
    worlds
}

/// 备份单个世界为 `.zip` 并自动轮转保留最近 `max_keep` 份（默认 3 份）。
pub fn backup_save(
    saves_dir: &Path,
    world_folder: &str,
    max_keep: usize,
) -> Result<SaveBackupInfo> {
    validate_single_segment(world_folder)?;
    let world_dir = saves_dir.join(world_folder);
    if !world_dir.is_dir() {
        return Err(Error::Other(format!("存档目录不存在：{world_folder}")));
    }
    let bak_dir = backups_dir_for(saves_dir, world_folder);
    std::fs::create_dir_all(&bak_dir)?;

    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let file_name = format!("backup-{ts}.zip");
    let out_path = bak_dir.join(&file_name);

    let file = std::fs::File::create(&out_path)?;
    let mut zip = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);

    let mut stack = vec![world_dir.clone()];
    while let Some(cur) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&cur) else {
            continue;
        };
        for ent in rd.flatten() {
            let p = ent.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.is_file() {
                // 跳过 Minecraft 进程锁文件
                if p.file_name().and_then(|n| n.to_str()) == Some("session.lock") {
                    continue;
                }
                if let Ok(rel) = p.strip_prefix(&world_dir) {
                    let rel_str = rel.to_string_lossy().replace('\\', "/");
                    zip.start_file(&rel_str, opts)
                        .map_err(|e| Error::Other(format!("压缩 {rel_str} 失败：{e}")))?;
                    let mut src = std::fs::File::open(&p)?;
                    std::io::copy(&mut src, &mut zip)?;
                }
            }
        }
    }
    zip.finish()
        .map_err(|e| Error::Other(format!("写入备份 zip 失败：{e}")))?;

    // 轮转清理超出 max_keep 的最旧备份
    let keep = max_keep.max(1);
    let existing = list_save_backups(saves_dir, world_folder);
    if existing.len() > keep {
        for old in &existing[keep..] {
            let _ = std::fs::remove_file(bak_dir.join(&old.file_name));
        }
    }

    let size_bytes = std::fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0);
    Ok(SaveBackupInfo {
        file_name,
        created_at_secs: ts,
        size_bytes,
    })
}

/// 启动前为最近游玩的全部世界执行静默自动备份（保留最近 3 份，单个超过 150 MB 跳过防拖慢启动）。
pub fn auto_backup_recent_saves(saves_dir: &Path, max_worlds: usize, max_keep: usize) -> usize {
    if !saves_dir.is_dir() {
        return 0;
    }
    let worlds = list_saves_detailed(saves_dir);
    let mut count = 0usize;
    for w in worlds.into_iter().take(max_worlds) {
        if w.size_bytes > 150 * 1024 * 1024 {
            continue;
        }
        if backup_save(saves_dir, &w.folder_name, max_keep).is_ok() {
            count += 1;
        }
    }
    count
}

/// 列出指定世界的备份列表（按时间倒序）。
pub fn list_save_backups(saves_dir: &Path, world_folder: &str) -> Vec<SaveBackupInfo> {
    if validate_single_segment(world_folder).is_err() {
        return Vec::new();
    }
    let bak_dir = backups_dir_for(saves_dir, world_folder);
    let Ok(rd) = std::fs::read_dir(&bak_dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for ent in rd.flatten() {
        let p = ent.path();
        if !p.is_file() {
            continue;
        }
        let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.ends_with(".zip") {
            continue;
        }
        let ts = name
            .strip_prefix("backup-")
            .and_then(|s| s.strip_suffix(".zip"))
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        let size_bytes = ent.metadata().map(|m| m.len()).unwrap_or(0);
        out.push(SaveBackupInfo {
            file_name: name.to_string(),
            created_at_secs: ts,
            size_bytes,
        });
    }
    out.sort_by(|a, b| b.created_at_secs.cmp(&a.created_at_secs).then_with(|| b.file_name.cmp(&a.file_name)));
    out
}

/// 从指定备份 zip 一键回滚存档（先解压至临时目录再原子切换，防止中途损坏）。
pub fn restore_save_backup(
    saves_dir: &Path,
    world_folder: &str,
    backup_file: &str,
) -> Result<()> {
    validate_single_segment(world_folder)?;
    validate_single_segment(backup_file)?;
    let bak_path = backups_dir_for(saves_dir, world_folder).join(backup_file);
    if !bak_path.is_file() {
        return Err(Error::Other(format!("备份文件不存在：{backup_file}")));
    }

    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let staging = saves_dir.join(format!(".restore-{world_folder}-{ts}"));
    let prev = saves_dir.join(format!(".prev-{world_folder}-{ts}"));
    let target = saves_dir.join(world_folder);

    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging)?;

    let file = std::fs::File::open(&bak_path)?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file))?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let Some(rel) = entry.enclosed_name() else {
            continue;
        };
        let dst = staging.join(rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&dst)?;
        } else {
            if let Some(parent) = dst.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut out = std::fs::File::create(&dst)?;
            std::io::copy(&mut entry, &mut out)?;
        }
    }

    if target.exists() {
        std::fs::rename(&target, &prev)?;
    }
    if let Err(e) = std::fs::rename(&staging, &target) {
        if prev.exists() {
            let _ = std::fs::rename(&prev, &target);
        }
        let _ = std::fs::remove_dir_all(&staging);
        return Err(Error::Other(format!("切换回滚存档失败：{e}")));
    }
    let _ = std::fs::remove_dir_all(&prev);
    Ok(())
}

/// 列出单世界 `datapacks/` 下的全部数据包。
pub fn list_save_datapacks(saves_dir: &Path, world_folder: &str) -> Vec<SaveDatapackEntry> {
    if validate_single_segment(world_folder).is_err() {
        return Vec::new();
    }
    let dp_dir = saves_dir.join(world_folder).join("datapacks");
    let Ok(rd) = std::fs::read_dir(&dp_dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for ent in rd.flatten() {
        let p = ent.path();
        let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let is_dir = p.is_dir();
        let disabled = name.ends_with(".disabled");
        let size_bytes = if is_dir {
            dir_size(&p)
        } else {
            ent.metadata().map(|m| m.len()).unwrap_or(0)
        };
        out.push(SaveDatapackEntry {
            name: name.to_string(),
            disabled,
            is_dir,
            size_bytes,
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// 切换单世界数据包启用/禁用状态（追加或移除 `.disabled` 后缀）。
pub fn toggle_save_datapack(
    saves_dir: &Path,
    world_folder: &str,
    datapack_name: &str,
) -> Result<String> {
    validate_single_segment(world_folder)?;
    validate_single_segment(datapack_name)?;
    let dp_dir = saves_dir.join(world_folder).join("datapacks");
    let src = dp_dir.join(datapack_name);
    if !src.exists() {
        return Err(Error::Other(format!("数据包不存在：{datapack_name}")));
    }
    let new_name = if let Some(stripped) = datapack_name.strip_suffix(".disabled") {
        stripped.to_string()
    } else {
        format!("{datapack_name}.disabled")
    };
    let dst = dp_dir.join(&new_name);
    std::fs::rename(&src, &dst)?;
    Ok(new_name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use std::io::Write;

    fn write_nbt_string(buf: &mut Vec<u8>, s: &str) {
        buf.extend_from_slice(&(s.len() as u16).to_be_bytes());
        buf.extend_from_slice(s.as_bytes());
    }

    fn build_sample_level_dat() -> Vec<u8> {
        let mut raw = Vec::new();
        raw.push(10); // root compound
        write_nbt_string(&mut raw, "");
        raw.push(10); // Data compound
        write_nbt_string(&mut raw, "Data");

        raw.push(8);
        write_nbt_string(&mut raw, "LevelName");
        write_nbt_string(&mut raw, "Quartz Survival");

        raw.push(3);
        write_nbt_string(&mut raw, "GameType");
        raw.extend_from_slice(&0i32.to_be_bytes());

        raw.push(4);
        write_nbt_string(&mut raw, "LastPlayed");
        raw.extend_from_slice(&1735689600000i64.to_be_bytes());

        raw.push(10);
        write_nbt_string(&mut raw, "Version");
        raw.push(8);
        write_nbt_string(&mut raw, "Name");
        write_nbt_string(&mut raw, "1.21.4");
        raw.push(0); // end Version

        raw.push(10);
        write_nbt_string(&mut raw, "WorldGenSettings");
        raw.push(4);
        write_nbt_string(&mut raw, "seed");
        raw.extend_from_slice(&123456789i64.to_be_bytes());
        raw.push(0); // end WorldGenSettings

        raw.push(0); // end Data
        raw.push(0); // end root

        let mut enc = GzEncoder::new(Vec::new(), Compression::default());
        enc.write_all(&raw).unwrap();
        enc.finish().unwrap()
    }

    #[test]
    fn level_dat_preview_backup_rotation_restore_and_datapack_toggle() {
        let root = std::env::temp_dir().join(format!("qz-saves-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let saves = root.join("saves");
        let world = saves.join("MyWorld");
        std::fs::create_dir_all(world.join("datapacks")).unwrap();
        std::fs::write(world.join("level.dat"), build_sample_level_dat()).unwrap();
        std::fs::write(world.join("data.txt"), b"v1").unwrap();
        std::fs::write(world.join("datapacks/terralith.zip"), b"zip").unwrap();

        let list = list_saves_detailed(&saves);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].level_name, "Quartz Survival");
        assert_eq!(list[0].game_mode, "生存");
        assert_eq!(list[0].mc_version, "1.21.4");
        assert_eq!(list[0].seed, Some(123456789));
        assert_eq!(list[0].datapack_count, 1);

        // Backup & restore roundtrip
        let bak = backup_save(&saves, "MyWorld", 3).unwrap();
        std::fs::write(world.join("data.txt"), b"corrupted").unwrap();
        restore_save_backup(&saves, "MyWorld", &bak.file_name).unwrap();
        assert_eq!(std::fs::read(world.join("data.txt")).unwrap(), b"v1");

        // Datapack toggle
        let next = toggle_save_datapack(&saves, "MyWorld", "terralith.zip").unwrap();
        assert_eq!(next, "terralith.zip.disabled");
        let back = toggle_save_datapack(&saves, "MyWorld", &next).unwrap();
        assert_eq!(back, "terralith.zip");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn restore_save_backup_rejects_zip_slip_traversal() {
        let root = std::env::temp_dir().join(format!("qz-saves-zipslip-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let saves = root.join("saves");
        let backups = saves.join(".quartz_backups").join("EvilWorld");
        std::fs::create_dir_all(&backups).unwrap();
        let evil_zip = backups.join("evil.zip");
        {
            let f = std::fs::File::create(&evil_zip).unwrap();
            let mut z = zip::ZipWriter::new(f);
            let opts: zip::write::SimpleFileOptions = Default::default();
            z.start_file("../escape.txt", opts).unwrap();
            z.write_all(b"pwned").unwrap();
            z.finish().unwrap();
        }
        let res = restore_save_backup(&saves, "EvilWorld", "evil.zip");
        assert!(res.is_err(), "zip-slip path traversal must be rejected");
        assert!(!saves.join("escape.txt").exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
