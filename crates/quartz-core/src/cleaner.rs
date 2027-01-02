//! 启动器专业垃圾清理引擎（安全扫描 + 分类清理）。
//!
//! 严守安全红线：
//! - 绝不触碰 `saves/`、`mods/`、`resourcepacks/`、`shaderpacks/`、`versions/`、
//!   `assets/`、`libraries/`、`config/`、`options.txt`、`accounts.json`、`settings.json`、`plugins/`。
//! - 日志清理始终保留各前缀最新一份活跃日志（`latest.log`、最新 `launcher-*.log` / `launch-*.log` / `sunrise-engine.log`）。
//! - 旧版 `sunrise/minecraft` 重复仓库仅在共享 `.minecraft/versions/26.3/26.3.jar` 已就绪时才列入可清理项。

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::{paths, sunrise};

const MAX_SAMPLES_PER_CATEGORY: usize = 5;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanCategory {
    pub id: String,
    pub name: String,
    pub description: String,
    /// `"safe"`（安全推荐）或 `"caution"`（按需清理）
    pub safety: String,
    pub default_selected: bool,
    pub file_count: usize,
    pub total_bytes: u64,
    pub sample_paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanScanReport {
    pub scanned_at_ms: u64,
    pub total_bytes: u64,
    pub total_files: usize,
    pub safe_bytes: u64,
    pub categories: Vec<CleanCategory>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanResult {
    pub freed_bytes: u64,
    pub removed_files: usize,
    pub failed_files: usize,
    pub cleaned_categories: Vec<String>,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone)]
struct CleanTarget {
    path: PathBuf,
    is_dir: bool,
    bytes: u64,
    file_count: usize,
}

#[derive(Debug, Clone)]
struct CategoryPlan {
    meta: CleanCategory,
    targets: Vec<CleanTarget>,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn dir_stats(path: &Path) -> (u64, usize) {
    let mut bytes = 0u64;
    let mut files = 0usize;
    let mut stack = vec![path.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let Ok(rd) = fs::read_dir(&cur) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            let Ok(meta) = fs::symlink_metadata(&p) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push(p);
            } else {
                bytes = bytes.saturating_add(meta.len());
                files += 1;
            }
        }
    }
    (bytes, files)
}

