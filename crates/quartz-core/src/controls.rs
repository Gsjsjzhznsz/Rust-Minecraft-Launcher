//! 控件布局库（v0.2.41+，全面对标 PojavLauncher / FCL / Zalith Launcher 2）。
//!
//! 布局 JSON 契约（向后兼容 v0.2.41 全部旧布局，并支持高级特性）：
//! - 布局 `{ id, name, canvas:[w,h], layers:[...], buttons:[...], sourceFormat? }`
//! - 按钮 kind：
//!   - `key`：单键或组合键宏（`key` / `keys:[...]`，GLFW 32..=348）
//!   - `mouse`：鼠标键（0=左 1=右 2=中；`hold` / `toggle` 按住锁定）
//!   - `scroll`：滚轮（`scrollDelta` ±1）
//!   - `special`：`ime` / `sensitivity` / `sprint` / `pick` / `mouse_toggle` / `gui_toggle` / `menu` / `send_text` / `layer_toggle`
//!   - `joystick`：虚拟摇杆（W/A/S/D 合成，支持 `forwardLock` 前推锁跑）
//!   - `drawer`：折叠抽屉按钮（点击展开/收起 `targetLayer` 下的子按钮）
//! - 通用高级属性：`toggle`（切换锁定）、`passThrough`（触摸穿透转视角/光标）、
//!   `swipeable`（滑动连按）、`layer`（所属图层/抽屉组）、`text`/`sendEnter`（快捷指令）、
//!   以及独立颜色与圆角（`bgColor`/`strokeColor`/`textColor`/`cornerRadius`/`strokeWidth`）。
//!
//! 存储：`game_root()/controls/<id>.json` + `active.json`（`{"id":...}` 指针）。

use crate::paths;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// 内置「经典布局」id：无 JSON、Android 端代码直绘（老行为）。
pub const CLASSIC_ID: &str = "classic";

fn layouts_dir() -> PathBuf {
    paths::game_root().join("controls")
}

fn layout_path(id: &str) -> PathBuf {
    layouts_dir().join(format!("{id}.json"))
}

pub fn resolved_layout_path(id: &str) -> PathBuf {
    layouts_dir().join(format!("{id}.resolved.json"))
}

fn active_path() -> PathBuf {
    layouts_dir().join("active.json")
}

// ---------------------------------------------------------------------------
// 模型（camelCase 与前端 / Android org.json / iOS 契约）
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ControlLayer {
    pub id: String,
    pub name: String,
    /// 进入游戏时默认是否可见（抽屉/子层通常为 false）。
    pub default_visible: bool,
    /// menu | game | both
    pub visibility: String,
}

