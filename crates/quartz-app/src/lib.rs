//! `quartz-app` —— Quartz 启动器跨平台统一后端层（iOS / Android / Desktop 共享）。
//!
//! 设计目标：
//! - 消除 iOS（`quartz-uikit-ffi`）与 Android/Desktop（`shell-tauri`）之间的后端实现分裂；
//! - 零 Tauri / 零 UIKit / 零 JNI 依赖，所有业务编排、启动管线与数据契约收敛于单一 Rust crate；
//! - 统一命令协议 `dispatch(cmd, args, sink)` + 事件抽象 `EventSink` + 显式 `PlatformLimits`，
//!   覆盖主流启动器（PCL2 / HMCL / FCL / Zalith / Modrinth）全部核心能力。

pub mod accounts;
pub mod controls;
pub mod diagnostics;
pub mod downloads;
pub mod events;
pub mod graphics;
pub mod input;
pub mod instances;
pub mod ios;
pub mod launch;
pub mod modpacks;
pub mod multiplayer;
pub mod servers;
pub mod settings;

pub use events::{EventSink, FnSink, NoopSink};
use serde_json::{json, Value};

/// 当前统一后端支持的全部命令清单（可通过 `app.capabilities` 查询，便于两端做特性探测）。
pub const CAPABILITIES: &[&str] = &[
    // 应用与环境
    "app.capabilities",
    "app.env",
    // 账号、正版登录、外置登录与皮肤/披风
    "accounts.list",
    "accounts.active",
    "accounts.offline_login",
    "accounts.select",
    "accounts.remove",
    "accounts.ms_login",
    "accounts.authlib_status",
    "accounts.authlib_download",
    "accounts.authlib_normalize",
    "accounts.authlib_profiles",
    "accounts.authlib_login",
    "accounts.authlib_refresh",
    "accounts.skin_get",
    "accounts.skin_set",
    "accounts.skin_clear",
    "accounts.cape_set",
    "accounts.cape_clear",
    "accounts.skin_server_ensure",
    "accounts.skin_server_stop",
    // 版本、资产与加载器
    "versions.manifest",
    "versions.installed",
    "versions.install",
    "versions.assets_status",
    "versions.repair_assets",
    "loaders.list",
    "loaders.install",
    // 实例与内容管理
    "instances.list",
    "instances.get",
    "instances.create",
    "instances.delete",
    "instances.rename",
    "instances.duplicate",
    "instances.select",
    "instances.set_memory",
    "instances.set_renderer",
    "content.list",
    "content.toggle",
    "content.delete",
    "content.read_screenshot",
    // 整合包
    "modpacks.inspect",
    "modpacks.install_mrpack",
    // Modrinth / CurseForge 资源平台
    "modrinth.search",
    "modrinth.project",
    "modrinth.versions",
    "modrinth.install",
    "curseforge.search",
    "curseforge.project",
    "curseforge.versions",
    "curseforge.install",
    // Sunrise (.smod) / Horizon (.hmod) / NCLR (.hmod WASM) 模组源
    "native_mods.search",
    "native_mods.project",
    "native_mods.versions",
    "native_mods.install",
    // 服务器收藏与 SLP 测速
    "servers.list",
    "servers.add",
    "servers.remove",
    "servers.ping",
    // 设置、镜像、运行时与渲染器
    "settings.get",
    "settings.update",
    "mirrors.get",
    "mirrors.set",
    "java.status",
    "java.download",
    "renderers.list",
    "renderers.set_active",
    "renderers.download",
    "lwjgl.status",
    "lwjgl.download",
    "horizon.status",
    "horizon.download",
    // 任务中心、存储管理、日志、崩溃分析与触控布局
    "tasks.list",
    "storage.summary",
    "storage.clear_cache",
    "logs.list",
    "logs.read",
    "crash.list",
    "crash.read",
    "crash.delete",
    "controls.list",
    "controls.read",
    "controls.write",
    "controls.delete",
    "controls.active",
    "controls.set_active",
    "controls.default",
    // 跨平台统一启动管线与平台限制
    "launch.limits",
    "launch.preflight",
    "launch.prepare",
    "launch.analyze_exit",
    // iOS 深度适配（Prisma 2 方案）
    "ios.settings_get",
    "ios.settings_update",
    "ios.jit_plan",
    "ios.resolve_renderer",
    // 跨平台 FSR 1.0 + RCAS 图形增强（Android & iOS 共享）
    "graphics.settings_get",
    "graphics.settings_update",
    // 现代控件主题、预设与导入导出
    "controls.presets",
    "controls.apply_preset",
    "controls.theme_get",
    "controls.theme_update",
    "controls.export",
    "controls.import",
    "controls.repo_list",
    "controls.repo_download",
    // 零手动配置自动联机
    "multiplayer.status",
    "multiplayer.detect_lan_port",
    "multiplayer.create_room",
    "multiplayer.join_room",
    "multiplayer.leave_room",
    // 实体键盘与鼠标外设支持
    "input.settings_get",
    "input.settings_update",
    "input.map_hid_key",
    "input.map_android_key",
];