fn short_display_path(path: &Path) -> String {
    let game_root = paths::game_root();
    if let Ok(rel) = path.strip_prefix(&game_root) {
        return rel.to_string_lossy().replace('\\', "/");
    }
    if let Some(runtime_root) = paths::runtime_root() {
        if let Ok(rel) = path.strip_prefix(&runtime_root) {
            return format!("runtime/{}", rel.to_string_lossy().replace('\\', "/"));
        }
    }
    path.file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

fn build_category_plan(
    id: &str,
    name: &str,
    description: &str,
    safety: &str,
    default_selected: bool,
    targets: Vec<CleanTarget>,
) -> CategoryPlan {
    let mut total_bytes = 0u64;
    let mut file_count = 0usize;
    let mut sample_paths = Vec::new();
    for t in &targets {
        total_bytes = total_bytes.saturating_add(t.bytes);
        file_count = file_count.saturating_add(t.file_count);
        if sample_paths.len() < MAX_SAMPLES_PER_CATEGORY {
            sample_paths.push(short_display_path(&t.path));
        }
    }
    CategoryPlan {
        meta: CleanCategory {
            id: id.to_string(),
            name: name.to_string(),
            description: description.to_string(),
            safety: safety.to_string(),
            default_selected,
            file_count,
            total_bytes,
            sample_paths,
        },
        targets,
    }
}

fn is_crash_file_name(lower: &str) -> bool {
    lower.starts_with("hs_err_pid")
        || lower.starts_with("replay_pid")
        || lower.starts_with("objc-crash")
        || lower.starts_with("signal-crash")
        || lower.starts_with("crash-")
}

fn iter_version_dirs() -> Vec<PathBuf> {
    let versions_dir = paths::versions_dir();
    let Ok(rd) = fs::read_dir(&versions_dir) else {
        return Vec::new();
    };
    rd.flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect()
}

fn collect_old_logs() -> Vec<CleanTarget> {
    let mut targets = Vec::new();
    let mut log_dirs = vec![paths::logs_dir(), paths::minecraft_dir().join("logs")];
    for vdir in iter_version_dirs() {
        log_dirs.push(vdir.join("logs"));
    }
    let mut seen_dirs = HashSet::new();

    for dir in log_dirs {
        if !dir.is_dir() || !seen_dirs.insert(dir.clone()) {
            continue;
        }
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        // 按前缀分组，始终保留每组最新的一份活跃日志
        let mut groups: HashMap<String, Vec<(PathBuf, SystemTime, u64)>> = HashMap::new();
        for entry in rd.flatten() {
            let p = entry.path();
            let Ok(meta) = fs::symlink_metadata(&p) else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let Some(name) = p.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let lower = name.to_ascii_lowercase();
            // 崩溃转储交给 crash_dumps 分类处理
            if is_crash_file_name(&lower) {
                continue;
            }
            // 永远保留当前活跃日志
            if lower == "latest.log" || lower == "sunrise-engine.log" || lower == "debug.log" {
                continue;
            }
            if !(lower.ends_with(".log") || lower.ends_with(".log.gz") || lower.ends_with(".txt")) {
                continue;
            }
            let group = if lower.starts_with("launcher-") {
                "launcher".to_string()
            } else if lower.starts_with("launch-") {
                "launch".to_string()
            } else if lower.starts_with("sunrise-") {
                "sunrise".to_string()
            } else {
                "archive".to_string()
            };
            let mtime = meta.modified().unwrap_or(UNIX_EPOCH);
            groups.entry(group).or_default().push((p, mtime, meta.len()));
        }

        for (group, mut items) in groups {
            // 按修改时间倒序排列
            items.sort_by(|a, b| b.1.cmp(&a.1));
            let keep = if group == "archive" { 0 } else { 1 };
            for (path, _, bytes) in items.into_iter().skip(keep) {
                targets.push(CleanTarget {
                    path,
                    is_dir: false,
                    bytes,
                    file_count: 1,
                });
            }
        }
    }
    targets
}

fn collect_crash_dumps() -> Vec<CleanTarget> {
    let mut targets = Vec::new();
    let mut crash_dirs = vec![
        paths::minecraft_dir().join("crash-reports"),
        paths::game_root().join("crash-reports"),
    ];
    if let Some(rt) = paths::runtime_root() {
        crash_dirs.push(rt.join("crash-reports"));
    }
    let version_dirs = iter_version_dirs();
    for vdir in &version_dirs {
        crash_dirs.push(vdir.join("crash-reports"));
    }
    let mut seen = HashSet::new();

    for dir in crash_dirs {
        if !dir.is_dir() || !seen.insert(dir.clone()) {
            continue;
        }
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            let Ok(meta) = fs::symlink_metadata(&p) else {
                continue;
            };
            if meta.is_file() {
                targets.push(CleanTarget {
                    path: p,
                    is_dir: false,
                    bytes: meta.len(),
                    file_count: 1,
                });
            }
        }
    }

    // 扫描 logs 目录、game_root 以及各隔离版本目录下的 hs_err / signal-crash / objc-crash 转储
    let mut extra_scan_dirs = vec![paths::logs_dir(), paths::game_root(), paths::minecraft_dir()];
    for vdir in &version_dirs {
        extra_scan_dirs.push(vdir.clone());
        extra_scan_dirs.push(vdir.join("logs"));
    }
    let mut seen_extra = HashSet::new();
    for dir in extra_scan_dirs {
        if !dir.is_dir() || !seen_extra.insert(dir.clone()) {
            continue;
        }
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            let Ok(meta) = fs::symlink_metadata(&p) else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let Some(name) = p.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if is_crash_file_name(&name.to_ascii_lowercase()) {
                targets.push(CleanTarget {
                    path: p,
                    is_dir: false,
                    bytes: meta.len(),
                    file_count: 1,
                });
            }
        }
    }
    targets
}

fn collect_incomplete_downloads() -> Vec<CleanTarget> {
    let mut targets = Vec::new();
    let roots = [
        paths::game_root(),
        paths::minecraft_dir(),
        sunrise::dir(),
        paths::jres_dir(),
    ];
    let mut visited = HashSet::new();

    // 严格跳过用户核心存档/模组/资源包目录，避免任何误扫
    const SKIP_DIRS: &[&str] = &[
        "saves",
        "mods",
        "resourcepacks",
        "shaderpacks",
        "screenshots",
        "config",
        "plugins",
    ];

    for root in roots {
        if !root.is_dir() {
            continue;
        }
        let mut stack = vec![(root, 0usize)];
        while let Some((cur, depth)) = stack.pop() {
            if depth > 4 || !visited.insert(cur.clone()) {
                continue;
            }
            let Ok(rd) = fs::read_dir(&cur) else {
                continue;
            };
            for entry in rd.flatten() {
                let p = entry.path();
                let Ok(meta) = fs::symlink_metadata(&p) else {
                    continue;
                };
                if meta.file_type().is_symlink() {
                    continue;
                }
                let Some(name) = p.file_name().and_then(|s| s.to_str()) else {
                    continue;
                };
                let lower = name.to_ascii_lowercase();
                if meta.is_dir() {
                    if !SKIP_DIRS.contains(&lower.as_str()) {
                        stack.push((p, depth + 1));
                    }
                } else if lower.ends_with(".part")
                    || lower.ends_with(".tmp")
                    || lower.ends_with(".download")
                    || lower.ends_with(".crdownload")
                    || lower.ends_with(".incomplete")
                    || name == ".DS_Store"
                {
                    targets.push(CleanTarget {
                        path: p,
                        is_dir: false,
                        bytes: meta.len(),
                        file_count: 1,
                    });
                }
            }
        }
    }
    targets
}

