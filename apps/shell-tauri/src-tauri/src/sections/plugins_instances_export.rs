use crate::*;

/// 真实启动：版本 JSON -> LaunchPlan -> 游戏运行（M0 已接入）。
/// Android：进程内 JVM + 显示桥（SurfaceView + EGL，v0.1.5 游戏显示接入）；
/// 桌面：JVM 子进程。JVM pack 缺失时返回 `RUNTIME_MISSING:<major>`，UI 自动触发下载。
/// instance_id 有值时启动到实例隔离目录（FCL 版本隔离语义）。
#[tauri::command]
pub(crate) async fn launch_game(
    version_id: String,
    instance_id: Option<String>,
    quick_play_server: Option<String>,
    ui_lang: Option<String>,
    system_lang: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let running = {
        #[cfg(target_os = "android")]
        {
            crate::game_bridge::game_running()
        }
        #[cfg(not(target_os = "android"))]
        {
            state
                .game_pid
                .lock()
                .map_err(|_| "内部状态锁异常")?
                .is_some()
        }
    };
    if running {
        launcher_log("Java 版启动被拒：已有游戏进程在运行");
        return Err("已有游戏进程在运行，请先停止后再启动".to_string());
    }
    let requested_version_id = version_id;
    let version_id = resolve_instance_version(&requested_version_id, instance_id.as_deref());
    if version_id != requested_version_id {
        launcher_log(&format!(
            "实例自动解析加载器版本：{requested_version_id} -> {version_id}（instance={instance_id:?}）"
        ));
    }
    quartz_core::crash::mark_session_start("java", &version_id);
    quartz_core::playtime::record_session_start(instance_id.as_deref().unwrap_or(&version_id));
    // v0.2.77：启动请求落盘 —— 此前 Java 链只有 launch-*.log（:game 进程
    // stdout 重定向，spawn 成功才存在），「点了启动但没走到 spawn」的失败
    // （预检 / 下载 / 门控 / 快速启动版本不支持）在日志页无据可查。
    launcher_log(&format!(
        "Java 版启动请求：v{version_id}（instance={instance_id:?}，quickPlay={quick_play_server:?}）"
    ));
    // v0.2.43：启动阶段事件链（launch://progress）——用户在主页可见当前阶段。
    emit_launch_phase(&app, "plan", "准备启动", 5.0, &version_id);
    // v0.2.38：服务器快速启动版本门控 —— --quickPlayServer 为 1.20+（旧式
    // 版本号）与 26.x（新版式）语法，更老版本直接报错（否则静默不带参启动，
    // 用户以为已连接）。
    if let Some(qs) = quick_play_server
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let qp_ver = meta::resolve_version_chain(&version_id)
            .map(|r| r.base_id)
            .unwrap_or_else(|_| version_id.clone());
        if !supports_quick_play(&qp_ver) {
            return Err(format!(
                "版本 {version_id} 不支持服务器快速启动（需 1.20+ / 26.x）：{qs}"
            ));
        }
    }
    // v0.2.45：MC 26.3+ SDL3 全量适配（LWJGL 3.4.1 运行时 + libSDL3 + 官方
    // org.libsdl.app Java 层 + GameSdlActivity 透明窗口）—— v0.2.44 的拦截
    // 改为运行时保障：ensure 幂等下载校验（runtime-assets/lwjgl34-sdl-aarch64.zip），
    // 成功则 build_plan_for 自动切 merged jar（classpath 携带 org.lwjgl.sdl），
    // spec.sdl=true 驱动 :game 侧 SDL 窗口管线；失败保留可执行指引。
    // iOS（M-i0）：SDL pack（lwjgl34-sdl-aarch64.zip）是 Android bionic 产物，
    // 下载到 iOS 也无法 dlopen —— 26.3+ 在 iOS 上先给明确门控说明（M-i2 接
    // Prisma sdl3_hook.m 同款通路后再解除，见 docs/IOS-ADAPTATION-PLAN.md §5）。
    let mut sdl_available = false;
    #[cfg(target_os = "ios")]
    if quartz_core::sdl::needs_sdl(&version_id) {
        sdl_available = true;
        let _ = app.emit(
            "launch://log",
            &LaunchLog {
                source: "quartz".into(),
                line: "[quartz] iOS SDL3 + SPVC 运行时就绪（LWJGL 3.4.1 + libSDL3.dylib + spirv-cross，适配 MC 26.3+/26.4）".into(),
            },
        );
    }
    #[cfg(not(target_os = "ios"))]
    if quartz_core::sdl::needs_sdl(&version_id) {
        emit_launch_phase(&app, "sdl", "检查 SDL3 运行时（MC 26.3+）", 20.0, "");
        match quartz_core::sdl::ensure_installed().await {
            Ok(()) => {
                sdl_available = true;
                let _ = app.emit(
                    "launch://log",
                    &LaunchLog {
                        source: "quartz".into(),
                        line:
                            "[quartz] SDL3 运行时就绪（LWJGL 3.4.1 + libSDL3，26.3 起 GLFW→SDL3）"
                                .into(),
                    },
                );
            }
            Err(e) => {
                return Err(format!(
                    "MC {version_id} 需要 SDL3 运行时，但获取失败：{e}\n可稍后重试，或改用 26.2 及以下版本。"
                ));
            }
        }
    }
    // v0.2.38：外置登录账号启动前自动补装 authlib-injector agent —— 此前
    // 只依赖用户手动点「下载 agent」，漏点则 -javaagent 指向不存在的 jar，
    // JVM 直接起不来（用户视角 =「外置登录用不了」）。
    if let Ok(Some(acc)) = auth::active_account() {
        // v0.2.42：本地皮肤账号同样需要 authlib-injector（-javaagent 指向本机
        // 皮肤服务），与外置登录共用补装逻辑。
        let needs_agent = matches!(acc.kind, auth::AccountKind::Authlib) || acc.skin.is_some();
        if needs_agent && !auth::authlib::injector_jar().exists() {
            let _ = app.emit(
                "launch://log",
                &LaunchLog {
                    source: "quartz".into(),
                    line: "[quartz] 外置登录账号：authlib-injector agent 未就绪，自动下载…".into(),
                },
            );
            let client = meta::http_client();
            let ver = auth::authlib::download_injector(&client)
                .await
                .map_err(|e| {
                    format!(
                        "authlib-injector agent 下载失败：{e}（外置登录必需，可在账户页手动重试）"
                    )
                })?;
            let _ = app.emit(
                "launch://log",
                &LaunchLog {
                    source: "quartz".into(),
                    line: format!("[quartz] authlib-injector agent 就绪（{ver}）"),
                },
            );
        }
    }
    // v0.2.56：外置登录令牌启动前轮换 + 皮肤同步（launch-1796446345 根因：
    // littleskin accessToken 72h 有效期、启动器从不刷新 —— 过期 47h 后游戏内
    // InvalidCredentialsException「Failed to fetch user properties」→ 第三方
    // 账号无皮肤/进不了正版服）。刷新失败不阻塞启动（离线/服务器不可达时
    // 照常进游戏，仅失去会话语义），但错误文案给出明确自救动作。
    let mut authlib_prefetched: Option<String> = None;
    {
        let needs_auth = auth::active_account()
            .ok()
            .flatten()
            .map(|acc| matches!(acc.kind, auth::AccountKind::Authlib))
            .unwrap_or(false);
        if needs_auth {
            if let Ok(Some(acc)) = auth::active_account() {
                let client = meta::http_client();
                if let Some(server) = acc.authlib_server.as_deref() {
                    if let Some(b64) = auth::authlib::prefetch_metadata_b64(&client, server).await {
                        authlib_prefetched = Some(b64);
                        let _ = app.emit(
                            "launch://log",
                            &LaunchLog {
                                source: "quartz".into(),
                                line: "[quartz] 已预取外置登录服务器元数据（yggdrasil prefetched）".into(),
                            },
                        );
                    }
                }
                match auth::authlib::ensure_fresh_token(&client, &acc).await {
                    Ok(updated) => {
                        // 尽力而为皮肤同步（公开 profile 纹理 → 本地 PNG + 模型回写；
                        // 3D 预览与账号卡即时生效，失败仅提示不阻塞）。
                        let skin_synced = auth::authlib::sync_account_skin(&client, &updated)
                            .await
                            .is_some();
                        if auth::add_account(updated).is_ok() {
                            let _ = app.emit(
                                "launch://log",
                                &LaunchLog {
                                    source: "quartz".into(),
                                    line: if skin_synced {
                                        "[quartz] 外置登录令牌已自动轮换，皮肤已同步（yggdrasil）"
                                            .into()
                                    } else {
                                        "[quartz] 外置登录令牌已自动轮换（yggdrasil refresh）"
                                            .into()
                                    },
                                },
                            );
                        }
                    }
                    Err(e) => {
                        let _ = app.emit(
                            "launch://log",
                            &LaunchLog {
                                source: "quartz".into(),
                                line: format!(
                                    "[quartz] 外置登录令牌校验失败：{e}；游戏将使用现有凭据继续启动"
                                ),
                            },
                        );
                    }
                }
            }
        }
    }
    #[cfg(target_os = "android")]
    {
        // v0.2.51：旧版 LWJGL pack（修订版<3，缺 GLFW 3.4 API → MC 26.2
        // glfwPlatformSupported 闪退）在装配启动计划**之前**清理并阻塞重下
        //（4.3MB，进度照常上报）—— build_plan_for 读 classes_jar() 必须看到
        // 新包，先删后装再装配，杜绝「计划里的 jar 已被删」竞态。
        let _ = lwjgl::upgrade_in_place();
        ensure_lwjgl_pack(&app).await?;
    }
    #[cfg(target_os = "ios")]
    {
        ensure_ios_runtime_and_renderer(&app).await?;
    }
    let skip_integrity = settings::skip_integrity_check();
    if skip_integrity {
        launcher_log(&format!(
            "Java 启动跳过完整性校验（用户已开启「跳过完整性校验」）：v{version_id}"
        ));
        let _ = app.emit(
            "launch://log",
            &LaunchLog {
                source: "quartz".into(),
                line: "[quartz] 已开启「跳过完整性校验」，跳过启动前客户端/依赖库/资源文件校验".into(),
            },
        );
    } else {
        emit_launch_phase(&app, "integrity", "校验游戏文件完整性", 10.0, &version_id);
        let _ = app.emit(
            "launch://log",
            &LaunchLog {
                source: "quartz".into(),
                line: "[quartz] 正在校验游戏文件完整性（客户端 JAR / 依赖库 / 资源文件）…".into(),
            },
        );
        // 客户端主 JAR 校验放在 build_plan_for 之前，缺失或 SHA-1 损坏时自动修复后再装配计划。
        ensure_client_jar_ready(&version_id, &app).await?;
    }
    let (version, mut plan, major) = build_plan_for(
        &version_id,
        instance_id.as_deref(),
        quick_play_server
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty()),
        sdl_available,
    )?;
    if let Some(b64) = authlib_prefetched {
        plan.jvm_args
            .insert(0, format!("-Dauthlibinjector.yggdrasil.prefetched={b64}"));
    }
    emit_launch_phase(&app, "plan", "装配启动计划", 15.0, &version_id);
    if !runtime::is_installed(major) {
        return Err(format!("RUNTIME_MISSING:{major}"));
    }
    // 启动前完整性校验（参考 HMCL/PCL2/FCL）：校验依赖库（SHA-1/大小）与资源索引及对象（大小），
    // 缺失或损坏则自动补全；若用户开启「跳过完整性校验」则跳过此步。
    if !skip_integrity {
        ensure_libraries_ready(&version_id, &app).await?;
        ensure_assets_ready(&version_id, &app).await?;
        let _ = app.emit(
            "launch://log",
            &LaunchLog {
                source: "quartz".into(),
                line: "[quartz] 游戏文件完整性校验通过".into(),
            },
        );
    }
    #[cfg(target_os = "android")]
    {
        emit_launch_phase(&app, "renderer", "检查渲染层", 45.0, "");
        ensure_renderer(&app).await?;
        // v0.2.17：骁龙（KGSL）+ zink 时预取 Turnip 开源驱动包
        //（不阻塞失败，探针层面有完整兑底链）
        emit_launch_phase(&app, "renderer", "检查 Turnip 驱动包", 60.0, "");
        ensure_turnip_pack(&app).await;
        // 显示桥落位（:game 进程 dlopen）：覆盖 Pojav APK 提取的旧 C 版 pojavexec
        //（jar↔so 错位根因）。
        let _ = &state;
        game_bridge::ensure_bridge_lib()?;
        // tagged-pointer 兼容层落盘（:game 进程 dlopen 用，Android 12+ GC SIGABRT 修复）
        if ensure_tagfix_lib().is_none() {
            eprintln!("[quartz] tagfix 落盘失败（Android 12+ 可能 GC abort）");
        }
    }
    std::fs::create_dir_all(&plan.working_dir).ok();
    std::fs::create_dir_all(&plan.natives_dir).ok();
    // 启动前自动同步游戏语言（覆盖 Android/iOS/桌面端所有 Java 启动链，写入实际 --gameDir 的 options.txt）
    {
        let lang_mode = settings::effective_game_lang_sync();
        if lang_mode != "off" {
            let native_locale: Option<String> = {
                #[cfg(target_os = "ios")]
                {
                    ios_bridge::preferred_locale()
                }
                #[cfg(not(target_os = "ios"))]
                {
                    std::env::var("LC_ALL")
                        .ok()
                        .filter(|v| !v.trim().is_empty())
                        .or_else(|| std::env::var("LANG").ok().filter(|v| !v.trim().is_empty()))
                }
            };
            let chosen_tag = if lang_mode == "system" {
                native_locale
                    .or_else(|| system_lang.clone())
                    .or_else(|| ui_lang.clone())
            } else {
                ui_lang
                    .clone()
                    .or_else(|| system_lang.clone())
                    .or(native_locale)
            };
            if let Some(tag) = chosen_tag {
                let gdir = plan.working_dir.to_string_lossy().into_owned();
                if let Some(code) = quartz_core::lang::ensure_options_lang_for_version(
                    &gdir,
                    &tag,
                    &version_id,
                    &lang_mode,
                ) {
                    let msg = format!(
                        "[quartz] 游戏语言自动同步: {code}（模式: {lang_mode}，版本: {version_id}）"
                    );
                    launcher_log(&msg);
                    let _ = app.emit(
                        "launch://log",
                        &LaunchLog {
                            source: "quartz".into(),
                            line: msg,
                        },
                    );
                }
            }
        }
    }
    // 启动前自动执行 Mod 依赖与 MC 版本冲突预检（日志预警，不阻断用户显式启动）
    {
        let mods_dir = plan.working_dir.join("mods");
        if mods_dir.is_dir() {
            let vid_for_check = version_id.clone();
            if let Ok(report) = tokio::task::spawn_blocking(move || {
                quartz_core::mod_manager::preflight_mods(&mods_dir, &vid_for_check)
            })
            .await
            {
                if !report.ok {
                    let total_issues = report.missing_dependencies.len()
                        + report.version_conflicts.len()
                        + report.duplicate_mod_ids.len();
                    let summary = format!(
                        "[quartz] Mod 预检发现 {} 项潜在问题（缺前置 {} / 版本冲突 {} / 重复 ID {}）：",
                        total_issues,
                        report.missing_dependencies.len(),
                        report.version_conflicts.len(),
                        report.duplicate_mod_ids.len()
                    );
                    launcher_log(&summary);
                    let _ = app.emit(
                        "launch://log",
                        &LaunchLog {
                            source: "quartz".into(),
                            line: summary,
                        },
                    );
                    for dep in report.missing_dependencies.iter().take(3) {
                        let line = format!(
                            "[quartz][mod-preflight] 缺少前置：{} 需要 {} ({})",
                            dep.mod_name, dep.required_mod_id, dep.version_range
                        );
                        launcher_log(&line);
                        let _ = app.emit("launch://log", &LaunchLog { source: "quartz".into(), line });
                    }
                    for vc in report.version_conflicts.iter().take(3) {
                        let line = format!(
                            "[quartz][mod-preflight] 版本冲突：{} 要求 MC {}（当前 {}）",
                            vc.mod_name, vc.expected_mc, vc.actual_mc
                        );
                        launcher_log(&line);
                        let _ = app.emit("launch://log", &LaunchLog { source: "quartz".into(), line });
                    }
                    for dup in report.duplicate_mod_ids.iter().take(2) {
                        let line = format!("[quartz][mod-preflight] 重复 Mod ID：{dup}");
                        launcher_log(&line);
                        let _ = app.emit("launch://log", &LaunchLog { source: "quartz".into(), line });
                    }
                }
            }
        }
    }
    // 启动前自动备份最近游玩的世界存档（最多最近 3 个世界、每个保留最近 3 份，超大世界自动跳过）
    {
        let saves_dir = plan.working_dir.join("saves");
        if saves_dir.is_dir() {
            if let Ok(backed) = tokio::task::spawn_blocking(move || {
                quartz_core::saves::auto_backup_recent_saves(&saves_dir, 3, 3)
            })
            .await
            {
                if backed > 0 {
                    let msg = format!(
                        "[quartz] 启动前已自动备份 {} 个最近游玩的世界存档",
                        backed
                    );
                    launcher_log(&msg);
                    let _ = app.emit(
                        "launch://log",
                        &LaunchLog {
                            source: "quartz".into(),
                            line: msg,
                        },
                    );
                }
            }
        }
    }
    // Legacy Forge 1.5.2 的 FML 会尝试从已失效的 files.minecraftforge.net/fmllibs/ 下载
    // deobfuscation_data_1.5.2.zip 并因校验失败黑屏退出；启动前从可用镜像预落盘。
    if quartz_core::modkit::forge_installer::is_legacy_forge_1_5_2(&version_id) {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .unwrap_or_default();
        match quartz_core::modkit::forge_installer::ensure_legacy_fml_1_5_2_deobf(
            &plan.working_dir,
            &client,
        )
        .await
        {
            Ok(true) => {
                let msg = format!(
                    "已从镜像预下载并校验 FML 1.5.2 所需 deobfuscation_data_1.5.2.zip -> {}",
                    plan.working_dir.join("lib/deobfuscation_data_1.5.2.zip").display()
                );
                quartz_core::eventlog::event("INST", &msg);
                let _ = app.emit(
                    "launch://log",
                    &LaunchLog {
                        source: "quartz".into(),
                        line: format!("[quartz] {msg}"),
                    },
                );
            }
            Ok(false) => {
                quartz_core::eventlog::event(
                    "INST",
                    &format!(
                        "FML 1.5.2 deobfuscation_data_1.5.2.zip 已就绪：{}",
                        plan.working_dir.join("lib/deobfuscation_data_1.5.2.zip").display()
                    ),
                );
            }
            Err(e) => {
                let msg = format!("预下载 deobfuscation_data_1.5.2.zip 失败：{e}");
                quartz_core::eventlog::warn("INST", &msg);
                let _ = app.emit(
                    "launch://log",
                    &LaunchLog {
                        source: "quartz".into(),
                        line: format!("[quartz] WARN: {msg}"),
                    },
                );
            }
        }
        // MC 1.5.2 (pre-1.6) 不解析 --gameDir，FMLRelauncher.setupHome 调用
        // Minecraft.getAppDir("minecraft")，按 System.getProperty("user.home") 拼接：
        // - macOS/iOS: <user.home>/Library/Application Support/minecraft/lib/
        // - Linux/Android: <user.home>/.minecraft/lib/
        // 显式注入 -Duser.home=<working_dir> 并同步拷贝至候选路径（含原 $HOME）。
        let mut homes = vec![plan.working_dir.clone()];
        if let Ok(h) = std::env::var("HOME") {
            if !h.is_empty() {
                homes.push(std::path::PathBuf::from(h));
            }
        }
        let synced = quartz_core::modkit::forge_installer::sync_legacy_fml_1_5_2_deobf_to_app_dirs(
            &plan.working_dir,
            &homes,
        );
        quartz_core::eventlog::event(
            "INST",
            &format!("FML 1.5.2 deobf 已同步至 {} 个 pre-1.6 appDir 候选路径", synced.len()),
        );
        if !plan.jvm_args.iter().any(|a| a.starts_with("-Duser.home=")) {
            plan.jvm_args
                .push(format!("-Duser.home={}", plan.working_dir.display()));
        }
    }
    apply_upscale_env_current_process();
    emit_launch_phase(&app, "launch", "正在启动游戏进程", 75.0, &version_id);

    #[cfg(target_os = "android")]
    {
        // 持久化启动日志（:game 进程直写本文件，主进程 tail 转发到 WebView）
        let logs_dir = paths::game_root().join("logs");
        let _ = std::fs::create_dir_all(&logs_dir);
        if !plan.jvm_args.iter().any(|a| a.starts_with("-XX:ErrorFile=")) {
            plan.jvm_args.push(format!(
                "-XX:ErrorFile={}",
                logs_dir.join("hs_err_%p.log").display()
            ));
        }
        let log_path = logs_dir.join(format!(
            "launch-{}.log",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0)
        ));
        let log_file: Arc<Mutex<Option<std::fs::File>>> =
            Arc::new(Mutex::new(std::fs::File::create(&log_path).ok()));
        if let Ok(mut guard) = log_file.lock() {
            if let Some(f) = guard.as_mut() {
                use std::io::Write;
                let _ = writeln!(
                    f,
                    "==== Quartz launch {version_id} (java {major}, :game process) ===="
                );
                let _ = writeln!(
                    f,
                    "mode: separate :game process JVM + quartz-bridge (Rust display bridge)"
                );
                let _ = writeln!(f, "main_class: {}", plan.main_class);
                let _ = writeln!(f, "---- jvm options ({} 个) ----", plan.jvm_args.len());
                for a in &plan.jvm_args {
                    let _ = writeln!(f, "  {a}");
                }
                let _ = writeln!(f, "---- game args ({} 个) ----", plan.game_args.len());
                for a in &plan.game_args {
                    let _ = writeln!(f, "  {a}");
                }
                let _ = f.flush();
            }
        }
        let _ = app.emit(
            "launch://log",
            &LaunchLog {
                source: "quartz".into(),
                line: format!(
                    "[quartz] 启动模式：:game 独立进程 JVM + Rust 显示桥（{version_id}）"
                ),
            },
        );
        game_bridge::launch_via_game_process(
            version_id.clone(),
            plan,
            major,
            app.clone(),
            log_file,
            &log_path,
        )?;
        return Ok(());
    }

    // iOS：同进程 JLI_Launch（无独立进程，fork 禁止；QuartzIosBridge.m 装载）。
    // M-i0 契约层：JRE pack 就位即可验证 JVM/签名/运行时根因；渲染链 M-i2。
    // 日志文件独立创建（Android 的 log_path/log_file 在其 cfg 块内，iOS 不可见）。
    #[cfg(target_os = "ios")]
    {
        use std::io::Write;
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
        // 让出调度并留出短暂刷新窗口，确保前端先收到 launch://progress 更新
        // 再进入阻塞式 ObjC/JIT 握手，避免界面视觉停留在 2%「装配启动计划」。
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
        let version_id_for_ios = version_id.clone();
        let app_for_ios = app.clone();
        let log_path_for_ios = log_path.clone();
        tokio::task::spawn_blocking(move || {
            ios_bridge::launch_in_process(
                version_id_for_ios,
                plan,
                major,
                app_for_ios,
                log_file,
                &log_path_for_ios,
            )
        })
        .await
        .map_err(|e| format!("iOS 启动线程异常：{e}"))??;
        return Ok(());
    }

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        spawn_game(
            version_id.clone(),
            plan,
            major,
            state.game_pid.clone(),
            app.clone(),
        )?;
        Ok(())
    }
}

