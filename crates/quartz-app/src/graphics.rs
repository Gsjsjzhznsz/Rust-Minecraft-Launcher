//! 跨平台图形增强与超分模块（Android & iOS 共享，纯 Rust 实现）。
//!
//! 统一管理：
//! - AMD FSR 1.0 空间超分（5 档预设：`off` / `ultra_quality` / `quality` / `balanced` / `performance`）
//! - RCAS 自适应对比度锐化（0..=6）
//! - 渲染分辨率缩放（0.25..=1.0）
//! - MobileGL 渲染后端选择（`vulkan` DirectVulkan / `gles` / `opengl40`）
//! - 垂直同步、帧率上限与 iOS 2x Retina 开关
//!
//! Android（MobileGL / MobileGlues / Zink）与 iOS（MobileGL-MoltenVK / Zink）共用同一套配置
//! 与环境变量注入协议，启动管线 `launch.prepare` 自动调用 [`build_graphics_launch_env`]。

use quartz_core::paths;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GraphicsSettings {
    /// FSR 1.0 超分预设：off | ultra_quality | quality | balanced | performance
    pub fsr_preset: String,
    /// FSR RCAS 锐化强度（0..=6，0 = 关闭，默认 2）
    pub fsr_rcas: u8,
    /// 渲染分辨率缩放（0.25..=1.0，默认 1.0）
    pub resolution_scale: f32,
    /// MobileGL 后端：vulkan（DirectVulkan 零回读，Android & iOS 通用）| gles | opengl40
    pub mobilegl_backend: String,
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
            fsr_preset: "off".into(),
            fsr_rcas: 2,
            resolution_scale: 1.0,
            mobilegl_backend: "vulkan".into(),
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

pub fn normalize_fsr_preset(s: &str) -> &'static str {
    match s.trim().to_ascii_lowercase().as_str() {
        "ultra_quality" | "ultra" => "ultra_quality",
        "quality" => "quality",
        "balanced" => "balanced",
        "performance" => "performance",
        _ => "off",
    }
}

pub fn normalize_mobilegl_backend(s: &str) -> &'static str {
    match s.trim().to_ascii_lowercase().as_str() {
        "gles" | "directgles" => "gles",
        "opengl40" | "gl40" | "mithril" => "opengl40",
        _ => "vulkan",
    }
}

/// AMD FSR 1.0 标准缩放比例表（Android 与 iOS 严格一致）。
pub fn fsr_scale_for(preset: &str) -> f32 {
    match normalize_fsr_preset(preset) {
        "ultra_quality" => 0.77,
        "quality" => 0.67,
        "balanced" => 0.59,
        "performance" => 0.50,
        _ => 1.0,
    }
}

/// 将 RCAS 档位（0..=6）映射为着色器锐化系数（0.0..=1.0）。
pub fn rcas_sharpness(level: u8) -> f32 {
    (level.min(6) as f32 / 6.0 * 100.0).round() / 100.0
}

pub fn get() -> Value {
    let cfg = load();
    let mut v = serde_json::to_value(&cfg).unwrap_or_else(|_| json!({}));
    if let Some(obj) = v.as_object_mut() {
        obj.insert("fsrScale".into(), json!(fsr_scale_for(&cfg.fsr_preset)));
        obj.insert("rcasSharpness".into(), json!(rcas_sharpness(cfg.fsr_rcas)));
        obj.insert("fsrSupportedPlatforms".into(), json!(["android", "ios"]));
        obj.insert(
            "supportedFsrPresets".into(),
            json!(["off", "ultra_quality", "quality", "balanced", "performance"]),
        );
        obj.insert(
            "supportedMobileglBackends".into(),
            json!(["vulkan", "gles", "opengl40"]),
        );
    }
    v
}

pub fn update(args: &Value) -> Result<Value, String> {
    let mut cfg = load();
    if let Some(s) = args.get("fsrPreset").and_then(Value::as_str) {
        cfg.fsr_preset = normalize_fsr_preset(s).into();
    }
    if let Some(n) = args.get("fsrRcas").and_then(Value::as_u64) {
        cfg.fsr_rcas = (n as u8).min(6);
    }
    if let Some(f) = args.get("resolutionScale").and_then(Value::as_f64) {
        cfg.resolution_scale = (f as f32).clamp(0.25, 1.0);
    }
    if let Some(s) = args.get("mobileglBackend").and_then(Value::as_str) {
        cfg.mobilegl_backend = normalize_mobilegl_backend(s).into();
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

/// 为 Android / iOS 统一生成 FSR 1.0 + RCAS + 分辨率缩放 + MobileGL 后端环境变量。
pub fn build_graphics_launch_env(
    cfg: &GraphicsSettings,
    resolved_renderer: &str,
) -> Vec<(String, String)> {
    let mut env = Vec::new();
    let preset = normalize_fsr_preset(&cfg.fsr_preset);
    let fsr_on = preset != "off";
    let fsr_scale = fsr_scale_for(preset);
    let res_scale = cfg.resolution_scale.clamp(0.25, 1.0);
    let effective_scale = if fsr_on {
        (res_scale * fsr_scale).clamp(0.25, 1.0)
    } else {
        res_scale
    };

    // 统一 Quartz FSR 1.0 + RCAS 协议（Android 与 iOS 渲染桥共用）
    env.push((
        "QUARTZ_FSR_ENABLED".into(),
        if fsr_on { "1" } else { "0" }.into(),
    ));
    env.push(("QUARTZ_FSR_PRESET".into(), preset.into()));
    env.push(("QUARTZ_FSR_SCALE".into(), format!("{fsr_scale:.2}")));
    env.push(("QUARTZ_FSR_RCAS".into(), cfg.fsr_rcas.min(6).to_string()));
    env.push((
        "QUARTZ_FSR_SHARPNESS".into(),
        format!("{:.2}", rcas_sharpness(cfg.fsr_rcas)),
    ));
    env.push((
        "QUARTZ_RESOLUTION_SCALE".into(),
        format!("{effective_scale:.2}"),
    ));

    // MobileGL / MobileGlues 兼容变量（Android mobilegl/mobileglues 与 iOS ios-mobilegl-moltenvk 均支持）
    let mg_backend = match normalize_mobilegl_backend(&cfg.mobilegl_backend) {
        "gles" => "DirectGLES",
        "opengl40" => "OpenGL40",
        _ => "DirectVulkan",
    };
    if resolved_renderer.contains("mobilegl") {
        env.push(("MOBILEGL_BACKEND_TYPE".into(), mg_backend.into()));
        env.push(("MG_FSR_ENABLE".into(), if fsr_on { "1" } else { "0" }.into()));
        env.push((
            "MG_FSR_SHARPNESS".into(),
            format!("{:.2}", rcas_sharpness(cfg.fsr_rcas)),
        ));
    }

    env.push((
        "QUARTZ_VSYNC".into(),
        if cfg.vsync { "1" } else { "0" }.into(),
    ));
    if cfg.max_fps > 0 {
        env.push(("QUARTZ_MAX_FPS".into(), cfg.max_fps.to_string()));
    }

    env
}
