//! Sunrise 26.3 引擎进程内桥（阶段二，docs/SUNRISE.md）：iOS 专属。
//!
//! 动态加载拓扑：引擎产物 `libsunrise_embed.dylib` 从 `runtime-assets` 在线下载到
//! `<game_root>/sunrise/engine/libsunrise_embed.dylib`，运行期由本模块经 `dlopen`
//! （`RTLD_NOW | RTLD_GLOBAL`）载入并解析 `sunrise_embed_*` C ABI（ObjC 侧通过
//! `dlsym(RTLD_DEFAULT, ...)` 共享同一份全局符号表），与 `libapp.a` 解耦，无需静态链接。
#![cfg(target_os = "ios")]

use serde_json::json;
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};

// ObjC 包装（gen/apple/Sources/QuartzIosBridge/QuartzSunriseUi.m / QuartzIosBridge.m 导出）。
extern "C" {
    fn quartz_sunrise_ui_start() -> *mut c_void;
    fn quartz_sunrise_ui_layer() -> *mut c_void;
    fn quartz_sunrise_ui_stop() -> c_int;
    fn quartz_sunrise_ui_size(out_w: *mut f64, out_h: *mut f64) -> c_int;
    fn quartz_ios_install_crash_hooks(stage: *const c_char);
    fn quartz_ios_redirect_stderr(path: *const c_char);
    fn quartz_ios_set_log_file(path: *const c_char);
    fn quartz_ios_ensure_dyldlv(err_buf: *mut c_char, err_cap: c_int) -> c_int;
    fn quartz_sunrise_ui_set_engine_handle(handle: *mut c_void);
}

mod embed_ffi {
    use std::ffi::{CStr, CString};
    use std::os::raw::{c_char, c_int, c_void};
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::{Mutex, OnceLock};

    unsafe extern "C" {
        fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        fn dlerror() -> *const c_char;
    }
    const RTLD_NOW: c_int = 2;
    const RTLD_LOCAL: c_int = 4;

    pub type FnStart = unsafe extern "C" fn(
        *const c_char,
        *const c_char,
        *const c_char,
        c_int,
        *mut c_void,
        u32,
        u32,
        *mut c_char,
        c_int,
    ) -> c_int;
    pub type FnStop = unsafe extern "C" fn() -> c_int;
    pub type FnStatus = unsafe extern "C" fn(*mut c_char, c_int) -> c_int;
    pub type FnKey = unsafe extern "C" fn(*const c_char, c_int);
    pub type FnTurn = unsafe extern "C" fn(f32, f32);
    pub type FnScroll = unsafe extern "C" fn(f32, f32, f32);
    pub type FnResize = unsafe extern "C" fn(u32, u32);
    pub type FnFocus = unsafe extern "C" fn(c_int);
    pub type FnSetLogFile = unsafe extern "C" fn(*const c_char) -> c_int;

    #[derive(Clone, Copy)]
    pub struct SunriseEmbedApi {
        pub handle: *mut c_void,
        pub start: FnStart,
        pub stop: FnStop,
        pub status: FnStatus,
        pub key: FnKey,
        pub turn: FnTurn,
        pub scroll: FnScroll,
        pub resize: FnResize,
        pub focus: FnFocus,
        pub set_log_file: FnSetLogFile,
    }
    unsafe impl Send for SunriseEmbedApi {}
    unsafe impl Sync for SunriseEmbedApi {}

    static APIS: OnceLock<Mutex<HashMap<PathBuf, SunriseEmbedApi>>> = OnceLock::new();
    static ACTIVE: OnceLock<Mutex<Option<SunriseEmbedApi>>> = OnceLock::new();

    pub fn loaded() -> Option<SunriseEmbedApi> {
        ACTIVE.get().and_then(|m| m.lock().ok()).and_then(|g| *g)
    }

