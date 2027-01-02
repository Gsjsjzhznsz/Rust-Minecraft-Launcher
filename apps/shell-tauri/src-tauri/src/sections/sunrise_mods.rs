use crate::*;

/// 切换 Rust 26.3 引擎核心（"horizon" | "sunrise"）。
#[tauri::command]
pub(crate) fn sunrise_set_engine(engine: String) -> Result<String, String> {
    let parsed = quartz_core::sunrise::Rust26Engine::parse(&engine);
    quartz_core::sunrise::set_active_engine(parsed)
        .map(|e| e.as_str().to_string())
        .map_err(|e| e.to_string())
}

/// 读取 Sunrise 原生引擎高级配置（options.txt / sunrise-graphics.txt / sunrise-extras.txt + 光影包列表）。
#[tauri::command]
pub(crate) fn sunrise_get_options() -> quartz_core::sunrise::SunriseOptions {
    let game_dir = quartz_core::sunrise::dir().join("game");
    quartz_core::sunrise::load_options(&game_dir)
}

/// 保存 Sunrise 原生引擎高级配置（无损写回，保留未知键与按键绑定）。
#[tauri::command]
pub(crate) fn sunrise_save_options(
    options: quartz_core::sunrise::SunriseOptions,
) -> Result<quartz_core::sunrise::SunriseOptions, String> {
    let game_dir = quartz_core::sunrise::dir().join("game");
    quartz_core::sunrise::save_options(&game_dir, &options).map_err(|e| e.to_string())?;
    Ok(quartz_core::sunrise::load_options(&game_dir))
}

// ---- Modrinth 整合包导入 ----

/// 导入 .mrpack 整合包：建实例 -> 装 loader -> 下载内容文件。
/// 进度：`mrpack://progress`（与 download://progress 同构）。
#[tauri::command]
pub(crate) async fn import_mrpack(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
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
    let src = std::path::PathBuf::from(&path);
    if !src.exists() {
        return Err(format!("整合包文件不存在：{path}"));
    }
    // 参照实现 ModpackImporter 1:1：四格式识别（Modrinth/CurseForge/MultiMC/MCBBS）→ 安装计划分派
    let (meta, plan) = quartz_core::game::modpack::plan_install(&src)
        .map_err(|e| format!("整合包解析失败：{e}"))?;
    match plan.as_str() {
        // ① Modrinth 全量安装：索引文件下载 + overrides（原管线）
        "modrinth-full" => {
            let index =
                modkit::mrpack::read_index(&src).map_err(|e| format!("整合包解析失败：{e}"))?;
            let mc = index
                .dependencies
                .get("minecraft")
                .cloned()
                .ok_or("整合包缺少 minecraft 版本依赖")?;
            let loader_kind: Option<(&str, String)> = index
                .dependencies
                .get("fabric-loader")
                .map(|v| ("fabric", v.clone()))
                .or_else(|| {
                    index
                        .dependencies
                        .get("quilt-loader")
                        .map(|v| ("quilt", v.clone()))
                })
                .or_else(|| {
                    index
                        .dependencies
                        .get("forge")
                        .map(|v| ("forge", v.clone()))
                })
                .or_else(|| {
                    index
                        .dependencies
                        .get("neoforge")
                        .map(|v| ("neoforge", v.clone()))
                });
            let name = instance_name.unwrap_or(meta.name);
            let (spec, java_major) = match &loader_kind {
                Some((k, v)) => (
                    Some(parse_loader_spec(k, v)?),
                    modkit::loader_requires_jvm_major(k, &mc),
                ),
                None => (None, modkit::loader_requires_jvm_major("", &mc)),
            };
            let display_name = name.trim().to_string();
            let pack_id = unique_pack_version_id(&display_name);
            let input = instance::CreateInstance {
                id: pack_id.clone(),
                name: display_name,
                mc_version: mc,
                loader: spec,
                java_major,
                memory_mb: 0,
            };
            let inst = instances_store().create(input).map_err(|e| e.to_string())?;
            let _ = paths::write_version_isolation_mode(&inst.id, paths::VersionIsolationMode::On);
            spawn_modpack_install(app, state.downloading.clone(), inst, index);
            Ok(())
        }
        // ② overrides-only：MultiMC / MCBBS（无远程文件依赖，解压即完整安装）
        _ => {
            let (spec, java_major) = match &meta.loader {
                Some((k, v)) => (
                    Some(parse_loader_spec(k, v)?),
                    modkit::loader_requires_jvm_major(k, &meta.mc_version),
                ),
                None => (None, modkit::loader_requires_jvm_major("", &meta.mc_version)),
            };
            let display_name = instance_name.unwrap_or(meta.name).trim().to_string();
            let pack_id = unique_pack_version_id(&display_name);
            let input = instance::CreateInstance {
                id: pack_id.clone(),
                name: display_name,
                mc_version: meta.mc_version.clone(),
                loader: spec,
                java_major,
                memory_mb: 0,
            };
            let inst = instances_store().create(input).map_err(|e| e.to_string())?;
            let _ = paths::write_version_isolation_mode(&inst.id, paths::VersionIsolationMode::On);
            let inst_dir = instances_store().instance_dir(&inst.id);
            let file = std::fs::File::open(&src).map_err(|e| format!("整合包打开失败：{e}"))?;
            let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file))
                .map_err(|e| format!("整合包打开失败：{e}"))?;
            let n = quartz_core::game::modpack::extract_overrides(&mut zip, &inst_dir)
                .map_err(|e| format!("overrides 解压失败：{e}"))?;

            // 若整合包声明了加载器（CurseForge / MultiMC / MCBBS），优先绑定已装加载器或自动安装加载器，
            // 并以实际安装后的 parent_vid 覆写 <pack_id>.json 的 inheritsFrom（绝不误指纯原版）。
            if let Some(loader_spec) = inst.loader.clone() {
                if let Some(existing_loader_vid) =
                    find_installed_loader_version(&inst.mc_version, &loader_spec)
                {
                    write_modpack_inherits_json(&inst.id, &existing_loader_vid);
                    let _ = app.emit(
                        "mrpack://progress",
                        &DownloadProgress {
                            stage: "done".to_string(),
                            current: 1,
                            total: 1,
                            percent: 100.0,
                            file: format!(
                                "{}（overrides {n} 个文件，{}）",
                                inst.id,
                                meta.format.label()
                            ),
                            done: true,
                            error: None,
                        },
                    );
                } else {
                    let busy = state.downloading.clone();
                    if let Ok(mut b) = busy.lock() {
                        *b = true;
                    }
                    let mc_ver = inst.mc_version.clone();
                    let pack_id_owned = inst.id.clone();
                    let fmt_label = meta.format.label().to_string();
                    tauri::async_runtime::spawn(async move {
                        let (tx, mut rx) =
                            tokio::sync::mpsc::channel::<instance::DownloadProgress>(128);
                        let forwarder_app = app.clone();
                        let forwarder = tokio::spawn(async move {
                            while let Some(ev) = rx.recv().await {
                                let _ = forwarder_app.emit("mrpack://progress", &ev);
                            }
                        });
                        let client = meta::http_client();
                        match instance::install_loader(&client, &mc_ver, &loader_spec, tx).await {
                            Ok(parent_vid) => {
                                write_modpack_inherits_json(&pack_id_owned, &parent_vid);
                                let _ = app.emit(
                                    "mrpack://progress",
                                    &DownloadProgress {
                                        stage: "done".to_string(),
                                        current: 1,
                                        total: 1,
                                        percent: 100.0,
                                        file: format!(
                                            "{pack_id_owned}（overrides {n} 个文件，{fmt_label}）"
                                        ),
                                        done: true,
                                        error: None,
                                    },
                                );
                            }
                            Err(e) => {
                                let _ = app.emit(
                                    "mrpack://progress",
                                    &DownloadProgress {
                                        stage: "error".to_string(),
                                        current: 0,
                                        total: 0,
                                        percent: 0.0,
                                        file: String::new(),
                                        done: false,
                                        error: Some(format!("整合包加载器安装失败：{e}")),
                                    },
                                );
                            }
                        }
                        if let Ok(mut b) = busy.lock() {
                            *b = false;
                        }
                        let _ = forwarder.await;
                    });
                }
            } else {
                if !meta.mc_version.trim().is_empty() {
                    write_modpack_inherits_json(&inst.id, meta.mc_version.trim());
                }
                let _ = app.emit(
                    "mrpack://progress",
                    &DownloadProgress {
                        stage: "done".to_string(),
                        current: 1,
                        total: 1,
                        percent: 100.0,
                        file: format!(
                            "{}（overrides {n} 个文件，{}）",
                            inst.id,
                            meta.format.label()
                        ),
                        done: true,
                        error: None,
                    },
                );
            }
            Ok(())
        }
    }
}

