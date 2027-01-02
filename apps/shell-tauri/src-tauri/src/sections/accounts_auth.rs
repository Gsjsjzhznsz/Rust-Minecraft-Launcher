use crate::*;

#[tauri::command]
pub(crate) async fn get_account_skin(uuid: String) -> Result<serde_json::Value, String> {
    let store = auth::load_store().map_err(|e| e.to_string())?;
    let Some(acc0) = store.accounts.iter().find(|a| a.uuid == uuid) else {
        return Ok(json!({
            "model": null, "dataUrl": null, "capeUrl": null,
            "source": "none", "note": null,
        }));
    };
    let mut acc = acc0.clone();
    let is_authlib = matches!(acc.kind, auth::AccountKind::Authlib);
    // iOS 重装/更新后沙盒容器 UUID 会变化，旧绝对路径会失效；先按当前容器路径兜底修正，
    // 若本地文件仍不存在则视为缺失并重新从皮肤站拉取。
    if let Some(ref mut spec) = acc.skin {
        if !spec.path.is_file() {
            let current = quartz_core::skin::skin_file(&acc.uuid);
            if current.is_file() {
                spec.path = current;
            }
        }
    }
    if let Some(ref cp) = acc.cape_path {
        if !Path::new(cp).is_file() {
            let current = quartz_core::skin::cape_file(&acc.uuid);
            if current.is_file() {
                acc.cape_path = Some(current.to_string_lossy().into_owned());
            }
        }
    }
    let has_valid_skin = acc.skin.as_ref().is_some_and(|s| s.path.is_file());
    let mut source = if has_valid_skin { "local" } else { "none" };
    let mut note: Option<String> = None;
    if is_authlib && !has_valid_skin {
        match acc.authlib_server.as_deref().filter(|s| !s.is_empty()) {
            None => {
                note = Some("账号缺少认证服务器地址，无法从皮肤站获取".into());
            }
            Some(server) => {
                let client = meta::http_client();
                // 先诊断（区分「站点不可达」与「账号未上传」），再同步落盘。
                match auth::authlib::fetch_profile_textures(&client, server, &acc.uuid).await {
                    Err(e) => {
                        note = Some(format!("皮肤站访问失败：{e:.160}"));
                    }
                    Ok(None) => {
                        note = Some("皮肤站上该账号未上传皮肤（公开 profile 无纹理）".into());
                    }
                    Ok(Some(_)) => match auth::authlib::sync_account_skin(&client, &acc).await {
                        Some(updated) => {
                            acc = updated;
                            source = "server";
                            // 落盘回写（与启动链 sync 同通道）：下次进页秒开。
                            let mut st2 = auth::load_store().map_err(|e| e.to_string())?;
                            if let Some(slot) = st2.accounts.iter_mut().find(|a| a.uuid == uuid) {
                                *slot = acc.clone();
                            }
                            let _ = auth::save_store(&st2);
                        }
                        None => {
                            note = Some("皮肤纹理已取到，但皮肤/披风下载或落盘失败".into());
                        }
                    },
                }
            }
        }
    }
    // 披风：与皮肤互不依赖（可只有披风），读 cape_path 落盘文件转 data URL。
    let cape_url = acc
        .cape_path
        .as_ref()
        .and_then(|p| std::fs::read(p).ok())
        .map(|bytes| {
            let b64s = base64::engine::general_purpose::STANDARD.encode(&bytes);
            format!("data:image/png;base64,{b64s}")
        });
    let Some(spec) = acc.skin.clone() else {
        return Ok(json!({
            "model": null, "dataUrl": null, "capeUrl": cape_url,
            "source": source, "note": note,
        }));
    };
    match std::fs::read(&spec.path) {
        Ok(bytes) => {
            let b64s = base64::engine::general_purpose::STANDARD.encode(&bytes);
            Ok(json!({
                "model": spec.model,
                "dataUrl": format!("data:image/png;base64,{b64s}"),
                "capeUrl": cape_url,
                "source": source,
                "note": note,
            }))
        }
        // 皮肤文件丢失时不整体失败：模型回 null，披风仍可预览。
        Err(_) => Ok(json!({
            "model": null, "dataUrl": null, "capeUrl": cape_url,
            "source": source, "note": note,
        })),
    }
}

// ---- v0.2.52 账号披风（与皮肤同走本机 Yggdrasil CAPE 通道，见 quartz_core::skin） ----

/// 上传/更新账号披风（bytes = PNG 原始字节；落 <game_root>/skins/<uuid>-cape.png）。
#[tauri::command]
pub(crate) fn set_account_cape(uuid: String, bytes: Vec<u8>) -> Result<(), String> {
    let path = quartz_core::skin::save_cape(&uuid, &bytes).map_err(|e| e.to_string())?;
    let mut store = auth::load_store().map_err(|e| e.to_string())?;
    let acc = store
        .accounts
        .iter_mut()
        .find(|a| a.uuid == uuid)
        .ok_or_else(|| "账号不存在".to_string())?;
    acc.cape_path = Some(path.to_string_lossy().into_owned());
    auth::save_store(&store).map_err(|e| e.to_string())?;
    Ok(())
}

/// 清除账号披风（删除 PNG + 摘掉 cape_path；与 clear_account_skin 同构）。
#[tauri::command]
pub(crate) fn clear_account_cape(uuid: String) -> Result<(), String> {
    quartz_core::skin::remove_cape(&uuid);
    let mut store = auth::load_store().map_err(|e| e.to_string())?;
    if let Some(acc) = store.accounts.iter_mut().find(|a| a.uuid == uuid) {
        acc.cape_path = None;
    }
    auth::save_store(&store).map_err(|e| e.to_string())?;
    Ok(())
}

// ---- v0.2.42 设置项：下载线程数 / 版本隔离 ----

#[tauri::command]
pub(crate) fn save_download_threads(threads: u32) -> Result<(), String> {
    // v0.2.66：手动档上限 64 -> 1024（与主流启动器数百并发同量级）。
    let mut s = settings::load();
    s.download_threads = Some(threads.clamp(0, 1024));
    settings::save(&s).map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) fn save_version_isolation(on: bool) -> Result<(), String> {
    let mut s = settings::load();
    s.version_isolation = Some(on);
    settings::save(&s).map_err(|e| e.to_string())
}

/// 查询指定版本的单版本三态隔离配置与实际生效状态（兼容 HMCL / ZL2 / PCL2）。
#[tauri::command]
pub(crate) fn get_version_isolation_cmd(version_id: String) -> Result<serde_json::Value, String> {
    let global_iso = settings::load().version_isolation.unwrap_or(false);
    let mode = paths::read_version_isolation_mode(&version_id);
    let detected = paths::detect_external_isolation(&paths::version_dir(&version_id));
    let effective = paths::effective_version_isolation(&version_id, global_iso);
    Ok(json!({
        "versionId": version_id,
        "mode": mode.as_str(),
        "effective": effective,
        "detectedExternal": detected,
        "gameDir": paths::resolve_game_dir(Some(&version_id), global_iso).to_string_lossy(),
    }))
}

/// 设置指定版本的单版本三态隔离模式（"global" | "on" | "off"），持久化到 `versions/<v>/quartz_version.json`。
#[tauri::command]
pub(crate) fn set_version_isolation_cmd(version_id: String, mode: String) -> Result<serde_json::Value, String> {
    let parsed = paths::VersionIsolationMode::parse(&mode)
        .ok_or_else(|| format!("不支持的隔离模式：{mode}（仅支持 global / on / off）"))?;
    paths::write_version_isolation_mode(&version_id, parsed).map_err(|e| e.to_string())?;
    get_version_isolation_cmd(version_id)
}

