//! 启动器事件日志（launcher-YYYYMMDD.log，v0.2.66）：与游戏日志（game-*.log）
//! 分离，记录启动器自身的每一个事件 —— 启动、设置变更、登录/登出、安装、
//! 下载（每个任务级事件）、镜像回退、游戏启动/退出、崩溃分析等。
//!
//! 落盘策略：
//! - 按天滚动：`launcher-YYYYMMDD.log`（本地时区，unix 用 localtime_r）；
//! - 大小轮转：单文件超 [`ROTATE_BYTES`] 切序号 `launcher-YYYYMMDD.N.log`；
//! - 自动清理：init 与跨天写入时后台线程执行 —— 超过保留天数（settings
//!   `log_retention_days`，默认 14，夹在 3..=90）的 launcher-*/game-*/
//!   launch-* 日志删除；全部日志总量超 [`MAX_TOTAL_BYTES`] 时从旧到新删。
//!
//! 设计约束：绝不 panic、绝不阻塞调用方（写失败静默、清理后台线程）；
//! 零新增依赖（libc 在 unix 侧已有；其余平台手算 UTC）。
//! 行格式：`[2026-12-07 14:33:21] [INFO] [DL] 消息`。

use crate::settings;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::SystemTime;

/// 单文件轮转阈值：超 10MB 切下一个序号文件。
const ROTATE_BYTES: u64 = 10 * 1024 * 1024;
/// 默认保留天数（settings.log_retention_days 未配置时；pub 供 settings 兜底）。
pub const DEFAULT_RETENTION_DAYS: u32 = 14;
/// 日志目录总量上限：超限从最旧开始删（双保险，防海量 game-*.log）。
const MAX_TOTAL_BYTES: u64 = 200 * 1024 * 1024;

/// 活跃日志文件状态。
struct State {
    /// 当前文件所属日期（YYYYMMDD；跨天滚动）。
    day: String,
    /// 当前文件序号（同日内大小轮转）。
    seq: u32,
    file: Option<File>,
    path: PathBuf,
    /// 已写入字节数（避免每写一行都 stat 磁盘检查轮转）。
    written_bytes: u64,
    /// 最近一次清理的日期（跨天才再清，避免每次写入都扫描目录）。
    last_cleanup_day: String,
}

/// 写入自诊断（v0.2.72）：主根写入失败不再完全静默 —— 失败计数与最近
/// 错误留存在此，UI（日志页自诊断卡 / `log_diagnostics` 命令）可查，
/// 「日志写到哪了、为什么没写成」第一次对用户可见。
struct WriteDiag {
    fails: u64,
    last_error: Option<String>,
    /// 实际写入成功的目标目录（主根或内部兑底），供 UI 展示。
    last_ok_dir: Option<PathBuf>,
}

static WRITE_DIAG: Mutex<WriteDiag> = Mutex::new(WriteDiag {
    fails: 0,
    last_error: None,
    last_ok_dir: None,
});

fn note_fail(err: String) {
    let mut d = WRITE_DIAG.lock().unwrap_or_else(|e| e.into_inner());
    d.fails = d.fails.saturating_add(1);
    d.last_error = Some(err);
}

fn note_ok(dir: PathBuf) {
    let mut d = WRITE_DIAG.lock().unwrap_or_else(|e| e.into_inner());
    d.last_ok_dir = Some(dir);
}

/// 打开当前日文件：主目录（paths::logs_dir）优先，失败（EACCES / FUSE
/// 拒绝等）自动回退 Android 内部私有目录 —— 那里在任何设备上必定可写。
/// 返回（文件，实际目录，最终路径，错误）。
fn open_day_file(day: &str) -> (Option<File>, PathBuf, PathBuf, Option<String>) {
    let name = format!("launcher-{day}.log");
    let mut first_err: Option<String> = None;
    for dir in crate::paths::log_dirs() {
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(&name);
        match OpenOptions::new().create(true).append(true).open(&path) {
            Ok(f) => return (Some(f), dir, path, first_err),
            Err(e) => {
                let msg = format!("{}：{e}", dir.display());
                if first_err.is_none() {
                    first_err = Some(msg);
                }
            }
        }
    }
    // 全部失败：返回主目录路径（语义上仍是「应写的位置」）供诊断。
    let dir = crate::paths::logs_dir();
    let path = dir.join(&name);
    (None, dir, path, first_err)
}

/// 全局状态；None = 尚未初始化（首次写入时惰性初始化）。
static STATE: Mutex<Option<State>> = Mutex::new(None);