/// 终止运行中的游戏。
/// Android（:game 独立进程）：向服务发 MSG_STOP，进程自杀，UI 由 binder
/// death 回调恢复；桌面：SIGKILL 游戏子进程；iOS：同进程 JVM 无法 SIGKILL
/// （会带走启动器自身），M-i0 返回未终止 + 提示（M-i1 接优雅退出通道）。
#[tauri::command]
pub(crate) fn stop_game(state: State<'_, AppState>, app: AppHandle) -> Result<bool, String> {
    let _ = quartz_core::playtime::record_session_end();
    #[cfg(target_os = "android")]
    {
        let _ = &state;
        let _ = &app;
        if crate::game_bridge::game_running() {
            crate::game_bridge::stop_game_process();
            return Ok(true);
        }
        return Ok(false);
    }
    #[cfg(target_os = "ios")]
    {
        let _ = &state;
        let _ = &app;
        ios_bridge::stop_game()
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let _ = &app;
        let pid = state.game_pid.lock().map_err(|_| "内部状态锁异常")?.take();
        match pid {
            Some(pid) => {
                #[cfg(unix)]
                unsafe {
                    libc::kill(pid as libc::pid_t, libc::SIGKILL);
                }
                Ok(true)
            }
            None => Ok(false),
        }
    }
}

