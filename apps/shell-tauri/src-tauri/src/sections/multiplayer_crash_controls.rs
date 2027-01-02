use crate::*;

/// 联机状态（进程内 EasyTier 运行态 + 组网对端数 + 当前房间会话 + 日志尾）。
#[tauri::command]
pub(crate) async fn multiplayer_status() -> serde_json::Value {
    tokio::spawn(async {
        let _ = multiplayer::refresh_remote_relay_nodes().await;
    });
    json!(multiplayer::status_async().await)
}

/// 房主进入「等待游戏开放局域网自动建房」模式（UDP 224.0.2.60:4445 + latest.log 双轨监听）。
#[tauri::command]
pub(crate) async fn multiplayer_start_auto_scan(
    relay_peer: Option<String>,
    instance_id: Option<String>,
) -> Result<serde_json::Value, String> {
    let _ = multiplayer::refresh_remote_relay_nodes().await;
    multiplayer::start_host_auto_scan(relay_peer, instance_id)?;
    Ok(json!(multiplayer::status_async().await))
}

/// 取消房主自动等待开房扫描。
#[tauri::command]
pub(crate) async fn multiplayer_cancel_auto_scan() -> serde_json::Value {
    multiplayer::cancel_host_auto_scan();
    json!(multiplayer::status_async().await)
}

/// 自动探测游戏最新日志中的局域网开放端口。
#[tauri::command]
pub(crate) fn multiplayer_detect_lan_port(instance_id: Option<String>) -> serde_json::Value {
    json!(multiplayer::detect_lan_port(instance_id.as_deref()))
}

/// 房主一键开房：生成 `QZ-XXXX-XXXX` 联机码并启动进程内 EasyTier 用户态 Host 节点。
#[tauri::command]
pub(crate) async fn multiplayer_create_room(
    port: Option<u16>,
    relay_peer: Option<String>,
    instance_id: Option<String>,
) -> Result<serde_json::Value, String> {
    let _ = multiplayer::refresh_remote_relay_nodes().await;
    let session = multiplayer::create_room(port, relay_peer, instance_id.as_deref())?;
    let status = multiplayer::status_async().await;
    Ok(json!({ "session": session, "status": status }))
}

/// 访客输入联机码一键加入：解析 `QZ-XXXX-XXXX` 并启动进程内 EasyTier 用户态 Guest 节点。
#[tauri::command]
pub(crate) async fn multiplayer_join_room(
    invite_code: String,
    local_port: Option<u16>,
    relay_peer: Option<String>,
) -> Result<serde_json::Value, String> {
    let _ = multiplayer::refresh_remote_relay_nodes().await;
    let session = multiplayer::join_room(&invite_code, local_port, relay_peer)?;
    let status = multiplayer::status_async().await;
    Ok(json!({ "session": session, "status": status }))
}

/// 退出当前联机房间并停止进程内 EasyTier 用户态实例。
#[tauri::command]
pub(crate) async fn multiplayer_leave_room() -> Result<serde_json::Value, String> {
    multiplayer::stop()?;
    Ok(json!(multiplayer::status_async().await))
}

/// 高级手动模式启动联机内核（no-tun + smoltcp + port_forward），返回启动后即时状态。
#[tauri::command]
pub(crate) async fn multiplayer_start(cfg: multiplayer::MpConfig) -> Result<serde_json::Value, String> {
    multiplayer::start(&cfg)?;
    Ok(json!(multiplayer::status_async().await))
}

/// 停止联机内核。
#[tauri::command]
pub(crate) fn multiplayer_stop() -> Result<(), String> {
    multiplayer::stop()
}

/// 联机内核日志尾部（分享排查）。
#[tauri::command]
pub(crate) fn multiplayer_log_tail(max: Option<u32>) -> Vec<String> {
    multiplayer::log_tail(max.unwrap_or(40).max(1) as usize)
}

// ---- 设置 ----

/// 当前设置（不含敏感字段原文：azure_client_id 只返回是否已配置）。
#[tauri::command]
pub(crate) fn get_settings() -> serde_json::Value {
    let s = settings::load();
    json!({
        "extraJvmArgs": s.extra_jvm_args,
        "azureClientIdSet": s.azure_client_id.is_some(),
        "azureClientId": s.azure_client_id,
        "memoryMb": s.memory_mb,
        "selectedInstance": s.selected_instance,
        "gameSource": s.game_source.clone().unwrap_or_else(|| "auto".into()),
        "addonSource": s.addon_source.clone().unwrap_or_else(|| "auto".into()),
        "curseforgeApiKeySet": s.curseforge_api_key.is_some(),
        // v0.2.42：下载线程数（0 = 自动）/ 版本隔离开关。
        "downloadThreads": s.download_threads.unwrap_or(0),
        "versionIsolation": s.version_isolation.unwrap_or(false),
        "verboseLog": s.verbose_log.unwrap_or(false),
        "skipIntegrityCheck": s.skip_integrity_check.unwrap_or(false),
        "upscale": s.upscale.clone().unwrap_or_default().normalized(),
        "jvmAutoTune": s.jvm_auto_tune.unwrap_or(true),
        "jvmTuneProfile": quartz_core::jvm_tuner::normalize_profile(
            s.jvm_tune_profile.as_deref().unwrap_or("auto"),
        ),
        "gameLangSync": s.game_lang_sync.clone().unwrap_or_else(|| "launcher".into()),
        "telemetryEnabled": s.telemetry_enabled.unwrap_or(true),
    })
}

/// 读取镜像源档位（游戏源 / 资源平台源）。
#[tauri::command]
pub(crate) fn get_mirror_sources() -> serde_json::Value {
    let s = settings::load();
    json!({
        "gameSource": s.game_source.clone().unwrap_or_else(|| "auto".into()),
        "addonSource": s.addon_source.clone().unwrap_or_else(|| "auto".into()),
    })
}

/// 设置镜像源档位（参照实现 三档：auto / official / mirror）。
#[tauri::command]
pub(crate) fn set_mirror_sources(game: Option<String>, addon: Option<String>) -> Result<(), String> {
    let mut s = settings::load();
    if let Some(g) = &game {
        if !["auto", "official", "mirror"].contains(&g.as_str()) {
            return Err(format!("不支持的档位：{g}"));
        }
        s.game_source = Some(g.clone());
    }
    if let Some(a) = &addon {
        if !["auto", "official", "mirror"].contains(&a.as_str()) {
            return Err(format!("不支持的档位：{a}"));
        }
        s.addon_source = Some(a.clone());
    }
    settings::save(&s).map_err(|e| e.to_string())
}

/// 详细启动日志开关（默认关闭）。
#[tauri::command]
pub(crate) fn set_verbose_logging(enabled: bool) -> Result<(), String> {
    let mut s = settings::load();
    s.verbose_log = Some(enabled);
    settings::save(&s).map_err(|e| e.to_string())
}

/// 覆盖式设置用户自定义 JVM 参数。
#[tauri::command]
pub(crate) fn set_jvm_args_cmd(args: Vec<String>) -> Result<(), String> {
    settings::set_jvm_args(args)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// 切换 JVM 自动调优开关/档位，并返回最新实时预览。
#[tauri::command]
pub(crate) fn set_jvm_auto_tune(
    enabled: bool,
    profile: Option<String>,
) -> Result<quartz_core::jvm_tuner::JvmTunePreview, String> {
    let s = settings::set_jvm_auto_tune(enabled, profile).map_err(|e| e.to_string())?;
    let mem = get_memory_mb_inner();
    let prof = s.jvm_tune_profile.as_deref().unwrap_or("auto");
    Ok(quartz_core::jvm_tuner::preview(
        s.jvm_auto_tune.unwrap_or(true),
        prof,
        mem,
        17,
        &s.extra_jvm_args,
    ))
}

/// 获取当前硬件与内存分配下的 JVM 自动调优实时预览。
#[tauri::command]
pub(crate) fn get_jvm_tune_preview(
    java_major: Option<u32>,
    memory_mb: Option<u32>,
) -> quartz_core::jvm_tuner::JvmTunePreview {
    let s = settings::load();
    let mem = memory_mb.unwrap_or_else(get_memory_mb_inner);
    let major = java_major.unwrap_or(17);
    let prof = s.jvm_tune_profile.as_deref().unwrap_or("auto");
    quartz_core::jvm_tuner::preview(
        s.jvm_auto_tune.unwrap_or(true),
        prof,
        mem,
        major,
        &s.extra_jvm_args,
    )
}

// ==================== v0.2.41 崩溃分析 / 控件布局 / 灵敏度 ====================

/// 崩溃报告历史（crash-reports/*.json，created_at 倒序，最多 50 条）。
#[tauri::command]
pub(crate) fn list_crash_reports() -> Vec<quartz_core::crash::CrashSummary> {
    quartz_core::crash::list_reports()
}

/// 读取单份崩溃分析报告。
#[tauri::command]
pub(crate) fn read_crash_report(id: String) -> Option<quartz_core::crash::CrashAnalysis> {
    quartz_core::crash::read_report(&id)
}

/// 删除崩溃报告。
#[tauri::command]
pub(crate) fn delete_crash_report(id: String) -> Result<bool, String> {
    let p = quartz_core::crash::reports_dir().join(format!("{id}.json"));
    if !p.exists() {
        return Err("报告不存在".into());
    }
    std::fs::remove_file(&p)
        .map(|_| true)
        .map_err(|e| e.to_string())
}

/* ============ 插件系统（前端热重载 / WASM / 原生后端 Hook） ============ */

#[tauri::command]
pub(crate) fn plugin_list() -> Vec<quartz_core::plugins::PluginSummary> {
    quartz_core::plugins::list_plugins()
}

#[tauri::command]
pub(crate) fn plugin_load_bundle(id: String) -> Result<quartz_core::plugins::PluginBundle, String> {
    quartz_core::plugins::load_plugin_bundle(&id)
}

#[tauri::command]
pub(crate) fn plugin_save_file(
    id: String,
    rel_path: String,
    content: String,
) -> Result<quartz_core::plugins::PluginBundle, String> {
    quartz_core::plugins::save_plugin_file(&id, &rel_path, &content)
}

#[tauri::command]
pub(crate) fn plugin_save_wasm_base64(
    id: String,
    wasm_base64: String,
) -> Result<quartz_core::plugins::PluginBundle, String> {
    let bytes = quartz_core::plugins::b64_decode(wasm_base64.trim())
        .map_err(|e| format!("WASM Base64 解码失败：{e}"))?;
    quartz_core::plugins::save_plugin_wasm(&id, &bytes)
}

#[tauri::command]
pub(crate) fn plugin_import_zip_base64(
    zip_base64: String,
) -> Result<quartz_core::plugins::PluginBundle, String> {
    let bytes = quartz_core::plugins::b64_decode(zip_base64.trim())
        .map_err(|e| format!("插件包 Base64 解码失败：{e}"))?;
    quartz_core::plugins::import_plugin_zip(&bytes)
}

#[tauri::command]
pub(crate) fn plugin_set_enabled(id: String, enabled: bool) -> Result<bool, String> {
    quartz_core::plugins::set_plugin_enabled(&id, enabled)
}

#[tauri::command]
pub(crate) fn plugin_delete(id: String) -> Result<bool, String> {
    quartz_core::plugins::delete_plugin(&id)
}

#[tauri::command]
pub(crate) fn plugin_create_blank(
    id: String,
    name: String,
) -> Result<quartz_core::plugins::PluginBundle, String> {
    quartz_core::plugins::create_blank_plugin(&id, &name)
}

#[tauri::command]
pub(crate) fn plugin_create_sample() -> Result<quartz_core::plugins::PluginBundle, String> {
    quartz_core::plugins::create_sample_plugin()
}

#[tauri::command]
pub(crate) async fn cleaner_scan() -> Result<quartz_core::cleaner::CleanScanReport, String> {
    tokio::task::spawn_blocking(quartz_core::cleaner::scan_junk)
        .await
        .map_err(|e| format!("垃圾扫描线程异常：{e}"))
}

#[tauri::command]
pub(crate) async fn cleaner_clean(categories: Vec<String>) -> Result<quartz_core::cleaner::CleanResult, String> {
    tokio::task::spawn_blocking(move || quartz_core::cleaner::clean_junk(&categories))
        .await
        .map_err(|e| format!("垃圾清理线程异常：{e}"))
}

#[tauri::command]
pub(crate) async fn plugin_list_repo() -> Vec<quartz_core::plugins::BuiltinPluginCatalogItem> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(6))
        .user_agent("Quartz-Launcher")
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());
    quartz_core::plugins::fetch_online_plugin_catalog(&client).await
}

