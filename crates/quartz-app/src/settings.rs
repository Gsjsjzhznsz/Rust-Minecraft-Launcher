//! 启动器设置、镜像源、Java 运行时与渲染器管理统一后端服务。

use crate::events::EventSink;
use quartz_core::instance::DownloadProgress;
use quartz_core::{renderers, runtime, settings};
use serde_json::{json, Value};

pub fn get() -> Value {
    let s = settings::load();
    json!({
        "memoryMb": s.memory_mb.unwrap_or(2048),
        "downloadThreads": s.download_threads.unwrap_or(0),
        "effectiveDownloadConcurrency": settings::effective_download_concurrency(),
        "versionIsolation": s.version_isolation.unwrap_or(false),
        "skipIntegrityCheck": s.skip_integrity_check.unwrap_or(false),
        "extraJvmArgs": s.extra_jvm_args,
        "selectedInstance": s.selected_instance,
        "gameSource": s.game_source.unwrap_or_else(|| "auto".into()),
        "addonSource": s.addon_source.unwrap_or_else(|| "auto".into()),
        "crashAnalysis": s.crash_analysis.unwrap_or(true),
        "lookSensitivity": s.look_sensitivity.unwrap_or(1.0),
        "cursorSensitivity": s.cursor_sensitivity.unwrap_or(1.0),
        "logRetentionDays": settings::effective_log_retention_days(),
        "verboseLog": s.verbose_log.unwrap_or(false),
        "azureConfigured": s.azure_client_id.is_some(),
        "curseforgeKeyConfigured": s.curseforge_api_key.is_some(),
        "gameDir": quartz_core::paths::minecraft_dir().to_string_lossy(),
        "freeBytes": quartz_core::space::free_space(&quartz_core::paths::game_root()),
    })
}