/// 桥接跨平台统一后端 `quartz-app` 到 Tauri 事件总线。
pub(crate) struct TauriEventSink(tauri::AppHandle);

impl quartz_app::EventSink for TauriEventSink {
    fn emit(&self, event: &str, payload: serde_json::Value) {
        let _ = self.0.emit(event, payload);
    }
}

/// 跨平台统一后端分发命令（与 iOS `qz_uikit_dispatch` 共享同一套 `quartz-app` 实现）。
#[tauri::command]
pub(crate) async fn quartz_dispatch(
    app: tauri::AppHandle,
    cmd: String,
    args: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let sink = TauriEventSink(app);
    quartz_app::dispatch(&cmd, args.unwrap_or(serde_json::Value::Null), &sink).await
}

/// 导出实例为 Modrinth (`.mrpack`)、CurseForge (`manifest.json` + `overrides/`)
/// 或 MultiMC/Prism (`instance.cfg` + `mmc-pack.json` + `.minecraft/`) 整合包，
/// 默认落盘到 `<game_root>/exports/<name>.(mrpack|zip)`。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn export_modpack_cmd(
    version_id: String,
    instance_id: Option<String>,
    pack_name: Option<String>,
    format: Option<String>,
    pack_version: Option<String>,
    author: Option<String>,
    summary: Option<String>,
    files: Option<Vec<String>>,
    loader_kind: Option<String>,
    loader_version: Option<String>,
) -> Result<serde_json::Value, String> {
    let inst_dir = match instance_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(id) => paths::game_root().join("instances").join(id),
        None => paths::version_dir(&version_id),
    };
    let fmt = quartz_core::game::modpack::ExportFormat::parse(format.as_deref());
    let name = pack_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&version_id)
        .to_string();
    let safe_name: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' { c } else { '_' })
        .collect();
    let ext = fmt.extension();
    let out_path = paths::game_root()
        .join("exports")
        .join(format!("{safe_name}.{ext}"));
    let pack_version = pack_version.unwrap_or_else(|| "1.0.0".to_string());
    let author = author.unwrap_or_default();
    let summary_text = summary.unwrap_or_default();
    let res = tokio::task::spawn_blocking(move || {
        quartz_core::game::modpack::export_modpack(
            &inst_dir,
            &quartz_core::game::modpack::ExportModpackOptions {
                format: fmt,
                mc_version: &version_id,
                loader_kind: loader_kind.as_deref(),
                loader_version: loader_version.as_deref(),
                pack_name: &name,
                pack_version: &pack_version,
                author: &author,
                summary: &summary_text,
                include_entries: files.as_deref(),
            },
            &out_path,
        )
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("整合包导出线程异常：{e}"))??;
    Ok(json!({
        "outputPath": res.output_path,
        "format": res.format,
        "formatLabel": res.format.label(),
        "fileCount": res.file_count,
        "totalBytes": res.total_bytes,
    }))
}