    pub fn load(dylib_path: &Path) -> Result<SunriseEmbedApi, String> {
        let cache = APIS.get_or_init(|| Mutex::new(HashMap::new()));
        if let Ok(guard) = cache.lock() {
            if let Some(&api) = guard.get(dylib_path) {
                unsafe { super::quartz_sunrise_ui_set_engine_handle(api.handle) };
                if let Ok(mut act) = ACTIVE.get_or_init(|| Mutex::new(None)).lock() {
                    *act = Some(api);
                }
                return Ok(api);
            }
        }
        let mut err_buf = vec![0u8; 512];
        let lv_rc = unsafe {
            super::quartz_ios_ensure_dyldlv(err_buf.as_mut_ptr() as *mut c_char, err_buf.len() as c_int)
        };
        if lv_rc != 0 {
            let msg = unsafe { CStr::from_ptr(err_buf.as_ptr() as *const c_char) }
                .to_string_lossy()
                .into_owned();
            return Err(format!("启动 Rust 26.3 引擎前 DyldLVBypass 准备失败({lv_rc})：{msg}"));
        }
        let cpath = CString::new(dylib_path.to_string_lossy().as_bytes())
            .map_err(|_| "libsunrise_embed.dylib 路径含非法字节".to_string())?;
        let handle = unsafe { dlopen(cpath.as_ptr(), RTLD_NOW | RTLD_LOCAL) };
        if handle.is_null() {
            let err = unsafe {
                let p = dlerror();
                if p.is_null() {
                    "unknown dlopen error".to_string()
                } else {
                    CStr::from_ptr(p).to_string_lossy().into_owned()
                }
            };
            return Err(format!("dlopen {} 失败：{err}", dylib_path.display()));
        }
        macro_rules! sym {
            ($name:literal) => {{
                let cname = CString::new($name).unwrap();
                let p = unsafe { dlsym(handle, cname.as_ptr()) };
                if p.is_null() {
                    return Err(format!("libsunrise_embed.dylib 缺少符号：{}", $name));
                }
                unsafe { std::mem::transmute::<*mut c_void, _>(p) }
            }};
        }
        let api = SunriseEmbedApi {
            handle,
            start: sym!("sunrise_embed_start"),
            stop: sym!("sunrise_embed_stop"),
            status: sym!("sunrise_embed_status"),
            key: sym!("sunrise_embed_key"),
            turn: sym!("sunrise_embed_turn"),
            scroll: sym!("sunrise_embed_scroll"),
            resize: sym!("sunrise_embed_resize"),
            focus: sym!("sunrise_embed_focus"),
            set_log_file: sym!("sunrise_embed_set_log_file"),
        };
        if let Ok(mut guard) = cache.lock() {
            guard.insert(dylib_path.to_path_buf(), api);
        }
        unsafe { super::quartz_sunrise_ui_set_engine_handle(api.handle) };
        if let Ok(mut act) = ACTIVE.get_or_init(|| Mutex::new(None)).lock() {
            *act = Some(api);
        }
        Ok(api)
    }
}

const SURFACE_METAL_LAYER: c_int = 0;

fn cstr(value: &str) -> Result<CString, String> {
    CString::new(value).map_err(|e| format!("路径含非法字节：{e}"))
}

/// 引擎状态 JSON（state: starting|running|exited|failed|orphaned|stopped）。
fn engine_status_json() -> serde_json::Value {
    let Some(api) = embed_ffi::loaded() else {
        return json!({ "state": "stopped", "secs": 0.0 });
    };
    let mut buf = vec![0i8; 2048];
    let rc = unsafe { (api.status)(buf.as_mut_ptr() as *mut c_char, buf.len() as c_int) };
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
    let has_manifest = root.join("horizon-resources.json").is_file()
        || root.join("sunrise-resources.json").is_file();
    if !has_manifest {
        return Err(format!(
            "修补产物不存在：{} —— 请在桌面端完成「Sunrise 修补」后，把该目录同步到设备（文件 App / adb），再用「导入修补产物」选择其父目录",
            root.display()
        ));
    }
    if let Ok(true) = quartz_core::sunrise::ensure_prepared_compat(&root) {
        crate::launcher_log("[SUNRISE-iOS] patched missing fluid_state_definitions into block-behaviours.json");
    }
    Ok(root)
}