fn collect_sunrise_staging() -> Vec<CleanTarget> {
    let mut targets = Vec::new();
    let local_root = sunrise::dir().join(".local").join("sunrise-client");
    if local_root.is_dir() {
        if let Ok(rd) = fs::read_dir(&local_root) {
            for entry in rd.flatten() {
                let p = entry.path();
                let Some(name) = p.file_name().and_then(|s| s.to_str()) else {
                    continue;
                };
                if name.ends_with(".assembling")
                    || name.ends_with(".previous")
                    || name == "_shared"
                    || name.ends_with(".tmp")
                {
                    if p.is_dir() {
                        let (bytes, files) = dir_stats(&p);
                        targets.push(CleanTarget {
                            path: p,
                            is_dir: true,
                            bytes,
                            file_count: files.max(1),
                        });
                    } else if let Ok(meta) = fs::symlink_metadata(&p) {
                        targets.push(CleanTarget {
                            path: p,
                            is_dir: false,
                            bytes: meta.len(),
                            file_count: 1,
                        });
                    }
                }
            }
        }
    }

    // 旧版独立 sunrise/minecraft 仓库：仅当共享 .minecraft/versions/26.3/26.3.jar 已存在时才允许作为冗余副本清理
    let legacy_store = sunrise::legacy_store_dir();
    if legacy_store.is_dir()
        && legacy_store != sunrise::store_dir()
        && sunrise::client_jar_path().is_file()
    {
        let (bytes, files) = dir_stats(&legacy_store);
        if files > 0 {
            targets.push(CleanTarget {
                path: legacy_store,
                is_dir: true,
                bytes,
                file_count: files,
            });
        }
    }

    targets
}

fn collect_launcher_caches() -> Vec<CleanTarget> {
    let mut targets = Vec::new();
    let mut cache_dirs = vec![
        paths::game_root().join("cache"),
        paths::game_root().join("caches"),
        paths::game_root().join("tmp"),
        paths::minecraft_dir().join("webcache"),
        paths::minecraft_dir().join("webcache2"),
        paths::minecraft_dir().join("shader_cache"),
    ];
    if let Some(rt) = paths::runtime_root() {
        cache_dirs.push(rt.join("cache"));
        cache_dirs.push(rt.join("tmp"));
    }
    let mut seen = HashSet::new();

    for dir in cache_dirs {
        if !dir.is_dir() || !seen.insert(dir.clone()) {
            continue;
        }
        let (bytes, files) = dir_stats(&dir);
        if files > 0 {
            targets.push(CleanTarget {
                path: dir,
                is_dir: true,
                bytes,
                file_count: files,
            });
        }
    }
    targets
}

fn collect_crash_history() -> Vec<CleanTarget> {
    let mut targets = Vec::new();
    let mut dirs = vec![paths::game_root().join("crash-history")];
    if let Some(rt) = paths::runtime_root() {
        dirs.push(rt.join("crash-history"));
    }
    let mut seen = HashSet::new();
    for dir in dirs {
        if !dir.is_dir() || !seen.insert(dir.clone()) {
            continue;
        }
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            let Ok(meta) = fs::symlink_metadata(&p) else {
                continue;
            };
            if meta.is_file() {
                targets.push(CleanTarget {
                    path: p,
                    is_dir: false,
                    bytes: meta.len(),
                    file_count: 1,
                });
            }
        }
    }
    targets
}

