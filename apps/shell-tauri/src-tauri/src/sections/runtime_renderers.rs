use crate::*;

/// 应用基础信息。
#[tauri::command]
pub(crate) fn app_meta() -> serde_json::Value {
    let hal = platform::default_hal();
    json!({
        "name": "Quartz Launcher",
        "version": env!("CARGO_PKG_VERSION"),
        "os": hal.os().rule_name(),
        "arch": host_arch(),
    })
}

/// 存储诊断：根目录绝对路径、是否可写、存储模式、完整文件权限状态。
#[tauri::command]
pub(crate) fn get_env_info() -> serde_json::Value {
    let diag = STORAGE_DIAG
        .lock()
        .map_err(|_| "内部状态锁异常")
        .ok()
        .and_then(|g| g.clone())
        .unwrap_or_else(init_storage);
    storage_json(&diag)
}

/// 渲染器建议：按平台默认能力 + 手动覆盖。
#[tauri::command]
pub(crate) fn renderer_advice(mc: String, caps: Option<serde_json::Value>) -> serde_json::Value {
    let hal = platform::default_hal();
    let os = hal.os().bus_name();
    let caps = caps
        .and_then(|v| serde_json::from_value::<DeviceCaps>(v).ok())
        .unwrap_or_else(|| DeviceCaps::for_os(os));
    let required = renderbus::required_profile(&mc);
    match renderbus::select(os, host_arch(), required, &caps) {
        Some(p) => json!({
            "id": p.id, "backend": p.backend, "provides": p.provides,
            "note": p.note, "required": required,
        }),
        None => json!({ "id": null, "required": required,
            "reason": "设备无满足 GL 语义的加速路径（性能红线）" }),
    }
}

/// 生成启动计划（离线演示：内嵌 1.20.4 样例 + 离线账号）。
#[tauri::command]
pub(crate) fn plan_offline(player: String, memory_mb: u32) -> Result<serde_json::Value, String> {
    let version: model::VersionJson =
        serde_json::from_str(quartz_core::fixtures::VERSION_1_20_4).map_err(|e| e.to_string())?;
    let ctx = RuntimeCtx::new("linux", host_arch());
    let allowed: Vec<&model::Library> = version
        .libraries
        .iter()
        .filter(|l| meta::library_allowed(l, &ctx))
        .collect();
    let account = auth::offline_account(&player);
    let root = paths::minecraft_dir();

    let mut plan = jvmops::build_launch_plan(&jvmops::PlanInputs {
        ctx: &ctx,
        version: &version,
        allowed_libs: &allowed,
        libraries_root: &root.join("libraries"),
        natives_root: &root.join("natives"),
        assets_root: &root.join("assets"),
        versions_root: &root.join("versions"),
        instance_dir: &paths::game_root().join("instances").join("demo"),
        account: &account,
        memory_mb,
        java_major: runtime::normalize_java_major(
            version
                .java_version
                .as_ref()
                .map(|j| j.major_version)
                .unwrap_or_else(|| modkit::loader_requires_jvm_major("", &version.id)),
        ),
        java_path: None,
        window: None,
        client_jar_path: None,
        lwjgl_classes_jar: None,
        quick_play_server: None,
        skin_server_url: None,
    })
    .map_err(|e| e.to_string())?;

    serde_json::to_value(&plan).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// 离线账号
// ---------------------------------------------------------------------------

/// 离线登录：校验用户名 -> MD5 离线 UUID -> 写 files/accounts.json -> 直接进主界面。
#[tauri::command]
pub(crate) fn offline_login(name: String) -> Result<auth::Account, String> {
    // v0.2.66：登录事件入启动器事件日志。
    quartz_core::eventlog::event("AUTH", &format!("离线登录：{name}"));
    match auth::add_offline_account(&name) {
        Ok(acc) => {
            quartz_core::eventlog::event("AUTH", &format!("离线登录成功：{name}"));
            Ok(acc)
        }
        Err(e) => {
            quartz_core::eventlog::error("AUTH", &format!("离线登录失败：{name} —— {e}"));
            Err(e.to_string())
        }
    }
}

/// 当前选中账号；未登录返回 null。
#[tauri::command]
pub(crate) fn get_account() -> Option<auth::Account> {
    auth::active_account().unwrap_or(None)
}

/// 账号列表条目（附选中标记）。
#[derive(Serialize)]
pub struct AccountEntry {
    #[serde(flatten)]
    pub account: auth::Account,
    pub selected: bool,
}

/// 全部账号（供账户页管理）。
#[tauri::command]
pub(crate) fn list_accounts() -> Result<Vec<AccountEntry>, String> {
    let store = auth::load_store().map_err(|e| e.to_string())?;
    Ok(store
        .accounts
        .into_iter()
        .map(|a| {
            let selected = store.selected.as_deref() == Some(a.uuid.as_str());
            AccountEntry {
                account: a,
                selected,
            }
        })
        .collect())
}

/// 切换选中账号。
#[tauri::command]
pub(crate) fn select_account(uuid: String) -> Result<auth::Account, String> {
    let mut store = auth::load_store().map_err(|e| e.to_string())?;
    let account = store
        .accounts
        .iter()
        .find(|a| a.uuid == uuid)
        .cloned()
        .ok_or_else(|| "账号不存在".to_string())?;
    store.selected = Some(uuid);
    auth::save_store(&store).map_err(|e| e.to_string())?;
    Ok(account)
}

/// 删除账号；若删除的是选中账号，则自动选中剩余的最后一个。
#[tauri::command]
pub(crate) fn remove_account(uuid: String) -> Result<bool, String> {
    // v0.2.66：账号删除入事件日志（只记 uuid 前缀，不记用户数据）。
    quartz_core::eventlog::event(
        "AUTH",
        &format!("删除账号：{}…", uuid.chars().take(8).collect::<String>()),
    );
    let mut store = auth::load_store().map_err(|e| e.to_string())?;
    let before = store.accounts.len();
    store.accounts.retain(|a| a.uuid != uuid);
    let removed = store.accounts.len() != before;
    if !removed {
        return Ok(false);
    }
    if store.selected.as_deref() == Some(uuid.as_str()) {
        store.selected = store.accounts.last().map(|a| a.uuid.clone());
    }
    auth::save_store(&store).map_err(|e| e.to_string())?;
    Ok(true)
}

// ---------------------------------------------------------------------------
// 版本列表与下载
// ---------------------------------------------------------------------------

/// 版本列表条目（release 优先排序）。
#[derive(Debug, Clone, Serialize)]
pub struct VersionInfo {
    pub id: String,
    #[serde(rename = "type")]
    pub version_type: String,
    pub url: String,
}

/// 拉取真实 version_manifest_v2 并排序：release -> snapshot -> old_beta -> old_alpha。
#[tauri::command]
pub(crate) async fn list_versions() -> Result<Vec<VersionInfo>, String> {
    let client = meta::http_client();
    let manifest = meta::fetch_version_manifest(&client)
        .await
        .map_err(|e| format!("版本清单拉取失败：{e}"))?;
    const KIND_ORDER: [&str; 4] = ["release", "snapshot", "old_beta", "old_alpha"];
    let mut out = Vec::with_capacity(manifest.versions.len());
    for kind in KIND_ORDER {
        for v in manifest.versions.iter().filter(|v| v.kind == kind) {
            out.push(VersionInfo {
                id: v.id.clone(),
                version_type: v.kind.clone(),
                url: v.url.clone(),
            });
        }
    }
    for v in manifest
        .versions
        .iter()
        .filter(|v| !KIND_ORDER.contains(&v.kind.as_str()))
    {
        out.push(VersionInfo {
            id: v.id.clone(),
            version_type: v.kind.clone(),
            url: v.url.clone(),
        });
    }
    Ok(out)
}

/// 本地已安装版本（versions/<v>/<v>.jar 存在即为已安装）。
/// 检查单个版本 ID 是否可用（原版要求自身 jar；Fabric/Quilt/Forge/NeoForge 等继承版本要求 inheritsFrom 链可解析且基版本 jar 存在）。
pub(crate) fn is_version_playable(name: &str) -> bool {
    if paths::version_jar_resolved(name).exists() {
        return true;
    }
    meta::resolve_version_chain(name)
        .map(|r| paths::version_jar_resolved(&r.jar_version).exists())
        .unwrap_or(false)
}

/// 根据实例的 mc_version 与 LoaderSpec 查找已安装的加载器版本 ID（例如 `fabric-loader-0.20.1-26.4`）。
pub(crate) fn find_installed_loader_version(
    mc_version: &str,
    loader: &instance::LoaderSpec,
) -> Option<String> {
    let (exact_candidate, keyword, lv) = match loader {
        instance::LoaderSpec::Fabric { loader_version } => (
            Some(format!("fabric-loader-{loader_version}-{mc_version}")),
            "fabric",
            loader_version.as_str(),
        ),
        instance::LoaderSpec::Quilt { loader_version } => (
            Some(format!("quilt-loader-{loader_version}-{mc_version}")),
            "quilt",
            loader_version.as_str(),
        ),
        instance::LoaderSpec::NeoForge { version } => {
            (Some(format!("neoforge-{version}")), "neoforge", version.as_str())
        }
        instance::LoaderSpec::Forge { version } => {
            let legacy_cand = format!("{mc_version}-Forge{version}");
            if is_version_playable(&legacy_cand) {
                return Some(legacy_cand);
            }
            (Some(format!("{mc_version}-forge-{version}")), "forge", version.as_str())
        }
        instance::LoaderSpec::OptiFine { version } => {
            (None, "optifine", version.as_str())
        }
    };
    if let Some(cand) = exact_candidate {
        if is_version_playable(&cand) {
            return Some(cand);
        }
    }
    let dir = paths::versions_dir();
    let lv_lower = lv.to_ascii_lowercase();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        let mut matches = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let lower = name.to_ascii_lowercase();
            if !lower.contains(keyword) || (!lv_lower.is_empty() && !lower.contains(&lv_lower)) {
                continue;
            }
            if let Ok(resolved) = meta::resolve_version_chain(&name) {
                let mc_prefix = format!("{}-", mc_version.to_ascii_lowercase());
                let base_matches = resolved.base_id == mc_version || lower.starts_with(&mc_prefix);
                if base_matches && paths::version_jar(&resolved.jar_version).exists() {
                    matches.push(name);
                }
            }
        }
        matches.sort();
        matches.reverse();
        if let Some(found) = matches.into_iter().next() {
            return Some(found);
        }
    }
    None
}

