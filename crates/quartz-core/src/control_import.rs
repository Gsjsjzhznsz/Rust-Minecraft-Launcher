//! 通用第三方启动器控件导入转换引擎（纯 Rust，零外部依赖）。
//!
//! 自动识别并无损转换主流移动端 Minecraft 启动器的控件 JSON 布局：
//! 1. **Quartz 原生**（`ControlLayout` 或 `quartz-controls-v2` 含主题导出包）
//! 2. **PojavLauncher / MojoLauncher / Amethyst / Zalith v1**
//!    - 支持 `mControlDataList`、`mDrawerDataList`（抽屉展开/收起图层）、`mJoystickDataList`
//!    - 完整解析 `dynamicX` / `dynamicY` 动态坐标表达式（`${screen_width}`/`${screen_height}`/
//!      `${width}`/`${height}`/`${margin}`/`${right}`/`${bottom}`/`${preferred_scale}` + 四则运算）
//!    - 完整映射多键组合 `keycodes[0..4]` 及特殊负数键码（左/中/右键、滚轮、键盘、菜单、隐藏控件、虚拟鼠标开关）
//!    - 完整保留 `isToggleable`、`passThruEnabled`、`isSwipeable`、可见性、透明度、颜色与圆角
//! 3. **Fold Craft Launcher (FCL)**
//!    - 支持 `viewGroups`、`viewData`、`buttonList`、`directionList`（摇杆 `ROCKER` / 方向键 `BUTTON`）
//!    - 0..1000 千分比坐标与 `ABSOLUTE`/`PERCENTAGE` 尺寸自动映射到 `1280x720`
//!    - 完整映射 FCL 整数键码（100+ 键 + 鼠标 + 滚轮）、`outputKeycodes`、`outputText`、
//!      `autoKeep`、`pointerFollow`、`switchTouchMode`、`openMenu`、`input`、`bindViewGroup`
//! 4. **Zalith Launcher 2 (ZL2)**
//!    - 支持 `editorVersion`、`layers`、`normalButtons`、`textBoxes`、`joysticks`、`styles`
//!    - 0..10000 万分比坐标与 `Percentage`/`Dp`/`WrapContent` 尺寸自动映射
//!    - 完整映射 `GLFW_KEY_*` / `GLFW_MOUSE_*` 字符串键名、`clickEvents`（Key/LauncherEvent/SendText/SwitchLayer）、
//!      `isToggleable`、`isSwipeable`、Compose Color 颜色与图层显隐

use crate::controls::{
    validate, ControlAction, ControlButton, ControlLayer, ControlLayout, GLFW_KEY_MAX, GLFW_KEY_MIN,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const CANVAS_W: f64 = 1280.0;
const CANVAS_H: f64 = 720.0;

/// 目标视口规格（真实设备屏幕像素与安全区，缺省为 1280x720 编辑基准）。
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewportSpec {
    pub width: f64,
    pub height: f64,
    pub density: f64,
    pub safe_left: f64,
    pub safe_top: f64,
    pub safe_right: f64,
    pub safe_bottom: f64,
}

impl Default for ViewportSpec {
    fn default() -> Self {
        Self {
            width: CANVAS_W,
            height: CANVAS_H,
            density: 1.35,
            safe_left: 0.0,
            safe_top: 0.0,
            safe_right: 0.0,
            safe_bottom: 0.0,
        }
    }
}

impl ViewportSpec {
    pub fn sanitized(self) -> Self {
        let w = if self.width.is_finite() && self.width >= 320.0 { self.width } else { CANVAS_W };
        let h = if self.height.is_finite() && self.height >= 200.0 { self.height } else { CANVAS_H };
        let d = if self.density.is_finite() && self.density >= 0.5 && self.density <= 6.0 { self.density } else { 1.35 };
        let sl = if self.safe_left.is_finite() && self.safe_left >= 0.0 { self.safe_left.min(w * 0.25) } else { 0.0 };
        let st = if self.safe_top.is_finite() && self.safe_top >= 0.0 { self.safe_top.min(h * 0.25) } else { 0.0 };
        let sr = if self.safe_right.is_finite() && self.safe_right >= 0.0 { self.safe_right.min(w * 0.25) } else { 0.0 };
        let sb = if self.safe_bottom.is_finite() && self.safe_bottom >= 0.0 { self.safe_bottom.min(h * 0.25) } else { 0.0 };
        Self { width: w, height: h, density: d, safe_left: sl, safe_top: st, safe_right: sr, safe_bottom: sb }
    }

    pub fn usable_w(self) -> f64 {
        (self.width - self.safe_left - self.safe_right).max(320.0)
    }

    pub fn usable_h(self) -> f64 {
        (self.height - self.safe_top - self.safe_bottom).max(200.0)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    /// 识别出的源格式：`quartz` | `pojav` | `fcl` | `zl2`
    pub format: String,
    pub format_label: String,
    pub layout: ControlLayout,
    pub imported_buttons: usize,
    pub imported_layers: usize,
    pub warnings: Vec<String>,
    /// 若导入的是 `quartz-controls-v2` 包，附带其中的 `theme` 对象。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme: Option<Value>,
}

/// 自动识别并转换任意主流启动器控件 JSON（默认 1280x720 基准画布，并无损保留 rawPayload）。
pub fn import_any_layout(
    raw_json: &str,
    id_override: Option<&str>,
    name_override: Option<&str>,
) -> Result<ImportReport, String> {
    import_any_layout_for_viewport(raw_json, id_override, name_override, ViewportSpec::default())
}

/// 按指定视口尺寸与安全区实时求值解析任意主流启动器控件 JSON。
pub fn import_any_layout_for_viewport(
    raw_json: &str,
    id_override: Option<&str>,
    name_override: Option<&str>,
    vp: ViewportSpec,
) -> Result<ImportReport, String> {
    let vp = vp.sanitized();
    let cleaned = strip_json_comments(raw_json);
    let root: Value =
        serde_json::from_str(&cleaned).map_err(|e| format!("导入内容不是合法 JSON：{e}"))?;

    let mut report = if is_quartz_v2(&root) {
        import_quartz_v2(&root)?
    } else if is_zl2(&root) {
        let mut rep = import_zl2(&root, vp)?;
        rep.layout.raw_payload = Some(root.clone());
        rep
    } else if is_fcl(&root) {
        let mut rep = import_fcl(&root, vp)?;
        rep.layout.raw_payload = Some(root.clone());
        rep
    } else if is_pojav(&root) {
        let mut rep = import_pojav(&root, vp)?;
        rep.layout.raw_payload = Some(root.clone());
        rep
    } else if is_quartz_native(&root) {
        import_quartz_native(&root)?
    } else {
        return Err(
            "无法识别的控件布局格式（支持 Quartz / Pojav / Mojo / Amethyst / FCL / Zalith Launcher 2 的 JSON）"
                .into(),
        );
    };

    if let Some(id) = id_override.map(sanitize_id).filter(|s| !s.is_empty()) {
        report.layout.id = id;
    } else if report.layout.id.trim().is_empty() || report.layout.id == "classic" {
        report.layout.id = format!("import-{}", report.format);
    } else {
        report.layout.id = sanitize_id(&report.layout.id);
    }
    if report.layout.id.is_empty() || report.layout.id == "classic" {
        report.layout.id = format!("import-{}", report.format);
    }

    if let Some(name) = name_override.map(str::trim).filter(|s| !s.is_empty()) {
        report.layout.name = name.to_string();
    } else if report.layout.name.trim().is_empty() {
        report.layout.name = format!("导入布局（{}）", report.format_label);
    }

    report.layout.source_format = Some(report.format.clone());
    normalize_layout(&mut report.layout, vp);
    validate(&report.layout)?;
    report.imported_buttons = report.layout.buttons.len();
    report.imported_layers = report.layout.layers.len();
    Ok(report)
}

// ---------------------------------------------------------------------------
// 格式探测器
// ---------------------------------------------------------------------------

fn is_quartz_v2(v: &Value) -> bool {
    v.get("format").and_then(Value::as_str) == Some("quartz-controls-v2") && v.get("layout").is_some()
}

fn is_quartz_native(v: &Value) -> bool {
    v.get("buttons").and_then(Value::as_array).is_some()
}

fn is_pojav(v: &Value) -> bool {
    v.get("mControlDataList").and_then(Value::as_array).is_some()
        || v.get("mDrawerDataList").and_then(Value::as_array).is_some()
        || v.get("mJoystickDataList").and_then(Value::as_array).is_some()
}

fn is_fcl(v: &Value) -> bool {
    v.get("viewGroups").and_then(Value::as_array).is_some()
        || (v.get("baseInfo").is_some() && v.get("viewData").is_some())
        || v.get("buttonList").and_then(Value::as_array).is_some()
}

fn is_zl2(v: &Value) -> bool {
    v.get("editorVersion").is_some()
        || v.get("layers")
            .and_then(Value::as_array)
            .is_some_and(|arr| {
                arr.iter().any(|l| {
                    l.get("normalButtons").is_some()
                        || l.get("textBoxes").is_some()
                        || l.get("joysticks").is_some()
                })
            })
}

// ---------------------------------------------------------------------------
// 1. Quartz 原生 / v2
// ---------------------------------------------------------------------------

fn import_quartz_v2(root: &Value) -> Result<ImportReport, String> {
    let inner = root
        .get("layout")
        .cloned()
        .ok_or_else(|| "quartz-controls-v2 缺少 layout 字段".to_string())?;
    let layout: ControlLayout =
        serde_json::from_value(inner).map_err(|e| format!("Quartz v2 布局无效：{e}"))?;
    Ok(ImportReport {
        format: "quartz".into(),
        format_label: "Quartz".into(),
        imported_buttons: layout.buttons.len(),
        imported_layers: layout.layers.len(),
        layout,
        warnings: Vec::new(),
        theme: root.get("theme").cloned(),
    })
}

fn import_quartz_native(root: &Value) -> Result<ImportReport, String> {
    let layout: ControlLayout =
        serde_json::from_value(root.clone()).map_err(|e| format!("Quartz 布局无效：{e}"))?;
    Ok(ImportReport {
        format: "quartz".into(),
        format_label: "Quartz".into(),
        imported_buttons: layout.buttons.len(),
        imported_layers: layout.layers.len(),
        layout,
        warnings: Vec::new(),
        theme: None,
    })
}

// ---------------------------------------------------------------------------
// 2. PojavLauncher / MojoLauncher / Amethyst / Zalith v1
// ---------------------------------------------------------------------------

fn is_ios_pojav(root: &Value) -> bool {
    let has_px_or_ios_hint = |v: &Value| -> bool {
        let dx = v.get("dynamicX").and_then(Value::as_str).unwrap_or("");
        let dy = v.get("dynamicY").and_then(Value::as_str).unwrap_or("");
        if dx.contains("px(") || dy.contains("px(") {
            return true;
        }
        let name = v.get("name").and_then(Value::as_str).unwrap_or("").to_lowercase();
        let kc = v
            .get("keycodes")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(Value::as_i64)
            .unwrap_or(0);
        (kc == -1 && (name.contains("输入法") || name.contains("keyboard") || name.contains("kbd")))
            || (kc == -5 && (name.contains("鼠标") || name.contains("mouse")))
            || (kc == -9 && (name.contains("菜单") || name.contains("menu")))
    };
    if root
        .get("mControlDataList")
        .and_then(Value::as_array)
        .is_some_and(|a| a.iter().any(has_px_or_ios_hint))
    {
        return true;
    }
    if root
        .get("mDrawerDataList")
        .and_then(Value::as_array)
        .is_some_and(|a| {
            a.iter().any(|dr| {
                dr.get("orientation").and_then(Value::as_str) == Some("FREE")
                    || dr.get("properties").is_some_and(has_px_or_ios_hint)
                    || dr
                        .get("buttonProperties")
                        .and_then(Value::as_array)
                        .is_some_and(|bp| bp.iter().any(has_px_or_ios_hint))
            })
        })
    {
        return true;
    }
    false
}

fn import_pojav(root: &Value, vp: ViewportSpec) -> Result<ImportReport, String> {
    let mut buttons = Vec::new();
    let mut layers = Vec::new();
    let mut warnings = Vec::new();
    let mut idx = 0usize;
    let is_ios = is_ios_pojav(root);

    let global_scale = root
        .get("scaledAt")
        .and_then(Value::as_f64)
        .filter(|&s| s > 10.0 && s <= 400.0)
        .map(|s| s / 100.0)
        .unwrap_or(1.0);

    // 普通按键 mControlDataList
    if let Some(arr) = root.get("mControlDataList").and_then(Value::as_array) {
        for item in arr {
            idx += 1;
            if let Some(btn) = convert_pojav_button(item, idx, None, global_scale, is_ios, vp, &mut warnings) {
                buttons.push(btn);
            }
        }
    }

    // 抽屉 mDrawerDataList（每个抽屉创建一个独立 layer + 抽屉切换按钮 + 子按钮）
    if let Some(drawers) = root.get("mDrawerDataList").and_then(Value::as_array) {
        for (di, drawer) in drawers.iter().enumerate() {
            let layer_id = format!("drawer_{}", di + 1);
            let props = drawer.get("properties").unwrap_or(drawer);
            let drawer_name = props
                .get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("抽屉")
                .to_string();
            let vis = pojav_visibility(props);

            layers.push(ControlLayer {
                id: layer_id.clone(),
                name: drawer_name.clone(),
                default_visible: false,
                visibility: vis.clone(),
            });

            // 抽屉主按钮
            idx += 1;
            let (dx, dy, dw, dh) = pojav_rect(props, global_scale, vp);
            let mut drawer_btn = ControlButton {
                id: format!("pojav_drawer_{idx}"),
                kind: "drawer".into(),
                target_layer: Some(layer_id.clone()),
                label: drawer_name,
                x: dx,
                y: dy,
                w: dw,
                h: dh,
                visibility: vis,
                opacity: pojav_opacity(props),
                ..Default::default()
            };
            apply_pojav_style(&mut drawer_btn, props);
            buttons.push(drawer_btn);

            // 抽屉内子按钮
            let orientation = drawer
                .get("orientation")
                .and_then(Value::as_str)
                .unwrap_or("DOWN");
            if let Some(children) = drawer.get("buttonProperties").and_then(Value::as_array) {
                for (ci, child) in children.iter().enumerate() {
                    idx += 1;
                    if let Some(mut cbtn) =
                        convert_pojav_button(child, idx, Some(&layer_id), global_scale, is_ios, vp, &mut warnings)
                    {
                        // Pojav 抽屉子按钮通常无独立坐标，按 orientation 相对抽屉主按钮自动排列
                        let has_dyn = child.get("dynamicX").and_then(Value::as_str).is_some()
                            || child.get("dynamicY").and_then(Value::as_str).is_some();
                        if !has_dyn {
                            let step = (ci as i32) + 1;
                            let gap = 6;
                            match orientation {
                                "UP" => {
                                    cbtn.x = dx;
                                    cbtn.y = (dy - step * (cbtn.h + gap)).max(0);
                                }
                                "LEFT" => {
                                    cbtn.x = (dx - step * (cbtn.w + gap)).max(0);
                                    cbtn.y = dy;
                                }
                                "RIGHT" => {
                                    cbtn.x = (dx + step * (dw + gap)).min((vp.width - vp.safe_right) as i32 - cbtn.w);
                                    cbtn.y = dy;
                                }
                                _ => {
                                    // DOWN / FREE
                                    cbtn.x = dx;
                                    cbtn.y = (dy + step * (dh + gap)).min((vp.height - vp.safe_bottom) as i32 - cbtn.h);
                                }
                            }
                        }
                        buttons.push(cbtn);
                    }
                }
            }
        }
    }

    // 摇杆 mJoystickDataList
    if let Some(sticks) = root.get("mJoystickDataList").and_then(Value::as_array) {
        for stick in sticks {
            idx += 1;
            let (x, y, w, h) = pojav_rect(stick, global_scale, vp);
            let size = w.max(h).clamp(96, 300);
            let mut btn = ControlButton {
                id: format!("pojav_stick_{idx}"),
                kind: "joystick".into(),
                label: stick
                    .get("name")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("摇杆")
                    .into(),
                x,
                y,
                w: size,
                h: size,
                visibility: pojav_visibility(stick),
                opacity: pojav_opacity(stick),
                forward_lock: stick.get("forwardLock").and_then(Value::as_bool),
                ..Default::default()
            };
            apply_pojav_style(&mut btn, stick);
            buttons.push(btn);
        }
    }

    if buttons.is_empty() {
        return Err("Pojav 布局中未解析到任何有效按钮".into());
    }

    Ok(ImportReport {
        format: "pojav".into(),
        format_label: "Pojav / Mojo / Amethyst".into(),
        imported_buttons: buttons.len(),
        imported_layers: layers.len(),
        layout: ControlLayout {
            id: "pojav-import".into(),
            name: "Pojav 导入布局".into(),
            canvas: [vp.width.round() as u32, vp.height.round() as u32],
            layers,
            source_format: Some("pojav".into()),
            raw_payload: None,
            buttons,
        },
        warnings,
        theme: None,
    })
}

fn convert_pojav_button(
    item: &Value,
    idx: usize,
    layer: Option<&str>,
    global_scale: f64,
    is_ios: bool,
    vp: ViewportSpec,
    warnings: &mut Vec<String>,
) -> Option<ControlButton> {
    let name = item
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let (x, y, w, h) = pojav_rect(item, global_scale, vp);
    let vis = pojav_visibility(item);
    let opacity = pojav_opacity(item);
    let toggle = item.get("isToggleable").and_then(Value::as_bool).filter(|&b| b);
    let pass_through = item
        .get("passThruEnabled")
        .and_then(Value::as_bool)
        .filter(|&b| b);
    let swipeable = item.get("isSwipeable").and_then(Value::as_bool).filter(|&b| b);

    let raw_codes: Vec<i64> = item
        .get("keycodes")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_i64).collect())
        .unwrap_or_default();

    let mut btn = ControlButton {
        id: format!("pojav_{idx}"),
        label: if name.is_empty() { "键".into() } else { name },
        x,
        y,
        w,
        h,
        visibility: vis,
        opacity,
        toggle,
        pass_through,
        swipeable,
        layer: layer.map(str::to_string),
        ..Default::default()
    };
    apply_pojav_style(&mut btn, item);

    // 先检查 Pojav 特殊负数键码：
    // Android Pojav: -1 左键, -2 中键, -3 右键, -4 滚轮上, -5 滚轮下, -6 键盘, -7 菜单, -8 隐藏控件, -9 虚拟鼠标
    // iOS Pojav / Amethyst / Prisma: -1 键盘, -2 隐藏控件, -3 左键, -4 右键, -5 虚拟鼠标, -6 中键, -7 滚轮下, -8 滚轮上, -9 菜单
    if let Some(&special) = raw_codes.iter().find(|&&c| c < 0) {
        if is_ios {
            match special {
                -1 => {
                    btn.kind = "special".into();
                    btn.action = Some("ime".into());
                }
                -2 => {
                    btn.kind = "special".into();
                    btn.action = Some("gui_toggle".into());
                }
                -3 => {
                    btn.kind = "mouse".into();
                    btn.mouse_button = Some(0);
                    btn.hold = toggle;
                }
                -4 => {
                    btn.kind = "mouse".into();
                    btn.mouse_button = Some(1);
                    btn.hold = toggle;
                }
                -5 => {
                    btn.kind = "special".into();
                    btn.action = Some("mouse_toggle".into());
                }
                -6 => {
                    btn.kind = "mouse".into();
                    btn.mouse_button = Some(2);
                    btn.hold = toggle;
                }
                -7 => {
                    btn.kind = "scroll".into();
                    btn.scroll_delta = Some(-1.0);
                }
                -8 => {
                    btn.kind = "scroll".into();
                    btn.scroll_delta = Some(1.0);
                }
                -9 => {
                    btn.kind = "special".into();
                    btn.action = Some("menu".into());
                }
                other => {
                    warnings.push(format!("Pojav iOS 按钮「{}」使用了未映射特殊键码 {other}，已跳过", btn.label));
                    return None;
                }
            }
        } else {
            match special {
                -1 => {
                    btn.kind = "mouse".into();
                    btn.mouse_button = Some(0);
                    btn.hold = toggle;
                }
                -2 => {
                    btn.kind = "mouse".into();
                    btn.mouse_button = Some(2);
                    btn.hold = toggle;
                }
                -3 => {
                    btn.kind = "mouse".into();
                    btn.mouse_button = Some(1);
                    btn.hold = toggle;
                }
                -4 => {
                    btn.kind = "scroll".into();
                    btn.scroll_delta = Some(1.0);
                }
                -5 => {
                    btn.kind = "scroll".into();
                    btn.scroll_delta = Some(-1.0);
                }
                -6 => {
                    btn.kind = "special".into();
                    btn.action = Some("ime".into());
                }
                -7 => {
                    btn.kind = "special".into();
                    btn.action = Some("menu".into());
                }
                -8 => {
                    btn.kind = "special".into();
                    btn.action = Some("gui_toggle".into());
                }
                -9 => {
                    btn.kind = "special".into();
                    btn.action = Some("mouse_toggle".into());
                }
                other => {
                    warnings.push(format!("Pojav 按钮「{}」使用了未映射特殊键码 {other}，已跳过", btn.label));
                    return None;
                }
            }
        }
        return Some(btn);
    }

    // 标准 GLFW 键码（支持多键组合）
    let valid_keys: Vec<u16> = raw_codes
        .into_iter()
        .filter(|&c| c >= GLFW_KEY_MIN as i64 && c <= GLFW_KEY_MAX as i64)
        .map(|c| c as u16)
        .take(4)
        .collect();

    if valid_keys.is_empty() {
        return None;
    }

    btn.kind = "key".into();
    btn.key = Some(valid_keys[0]);
    if valid_keys.len() > 1 {
        btn.keys = Some(valid_keys);
    }
    Some(btn)
}

