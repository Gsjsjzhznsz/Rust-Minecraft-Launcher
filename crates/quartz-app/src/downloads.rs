//! 版本清单、原版/加载器安装、资产修复、Modrinth 与 CurseForge 资源检索/安装
//! 统一后端服务。

use crate::events::EventSink;
use quartz_core::content::{self, ContentKind};
use quartz_core::curseforge::{self, CfSearchQuery};
use quartz_core::instance::{self, DownloadProgress, LoaderSpec};
use quartz_core::modkit::loaders;
use quartz_core::modrinth::{self, SearchQuery};
use quartz_core::native_mods::{self, NativeRegistry, NativeSearchQuery};
use serde_json::{json, Value};
use std::path::PathBuf;

/// 将 `mpsc::Receiver<DownloadProgress>` 实时转发到 `EventSink`。
async fn forward_progress(
    mut rx: tokio::sync::mpsc::Receiver<DownloadProgress>,
    event: &str,
    sink: &dyn EventSink,
) {
    while let Some(ev) = rx.recv().await {
        if let Ok(v) = serde_json::to_value(&ev) {
            sink.emit(event, v);
        }
    }
}

pub async fn versions_manifest() -> Result<Value, String> {
    let client = quartz_core::meta::http_client();
    let m = quartz_core::meta::fetch_version_manifest(&client)
        .await
        .map_err(|e| e.to_string())?;
    Ok(json!({
        "latest": {
            "release": m.latest.release,
            "snapshot": m.latest.snapshot,
        },
        "versions": m
            .versions
            .iter()
            .map(|v| json!({
                "id": v.id,
                "type": v.kind,
            }))
            .collect::<Vec<_>>(),
    }))
}

pub fn versions_installed() -> Result<Value, String> {
    let dir = quartz_core::paths::versions_dir();
    let mut versions: Vec<String> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for entry in rd.flatten() {
            if !entry.path().is_dir() {
                continue;
            }
            let id = entry.file_name().to_string_lossy().into_owned();
            if entry.path().join(format!("{id}.json")).is_file() {
                versions.push(id);
            }
        }
    }
    versions.sort();
    Ok(json!({ "versions": versions }))
}

pub async fn versions_install(version: &str, sink: &dyn EventSink) -> Result<Value, String> {
    let version = version.trim();
    if version.is_empty() {
        return Err("版本号不能为空".into());
    }
    let client = quartz_core::meta::http_client();
    let (tx, rx) = tokio::sync::mpsc::channel::<DownloadProgress>(64);
    let v_owned = version.to_string();
    let task = tokio::spawn(async move { instance::install_standard(&client, &v_owned, tx).await });
    forward_progress(rx, "download://progress", sink).await;
    match task.await {
        Ok(Ok(())) => {
            sink.emit(
                "download://progress",
                json!({ "stage": "done", "done": true, "percent": 100.0 }),
            );
            Ok(json!({ "installed": true, "version": version }))
        }
        Ok(Err(e)) => {
            let msg = e.to_string();
            sink.emit(
                "download://progress",
                json!({ "stage": "error", "done": true, "error": msg }),
            );
            Err(msg)
        }
        Err(e) => Err(format!("安装任务异常中止：{e}")),
    }
}

pub fn assets_status(version_id: &str) -> Result<Value, String> {
    let status = instance::count_missing_assets(version_id).map_err(|e| e.to_string())?;
    serde_json::to_value(status).map_err(|e| e.to_string())
}

pub async fn repair_assets(version_id: &str, sink: &dyn EventSink) -> Result<Value, String> {
    let client = quartz_core::meta::http_client();
    let (tx, rx) = tokio::sync::mpsc::channel::<DownloadProgress>(64);
    let v_owned = version_id.to_string();
    let task = tokio::spawn(async move { instance::repair_assets(&client, &v_owned, tx).await });
    forward_progress(rx, "download://progress", sink).await;
    let repaired = task
        .await
        .map_err(|e| format!("修复任务异常中止：{e}"))?
        .map_err(|e| e.to_string())?;
    Ok(json!({ "version": version_id, "repaired": repaired }))
}

