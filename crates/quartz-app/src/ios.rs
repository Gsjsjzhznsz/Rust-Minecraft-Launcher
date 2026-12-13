//! iOS 深度适配模块（参考 `Prisma-Minecraft-iOS-Launcher2` 实机验证方案，纯 Rust 实现）。
//!
//! 覆盖的核心 iOS 专属能力：
//! 1. **多 JIT 开启工具分发（7 选 1）+ iOS 26+ UniversalJIT26 控制**：
//!    支持 `auto` / `stikdebug` / `stikjit` / `sidestore` / `stosdebug` / `jitstreamer` /
//!    `trollstore` / `manual`，并支持为不兼容脚本的工具剥离 `UniversalJIT26.js`。
//! 2. **MobileGL 渲染后端与 FSR 1.0 + RCAS 锐化管线**：
//!    `vulkan`（DirectVulkan 默认零回读）/ `gles` / `opengl40`、5 档 FSR 超分预设、
//!    7 档 RCAS 锐化（0..=6）、原生 2x Retina 分辨率开关与 1.17+/26.x 自动渲染器解析。
//! 3. **Jetsam 安全堆顶保护**：
//!    按 `os_proc_available_memory + phys_footprint - 1200MB` 安全堆顶自动钳制 `-Xmx`，
//!    防止 4GB/6GB iPhone 进世界被 Jetsam 强杀。
//! 4. **实机体验修复**：
//!    `options.txt` 去重写 `inactivityFpsLimit:260`（解除 26.x AFK 限帧）、
//!    `SDL_ENABLE_SCREEN_KEYBOARD=1`（游戏内输入框自动弹出软键盘）、
//!    TouchController 静态库 + UDP 12450 回落开关。

use quartz_core::paths;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct IosSettings {
    /// JIT 开启工具：auto | stikdebug | stikjit | sidestore | stosdebug | jitstreamer | trollstore | manual
    pub jit_enabler: String,
    /// iOS 26+ 上是否剥离 UniversalJIT26.js 脚本参数（供不支持脚本的 JIT 工具使用）。
    pub strip_universal_jit26_script: bool,
    /// JIT 等待超时秒数（15..=300，默认 120s，挂起间隙自动剔除）。
    pub jit_timeout_secs: u32,
    /// MobileGL 渲染后端：vulkan（默认 DirectVulkan）| gles | opengl40
    pub mobilegl_backend: String,
    /// FSR 1.0 超分预设：off | ultra_quality | quality | balanced | performance
    pub fsr_preset: String,
    /// FSR RCAS 锐化强度（0..=6，0 = 关闭，默认 2）。
    pub fsr_rcas: u8,
    /// 渲染分辨率缩放（0.25..=1.0，默认 1.0）。
    pub resolution_scale: f32,
    /// 启用原生 2x Retina 像素渲染（修复 1x 钉扎模糊）。
    pub native_retina: bool,
    /// 启动前自动修补 options.txt 解除 26.x AFK/闲置限帧。
    pub unlock_afk_fps: bool,
    /// 启用 SDL_ENABLE_SCREEN_KEYBOARD=1 修复游戏内输入框软键盘弹出。
    pub auto_screen_keyboard: bool,
    /// 启用 Jetsam 安全堆顶钳制，防止内存越界被 iOS 强杀。
    pub jetsam_guard: bool,
    /// TouchController 模组同时开启 UDP 12450 回落通道。
    pub touch_controller_udp_fallback: bool,
}

impl Default for IosSettings {
    fn default() -> Self {
        Self {
            jit_enabler: "auto".into(),
            strip_universal_jit26_script: false,
            jit_timeout_secs: 120,
            mobilegl_backend: "vulkan".into(),
            fsr_preset: "off".into(),
            fsr_rcas: 2,
            resolution_scale: 1.0,
            native_retina: true,
            unlock_afk_fps: true,
            auto_screen_keyboard: true,
            jetsam_guard: true,
            touch_controller_udp_fallback: true,
        }
    }
}

fn ios_settings_path() -> PathBuf {
    paths::config_dir().join("quartz-ios-settings.json")
}