fn pojav_rect(item: &Value, global_scale: f64, vp: ViewportSpec) -> (i32, i32, i32, i32) {
    let dp_to_canvas = vp.density * global_scale;
    let max_dim = (vp.usable_w().min(vp.usable_h()) * 0.65).max(360.0);
    let raw_w = item.get("width").and_then(Value::as_f64).unwrap_or(50.0);
    let raw_h = item.get("height").and_then(Value::as_f64).unwrap_or(50.0);
    let w = (raw_w * dp_to_canvas).round().clamp(24.0, max_dim);
    let h = (raw_h * dp_to_canvas).round().clamp(24.0, max_dim);

    let x = item
        .get("dynamicX")
        .and_then(Value::as_str)
        .and_then(|expr| eval_pojav_expr(expr, w, h, global_scale, vp))
        .or_else(|| item.get("x").and_then(Value::as_f64).map(|v| vp.safe_left + v * dp_to_canvas))
        .unwrap_or(vp.safe_left + 100.0);
    let y = item
        .get("dynamicY")
        .and_then(Value::as_str)
        .and_then(|expr| eval_pojav_expr(expr, w, h, global_scale, vp))
        .or_else(|| item.get("y").and_then(Value::as_f64).map(|v| vp.safe_top + v * dp_to_canvas))
        .unwrap_or(vp.safe_top + 100.0);

    let min_x = vp.safe_left;
    let max_x = (vp.width - vp.safe_right - w).max(min_x);
    let min_y = vp.safe_top;
    let max_y = (vp.height - vp.safe_bottom - h).max(min_y);
    (
        x.round().clamp(min_x, max_x) as i32,
        y.round().clamp(min_y, max_y) as i32,
        w as i32,
        h as i32,
    )
}

/// 轻量级递归下降表达式求值器：解析 Pojav `dynamicX` / `dynamicY` 表达式。
fn eval_pojav_expr(expr: &str, w: f64, h: f64, scale: f64, vp: ViewportSpec) -> Option<f64> {
    let margin = (2.0 * vp.density).max(2.0);
    let right = (vp.width - vp.safe_right - w).max(vp.safe_left);
    let bottom = (vp.height - vp.safe_bottom - h).max(vp.safe_top);
    let replaced = expr
        .replace("${screen_width}", &format!("{}", vp.width))
        .replace("${screen_height}", &format!("{}", vp.height))
        .replace("${width}", &format!("{w}"))
        .replace("${height}", &format!("{h}"))
        .replace("${margin}", &format!("{margin}"))
        .replace("${right}", &format!("{right}"))
        .replace("${bottom}", &format!("{bottom}"))
        .replace("${preferred_scale}", &format!("{}", 100.0 * scale));
    let mut p = ExprParser::new(&replaced);
    let val = p.parse_expr()?;
    if val.is_finite() {
        Some(val)
    } else {
        None
    }
}

