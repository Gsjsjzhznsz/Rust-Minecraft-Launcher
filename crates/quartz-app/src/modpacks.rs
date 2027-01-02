//! 整合包识别与安装（`.mrpack` / CurseForge / MultiMC / MCBBS）统一纯 Rust 后端。

use crate::events::EventSink;
use quartz_core::game::modpack;
use quartz_core::instance::{self, CreateInstance, DownloadProgress, LoaderSpec};
use quartz_core::modkit::mrpack;
use quartz_core::paths::{self, VersionIsolationMode};
use serde_json::{json, Value};
use std::path::Path;

fn loader_from_meta(meta: &modpack::PackMeta) -> Option<LoaderSpec> {
    let (kind, ver) = meta.loader.as_ref()?;
    match kind.to_ascii_lowercase().as_str() {
        "fabric" => Some(LoaderSpec::Fabric {
            loader_version: ver.clone(),
        }),
        "quilt" => Some(LoaderSpec::Quilt {
            loader_version: ver.clone(),
        }),
        "neoforge" => Some(LoaderSpec::NeoForge {
            version: ver.clone(),
        }),
        "forge" => Some(LoaderSpec::Forge {
            version: ver.clone(),
        }),
        "optifine" => Some(LoaderSpec::OptiFine {
            version: ver.clone(),
        }),
        _ => None,
    }
}

/// 将整合包名称规范化为符合 FCL / HMCL / PCL2 / ZL2 约定的版本目录名，
/// 避免与已有版本目录冲突。
fn sanitize_pack_version_id(name: &str, mc_version: &str, store: &instance::InstanceStore) -> String {
    let cleaned: String = name
        .trim()
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let base = cleaned.trim().trim_matches('.');
    let base = if base.is_empty() {
        format!("Modpack-{mc_version}")
    } else {
        base.to_string()
    };
    let mut candidate = base.clone();
    let mut suffix = 2u32;
    while paths::version_dir(&candidate).exists()
        || store.get(&candidate).ok().flatten().is_some()
    {
        candidate = format!("{base}-{suffix}");
        suffix += 1;
    }
    candidate
}

/// 写入标准 `<pack_id>.json`（`inheritsFrom` 指向基版本或加载器），
/// 让 FCL / HMCL / PCL2 / ZL2 原生识别并启动该整合包版本目录。
fn write_modpack_inherits_json(pack_id: &str, parent_vid: &str) {
    let json_path = paths::version_json(pack_id);
    if let Some(parent) = json_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let payload = json!({
        "id": pack_id,
        "inheritsFrom": parent_vid,
        "type": "release",
        "libraries": [],
    });
    if let Ok(text) = serde_json::to_string_pretty(&payload) {
        let _ = std::fs::write(&json_path, text);
    }
}

/// 识别任意整合包压缩包格式与元信息（不落盘）。
pub fn inspect(path: &str) -> Result<Value, String> {
    let p = Path::new(path);
    if !p.is_file() {
        return Err(format!("整合包文件不存在：{path}"));
    }
    let meta = modpack::detect_format(p).map_err(|e| e.to_string())?;
    serde_json::to_value(meta).map_err(|e| e.to_string())
}

/// 安装 Modrinth `.mrpack` 整合包：创建隔离实例 → 写入标准 inheritsFrom JSON & 隔离标记 → 解压 overrides → 并行下载全部客户端模组/资源。
pub async fn install_mrpack(
    path: &str,
    instance_name: Option<&str>,
    sink: &dyn EventSink,
) -> Result<Value, String> {
    let p = Path::new(path);
    if !p.is_file() {
        return Err(format!("整合包文件不存在：{path}"));
    }
    let meta = modpack::detect_format(p).map_err(|e| e.to_string())?;
    let index = mrpack::read_index(p).map_err(|e| e.to_string())?;

    let name = instance_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&meta.name);
    let store = crate::instances::store();
    let inst_id = sanitize_pack_version_id(name, &meta.mc_version, &store);
    let loader_spec = loader_from_meta(&meta);
    let inst = store
        .create(CreateInstance {
            id: inst_id.clone(),
            name: name.to_string(),
            mc_version: meta.mc_version.clone(),
            loader: loader_spec.clone(),
            java_major: 17,
            memory_mb: quartz_core::settings::load().memory_mb.unwrap_or(2048),
        })
        .map_err(|e| e.to_string())?;

    // 整合包默认开启版本隔离（与 FCL / ZL2 / PCL2 / HMCL 一致）
    let _ = paths::write_version_isolation_mode(&inst.id, VersionIsolationMode::On);

    // 链式安装加载器或基版本，并生成标准 `<inst_id>.json`
    let client = quartz_core::meta::http_client();
    let (tx_loader, mut rx_loader) = tokio::sync::mpsc::channel::<DownloadProgress>(64);
    let mc_ver = meta.mc_version.clone();
    let loader_task = tokio::spawn(async move {
        if let Some(spec) = loader_spec {
            instance::install_loader(&client, &mc_ver, &spec, tx_loader)
                .await
                .map_err(|e| format!("loader 安装失败：{e}"))
        } else {
            instance::install_standard(&client, &mc_ver, tx_loader)
                .await
                .map_err(|e| format!("基版本安装失败：{e}"))?;
            Ok(mc_ver)
        }
    });
    while let Some(ev) = rx_loader.recv().await {
        if let Ok(v) = serde_json::to_value(&ev) {
            sink.emit("modpack://progress", v);
        }
    }
    let parent_vid = loader_task
        .await
        .map_err(|e| format!("整合包加载器安装任务异常中止：{e}"))??;
    write_modpack_inherits_json(&inst.id, &parent_vid);

    let inst_dir = store.instance_dir(&inst.id);
    sink.emit(
        "modpack://progress",
        json!({ "stage": "overrides", "message": "正在解压整合包覆写文件…", "percent": 10.0 }),
    );
    {
        let file = std::fs::File::open(p).map_err(|e| e.to_string())?;
        let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
        let _ = modpack::extract_overrides(&mut archive, &inst_dir);
    }

    let tasks = mrpack::client_download_tasks(&index, &inst_dir);
    let total_files = tasks.len();
    if !tasks.is_empty() {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<DownloadProgress>(64);
        let exec = tokio::spawn(async move { instance::execute_download_plan(tasks, &tx).await });
        while let Some(ev) = rx.recv().await {
            if let Ok(v) = serde_json::to_value(&ev) {
                sink.emit("modpack://progress", v);
            }
        }
        exec.await
            .map_err(|e| format!("整合包下载任务异常中止：{e}"))?
            .map_err(|e| e.to_string())?;
    }

    sink.emit(
        "modpack://progress",
        json!({ "stage": "done", "done": true, "percent": 100.0 }),
    );

    Ok(json!({
        "instance": inst,
        "downloadedFiles": total_files,
        "meta": meta,
    }))
}
