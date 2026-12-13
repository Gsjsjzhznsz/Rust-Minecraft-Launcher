//! Quartz UIKit iOS 前端 C-ABI。
//!
//! 这个 crate 只做三件事：
//! 1) 把跨平台统一后端 `quartz-app` 的全部能力通过稳定 C ABI 暴露给 iOS UIKit；
//! 2) 在 iOS 上把 JLI/Surface 交给 `QuartzIosBridge.m`（同链接单元）；
//! 3) 绝不链接 Tauri/WebView —— UIKit 版不启动 Tauri。
//!
//! 设计约束：
//! - 所有字符串 UTF-8 JSON；调用方用 `qz_uikit_free` 释放；
//! - 长任务走「立即返回 + 进度回调」，避免 Swift 主线程阻塞；
//! - 没有 Tauri `AppHandle`；事件经 `EventSink` 桥接到 C 回调；
//! - iOS 专属符号只在 `cfg(target_os = "ios")` 下引用，宿主可编译/测试纯逻辑。

use quartz_app::{EventSink, NoopSink};
use serde_json::{json, Value};
use std::ffi::{c_char, c_void, CStr, CString};
use std::path::PathBuf;
use std::sync::OnceLock;

type ProgressCb = Option<unsafe extern "C" fn(*const c_char, *mut c_void)>;

fn rt() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("build tokio runtime")
    })
}