impl Default for ControlLayer {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: "图层".into(),
            default_visible: true,
            visibility: "both".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ControlAction {
    /// 发送单键或组合键（GLFW 键码列表）。
    Key { keys: Vec<u16> },
    /// 发送鼠标按键（0=左 1=右 2=中）。
    Mouse { button: u8 },
    /// 发送滚轮偏移（±1）。
    Scroll { delta: f64 },
    /// 发送文本/指令。
    #[serde(rename_all = "camelCase")]
    SendText {
        text: String,
        #[serde(default = "default_true")]
        send_enter: bool,
    },
    /// 切换一个或多个图层/控件组。
    ToggleLayers { layers: Vec<String> },
    /// 特殊系统动作（ime / menu / mouse_toggle / gui_toggle / sensitivity / sprint / pick）。
    Special { action: String },
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ControlButton {
    pub id: String,
    /// key | mouse | scroll | special | joystick | drawer
    pub kind: String,
    /// key：主 GLFW 键码（32..=348，GlfwKeys 映射域）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<u16>,
    /// key：多键组合宏（最多 4 键同按，如 Ctrl+Q / F3+G / Shift+W）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keys: Option<Vec<u16>>,
    /// mouse：鼠标键 0=左 1=右 2=中。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mouse_button: Option<u8>,
    /// mouse：true=按下锁定（再按释放），false/None=按下持续、抬起释放。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hold: Option<bool>,
    /// scroll：±1（MC 滚轮 dy<0 为下一切换）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scroll_delta: Option<f64>,
    /// special：ime | sensitivity | sprint | pick | mouse_toggle | gui_toggle | menu | send_text | layer_toggle。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    pub label: String,
    /// 画布坐标（参照 canvas，默认 1280x720）。
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// menu | game | both：菜单模式（未 grab）/ 游戏内（grab）可见性。
    pub visibility: String,
    /// 透明度 0.1-1.0（可选，缺省 1.0）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f32>,
    /// key：双击疾跑（W 键专用，300ms 内二次按下→Ctrl 按住）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub double_tap_sprint: Option<bool>,
    /// 通用：切换锁定（点一下持续按住，再点释放；Pojav isToggleable / FCL autoKeep / ZL2 isToggleable）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub toggle: Option<bool>,
    /// 通用：触摸穿透（按住滑动时把位移透传给视角/虚拟光标；Pojav passThruEnabled / FCL pointerFollow）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pass_through: Option<bool>,
    /// 通用：滑动连按（手指滑过多个 swipeable 按键自动无缝切换；Pojav isSwipeable / FCL swiping / ZL2 isSwipeable）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub swipeable: Option<bool>,
    /// 所属图层 / 抽屉组 ID（与 `layers` 或 `drawer`/`layer_toggle` 的 `targetLayer` 对应）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layer: Option<String>,
    /// `drawer` / `special:layer_toggle` 控制的目标图层 ID。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_layer: Option<String>,
    /// `special:send_text` 要发送的文本或指令（如 `/gamemode creative`）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// `special:send_text` 发送后是否自动按回车（缺省 true）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub send_enter: Option<bool>,
    /// `joystick`：向前推满是否锁定持续奔跑/疾跑。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub forward_lock: Option<bool>,
    /// 独立背景色覆盖（#AARRGGBB）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bg_color: Option<String>,
    /// 独立边框色覆盖（#AARRGGBB）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stroke_color: Option<String>,
    /// 独立文字色覆盖（#AARRGGBB）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_color: Option<String>,
    /// 独立圆角（dp，0..=64）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corner_radius: Option<f32>,
    /// 独立描边宽度（dp，0..=8）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stroke_width: Option<f32>,
    /// 多图层切换目标（FCL bindViewGroup / ZL2 多 switch_layer）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_layers: Option<Vec<String>>,
    /// 按下态背景色（#AARRGGBB）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pressed_bg_color: Option<String>,
    /// 按下态边框色（#AARRGGBB）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pressed_stroke_color: Option<String>,
    /// 按下态文字色（#AARRGGBB）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pressed_text_color: Option<String>,
    /// 四角独立圆角 [左上, 右上, 右下, 左下]（ZL2 borderRadius）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corner_radii: Option<[f32; 4]>,
    /// 字体大小（pt/sp）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_size: Option<f32>,
    /// 同一次点击/按压并发执行的附加动作（FCL/ZL2 复合事件无损保留）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra_actions: Option<Vec<ControlAction>>,
    /// 长按触发动作列表（FCL longPressEvent / longClickEvent，400ms 触发）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub long_click_actions: Option<Vec<ControlAction>>,
    /// 双击触发动作列表（FCL doubleClickEvent，300ms 窗口触发）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub double_click_actions: Option<Vec<ControlAction>>,
}

impl Default for ControlButton {
    fn default() -> Self {
        Self {
            id: String::new(),
            kind: "key".into(),
            key: None,
            keys: None,
            mouse_button: None,
            hold: None,
            scroll_delta: None,
            action: None,
            label: String::new(),
            x: 0,
            y: 0,
            w: 56,
            h: 50,
            visibility: "both".into(),
            opacity: None,
            double_tap_sprint: None,
            toggle: None,
            pass_through: None,
            swipeable: None,
            layer: None,
            target_layer: None,
            text: None,
            send_enter: None,
            forward_lock: None,
            bg_color: None,
            stroke_color: None,
            text_color: None,
            corner_radius: None,
            stroke_width: None,
            target_layers: None,
            pressed_bg_color: None,
            pressed_stroke_color: None,
            pressed_text_color: None,
            corner_radii: None,
            text_size: None,
            extra_actions: None,
            long_click_actions: None,
            double_click_actions: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ControlLayout {
    pub id: String,
    pub name: String,
    /// 画布逻辑尺寸（按钮坐标参照系）。
    pub canvas: [u32; 2],
    /// 图层/抽屉组元数据（可选，向后兼容旧布局）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<ControlLayer>,
    /// 导入来源标注（quartz / pojav / fcl / zl2，可选）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_format: Option<String>,
    /// 原始第三方布局 JSON（无损直存，运行时按真机分辨率与安全区实时求值）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_payload: Option<serde_json::Value>,
    pub buttons: Vec<ControlButton>,
}

impl Default for ControlLayout {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: "未命名布局".into(),
            canvas: [1280, 720],
            layers: Vec::new(),
            source_format: None,
            raw_payload: None,
            buttons: Vec::new(),
        }
    }
}

// ---------------------------------------------------------------------------
// 校验（硬失败，编辑器即时报错）
// ---------------------------------------------------------------------------

pub const GLFW_KEY_MIN: u16 = 32;
pub const GLFW_KEY_MAX: u16 = 348;
pub const SPECIAL_ACTIONS: &[&str] = &[
    "ime",
    "sensitivity",
    "sprint",
    "pick",
    "mouse_toggle",
    "gui_toggle",
    "menu",
    "send_text",
    "layer_toggle",
];
pub const VISIBILITIES: &[&str] = &["menu", "game", "both"];

/// 结构校验：kind/参数/坐标/可见性/按钮 id 唯一性。
pub fn validate(layout: &ControlLayout) -> Result<(), String> {
    let id = layout.id.trim();
    if id.is_empty() {
        return Err("布局 id 不能为空".into());
    }
    if id == CLASSIC_ID {
        return Err("classic 为内置布局，不可保存覆盖".into());
    }
    if !id
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("布局 id 只允许字母/数字/-/_（作文件名）".into());
    }
    if layout.name.trim().is_empty() {
        return Err("布局名称不能为空".into());
    }
    if layout.canvas[0] < 320 || layout.canvas[1] < 200 {
        return Err("画布尺寸过小（至少 320x200）".into());
    }
    let mut seen = std::collections::HashSet::new();
    if layout.buttons.is_empty() {
        return Err("布局至少需要一个按钮".into());
    }
    for b in &layout.buttons {
        if b.id.trim().is_empty() {
            return Err("存在空 id 按钮".into());
        }
        if !seen.insert(b.id.clone()) {
            return Err(format!("按钮 id 重复：{}", b.id));
        }
        if b.w < 18 || b.h < 18 {
            return Err(format!("按钮 {} 尺寸过小（至少 18x18）", b.id));
        }
        if b.x < 0 || b.y < 0 {
            return Err(format!("按钮 {} 坐标为负", b.id));
        }
        if b.x as u32 > layout.canvas[0] || b.y as u32 > layout.canvas[1] {
            return Err(format!("按钮 {} 超出画布", b.id));
        }
        if !VISIBILITIES.contains(&b.visibility.as_str()) {
            return Err(format!("按钮 {} visibility 非法（{}）", b.id, b.visibility));
        }
        match b.kind.as_str() {
            "key" => {
                let single_ok = b
                    .key
                    .map(|k| (GLFW_KEY_MIN..=GLFW_KEY_MAX).contains(&k))
                    .unwrap_or(false);
                let multi_ok = b.keys.as_ref().is_some_and(|ks| {
                    !ks.is_empty()
                        && ks.len() <= 4
                        && ks.iter().all(|k| (GLFW_KEY_MIN..=GLFW_KEY_MAX).contains(k))
                });
                if !single_ok && !multi_ok {
                    return Err(format!("按钮 {} 缺少合法 GLFW 键码（32-348）", b.id));
                }
            }
            "mouse" => match b.mouse_button {
                Some(0..=2) => {}
                _ => return Err(format!("按钮 {} 鼠标键只能是 0/1/2", b.id)),
            },
            "scroll" => match b.scroll_delta {
                Some(d) if d != 0.0 && d.abs() <= 10.0 => {}
                _ => {
                    return Err(format!(
                        "按钮 {} scroll delta 需为 ±1 档（非 0，|d|≤10）",
                        b.id
                    ))
                }
            },
            "special" => match b.action.as_deref() {
                Some("send_text") => {
                    if b.text.as_deref().unwrap_or("").trim().is_empty() {
                        return Err(format!("按钮 {} send_text 缺少文本内容", b.id));
                    }
                }
                Some("layer_toggle") => {
                    let has_single = !b.target_layer.as_deref().unwrap_or("").trim().is_empty();
                    let has_multi = b.target_layers.as_ref().is_some_and(|v| !v.is_empty());
                    if !has_single && !has_multi {
                        return Err(format!("按钮 {} layer_toggle 缺少 targetLayer", b.id));
                    }
                }
                Some(a) if SPECIAL_ACTIONS.contains(&a) => {}
                _ => {
                    return Err(format!(
                        "按钮 {} special action 需为 {}",
                        b.id,
                        SPECIAL_ACTIONS.join("/")
                    ))
                }
            },
            "drawer" => {
                if b.target_layer.as_deref().unwrap_or("").trim().is_empty() {
                    return Err(format!("抽屉按钮 {} 缺少 targetLayer", b.id));
                }
            }
            "label" => {}
            "joystick" => {
                if b.w < 80 || b.h < 80 {
                    return Err(format!("摇杆 {} 尺寸过小（≥80）", b.id));
                }
            }
            other => return Err(format!("按钮 {} kind 非法：{}", b.id, other)),
        }
        if let Some(o) = b.opacity {
            if !(0.1..=1.0).contains(&o) {
                return Err(format!("按钮 {} opacity 需在 0.1-1.0", b.id));
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 存储
// ---------------------------------------------------------------------------

/// 布局列表（不含 classic；active 指针文件排除）。
pub fn list_layouts() -> Vec<ControlLayout> {
    let dir = layouts_dir();
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|s| s.to_str()) != Some("json")
                || p.file_name().and_then(|n| n.to_str()) == Some("active.json")
            {
                continue;
            }
            if let Ok(l) = serde_json::from_str::<ControlLayout>(
                &std::fs::read_to_string(&p).unwrap_or_default(),
            ) {
                out.push(l);
            }
        }
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// 读单份布局（classic 返回 Err：内置无文件）。
pub fn read_layout(id: &str) -> Result<ControlLayout, String> {
    if id == CLASSIC_ID {
        return Err("classic 为内置布局（无 JSON 文件）".into());
    }
    let text = std::fs::read_to_string(layout_path(id)).map_err(|_| format!("布局 {id} 不存在"))?;
    serde_json::from_str(&text).map_err(|e| format!("布局 {id} 解析失败：{e}"))
}

/// 写布局（校验先行；同时覆盖同名文件）。
pub fn write_layout(layout: &ControlLayout) -> Result<(), String> {
    validate(layout)?;
    let dir = layouts_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建控件目录失败：{e}"))?;
    let json = serde_json::to_string_pretty(layout).map_err(|e| e.to_string())?;
    std::fs::write(layout_path(&layout.id), json).map_err(|e| format!("写入失败：{e}"))
}

/// 删除布局（同时清理 active 指针指向）。
pub fn delete_layout(id: &str) -> Result<(), String> {
    if id == CLASSIC_ID {
        return Err("classic 为内置布局，不可删除".into());
    }
    let p = layout_path(id);
    if !p.exists() {
        return Err(format!("布局 {id} 不存在"));
    }
    std::fs::remove_file(&p).map_err(|e| format!("删除失败：{e}"))?;
    if active_id().as_deref() == Some(id) {
        let _ = std::fs::remove_file(active_path());
    }
    Ok(())
}

/// 当前 active 布局 id（None=未设置 → Android 端用 classic）。
pub fn active_id() -> Option<String> {
    let text = std::fs::read_to_string(active_path()).ok()?;
    #[derive(Deserialize)]
    struct Ptr {
        #[serde(rename = "id")]
        id: String,
    }
    serde_json::from_str::<Ptr>(&text).ok().map(|p| p.id)
}

/// 设置 active 布局（id=classic → 清除指针走内置）。
pub fn set_active_layout(id: &str) -> Result<(), String> {
    let dir = layouts_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建控件目录失败：{e}"))?;
    if id == CLASSIC_ID {
        let _ = std::fs::remove_file(active_path());
        return Ok(());
    }
    if !layout_path(id).exists() {
        return Err(format!("布局 {id} 不存在"));
    }
    std::fs::write(active_path(), format!("{{\"id\":\"{id}\"}}"))
        .map_err(|e| format!("写入失败：{e}"))
}

/// 内置默认 JSON 布局（编辑器「从默认新建」种子）——按钮清单与 Android 端
/// 经典流式布局等价（GameControls.kt v0.2.3 排布，画布 1280x720）。
pub fn default_layout_json() -> &'static str {
    DEFAULT_LAYOUT
}

const DEFAULT_LAYOUT: &str = r##"{
  "id": "default",
  "name": "基岩新触控 · MCPE（摇杆 + 准星）",
  "canvas": [1280, 720],
  "layers": [
    { "id": "tools", "name": "快捷工具栏", "defaultVisible": false }
  ],
  "buttons": [
    { "id": "esc_m",   "kind": "key",     "key": 256, "label": "返回", "x": 14,   "y": 12, "w": 56, "h": 38, "visibility": "menu", "cornerRadius": 8, "bgColor": "#661E242E", "strokeColor": "#66FFFFFF", "opacity": 0.90 },
    { "id": "mouse_m", "kind": "special", "action": "mouse_toggle", "label": "鼠标", "x": 1126, "y": 12, "w": 68, "h": 38, "visibility": "menu", "cornerRadius": 8, "bgColor": "#661E242E", "strokeColor": "#66FFFFFF", "opacity": 0.90 },
    { "id": "ime_m",   "kind": "special", "action": "ime", "label": "键盘", "x": 1202, "y": 12, "w": 62, "h": 38, "visibility": "menu", "cornerRadius": 8, "bgColor": "#661E242E", "strokeColor": "#66FFFFFF", "opacity": 0.90 },

    { "id": "pause",    "kind": "key",     "key": 256, "label": "暂停", "x": 506, "y": 10, "w": 48, "h": 38, "visibility": "game", "cornerRadius": 8, "bgColor": "#661E242E", "strokeColor": "#59FFFFFF", "opacity": 0.86 },
    { "id": "chat",     "kind": "key",     "key": 84,  "label": "聊天", "x": 562, "y": 10, "w": 48, "h": 38, "visibility": "game", "cornerRadius": 8, "bgColor": "#661E242E", "strokeColor": "#59FFFFFF", "opacity": 0.86 },
    { "id": "persp",    "kind": "key",     "key": 294, "label": "视角", "x": 618, "y": 10, "w": 48, "h": 38, "visibility": "game", "cornerRadius": 8, "bgColor": "#661E242E", "strokeColor": "#59FFFFFF", "opacity": 0.86 },
    { "id": "tools",    "kind": "special", "action": "layer_toggle", "targetLayer": "tools", "label": "工具", "x": 674, "y": 10, "w": 48, "h": 38, "visibility": "game", "cornerRadius": 8, "bgColor": "#661E242E", "strokeColor": "#59FFFFFF", "opacity": 0.86 },
    { "id": "gui_hide", "kind": "special", "action": "gui_toggle", "label": "隐藏", "x": 730, "y": 10, "w": 46, "h": 38, "visibility": "game", "cornerRadius": 8, "bgColor": "#521E242E", "strokeColor": "#4DFFFFFF", "opacity": 0.80 },

    { "id": "offh",   "kind": "key",     "key": 70,  "label": "副手",   "x": 380, "y": 56, "w": 56, "h": 36, "visibility": "game", "layer": "tools", "cornerRadius": 8, "bgColor": "#661E242E", "strokeColor": "#59FFFFFF", "opacity": 0.88 },
    { "id": "drop",   "kind": "key",     "key": 81,  "label": "丢弃",   "x": 444, "y": 56, "w": 56, "h": 36, "visibility": "game", "layer": "tools", "cornerRadius": 8, "bgColor": "#661E242E", "strokeColor": "#59FFFFFF", "opacity": 0.88 },
    { "id": "pick",   "kind": "special", "action": "pick", "label": "取方", "x": 508, "y": 56, "w": 56, "h": 36, "visibility": "game", "layer": "tools", "cornerRadius": 8, "bgColor": "#661E242E", "strokeColor": "#59FFFFFF", "opacity": 0.88 },
    { "id": "debug",  "kind": "key",     "key": 292, "label": "F3",     "x": 572, "y": 56, "w": 52, "h": 36, "visibility": "game", "layer": "tools", "cornerRadius": 8, "bgColor": "#661E242E", "strokeColor": "#59FFFFFF", "opacity": 0.88 },
    { "id": "tab",    "kind": "key",     "key": 258, "label": "列表",   "x": 632, "y": 56, "w": 56, "h": 36, "visibility": "game", "layer": "tools", "cornerRadius": 8, "bgColor": "#661E242E", "strokeColor": "#59FFFFFF", "opacity": 0.88 },
    { "id": "hud",    "kind": "key",     "key": 290, "label": "HUD",    "x": 696, "y": 56, "w": 54, "h": 36, "visibility": "game", "layer": "tools", "cornerRadius": 8, "bgColor": "#661E242E", "strokeColor": "#59FFFFFF", "opacity": 0.88 },
    { "id": "shot",   "kind": "key",     "key": 291, "label": "截图",   "x": 758, "y": 56, "w": 56, "h": 36, "visibility": "game", "layer": "tools", "cornerRadius": 8, "bgColor": "#661E242E", "strokeColor": "#59FFFFFF", "opacity": 0.88 },
    { "id": "ime_g",  "kind": "special", "action": "ime", "label": "键盘", "x": 822, "y": 56, "w": 56, "h": 36, "visibility": "game", "layer": "tools", "cornerRadius": 8, "bgColor": "#661E242E", "strokeColor": "#59FFFFFF", "opacity": 0.88 },
    { "id": "whu",    "kind": "scroll",  "scrollDelta": 1,  "label": "上格", "x": 512, "y": 98, "w": 56, "h": 34, "visibility": "game", "layer": "tools", "cornerRadius": 8, "bgColor": "#661E242E", "strokeColor": "#59FFFFFF", "opacity": 0.88 },
    { "id": "whd",    "kind": "scroll",  "scrollDelta": -1, "label": "下格", "x": 576, "y": 98, "w": 56, "h": 34, "visibility": "game", "layer": "tools", "cornerRadius": 8, "bgColor": "#661E242E", "strokeColor": "#59FFFFFF", "opacity": 0.88 },
    { "id": "sens_g", "kind": "special", "action": "sensitivity", "label": "灵敏度", "x": 640, "y": 98, "w": 68, "h": 34, "visibility": "game", "layer": "tools", "cornerRadius": 8, "bgColor": "#661E242E", "strokeColor": "#59FFFFFF", "opacity": 0.88 },
    { "id": "mouse_g","kind": "special", "action": "mouse_toggle", "label": "鼠标", "x": 716, "y": 98, "w": 64, "h": 34, "visibility": "game", "layer": "tools", "cornerRadius": 8, "bgColor": "#661E242E", "strokeColor": "#59FFFFFF", "opacity": 0.88 },

    { "id": "stick",  "kind": "joystick", "label": "摇杆", "x": 42, "y": 446, "w": 204, "h": 204, "visibility": "game", "forwardLock": true, "cornerRadius": 18, "opacity": 0.88 },

    { "id": "jump",   "kind": "key",     "key": 32,  "label": "↑ 跳跃", "x": 1168, "y": 356, "w": 78, "h": 78, "visibility": "game", "passThrough": true, "cornerRadius": 12, "bgColor": "#661E242E", "strokeColor": "#66FFFFFF", "pressedBgColor": "#B338BDF8", "opacity": 0.88 },
    { "id": "sprint", "kind": "special", "action": "sprint", "label": "» 疾跑", "x": 1072, "y": 405, "w": 78, "h": 78, "visibility": "game", "cornerRadius": 12, "bgColor": "#661E242E", "strokeColor": "#66FFFFFF", "pressedBgColor": "#B338BDF8", "opacity": 0.86 },
    { "id": "sneak",  "kind": "key",     "key": 340, "label": "↓ 潜行", "x": 1168, "y": 454, "w": 78, "h": 78, "visibility": "game", "toggle": true, "cornerRadius": 12, "bgColor": "#661E242E", "strokeColor": "#66FFFFFF", "pressedBgColor": "#B3F59E0B", "opacity": 0.88 },
    { "id": "atk",    "kind": "mouse",   "mouseButton": 0, "hold": false, "label": "⚔ 攻击", "x": 1072, "y": 503, "w": 78, "h": 78, "visibility": "game", "passThrough": true, "cornerRadius": 12, "bgColor": "#661E242E", "strokeColor": "#66FFFFFF", "pressedBgColor": "#B3E11D48", "opacity": 0.88 },
    { "id": "use",    "kind": "mouse",   "mouseButton": 1, "hold": false, "label": "✛ 交互", "x": 1168, "y": 552, "w": 78, "h": 78, "visibility": "game", "passThrough": true, "cornerRadius": 12, "bgColor": "#661E242E", "strokeColor": "#66FFFFFF", "pressedBgColor": "#B3059669", "opacity": 0.88 },

    { "id": "hb1", "kind": "key", "key": 49, "label": "1", "x": 398, "y": 660, "w": 54, "h": 54, "visibility": "game", "swipeable": true, "cornerRadius": 4, "bgColor": "#14FFFFFF", "strokeColor": "#26FFFFFF", "pressedBgColor": "#6638BDF8", "textColor": "#45FFFFFF", "opacity": 0.72 },
    { "id": "hb2", "kind": "key", "key": 50, "label": "2", "x": 452, "y": 660, "w": 54, "h": 54, "visibility": "game", "swipeable": true, "cornerRadius": 4, "bgColor": "#14FFFFFF", "strokeColor": "#26FFFFFF", "pressedBgColor": "#6638BDF8", "textColor": "#45FFFFFF", "opacity": 0.72 },
    { "id": "hb3", "kind": "key", "key": 51, "label": "3", "x": 506, "y": 660, "w": 54, "h": 54, "visibility": "game", "swipeable": true, "cornerRadius": 4, "bgColor": "#14FFFFFF", "strokeColor": "#26FFFFFF", "pressedBgColor": "#6638BDF8", "textColor": "#45FFFFFF", "opacity": 0.72 },
    { "id": "hb4", "kind": "key", "key": 52, "label": "4", "x": 560, "y": 660, "w": 54, "h": 54, "visibility": "game", "swipeable": true, "cornerRadius": 4, "bgColor": "#14FFFFFF", "strokeColor": "#26FFFFFF", "pressedBgColor": "#6638BDF8", "textColor": "#45FFFFFF", "opacity": 0.72 },
    { "id": "hb5", "kind": "key", "key": 53, "label": "5", "x": 614, "y": 660, "w": 54, "h": 54, "visibility": "game", "swipeable": true, "cornerRadius": 4, "bgColor": "#14FFFFFF", "strokeColor": "#26FFFFFF", "pressedBgColor": "#6638BDF8", "textColor": "#45FFFFFF", "opacity": 0.72 },
    { "id": "hb6", "kind": "key", "key": 54, "label": "6", "x": 668, "y": 660, "w": 54, "h": 54, "visibility": "game", "swipeable": true, "cornerRadius": 4, "bgColor": "#14FFFFFF", "strokeColor": "#26FFFFFF", "pressedBgColor": "#6638BDF8", "textColor": "#45FFFFFF", "opacity": 0.72 },
    { "id": "hb7", "kind": "key", "key": 55, "label": "7", "x": 722, "y": 660, "w": 54, "h": 54, "visibility": "game", "swipeable": true, "cornerRadius": 4, "bgColor": "#14FFFFFF", "strokeColor": "#26FFFFFF", "pressedBgColor": "#6638BDF8", "textColor": "#45FFFFFF", "opacity": 0.72 },
    { "id": "hb8", "kind": "key", "key": 56, "label": "8", "x": 776, "y": 660, "w": 54, "h": 54, "visibility": "game", "swipeable": true, "cornerRadius": 4, "bgColor": "#14FFFFFF", "strokeColor": "#26FFFFFF", "pressedBgColor": "#6638BDF8", "textColor": "#45FFFFFF", "opacity": 0.72 },
    { "id": "hb9", "kind": "key", "key": 57, "label": "9", "x": 830, "y": 660, "w": 54, "h": 54, "visibility": "game", "swipeable": true, "cornerRadius": 4, "bgColor": "#14FFFFFF", "strokeColor": "#26FFFFFF", "pressedBgColor": "#6638BDF8", "textColor": "#45FFFFFF", "opacity": 0.72 },
    { "id": "bag", "kind": "key", "key": 69, "label": "•••", "x": 890, "y": 660, "w": 54, "h": 54, "visibility": "game", "cornerRadius": 8, "bgColor": "#661E242E", "strokeColor": "#66FFFFFF", "opacity": 0.88 }
  ]
}"##;

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_default() -> ControlLayout {
        serde_json::from_str(DEFAULT_LAYOUT).unwrap()
    }

    #[test]
    fn default_layout_valid() {
        let l = parse_default();
        validate(&l).unwrap();
        assert_eq!(l.buttons.len(), 36);
        assert_eq!(l.layers.len(), 1);
        assert_eq!(l.layers[0].id, "tools");
        assert!(!l.layers[0].default_visible);
        let stick = l.buttons.iter().find(|b| b.id == "stick").unwrap();
        assert_eq!(stick.kind, "joystick");
        assert!(stick.w >= 160 && stick.h >= 160);
        assert!(!l.buttons.iter().any(|b| b.id == "w"));
        // Bedrock New Touch core right-hand cluster
        let atk = l.buttons.iter().find(|b| b.id == "atk").unwrap();
        assert_eq!(atk.mouse_button, Some(0));
        assert_eq!(atk.pass_through, Some(true));
        let use_btn = l.buttons.iter().find(|b| b.id == "use").unwrap();
        assert_eq!(use_btn.mouse_button, Some(1));
        assert_eq!(use_btn.pass_through, Some(true));
        let jump = l.buttons.iter().find(|b| b.id == "jump").unwrap();
        assert_eq!(jump.key, Some(32));
        assert_eq!(jump.pass_through, Some(true));
        assert!(l
            .buttons
            .iter()
            .any(|b| b.kind == "scroll" && b.scroll_delta == Some(1.0)));
        assert!(l
            .buttons
            .iter()
            .any(|b| b.kind == "scroll" && b.scroll_delta == Some(-1.0)));
        assert!(l
            .buttons
            .iter()
            .any(|b| b.kind == "special" && b.action.as_deref() == Some("mouse_toggle")));
    }

    #[test]
    fn advanced_buttons_validate() {
        let mut l = parse_default();
        l.id = "adv".into();
        l.buttons.push(ControlButton {
            id: "combo".into(),
            kind: "key".into(),
            keys: Some(vec![341, 81]),
            label: "整组丢".into(),
            x: 100,
            y: 100,
            w: 64,
            h: 48,
            visibility: "game".into(),
            pass_through: Some(true),
            ..Default::default()
        });
        l.buttons.push(ControlButton {
            id: "cmd".into(),
            kind: "special".into(),
            action: Some("send_text".into()),
            text: Some("/gamemode creative".into()),
            send_enter: Some(true),
            label: "创造".into(),
            x: 200,
            y: 100,
            w: 64,
            h: 48,
            visibility: "game".into(),
            ..Default::default()
        });
        l.buttons.push(ControlButton {
            id: "drw".into(),
            kind: "drawer".into(),
            target_layer: Some("extra".into()),
            label: "更多".into(),
            x: 300,
            y: 100,
            w: 64,
            h: 48,
            visibility: "both".into(),
            ..Default::default()
        });
        validate(&l).unwrap();
    }

    #[test]
    fn joystick_validation() {
        let mut l = parse_default();
        l.id = "joy".into();
        {
            let stick = l.buttons.iter_mut().find(|b| b.id == "stick").unwrap();
            stick.w = 56;
            stick.h = 50;
        }
        assert!(validate(&l).is_err());
        {
            let stick = l.buttons.iter_mut().find(|b| b.id == "stick").unwrap();
            stick.w = 160;
            stick.h = 160;
            stick.kind = "alien".into();
        }
        assert!(validate(&l).is_err());
    }

    #[test]
    fn reject_bad_layouts() {
        let mut l = parse_default();
        l.id = "classic".to_string();
        assert!(validate(&l).is_err());
        l.id = "x".into();
        l.buttons[0].kind = "alien".into();
        assert!(validate(&l).is_err());
        l.buttons[0].kind = "key".into();
        l.buttons[0].key = Some(0);
        assert!(validate(&l).is_err());
        l.buttons[0].key = Some(256);
        let dup_id = l.buttons[0].id.clone();
        l.buttons[1].id = dup_id;
        assert!(validate(&l).is_err());
    }
}
