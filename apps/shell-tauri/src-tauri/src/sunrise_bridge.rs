//! Sunrise 26.3 引擎进程内桥（阶段二，docs/SUNRISE.md）：iOS 专属。
//!
//! 链接拓扑：本模块只经 ObjC 包装（QuartzSunriseUi.m，libapp.a 同链接单元）
//! 与引擎宿主 C ABI（libsunrise_embed.a，独立 cargo workspace + 上游补丁，
//! project.yml 并列链接）交互——**不**把 sunrise 依赖引进 src-tauri 的 Rust
//! 依赖图（wgpu 24/30 与 naga 24/30 无法在同一 workspace 的 [patch] 下共存）。
//! 启动链：quartz_sunrise_ui_start（CAMetalLayer 画布）→ sunrise_embed_start
//! （引擎线程：--headless 同步路径 → 上游 embed 钩子停靠 ClientGame → 引擎
//! 自循环渲染到宿主 surface）。修补产物（.local/sunrise-client/26.3）由桌面/
//! CI 修补后经文件夹导入同步（sunrise_import_prepared），JDK 25 无 Mojang
//! 移动端分发，设备端不跑 exporter。
#![cfg(target_os = "ios")]

use serde_json::json;
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};

// ObjC 包装（gen/apple/Sources/QuartzIosBridge/QuartzSunriseUi.m 导出，
// libapp.a 同链接单元，链接期符号解析 —— 与 rustmc_bridge 的 ObjC 声明同款）。
extern "C" {
    /// 主线程同步：建全屏 CAMetalLayer 画布视图，返回视图句柄；失败返回 NULL。
    fn quartz_sunrise_ui_start() -> *mut c_void;
    /// 主线程同步：取画布视图的 backing CAMetalLayer 指针。
    fn quartz_sunrise_ui_layer() -> *mut c_void;
    /// 主线程摘除画布视图；无可摘视图返回非 0。
    fn quartz_sunrise_ui_stop() -> c_int;
    /// 画布像素尺寸（contentsScale 已乘）：1=成功，0=无画布。
    fn quartz_sunrise_ui_size(out_w: *mut f64, out_h: *mut f64) -> c_int;
    fn quartz_ios_install_crash_hooks(stage: *const c_char);
    fn quartz_ios_redirect_stderr(path: *const c_char);
}

// 引擎宿主 C ABI（libsunrise_embed.a 导出；最终二进制链接期解析）。
// v0.2.65 CI 根修：声明收进私有 embed_ffi 模块 —— 顶层 `extern fn
// sunrise_embed_key/turn/scroll/focus` 与下方 #[tauri::command] 同名函数
// 同属本模块值命名空间（E0428），且 generate_handler![sunrise_commands::*]
// 经 `use sunrise_bridge as sunrise_commands` 解析时命中私有 extern 声明
// （E0603 private / E0277 *const i8: CommandArg / E0061 arity），iOS sim /
// IPA / 真机三腿全红（run #69 实锤）。收进子模块后同名消解，FFI 调用点全部
// 改 embed_ffi:: 限定。
mod embed_ffi {
    use std::os::raw::{c_char, c_int, c_void};

    extern "C" {
        pub fn sunrise_embed_start(
            resources: *const c_char,
            home: *const c_char,
            game_dir: *const c_char,
            surface_kind: c_int,
            surface_ptr: *mut c_void,
            width: u32,
            height: u32,
            out_err: *mut c_char,
            out_err_len: c_int,
        ) -> c_int;
        pub fn sunrise_embed_stop() -> c_int;
        pub fn sunrise_embed_status(out_json: *mut c_char, out_len: c_int) -> c_int;
        pub fn sunrise_embed_key(name: *const c_char, pressed: c_int);
        pub fn sunrise_embed_turn(dyaw: f32, dpitch: f32);
        pub fn sunrise_embed_scroll(x: f32, y: f32, steps: f32);
        pub fn sunrise_embed_resize(width: u32, height: u32);
        pub fn sunrise_embed_focus(focused: c_int);
        /// v0.2.79：引擎日志落盘口（Android 两条路径用 Rust 直调 set_file，
        /// iOS 跨 libsunrise_embed.a 只能用 C ABI）—— 日志页可见性的前置。
        pub fn sunrise_embed_set_log_file(path: *const c_char) -> c_int;
    }
}