/// 整合包安装管线（参照实现 ModpackImporter / FCL ModpackHelper 同款编排）：
/// loader 链式安装 → 基版本 → overrides 内容文件下载。调用方已完成
/// 索引解析与实例创建；busy 由本函数置位并在任务结束时复位。
pub(crate) fn spawn_modpack_install(
    app: AppHandle,
    busy: std::sync::Arc<std::sync::Mutex<bool>>,
    inst: instance::Instance,
    index: modkit::mrpack::MrpackIndex,
) {
    if let Ok(mut b) = busy.lock() {
        *b = true;
    }
    let mc = index
        .dependencies
        .get("minecraft")
        .cloned()
        .unwrap_or_default();
    let inst_dir = instances_store().instance_dir(&inst.id);
    tauri::async_runtime::spawn(async move {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<instance::DownloadProgress>(128);
        let forwarder_app = app.clone();
        let forwarder = tokio::spawn(async move {
            while let Some(ev) = rx.recv().await {
                let _ = forwarder_app.emit("mrpack://progress", &ev);
            }
        });
        let client = meta::http_client();
        let result: Result<(), String> = async {
            // ③ loader 安装（链式先装基版本），并生成标准 <pack_id>.json 供 FCL / ZL2 / PCL2 / HMCL 原生互通
            let parent_vid = if let Some(spec) = &inst.loader {
                instance::install_loader(&client, &mc, spec, tx.clone())
                    .await
                    .map_err(|e| format!("loader 安装失败：{e}"))?
            } else {
                instance::install_standard(&client, &mc, tx.clone())
                    .await
                    .map_err(|e| format!("基版本安装失败：{e}"))?;
                mc.clone()
            };
            write_modpack_inherits_json(&inst.id, &parent_vid);
            let _ = paths::write_version_isolation_mode(&inst.id, paths::VersionIsolationMode::On);
            // ④ 内容文件（mods/shaderpacks/config 等，按 env.client 过滤）
            let tasks = modkit::mrpack::client_download_tasks(&index, &inst_dir);
            instance::execute_download_plan(tasks, &tx)
                .await
                .map_err(|e| format!("整合包文件下载失败：{e}"))?;
            Ok(())
        }
        .await;
        if let Err(e) = &result {
            // 若整合包安装尚未写入可启动的 <pack_id>.json 就失败，清理半成品登记记录，避免残留无法启动的幽灵实例。
            if !paths::version_json(&inst.id).is_file() {
                let _ = instances_store().delete_record_only(&inst.id);
            }
            let _ = app.emit(
                "mrpack://progress",
                &instance::DownloadProgress {
                    stage: "error".to_string(),
                    current: 0,
                    total: 0,
                    percent: 0.0,
                    file: String::new(),
                    done: false,
                    error: Some(e.clone()),
                },
            );
        } else {
            let _ = app.emit(
                "mrpack://progress",
                &instance::DownloadProgress {
                    stage: "done".to_string(),
                    current: 1,
                    total: 1,
                    percent: 100.0,
                    file: inst.id.clone(),
                    done: true,
                    error: None,
                },
            );
        }
        if let Ok(mut b) = busy.lock() {
            *b = false;
        }
        let _ = forwarder.await;
    });
}