fn pojav_visibility(item: &Value) -> String {
    let in_game = item.get("displayInGame").and_then(Value::as_bool).unwrap_or(true);
    let in_menu = item.get("displayInMenu").and_then(Value::as_bool).unwrap_or(true);
    match (in_game, in_menu) {
        (true, true) => "both".into(),
        (true, false) => "game".into(),
        (false, true) => "menu".into(),
        (false, false) => "game".into(),
    }
}

fn pojav_opacity(item: &Value) -> Option<f32> {
    item.get("opacity")
        .and_then(Value::as_f64)
        .map(|o| (o as f32).clamp(0.1, 1.0))
}

fn apply_pojav_style(btn: &mut ControlButton, item: &Value) {
    if let Some(bg) = item.get("bgColor").and_then(Value::as_i64) {
        btn.bg_color = Some(argb_int_to_hex(bg));
    }
    if let Some(sc) = item.get("strokeColor").and_then(Value::as_i64) {
        if sc != 0 {
            btn.stroke_color = Some(argb_int_to_hex(sc));
        }
    }
    if let Some(cr) = item.get("cornerRadius").and_then(Value::as_f64) {
        btn.corner_radius = Some((cr as f32).clamp(0.0, 64.0));
    }
    if let Some(sw) = item.get("strokeWidth").and_then(Value::as_f64) {
        btn.stroke_width = Some((sw as f32).clamp(0.0, 8.0));
    }
}

// ---------------------------------------------------------------------------
// 3. Fold Craft Launcher (FCL)
// ---------------------------------------------------------------------------

fn import_fcl(root: &Value, vp: ViewportSpec) -> Result<ImportReport, String> {
    let mut buttons = Vec::new();
    let mut layers = Vec::new();
    let mut warnings = Vec::new();
    let mut idx = 0usize;

    let name = root
        .get("name")
        .or_else(|| root.get("baseInfo").and_then(|b| b.get("name")))
        .and_then(Value::as_str)
        .unwrap_or("FCL 导入布局")
        .to_string();

    let mut style_map = std::collections::HashMap::<String, &Value>::new();
    if let Some(styles) = root.get("buttonStyles").and_then(Value::as_array) {
        for s in styles {
            if let Some(sname) = s.get("name").and_then(Value::as_str) {
                style_map.insert(sname.to_string(), s);
            }
        }
    }
    let mut dir_style_map = std::collections::HashMap::<String, &Value>::new();
    if let Some(dstyles) = root.get("directionStyles").and_then(Value::as_array) {
        for s in dstyles {
            if let Some(sname) = s.get("name").and_then(Value::as_str) {
                dir_style_map.insert(sname.to_string(), s);
            }
        }
    }

    // FCL v2: viewGroups 数组；或扁平 buttonList/directionList
    if let Some(groups) = root.get("viewGroups").and_then(Value::as_array) {
        for (gi, g) in groups.iter().enumerate() {
            let gid = g
                .get("id")
                .and_then(Value::as_str)
                .map(sanitize_id)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| format!("fcl_group_{}", gi + 1));
            let gname = g
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("控件组")
                .to_string();
            let default_vis = match g.get("visibility").and_then(Value::as_str) {
                Some("INVISIBLE") | Some("GONE") => false,
                _ => true,
            };
            let vis = match g.get("visibility").and_then(Value::as_i64).unwrap_or(0) {
                1 => "game",
                2 => "menu",
                _ => "both",
            };
            layers.push(ControlLayer {
                id: gid.clone(),
                name: gname,
                default_visible: default_vis,
                visibility: vis.into(),
            });

            let vd = g.get("viewData").unwrap_or(g);
            parse_fcl_view_data(vd, Some(&gid), vis, &style_map, &dir_style_map, vp, &mut buttons, &mut idx, &mut warnings);
        }
    } else {
        let vd = root.get("viewData").unwrap_or(root);
        parse_fcl_view_data(vd, None, "both", &style_map, &dir_style_map, vp, &mut buttons, &mut idx, &mut warnings);
    }

    if buttons.is_empty() {
        return Err("FCL 布局中未解析到任何有效按钮".into());
    }

    Ok(ImportReport {
        format: "fcl".into(),
        format_label: "Fold Craft Launcher (FCL)".into(),
        imported_buttons: buttons.len(),
        imported_layers: layers.len(),
        layout: ControlLayout {
            id: "fcl-import".into(),
            name,
            canvas: [vp.width.round() as u32, vp.height.round() as u32],
            layers,
            source_format: Some("fcl".into()),
            raw_payload: None,
            buttons,
        },
        warnings,
        theme: None,
    })
}

fn parse_fcl_view_data(
    vd: &Value,
    layer_id: Option<&str>,
    group_vis: &str,
    style_map: &std::collections::HashMap<String, &Value>,
    dir_style_map: &std::collections::HashMap<String, &Value>,
    vp: ViewportSpec,
    buttons: &mut Vec<ControlButton>,
    idx: &mut usize,
    warnings: &mut Vec<String>,
) {
    if let Some(arr) = vd.get("buttonList").and_then(Value::as_array) {
        for b in arr {
            *idx += 1;
            if let Some(cb) = convert_fcl_button(b, *idx, layer_id, group_vis, style_map, vp, warnings) {
                buttons.push(cb);
            }
        }
    }
    if let Some(dirs) = vd.get("directionList").and_then(Value::as_array) {
        for d in dirs {
            *idx += 1;
            convert_fcl_direction(d, *idx, layer_id, group_vis, dir_style_map, vp, buttons);
        }
    }
}

fn fcl_coord_x(v: f64, w: i32, vp: ViewportSpec) -> i32 {
    // FCL 使用 0..1000 千分比坐标，相对于 (可用宽 - 控件宽)
    let span = (vp.usable_w() - w as f64).max(0.0);
    let min_x = vp.safe_left;
    let max_x = (vp.width - vp.safe_right - w as f64).max(min_x);
    (vp.safe_left + (v / 1000.0) * span)
        .round()
        .clamp(min_x, max_x) as i32
}

fn fcl_coord_y(v: f64, h: i32, vp: ViewportSpec) -> i32 {
    // FCL 使用 0..1000 千分比坐标，相对于 (可用高 - 控件高)
    let span = (vp.usable_h() - h as f64).max(0.0);
    let min_y = vp.safe_top;
    let max_y = (vp.height - vp.safe_bottom - h as f64).max(min_y);
    (vp.safe_top + (v / 1000.0) * span)
        .round()
        .clamp(min_y, max_y) as i32
}

fn parse_fcl_visibility<'a>(base: &Value, fallback: &'a str) -> &'a str {
    if let Some(s) = base.get("visibilityType").and_then(Value::as_str) {
        return match s {
            "IN_GAME" => "game",
            "MENU" | "IN_MENU" => "menu",
            "ALWAYS" => "both",
            _ => fallback,
        };
    }
    if let Some(n) = base.get("visibilityType").and_then(Value::as_i64) {
        return match n {
            1 => "game",
            2 => "menu",
            0 => "both",
            _ => fallback,
        };
    }
    fallback
}

fn fcl_size(size_type: &str, val: f64, axis_len: f64, max_dim: f64, vp: ViewportSpec) -> i32 {
    let px = match size_type {
        "PERCENTAGE" => (val / 1000.0) * axis_len,
        _ => val * (vp.density * 0.925), // ABSOLUTE (dp)
    };
    px.round().clamp(2.0, max_dim.max(24.0)) as i32
}

fn convert_fcl_button(
    b: &Value,
    idx: usize,
    layer_id: Option<&str>,
    group_vis: &str,
    style_map: &std::collections::HashMap<String, &Value>,
    vp: ViewportSpec,
    _warnings: &mut Vec<String>,
) -> Option<ControlButton> {
    let base = b.get("baseInfo").unwrap_or(b);
    // 真实 FCL 布局的 `text` 在按钮顶层对象 `b` 上，仅少数旧/手写样例放在 `baseInfo.text`。
    // 若显式为空字符串 `""`（例如 MCPE/MBE 分层底框或无字触控区），保留空串，不再强塞「键」。
    let raw_text_opt = b
        .get("text")
        .or_else(|| base.get("text"))
        .and_then(Value::as_str);
    let label = raw_text_opt.map(|s| s.trim().to_string()).unwrap_or_default();

    let x_pos = base.get("xPosition").and_then(Value::as_f64).unwrap_or(500.0);
    let y_pos = base.get("yPosition").and_then(Value::as_f64).unwrap_or(500.0);
    let size_type = base
        .get("sizeType")
        .and_then(Value::as_str)
        .unwrap_or("PERCENTAGE");
    let w_axis = match base.get("percentageWidth").and_then(|p| p.get("reference")).and_then(Value::as_str) {
        Some("SCREEN_HEIGHT") => vp.usable_h(),
        _ => vp.usable_w(),
    };
    let h_axis = match base.get("percentageHeight").and_then(|p| p.get("reference")).and_then(Value::as_str) {
        Some("SCREEN_WIDTH") => vp.usable_w(),
        _ => vp.usable_h(),
    };
    let w = fcl_size(
        size_type,
        if size_type == "ABSOLUTE" {
            base.get("absoluteWidth").and_then(Value::as_f64).unwrap_or(60.0)
        } else {
            base.get("percentageWidth").and_then(|p| p.get("size"))
                .or_else(|| base.get("absoluteWidth"))
                .and_then(Value::as_f64)
                .unwrap_or(60.0)
        },
        w_axis,
        vp.usable_w(),
        vp,
    );
    let h = fcl_size(
        size_type,
        if size_type == "ABSOLUTE" {
            base.get("absoluteHeight").and_then(Value::as_f64).unwrap_or(80.0)
        } else {
            base.get("percentageHeight").and_then(|p| p.get("size"))
                .or_else(|| base.get("absoluteHeight"))
                .and_then(Value::as_f64)
                .unwrap_or(80.0)
        },
        h_axis,
        vp.usable_h(),
        vp,
    );
    let x = fcl_coord_x(x_pos, w, vp);
    let y = fcl_coord_y(y_pos, h, vp);
    let vis = parse_fcl_visibility(base, group_vis);

    let event = b.get("event").unwrap_or(b);
    let has_action = |ev: &Value| -> bool {
        ev.get("openMenu").and_then(Value::as_bool) == Some(true)
            || ev.get("switchTouchMode").and_then(Value::as_bool) == Some(true)
            || ev.get("input").and_then(Value::as_bool) == Some(true)
            || ev.get("outputText").and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty())
            || ev.get("bindViewGroup").and_then(Value::as_array).is_some_and(|a| !a.is_empty())
            || ev.get("outputKeycodes").and_then(Value::as_array).is_some_and(|a| !a.is_empty())
    };
    let press = ["pressEvent", "clickEvent", "longPressEvent", "doubleClickEvent"]
        .iter()
        .filter_map(|k| event.get(*k))
        .find(|ev| has_action(ev))
        .or_else(|| event.get("pressEvent"))
        .unwrap_or(event);
    let toggle = press.get("autoKeep").and_then(Value::as_bool).filter(|&v| v);
    let pass_through = event
        .get("pointerFollow")
        .and_then(Value::as_bool)
        .filter(|&v| v);
    let swipeable = event.get("movable").and_then(Value::as_bool).filter(|&v| v);

    let mut btn = ControlButton {
        id: format!("fcl_{idx}"),
        label,
        x,
        y,
        w,
        h,
        visibility: vis.into(),
        toggle,
        pass_through,
        swipeable,
        layer: layer_id.map(str::to_string),
        ..Default::default()
    };

    // 颜色样式：支持内联对象或引用顶层 buttonStyles 名称
    let resolved_style = b.get("style").and_then(|s| {
        if s.is_object() {
            Some(s)
        } else if let Some(sname) = s.as_str() {
            style_map.get(sname).copied()
        } else {
            None
        }
    });
    if let Some(style) = resolved_style {
        if let Some(bg) = style.get("fillColor").and_then(Value::as_i64) {
            btn.bg_color = Some(argb_int_to_hex(bg));
        }
        if let Some(sc) = style.get("strokeColor").and_then(Value::as_i64) {
            if sc != 0 {
                btn.stroke_color = Some(argb_int_to_hex(sc));
            } else {
                // FCL 中 strokeColor == 0 表示透明描边，显式写 #00000000 避免端侧回落成默认白边
                btn.stroke_color = Some("#00000000".into());
            }
        }
        if let Some(sw) = style.get("strokeWidth").and_then(Value::as_f64) {
            btn.stroke_width = Some(((sw / 10.0) as f32).clamp(0.0, 6.0));
        }
        if let Some(tc) = style.get("textColor").and_then(Value::as_i64) {
            if tc != 0 {
                btn.text_color = Some(argb_int_to_hex(tc));
            }
        }
        if let Some(cr) = style.get("cornerRadius").and_then(Value::as_f64) {
            btn.corner_radius = Some(((cr * 0.35) as f32).clamp(0.0, 48.0));
        }
        if let Some(ts) = style.get("textSize").and_then(Value::as_f64) {
            if ts > 0.0 {
                btn.text_size = Some((ts as f32).clamp(8.0, 42.0));
            }
        }
        if let Some(pbg) = style.get("fillColorPressed").and_then(Value::as_i64) {
            if pbg != 0 {
                btn.pressed_bg_color = Some(argb_int_to_hex(pbg));
            }
        }
        if let Some(psc) = style.get("strokeColorPressed").and_then(Value::as_i64) {
            if psc != 0 {
                btn.pressed_stroke_color = Some(argb_int_to_hex(psc));
            }
        }
        if let Some(ptc) = style.get("textColorPressed").and_then(Value::as_i64) {
            if ptc != 0 {
                btn.pressed_text_color = Some(argb_int_to_hex(ptc));
            }
        }
    }

    // 完整保留 FCL 多事件槽（pressEvent / clickEvent / longPressEvent / doubleClickEvent）
    let press_actions = event
        .get("pressEvent")
        .map(extract_fcl_event_actions)
        .unwrap_or_default();
    let click_actions = event
        .get("clickEvent")
        .map(extract_fcl_event_actions)
        .unwrap_or_default();
    let long_actions = event
        .get("longPressEvent")
        .or_else(|| event.get("longClickEvent"))
        .map(extract_fcl_event_actions)
        .unwrap_or_default();
    let double_actions = event
        .get("doubleClickEvent")
        .map(extract_fcl_event_actions)
        .unwrap_or_default();

    let mut primary_actions = press_actions;
    for a in click_actions {
        if !primary_actions.contains(&a) {
            primary_actions.push(a);
        }
    }
    if primary_actions.is_empty() && event.get("pressEvent").is_none() && event.get("clickEvent").is_none() {
        primary_actions = extract_fcl_event_actions(event);
    }

    let mut used_long_as_primary = false;
    let mut used_double_as_primary = false;
    if primary_actions.is_empty() && !long_actions.is_empty() {
        primary_actions = long_actions.clone();
        used_long_as_primary = true;
    } else if primary_actions.is_empty() && !double_actions.is_empty() {
        primary_actions = double_actions.clone();
        used_double_as_primary = true;
    }

    if !used_long_as_primary && !long_actions.is_empty() {
        btn.long_click_actions = Some(long_actions);
    }
    if !used_double_as_primary && !double_actions.is_empty() {
        btn.double_click_actions = Some(double_actions);
    }

    if apply_primary_and_extra_actions(&mut btn, primary_actions, toggle) {
        return Some(btn);
    }

    // FCL MCPE 常使用无事件按钮作为装饰性 UI 面板 / 标题文字 / 分隔框
    let has_visual = btn.bg_color.as_deref().is_some_and(|c| !c.starts_with("#00"))
        || (btn.stroke_width.is_some_and(|w| w > 0.0)
            && btn.stroke_color.as_deref().is_none_or(|c| !c.starts_with("#00")))
        || !btn.label.trim().is_empty();
    if has_visual {
        btn.kind = "label".into();
        return Some(btn);
    }
    None
}