/// 当指定了实例且调用方传入的是空串、实例 ID 或基版本 `mc_version` 时，
/// 自动解析为该实例绑定的已安装加载器版本 ID（如 `fabric-loader-0.20.1-26.4`），
/// 避免把整合包/模组实例误当成原版启动。
pub(crate) fn resolve_instance_version(version_id: &str, instance_id: Option<&str>) -> String {
    let Some(inst_id) = instance_id else {
        return version_id.to_string();
    };
    let Ok(Some(inst)) = instances_store().get(inst_id) else {
        return version_id.to_string();
    };
    let should_resolve = version_id.is_empty()
        || version_id == inst.mc_version
        || version_id == inst.id;
    if should_resolve {
        if let Some(loader) = &inst.loader {
            if inst.id != inst.mc_version && is_version_playable(&inst.id) {
                return inst.id;
            }
            if let Some(loader_vid) = find_installed_loader_version(&inst.mc_version, loader) {
                return loader_vid;
            }
        }
    }
    version_id.to_string()
}

#[tauri::command]
pub(crate) fn list_installed_versions() -> Vec<String> {
    let dir = paths::versions_dir();
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            if is_version_playable(&name) {
                out.push(name);
            }
        }
    }
    out.sort();
    out.reverse();
    out
}

/// 把 DownloadProgress 同步到全局 TaskSystem（任务菜单唯一数据源）。
/// 所有长操作共用：开始处 begin，事件处 track_task，结束处 finish/fail。
pub(crate) fn track_task(id: &str, ev: &instance::DownloadProgress) {
    let sys = quartz_core::game::TaskSystem::global();
    if let Some(err) = &ev.error {
        sys.fail(id, err);
    } else if ev.done {
        sys.finish(id, "完成");
    } else {
        sys.update(id, &ev.stage, ev.percent);
    }
}

/// 当用户为重名原版/加载器版本指定自定义名称时，创建独立继承实例（versions/<new_id>/<new_id>.json）。
fn create_named_child_instance(
    parent_vid: &str,
    mc_version: &str,
    loader: Option<instance::LoaderSpec>,
    custom_name: &str,
) {
    let display = custom_name.trim();
    if display.is_empty() {
        return;
    }
    let store = instances_store();
    let new_id = crate::sunrise_mods::unique_pack_version_id(display);
    let java_major = runtime::normalize_java_major(
        meta::resolve_version_chain(parent_vid)
            .ok()
            .and_then(|r| r.version.java_version.map(|j| j.major_version))
            .unwrap_or(21),
    );
    if store
        .create(instance::CreateInstance {
            id: new_id.clone(),
            name: display.to_string(),
            mc_version: mc_version.to_string(),
            loader,
            java_major,
            memory_mb: 0,
        })
        .is_ok()
    {
        let dir = paths::version_dir(&new_id);
        let _ = std::fs::create_dir_all(&dir);
        let child_json = serde_json::json!({
            "id": new_id,
            "inheritsFrom": parent_vid,
            "type": "release"
        });
        let _ = std::fs::write(
            dir.join(format!("{new_id}.json")),
            serde_json::to_string_pretty(&child_json).unwrap_or_default(),
        );
        let _ = paths::write_version_isolation_mode(&new_id, paths::VersionIsolationMode::On);
    }
}