// ---- 内容生态与实例操作（对标 参照实现/FCL）----

/// 全局任务流快照（任务菜单侧板，参照实现 TaskSystem UI 同款）。
#[tauri::command]
pub(crate) fn task_list() -> Vec<quartz_core::game::TaskFlow> {
    quartz_core::game::TaskSystem::global().list()
}

/// 参照实现 GameLaunchFlow 1:1 启动编排：账号凭据校验 → 模组扫描 → 完整性校验修复。
/// 每步经 task://update 上报；返回步骤报告（UI 打进启动控制台），失败带步骤错误。
#[tauri::command]
pub(crate) async fn launch_flow(
    version_id: String,
    instance_id: Option<String>,
) -> Result<quartz_core::game::LaunchFlowReport, String> {
    use quartz_core::game::launch_flow as flow;
    let version_id = resolve_instance_version(&version_id, instance_id.as_deref());
    let sys = quartz_core::game::TaskSystem::global();
    let task_id = format!("launch-{}", chrono_like_id());
    sys.begin(&task_id, "launch", &format!("启动 Minecraft {version_id}"));

    // ① VerifyAccount
    let account = auth::active_account().unwrap_or(None);
    let s1 = flow::verify_account(account.as_ref());
    sys.update(&task_id, s1.step.label(), if s1.ok { 100.0 } else { 0.0 });
    if !s1.ok {
        sys.fail(&task_id, &s1.detail);
        return Err(s1.detail);
    }

    // ② ScanMods（统一走 resolve_game_dir，与启动时版本隔离策略保持 100% 一致）
    let target_id = instance_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or(Some(version_id.as_str()));
    let mods_dir = paths::resolve_game_dir(
        target_id,
        settings::load().version_isolation.unwrap_or(false),
    )
    .join("mods");
    let s2 = flow::scan_mods(&mods_dir);
    sys.update(&task_id, s2.step.label(), 100.0);

    // ③ VerifyAndRepair（缺失资源自动补齐，进度直通任务流）
    let client = meta::http_client();
    let s3 = flow::verify_and_repair(&client, &version_id, &task_id)
        .await
        .map_err(|e| {
            let msg = e.to_string();
            sys.fail(&task_id, &msg);
            msg
        })?;
    sys.finish(&task_id, "启动前编排完成");

    Ok(quartz_core::game::LaunchFlowReport {
        version: version_id,
        ok: true,
        steps: vec![s1, s2, s3],
    })
}

/// 网页/移动端通用整合包导入：raw IPC 字节流（WebView 原生文件选择器
/// 读取 .mrpack/.zip 字节 → 落临时文件 → 走 import_mrpack 同一管线）。
#[tauri::command]
pub(crate) async fn import_modpack_bytes(
    app: AppHandle,
    state: State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<(), String> {
    let bytes = match request.body() {
        tauri::ipc::InvokeBody::Raw(b) => b.clone(),
        _ => return Err("导入载荷必须为原始字节流".to_string()),
    };
    if bytes.is_empty() {
        return Err("整合包文件为空".to_string());
    }
    let tmp_dir = app
        .path()
        .app_cache_dir()
        .map_err(|e| format!("缓存目录不可用：{e}"))?;
    let dest = tmp_dir.join(format!("import-{}.mrpack", chrono_like_id()));
    std::fs::write(&dest, &bytes).map_err(|e| format!("临时文件写入失败：{e}"))?;
    import_mrpack(app, state, dest.to_string_lossy().into_owned(), None).await
}

/// pending 导入目录（MainActivity 文件关联接收后落盘的位置）。
pub(crate) fn pending_import_dir(app: &AppHandle) -> Vec<std::path::PathBuf> {
    let id = app.config().identifier.clone();
    let mut candidates = vec![
        std::path::PathBuf::from(format!("/data/data/{id}/files/qz_pending_import")),
        std::path::PathBuf::from(format!(
            "/storage/emulated/0/Android/data/{id}/files/qz_pending_import"
        )),
    ];
    if let Ok(cache) = app.path().app_cache_dir() {
        candidates.push(cache.join("qz_pending_import"));
    }
    candidates
}

/// 检查外部「打开方式」投递的整合包（MainActivity 已复制到 pending 目录）。
/// 返回待导入文件路径；无则 None。
#[tauri::command]
pub(crate) fn take_pending_import(app: AppHandle) -> Option<String> {
    for dir in pending_import_dir(&app) {
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_file() {
                    return Some(p.to_string_lossy().into_owned());
                }
            }
        }
    }
    None
}

/// 导入完成后清理 pending 文件。
#[tauri::command]
pub(crate) fn consume_pending_import(app: AppHandle, path: String) -> bool {
    let p = std::path::PathBuf::from(&path);
    if p.exists() {
        let _ = std::fs::remove_file(&p);
    }
    for dir in pending_import_dir(&app) {
        if dir.parent().is_some() {
            let _ = std::fs::remove_dir(&dir);
        }
    }
    true
}