pub fn load() -> IosSettings {
    std::fs::read_to_string(ios_settings_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn save(cfg: &IosSettings) -> Result<(), String> {
    let p = ios_settings_path();
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    std::fs::write(&p, text).map_err(|e| e.to_string())
}

pub fn get() -> Value {
    let cfg = load();
    let mut v = serde_json::to_value(&cfg).unwrap_or_else(|_| json!({}));
    if let Some(obj) = v.as_object_mut() {
        obj.insert("fsrScale".into(), json!(fsr_scale_for(&cfg.fsr_preset)));
        obj.insert(
            "supportedJitEnablers".into(),
            json!([
                "auto",
                "stikdebug",
                "stikjit",
                "sidestore",
                "stosdebug",
                "jitstreamer",
                "trollstore",
                "manual"
            ]),
        );
        obj.insert(
            "supportedMobileglBackends".into(),
            json!(["vulkan", "gles", "opengl40"]),
        );
        obj.insert(
            "supportedFsrPresets".into(),
            json!(["off", "ultra_quality", "quality", "balanced", "performance"]),
        );
    }
    v
}

pub fn update(args: &Value) -> Result<Value, String> {
    let mut cfg = load();
    if let Some(s) = args.get("jitEnabler").and_then(Value::as_str) {
        cfg.jit_enabler = normalize_jit_enabler(s).into();
    }
    if let Some(b) = args
        .get("stripUniversalJit26Script")
        .and_then(Value::as_bool)
    {
        cfg.strip_universal_jit26_script = b;
    }
    if let Some(n) = args.get("jitTimeoutSecs").and_then(Value::as_u64) {
        cfg.jit_timeout_secs = (n as u32).clamp(15, 300);
    }
    if let Some(s) = args.get("mobileglBackend").and_then(Value::as_str) {
        cfg.mobilegl_backend = normalize_mobilegl_backend(s).into();
    }
    if let Some(s) = args.get("fsrPreset").and_then(Value::as_str) {
        cfg.fsr_preset = normalize_fsr_preset(s).into();
    }
    if let Some(n) = args.get("fsrRcas").and_then(Value::as_u64) {
        cfg.fsr_rcas = (n as u8).min(6);
    }
    if let Some(f) = args.get("resolutionScale").and_then(Value::as_f64) {
        cfg.resolution_scale = (f as f32).clamp(0.25, 1.0);
    }
    if let Some(b) = args.get("nativeRetina").and_then(Value::as_bool) {
        cfg.native_retina = b;
    }
    if let Some(b) = args.get("unlockAfkFps").and_then(Value::as_bool) {
        cfg.unlock_afk_fps = b;
    }
    if let Some(b) = args.get("autoScreenKeyboard").and_then(Value::as_bool) {
        cfg.auto_screen_keyboard = b;
    }
    if let Some(b) = args.get("jetsamGuard").and_then(Value::as_bool) {
        cfg.jetsam_guard = b;
    }
    if let Some(b) = args
        .get("touchControllerUdpFallback")
        .and_then(Value::as_bool)
    {
        cfg.touch_controller_udp_fallback = b;
    }
    save(&cfg)?;
    Ok(get())
}

fn normalize_jit_enabler(s: &str) -> &'static str {
    match s.trim().to_ascii_lowercase().as_str() {
        "stikdebug" => "stikdebug",
        "stikjit" => "stikjit",
        "sidestore" => "sidestore",
        "stosdebug" => "stosdebug",
        "jitstreamer" | "jitstreamer-eb" => "jitstreamer",
        "trollstore" | "apple-magnifier" => "trollstore",
        "manual" => "manual",
        _ => "auto",
    }
}

fn normalize_mobilegl_backend(s: &str) -> &'static str {
    match s.trim().to_ascii_lowercase().as_str() {
        "gles" | "directgles" => "gles",
        "opengl40" | "gl40" | "mithril" => "opengl40",
        _ => "vulkan",
    }
}

fn normalize_fsr_preset(s: &str) -> &'static str {
    match s.trim().to_ascii_lowercase().as_str() {
        "ultra_quality" | "ultra" => "ultra_quality",
        "quality" => "quality",
        "balanced" => "balanced",
        "performance" => "performance",
        _ => "off",
    }
}

/// AMD FSR 1.0 标准缩放比例表（与 Prisma 设置 > 视频 5 档一致）。
pub fn fsr_scale_for(preset: &str) -> f32 {
    match normalize_fsr_preset(preset) {
        "ultra_quality" => 0.77,
        "quality" => 0.67,
        "balanced" => 0.59,
        "performance" => 0.50,
        _ => 1.0,
    }
}