/// 后台启动完整下载管线（8 并发 + SHA-1 校验 + 3 次重试 + 原子落盘），
/// 进度经 `download://progress` 事件上报 {stage,current,total,percent,file,done,error}。
#[tauri::command]
pub(crate) async fn download_game(
    version_id: String,
    instance_name: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    {
        let mut busy = state.downloading.lock().map_err(|_| "内部状态锁异常")?;
        if *busy {
            return Err("已有下载任务正在进行，请等待完成后再试".to_string());
        }
        *busy = true;
    }
    // 空间底线检查（精确需求在 instance::install_standard 内按缺失任务字节数校验）
    check_download_floor(&paths::game_root())?;
    let busy = state.downloading.clone();
    let app = app.clone();
    let task_id = format!("download-{version_id}");
    quartz_core::game::TaskSystem::global().begin(
        &task_id,
        "download",
        &format!("下载 Minecraft {version_id}"),
    );

    tauri::async_runtime::spawn(async move {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<instance::DownloadProgress>(128);
        let forwarder_app = app.clone();
        let task_id_events = task_id.clone();
        let forwarder = tokio::spawn(async move {
            while let Some(ev) = rx.recv().await {
                track_task(&task_id_events, &ev);
                let _ = forwarder_app.emit("download://progress", &ev);
            }
        });

        let client = meta::http_client();
        let result = instance::install_standard(&client, &version_id, tx).await;
        match &result {
            Ok(()) => {
                if let Some(custom) = instance_name
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && *s != version_id)
                {
                    create_named_child_instance(&version_id, &version_id, None, custom);
                }
                quartz_core::game::TaskSystem::global().finish(&task_id, "安装完成");
            }
            Err(e) => quartz_core::game::TaskSystem::global().fail(&task_id, &e.to_string()),
        }
        if let Err(e) = &result {
            // 失败也走事件通道（UI 红字报错 + 可重试），绝不静默。
            let _ = app.emit(
                "download://progress",
                &instance::DownloadProgress {
                    stage: "error".to_string(),
                    current: 0,
                    total: 0,
                    percent: 0.0,
                    file: String::new(),
                    done: false,
                    error: Some(e.to_string()),
                },
            );
        }
        drop(result);
        if let Ok(mut busy) = busy.lock() {
            *busy = false;
        }
        // forwarder 在 tx 关闭后自然退出
        let _ = forwarder.await;
    });

    Ok(())
}

// ---------------------------------------------------------------------------
// JVM 运行时 pack（M0 启动链路）
// ---------------------------------------------------------------------------

/// JVM pack 状态：installed / version / path / 是否有下载源。
#[tauri::command]
pub(crate) fn get_runtime_status(java_major: u32) -> serde_json::Value {
    let java_major = runtime::normalize_java_major(java_major);
    json!({
        "installed": runtime::is_installed(java_major),
        "version": runtime::installed_version(java_major),
        "path": runtime::install_dir(java_major).to_string_lossy(),
        // M-i1：平台路由收录（iOS 走 ios pack 口径，与下载入口同源）
        "specAvailable": runtime::spec_available(java_major),
    })
}

/// 后台下载 JVM 运行时 pack，进度经 `runtime://progress` 上报（与下载游戏事件同构）。
#[tauri::command]
pub(crate) async fn download_runtime(
    java_major: u32,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let java_major = runtime::normalize_java_major(java_major);
    if state
        .runtime_busy
        .swap(true, std::sync::atomic::Ordering::SeqCst)
    {
        return Err("已有运行时下载任务正在进行".to_string());
    }
    check_download_floor(&paths::runtime_dir())?;
    let busy = state.runtime_busy.clone();
    let app = app.clone();
    let task_id = format!("runtime-{java_major}");
    quartz_core::game::TaskSystem::global().begin(&task_id, "runtime", &format!("Java {java_major} 运行时"));
    tauri::async_runtime::spawn(async move {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<DownloadProgress>(64);
        let forwarder_app = app.clone();
        let task_id_events = task_id.clone();
        let forwarder = tokio::spawn(async move {
            while let Some(ev) = rx.recv().await {
                track_task(&task_id_events, &ev);
                let _ = forwarder_app.emit("runtime://progress", &ev);
            }
        });

        let client = meta::http_client();
        let result = runtime::download_and_install(&client, java_major, host_arch(), tx).await;
        match &result {
            Ok(_) => quartz_core::game::TaskSystem::global().finish(&task_id, "运行时就绪"),
            Err(e) => quartz_core::game::TaskSystem::global().fail(&task_id, &e.to_string()),
        }
        if let Err(e) = &result {
            let _ = app.emit(
                "runtime://progress",
                &DownloadProgress {
                    stage: "error".to_string(),
                    current: 0,
                    total: 0,
                    percent: 0.0,
                    file: String::new(),
                    done: false,
                    error: Some(e.to_string()),
                },
            );
        }
        drop(result);
        busy.store(false, std::sync::atomic::Ordering::SeqCst);
        let _ = forwarder.await;
    });

    Ok(())
}

