//! 实例（Instance）与内容目录（mods / resourcepacks / shaderpacks / saves / screenshots）
//! 统一后端服务。

use quartz_core::content::{self, ContentKind};
use quartz_core::instance::{CreateInstance, InstanceStore, LoaderSpec};
use serde_json::{json, Value};
use std::path::PathBuf;

/// 全平台统一的实例仓库定位：`.minecraft`（Version = Instance，目录在 `.minecraft/versions/<id>/`）。
pub fn store() -> InstanceStore {
    InstanceStore::new(quartz_core::paths::minecraft_dir())
}

fn resolve_instance_dir(instance_id: Option<&str>) -> Option<PathBuf> {
    let id = instance_id.map(str::trim).filter(|s| !s.is_empty())?;
    let global_iso = quartz_core::settings::load()
        .version_isolation
        .unwrap_or(false);
    Some(quartz_core::paths::resolve_game_dir(Some(id), global_iso))
}

fn gen_instance_id(mc_version: &str) -> String {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("{}-{}", mc_version.replace('.', "_"), ts)
}

pub fn list() -> Result<Value, String> {
    let list = store().load().map_err(|e| e.to_string())?;
    serde_json::to_value(list).map_err(|e| e.to_string())
}

pub fn get(id: &str) -> Result<Value, String> {
    let inst = store().get(id).map_err(|e| e.to_string())?;
    serde_json::to_value(inst).map_err(|e| e.to_string())
}

pub fn create(args: &Value) -> Result<Value, String> {
    let name = args
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "实例名不能为空".to_string())?;
    let mc_version = args
        .get("mcVersion")
        .or_else(|| args.get("mc_version"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "MC 版本不能为空".to_string())?;
    let id = args
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .unwrap_or_else(|| gen_instance_id(mc_version));
    let loader: Option<LoaderSpec> = match args.get("loader") {
        Some(v) if !v.is_null() => {
            Some(serde_json::from_value(v.clone()).map_err(|e| format!("loader 格式无效：{e}"))?)
        }
        _ => None,
    };
    let java_major = args
        .get("javaMajor")
        .or_else(|| args.get("java_major"))
        .and_then(Value::as_u64)
        .map(|v| v as u32)
        .unwrap_or(17);
    let memory_mb = args
        .get("memoryMb")
        .or_else(|| args.get("memory_mb"))
        .and_then(Value::as_u64)
        .map(|v| (v as u32).clamp(512, 8192))
        .unwrap_or_else(|| quartz_core::settings::load().memory_mb.unwrap_or(2048));

    let inst = store()
        .create(CreateInstance {
            id,
            name: name.to_string(),
            mc_version: mc_version.to_string(),
            loader,
            java_major,
            memory_mb,
        })
        .map_err(|e| e.to_string())?;
    serde_json::to_value(inst).map_err(|e| e.to_string())
}

pub fn delete(id: &str) -> Result<Value, String> {
    let removed = store().delete(id).map_err(|e| e.to_string())?;
    // 若删掉的是当前选中实例，清空 selected_instance 防止悬挂引用。
    let mut s = quartz_core::settings::load();
    if s.selected_instance.as_deref() == Some(id) {
        s.selected_instance = None;
        let _ = quartz_core::settings::save(&s);
    }
    Ok(json!({ "deleted": removed, "id": id }))
}

pub fn rename(id: &str, name: &str) -> Result<Value, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("实例名不能为空".into());
    }
    let updated = store()
        .update(id, |i| {
            i.name = name.to_string();
        })
        .map_err(|e| e.to_string())?;
    serde_json::to_value(updated).map_err(|e| e.to_string())
}

pub fn duplicate(id: &str, new_name: &str) -> Result<Value, String> {
    let new_name = new_name.trim();
    if new_name.is_empty() {
        return Err("新实例名不能为空".into());
    }
    let src = store()
        .get(id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("实例不存在：{id}"))?;
    let new_id = gen_instance_id(&src.mc_version);
    let inst = store()
        .duplicate(id, &new_id, new_name)
        .map_err(|e| e.to_string())?;
    serde_json::to_value(inst).map_err(|e| e.to_string())
}

pub fn select(id: Option<&str>) -> Result<Value, String> {
    let id = id.map(str::trim).filter(|s| !s.is_empty());
    if let Some(target) = id {
        if store().get(target).map_err(|e| e.to_string())?.is_none() {
            return Err(format!("实例不存在：{target}"));
        }
    }
    let mut s = quartz_core::settings::load();
    s.selected_instance = id.map(ToString::to_string);
    quartz_core::settings::save(&s).map_err(|e| e.to_string())?;
    Ok(json!({ "selectedInstance": s.selected_instance }))
}

pub fn set_memory(id: &str, memory_mb: u32) -> Result<Value, String> {
    let clamped = memory_mb.clamp(512, 8192);
    let updated = store()
        .update(id, |i| {
            i.memory_mb = clamped;
        })
        .map_err(|e| e.to_string())?;
    serde_json::to_value(updated).map_err(|e| e.to_string())
}

pub fn set_renderer(id: &str, renderer: Option<&str>) -> Result<Value, String> {
    let renderer = renderer
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let updated = store()
        .update(id, |i| {
            i.renderer = renderer;
        })
        .map_err(|e| e.to_string())?;
    serde_json::to_value(updated).map_err(|e| e.to_string())
}

pub fn content_list(kind: &str, instance_id: Option<&str>) -> Result<Value, String> {
    let k = ContentKind::parse(kind).ok_or_else(|| format!("不支持的内容类型：{kind}"))?;
    let dir = resolve_instance_dir(instance_id);
    let entries = content::list_content(k, dir.as_deref()).map_err(|e| e.to_string())?;
    serde_json::to_value(entries).map_err(|e| e.to_string())
}

pub fn content_toggle(
    kind: &str,
    name: &str,
    enable: Option<bool>,
    instance_id: Option<&str>,
) -> Result<Value, String> {
    let k = ContentKind::parse(kind).ok_or_else(|| format!("不支持的内容类型：{kind}"))?;
    let dir = resolve_instance_dir(instance_id);
    let currently_enabled = !name.ends_with(".disabled");
    if let Some(want) = enable {
        if want == currently_enabled {
            return Ok(json!({ "name": name, "enabled": want }));
        }
    }
    let new_name = content::toggle_content(k, name, dir.as_deref()).map_err(|e| e.to_string())?;
    let now_enabled = !new_name.ends_with(".disabled");
    Ok(json!({ "name": new_name, "enabled": now_enabled }))
}

pub fn content_delete(kind: &str, name: &str, instance_id: Option<&str>) -> Result<Value, String> {
    let k = ContentKind::parse(kind).ok_or_else(|| format!("不支持的内容类型：{kind}"))?;
    let dir = resolve_instance_dir(instance_id);
    let deleted = content::delete_content(k, name, dir.as_deref()).map_err(|e| e.to_string())?;
    Ok(json!({ "deleted": deleted, "name": name }))
}