const SURFACE_METAL_LAYER: c_int = 0;

fn cstr(value: &str) -> Result<CString, String> {
    CString::new(value).map_err(|e| format!("路径含非法字节：{e}"))
}

/// 引擎状态 JSON（state: starting|running|exited|failed|orphaned）。
fn engine_status_json() -> serde_json::Value {
    let mut buf = vec![0i8; 2048];
    let rc = unsafe {
        embed_ffi::sunrise_embed_status(buf.as_mut_ptr() as *mut c_char, buf.len() as c_int)
    };
    if rc != 0 {
        return json!({ "state": "unknown", "secs": 0.0, "error": "status 调用失败" });
    }
    let text = unsafe { CStr::from_ptr(buf.as_ptr() as *const c_char) }.to_string_lossy();
    serde_json::from_str(&text).unwrap_or_else(
        |_| json!({ "state": "unknown", "secs": 0.0, "error": format!("状态解析失败：{text}") }),
    )
}

fn prepared_root() -> Result<std::path::PathBuf, String> {
    let root = quartz_core::sunrise::resources_dir();
    let manifest = root.join("sunrise-resources.json");
    if !manifest.is_file() {
        return Err(format!(
            "修补产物不存在：{} —— 请在桌面端完成「Sunrise 修补」后，把该目录同步到设备（文件 App / adb），再用「导入修补产物」选择其父目录",
            root.display()
        ));
    }
    Ok(root)
}

/// 启动引擎（异步）：返回当前状态（starting）。已运行时报错。
#[tauri::command]
pub async fn sunrise_embed_launch(
    state: tauri::State<'_, crate::AppState>,
    width: Option<u32>,
    height: Option<u32>,
) -> Result<serde_json::Value, String> {
    let resources = prepared_root()?;
    let home = quartz_core::sunrise::dir().join("home");
    let game_dir = quartz_core::sunrise::dir().join("game");
    let _ = std::fs::create_dir_all(&home);
    let _ = std::fs::create_dir_all(&game_dir);
    if state.downloading.lock().map_err(|e| e.to_string())?.clone() {
        return Err("另一项 Sunrise 任务进行中".into());
    }

    // 画布先行：无 keyWindow / 无 Metal 设备直接报错，不进引擎。
    let view = unsafe { quartz_sunrise_ui_start() };
    if view.is_null() {
        return Err("启动失败：无法创建 Metal 渲染层（检查设备 Metal 支持）".into());
    }
    let layer = unsafe { quartz_sunrise_ui_layer() };
    if layer.is_null() {
        let _ = unsafe { quartz_sunrise_ui_stop() };
        return Err("启动失败：无法获取 CAMetalLayer 指针".into());
    }
    let (canvas_w, canvas_h) = {
        let mut w = 0f64;
        let mut h = 0f64;
        let rc = unsafe { quartz_sunrise_ui_size(&mut w, &mut h) };
        if rc != 1 || w < 1.0 || h < 1.0 {
            (
                f64::from(width.unwrap_or(1280)),
                f64::from(height.unwrap_or(720)),
            )
        } else {
            (w, h)
        }
    };

    let resources_c = cstr(&resources.to_string_lossy())?;
    let home_c = cstr(&home.to_string_lossy())?;
    let game_dir_c = cstr(&game_dir.to_string_lossy())?;
    // v0.2.79：引擎日志落盘（<game_root>/sunrise/sunrise-engine.log，追加）。
    // 安装时机先于 sunrise_embed_start（logger::install 在 start 内部执行，
    // set_file 只建单例不装 logger，顺序无关但放在 start 前确保首行就落盘）。
    // 落盘失败不阻塞启动（环缓冲仍可用，watchdog 终态照样带尾部）。
    let engine_log = quartz_core::paths::logs_dir().join("sunrise-engine.log");
    if let Some(parent) = engine_log.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(stage_c) = cstr("sunrise-launch") {
        unsafe { quartz_ios_install_crash_hooks(stage_c.as_ptr()) };
    }
    let stderr_log = quartz_core::paths::logs_dir().join("sunrise-stderr.log");
    if let Ok(stderr_c) = cstr(&stderr_log.to_string_lossy()) {
        unsafe { quartz_ios_redirect_stderr(stderr_c.as_ptr()) };
    }
    crate::launcher_log(&format!(
        "[SUNRISE-iOS] start resources={} home={} game_dir={} layer={:p} size={}x{}",
        resources.display(),
        home.display(),
        game_dir.display(),
        layer,
        canvas_w as u32,
        canvas_h as u32
    ));
    if let Ok(log_c) = cstr(&engine_log.to_string_lossy()) {
        let _ = unsafe { embed_ffi::sunrise_embed_set_log_file(log_c.as_ptr()) };
    }
    let mut err_buf = vec![0i8; 1024];
    let rc = unsafe {
        embed_ffi::sunrise_embed_start(
            resources_c.as_ptr(),
            home_c.as_ptr(),
            game_dir_c.as_ptr(),
            SURFACE_METAL_LAYER,
            layer,
            canvas_w as u32,
            canvas_h as u32,
            err_buf.as_mut_ptr() as *mut c_char,
            err_buf.len() as c_int,
        )
    };
    if rc != 0 {
        let err = unsafe { CStr::from_ptr(err_buf.as_ptr() as *const c_char) }.to_string_lossy();
        let _ = unsafe { quartz_sunrise_ui_stop() };
        return Err(if err.is_empty() {
            format!("引擎启动失败（sunrise_embed_start rc={rc}）")
        } else {
            format!("引擎启动失败：{err}")
        });
    }
    // 引擎线程异步走完整启动链（秒级）：立刻回报 starting，UI 轮询状态。
    Ok(engine_status_json())
}

