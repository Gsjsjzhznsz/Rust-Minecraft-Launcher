//! 控件布局库（v0.2.41，用户裁定「参考 FCL 和 ZL2 升级控件系统」）。
//!
//! 布局 JSON 三级契约（对齐 ZL2 LayerController 精神、按 Quartz 体积精简）：
//! - 布局 `{ id, name, canvas:[w,h], buttons:[...] }`
//! - 按钮 kind：`key`（GLFW 键）/ `mouse`（鼠标键 0/1/2，hold=按住锁定）/
//!   `scroll`（滚轮 delta ±1）/ `special`（action: ime/sensitivity/sprint/pick）/
//!   `joystick`（v0.2.42 摇杆：拖拽方向→W/A/S/D 键合成，FCL 同款；w/h 为底盘尺寸）
//! - 坐标以 `canvas`（默认 1280x720 逻辑画布）为参照，Android 端按实际
//!   内容区尺寸等比缩放 —— 跨机型所见即所得。
//!
//! 存储：`game_root()/controls/<id>.json` + `active.json`（`{"id":...}` 指针）。
//! 特殊 id `"classic"` = Android 端内置流式布局（GameControls.kt 硬编码等价物），
//! 不可编辑不可删除，作为一切解析失败时的兜底。
//!
//! 纯逻辑零平台依赖；校验失败一律 Err（不静默修复，编辑器即时报错）。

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

fn active_path() -> PathBuf {
    layouts_dir().join("active.json")
}

// ---------------------------------------------------------------------------
// 模型（camelCase 与前端/Android org.json 契约）
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ControlButton {
    pub id: String,
    /// key | mouse | scroll | special
    pub kind: String,
    /// key：GLFW 键码（32..=348，GlfwKeys 映射域）。
    pub key: Option<u16>,
    /// mouse：鼠标键 0=左 1=右 2=中。
    pub mouse_button: Option<u8>,
    /// mouse：true=按下锁定（再按释放），false/None=按下持续、抬起释放。
    pub hold: Option<bool>,
    /// scroll：±1（MC 滚轮 dy<0 为下一切换）。
    pub scroll_delta: Option<f64>,
    /// special：ime | sensitivity | sprint | pick。
    pub action: Option<String>,
    pub label: String,
    /// 画布坐标（dp，参照 canvas）。
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// menu | game | both：菜单模式（未 grab）/ 游戏内（grab）可见性。
    pub visibility: String,
    /// 透明度 0.3-1.0（可选，缺省 1.0）。
    pub opacity: Option<f32>,
    /// key：双击疾跑（W 键专用，300ms 内二次按下→Ctrl 按住）。
    pub double_tap_sprint: Option<bool>,
}

impl Default for ControlButton {
    fn default() -> Self {
        Self {
            id: String::new(),
            kind: "key".into(),
            key: None,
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
    pub buttons: Vec<ControlButton>,
}

impl Default for ControlLayout {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: "未命名布局".into(),
            canvas: [1280, 720],
            buttons: Vec::new(),
        }
    }
}

// ---------------------------------------------------------------------------
// 校验（硬失败，编辑器即时报错）
// ---------------------------------------------------------------------------