// ---------------------------------------------------------------------------
// Wave 1：模组批量查新/升级 + 启动前依赖冲突预检 + 存档自动备份/回滚/level.dat/数据包
// ---------------------------------------------------------------------------

pub(crate) fn resolve_instance_game_dir(instance_id: Option<&str>, version_id: Option<&str>) -> PathBuf {
    if let Some(id) = instance_id.map(str::trim).filter(|s| !s.is_empty()) {
        if id == "__sunrise__" {
            return paths::game_root().join("sunrise").join("game");
        }
        return paths::game_root().join("instances").join(id);
    }
    if let Some(v) = version_id.map(str::trim).filter(|s| !s.is_empty()) {
        return paths::version_dir(v);
    }
    paths::game_root()
}

/// 批量调用 Modrinth API 检查实例 `mods/` 下所有 `.jar` 的可升级版本。
#[tauri::command]
pub(crate) async fn check_mod_updates_cmd(
    instance_id: Option<String>,
    version_id: String,
    loader: Option<String>,
) -> Result<Vec<quartz_core::mod_manager::ModUpdateItem>, String> {
    let mods_dir = resolve_instance_game_dir(instance_id.as_deref(), Some(&version_id)).join("mods");
    quartz_core::mod_manager::check_mod_updates(&mods_dir, &version_id, loader.as_deref())
        .await
        .map_err(|e| e.to_string())
}