/// 引擎状态。
#[tauri::command]
pub fn sunrise_embed_state() -> Result<serde_json::Value, String> {
    Ok(engine_status_json())
}

/// 停止引擎（关单保存，有界等待 10 s）并摘除画布。
#[tauri::command]
pub async fn sunrise_embed_stop_cmd() -> Result<serde_json::Value, String> {
    let rc = unsafe { embed_ffi::sunrise_embed_stop() };
    let status = engine_status_json();
    let _ = unsafe { quartz_sunrise_ui_stop() };
    if rc == 2 {
        return Err(format!("停止超时（引擎线程已孤儿化）：{status}"));
    }
    Ok(status)
}

/// 虚拟按键（控制套接字命名：w a s d space esc shift e f3 …）。
#[tauri::command]
pub fn sunrise_embed_key(name: String, pressed: bool) -> Result<(), String> {
    if name.is_empty() {
        return Err("按键名为空".into());
    }
    let name_c = cstr(&name.to_ascii_lowercase())?;
    unsafe { embed_ffi::sunrise_embed_key(name_c.as_ptr(), pressed as c_int) };
    Ok(())
}

/// 视角增量（度）：右半屏拖动由 ObjC 直投，此命令留给 UI 手势/外设。
#[tauri::command]
pub fn sunrise_embed_turn(dyaw: f32, dpitch: f32) -> Result<(), String> {
    unsafe { embed_ffi::sunrise_embed_turn(dyaw, dpitch) };
    Ok(())
}

/// 滚轮（steps 行，正为向上）。
#[tauri::command]
pub fn sunrise_embed_scroll(steps: f32) -> Result<(), String> {
    unsafe { embed_ffi::sunrise_embed_scroll(0.0, 0.0, steps) };
    Ok(())
}

/// 前后台切换（锁屏/切后台时由 shell 调用）。
#[tauri::command]
pub fn sunrise_embed_focus(focused: bool) -> Result<(), String> {
    unsafe { embed_ffi::sunrise_embed_focus(focused as c_int) };
    Ok(())
}

/// 引擎日志位置（<game_root>/sunrise/home/logs/latest.log）。
#[tauri::command]
pub fn sunrise_embed_log_path() -> Result<String, String> {
    Ok(quartz_core::sunrise::dir()
        .join("home")
        .join("logs")
        .join("latest.log")
        .to_string_lossy()
        .to_string())
}
