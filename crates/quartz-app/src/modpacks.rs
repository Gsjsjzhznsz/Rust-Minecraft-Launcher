//! 整合包识别与安装（`.mrpack` / CurseForge / MultiMC / MCBBS）统一纯 Rust 后端。

use crate::events::EventSink;
use quartz_core::game::modpack;
use quartz_core::instance::{self, CreateInstance, DownloadProgress, LoaderSpec};
use quartz_core::modkit::mrpack;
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

/// 识别任意整合包压缩包格式与元信息（不落盘）。
pub fn inspect(path: &str) -> Result<Value, String> {
    let p = Path::new(path);
    if !p.is_file() {
        return Err(format!("整合包文件不存在：{path}"));
    }
    let meta = modpack::detect_format(p).map_err(|e| e.to_string())?;
    serde_json::to_value(meta).map_err(|e| e.to_string())
}

/// 安装 Modrinth `.mrpack` 整合包：创建隔离实例 → 解压 overrides → 并行下载全部客户端模组/资源。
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
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let inst_id = format!("pack-{}-{ts}", meta.mc_version.replace('.', "_"));
    let store = crate::instances::store();
    let inst = store
        .create(CreateInstance {
            id: inst_id.clone(),
            name: name.to_string(),
            mc_version: meta.mc_version.clone(),
            loader: loader_from_meta(&meta),
            java_major: 17,
            memory_mb: quartz_core::settings::load().memory_mb.unwrap_or(2048),
        })
        .map_err(|e| e.to_string())?;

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
