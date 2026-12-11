//! Quartz RustMC 原生引擎 crate（v0.2.59 v1 实装）。
//!
//! 定位：本地原生、AOT 编译、无 JIT / 无 JVM / 无 WebView 的 Rust 体素
//! Minecraft 风格引擎 —— 对齐上游 Horizon（horizon-rust/horizon，MIT）的
//! 「纯 Rust + wgpu、运行期零 Java」路线；v1 世界与渲染为本仓自研
//! （程序化地形 + 程序化材质 + 内嵌中文字图集，无需任何外部资产包）。
//!
//! 冻结 C ABI（三方契约：rustmc_bridge.rs / QuartzRustMcUi.m / 本 crate）：
//! - [`rustmc_ios_start`] / [`rustmc_ios_stop`] —— iOS 壳层直调（rlib 链入）；
//! - [`rustmc_slp_ping`] —— 全平台导出，壳层 spawn_blocking 调用；
//! - [`rustmc_ios_touch`] —— iOS ObjC 触摸事件入口（QuartzRustMcUi.m 调用）；
//! - `android_main` —— Android NativeActivity 入口。v0.2.60 起住在独立
//!   装载 crate rustmc-native（cdylib librustmc.so，[lib].name="rustmc"），
//!   本 crate 经 [`android_entry`] 交出控制流。拆出的根因：本 crate 是
//!   shell-tauri 的 target 依赖，crate-type 含 cdylib 时 iOS 构建连带
//!   链接 libquartz_rustmc.dylib（ObjC 侧符号不可解析 → Undefined
//!   symbols），android_main 又与 android.rs 双定义
//!   （symbol already defined）——两红同为 crate-type/cdylib 形态错位，
//!   纯 rlib + 装载 crate 分离后一并根治。
//!
//! 运行态唯一事实来源：`<data_dir>/engine-status.json`（每秒原子覆写，
//! 键：state/backend/fps/chunks_loaded/chunks_pending/error/uptime_s）。
//! 启动配置：壳层写入的 launch.json（[`cfg::LaunchCfg`] 解析，字段缺省
//! 钳制与壳层 rustmc_bridge 同规则）。

// 桌面（host CI：clippy/test）无 iOS/Android 入口，引擎内部件全是
// 「只被 cfg 掉的入口引用」的 dead_code —— CI clippy -D warnings 全数判红。
// 桌面下放行 dead_code（单测仍真实执行这些模块）；移动端两入口在场，
// dead_code 检查保持严格。
#![cfg_attr(not(any(target_os = "ios", target_os = "android")), allow(dead_code))]

#[cfg(target_os = "android")]
mod android;
mod atlas;
// 桌面镜像运行测试（examples/mirror，feature mirror-test）需要访问引擎
// 内部：仅该 feature 下公开三个模块；默认构建（iOS/Android/CI clippy）
// API 面与原来完全一致。
#[cfg(feature = "mirror-test")]
pub mod cfg;
#[cfg(not(feature = "mirror-test"))]
mod cfg;
#[cfg(feature = "mirror-test")]
pub mod engine;
#[cfg(not(feature = "mirror-test"))]
mod engine;
mod fontmap;
mod input;
mod math;
mod mesher;
mod ping;
#[cfg(feature = "mirror-test")]
pub mod render;
#[cfg(not(feature = "mirror-test"))]
mod render;
mod status;
mod world;

#[cfg(target_os = "android")]
use android_activity::AndroidApp;

use std::ffi::{c_char, c_int, CStr};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, OnceLock};

/// 引擎线程句柄：stop 标记 + alive 标记（幂等重入判定）。
struct EngineHandle {
    stop: Arc<AtomicBool>,
    alive: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

static ENGINE: OnceLock<Mutex<Option<EngineHandle>>> = OnceLock::new();

fn engine_slot() -> &'static Mutex<Option<EngineHandle>> {
    ENGINE.get_or_init(|| Mutex::new(None))
}