// ---------------------------------------------------------------------------
// 对外 API
// ---------------------------------------------------------------------------

/// 初始化：建目录、后台清理、记录启动事件。幂等、可重复调用。
pub fn init() {
    let dir = crate::paths::logs_dir();
    let _ = std::fs::create_dir_all(&dir);
    {
        let mut guard = match STATE.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        if guard.is_none() {
            let day = today_string();
            let (file, ok_dir, path, err) = open_day_file(&day);
            if let Some(e) = &err {
                note_fail(e.clone());
            }
            if file.is_some() {
                note_ok(ok_dir);
            }
            let written_bytes = file
                .as_ref()
                .and_then(|f| f.metadata().ok())
                .map(|m| m.len())
                .unwrap_or(0);
            *guard = Some(State {
                day,
                seq: 0,
                file,
                path,
                written_bytes,
                last_cleanup_day: String::new(),
            });
        }
    }
    // 后台清理：不阻塞启动路径；首次立刻清一次。
    std::thread::spawn(cleanup_logs);
    event("APP", "事件日志系统就绪（自动清理已启动）");
}

/// 存储根切换后重定向事件日志（v0.2.71）。
///
/// Android 真机根因（用户 v0.2.69/0.2.70 实测「就算启动器启动什么都不干
/// 都不应该没有日志」「平时的事件都不会生成启动器日志」实锤链条）：
/// `run()` 最先 `eventlog::init()` 时 paths::game_root() 还没被 init_storage
/// 注入真实根，文件句柄缓存在回退根（/storage/emulated/0/Android/data/<pkg>/
/// files/.minecraft/logs/）；init_storage 把根切到公共/外部/内部目录后，
/// 当天所有后续事件仍写进旧句柄（写日志页只扫当前根 —— 用户永远看不到），
/// 直到跨天滚动才重算路径。本函数重开当前日期文件到新 logs_dir；
/// 目录未变化时为无操作（桌面/iOS 不注入则恒等）。
pub fn reinit() {
    let day = today_string();
    let (_, ok_dir, path, err) = open_day_file(&day);
    if let Some(e) = &err {
        note_fail(e.clone());
    }
    let mut guard = match STATE.lock() {
        Ok(g) => g,
        Err(_) => return,
    };
    let Some(st) = guard.as_mut() else {
        // 尚未初始化：直接返回，下次 write_line 的惰性 init 会以当前
        // logs_dir 开文件（不在此处调 init，避免锁重入）。
        return;
    };
    if st.path == path {
        return;
    }
    st.file = if err.is_none() {
        // open_day_file 成功路径重新拿一次句柄（不缓存 err 态）。
        match OpenOptions::new().create(true).append(true).open(&path) {
            Ok(f) => {
                note_ok(ok_dir);
                Some(f)
            }
            Err(_) => None,
        }
    } else {
        None
    };
    st.written_bytes = st
        .file
        .as_ref()
        .and_then(|f| f.metadata().ok())
        .map(|m| m.len())
        .unwrap_or(0);
    st.path = path;
    st.day = day;
    drop(guard);
    event(
        "APP",
        &format!(
            "存储根切换，事件日志重定向到 {}",
            crate::paths::logs_dir().display()
        ),
    );
}

/// 记录一条 INFO 级事件。
pub fn event(cat: &str, msg: &str) {
    write_line("INFO", cat, msg);
}

/// 记录一条 WARN 级事件。
pub fn warn(cat: &str, msg: &str) {
    write_line("WARN", cat, msg);
}

/// 记录一条 ERROR 级事件。
pub fn error(cat: &str, msg: &str) {
    write_line("ERROR", cat, msg);
}

/// 日志链自诊断（v0.2.72）：当前应写的目录、实际成功写入的目录、失败
/// 计数与最近错误 —— UI（日志页自诊断卡）据此把「日志写到哪了/为什么
/// 没写成」第一次对用户可见。
pub fn diagnostics() -> serde_json::Value {
    let d = WRITE_DIAG.lock().unwrap_or_else(|e| e.into_inner());
    serde_json::json!({
        "primary_dir": crate::paths::logs_dir().display().to_string(),
        "fallback_dirs": crate::paths::log_dirs()
            .into_iter()
            .skip(1)
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>(),
        "last_ok_dir": d.last_ok_dir.as_ref().map(|p| p.display().to_string()),
        "write_fails": d.fails,
        "last_error": d.last_error,
    })
}