#[tauri::command]
pub(crate) async fn plugin_install_repo(
    id: String,
    download_url: Option<String>,
) -> Result<quartz_core::plugins::PluginBundle, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .user_agent("Quartz-Launcher")
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());
    quartz_core::plugins::install_repo_plugin_online(&client, &id, download_url.as_deref()).await
}

#[tauri::command]
pub(crate) fn plugin_get_storage(id: String) -> Result<serde_json::Value, String> {
    quartz_core::plugins::get_plugin_storage(&id)
}

#[tauri::command]
pub(crate) fn plugin_set_storage(id: String, data: serde_json::Value) -> Result<(), String> {
    quartz_core::plugins::set_plugin_storage(&id, data)
}

#[tauri::command]
pub(crate) fn plugin_sync_backend_hooks(
    patch: quartz_core::plugins::BackendHookPatch,
) -> Result<quartz_core::plugins::MergedBackendHooks, String> {
    quartz_core::plugins::sync_backend_hooks(patch)
}

#[tauri::command]
pub(crate) fn plugin_clear_backend_hooks(plugin_id: String) {
    quartz_core::plugins::clear_backend_hooks(&plugin_id);
}

#[tauri::command]
pub(crate) fn plugin_get_backend_hooks() -> quartz_core::plugins::MergedBackendHooks {
    quartz_core::plugins::merged_backend_hooks()
}

#[tauri::command]
pub(crate) fn plugin_detect_environments() -> quartz_core::plugins::EnvironmentSnapshot {
    quartz_core::plugins::detect_environments()
}

#[tauri::command]
pub(crate) fn plugin_get_env_config() -> quartz_core::plugins::PluginEnvConfig {
    quartz_core::plugins::load_env_config()
}

#[tauri::command]
pub(crate) fn plugin_save_env_config(
    config: quartz_core::plugins::PluginEnvConfig,
) -> Result<quartz_core::plugins::PluginEnvConfig, String> {
    quartz_core::plugins::save_env_config(&config)
}

#[tauri::command]
pub(crate) fn plugin_register_custom_renderer(
    renderer: quartz_core::plugins::CustomPluginRenderer,
) -> Result<quartz_core::plugins::PluginEnvConfig, String> {
    quartz_core::plugins::register_custom_renderer(renderer)
}

#[tauri::command]
pub(crate) fn plugin_remove_custom_renderer(
    id: String,
) -> Result<quartz_core::plugins::PluginEnvConfig, String> {
    quartz_core::plugins::remove_custom_renderer(&id)
}

#[tauri::command]
pub(crate) async fn plugin_download_runtime(
    kind: String,
    url: String,
) -> Result<quartz_core::plugins::DetectedRuntimeInfo, String> {
    let rewritten = quartz_core::plugins::rewrite_url(url.trim());
    if !rewritten.starts_with("http://") && !rewritten.starts_with("https://") {
        return Err("请输入有效的 http/https 便携包 (.zip) 下载地址".to_string());
    }
    let client = quartz_core::meta::http_client();
    let resp = client
        .get(&rewritten)
        .send()
        .await
        .map_err(|e| format!("下载运行环境失败：{e}"))?;
    if !resp.status().is_success() {
        return Err(format!("下载失败，HTTP {}", resp.status()));
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("读取下载内容失败：{e}"))?;
    quartz_core::plugins::install_runtime_zip(&kind, &bytes)
}

/// 冷启动检测上次是否因崩溃突然关闭启动器；若是则自动分析磁盘最新日志/官方崩溃报告并落盘。
#[tauri::command]
pub(crate) fn check_unhandled_crash() -> Option<quartz_core::crash::CrashAnalysis> {
    quartz_core::crash::check_unhandled_crash()
}

/// 手动或退出后立即分析磁盘上最新的 Java / Sunrise 崩溃日志与官方崩溃报告，并广播 crash://report。
#[tauri::command]
pub(crate) fn analyze_latest_crash(
    engine: Option<String>,
    app: AppHandle,
) -> Result<quartz_core::crash::CrashAnalysis, String> {
    let analysis =
        quartz_core::crash::analyze_latest_from_disk(engine.as_deref(), None, false)?;
    quartz_core::crash::mark_session_clean_exit();
    let _ = app.emit("crash://report", &analysis);
    Ok(analysis)
}

