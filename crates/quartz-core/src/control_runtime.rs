//! 控件运行时多协议实时求值引擎（Raw-First 架构）。
//!
//! 导入第三方布局（Pojav / Prisma / FCL / Zalith Launcher 2）时不再只依赖
//! 导入期静态 1280x720 坐标；原始 JSON 无损保存在 `ControlLayout.raw_payload` 中，
//! 运行时由本模块结合真实设备分辨率、DPI 密度与刘海屏安全区（SafeArea）
//! 实时求值生成精准的控件布局，彻底消除跨分辨率拉伸与语义丢失。

use crate::control_import::{import_any_layout_for_viewport, ViewportSpec};
use crate::controls::{
    active_id, read_layout, resolved_layout_path, ControlLayout, CLASSIC_ID,
};
use std::path::PathBuf;

/// 按真实视口规格实时求值一个布局（有 `raw_payload` 则走原协议直读求值，否则按安全区等比适配）。
pub fn resolve_layout_for_viewport(layout: &ControlLayout, vp: ViewportSpec) -> ControlLayout {
    let vp = vp.sanitized();
    if let Some(raw) = &layout.raw_payload {
        if layout.source_format.as_deref() != Some("quartz") {
            if let Ok(raw_str) = serde_json::to_string(raw) {
                if let Ok(mut rep) = import_any_layout_for_viewport(
                    &raw_str,
                    Some(&layout.id),
                    Some(&layout.name),
                    vp,
                ) {
                    rep.layout.id = layout.id.clone();
                    rep.layout.name = layout.name.clone();
                    rep.layout.source_format = layout.source_format.clone();
                    rep.layout.raw_payload = None;
                    return rep.layout;
                }
            }
        }
    }

    // Quartz 原生布局：按安全区与真实画布等比映射
    let mut out = layout.clone();
    out.raw_payload = None;
    let cw = (out.canvas[0] as f64).max(320.0);
    let ch = (out.canvas[1] as f64).max(200.0);
    let uw = vp.usable_w();
    let uh = vp.usable_h();
    let sx = uw / cw;
    let sy = uh / ch;
    let scale_dim = sx.min(sy).clamp(0.4, 3.0);

    out.canvas = [vp.width.round() as u32, vp.height.round() as u32];
    let min_x = vp.safe_left.round() as i32;
    let min_y = vp.safe_top.round() as i32;
    let max_x_edge = (vp.width - vp.safe_right).round() as i32;
    let max_y_edge = (vp.height - vp.safe_bottom).round() as i32;

    for b in &mut out.buttons {
        let bw = ((b.w as f64) * scale_dim).round().max(18.0) as i32;
        let bh = ((b.h as f64) * scale_dim).round().max(18.0) as i32;
        let bx = (vp.safe_left + (b.x as f64) * sx).round() as i32;
        let by = (vp.safe_top + (b.y as f64) * sy).round() as i32;
        b.w = bw.clamp(18, out.canvas[0] as i32);
        b.h = bh.clamp(18, out.canvas[1] as i32);
        b.x = bx.clamp(min_x, (max_x_edge - b.w).max(min_x));
        b.y = by.clamp(min_y, (max_y_edge - b.h).max(min_y));
    }
    out
}

/// 从指定 `game_root` 目录读取当前激活布局并按真机视口实时求值（供 Android 独立进程 JNI 直调）。
pub fn resolve_active_layout_in_root(
    game_root: &std::path::Path,
    vp: ViewportSpec,
) -> Result<Option<ControlLayout>, String> {
    let dir = game_root.join("controls");
    let ptr_path = dir.join("active.json");
    let Ok(ptr_text) = std::fs::read_to_string(&ptr_path) else {
        return Ok(None);
    };
    let Ok(ptr_val) = serde_json::from_str::<serde_json::Value>(&ptr_text) else {
        return Ok(None);
    };
    let id = ptr_val
        .get("id")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .trim();
    if id.is_empty() || id == CLASSIC_ID {
        return Ok(None);
    }
    let layout_path = dir.join(format!("{id}.json"));
    let text = std::fs::read_to_string(&layout_path)
        .map_err(|e| format!("读取布局 {id} 失败：{e}"))?;
    let layout: ControlLayout =
        serde_json::from_str(&text).map_err(|e| format!("解析布局 {id} 失败：{e}"))?;
    Ok(Some(resolve_layout_for_viewport(&layout, vp)))
}

