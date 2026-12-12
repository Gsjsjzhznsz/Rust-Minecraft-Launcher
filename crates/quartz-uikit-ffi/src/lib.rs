//! Quartz UIKit iOS 前端 C-ABI。
//!
//! 这个 crate 只做三件事：
//! 1) 把 quartz-core 的查询/安装/启动能力包成稳定 C ABI；
//! 2) 在 iOS 上把 JLI/Surface 交给 `QuartzIosBridge.m`（同链接单元）；
//! 3) 绝不链接 Tauri/WebView —— UIKit 版不启动 Tauri。
//!
//! 设计约束：
//! - 所有字符串 UTF-8 JSON；调用方用 `qz_uikit_free` 释放；
//! - 长任务走「立即返回 + 进度回调」，避免 Swift 主线程阻塞；
//! - 没有 Tauri `AppHandle`；事件只走 C 回调；
//! - iOS 专属符号只在 `cfg(target_os = "ios")` 下引用，宿主可编译/测试纯逻辑。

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

fn safe_account(a: &quartz_core::auth::Account, selected: Option<&str>) -> Value {
    let kind = match a.kind {
        quartz_core::auth::AccountKind::Microsoft => "microsoft",
        quartz_core::auth::AccountKind::Offline => "offline",
        quartz_core::auth::AccountKind::Authlib => "authlib",
    };
    json!({
        "kind": kind,
        "username": a.username,
        "uuid": a.uuid,
        "selected": selected == Some(a.uuid.as_str()),
    })
}

fn accounts_impl() -> Result<Value, String> {
    let store = quartz_core::auth::load_store().map_err(|e| e.to_string())?;
    let selected = store.selected.as_deref();
    Ok(json!({
        "selected": store.selected,
        "accounts": store.accounts.iter().map(|a| safe_account(a, selected)).collect::<Vec<_>>(),
    }))
}

fn settings_impl() -> Value {
    let s = quartz_core::settings::load();
    json!({
        "memoryMb": s.memory_mb.unwrap_or(2048),
        "downloadThreads": s.download_threads.unwrap_or(0),
        "versionIsolation": s.version_isolation.unwrap_or(false),
        "extraJvmArgs": s.extra_jvm_args,
        "selectedInstance": s.selected_instance,
        "azureConfigured": s.azure_client_id.is_some(),
        "gameDir": quartz_core::paths::minecraft_dir().to_string_lossy(),
        "freeBytes": quartz_core::space::free_space(&quartz_core::paths::game_root()),
    })
}

fn update_settings_impl(raw: &str) -> Result<Value, String> {
    let v: Value = serde_json::from_str(raw).map_err(|e| format!("settings json: {e}"))?;
    let mut s = quartz_core::settings::load();
    if let Some(n) = v.get("memoryMb").and_then(Value::as_u64) {
        s.memory_mb = Some(n.clamp(512, 8192) as u32);
    }
    if let Some(n) = v.get("downloadThreads").and_then(Value::as_u64) {
        s.download_threads = Some(n.clamp(0, 1024) as u32);
    }
    if let Some(b) = v.get("versionIsolation").and_then(Value::as_bool) {
        s.version_isolation = Some(b);
    }
    if let Some(a) = v.get("extraJvmArgs").and_then(Value::as_array) {
        s.extra_jvm_args = a
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|x| !x.is_empty())
            .map(ToString::to_string)
            .collect();
    }
    quartz_core::settings::save(&s).map_err(|e| e.to_string())?;
    Ok(settings_impl())
}

fn instances_store() -> quartz_core::instance::InstanceStore {
    // 与 shell 现状保持一致：root 固定为 .minecraft/instances（Store 内再拼 instances/<id>）
    quartz_core::instance::InstanceStore::new(quartz_core::paths::minecraft_dir().join("instances"))
}

fn instances_impl() -> Result<Value, String> {
    let list = instances_store().load().map_err(|e| e.to_string())?;
    serde_json::to_value(list).map_err(|e| e.to_string())
}

fn create_instance_impl(name: &str, mc: &str) -> Result<Value, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("实例名不能为空".into());
    }
    let mc = mc.trim();
    if mc.is_empty() {
        return Err("MC 版本不能为空".into());
    }
    let id = format!(
        "{}-{}",
        mc.replace('.', "_"),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    );
    let inst = instances_store()
        .create(quartz_core::instance::CreateInstance {
            id,
            name: name.to_string(),
            mc_version: mc.to_string(),
            loader: None,
            java_major: 17,
            memory_mb: quartz_core::settings::load().memory_mb.unwrap_or(2048),
        })
        .map_err(|e| e.to_string())?;
    serde_json::to_value(inst).map_err(|e| e.to_string())
}

