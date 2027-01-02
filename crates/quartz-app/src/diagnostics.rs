//! 日志查看、崩溃分析报告与触控布局管理统一后端服务。

use quartz_core::{controls, crash};
use serde_json::{json, Value};

pub fn logs_list() -> Value {
    let mut out: Vec<Value> = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for dir in [
        quartz_core::paths::logs_dir(),
        quartz_core::paths::game_root().join("logs"),
    ] {
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if !seen.insert(name.clone()) {
                    continue;
                }
                let meta = e.metadata().ok();
                out.push(json!({
                    "name": name,
                    "size": meta.as_ref().map(|m| m.len()).unwrap_or(0),
                    "modified": meta
                        .as_ref()
                        .and_then(|m| m.modified().ok())
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_millis() as u64)
                        .unwrap_or(0),
                }));
            }
        }
    }
    out.sort_by_key(|v| std::cmp::Reverse(v["modified"].as_u64().unwrap_or(0)));
    json!({ "logs": out })
}

pub fn logs_read(name: &str, max_lines: usize) -> Result<Value, String> {
    if name.is_empty() || name.contains('/') || name.contains('\\') || name.contains("..") {
        return Err("非法日志名".into());
    }
    let limit = max_lines.clamp(1, 5000);
    for dir in [
        quartz_core::paths::logs_dir(),
        quartz_core::paths::game_root().join("logs"),
    ] {
        let p = dir.join(name);
        if p.is_file() {
            let text = std::fs::read_to_string(&p).map_err(|e| e.to_string())?;
            let tail: Vec<&str> = text.lines().rev().take(limit).collect();
            let body = tail.into_iter().rev().collect::<Vec<_>>().join("\n");
            return Ok(json!({ "name": name, "text": body }));
        }
    }
    Err(format!("日志不存在：{name}"))
}

pub fn crash_list() -> Result<Value, String> {
    let reports = crash::list_reports();
    serde_json::to_value(reports).map_err(|e| e.to_string())
}

pub fn crash_read(id: &str) -> Result<Value, String> {
    let report = crash::read_report(id).ok_or_else(|| format!("崩溃报告不存在：{id}"))?;
    let text = crash::render_text(&report);
    let mut val = serde_json::to_value(&report).map_err(|e| e.to_string())?;
    if let Some(obj) = val.as_object_mut() {
        obj.insert("renderedText".into(), Value::String(text));
    }
    Ok(val)
}

pub fn crash_delete(id: &str) -> Result<Value, String> {
    if id.is_empty() || id.contains('/') || id.contains('\\') || id.contains("..") {
        return Err("非法报告 ID".into());
    }
    let path = crash::reports_dir().join(format!("{id}.json"));
    let existed = path.exists();
    if existed {
        std::fs::remove_file(&path).map_err(|e| e.to_string())?;
    }
    Ok(json!({ "deleted": existed, "id": id }))
}

pub fn controls_list() -> Result<Value, String> {
    let list = controls::list_layouts();
    serde_json::to_value(list).map_err(|e| e.to_string())
}

pub fn controls_read(id: &str) -> Result<Value, String> {
    let layout = controls::read_layout(id)?;
    serde_json::to_value(layout).map_err(|e| e.to_string())
}

pub fn controls_write(layout_val: &Value) -> Result<Value, String> {
    let layout: controls::ControlLayout =
        serde_json::from_value(layout_val.clone()).map_err(|e| format!("布局 JSON 无效：{e}"))?;
    controls::write_layout(&layout)?;
    serde_json::to_value(layout).map_err(|e| e.to_string())
}

pub fn controls_delete(id: &str) -> Result<Value, String> {
    controls::delete_layout(id)?;
    Ok(json!({ "deleted": true, "id": id }))
}

pub fn controls_active() -> Value {
    json!({ "id": controls::active_id().unwrap_or_else(|| controls::CLASSIC_ID.into()) })
}

pub fn controls_set_active(id: &str) -> Result<Value, String> {
    controls::set_active_layout(id)?;
    Ok(controls_active())
}

pub fn controls_default() -> Result<Value, String> {
    serde_json::from_str(controls::default_layout_json()).map_err(|e| e.to_string())
}