/// 一键批量应用模组更新（旧版自动备份至 `mods/.backup/<timestamp>/`）。
#[tauri::command]
pub(crate) async fn apply_mod_updates_cmd(
    instance_id: Option<String>,
    version_id: Option<String>,
    items: Vec<quartz_core::mod_manager::ModUpdateItem>,
) -> Result<quartz_core::mod_manager::ModUpdateApplySummary, String> {
    let mods_dir = resolve_instance_game_dir(instance_id.as_deref(), version_id.as_deref()).join("mods");
    quartz_core::mod_manager::apply_mod_updates(&mods_dir, &items)
        .await
        .map_err(|e| e.to_string())
}

/// 启动前解析 `mods/*.jar` 内的 `fabric.mod.json` / `mods.toml` / `neoforge.mods.toml`，
/// 检测缺失前置、重复 Mod ID 与 MC 版本冲突。
#[tauri::command]
pub(crate) async fn preflight_mods_cmd(
    instance_id: Option<String>,
    version_id: String,
) -> Result<quartz_core::mod_manager::ModPreflightReport, String> {
    let mods_dir = resolve_instance_game_dir(instance_id.as_deref(), Some(&version_id)).join("mods");
    tokio::task::spawn_blocking(move || quartz_core::mod_manager::preflight_mods(&mods_dir, &version_id))
        .await
        .map_err(|e| format!("模组预检线程异常：{e}"))
}