fn req_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| format!("缺少必填参数：{key}"))
}

/// 跨平台统一命令分发入口。
///
/// - `cmd`：点分命名空间命令（例如 `"instances.list"`、`"modrinth.search"`、`"launch.prepare"`）；
/// - `args`：JSON 对象参数（无参可传 `Value::Null` 或 `{}`）；
/// - `sink`：事件下沉通道，长耗时任务会实时推送进度事件。
pub async fn dispatch(cmd: &str, args: Value, sink: &dyn EventSink) -> Result<Value, String> {
    match cmd {
        // ---- 应用与环境 ----
        "app.capabilities" => Ok(json!({
            "version": env!("CARGO_PKG_VERSION"),
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "limits": launch::platform_limits(),
            "commands": CAPABILITIES,
        })),
        "app.env" => Ok(json!({
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "root": quartz_core::paths::game_root().to_string_lossy(),
            "gameDir": quartz_core::paths::minecraft_dir().to_string_lossy(),
            "freeBytes": quartz_core::space::free_space(&quartz_core::paths::game_root()),
        })),

        // ---- 账号、微软登录、外置登录与皮肤/披风 ----
        "accounts.list" => accounts::list(),
        "accounts.active" => accounts::active(),
        "accounts.offline_login" => accounts::offline_login(req_str(&args, "name")?),
        "accounts.select" => accounts::select(req_str(&args, "uuid")?),
        "accounts.remove" => accounts::remove(req_str(&args, "uuid")?),
        "accounts.ms_login" => {
            let cid = args
                .get("clientId")
                .or_else(|| args.get("client_id"))
                .and_then(Value::as_str);
            accounts::ms_login(cid, sink).await
        }
        "accounts.authlib_status" => Ok(accounts::authlib_status()),
        "accounts.authlib_download" => accounts::authlib_download().await,
        "accounts.authlib_normalize" => accounts::authlib_normalize(
            args.get("serverUrl")
                .or_else(|| args.get("server"))
                .and_then(Value::as_str)
                .ok_or_else(|| "缺少必填参数：serverUrl".to_string())?,
        ),
        "accounts.authlib_profiles" => {
            let server = args
                .get("serverUrl")
                .or_else(|| args.get("server"))
                .and_then(Value::as_str)
                .ok_or_else(|| "缺少必填参数：serverUrl".to_string())?;
            accounts::authlib_profiles(server, req_str(&args, "username")?, req_str(&args, "password")?).await
        }
        "accounts.authlib_login" => {
            let server = args
                .get("serverUrl")
                .or_else(|| args.get("server"))
                .and_then(Value::as_str)
                .ok_or_else(|| "缺少必填参数：serverUrl".to_string())?;
            let prefer = args
                .get("preferProfile")
                .or_else(|| args.get("profile"))
                .and_then(Value::as_str);
            accounts::authlib_login(
                server,
                req_str(&args, "username")?,
                req_str(&args, "password")?,
                prefer,
            )
            .await
        }
        "accounts.authlib_refresh" => accounts::authlib_refresh(req_str(&args, "uuid")?).await,
        "accounts.skin_get" => accounts::skin_get(req_str(&args, "uuid")?),
        "accounts.skin_set" => {
            let uuid = req_str(&args, "uuid")?;
            let png = args
                .get("pngBase64")
                .or_else(|| args.get("dataUrl"))
                .and_then(Value::as_str)
                .ok_or_else(|| "缺少必填参数：pngBase64".to_string())?;
            let model = args.get("model").and_then(Value::as_str).unwrap_or("classic");
            accounts::skin_set(uuid, png, model)
        }
        "accounts.skin_clear" => accounts::skin_clear(req_str(&args, "uuid")?),
        "accounts.cape_set" => {
            let uuid = req_str(&args, "uuid")?;
            let png = args
                .get("pngBase64")
                .or_else(|| args.get("dataUrl"))
                .and_then(Value::as_str)
                .ok_or_else(|| "缺少必填参数：pngBase64".to_string())?;
            accounts::cape_set(uuid, png)
        }
        "accounts.cape_clear" => accounts::cape_clear(req_str(&args, "uuid")?),
        "accounts.skin_server_ensure" => accounts::skin_server_ensure(),
        "accounts.skin_server_stop" => Ok(accounts::skin_server_stop()),

        // ---- 版本与资产 ----
        "versions.manifest" => downloads::versions_manifest().await,
        "versions.installed" => downloads::versions_installed(),
        "versions.install" => downloads::versions_install(req_str(&args, "version")?, sink).await,
        "versions.assets_status" => downloads::assets_status(req_str(&args, "version")?),
        "versions.repair_assets" => {
            downloads::repair_assets(req_str(&args, "version")?, sink).await
        }

        // ---- 加载器 ----
        "loaders.list" => {
            let kind = req_str(&args, "kind")?;
            let mc = args
                .get("mcVersion")
                .or_else(|| args.get("mc_version"))
                .and_then(Value::as_str)
                .ok_or_else(|| "缺少必填参数：mcVersion".to_string())?;
            downloads::loaders_list(kind, mc).await
        }
        "loaders.install" => downloads::loaders_install(&args, sink).await,

        // ---- 实例 ----
        "instances.list" => instances::list(),
        "instances.get" => instances::get(req_str(&args, "id")?),
        "instances.create" => instances::create(&args),
        "instances.delete" => instances::delete(req_str(&args, "id")?),
        "instances.rename" => instances::rename(req_str(&args, "id")?, req_str(&args, "name")?),
        "instances.duplicate" => instances::duplicate(
            req_str(&args, "id")?,
            args.get("newName")
                .or_else(|| args.get("name"))
                .and_then(Value::as_str)
                .ok_or_else(|| "缺少必填参数：newName".to_string())?,
        ),
        "instances.select" => instances::select(args.get("id").and_then(Value::as_str)),
        "instances.set_memory" => {
            let id = req_str(&args, "id")?;
            let mb = args
                .get("memoryMb")
                .or_else(|| args.get("memory_mb"))
                .and_then(Value::as_u64)
                .ok_or_else(|| "缺少必填参数：memoryMb".to_string())?;
            instances::set_memory(id, mb as u32)
        }
        "instances.set_renderer" => {
            let id = req_str(&args, "id")?;
            let renderer = args.get("renderer").and_then(Value::as_str);
            instances::set_renderer(id, renderer)
        }

        // ---- 内容管理（模组/资源包/光影/存档/截图）----
        "content.list" => instances::content_list(
            req_str(&args, "kind")?,
            args.get("instanceId")
                .or_else(|| args.get("instance_id"))
                .and_then(Value::as_str),
        ),
        "content.toggle" => {
            let kind = req_str(&args, "kind")?;
            let name = req_str(&args, "name")?;
            let enable = args.get("enable").and_then(Value::as_bool);
            let inst = args
                .get("instanceId")
                .or_else(|| args.get("instance_id"))
                .and_then(Value::as_str);
            instances::content_toggle(kind, name, enable, inst)
        }
        "content.delete" => instances::content_delete(
            req_str(&args, "kind")?,
            req_str(&args, "name")?,
            args.get("instanceId")
                .or_else(|| args.get("instance_id"))
                .and_then(Value::as_str),
        ),
        "content.read_screenshot" => diagnostics::read_screenshot_data(
            req_str(&args, "name")?,
            args.get("instanceId")
                .or_else(|| args.get("instance_id"))
                .and_then(Value::as_str),
        ),

        // ---- 整合包 ----
        "modpacks.inspect" => modpacks::inspect(req_str(&args, "path")?),
        "modpacks.install_mrpack" => {
            let name = args
                .get("name")
                .or_else(|| args.get("instanceName"))
                .and_then(Value::as_str);
            modpacks::install_mrpack(req_str(&args, "path")?, name, sink).await
        }

        // ---- Modrinth / CurseForge ----
        "modrinth.search" => downloads::modrinth_search(&args).await,
        "modrinth.project" => {
            let id = args
                .get("id")
                .or_else(|| args.get("slug"))
                .and_then(Value::as_str)
                .ok_or_else(|| "缺少必填参数：id".to_string())?;
            downloads::modrinth_project(id).await
        }
        "modrinth.versions" => downloads::modrinth_versions(&args).await,
        "modrinth.install" => downloads::modrinth_install(&args, sink).await,
        "curseforge.search" => downloads::curseforge_search(&args).await,
        "curseforge.project" => {
            let id = args
                .get("projectId")
                .or_else(|| args.get("id"))
                .and_then(Value::as_i64)
                .ok_or_else(|| "缺少必填参数：projectId".to_string())?;
            downloads::curseforge_project(id).await
        }
        "curseforge.versions" => downloads::curseforge_versions(&args).await,
        "curseforge.install" => downloads::curseforge_install(&args, sink).await,
        "native_mods.search" => downloads::native_mods_search(&args).await,
        "native_mods.project" => downloads::native_mods_project(&args).await,
        "native_mods.versions" => downloads::native_mods_versions(&args).await,
        "native_mods.install" => downloads::native_mods_install(&args, sink).await,

        // ---- 服务器收藏与 SLP 测速 ----
        "servers.list" => Ok(servers::list()),
        "servers.add" => servers::add(&args),
        "servers.remove" => servers::remove(req_str(&args, "id")?),
        "servers.ping" => {
            let timeout = args
                .get("timeoutMs")
                .and_then(Value::as_u64)
                .unwrap_or(5000);
            servers::ping(req_str(&args, "address")?, timeout).await
        }

        // ---- 设置、镜像、Java、渲染器、LWJGL 与 Horizon ----
        "settings.get" => Ok(settings::get()),
        "settings.update" => settings::update(&args),
        "mirrors.get" => Ok(settings::mirrors_get()),
        "mirrors.set" => settings::mirrors_set(&args),
        "java.status" => {
            let majors: Vec<u32> = args
                .get("majors")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_u64)
                        .map(|n| n as u32)
                        .collect()
                })
                .filter(|v: &Vec<u32>| !v.is_empty())
                .unwrap_or_else(|| vec![8, 17, 21, 25]);
            Ok(settings::java_status(&majors))
        }
        "java.download" => {
            let major = args
                .get("major")
                .and_then(Value::as_u64)
                .ok_or_else(|| "缺少必填参数：major".to_string())?;
            settings::java_download(major as u32, sink).await
        }
        "renderers.list" => Ok(settings::renderers_list()),
        "renderers.set_active" => settings::renderers_set_active(req_str(&args, "id")?),
        "renderers.download" => settings::renderers_download(req_str(&args, "id")?, sink).await,
        "lwjgl.status" => Ok(settings::lwjgl_status()),
        "lwjgl.download" => settings::lwjgl_download(sink).await,
        "horizon.status" => Ok(settings::horizon_status()),
        "horizon.download" => settings::horizon_download(sink).await,

        // ---- 任务中心、存储空间、日志、崩溃与触控布局 ----
        "tasks.list" => Ok(diagnostics::tasks_list()),
        "storage.summary" => Ok(diagnostics::storage_summary()),
        "storage.clear_cache" => Ok(diagnostics::storage_clear_cache()),
        "logs.list" => Ok(diagnostics::logs_list()),
        "logs.read" => {
            let name = req_str(&args, "name")?;
            let max_lines = args
                .get("maxLines")
                .and_then(Value::as_u64)
                .unwrap_or(500) as usize;
            diagnostics::logs_read(name, max_lines)
        }
        "crash.list" => diagnostics::crash_list(),
        "crash.read" => diagnostics::crash_read(req_str(&args, "id")?),
        "crash.delete" => diagnostics::crash_delete(req_str(&args, "id")?),
        "controls.list" => diagnostics::controls_list(),
        "controls.read" => diagnostics::controls_read(req_str(&args, "id")?),
        "controls.write" => {
            let layout = args.get("layout").unwrap_or(&args);
            diagnostics::controls_write(layout)
        }
        "controls.delete" => diagnostics::controls_delete(req_str(&args, "id")?),
        "controls.active" => Ok(diagnostics::controls_active()),
        "controls.set_active" => diagnostics::controls_set_active(req_str(&args, "id")?),
        "controls.default" => diagnostics::controls_default(),
        "controls.resolve_for_screen" => {
            let id = args.get("id").and_then(Value::as_str);
            let vp: quartz_core::control_import::ViewportSpec =
                serde_json::from_value(args.clone()).unwrap_or_default();
            controls::resolve_for_screen(id, vp)
        }
        "controls.export_raw" => controls::export_raw(req_str(&args, "id")?),

        // ---- 统一游戏启动管线与平台限制 ----
        "launch.limits" => {
            serde_json::to_value(launch::platform_limits()).map_err(|e| e.to_string())
        }
        "launch.preflight" => {
            let opts: launch::LaunchOptions =
                serde_json::from_value(args).map_err(|e| format!("启动参数无效：{e}"))?;
            serde_json::to_value(launch::preflight(&opts)).map_err(|e| e.to_string())
        }
        "launch.prepare" => {
            let opts: launch::LaunchOptions =
                serde_json::from_value(args).map_err(|e| format!("启动参数无效：{e}"))?;
            let spec = launch::prepare(&opts, sink).await?;
            serde_json::to_value(spec).map_err(|e| e.to_string())
        }
        "launch.analyze_exit" => {
            let exit_code = args
                .get("exitCode")
                .or_else(|| args.get("exit_code"))
                .and_then(Value::as_i64)
                .ok_or_else(|| "缺少必填参数：exitCode".to_string())? as i32;
            let version = req_str(&args, "version")?;
            let log_file = args
                .get("logFile")
                .or_else(|| args.get("log_file"))
                .and_then(Value::as_str);
            launch::analyze_exit(exit_code, version, log_file, sink)
        }


        // ---- iOS 深度适配（Prisma 2 方案）----
        "ios.settings_get" => Ok(ios::get()),
        "ios.settings_update" => ios::update(&args),
        "ios.jit_plan" => {
            let cfg = ios::load();
            let bid = args
                .get("bundleId")
                .or_else(|| args.get("bundle_id"))
                .and_then(Value::as_str)
                .unwrap_or("com.quartz.launcher");
            let pid = args.get("pid").and_then(Value::as_u64).unwrap_or(0) as u32;
            let ios_major = args
                .get("iosMajor")
                .or_else(|| args.get("ios_major"))
                .and_then(Value::as_u64)
                .unwrap_or(18) as u32;
            let is_ts = args
                .get("isTrollStore")
                .or_else(|| args.get("is_trollstore"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            Ok(ios::build_jit_plan(&cfg, bid, pid, ios_major, is_ts))
        }
        "ios.resolve_renderer" => {
            let mc = req_str(&args, "mcVersion")
                .or_else(|_| req_str(&args, "version"))?;
            let cfg = ios::load();
            let resolved = ios::resolve_auto_renderer(mc);
            let env = ios::build_ios_launch_env(&cfg, resolved);
            Ok(json!({
                "mcVersion": mc,
                "renderer": resolved,
                "mobileglBackend": cfg.mobilegl_backend,
                "fsrPreset": cfg.fsr_preset,
                "fsrScale": ios::fsr_scale_for(&cfg.fsr_preset),
                "env": env,
            }))
        }

        // ---- 跨平台 FSR 1.0 + RCAS 图形增强 ----
        "graphics.settings_get" => Ok(graphics::get()),
        "graphics.settings_update" => graphics::update(&args),

        // ---- 现代控件主题、预设与导入导出 ----
        "controls.presets" => Ok(controls::list_presets()),
        "controls.apply_preset" => {
            let preset_id = req_str(&args, "presetId")?;
            let save_as = args.get("name").and_then(Value::as_str);
            controls::apply_preset(preset_id, save_as)
        }
        "controls.theme_get" => Ok(controls::theme_get()),
        "controls.theme_update" => controls::theme_update(&args),
        "controls.export" => controls::export_layout(req_str(&args, "name")?),
        "controls.import" => {
            let name = req_str(&args, "name")?;
            let payload = req_str(&args, "payload")?;
            let activate = args.get("activate").and_then(Value::as_bool).unwrap_or(true);
            controls::import_layout(name, payload, activate)
        }
        "controls.repo_list" => {
            let source = args.get("source").and_then(Value::as_str);
            let items = quartz_core::control_repo::fetch_repo_catalog(source).await?;
            Ok(json!({ "items": items }))
        }
        "controls.repo_download" => {
            let item_val = args
                .get("item")
                .cloned()
                .ok_or_else(|| "缺少参数 item".to_string())?;
            let item: quartz_core::control_repo::RemoteControlItem =
                serde_json::from_value(item_val).map_err(|e| format!("无效 item：{e}"))?;
            let id = args.get("id").and_then(Value::as_str);
            let name = args.get("name").and_then(Value::as_str);
            let activate = args.get("activate").and_then(Value::as_bool).unwrap_or(false);
            let res = quartz_core::control_repo::download_and_import_remote_control(
                &item, id, name, activate,
            )
            .await?;
            serde_json::to_value(res).map_err(|e| e.to_string())
        }

        // ---- 零手动配置自动联机 ----
        "multiplayer.status" => Ok(multiplayer::status()),
        "multiplayer.detect_lan_port" => {
            let inst = args.get("instanceId").and_then(Value::as_str);
            Ok(multiplayer::detect_lan_port(inst))
        }
        "multiplayer.create_room" => multiplayer::create_room(&args),
        "multiplayer.join_room" => multiplayer::join_room(req_str(&args, "inviteCode")?),
        "multiplayer.leave_room" => Ok(multiplayer::leave_room()),

        // ---- 实体键鼠外设支持 ----
        "input.settings_get" => Ok(input::get()),
        "input.settings_update" => input::update(&args),
        "input.map_hid_key" => {
            let usage = args
                .get("usage")
                .and_then(Value::as_u64)
                .ok_or_else(|| "缺少必填参数：usage".to_string())? as u32;
            let swap = args
                .get("swapCmdCtrl")
                .and_then(Value::as_bool)
                .unwrap_or_else(|| input::load().swap_cmd_ctrl);
            Ok(json!({
                "usage": usage,
                "glfw": input::map_hid_usage_to_glfw(usage, swap),
            }))
        }
        "input.map_android_key" => {
            let keycode = args
                .get("keycode")
                .and_then(Value::as_i64)
                .ok_or_else(|| "缺少必填参数：keycode".to_string())? as i32;
            Ok(json!({
                "keycode": keycode,
                "glfw": input::map_android_keycode_to_glfw(keycode),
            }))
        }

        other => Err(format!("未知命令：{other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine as _;
    use std::sync::{Mutex, OnceLock};

    /// `paths::set_runtime_root` 是进程级全局状态，测试统一落入独立临时目录并串行执行。
    fn test_lock() -> std::sync::MutexGuard<'static, ()> {
        static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
        static INIT: OnceLock<()> = OnceLock::new();
        let guard = LOCK
            .get_or_init(|| Mutex::new(()))
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        INIT.get_or_init(|| {
            let dir = std::env::temp_dir().join(format!("quartz-app-test-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let _ = quartz_core::paths::set_runtime_root(dir);
            let _ = quartz_core::paths::ensure_layout();
        });
        guard
    }

    #[tokio::test]
    async fn capabilities_and_unknown_command() {
        let _g = test_lock();
        let caps = dispatch("app.capabilities", json!({}), &NoopSink)
            .await
            .unwrap();
        let cmds = caps["commands"].as_array().unwrap();
        assert!(cmds.len() >= 80);
        assert!(cmds.iter().any(|c| c == "accounts.ms_login"));
        assert!(cmds.iter().any(|c| c == "modpacks.install_mrpack"));
        assert!(cmds.iter().any(|c| c == "servers.ping"));
        assert!(cmds.iter().any(|c| c == "storage.summary"));

        let err = dispatch("does.not.exist", json!({}), &NoopSink)
            .await
            .unwrap_err();
        assert!(err.contains("未知命令"));
    }

    #[tokio::test]
    async fn settings_and_mirrors_roundtrip() {
        let _g = test_lock();
        let updated = dispatch(
            "settings.update",
            json!({
                "memoryMb": 4096,
                "downloadThreads": 128,
                "versionIsolation": true,
                "gameSource": "mirror",
                "addonSource": "official",
                "extraJvmArgs": ["-XX:+UseG1GC"]
            }),
            &NoopSink,
        )
        .await
        .unwrap();
        assert_eq!(updated["memoryMb"], 4096);
        assert_eq!(updated["downloadThreads"], 128);
        assert_eq!(updated["versionIsolation"], true);
        assert_eq!(updated["gameSource"], "mirror");
        assert_eq!(updated["addonSource"], "official");

        let mirrors = dispatch("mirrors.get", json!({}), &NoopSink).await.unwrap();
        assert_eq!(mirrors["gameSource"], "mirror");
        assert_eq!(mirrors["addonSource"], "official");
    }

    #[tokio::test]
    async fn accounts_skin_and_cape_lifecycle() {
        let _g = test_lock();
        let steve = dispatch(
            "accounts.offline_login",
            json!({ "name": "Steve_Test" }),
            &NoopSink,
        )
        .await
        .unwrap();
        let uuid = steve["uuid"].as_str().unwrap().to_string();
        assert_eq!(steve["username"], "Steve_Test");
        assert_eq!(steve["selected"], true);

        // 合法 PNG 头魔数（8 字节）即可通过 save_skin / save_cape 校验
        let fake_png = base64::engine::general_purpose::STANDARD
            .encode([0x89u8, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0]);
        let skin = dispatch(
            "accounts.skin_set",
            json!({ "uuid": uuid, "pngBase64": fake_png, "model": "slim" }),
            &NoopSink,
        )
        .await
        .unwrap();
        assert_eq!(skin["hasSkin"], true);
        assert_eq!(skin["model"], "slim");

        let cape = dispatch(
            "accounts.cape_set",
            json!({ "uuid": uuid, "pngBase64": fake_png }),
            &NoopSink,
        )
        .await
        .unwrap();
        assert_eq!(cape["hasCape"], true);

        let cleared = dispatch("accounts.skin_clear", json!({ "uuid": uuid }), &NoopSink)
            .await
            .unwrap();
        assert_eq!(cleared["hasSkin"], false);

        let removed = dispatch("accounts.remove", json!({ "uuid": uuid }), &NoopSink)
            .await
            .unwrap();
        assert!(!removed["accounts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["uuid"] == uuid));
    }

    #[tokio::test]
    async fn instances_and_content_lifecycle() {
        let _g = test_lock();
        let created = dispatch(
            "instances.create",
            json!({
                "id": "inst-unit-1",
                "name": "Survival 1.21",
                "mcVersion": "1.21.4",
                "memoryMb": 3072
            }),
            &NoopSink,
        )
        .await
        .unwrap();
        assert_eq!(created["id"], "inst-unit-1");
        assert_eq!(created["memoryMb"], 3072);

        let renamed = dispatch(
            "instances.rename",
            json!({ "id": "inst-unit-1", "name": "Fabric 1.21" }),
            &NoopSink,
        )
        .await
        .unwrap();
        assert_eq!(renamed["name"], "Fabric 1.21");

        let mods_dir = instances::store().instance_dir("inst-unit-1").join("mods");
        std::fs::write(mods_dir.join("demo-mod.jar"), b"fake").unwrap();

        let mods = dispatch(
            "content.list",
            json!({ "kind": "mods", "instanceId": "inst-unit-1" }),
            &NoopSink,
        )
        .await
        .unwrap();
        assert_eq!(mods.as_array().unwrap().len(), 1);

        let disabled = dispatch(
            "content.toggle",
            json!({
                "kind": "mods",
                "name": "demo-mod.jar",
                "enable": false,
                "instanceId": "inst-unit-1"
            }),
            &NoopSink,
        )
        .await
        .unwrap();
        assert_eq!(disabled["enabled"], false);
        assert!(disabled["name"].as_str().unwrap().ends_with(".disabled"));

        let del = dispatch(
            "instances.delete",
            json!({ "id": "inst-unit-1" }),
            &NoopSink,
        )
        .await
        .unwrap();
        assert_eq!(del["deleted"], true);
    }

    #[tokio::test]
    async fn servers_storage_tasks_and_diagnostics() {
        let _g = test_lock();
        let added = dispatch(
            "servers.add",
            json!({
                "id": "srv-test-1",
                "name": "Hypixel",
                "address": "mc.hypixel.net:25565",
                "notes": "Mini-games"
            }),
            &NoopSink,
        )
        .await
        .unwrap();
        assert_eq!(added["id"], "srv-test-1");

        let listed = dispatch("servers.list", json!({}), &NoopSink).await.unwrap();
        assert!(listed["servers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["id"] == "srv-test-1"));

        let del = dispatch("servers.remove", json!({ "id": "srv-test-1" }), &NoopSink)
            .await
            .unwrap();
        assert_eq!(del["deleted"], true);

        let summary = dispatch("storage.summary", json!({}), &NoopSink)
            .await
            .unwrap();
        assert!(summary["breakdown"]["versions"].is_u64());

        let cleaned = dispatch("storage.clear_cache", json!({}), &NoopSink)
            .await
            .unwrap();
        assert!(cleaned["deletedEntries"].is_u64());

        let tasks = dispatch("tasks.list", json!({}), &NoopSink).await.unwrap();
        assert!(tasks["tasks"].is_array());

        let lwjgl = dispatch("lwjgl.status", json!({}), &NoopSink).await.unwrap();
        assert!(lwjgl["packRevision"].is_u64());

        let horizon = dispatch("horizon.status", json!({}), &NoopSink)
            .await
            .unwrap();
        assert!(horizon["installed"].is_boolean());
    }

    #[tokio::test]
    async fn launch_limits_preflight_and_exit_analysis() {
        let _g = test_lock();
        let limits = dispatch("launch.limits", json!({}), &NoopSink)
            .await
            .unwrap();
        assert!(limits["platform"].is_string());
        assert!(limits["processModel"].is_string());
        assert!(limits["notes"].is_array());

        let preflight = dispatch(
            "launch.preflight",
            json!({ "version": "1.21.4-missing" }),
            &NoopSink,
        )
        .await
        .unwrap();
        assert_eq!(preflight["ready"], false);
        assert!(!preflight["blockers"].as_array().unwrap().is_empty());

        let crash = dispatch(
            "launch.analyze_exit",
            json!({ "exitCode": 1, "version": "1.21.4" }),
            &NoopSink,
        )
        .await
        .unwrap();
        assert!(crash["renderedText"].is_string());
    }

    #[tokio::test]
    async fn ios_prisma_deep_adaptations() {
        let _g = test_lock();
        let updated = dispatch(
            "ios.settings_update",
            json!({
                "jitEnabler": "stikdebug",
                "stripUniversalJit26Script": false,
                "mobileglBackend": "vulkan",
                "fsrPreset": "quality",
                "fsrRcas": 4,
                "nativeRetina": true,
                "unlockAfkFps": true
            }),
            &NoopSink,
        )
        .await
        .unwrap();
        assert_eq!(updated["jitEnabler"], "stikdebug");
        assert_eq!(updated["fsrPreset"], "quality");
        assert_eq!(updated["fsrRcas"], 4);

        // iOS 26+ 携带 UniversalJIT26.js；开启剥离后不带脚本参数
        let plan26 = dispatch(
            "ios.jit_plan",
            json!({ "bundleId": "com.quartz.app", "pid": 4242, "iosMajor": 26 }),
            &NoopSink,
        )
        .await
        .unwrap();
        assert_eq!(plan26["effectiveEnabler"], "stikdebug");
        assert_eq!(plan26["useUniversalJit26Script"], true);
        assert!(plan26["deepLinkUrl"]
            .as_str()
            .unwrap()
            .contains("UniversalJIT26.js"));

        // 1.17+ / 26.x 自动选 ios-mobilegl-moltenvk，1.12.2 自动选 ios-gl4es
        let r_new = dispatch(
            "ios.resolve_renderer",
            json!({ "mcVersion": "26.3" }),
            &NoopSink,
        )
        .await
        .unwrap();
        assert_eq!(r_new["renderer"], "ios-mobilegl-moltenvk");

        let r_old = dispatch(
            "ios.resolve_renderer",
            json!({ "mcVersion": "1.12.2" }),
            &NoopSink,
        )
        .await
        .unwrap();
        assert_eq!(r_old["renderer"], "ios-gl4es");

        // Jetsam 堆顶钳制与 options.txt AFK 解锁验证
        let (clamped, warn) = ios::clamp_memory_for_jetsam(4096, Some(1800), true);
        assert_eq!(clamped, 1800);
        assert!(warn.is_some());

        let tmp = std::env::temp_dir().join(format!("quartz-afk-test-{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        std::fs::write(tmp.join("options.txt"), "fov:0.5
inactivityFpsLimit:10
inactivityFpsLimit:30
").unwrap();
        assert_eq!(ios::patch_options_txt_afk_fps(&tmp).unwrap(), true);
        let patched = std::fs::read_to_string(tmp.join("options.txt")).unwrap();
        assert_eq!(patched.matches("inactivityFpsLimit:260").count(), 1);
        assert_eq!(ios::patch_options_txt_afk_fps(&tmp).unwrap(), false);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn android_fsr_controls_multiplayer_and_input() {
        let _g = test_lock();

        // 1. 跨平台 FSR 1.0 + RCAS（Android mobilegl 与 iOS ios-mobilegl-moltenvk 共用）
        let gfx = dispatch(
            "graphics.settings_update",
            json!({
                "fsrPreset": "balanced",
                "fsrRcas": 4,
                "resolutionScale": 0.9,
                "mobileglBackend": "vulkan",
                "vsync": false,
                "maxFps": 120
            }),
            &NoopSink,
        )
        .await
        .unwrap();
        assert_eq!(gfx["fsrPreset"], "balanced");
        assert_eq!(gfx["fsrRcas"], 4);
        assert_eq!(gfx["maxFps"], 120);
        let env_android = graphics::build_graphics_launch_env(&graphics::load(), "mobilegl");
        assert!(env_android.iter().any(|(k, v)| k == "QUARTZ_FSR_ENABLED" && v == "1"));
        assert!(env_android.iter().any(|(k, v)| k == "MG_FSR_ENABLE" && v == "1"));
        assert!(env_android.iter().any(|(k, v)| k == "MOBILEGL_BACKEND_TYPE" && v == "DirectVulkan"));

        // 2. 现代控件主题、预设与导入导出
        let presets = dispatch("controls.presets", json!({}), &NoopSink).await.unwrap();
        assert_eq!(presets["presets"].as_array().unwrap().len(), 3);
        let theme = dispatch(
            "controls.theme_update",
            json!({ "presetStyle": "neon_edge", "shape": "pill", "pressScale": 0.92 }),
            &NoopSink,
        )
        .await
        .unwrap();
        assert_eq!(theme["presetStyle"], "neon_edge");
        assert_eq!(theme["shape"], "pill");
        let applied = dispatch(
            "controls.apply_preset",
            json!({ "presetId": "pvp_claw", "name": "my-pvp" }),
            &NoopSink,
        )
        .await
        .unwrap();
        assert_eq!(applied["applied"], true);
        let exported = dispatch("controls.export", json!({ "name": "my-pvp" }), &NoopSink)
            .await
            .unwrap();
        let payload = exported["payload"].as_str().unwrap();
        let imported = dispatch(
            "controls.import",
            json!({ "name": "my-pvp-copy", "payload": payload, "activate": false }),
            &NoopSink,
        )
        .await
        .unwrap();
        assert_eq!(imported["imported"], true);

        // 3. 零手动配置自动联机（日志端口自动解析 + 邀请码一键开房/加入）
        let port = multiplayer::extract_lan_port_from_log(
            "[12:00:01] [Render thread/INFO]: 本地游戏已在端口 54321 上开启\n",
        );
        assert_eq!(port, Some(54321));
        let room = dispatch(
            "multiplayer.create_room",
            json!({ "port": 54321, "roomName": "好友生存" }),
            &NoopSink,
        )
        .await
        .unwrap();
        let code = room["session"]["inviteCode"].as_str().unwrap().to_string();
        assert!(code.starts_with("QZ-"));
        let joined = dispatch(
            "multiplayer.join_room",
            json!({ "inviteCode": code }),
            &NoopSink,
        )
        .await
        .unwrap();
        assert_eq!(joined["joined"], true);
        assert_eq!(joined["session"]["localPort"], 54321);
        let left = dispatch("multiplayer.leave_room", json!({}), &NoopSink)
            .await
            .unwrap();
        assert_eq!(left["left"], true);

        // 4. 实体键鼠设置与 HID / Android 键码映射
        let inp = dispatch(
            "input.settings_update",
            json!({
                "keyboardMouseEnabled": true,
                "autoHideTouchControls": true,
                "pointerCapture": true,
                "mouseSensitivity": 1.6,
                "swapCmdCtrl": true
            }),
            &NoopSink,
        )
        .await
        .unwrap();
        assert_eq!(inp["autoHideTouchControls"], true);
        // HID 0x1A = W -> GLFW 87; HID 0xE3 (Left Cmd) with swapCmdCtrl=true -> GLFW 341 (Left Ctrl)
        let hid_w = dispatch("input.map_hid_key", json!({ "usage": 0x1A }), &NoopSink)
            .await
            .unwrap();
        assert_eq!(hid_w["glfw"], 87);
        let hid_cmd = dispatch(
            "input.map_hid_key",
            json!({ "usage": 0xE3, "swapCmdCtrl": true }),
            &NoopSink,
        )
        .await
        .unwrap();
        assert_eq!(hid_cmd["glfw"], 341);
        // Android KEYCODE_SPACE (62) -> GLFW 32
        let and_space = dispatch("input.map_android_key", json!({ "keycode": 62 }), &NoopSink)
            .await
            .unwrap();
        assert_eq!(and_space["glfw"], 32);
    }
}