fn extract_fcl_event_actions(ev: &Value) -> Vec<ControlAction> {
    let mut actions = Vec::new();
    if ev.get("openMenu").and_then(Value::as_bool) == Some(true) {
        actions.push(ControlAction::Special { action: "menu".into() });
    }
    if ev.get("switchTouchMode").and_then(Value::as_bool) == Some(true) {
        actions.push(ControlAction::Special { action: "mouse_toggle".into() });
    }
    if ev.get("input").and_then(Value::as_bool) == Some(true) {
        actions.push(ControlAction::Special { action: "ime".into() });
    }
    if let Some(text) = ev
        .get("outputText")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        actions.push(ControlAction::SendText {
            text: text.to_string(),
            send_enter: true,
        });
    }
    if let Some(arr) = ev.get("bindViewGroup").and_then(Value::as_array) {
        let targets: Vec<String> = arr
            .iter()
            .filter_map(Value::as_str)
            .map(sanitize_id)
            .filter(|s| !s.is_empty())
            .collect();
        if !targets.is_empty() {
            actions.push(ControlAction::ToggleLayers { layers: targets });
        }
    }
    let raw_codes: Vec<i64> = ev
        .get("outputKeycodes")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_i64).collect())
        .unwrap_or_default();
    let mut glfw_keys = Vec::new();
    for &c in &raw_codes {
        match c {
            1000 | -1 => actions.push(ControlAction::Mouse { button: 0 }),
            1001 | -2 => actions.push(ControlAction::Mouse { button: 2 }),
            1002 | -3 => actions.push(ControlAction::Mouse { button: 1 }),
            1003 | -4 => actions.push(ControlAction::Scroll { delta: 1.0 }),
            1004 | -5 => actions.push(ControlAction::Scroll { delta: -1.0 }),
            _ => {
                if let Some(k) = fcl_keycode_to_glfw(c) {
                    if !glfw_keys.contains(&k) && glfw_keys.len() < 4 {
                        glfw_keys.push(k);
                    }
                }
            }
        }
    }
    if !glfw_keys.is_empty() {
        actions.push(ControlAction::Key { keys: glfw_keys });
    }
    actions
}

/// 将有序动作列表填入按钮主字段，其余所有并发动作无损保留在 `extra_actions`。
fn apply_primary_and_extra_actions(
    btn: &mut ControlButton,
    mut actions: Vec<ControlAction>,
    toggle: Option<bool>,
) -> bool {
    if actions.is_empty() {
        return false;
    }
    let primary_idx = actions
        .iter()
        .position(|a| matches!(a, ControlAction::Key { .. } | ControlAction::Mouse { .. }))
        .unwrap_or(0);
    let primary = actions.remove(primary_idx);
    match primary {
        ControlAction::Key { keys } => {
            btn.kind = "key".into();
            btn.key = keys.first().copied();
            if keys.len() > 1 {
                btn.keys = Some(keys);
            }
        }
        ControlAction::Mouse { button } => {
            btn.kind = "mouse".into();
            btn.mouse_button = Some(button);
            btn.hold = toggle;
        }
        ControlAction::Scroll { delta } => {
            btn.kind = "scroll".into();
            btn.scroll_delta = Some(delta);
        }
        ControlAction::SendText { text, send_enter } => {
            btn.kind = "special".into();
            btn.action = Some("send_text".into());
            btn.text = Some(text);
            btn.send_enter = Some(send_enter);
        }
        ControlAction::ToggleLayers { layers } => {
            btn.kind = "special".into();
            btn.action = Some("layer_toggle".into());
            btn.target_layer = layers.first().cloned();
            if layers.len() > 1 {
                btn.target_layers = Some(layers);
            }
        }
        ControlAction::Special { action } => {
            btn.kind = "special".into();
            btn.action = Some(action);
        }
    }
    if !actions.is_empty() {
        btn.extra_actions = Some(actions);
    }
    true
}


fn convert_fcl_direction(
    d: &Value,
    idx: usize,
    layer_id: Option<&str>,
    group_vis: &str,
    dir_style_map: &std::collections::HashMap<String, &Value>,
    vp: ViewportSpec,
    buttons: &mut Vec<ControlButton>,
) {
    let base = d.get("baseInfo").unwrap_or(d);
    let x_pos = base.get("xPosition").and_then(Value::as_f64).unwrap_or(100.0);
    let y_pos = base.get("yPosition").and_then(Value::as_f64).unwrap_or(650.0);
    let size_type = base.get("sizeType").and_then(Value::as_str).unwrap_or("PERCENTAGE");
    let size_axis = match base
        .get("percentageWidth")
        .or_else(|| base.get("percentageSize"))
        .and_then(|p| p.get("reference"))
        .and_then(Value::as_str)
    {
        Some("SCREEN_WIDTH") => vp.usable_w(),
        _ => vp.usable_h(),
    };
    let size_val = if size_type == "ABSOLUTE" {
        base.get("absoluteSize")
            .or_else(|| base.get("absoluteWidth"))
            .and_then(Value::as_f64)
            .unwrap_or(200.0)
    } else {
        base.get("percentageSize")
            .and_then(|p| p.get("size"))
            .or_else(|| base.get("percentageWidth").and_then(|p| p.get("size")))
            .or_else(|| base.get("absoluteSize"))
            .or_else(|| base.get("absoluteWidth"))
            .and_then(Value::as_f64)
            .unwrap_or(200.0)
    };
    let max_stick = (vp.usable_h() * 0.45).round().max(280.0) as i32;
    let size = fcl_size(size_type, size_val, size_axis, max_stick as f64, vp).clamp(110, max_stick);
    let x = fcl_coord_x(x_pos, size, vp);
    let y = fcl_coord_y(y_pos, size, vp);
    // 方向键/摇杆属于游戏内移动控件，优先读 baseInfo.visibilityType，未指定时默认仅游戏内显示
    let dir_vis = parse_fcl_visibility(base, if group_vis == "both" { "game" } else { group_vis });
    let dir_style = d.get("style").and_then(|s| {
        if s.is_object() {
            Some(s)
        } else if let Some(sname) = s.as_str() {
            dir_style_map.get(sname).copied()
        } else {
            None
        }
    });
    let style_type = dir_style
        .and_then(|s| s.get("styleType"))
        .and_then(Value::as_str)
        .unwrap_or("ROCKER");

    if style_type == "BUTTON" {
        // FCL 十字方向盘 → 4 个支持滑动连按(swipeable)的 WASD 按键
        let cell = (size / 3).max(42);
        let defs = [
            ("w", "W", 87u16, x + cell, y),
            ("a", "A", 65u16, x, y + cell),
            ("s", "S", 83u16, x + cell, y + cell * 2),
            ("d", "D", 68u16, x + cell * 2, y + cell),
        ];
        let bs = dir_style.and_then(|s| s.get("buttonStyle"));
        let bg_c = bs.and_then(|s| s.get("fillColor")).and_then(Value::as_i64).map(argb_int_to_hex);
        let sc_c = bs.and_then(|s| s.get("strokeColor")).and_then(Value::as_i64).filter(|&v| v != 0).map(argb_int_to_hex);
        let tc_c = bs.and_then(|s| s.get("textColor")).and_then(Value::as_i64).filter(|&v| v != 0).map(argb_int_to_hex);
        let sw_v = bs.and_then(|s| s.get("strokeWidth")).and_then(Value::as_f64).map(|w| ((w / 10.0) as f32).clamp(0.0, 6.0));
        let cr_v = bs.and_then(|s| s.get("cornerRadius")).and_then(Value::as_f64).map(|r| ((r * 0.35) as f32).clamp(0.0, 48.0));
        let pbg_c = bs.and_then(|s| s.get("fillColorPressed")).and_then(Value::as_i64).filter(|&v| v != 0).map(argb_int_to_hex);
        for (suffix, lbl, code, bx, by) in defs {
            buttons.push(ControlButton {
                id: format!("fcl_dir_{idx}_{suffix}"),
                kind: "key".into(),
                key: Some(code),
                label: lbl.into(),
                x: bx.clamp(vp.safe_left as i32, (vp.width - vp.safe_right) as i32 - cell),
                y: by.clamp(vp.safe_top as i32, (vp.height - vp.safe_bottom) as i32 - cell),
                w: cell,
                h: cell,
                visibility: dir_vis.into(),
                swipeable: Some(true),
                double_tap_sprint: if code == 87 { Some(true) } else { None },
                layer: layer_id.map(str::to_string),
                bg_color: bg_c.clone(),
                stroke_color: sc_c.clone(),
                text_color: tc_c.clone(),
                stroke_width: sw_v,
                corner_radius: cr_v,
                pressed_bg_color: pbg_c.clone(),
                ..Default::default()
            });
        }
    } else {
        let rs = dir_style.and_then(|s| s.get("rockerStyle"));
        let bg_c = rs.and_then(|s| s.get("bgFillColor")).and_then(Value::as_i64).map(argb_int_to_hex);
        let sc_c = rs.and_then(|s| s.get("bgStrokeColor")).and_then(Value::as_i64).filter(|&v| v != 0).map(argb_int_to_hex);
        let sw_v = rs.and_then(|s| s.get("bgStrokeWidth")).and_then(Value::as_f64).map(|w| ((w / 10.0) as f32).clamp(0.0, 6.0));
        buttons.push(ControlButton {
            id: format!("fcl_rocker_{idx}"),
            kind: "joystick".into(),
            label: "摇杆".into(),
            x,
            y,
            w: size,
            h: size,
            visibility: dir_vis.into(),
            forward_lock: Some(true),
            layer: layer_id.map(str::to_string),
            bg_color: bg_c,
            stroke_color: sc_c,
            stroke_width: sw_v,
            ..Default::default()
        });
    }
}