/// Modrinth 搜索（模组/资源包/光影/整合包聚合下载入口，参照实现/FCL 同款分区）。
#[tauri::command]
pub(crate) async fn modrinth_search(
    query: Option<String>,
    project_type: String,
    loaders: Option<Vec<String>>,
    categories: Option<Vec<String>>,
    game_versions: Option<Vec<String>>,
    index: Option<String>,
    offset: Option<u32>,
    limit: Option<u32>,
) -> Result<modrinth::SearchResp, String> {
    let q = modrinth::SearchQuery {
        query: query.unwrap_or_default(),
        project_type,
        loaders: loaders.unwrap_or_default(),
        categories: categories.unwrap_or_default(),
        game_versions: game_versions.unwrap_or_default(),
        index: index.unwrap_or_else(|| "relevance".to_string()),
        offset: offset.unwrap_or(0),
        limit: limit.unwrap_or(20).min(50),
    };
    modrinth::search(&meta::http_client(), &q)
        .await
        .map_err(|e| e.to_string())
}

/// Modrinth 项目版本列表。
#[tauri::command]
pub(crate) async fn modrinth_versions(
    project_id: String,
    loaders: Option<Vec<String>>,
    game_versions: Option<Vec<String>>,
) -> Result<Vec<modrinth::ProjectVersion>, String> {
    modrinth::versions(
        &meta::http_client(),
        &project_id,
        &loaders.unwrap_or_default(),
        &game_versions.unwrap_or_default(),
    )
    .await
    .map_err(|e| e.to_string())
}

/// Modrinth 项目完整详情（完整描述 body + 截图 gallery，参照实现 详情页同款）。
#[tauri::command]
pub(crate) async fn modrinth_project(project: String) -> Result<modrinth::ProjectDetail, String> {
    modrinth::project(&meta::http_client(), &project)
        .await
        .map_err(|e| e.to_string())
}

/// Modrinth 一键安装：mod/resourcepack/shaderpack 直落内容目录
/// （含 REQUIRED 依赖闭包自动解析）；modpack 下载 .mrpack 后自动走导入管线。
#[tauri::command]
pub(crate) async fn modrinth_install(
    app: AppHandle,
    state: State<'_, AppState>,
    version_id: String,
    kind: String,
    instance_id: Option<String>,
    // 显式依赖版本列表（参照实现 DownloadDialog 勾选语义：勾选即装、取消勾选即跳过；
    // None = 保持核心自动解析 REQUIRED 闭包的历史行为）。
    dep_version_ids: Option<Vec<String>>,
    // 整合包新建实例的自定义名称（仅 kind == "modpack" 使用；为空则回退整合包索引名称）。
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
    if kind != "mod" && kind != "resourcepack" && kind != "shaderpack" && kind != "modpack" {
        return Err(format!("不支持的内容类型：{kind}"));
    }
    let app = app.clone();
    let busy = state.downloading.clone();
    if let Ok(mut b) = busy.lock() {
        *b = true;
    }
    tauri::async_runtime::spawn(async move {
        let emit_app = app.clone();
        let emit = move |stage: &str,
                         current: u64,
                         total: u64,
                         file: &str,
                         done: bool,
                         error: Option<String>| {
            let _ = emit_app.emit(
                "modrinth://progress",
                &DownloadProgress {
                    stage: stage.to_string(),
                    current,
                    total,
                    percent: if total > 0 {
                        (current as f64 / total as f64) * 100.0
                    } else if done {
                        100.0
                    } else {
                        0.0
                    },
                    file: file.to_string(),
                    done,
                    error,
                },
            );
        };
        let result: Result<(), String> = async {
            let client = meta::http_client();
            emit("resolve", 0, 0, "正在解析版本信息…", false, None);
            let v = modrinth::version(&client, &version_id)
                .await
                .map_err(|e| format!("版本解析失败：{e}"))?;
            if kind == "modpack" {
                let tmp_dir = app
                    .path()
                    .app_cache_dir()
                    .map_err(|e| format!("缓存目录不可用：{e}"))?;
                let src = modrinth::download_mrpack_with_progress(
                    &client,
                    &v,
                    &tmp_dir,
                    |cur, tot, fname| {
                        emit("modpack-download", cur, tot, fname, false, None);
                    },
                )
                .await
                .map_err(|e| format!("整合包下载失败：{e}"))?;
                let custom_name = instance_name
                    .map(|n| n.trim().to_string())
                    .filter(|n| !n.is_empty());
                let handoff_name = custom_name
                    .clone()
                    .unwrap_or_else(|| v.name.clone());
                emit("modpack-unpack", 0, 0, &handoff_name, false, None);
                return spawn_modpack_install_from_file(app.clone(), busy.clone(), src, custom_name).await;
            }
            if let Some(dep_ids) = dep_version_ids {
                // 显式依赖列表（参照实现 DownloadDialog 勾选语义）：先依赖后本体
                let dir_kind = match kind.as_str() {
                    "mod" => "mods",
                    "resourcepack" => "resourcepacks",
                    _ => "shaderpacks",
                };
                let base = instance_dir_for(&instance_id).unwrap_or_else(paths::minecraft_dir);
                let dest = base.join(dir_kind);
                let total = dep_ids.len() + 1;
                let mut installed = Vec::new();
                for (i, dep_id) in dep_ids.iter().enumerate() {
                    let dv = match modrinth::version(&client, dep_id).await {
                        Ok(dv) => dv,
                        Err(_) => continue, // 依赖 404 / 下线：跳过不阻塞本体
                    };
                    if let Some(f) = modrinth::pick_primary(&dv) {
                        emit("download", (i + 1) as u64, total as u64, &f.filename, false, None);
                        let r = modrinth::download_file(&client, f, &dest)
                            .await
                            .map_err(|e| format!("依赖下载失败：{e}"))?;
                        installed.push(r.0);
                    }
                }
                if let Some(f) = modrinth::pick_primary(&v) {
                    emit("download", total as u64, total as u64, &f.filename, false, None);
                    let r = modrinth::download_file(&client, f, &dest)
                        .await
                        .map_err(|e| format!("下载失败：{e}"))?;
                    installed.push(r.0);
                }
                emit("done", 1, 1, &installed.join(", "), true, None);
                return Ok(());
            }
            {
                let dir_kind = match kind.as_str() {
                    "mod" => "mods",
                    "resourcepack" => "resourcepacks",
                    _ => "shaderpacks",
                };
                let base = instance_dir_for(&instance_id).unwrap_or_else(paths::minecraft_dir);
                let dest = base.join(dir_kind);
                let r = modrinth::install_version(
                    &client,
                    v,
                    &dest,
                    |p: quartz_core::modrinth::InstallProgress| {
                        emit(
                            if p.stage == "resolve" {
                                "resolve"
                            } else {
                                "download"
                            },
                            p.current as u64,
                            p.total as u64,
                            &p.file,
                            false,
                            None,
                        );
                    },
                )
                .await
                .map_err(|e| format!("安装失败：{e}"))?;
                emit("done", 1, 1, &r.installed.join(", "), true, None);
                Ok(())
            }
        }
        .await;
        if let Err(e) = &result {
            emit("error", 0, 0, "", false, Some(e.clone()));
        }
        // modpack：busy 由整合包安装管线负责复位（下载完成只是导入了开始）
        if kind != "modpack" {
            if let Ok(mut b) = busy.lock() {
                *b = false;
            }
        }
    });
    Ok(())
}


