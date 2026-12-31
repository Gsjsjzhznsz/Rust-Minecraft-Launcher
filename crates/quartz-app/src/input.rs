//! 跨平台外设键鼠与手柄输入支持模块（纯 Rust 实现，iOS `GCKeyboard`/`GCMouse` & Android `KeyEvent` 共用）。
//!
//! 核心能力：
//! - 统一键鼠/指针捕获/自动隐藏触控按钮/滚轮速度/侧键/手柄设置持久化；
//! - 纯 Rust **USB HID Usage ID（iOS `GCKeyboard`）→ GLFW 键码** 完整映射表；
//! - 纯 Rust **Android `KeyEvent.KEYCODE_*` → GLFW 键码** 完整映射表；
//! 避免 iOS（Swift）与 Android（Kotlin）各自维护一套容易漂移的键位转换表。

use quartz_core::paths;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct InputSettings {
    /// 启用实体键盘与鼠标支持
    pub keyboard_mouse_enabled: bool,
    /// 检测到外接键鼠输入时自动隐藏虚拟触控按键
    pub auto_hide_touch_controls: bool,
    /// 启用原生指针捕获（360° 无边界鼠标视角）
    pub pointer_capture: bool,
    /// 鼠标灵敏度倍率（0.1..=5.0）
    pub mouse_sensitivity: f32,
    /// 滚轮切换快捷栏速度倍率（0.2..=4.0）
    pub scroll_speed: f32,
    /// 反转鼠标滚轮方向
    pub invert_scroll: bool,
    /// iOS/macOS 上将 Command 键映射为 Left Ctrl（方便疾跑/复制）
    pub swap_cmd_ctrl: bool,
    /// 启用鼠标侧键（Mouse4 / Mouse5）
    pub enable_side_buttons: bool,
    /// 启用蓝牙/有线游戏手柄支持（Xbox / PlayStation / MFi）
    pub gamepad_enabled: bool,
    /// SDL3 键鼠/手柄直通模式（绕过启动器外设拦截与虚拟光标，直接交由 SDL3 游戏与模组处理）
    pub sdl_direct_input: bool,
}

impl Default for InputSettings {
    fn default() -> Self {
        Self {
            keyboard_mouse_enabled: true,
            auto_hide_touch_controls: true,
            pointer_capture: true,
            mouse_sensitivity: 1.0,
            scroll_speed: 1.0,
            invert_scroll: false,
            swap_cmd_ctrl: cfg!(any(target_os = "ios", target_os = "macos")),
            enable_side_buttons: true,
            gamepad_enabled: true,
            sdl_direct_input: false,
        }
    }
}

fn settings_path() -> PathBuf {
    paths::config_dir().join("quartz-input-settings.json")
}