// ---------------------------------------------------------------------------
// 4. Zalith Launcher 2 (ZL2)
// ---------------------------------------------------------------------------

fn import_zl2(root: &Value, vp: ViewportSpec) -> Result<ImportReport, String> {
    let mut buttons = Vec::new();
    let mut layers = Vec::new();
    let mut warnings = Vec::new();
    let mut idx = 0usize;

    let name = root
        .get("info")
        .and_then(|i| i.get("name"))
        .and_then(|n| n.get("zh_CN").or_else(|| n.get("default")).or(Some(n)))
        .and_then(Value::as_str)
        .unwrap_or("ZL2 导入布局")
        .to_string();

    // 索引 ZL2 styles（id -> style JSON）
    let mut style_map = std::collections::HashMap::<String, &Value>::new();
    if let Some(styles) = root.get("styles").and_then(Value::as_array) {
        for s in styles {
            if let Some(id) = s.get("uuid").or_else(|| s.get("id")).and_then(Value::as_str) {
                style_map.insert(id.to_string(), s);
            }
        }
    }

    if let Some(layer_arr) = root.get("layers").and_then(Value::as_array) {
        for (li, layer) in layer_arr.iter().enumerate() {
            let lid = layer
                .get("uuid")
                .or_else(|| layer.get("id"))
                .and_then(Value::as_str)
                .map(sanitize_id)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| format!("zl2_layer_{}", li + 1));
            let lname = layer
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("图层")
                .to_string();
            let hidden = layer.get("hide").and_then(Value::as_bool).unwrap_or(false);
            let vis = match layer.get("visibilityType").and_then(Value::as_str).map(str::to_ascii_lowercase).as_deref() {
                Some("in_game") => "game",
                Some("in_menu") => "menu",
                _ => "both",
            };

            layers.push(ControlLayer {
                id: lid.clone(),
                name: lname,
                default_visible: !hidden,
                visibility: vis.into(),
            });

            // normalButtons
            if let Some(arr) = layer.get("normalButtons").and_then(Value::as_array) {
                for b in arr {
                    idx += 1;
                    if let Some(cb) =
                        convert_zl2_button(b, idx, &lid, vis, &style_map, vp, &mut warnings)
                    {
                        buttons.push(cb);
                    }
                }
            }

            // joystickButtons / joysticks (ZL2 editor v12+)
            let sticks_arr = layer
                .get("joystickButtons")
                .or_else(|| layer.get("joysticks"))
                .and_then(Value::as_array);
            if let Some(sticks) = sticks_arr {
                for s in sticks {
                    idx += 1;
                    let (x, y, w, h) = zl2_joystick_rect(s, vp);
                    let size = w.max(h).clamp(96, 480);
                    let jvis = match s.get("visibilityType").and_then(Value::as_str).map(str::to_ascii_lowercase).as_deref() {
                        Some("in_game") => intersect_vis(vis, "game"),
                        Some("in_menu") => intersect_vis(vis, "menu"),
                        Some("always") => intersect_vis(vis, "both"),
                        _ => if vis == "both" { "game" } else { vis },
                    };
                    buttons.push(ControlButton {
                        id: format!("zl2_stick_{idx}"),
                        kind: "joystick".into(),
                        label: "摇杆".into(),
                        x,
                        y,
                        w: size,
                        h: size,
                        visibility: jvis.into(),
                        forward_lock: Some(true),
                        layer: Some(lid.clone()),
                        ..Default::default()
                    });
                }
            }
        }
    }

    if buttons.is_empty() {
        return Err("ZL2 布局中未解析到任何有效按钮".into());
    }

    Ok(ImportReport {
        format: "zl2".into(),
        format_label: "Zalith Launcher 2".into(),
        imported_buttons: buttons.len(),
        imported_layers: layers.len(),
        layout: ControlLayout {
            id: "zl2-import".into(),
            name,
            canvas: [vp.width.round() as u32, vp.height.round() as u32],
            layers,
            source_format: Some("zl2".into()),
            raw_payload: None,
            buttons,
        },
        warnings,
        theme: None,
    })
}

fn zl2_rect(item: &Value, default_w: i32, default_h: i32, vp: ViewportSpec) -> (i32, i32, i32, i32) {
    // ZL2 坐标为 0..10000 万分比
    let pos = item.get("position").unwrap_or(item);
    let px = pos.get("x").and_then(Value::as_f64).unwrap_or(5000.0);
    let py = pos.get("y").and_then(Value::as_f64).unwrap_or(5000.0);
    let usable_w = vp.usable_w();
    let usable_h = vp.usable_h();

    let size = item.get("buttonSize").or_else(|| item.get("size")).unwrap_or(item);
    let w_axis = match size.get("widthReference").and_then(Value::as_str) {
        Some("screen_height") => usable_h,
        _ => usable_w,
    };
    let h_axis = match size.get("heightReference").and_then(Value::as_str) {
        Some("screen_width") => usable_w,
        _ => usable_h,
    };
    let w = zl2_dim(
        size.get("widthMode").or_else(|| size.get("type")).and_then(Value::as_str),
        size.get("widthPercentage").or_else(|| size.get("widthDp")).or_else(|| size.get("width")).and_then(Value::as_f64),
        w_axis,
        default_w,
        vp,
    );
    let h = zl2_dim(
        size.get("heightMode").or_else(|| size.get("type")).and_then(Value::as_str),
        size.get("heightPercentage").or_else(|| size.get("heightDp")).or_else(|| size.get("height")).and_then(Value::as_f64),
        h_axis,
        default_h,
        vp,
    );

    let min_x = vp.safe_left;
    let max_x = (vp.width - vp.safe_right - w as f64).max(min_x);
    let min_y = vp.safe_top;
    let max_y = (vp.height - vp.safe_bottom - h as f64).max(min_y);
    // ZL2 官方定位公式：position.x/y（0..10000 万分比）是相对于 (可用宽 - 控件宽) 与 (可用高 - 控件高) 的比例
    let span_x = (usable_w - w as f64).max(0.0);
    let span_y = (usable_h - h as f64).max(0.0);
    let x = (vp.safe_left + (px / 10000.0) * span_x)
        .round()
        .clamp(min_x, max_x) as i32;
    let y = (vp.safe_top + (py / 10000.0) * span_y)
        .round()
        .clamp(min_y, max_y) as i32;
    (x, y, w, h)
}

fn zl2_joystick_rect(item: &Value, vp: ViewportSpec) -> (i32, i32, i32, i32) {
    let pos = item.get("position").unwrap_or(item);
    let px = pos.get("x").and_then(Value::as_f64).unwrap_or(1000.0);
    let py = pos.get("y").and_then(Value::as_f64).unwrap_or(7500.0);
    let usable_w = vp.usable_w();
    let usable_h = vp.usable_h();
    let size = if let Some(sp) = item.get("sizePercentage").and_then(Value::as_f64) {
        ((sp / 10000.0) * usable_h).round().clamp(96.0, usable_h * 0.6) as i32
    } else {
        let (_, _, w, h) = zl2_rect(item, 140, 140, vp);
        w.max(h)
    };
    let min_x = vp.safe_left;
    let max_x = (vp.width - vp.safe_right - size as f64).max(min_x);
    let min_y = vp.safe_top;
    let max_y = (vp.height - vp.safe_bottom - size as f64).max(min_y);
    let span_x = (usable_w - size as f64).max(0.0);
    let span_y = (usable_h - size as f64).max(0.0);
    let x = (vp.safe_left + (px / 10000.0) * span_x)
        .round()
        .clamp(min_x, max_x) as i32;
    let y = (vp.safe_top + (py / 10000.0) * span_y)
        .round()
        .clamp(min_y, max_y) as i32;
    (x, y, size, size)
}

fn intersect_vis<'a>(layer_vis: &'a str, btn_vis: &'a str) -> &'a str {
    if btn_vis == "both" {
        layer_vis
    } else if layer_vis == "both" {
        btn_vis
    } else {
        btn_vis
    }
}

fn zl2_dim(mode: Option<&str>, val: Option<f64>, axis: f64, fallback: i32, vp: ViewportSpec) -> i32 {
    let Some(v) = val else {
        return ((fallback as f64) * (vp.density / 1.35)).round().max(24.0) as i32;
    };
    let max_dim = (vp.usable_w().min(vp.usable_h()) * 0.65).max(360.0);
    let px = match mode.map(str::to_ascii_lowercase).as_deref() {
        Some("dp" | "absolute") => v * vp.density,
        Some("percentage") => (v / 10000.0) * axis,
        _ if v > 300.0 => (v / 10000.0) * axis,
        _ => v * vp.density,
    };
    px.round().clamp(24.0, max_dim) as i32
}