/// 解析 Minecraft 版本主/次版本号（支持 `1.21.4`、`26.3`、`1.20.4-fabric`）。
fn parse_mc_major_minor(mc_version: &str) -> Option<(u32, u32)> {
    let cleaned = mc_version
        .trim()
        .split(['-', ' ', '_'])
        .next()
        .unwrap_or("");
    let mut parts = cleaned.split('.');
    let major: u32 = parts.next()?.parse().ok()?;
    let minor: u32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    Some((major, minor))
}

/// Prisma 自动渲染器策略：
/// - MC 1.17+ 及 26.x 新纪元版本 → `ios-mobilegl-moltenvk`（核心 OpenGL 3.2+/Vulkan 直连）；
/// - MC 1.16.5 及更早旧版 → `ios-gl4es`（固定管线 GLES2 转译兼容性最佳）。
pub fn resolve_auto_renderer(mc_version: &str) -> &'static str {
    match parse_mc_major_minor(mc_version) {
        Some((major, _)) if major >= 2 => "ios-mobilegl-moltenvk",
        Some((1, minor)) if minor >= 17 => "ios-mobilegl-moltenvk",
        Some((1, _)) => "ios-gl4es",
        _ => "ios-mobilegl-moltenvk",
    }
}

/// 根据 iOS 深度设置生成启动环境变量表（供 `launch.prepare` 统一注入）。
pub fn build_ios_launch_env(cfg: &IosSettings, resolved_renderer: &str) -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = Vec::new();

    // MobileGL 渲染后端（DirectVulkan 默认，无逐帧 CPU 回读）
    let mg_backend = match cfg.mobilegl_backend.as_str() {
        "gles" => "DirectGLES",
        "opengl40" => "OpenGL40",
        _ => "DirectVulkan",
    };
    env.push(("MOBILEGL_BACKEND_TYPE".into(), mg_backend.into()));

    // FSR 1.0 超分与 RCAS 锐化
    let fsr_on = cfg.fsr_preset != "off";
    env.push((
        "QUARTZ_FSR_ENABLED".into(),
        if fsr_on { "1" } else { "0" }.into(),
    ));
    env.push(("QUARTZ_FSR_PRESET".into(), cfg.fsr_preset.clone()));
    env.push((
        "QUARTZ_FSR_SCALE".into(),
        format!("{:.2}", fsr_scale_for(&cfg.fsr_preset)),
    ));
    env.push(("QUARTZ_FSR_RCAS".into(), cfg.fsr_rcas.min(6).to_string()));

    // 原生 2x Retina 分辨率与分辨率缩放
    env.push((
        "QUARTZ_NATIVE_RETINA".into(),
        if cfg.native_retina { "1" } else { "0" }.into(),
    ));
    env.push((
        "QUARTZ_RESOLUTION_SCALE".into(),
        format!("{:.2}", cfg.resolution_scale.clamp(0.25, 1.0)),
    ));

    // Prisma 键盘自动弹出修复（覆盖 MC 桌面惯例的 0）
    if cfg.auto_screen_keyboard {
        env.push(("SDL_ENABLE_SCREEN_KEYBOARD".into(), "1".into()));
    }

    // TouchController 静态库 + legacy UDP 12450 回落开关
    if cfg.touch_controller_udp_fallback {
        env.push(("TOUCH_CONTROLLER_PROXY_PORT".into(), "12450".into()));
    }

    // MoltenVK / Metal 调优（仅 MobileGL/Zink Vulkan 路径）
    if resolved_renderer == "ios-mobilegl-moltenvk" || resolved_renderer == "ios-zink" {
        env.push(("MVK_CONFIG_USE_METAL_ARGUMENT_BUFFERS".into(), "1".into()));
        env.push(("MVK_CONFIG_SYNCHRONOUS_QUEUE_SUBMITS".into(), "0".into()));
    }

    env
}