// ---------------------------------------------------------------------------
// 写入与滚动
// ---------------------------------------------------------------------------

fn write_line(level: &str, cat: &str, msg: &str) {
    // 惰性初始化：init 未被调用（如早期命令/测试）也能落盘。
    let need_init = {
        let guard = match STATE.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        guard.is_none()
    };
    if need_init {
        init();
    }

    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (y, mo, d, h, mi, s) = local_parts(now);
    let today = format!("{y:04}{mo:02}{d:02}");
    let stamp = format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}");

    let mut guard = match STATE.lock() {
        Ok(g) => g,
        Err(_) => return,
    };
    let Some(st) = guard.as_mut() else { return };

    // 跨天滚动：新文件 + 记一次后台清理。
    // v0.2.71：目录实时取 paths::logs_dir()（旧代码取 st.path.parent() ——
    // 句柄缓存的旧根，根切换+跨天叠加时继续写丢）。目录不存在则补建。
    // v0.2.72：走 open_day_file（主根失败自动兑内部私有目录）。
    if st.day != today {
        let (file, ok_dir, path, err) = open_day_file(&today);
        if let Some(e) = &err {
            note_fail(e.clone());
        }
        if file.is_some() {
            note_ok(ok_dir);
        }
        st.written_bytes = file
            .as_ref()
            .and_then(|f| f.metadata().ok())
            .map(|m| m.len())
            .unwrap_or(0);
        st.file = file;
        st.path = path;
        st.seq = 0;
        st.day = today.clone();
        if st.last_cleanup_day != today {
            st.last_cleanup_day = today;
            std::thread::spawn(cleanup_logs);
        }
    }

    // v0.2.72：句柄缺失（此前一次打开失败）不永久放弃 —— 每次写入重试
    // open_day_file。旧代码一次失败后 st.file 永远 None，当天后续全部
    // 静默丢失（「应该有日志却没有」的隐性坑之一）。
    if st.file.is_none() {
        let (file, ok_dir, path, err) = open_day_file(&st.day);
        if let Some(e) = &err {
            note_fail(e.clone());
        }
        if file.is_some() {
            note_ok(ok_dir);
            st.path = path;
        }
        st.file = file;
    }

    // 大小轮转：按内存计数判断，超阈值才切序号文件（省去每行 stat 系统调用）。
    if st.written_bytes > ROTATE_BYTES {
        st.seq += 1;
        let seq = st.seq;
        let mut next = st.path.clone();
        let name = next
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "launcher.log".into());
        let dotted = name.replace(".log", &format!(".{seq}.log"));
        next.set_file_name(dotted);
        st.file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&next)
            .ok();
        st.written_bytes = st
            .file
            .as_ref()
            .and_then(|f| f.metadata().ok())
            .map(|m| m.len())
            .unwrap_or(0);
        st.path = next;
    }

    if let Some(f) = st.file.as_mut() {
        let line = format!("[{stamp}] [{level}] [{cat}] {msg}\n");
        if f.write_all(line.as_bytes()).is_ok() {
            st.written_bytes = st.written_bytes.saturating_add(line.len() as u64);
            let _ = f.flush();
        }
    }
}

// ---------------------------------------------------------------------------
// 自动清理
// ---------------------------------------------------------------------------

/// 清理日志目录：launcher-*.log / game-*.log / launch-*.log 三类，
/// 「超保留天数」或「总量超限」时从旧到新删；活跃文件永不删除。
/// v0.2.66 热修：同时扫两个目录 —— launcher-* 在 `<根>/.minecraft/logs`，
/// 而 game-* / launch-* 实际写在 `<根>/logs`（game_bridge），此前只扫前者
/// 导致游戏日志永远清不到（无限堆积的老问题依旧存在）。
fn cleanup_logs() {
    let dirs = [
        crate::paths::logs_dir(),
        crate::paths::game_root().join("logs"),
    ];

    let retention_days = i64::from(settings::effective_log_retention_days());
    let cutoff = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
        .saturating_sub((retention_days * 86_400) as u64);

    // 活跃文件（当前正在写的）不删。
    let active = STATE
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|s| s.path.clone()));

    let mut files: Vec<(SystemTime, PathBuf, u64)> = Vec::new();
    for dir in &dirs {
        let Ok(rd) = std::fs::read_dir(dir) else {
            continue;
        };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let keep = name.starts_with("launcher-") && name.ends_with(".log")
                || name.starts_with("game-") && name.ends_with(".log")
                || name.starts_with("launch-") && name.ends_with(".log");
            if !keep {
                continue;
            }
            let p = e.path();
            if active.as_ref() == Some(&p) {
                continue;
            }
            let meta = match e.metadata() {
                Ok(m) => m,
                Err(_) => continue,
            };
            let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            files.push((mtime, p, meta.len()));
        }
    }

    if files.is_empty() {
        return;
    }
    // 旧 -> 新排序。
    files.sort_by_key(|(t, _, _)| *t);
    let total: u64 = files.iter().map(|(_, _, sz)| *sz).sum();

    let mut total = total;
    let mut removed = 0u32;
    let mut freed = 0u64;
    for (mtime, path, size) in &files {
        let stale = mtime
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_secs() < cutoff)
            .unwrap_or(false);
        if !stale && total <= MAX_TOTAL_BYTES {
            break; // 已越过阈值区间且总量达标：停止（保留较新日志）
        }
        if std::fs::remove_file(path).is_ok() {
            total = total.saturating_sub(*size);
            removed += 1;
            freed += *size;
        }
    }
    if removed > 0 {
        event(
            "APP",
            &format!(
                "日志自动清理：删除 {removed} 个过期/超限日志（释放 {}）",
                crate::space::human_bytes(freed)
            ),
        );
    }
}

