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
