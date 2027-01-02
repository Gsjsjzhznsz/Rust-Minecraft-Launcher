//! 跨平台图形与渲染后端设置模块（Android & iOS 共享，纯 Rust 实现）。
//!
//! 统一管理：
//! - 渲染分辨率缩放（0.25..=1.0）
//! - MobileGL 渲染后端选择（`vulkan` DirectVulkan / `gles` / `opengl40`）
//! - 垂直同步、帧率上限与 iOS 2x Retina 开关
//!
//! 旧版 MobileGL / MobileGlues / Zink 独立 FSR 1.0 配置已移除；超分与帧生成统一由
//! `quartz_core::settings::effective_upscale()`（Apple MetalFX / 非 Apple FSR 3.1）输出。

use quartz_core::paths;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GraphicsSettings {
    /// 渲染分辨率缩放（0.25..=1.0，默认 1.0）
    pub resolution_scale: f32,
    /// MobileGL 后端：vulkan（DirectVulkan 零回读，Android & iOS 通用）| gles | opengl40
    pub mobilegl_backend: String,
    /// MC 26.2+ 渲染后端：auto（随所选渲染器自动匹配）| opengl（GL）| vulkan（VK）
    pub mc26_graphics_backend: String,
    /// 垂直同步
    pub vsync: bool,
    /// 最大帧率（0 = 不限制，或 30..=240）
    pub max_fps: u32,
    /// iOS 原生 2x Retina 像素渲染（Android 上自动忽略）
    pub native_retina: bool,
}

impl Default for GraphicsSettings {
    fn default() -> Self {
        Self {
            resolution_scale: 1.0,
            mobilegl_backend: "vulkan".into(),
            mc26_graphics_backend: "auto".into(),
            vsync: true,
            max_fps: 0,
            native_retina: true,
        }
    }
}

fn settings_path() -> PathBuf {
    paths::config_dir().join("quartz-graphics-settings.json")
}

pub fn load() -> GraphicsSettings {
    std::fs::read_to_string(settings_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn save(cfg: &GraphicsSettings) -> Result<(), String> {
    let p = settings_path();
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    std::fs::write(&p, text).map_err(|e| e.to_string())
}

pub fn normalize_mobilegl_backend(s: &str) -> &'static str {
    match s.trim().to_ascii_lowercase().as_str() {
        "gles" | "directgles" => "gles",
        "opengl40" | "gl40" | "mithril" => "opengl40",
        _ => "vulkan",
    }
}

pub fn normalize_mc26_graphics_backend(s: &str) -> &'static str {
    match s.trim().to_ascii_lowercase().as_str() {
        "opengl" | "gl" => "opengl",
        "vulkan" | "vk" => "vulkan",
        _ => "auto",
    }
}

/// 解析 MC 26.2+ 实际应写入 `options.txt` 的 `preferredGraphicsBackend`（`"opengl"` 或 `"vulkan"`）。
/// 当用户选择 `"auto"` 时，仅原生 Vulkan 渲染器（如 `ios-moltenvk`）走 `"vulkan"`；
/// MobileGL / MobileGlues / Zink / GL4ES 等 GL 转译渲染器自动走 `"opengl"`，避免被原生 Vulkan 绕过。
pub fn resolve_mc26_graphics_backend(cfg: &GraphicsSettings, effective_renderer: &str) -> &'static str {
    match normalize_mc26_graphics_backend(&cfg.mc26_graphics_backend) {
        "opengl" => "opengl",
        "vulkan" => "vulkan",
        _ => {
            let r = effective_renderer.trim().to_ascii_lowercase();
            if r == "ios-moltenvk" || r == "turnip" || r == "vulkan" {
                "vulkan"
            } else {
                "opengl"
            }
        }
    }
}

pub fn get() -> Value {
    let cfg = load();
    let mut v = serde_json::to_value(&cfg).unwrap_or_else(|_| json!({}));
    if let Some(obj) = v.as_object_mut() {
        obj.insert(
            "supportedMobileglBackends".into(),
            json!(["vulkan", "gles", "opengl40"]),
        );
        obj.insert(
            "supportedMc26GraphicsBackends".into(),
            json!(["auto", "opengl", "vulkan"]),
        );
    }
    v
}

pub fn update(args: &Value) -> Result<Value, String> {
    let mut cfg = load();
    if let Some(f) = args.get("resolutionScale").and_then(Value::as_f64) {
        cfg.resolution_scale = (f as f32).clamp(0.25, 1.0);
    }
    if let Some(s) = args.get("mobileglBackend").and_then(Value::as_str) {
        cfg.mobilegl_backend = normalize_mobilegl_backend(s).into();
    }
    if let Some(s) = args.get("mc26GraphicsBackend").and_then(Value::as_str) {
        cfg.mc26_graphics_backend = normalize_mc26_graphics_backend(s).into();
    }
    if let Some(b) = args.get("vsync").and_then(Value::as_bool) {
        cfg.vsync = b;
    }
    if let Some(n) = args.get("maxFps").and_then(Value::as_u64) {
        cfg.max_fps = if n == 0 { 0 } else { (n as u32).clamp(30, 240) };
    }
    if let Some(b) = args.get("nativeRetina").and_then(Value::as_bool) {
        cfg.native_retina = b;
    }
    save(&cfg)?;
    Ok(get())
}

/// 为 Android / iOS 统一生成分辨率缩放 + MobileGL 后端 + MetalFX/FSR 3.1 环境变量。
pub fn build_graphics_launch_env(
    cfg: &GraphicsSettings,
    resolved_renderer: &str,
) -> Vec<(String, String)> {
    let mut env = Vec::new();
    let res_scale = cfg.resolution_scale.clamp(0.25, 1.0);
    env.push(("QUARTZ_RESOLUTION_SCALE".into(), format!("{res_scale:.2}")));

    // MobileGL / MobileGlues 仅保留后端选择变量（已移除旧版 MG_FSR_*）
    let mg_backend = match normalize_mobilegl_backend(&cfg.mobilegl_backend) {
        "gles" => "DirectGLES",
        "opengl40" => "OpenGL40",
        _ => "DirectVulkan",
    };
    if resolved_renderer.contains("mobilegl") {
        env.push(("MOBILEGL_BACKEND_TYPE".into(), mg_backend.into()));
    }

    // 统一注入跨平台 MetalFX / FSR 3.1 超分与帧生成环境变量
    env.extend(quartz_core::settings::effective_upscale().to_env_vars(std::env::consts::OS).into_iter().map(|(k, v)| (k.to_string(), v)));

    env.push((
        "QUARTZ_VSYNC".into(),
        if cfg.vsync { "1" } else { "0" }.into(),
    ));
    if cfg.max_fps > 0 {
        env.push(("QUARTZ_MAX_FPS".into(), cfg.max_fps.to_string()));
    }

    env
}