/// 读取当前激活布局并按指定视口实时求值；若激活为 `classic` 则返回 `Ok(None)`。
pub fn resolve_active_layout_for_viewport(
    vp: ViewportSpec,
) -> Result<Option<ControlLayout>, String> {
    let Some(id) = active_id() else {
        return Ok(None);
    };
    if id.is_empty() || id == CLASSIC_ID {
        return Ok(None);
    }
    let layout = read_layout(&id)?;
    Ok(Some(resolve_layout_for_viewport(&layout, vp)))
}

/// 将当前激活布局按指定视口实时求值并写入 `<id>.resolved.json` 供原生游戏层零开销读取。
pub fn prepare_resolved_active_for_viewport(
    vp: ViewportSpec,
) -> Result<Option<PathBuf>, String> {
    let Some(resolved) = resolve_active_layout_for_viewport(vp)? else {
        return Ok(None);
    };
    let path = resolved_layout_path(&resolved.id);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建控件目录失败：{e}"))?;
    }
    let json = serde_json::to_string(&resolved).map_err(|e| format!("序列化求值布局失败：{e}"))?;
    std::fs::write(&path, json).map_err(|e| format!("写入求值布局失败：{e}"))?;
    Ok(Some(path))
}

/// 导出控件的无损原始 JSON（若存在 `raw_payload` 则原样导出，否则导出 `ControlLayout`）。
pub fn export_raw_layout(id: &str) -> Result<String, String> {
    let layout = read_layout(id)?;
    if let Some(raw) = &layout.raw_payload {
        serde_json::to_string_pretty(raw).map_err(|e| format!("序列化原始布局失败：{e}"))
    } else {
        serde_json::to_string_pretty(&layout).map_err(|e| format!("序列化布局失败：{e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control_import::import_any_layout;

    #[test]
    fn raw_payload_resolves_dynamically_for_notched_device_viewport() {
        let prisma_json = r#"{
            "version": 8,
            "scaledAt": 100,
            "mControlDataList": [
                {
                    "name": "菜单",
                    "keycodes": [-1, 0, 0, 0],
                    "dynamicX": "0.996 * ${screen_width} - ${width}",
                    "dynamicY": "0.0 * ${screen_height}",
                    "width": 50,
                    "height": 50
                }
            ]
        }"#;
        let rep = import_any_layout(prisma_json, Some("prisma_raw_test"), None).unwrap();
        assert!(rep.layout.raw_payload.is_some());
        // 基准 1280x720 下 x ≈ 1207
        assert!(rep.layout.buttons[0].x > 1100 && rep.layout.buttons[0].x < 1280);

        // 真机 iPhone 16 Pro 横屏（2532x1170, density 3.0, 安全区左右各 132px）
        let iphone_vp = ViewportSpec {
            width: 2532.0,
            height: 1170.0,
            density: 3.0,
            safe_left: 132.0,
            safe_top: 0.0,
            safe_right: 132.0,
            safe_bottom: 63.0,
        };
        let resolved = resolve_layout_for_viewport(&rep.layout, iphone_vp);
        assert_eq!(resolved.canvas, [2532, 1170]);
        assert!(resolved.raw_payload.is_none());
        let b = &resolved.buttons[0];
        // 必须在右侧安全区内（<= 2532 - 132 - b.w），且不会停留在 1280 附近
        assert!(b.x > 2000, "expected x near right edge on 2532w, got {}", b.x);
        assert!(b.x + b.w <= 2532 - 132, "expected x+w inside safe_right, got {}+{}", b.x, b.w);
    }
}