/// 本地导入 JRE pack（Pojav 式，v0.2.67）：支持 tar.xz / zip。source 缺省时
/// 扫 `<game_root>/jre-import/`（文件 App / adb 放入）取最新的包；也可传
/// 具体文件路径。进度与完成/错误事件走 `runtime://progress`（与在线下载
/// 同通道，UI ProgressCard 直接复用）。iOS 签名渠道语义见
/// runtime::import_local_pack：TrollStore 渠道伪签即可，AltStore/SideStore
/// 用随包内置。
#[tauri::command]
pub(crate) async fn runtime_import_pack(
    source: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<serde_json::Value, String> {
    if state
        .runtime_busy
        .swap(true, std::sync::atomic::Ordering::SeqCst)
    {
        return Err("已有运行时下载/导入任务正在进行".to_string());
    }
    let busy = state.runtime_busy.clone();
    // 落点文件：显式路径 or jre-import/ 目录里最新的 .tar.xz/.zip
    let src = match source {
        Some(p) => std::path::PathBuf::from(p),
        None => {
            let dir = paths::game_root().join("jre-import");
            let mut best: Option<(std::time::SystemTime, std::path::PathBuf)> = None;
            if dir.is_dir() {
                if let Ok(entries) = std::fs::read_dir(&dir) {
                    for e in entries.flatten() {
                        let p = e.path();
                        let name = p
                            .file_name()
                            .map(|n| n.to_string_lossy().to_lowercase())
                            .unwrap_or_default();
                        let supported = name.ends_with(".tar.xz")
                            || name.ends_with(".txz")
                            || name.ends_with(".zip");
                        if p.is_file() && supported {
                            let m = e
                                .metadata()
                                .and_then(|m| m.modified())
                                .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                            if best.as_ref().map(|(t, _)| m > *t).unwrap_or(true) {
                                best = Some((m, p));
                            }
                        }
                    }
                }
            }
            match best {
                Some((_, p)) => p,
                None => {
                    busy.store(false, std::sync::atomic::Ordering::SeqCst);
                    return Err(format!(
                        "导入目录里没有 .tar.xz / .zip 文件：{}（把 JRE 包经文件 App 放进该目录再点导入）",
                        dir.display()
                    ));
                }
            }
        }
    };

    let app = app.clone();
    let busy_in = busy.clone();
    let handle = tauri::async_runtime::spawn(async move {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<DownloadProgress>(64);
        let forwarder_app = app.clone();
        let forwarder = tokio::spawn(async move {
            while let Some(ev) = rx.recv().await {
                let _ = forwarder_app.emit("runtime://progress", &ev);
            }
        });
        let result = tokio::task::spawn_blocking(move || runtime::import_local_pack(&src, tx))
            .await
            .map_err(|e| format!("导入线程崩溃：{e}"))
            .and_then(|r| r.map_err(|e| e.to_string()));
        if let Err(e) = &result {
            let _ = app.emit(
                "runtime://progress",
                &DownloadProgress {
                    stage: "error".to_string(),
                    current: 0,
                    total: 0,
                    percent: 0.0,
                    file: String::new(),
                    done: false,
                    error: Some(e.clone()),
                },
            );
        }
        busy_in.store(false, std::sync::atomic::Ordering::SeqCst);
        let _ = forwarder.await;
        result.map(|dir| {
            json!({
                "installed": dir.display().to_string(),
                "source": "local-import",
            })
        })
    });
    match handle.await {
        Ok(inner) => inner,
        Err(e) => {
            busy.store(false, std::sync::atomic::Ordering::SeqCst);
            Err(format!("导入任务失败：{e}"))
        }
    }
}

// ---------------------------------------------------------------------------
// 渲染层 pack + LWJGL 安卓 pack（全部在线下载，APK 不内置）
// ---------------------------------------------------------------------------

/// 渲染器目录 + 安装状态 + 当前选中。
#[tauri::command]
pub(crate) fn list_renderers() -> serde_json::Value {
    let active = renderers::active();
    json!(renderers::catalog_for_current_platform()
        .iter()
        .map(|s| {
            #[cfg(target_os = "ios")]
            let installed = renderers::ios_renderer_available(s.id);
            #[cfg(not(target_os = "ios"))]
            let installed = renderers::is_installed(s.id);
            json!({
                "id": s.id,
                "name": s.name,
                "note": s.note,
                "eglLib": s.egl_lib,
                "glLib": s.gl_lib,
                "sizeHint": s.size_hint,
                "specAvailable": s.source.is_some(),
                "installed": installed,
                "active": s.id == active,
            })
        })
        .collect::<Vec<_>>())
}

/// 后台下载渲染层 pack，进度经 `renderer://progress` 上报。
#[tauri::command]
pub(crate) async fn download_renderer(
    id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    if state
        .renderer_busy
        .swap(true, std::sync::atomic::Ordering::SeqCst)
    {
        return Err("已有渲染层下载任务正在进行".to_string());
    }
    check_download_floor(&paths::runtime_dir())?;
    let busy = state.renderer_busy.clone();
    let app = app.clone();
    let task_id = format!("renderer-{id}");
    quartz_core::game::TaskSystem::global().begin(&task_id, "renderer", &format!("渲染层 {id}"));
    tauri::async_runtime::spawn(async move {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<DownloadProgress>(64);
        let forwarder_app = app.clone();
        let task_id_events = task_id.clone();
        let forwarder = tokio::spawn(async move {
            while let Some(ev) = rx.recv().await {
                track_task(&task_id_events, &ev);
                let _ = forwarder_app.emit("renderer://progress", &ev);
            }
        });

        let client = meta::http_client();
        let result = renderers::download_and_install(&client, &id, tx).await;
        match &result {
            Ok(_) => quartz_core::game::TaskSystem::global().finish(&task_id, "渲染层就绪"),
            Err(e) => quartz_core::game::TaskSystem::global().fail(&task_id, &e.to_string()),
        }
        if let Err(e) = &result {
            let _ = app.emit(
                "renderer://progress",
                &DownloadProgress {
                    stage: "error".to_string(),
                    current: 0,
                    total: 0,
                    percent: 0.0,
                    file: String::new(),
                    done: false,
                    error: Some(e.to_string()),
                },
            );
        }
        drop(result);
        busy.store(false, std::sync::atomic::Ordering::SeqCst);
        let _ = forwarder.await;
    });

    Ok(())
}

/// 选择当前渲染器（落盘 renderer.json）。
#[tauri::command]
pub(crate) fn set_active_renderer(id: String) -> Result<(), String> {
    renderers::set_active(&id).map_err(|e| e.to_string())
}

/// 删除已下载的外置渲染器。
#[tauri::command]
pub(crate) fn delete_renderer(id: String) -> Result<(), String> {
    renderers::delete_installed(&id).map_err(|e| e.to_string())
}

/// 游戏核心运行库状态（iOS：LWJGL3/SDL3/OpenAL/FreeType/Shaderc/SPIRV-Cross；Android：LWJGL3 移植包）。
#[tauri::command]
pub(crate) fn get_lwjgl_status() -> serde_json::Value {
    #[cfg(target_os = "ios")]
    {
        json!({
            "installed": lwjgl::is_ios_core_installed(),
            "path": lwjgl::ios_core_dir().to_string_lossy(),
            "name": "iOS 游戏核心运行库",
            "note": "含 LWJGL3 (lwjgl-ios.jar)、SDL3、OpenAL、FreeType、Shaderc、SPIRV-Cross 等核心动态库",
            "sizeHint": "~19 MB",
            "platform": "ios",
        })
    }
    #[cfg(not(target_os = "ios"))]
    {
        json!({
            "installed": lwjgl::is_installed(),
            "path": lwjgl::install_dir().to_string_lossy(),
            "name": "LWJGL3 游戏核心运行库",
            "note": "含 LWJGL 3.4.1 类库、OpenAL、FreeType、STB、TinyFD 与多版本 JNA 原生库",
            "sizeHint": "~10 MB",
            "platform": "android",
        })
    }
}

/// 删除已下载的游戏核心运行库（支持在「设置 → 资源」页手动清理与重下）。
#[tauri::command]
pub(crate) fn delete_lwjgl() -> Result<(), String> {
    #[cfg(target_os = "ios")]
    {
        lwjgl::delete_ios_core().map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "ios"))]
    {
        lwjgl::delete_installed().map_err(|e| e.to_string())
    }
}

