//! 现代触控控件系统与视觉主题模块（跨平台共享，纯 Rust 实现）。
//!
//! 解决旧版控件简陋、按钮呆板的问题：
//! - **视觉主题（`ControlTheme`）**：毛玻璃半透明质感、圆角/胶囊/圆形/超椭圆形态、高光描边、
//!   按压缩放动画与触觉反馈、图标开关，Android（`GameControls.kt`）与 iOS 共用同一配置；
//! - **现代内置预设**：直接生成通过 `quartz_core::controls::validate` 校验的标准 1280×720
//!   `ControlLayout`（含虚拟摇杆、`modern_pro` 全能触控、`pvp_claw` 四指 PvP、`minimal_pad` 极简纯净）；
//! - **导入 / 导出**：标准 JSON 布局包导出与校验导入，便于玩家间一键分享键位与视觉主题。

use quartz_core::controls::{
    read_layout, set_active_layout, write_layout, ControlButton, ControlLayout,
};
use quartz_core::paths;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ControlTheme {
    /// 视觉风格预设：frosted_glass | minimal_outline | neon_edge | flat_dark
    pub preset_style: String,
    /// 按键形状：rounded | pill | circle | squircle
    pub shape: String,
    /// 圆角半径（dp，4.0..=32.0）
    pub corner_radius_dp: f32,
    /// 整体不透明度（0.2..=1.0）
    pub opacity: f32,
    /// 常态背景色（#AARRGGBB）
    pub bg_color: String,
    /// 激活/按下高亮背景色（#AARRGGBB）
    pub active_bg_color: String,
    /// 边框高光色（#AARRGGBB）
    pub border_color: String,
    /// 文字与图标颜色（#AARRGGBB）
    pub text_color: String,
    /// 边框粗细（dp，0.5..=3.0）
    pub border_width_dp: f32,
    /// 按压缩放比例（0.85..=1.0，默认 0.93）
    pub press_scale: f32,
    /// 按键触觉反馈
    pub haptic_feedback: bool,
    /// 显示图标（而非纯文字）
    pub show_icons: bool,
}

impl Default for ControlTheme {
    fn default() -> Self {
        Self {
            preset_style: "frosted_glass".into(),
            shape: "rounded".into(),
            corner_radius_dp: 16.0,
            opacity: 0.78,
            bg_color: "#B8121824".into(),
            active_bg_color: "#CC0284C7".into(),
            border_color: "#52FFFFFF".into(),
            text_color: "#F8FAFC".into(),
            border_width_dp: 1.2,
            press_scale: 0.93,
            haptic_feedback: true,
            show_icons: true,
        }
    }
}

fn theme_path() -> PathBuf {
    paths::config_dir().join("quartz-control-theme.json")
}