pub fn update(v: &Value) -> Result<Value, String> {
    let mut s = settings::load();
    if let Some(n) = v.get("memoryMb").and_then(Value::as_u64) {
        s.memory_mb = Some(n.clamp(512, 8192) as u32);
    }
    if let Some(n) = v.get("downloadThreads").and_then(Value::as_u64) {
        s.download_threads = Some(n.clamp(0, 1024) as u32);
    }
    if let Some(b) = v.get("versionIsolation").and_then(Value::as_bool) {
        s.version_isolation = Some(b);
    }
    if let Some(b) = v.get("skipIntegrityCheck").and_then(Value::as_bool) {
        s.skip_integrity_check = Some(b);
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
    if let Some(inst) = v.get("selectedInstance") {
        s.selected_instance = inst
            .as_str()
            .map(str::trim)
            .filter(|x| !x.is_empty())
            .map(ToString::to_string);
    }
    if let Some(src) = v.get("gameSource").and_then(Value::as_str) {
        s.game_source = Some(normalize_source(src));
    }
    if let Some(src) = v.get("addonSource").and_then(Value::as_str) {
        s.addon_source = Some(normalize_source(src));
    }
    if let Some(b) = v.get("crashAnalysis").and_then(Value::as_bool) {
        s.crash_analysis = Some(b);
    }
    if let Some(f) = v.get("lookSensitivity").and_then(Value::as_f64) {
        s.look_sensitivity = Some((f as f32).clamp(0.2, 3.0));
    }
    if let Some(f) = v.get("cursorSensitivity").and_then(Value::as_f64) {
        s.cursor_sensitivity = Some((f as f32).clamp(0.2, 3.0));
    }
    if let Some(n) = v.get("logRetentionDays").and_then(Value::as_u64) {
        s.log_retention_days = Some((n as u32).clamp(3, 90));
    }
    if let Some(b) = v.get("verboseLog").and_then(Value::as_bool) {
        s.verbose_log = Some(b);
    }
    if let Some(id) = v.get("azureClientId") {
        s.azure_client_id = id
            .as_str()
            .map(str::trim)
            .filter(|x| !x.is_empty())
            .map(ToString::to_string);
    }
    if let Some(k) = v.get("curseforgeApiKey") {
        s.curseforge_api_key = k
            .as_str()
            .map(str::trim)
            .filter(|x| !x.is_empty())
            .map(ToString::to_string);
    }
    settings::save(&s).map_err(|e| e.to_string())?;
    Ok(get())
}

fn normalize_source(s: &str) -> String {
    match s.trim().to_ascii_lowercase().as_str() {
        "official" => "official".into(),
        "mirror" => "mirror".into(),
        _ => "auto".into(),
    }
}

pub fn mirrors_get() -> Value {
    let s = settings::load();
    json!({
        "gameSource": s.game_source.unwrap_or_else(|| "auto".into()),
        "addonSource": s.addon_source.unwrap_or_else(|| "auto".into()),
    })
}

pub fn mirrors_set(args: &Value) -> Result<Value, String> {
    let mut s = settings::load();
    if let Some(g) = args.get("gameSource").and_then(Value::as_str) {
        s.game_source = Some(normalize_source(g));
    }
    if let Some(a) = args.get("addonSource").and_then(Value::as_str) {
        s.addon_source = Some(normalize_source(a));
    }
    settings::save(&s).map_err(|e| e.to_string())?;
    Ok(mirrors_get())
}

pub fn java_status(majors: &[u32]) -> Value {
    let list: Vec<Value> = majors
        .iter()
        .map(|&major| {
            let online = runtime::spec_available(major);
            json!({
                "major": major,
                "installed": runtime::is_installed(major),
                "version": runtime::installed_version(major),
                "available": online,
                "onlineDownloadable": online,
                "iosPresigned": cfg!(target_os = "ios") && matches!(major, 8 | 17 | 21 | 25),
                "installDir": runtime::install_dir(major).to_string_lossy(),
            })
        })
        .collect();
    json!({ "runtimes": list })
}

pub async fn java_download(major: u32, sink: &dyn EventSink) -> Result<Value, String> {
    let arch = std::env::consts::ARCH.to_string();
    let client = quartz_core::meta::http_client();
    let (tx, mut rx) = tokio::sync::mpsc::channel::<DownloadProgress>(64);
    let task = tokio::spawn(async move {
        runtime::download_and_install(&client, major, &arch, tx).await
    });
    while let Some(ev) = rx.recv().await {
        if let Ok(v) = serde_json::to_value(&ev) {
            sink.emit("runtime://progress", v);
        }
    }
    let dir = task
        .await
        .map_err(|e| format!("Java 下载任务异常中止：{e}"))?
        .map_err(|e| e.to_string())?;
    Ok(json!({
        "major": major,
        "installed": true,
        "installDir": dir.to_string_lossy(),
    }))
}

pub fn renderers_list() -> Value {
    let active = renderers::active();
    let specs = if cfg!(target_os = "ios") {
        renderers::catalog_ios()
    } else {
        renderers::catalog()
    };
    let items: Vec<Value> = specs
        .iter()
        .map(|spec| {
            let installed = if cfg!(target_os = "ios") {
                renderers::ios_renderer_available(spec.id)
            } else {
                renderers::is_installed(spec.id)
            };
            json!({
                "id": spec.id,
                "name": spec.name,
                "eglLib": spec.egl_lib,
                "glLib": spec.gl_lib,
                "note": spec.note,
                "sizeHint": spec.size_hint,
                "installed": installed,
                "active": active == spec.id,
                "downloadable": spec.source.is_some(),
                "bundled": renderers::is_bundled_renderer(spec.id),
                "onlineDownloadable": spec.source.is_some(),
                "installDir": renderers::install_dir(spec.id).to_string_lossy(),
                "platform": if cfg!(target_os = "ios") { "ios" } else { "android" },
            })
        })
        .collect();
    json!({ "active": active, "renderers": items })
}

pub fn renderers_set_active(id: &str) -> Result<Value, String> {
    renderers::set_active(id).map_err(|e| e.to_string())?;
    Ok(json!({ "active": renderers::active() }))
}

pub async fn renderers_download(id: &str, sink: &dyn EventSink) -> Result<Value, String> {
    let client = quartz_core::meta::http_client();
    let (tx, mut rx) = tokio::sync::mpsc::channel::<DownloadProgress>(64);
    let id_owned = id.to_string();
    let task = tokio::spawn(async move {
        renderers::download_and_install(&client, &id_owned, tx).await
    });
    while let Some(ev) = rx.recv().await {
        if let Ok(v) = serde_json::to_value(&ev) {
            sink.emit("renderer://progress", v);
        }
    }
    let dir = task
        .await
        .map_err(|e| format!("渲染器下载异常中止：{e}"))?
        .map_err(|e| e.to_string())?;
    Ok(json!({
        "id": id,
        "installed": true,
        "installDir": dir.to_string_lossy(),
    }))
}

pub fn lwjgl_status() -> Value {
    json!({
        "installed": quartz_core::lwjgl::is_installed(),
        "packRevision": quartz_core::lwjgl::PACK_REVISION,
        "classesJar": quartz_core::lwjgl::classes_jar().to_string_lossy(),
        "nativesDir": quartz_core::lwjgl::natives_dir().to_string_lossy(),
    })
}

pub async fn lwjgl_download(sink: &dyn EventSink) -> Result<Value, String> {
    let client = quartz_core::meta::http_client();
    let (tx, mut rx) = tokio::sync::mpsc::channel::<DownloadProgress>(64);
    let task = tokio::spawn(async move {
        quartz_core::lwjgl::download_and_install(&client, tx).await
    });
    while let Some(ev) = rx.recv().await {
        if let Ok(v) = serde_json::to_value(&ev) {
            sink.emit("lwjgl://progress", v);
        }
    }
    let dir = task
        .await
        .map_err(|e| format!("LWJGL 下载异常中止：{e}"))?
        .map_err(|e| e.to_string())?;
    Ok(json!({
        "installed": true,
        "installDir": dir.to_string_lossy(),
    }))
}

pub fn horizon_status() -> Value {
    let st = quartz_core::horizon::status();
    serde_json::to_value(st).unwrap_or_else(|_| json!({ "installed": false }))
}

pub async fn horizon_download(sink: &dyn EventSink) -> Result<Value, String> {
    let client = quartz_core::meta::http_client();
    quartz_core::horizon::download_bundle(&client, |done, total| {
        let percent = if total > 0 {
            (done as f64 / total as f64) * 100.0
        } else {
            0.0
        };
        sink.emit(
            "horizon://progress",
            json!({ "downloaded": done, "total": total, "percent": percent }),
        );
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(horizon_status())
}