/// 崩溃分析开关（设置→诊断；默认开）。
#[tauri::command]
pub(crate) fn set_crash_analysis_enabled(enabled: bool) -> Result<(), String> {
    quartz_core::settings::set_crash_analysis(enabled)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// 控件布局列表（不含 classic；编辑器主列表）。
#[tauri::command]
pub(crate) fn list_control_layouts() -> Vec<quartz_core::controls::ControlLayout> {
    quartz_core::controls::list_layouts()
}

/// 写控件布局（校验先行；同时覆盖同名）。
#[tauri::command]
pub(crate) fn write_control_layout(layout: quartz_core::controls::ControlLayout) -> Result<(), String> {
    quartz_core::controls::write_layout(&layout)
}

/// 删除控件布局（classic 保护；active 指针联动清理）。
#[tauri::command]
pub(crate) fn delete_control_layout(id: String) -> Result<(), String> {
    quartz_core::controls::delete_layout(&id)
}

/// 设置 active 控件布局（classic = 内置经典布局，清指针）。
#[tauri::command]
pub(crate) fn set_active_control_layout(id: String) -> Result<(), String> {
    quartz_core::controls::set_active_layout(&id)
}

/// 当前 active 控件布局 id（None = classic）。
#[tauri::command]
pub(crate) fn active_control_layout() -> Option<String> {
    quartz_core::controls::active_id()
}

/// 内置默认布局 JSON（编辑器「从默认新建」种子）。
#[tauri::command]
pub(crate) fn default_control_layout() -> serde_json::Value {
    serde_json::from_str(quartz_core::controls::default_layout_json())
        .unwrap_or(serde_json::Value::Null)
}

/// 按真实视口尺寸预生成当前激活布局的 `<id>.resolved.json` 供 Android/iOS 原生游戏层零开销读取。
#[tauri::command]
pub(crate) fn controls_prepare_active_for_screen(
    viewport: quartz_core::control_import::ViewportSpec,
) -> Result<Option<String>, String> {
    let p = quartz_core::control_runtime::prepare_resolved_active_for_viewport(viewport)?;
    Ok(p.map(|path| path.to_string_lossy().into_owned()))
}

/// iOS 原生悬浮层直调 FFI：按真实视口像素与安全区实时求值当前激活布局，返回 JSON 字符串。
#[no_mangle]
pub extern "C" fn quartz_controls_resolve_active_json(
    width: f32,
    height: f32,
    density: f32,
    safe_left: f32,
    safe_top: f32,
    safe_right: f32,
    safe_bottom: f32,
) -> *mut std::os::raw::c_char {
    let vp = quartz_core::control_import::ViewportSpec {
        width: width as f64,
        height: height as f64,
        density: density as f64,
        safe_left: safe_left as f64,
        safe_top: safe_top as f64,
        safe_right: safe_right as f64,
        safe_bottom: safe_bottom as f64,
    };
    let Ok(Some(layout)) = quartz_core::control_runtime::resolve_active_layout_for_viewport(vp) else {
        return std::ptr::null_mut();
    };
    let Ok(json) = serde_json::to_string(&layout) else {
        return std::ptr::null_mut();
    };
    match std::ffi::CString::new(json) {
        Ok(cs) => cs.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

/// Android 端原生悬浮层直调 JNI：按真机物理像素与安全区实时求值当前激活布局，返回 JSON 字符串。
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn Java_com_quartz_launcher_ControlLayoutStore_nativeResolveActiveJson(
    mut env: jni::JNIEnv,
    _class: jni::objects::JClass,
    game_root: jni::objects::JString,
    width: jni::sys::jfloat,
    height: jni::sys::jfloat,
    density: jni::sys::jfloat,
    safe_left: jni::sys::jfloat,
    safe_top: jni::sys::jfloat,
    safe_right: jni::sys::jfloat,
    safe_bottom: jni::sys::jfloat,
) -> jni::sys::jstring {
    let Ok(root_str) = env.get_string(&game_root) else {
        return std::ptr::null_mut();
    };
    let root_path = std::path::PathBuf::from(root_str.to_string_lossy().as_ref());
    let vp = quartz_core::control_import::ViewportSpec {
        width: width as f64,
        height: height as f64,
        density: density as f64,
        safe_left: safe_left as f64,
        safe_top: safe_top as f64,
        safe_right: safe_right as f64,
        safe_bottom: safe_bottom as f64,
    };
    let Ok(Some(layout)) = quartz_core::control_runtime::resolve_active_layout_in_root(&root_path, vp) else {
        return std::ptr::null_mut();
    };
    let Ok(json) = serde_json::to_string(&layout) else {
        return std::ptr::null_mut();
    };
    match env.new_string(json) {
        Ok(s) => s.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

/// 释放 `quartz_controls_resolve_active_json` 返回的字符串。
#[no_mangle]
pub extern "C" fn quartz_controls_free_string(ptr: *mut std::os::raw::c_char) {
    if !ptr.is_null() {
        unsafe {
            let _ = std::ffi::CString::from_raw(ptr);
        }
    }
}

/// 通用第三方启动器控件导入（自动识别 Quartz / Pojav / Mojo / Amethyst / FCL / ZL2）。
#[tauri::command]
pub(crate) fn import_control_layout(
    payload: String,
    id: Option<String>,
    name: Option<String>,
    activate: Option<bool>,
) -> Result<quartz_core::control_import::ImportReport, String> {
    let report = quartz_core::control_import::import_any_layout(
        &payload,
        id.as_deref(),
        name.as_deref(),
    )?;
    quartz_core::controls::write_layout(&report.layout)?;
    if activate.unwrap_or(false) {
        quartz_core::controls::set_active_layout(&report.layout.id)?;
    }
    Ok(report)
}

/// 拉取全网主流启动器控件仓库目录（FCL / Prisma iOS / Pojav / ZL2）。
#[tauri::command]
pub(crate) async fn list_remote_control_repos(
    source: Option<String>,
) -> Result<Vec<quartz_core::control_repo::RemoteControlItem>, String> {
    quartz_core::control_repo::fetch_repo_catalog(source.as_deref()).await
}

/// 下载并无损转换一个远端控件条目到本地控件库。
#[tauri::command]
pub(crate) async fn download_remote_control(
    item: quartz_core::control_repo::RemoteControlItem,
    id: Option<String>,
    name: Option<String>,
    activate: Option<bool>,
) -> Result<quartz_core::control_repo::RemoteControlDownloadResult, String> {
    quartz_core::control_repo::download_and_import_remote_control(
        &item,
        id.as_deref(),
        name.as_deref(),
        activate.unwrap_or(false),
    )
    .await
}

/// 设置 Azure Public Client ID（None 清除）。
#[tauri::command]

pub(crate) fn set_azure_client_id(id: Option<String>) -> Result<(), String> {
    settings::set_azure_client_id(id)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// 游戏启动（M0 已接入）
// ---------------------------------------------------------------------------

/// 启动日志事件（stdout / stderr / quartz 系统行）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchLog {
    pub source: String,
    pub line: String,
}

/// v0.2.43：启动阶段结构化进度事件（launch://progress）——此前启动期
/// 资产补全/运行时/LWJGL/渲染层下载进度全部降级为 launch://log 文本行，
/// 主页无任何可见进度（用户实测「启动游戏调资源的过程中完全不知道
/// 在什么地方」）。前端 LaunchOverlay 消费本事件做阶段条。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchPhase {
    /// 阶段 id：assets / runtime / lwjgl / renderer / turnip / bridge / plan / launch / done / error
    pub stage: String,
    /// 中文阶段名（直接展示）。
    pub label: String,
    /// 0-100 阶段进度；下载型阶段为真实百分比，门控型阶段用粗粒度里程碑。
    pub percent: f64,
    /// 附加信息（当前文件/字节数/原因）。
    pub detail: String,
}

/// 发射启动阶段事件（失败不阻塞启动链路，进度只是可观测性）。
pub(crate) fn emit_launch_phase(app: &AppHandle, stage: &str, label: &str, percent: f64, detail: &str) {
    let _ = app.emit(
        "launch://progress",
        &LaunchPhase {
            stage: stage.into(),
            label: label.into(),
            percent,
            detail: detail.into(),
        },
    );
}

/// 退出事件。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchExit {
    pub code: i32,
    pub version: String,
    /// 本次启动的完整日志文件路径（UI 可直接展示/复制）。
    pub log_file: Option<String>,
    /// 退出时日志尾部（游戏进程 + 启动器）：崩溃证据直达 UI，用户反馈可直接粘贴。
    pub log_tail: Option<String>,
    /// v0.2.41 崩溃分析一句话结论（crash-reports 对应报告 headline，非 0 退出必有）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub analysis_headline: Option<String>,
    /// 崩溃分析严重度（fatal/error/warn/info/ok）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub analysis_severity: Option<String>,
    /// 崩溃报告 id（crash-reports/analysis-*.json 文件名）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub analysis_id: Option<String>,
}

/// 启动前自检：版本文件（含继承链）/ Java 主版本 / 账号 / 运行时状态。
#[tauri::command]
pub(crate) fn launch_preflight(version_id: String) -> serde_json::Value {
    let chain_ok = meta::resolve_version_chain(&version_id).ok();
    let java_major = runtime::normalize_java_major(
        chain_ok
            .as_ref()
            .and_then(|r| r.version.java_version.as_ref().map(|j| j.major_version))
            .unwrap_or_else(|| {
                let mc = chain_ok
                    .as_ref()
                    .map(|r| r.jar_version.as_str())
                    .unwrap_or(version_id.as_str());
                modkit::loader_requires_jvm_major("", mc)
            }),
    );
    let jar_installed = chain_ok
        .as_ref()
        .map(|r| {
            paths::versions_dir()
                .join(&r.jar_version)
                .join(format!("{}.jar", r.jar_version))
                .exists()
        })
        .unwrap_or(false);
    let account_ok = auth::active_account().unwrap_or(None).is_some();
    let mut pf = json!({
        "versionInstalled": chain_ok.is_some() && jar_installed,
        "versionJsonOk": chain_ok.is_some(),
        "javaMajor": java_major,
        "accountOk": account_ok,
        "runtimeInstalled": runtime::is_installed(java_major),
        "runtimeSpecAvailable": runtime::spec_available(java_major),
        "runtimeVersion": runtime::installed_version(java_major),
        "runtimeDir": runtime::install_dir(java_major).to_string_lossy(),
    });
    // M-i1：iOS 追加桥探测（JIT 状态 / JRE 就位 / 设备信息）—— UI 启动页
    // 可直接展示「TrollStore JIT 就绪 / 需侧载工具」与运行时下载引导。
    #[cfg(target_os = "ios")]
    {
        let probe = ios_bridge::preflight_info();
        if let Some(obj) = pf.as_object_mut() {
            for (k, v) in probe.as_object().unwrap_or(&serde_json::Map::new()) {
                obj.insert(k.clone(), v.clone());
            }
        }
    }
    pf
}

/// --quickPlayServer 版本门控：1.20+（旧式版本号 1.x.y）与 26.x（新版式）。
pub(crate) fn supports_quick_play(version_id: &str) -> bool {
    // --quickPlayServer：MC 1.20+（1.7.x~1.19.x 用 --server/--port 且需自定义
    // Connect 逻辑，不提供）；2026 起新版式 26.x 同样支持。
    if let Some(rest) = version_id.strip_prefix("1.") {
        let minor = rest.split(['.', '-']).next().unwrap_or("");
        return minor.parse::<u32>().map(|n| n >= 20).unwrap_or(false);
    }
    version_id
        .split(['.', '-'])
        .next()
        .unwrap_or("")
        .parse::<u32>()
        .map(|n| n >= 26)
        .unwrap_or(false)
}

/// v0.2.44：MC 26.3+ 需要 SDL3 运行时（LWJGL 3.4.x）。
///
/// 实证（2026-11 下游）：MC 26.3 snapshot 4 起 GLFW→SDL3（窗口/输入/系统集成
/// 全迁移；Mojira MC-311954、Modrinth Free Cursor 1.3.1+mc26.3 变更注记、
/// Controlify#920 多源一致；26.2 及以前仍 GLFW 不受影响）。SDL3 依赖
/// org.lwjgl.sdl 绑定（LWJGL 3.4.1，512 类）+ libSDL3.so + 启动器 SDL JNI
/// v0.2.44：实例记录缺失时的启动目录回退（版本隔离开 → versions/<v>/，否则
/// .minecraft 根）。与 build_plan_for 的 None 分支同语义。
pub(crate) fn fallback_instance_dir(version_id: &str, _mc_dir: &std::path::Path) -> std::path::PathBuf {
    let dir = paths::resolve_game_dir(
        Some(version_id),
        settings::load().version_isolation.unwrap_or(false),
    );
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// 解析版本 JSON（含 inheritsFrom 链）并装配 LaunchPlan。
/// 实例隔离：instance_id 有值时游戏目录 = 实例目录（saves/mods/config 隔离，
/// 资产/库仍全局共享，与 FCL 的版本隔离语义一致）。
/// iOS 内置 LWJGL pack 根目录（Xcode folder reference 复制到 .app/ios-lwjgl）。
/// 桌面/Android 不会调用；保留函数便于单元/条件编译。
/// iOS 外部下载的游戏核心运行库目录（LWJGL3 / SDL3 / OpenAL / FreeType / Shaderc / SPIRV-Cross）。
/// 若沙盒中已下载则优先使用外部目录，否则回落到 .app/ios-lwjgl（兼容本地开发态）。
pub(crate) fn ios_lwjgl_root() -> PathBuf {
    let ext = lwjgl::ios_core_dir();
    if ext.join("lwjgl-ios.jar").is_file() {
        return ext;
    }
    ios_bundle_glue_root()
}

/// iOS .app 内置轻量胶水目录（仅含 JNA ABI 5/6/7、Caciocavallo、Compat Agent 与 SPIRV-Tools 桩）。
pub(crate) fn ios_bundle_glue_root() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("ios-lwjgl")
}

/// iOS：把只读 app bundle 内的 LWJGL pack 复制到沙盒可写目录。
///
/// 不能直接把 `natives_root` 指向 `.app/ios-lwjgl/natives/26.2`：
/// MC 26.2 的 `NativeLibrariesBootstrap` 会在这里创建 `lwjgl/` 子目录并
/// 解压 native，而 iOS app bundle 只读 → `FileSystemException: Operation
/// not permitted`（launch-1796926458 实机崩溃）。复制一次后后续启动只做
/// 存在性/大小校验。
#[cfg(target_os = "ios")]
pub(crate) fn resolve_ios_lwjgl_natives_src(version_id: &str) -> Result<PathBuf, String> {
    let natives_dir = ios_lwjgl_root().join("natives");
    let exact = natives_dir.join(version_id);
    if exact.is_dir() {
        return Ok(exact);
    }
    // 包内只内置一套通用 LWJGL3 arm64 natives（当前目录名为 26.2），
    // 启动 1.20.4 / 1.21.x 等其他版本时自动回落到包内可用 natives 目录。
    let preferred = natives_dir.join("26.2");
    if preferred.is_dir() {
        eprintln!(
            "[quartz] iOS LWJGL: 无 natives/{version_id}，回落复用内置 {}",
            preferred.display()
        );
        return Ok(preferred);
    }
    if let Ok(rd) = std::fs::read_dir(&natives_dir) {
        let mut candidates: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        candidates.sort();
        if let Some(fallback) = candidates.pop() {
            eprintln!(
                "[quartz] iOS LWJGL: 无 natives/{version_id}，回落复用内置 {}",
                fallback.display()
            );
            return Ok(fallback);
        }
    }
    Err(format!(
        "iOS LWJGL pack 缺少 natives/{version_id} 且未找到可用回落目录：{}",
        exact.display()
    ))
}

#[cfg(target_os = "ios")]
pub(crate) fn prepare_ios_lwjgl_natives(mc_dir: &Path, version_id: &str) -> Result<PathBuf, String> {
    let src = resolve_ios_lwjgl_natives_src(version_id)?;
    let root = mc_dir.join("ios-lwjgl").join("natives");
    let dst = root.join(version_id);
    std::fs::create_dir_all(&dst)
        .map_err(|e| format!("创建可写 natives 目录 {} 失败：{e}", dst.display()))?;
    let mut copied = 0usize;
    for entry in std::fs::read_dir(&src)
        .map_err(|e| format!("读取 iOS LWJGL pack {} 失败：{e}", src.display()))?
    {
        let entry = entry.map_err(|e| format!("读取 pack 条目失败：{e}"))?;
        let ft = entry.file_type().map_err(|e| e.to_string())?;
        if !ft.is_file() {
            continue;
        }
        let sp = entry.path();
        let dp = dst.join(entry.file_name());
        let need = match (std::fs::metadata(&sp), std::fs::metadata(&dp)) {
            (Ok(sm), Ok(dm)) => sm.len() != dm.len(),
            (Ok(_), Err(_)) => true,
            (Err(_), _) => false,
        };
        if need {
            std::fs::copy(&sp, &dp)
                .map_err(|e| format!("复制 {} -> {} 失败：{e}", sp.display(), dp.display()))?;
            copied += 1;
        }
    }
    // NativeLibrariesBootstrap / JNA 会尝试创建这些子目录；提前建好并确保
    // 父目录可写，避免下一次又落到 app bundle 只读路径。
    for sub in ["lwjgl", "jna"] {
        std::fs::create_dir_all(dst.join(sub))
            .map_err(|e| format!("创建 natives/{sub} 失败：{e}"))?;
    }
    if copied > 0 {
        eprintln!(
            "[quartz] iOS LWJGL: 复制 {copied} 个 native 到可写目录 {}",
            dst.display()
        );
    }

    // 所有渲染器均由用户自行在线下载并手动选择；不再内置或默认软链 MobileGL 等渲染器。
    let game_root = paths::game_root();
    let _ = &game_root;
    // 将用户在线下载的当前选中 iOS 渲染器（含 Prisma2 插件包 dylib / metallum_agent.jar）
    // 同步覆写到可写 natives 目录，确保 LWJGL 与 QuartzIosBridge 均可直接加载。
    let active_ios_pack = renderers::active();
    if active_ios_pack.is_empty() {
        return Err("尚未选择渲染器。请先前往「设置 → 资源」下载渲染器，再到「设置 → 渲染器」中选择后再启动游戏。".into());
    }
    let downloaded_dir = renderers::install_dir(&active_ios_pack);
    if !downloaded_dir.is_dir() {
        return Err(format!("渲染器「{active_ios_pack}」尚未下载。请先前往「设置 → 资源」下载该渲染器后再启动游戏。"));
    }
    {
        if let Ok(rd) = std::fs::read_dir(&downloaded_dir) {
            for entry in rd.flatten() {
                let p = entry.path();
                if !p.is_file() {
                    continue;
                }
                let name = entry.file_name();
                let name_s = name.to_string_lossy();
                if name_s.ends_with(".dylib") || name_s.ends_with(".jar") || name_s.ends_with(".metallib") {
                    let dp = dst.join(&name);
                    let _ = std::fs::copy(&p, &dp);
                }
            }
        }
    }
    Ok(root)
}

/// → JNA；iOS 没有 macOS JNA，直接 ClassNotFound/UnsatisfiedLink。Quartz
/// 先走 Prisma 的 iOS 主推 Vulkan/MoltenVK 后端，绕开 MacosUtil；
/// options.txt 明确指定 preferredGraphicsBackend:"vulkan"。
#[cfg(target_os = "ios")]
#[allow(dead_code)]
pub(crate) fn ensure_ios_vulkan_option(game_dir: &Path) {
    ensure_mc26_graphics_backend_option(game_dir, "vulkan");
}

/// 为 MC 26.2+ 写入 `options.txt` 的 `preferredGraphicsBackend:"opengl"|"vulkan"`。
/// 保留其他行原样；解决用户选择 MobileGL / GL 转译渲染器时仍被 MC 默认 Vulkan 后端接管的问题。
pub(crate) fn ensure_mc26_graphics_backend_option(game_dir: &Path, backend: &str) {
    let value = if backend.eq_ignore_ascii_case("vulkan") || backend.eq_ignore_ascii_case("vk") {
        "vulkan"
    } else {
        "opengl"
    };
    let path = game_dir.join("options.txt");
    let mut text = std::fs::read_to_string(&path).unwrap_or_default();
    let target_line = format!("preferredGraphicsBackend:\"{value}\"");
    let mut replaced = false;
    let mut lines = Vec::new();
    for line in text.lines() {
        if line.starts_with("preferredGraphicsBackend:") {
            lines.push(target_line.clone());
            replaced = true;
        } else {
            lines.push(line.to_string());
        }
    }
    if !replaced {
        lines.push(target_line);
    }
    text = lines.join("\n") + "\n";
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Err(e) = std::fs::write(&path, text) {
        eprintln!("[quartz] options.txt 图形后端写入失败（{}）：{e}", path.display());
    }
}

pub(crate) fn build_plan_for(
    version_id: &str,
    instance_id: Option<&str>,
    quick_play_server: Option<&str>,
    // v0.2.45：SDL3 运行时就绪（launch_game 已 ensure；false = 下载失败未拦截成功）
    sdl_runtime_ok: bool,
) -> Result<(model::VersionJson, jvmops::LaunchPlan, u32), String> {
    let resolved =
        meta::resolve_version_chain(version_id).map_err(|e| format!("版本解析失败：{e}"))?;
    let version = resolved.version;
    let jar_path = paths::version_jar_resolved(&resolved.jar_version);
    if !jar_path.exists() {
        return Err(format!(
            "版本 {} 的 client jar 缺失，请重新下载",
            resolved.jar_version
        ));
    }
    let major = runtime::normalize_java_major(
        version
            .java_version
            .as_ref()
            .map(|j| j.major_version)
            .unwrap_or_else(|| modkit::loader_requires_jvm_major("", &resolved.jar_version)),
    );

    let ctx = instance::standard_rules_ctx();
    let allowed: Vec<&model::Library> = version
        .libraries
        .iter()
        .filter(|l| rules::evaluate(&l.rules, &ctx))
        .collect();

    let mc_dir = paths::minecraft_dir();
    #[cfg(target_os = "ios")]
    let natives_root = prepare_ios_lwjgl_natives(&mc_dir, version_id)
        .map_err(|e| format!("iOS LWJGL 原生目录准备失败：{e}"))?;
    #[cfg(not(target_os = "ios"))]
    let natives_root = {
        let dir = paths::version_natives_dir(version_id);
        let _ = std::fs::create_dir_all(&dir);
        dir
    };
    // 行业标准 Version = Instance（FCL / ZL2 / PCL2 / HMCL 统一语义）：
    // 全仓唯一 gameDir 解析器 paths::resolve_game_dir，尊重单版本三态隔离 + 外部启动器配置 + 全局隔离。
    let version_isolation = settings::load().version_isolation.unwrap_or(false);
    let mut instance_memory: Option<u32> = None;
    let target_id = if let Some(id) = instance_id {
        let store = instance::InstanceStore::new(mc_dir.clone());
        match store.get(id) {
            Ok(Some(found)) => {
                instance_memory = if found.memory_mb > 0 { Some(found.memory_mb) } else { None };
                id
            }
            Ok(None) => {
                eprintln!(
                    "[quartz] 实例 {id} 记录不存在（可能已被删除/存储损坏），回退版本 {version_id} 解析目录"
                );
                version_id
            }
            Err(e) => {
                eprintln!("[quartz] 实例 {id} 读取失败（{e}），回退版本 {version_id} 解析目录");
                version_id
            }
        }
    } else {
        version_id
    };
    let instance_dir = paths::resolve_game_dir(Some(target_id), version_isolation);
    let _ = std::fs::create_dir_all(&instance_dir);
    // Android：移植版 LWJGL 合并 jar 替换 Mojang org.lwjgl:*（glibc natives 不可用）
    // v0.2.51：旧版 pack（修订版<3，缺 GLFW 3.4 API）先清后判 —— 清理后
    // is_installed()==false 返回 None，启动链在装配前阻塞重下（见
    // launch_game 的 ensure_lwjgl_pack 前置），杜绝「计划里引用已删 jar」竞态。
    // v0.2.45：SDL 模式（26.3+ 且 SDL3 运行时就绪）→ LWJGL 3.4.1 官方合并 jar
    //（org.lwjgl.sdl ≥500 类在内）替代 3.3.x glfw-classes —— classpath 最前插
    // + 剔除 Mojang org.lwjgl:* 同语义（jvmops lwjgl_classes_jar 机制复用）。
    let lwjgl_jar = if cfg!(target_os = "ios") {
        // iOS 的 lwjgl-ios.jar 已内置 LWJGL 3.4.1 全量模块（含 org.lwjgl.sdl 512 类、
        // org.lwjgl.util.spvc 44 类、org.lwjgl.vulkan 3842 类），26.2/26.3+/26.4 通用。
        let jar = ios_lwjgl_root().join("lwjgl-ios.jar");
        jar.exists().then_some(jar)
    } else if quartz_core::sdl::needs_sdl(version_id) && sdl_runtime_ok {
        Some(quartz_core::sdl::merged_jar())
    } else if cfg!(target_os = "android") {
        let _ = lwjgl::upgrade_in_place();
        if lwjgl::is_installed() {
            Some(lwjgl::classes_jar())
        } else {
            None
        }
    } else {
        None
    };
    let account = auth::active_account()
        .map_err(|e| e.to_string())?
        .ok_or("尚未登录，请先在「账户」页添加账号")?;
    // v0.2.42 本地皮肤：账号配置了皮肤（离线/微软）→ 拉起本机皮肤服务，
    // 端口经 skin_server_url 传给 jvmops 注入 -javaagent（authlib-injector）。
    let skin_server_url =
        quartz_core::skin::ensure_server(&account).map_err(|e| format!("皮肤服务启动失败：{e}"))?;
    let mut plan = jvmops::build_launch_plan(&jvmops::PlanInputs {
        ctx: &ctx,
        version: &version,
        allowed_libs: &allowed,
        libraries_root: &paths::libraries_dir(),
        natives_root: &natives_root,
        assets_root: &paths::assets_dir(),
        versions_root: &paths::versions_dir(),
        client_jar_path: Some(jar_path),
        instance_dir: &instance_dir,
        account: &account,
        memory_mb: if is_auto_memory_enabled_inner() {
            match instance_memory {
                Some(mb) if mb != 1024 => mb,
                _ => get_memory_mb_inner(),
            }
        } else {
            instance_memory.unwrap_or_else(get_memory_mb_inner)
        },
        java_major: major,
        java_path: None,
        window: None,
        lwjgl_classes_jar: lwjgl_jar,
        quick_play_server: quick_play_server.map(String::from),
        skin_server_url,
    })
    .map_err(|e| format!("启动计划装配失败：{e}"))?;

    // iOS：Prisma/Amethyst 同源 LWJGL pack 的显式 native 属性。仅靠
    // java.library.path 不够：liblwjgl 的 OpenAL/OpenGL/SPIR-V 加载器读
    // 专属 Configuration 属性，且依赖 @rpath 解析。
    #[cfg(target_os = "ios")]
    {
        let nd = plan.natives_dir.display().to_string();
        plan.jvm_args.push(format!("-Djava.library.path={nd}"));
        // iOS JNA 引导库：MC 26.3 (JNA 5.17.0) 与 MC 26.4 (JNA 5.19.1-mojang) 若缺
        // 签名 iOS libjnidispatch.dylib，JNA 会从 jar 解包 macOS Mach-O → dlopen
        // incompatible platform (have 'macOS', need 'iOS') 必崩。
        // 直接指向 .app 只读 bundle 内已签名的 ios-lwjgl/jna/<6|7>/（JNA 只读不写
        // boot path；临时目录显式指到可写 {nd}/jna），并禁 jar 解包。
        let jna_abi = jvmops::jna_native_abi_from_classpath(&plan.classpath);
        let bundle_jna_dir = ios_bundle_glue_root().join("jna").join(jna_abi);
        if bundle_jna_dir.join("libjnidispatch.dylib").is_file() {
            plan.jvm_args
                .push(format!("-Djna.boot.library.path={}", bundle_jna_dir.display()));
            plan.jvm_args.push("-Djna.nounpack=true".into());
        } else {
            plan.jvm_args.push(format!("-Djna.boot.library.path={nd}"));
        }
        plan.jvm_args.push(format!("-Djna.tmpdir={nd}/jna"));
        // iOS 兼容 Agent：屏蔽 MC 26.3+ MacosUtil 对 AppKit / macOS libjcocoa.dylib 的调用，
        // 避免 JNA 就绪后在 Window.<init> -> MacosUtil.disableCloseWindowMenuItem 处二次崩溃。
        let compat_agent = ios_bundle_glue_root().join("quartz-ios-compat-agent.jar");
        if compat_agent.is_file() {
            plan.jvm_args
                .push(format!("-javaagent:{}", compat_agent.display()));
        }
        // Java 8 旧版 MC（如 1.5.2 LaunchWrapper/VanillaTweaker）会在 Minecraft.main 创建 AWT Frame，
        // iOS 无 AppKit WindowServer 默认触发 java.awt.HeadlessException；注入 Caciocavallo 虚拟 AWT
        // Toolkit（对齐 Prisma2 JavaLauncher.m），使旧版客户端正常初始化并由 LWJGL/GLFW 接管渲染。
        if plan.java_major <= 8 {
            // Forge 1.12.2 等旧版的 SplashProgress 会在独立线程 (Thread-2) 持有 EGL 上下文并
            // 在资源加载尾声切回 Client thread，iOS GL4ES (libgl4eszl2.dylib) 多线程上下文交接
            // 易触发 SIGSEGV；启动前自动禁用 splash.properties + 禁用 stencil（对齐 Pojav/Amethyst）。
            let cfg_dir = plan.working_dir.join("config");
            let splash_file = cfg_dir.join("splash.properties");
            if std::fs::create_dir_all(&cfg_dir).is_ok() {
                match std::fs::read_to_string(&splash_file) {
                    Ok(existing) => {
                        if existing.contains("enabled=true") {
                            let _ = std::fs::write(
                                &splash_file,
                                existing.replace("enabled=true", "enabled=false"),
                            );
                        } else if !existing.contains("enabled=") {
                            let _ = std::fs::write(
                                &splash_file,
                                format!("{existing}
enabled=false
"),
                            );
                        }
                    }
                    Err(_) => {
                        let _ = std::fs::write(&splash_file, "enabled=false
");
                    }
                }
            }
            plan.jvm_args.push("-Dforge.forceNoStencil=true".into());
            plan.jvm_args.push("-Dforge.splash.enabled=false".into());
            let cacio_dir = ios_bundle_glue_root().join("caciocavallo");
            let cacio_jars: Vec<String> = [
                "ResConfHack.jar",
                "cacio-shared-1.10-SNAPSHOT.jar",
                "cacio-androidnw-1.10-SNAPSHOT.jar",
            ]
            .iter()
            .map(|name| cacio_dir.join(name))
            .filter(|jar| jar.is_file())
            .map(|jar| jar.display().to_string())
            .collect();
            if !cacio_jars.is_empty() {
                // OpenJDK 8 在 -Djava.awt.headless=false 时会由 libawt.dylib 加载 <jre>/lib/libawt_xawt.dylib；
                // 将随包编译的 Caciocavallo libawt_xawt.dylib 复制到 JRE lib 目录，使 @loader_path 命中同目录的 libawt_headless.dylib。
                let cacio_xawt_src = cacio_dir.join("libawt_xawt.dylib");
                if cacio_xawt_src.is_file() {
                    let jre_lib_dir = runtime::install_dir(plan.java_major).join("lib");
                    if jre_lib_dir.is_dir() {
                        let jre_xawt_dst = jre_lib_dir.join("libawt_xawt.dylib");
                        let _ = std::fs::remove_file(&jre_xawt_dst);
                        if let Err(err) = std::fs::copy(&cacio_xawt_src, &jre_xawt_dst) {
                            eprintln!(
                                "[quartz-ios] copy libawt_xawt.dylib -> {} failed: {err}",
                                jre_xawt_dst.display()
                            );
                        }
                    }
                }
                if std::env::var_os("LD_LIBRARY_PATH").is_none() {
                    std::env::set_var("LD_LIBRARY_PATH", "");
                }
                plan.jvm_args
                    .push(format!("-Xbootclasspath/p:{}", cacio_jars.join(":")));
                plan.jvm_args.push("-Djava.awt.headless=false".into());
                plan.jvm_args
                    .push("-Dcacio.font.fontmanager=sun.awt.X11FontManager".into());
                plan.jvm_args
                    .push("-Dcacio.font.fontscaler=sun.font.FreetypeFontScaler".into());
                plan.jvm_args
                    .push("-Dcacio.managed.screensize=1280x720".into());
                plan.jvm_args
                    .push("-Dswing.defaultlaf=javax.swing.plaf.metal.MetalLookAndFeel".into());
                plan.jvm_args
                    .push("-Dawt.toolkit=net.java.openjdk.cacio.ctc.CTCToolkit".into());
                plan.jvm_args.push(
                    "-Djava.awt.graphicsenv=net.java.openjdk.cacio.ctc.CTCGraphicsEnvironment"
                        .into(),
                );
            }
        }
        let openal_lib = if plan.natives_dir.join("libopenal_impl.dylib").is_file() {
            "libopenal_impl.dylib"
        } else {
            "libopenal.dylib"
        };
        plan.jvm_args.push(format!("-Dorg.lwjgl.openal.libname={nd}/{openal_lib}"));
        let requested_ios_pack = renderers::active();
        let (ios_pack, compat_note) =
            renderers::resolve_effective_renderer(&requested_ios_pack, &version.id, true);
        if let Some(note) = compat_note {
            eprintln!("[quartz-ios] 渲染器版本自动适配：{note}");
        }
        std::env::set_var("POJAV_RENDERER", &ios_pack);
        for (k, v) in renderers::launch_env(&ios_pack) {
            std::env::set_var(k, v);
        }
        let ios_gfx_cfg = quartz_app::graphics::load();
        for (k, v) in quartz_app::graphics::build_graphics_launch_env(&ios_gfx_cfg, &ios_pack) {
            std::env::set_var(&k, &v);
        }
        let ios_spec = renderers::spec_for_ios_renderer(&ios_pack).ok_or_else(|| {
            format!("未找到已选择的渲染器「{ios_pack}」，请前往「设置 → 渲染层」重新下载并选择。")
        })?;
        let ios_egl = ios_spec.egl_lib;
        let ios_gl = ios_spec.gl_lib;
        let ios_egl_path = format!("{nd}/{ios_egl}");
        let ios_gl_path = format!("{nd}/{ios_gl}");
        std::env::set_var("QUARTZ_IOS_GL_LIB", &ios_gl_path);
        // MC 26.2+ 通过 SDL3 创建 OpenGL/EGL 上下文；若不显式指定驱动路径，
        // iOS SDL3 会回退到仅支持 OpenGL ES 3.0 的系统 EAGL，报 "OpenGL ES 3.3 context could not be created" 后强制退回 Vulkan。
        std::env::set_var("SDL_VIDEO_GL_DRIVER", &ios_gl_path);
        std::env::set_var("SDL_OPENGL_LIBRARY", &ios_gl_path);
        std::env::set_var("SDL_VIDEO_EGL_DRIVER", &ios_egl_path);
        std::env::set_var("SDL_EGL_LIBRARY", &ios_egl_path);
        plan.jvm_args.push(format!("-Dorg.lwjgl.egl.libname={ios_egl_path}"));
        plan.jvm_args.push(format!("-Dorg.lwjgl.opengl.libname={ios_gl_path}"));
        plan.jvm_args.push(format!("-Dorg.lwjgl.vulkan.libname={nd}/libMoltenVK.dylib"));
        if plan.natives_dir.join("libSDL3.dylib").is_file() {
            plan.jvm_args.push(format!("-Dorg.lwjgl.sdl.libname={nd}/libSDL3.dylib"));
        }
        let spvc_lib = if plan.natives_dir.join("libspirv-cross-c-shared.0.impl.dylib").is_file() {
            "libspirv-cross-c-shared.0.impl.dylib"
        } else if plan.natives_dir.join("libspirv-cross-c-shared.0.dylib").is_file() {
            "libspirv-cross-c-shared.0.dylib"
        } else {
            "libspirv-cross.dylib"
        };
        plan.jvm_args.push(format!("-Dorg.lwjgl.spvc.libname={nd}/{spvc_lib}"));
        // MC 26.4 RenderPearl PipelineValidator.validateSPIRV 调用 LWJGL SPV（SPIRV-Tools C API），
        // 而内置 libshaderc_impl.dylib 仅导出 shaderc_*；指向随包签名的 iOS SPIRV-Tools 桩库。
        let spv_stub = ios_bundle_glue_root().join("libquartz_spirv_tools_stub.dylib");
        if spv_stub.is_file() {
            let spv_path = spv_stub.display().to_string();
            plan.jvm_args
                .push(format!("-Dorg.lwjgl.shaderc.spirv_tools.libname={spv_path}"));
            plan.jvm_args.push(format!(
                "-Dorg.lwjgl.shaderc.spirv_tools_optimizer.libname={spv_path}"
            ));
        }
        if ios_pack == "ios-metallum" {
            let agent = plan.natives_dir.join("metallum_agent.jar");
            if agent.is_file() {
                plan.jvm_args.push(format!("-javaagent:{}", agent.display()));
            }
        }
        plan.jvm_args.push("-Dorg.lwjgl.system.allocator=system".into());
        // Prisma GLFW 叠层的 <clinit> 直接读这两个属性；Quartz 直接 JLI
        // 启动 Main（不经 PojavLauncher 包装），必须自己补，否则 GLFW 类
        // 初始化时 NPE（launch-1796963133：String.split on null）。
        plan.jvm_args.push("-Dglfw.windowSize=1280x720".into());
        plan.jvm_args.push("-DUIScreen.maximumFramesPerSecond=120".into());
        plan.jvm_args.push("-Dorg.lwjgl.glfw.checkThread0=false".into());
        if std::env::var("QUARTZ_LWJGL_DEBUG").as_deref() == Ok("1") {
            plan.jvm_args.push("-Dorg.lwjgl.util.Debug=true".into());
        }
        let detected_lwjgl_ver = version
            .libraries
            .iter()
            .find_map(|lib| {
                let mut parts = lib.name.split(':');
                let group = parts.next()?;
                let artifact = parts.next()?;
                let ver = parts.next()?;
                if group == "org.lwjgl" && artifact == "lwjgl" && !ver.is_empty() {
                    Some(ver.to_string())
                } else {
                    None
                }
            })
            .unwrap_or_else(|| {
                if quartz_core::sdl::needs_sdl(version_id) {
                    "3.4.3".to_string()
                } else {
                    "3.3.3".to_string()
                }
            });
        plan.jvm_args.push(format!("-Dorg.lwjgl.version.report={detected_lwjgl_ver}"));
        plan.jvm_args.push("-Dpojav.lwjgl.version=341".into());
    }
    // MC 26.2+ 图形后端同步（GL / VK / 自动随渲染器）：
    // auto 模式下，原生 MoltenVK / Turnip 走 vulkan，MobileGL / MobileGlues / Zink / GL4ES 走 opengl。
    if renderers::parse_mc_version_tuple(&version.id)
        .is_some_and(|t| t >= (26, 2, 0))
    {
        let gfx_cfg = quartz_app::graphics::load();
        let active_r = renderers::active();
        let (eff_r, _) = renderers::resolve_effective_renderer(
            &active_r,
            &version.id,
            cfg!(target_os = "ios"),
        );
        let backend = quartz_app::graphics::resolve_mc26_graphics_backend(&gfx_cfg, &eff_r);
        ensure_mc26_graphics_backend_option(&plan.working_dir, backend);
        eprintln!(
            "[quartz] MC 26.2+ 图形后端：{backend}（设置={}，渲染器={eff_r}）",
            gfx_cfg.mc26_graphics_backend
        );
    }
    Ok((version, plan, major))
}

/// Android 12+ tagged-pointer 兼容层 shim 落盘（源码：scripts/tagfix/quartz_tagfix.c）。
///
/// Android 12（API 31）起 AArch64 堆指针最高字节被系统保留，OpenJDK top-byte
/// 用途与之冲突 -> scudo CHECK 失败 abort（SIGABRT，退出码 134，典型崩在 GC
/// 工作线程）。修复 = java 进程早期 mallopt(M_BIONIC_SET_HEAP_TAGGING_LEVEL,
/// NONE)（Termux openjdk-17 PR#10347 同款方案）；shim 以 include_bytes 编入
/// 壳层，启动前写到 JVM pack 私有目录，经 LD_PRELOAD 注入 java 进程。
#[cfg(target_os = "android")]
pub(crate) fn ensure_tagfix_lib() -> Option<PathBuf> {
    const SHIM: &[u8] = include_bytes!("../../tagfix/libqztagfix.so");
    let dst = paths::runtime_dir().join("libqztagfix.so");
    // v0.2.27：新鲜度判定从「比长度」改为「比内容」（write_if_changed，
    // 事故实锤见其文档：v0.2.26 等长单字节修复因 size 判定漏刷未生效）。
    match game_bridge::write_if_changed(&dst, SHIM) {
        Ok(refreshed) => {
            if refreshed {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&dst, std::fs::Permissions::from_mode(0o644));
            }
            Some(dst)
        }
        Err(_) => None,
    }
}

/// 拉起 JVM 子进程并托管日志/退出（`launch://log` / `launch://exit` 事件）。
/// v0.1.7 起 Android 走 game_bridge::launch_via_game_process（:game 独立进程）；
/// v0.2.46 起 iOS 走 ios_bridge::launch_in_process（同进程 JLI_Launch），
/// 本函数仅供桌面 target（macOS ARM / Windows ARM / Linux）。
#[cfg_attr(any(target_os = "android", target_os = "ios"), allow(dead_code))]
pub(crate) fn spawn_game(
    version_id: String,
    plan: jvmops::LaunchPlan,
    major: u32,
    game_pid: Arc<Mutex<Option<u32>>>,
    app: AppHandle,
) -> Result<(), String> {
    use std::io::BufRead;
    use std::io::Write;
    use std::process::{Command, Stdio};

    let java = runtime::java_bin(major);
    let jre_home = runtime::install_dir(major);
    let game_dir = paths::minecraft_dir();

    // ---- 持久化启动日志（完整证据链）----
    // stdout/stderr/quartz 行 + 完整命令行/环境 全部落盘 <game_root>/logs/launch-*.log。
    // 原生崩溃（SIGABRT 等）的 JVM 报告只写 hs_err 文件 / logcat，不会进 stderr ——
    // 因此异常退出时自动摘录 hs_err 到本日志，下次运行即可拿到全部诊断信息。
    let logs_dir = paths::game_root().join("logs");
    let _ = std::fs::create_dir_all(&logs_dir);
    let log_path = logs_dir.join(format!(
        "launch-{}.log",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    ));
    let log_file: Arc<Mutex<Option<std::fs::File>>> =
        Arc::new(Mutex::new(std::fs::File::create(&log_path).ok()));

    // 控制台 + 文件双写。
    let qlog = {
        let app = app.clone();
        let log_file = log_file.clone();
        move |source: &str, line: &str| {
            let _ = app.emit(
                "launch://log",
                &LaunchLog {
                    source: source.into(),
                    line: line.into(),
                },
            );
            if let Ok(mut guard) = log_file.lock() {
                if let Some(f) = guard.as_mut() {
                    let _ = writeln!(f, "[{source}] {line}");
                    let _ = f.flush();
                }
            }
        }
    };

    // ---- JVM 动态库搜索路径（必须先于 smoke test 计算，两处共用） ----
    // bionic linker 不认 RUNPATH，bin/java 找 libjli.so 完全依赖 LD_LIBRARY_PATH。
    // 顺序（先者优先）：渲染层目录 -> LWJGL 安卓 natives -> 游戏 natives ->
    // JRE lib / lib/jli / lib/server / lib/client。
    let mut ld_parts: Vec<String> = Vec::new();
    #[cfg(target_os = "android")]
    let active_renderer = {
        let id = renderers::active();
        let spec = renderers::spec_for(&id);
        if renderers::is_installed(&id) {
            ld_parts.push(renderers::install_dir(&id).to_string_lossy().into_owned());
        }
        if lwjgl::is_installed() {
            ld_parts.push(lwjgl::natives_dir().to_string_lossy().into_owned());
        }
        qlog(
            "quartz",
            &format!(
                "[quartz] 渲染层：{}（{}）｜ LWJGL 安卓包：{}",
                spec.map(|s| s.name).unwrap_or("未知"),
                id,
                if lwjgl::is_installed() {
                    "已就绪"
                } else {
                    "未安装"
                },
            ),
        );
        id
    };
    #[cfg(not(target_os = "android"))]
    let active_renderer = String::new();
    ld_parts.push(jre_home.join("lib").display().to_string());
    ld_parts.push(jre_home.join("lib/jli").display().to_string());
    ld_parts.push(jre_home.join("lib/server").display().to_string());
    ld_parts.push(jre_home.join("lib/client").display().to_string());
    ld_parts.push(plan.natives_dir.display().to_string());
    let ld_library_path = ld_parts.join(":");

    // Android 无 /tmp：JVM 的 hsperfdata / 临时文件目录必须显式指向内部可写目录
    //（tmpdir 初始化失败是 Pojav 系 JRE 早期 abort 的常见诱因）。
    #[cfg(target_os = "android")]
    let tmp_dir = {
        let d = paths::runtime_dir().join("tmp");
        let _ = std::fs::create_dir_all(&d);
        d
    };
    #[cfg(not(target_os = "android"))]
    let tmp_dir = std::env::temp_dir();

    // ---- Android JVM 参数包：java.library.path 私有目录优先 + 渲染层接线 ----
    // FUSE（/storage/emulated/0）挂载为 noexec，System.loadLibrary/dlopen 无法从
    // 公共目录装载 native：顺序必须是 LWJGL natives（含 pojavexec/jnidispatch）->
    // 渲染层 -> 游戏 natives（FUSE，仅兜底）。附加在 plan 参数之后（同名 -D 后者生效）。
    #[cfg(target_os = "android")]
    let (jlp, android_jvm_extra) = {
        let jlp = format!(
            "{}:{}:{}",
            lwjgl::natives_dir().display(),
            renderers::install_dir(&active_renderer).display(),
            plan.natives_dir.display(),
        );
        let gl_lib = renderers::spec_for(&active_renderer)
            .map(|s| s.gl_lib)
            .unwrap_or("libgl4es_114.so");
        let extra = vec![
            format!("-Djava.library.path={jlp}"),
            // liblwjgl_opengl 按该属性 dlopen 渲染器 GL 库；PojavRendererInit 也据它识别渲染层
            format!("-Dorg.lwjgl.opengl.libname={gl_lib}"),
            // tmpdir 显式内部化 + 关闭 hsperfdata（部分安卓构建在 /tmp 缺失时初始化 abort）
            format!("-Djava.io.tmpdir={}", tmp_dir.display()),
            "-XX:-UsePerfData".to_string(),
            // JVM 崩溃报告定向到日志目录（默认写 CWD，FUSE 上难定位）
            format!("-XX:ErrorFile={}", logs_dir.join("hs_err_%p.log").display()),
            // 早期初始化诊断：abort 若发生在 JVM 初始化阶段，stderr 会留下最后一步
            "-Xlog:init=info:stderr".to_string(),
        ];
        (jlp, extra)
    };
    #[cfg_attr(not(target_os = "android"), allow(unused_variables))]
    #[cfg(not(target_os = "android"))]
    let (jlp, android_jvm_extra): (String, Vec<String>) = (String::new(), Vec::new());

    // ---- Android 12+ tagged-pointer 兼容层（JRE GC 线程 SIGABRT 修复）----
    // 落盘 shim 并以 LD_PRELOAD 注入（smoke test / 二分自检 / 真实启动共用）。
    #[cfg(target_os = "android")]
    let tagfix_lib = ensure_tagfix_lib();
    #[cfg(target_os = "android")]
    {
        match tagfix_lib.as_ref() {
            Some(p) => qlog(
                "quartz",
                &format!(
                    "[quartz] tagged-pointer 兼容层：{}（LD_PRELOAD 注入）",
                    p.display()
                ),
            ),
            None => qlog(
                "quartz",
                "[quartz] tagged-pointer 兼容层落盘失败（跳过注入）",
            ),
        }
    }

    // ---- 头部：完整命令行 + 环境（诊断核心：一眼看出坏参数/坏路径） ----
    if let Ok(mut guard) = log_file.lock() {
        if let Some(f) = guard.as_mut() {
            let _ = writeln!(f, "==== Quartz launch {version_id} (java {major}) ====");
            let _ = writeln!(f, "java: {}", java.display());
            let _ = writeln!(f, "cwd: {}", plan.working_dir.display());
            let _ = writeln!(f, "JAVA_HOME: {}", jre_home.display());
            let _ = writeln!(f, "LD_LIBRARY_PATH: {ld_library_path}");
            let _ = writeln!(f, "TMPDIR: {}", tmp_dir.display());
            #[cfg(target_os = "android")]
            {
                let _ = writeln!(f, "java.library.path: {jlp}");
                let gl_lib = renderers::spec_for(&active_renderer)
                    .map(|s| s.gl_lib)
                    .unwrap_or("libgl4es_114.so");
                let _ = writeln!(f, "org.lwjgl.opengl.libname: {gl_lib}");
                let _ = writeln!(
                    f,
                    "LD_PRELOAD: {}",
                    tagfix_lib
                        .as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_else(|| "未启用".to_string())
                );
            }
            let _ = writeln!(f, "---- jvm args ({} 个) ----", plan.jvm_args.len());
            for a in &plan.jvm_args {
                let _ = writeln!(f, "  {a}");
            }
            let _ = writeln!(f, "---- classpath ({} jars) ----", plan.classpath.len());
            for c in &plan.classpath {
                let _ = writeln!(f, "  {}", c.display());
            }
            let _ = writeln!(f, "main_class: {}", plan.main_class);
            let _ = writeln!(f, "---- game args ({} 个) ----", plan.game_args.len());
            for a in &plan.game_args {
                let _ = writeln!(f, "  {a}");
            }
            let _ = writeln!(f, "========================================");
            let _ = f.flush();
        }
    }

    // ---- smoke test：JRE 可执行性（与真实启动同 LD_LIBRARY_PATH/JAVA_HOME）----
    // Pojav android-openjdk 的 bin/java 无 RUNPATH，裸跑必报 CANNOT LINK。
    // 自检失败直接终止启动并回显全部输出（可诊断，不静默）。
    qlog(
        "quartz",
        &format!("[quartz] JRE {major}：{}", jre_home.display()),
    );
    let mut smoke = Command::new(&java);
    smoke
        .arg("-version")
        .env("JAVA_HOME", &jre_home)
        .env("LD_LIBRARY_PATH", &ld_library_path);
    #[cfg(target_os = "android")]
    {
        if let Some(p) = &tagfix_lib {
            smoke.env("LD_PRELOAD", p);
        }
    }
    match smoke.output() {
        Ok(out) if out.status.success() => {
            let text = String::from_utf8_lossy(&out.stderr);
            for line in text.lines().filter(|l| !l.trim().is_empty()).take(2) {
                qlog("quartz", &format!("[quartz] {line}"));
            }
        }
        Ok(out) => {
            // 自检退出码非 0：把完整输出带回给 UI（linker 报错 / JVM 初始化错误都在这里）
            let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
            text.push_str(&String::from_utf8_lossy(&out.stderr));
            let tail: String = text
                .lines()
                .filter(|l| !l.trim().is_empty())
                .collect::<Vec<_>>()
                .join(" | ");
            qlog("quartz", &format!("[quartz] JVM 自检失败：{tail}"));
            return Err(format!(
                "JVM 自检失败（退出码 {}，LD_LIBRARY_PATH={}）：{}",
                out.status.code().unwrap_or(-1),
                ld_library_path,
                if tail.is_empty() {
                    "无输出（进程可能被信号杀死）"
                } else {
                    &tail
                }
            ));
        }
        Err(e) => {
            return Err(format!(
                "无法执行 JVM（{e}）。JVM pack 需位于可执行目录：{}",
                jre_home.display()
            ))
        }
    }

    // ---- 二分自检：完整 JVM 参数 + 相同环境/cwd，仅无 classpath 与主类 ----
    // 通过 => 崩溃（若有）必然在游戏类加载或原生库装载层，stderr 会留下痕迹；
    // 失败 => JVM 参数/环境层问题，当场带回证据报错，避免游戏进程静默 134 退出。
    #[cfg(target_os = "android")]
    {
        let mut probe = Command::new(&java);
        probe
            .args(&android_jvm_extra)
            .arg("-version")
            .env("JAVA_HOME", &jre_home)
            .env("LD_LIBRARY_PATH", &ld_library_path)
            .env("TMPDIR", &tmp_dir)
            .env("HOME", &game_dir)
            .current_dir(&plan.working_dir);
        for (k, v) in renderers::launch_env(&active_renderer) {
            probe.env(k, v);
        }
        if let Some(p) = &tagfix_lib {
            probe.env("LD_PRELOAD", p);
        }
        match probe.output() {
            Ok(out) if out.status.success() => {
                qlog("quartz", "[quartz] JVM 二分自检（完整参数）：通过");
            }
            Ok(out) => {
                let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
                text.push_str(&String::from_utf8_lossy(&out.stderr));
                let tail: String = text
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                    .take(12)
                    .collect::<Vec<_>>()
                    .join(" | ");
                let code = out.status.code().unwrap_or(-1);
                qlog(
                    "quartz",
                    &format!("[quartz] JVM 二分自检失败（退出码 {code}）：{tail}"),
                );
                if tail.is_empty() {
                    dump_crash_evidence(None, &qlog, &log_file);
                }
                return Err(format!(
                    "JVM 二分自检失败（退出码 {code}）：完整 JVM 参数即触发崩溃，详情见启动日志"
                ));
            }
            Err(e) => {
                return Err(format!("JVM 二分自检无法执行：{e}"));
            }
        }
    }

    // ---- 组装命令：jvm_args + main_class + game_args ----
    let mut cmd = Command::new(&java);
    cmd.args(&plan.jvm_args);
    #[cfg(target_os = "android")]
    {
        // 安卓 JVM 参数包在上方计算（二分自检与真实启动共用），此处直接复用。
        for a in &android_jvm_extra {
            cmd.arg(a);
        }
        for (k, v) in renderers::launch_env(&active_renderer) {
            cmd.env(k, v);
        }
        cmd.env("TMPDIR", &tmp_dir);
    }
    cmd.arg(&plan.main_class)
        .args(&plan.game_args)
        .current_dir(&plan.working_dir)
        .env("HOME", &game_dir)
        .env("JAVA_HOME", &jre_home)
        .env("LD_LIBRARY_PATH", &ld_library_path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(target_os = "android")]
    {
        if let Some(p) = &tagfix_lib {
            cmd.env("LD_PRELOAD", p);
        }
    }

    // 进入游戏自动切横屏（游戏退出时在退出看护线程切回竖屏）。
    // 放在全部前置就绪之后：JVM/渲染层/LWJGL 任一失败都不切方向，用户仍处竖屏 UI。
    #[cfg(target_os = "android")]
    android_set_orientation(true);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            #[cfg(target_os = "android")]
            android_set_orientation(false);
            return Err(format!("游戏进程启动失败：{e}"));
        }
    };
    let pid = child.id();
    if let Ok(mut slot) = game_pid.lock() {
        *slot = Some(pid);
    }
    qlog(
        "quartz",
        &format!(
            "[quartz] 游戏进程已启动 (pid {pid})，工作目录：{}",
            plan.working_dir.display()
        ),
    );

    // ---- 日志泵：stdout / stderr -> launch://log + 启动日志文件 ----
    if let Some(stdout) = child.stdout.take() {
        let qlog2 = qlog.clone();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stdout)
                .lines()
                .map_while(Result::ok)
            {
                qlog2("stdout", &line);
            }
        });
    }
    if let Some(stderr) = child.stderr.take() {
        let qlog2 = qlog.clone();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stderr)
                .lines()
                .map_while(Result::ok)
            {
                qlog2("stderr", &line);
            }
        });
    }

    // ---- 退出看护：wait -> launch://exit -> hs_err 摘录 -> 清理 pid 槽位 ----
    // 退出码语义：正常退出 = code；信号死亡 = 128+信号号（137=SIGKILL，134=SIGABRT）。
    let game_pid_exit = game_pid;
    std::thread::spawn(move || {
        let code = child.wait().map(|st| exit_status_code(&st)).unwrap_or(-1);
        // 游戏已退出：立即切回竖屏（启动器 UI 恢复竖屏布局）。
        #[cfg(target_os = "android")]
        android_set_orientation(false);
        if let Ok(mut slot) = game_pid_exit.lock() {
            // stop_game 已 take 时这里已是 None，避免覆盖后续新进程
            if slot.is_some() {
                *slot = None;
            }
        }
        qlog("quartz", &format!("[quartz] 游戏进程退出，代码 {code}"));
        if code == 137 {
            qlog("quartz", "[quartz] 退出码 137 = SIGKILL：常见于系统低内存回收（尝试调小内存）或 Android 12+ 幽灵进程限制");
        } else if code == 134 {
            qlog("quartz", "[quartz] 退出码 134 = SIGABRT：原生层崩溃，详细信息在 JVM 崩溃报告（hs_err）与 logcat，不进 stderr");
        }
        // 异常退出：先摘 logcat 崩溃证据（SIGABRT 不进 stderr/hs_err），再摘 hs_err。
        if code != 0 {
            #[cfg(target_os = "android")]
            dump_crash_evidence(Some(pid), &qlog, &log_file);
            let mut hs_errs: Vec<(PathBuf, std::time::SystemTime)> = Vec::new();
            for dir in [&logs_dir, &plan.working_dir, &game_dir, &jre_home] {
                if let Ok(rd) = std::fs::read_dir(dir) {
                    for e in rd.flatten() {
                        let name = e.file_name().to_string_lossy().into_owned();
                        if name.starts_with("hs_err_pid") && name.ends_with(".log") {
                            let mtime = e
                                .metadata()
                                .and_then(|m| m.modified())
                                .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                            hs_errs.push((e.path(), mtime));
                        }
                    }
                }
            }
            if let Some((hp, _)) = hs_errs.into_iter().max_by_key(|(_, t)| *t) {
                qlog(
                    "quartz",
                    &format!("[quartz] 发现 JVM 崩溃报告：{}", hp.display()),
                );
                if let Ok(text) = std::fs::read_to_string(&hp) {
                    let excerpt: Vec<&str> = text.lines().take(60).collect();
                    if let Some(first) = excerpt.first() {
                        qlog("stderr", &format!("hs_err: {first}"));
                    }
                    if let Ok(mut guard) = log_file.lock() {
                        if let Some(f) = guard.as_mut() {
                            let _ = writeln!(f, "==== hs_err 摘录（前 60 行）====");
                            for l in &excerpt {
                                let _ = writeln!(f, "{l}");
                            }
                            let _ = f.flush();
                        }
                    }
                }
            }
            qlog(
                "quartz",
                &format!("[quartz] 完整启动日志：{}", log_path.display()),
            );
        }
        let _ = app.emit(
            "launch://exit",
            &LaunchExit {
                code,
                version: version_id,
                log_file: Some(log_path.to_string_lossy().into_owned()),
                log_tail: None,
                analysis_headline: None,
                analysis_severity: None,
                analysis_id: None,
            },
        );
    });
    Ok(())
}