// ---------------------------------------------------------------------------
// 时间（unix localtime_r；其余平台 UTC 手算 civil-from-days）
// ---------------------------------------------------------------------------

/// 返回（年 月 日 时 分 秒），本地时区。
fn local_parts(epoch_secs: i64) -> (i64, u32, u32, u32, u32, u32) {
    #[cfg(unix)]
    {
        use std::mem::MaybeUninit;
        let t = epoch_secs as libc::time_t;
        let mut tm = MaybeUninit::zeroed();
        let ok = unsafe { libc::localtime_r(&t, tm.as_mut_ptr()) };
        if ok == tm.as_mut_ptr() {
            let tm = unsafe { tm.assume_init() };
            return (
                tm.tm_year as i64 + 1900,
                (tm.tm_mon + 1) as u32,
                tm.tm_mday as u32,
                tm.tm_hour as u32,
                tm.tm_min as u32,
                tm.tm_sec as u32,
            );
        }
        // localtime_r 失败：落回 UTC。
    }
    let days = epoch_secs.div_euclid(86_400);
    let secs = epoch_secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    (
        y,
        m,
        d,
        (secs / 3600) as u32,
        ((secs % 3600) / 60) as u32,
        (secs % 60) as u32,
    )
}

/// Howard Hinnant civil_from_days：epoch 天数 ->（年, 月, 日）。
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn today_string() -> String {
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (y, m, d, _, _, _) = local_parts(now);
    format!("{y:04}{m:02}{d:02}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// civil_from_days 标准锚点：1970-01-01（z=0）、2000-01-01（z=10957）、
    /// 2026-12-07（z=20794）。
    #[test]
    fn civil_from_days_anchors() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(10_957), (2000, 1, 1));
        assert_eq!(civil_from_days(20_794), (2026, 12, 7));
    }

    /// 写入 API 全链路：init 后 event/warn/error 都落盘，行含级别与类别。
    #[test]
    fn write_lines_roundtrip() {
        init();
        event("TEST", "事件一条");
        warn("TEST", "警告一条");
        error("TEST", "错误一条");
        let path = {
            let g = STATE.lock().unwrap();
            g.as_ref().unwrap().path.clone()
        };
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("[INFO] [TEST] 事件一条"));
        assert!(text.contains("[WARN] [TEST] 警告一条"));
        assert!(text.contains("[ERROR] [TEST] 错误一条"));
    }

    /// 清理函数：造一个超期旧日志（mtime 设为 30 天前），应被删除；
    /// 活跃文件不删。
    #[test]
    fn cleanup_deletes_only_stale() {
        init();
        let dir = crate::paths::logs_dir();
        std::fs::create_dir_all(&dir).unwrap();
        let old = dir.join("game-stale.log");
        std::fs::write(&old, b"x").unwrap();
        let old_time = SystemTime::now() - Duration::from_secs(30 * 86_400);
        let f = File::options().write(true).open(&old).unwrap();
        f.set_modified(old_time).unwrap();
        cleanup_logs();
        assert!(!old.exists(), "超期日志应被删除");
        // 活跃文件仍在
        let active = {
            let g = STATE.lock().unwrap();
            g.as_ref().unwrap().path.clone()
        };
        assert!(active.exists(), "活跃日志不应被清理");
    }
}