pub fn load_theme() -> ControlTheme {
    std::fs::read_to_string(theme_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn save_theme(theme: &ControlTheme) -> Result<(), String> {
    let p = theme_path();
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(theme).map_err(|e| e.to_string())?;
    std::fs::write(&p, text).map_err(|e| e.to_string())
}

pub fn theme_get() -> Value {
    let t = load_theme();
    let mut v = serde_json::to_value(&t).unwrap_or_else(|_| json!({}));
    if let Some(obj) = v.as_object_mut() {
        obj.insert(
            "supportedStyles".into(),
            json!(["frosted_glass", "minimal_outline", "neon_edge", "flat_dark"]),
        );
        obj.insert(
            "supportedShapes".into(),
            json!(["rounded", "pill", "circle", "squircle"]),
        );
    }
    v
}

pub fn theme_update(args: &Value) -> Result<Value, String> {
    let mut t = load_theme();
    if let Some(style) = args.get("presetStyle").and_then(Value::as_str) {
        apply_style_preset(&mut t, style);
    }
    if let Some(shape) = args.get("shape").and_then(Value::as_str) {
        t.shape = match shape.trim().to_ascii_lowercase().as_str() {
            "pill" => "pill",
            "circle" => "circle",
            "squircle" => "squircle",
            _ => "rounded",
        }
        .into();
    }
    if let Some(r) = args.get("cornerRadiusDp").and_then(Value::as_f64) {
        t.corner_radius_dp = (r as f32).clamp(4.0, 32.0);
    }
    if let Some(o) = args.get("opacity").and_then(Value::as_f64) {
        t.opacity = (o as f32).clamp(0.2, 1.0);
    }
    if let Some(c) = args.get("bgColor").and_then(Value::as_str) {
        if is_hex_color(c) {
            t.bg_color = c.trim().to_string();
        }
    }
    if let Some(c) = args.get("activeBgColor").and_then(Value::as_str) {
        if is_hex_color(c) {
            t.active_bg_color = c.trim().to_string();
        }
    }
    if let Some(c) = args.get("borderColor").and_then(Value::as_str) {
        if is_hex_color(c) {
            t.border_color = c.trim().to_string();
        }
    }
    if let Some(c) = args.get("textColor").and_then(Value::as_str) {
        if is_hex_color(c) {
            t.text_color = c.trim().to_string();
        }
    }
    if let Some(bw) = args.get("borderWidthDp").and_then(Value::as_f64) {
        t.border_width_dp = (bw as f32).clamp(0.5, 3.0);
    }
    if let Some(ps) = args.get("pressScale").and_then(Value::as_f64) {
        t.press_scale = (ps as f32).clamp(0.85, 1.0);
    }
    if let Some(b) = args.get("hapticFeedback").and_then(Value::as_bool) {
        t.haptic_feedback = b;
    }
    if let Some(b) = args.get("showIcons").and_then(Value::as_bool) {
        t.show_icons = b;
    }
    save_theme(&t)?;
    Ok(theme_get())
}

fn apply_style_preset(t: &mut ControlTheme, style: &str) {
    match style.trim().to_ascii_lowercase().as_str() {
        "minimal_outline" => {
            t.preset_style = "minimal_outline".into();
            t.bg_color = "#380B1220".into();
            t.active_bg_color = "#9938BDF8".into();
            t.border_color = "#88FFFFFF".into();
            t.text_color = "#FFFFFF".into();
            t.corner_radius_dp = 18.0;
            t.border_width_dp = 1.4;
        }
        "neon_edge" => {
            t.preset_style = "neon_edge".into();
            t.bg_color = "#C40B101D".into();
            t.active_bg_color = "#CC6366F1".into();
            t.border_color = "#AA38BDF8".into();
            t.text_color = "#E0F2FE".into();
            t.corner_radius_dp = 14.0;
            t.border_width_dp = 1.6;
        }
        "flat_dark" => {
            t.preset_style = "flat_dark".into();
            t.bg_color = "#CC18181B".into();
            t.active_bg_color = "#E627272A".into();
            t.border_color = "#33FFFFFF".into();
            t.text_color = "#F4F4F5".into();
            t.corner_radius_dp = 12.0;
            t.border_width_dp = 1.0;
        }
        _ => {
            t.preset_style = "frosted_glass".into();
            t.bg_color = "#B8121824".into();
            t.active_bg_color = "#CC0284C7".into();
            t.border_color = "#52FFFFFF".into();
            t.text_color = "#F8FAFC".into();
            t.corner_radius_dp = 16.0;
            t.border_width_dp = 1.2;
        }
    }
}

fn is_hex_color(s: &str) -> bool {
    let t = s.trim();
    t.starts_with('#')
        && (t.len() == 7 || t.len() == 9)
        && t[1..].chars().all(|c| c.is_ascii_hexdigit())
}

fn btn_key(id: &str, label: &str, key: u16, x: i32, y: i32, w: i32, h: i32) -> ControlButton {
    ControlButton {
        id: id.into(),
        kind: "key".into(),
        key: Some(key),
        label: label.into(),
        x,
        y,
        w,
        h,
        visibility: "both".into(),
        opacity: Some(0.85),
        ..Default::default()
    }
}

fn btn_mouse(
    id: &str,
    label: &str,
    mouse_button: u8,
    hold: bool,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
) -> ControlButton {
    ControlButton {
        id: id.into(),
        kind: "mouse".into(),
        mouse_button: Some(mouse_button),
        hold: Some(hold),
        label: label.into(),
        x,
        y,
        w,
        h,
        visibility: "game".into(),
        opacity: Some(0.88),
        ..Default::default()
    }
}

fn btn_special(id: &str, label: &str, action: &str, x: i32, y: i32, w: i32, h: i32) -> ControlButton {
    ControlButton {
        id: id.into(),
        kind: "special".into(),
        action: Some(action.into()),
        label: label.into(),
        x,
        y,
        w,
        h,
        visibility: "both".into(),
        opacity: Some(0.85),
        ..Default::default()
    }
}

fn btn_joystick(id: &str, x: i32, y: i32, size: i32) -> ControlButton {
    ControlButton {
        id: id.into(),
        kind: "joystick".into(),
        label: "摇杆".into(),
        x,
        y,
        w: size,
        h: size,
        visibility: "game".into(),
        opacity: Some(0.82),
        ..Default::default()
    }
}

/// 返回全部内置现代控件预设列表（元数据）。
pub fn list_presets() -> Value {
    json!({
        "presets": [
            {
                "id": "modern_pro",
                "name": "全能触控（推荐）",
                "description": "左侧丝滑摇杆 + 快捷疾跑/潜行/背包/丢弃/视角/F3/聊天 + 右侧大触控动作区",
                "recommendedStyle": "frosted_glass"
            },
            {
                "id": "pvp_claw",
                "name": "四指 PvP",
                "description": "左上连击/右上格挡四指操控 + 双击 W 疾跑 + 副手切换 + 防误触布局",
                "recommendedStyle": "neon_edge"
            },
            {
                "id": "minimal_pad",
                "name": "极简纯净",
                "description": "低遮挡高透明摇杆与核心移动/跳跃/潜行键，视野最大化",
                "recommendedStyle": "minimal_outline"
            }
        ]
    })
}

/// 生成通过 `quartz_core::controls::validate` 校验的现代标准布局。
pub fn build_preset_layout(preset_id: &str, target_id: &str) -> Result<ControlLayout, String> {
    let clean_id = target_id.trim();
    if clean_id.is_empty() {
        return Err("布局 ID 不能为空".into());
    }
    match preset_id.trim().to_ascii_lowercase().as_str() {
        "modern_pro" => Ok(ControlLayout {
            id: clean_id.into(),
            name: "全能触控".into(),
            canvas: [1280, 720],
            layers: Vec::new(),
            source_format: None,
            raw_payload: None,
            buttons: vec![
                btn_joystick("joy_move", 56, 420, 210),
                btn_special("sprint", "疾跑", "sprint", 118, 336, 86, 56),
                btn_key("sneak", "潜行", 340, 286, 560, 86, 62),
                btn_mouse("attack", "攻击", 0, false, 960, 410, 112, 92),
                btn_mouse("use", "放置", 1, false, 1100, 350, 112, 92),
                btn_key("jump", "跳跃", 32, 1080, 500, 130, 118),
                btn_key("inv", "背包", 69, 954, 540, 92, 74),
                btn_key("drop", "丢弃", 81, 954, 628, 92, 54),
                btn_special("pick", "取方", "pick", 844, 540, 86, 60),
                btn_key("chat", "聊天", 84, 520, 20, 76, 52),
                btn_key("f3", "F3", 292, 610, 20, 66, 52),
                btn_key("f5", "视角", 294, 690, 20, 76, 52),
                btn_special("ime", "键盘", "ime", 780, 20, 76, 52),
                btn_key("esc", "菜单", 256, 1172, 20, 84, 52),
            ],
        }),
        "pvp_claw" => {
            let mut w_btn = btn_key("w", "W", 87, 132, 380, 92, 82);
            w_btn.double_tap_sprint = Some(true);
            Ok(ControlLayout {
                id: clean_id.into(),
                name: "四指 PvP".into(),
                canvas: [1280, 720],
                layers: Vec::new(),
                source_format: None,
            raw_payload: None,
                buttons: vec![
                    w_btn,
                    btn_key("a", "A", 65, 32, 474, 92, 82),
                    btn_key("s", "S", 83, 132, 474, 92, 82),
                    btn_key("d", "D", 68, 232, 474, 92, 82),
                    btn_mouse("attack_claw", "连击", 0, false, 44, 116, 132, 110),
                    btn_mouse("block_claw", "格挡", 1, false, 1104, 116, 132, 110),
                    btn_key("jump", "跳", 32, 1084, 466, 144, 136),
                    btn_special("sprint", "疾跑", "sprint", 132, 286, 92, 62),
                    btn_key("sneak", "潜行", 340, 956, 520, 100, 80),
                    btn_key("offhand", "副手", 70, 956, 412, 96, 72),
                    btn_key("inv", "背包", 69, 1140, 624, 96, 62),
                    btn_key("esc", "菜单", 256, 1176, 20, 80, 50),
                ],
            })
        }
        "minimal_pad" => Ok(ControlLayout {
            id: clean_id.into(),
            name: "极简纯净".into(),
            canvas: [1280, 720],
            layers: Vec::new(),
            source_format: None,
            raw_payload: None,
            buttons: vec![
                btn_joystick("joy_min", 56, 440, 196),
                btn_key("jump", "跳", 32, 1100, 500, 120, 116),
                btn_key("sneak", "潜", 340, 984, 540, 88, 76),
                btn_key("inv", "包", 69, 1152, 24, 92, 54),
                btn_key("esc", "菜单", 256, 1044, 24, 92, 54),
            ],
        }),
        other => Err(format!("未知控件预设：{other}")),
    }
}

/// 将指定内置预设保存为命名布局并设为当前激活布局。
pub fn apply_preset(preset_id: &str, save_as: Option<&str>) -> Result<Value, String> {
    let target_id = save_as
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(preset_id);
    let layout = build_preset_layout(preset_id, target_id)?;
    write_layout(&layout)?;
    set_active_layout(target_id)?;
    Ok(json!({
        "applied": true,
        "id": target_id,
        "presetId": preset_id,
        "layout": layout,
    }))
}

/// 导出指定布局（含当前视觉主题）为可分享 JSON 字符串。
pub fn export_layout(id: &str) -> Result<Value, String> {
    let layout = read_layout(id)?;
    let bundle = json!({
        "format": "quartz-controls-v2",
        "id": id,
        "theme": load_theme(),
        "layout": layout,
    });
    let payload = serde_json::to_string_pretty(&bundle).map_err(|e| e.to_string())?;
    Ok(json!({
        "id": id,
        "payload": payload,
    }))
}

/// 通用导入任意主流启动器控件布局（Quartz / Pojav / Mojo / Amethyst / FCL / Zalith Launcher 2）。
pub fn import_layout(id: &str, payload: &str, activate: bool) -> Result<Value, String> {
    let id_opt = Some(id.trim()).filter(|s| !s.is_empty());
    let report = quartz_core::control_import::import_any_layout(payload, id_opt, None)?;
    if let Some(theme_val) = &report.theme {
        let _ = theme_update(theme_val);
    }
    write_layout(&report.layout)?;
    if activate {
        set_active_layout(&report.layout.id)?;
    }
    Ok(json!({
        "imported": true,
        "id": report.layout.id,
        "format": report.format,
        "formatLabel": report.format_label,
        "importedButtons": report.imported_buttons,
        "importedLayers": report.imported_layers,
        "warnings": report.warnings,
        "activated": activate,
        "layout": report.layout,
    }))
}

/// 按指定屏幕分辨率与安全区实时求值指定布局（或当前激活布局）。
pub fn resolve_for_screen(
    id: Option<&str>,
    vp: quartz_core::control_import::ViewportSpec,
) -> Result<Value, String> {
    let layout = if let Some(lid) = id.map(str::trim).filter(|s| !s.is_empty()) {
        Some(quartz_core::control_runtime::resolve_layout_for_viewport(
            &read_layout(lid)?,
            vp,
        ))
    } else {
        quartz_core::control_runtime::resolve_active_layout_for_viewport(vp)?
    };
    serde_json::to_value(layout).map_err(|e| e.to_string())
}

/// 导出控件的无损原始 JSON（若存在 `rawPayload` 则原样导出）。
pub fn export_raw(id: &str) -> Result<Value, String> {
    let payload = quartz_core::control_runtime::export_raw_layout(id)?;
    Ok(json!({
        "id": id,
        "payload": payload,
    }))
}