fn cstr(s: String) -> *mut c_char {
    match CString::new(s) {
        Ok(c) => c.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

fn ok(data: Value) -> *mut c_char {
    cstr(json!({ "ok": true, "data": data }).to_string())
}

fn err(e: impl ToString) -> *mut c_char {
    cstr(json!({ "ok": false, "error": e.to_string() }).to_string())
}

unsafe fn take_str<'a>(p: *const c_char) -> Option<&'a str> {
    if p.is_null() {
        return None;
    }
    CStr::from_ptr(p).to_str().ok()
}

fn invoke_cb(cb: ProgressCb, ctx: usize, payload: &Value) {
    if let Some(f) = cb {
        if let Ok(c) = CString::new(payload.to_string()) {
            unsafe { f(c.as_ptr(), ctx as *mut c_void) };
        }
    }
}

/// 将 `quartz_app::EventSink` 事件实时桥接到 iOS C 回调。
struct CallbackSink {
    cb: ProgressCb,
    ctx: usize,
    /// `true` 时直接发 `payload`（兼容旧 `qz_uikit_install` 回调契约）；
    /// `false` 时包装为 `{"event": ..., "payload": ...}`（通用 `qz_uikit_dispatch_async`）。
    raw_payload: bool,
}

impl EventSink for CallbackSink {
    fn emit(&self, event: &str, payload: Value) {
        if self.raw_payload {
            invoke_cb(self.cb, self.ctx, &payload);
        } else {
            invoke_cb(
                self.cb,
                self.ctx,
                &json!({ "event": event, "payload": payload }),
            );
        }
    }
}

#[cfg(target_os = "ios")]
fn launcher_root() -> PathBuf {
    quartz_core::paths::ios_documents_dir()
        .map(|d| d.join("quartz-game"))
        .unwrap_or_else(quartz_core::paths::game_root)
}

#[cfg(not(target_os = "ios"))]
fn launcher_root() -> PathBuf {
    quartz_core::paths::game_root()
}

#[cfg(target_os = "ios")]
fn bridge_keepalive() {
    // C ABI 符号没有 Rust 调用点时，staticlib 不会拉入 quartz-bridge 的对象文件；
    // 这里显式取地址，保证 QuartzIosBridge.m 的 quartz_bridge_* 全部可解析。
    use quartz_bridge::ios_bridge as b;
    let refs: [*const (); 12] = [
        b::quartz_bridge_ios_set_surface as *const (),
        b::quartz_bridge_ios_clear_surface as *const (),
        b::quartz_bridge_ios_surface_ready as *const (),
        b::quartz_bridge_ios_load_renderer as *const (),
        b::quartz_bridge_ios_load_diag as *const (),
        b::quartz_bridge_ios_attach_runtime_vm as *const (),
        b::quartz_bridge_send_cursor_pos as *const (),
        b::quartz_bridge_send_mouse_button as *const (),
        b::quartz_bridge_send_screen_size as *const (),
        b::quartz_bridge_window_ready as *const (),
        b::quartz_bridge_is_grabbed as *const (),
        b::quartz_bridge_api_version as *const (),
    ];
    std::hint::black_box(refs);
}

fn init_impl() -> Result<Value, String> {
    #[cfg(target_os = "ios")]
    bridge_keepalive();
    let root = launcher_root();
    let _ = quartz_core::paths::set_runtime_root(root.clone());
    quartz_core::paths::set_runtime_jres_root(root.join("jres"));
    std::env::set_var("QUARTZ_JRES_ROOT", root.join("jres"));
    let jre17 = quartz_core::runtime::install_dir(17);
    std::env::set_var("QUARTZ_JRE_ROOT", &jre17);
    quartz_core::paths::ensure_layout().map_err(|e| e.to_string())?;
    quartz_core::eventlog::init();
    Ok(json!({
        "gameDir": quartz_core::paths::minecraft_dir().to_string_lossy(),
        "root": root.to_string_lossy(),
        "storageMode": "ios-sandbox",
        "jre17": jre17.to_string_lossy(),
    }))
}

#[cfg(target_os = "ios")]
fn probe_impl() -> Value {
    extern "C" {
        fn quartz_ios_probe_environment(out: *mut c_char, len: i32) -> i32;
    }
    let mut buf = [0i8; 2048];
    let rc = unsafe { quartz_ios_probe_environment(buf.as_mut_ptr(), buf.len() as i32) };
    if rc == 0 {
        let s = unsafe { CStr::from_ptr(buf.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        serde_json::from_str(&s).unwrap_or_else(|_| json!({ "raw": s }))
    } else {
        json!({ "error": "probe failed" })
    }
}

#[cfg(not(target_os = "ios"))]
fn probe_impl() -> Value {
    json!({ "jit_state": -1, "jre_ready": quartz_core::runtime::is_installed(17) })
}

#[cfg(target_os = "ios")]
fn launch_impl(version_id: &str, instance_id: Option<&str>) -> Result<Value, String> {
    extern "C" {
        fn quartz_ios_ensure_jit_ready(timeout: i32, out: *mut c_char, len: i32) -> i32;
        fn quartz_ios_launch_game(plan: *const c_char, jre_root: *const c_char) -> i32;
        fn quartz_ios_last_error(out: *mut c_char, len: i32) -> i32;
        fn quartz_ios_safe_heap_ceiling_mb() -> i32;
    }
    let ios_cfg = quartz_app::ios::load();
    let ceiling = unsafe { quartz_ios_safe_heap_ceiling_mb() };
    let safe_heap_ceiling_mb = if ceiling > 0 {
        Some(ceiling as u32)
    } else {
        None
    };

    // 完全复用跨平台统一启动管线 quartz_app::launch::prepare（四步校验/模组扫描/
    // 版本隔离/extra_jvm_args/渲染器环境变量/Jetsam 堆顶钳制/AFK 限帧解锁）。
    let opts = quartz_app::launch::LaunchOptions {
        version: version_id.to_string(),
        instance_id: instance_id.map(ToString::to_string),
        safe_heap_ceiling_mb,
        ..Default::default()
    };
    let spec = rt().block_on(quartz_app::launch::prepare(&opts, &NoopSink))?;
    let plan_c = CString::new(spec.to_host_plan_json().to_string()).map_err(|e| e.to_string())?;
    let jre_c =
        CString::new(spec.jre_root.to_string_lossy().to_string()).map_err(|e| e.to_string())?;

    // 把纯 Rust 管理的 Prisma 7 选 1 JIT 策略同步到 iOS 桥接层
    std::env::set_var("QUARTZ_IOS_JIT_ENABLER", &ios_cfg.jit_enabler);
    std::env::set_var(
        "QUARTZ_IOS_STRIP_JIT26_SCRIPT",
        if ios_cfg.strip_universal_jit26_script {
            "1"
        } else {
            "0"
        },
    );

    // iOS 系统限制边界：JIT 门控 + 同进程 JLI_Launch（由 PlatformLimits.requires_jit 声明）
    let mut jit = [0i8; 512];
    let jit_rc = unsafe {
        quartz_ios_ensure_jit_ready(
            ios_cfg.jit_timeout_secs as i32,
            jit.as_mut_ptr(),
            jit.len() as i32,
        )
    };
    if jit_rc <= 0 {
        return Err(format!(
            "JIT 未就绪：{}",
            unsafe { CStr::from_ptr(jit.as_ptr()) }.to_string_lossy()
        ));
    }
    let rc = unsafe { quartz_ios_launch_game(plan_c.as_ptr(), jre_c.as_ptr()) };
    if rc < 0 {
        let _ = quartz_app::launch::analyze_exit(
            rc,
            &spec.version_id,
            spec.log_file.to_str(),
            &NoopSink,
        );
        let mut buf = [0i8; 1024];
        unsafe { quartz_ios_last_error(buf.as_mut_ptr(), buf.len() as i32) };
        return Err(format!(
            "JLI 启动失败（rc={rc}）：{}",
            unsafe { CStr::from_ptr(buf.as_ptr()) }.to_string_lossy()
        ));
    }
    Ok(json!({
        "started": true,
        "rc": rc,
        "log": spec.log_file.to_string_lossy(),
        "renderer": spec.renderer,
        "javaMajor": spec.java_major,
        "limits": spec.limits,
        "warnings": spec.warnings,
    }))
}

#[cfg(not(target_os = "ios"))]
fn launch_impl(_version_id: &str, _instance_id: Option<&str>) -> Result<Value, String> {
    Err("UIKit 启动仅支持 iOS target".into())
}

// ---------------------------------------------------------------------------
// C ABI
// ---------------------------------------------------------------------------

#[no_mangle]
pub extern "C" fn quartz_shell_ios_bridge_anchor() {
    // QuartzIosBridge.m 的链接锚点（Tauri shell 里由 ios_bridge.rs 提供）。
    // UIKit 静态库没有 Tauri，这里补一个空符号，保证桥对象被链接进来。
}

#[no_mangle]
/// # Safety
/// C ABI 契约：指针参数必须由 ObjC/Swift 侧按约定传入（可为 NULL 的参数
/// 见各实现内空检查）；返回的 C 字符串须用 qz_uikit_free 归还。
pub unsafe extern "C" fn qz_uikit_free(p: *mut c_char) {
    if !p.is_null() {
        unsafe { drop(CString::from_raw(p)) };
    }
}

#[no_mangle]
pub extern "C" fn qz_uikit_init() -> *mut c_char {
    match init_impl() {
        Ok(v) => ok(v),
        Err(e) => err(e),
    }
}

#[no_mangle]
/// # Safety
/// 跨平台统一后端（`quartz-app`）同步分发入口：`cmd` 须为有效 UTF-8 C 字符串，
/// `args_json` 可为 NULL 或 JSON 字符串；返回字符串须用 `qz_uikit_free` 释放。
pub unsafe extern "C" fn qz_uikit_dispatch(
    cmd: *const c_char,
    args_json: *const c_char,
) -> *mut c_char {
    let Some(cmd) = (unsafe { take_str(cmd) }) else {
        return err("cmd 不能为空");
    };
    let args = match unsafe { take_str(args_json) }.filter(|s| !s.trim().is_empty()) {
        Some(raw) => match serde_json::from_str::<Value>(raw) {
            Ok(v) => v,
            Err(e) => return err(format!("args_json 解析失败：{e}")),
        },
        None => Value::Null,
    };
    match rt().block_on(quartz_app::dispatch(cmd, args, &NoopSink)) {
        Ok(v) => ok(v),
        Err(e) => err(e),
    }
}

#[no_mangle]
/// # Safety
/// 跨平台统一后端（`quartz-app`）异步分发入口：立即返回 0 并在后台线程执行命令，
/// 进度事件以 `{"event":...,"payload":...}` 回调，结束时回调
/// `{"done":true,"ok":true,"data":...}` 或 `{"done":true,"ok":false,"error":...}`。
pub unsafe extern "C" fn qz_uikit_dispatch_async(
    cmd: *const c_char,
    args_json: *const c_char,
    cb: ProgressCb,
    ctx: *mut c_void,
) -> i32 {
    let Some(cmd) = (unsafe { take_str(cmd) }) else {
        return -1;
    };
    let args = match unsafe { take_str(args_json) }.filter(|s| !s.trim().is_empty()) {
        Some(raw) => match serde_json::from_str::<Value>(raw) {
            Ok(v) => v,
            Err(_) => return -2,
        },
        None => Value::Null,
    };
    let cmd = cmd.to_string();
    let ctx = ctx as usize;
    std::thread::spawn(move || {
        let sink = CallbackSink {
            cb,
            ctx,
            raw_payload: false,
        };
        let final_payload = match rt().block_on(quartz_app::dispatch(&cmd, args, &sink)) {
            Ok(data) => json!({ "done": true, "ok": true, "data": data }),
            Err(e) => json!({ "done": true, "ok": false, "error": e }),
        };
        invoke_cb(cb, ctx, &final_payload);
    });
    0
}

#[no_mangle]
pub extern "C" fn qz_uikit_versions() -> *mut c_char {
    match rt().block_on(quartz_app::downloads::versions_manifest()) {
        Ok(v) => ok(v),
        Err(e) => err(e),
    }
}

#[no_mangle]
pub extern "C" fn qz_uikit_accounts() -> *mut c_char {
    match quartz_app::accounts::list() {
        Ok(v) => ok(v),
        Err(e) => err(e),
    }
}

#[no_mangle]
/// # Safety
/// C ABI 契约：指针参数必须由 ObjC/Swift 侧按约定传入（可为 NULL 的参数
/// 见各实现内空检查）；返回的 C 字符串须用 qz_uikit_free 归还。
pub unsafe extern "C" fn qz_uikit_offline_login(name: *const c_char) -> *mut c_char {
    let Some(name) = (unsafe { take_str(name) }) else {
        return err("用户名不能为空");
    };
    match quartz_app::accounts::offline_login(name) {
        Ok(v) => ok(v),
        Err(e) => err(e),
    }
}

#[no_mangle]
/// # Safety
/// C ABI 契约：指针参数必须由 ObjC/Swift 侧按约定传入（可为 NULL 的参数
/// 见各实现内空检查）；返回的 C 字符串须用 qz_uikit_free 归还。
pub unsafe extern "C" fn qz_uikit_select_account(uuid: *const c_char) -> *mut c_char {
    let Some(uuid) = (unsafe { take_str(uuid) }) else {
        return err("uuid 不能为空");
    };
    match quartz_app::accounts::select(uuid) {
        Ok(v) => ok(v),
        Err(e) => err(e),
    }
}

#[no_mangle]
pub extern "C" fn qz_uikit_instances() -> *mut c_char {
    match quartz_app::instances::list() {
        Ok(v) => ok(v),
        Err(e) => err(e),
    }
}

#[no_mangle]
/// # Safety
/// C ABI 契约：指针参数必须由 ObjC/Swift 侧按约定传入（可为 NULL 的参数
/// 见各实现内空检查）；返回的 C 字符串须用 qz_uikit_free 归还。
pub unsafe extern "C" fn qz_uikit_create_instance(
    name: *const c_char,
    mc: *const c_char,
) -> *mut c_char {
    let (Some(name), Some(mc)) = (unsafe { take_str(name) }, unsafe { take_str(mc) }) else {
        return err("名称/版本不能为空");
    };
    match quartz_app::instances::create(&json!({ "name": name, "mcVersion": mc })) {
        Ok(v) => ok(v),
        Err(e) => err(e),
    }
}

#[no_mangle]
pub extern "C" fn qz_uikit_settings() -> *mut c_char {
    ok(quartz_app::settings::get())
}

#[no_mangle]
/// # Safety
/// C ABI 契约：指针参数必须由 ObjC/Swift 侧按约定传入（可为 NULL 的参数
/// 见各实现内空检查）；返回的 C 字符串须用 qz_uikit_free 归还。
pub unsafe extern "C" fn qz_uikit_update_settings(raw: *const c_char) -> *mut c_char {
    let Some(raw) = (unsafe { take_str(raw) }) else {
        return err("settings 不能为空");
    };
    let v: Value = match serde_json::from_str(raw) {
        Ok(v) => v,
        Err(e) => return err(format!("settings json: {e}")),
    };
    match quartz_app::settings::update(&v) {
        Ok(v) => ok(v),
        Err(e) => err(e),
    }
}

#[no_mangle]
pub extern "C" fn qz_uikit_probe() -> *mut c_char {
    ok(probe_impl())
}

#[no_mangle]
pub extern "C" fn qz_uikit_logs() -> *mut c_char {
    ok(quartz_app::diagnostics::logs_list())
}

#[no_mangle]
/// # Safety
/// C ABI 契约：指针参数必须由 ObjC/Swift 侧按约定传入（可为 NULL 的参数
/// 见各实现内空检查）；返回的 C 字符串须用 qz_uikit_free 归还。
pub unsafe extern "C" fn qz_uikit_read_log(name: *const c_char) -> *mut c_char {
    let Some(name) = (unsafe { take_str(name) }) else {
        return err("日志名不能为空");
    };
    match quartz_app::diagnostics::logs_read(name, 500) {
        Ok(v) => ok(v),
        Err(e) => err(e),
    }
}

#[no_mangle]
/// # Safety
/// C ABI 契约：指针参数必须由 ObjC/Swift 侧按约定传入（可为 NULL 的参数
/// 见各实现内空检查）；返回的 C 字符串须用 qz_uikit_free 归还。
pub unsafe extern "C" fn qz_uikit_install(
    version: *const c_char,
    cb: ProgressCb,
    ctx: *mut c_void,
) -> i32 {
    let Some(version) = (unsafe { take_str(version) }) else {
        return -1;
    };
    let version = version.to_string();
    let ctx = ctx as usize;
    std::thread::spawn(move || {
        let sink = CallbackSink {
            cb,
            ctx,
            raw_payload: true,
        };
        let _ = rt().block_on(quartz_app::downloads::versions_install(&version, &sink));
    });
    0
}

#[no_mangle]
pub extern "C" fn qz_uikit_prepare_surface(width: i32, height: i32) -> i32 {
    #[cfg(target_os = "ios")]
    {
        extern "C" {
            fn quartz_ios_surface_create(width: i32, height: i32) -> i32;
        }
        return unsafe { quartz_ios_surface_create(width, height) };
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = (width, height);
        -1
    }
}

#[no_mangle]
/// # Safety
/// C ABI 契约：指针参数必须由 ObjC/Swift 侧按约定传入（可为 NULL 的参数
/// 见各实现内空检查）；返回的 C 字符串须用 qz_uikit_free 归还。
pub unsafe extern "C" fn qz_uikit_launch(
    version: *const c_char,
    instance: *const c_char,
) -> *mut c_char {
    let Some(version) = (unsafe { take_str(version) }) else {
        return err("版本不能为空");
    };
    let instance = unsafe { take_str(instance) }.filter(|s| !s.is_empty());
    match launch_impl(version, instance) {
        Ok(v) => ok(v),
        Err(e) => err(e),
    }
}

#[no_mangle]
pub extern "C" fn qz_uikit_stop() -> *mut c_char {
    ok(
        json!({ "stopped": false, "reason": "同进程 JVM 不能安全 SIGKILL；请在游戏内退出/重启 App" }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dispatch_capabilities_via_c_abi() {
        let cmd = CString::new("app.capabilities").unwrap();
        let args = CString::new("{}").unwrap();
        let ptr = unsafe { qz_uikit_dispatch(cmd.as_ptr(), args.as_ptr()) };
        assert!(!ptr.is_null());
        let text = unsafe { CStr::from_ptr(ptr) }.to_str().unwrap().to_string();
        unsafe { qz_uikit_free(ptr) };
        let parsed: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed["ok"], true);
        let cmds = parsed["data"]["commands"].as_array().unwrap();
        assert!(cmds.iter().any(|c| c == "modrinth.search"));
        assert!(cmds.iter().any(|c| c == "crash.list"));
    }

    #[test]
    fn dispatch_rejects_invalid_json() {
        let cmd = CString::new("settings.get").unwrap();
        let bad = CString::new("{invalid").unwrap();
        let ptr = unsafe { qz_uikit_dispatch(cmd.as_ptr(), bad.as_ptr()) };
        let text = unsafe { CStr::from_ptr(ptr) }.to_str().unwrap().to_string();
        unsafe { qz_uikit_free(ptr) };
        let parsed: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed["ok"], false);
    }
}