fn convert_zl2_button(
    b: &Value,
    idx: usize,
    layer_id: &str,
    layer_vis: &str,
    style_map: &std::collections::HashMap<String, &Value>,
    vp: ViewportSpec,
    warnings: &mut Vec<String>,
) -> Option<ControlButton> {
    let label = b
        .get("text")
        .and_then(|t| t.get("zh_CN").or_else(|| t.get("default")).or(Some(t)))
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("键")
        .to_string();

    let (x, y, w, h) = zl2_rect(b, 64, 52, vp);
    let vis = match b.get("visibilityType").and_then(Value::as_str).map(str::to_ascii_lowercase).as_deref() {
        Some("in_game") => intersect_vis(layer_vis, "game"),
        Some("in_menu") => intersect_vis(layer_vis, "menu"),
        Some("always") => intersect_vis(layer_vis, "both"),
        _ => layer_vis,
    };

    let toggle = b.get("isToggleable").and_then(Value::as_bool).filter(|&v| v);
    let swipeable = b
        .get("isSwipeable")
        .or_else(|| b.get("isSwipple"))
        .and_then(Value::as_bool)
        .filter(|&v| v);
    let pass_through = b
        .get("isPassThrough")
        .or_else(|| b.get("isPenetrable"))
        .or_else(|| b.get("passThrough"))
        .and_then(Value::as_bool)
        .filter(|&v| v);

    let mut btn = ControlButton {
        id: format!("zl2_{idx}"),
        label,
        x,
        y,
        w,
        h,
        visibility: vis.into(),
        toggle,
        swipeable,
        pass_through,
        layer: Some(layer_id.to_string()),
        ..Default::default()
    };

    // 应用 ZL2 style
    if let Some(sid) = b.get("style").or_else(|| b.get("buttonStyle")).and_then(Value::as_str) {
        if let Some(st) = style_map.get(sid) {
            let light = st.get("lightStyle").or_else(|| st.get("darkStyle")).unwrap_or(st);
            if let Some(bg) = light.get("backgroundColor").and_then(zl2_color_to_hex) {
                btn.bg_color = Some(bg);
            }
            if let Some(sc) = light.get("borderColor").and_then(zl2_color_to_hex) {
                btn.stroke_color = Some(sc);
            }
            if let Some(tc) = light.get("contentColor").and_then(zl2_color_to_hex) {
                btn.text_color = Some(tc);
            }
            if let Some(bw) = light.get("borderWidth").and_then(Value::as_f64) {
                btn.stroke_width = Some((bw as f32).clamp(0.0, 6.0));
            }
            if let Some(pbg) = light.get("pressedBackgroundColor").and_then(zl2_color_to_hex) {
                btn.pressed_bg_color = Some(pbg);
            }
            if let Some(psc) = light.get("pressedBorderColor").and_then(zl2_color_to_hex) {
                btn.pressed_stroke_color = Some(psc);
            }
            if let Some(ptc) = light.get("pressedContentColor").and_then(zl2_color_to_hex) {
                btn.pressed_text_color = Some(ptc);
            }
            if let Some(r) = light.get("borderRadius") {
                if r.is_object() {
                    let tl = r.get("topStart").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                    let tr = r.get("topEnd").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                    let br = r.get("bottomEnd").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                    let bl = r.get("bottomStart").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                    btn.corner_radii = Some([tl.clamp(0.0, 64.0), tr.clamp(0.0, 64.0), br.clamp(0.0, 64.0), bl.clamp(0.0, 64.0)]);
                    btn.corner_radius = Some(tl.max(tr).max(br).max(bl).clamp(0.0, 64.0));
                } else {
                    let cr = r.as_f64().unwrap_or(0.0) as f32;
                    btn.corner_radius = Some(cr.clamp(0.0, 64.0));
                }
            }
        }
    }

    // 完整保留 ZL2 全部 clickEvents（按键 + 多图层切换 + 发文本 + 系统事件并发执行）
    let events = b
        .get("clickEvents")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut actions = Vec::new();
    let mut glfw_keys = Vec::new();
    let mut switch_layers = Vec::new();
    for ev in &events {
        let ev_type = ev.get("type").and_then(Value::as_str).unwrap_or("");
        let key_str = ev.get("key").and_then(Value::as_str).unwrap_or("");
        match ev_type.to_ascii_lowercase().as_str() {
            "key" => {
                if let Some(mb) = zl2_mouse_name_to_button(key_str) {
                    actions.push(ControlAction::Mouse { button: mb });
                } else if let Some(code) = glfw_name_to_code(key_str) {
                    if !glfw_keys.contains(&code) && glfw_keys.len() < 4 {
                        glfw_keys.push(code);
                    }
                }
            }
            "launcherevent" | "launcher_event" => {
                if let Some(mb) = zl2_mouse_name_to_button(key_str) {
                    actions.push(ControlAction::Mouse { button: mb });
                } else {
                    match key_str {
                        "SwitchIme" | "SWITCH_IME" | "launcher.event.switch_ime" => {
                            actions.push(ControlAction::Special { action: "ime".into() });
                        }
                        "SwitchMenu" | "SWITCH_MENU" | "launcher.event.switch_menu" => {
                            actions.push(ControlAction::Special { action: "menu".into() });
                        }
                        "SwitchMouse" | "SWITCH_MOUSE" | "MouseToggle" => {
                            actions.push(ControlAction::Special { action: "mouse_toggle".into() });
                        }
                        "MouseScrollUp" | "SCROLL_UP" | "launcher.event.scroll_up" | "launcher.event.scroll_up.single" => {
                            actions.push(ControlAction::Scroll { delta: 1.0 });
                        }
                        "MouseScrollDown" | "SCROLL_DOWN" | "launcher.event.scroll_down" | "launcher.event.scroll_down.single" => {
                            actions.push(ControlAction::Scroll { delta: -1.0 });
                        }
                        "HideLayer" | "ToggleControls" => {
                            actions.push(ControlAction::Special { action: "gui_toggle".into() });
                        }
                        _ => {}
                    }
                }
            }
            "sendtext" | "send_text" => {
                if !key_str.trim().is_empty() {
                    actions.push(ControlAction::SendText {
                        text: key_str.to_string(),
                        send_enter: true,
                    });
                }
            }
            "switchlayer" | "switch_layer" => {
                let target = sanitize_id(key_str);
                if !target.is_empty() && !switch_layers.contains(&target) {
                    switch_layers.push(target);
                }
            }
            _ => {}
        }
    }
    if !glfw_keys.is_empty() {
        actions.insert(0, ControlAction::Key { keys: glfw_keys });
    }
    if !switch_layers.is_empty() {
        actions.push(ControlAction::ToggleLayers { layers: switch_layers });
    }

    if apply_primary_and_extra_actions(&mut btn, actions, toggle) {
        return Some(btn);
    }

    let has_visual = btn.bg_color.is_some()
        || btn.stroke_width.is_some_and(|w| w > 0.0)
        || !btn.label.trim().is_empty();
    if has_visual {
        btn.kind = "label".into();
        return Some(btn);
    }
    warnings.push(format!("ZL2 按钮「{}」未绑定有效事件，已跳过", btn.label));
    None
}

// ---------------------------------------------------------------------------
// 键码映射表 & 辅助函数
// ---------------------------------------------------------------------------

fn zl2_mouse_name_to_button(name: &str) -> Option<u8> {
    match name {
        "GLFW_MOUSE_BUTTON_LEFT" | "GLFW_MOUSE_BUTTON_1" | "MOUSE_LEFT" => Some(0),
        "GLFW_MOUSE_BUTTON_RIGHT" | "GLFW_MOUSE_BUTTON_2" | "MOUSE_RIGHT" => Some(1),
        "GLFW_MOUSE_BUTTON_MIDDLE" | "GLFW_MOUSE_BUTTON_3" | "MOUSE_MIDDLE" => Some(2),
        _ => None,
    }
}

/// GLFW 键名字符串（如 `GLFW_KEY_W` / `GLFW_KEY_LEFT_SHIFT` / `GLFW_KEY_F3`）→ GLFW 键码。
pub fn glfw_name_to_code(name: &str) -> Option<u16> {
    let k = name.trim().strip_prefix("GLFW_KEY_").unwrap_or(name.trim());
    if k.len() == 1 {
        let ch = k.chars().next()?;
        if ch.is_ascii_uppercase() {
            return Some(ch as u16);
        }
        if ch.is_ascii_lowercase() {
            return Some(ch.to_ascii_uppercase() as u16);
        }
        if ch.is_ascii_digit() {
            return Some(ch as u16);
        }
    }
    match k {
        "SPACE" => Some(32),
        "APOSTROPHE" => Some(39),
        "COMMA" => Some(44),
        "MINUS" => Some(45),
        "PERIOD" => Some(46),
        "SLASH" => Some(47),
        "SEMICOLON" => Some(59),
        "EQUAL" => Some(61),
        "LEFT_BRACKET" => Some(91),
        "BACKSLASH" => Some(92),
        "RIGHT_BRACKET" => Some(93),
        "GRAVE_ACCENT" => Some(96),
        "ESCAPE" | "ESC" => Some(256),
        "ENTER" | "KP_ENTER" => Some(257),
        "TAB" => Some(258),
        "BACKSPACE" => Some(259),
        "INSERT" => Some(260),
        "DELETE" => Some(261),
        "RIGHT" => Some(262),
        "LEFT" => Some(263),
        "DOWN" => Some(264),
        "UP" => Some(265),
        "PAGE_UP" => Some(266),
        "PAGE_DOWN" => Some(267),
        "HOME" => Some(268),
        "END" => Some(269),
        "CAPS_LOCK" => Some(280),
        "F1" => Some(290),
        "F2" => Some(291),
        "F3" => Some(292),
        "F4" => Some(293),
        "F5" => Some(294),
        "F6" => Some(295),
        "F7" => Some(296),
        "F8" => Some(297),
        "F9" => Some(298),
        "F10" => Some(299),
        "F11" => Some(300),
        "F12" => Some(301),
        "LEFT_SHIFT" => Some(340),
        "LEFT_CONTROL" | "LEFT_CTRL" => Some(341),
        "LEFT_ALT" => Some(342),
        "LEFT_SUPER" => Some(343),
        "RIGHT_SHIFT" => Some(344),
        "RIGHT_CONTROL" | "RIGHT_CTRL" => Some(345),
        "RIGHT_ALT" => Some(346),
        "RIGHT_SUPER" => Some(347),
        _ => k.parse::<u16>().ok().filter(|c| (GLFW_KEY_MIN..=GLFW_KEY_MAX).contains(c)),
    }
}

/// FCL 整数键码（Linux/FCL KeyMap，如 17=W, 30=A, 31=S, 32=D, 57=Space, 1=Esc）→ GLFW 键码。
pub fn fcl_keycode_to_glfw(code: i64) -> Option<u16> {
    let g = match code {
        1 => 256,       // ESC
        2..=10 => (code + 47) as u16, // 1..9 -> 49..57
        11 => 48,       // 0
        12 => 45,       // -
        13 => 61,       // =
        14 => 259,      // BACKSPACE
        15 => 258,      // TAB
        16 => 81,       // Q
        17 => 87,       // W
        18 => 69,       // E
        19 => 82,       // R
        20 => 84,       // T
        21 => 89,       // Y
        22 => 85,       // U
        23 => 73,       // I
        24 => 79,       // O
        25 => 80,       // P
        26 => 91,       // [
        27 => 93,       // ]
        28 => 257,      // ENTER
        29 => 341,      // LEFT_CTRL
        30 => 65,       // A
        31 => 83,       // S
        32 => 68,       // D
        33 => 70,       // F
        34 => 71,       // G
        35 => 72,       // H
        36 => 74,       // J
        37 => 75,       // K
        38 => 76,       // L
        39 => 59,       // ;
        40 => 39,       // '
        41 => 96,       // `
        42 => 340,      // LEFT_SHIFT
        43 => 92,       // \
        44 => 90,       // Z
        45 => 88,       // X
        46 => 67,       // C
        47 => 86,       // V
        48 => 66,       // B
        49 => 78,       // N
        50 => 77,       // M
        51 => 44,       // ,
        52 => 46,       // .
        53 => 47,       // /
        54 => 344,      // RIGHT_SHIFT
        56 => 342,      // LEFT_ALT
        57 => 32,       // SPACE
        58 => 280,      // CAPS_LOCK
        59..=68 => (code - 59 + 290) as u16, // F1..F10
        87 => 300,      // F11
        88 => 301,      // F12
        97 => 345,      // RIGHT_CTRL
        100 => 346,     // RIGHT_ALT
        102 => 268,     // HOME
        103 => 265,     // UP
        104 => 266,     // PAGE_UP
        105 => 263,     // LEFT
        106 => 262,     // RIGHT
        107 => 269,     // END
        108 => 264,     // DOWN
        109 => 267,     // PAGE_DOWN
        110 => 260,     // INSERT
        111 => 261,     // DELETE
        // 若直接给了 GLFW 键码（如 256..=348），也直接透传
        c if (256..=348).contains(&c) => c as u16,
        _ => return None,
    };
    Some(g)
}

fn argb_int_to_hex(val: i64) -> String {
    let u = (val as i32) as u32;
    format!("#{:08X}", u)
}

fn zl2_color_to_hex(v: &Value) -> Option<String> {
    if let Some(s) = v.as_str() {
        let t = s.trim();
        if t.starts_with('#') && (t.len() == 7 || t.len() == 9) {
            return Some(t.to_string());
        }
    }
    if let Some(n) = v.as_i64() {
        let u = n as u64;
        // Jetpack Compose Color 64-bit packed sRGB：高 32 位为 ARGB
        let argb = if u > 0xFFFF_FFFF {
            (u >> 32) as u32
        } else {
            u as u32
        };
        if argb != 0 {
            return Some(format!("#{:08X}", argb));
        }
    }
    None
}

fn sanitize_id(s: &str) -> String {
    let out: String = s
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    out.trim_matches('_').to_string()
}