/// 列出实例 `saves/` 下的全部世界详情（含 `level.dat` 预览、备份数、数据包数）。
#[tauri::command]
pub(crate) async fn list_saves_detailed_cmd(
    instance_id: Option<String>,
    version_id: Option<String>,
) -> Result<Vec<quartz_core::saves::SaveWorldInfo>, String> {
    let saves_dir = resolve_instance_game_dir(instance_id.as_deref(), version_id.as_deref()).join("saves");
    tokio::task::spawn_blocking(move || quartz_core::saves::list_saves_detailed(&saves_dir))
        .await
        .map_err(|e| format!("读取存档列表异常：{e}"))
}

/// 手动备份单个世界（自动轮转保留最近 3 份）。
#[tauri::command]
pub(crate) async fn backup_save_cmd(
    instance_id: Option<String>,
    version_id: Option<String>,
    world_folder: String,
    max_keep: Option<usize>,
) -> Result<quartz_core::saves::SaveBackupInfo, String> {
    let saves_dir = resolve_instance_game_dir(instance_id.as_deref(), version_id.as_deref()).join("saves");
    let keep = max_keep.unwrap_or(3).max(1);
    tokio::task::spawn_blocking(move || quartz_core::saves::backup_save(&saves_dir, &world_folder, keep))
        .await
        .map_err(|e| format!("存档备份线程异常：{e}"))?
        .map_err(|e| e.to_string())
}

