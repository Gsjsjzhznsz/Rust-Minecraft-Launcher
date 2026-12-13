//! `quartz-app` —— Quartz 启动器跨平台统一后端层（iOS / Android / Desktop 共享）。
//!
//! 设计目标：
//! - 消除 iOS（`quartz-uikit-ffi`）与 Android/Desktop（`shell-tauri`）之间的后端实现分裂；
//! - 零 Tauri / 零 UIKit / 零 JNI 依赖，所有业务编排与数据契约收敛于单一 Rust crate；
//! - 统一命令协议 `dispatch(cmd, args, sink)` + 事件抽象 `EventSink`，使两端前端
//!   能用完全一致的命令名与 JSON 载荷访问全部核心后端能力。

pub mod accounts;
pub mod diagnostics;
pub mod downloads;
pub mod events;
pub mod instances;
pub mod launch;
pub mod settings;

pub use events::{EventSink, FnSink, NoopSink};
use serde_json::{json, Value};

/// 当前统一后端支持的全部命令清单（可通过 `app.capabilities` 查询，便于两端做特性探测）。
pub const CAPABILITIES: &[&str] = &[
    "app.capabilities",
    "app.env",
    "accounts.list",
    "accounts.active",
    "accounts.offline_login",
    "accounts.select",
    "accounts.remove",
    "accounts.authlib_status",
    "accounts.authlib_download",
    "versions.manifest",
    "versions.installed",
    "versions.install",
    "versions.assets_status",
    "versions.repair_assets",
    "loaders.list",
    "loaders.install",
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
    "modrinth.search",
    "modrinth.project",
    "modrinth.versions",
    "modrinth.install",
    "curseforge.search",
    "curseforge.project",
    "curseforge.versions",
    "curseforge.install",
    "settings.get",
    "settings.update",
    "mirrors.get",
    "mirrors.set",
    "java.status",
    "java.download",
    "renderers.list",
    "renderers.set_active",
    "renderers.download",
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
    "launch.limits",
    "launch.preflight",
    "launch.prepare",
    "launch.analyze_exit",
];

fn req_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| format!("缺少必填参数：{key}"))
}

/// 跨平台统一命令分发入口。
///
/// - `cmd`：点分命名空间命令（例如 `"instances.list"`、`"modrinth.search"`）；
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

        // ---- 账号 ----
        "accounts.list" => accounts::list(),
        "accounts.active" => accounts::active(),
        "accounts.offline_login" => accounts::offline_login(req_str(&args, "name")?),
        "accounts.select" => accounts::select(req_str(&args, "uuid")?),
        "accounts.remove" => accounts::remove(req_str(&args, "uuid")?),
        "accounts.authlib_status" => Ok(accounts::authlib_status()),
        "accounts.authlib_download" => accounts::authlib_download().await,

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

        // ---- 设置、镜像、Java 与渲染器 ----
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
                .unwrap_or_else(|| vec![8, 17, 21]);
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

        // ---- 日志、崩溃与触控布局 ----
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


        // ---- 统一游戏启动管线与平台限制 ----
        "launch.limits" => serde_json::to_value(launch::platform_limits()).map_err(|e| e.to_string()),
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

        other => Err(format!("未知命令：{other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        assert!(cmds.iter().any(|c| c == "instances.create"));
        assert!(cmds.iter().any(|c| c == "modrinth.search"));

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
    async fn accounts_lifecycle() {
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

        let listed = dispatch("accounts.list", json!({}), &NoopSink).await.unwrap();
        assert!(listed["accounts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["uuid"] == uuid));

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

        // 放入一个模拟 mod 文件并测试 list / toggle / delete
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
    async fn diagnostics_and_controls_smoke() {
        let _g = test_lock();
        let logs = dispatch("logs.list", json!({}), &NoopSink).await.unwrap();
        assert!(logs["logs"].is_array());

        let crashes = dispatch("crash.list", json!({}), &NoopSink).await.unwrap();
        assert!(crashes.is_array());

        let active = dispatch("controls.active", json!({}), &NoopSink)
            .await
            .unwrap();
        assert_eq!(active["id"], "classic");

        let def = dispatch("controls.default", json!({}), &NoopSink)
            .await
            .unwrap();
        assert!(def["buttons"].is_array());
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
}