/// Java MC 聚合搜索（Modrinth + CurseForge 并行聚合，单源失败自动降级）。
#[tauri::command]
pub(crate) async fn aggregate_java_search(
    query: Option<String>,
    kind: String,
    categories: Option<Vec<String>>,
    loader: Option<String>,
    game_version: Option<String>,
    index: Option<String>,
    offset: Option<u32>,
    limit: Option<u32>,
) -> Result<aggregate::AggregatedSearchResp, String> {
    let q = aggregate::JavaAggregateQuery {
        query: query.unwrap_or_default(),
        kind,
        categories: categories.unwrap_or_default(),
        loader,
        game_version,
        sort: index.unwrap_or_else(|| "relevance".to_string()),
        offset: offset.unwrap_or(0),
        limit: limit.unwrap_or(50).min(100),
    };
    aggregate::search_java(&meta::http_client(), &q)
        .await
        .map_err(|e| e.to_string())
}

/// Rust MC 聚合搜索（NCLR .hmod WASM + Horizon .hmod + Sunrise .smod 并行聚合）。
#[tauri::command]
pub(crate) async fn aggregate_rust_search(
    query: Option<String>,
    kind: String,
    categories: Option<Vec<String>>,
    loader: Option<String>,
    game_version: Option<String>,
    index: Option<String>,
    offset: Option<u32>,
    limit: Option<u32>,
) -> Result<aggregate::AggregatedSearchResp, String> {
    let q = aggregate::RustAggregateQuery {
        query: query.unwrap_or_default(),
        kind,
        categories: categories.unwrap_or_default(),
        loader,
        game_version,
        sort: index.unwrap_or_else(|| "relevance".to_string()),
        offset: offset.unwrap_or(0),
        limit: limit.unwrap_or(300).min(500),
    };
    aggregate::search_rust(&meta::http_client(), &q)
        .await
        .map_err(|e| e.to_string())
}

/// Sunrise (.smod) / Horizon (.hmod) / NCLR (.hmod WASM) 原生与 WASM 模组源搜索。
#[tauri::command]
pub(crate) async fn native_mods_search(
    source: String,
    query: Option<String>,
    kind: String,
    categories: Option<Vec<String>>,
    loader: Option<String>,
    game_version: Option<String>,
    index: Option<String>,
    offset: Option<u32>,
    limit: Option<u32>,
) -> Result<native_mods::NativeSearchResp, String> {
    let reg = native_mods::NativeRegistry::parse(&source).map_err(|e| e.to_string())?;
    let q = native_mods::NativeSearchQuery {
        query: query.unwrap_or_default(),
        kind,
        categories: categories.unwrap_or_default(),
        loader,
        game_version,
        index: index.unwrap_or_else(|| "relevance".to_string()),
        offset: offset.unwrap_or(0),
        limit: limit.unwrap_or(50).min(100),
    };
    native_mods::search(&meta::http_client(), reg, &q)
        .await
        .map_err(|e| e.to_string())
}

/// 原生/WASM 模组源项目详情。
#[tauri::command]
pub(crate) async fn native_mods_project(
    source: String,
    project: String,
) -> Result<native_mods::NativeProjectDetail, String> {
    let reg = native_mods::NativeRegistry::parse(&source).map_err(|e| e.to_string())?;
    native_mods::project(&meta::http_client(), reg, &project)
        .await
        .map_err(|e| e.to_string())
}

/// 原生/WASM 模组源项目版本列表。
#[tauri::command]
pub(crate) async fn native_mods_versions(
    source: String,
    project_id: String,
) -> Result<Vec<modrinth::ProjectVersion>, String> {
    let reg = native_mods::NativeRegistry::parse(&source).map_err(|e| e.to_string())?;
    native_mods::versions(&meta::http_client(), reg, &project_id)
        .await
        .map_err(|e| e.to_string())
}