/// ExitStatus -> 退出码：正常退出取 code()；信号死亡取 128+signal。
#[cfg_attr(target_os = "android", allow(dead_code))]
pub(crate) fn exit_status_code(st: &std::process::ExitStatus) -> i32 {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        st.code()
            .or_else(|| st.signal().map(|sig| 128 + sig))
            .unwrap_or(-1)
    }
    #[cfg(not(unix))]
    {
        st.code().unwrap_or(-1)
    }
}

/// 原生层崩溃（SIGABRT 等）的证据摘录。
///
/// bionic 的 abort 不写 stderr、JVM 不写 hs_err，唯一记录在 logd：
/// crash 缓冲（Fatal signal / Abort message）与 main 缓冲（同 uid 可读）。
/// 另附运行时组件清单，验证 pack 落位与 so 齐全。
/// （v0.1.5 起仅桌面子进程路径使用；Android 进程内模式崩溃即进程死亡，
/// 证据由启动日志 + QuartzApp 崩溃落盘承接。）
#[cfg_attr(target_os = "android", allow(dead_code))]
#[cfg(target_os = "android")]
pub(crate) fn dump_crash_evidence(
    pid: Option<u32>,
    qlog: &impl Fn(&str, &str),
    log_file: &Arc<Mutex<Option<std::fs::File>>>,
) {
    use std::io::Write;
    let write_log = |text: &str| {
        if let Ok(mut guard) = log_file.lock() {
            if let Some(f) = guard.as_mut() {
                let _ = writeln!(f, "{text}");
                let _ = f.flush();
            }
        }
    };
    // ---- logcat：crash 缓冲优先，main 缓冲兜底（各限 30 行防刷屏） ----
    for buf in ["crash", "main"] {
        let out = std::process::Command::new("logcat")
            .args(["-d", "-b", buf, "-t", "300"])
            .output();
        match out {
            Ok(out) => {
                let text = String::from_utf8_lossy(&out.stdout);
                let mut kept = 0usize;
                for line in text.lines().rev() {
                    if kept >= 30 {
                        break;
                    }
                    let hit = match pid {
                        // threadtime 格式：date time PID TID level tag: msg
                        Some(p) => line
                            .split_whitespace()
                            .nth(2)
                            .is_some_and(|f| f == p.to_string()),
                        None => {
                            line.contains("Fatal signal")
                                || line.contains("Abort message")
                                || line.contains("SIGABRT")
                                || line.contains("SIGSEGV")
                                || line.contains("SIGBUS")
                                || line.contains("CheckJNI")
                        }
                    };
                    if hit {
                        qlog("logcat", line);
                        write_log(&format!("[logcat-{buf}] {line}"));
                        kept += 1;
                    }
                }
                if kept == 0 {
                    qlog(
                        "quartz",
                        &format!("[quartz] logcat {buf} 缓冲无匹配记录（可能已被滚动或无权限）"),
                    );
                }
            }
            Err(e) => {
                qlog("quartz", &format!("[quartz] logcat 不可用（{e}）"));
            }
        }
    }
    // ---- 组件清单：确认运行时 pack 实际落位 ----
    let dirs: [(&str, PathBuf); 4] = [
        ("lwjgl3/natives", lwjgl::natives_dir()),
        (
            "renderers/active",
            renderers::install_dir(&renderers::active()),
        ),
        (
            "jre lib/server",
            runtime::install_dir(17).join("lib/server"),
        ),
        ("game natives", paths::minecraft_dir().join("natives")),
    ];
    for (label, dir) in dirs {
        let mut names: Vec<String> = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten().take(40) {
                let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                names.push(format!("{}({})", e.file_name().to_string_lossy(), size));
            }
        }
        let line = if names.is_empty() {
            format!("[quartz] 组件清单 {label}：空或不可读（{}）", dir.display())
        } else {
            format!("[quartz] 组件清单 {label}：{}", names.join(", "))
        };
        qlog("quartz", &line);
        write_log(&line);
    }
}