pub async fn loaders_list(kind: &str, mc_version: &str) -> Result<Value, String> {
    let mc = mc_version.trim();
    if mc.is_empty() {
        return Err("MC 版本不能为空".into());
    }
    match kind.to_ascii_lowercase().as_str() {
        "fabric" => {
            let list = loaders::list_fabric_loaders(mc)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(list).map_err(|e| e.to_string())
        }
        "quilt" => {
            let list = loaders::list_quilt_loaders(mc)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(list).map_err(|e| e.to_string())
        }
        "neoforge" => {
            let list = loaders::list_neoforge_versions(mc)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(list).map_err(|e| e.to_string())
        }
        "forge" => {
            let list = loaders::list_forge_versions(mc)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(list).map_err(|e| e.to_string())
        }
        "optifine" => {
            let list = loaders::list_optifine_versions(mc)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(list).map_err(|e| e.to_string())
        }
        other => Err(format!("不支持的加载器类型：{other}")),
    }
}

pub async fn loaders_install(args: &Value, sink: &dyn EventSink) -> Result<Value, String> {
    let mc_version = args
        .get("mcVersion")
        .or_else(|| args.get("mc_version"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "MC 版本不能为空".to_string())?;
    let spec_val = args
        .get("loader")
        .or_else(|| args.get("spec"))
        .ok_or_else(|| "缺少 loader 参数".to_string())?;
    let spec: LoaderSpec =
        serde_json::from_value(spec_val.clone()).map_err(|e| format!("loader 格式无效：{e}"))?;

    let client = quartz_core::meta::http_client();
    let (tx, rx) = tokio::sync::mpsc::channel::<DownloadProgress>(64);
    let mc_owned = mc_version.to_string();
    let task =
        tokio::spawn(async move { instance::install_loader(&client, &mc_owned, &spec, tx).await });
    forward_progress(rx, "download://progress", sink).await;
    let id = task
        .await
        .map_err(|e| format!("加载器安装异常中止：{e}"))?
        .map_err(|e| e.to_string())?;
    Ok(json!({ "id": id, "mcVersion": mc_version }))
}

fn str_vec(args: &Value, key: &str) -> Vec<String> {
    args.get(key)
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(ToString::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn resolve_dest_dir(kind: &str, instance_id: Option<&str>) -> Result<PathBuf, String> {
    let ck = ContentKind::parse(kind).ok_or_else(|| format!("不支持的内容类型：{kind}"))?;
    let global_iso = quartz_core::settings::load()
        .version_isolation
        .unwrap_or(false);
    let inst_dir = instance_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|id| quartz_core::paths::resolve_game_dir(Some(id), global_iso));
    Ok(content::content_dir(ck, inst_dir.as_deref()))
}

pub async fn modrinth_search(args: &Value) -> Result<Value, String> {
    let q = SearchQuery {
        query: args
            .get("query")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        project_type: args
            .get("projectType")
            .or_else(|| args.get("project_type"))
            .and_then(Value::as_str)
            .unwrap_or("mod")
            .to_string(),
        loaders: str_vec(args, "loaders"),
        game_versions: {
            let v = str_vec(args, "gameVersions");
            if v.is_empty() {
                str_vec(args, "game_versions")
            } else {
                v
            }
        },
        categories: str_vec(args, "categories"),
        index: args
            .get("index")
            .and_then(Value::as_str)
            .unwrap_or("relevance")
            .to_string(),
        offset: args.get("offset").and_then(Value::as_u64).unwrap_or(0) as u32,
        limit: args
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(20)
            .clamp(1, 50) as u32,
    };
    let client = quartz_core::meta::http_client();
    let resp = modrinth::search(&client, &q)
        .await
        .map_err(|e| e.to_string())?;
    serde_json::to_value(resp).map_err(|e| e.to_string())
}

pub async fn modrinth_project(id_or_slug: &str) -> Result<Value, String> {
    let client = quartz_core::meta::http_client();
    let detail = modrinth::project(&client, id_or_slug)
        .await
        .map_err(|e| e.to_string())?;
    serde_json::to_value(detail).map_err(|e| e.to_string())
}

pub async fn modrinth_versions(args: &Value) -> Result<Value, String> {
    let project_id = args
        .get("projectId")
        .or_else(|| args.get("project_id"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "projectId 不能为空".to_string())?;
    let loaders = str_vec(args, "loaders");
    let game_versions = {
        let v = str_vec(args, "gameVersions");
        if v.is_empty() {
            str_vec(args, "game_versions")
        } else {
            v
        }
    };
    let client = quartz_core::meta::http_client();
    let list = modrinth::versions(&client, project_id, &loaders, &game_versions)
        .await
        .map_err(|e| e.to_string())?;
    serde_json::to_value(list).map_err(|e| e.to_string())
}

pub async fn modrinth_install(args: &Value, sink: &dyn EventSink) -> Result<Value, String> {
    let version_id = args
        .get("versionId")
        .or_else(|| args.get("version_id"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "versionId 不能为空".to_string())?;
    let kind = args.get("kind").and_then(Value::as_str).unwrap_or("mods");
    let instance_id = args
        .get("instanceId")
        .or_else(|| args.get("instance_id"))
        .and_then(Value::as_str);
    let dest_dir = resolve_dest_dir(kind, instance_id)?;
    let client = quartz_core::meta::http_client();
    let ver = modrinth::version(&client, version_id)
        .await
        .map_err(|e| e.to_string())?;
    let report = modrinth::install_version(&client, ver, &dest_dir, |p| {
        if let Ok(v) = serde_json::to_value(&p) {
            sink.emit("modrinth://progress", v);
        }
    })
    .await
    .map_err(|e| e.to_string())?;
    serde_json::to_value(report).map_err(|e| e.to_string())
}

pub async fn curseforge_search(args: &Value) -> Result<Value, String> {
    let q = CfSearchQuery {
        query: args
            .get("query")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        kind: args
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("mods")
            .to_string(),
        categories: str_vec(args, "categories"),
        loader: args
            .get("loader")
            .and_then(Value::as_str)
            .map(ToString::to_string),
        game_version: args
            .get("gameVersion")
            .or_else(|| args.get("game_version"))
            .and_then(Value::as_str)
            .map(ToString::to_string),
        sort: args
            .get("sort")
            .and_then(Value::as_str)
            .unwrap_or("popularity")
            .to_string(),
        offset: args.get("offset").and_then(Value::as_u64).unwrap_or(0) as u32,
        limit: args
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(20)
            .clamp(1, 50) as u32,
    };
    let client = quartz_core::meta::http_client();
    let resp = curseforge::search(&client, &q)
        .await
        .map_err(|e| e.to_string())?;
    serde_json::to_value(resp).map_err(|e| e.to_string())
}

pub async fn curseforge_project(project_id: i64) -> Result<Value, String> {
    let client = quartz_core::meta::http_client();
    let detail = curseforge::project(&client, project_id)
        .await
        .map_err(|e| e.to_string())?;
    serde_json::to_value(detail).map_err(|e| e.to_string())
}

pub async fn curseforge_versions(args: &Value) -> Result<Value, String> {
    let project_id = args
        .get("projectId")
        .or_else(|| args.get("project_id"))
        .and_then(Value::as_i64)
        .ok_or_else(|| "projectId 不能为空".to_string())?;
    let game_version = args
        .get("gameVersion")
        .or_else(|| args.get("game_version"))
        .and_then(Value::as_str);
    let loader = args.get("loader").and_then(Value::as_str);
    let client = quartz_core::meta::http_client();
    let list = curseforge::versions(&client, project_id, game_version, loader)
        .await
        .map_err(|e| e.to_string())?;
    serde_json::to_value(list).map_err(|e| e.to_string())
}

pub async fn curseforge_install(args: &Value, sink: &dyn EventSink) -> Result<Value, String> {
    let project_id = args
        .get("projectId")
        .or_else(|| args.get("project_id"))
        .and_then(Value::as_i64)
        .ok_or_else(|| "projectId 不能为空".to_string())?;
    let file_id = args
        .get("fileId")
        .or_else(|| args.get("file_id"))
        .and_then(Value::as_i64)
        .ok_or_else(|| "fileId 不能为空".to_string())?;
    let kind = args.get("kind").and_then(Value::as_str).unwrap_or("mods");
    let instance_id = args
        .get("instanceId")
        .or_else(|| args.get("instance_id"))
        .and_then(Value::as_str);
    let dest_dir = resolve_dest_dir(kind, instance_id)?;
    let client = quartz_core::meta::http_client();
    let main_file = curseforge::file_detail(&client, project_id, file_id)
        .await
        .map_err(|e| e.to_string())?;
    let report = curseforge::install_files(&client, main_file, Vec::new(), &dest_dir, kind, |p| {
        if let Ok(v) = serde_json::to_value(&p) {
            sink.emit("curseforge://progress", v);
        }
    })
    .await
    .map_err(|e| e.to_string())?;
    serde_json::to_value(report).map_err(|e| e.to_string())
}

pub async fn native_mods_search(args: &Value) -> Result<Value, String> {
    let source = NativeRegistry::parse(
        args.get("source")
            .and_then(Value::as_str)
            .unwrap_or("sunrise"),
    )
    .map_err(|e| e.to_string())?;
    let q = NativeSearchQuery {
        query: args
            .get("query")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        kind: args
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("mod")
            .to_string(),
        categories: str_vec(args, "categories"),
        loader: args
            .get("loader")
            .and_then(Value::as_str)
            .map(ToString::to_string),
        game_version: args
            .get("gameVersion")
            .or_else(|| args.get("game_version"))
            .and_then(Value::as_str)
            .map(ToString::to_string),
        index: args
            .get("index")
            .and_then(Value::as_str)
            .unwrap_or("relevance")
            .to_string(),
        offset: args.get("offset").and_then(Value::as_u64).unwrap_or(0) as u32,
        limit: args
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(50)
            .clamp(1, 100) as u32,
    };
    let client = quartz_core::meta::http_client();
    let resp = native_mods::search(&client, source, &q)
        .await
        .map_err(|e| e.to_string())?;
    serde_json::to_value(resp).map_err(|e| e.to_string())
}

pub async fn native_mods_project(args: &Value) -> Result<Value, String> {
    let source = NativeRegistry::parse(
        args.get("source")
            .and_then(Value::as_str)
            .unwrap_or("sunrise"),
    )
    .map_err(|e| e.to_string())?;
    let id = args
        .get("project")
        .or_else(|| args.get("projectId"))
        .or_else(|| args.get("id"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "project 不能为空".to_string())?;
    let client = quartz_core::meta::http_client();
    let detail = native_mods::project(&client, source, id)
        .await
        .map_err(|e| e.to_string())?;
    serde_json::to_value(detail).map_err(|e| e.to_string())
}

pub async fn native_mods_versions(args: &Value) -> Result<Value, String> {
    let source = NativeRegistry::parse(
        args.get("source")
            .and_then(Value::as_str)
            .unwrap_or("sunrise"),
    )
    .map_err(|e| e.to_string())?;
    let project_id = args
        .get("projectId")
        .or_else(|| args.get("project_id"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "projectId 不能为空".to_string())?;
    let client = quartz_core::meta::http_client();
    let list = native_mods::versions(&client, source, project_id)
        .await
        .map_err(|e| e.to_string())?;
    serde_json::to_value(list).map_err(|e| e.to_string())
}

pub async fn native_mods_install(args: &Value, sink: &dyn EventSink) -> Result<Value, String> {
    let source = NativeRegistry::parse(
        args.get("source")
            .and_then(Value::as_str)
            .unwrap_or("sunrise"),
    )
    .map_err(|e| e.to_string())?;
    let project_id = args
        .get("projectId")
        .or_else(|| args.get("project_id"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "projectId 不能为空".to_string())?;
    let version_id = args
        .get("versionId")
        .or_else(|| args.get("version_id"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "versionId 不能为空".to_string())?;
    let kind = args.get("kind").and_then(Value::as_str).unwrap_or("mod");
    let instance_id = args
        .get("instanceId")
        .or_else(|| args.get("instance_id"))
        .and_then(Value::as_str);
    let dest_dir = resolve_dest_dir(kind, instance_id)?;
    let client = quartz_core::meta::http_client();
    let report = native_mods::install_version(&client, source, project_id, version_id, &dest_dir, |p| {
        if let Ok(v) = serde_json::to_value(&p) {
            sink.emit("modrinth://progress", v);
        }
    })
    .await
    .map_err(|e| e.to_string())?;
    serde_json::to_value(report).map_err(|e| e.to_string())
}