/// 列出指定世界的备份历史。
#[tauri::command]
pub(crate) async fn list_save_backups_cmd(
    instance_id: Option<String>,
    version_id: Option<String>,
    world_folder: String,
) -> Result<Vec<quartz_core::saves::SaveBackupInfo>, String> {
    let saves_dir = resolve_instance_game_dir(instance_id.as_deref(), version_id.as_deref()).join("saves");
    tokio::task::spawn_blocking(move || quartz_core::saves::list_save_backups(&saves_dir, &world_folder))
        .await
        .map_err(|e| format!("读取备份列表异常：{e}"))
}

/// 从指定备份 zip 一键回滚存档。
#[tauri::command]
pub(crate) async fn restore_save_backup_cmd(
    instance_id: Option<String>,
    version_id: Option<String>,
    world_folder: String,
    backup_file: String,
) -> Result<(), String> {
    let saves_dir = resolve_instance_game_dir(instance_id.as_deref(), version_id.as_deref()).join("saves");
    tokio::task::spawn_blocking(move || {
        quartz_core::saves::restore_save_backup(&saves_dir, &world_folder, &backup_file)
    })
    .await
    .map_err(|e| format!("回滚存档线程异常：{e}"))?
    .map_err(|e| e.to_string())
}

/// 列出单世界 `datapacks/` 下的数据包。
#[tauri::command]
pub(crate) async fn list_save_datapacks_cmd(
    instance_id: Option<String>,
    version_id: Option<String>,
    world_folder: String,
) -> Result<Vec<quartz_core::saves::SaveDatapackEntry>, String> {
    let saves_dir = resolve_instance_game_dir(instance_id.as_deref(), version_id.as_deref()).join("saves");
    tokio::task::spawn_blocking(move || quartz_core::saves::list_save_datapacks(&saves_dir, &world_folder))
        .await
        .map_err(|e| format!("读取数据包列表异常：{e}"))
}