/// 后台下载游戏核心运行库，进度经 `lwjgl://progress` 上报。
#[tauri::command]
pub(crate) async fn download_lwjgl(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    if state
        .lwjgl_busy
        .swap(true, std::sync::atomic::Ordering::SeqCst)
    {
        return Err("已有运行库下载任务正在进行".to_string());
    }
    check_download_floor(&paths::runtime_dir())?;
    let busy = state.lwjgl_busy.clone();
    let app = app.clone();
    let task_id = "lwjgl".to_string();
    #[cfg(target_os = "ios")]
    let task_label = "iOS 游戏核心运行库";
    #[cfg(not(target_os = "ios"))]
    let task_label = "LWJGL3 核心运行库";
    quartz_core::game::TaskSystem::global().begin(&task_id, "runtime", task_label);
    tauri::async_runtime::spawn(async move {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<DownloadProgress>(64);
        let forwarder_app = app.clone();
        let task_id_events = task_id.clone();
        let forwarder = tokio::spawn(async move {
            while let Some(ev) = rx.recv().await {
                track_task(&task_id_events, &ev);
                let _ = forwarder_app.emit("lwjgl://progress", &ev);
            }
        });

        let client = meta::http_client();
        #[cfg(target_os = "ios")]
        let result = lwjgl::download_and_install_ios_core(&client, tx).await;
        #[cfg(not(target_os = "ios"))]
        let result = lwjgl::download_and_install(&client, tx).await;
        match &result {
            Ok(_) => quartz_core::game::TaskSystem::global().finish(&task_id, "核心运行库就绪"),
            Err(e) => quartz_core::game::TaskSystem::global().fail(&task_id, &e.to_string()),
        }
        if let Err(e) = &result {
            let _ = app.emit(
                "lwjgl://progress",
                &DownloadProgress {
                    stage: "error".to_string(),
                    current: 0,
                    total: 0,
                    percent: 0.0,
                    file: String::new(),
                    done: false,
                    error: Some(e.to_string()),
                },
            );
        }
        drop(result);
        busy.store(false, std::sync::atomic::Ordering::SeqCst);
        let _ = forwarder.await;
    });

    Ok(())
}

// ---------------------------------------------------------------------------
// Modloader 安装 / 实例体系 / 微软与 authlib 登录 / 整合包 / 内容管理 / 设置
// （对标 FCL / 参照实现 的完整启动器功能面；编排全部在 quartz-core，命令层只做接线）
// ---------------------------------------------------------------------------

/// loader 类型校验与映射：fabric / quilt / forge / neoforge / optifine。
pub(crate) fn parse_loader_spec(loader: &str, loader_version: &str) -> Result<instance::LoaderSpec, String> {
    let lv = loader_version.to_string();
    match loader {
        "fabric" => Ok(instance::LoaderSpec::Fabric { loader_version: lv }),
        "quilt" => Ok(instance::LoaderSpec::Quilt { loader_version: lv }),
        "forge" => Ok(instance::LoaderSpec::Forge { version: lv }),
        "neoforge" => Ok(instance::LoaderSpec::NeoForge { version: lv }),
        "optifine" => Ok(instance::LoaderSpec::OptiFine { version: lv }),
        _ => Err(format!(
            "未知 loader 类型：{loader}（支持 fabric/quilt/forge/neoforge/optifine）"
        )),
    }
}

/// loader 版本列表条目。
#[derive(Serialize)]
pub struct LoaderEntry {
    pub version: String,
    pub stable: bool,
}

/// 某 MC 版本可用的 loader 版本列表。
#[tauri::command]
pub(crate) async fn list_loader_versions(loader: String, mc: String) -> Result<Vec<LoaderEntry>, String> {
    let out = match loader.as_str() {
        "fabric" => modkit::loaders::list_fabric_loaders(&mc)
            .await
            .map_err(|e| format!("Fabric 版本列表拉取失败：{e}"))?
            .into_iter()
            .map(|v| LoaderEntry {
                version: v.version,
                stable: v.stable,
            })
            .collect(),
        "quilt" => modkit::loaders::list_quilt_loaders(&mc)
            .await
            .map_err(|e| format!("Quilt 版本列表拉取失败：{e}"))?
            .into_iter()
            .map(|v| LoaderEntry {
                version: v.version,
                stable: v.stable,
            })
            .collect(),
        "forge" => modkit::loaders::list_forge_versions(&mc)
            .await
            .map_err(|e| format!("Forge 版本列表拉取失败：{e}"))?
            .into_iter()
            .map(|v| LoaderEntry {
                version: v,
                stable: true,
            })
            .collect(),
        "neoforge" => modkit::loaders::list_neoforge_versions(&mc)
            .await
            .map_err(|e| format!("NeoForge 版本列表拉取失败：{e}"))?
            .into_iter()
            .map(|v| LoaderEntry {
                version: v,
                stable: true,
            })
            .collect(),
        "optifine" => modkit::loaders::list_optifine_versions(&mc)
            .await
            .map_err(|e| format!("OptiFine 版本列表拉取失败：{e}"))?
            .into_iter()
            .map(|v| LoaderEntry {
                version: v.name.trim_start_matches("OptiFine ").to_string(),
                stable: true,
            })
            .collect(),
        _ => return Err(format!("未知 loader 类型：{loader}")),
    };
    Ok(out)
}