#[tauri::command]
pub(crate) fn save_skip_integrity_check(on: bool) -> Result<(), String> {
    settings::set_skip_integrity_check(on)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) fn save_game_lang_sync(mode: String) -> Result<(), String> {
    settings::set_game_lang_sync(&mode)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) fn save_telemetry_enabled(on: bool) -> Result<(), String> {
    settings::set_telemetry_enabled(on)
        .map(|_| {
            if !on {
                quartz_core::telemetry::purge_queue();
            }
        })
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn telemetry_bootstrap_cmd(
    ui_lang: Option<String>,
    system_lang: Option<String>,
) -> bool {
    quartz_core::telemetry::bootstrap_session(ui_lang, system_lang).await
}

/// 将当前超分与帧生成配置同步到进程环境变量（及 iOS MetalFX 代理层）。
pub(crate) fn apply_upscale_env_current_process() {
    let cfg = settings::effective_upscale();
    let envs = cfg.to_env_vars(std::env::consts::OS);
    for (k, v) in &envs {
        std::env::set_var(k, v);
    }
    #[cfg(target_os = "ios")]
    {
        extern "C" {
            fn quartz_ios_configure_upscale(
                backend: *const std::os::raw::c_char,
                render_scale: f32,
                sharpness: f32,
                frame_gen: std::os::raw::c_int,
                frame_gen_min_fps: std::os::raw::c_int,
            );
        }
        let resolved = cfg.resolve_backend("ios");
        let backend_str = match resolved {
            quartz_core::upscale::UpscaleBackend::MetalFx => "metalfx",
            quartz_core::upscale::UpscaleBackend::Fsr31 => "fsr31",
            quartz_core::upscale::UpscaleBackend::Auto => "auto",
            quartz_core::upscale::UpscaleBackend::Off => "off",
        };
        if let Ok(c_backend) = std::ffi::CString::new(backend_str) {
            unsafe {
                quartz_ios_configure_upscale(
                    c_backend.as_ptr(),
                    cfg.effective_render_scale(),
                    cfg.sharpness.clamp(0.0, 1.0),
                    if cfg.frame_gen { 1 } else { 0 },
                    cfg.frame_gen_min_fps.clamp(15, 120) as std::os::raw::c_int,
                );
            }
        }
    }
}

#[tauri::command]
pub(crate) fn save_upscale_settings(
    upscale: quartz_core::upscale::UpscaleConfig,
) -> Result<quartz_core::upscale::UpscaleConfig, String> {
    settings::set_upscale(upscale).map_err(|e| e.to_string())?;
    apply_upscale_env_current_process();
    Ok(settings::effective_upscale())
}

/// v0.2.42 模组图标代理：后端拉取图片字节（跟随重定向 + 8s 超时 + UA），
/// 返回 data URL —— WebView 直连 forgecdn/Cloudflare 不稳（用户实测「图片异常」），
/// 后端 reqwest 走与下载一致的候选/重试策略更可靠。
#[tauri::command]
pub(crate) async fn proxy_icon(url: String) -> Result<Option<String>, String> {
    // v0.2.43：放宽为任意 http(s) 图源，限 2MB；新增有界内存缓存（最多 128 条、
    // 单条 ≤ 512KB）与 HTTP 2xx 校验，避免列表回滚重复拉图及 404 HTML 伪装成损坏图片。
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Ok(None);
    }
    static ICON_CACHE: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, String>>> =
        std::sync::OnceLock::new();
    let cache = ICON_CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(hit) = guard.get(&url) {
            return Ok(Some(hit.clone()));
        }
    }
    let client = meta::http_client();
    match client
        .get(&url)
        .timeout(std::time::Duration::from_secs(15))
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => {
            // v0.2.43：透传 Content-Type（此前固定 image/png，jpg/webp 图标会花）。
            let mime = resp
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .map(|s| s.split(';').next().unwrap_or("").trim().to_string())
                .filter(|s| s.starts_with("image/"));
            if let Ok(bytes) = resp.bytes().await {
                if !bytes.is_empty() && bytes.len() < 2 * 1024 * 1024 {
                    let b64s = base64::engine::general_purpose::STANDARD.encode(&bytes);
                    let mime = mime.unwrap_or_else(|| "image/png".into());
                    let data_url = format!("data:{mime};base64,{b64s}");
                    if bytes.len() <= 512 * 1024 {
                        if let Ok(mut guard) = cache.lock() {
                            if guard.len() >= 128 {
                                guard.clear();
                            }
                            guard.insert(url, data_url.clone());
                        }
                    }
                    return Ok(Some(data_url));
                }
            }
            Ok(None)
        }
        _ => Ok(None),
    }
}

/// 新建实例（不触发下载；首次启动按需安装版本与 loader）。
#[tauri::command]
pub(crate) fn create_instance_cmd(
    name: String,
    mc_version: String,
    loader: Option<String>,
    loader_version: Option<String>,
) -> Result<serde_json::Value, String> {
    let spec = match (&loader, &loader_version) {
        (Some(l), Some(v)) => Some(parse_loader_spec(l, v)?),
        (Some(_), None) => return Err("指定了 loader 但缺少 loader 版本".to_string()),
        _ => None,
    };
    // java 主版本：优先 loader 要求，其次基版本（安装时由版本 JSON 决定）
    let java_major = spec
        .as_ref()
        .map(|_| modkit::loader_requires_jvm_major(loader.as_ref().unwrap(), &mc_version))
        .unwrap_or_else(|| modkit::loader_requires_jvm_major("", &mc_version));
    let input = instance::CreateInstance {
        id: format!("{}-{}", mc_version.replace('.', "_"), chrono_like_id()),
        name: name.trim().to_string(),
        mc_version: mc_version.clone(),
        loader: spec,
        java_major,
        memory_mb: 0,
    };
    let inst = instances_store().create(input).map_err(|e| e.to_string())?;
    settings::save(&settings::Settings {
        selected_instance: Some(inst.id.clone()),
        ..settings::load()
    })
    .map_err(|e| e.to_string())?;
    Ok(json!({ "id": inst.id, "name": inst.name }))
}

pub(crate) fn chrono_like_id() -> String {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("{n:x}")
}

/// 删除实例（含实例目录与不再被其他实例引用的 versions/<id> 目录，避免下次刷新时被自动重新导入）。
#[tauri::command]
pub(crate) fn delete_instance_cmd(id: String) -> Result<bool, String> {
    let store = instances_store();
    let target = store.get(&id).map_err(|e| e.to_string())?;
    let loader_vid = target.as_ref().and_then(|inst| {
        inst.loader
            .as_ref()
            .and_then(|l| find_installed_loader_version(&inst.mc_version, l))
    });
    // P0 保护：仅先移除索引登记，物理目录必须经过下方 protected 引用检查后才允许删除
    let ok = store.delete_record_only(&id).map_err(|e| e.to_string())?;

    // 收集仍存活实例所依赖的所有版本目录（自身 id、mc_version、加载器版本及 inheritsFrom 基版本），
    // 仅删除无任何剩余实例引用的 versions/<cand> 目录。
    let remaining = store.load().unwrap_or_default();
    let mut protected: std::collections::HashSet<String> = std::collections::HashSet::new();
    for other in &remaining {
        protected.insert(other.id.clone());
        protected.insert(other.mc_version.clone());
        if let Some(l) = &other.loader {
            if let Some(vid) = find_installed_loader_version(&other.mc_version, l) {
                protected.insert(vid.clone());
                if let Ok(resolved) = meta::resolve_version_chain(&vid) {
                    protected.insert(resolved.base_id);
                    protected.insert(resolved.jar_version);
                }
            }
        }
        if let Ok(resolved) = meta::resolve_version_chain(&other.id) {
            protected.insert(resolved.base_id);
            protected.insert(resolved.jar_version);
        }
    }

    let mut candidates = Vec::new();
    candidates.push(id.clone());
    if let Some(vid) = loader_vid {
        if !candidates.contains(&vid) {
            candidates.push(vid);
        }
    }
    let vdir = paths::versions_dir();
    let mut kept_protected: Vec<String> = Vec::new();
    for cand in candidates {
        if cand.is_empty()
            || cand.contains('/')
            || cand.contains('\\')
            || cand.contains("..")
        {
            continue;
        }
        if protected.contains(&cand) {
            kept_protected.push(cand);
            continue;
        }
        let target_vdir = vdir.join(&cand);
        if target_vdir.is_dir() {
            let _ = std::fs::remove_dir_all(&target_vdir);
        }
    }

    let mut s = settings::load();
    let mut dirty = false;
    if s.selected_instance.as_deref() == Some(id.as_str()) {
        s.selected_instance = None;
        dirty = true;
    }
    for kept in kept_protected {
        if !s.dismissed_versions.contains(&kept) {
            s.dismissed_versions.push(kept);
            dirty = true;
        }
    }
    if dirty {
        settings::save(&s).map_err(|e| e.to_string())?;
    }
    Ok(ok)
}