pub fn load() -> InputSettings {
    std::fs::read_to_string(settings_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn save(cfg: &InputSettings) -> Result<(), String> {
    let p = settings_path();
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    std::fs::write(&p, text).map_err(|e| e.to_string())
}

pub fn get() -> Value {
    serde_json::to_value(load()).unwrap_or_else(|_| json!({}))
}

pub fn update(args: &Value) -> Result<Value, String> {
    let mut cfg = load();
    if let Some(b) = args.get("keyboardMouseEnabled").and_then(Value::as_bool) {
        cfg.keyboard_mouse_enabled = b;
    }
    if let Some(b) = args.get("autoHideTouchControls").and_then(Value::as_bool) {
        cfg.auto_hide_touch_controls = b;
    }
    if let Some(b) = args.get("pointerCapture").and_then(Value::as_bool) {
        cfg.pointer_capture = b;
    }
    if let Some(f) = args.get("mouseSensitivity").and_then(Value::as_f64) {
        cfg.mouse_sensitivity = (f as f32).clamp(0.1, 5.0);
    }
    if let Some(f) = args.get("scrollSpeed").and_then(Value::as_f64) {
        cfg.scroll_speed = (f as f32).clamp(0.2, 4.0);
    }
    if let Some(b) = args.get("invertScroll").and_then(Value::as_bool) {
        cfg.invert_scroll = b;
    }
    if let Some(b) = args.get("swapCmdCtrl").and_then(Value::as_bool) {
        cfg.swap_cmd_ctrl = b;
    }
    if let Some(b) = args.get("enableSideButtons").and_then(Value::as_bool) {
        cfg.enable_side_buttons = b;
    }
    if let Some(b) = args.get("gamepadEnabled").and_then(Value::as_bool) {
        cfg.gamepad_enabled = b;
    }
    if let Some(b) = args.get("sdlDirectInput").and_then(Value::as_bool) {
        cfg.sdl_direct_input = b;
    }
    save(&cfg)?;
    Ok(get())
}

/// 将 USB HID Keyboard Usage ID（iOS `GCKeyCode` / Apple HID）映射为标准 GLFW 键码。
pub fn map_hid_usage_to_glfw(usage: u32, swap_cmd_ctrl: bool) -> Option<i32> {
    let code = match usage {
        // A..=Z (0x04..=0x1D) -> GLFW 65..=90
        0x04..=0x1D => 65 + (usage - 0x04) as i32,
        // 1..=9 (0x1E..=0x26) -> GLFW 49..=57
        0x1E..=0x26 => 49 + (usage - 0x1E) as i32,
        // 0
        0x27 => 48,
        // Enter, Escape, Backspace, Tab, Space
        0x28 => 257,
        0x29 => 256,
        0x2A => 259,
        0x2B => 258,
        0x2C => 32,
        // - = [ ] \ ; ' ` , . /
        0x2D => 45,
        0x2E => 61,
        0x2F => 91,
        0x30 => 93,
        0x31 => 92,
        0x33 => 59,
        0x34 => 39,
        0x35 => 96,
        0x36 => 44,
        0x37 => 46,
        0x38 => 47,
        0x39 => 280, // CapsLock
        // F1..=F12 (0x3A..=0x45) -> GLFW 290..=301
        0x3A..=0x45 => 290 + (usage - 0x3A) as i32,
        // Insert, Home, PageUp, Delete, End, PageDown
        0x49 => 260,
        0x4A => 268,
        0x4B => 266,
        0x4C => 261,
        0x4D => 269,
        0x4E => 267,
        // Right, Left, Down, Up
        0x4F => 262,
        0x50 => 263,
        0x51 => 264,
        0x52 => 265,
        // Modifiers: LCtrl, LShift, LAlt, LGui, RCtrl, RShift, RAlt, RGui
        0xE0 => if swap_cmd_ctrl { 343 } else { 341 },
        0xE1 => 340,
        0xE2 => 342,
        0xE3 => if swap_cmd_ctrl { 341 } else { 343 },
        0xE4 => if swap_cmd_ctrl { 347 } else { 345 },
        0xE5 => 344,
        0xE6 => 346,
        0xE7 => if swap_cmd_ctrl { 345 } else { 347 },
        _ => return None,
    };
    Some(code)
}

/// 将 Android `KeyEvent.KEYCODE_*` 映射为标准 GLFW 键码。
pub fn map_android_keycode_to_glfw(keycode: i32) -> Option<i32> {
    let code = match keycode {
        // 0..=9 (KEYCODE_0=7 .. KEYCODE_9=16) -> GLFW 48..=57
        7..=16 => 48 + (keycode - 7),
        // A..=Z (KEYCODE_A=29 .. KEYCODE_Z=54) -> GLFW 65..=90
        29..=54 => 65 + (keycode - 29),
        // F1..=F12 (KEYCODE_F1=131 .. KEYCODE_F12=142) -> GLFW 290..=301
        131..=142 => 290 + (keycode - 131),
        // Arrows
        19 => 265, // DPAD_UP
        20 => 264, // DPAD_DOWN
        21 => 263, // DPAD_LEFT
        22 => 262, // DPAD_RIGHT
        // Common keys
        55 => 44,  // COMMA
        56 => 46,  // PERIOD
        57 => 342, // ALT_LEFT
        58 => 346, // ALT_RIGHT
        59 => 340, // SHIFT_LEFT
        60 => 344, // SHIFT_RIGHT
        61 => 258, // TAB
        62 => 32,  // SPACE
        66 => 257, // ENTER
        67 => 259, // DEL (Backspace)
        68 => 96,  // GRAVE
        69 => 45,  // MINUS
        70 => 61,  // EQUALS
        71 => 91,  // LEFT_BRACKET
        72 => 93,  // RIGHT_BRACKET
        73 => 92,  // BACKSLASH
        74 => 59,  // SEMICOLON
        75 => 39,  // APOSTROPHE
        76 => 47,  // SLASH
        111 => 256, // ESCAPE
        112 => 261, // FORWARD_DEL
        113 => 341, // CTRL_LEFT
        114 => 345, // CTRL_RIGHT
        115 => 280, // CAPS_LOCK
        122 => 268, // MOVE_HOME
        123 => 269, // MOVE_END
        124 => 260, // INSERT
        92 => 266,  // PAGE_UP
        93 => 267,  // PAGE_DOWN
        _ => return None,
    };
    Some(code)
}