/// 把错误文本写入壳层出参缓冲（截断 + NUL 结尾；指针/长度非法则静默放弃）。
fn write_out_err(out_err: *mut c_char, out_err_len: c_int, msg: &str) {
    if out_err.is_null() || out_err_len <= 0 {
        return;
    }
    let buf = unsafe { std::slice::from_raw_parts_mut(out_err as *mut u8, out_err_len as usize) };
    let bytes = msg.as_bytes();
    let n = bytes.len().min(buf.len().saturating_sub(1));
    buf[..n].copy_from_slice(&bytes[..n]);
    buf[n] = 0;
}

/// 从 C 字符串解析 UTF-8（非法 UTF-8/空指针 → None）。
unsafe fn cstr_to_str(p: *const c_char) -> Option<&'static str> {
    if p.is_null() {
        return None;
    }
    unsafe { CStr::from_ptr(p) }.to_str().ok()
}

// ---------------------------------------------------------------------------
// iOS C ABI
// ---------------------------------------------------------------------------

/// iOS 启动引擎（rustmc_bridge.rs ios_launch 直调，safe extern）。
///
/// `view` 为 QuartzRustMcUi.m 递入的全屏画布视图句柄（backing layer =
/// CAMetalLayer）；`cfg_json` 为壳层组装的启动配置 JSON；失败时 rc 非 0
/// 并向 `out_err` 写中文错误。
// FFI 边界约定：入/出参指针在 cstr_to_str/write_out_err 内均已空判，
// 粗指针解引用不会悬空；lint 无法跨函数做流分析，此处显式放行。
#[allow(clippy::not_unsafe_ptr_arg_deref)]
#[no_mangle]
pub extern "C" fn rustmc_ios_start(
    view: *mut std::ffi::c_void,
    cfg_json: *const c_char,
    out_err: *mut c_char,
    out_err_len: c_int,
) -> c_int {
    // 幂等重入：引擎存活则拒绝二次启动。
    {
        let slot = engine_slot().lock().unwrap();
        if let Some(h) = slot.as_ref() {
            if h.alive.load(std::sync::atomic::Ordering::SeqCst) {
                write_out_err(out_err, out_err_len, "引擎已在运行");
                return 1;
            }
        }
    }
    let cfg_text = match unsafe { cstr_to_str(cfg_json) } {
        Some(s) => s.to_string(),
        None => {
            write_out_err(out_err, out_err_len, "启动配置指针非法");
            return 2;
        }
    };
    let cfg = match cfg::LaunchCfg::from_json(&cfg_text) {
        Ok(c) => c,
        Err(e) => {
            write_out_err(out_err, out_err_len, &format!("启动配置非法：{e}"));
            return 3;
        }
    };
    if view.is_null() {
        write_out_err(out_err, out_err_len, "渲染层句柄为空");
        return 4;
    }

    let stop = Arc::new(AtomicBool::new(false));
    let alive = Arc::new(AtomicBool::new(true));
    let thread_stop = Arc::clone(&stop);
    let thread_alive = Arc::clone(&alive);
    // *mut c_void 非 Send：以 usize 跨线程传递，引擎线程内还原。
    let view_addr = view as usize;
    let spawned = std::thread::Builder::new()
        .name("quartz-rustmc".into())
        .spawn(move || {
            engine::run_ios(view_addr as *mut std::ffi::c_void, cfg, thread_stop);
            thread_alive.store(false, std::sync::atomic::Ordering::SeqCst);
        });
    match spawned {
        Ok(thread) => {
            *engine_slot().lock().unwrap() = Some(EngineHandle {
                stop,
                alive,
                thread: Some(thread),
            });
            0
        }
        Err(e) => {
            write_out_err(out_err, out_err_len, &format!("引擎线程启动失败：{e}"));
            5
        }
    }
}

