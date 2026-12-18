// Existing instance directories remain backups. Publish complete entries only.
use std::{fs, io, path::Path, sync::Mutex};

pub fn shared(version: &str) -> bool {
    matches!(version, "1.20.1" | "1.21.11")
}

fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    let kind = fs::symlink_metadata(from)?.file_type();
    if kind.is_dir() {
        fs::create_dir(to)?;
        for child in fs::read_dir(from)? {
            let child = child?;
            copy_tree(&child.path(), &to.join(child.file_name()))?;
        }
    } else if kind.is_file() {
        fs::copy(from, to)?;
    } else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "不支持的存档文件类型",
        ));
    }
    Ok(())
}

pub fn import(root: &Path, source: &Path, id: &str) -> io::Result<()> {
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if !source.try_exists()? {
        return Ok(());
    }
    if !source.is_dir()
        || source.is_symlink()
        || id.is_empty()
        || id == "."
        || id == ".."
        || id.contains('/')
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "无效的旧实例目录",
        ));
    }
    let state = root.join(".quartz-import-v1").join(id);
    fs::create_dir_all(&state)?;
    let done = state.join("done");
    if done.exists() {
        return Ok(());
    }
    for folder in [
        "saves",
        "screenshots",
        "resourcepacks",
        "shaderpacks",
        "config",
        "schematics",
        "backups",
        "",
    ] {
        let src = source.join(folder);
        if !src.try_exists()? || src.is_symlink() {
            continue;
        }
        let dst = root.join(folder);
        if dst.is_symlink() {
            return Err(io::Error::other("共享目录不能为符号链接"));
        }
        fs::create_dir_all(&dst)?;
        let progress = state.join(if folder.is_empty() {
            "settings"
        } else {
            folder
        });
        fs::create_dir_all(&progress)?;
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            let name = entry.file_name();
            if folder.is_empty()
                && !matches!(
                    name.to_str(),
                    Some("options.txt" | "servers.dat" | "hotbar.nbt" | "optionsof.txt")
                )
            {
                continue;
            }
            let marker = progress.join(&name);
            if marker.exists() {
                continue;
            }
            let mut target = dst.join(&name);
            if target.try_exists()? || target.is_symlink() {
                // Keep the first options file active. All originals remain in place.
                if folder.is_empty() {
                    continue;
                }
                for n in 1.. {
                    let mut prefixed = std::ffi::OsString::from(format!("import-{n}-"));
                    prefixed.push(&name);
                    target = dst.join(prefixed);
                    if !target.try_exists()? && !target.is_symlink() {
                        break;
                    }
                }
            }
            let temp = state.join("pending");
            if temp.is_dir() {
                fs::remove_dir_all(&temp)?
            } else if temp.try_exists()? {
                fs::remove_file(&temp)?
            }
            copy_tree(&entry.path(), &temp)?;
            fs::rename(&temp, &target)?;
            fs::write(marker, b"")?;
        }
    }
    fs::write(done, b"")
}

#[test]
fn merge_legacy_saves() {
    let tmp = std::env::temp_dir().join(format!("quartz-merge-{}", std::process::id()));
    let root = tmp.join("shared");
    for id in ["1.20.1", "1.21.11"] {
        let from = tmp.join(id);
        let world = from.join("saves/World");
        fs::create_dir_all(&world).unwrap();
        fs::write(world.join("level.dat"), id).unwrap();
        import(&root, &from, id).unwrap();
        import(&root, &from, id).unwrap();
        assert!(world.join("level.dat").exists());
    }
    assert_eq!(
        fs::read_to_string(root.join("saves/World/level.dat")).unwrap(),
        "1.20.1"
    );
    assert_eq!(
        fs::read_to_string(root.join("saves/import-1-World/level.dat")).unwrap(),
        "1.21.11"
    );
    assert_eq!(fs::read_dir(root.join("saves")).unwrap().count(), 2);
    assert!(!shared("26.2"));
    fs::remove_dir_all(tmp).unwrap();
}