/// 选中实例（None = 回到全局 .minecraft）。
#[tauri::command]
pub(crate) fn select_instance(id: Option<String>) -> Result<(), String> {
    if let Some(i) = &id {
        let _ = instances_store()
            .get(i)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("实例不存在：{i}"))?;
    }
    settings::save(&settings::Settings {
        selected_instance: id,
        ..settings::load()
    })
    .map_err(|e| e.to_string())
}

/// 修改实例内存分配（0 = 跟随全局设置，512–8192 = 独立覆盖）。
#[tauri::command]
pub(crate) fn set_instance_memory(id: String, memory_mb: u32) -> Result<(), String> {
    if memory_mb != 0 && !(512..=8192).contains(&memory_mb) {
        return Err("实例内存应为 0（跟随全局）或 512–8192 MB".into());
    }
    instances_store()
        .update(&id, |i| i.memory_mb = memory_mb)
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// 修改实例渲染器（None = 自动）。
#[tauri::command]
pub(crate) fn set_instance_renderer(id: String, renderer: Option<String>) -> Result<(), String> {
    instances_store()
        .update(&id, |i| i.renderer = renderer)
        .map_err(|e| e.to_string())?;
    Ok(())
}

// ---- 微软账号（设备码） ----

/// 微软设备码登录：后台轮询直到成功/失败。
/// 事件：`ms://prompt`（DeviceCodeResp，展示 user_code + verification_uri）、
/// `ms://result`（{ ok, account?, error? }）。
/// client_id 必须在设置页配置项目自有 Azure Public Client ID。
/// 在系统浏览器中打开外部链接（微软登录验证页等，iOS 走 UIApplication openURL 直拉 Safari）。
#[tauri::command]
pub(crate) fn open_external_url(url: String) -> Result<(), String> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return Err("仅支持打开 http/https 链接".to_string());
    }
    #[cfg(target_os = "ios")]
    {
        extern "C" {
            fn quartz_ios_open_url(url: *const std::ffi::c_char) -> std::ffi::c_int;
        }
        let c_url = std::ffi::CString::new(trimmed).map_err(|_| "URL 含非法字符".to_string())?;
        let rc = unsafe { quartz_ios_open_url(c_url.as_ptr()) };
        if rc == 1 {
            return Ok(());
        }
        return Err("系统浏览器拉起失败".to_string());
    }
    #[cfg(target_os = "android")]
    {
        let status = std::process::Command::new("am")
            .args(["start", "-a", "android.intent.action.VIEW", "-d", trimmed])
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() {
            return Ok(());
        }
        return Err("Android 浏览器拉起失败".to_string());
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(trimmed)
            .spawn()
            .map_err(|e| e.to_string())?;
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(trimmed)
            .spawn()
            .map_err(|e| e.to_string())?;
        return Ok(());
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", trimmed])
            .spawn()
            .map_err(|e| e.to_string())?;
        return Ok(());
    }
}

#[tauri::command]
pub(crate) fn ms_login(app: AppHandle) -> Result<(), String> {
    let client_id =
        auth::microsoft::resolve_client_id(settings::load().azure_client_id.as_deref());
    // v0.2.66：登录开始事件。
    quartz_core::eventlog::event("AUTH", "微软登录开始（设备码流程）");
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let client = meta::http_client();
        let result = async {
            let dc = auth::microsoft::device_code_request(&client, &client_id)
                .await
                .map_err(|e| format!("设备码申请失败：{e}"))?;
            let _ = app.emit(
                "ms://prompt",
                json!({
                    "userCode": dc.user_code,
                    "verificationUri": dc.verification_uri,
                    "message": dc.message,
                    "expiresIn": dc.expires_in,
                    "interval": dc.interval,
                }),
            );
            // 按 interval 轮询（与 device_code_login 内部一致的语义，但事件化）
            let mut interval = dc.interval.max(1);
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(interval)).await;
                match auth::microsoft::poll_token(&client, &client_id, &dc.device_code)
                    .await
                    .map_err(|e| e.to_string())?
                {
                    auth::microsoft::TokenOutcome::Success(msa) => {
                        let xbl = auth::microsoft::xbl_user_token_for_client(&client, &msa.access_token, &client_id)
                            .await
                            .map_err(|e| format!("XBL 认证失败：{e}"))?;
                        let xsts = auth::microsoft::xsts_authorize(&client, &xbl.token)
                            .await
                            .map_err(|e| format!("XSTS 认证失败：{e}"))?;
                        let uhs = xsts
                            .display_claims
                            .xui
                            .first()
                            .map(|c| c.uhs.clone())
                            .ok_or("XSTS 响应缺少 uhs")?;
                        let mc = auth::microsoft::mc_login(&client, &uhs, &xsts.token)
                            .await
                            .map_err(|e| format!("Minecraft 会话获取失败：{e}"))?;
                        let prof = auth::microsoft::profile(&client, &mc.access_token)
                            .await
                            .map_err(|e| format!("档案获取失败：{e}"))?;
                        let account = auth::add_account(auth::Account {
                            kind: auth::AccountKind::Microsoft,
                            username: prof.name,
                            uuid: auth::microsoft::dashed_uuid(&prof.id),
                            access_token: mc.access_token,
                            refresh_token: msa.refresh_token,
                            user_type: Some("msa".into()),
                            authlib_server: None,
                            skin: None,
                            cape_path: None,
                        })
                        .map_err(|e| e.to_string())?;
                        break Ok(account);
                    }
                    auth::microsoft::TokenOutcome::Pending { interval: i } => {
                        interval = i;
                        continue;
                    }
                    auth::microsoft::TokenOutcome::Failed { error } => {
                        break Err(format!("MSA 授权失败：{error}"));
                    }
                }
            }
        }
        .await;
        // v0.2.66：微软登录成败入事件日志。
        match &result {
            Ok(account) => {
                quartz_core::eventlog::event(
                    "AUTH",
                    &format!("微软登录成功：{}（设备码流程）", account.username),
                );
            }
            Err(e) => {
                quartz_core::eventlog::error("AUTH", &format!("微软登录失败：{e}"));
            }
        }
        let payload = match result {
            Ok(account) => {
                json!({ "ok": true, "account": account, "error": serde_json::Value::Null })
            }
            Err(e) => json!({ "ok": false, "account": serde_json::Value::Null, "error": e }),
        };
        let _ = app.emit("ms://result", &payload);
    });
    Ok(())
}

// ---- authlib-injector 外置登录 ----

/// v0.2.43：authlib 专用客户端 —— http_client 只有连接超时，弱网下登录
/// 请求可无限挂起且 UI 无任何反馈（用户实测「完全使用不了」的一环）。
/// 总超时 30s 保证任何失败都变成可见的报错。
pub(crate) fn auth_client() -> reqwest::Client {
    static SHARED_AUTH_CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    SHARED_AUTH_CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .user_agent("Quartz/0.1.0 (Rust Minecraft Launcher)")
                .connect_timeout(std::time::Duration::from_secs(10))
                .timeout(std::time::Duration::from_secs(30))
                .pool_idle_timeout(std::time::Duration::from_secs(60))
                .tcp_nodelay(true)
                .build()
                .expect("failed to build auth client")
        })
        .clone()
}