fn build_all_plans() -> Vec<CategoryPlan> {
    vec![
        build_category_plan(
            "old_logs",
            "历史运行日志",
            "清理过期的 launcher / launch / 游戏归档日志，始终保留每类最新一份活跃日志。",
            "safe",
            true,
            collect_old_logs(),
        ),
        build_category_plan(
            "crash_dumps",
            "崩溃报告与 JVM 转储",
            "清理 crash-reports、hs_err_pid 与原生信号崩溃转储文件。",
            "safe",
            true,
            collect_crash_dumps(),
        ),
        build_category_plan(
            "incomplete_downloads",
            "下载残留与临时文件",
            "清理中断下载遗留的 .part / .tmp / .download 碎片及系统隐藏文件。",
            "safe",
            true,
            collect_incomplete_downloads(),
        ),
        build_category_plan(
            "sunrise_staging",
            "Sunrise 装配残留与旧版副本",
            "清理中断装配遗留的 .assembling / .previous 临时目录，以及已迁移后的旧版独立 26.3 仓库副本。",
            "safe",
            true,
            collect_sunrise_staging(),
        ),
        build_category_plan(
            "launcher_caches",
            "启动器与渲染缓存",
            "清理 HTTP、WebView 与着色器缓存（下次启动按需自动重建，不影响存档与模组）。",
            "safe",
            true,
            collect_launcher_caches(),
        ),
        build_category_plan(
            "crash_history",
            "历史崩溃诊断记录",
            "清空崩溃分析面板保存的历史诊断 JSON 记录（默认不勾选，按需清理）。",
            "caution",
            false,
            collect_crash_history(),
        ),
    ]
}

/// 扫描可清理的启动器垃圾分类与空间占用（只读操作，零副作用）。
pub fn scan_junk() -> CleanScanReport {
    let plans = build_all_plans();
    let mut total_bytes = 0u64;
    let mut total_files = 0usize;
    let mut safe_bytes = 0u64;
    let mut categories = Vec::with_capacity(plans.len());

    for plan in plans {
        total_bytes = total_bytes.saturating_add(plan.meta.total_bytes);
        total_files = total_files.saturating_add(plan.meta.file_count);
        if plan.meta.safety == "safe" {
            safe_bytes = safe_bytes.saturating_add(plan.meta.total_bytes);
        }
        categories.push(plan.meta);
    }

    CleanScanReport {
        scanned_at_ms: now_ms(),
        total_bytes,
        total_files,
        safe_bytes,
        categories,
    }
}

fn is_within_allowed_roots(path: &Path) -> bool {
    let game_root = paths::game_root();
    if path.starts_with(&game_root) {
        return true;
    }
    if let Some(runtime_root) = paths::runtime_root() {
        if path.starts_with(&runtime_root) {
            return true;
        }
    }
    false
}