/// 纯 Rust 生成 7 种 JIT 开启工具的精确深链与 iOS 26+ UniversalJIT26 脚本策略。
pub fn build_jit_plan(
    cfg: &IosSettings,
    bundle_id: &str,
    pid: u32,
    ios_major: u32,
    is_trollstore: bool,
) -> Value {
    let bid = if bundle_id.trim().is_empty() {
        "com.quartz.launcher"
    } else {
        bundle_id.trim()
    };
    let effective = if cfg.jit_enabler == "auto" {
        if is_trollstore {
            "trollstore"
        } else if ios_major >= 18 {
            "stikdebug"
        } else if ios_major >= 17 {
            "stikjit"
        } else {
            "sidestore"
        }
    } else {
        cfg.jit_enabler.as_str()
    };

    let use_jit26_script = ios_major >= 26 && !cfg.strip_universal_jit26_script;
    let url: Option<String> = match effective {
        "trollstore" => Some(format!("apple-magnifier://enable-jit?bundle-id={bid}")),
        "stikdebug" => {
            if use_jit26_script {
                Some(format!(
                    "stikdebug://enable-jit?bundle-id={bid}&pid={pid}&script=UniversalJIT26.js"
                ))
            } else {
                Some(format!("stikdebug://enable-jit?bundle-id={bid}&pid={pid}"))
            }
        }
        "stikjit" => Some(format!("stikjit://enable-jit?bundle-id={bid}&pid={pid}")),
        "sidestore" => Some(format!("sidestore://sidejit-enable?pid={pid}")),
        "stosdebug" => Some(format!("stosdebug://enable-jit?bundle-id={bid}&pid={pid}")),
        "jitstreamer" => Some(format!("jitstreamer://enable?bundle-id={bid}&pid={pid}")),
        "manual" => None,
        _ => Some(format!("stikjit://enable-jit?bundle-id={bid}&pid={pid}")),
    };

    json!({
        "configuredEnabler": cfg.jit_enabler,
        "effectiveEnabler": effective,
        "deepLinkUrl": url,
        "useUniversalJit26Script": use_jit26_script,
        "timeoutSecs": cfg.jit_timeout_secs,
        "manualOnly": effective == "manual",
    })
}

/// Jetsam 安全堆顶钳制（Prisma ame173 / ame355 策略）：
/// 若设备报告了安全堆顶且用户配置超出，则自动钳制并返回提示文案。
pub fn clamp_memory_for_jetsam(
    requested_mb: u32,
    safe_ceiling_mb: Option<u32>,
    jetsam_guard: bool,
) -> (u32, Option<String>) {
    let clamped = requested_mb.clamp(512, 8192);
    if !jetsam_guard {
        return (clamped, None);
    }
    if let Some(ceiling) = safe_ceiling_mb {
        let safe_max = ceiling.max(512);
        if clamped > safe_max {
            return (
                safe_max,
                Some(format!(
                    "已触发 iOS Jetsam 防杀保护：堆内存由 {clamped}MB 自动钳制至安全上限 {safe_max}MB"
                )),
            );
        }
    }
    (clamped, None)
}

/// Prisma 26.x AFK/闲置限帧解锁：在 `working_dir/options.txt` 中去重写 `inactivityFpsLimit:260`。
/// 若文件已包含 `inactivityFpsLimit:260` 则幂等跳过。
pub fn patch_options_txt_afk_fps(working_dir: &Path) -> Result<bool, String> {
    let path = working_dir.join("options.txt");
    let existing = std::fs::read_to_string(&path).unwrap_or_default();
    let mut lines: Vec<String> = Vec::new();
    let mut already_exact = false;
    let mut seen_key = false;

    for line in existing.lines() {
        if let Some(val) = line.strip_prefix("inactivityFpsLimit:") {
            if !seen_key {
                seen_key = true;
                if val.trim() == "260" {
                    already_exact = true;
                }
                lines.push("inactivityFpsLimit:260".to_string());
            }
            // 去重：忽略后续重复的 inactivityFpsLimit 行
        } else {
            lines.push(line.to_string());
        }
    }

    if !seen_key {
        lines.push("inactivityFpsLimit:260".to_string());
    } else if already_exact && existing.matches("inactivityFpsLimit:").count() == 1 {
        return Ok(false);
    }

    std::fs::create_dir_all(working_dir).map_err(|e| e.to_string())?;
    let mut out = lines.join("\n");
    out.push('\n');
    std::fs::write(&path, out).map_err(|e| e.to_string())?;
    Ok(true)
}