/// iOS 停止引擎（壳层先停引擎再摘渲染层）。未运行亦返回 0（幂等无害）。
///
/// v0.2.62 热修：join 改有界等待 —— 引擎线程可能卡在 CAMetalLayer
/// drawable 饥饿（锁屏/后台/画布被摘后 nextDrawable 永不返回）等不可中断
/// 的系统调用里，无界 join 会把壳层调用方（原同步命令 = 主线程）一起拖死，
/// 表现为「停止无效且无法再启动」。现行为：
/// - 置 stop 标记后有界轮询 alive（3s）：线程正常退出 → join 立即返回；
/// - 超时 → 返回 rc=2 并孤儿化（不再 join）：摘画布 + 强制复位运行态由
///   壳层 rustmc_stop 兜底；孤儿线程若日后从卡点返回，看到 stop 标记即
///   自行退出（幂等无害），极端场景重启 App 才能彻底回收 GPU 资源。
#[no_mangle]
pub extern "C" fn rustmc_ios_stop() -> c_int {
    let handle = engine_slot().lock().unwrap().take();
    let Some(h) = handle else {
        return 0;
    };
    h.stop.store(true, std::sync::atomic::Ordering::SeqCst);
    // 有界等待线程退出（alive=false 是线程闭包的最后一步）。std JoinHandle
    // 无 try_join/timeout，只能轮询 alive；15ms 步进足够灵敏。
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while h.alive.load(std::sync::atomic::Ordering::SeqCst) {
        if std::time::Instant::now() >= deadline {
            return 2; // 卡死孤儿化：join 会永久阻塞，放弃等待
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    if let Some(t) = h.thread {
        let _ = t.join(); // alive 已 false，立即返回
    }
    0
}

/// iOS ObjC 触摸事件入口（QuartzRustMcUi.m touches* 调用）。
/// `phase`：0=Began 1=Moved 2=Ended 3=Cancelled；坐标为画布像素坐标。
#[no_mangle]
pub extern "C" fn rustmc_ios_touch(x: f32, y: f32, phase: c_int, pointer_id: i64) {
    input::push_global(input::TouchEv {
        x,
        y,
        phase: input::Phase::from_c(phase),
        id: pointer_id as u64,
    });
}

/// SLP 直连测速（全平台导出；壳层 spawn_blocking 调用）。
///
/// 入参 `host_json` = {"host":"...","port":25565}；出参 `out_json` 写
/// PingResult JSON（键与 UI types.ts 的 RustMcPingResult 一致）。rc=0
/// 成功；rc!=0 时 out_json 写中文错误文本。
// FFI 边界约定同 rustmc_ios_start：指针空判在 cstr_to_str/写出段内完成。
#[allow(clippy::not_unsafe_ptr_arg_deref)]
#[no_mangle]
pub extern "C" fn rustmc_slp_ping(
    host_json: *const c_char,
    out_json: *mut c_char,
    out_len: c_int,
) -> c_int {
    let (rc, text) = match unsafe { cstr_to_str(host_json) } {
        Some(s) => ping::ping_to_json(s),
        None => (1, "入参指针非法".to_string()),
    };
    if !out_json.is_null() && out_len > 0 {
        let buf = unsafe { std::slice::from_raw_parts_mut(out_json as *mut u8, out_len as usize) };
        let bytes = text.as_bytes();
        let n = bytes.len().min(buf.len().saturating_sub(1));
        buf[..n].copy_from_slice(&bytes[..n]);
        buf[n] = 0;
    }
    rc
}

// ---------------------------------------------------------------------------
// Android NativeActivity 控制流交接
// ---------------------------------------------------------------------------

/// Android 引擎控制流交接：rustmc-native crate 的 `#[no_mangle] fn
/// android_main`（NativeActivity 经 meta-data lib_name=rustmc
/// System.loadLibrary("rustmc") 后调用）转交到本入口，阻塞至 Activity
/// 销毁/退后台退出。（android_main 本体不在本 crate —— 双定义根治，见库文档。）
#[cfg(target_os = "android")]
pub fn android_entry(app: AndroidApp) {
    android::run(app);
}

/// 供 engine/android 模块读取的公共小工具：引擎数据目录守卫（不存在则建）。
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn ensure_dir(p: &PathBuf) -> Result<(), String> {
    std::fs::create_dir_all(p).map_err(|e| format!("创建目录 {} 失败：{e}", p.display()))
}

// 编译期护栏：extern 契约标量宽度（防误改签名后静默漂移）。
const _: () = {
    assert!(std::mem::size_of::<c_int>() == 4);
};