/// Android 启动前置：LWJGL 安卓 pack 缺失时阻塞在线下载（进度写启动控制台）。
/// v0.2.56：async 化（block_on 嵌套 async 命令 = 启动卡死根因，见
/// ensure_assets_ready 文档）。
#[cfg(target_os = "android")]
pub(crate) async fn ensure_lwjgl_pack(app: &AppHandle) -> Result<(), String> {
    if lwjgl::is_installed() {
        return Ok(());
    }
    let _ = app.emit(
        "launch://log",
        &LaunchLog {
            source: "quartz".into(),
            line: "[quartz] 首次启动：在线获取 LWJGL 安卓包…".into(),
        },
    );
    let (tx, mut rx) = tokio::sync::mpsc::channel::<DownloadProgress>(64);
    let app2 = app.clone();
    let forwarder = tauri::async_runtime::spawn(async move {
        while let Some(ev) = rx.recv().await {
            // v0.2.43：结构化阶段事件同步发。
            if ev.stage == "error" {
                emit_launch_phase(
                    &app2,
                    "error",
                    "LWJGL 下载失败",
                    100.0,
                    &ev.error.clone().unwrap_or_default(),
                );
            } else {
                emit_launch_phase(&app2, "lwjgl", "获取 LWJGL 安卓包", ev.percent, "");
            }
            let line = if ev.stage == "error" {
                format!("[quartz] LWJGL 下载错误：{}", ev.error.unwrap_or_default())
            } else {
                format!("[quartz] LWJGL 下载 {}%", ev.percent as u32)
            };
            let _ = app2.emit(
                "launch://log",
                &LaunchLog {
                    source: "quartz".into(),
                    line,
                },
            );
        }
    });
    let client = meta::http_client();
    lwjgl::download_and_install(&client, tx)
        .await
        .map_err(|e| format!("LWJGL 安卓包下载失败：{e}"))?;
    let _ = forwarder.await;
    Ok(())
}