const GLFW_KEY_MIN: u16 = 32;
const GLFW_KEY_MAX: u16 = 348;
const SPECIAL_ACTIONS: &[&str] = &["ime", "sensitivity", "sprint", "pick"];
const VISIBILITIES: &[&str] = &["menu", "game", "both"];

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
        if b.w < 24 || b.h < 24 {
            return Err(format!("按钮 {} 尺寸过小（至少 24x24）", b.id));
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
            "key" => match b.key {
                Some(k) if (GLFW_KEY_MIN..=GLFW_KEY_MAX).contains(&k) => {}
                _ => return Err(format!("按钮 {} 缺少合法 GLFW 键码（32-348）", b.id)),
            },
            "mouse" => match b.mouse_button {
                Some(0 | 1 | 2) => {}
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
                Some(a) if SPECIAL_ACTIONS.contains(&a) => {}
                _ => {
                    return Err(format!(
                        "按钮 {} special action 需为 {}",
                        b.id,
                        SPECIAL_ACTIONS.join("/")
                    ))
                }
            },
            // v0.2.42 摇杆：无额外参数（w/h = 底盘尺寸，≥96 保可拖拽手感）。
            "joystick" => {
                if b.w < 96 || b.h < 96 {
                    return Err(format!("摇杆 {} 尺寸过小（≥96）", b.id));
                }
            }
            other => return Err(format!("按钮 {} kind 非法：{}", b.id, other)),
        }
        if let Some(o) = b.opacity {
            if !(0.3..=1.0).contains(&o) {
                return Err(format!("按钮 {} opacity 需在 0.3-1.0", b.id));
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

const DEFAULT_LAYOUT: &str = r#"{
  "id": "default",
  "name": "默认布局（摇杆版）",
  "canvas": [1280, 720],
  "buttons": [
    { "id": "esc",   "kind": "key", "key": 256, "label": "Esc",    "x": 1226, "y": 10,  "w": 46, "h": 40, "visibility": "both" },
    { "id": "bag",   "kind": "key", "key": 69,  "label": "背包",   "x": 1172, "y": 10,  "w": 46, "h": 40, "visibility": "both" },
    { "id": "chat",  "kind": "key", "key": 84,  "label": "聊天",   "x": 1118, "y": 10,  "w": 46, "h": 40, "visibility": "both" },
    { "id": "ime",   "kind": "special", "action": "ime", "label": "键盘",   "x": 1064, "y": 10,  "w": 46, "h": 40, "visibility": "both" },
    { "id": "sens",  "kind": "special", "action": "sensitivity", "label": "灵敏度", "x": 1010, "y": 10,  "w": 46, "h": 40, "visibility": "both" },
    { "id": "sprint","kind": "special", "action": "sprint", "label": "疾跑",  "x": 8,    "y": 10,  "w": 46, "h": 40, "visibility": "both" },
    { "id": "debug", "kind": "key", "key": 290, "label": "调试",   "x": 8,    "y": 56,  "w": 46, "h": 40, "visibility": "both" },
    { "id": "persp", "kind": "key", "key": 293, "label": "视角",   "x": 8,    "y": 102, "w": 46, "h": 40, "visibility": "both" },
    { "id": "pick",  "kind": "special", "action": "pick", "label": "取方",  "x": 8,    "y": 148, "w": 46, "h": 40, "visibility": "both" },
    { "id": "stick", "kind": "joystick", "label": "摇杆", "x": 8,  "y": 540, "w": 128, "h": 128, "visibility": "game" },
    { "id": "jump",  "kind": "key", "key": 32,  "label": "跳跃",   "x": 1096, "y": 516, "w": 96, "h": 50, "visibility": "game" },
    { "id": "sneak", "kind": "key", "key": 340, "label": "潜行",   "x": 1096, "y": 572, "w": 96, "h": 50, "visibility": "game" },
    { "id": "drop",  "kind": "key", "key": 81,  "label": "丢弃",   "x": 1096, "y": 628, "w": 46, "h": 40, "visibility": "game" },
    { "id": "offh",  "kind": "key", "key": 70,  "label": "副手",   "x": 1150, "y": 628, "w": 46, "h": 40, "visibility": "game" },
    { "id": "atk",   "kind": "mouse", "mouseButton": 0, "hold": true, "label": "攻击开", "x": 1096, "y": 672, "w": 96, "h": 40, "visibility": "game" },
    { "id": "whu",   "kind": "scroll", "scrollDelta": 1,  "label": "▲", "x": 369, "y": 660, "w": 46, "h": 40, "visibility": "game" },
    { "id": "h1",    "kind": "key", "key": 49,  "label": "1", "x": 421, "y": 660, "w": 46, "h": 40, "visibility": "game" },
    { "id": "h2",    "kind": "key", "key": 50,  "label": "2", "x": 471, "y": 660, "w": 46, "h": 40, "visibility": "game" },
    { "id": "h3",    "kind": "key", "key": 51,  "label": "3", "x": 521, "y": 660, "w": 46, "h": 40, "visibility": "game" },
    { "id": "h4",    "kind": "key", "key": 52,  "label": "4", "x": 571, "y": 660, "w": 46, "h": 40, "visibility": "game" },
    { "id": "h5",    "kind": "key", "key": 53,  "label": "5", "x": 621, "y": 660, "w": 46, "h": 40, "visibility": "game" },
    { "id": "h6",    "kind": "key", "key": 54,  "label": "6", "x": 671, "y": 660, "w": 46, "h": 40, "visibility": "game" },
    { "id": "h7",    "kind": "key", "key": 55,  "label": "7", "x": 721, "y": 660, "w": 46, "h": 40, "visibility": "game" },
    { "id": "h8",    "kind": "key", "key": 56,  "label": "8", "x": 771, "y": 660, "w": 46, "h": 40, "visibility": "game" },
    { "id": "h9",    "kind": "key", "key": 57,  "label": "9", "x": 821, "y": 660, "w": 46, "h": 40, "visibility": "game" },
    { "id": "whd",   "kind": "scroll", "scrollDelta": -1, "label": "▼", "x": 871, "y": 660, "w": 46, "h": 40, "visibility": "game" }
  ]
}"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_default() -> ControlLayout {
        let l: ControlLayout = serde_json::from_str(DEFAULT_LAYOUT).unwrap();
        l
    }

    #[test]
    fn default_layout_valid() {
        let l = parse_default();
        validate(&l).unwrap();
        assert_eq!(l.buttons.len(), 26);
        // v0.2.42：默认移动 = 摇杆（用户裁定「默认控件 wasd 改成摇杆」）
        let stick = l.buttons.iter().find(|b| b.id == "stick").unwrap();
        assert_eq!(stick.kind, "joystick");
        assert!(stick.w >= 96 && stick.h >= 96);
        assert!(!l.buttons.iter().any(|b| b.id == "w"));
        // 滚轮一对
        assert!(l
            .buttons
            .iter()
            .any(|b| b.kind == "scroll" && b.scroll_delta == Some(1.0)));
        assert!(l
            .buttons
            .iter()
            .any(|b| b.kind == "scroll" && b.scroll_delta == Some(-1.0)));
    }

    #[test]
    fn joystick_validation() {
        let mut l = parse_default();
        l.id = "joy".into();
        // 摇杆尺寸不足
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
        // 重复 id
        l.buttons[0].key = Some(256);
        l.buttons[1].id = l.buttons[0].id.clone();
        assert!(validate(&l).is_err());
    }

    #[test]
    fn roundtrip_json() {
        let l = parse_default();
        let json = serde_json::to_string(&l).unwrap();
        let back: ControlLayout = serde_json::from_str(&json).unwrap();
        assert_eq!(back.buttons.len(), l.buttons.len());
        assert_eq!(back.buttons[0].label, l.buttons[0].label);
        // mouse hold 字段 camelCase 往返
        let atk = back.buttons.iter().find(|b| b.id == "atk").unwrap();
        assert_eq!(atk.mouse_button, Some(0));
        assert_eq!(atk.hold, Some(true));
        // v0.2.42：joystick 字段 camelCase 往返；v0.2.43 默认底盘 160→128
        //（用户实测「摇杆太大」，与 Kotlin 经典模式 128dp / 编辑器默认一致）
        let stick = back.buttons.iter().find(|b| b.id == "stick").unwrap();
        assert_eq!(stick.kind, "joystick");
        assert_eq!(stick.w, 128);
    }
}