/// v0.2.43：外置登录角色列表（两步式第一步）—— authenticate 拿
/// availableProfiles 给 UI 出角色选择器，用户选定后再调 authlib_login
/// (profile=…)。此前多角色账号只会报错列名字，UI 无处可选。
#[derive(serde::Serialize)]
pub struct AuthlibProfile {
    pub id: String,
    pub name: String,
}

#[tauri::command]
pub(crate) async fn authlib_profiles(
    server: String,
    username: String,
    password: String,
) -> Result<Vec<AuthlibProfile>, String> {
    let client = auth_client();
    let list = auth::authlib::available_profiles(&client, &server, &username, &password)
        .await
        .map_err(|e| format!("获取角色列表失败：{e}"))?;
    Ok(list
        .into_iter()
        .map(|p| AuthlibProfile {
            id: p.id,
            name: p.name,
        })
        .collect())
}

/// v0.2.43：外置登录服务器探测 —— 用户高频只填根域名（如 littleskin.cn），
/// 此前必须手填完整 API 根（https://littleskin.cn/api/yggdrasil）否则 404
/// 且报错被前端 bug 静默。探测顺序：原样 → 补 https:// → 追加 /api/yggdrasil，
/// 命中 Yggdrasil 元数据（meta/skinDomains）即返回规范化 API 根 + 站点名。
#[tauri::command]
pub(crate) async fn authlib_detect_server(input: String) -> Result<serde_json::Value, String> {
    let mut base = input.trim().trim_end_matches('/').to_string();
    if base.is_empty() {
        return Err("服务器地址不能为空".into());
    }
    if !base.starts_with("http://") && !base.starts_with("https://") {
        base = format!("https://{base}");
    }
    let client = auth_client();
    let candidates: Vec<String> = if base.ends_with("/api/yggdrasil") {
        vec![base.clone()]
    } else {
        vec![base.clone(), format!("{base}/api/yggdrasil")]
    };
    for url in &candidates {
        let Ok(resp) = client
            .get(url)
            .timeout(std::time::Duration::from_secs(12))
            .send()
            .await
        else {
            continue;
        };
        let Ok(text) = resp.text().await else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
            continue;
        };
        if v.get("meta").is_some() || v.get("skinDomains").is_some() {
            let name = v["meta"]["serverName"]
                .as_str()
                .or_else(|| v["meta"]["hint"].as_str())
                .unwrap_or("")
                .to_string();
            return Ok(json!({
                "server": url.trim_end_matches('/'),
                "name": name,
            }));
        }
    }
    Err(format!(
        "未能识别为 authlib-injector 认证服务器（已试 {} 个候选地址）：{base}",
        candidates.len()
    ))
}

/// authlib 外置登录（Yggdrasil 协议）：成功后写入 accounts.json 并选中。
/// v0.2.38：多角色账号支持 —— `profile` 可选角色名，按名在
/// availableProfiles 里选（不填沿用 selectedProfile/单档案自动选）。
#[tauri::command]
pub(crate) async fn authlib_login(
    server: String,
    username: String,
    password: String,
    profile: Option<String>,
) -> Result<auth::Account, String> {
    // v0.2.66：外置登录事件（密码不落盘）。
    quartz_core::eventlog::event(
        "AUTH",
        &format!("外置登录开始：{server}（用户 {username}）"),
    );
    let client = auth_client();
    let account = auth::authlib::login(&client, &server, &username, &password, profile.as_deref())
        .await
        .map_err(|e| {
            quartz_core::eventlog::error("AUTH", &format!("外置登录失败：{server} —— {e}"));
            format!("外置登录失败：{e}")
        })?;
    // 登录成功后尽力同步皮肤站皮肤与披风（失败不阻塞登录）
    let account = auth::authlib::sync_account_skin(&client, &account)
        .await
        .unwrap_or(account);
    // injector jar 未就绪只警告不阻塞（v0.2.38 起 launch_game 启动前自动补下）
    auth::add_account(account.clone()).map_err(|e| e.to_string())?;
    quartz_core::eventlog::event(
        "AUTH",
        &format!("外置登录成功：{} @ {server}", account.username),
    );
    Ok(account)
}

/// authlib-injector agent 安装状态。
#[tauri::command]
pub(crate) fn authlib_status() -> serde_json::Value {
    json!({
        "installed": auth::authlib::injector_jar().exists(),
        "version": auth::authlib::installed_version(),
    })
}

/// 下载 authlib-injector agent jar（后台；`authlib://progress` 上报）。
#[tauri::command]
pub(crate) async fn download_authlib(app: AppHandle) -> Result<(), String> {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let client = meta::http_client();
        let result = auth::authlib::download_injector(&client).await;
        let payload = match &result {
            Ok(v) => json!({ "done": true, "version": v, "error": serde_json::Value::Null }),
            Err(e) => {
                json!({ "done": false, "version": serde_json::Value::Null, "error": e.to_string() })
            }
        };
        let _ = app.emit("authlib://progress", &payload);
    });
    Ok(())
}

// ---- v0.2.58 Horizon 26.3 Rust 原生 MC（非 Java 引擎，见 quartz_core::horizon） ----

/// Horizon 安装状态（透传 quartz_core::horizon::status）。
#[tauri::command]
pub(crate) fn horizon_status() -> serde_json::Value {
    let st = quartz_core::horizon::status();
    json!({
        "installed": st.installed,
        "version": st.version,
        "bootReady": st.boot_ready,
        "wasmReady": st.wasm_ready,
    })
}

// v0.2.80+：horizon_download 已下线（遵守 Mojang EULA，不再分发第三方提取资产）。

// v0.2.59：horizon_open（WebView 全屏窗口方案）已拆除 —— 原生引擎经
// rustmc_bridge::rustmc_launch 启动（Android NativeActivity / iOS CAMetalLayer）。

// ---- v0.2.63 Sunrise 26.3 完整集成（自动下载 + 自动修补，见 quartz_core::sunrise） ----
// Sunrise = MC Java 26.3 完整 Rust 重写（submodule vendor 于 third_party/sunrise）。
// 管线：ensure_store（官方 piston-meta 下载，sha1 钉住）→ sunrise-prepare
// （官方 CLI 协议修补）→ sunrise-game（Launch API v0.1.1 启动）。

/// Sunrise 安装/修补状态（透传 quartz_core::sunrise::status）。
/// 导入桌面/CI 修补产物（固定落位 `<game_root>/sunrise/import/`，或传入
/// 自定义源路径）：递归并入 `.local/sunrise-client/26.3`，已存在的文件跳过。
#[tauri::command]
pub(crate) async fn sunrise_import_prepared(source: Option<String>) -> Result<serde_json::Value, String> {
    let dir = source
        .map(std::path::PathBuf::from)
        .unwrap_or_else(quartz_core::sunrise::import_dir);
    if !dir.is_dir() {
        return Err(format!(
            "导入目录不存在：{}（把桌面端 sunrise/.local/sunrise-client/ 目录经文件 App 或 adb 同步到设备该路径）",
            dir.display()
        ));
    }
    let report = quartz_core::sunrise::import_prepared(&dir)?;
    Ok(serde_json::json!({
        "source": report.source,
        "dest": report.dest,
        "files_copied": report.files_copied,
        "files_skipped": report.files_skipped,
        "stamp_present": report.stamp_present,
    }))
}

#[tauri::command]
pub(crate) fn sunrise_status() -> serde_json::Value {
    match serde_json::to_value(quartz_core::sunrise::status()) {
        Ok(v) => v,
        Err(_) => json!({}),
    }
}

/// needs 探测（sunrise-prepare needs --json）：修补前预告 server jar / JDK 缺口。
#[tauri::command]
pub(crate) async fn sunrise_needs() -> Result<serde_json::Value, String> {
    let opts = quartz_core::sunrise::PrepareOptions::default();
    let n = quartz_core::sunrise::probe_needs(&opts)
        .await
        .map_err(|e| e.to_string())?;
    Ok(json!({ "serverJar": n.server_jar, "jdk": n.jdk }))
}