/// 启动前置渲染器校验：严格尊重用户选择，绝不自动下载或默认预设渲染器。
/// 若尚未选择或尚未下载，直接返回明确提示，引导用户前往「设置 → 渲染层」下载并选择。
#[cfg(target_os = "android")]
pub(crate) async fn ensure_renderer(_app: &AppHandle) -> Result<(), String> {
    let active = renderers::active();
    if active.is_empty() {
        return Err("尚未选择渲染器。请先前往「设置 → 资源」下载渲染器，再到「设置 → 渲染器」中选择后再启动游戏。".into());
    }
    if !renderers::is_installed(&active) {
        return Err(format!(
            "渲染器「{active}」尚未下载。请先前往「设置 → 资源」下载该渲染器后再启动游戏。"
        ));
    }
    Ok(())
}

/// iOS 启动前置：校验用户已下载并选择渲染器，然后按需在线下载外部游戏核心运行库
/// （LWJGL3 / SDL3 / OpenAL / FreeType / Shaderc / SPIRV-Cross）。
#[cfg(target_os = "ios")]
pub(crate) async fn ensure_ios_runtime_and_renderer(app: &AppHandle) -> Result<(), String> {
    let active = renderers::active();
    if active.is_empty() {
        return Err("尚未选择渲染器。请先前往「设置 → 资源」下载渲染器，再到「设置 → 渲染器」中选择后再启动游戏。".into());
    }
    if !renderers::ios_renderer_available(&active) {
        return Err(format!(
            "渲染器「{active}」尚未下载。请先前往「设置 → 资源」下载该渲染器后再启动游戏。"
        ));
    }
    if lwjgl::is_ios_core_installed() {
        return Ok(());
    }
    let _ = app.emit(
        "launch://log",
        &LaunchLog {
            source: "quartz".into(),
            line: "[quartz] 首次启动：正在从发行版下载 iOS 游戏核心运行库（LWJGL / SDL3 / OpenAL）…".into(),
        },
    );
    let (tx, mut rx) = tokio::sync::mpsc::channel::<DownloadProgress>(64);
    let app2 = app.clone();
    let forwarder = tauri::async_runtime::spawn(async move {
        while let Some(ev) = rx.recv().await {
            if ev.stage == "error" {
                emit_launch_phase(
                    &app2,
                    "error",
                    "iOS 运行库下载失败",
                    100.0,
                    &ev.error.clone().unwrap_or_default(),
                );
            } else {
                emit_launch_phase(&app2, "lwjgl", "下载游戏核心运行库", ev.percent, "");
            }
            let _ = app2.emit("lwjgl://progress", &ev);
        }
    });
    let client = meta::http_client();
    lwjgl::download_and_install_ios_core(&client, tx)
        .await
        .map_err(|e| format!("iOS 游戏核心运行库下载失败：{e}"))?;
    let _ = forwarder.await;
    Ok(())
}