/// 安装 modloader（基版本缺失自动先装原版；进度经 `loader://progress` 上报）。
#[tauri::command]
pub(crate) async fn install_loader_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
    mc: String,
    loader: String,
    loader_version: String,
    installer_mode: Option<String>,
    instance_name: Option<String>,
) -> Result<(), String> {
    if state
        .downloading
        .lock()
        .map_err(|_| "内部状态锁异常")?
        .clone()
    {
        return Err("已有下载任务正在进行，请等待完成后再试".to_string());
    }
    let spec = parse_loader_spec(&loader, &loader_version)?;
    check_download_floor(&paths::game_root())?;
    *state.downloading.lock().map_err(|_| "内部状态锁异常")? = true;
    let busy = state.downloading.clone();
    let app = app.clone();
    let task_id = format!("loader-{mc}-{loader}");
    quartz_core::game::TaskSystem::global().begin(
        &task_id,
        "download",
        &format!("安装 {loader}（MC {mc}）"),
    );

    tauri::async_runtime::spawn(async move {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<instance::DownloadProgress>(128);
        let forwarder_app = app.clone();
        let task_id_events = task_id.clone();
        let forwarder = tokio::spawn(async move {
            while let Some(ev) = rx.recv().await {
                track_task(&task_id_events, &ev);
                let _ = forwarder_app.emit("loader://progress", &ev);
            }
        });
        let client = meta::http_client();
        let forge_mode = match installer_mode.as_deref() {
            Some("jvm") | Some("official") | Some("official_jvm") => {
                instance::ForgeInstallerMode::OfficialJvm
            }
            _ => instance::ForgeInstallerMode::Rust,
        };
        let result = instance::install_loader_with_mode(&client, &mc, &spec, forge_mode, tx).await;
        match &result {
            Ok(vid) => {
                // 安装完成后立即登记为实例，避免 Fabric/Quilt 等继承型版本在「版本」页消失。
                let store = instances_store();
                let custom_name = instance_name
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                if let Ok(existing) = store.load() {
                    let already_exists = existing.iter().any(|i| i.id == *vid);
                    if already_exists {
                        if let Some(custom) = custom_name.as_deref() {
                            create_named_child_instance(vid, &mc, Some(spec.clone()), custom);
                        }
                    } else {
                        let loader_label = match &spec {
                            instance::LoaderSpec::Fabric { loader_version } => {
                                format!("Fabric {loader_version}")
                            }
                            instance::LoaderSpec::Quilt { loader_version } => {
                                format!("Quilt {loader_version}")
                            }
                            instance::LoaderSpec::Forge { version } => format!("Forge {version}"),
                            instance::LoaderSpec::NeoForge { version } => {
                                format!("NeoForge {version}")
                            }
                            instance::LoaderSpec::OptiFine { version } => {
                                format!("OptiFine {version}")
                            }
                        };
                        let java_major = runtime::normalize_java_major(
                            meta::resolve_version_chain(vid)
                                .ok()
                                .and_then(|r| r.version.java_version.map(|j| j.major_version))
                                .unwrap_or_else(|| {
                                    quartz_core::modkit::loader_requires_jvm_major(&loader, &mc)
                                }),
                        );
                        let _ = store.create(instance::CreateInstance {
                            id: vid.clone(),
                            name: custom_name.unwrap_or_else(|| format!("{mc} · {loader_label}")),
                            mc_version: mc.clone(),
                            loader: Some(spec.clone()),
                            java_major,
                            memory_mb: 0,
                        });
                    }
                }
                quartz_core::game::TaskSystem::global().finish(&task_id, "安装完成");
            }
            Err(e) => quartz_core::game::TaskSystem::global().fail(&task_id, &e.to_string()),
        }
        if let Err(e) = &result {
            let _ = app.emit(
                "loader://progress",
                &instance::DownloadProgress {
                    stage: "error".to_string(),
                    current: 0,
                    total: 0,
                    percent: 0.0,
                    file: String::new(),
                    done: false,
                    error: Some(e.to_string()),
                },
            );
        }
        drop(result);
        if let Ok(mut busy) = busy.lock() {
            *busy = false;
        }
        let _ = forwarder.await;
    });
    Ok(())
}

// ---- 实例体系（FCL 版本隔离语义） ----

pub(crate) fn instances_store() -> instance::InstanceStore {
    instance::InstanceStore::new(paths::minecraft_dir())
}