fn normalize_layout(layout: &mut ControlLayout, vp: ViewportSpec) {
    if layout.canvas[0] < 320 || layout.canvas[1] < 200 {
        layout.canvas = [vp.width.round() as u32, vp.height.round() as u32];
    }
    let cw = layout.canvas[0] as i32;
    let ch = layout.canvas[1] as i32;
    let min_x = vp.safe_left.round() as i32;
    let min_y = vp.safe_top.round() as i32;
    let max_x_edge = (cw - vp.safe_right.round() as i32).max(min_x + 18);
    let max_y_edge = (ch - vp.safe_bottom.round() as i32).max(min_y + 18);
    let mut seen = std::collections::HashSet::new();
    for (i, b) in layout.buttons.iter_mut().enumerate() {
        if b.id.trim().is_empty() || !seen.insert(b.id.clone()) {
            let mut cand = format!("btn_{}", i + 1);
            while !seen.insert(cand.clone()) {
                cand.push('_');
            }
            b.id = cand;
        }
        b.w = b.w.clamp(if b.kind == "joystick" { 80 } else { 18 }, cw);
        b.h = b.h.clamp(if b.kind == "joystick" { 80 } else { 18 }, ch);
        b.x = b.x.clamp(min_x, (max_x_edge - b.w).max(min_x));
        b.y = b.y.clamp(min_y, (max_y_edge - b.h).max(min_y));
        if let Some(o) = b.opacity {
            b.opacity = Some(o.clamp(0.1, 1.0));
        }
    }
}