/// Sunrise 官方源自动下载：版本 JSON → client/server jar → 资产索引 →
/// 全部对象（含 ~380MB 音效）→ libraries（官方布局 store）。
/// 进度：`sunrise://progress`（stage/current/total/file/done/error，与
/// horizon://progress 同构；current=已完成任务数，total=0 表示不定总量）。
#[tauri::command]
pub(crate) async fn sunrise_download(
    app: AppHandle,
    state: State<'_, AppState>,
    with_server: Option<bool>,
) -> Result<(), String> {
    {
        let mut busy = state.downloading.lock().map_err(|_| "内部状态锁异常")?;
        if *busy {
            return Err("已有下载任务正在进行，请等待完成后再试".to_string());
        }
        *busy = true;
    }
    check_download_floor(&paths::game_root()).map_err(|e| {
        if let Ok(mut busy) = state.downloading.lock() {
            *busy = false;
        }
        e.to_string()
    })?;
    let busy = state.downloading.clone();
    let app2 = app.clone();
    tauri::async_runtime::spawn(async move {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<quartz_core::download::ProgressEvent>(256);
        let fwd_app = app2.clone();
        let forwarder = tokio::spawn(async move {
            let mut done: u64 = 0;
            let mut last_emit = std::time::Instant::now() - std::time::Duration::from_secs(1);
            while let Some(ev) = rx.recv().await {
                match &ev {
                    quartz_core::download::ProgressEvent::TaskFailed { label, error } => {
                        let _ = fwd_app.emit(
                            "sunrise://progress",
                            &json!({
                                "stage": "任务失败（可重试）",
                                "current": done,
                                "total": 0,
                                "file": label,
                                "bytes": 0,
                                "done": false,
                                "error": error,
                            }),
                        );
                        last_emit = std::time::Instant::now();
                    }
                    quartz_core::download::ProgressEvent::TaskDone { label, bytes } => {
                        done += 1;
                        let now = std::time::Instant::now();
                        if now.duration_since(last_emit) >= std::time::Duration::from_millis(100) {
                            last_emit = now;
                            let _ = fwd_app.emit(
                                "sunrise://progress",
                                &json!({
                                    "stage": "下载完成",
                                    "current": done,
                                    "total": 0,
                                    "file": label,
                                    "bytes": bytes,
                                    "done": false,
                                    "error": serde_json::Value::Null,
                                }),
                            );
                        }
                    }
                    quartz_core::download::ProgressEvent::TaskSkipped { label } => {
                        done += 1;
                        let now = std::time::Instant::now();
                        if now.duration_since(last_emit) >= std::time::Duration::from_millis(100) {
                            last_emit = now;
                            let _ = fwd_app.emit(
                                "sunrise://progress",
                                &json!({
                                    "stage": "已就绪（跳过）",
                                    "current": done,
                                    "total": 0,
                                    "file": label,
                                    "bytes": 0,
                                    "done": false,
                                    "error": serde_json::Value::Null,
                                }),
                            );
                        }
                    }
                    quartz_core::download::ProgressEvent::TaskStart { label } => {
                        let now = std::time::Instant::now();
                        if now.duration_since(last_emit) >= std::time::Duration::from_millis(100) {
                            last_emit = now;
                            let _ = fwd_app.emit(
                                "sunrise://progress",
                                &json!({
                                    "stage": "下载中",
                                    "current": done,
                                    "total": 0,
                                    "file": label,
                                    "bytes": 0,
                                    "done": false,
                                    "error": serde_json::Value::Null,
                                }),
                            );
                        }
                    }
                }
            }
        });
        let client = meta::http_client();
        // v0.2.66：并发走 settings 生效档（自动数百量级），不再钉死 8。
        let result = quartz_core::sunrise::ensure_store(
            &client,
            with_server.unwrap_or(true),
            quartz_core::settings::effective_download_concurrency(),
            tx,
        )
        .await;
        // tx 已随 ensure_store 返回而释放：先等转发器排干剩余事件，再发终态。
        let _ = forwarder.await;
        let payload = match &result {
            Ok(_) => {
                // 终态以真实目录状态为准（status() 轻量探测）。
                let st = quartz_core::sunrise::status();
                let missing = st.assets_total.saturating_sub(st.assets_ready);
                // v0.2.66：缺哪些资产直接点名（此前只报数量，用户无法定位）；
                // 每个失败任务的完整错误已在事件日志（DL 行）与 UI 失败事件里。
                let names = st.missing_examples.join("、");
                let stage = if missing > 0 {
                    if names.is_empty() {
                        format!("下载完成（缺 {missing} 项资产，可重跑续传）")
                    } else {
                        format!("下载完成（缺 {missing} 项资产：{names}…，可重跑续传）")
                    }
                } else {
                    "下载完成".to_string()
                };
                if missing > 0 {
                    quartz_core::eventlog::warn(
                        "DL",
                        &format!(
                            "sunrise store 下载完成但缺 {missing}/{total} 项资产（例：{names}）—— 重跑下载续传",
                            total = st.assets_total
                        ),
                    );
                }
                json!({
                    "stage": stage,
                    "current": st.assets_ready,
                    "total": st.assets_total,
                    "file": "",
                    "bytes": 0,
                    "done": true,
                    "error": serde_json::Value::Null,
                })
            }
            Err(e) => json!({
                "stage": "下载失败",
                "current": 0, "total": 0, "file": "", "bytes": 0,
                "done": false,
                "error": e.to_string(),
            }),
        };
        let _ = app2.emit("sunrise://progress", &payload);
        drop(result);
        if let Ok(mut busy) = busy.lock() {
            *busy = false;
        }
    });
    Ok(())
}

/// 自动修补（驱动 sunrise-prepare 官方协议：needs → prepare → sounds →
/// extras → data-file → check）。日志：`sunrise://log` {line}；
/// 结果：`sunrise://progress`（done=true 时携带 report）。
/// v0.2.66 一键化：缺 JDK 自动补装（Android=Termux openjdk-25 deb，
/// 桌面=Mojang java-runtime-epsilon）——「②′ 补装 JDK」不再是前置手工步骤。
#[tauri::command]
pub(crate) async fn sunrise_prepare_run(app: AppHandle, complete: Option<bool>) -> Result<(), String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn(async move {
        match run_prepare_with_auto_jdk(&app2, complete.unwrap_or(true)).await {
            Ok(r) => {
                let ok = r.failed_step.is_none() && r.prepared;
                let _ = app2.emit(
                    "sunrise://progress",
                    &json!({
                        "stage": if ok { "修补完成" } else { "修补未完成" },
                        "current": 0, "total": 0, "file": "", "bytes": 0,
                        "done": ok,
                        "error": r.error.clone(),
                        "report": serde_json::to_value(&r).unwrap_or(serde_json::Value::Null),
                    }),
                );
            }
            Err(e) => {
                let _ = app2.emit(
                    "sunrise://progress",
                    &json!({
                        "stage": "修补失败", "current": 0, "total": 0, "file": "", "bytes": 0,
                        "done": false, "error": e,
                    }),
                );
            }
        }
    });
    Ok(())
}