fn logs_impl() -> Value {
    let mut out: Vec<Value> = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for dir in [
        quartz_core::paths::logs_dir(),
        quartz_core::paths::game_root().join("logs"),
    ] {
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if !seen.insert(name.clone()) {
                    continue;
                }
                let meta = e.metadata().ok();
                out.push(json!({
                    "name": name,
                    "size": meta.as_ref().map(|m| m.len()).unwrap_or(0),
                    "modified": meta.as_ref()
                        .and_then(|m| m.modified().ok())
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_millis() as u64)
                        .unwrap_or(0),
                }));
            }
        }
    }
    out.sort_by_key(|v| std::cmp::Reverse(v["modified"].as_u64().unwrap_or(0)));
    json!({ "logs": out })
}

fn read_log_impl(name: &str) -> Result<Value, String> {
    if name.is_empty() || name.contains('/') || name.contains('\\') || name.contains("..") {
        return Err("非法日志名".into());
    }
    for dir in [
        quartz_core::paths::logs_dir(),
        quartz_core::paths::game_root().join("logs"),
    ] {
        let p = dir.join(name);
        if p.is_file() {
            let text = std::fs::read_to_string(&p).map_err(|e| e.to_string())?;
            let tail: Vec<&str> = text.lines().rev().take(500).collect();
            let body = tail.into_iter().rev().collect::<Vec<_>>().join("\n");
            return Ok(json!({ "name": name, "text": body }));
        }
    }
    Err(format!("日志不存在：{name}"))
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
fn build_plan(
    version_id: &str,
    instance_id: Option<&str>,
) -> Result<(quartz_core::jvmops::LaunchPlan, u32, PathBuf), String> {
    let resolved =
        quartz_core::meta::resolve_version_chain(version_id).map_err(|e| e.to_string())?;
    let version = resolved.version;
    let jar_path = quartz_core::paths::versions_dir()
        .join(&resolved.jar_version)
        .join(format!("{}.jar", resolved.jar_version));
    if !jar_path.exists() {
        return Err(format!(
            "版本 {} 的 client jar 缺失，请先下载",
            resolved.jar_version
        ));
    }
    let java_major = version
        .java_version
        .as_ref()
        .map(|j| j.major_version)
        .unwrap_or(17);
    let ctx = quartz_core::instance::standard_rules_ctx();
    let allowed: Vec<&quartz_core::model::Library> = version
        .libraries
        .iter()
        .filter(|l| quartz_core::meta::library_allowed(l, &ctx))
        .collect();
    let account = quartz_core::auth::active_account()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "尚未登录，请先添加账号".to_string())?;
    let store = instances_store();
    let (instance_dir, memory) = match instance_id {
        Some(id) => {
            let inst = store
                .get(id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("实例不存在：{id}"))?;
            (store.instance_dir(id), inst.memory_mb)
        }
        None => (
            quartz_core::paths::minecraft_dir(),
            quartz_core::settings::load().memory_mb.unwrap_or(2048),
        ),
    };
    let plan = quartz_core::jvmops::build_launch_plan(&quartz_core::jvmops::PlanInputs {
        ctx: &ctx,
        version: &version,
        allowed_libs: &allowed,
        libraries_root: &quartz_core::paths::libraries_dir(),
        natives_root: &quartz_core::paths::minecraft_dir().join("natives"),
        assets_root: &quartz_core::paths::assets_dir(),
        versions_root: &quartz_core::paths::versions_dir(),
        client_jar_path: Some(jar_path),
        instance_dir: &instance_dir,
        account: &account,
        memory_mb: memory.clamp(512, 8192),
        java_major,
        java_path: None,
        window: None,
        lwjgl_classes_jar: None,
        quick_play_server: None,
        skin_server_url: None,
    })
    .map_err(|e| e.to_string())?;
    let jre = quartz_core::runtime::install_dir(java_major);
    Ok((plan, java_major, jre))
}