/// 原生/WASM 模组源一键安装（SHA-256 校验，进度经 modrinth://progress 回传）。
#[tauri::command]
pub(crate) async fn native_mods_install(
    app: AppHandle,
    state: State<'_, AppState>,
    source: String,
    project_id: String,
    version_id: String,
    kind: String,
    instance_id: Option<String>,
) -> Result<(), String> {
    if state
        .downloading
        .lock()
        .map_err(|_| "内部状态锁异常")?
        .clone()
    {
        return Err("已有下载任务正在进行，请等待完成后再试".to_string());
    }
    let reg = native_mods::NativeRegistry::parse(&source).map_err(|e| e.to_string())?;
    if kind != "mod" && kind != "resourcepack" && kind != "shaderpack" {
        return Err(format!("不支持的内容类型：{kind}"));
    }
    let app = app.clone();
    let busy = state.downloading.clone();
    if let Ok(mut b) = busy.lock() {
        *b = true;
    }
    tauri::async_runtime::spawn(async move {
        let emit_app = app.clone();
        let emit = move |stage: &str,
                         current: usize,
                         total: usize,
                         file: &str,
                         done: bool,
                         error: Option<String>| {
            let _ = emit_app.emit(
                "modrinth://progress",
                &DownloadProgress {
                    stage: stage.to_string(),
                    current: current as u64,
                    total: total as u64,
                    percent: if total > 0 {
                        (current as f64 / total as f64) * 100.0
                    } else if done {
                        100.0
                    } else {
                        0.0
                    },
                    file: file.to_string(),
                    done,
                    error,
                },
            );
        };
        let result: Result<(), String> = async {
            let dir_kind = match kind.as_str() {
                "mod" => content::ContentKind::Mods,
                "resourcepack" => content::ContentKind::ResourcePacks,
                _ => content::ContentKind::ShaderPacks,
            };
            let base = instance_dir_for(&instance_id).unwrap_or_else(paths::minecraft_dir);
            let dest = content::content_dir(dir_kind, Some(&base));
            let report = native_mods::install_version(
                &meta::http_client(),
                reg,
                &project_id,
                &version_id,
                &dest,
                |p: quartz_core::modrinth::InstallProgress| {
                    emit(&p.stage, p.current, p.total, &p.file, false, None);
                },
            )
            .await
            .map_err(|e| format!("安装失败：{e}"))?;
            if dir_kind == content::ContentKind::Mods && quartz_core::sunrise::is_game_dir(&base) {
                let _ = quartz_core::sunrise::sync_sunrise_mods(&base);
            }
            let files = if report.installed.is_empty() {
                report.skipped.join(", ")
            } else {
                report.installed.join(", ")
            };
            emit("done", 1, 1, &files, true, None);
            Ok(())
        }
        .await;
        if let Err(e) = &result {
            emit("error", 0, 0, "", false, Some(e.clone()));
        }
        if let Ok(mut b) = busy.lock() {
            *b = false;
        }
    });
    Ok(())
}

/// CurseForge 依赖文件引用（依赖文件属于其自身项目）。
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CfDepRef {
    pub project_id: i64,
    pub file_id: i64,
}

/// CurseForge 搜索（MCIM 镜像优先 + 官方兜底；参照实现 双平台下载页同款）。
#[tauri::command]
pub(crate) async fn curseforge_search(
    query: Option<String>,
    kind: String,
    categories: Option<Vec<String>>,
    loader: Option<String>,
    game_version: Option<String>,
    index: Option<String>,
    offset: Option<u32>,
    limit: Option<u32>,
) -> Result<curseforge::SearchResp, String> {
    let q = curseforge::CfSearchQuery {
        query: query.unwrap_or_default(),
        kind,
        categories: categories.unwrap_or_default(),
        loader,
        game_version,
        sort: index.unwrap_or_else(|| "relevance".to_string()),
        offset: offset.unwrap_or(0),
        limit: limit.unwrap_or(20).min(50),
    };
    curseforge::search(&meta::http_client(), &q)
        .await
        .map_err(|e| e.to_string())
}

/// CurseForge 项目详情。
#[tauri::command]
pub(crate) async fn curseforge_project(project_id: i64) -> Result<curseforge::CfProject, String> {
    curseforge::project(&meta::http_client(), project_id)
        .await
        .map_err(|e| e.to_string())
}

/// CurseForge 项目版本文件列表。
#[tauri::command]
pub(crate) async fn curseforge_versions(
    project_id: i64,
    game_version: Option<String>,
    loader: Option<String>,
) -> Result<Vec<curseforge::CfFile>, String> {
    curseforge::versions(
        &meta::http_client(),
        project_id,
        game_version.as_deref(),
        loader.as_deref(),
    )
    .await
    .map_err(|e| e.to_string())
}

