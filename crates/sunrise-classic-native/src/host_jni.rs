//! v0.2.78 宿主复用（用户裁定四步路线第二步）：:game 进程
//! `GameSunriseActivity` 的 JNI 入口层 —— Sunrise 从独立 NativeActivity
//! 改走 Java 版同款宿主 Activity，虚拟按键/虚拟鼠标控件系统（GameControls
//! overlay）原样复用，出口经 GameIpc.sunriseDirect 同进程直调本层。
//!
//! 与 NativeActivity 路径（android_main）并存不互斥：
//! - NativeActivity：自带触屏路由（半屏分区 + 隐区摇杆），无控件层 ——
//!   兜底路径保留（Manifest 旧 Activity 不动）；
//! - 本层：无路由（宿主 Kotlin 侧 GameView 同款语义路由完毕才进来，
//!   见 GameIpc.sunriseDirect 分支），输入直转 sunrise_embed_*；
//!   窗口经 ANativeWindow_fromSurface 从 SurfaceView holder 取得
//!   （外部窗口句柄路径 = sunrise-embed make_external_surface kind=1，
//!   mirror 测试已验证）；状态落盘线程与 NativeActivity 路径同格式
//!   （filesDir/sunrise-engine-status.json，主进程 sunrise_native_state
//!   直读 + launcher 日志轮询依赖，两路径共享同一观测面）。
//!
//! 符号：Java_com_quartz_launcher_GameSunriseActivity_* 由 JVM 经
//! System.loadLibrary("sunrise_native") 后按名绑定（librustmc JNI 口径）。

use std::ffi::CString;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

// ---- 引擎宿主 C ABI（sunrise-embed rlib 链入本 cdylib）----
extern "C" {
    fn sunrise_embed_start(
        resources: *const std::ffi::c_char,
        home: *const std::ffi::c_char,
        game_dir: *const std::ffi::c_char,
        surface_kind: std::ffi::c_int,
        surface_ptr: *mut std::ffi::c_void,
        width: u32,
        height: u32,
        out_err: *mut std::ffi::c_char,
        out_err_len: std::ffi::c_int,
    ) -> std::ffi::c_int;
    fn sunrise_embed_stop() -> std::ffi::c_int;
    fn sunrise_embed_status(out_json: *mut std::ffi::c_char, out_len: std::ffi::c_int)
        -> std::ffi::c_int;
    fn sunrise_embed_touch(x: f32, y: f32, phase: std::ffi::c_int, pointer_id: i64);
    fn sunrise_embed_scroll(x: f32, y: f32, steps: f32);
    fn sunrise_embed_key(name: *const std::ffi::c_char, pressed: std::ffi::c_int);
    fn sunrise_embed_mouse(button: std::ffi::c_int, pressed: std::ffi::c_int);
    fn sunrise_embed_turn(dyaw: f32, dpitch: f32);
    fn sunrise_embed_resize(width: u32, height: u32);
    fn sunrise_embed_focus(focused: std::ffi::c_int);
    fn sunrise_embed_is_grabbed() -> std::ffi::c_int;
}

// libandroid.so（ndk-sys 已链接）：SurfaceView holder Surface → ANativeWindow。
extern "C" {
    fn ANativeWindow_fromSurface(
        env: *mut jni::sys::JNIEnv,
        surface: jni::sys::jobject,
    ) -> *mut std::ffi::c_void;
    fn ANativeWindow_release(window: *mut std::ffi::c_void);
}

/// 宿主递入目标：1 = Android ANativeWindow（sunrise-embed 同口径常量）。
const SURFACE_ANDROID_WINDOW: std::ffi::c_int = 1;
/// 触摸相位（QuartzRustMcUi.m / sunrise-embed 同口径）。
const PHASE_BEGAN: std::ffi::c_int = 0;
const PHASE_MOVED: std::ffi::c_int = 1;
const PHASE_ENDED: std::ffi::c_int = 2;
const PHASE_CANCELLED: std::ffi::c_int = 3;
const PHASE_HOVER: std::ffi::c_int = 4;