/// 自动安装 exporter 用的 JDK 25（java-runtime-epsilon）。
/// 桌面/CI：Mojang 官方源；Android：Termux openjdk-25 deb（bionic aarch64，
/// 含 javac，targetSdk 28 放行 exec —— 2026-12-07 用户裁定 termux 方案）；
/// iOS：沙盒禁 exec，明确报错走 CI 预修补导入。
#[tauri::command]
pub(crate) async fn sunrise_java_install(app: AppHandle) -> Result<(), String> {
    let (tx, mut rx) = tokio::sync::mpsc::channel::<quartz_core::download::ProgressEvent>(256);
    let app2 = app.clone();
    let fwd = tokio::spawn(async move {
        while let Some(ev) = rx.recv().await {
            let (stage, file) = match &ev {
                quartz_core::download::ProgressEvent::TaskStart { label } => {
                    ("JDK 下载中", label.clone())
                }
                quartz_core::download::ProgressEvent::TaskDone { label, .. } => {
                    ("JDK 完成", label.clone())
                }
                quartz_core::download::ProgressEvent::TaskSkipped { label } => {
                    ("JDK 已就绪", label.clone())
                }
                quartz_core::download::ProgressEvent::TaskFailed { label, error } => {
                    let _ = app2.emit(
                        "sunrise://progress",
                        &json!({ "stage": "JDK 失败", "current": 0, "total": 0,
                                 "file": label, "bytes": 0, "done": false, "error": error }),
                    );
                    continue;
                }
            };
            let _ = app2.emit(
                "sunrise://progress",
                &json!({ "stage": stage, "current": 0, "total": 0,
                         "file": file, "bytes": 0, "done": false, "error": serde_json::Value::Null }),
            );
        }
    });
    let client = meta::http_client();
    let result = quartz_core::sunrise::ensure_java_runtime(&client, tx).await;
    let _ = fwd.await;
    result.map(|_| ()).map_err(|e| e.to_string())
}

pub(crate) fn emit_sunrise_byte_progress(
    app: &AppHandle,
    last_emit: &mut std::time::Instant,
    stage_prefix: &str,
    file: &str,
    downloaded: u64,
    total: Option<u64>,
) {
    let finished = total.map(|t| t > 0 && downloaded >= t).unwrap_or(false);
    if !finished && downloaded > 0 && last_emit.elapsed() < std::time::Duration::from_millis(120) {
        return;
    }
    *last_emit = std::time::Instant::now();
    let dl_mb = downloaded as f64 / (1024.0 * 1024.0);
    let stage = match total {
        Some(t) if t > 0 => {
            let tot_mb = t as f64 / (1024.0 * 1024.0);
            let pct = ((downloaded as f64 / t as f64) * 100.0).min(100.0).round() as u64;
            format!("{stage_prefix}（{dl_mb:.1} / {tot_mb:.1} MB · {pct}%）")
        }
        _ => format!("{stage_prefix}（{dl_mb:.1} MB）"),
    };
    let _ = app.emit(
        "sunrise://progress",
        &json!({
            "stage": stage,
            "current": downloaded,
            "total": total.unwrap_or(0),
            "file": file,
            "bytes": downloaded,
            "done": false,
            "error": serde_json::Value::Null,
        }),
    );
}