/// v0.2.42 版本自动识别：扫描 versions/ 目录（含手拷/外部启动器遗留的版本），
/// 把「有 <v>/<v>.json + <v>/<v>.jar 但不在实例登记表」的版本自动注册为实例
///（FCL/ZL2/Pojav 同款「自动识别游戏目录」语义），幂等可重复调用。
pub(crate) fn import_existing_versions() -> Result<Vec<serde_json::Value>, String> {
    // ① 一次性无损自愈迁移旧版嵌套 instances/ 目录 -> .minecraft/versions/<id>/
    let migrated = paths::migrate_legacy_instance_dirs();
    if migrated > 0 {
        eprintln!("[quartz] 已自动无损迁移 {migrated} 个旧实例目录至 .minecraft/versions/");
    }

    let store = instances_store();
    let existing: Vec<instance::Instance> = store.load().map_err(|e| e.to_string())?;

    // ② R6：以文件系统 .minecraft/versions/ 为准，自动清理磁盘已不存在的幽灵实例记录
    let mut active_existing: Vec<instance::Instance> = Vec::with_capacity(existing.len());
    let mut pruned_ids: Vec<String> = Vec::new();
    for inst in existing {
        if paths::version_dir(&inst.id).is_dir() {
            active_existing.push(inst);
        } else {
            pruned_ids.push(inst.id);
        }
    }
    if !pruned_ids.is_empty() {
        for ghost_id in &pruned_ids {
            let _ = store.delete_record_only(ghost_id);
        }
        let mut s = settings::load();
        if s.selected_instance
            .as_deref()
            .map(|sel| pruned_ids.iter().any(|g| g == sel))
            .unwrap_or(false)
        {
            s.selected_instance = None;
            let _ = settings::save(&s);
        }
        eprintln!(
            "[quartz] 已清理 {} 个磁盘目录缺失的幽灵实例（{}）",
            pruned_ids.len(),
            pruned_ids.join(", ")
        );
    }

    let have: std::collections::HashSet<String> = active_existing.iter().map(|i| i.id.clone()).collect();
    let dismissed: std::collections::HashSet<String> = settings::load()
        .dismissed_versions
        .into_iter()
        .collect();

    // 收集所有已存在实例（含整合包与加载器实例）通过 inheritsFrom / mc_version / loader 依赖的底层版本目录。
    // 这些目录只是被继承的基版本/加载器依赖，若不在 have 中则不应作为独立“幽灵实例”被自动导入。
    let mut inherited_ancestors: std::collections::HashSet<String> = std::collections::HashSet::new();
    let collect_inherits = |start_id: &str, out: &mut std::collections::HashSet<String>| {
        let mut cur = start_id.to_string();
        for _ in 0..8 {
            let dir = paths::version_dir(&cur);
            let Some(jp) = paths::find_version_json(&dir) else {
                break;
            };
            let Ok(text) = std::fs::read_to_string(&jp) else {
                break;
            };
            let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) else {
                break;
            };
            let Some(parent) = val
                .get("inheritsFrom")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty() && *s != cur)
            else {
                break;
            };
            if !out.insert(parent.to_string()) {
                break;
            }
            cur = parent.to_string();
        }
    };
    for inst in &active_existing {
        collect_inherits(&inst.id, &mut inherited_ancestors);
        if !inst.mc_version.is_empty() && inst.mc_version != inst.id {
            inherited_ancestors.insert(inst.mc_version.clone());
        }
        if let Some(loader) = &inst.loader {
            if let Some(lvid) = find_installed_loader_version(&inst.mc_version, loader) {
                if lvid != inst.id {
                    inherited_ancestors.insert(lvid.clone());
                    collect_inherits(&lvid, &mut inherited_ancestors);
                }
            }
        }
    }

    let vdir = paths::versions_dir();
    let mut imported: Vec<instance::Instance> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&vdir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || name == "instances" || name == "natives" {
                continue;
            }
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            // ③ R5：兼容目录名与 .json 文件名不一致的场景（重命名版本文件夹后仍可识别）
            let Some(json_path) = paths::find_version_json(&dir) else {
                continue;
            };
            if have.contains(&name)
                || dismissed.contains(&name)
                || inherited_ancestors.contains(&name)
            {
                continue;
            }
            // 支持 Fabric/Quilt/Forge/NeoForge/OptiFine 继承型、patches[] 合并型、重命名原版目录与旧版 Forge
            let inherits_ready = if paths::find_version_jar(&dir).is_some() {
                true
            } else {
                is_version_playable(&name)
            };
            if !inherits_ready {
                continue;
            }
            // 版本 JSON 解析失败也照样导入（jar 存在即可启动；mc_version 取目录名）。
            let (mc_version, java_major, loader) = std::fs::read_to_string(&json_path)
                .ok()
                .and_then(|t| serde_json::from_str::<model::VersionJson>(&t).ok())
                .map(|v| {
                    let major = runtime::normalize_java_major(
                        v.java_version
                            .as_ref()
                            .map(|j| j.major_version)
                            .or_else(|| {
                                meta::resolve_version_chain(&name)
                                    .ok()
                                    .and_then(|r| r.version.java_version.map(|j| j.major_version))
                            })
                        .unwrap_or_else(|| {
                            let yearly_modern =
                                v.id.split('.')
                                    .next()
                                    .and_then(|p| p.parse::<u32>().ok())
                                    .map(|y| y >= 26)
                                    .unwrap_or(false);
                            if yearly_modern {
                                25
                            } else {
                                let minor: u32 = v
                                    .id
                                    .split('.')
                                    .nth(1)
                                    .and_then(|s| s.split('.').next().and_then(|s| s.parse().ok()))
                                    .unwrap_or(0);
                                if minor >= 17 && v.id.starts_with("1.") {
                                    17
                                } else {
                                    8
                                }
                            }
                        }),
                    );
                    let loader = detect_loader_from_json(&v);
                    let base_mc = v
                        .patches
                        .iter()
                        .find(|p| p.id.eq_ignore_ascii_case("game"))
                        .and_then(|p| p.version.clone())
                        .or_else(|| v.inherits_from.clone())
                        .unwrap_or_else(|| v.id.clone());
                    (base_mc, major, loader)
                })
                .unwrap_or((name.clone(), 17, None));
            let input = instance::CreateInstance {
                id: name.clone(),
                name: name.clone(),
                mc_version: mc_version.clone(),
                loader,
                java_major,
                memory_mb: 0,
            };
            match store.create(input) {
                Ok(inst) => imported.push(inst),
                Err(_) => continue,
            }
        }
    }
    if !imported.is_empty() {
        eprintln!(
            "[quartz] 版本自动识别：导入 {} 个已装版本（{}）",
            imported.len(),
            imported
                .iter()
                .map(|i| i.id.clone())
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    // 返回合并后的完整列表（与 list_instances 同构，同时触发旧实例 javaMajor 自动修正）。
    list_instances()
}

/// 从版本 JSON（含 `patches[]` 合并格式与标准 `libraries` / `arguments`）精确推断 loader 及其真实版本号。
pub(crate) fn detect_loader_from_json(v: &model::VersionJson) -> Option<instance::LoaderSpec> {
    // ① 优先识别 HMCL / FCL / PCL2 合并 JSON 的 patches[] 声明
    for patch in &v.patches {
        let pid = patch.id.trim().to_ascii_lowercase();
        let pver = patch
            .version
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("unknown")
            .to_string();
        match pid.as_str() {
            "fabric" => return Some(instance::LoaderSpec::Fabric { loader_version: pver }),
            "quilt" => return Some(instance::LoaderSpec::Quilt { loader_version: pver }),
            "neoforge" => return Some(instance::LoaderSpec::NeoForge { version: pver }),
            "forge" => return Some(instance::LoaderSpec::Forge { version: pver }),
            "optifine" => return Some(instance::LoaderSpec::OptiFine { version: pver }),
            _ => {}
        }
    }

    // ② 合并顶层与 patches[] 中的全部 libraries 进行精确坐标匹配
    let all_libs: Vec<&str> = v
        .libraries
        .iter()
        .map(|l| l.name.as_str())
        .chain(
            v.patches
                .iter()
                .flat_map(|p| p.libraries.iter().map(|l| l.name.as_str())),
        )
        .collect();

    let extract_maven_ver = |prefixes: &[&str]| -> Option<String> {
        all_libs
            .iter()
            .find(|name| prefixes.iter().any(|p| name.starts_with(p)))
            .and_then(|name| name.split(':').nth(2))
            .map(|ver| ver.split('@').next().unwrap_or(ver).to_string())
            .filter(|s| !s.is_empty())
    };

    if let Some(ver) = extract_maven_ver(&["net.fabricmc:fabric-loader:"]) {
        return Some(instance::LoaderSpec::Fabric { loader_version: ver });
    }
    if let Some(ver) = extract_maven_ver(&["org.quiltmc:quilt-loader:"]) {
        return Some(instance::LoaderSpec::Quilt { loader_version: ver });
    }
    // R2 + R4：同时匹配现代 NeoForge 1.20.2+ (`net.neoforged:neoforge:`) 与早期 1.20.1 (`net.neoforged:forge:`)
    if let Some(ver) = extract_maven_ver(&[
        "net.neoforged:neoforge:",
        "net.neoforged:forge:",
        "net.neoforged.fancymodloader:loader:",
    ]) {
        return Some(instance::LoaderSpec::NeoForge { version: ver });
    }
    if let Some(ver) = extract_maven_ver(&[
        "net.minecraftforge:forge:",
        "net.minecraftforge:minecraftforge:",
        "net.minecraftforge:fmlloader:",
    ]) {
        return Some(instance::LoaderSpec::Forge { version: ver });
    }
    // R3 + R4：OptiFine 库坐标或 OptiFineTweaker 启动参数检测
    if let Some(ver) = extract_maven_ver(&["optifine:OptiFine:", "optifine:launchwrapper-of:"]) {
        return Some(instance::LoaderSpec::OptiFine { version: ver });
    }
    let has_optifine_tweaker = v.main_class.contains("OptiFine")
        || v.minecraft_arguments
            .as_deref()
            .map(|a| a.contains("OptiFineTweaker"))
            .unwrap_or(false)
        || v.arguments
            .as_ref()
            .map(|args| {
                args.game.iter().any(|e| match e {
                    model::ArgEntry::Str(s) => s.contains("OptiFineTweaker"),
                    _ => false,
                })
            })
            .unwrap_or(false);
    if has_optifine_tweaker {
        return Some(instance::LoaderSpec::OptiFine {
            version: v.id.clone(),
        });
    }
    None
}

/// loader 描述（与 list_instances 同款映射）。
pub(crate) fn loader_desc_of(i: &instance::Instance) -> String {
    i.loader
        .as_ref()
        .map(|l| match l {
            instance::LoaderSpec::Fabric { loader_version } => {
                format!("Fabric {loader_version}")
            }
            instance::LoaderSpec::Quilt { loader_version } => format!("Quilt {loader_version}"),
            instance::LoaderSpec::Forge { version } => format!("Forge {version}"),
            instance::LoaderSpec::NeoForge { version } => format!("NeoForge {version}"),
            instance::LoaderSpec::OptiFine { version } => format!("OptiFine {version}"),
        })
        .unwrap_or_else(|| "原版".to_string())
}

/// 实例列表（附选中标记与 loader 描述）。
#[tauri::command]
pub(crate) fn list_instances() -> Result<Vec<serde_json::Value>, String> {
    let store = instances_store();
    let list = store.load().map_err(|e| e.to_string())?;
    let cfg = settings::load();
    let selected = cfg.selected_instance;
    let global_iso = cfg.version_isolation.unwrap_or(false);
    Ok(list
        .into_iter()
        .map(|i| {
            let loader_desc = i
                .loader
                .as_ref()
                .map(|l| match l {
                    instance::LoaderSpec::Fabric { loader_version } => {
                        format!("Fabric {loader_version}")
                    }
                    instance::LoaderSpec::Quilt { loader_version } => {
                        format!("Quilt {loader_version}")
                    }
                    instance::LoaderSpec::Forge { version } => format!("Forge {version}"),
                    instance::LoaderSpec::NeoForge { version } => format!("NeoForge {version}"),
                    instance::LoaderSpec::OptiFine { version } => format!("OptiFine {version}"),
                })
                .unwrap_or_else(|| "原版".to_string());
            let loader_version_id = i
                .loader
                .as_ref()
                .and_then(|l| find_installed_loader_version(&i.mc_version, l));
            // 自动修复旧版 instances.json 中残留的过低 javaMajor（如 26.x 之前被写入 8/21）：
            // 仅在记录值低于版本链/MC 最低要求时升级并回写，保留用户显式调高的版本。
            let required_java = runtime::normalize_java_major(
                loader_version_id
                    .as_deref()
                    .and_then(|vid| meta::resolve_version_chain(vid).ok())
                    .and_then(|r| r.version.java_version.map(|j| j.major_version))
                    .or_else(|| {
                        meta::resolve_version_chain(&i.id)
                            .ok()
                            .and_then(|r| r.version.java_version.map(|j| j.major_version))
                    })
                    .or_else(|| {
                        meta::resolve_version_chain(&i.mc_version)
                            .ok()
                            .and_then(|r| r.version.java_version.map(|j| j.major_version))
                    })
                    .unwrap_or_else(|| modkit::loader_requires_jvm_major("", &i.mc_version)),
            );
            let normalized_stored = runtime::normalize_java_major(i.java_major);
            let java_major = normalized_stored.max(required_java);
            if java_major != i.java_major {
                let _ = store.update(&i.id, |inst| inst.java_major = java_major);
            }
            json!({
                "id": i.id,
                "name": i.name,
                "mcVersion": i.mc_version,
                "loaderDesc": loader_desc,
                "loaderVersionId": loader_version_id,
                "javaMajor": java_major,
                "memoryMb": i.memory_mb,
                "renderer": i.renderer,
                "createdAt": i.created_at,
                "selected": selected.as_deref() == Some(i.id.as_str()),
                "isolationMode": paths::read_version_isolation_mode(&i.id).as_str(),
                "isolationEffective": paths::effective_version_isolation(&i.id, global_iso),
            })
        })
        .collect())
}

/// v0.2.42：版本自动识别（import_existing_versions 的 Tauri 命令门面；
/// list_instances 已内置导入，此命令给 UI 手动「重新扫描」入口）。
#[tauri::command]
pub(crate) fn import_versions_cmd() -> Result<Vec<serde_json::Value>, String> {
    import_existing_versions()
}

// ---- v0.2.42 账号皮肤（本地 Yggdrasil 通道，见 quartz_core::skin） ----

/// 上传/更新账号皮肤（bytes = PNG 原始字节；model = classic|slim）。
#[tauri::command]
pub(crate) fn set_account_skin(uuid: String, model: String, bytes: Vec<u8>) -> Result<(), String> {
    let path = quartz_core::skin::save_skin(&uuid, &bytes).map_err(|e| e.to_string())?;
    let model = if model == "slim" { "slim" } else { "classic" }.to_string();
    let mut store = auth::load_store().map_err(|e| e.to_string())?;
    let acc = store
        .accounts
        .iter_mut()
        .find(|a| a.uuid == uuid)
        .ok_or_else(|| "账号不存在".to_string())?;
    acc.skin = Some(auth::SkinSpec { path, model });
    auth::save_store(&store).map_err(|e| e.to_string())?;
    Ok(())
}

/// 清除账号皮肤（删除 PNG + 摘掉 spec）。
#[tauri::command]
pub(crate) fn clear_account_skin(uuid: String) -> Result<(), String> {
    quartz_core::skin::remove_skin(&uuid);
    let mut store = auth::load_store().map_err(|e| e.to_string())?;
    if let Some(acc) = store.accounts.iter_mut().find(|a| a.uuid == uuid) {
        acc.skin = None;
    }
    auth::save_store(&store).map_err(|e| e.to_string())?;
    Ok(())
}

/// 读取账号皮肤（预览用 data URL；无皮肤 = null；v0.2.52 起附 capeUrl）。
/// v0.2.58 第三方账号皮肤根治：外置登录（authlib）账号本地无皮肤时，由
/// Rust 侧直接拉取皮肤站公开 profile 纹理并落盘回写。此前该拉取在前端
/// （v0.2.55）：APK CSP 无 connect-src 直连必拦 → 兜底 proxy_icon 仅
/// https 且 ≤2MB —— http 纹理站/超限全灭，重登也无济于事。Rust reqwest
/// 无 CSP/CORS 概念、http/https 通吃、无体积门槛，且与启动链
/// sync_account_skin 同源（落盘后 3D 预览/账号卡/启动注入三处一致）。
/// 返回附 source（local|server|none）与 note（失败原因，来源徽章下方展示）。
/// 读取本机已下载的官方 client.jar 内的原版 Steve / Alex 皮肤（带本地缓存），
/// 未下载任何游戏客户端时返回 null，由前端回退到像素纹理兜底图。
#[tauri::command]
pub(crate) fn get_default_skins() -> serde_json::Value {
    let encode = |slim: bool| -> Option<String> {
        let bytes = quartz_core::skin::read_vanilla_default_skin(slim)?;
        let b64s = base64::engine::general_purpose::STANDARD.encode(&bytes);
        Some(format!("data:image/png;base64,{b64s}"))
    };
    json!({
        "steve": encode(false),
        "alex": encode(true),
    })
}