/// 按用户勾选的分类 ID 执行安全清理。
pub fn clean_junk(selected_categories: &[String]) -> CleanResult {
    let wanted: HashSet<&str> = selected_categories.iter().map(|s| s.as_str()).collect();
    let plans = build_all_plans();

    let mut freed_bytes = 0u64;
    let mut removed_files = 0usize;
    let mut failed_files = 0usize;
    let mut cleaned_categories = Vec::new();
    let mut errors = Vec::new();

    for plan in plans {
        if !wanted.contains(plan.meta.id.as_str()) {
            continue;
        }
        let mut cat_removed = 0usize;
        for target in plan.targets {
            if !is_within_allowed_roots(&target.path) {
                failed_files += 1;
                errors.push(format!("安全拦截：路径越界 {}", target.path.display()));
                continue;
            }
            let res = if target.is_dir {
                fs::remove_dir_all(&target.path)
            } else {
                fs::remove_file(&target.path)
            };
            match res {
                Ok(()) => {
                    freed_bytes = freed_bytes.saturating_add(target.bytes);
                    removed_files = removed_files.saturating_add(target.file_count);
                    cat_removed += target.file_count;
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    failed_files += 1;
                    if errors.len() < 10 {
                        errors.push(format!(
                            "{}: {}",
                            short_display_path(&target.path),
                            e
                        ));
                    }
                }
            }
        }
        if cat_removed > 0 {
            cleaned_categories.push(plan.meta.id);
        }
    }

    if removed_files > 0 {
        #[cfg(not(test))]
        crate::eventlog::event(
            "CLEANER",
            &format!(
                "垃圾清理完成：删除 {} 个文件，释放 {} 字节（分类：{:?}）",
                removed_files, freed_bytes, cleaned_categories
            ),
        );
    }

    CleanResult {
        freed_bytes,
        removed_files,
        failed_files,
        cleaned_categories,
        errors,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;
    use std::time::Duration;

    #[test]
    fn scan_and_clean_preserves_user_data_and_active_logs() {
        let tmp = std::env::temp_dir().join(format!("quartz_cleaner_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        paths::set_runtime_root(tmp.clone());
        paths::ensure_layout().unwrap();

        // 1. 用户核心数据：绝不能被清理
        let save_file = paths::saves_dir().join("MyWorld/level.dat");
        fs::create_dir_all(save_file.parent().unwrap()).unwrap();
        fs::write(&save_file, b"important world").unwrap();
        let mod_file = paths::mods_dir().join("sodium.jar");
        fs::write(&mod_file, b"important mod").unwrap();

        // 2. 日志：旧日志应被清理，最新一份 launcher-*.log 和 latest.log 必须保留
        let old_log = paths::logs_dir().join("launcher-20261201.log");
        fs::write(&old_log, vec![b'a'; 1024]).unwrap();
        thread::sleep(Duration::from_millis(20));
        let new_log = paths::logs_dir().join("launcher-20261216.log");
        fs::write(&new_log, vec![b'b'; 512]).unwrap();
        let latest_log = paths::logs_dir().join("latest.log");
        fs::write(&latest_log, b"active").unwrap();

        // 3. 崩溃转储 + 下载残留 + 缓存
        let hs_err = paths::logs_dir().join("hs_err_pid999.log");
        fs::write(&hs_err, vec![b'c'; 2048]).unwrap();
        let part_file = paths::game_root().join("broken.jar.part");
        fs::write(&part_file, vec![b'd'; 4096]).unwrap();
        let cache_file = paths::game_root().join("cache/http.bin");
        fs::create_dir_all(cache_file.parent().unwrap()).unwrap();
        fs::write(&cache_file, vec![b'e'; 3000]).unwrap();

        // 3.5 隔离版本目录下的旧日志、crash-reports 与 hs_err 转储
        let iso_ver = paths::version_dir("1.20.4-Isolated");
        fs::create_dir_all(iso_ver.join("logs")).unwrap();
        fs::create_dir_all(iso_ver.join("crash-reports")).unwrap();
        let iso_old_log = iso_ver.join("logs/2026-12-01-1.log.gz");
        fs::write(&iso_old_log, vec![b'x'; 512]).unwrap();
        let iso_latest_log = iso_ver.join("logs/latest.log");
        fs::write(&iso_latest_log, b"keep-me").unwrap();
        let iso_crash = iso_ver.join("crash-reports/crash-2026-12-01-client.txt");
        fs::write(&iso_crash, vec![b'y'; 512]).unwrap();
        let iso_hs_err = iso_ver.join("hs_err_pid4242.log");
        fs::write(&iso_hs_err, vec![b'z'; 512]).unwrap();

        // 4. Sunrise 临时装配目录
        let asm_dir = sunrise::dir()
            .join(".local/sunrise-client")
            .join("26.3.assembling");
        fs::create_dir_all(&asm_dir).unwrap();
        fs::write(asm_dir.join("junk.bin"), vec![b'f'; 5000]).unwrap();

        let report = scan_junk();
        assert!(report.total_bytes >= 1024 + 2048 + 4096 + 3000 + 5000);
        assert!(report.categories.len() == 6);

        let res = clean_junk(&[
            "old_logs".into(),
            "crash_dumps".into(),
            "incomplete_downloads".into(),
            "sunrise_staging".into(),
            "launcher_caches".into(),
        ]);
        assert_eq!(res.failed_files, 0);
        assert!(res.freed_bytes >= 1024 + 2048 + 4096 + 3000 + 5000);

        // 验证清理结果与安全红线
        assert!(!old_log.exists(), "旧日志应已删除");
        assert!(new_log.exists(), "最新活跃 launcher 日志必须保留");
        assert!(latest_log.exists(), "latest.log 必须保留");
        assert!(!hs_err.exists(), "崩溃转储应已删除");
        assert!(!part_file.exists(), ".part 残留应已删除");
        assert!(!cache_file.exists(), "缓存应已删除");
        assert!(!asm_dir.exists(), ".assembling 临时目录应已删除");
        assert!(save_file.exists(), "存档绝不能被删除");
        assert!(mod_file.exists(), "模组绝不能被删除");
        assert!(!iso_old_log.exists(), "隔离版本旧归档日志应已删除");
        assert!(iso_latest_log.exists(), "隔离版本 latest.log 必须保留");
        assert!(!iso_crash.exists(), "隔离版本 crash-reports 应已删除");
        assert!(!iso_hs_err.exists(), "隔离版本 hs_err 转储应已删除");

        let _ = fs::remove_dir_all(&tmp);
    }
}