pub(crate) async fn run_ios_no_jit_prepare(app: &AppHandle) -> Result<(), String> {
    let _ = app.emit(
        "sunrise://progress",
        &json!({
            "stage": "下载 Rust 26.3 派生结构表（QZT1）…",
            "current": 0,
            "total": 0,
            "file": "sunrise-tables-26.3.qzt.xz",
            "bytes": 0,
            "done": false,
            "error": serde_json::Value::Null,
        }),
    );
    let client = meta::http_client();
    let mut last_emit = std::time::Instant::now() - std::time::Duration::from_secs(1);
    quartz_core::sunrise::ensure_tables_bundle_with_progress(&client, |done, total| {
        emit_sunrise_byte_progress(
            app,
            &mut last_emit,
            "下载 Rust 26.3 派生结构表",
            "sunrise-tables-26.3.qzt.xz",
            done,
            total,
        );
    })
    .await
    .map_err(|e| format!("派生表包下载失败：{e}"))?;
    let app_prog = app.clone();
    tokio::task::spawn_blocking(move || {
        quartz_core::sunrise::prepare_device_no_jit(|done, total| {
            let _ = app_prog.emit(
                "sunrise://progress",
                &json!({
                    "stage": format!("C++17 无 JIT 资源装配（{done}/{total}）"),
                    "current": done as u64,
                    "total": total as u64,
                    "file": "",
                    "bytes": 0,
                    "done": false,
                    "error": serde_json::Value::Null,
                }),
            );
        })
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("iOS 无 JIT 导出任务调度失败：{e}"))?
}

/// 设备端修补（sunrise_prepare_run 与一键完成的回退路线共用）：
/// iOS 明确引导 → 缺 JDK 自动补装（Android=Termux openjdk-25 deb；
/// 桌面=Mojang java-runtime-epsilon）→ 修补材料包就位 → 官方
/// sunrise-prepare 全流程。「② 自动修补」自此不再依赖手工「②′ 补装 JDK」。
pub(crate) async fn run_prepare_with_auto_jdk(
    app: &AppHandle,
    complete: bool,
) -> Result<quartz_core::sunrise::PrepareReport, String> {
    let emit = |stage: &str, error: Option<&str>, done: bool| {
        let _ = app.emit(
            "sunrise://progress",
            &json!({
                "stage": stage, "current": 0, "total": 0, "file": "", "bytes": 0,
                "done": done,
                "error": error.map(|e| serde_json::Value::String(e.to_owned()))
                              .unwrap_or(serde_json::Value::Null),
            }),
        );
    };
    if quartz_core::platform::host_os() == quartz_core::platform::HostOs::Ios {
        emit("iOS 无 JIT 本地导出中（28 张原版派生表）…", None, false);
        run_ios_no_jit_prepare(app).await?;
        let st = quartz_core::sunrise::status();
        return Ok(quartz_core::sunrise::PrepareReport {
            prepared: st.prepared,
            sounds_ok: true,
            extras_ok: true,
            data_file_ok: true,
            check_ok: st.prepared,
            failed_step: None,
            error: None,
            ..Default::default()
        });
    }
    // 缺 JDK 自动补装（Android=Termux deb，桌面=Mojang 官方运行时）
    if !quartz_core::sunrise::java_runtime_dir().is_dir() {
        emit("自动补装 JDK 25（Android 用 Termux 构建）…", None, false);
        let client = meta::http_client();
        let (jtx, mut jrx) =
            tokio::sync::mpsc::channel::<quartz_core::download::ProgressEvent>(256);
        let japp = app.clone();
        let jfwd = tokio::spawn(async move {
            while let Some(ev) = jrx.recv().await {
                let (stage, file, err) = match &ev {
                    quartz_core::download::ProgressEvent::TaskStart { label } => {
                        ("JDK 下载中", label.clone(), None)
                    }
                    quartz_core::download::ProgressEvent::TaskDone { label, .. } => {
                        ("JDK 完成", label.clone(), None)
                    }
                    quartz_core::download::ProgressEvent::TaskSkipped { label } => {
                        ("JDK 已就绪", label.clone(), None)
                    }
                    quartz_core::download::ProgressEvent::TaskFailed { label, error } => {
                        ("JDK 任务失败", label.clone(), Some(error.clone()))
                    }
                };
                let _ = japp.emit(
                    "sunrise://progress",
                    &json!({
                        "stage": stage, "current": 0, "total": 0, "file": file,
                        "bytes": 0, "done": false,
                        "error": err.map(serde_json::Value::String)
                                    .unwrap_or(serde_json::Value::Null),
                    }),
                );
            }
        });
        let jdk = quartz_core::sunrise::ensure_java_runtime(&client, jtx).await;
        let _ = jfwd.await;
        jdk.map_err(|e| {
            format!("JDK 自动补装失败：{e} —— 可改用「获取 CI 修补产物」路线（免 JDK）")
        })?;
    }
    // 修补材料包就位（Android：APK jniLibs 解包；桌面：开发树天然具备）
    quartz_core::sunrise::ensure_prepare_kit().map_err(|e| format!("修补材料就位失败：{e}"))?;
    emit("修补中（官方 sunrise-prepare）…", None, false);
    let log_app = app.clone();
    let opts = quartz_core::sunrise::PrepareOptions {
        complete,
        ..Default::default()
    };
    quartz_core::sunrise::prepare(&opts, move |line| {
        let _ = log_app.emit("sunrise://log", &json!({ "line": line }));
    })
    .await
    .map_err(|e| e.to_string())
}

/// 一键完成（2026-12-07 用户裁定：过程太复杂 → 一键；Android 主走预构建
/// 产物、JDK 备用；iOS 后备参考 NCLR 设备端 exporter 方向）：
/// ① ensure_store 全量下载（幂等，已有即跳过）；
/// ② 已修补（status().prepared）→ 直接完成；
/// ③ CI 预构建产物（runtime-assets release，全平台免 JDK）下载导入即解锁；
/// ④ 回退设备端修补：自动补装 JDK（Android=Termux deb / 桌面=Mojang）后跑
///    官方 sunrise-prepare；iOS 无 exec → 明确引导「CI 产物 / 桌面导入」。
/// 进度：`sunrise://progress`（stage 以「一键」前缀），终态 done=true。
#[tauri::command]
pub(crate) async fn sunrise_one_click(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    {
        let mut busy = state.downloading.lock().map_err(|_| "内部状态锁异常")?;
        if *busy {
            return Err("已有下载任务正在进行，请等待完成后再试".to_string());
        }
        *busy = true;
    }
    check_download_floor(&paths::game_root()).map_err(|e| {
        if let Ok(mut busy) = state.downloading.lock() {
            *busy = false;
        }
        e.to_string()
    })?;
    let busy = state.downloading.clone();
    let app2 = app.clone();
    tauri::async_runtime::spawn(async move {
        struct BusyReset(Arc<Mutex<bool>>);
        impl Drop for BusyReset {
            fn drop(&mut self) {
                if let Ok(mut b) = self.0.lock() {
                    *b = false;
                }
            }
        }
        let busy_guard = BusyReset(busy);
        let emit = |stage: &str, file: &str, error: Option<&str>, done: bool| {
            let _ = app2.emit(
                "sunrise://progress",
                &json!({
                    "stage": stage, "current": 0, "total": 0,
                    "file": file, "bytes": 0, "done": done,
                    "error": error.map(|e| serde_json::Value::String(e.to_owned()))
                                  .unwrap_or(serde_json::Value::Null),
                }),
            );
        };
        let run = async {
            let client = meta::http_client();
            if cfg!(target_os = "android") && !quartz_core::sunrise::android_engine_installed() {
                emit(
                    "一键 0/3：在线下载 Rust 26.3 Android 引擎…",
                    "sunrise-android-arm64.zip",
                    None,
                    false,
                );
                let mut last_emit = std::time::Instant::now() - std::time::Duration::from_secs(1);
                quartz_core::sunrise::ensure_android_engine_with_progress(&client, |done, total| {
                    emit_sunrise_byte_progress(
                        &app2,
                        &mut last_emit,
                        "一键 0/3：下载 Rust 26.3 Android 引擎",
                        "sunrise-android-arm64.zip",
                        done,
                        total,
                    );
                })
                .await
                .map_err(|e| format!("Rust 26.3 引擎下载失败：{e}"))?;
            }
            if cfg!(target_os = "ios") && !quartz_core::sunrise::ios_engine_installed() {
                emit(
                    "一键 0/3：在线下载 Rust 26.3 iOS 引擎…",
                    "sunrise-ios-arm64.zip",
                    None,
                    false,
                );
                let mut last_emit = std::time::Instant::now() - std::time::Duration::from_secs(1);
                quartz_core::sunrise::ensure_ios_engine_with_progress(&client, |done, total| {
                    emit_sunrise_byte_progress(
                        &app2,
                        &mut last_emit,
                        "一键 0/3：下载 Rust 26.3 iOS 引擎",
                        "sunrise-ios-arm64.zip",
                        done,
                        total,
                    );
                })
                .await
                .map_err(|e| format!("Rust 26.3 iOS 引擎下载失败：{e}"))?;
            }
            // ① 资产下载：若已通过一次完整校验（store-verified.json）则直接跳过，避免重复全量重检；
            //    iOS 走纯 Rust 无 JIT 导出仅需 client.jar + assets，无需下载 server.jar 与 libraries（省 ~150MB）。
            let is_ios = quartz_core::platform::host_os() == quartz_core::platform::HostOs::Ios;
            let need_server = !is_ios;
            let need_libs = !is_ios;
            if quartz_core::sunrise::is_store_verified(need_server, need_libs) {
                emit("一键 1/2：资源已校验就绪（跳过重复检查）", "", None, false);
            } else {
                emit("一键 1/2：下载游戏与资产（已有自动跳过）", "", None, false);
                let (tx, mut rx) =
                    tokio::sync::mpsc::channel::<quartz_core::download::ProgressEvent>(256);
                let fwd_app = app2.clone();
                let forwarder = tokio::spawn(async move {
                    let mut done: u64 = 0;
                    let mut last_emit =
                        std::time::Instant::now() - std::time::Duration::from_secs(1);
                    while let Some(ev) = rx.recv().await {
                        let (stage, file, err, force) = match &ev {
                            quartz_core::download::ProgressEvent::TaskStart { label } => {
                                ("一键 下载中", label.clone(), None, false)
                            }
                            quartz_core::download::ProgressEvent::TaskDone { label, .. } => {
                                done += 1;
                                ("一键 下载完成", label.clone(), None, false)
                            }
                            quartz_core::download::ProgressEvent::TaskSkipped { label } => {
                                done += 1;
                                ("一键 已就绪（跳过）", label.clone(), None, false)
                            }
                            quartz_core::download::ProgressEvent::TaskFailed { label, error } => (
                                "一键 任务失败（可重试）",
                                label.clone(),
                                Some(error.clone()),
                                true,
                            ),
                        };
                        let now = std::time::Instant::now();
                        if force
                            || now.duration_since(last_emit)
                                >= std::time::Duration::from_millis(100)
                        {
                            last_emit = now;
                            let _ = fwd_app.emit(
                                "sunrise://progress",
                                &json!({
                                    "stage": stage, "current": done, "total": 0,
                                    "file": file, "bytes": 0, "done": false,
                                    "error": err.map(serde_json::Value::String)
                                                .unwrap_or(serde_json::Value::Null),
                                }),
                            );
                        }
                    }
                });
                let store = quartz_core::sunrise::ensure_store_with_opts(
                    &client,
                    need_server,
                    need_libs,
                    quartz_core::settings::effective_download_concurrency(),
                    tx,
                )
                .await;
                let _ = forwarder.await;
                let summary =
                    store.map_err(|e| format!("资产下载失败：{e}（可重跑一键，断点续传）"))?;
                if summary.failed > 0 {
                    emit(
                        &format!("一键 1/2：资产缺 {} 项（重跑一键续传可补）", summary.failed),
                        "",
                        None,
                        false,
                    );
                }
            }
            // ② 已修补 → 直接完成（直接检测 manifest 文件，不再全盘扫 5000+ 资产）
            if quartz_core::sunrise::resources_manifest_path().is_file() {
                return Ok("一键完成（修补产物已就绪）");
            }
            // ③ 设备端本地修补（合规路线：Android 走本地 JDK + sunrise-prepare，iOS 走纯 Swift 无 JIT 导出）
            if quartz_core::platform::host_os() == quartz_core::platform::HostOs::Ios {
                emit("一键 2/2：iOS 无 JIT 本地导出（28 张原版派生表）", "", None, false);
                run_ios_no_jit_prepare(&app2).await?;
                return Ok("一键完成（iOS 无 JIT 本地导出）");
            }
            emit("一键 2/2：设备端本地修补（自动补装 JDK）", "", None, false);
            let report = run_prepare_with_auto_jdk(&app2, true).await?;
            let ok = report.failed_step.is_none() && report.prepared;
            if !ok {
                return Err(report.error.unwrap_or_else(|| "修补流程未走完".to_string()));
            }
            Ok("一键完成（设备端修补）")
        };
        let outcome = run.await;
        // 先释放下载锁再发送终态事件，避免前端收到终态后立即重试时撞锁。
        drop(busy_guard);
        match outcome {
            Ok(msg) => emit(msg, "", None, true),
            Err(e) => emit("一键失败", "", Some(e.as_str()), true),
        }
    });
    Ok(())
}

/// 启动 sunrise-game（官方 Launch API v0.1.1；桌面 spawn 独立进程）。
#[tauri::command]
pub(crate) fn sunrise_launch(width: Option<u32>, height: Option<u32>) -> Result<u32, String> {
    #[cfg(target_os = "ios")]
    {
        let _ = (width, height);
        return Err(
            "iOS 端不支持桌面独立进程 sunrise-game，请改用进程内引擎 sunrise_embed_launch"
                .to_string(),
        );
    }
    #[cfg(target_os = "android")]
    {
        let _ = (width, height);
        return Err(
            "Android 端不支持桌面独立进程 sunrise-game，请改用 sunrise_native_launch".to_string(),
        );
    }
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        quartz_core::crash::mark_session_start("sunrise", "Sunrise 26.3");
        let opts = quartz_core::sunrise::LaunchOptions {
            width: width.unwrap_or(1280),
            height: height.unwrap_or(720),
            ..Default::default()
        };
        apply_upscale_env_current_process();
        let mut cmd = quartz_core::sunrise::launch_command(&opts).map_err(|e| e.to_string())?;
        cmd.envs(settings::effective_upscale().to_env_vars(std::env::consts::OS));
        let child = cmd
            .spawn()
            .map_err(|e| format!("sunrise-game 启动失败：{e}"))?;
        Ok(child.id())
    }
}