/// 当前宿主持有的 ANativeWindow 指针（nativeStart acquire / nativeStop release）。
static HOST_WINDOW: Mutex<usize> = Mutex::new(0);
/// 状态落盘线程代际：nativeStart 每次自增，旧线程看到代际不符即自退
/// （stop 不等线程 join，代际对账防串写）。
static WATCHER_GEN: AtomicUsize = AtomicUsize::new(0);
/// watcher 自退开关（nativeStop 置位，next start 复位）。
static WATCHER_QUIT: AtomicBool = AtomicBool::new(false);

/// 状态 JSON 直读（sunrise_embed_status → String；失败回 stopped）。
fn status_json() -> String {
    let mut buf = vec![0i8; 2048];
    let rc = unsafe { sunrise_embed_status(buf.as_mut_ptr() as *mut _, buf.len() as _) };
    if rc != 0 {
        return r#"{"state":"stopped","secs":0.0,"error":null}"#.to_owned();
    }
    unsafe { std::ffi::CStr::from_ptr(buf.as_ptr() as *const _) }.to_string_lossy().into_owned()
}

/// JSON 字符串安全转义（NativeActivity 路径 escape_json 同口径：状态文件
/// 是手工 format! 拼 JSON，日志文本引号/反斜杠不转义会弄坏整个状态文件）。
fn escape_json(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// 状态落盘线程（NativeActivity write_status 同语义）：1s 节流 + 状态字
/// 变化即写 + starting ≥10s 心跳注入引擎最新一行日志 + 180s 无进展超时
/// 兜底（主动 stop → failed 终态，黑屏挂死有出路）。终止：终态 / 代际
/// 失配 / WATCHER_QUIT。
fn watcher_loop(status_path: std::path::PathBuf, gen: usize) {
    let mut last_state = String::new();
    let mut last_write = std::time::Instant::now() - std::time::Duration::from_secs(2);
    let started_at = std::time::Instant::now();
    loop {
        if WATCHER_QUIT.load(Ordering::Relaxed) || WATCHER_GEN.load(Ordering::Relaxed) != gen {
            return;
        }
        let mut text = status_json();
        let state = text
            .split("\"state\":\"")
            .nth(1)
            .and_then(|s| s.split('"').next())
            .unwrap_or("")
            .to_owned();
        if state == "starting" {
            let elapsed = started_at.elapsed().as_secs();
            if elapsed >= 10 && !text.contains("\"error\":\"") {
                let latest = escape_json(sunrise_embed::logger::tail(1).trim());
                let stage = if latest.is_empty() {
                    String::new()
                } else {
                    format!("；最新：{latest}")
                };
                text = format!(
                    "{{\"state\":\"starting\",\"secs\":{elapsed}.0,\"error\":\"引擎启动中，已 {elapsed}s（180s 无进展将自动退出回启动器）{stage}\"}}"
                );
            }
        }
        if state == "starting" && started_at.elapsed().as_secs() > 180 {
            // 超时兜底：引擎卡死（wgpu 设备枚举挂起等）—— 主动停 + failed 落盘。
            unsafe { sunrise_embed_stop() };
            text = format!(
                "{{\"state\":\"failed\",\"secs\":0.0,\"error\":\"启动 180s 无进展已自动停止（最后日志：{}）\"}}",
                escape_json(&sunrise_embed::logger::tail(6))
            );
            let _ = std::fs::write(&status_path, &text);
            return;
        }
        let changed = *last_state != state;
        if !changed && last_write.elapsed() < std::time::Duration::from_secs(1) {
            std::thread::sleep(std::time::Duration::from_millis(250));
            continue;
        }
        last_state = state.clone();
        last_write = std::time::Instant::now();
        let tmp = status_path.with_extension("json.tmp");
        if std::fs::write(&tmp, &text).is_ok() {
            let _ = std::fs::rename(&tmp, &status_path); // 原子覆写纪律
        }
        if matches!(state.as_str(), "failed" | "exited" | "orphaned") {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
}

/// jstring → String（GetStringUTFChars 托管拷贝；null/非 UTF-8 → 空）。
fn jstring_to_string(env: &mut jni::JNIEnv, s: jni::sys::jstring) -> String {
    if s.is_null() {
        return String::new();
    }
    match env.get_string(unsafe { &jni::objects::JString::from_raw(s) }) {
        Ok(t) => t.to_string_lossy().into_owned(),
        Err(_) => String::new(),
    }
}

/// 启动引擎（SurfaceView surfaceCreated 后宿主调用）：
/// ANativeWindow_fromSurface acquire → sunrise_embed_start → watcher 落盘。
/// 返回 0 成功；非 0 = sunrise_embed_start rc（out 错误经日志链路可见）。
///
/// # Safety
/// JVM 回调：env/surface 必须有效；字符串参数为宿主持有的 jstring。
#[no_mangle]
pub unsafe extern "system" fn Java_com_quartz_launcher_GameSunriseActivity_nativeStart(
    env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
    surface: jni::sys::jobject,
    width: jni::sys::jint,
    height: jni::sys::jint,
    resources: jni::sys::jstring,
    home: jni::sys::jstring,
    game_dir: jni::sys::jstring,
    internal_dir: jni::sys::jstring,
) -> jni::sys::jint {
    let Ok(mut env) = jni::JNIEnv::from_raw(env) else {
        return 2;
    };
    let resources = jstring_to_string(&mut env, resources);
    let home = jstring_to_string(&mut env, home);
    let game_dir = jstring_to_string(&mut env, game_dir);
    let internal_dir = jstring_to_string(&mut env, internal_dir);
    if resources.is_empty() || home.is_empty() || game_dir.is_empty() {
        return 2;
    }
    if surface.is_null() {
        return 2;
    }
    for p in [&home, &game_dir] {
        let _ = std::fs::create_dir_all(p);
    }

    // 上局窗口未释放（surfaceDestroyed 未回调即重建）→ 先停旧局再收新窗。
    let prev = *HOST_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
    if prev != 0 {
        unsafe { sunrise_embed_stop() };
        unsafe { ANativeWindow_release(prev as *mut _) };
        *HOST_WINDOW.lock().unwrap_or_else(|e| e.into_inner()) = 0;
    }
    let window = ANativeWindow_fromSurface(env.get_raw(), surface);
    if window.is_null() {
        return 2;
    }
    *HOST_WINDOW.lock().unwrap_or_else(|e| e.into_inner()) = window as usize;

    // 引擎日志落盘（filesDir/sunrise-engine.log，NativeActivity 路径同文件）。
    if !internal_dir.is_empty() {
        sunrise_embed::logger::set_file(
            &std::path::Path::new(&internal_dir).join("sunrise-engine.log"),
        );
    }

    let res_c = CString::new(resources.as_str()).unwrap_or_default();
    let home_c = CString::new(home.as_str()).unwrap_or_default();
    let game_c = CString::new(game_dir.as_str()).unwrap_or_default();
    let mut err_buf = vec![0i8; 1024];
    let rc = sunrise_embed_start(
        res_c.as_ptr(),
        home_c.as_ptr(),
        game_c.as_ptr(),
        SURFACE_ANDROID_WINDOW,
        window,
        width.max(1) as u32,
        height.max(1) as u32,
        err_buf.as_mut_ptr() as *mut _,
        err_buf.len() as _,
    );
    if rc != 0 {
        // acquire 的窗口仍要释放（引擎没接手）。
        unsafe { ANativeWindow_release(window) };
        *HOST_WINDOW.lock().unwrap_or_else(|e| e.into_inner()) = 0;
        return rc;
    }

    // 状态落盘线程：代际自增，旧线程自退。
    WATCHER_QUIT.store(false, Ordering::Relaxed);
    let gen = WATCHER_GEN.fetch_add(1, Ordering::Relaxed) + 1;
    let status_path = if internal_dir.is_empty() {
        std::path::PathBuf::from("sunrise-engine-status.json")
    } else {
        std::path::Path::new(&internal_dir).join("sunrise-engine-status.json")
    };
    let _ = std::thread::Builder::new()
        .name("sunrise-host-watch".to_owned())
        .spawn(move || watcher_loop(status_path, gen));
    0
}

/// 停止引擎 + 释放窗口（surfaceDestroyed / Activity onDestroy）。
#[no_mangle]
pub unsafe extern "system" fn Java_com_quartz_launcher_GameSunriseActivity_nativeStop(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
) {
    WATCHER_QUIT.store(true, Ordering::Relaxed);
    unsafe { sunrise_embed_stop() };
    let window = *HOST_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
    if window != 0 {
        unsafe { ANativeWindow_release(window as *mut _) };
        *HOST_WINDOW.lock().unwrap_or_else(|e| e.into_inner()) = 0;
    }
}

/// Surface 尺寸变化（surfaceChanged）。
#[no_mangle]
pub unsafe extern "system" fn Java_com_quartz_launcher_GameSunriseActivity_nativeResize(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
    width: jni::sys::jint,
    height: jni::sys::jint,
) {
    sunrise_embed_resize(width.max(1) as u32, height.max(1) as u32);
}

/// 前后台切换（onPause 0 / onResume 1）。
#[no_mangle]
pub unsafe extern "system" fn Java_com_quartz_launcher_GameSunriseActivity_nativeFocus(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
    focused: jni::sys::jint,
) {
    sunrise_embed_focus(focused);
}

/// 触摸事件直转（GameIpc.sunriseDirect：GameView 同款语义路由后进来，
/// 物理像素坐标 + phase 0=Begin 1=Move 2=End 3=Cancel）。
#[no_mangle]
pub unsafe extern "system" fn Java_com_quartz_launcher_GameSunriseActivity_nativeTouch(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
    x: jni::sys::jfloat,
    y: jni::sys::jfloat,
    phase: jni::sys::jint,
    pointer_id: jni::sys::jlong,
) {
    if !(PHASE_BEGAN..=PHASE_HOVER).contains(&phase) {
        return;
    }
    sunrise_embed_touch(x, y, phase, pointer_id);
}

/// 虚拟鼠标键直转（GLFW 口径 0=左 1=右 2=中；GameIpc.mouse）。
#[no_mangle]
pub unsafe extern "system" fn Java_com_quartz_launcher_GameSunriseActivity_nativeMouse(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
    button: jni::sys::jint,
    pressed: jni::sys::jint,
) {
    sunrise_embed_mouse(button, pressed);
}

/// 滚轮直转（GameIpc.scroll；steps 行，正向上）。
#[no_mangle]
pub unsafe extern "system" fn Java_com_quartz_launcher_GameSunriseActivity_nativeScroll(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
    x: jni::sys::jfloat,
    y: jni::sys::jfloat,
    steps: jni::sys::jfloat,
) {
    sunrise_embed_scroll(x, y, steps);
}

/// 视角增量直转（度；GameIpc.sunriseDirect 由 cursor 增量换算）。
#[no_mangle]
pub unsafe extern "system" fn Java_com_quartz_launcher_GameSunriseActivity_nativeTurn(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
    dyaw: jni::sys::jfloat,
    dpitch: jni::sys::jfloat,
) {
    sunrise_embed_turn(dyaw, dpitch);
}

/// 虚拟按键直转（控制套接字命名 `w` `space` `esc`…；GameIpc.key 经
/// GlfwKeys.toSunriseName 换名后进来）。
///
/// # Safety
/// `name` 必须为宿主持有的合法 jstring。
#[no_mangle]
pub unsafe extern "system" fn Java_com_quartz_launcher_GameSunriseActivity_nativeKey(
    env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
    name: jni::sys::jstring,
    pressed: jni::sys::jint,
) {
    let Ok(mut env) = jni::JNIEnv::from_raw(env) else {
        return;
    };
    let name = jstring_to_string(&mut env, name);
    if name.is_empty() {
        return;
    }
    let c = CString::new(name.to_ascii_lowercase()).unwrap_or_default();
    sunrise_embed_key(c.as_ptr(), pressed);
}

/// 当前是否处于游戏内锁定视角态（1 = 3D 世界内，0 = 标题/暂停/背包菜单）。
#[no_mangle]
pub unsafe extern "system" fn Java_com_quartz_launcher_GameSunriseActivity_nativeIsGrabbed(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
) -> jni::sys::jint {
    sunrise_embed_is_grabbed()
}

/// 引擎状态 JSON（jstring；宿主停止链路/调试面板直读，主路径仍走落盘文件）。
///
/// # Safety
/// JVM 回调。
#[no_mangle]
pub unsafe extern "system" fn Java_com_quartz_launcher_GameSunriseActivity_nativeStatus(
    env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
) -> jni::sys::jstring {
    let Ok(mut env) = jni::JNIEnv::from_raw(env) else {
        return std::ptr::null_mut();
    };
    match env.new_string(status_json()) {
        Ok(s) => s.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}