/// CurseForge 安装：本体 + 勾选依赖文件落内容目录；存档 zip 自动解压。
/// （参照实现 DownloadDialog 语义：目标版本/依赖勾选由 UI 层决定后传入。）
#[tauri::command]
pub(crate) async fn curseforge_install(
    app: AppHandle,
    state: State<'_, AppState>,
    project_id: i64,
    file_id: i64,
    // 勾选的依赖文件（各自所属项目 id + 文件 id；参照实现 DownloadDialog 勾选语义）
    dep_files: Option<Vec<CfDepRef>>,
    kind: String,
    instance_id: Option<String>,
) -> Result<(), String> {
    if state
        .downloading
        .lock()
        .map_err(|_| "内部状态锁异常")?
        .clone()
    {
        return Err("已有下载任务正在进行，请等待完成后再试".to_string());
    }
    if !["mod", "resourcepack", "shaderpack", "saves"].contains(&kind.as_str()) {
        return Err(format!("不支持的内容类型：{kind}"));
    }
    let app = app.clone();
    let busy = state.downloading.clone();
    if let Ok(mut b) = busy.lock() {
        *b = true;
    }
    tauri::async_runtime::spawn(async move {
        let emit_app = app.clone();
        let emit = move |stage: &str,
                         current: usize,
                         total: usize,
                         file: &str,
                         done: bool,
                         error: Option<String>| {
            let _ = emit_app.emit(
                "curseforge://progress",
                &instance::DownloadProgress {
                    stage: stage.to_string(),
                    current: current as u64,
                    total: total as u64,
                    percent: if total > 0 {
                        (current as f64 / total as f64) * 100.0
                    } else if done {
                        100.0
                    } else {
                        0.0
                    },
                    file: file.to_string(),
                    done,
                    error,
                },
            );
        };
        let result: Result<(), String> = async {
            let client = meta::http_client();
            emit(
                "resolve",
                0,
                0,
                "正在解析 CurseForge 文件信息…",
                false,
                None,
            );
            let main = curseforge::file_detail(&client, project_id, file_id)
                .await
                .map_err(|e| format!("文件解析失败：{e}"))?;
            let mut deps = Vec::new();
            for d in dep_files.unwrap_or_default() {
                match curseforge::file_detail(&client, d.project_id, d.file_id).await {
                    Ok(f) => deps.push(f),
                    Err(_) => continue, // 依赖文件失效：跳过不阻塞本体
                }
            }
            let dir_kind = match kind.as_str() {
                "mod" => "mods",
                "resourcepack" => "resourcepacks",
                "shaderpack" => "shaderpacks",
                _ => "saves",
            };
            let base = instance_dir_for(&instance_id).unwrap_or_else(paths::minecraft_dir);
            let dest = base.join(dir_kind);
            let r = curseforge::install_files(
                &client,
                main,
                deps,
                &dest,
                &kind,
                |p: quartz_core::curseforge::CfInstallProgress| {
                    emit(&p.stage, p.current, p.total, &p.file, false, None);
                },
            )
            .await
            .map_err(|e| format!("安装失败：{e}"))?;
            emit("done", 1, 1, &r.installed.join(", "), true, None);
            Ok(())
        }
        .await;
        if let Err(e) = &result {
            emit("error", 0, 0, "", false, Some(e.clone()));
        }
        if let Ok(mut b) = busy.lock() {
            *b = false;
        }
    });
    Ok(())
}

/// 从本地 .mrpack 文件解析索引并创建实例后进入安装管线（供 Modrinth
/// 整合包下载与外部导入共用）。下载/解析错误转为 Err；管线自身异步执行。
pub(crate) async fn spawn_modpack_install_from_file(
    app: AppHandle,
    busy: std::sync::Arc<std::sync::Mutex<bool>>,
    src: std::path::PathBuf,
    instance_name: Option<String>,
) -> Result<(), String> {
    let index = modkit::mrpack::read_index(&src).map_err(|e| format!("整合包解析失败：{e}"))?;
    if index.game != "minecraft" {
        return Err(format!("不支持的整合包游戏：{}", index.game));
    }
    let mc = index
        .dependencies
        .get("minecraft")
        .cloned()
        .ok_or("整合包缺少 minecraft 版本依赖")?;
    let loader_kind: Option<(&str, String)> = index
        .dependencies
        .get("fabric-loader")
        .map(|v| ("fabric", v.clone()))
        .or_else(|| {
            index
                .dependencies
                .get("quilt-loader")
                .map(|v| ("quilt", v.clone()))
        })
        .or_else(|| {
            index
                .dependencies
                .get("forge")
                .map(|v| ("forge", v.clone()))
        })
        .or_else(|| {
            index
                .dependencies
                .get("neoforge")
                .map(|v| ("neoforge", v.clone()))
        });
    let name = instance_name.unwrap_or_else(|| index.name.clone());
    let (spec, java_major) = match &loader_kind {
        Some((k, v)) => (
            Some(parse_loader_spec(k, v)?),
            modkit::loader_requires_jvm_major(k, &mc),
        ),
        None => (None, modkit::loader_requires_jvm_major("", &mc)),
    };
    let display_name = name.trim().to_string();
    let pack_id = unique_pack_version_id(&display_name);
    let input = instance::CreateInstance {
        id: pack_id,
        name: display_name,
        mc_version: mc,
        loader: spec,
        java_major,
        memory_mb: 0,
    };
    let inst = instances_store().create(input).map_err(|e| e.to_string())?;
    let _ = paths::write_version_isolation_mode(&inst.id, paths::VersionIsolationMode::On);
    let app2 = app.clone();
    let busy2 = busy.clone();
    // 交给 tauri 异步运行时：管线较长，避免阻塞当前 worker
    tauri::async_runtime::spawn(async move {
        spawn_modpack_install(app2, busy2, inst, index);
    });
    Ok(())
}

