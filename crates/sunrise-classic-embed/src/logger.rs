//! 引擎日志捕获（2026-12-12 镜像运行测试裁定）：上游 Sunrise 引擎全链
//! （设备搜索 / surface / 资源加载 / mod host）用 `log` 门面输出启动诊断，
//! 但生产路径从不安装 logger —— Android 上全部静默丢弃，手机黑屏时
//! engine-status 只有笼统的 starting，设备适配失败的 warn（device.rs
//! 「trying {name} ({failures})」等金矿）无人得见。
//!
//! 本模块在 `sunrise_embed_start` 时安装一个零依赖后端：
//! ① stderr（桌面镜像测试 / CI tee 可见）；
//! ② 环形缓冲（默认 240 行）—— `sunrise_embed_logtail` C ABI / Rust
//!    [`tail`] 供宿主 watchdog 与状态卡取「卡死前最后若干行」，黑屏根因
//!    从此随 failed 终态回到启动器日志页；
//! ③ 可选落盘文件（[`set_file`]，宿主在 start 前把 filesDir/
//!    sunrise-engine.log 传入）—— 重启 App 后完整启动链仍在盘上。
//!
//! 不新增依赖（std + log），不碰上游 submodule（指针纪律 8d520dc）。

use log::{LevelFilter, Log, Metadata, Record};
use std::collections::VecDeque;
use std::io::Write as _;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

const RING_CAP: usize = 240;

struct Backend {
    ring: Mutex<VecDeque<String>>,
    file: Mutex<Option<std::fs::File>>,
    counter: AtomicU64,
}

static BACKEND: OnceLock<&'static Backend> = OnceLock::new();

fn backend() -> &'static Backend {
    BACKEND.get_or_init(|| {
        Box::leak(Box::new(Backend {
            ring: Mutex::new(VecDeque::with_capacity(RING_CAP)),
            file: Mutex::new(None),
            counter: AtomicU64::new(0),
        }))
    })
}

fn epoch_stamp() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let secs = now.as_secs();
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        (secs / 3600) % 24,
        (secs / 60) % 60,
        secs % 60,
        now.subsec_millis()
    )
}

impl Backend {
    fn write_line(&self, line: String) {
        self.counter.fetch_add(1, Ordering::Relaxed);
        // 环形缓冲（丢弃最旧）。
        {
            let mut ring = self.ring.lock().unwrap_or_else(|e| e.into_inner());
            if ring.len() >= RING_CAP {
                ring.pop_front();
            }
            ring.push_back(line.clone());
        }
        // 可选文件（追加；写失败静默 —— 日志器绝不能拖死引擎）。
        {
            let mut slot = self.file.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(f) = slot.as_mut() {
                let _ = writeln!(f, "{line}");
            }
        }
        // stderr：桌面镜像 / adb logcat（Android stdout→logcat main 缓冲）。
        {
            let mut err = std::io::stderr().lock();
            let _ = writeln!(err, "{line}");
        }
    }
}

impl Log for Backend {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() <= log::max_level()
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = format!(
            "{} [{:<5}] [{}] {}",
            epoch_stamp(),
            record.level(),
            record.target().rsplit("::").next().unwrap_or("?"),
            record.args()
        );
        self.write_line(line);
    }

    fn flush(&self) {
        let mut slot = self.file.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(f) = slot.as_mut() {
            let _ = f.flush();
        }
    }
}

/// `log::set_boxed_logger` 的分发壳（Backend 本体由 [`backend`] 全局单例持有，
/// 环形缓冲/文件句柄查询同源）。
struct Delegator;

impl Log for Delegator {
    fn enabled(&self, metadata: &Metadata) -> bool {
        backend().enabled(metadata)
    }
    fn log(&self, record: &Record) {
        backend().log(record)
    }
    fn flush(&self) {
        backend().flush()
    }
}