/// 启动引擎（异步）：返回当前状态（starting）。已运行时报错。
#[tauri::command]
pub async fn sunrise_embed_launch(
    app: tauri::AppHandle,
    state: tauri::State<'_, crate::AppState>,
    width: Option<u32>,
    height: Option<u32>,
) -> Result<serde_json::Value, String> {
    let resources = prepared_root()?;
    let home = quartz_core::sunrise::dir().join("home");
    let game_dir = quartz_core::sunrise::dir().join("game");
    let _ = std::fs::create_dir_all(&home);
    let _ = std::fs::create_dir_all(&game_dir);
    if let Some(name) = quartz_core::sunrise::sync_active_account(&game_dir) {
        crate::launcher_log(&format!("[SUNRISE-iOS] synced active player name: {name}"));
    }
    if let Some(locale) = crate::ios_bridge::preferred_locale() {
        let mode = quartz_core::settings::effective_game_lang_sync();
        let _ = quartz_core::lang::ensure_options_lang_for_version(&game_dir, "26.3", &locale, &mode);
    }
    if let Some(session_path) = quartz_core::sunrise::write_sunrise_session_file(&home) {
        std::env::set_var("HORIZON_SESSION_FILE", &session_path);
        std::env::set_var("SUNRISE_SESSION_FILE", &session_path);
        crate::launcher_log("[SUNRISE-iOS] synced Microsoft session file");
    } else {
        std::env::remove_var("HORIZON_SESSION_FILE");
        std::env::remove_var("SUNRISE_SESSION_FILE");
    }
    let migrated_mods = quartz_core::sunrise::sync_sunrise_mods(&game_dir);
    if migrated_mods > 0 {
        crate::launcher_log(&format!(
            "[RUSTMC-iOS] migrated {migrated_mods} mod(s) to game/horizon-mods"
        ));
    }
    if state.downloading.lock().map_err(|e| e.to_string())?.clone() {
        return Err("另一项 Sunrise 任务进行中".into());
    }

    quartz_core::crash::mark_session_start("sunrise", "Sunrise 26.3");
    let engine_log = quartz_core::paths::logs_dir().join("sunrise-engine.log");
    if let Some(parent) = engine_log.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(log_c) = cstr(&engine_log.to_string_lossy()) {
        unsafe { quartz_ios_set_log_file(log_c.as_ptr()) };
    }
    if let Ok(stage_c) = cstr("sunrise-dlopen") {
        unsafe { quartz_ios_install_crash_hooks(stage_c.as_ptr()) };
    }
    let stderr_log = quartz_core::paths::logs_dir().join("sunrise-stderr.log");
    if let Ok(stderr_c) = cstr(&stderr_log.to_string_lossy()) {
        unsafe { quartz_ios_redirect_stderr(stderr_c.as_ptr()) };
    }

    // 在线按需获取 libsunrise_embed.dylib 与 wasm-std 成员（已落盘则直接复用，下载时实时回报字节进度）
    let mut last_emit = std::time::Instant::now() - std::time::Duration::from_secs(1);
    let engine_dir = quartz_core::sunrise::ensure_ios_engine_with_progress(
        &quartz_core::meta::http_client(),
        |done, total| {
            crate::emit_sunrise_byte_progress(
                &app,
                &mut last_emit,
                "下载 Rust 26.3 iOS 引擎",
                "sunrise-ios-arm64.zip",
                done,
                total,
            );
        },
    )
    .await
    .map_err(|e| format!("Rust 26.3 iOS 引擎下载失败：{e}"))?;
    let horizon_std = engine_dir.join("horizon-wasm-std.wasm");
    let sunrise_std = engine_dir.join("sunrise-wasm-std.wasm");
    let horizon_std_dir = engine_dir.join("horizon-wasm-std");
    if horizon_std_dir.join("manifest.json").is_file() {
        std::env::set_var("HORIZON_WASM_STD_DIR", &horizon_std_dir);
    } else {
        std::env::remove_var("HORIZON_WASM_STD_DIR");
    }
    if horizon_std.is_file() {
        std::env::set_var("HORIZON_WASM_STD", &horizon_std);
    }
    if sunrise_std.is_file() {
        std::env::set_var("SUNRISE_WASM_STD", &sunrise_std);
    }
    crate::launcher_log(&format!(
        "[RUSTMC-iOS] wasm-std dir={}({}) fallback={}({})",
        horizon_std_dir.display(),
        horizon_std_dir.join("manifest.json").is_file(),
        horizon_std.display(),
        horizon_std.is_file()
    ));
    let dylib_path = engine_dir.join("libsunrise_embed.dylib");
    crate::launcher_log(&format!(
        "[SUNRISE-iOS] preparing DyldLVBypass + dlopen {}",
        dylib_path.display()
    ));
    let dylib_for_load = dylib_path.clone();
    let api = tauri::async_runtime::spawn_blocking(move || embed_ffi::load(&dylib_for_load))
        .await
        .map_err(|e| format!("Sunrise 加载线程异常：{e}"))??;
    crate::launcher_log("[SUNRISE-iOS] dlopen + dlsym ok; creating Metal overlay");

    // 同步超分与帧生成配置到环境变量与 QuartzMetalFXLayer
    crate::apply_upscale_env_current_process();
    // 画布先行：无 keyWindow / 无 Metal 设备直接报错，不进引擎。
    let view = unsafe { quartz_sunrise_ui_start() };
    if view.is_null() {
        crate::launcher_log("[SUNRISE-iOS] quartz_sunrise_ui_start returned NULL");
        return Err("启动失败：无法创建 Metal 渲染层（检查设备 Metal 支持）".into());
    }
    crate::launcher_log(&format!("[SUNRISE-iOS] ui_start ok view={view:p}"));
    let layer = unsafe { quartz_sunrise_ui_layer() };
    if layer.is_null() {
        crate::launcher_log("[SUNRISE-iOS] quartz_sunrise_ui_layer returned NULL");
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
    if let Ok(stage_c) = cstr("sunrise-launch") {
        unsafe { quartz_ios_install_crash_hooks(stage_c.as_ptr()) };
    }
    crate::launcher_log(&format!(
        "[SUNRISE-iOS] start dylib={} resources={} home={} game_dir={} layer={:p} size={}x{}",
        dylib_path.display(),
        resources.display(),
        home.display(),
        game_dir.display(),
        layer,
        canvas_w as u32,
        canvas_h as u32
    ));
    if let Ok(log_c) = cstr(&engine_log.to_string_lossy()) {
        let _ = unsafe { (api.set_log_file)(log_c.as_ptr()) };
    }
    let mut err_buf = vec![0i8; 1024];
    let rc = unsafe {
        (api.start)(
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
    // 后台守护线程：引擎线程一旦失败或退出（例如资源/渲染初始化异常），
    // 立即摘除全屏不透明 Metal 遮罩，避免 WebView 被黑屏永久挡死无法交互。
    std::thread::spawn(|| {
        loop {
            std::thread::sleep(std::time::Duration::from_millis(500));
            let status = engine_status_json();
            if !is_engine_active_state(&status) {
                let state_str = status
                    .get("state")
                    .and_then(|v| v.as_str())
                    .unwrap_or("unknown");
                let err_str = status
                    .get("error")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                crate::launcher_log(&format!(
                    "[SUNRISE-iOS] watcher detected state={state_str} err={err_str}; stopping Metal overlay"
                ));
                let _ = unsafe { quartz_sunrise_ui_stop() };
                break;
            }
        }
    });
    Ok(engine_status_json())
}

fn is_engine_active_state(status: &serde_json::Value) -> bool {
    matches!(
        status.get("state").and_then(|v| v.as_str()),
        Some("starting" | "running")
    )
}

/// 引擎状态（非活跃态自动摘除残留 Metal 遮罩，避免挡死 WebView）。
#[tauri::command]
pub fn sunrise_embed_state() -> Result<serde_json::Value, String> {
    let status = engine_status_json();
    if !is_engine_active_state(&status) {
        let _ = unsafe { quartz_sunrise_ui_stop() };
    }
    Ok(status)
}

/// 停止引擎（关单保存，有界等待 10 s）并摘除画布。
#[tauri::command]
pub async fn sunrise_embed_stop_cmd() -> Result<serde_json::Value, String> {
    quartz_core::crash::mark_session_clean_exit();
    let rc = if let Some(api) = embed_ffi::loaded() {
        unsafe { (api.stop)() }
    } else {
        0
    };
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
    if let Some(api) = embed_ffi::loaded() {
        let name_c = cstr(&name.to_ascii_lowercase())?;
        unsafe { (api.key)(name_c.as_ptr(), pressed as c_int) };
    }
    Ok(())
}

/// 视角增量（度）：右半屏拖动由 ObjC 直投，此命令留给 UI 手势/外设。
#[tauri::command]
pub fn sunrise_embed_turn(dyaw: f32, dpitch: f32) -> Result<(), String> {
    if let Some(api) = embed_ffi::loaded() {
        unsafe { (api.turn)(dyaw, dpitch) };
    }
    Ok(())
}

/// 滚轮（steps 行，正为向上）。
#[tauri::command]
pub fn sunrise_embed_scroll(steps: f32) -> Result<(), String> {
    if let Some(api) = embed_ffi::loaded() {
        unsafe { (api.scroll)(0.0, 0.0, steps) };
    }
    Ok(())
}

/// 前后台切换（锁屏/切后台时由 shell 调用）。
#[tauri::command]
pub fn sunrise_embed_focus(focused: bool) -> Result<(), String> {
    if let Some(api) = embed_ffi::loaded() {
        unsafe { (api.focus)(focused as c_int) };
    }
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