/// 实例重命名（FCL/参照实现 同款：仅改显示名，目录 id 不变）。
#[tauri::command]
pub(crate) fn rename_instance_cmd(id: String, name: String) -> Result<(), String> {
    instances_store()
        .update(&id, |i| i.name = name.trim().to_string())
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// 复制实例（FCL「复制实例」/ 参照实现「复制版本」同款）。返回新实例 id。
#[tauri::command]
pub(crate) fn duplicate_instance_cmd(id: String, new_name: Option<String>) -> Result<String, String> {
    let src = instances_store()
        .get(&id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("实例不存在：{id}"))?;
    let new_id = format!("{}-copy-{}", src.id, chrono_like_id());
    let name = new_name.unwrap_or_else(|| format!("{} 副本", src.name));
    instances_store()
        .duplicate(&id, &new_id, name.trim())
        .map(|i| i.id)
        .map_err(|e| e.to_string())
}

/// 内容启用/禁用（FCL/参照实现 同款语义：改名 .disabled，不删文件）。
/// 返回切换后的新文件名。
#[tauri::command]
pub(crate) fn toggle_content_cmd(
    kind: String,
    name: String,
    instance_id: Option<String>,
) -> Result<String, String> {
    let k = content::ContentKind::parse(&kind).ok_or_else(|| format!("未知内容类型：{kind}"))?;
    let dir = instance_dir_for(&instance_id);
    content::toggle_content(k, &name, dir.as_deref()).map_err(|e| e.to_string())
}

// ---- 内容管理 ----

/// 列出某类内容（mods/resourcepacks/shaderpacks/saves/screenshots/logs）。
/// instance_id 有值时列出实例目录下的内容。
#[tauri::command]
pub(crate) fn list_content_cmd(
    kind: String,
    instance_id: Option<String>,
) -> Result<Vec<content::ContentEntry>, String> {
    let k = content::ContentKind::parse(&kind).ok_or_else(|| format!("未知内容类型：{kind}"))?;
    let dir = instance_dir_for(&instance_id);
    content::list_content(k, dir.as_deref()).map_err(|e| e.to_string())
}

/// 删除内容项。
#[tauri::command]
pub(crate) fn delete_content_cmd(
    kind: String,
    name: String,
    instance_id: Option<String>,
) -> Result<bool, String> {
    let k = content::ContentKind::parse(&kind).ok_or_else(|| format!("未知内容类型：{kind}"))?;
    let dir = instance_dir_for(&instance_id);
    content::delete_content(k, &name, dir.as_deref()).map_err(|e| e.to_string())
}

/// 读取截图原图（base64 data URL 前端直接展示；参照实现 ScreenshotsManager
/// 大图预览同位）。名称经白名单校验（禁路径分隔符/..），30MB 上限防误读。
#[tauri::command]
pub(crate) fn read_screenshot_data(instance_id: Option<String>, name: String) -> Result<String, String> {
    if name.is_empty()
        || name.contains('/')
        || name.contains('\\')
        || name.contains("..")
        || name.starts_with('.')
    {
        return Err("非法截图文件名".to_string());
    }
    let dir = instance_dir_for(&instance_id);
    let screenshots = content::content_dir(content::ContentKind::Screenshots, dir.as_deref());
    let path = screenshots.join(&name);
    let meta = std::fs::metadata(&path).map_err(|_| "截图不存在".to_string())?;
    if !meta.is_file() {
        return Err("非法截图路径".to_string());
    }
    if meta.len() > 30 * 1024 * 1024 {
        return Err("截图过大（>30MB），无法预览".to_string());
    }
    let bytes = std::fs::read(&path).map_err(|e| format!("截图读取失败：{e}"))?;
    let ext = name
        .rsplit('.')
        .next()
        .unwrap_or("png")
        .to_ascii_lowercase();
    let mime = match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        _ => "image/png",
    };
    Ok(format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}

/// 导入本地资源文件（.jar / .smod / .zip 等）到对应内容目录。
#[tauri::command]
pub(crate) fn import_content_bytes_cmd(
    kind: String,
    filename: String,
    bytes: Vec<u8>,
    instance_id: Option<String>,
) -> Result<content::ContentEntry, String> {
    let k = content::ContentKind::parse(&kind).ok_or_else(|| format!("未知内容类型：{kind}"))?;
    let dir = instance_dir_for(&instance_id);
    content::import_content_bytes(k, &filename, &bytes, dir.as_deref()).map_err(|e| e.to_string())
}

/// 为整合包生成安全、可读且不冲突的标准版本目录名（落于 `.minecraft/versions/<pack_id>/`）。
pub(crate) fn unique_pack_version_id(name: &str) -> String {
    let mut sanitized: String = name
        .trim()
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0' => '_',
            _ if c.is_control() => '_',
            _ => c,
        })
        .collect();
    sanitized = sanitized.trim_matches(|c| c == '.' || c == ' ' || c == '_').to_string();
    if sanitized.is_empty() {
        sanitized = format!("modpack-{}", chrono_like_id());
    }
    let store = instances_store();
    let existing = store.load().unwrap_or_default();
    let mut candidate = sanitized.clone();
    let mut idx = 2u32;
    while paths::version_dir(&candidate).exists() || existing.iter().any(|i| i.id == candidate) {
        candidate = format!("{sanitized}-{idx}");
        idx += 1;
    }
    candidate
}

/// 在 `.minecraft/versions/<pack_id>/<pack_id>.json` 写入标准 `inheritsFrom` 版本清单，
/// 使 FCL / ZL2 / PCL2 / HMCL 无需任何转换即可直接识别并启动该整合包。
fn write_modpack_inherits_json(pack_id: &str, parent_version_id: &str) {
    if pack_id == parent_version_id || parent_version_id.trim().is_empty() {
        return;
    }
    let vdir = paths::version_dir(pack_id);
    let _ = std::fs::create_dir_all(&vdir);
    let json_path = paths::version_json(pack_id);
    let payload = serde_json::json!({
        "id": pack_id,
        "inheritsFrom": parent_version_id,
        "type": "release"
    });
    if let Ok(text) = serde_json::to_string_pretty(&payload) {
        let _ = std::fs::write(&json_path, text);
    }
}

/// 实例内容目录解析（统一委托 `paths::resolve_game_dir`，遵循单版本三态隔离 + 外部配置 + 全局隔离）。
pub(crate) fn instance_dir_for(instance_id: &Option<String>) -> Option<std::path::PathBuf> {
    let target = instance_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let global_iso = settings::load().version_isolation.unwrap_or(false);
    Some(paths::resolve_game_dir(Some(target), global_iso))
}

// ---- 多人联机（进程内纯 Rust EasyTier 用户态核心：联机码开房 / 加入 / 手动组网 / 状态 / 日志） ----
// 架构见 multiplayer.rs 模块头（no-tun + smoltcp + proxy_network / port_forward，实测双节点 E2E PASS）。