/// 去除 JSON 中的 `//` 与 `/* */` 注释及尾逗号，兼容社区手改控件文件。
fn strip_json_comments(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    let mut in_str = false;
    let mut escape = false;
    while i < chars.len() {
        let c = chars[i];
        if in_str {
            out.push(c);
            if escape {
                escape = false;
            } else if c == '\\' {
                escape = true;
            } else if c == '"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if c == '"' {
            in_str = true;
            out.push(c);
            i += 1;
        } else if c == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            i += 2;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i = (i + 2).min(chars.len());
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

// 简单递归下降算术求值器（用于 Pojav dynamicX/dynamicY）
struct ExprParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> ExprParser<'a> {
    fn new(s: &'a str) -> Self {
        Self {
            bytes: s.as_bytes(),
            pos: 0,
        }
    }
    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }
    fn parse_expr(&mut self) -> Option<f64> {
        let mut lhs = self.parse_term()?;
        loop {
            self.skip_ws();
            match self.bytes.get(self.pos).copied() {
                Some(b'+') => {
                    self.pos += 1;
                    lhs += self.parse_term()?;
                }
                Some(b'-') => {
                    self.pos += 1;
                    lhs -= self.parse_term()?;
                }
                _ => break,
            }
        }
        Some(lhs)
    }
    fn parse_term(&mut self) -> Option<f64> {
        let mut lhs = self.parse_factor()?;
        loop {
            self.skip_ws();
            match self.bytes.get(self.pos).copied() {
                Some(b'*') => {
                    self.pos += 1;
                    lhs *= self.parse_factor()?;
                }
                Some(b'/') => {
                    self.pos += 1;
                    let r = self.parse_factor()?;
                    lhs = if r.abs() < 1e-9 { 0.0 } else { lhs / r };
                }
                _ => break,
            }
        }
        Some(lhs)
    }
    fn parse_factor(&mut self) -> Option<f64> {
        self.skip_ws();
        match self.bytes.get(self.pos).copied()? {
            b'+' => {
                self.pos += 1;
                self.parse_factor()
            }
            b'-' => {
                self.pos += 1;
                Some(-self.parse_factor()?)
            }
            b'(' => {
                self.pos += 1;
                let v = self.parse_expr()?;
                self.skip_ws();
                if self.bytes.get(self.pos) == Some(&b')') {
                    self.pos += 1;
                }
                Some(v)
            }
            b'p' if self.bytes[self.pos..].starts_with(b"px(") => {
                self.pos += 3;
                let v = self.parse_expr()?;
                self.skip_ws();
                if self.bytes.get(self.pos) == Some(&b')') {
                    self.pos += 1;
                }
                Some(v * 1.35)
            }
            b'd' if self.bytes[self.pos..].starts_with(b"dp(") => {
                self.pos += 3;
                let v = self.parse_expr()?;
                self.skip_ws();
                if self.bytes.get(self.pos) == Some(&b')') {
                    self.pos += 1;
                }
                Some(v / 1.35)
            }
            _ => {
                let start = self.pos;
                while self.pos < self.bytes.len()
                    && (self.bytes[self.pos].is_ascii_digit() || self.bytes[self.pos] == b'.')
                {
                    self.pos += 1;
                }
                if self.pos == start {
                    return None;
                }
                std::str::from_utf8(&self.bytes[start..self.pos])
                    .ok()?
                    .parse::<f64>()
                    .ok()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_pojav_with_drawer_and_specials() {
        let raw = r#"{
            "version": 8,
            "scaledAt": 100.0,
            "mControlDataList": [
                {
                    "name": "PRI",
                    "keycodes": [-1, 0, 0, 0],
                    "dynamicX": "0.8 * ${screen_width}",
                    "dynamicY": "${bottom} - ${height}",
                    "width": 60, "height": 60,
                    "isToggleable": false,
                    "passThruEnabled": true,
                    "displayInGame": true, "displayInMenu": false,
                    "opacity": 0.75
                },
                {
                    "name": "Mouse",
                    "keycodes": [-9, 0, 0, 0],
                    "dynamicX": "10", "dynamicY": "10",
                    "width": 50, "height": 40
                },
                {
                    "name": "F3+G",
                    "keycodes": [292, 71, 0, 0],
                    "dynamicX": "80", "dynamicY": "10",
                    "width": 50, "height": 40,
                    "isSwipeable": true
                }
            ],
            "mDrawerDataList": [
                {
                    "orientation": "DOWN",
                    "properties": { "name": "更多", "dynamicX": "10", "dynamicY": "100", "width": 50, "height": 40 },
                    "buttonProperties": [
                        { "name": "GUI", "keycodes": [-8, 0, 0, 0], "width": 50, "height": 40 }
                    ]
                }
            ],
            "mJoystickDataList": [
                { "name": "Stick", "dynamicX": "30", "dynamicY": "${bottom} - 140", "width": 110, "height": 110, "forwardLock": true }
            ]
        }"#;
        let rep = import_any_layout(raw, Some("my_pojav"), None).unwrap();
        assert_eq!(rep.format, "pojav");
        assert_eq!(rep.imported_layers, 1);
        assert_eq!(rep.imported_buttons, 6);
        assert!(rep.layout.buttons.iter().any(|b| b.kind == "mouse" && b.pass_through == Some(true)));
        assert!(rep.layout.buttons.iter().any(|b| b.action.as_deref() == Some("mouse_toggle")));
        assert!(rep.layout.buttons.iter().any(|b| b.keys == Some(vec![292, 71]) && b.swipeable == Some(true)));
        assert!(rep.layout.buttons.iter().any(|b| b.kind == "drawer" && b.target_layer.as_deref() == Some("drawer_1")));
        assert!(rep.layout.buttons.iter().any(|b| b.action.as_deref() == Some("gui_toggle") && b.layer.as_deref() == Some("drawer_1")));
        assert!(rep.layout.buttons.iter().any(|b| b.kind == "joystick" && b.forward_lock == Some(true)));
    }


    #[test]
    fn import_prisma_ios_px_and_specialbtn() {
        let json = r#"{
            "scaledAt": 101,
            "version": 7,
            "mControlDataList": [
                {
                    "name": "⚙\n主菜单",
                    "keycodes": [-9, 0, 0, 0],
                    "dynamicX": "0.99601203 * ${screen_width} - ${width}",
                    "dynamicY": "0.0 * ${screen_height}",
                    "width": 50.5,
                    "height": 40.4
                },
                {
                    "name": "✎\n输入法",
                    "keycodes": [-1, 0, 0, 0],
                    "dynamicX": "0.99601203 * ${screen_width} - (px(50.0) / 100.0 * ${preferred_scale}) - ${width} - ${margin}",
                    "dynamicY": "0.0 * ${screen_height}",
                    "width": 50.5,
                    "height": 40.4
                },
                {
                    "name": "左键",
                    "keycodes": [-3, 0, 0, 0],
                    "dynamicX": "0.8 * ${screen_width}",
                    "dynamicY": "0.6 * ${screen_height}",
                    "width": 60,
                    "height": 60
                }
            ]
        }"#;
        let rep = import_any_layout(json, Some("prisma-test"), None).unwrap();
        assert_eq!(rep.format, "pojav");
        assert_eq!(rep.layout.buttons.len(), 3);
        assert_eq!(rep.layout.buttons[0].action.as_deref(), Some("menu"));
        assert_eq!(rep.layout.buttons[1].action.as_deref(), Some("ime"));
        assert!(rep.layout.buttons[1].x > 1100, "px() expr should position near right edge, got {}", rep.layout.buttons[1].x);
        assert_eq!(rep.layout.buttons[2].kind, "mouse");
        assert_eq!(rep.layout.buttons[2].mouse_button, Some(0));
    }

    #[test]
    fn import_fcl_layout() {
        let raw = r#"{
            "name": "FCL PvP",
            "viewGroups": [
                {
                    "id": "main",
                    "name": "主图层",
                    "visibility": 0,
                    "viewData": {
                        "buttonList": [
                            {
                                "baseInfo": { "text": "潜行", "xPosition": 800, "yPosition": 700, "sizeType": "PERCENTAGE", "percentageWidth": { "size": 80 }, "percentageHeight": { "size": 100 } },
                                "event": { "pointerFollow": true, "pressEvent": { "autoKeep": true, "outputKeycodes": [42] } }
                            },
                            {
                                "baseInfo": { "text": "创造", "xPosition": 100, "yPosition": 100 },
                                "event": { "pressEvent": { "outputText": "/gamemode creative" } }
                            },
                            {
                                "baseInfo": { "text": "鼠标", "xPosition": 200, "yPosition": 100 },
                                "event": { "pressEvent": { "switchTouchMode": true } }
                            }
                        ],
                        "directionList": [
                            { "baseInfo": { "xPosition": 80, "yPosition": 650 }, "style": { "styleType": "ROCKER" } }
                        ]
                    }
                }
            ]
        }"#;
        let rep = import_any_layout(raw, None, None).unwrap();
        assert_eq!(rep.format, "fcl");
        assert_eq!(rep.layout.name, "FCL PvP");
        assert!(rep.layout.buttons.iter().any(|b| b.key == Some(340) && b.toggle == Some(true) && b.pass_through == Some(true)));
        assert!(rep.layout.buttons.iter().any(|b| b.action.as_deref() == Some("send_text") && b.text.as_deref() == Some("/gamemode creative")));
        assert!(rep.layout.buttons.iter().any(|b| b.action.as_deref() == Some("mouse_toggle")));
        assert!(rep.layout.buttons.iter().any(|b| b.kind == "joystick"));
    }

    #[test]
    fn fcl_mcpe_top_level_text_transparent_stroke_and_direction_visibility() {
        let raw = r#"{
            "name": "MBE键位（基岩版触控）",
            "buttonStyles": [
                { "name": "基岩版触控•按", "textColor": -1526726656, "textSize": 25, "strokeColor": 0, "strokeWidth": 27, "cornerRadius": 30, "fillColor": 3750204 }
            ],
            "directionStyles": [
                { "name": "基岩版方向键—", "styleType": "BUTTON", "buttonStyle": { "fillColor": 2017016124, "strokeColor": 2013265920, "textColor": -1526726656 } }
            ],
            "viewGroups": [
                {
                    "id": "main",
                    "name": "主层",
                    "visibility": "VISIBLE",
                    "viewData": {
                        "buttonList": [
                            {
                                "id": "b1",
                                "text": "❏",
                                "style": "基岩版触控•按",
                                "baseInfo": { "visibilityType": "IN_GAME", "xPosition": 297, "yPosition": 832, "sizeType": "PERCENTAGE", "percentageWidth": { "reference": "SCREEN_HEIGHT", "size": 145 }, "percentageHeight": { "reference": "SCREEN_HEIGHT", "size": 145 } },
                                "event": { "pressEvent": { "outputKeycodes": [1001] } }
                            },
                            {
                                "id": "b2",
                                "text": "",
                                "style": "基岩版触控•按",
                                "baseInfo": { "visibilityType": "IN_GAME", "xPosition": 500, "yPosition": 500, "sizeType": "PERCENTAGE", "percentageWidth": { "reference": "SCREEN_HEIGHT", "size": 100 }, "percentageHeight": { "reference": "SCREEN_HEIGHT", "size": 100 } },
                                "event": { "pressEvent": { "outputKeycodes": [57] } }
                            }
                        ],
                        "directionList": [
                            {
                                "id": "d1",
                                "style": "基岩版方向键—",
                                "baseInfo": { "visibilityType": "IN_GAME", "xPosition": 50, "yPosition": 900, "sizeType": "PERCENTAGE", "percentageWidth": { "reference": "SCREEN_WIDTH", "size": 200 }, "percentageHeight": { "reference": "SCREEN_WIDTH", "size": 200 } }
                            }
                        ]
                    }
                }
            ]
        }"#;
        let rep = import_any_layout(raw, None, None).unwrap();
        let b1 = rep.layout.buttons.iter().find(|b| b.label == "❏").expect("top-level text ❏ must be preserved");
        assert_eq!(b1.stroke_color.as_deref(), Some("#00000000"), "strokeColor==0 must stay transparent");
        assert_eq!(b1.visibility, "game");
        assert!(!rep.layout.buttons.iter().any(|b| b.label == "键"), "explicit empty text must never become literal 键");
        let w_btn = rep.layout.buttons.iter().find(|b| b.label == "W").expect("WASD direction pad must exist");
        assert_eq!(w_btn.visibility, "game", "direction pad must obey IN_GAME visibility");

        // 验证全屏半透明背景与宽窗口（505/1000 × 920/1000）不会被旧 max_dim 压扁
        let full_raw = r#"{
            "name": "MBE弹窗尺寸测试",
            "buttonStyles": [
                { "name": "bg", "fillColor": 1073741824, "strokeColor": 0, "strokeWidth": 0 }
            ],
            "viewGroups": [{
                "id": "g1", "name": "背景", "visibility": "VISIBLE",
                "viewData": { "buttonList": [
                    { "id": "bg", "text": "", "style": "bg", "baseInfo": { "visibilityType": "ALWAYS", "xPosition": 0, "yPosition": 0, "sizeType": "PERCENTAGE", "percentageWidth": { "reference": "SCREEN_WIDTH", "size": 1000 }, "percentageHeight": { "reference": "SCREEN_HEIGHT", "size": 1000 } } },
                    { "id": "win", "text": "公告", "style": "bg", "baseInfo": { "visibilityType": "ALWAYS", "xPosition": 500, "yPosition": 500, "sizeType": "PERCENTAGE", "percentageWidth": { "reference": "SCREEN_WIDTH", "size": 505 }, "percentageHeight": { "reference": "SCREEN_HEIGHT", "size": 920 } } }
                ]}
            }]
        }"#;
        let vp = ViewportSpec { width: 2360.0, height: 1640.0, density: 2.0, safe_left: 0.0, safe_top: 0.0, safe_right: 0.0, safe_bottom: 0.0 };
        let rep2 = import_any_layout_for_viewport(full_raw, None, None, vp).unwrap();
        let bg = &rep2.layout.buttons[0];
        assert_eq!((bg.w, bg.h), (2360, 1640));
        let win = &rep2.layout.buttons[1];
        assert_eq!((win.w, win.h), (1192, 1509));
    }

    #[test]
    fn fcl_preserves_compound_and_long_double_events() {
        let fcl_json = r#"{
            "viewGroups": [
                {
                    "id": "main",
                    "name": "主层",
                    "visibility": "VISIBLE",
                    "viewData": {
                        "buttonList": [
                            {
                                "baseInfo": {
                                    "text": "背包",
                                    "xPosition": 800,
                                    "yPosition": 100,
                                    "sizeType": "ABSOLUTE",
                                    "absoluteWidth": 60,
                                    "absoluteHeight": 60,
                                    "visibilityType": "ALWAYS"
                                },
                                "event": {
                                    "pressEvent": {
                                        "outputKeycodes": [18],
                                        "bindViewGroup": ["bag_group"]
                                    },
                                    "longPressEvent": {
                                        "openMenu": true
                                    },
                                    "doubleClickEvent": {
                                        "outputText": "/home"
                                    }
                                }
                            }
                        ],
                        "directionList": []
                    }
                }
            ]
        }"#;
        let rep = import_any_layout(fcl_json, Some("fcl_multi"), None).unwrap();
        let b = &rep.layout.buttons[0];
        assert_eq!(b.kind, "key");
        assert_eq!(b.key, Some(69)); // E
        let extra = b.extra_actions.as_ref().expect("extra_actions must keep bindViewGroup");
        assert!(extra.iter().any(|a| matches!(a, ControlAction::ToggleLayers { layers } if layers == &vec!["bag_group".to_string()])));
        let long_a = b.long_click_actions.as_ref().expect("long_click_actions must keep openMenu");
        assert!(long_a.iter().any(|a| matches!(a, ControlAction::Special { action } if action == "menu")));
        let dbl_a = b.double_click_actions.as_ref().expect("double_click_actions must keep outputText");
        assert!(dbl_a.iter().any(|a| matches!(a, ControlAction::SendText { text, .. } if text == "/home")));
    }

    #[test]
    fn zl2_preserves_all_compound_click_events() {
        let zl2_json = r#"{
            "editorVersion": 1,
            "layers": [
                {
                    "name": "默认",
                    "uuid": "layer-1",
                    "hide": false,
                    "visibilityType": "ALWAYS",
                    "normalButtons": [
                        {
                            "text": "快捷背包",
                            "position": { "x": 8000, "y": 1000 },
                            "buttonSize": { "type": "Dp", "widthDp": 50, "heightDp": 50 },
                            "clickEvents": [
                                { "type": "Key", "key": "GLFW_KEY_E" },
                                { "type": "SwitchLayer", "key": "bag_layer" },
                                { "type": "SendText", "key": "/craft" }
                            ]
                        }
                    ]
                }
            ]
        }"#;
        let rep = import_any_layout(zl2_json, Some("zl2_multi"), None).unwrap();
        let b = &rep.layout.buttons[0];
        assert_eq!(b.kind, "key");
        assert_eq!(b.key, Some(69)); // E
        let extra = b.extra_actions.as_ref().expect("extra_actions must keep SwitchLayer + SendText");
        assert!(extra.iter().any(|a| matches!(a, ControlAction::ToggleLayers { layers } if layers == &vec!["bag_layer".to_string()])));
        assert!(extra.iter().any(|a| matches!(a, ControlAction::SendText { text, .. } if text == "/craft")));
    }

    #[test]
    fn import_zl2_layout() {
        let raw = r#"{
            // ZL2 v12 layout with comment
            "editorVersion": 12,
            "info": { "name": { "zh_CN": "ZL2 全能" } },
            "layers": [
                {
                    "uuid": "layer-main",
                    "name": "主层",
                    "hide": false,
                    "visibilityType": "IN_GAME",
                    "normalButtons": [
                        {
                            "text": { "zh_CN": "跳" },
                            "position": { "x": 8500, "y": 7500 },
                            "buttonSize": { "widthMode": "Dp", "widthDp": 64, "heightMode": "Dp", "heightDp": 64 },
                            "isSwipeable": true,
                            "clickEvents": [{ "type": "Key", "key": "GLFW_KEY_SPACE" }]
                        },
                        {
                            "text": { "zh_CN": "切鼠标" },
                            "position": { "x": 1000, "y": 500 },
                            "clickEvents": [{ "type": "LauncherEvent", "key": "SwitchMouse" }]
                        }
                    ],
                    "joysticks": [
                        { "position": { "x": 800, "y": 6500 } }
                    ]
                }
            ]
        }"#;
        let rep = import_any_layout(raw, None, None).unwrap();
        assert_eq!(rep.format, "zl2");
        assert_eq!(rep.layout.name, "ZL2 全能");
        assert_eq!(rep.imported_layers, 1);
        assert!(rep.layout.buttons.iter().any(|b| b.key == Some(32) && b.swipeable == Some(true)));
        assert!(rep.layout.buttons.iter().any(|b| b.action.as_deref() == Some("mouse_toggle")));
        assert!(rep.layout.buttons.iter().any(|b| b.kind == "joystick"));
    }

    #[test]
    fn zl2_default_layout_positions_visibility_mouse_ime_and_joystick_buttons() {
        let raw = r#"{
            "editorVersion": 12,
            "info": { "name": { "default": "default" } },
            "layers": [
                {
                    "uuid": "tab",
                    "name": "tab",
                    "hide": false,
                    "visibilityType": "always",
                    "normalButtons": [
                        {
                            "text": { "default": "Esc" },
                            "position": { "x": 0, "y": 0 },
                            "buttonSize": { "type": "percentage", "widthPercentage": 2289, "heightPercentage": 1100, "widthReference": "screen_height", "heightReference": "screen_height" },
                            "visibilityType": "always",
                            "clickEvents": [{ "type": "key", "key": "GLFW_KEY_ESCAPE" }]
                        },
                        {
                            "text": { "default": "F3" },
                            "position": { "x": 1154, "y": 0 },
                            "buttonSize": { "type": "percentage", "widthPercentage": 2289, "heightPercentage": 1100, "widthReference": "screen_height", "heightReference": "screen_height" },
                            "visibilityType": "always",
                            "clickEvents": [{ "type": "key", "key": "GLFW_KEY_F3" }]
                        },
                        {
                            "text": { "default": "IME" },
                            "position": { "x": 2308, "y": 1239 },
                            "buttonSize": { "type": "percentage", "widthPercentage": 2289, "heightPercentage": 1100, "widthReference": "screen_height", "heightReference": "screen_height" },
                            "visibilityType": "always",
                            "clickEvents": [{ "type": "launcher_event", "key": "launcher.event.switch_ime" }]
                        }
                    ]
                },
                {
                    "uuid": "control",
                    "name": "control",
                    "hide": false,
                    "visibilityType": "in_game",
                    "normalButtons": [
                        {
                            "text": { "default": "Ctrl" },
                            "position": { "x": 846, "y": 3105 },
                            "buttonSize": { "type": "percentage", "widthPercentage": 2621, "heightPercentage": 1100, "widthReference": "screen_height", "heightReference": "screen_height" },
                            "visibilityType": "always",
                            "clickEvents": [{ "type": "key", "key": "GLFW_KEY_LEFT_CONTROL" }]
                        }
                    ]
                },
                {
                    "uuid": "layer2",
                    "name": "layer2",
                    "hide": false,
                    "visibilityType": "always",
                    "normalButtons": [
                        {
                            "text": { "default": "PRI" },
                            "position": { "x": 7614, "y": 5480 },
                            "buttonSize": { "type": "percentage", "widthPercentage": 2150, "heightPercentage": 1380, "widthReference": "screen_height", "heightReference": "screen_height" },
                            "visibilityType": "always",
                            "clickEvents": [{ "type": "launcher_event", "key": "GLFW_MOUSE_BUTTON_LEFT" }]
                        }
                    ]
                },
                {
                    "uuid": "move",
                    "name": "move",
                    "hide": false,
                    "visibilityType": "in_game",
                    "joystickButtons": [
                        {
                            "position": { "x": 1121, "y": 7953 },
                            "sizePercentage": 3417
                        }
                    ]
                }
            ]
        }"#;
        let vp = ViewportSpec { width: 2400.0, height: 1080.0, density: 3.0, safe_left: 0.0, safe_top: 0.0, safe_right: 0.0, safe_bottom: 0.0 };
        let rep = import_any_layout_for_viewport(raw, None, None, vp).unwrap();
        let esc = rep.layout.buttons.iter().find(|b| b.label == "Esc").unwrap();
        let f3 = rep.layout.buttons.iter().find(|b| b.label == "F3").unwrap();
        assert!((f3.x - (esc.x + esc.w)).abs() <= 4, "F3 should sit flush next to Esc: esc=({},{}) f3.x={}", esc.x, esc.w, f3.x);
        let ctrl = rep.layout.buttons.iter().find(|b| b.label == "Ctrl").unwrap();
        assert_eq!(ctrl.visibility, "game", "in_game layer must restrict always button to game");
        assert!(rep.layout.buttons.iter().any(|b| b.label == "IME" && b.action.as_deref() == Some("ime")));
        assert!(rep.layout.buttons.iter().any(|b| b.label == "PRI" && b.kind == "mouse" && b.mouse_button == Some(0)));
        assert!(rep.layout.buttons.iter().any(|b| b.kind == "joystick" && b.visibility == "game"));
    }
}