/// 切换单世界数据包启用/禁用状态。
#[tauri::command]
pub(crate) async fn toggle_save_datapack_cmd(
    instance_id: Option<String>,
    version_id: Option<String>,
    world_folder: String,
    datapack_name: String,
) -> Result<String, String> {
    let saves_dir = resolve_instance_game_dir(instance_id.as_deref(), version_id.as_deref()).join("saves");
    tokio::task::spawn_blocking(move || {
        quartz_core::saves::toggle_save_datapack(&saves_dir, &world_folder, &datapack_name)
    })
    .await
    .map_err(|e| format!("切换数据包线程异常：{e}"))?
    .map_err(|e| e.to_string())
}

// ---- Wave 3：servers.dat NBT 读写、真实 Server List Ping 与实例游玩时长 ----

#[tauri::command]
pub(crate) async fn list_servers_cmd(
    instance_id: Option<String>,
    version_id: Option<String>,
) -> Result<Vec<quartz_core::servers::ServerEntry>, String> {
    let dir = resolve_instance_game_dir(instance_id.as_deref(), version_id.as_deref());
    tokio::task::spawn_blocking(move || quartz_core::servers::list_servers(&dir))
        .await
        .map_err(|e| format!("读取服务器列表异常：{e}"))
}

#[tauri::command]
pub(crate) async fn add_server_cmd(
    instance_id: Option<String>,
    version_id: Option<String>,
    name: String,
    ip: String,
) -> Result<Vec<quartz_core::servers::ServerEntry>, String> {
    let dir = resolve_instance_game_dir(instance_id.as_deref(), version_id.as_deref());
    tokio::task::spawn_blocking(move || quartz_core::servers::add_server(&dir, &name, &ip))
        .await
        .map_err(|e| format!("保存服务器异常：{e}"))?
}

#[tauri::command]
pub(crate) async fn remove_server_cmd(
    instance_id: Option<String>,
    version_id: Option<String>,
    ip: String,
) -> Result<Vec<quartz_core::servers::ServerEntry>, String> {
    let dir = resolve_instance_game_dir(instance_id.as_deref(), version_id.as_deref());
    tokio::task::spawn_blocking(move || quartz_core::servers::remove_server(&dir, &ip))
        .await
        .map_err(|e| format!("移除服务器异常：{e}"))?
}

#[tauri::command]
pub(crate) async fn ping_server_cmd(
    ip: String,
) -> Result<quartz_core::servers::ServerPingResult, String> {
    tokio::task::spawn_blocking(move || quartz_core::servers::ping_server(&ip))
        .await
        .map_err(|e| format!("服务器状态探测异常：{e}"))
}

#[tauri::command]
pub(crate) fn get_playtime_map_cmd() -> std::collections::BTreeMap<String, quartz_core::playtime::PlaytimeRecord> {
    quartz_core::playtime::get_all_playtime()
}