/// v0.2.17：zink 启动前确保 Turnip 驱动包就绪（骁龙免 root Vulkan）。
/// 仅在 ①当前渲染层为 zink ②主机有 KGSL 节点（/dev/kgsl-3d0，免 root
/// Adreno 的现实接口）时下载；Mali 等设备直接跳过，行为与 v0.2.16 一致。
/// 下载失败不阻塞启动（探针仍会尝试厂商 ICD/loader，全败则干净回退）。
/// v0.2.56：async 化（同 ensure_lwjgl_pack）。
#[cfg(target_os = "android")]
pub(crate) async fn ensure_turnip_pack(app: &AppHandle) {
    if renderers::active() != "zink" || !renderers::turnip_host_gate() {
        return;
    }
    if renderers::is_installed(renderers::TURNIP_PACK_ID) {
        return;
    }
    let log = |line: String| {
        let _ = app.emit(
            "launch://log",
            &LaunchLog {
                source: "quartz".into(),
                line,
            },
        );
    };
    log(
        "[quartz] zink：在线获取 Turnip 开源驱动（Mesa KGSL，骁龙免 root Vulkan，约 3.5MB）……"
            .into(),
    );
    let (tx, mut rx) = tokio::sync::mpsc::channel::<DownloadProgress>(64);
    let app2 = app.clone();
    let forwarder = tauri::async_runtime::spawn(async move {
        while let Some(ev) = rx.recv().await {
            let line = if ev.stage == "error" {
                format!(
                    "[quartz] Turnip 驱动下载错误：{}",
                    ev.error.unwrap_or_default()
                )
            } else {
                format!("[quartz] Turnip 驱动下载 {}%", ev.percent as u32)
            };
            let _ = app2.emit(
                "launch://log",
                &LaunchLog {
                    source: "quartz".into(),
                    line,
                },
            );
        }
    });
    let client = meta::http_client();
    let r = renderers::download_and_install(&client, renderers::TURNIP_PACK_ID, tx).await;
    let _ = forwarder.await;
    match r {
        Ok(_) => log("[quartz] Turnip 驱动就绪（本次启动即可被 zink 探测）".into()),
        Err(e) => log(format!(
            "[quartz] Turnip 驱动获取失败：{e}（zink 将仅尝试厂商驱动；若都不可用会自动回退 MobileGlues）"
        )),
    }
}