/// 安装全局 logger（幂等；重复调用只调级别）。默认 Info，`RUST_LOG`
/// 含 debug/trace 时放宽。安装成功返回 true。
pub fn install() -> bool {
    let level = match std::env::var("RUST_LOG").unwrap_or_default().to_lowercase() {
        s if s.contains("trace") => LevelFilter::Trace,
        s if s.contains("debug") => LevelFilter::Debug,
        s if s.contains("off") => LevelFilter::Off,
        _ => LevelFilter::Info,
    };
    let _ = backend(); // 先建单例（后续 set_file/tail 依赖它，与安装成败无关）
    let installed = log::set_boxed_logger(Box::new(Delegator)).is_ok();
    log::set_max_level(level);
    installed
}

/// 引擎日志落盘目标（追加模式；宿主在 start 前调用）。
pub fn set_file(path: &Path) {
    if let Ok(f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        *backend().file.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
    }
}

/// 环形缓冲末尾 `n` 行（换行连接；不足 `n` 行给全部）。watchdog failed
/// 终态 / 状态卡 / 镜像测试共用。
pub fn tail(n: usize) -> String {
    let ring = backend().ring.lock().unwrap_or_else(|e| e.into_inner());
    let skip = ring.len().saturating_sub(n);
    ring.iter()
        .skip(skip)
        .cloned()
        .collect::<Vec<_>>()
        .join("\n")
}

/// 冻结 C ABI 追加（与 sunrise_embed_* 同口径；只加不改，宿主 dlsym 可达）：
/// 把引擎日志末尾写入 `out_buf`（NUL 终止）。返回写入的字节数（不含 NUL）。
///
/// # Safety
/// `out_buf` 必须指向 `out_len` 字节可写缓冲。
#[no_mangle]
pub unsafe extern "C" fn sunrise_embed_logtail(
    out_buf: *mut std::ffi::c_char,
    out_len: std::ffi::c_int,
) -> std::ffi::c_int {
    if out_buf.is_null() || out_len <= 0 {
        return 0;
    }
    let text = tail((out_len as usize / 2).min(40));
    let bytes = text.as_bytes();
    let take = bytes.len().min(out_len as usize - 1);
    std::ptr::copy_nonoverlapping(bytes.as_ptr() as *const std::ffi::c_char, out_buf, take);
    *out_buf.add(take) = 0;
    take as std::ffi::c_int
}

const _: () = {
    assert!(std::mem::size_of::<std::ffi::c_int>() == 4);
};

/// 冻结 C ABI 追加（v0.2.79）：宿主侧设置引擎日志落盘文件（NUL 终止路径，
/// 追加模式）。Android 两条路径（NativeActivity/host_jni）以 Rust 直调
/// [`set_file`]（同 crate 内），iOS 跨 .a 只能用 C ABI —— 本口子补齐
/// iOS 落盘（参考 wasm-port shell 协调器取证口径：引擎日志必须在宿主
/// 侧有持久文件，不能只活在内环缓冲里）。路径 NULL/空 = 关闭落盘。
/// rc=0 成功（含关闭）；rc=1 打开失败（路径不可写）。
///
/// # Safety
/// `path` 必须为合法 C 字符串指针（可为 NULL）。
#[no_mangle]
pub unsafe extern "C" fn sunrise_embed_set_log_file(path: *const std::ffi::c_char) -> std::ffi::c_int {
    if path.is_null() {
        *backend().file.lock().unwrap_or_else(|e| e.into_inner()) = None;
        return 0;
    }
    let text = unsafe { std::ffi::CStr::from_ptr(path) }
        .to_string_lossy()
        .into_owned();
    if text.is_empty() {
        *backend().file.lock().unwrap_or_else(|e| e.into_inner()) = None;
        return 0;
    }
    match std::fs::OpenOptions::new().create(true).append(true).open(&text) {
        Ok(f) => {
            *backend().file.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
            0
        }
        Err(_) => 1,
    }
}