#[cfg(target_os = "ios")]
fn launch_impl(version_id: &str, instance_id: Option<&str>) -> Result<Value, String> {
    extern "C" {
        fn quartz_ios_ensure_jit_ready(timeout: i32, out: *mut c_char, len: i32) -> i32;
        fn quartz_ios_launch_game(plan: *const c_char, jre_root: *const c_char) -> i32;
        fn quartz_ios_last_error(out: *mut c_char, len: i32) -> i32;
    }
    let (plan, _major, jre) = build_plan(version_id, instance_id)?;
    let log = quartz_core::paths::logs_dir().join(format!(
        "launch-{}.log",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(quartz_core::paths::logs_dir()).ok();
    let plan_json = json!({
        "jvm_args": plan.jvm_args,
        "classpath": plan.classpath.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>(),
        "main_class": plan.main_class,
        "game_args": plan.game_args,
        "working_dir": plan.working_dir.to_string_lossy(),
        "log_file": log.to_string_lossy(),
    })
    .to_string();
    let plan_c = CString::new(plan_json).map_err(|e| e.to_string())?;
    let jre_c = CString::new(jre.to_string_lossy().to_string()).map_err(|e| e.to_string())?;
    let mut jit = [0i8; 512];
    let jit_rc = unsafe { quartz_ios_ensure_jit_ready(120, jit.as_mut_ptr(), jit.len() as i32) };
    if jit_rc <= 0 {
        return Err(format!(
            "JIT 未就绪：{}",
            unsafe { CStr::from_ptr(jit.as_ptr()) }.to_string_lossy()
        ));
    }
    let rc = unsafe { quartz_ios_launch_game(plan_c.as_ptr(), jre_c.as_ptr()) };
    if rc < 0 {
        let mut buf = [0i8; 1024];
        unsafe { quartz_ios_last_error(buf.as_mut_ptr(), buf.len() as i32) };
        return Err(format!(
            "JLI 启动失败（rc={rc}）：{}",
            unsafe { CStr::from_ptr(buf.as_ptr()) }.to_string_lossy()
        ));
    }
    Ok(json!({ "started": true, "rc": rc, "log": log.to_string_lossy() }))
}

#[cfg(not(target_os = "ios"))]
fn launch_impl(_version_id: &str, _instance_id: Option<&str>) -> Result<Value, String> {
    Err("UIKit 启动仅支持 iOS target".into())
}

async fn install_async(version: String, cb: ProgressCb, ctx: usize) {
    let client = quartz_core::meta::http_client();
    let (tx, mut rx) = tokio::sync::mpsc::channel::<quartz_core::instance::DownloadProgress>(64);
    let task = tokio::spawn(async move {
        quartz_core::instance::install_standard(&client, &version, tx).await
    });
    while let Some(ev) = rx.recv().await {
        if let Some(f) = cb {
            if let Ok(s) = serde_json::to_string(&ev) {
                if let Ok(c) = CString::new(s) {
                    unsafe { f(c.as_ptr(), ctx as *mut c_void) };
                }
            }
        }
    }
    let result = task.await;
    let payload = match result {
        Ok(Ok(())) => json!({"stage":"done","done":true,"percent":100.0}),
        Ok(Err(e)) => json!({"stage":"error","done":true,"error":e.to_string()}),
        Err(e) => json!({"stage":"error","done":true,"error":format!("install task: {e}")}),
    };
    if let Some(f) = cb {
        if let Ok(c) = CString::new(payload.to_string()) {
            unsafe { f(c.as_ptr(), ctx as *mut c_void) };
        }
    }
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
pub extern "C" fn qz_uikit_versions() -> *mut c_char {
    let r = rt().block_on(async {
        let c = quartz_core::meta::http_client();
        quartz_core::meta::fetch_version_manifest(&c).await
    });
    match r {
        Ok(m) => ok(json!({
            "latest": { "release": m.latest.release, "snapshot": m.latest.snapshot },
            "versions": m.versions.iter().map(|v| json!({"id": v.id, "type": v.kind})).collect::<Vec<_>>(),
        })),
        Err(e) => err(e),
    }
}

#[no_mangle]
pub extern "C" fn qz_uikit_accounts() -> *mut c_char {
    match accounts_impl() {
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
    match quartz_core::auth::add_offline_account(name) {
        Ok(a) => ok(safe_account(&a, Some(a.uuid.as_str()))),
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
    let mut store = match quartz_core::auth::load_store() {
        Ok(s) => s,
        Err(e) => return err(e),
    };
    if !store.accounts.iter().any(|a| a.uuid == uuid) {
        return err("账号不存在");
    }
    store.selected = Some(uuid.to_string());
    match quartz_core::auth::save_store(&store) {
        Ok(()) => match accounts_impl() {
            Ok(v) => ok(v),
            Err(e) => err(e),
        },
        Err(e) => err(e),
    }
}

#[no_mangle]
pub extern "C" fn qz_uikit_instances() -> *mut c_char {
    match instances_impl() {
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
    match create_instance_impl(name, mc) {
        Ok(v) => ok(v),
        Err(e) => err(e),
    }
}

#[no_mangle]
pub extern "C" fn qz_uikit_settings() -> *mut c_char {
    ok(settings_impl())
}

#[no_mangle]
/// # Safety
/// C ABI 契约：指针参数必须由 ObjC/Swift 侧按约定传入（可为 NULL 的参数
/// 见各实现内空检查）；返回的 C 字符串须用 qz_uikit_free 归还。
pub unsafe extern "C" fn qz_uikit_update_settings(raw: *const c_char) -> *mut c_char {
    let Some(raw) = (unsafe { take_str(raw) }) else {
        return err("settings 不能为空");
    };
    match update_settings_impl(raw) {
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
    ok(logs_impl())
}

#[no_mangle]
/// # Safety
/// C ABI 契约：指针参数必须由 ObjC/Swift 侧按约定传入（可为 NULL 的参数
/// 见各实现内空检查）；返回的 C 字符串须用 qz_uikit_free 归还。
pub unsafe extern "C" fn qz_uikit_read_log(name: *const c_char) -> *mut c_char {
    let Some(name) = (unsafe { take_str(name) }) else {
        return err("日志名不能为空");
    };
    match read_log_impl(name) {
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
        rt().block_on(install_async(version, cb, ctx));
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