/// 读取当前选中的 Rust 26.3 引擎核心（"horizon" | "sunrise"）。
#[tauri::command]
pub(crate) fn sunrise_get_engine() -> String {
    quartz_core::sunrise::active_engine().as_str().to_string()
}


// ---- Wave 2：多皮肤衣柜、正版微软换肤/切披风、离线按正版 ID 一键拉肤 ----

#[tauri::command]
pub(crate) fn list_skin_wardrobe_cmd() -> Vec<quartz_core::skin::WardrobeItem> {
    quartz_core::skin::list_wardrobe()
}

#[tauri::command]
pub(crate) fn save_skin_wardrobe_cmd(
    name: String,
    model: String,
    bytes: Vec<u8>,
) -> Result<quartz_core::skin::WardrobeItem, String> {
    quartz_core::skin::save_to_wardrobe(&name, &model, &bytes).map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) fn delete_skin_wardrobe_cmd(id: String) -> Result<(), String> {
    quartz_core::skin::delete_from_wardrobe(&id).map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn apply_skin_wardrobe_cmd(
    uuid: String,
    wardrobe_id: String,
    upload_official: Option<bool>,
) -> Result<serde_json::Value, String> {
    let (path, model, bytes) = quartz_core::skin::apply_wardrobe_skin(&uuid, &wardrobe_id)
        .map_err(|e| e.to_string())?;
    let mut store = auth::load_store().map_err(|e| e.to_string())?;
    let acc = store
        .accounts
        .iter_mut()
        .find(|a| a.uuid == uuid)
        .ok_or_else(|| "账号不存在".to_string())?;
    let is_ms = matches!(acc.kind, auth::AccountKind::Microsoft);
    let token = acc.access_token.clone();
    acc.skin = Some(auth::SkinSpec {
        path,
        model: model.clone(),
    });
    auth::save_store(&store).map_err(|e| e.to_string())?;

    let mut uploaded_official = false;
    if is_ms && upload_official.unwrap_or(true) && !token.trim().is_empty() {
        quartz_core::skin::upload_mojang_skin(&token, &model, &bytes)
            .await
            .map_err(|e| e.to_string())?;
        uploaded_official = true;
    }
    let b64s = base64::engine::general_purpose::STANDARD.encode(&bytes);
    Ok(serde_json::json!({
        "model": model,
        "dataUrl": format!("data:image/png;base64,{b64s}"),
        "uploadedOfficial": uploaded_official,
    }))
}

#[tauri::command]
pub(crate) async fn fetch_mojang_skin_for_account_cmd(
    uuid: String,
    mojang_username: String,
) -> Result<serde_json::Value, String> {
    let fetched = quartz_core::skin::fetch_mojang_skin_by_name(&mojang_username)
        .await
        .map_err(|e| e.to_string())?;
    let path = quartz_core::skin::save_skin(&uuid, &fetched.png_bytes).map_err(|e| e.to_string())?;
    let mut cape_url: Option<String> = None;
    let mut cape_path_saved: Option<String> = None;
    if let Some(cb) = &fetched.cape_bytes {
        if let Ok(cp) = quartz_core::skin::save_cape(&uuid, cb) {
            cape_path_saved = Some(cp.to_string_lossy().into_owned());
            let cb64 = base64::engine::general_purpose::STANDARD.encode(cb);
            cape_url = Some(format!("data:image/png;base64,{cb64}"));
        }
    }
    let mut store = auth::load_store().map_err(|e| e.to_string())?;
    let acc = store
        .accounts
        .iter_mut()
        .find(|a| a.uuid == uuid)
        .ok_or_else(|| "账号不存在".to_string())?;
    acc.skin = Some(auth::SkinSpec {
        path,
        model: fetched.model.clone(),
    });
    if let Some(cp) = cape_path_saved {
        acc.cape_path = Some(cp);
    }
    auth::save_store(&store).map_err(|e| e.to_string())?;

    let b64s = base64::engine::general_purpose::STANDARD.encode(&fetched.png_bytes);
    Ok(serde_json::json!({
        "username": fetched.username,
        "model": fetched.model,
        "dataUrl": format!("data:image/png;base64,{b64s}"),
        "capeUrl": cape_url,
    }))
}

#[tauri::command]
pub(crate) async fn upload_microsoft_skin_cmd(
    uuid: String,
    model: String,
    bytes: Vec<u8>,
) -> Result<(), String> {
    let clean_model = if model == "slim" { "slim" } else { "classic" }.to_string();
    let store = auth::load_store().map_err(|e| e.to_string())?;
    let acc = store
        .accounts
        .iter()
        .find(|a| a.uuid == uuid)
        .ok_or_else(|| "账号不存在".to_string())?;
    if !matches!(acc.kind, auth::AccountKind::Microsoft) {
        return Err("仅正版微软账号支持直传皮肤至 Mojang 官方".into());
    }
    quartz_core::skin::upload_mojang_skin(&acc.access_token, &clean_model, &bytes)
        .await
        .map_err(|e| e.to_string())?;
    // 同步落盘到本地缓存，确保 3D 预览即时生效
    let path = quartz_core::skin::save_skin(&uuid, &bytes).map_err(|e| e.to_string())?;
    let mut store2 = auth::load_store().map_err(|e| e.to_string())?;
    if let Some(a) = store2.accounts.iter_mut().find(|a| a.uuid == uuid) {
        a.skin = Some(auth::SkinSpec {
            path,
            model: clean_model,
        });
        let _ = auth::save_store(&store2);
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn list_microsoft_capes_cmd(
    uuid: String,
) -> Result<Vec<quartz_core::skin::MojangCape>, String> {
    let store = auth::load_store().map_err(|e| e.to_string())?;
    let acc = store
        .accounts
        .iter()
        .find(|a| a.uuid == uuid)
        .ok_or_else(|| "账号不存在".to_string())?;
    if !matches!(acc.kind, auth::AccountKind::Microsoft) {
        return Err("仅正版微软账号支持查询官方披风".into());
    }
    quartz_core::skin::list_mojang_capes(&acc.access_token)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn set_microsoft_cape_cmd(
    uuid: String,
    cape_id: Option<String>,
) -> Result<(), String> {
    let store = auth::load_store().map_err(|e| e.to_string())?;
    let acc = store
        .accounts
        .iter()
        .find(|a| a.uuid == uuid)
        .ok_or_else(|| "账号不存在".to_string())?;
    if !matches!(acc.kind, auth::AccountKind::Microsoft) {
        return Err("仅正版微软账号支持切换官方披风".into());
    }
    quartz_core::skin::set_mojang_cape(&acc.access_token, cape_id.as_deref())
        .await
        .map_err(|e| e.to_string())
}