pub fn tasks_list() -> Value {
    let list = quartz_core::game::TaskSystem::global().list();
    json!({ "tasks": list })
}

fn dir_bytes(path: &std::path::Path) -> u64 {
    let mut sum = 0u64;
    if let Ok(rd) = std::fs::read_dir(path) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                sum = sum.saturating_add(dir_bytes(&p));
            } else if let Ok(m) = e.metadata() {
                sum = sum.saturating_add(m.len());
            }
        }
    }
    sum
}

/// 类似 PCL2 / HMCL 的存储空间分布统计（版本 / 资产 / 库 / 实例 / 运行时 / 日志）。
pub fn storage_summary() -> Value {
    let root = quartz_core::paths::game_root();
    let versions = dir_bytes(&quartz_core::paths::versions_dir());
    let libraries = dir_bytes(&quartz_core::paths::libraries_dir());
    let assets = dir_bytes(&quartz_core::paths::assets_dir());
    let instances = dir_bytes(&crate::instances::store().instances_dir());
    let runtimes = dir_bytes(&quartz_core::paths::runtime_dir());
    let logs = dir_bytes(&quartz_core::paths::logs_dir());
    let total_used = versions
        .saturating_add(libraries)
        .saturating_add(assets)
        .saturating_add(instances)
        .saturating_add(runtimes)
        .saturating_add(logs);
    json!({
        "root": root.to_string_lossy(),
        "freeBytes": quartz_core::space::free_space(&root),
        "totalUsedBytes": total_used,
        "breakdown": {
            "versions": versions,
            "libraries": libraries,
            "assets": assets,
            "instances": instances,
            "runtimes": runtimes,
            "logs": logs,
        }
    })
}

/// 安全清理临时下载残留（`.part` / `.qz-part` / `.staging`）。
pub fn storage_clear_cache() -> Value {
    let mut deleted_files = 0u64;
    let mut freed_bytes = 0u64;
    let roots = [
        quartz_core::paths::runtime_dir(),
        quartz_core::paths::versions_dir(),
        quartz_core::paths::libraries_dir(),
        quartz_core::paths::assets_dir(),
    ];
    for dir in roots {
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.ends_with(".part") || name.ends_with(".qz-part") || name.ends_with(".staging")
                {
                    let p = e.path();
                    if p.is_dir() {
                        freed_bytes = freed_bytes.saturating_add(dir_bytes(&p));
                        if std::fs::remove_dir_all(&p).is_ok() {
                            deleted_files += 1;
                        }
                    } else if let Ok(m) = e.metadata() {
                        let sz = m.len();
                        if std::fs::remove_file(&p).is_ok() {
                            freed_bytes = freed_bytes.saturating_add(sz);
                            deleted_files += 1;
                        }
                    }
                }
            }
        }
    }
    json!({
        "deletedEntries": deleted_files,
        "freedBytes": freed_bytes,
    })
}

/// 读取截图并返回 Base64 Data URL（供 iOS / Android 图库直接预览）。
pub fn read_screenshot_data(name: &str, instance_id: Option<&str>) -> Result<Value, String> {
    use base64::Engine as _;
    if name.is_empty() || name.contains('/') || name.contains('\\') || name.contains("..") {
        return Err("非法截图文件名".into());
    }
    let global_iso = quartz_core::settings::load()
        .version_isolation
        .unwrap_or(false);
    let inst_dir = instance_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|id| quartz_core::paths::resolve_game_dir(Some(id), global_iso));
    let dir = quartz_core::content::content_dir(
        quartz_core::content::ContentKind::Screenshots,
        inst_dir.as_deref(),
    );
    let path = dir.join(name);
    if !path.is_file() {
        return Err(format!("截图不存在：{name}"));
    }
    let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
    let mime = if name.to_ascii_lowercase().ends_with(".jpg")
        || name.to_ascii_lowercase().ends_with(".jpeg")
    {
        "image/jpeg"
    } else {
        "image/png"
    };
    let encoded = base64::engine::general_purpose::STANDARD.encode(&bytes);
    Ok(json!({
        "name": name,
        "size": bytes.len(),
        "dataUrl": format!("data:{mime};base64,{encoded}"),
    }))
}
