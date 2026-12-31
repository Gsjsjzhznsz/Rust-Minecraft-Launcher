//! Quartz 跨平台超分与帧生成抽象层（Apple MetalFX + 非 Apple AMD FSR 3.1）。
//!
//! - Apple 平台（iOS / macOS）：经 `QuartzMetalFXLayer` 呈现代理层自动接入
//!   `MTLFXSpatialScaler`（Tier 1）与 iOS 26+ `MTLFXFrameInterpolator` / Metal 光流（Tier 2）；
//! - 非 Apple 平台（Android Vulkan / Linux / Windows）：经 `FSR 1 EASU+RCAS`（Tier 1）与
//!   `FSR 3.1 Optical Flow + Frame Interpolation`（Tier 2）提供全渲染器通用管线；
//! - Sunrise 26.3（`wgpu`）：可直接加载本 crate 的 `shaders::wgsl` 与 `FrameGenPacer`。

pub mod pacer;
pub mod shaders;

use serde::{Deserialize, Serialize};

/// 超分/帧生成后端选择。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UpscaleBackend {
    /// 关闭超分与帧生成（原生直出，默认）。
    #[default]
    Off,
    /// 按平台自动选择：iOS/macOS -> MetalFX，Android/Linux/Windows -> FSR 3.1。
    Auto,
    /// 强制 Apple MetalFX（仅 iOS/macOS 生效，非 Apple 回退 FSR 3.1）。
    MetalFx,
    /// 强制 AMD FSR 3.1（Vulkan / wgpu / Android / 桌面通用）。
    Fsr31,
}

/// 超分渲染分辨率档位（对齐 AMD FSR 3.1 / MetalFX 常用倍率）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UpscaleQuality {
    /// 原生分辨率（1.0x，仅配合 RCAS 锐化或帧生成使用）。
    Native,
    /// 超高质量（0.77x，约 1.3x 超分）。
    UltraQuality,
    /// 质量档（0.67x，约 1.5x 超分，推荐默认）。
    #[default]
    Quality,
    /// 平衡档（0.59x，约 1.7x 超分）。
    Balanced,
    /// 性能档（0.50x，2.0x 超分）。
    Performance,
}

impl UpscaleQuality {
    /// 渲染分辨率相对屏幕原生像素的线性缩放比例（0.50..=1.00）。
    pub fn render_scale(self) -> f32 {
        match self {
            Self::Native => 1.0,
            Self::UltraQuality => 0.77,
            Self::Quality => 0.67,
            Self::Balanced => 0.59,
            Self::Performance => 0.50,
        }
    }

    /// 计算对齐到 2 像素偶数的内部渲染分辨率（避免奇数尺寸导致色度/光流错位）。
    pub fn scaled_dimensions(self, native_w: u32, native_h: u32) -> (u32, u32) {
        let scale = self.render_scale();
        let rw = ((native_w as f32) * scale).round().max(64.0) as u32;
        let rh = ((native_h as f32) * scale).round().max(64.0) as u32;
        ((rw & !1).max(64), (rh & !1).max(64))
    }
}

fn default_metalfx_color_mode() -> String {
    "perceptual".to_string()
}
fn default_true() -> bool {
    true
}
fn default_fg_anti_jelly() -> f32 {
    0.70
}
fn default_fg_flow_smoothness() -> f32 {
    0.65
}
fn default_fg_disocc_threshold() -> f32 {
    0.18
}
fn default_fg_hud_protection() -> f32 {
    0.65
}
fn default_fg_max_motion_px() -> u32 {
    48
}

/// 持久化超分与实验性帧生成配置。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct UpscaleConfig {
    pub backend: UpscaleBackend,
    pub quality: UpscaleQuality,
    /// RCAS / 后处理锐化强度（0.0..=1.0）。
    pub sharpness: f32,
    /// 实验性 2x 帧生成开关（默认关闭）。
    pub frame_gen: bool,
    /// 帧生成最低原生帧率熔断阈值（默认 30 FPS）。
    pub frame_gen_min_fps: u32,
    /// 是否显示 FX 实时监测叠加层（分辨率 / 原始 FPS / 插帧 FPS / 门控状态）。
    #[serde(default)]
    pub show_overlay: bool,
    /// 自定义内部渲染倍率（0.50..=1.00，`None` 表示使用 quality 档位预设）。
    #[serde(default)]
    pub custom_render_scale: Option<f32>,
    /// MetalFX 色彩处理模式（"perceptual" | "linear" | "hdr"，默认 "perceptual"）。
    #[serde(default = "default_metalfx_color_mode")]
    pub metalfx_color_mode: String,
    /// FSR 3.1 / RCAS 锐化降噪防振铃开关（默认开启）。
    #[serde(default = "default_true")]
    pub fsr_rcas_denoise: bool,
    /// 帧生成防果冻/邻域钳制强度（0.0..=1.0，默认 0.70；越高越稳、果冻越少）。
    #[serde(default = "default_fg_anti_jelly")]
    pub fg_anti_jelly: f32,
    /// 帧生成光流平滑度（0.0..=1.0，默认 0.65；越高重复方块纹理越不易扭曲）。
    #[serde(default = "default_fg_flow_smoothness")]
    pub fg_flow_smoothness: f32,
    /// 帧生成遮挡/色差回退阈值（0.08..=0.40，默认 0.18；越低越保守防重影）。
    #[serde(default = "default_fg_disocc_threshold")]
    pub fg_disocc_threshold: f32,
    /// 帧生成 HUD / 准星静态保护灵敏度（0.0..=1.0，默认 0.65）。
    #[serde(default = "default_fg_hud_protection")]
    pub fg_hud_protection: f32,
    /// 帧生成单帧最大光流位移上限（像素，16..=96，默认 48；防止快速甩视角撕裂）。
    #[serde(default = "default_fg_max_motion_px")]
    pub fg_max_motion_px: u32,
}

impl Default for UpscaleConfig {
    fn default() -> Self {
        Self {
            backend: UpscaleBackend::Off,
            quality: UpscaleQuality::Quality,
            sharpness: 0.5,
            frame_gen: false,
            frame_gen_min_fps: 30,
            show_overlay: false,
            custom_render_scale: None,
            metalfx_color_mode: default_metalfx_color_mode(),
            fsr_rcas_denoise: true,
            fg_anti_jelly: default_fg_anti_jelly(),
            fg_flow_smoothness: default_fg_flow_smoothness(),
            fg_disocc_threshold: default_fg_disocc_threshold(),
            fg_hud_protection: default_fg_hud_protection(),
            fg_max_motion_px: default_fg_max_motion_px(),
        }
    }
}

impl UpscaleConfig {
    /// 实际生效的内部渲染倍率（优先自定义滑块，否则走质量档预设）。
    pub fn effective_render_scale(&self) -> f32 {
        match self.custom_render_scale {
            Some(s) if s.is_finite() => s.clamp(0.50, 1.00),
            _ => self.quality.render_scale(),
        }
    }

    /// 规范化边界值。
    pub fn normalized(mut self) -> Self {
        self.sharpness = self.sharpness.clamp(0.0, 1.0);
        self.frame_gen_min_fps = self.frame_gen_min_fps.clamp(15, 120);
        self.custom_render_scale = self
            .custom_render_scale
            .filter(|v| v.is_finite())
            .map(|v| (v.clamp(0.50, 1.00) * 100.0).round() / 100.0);
        let mode = self.metalfx_color_mode.trim().to_ascii_lowercase();
        self.metalfx_color_mode = match mode.as_str() {
            "linear" | "hdr" | "perceptual" => mode,
            _ => "perceptual".to_string(),
        };
        self.fg_anti_jelly = self.fg_anti_jelly.clamp(0.0, 1.0);
        self.fg_flow_smoothness = self.fg_flow_smoothness.clamp(0.0, 1.0);
        self.fg_disocc_threshold = self.fg_disocc_threshold.clamp(0.08, 0.40);
        self.fg_hud_protection = self.fg_hud_protection.clamp(0.0, 1.0);
        self.fg_max_motion_px = self.fg_max_motion_px.clamp(16, 96);
        self
    }

    /// 按目标操作系统（`std::env::consts::OS`）解析实际生效的后端。
    pub fn resolve_backend(&self, target_os: &str) -> UpscaleBackend {
        let is_apple = matches!(target_os, "ios" | "macos");
        match self.backend {
            UpscaleBackend::Off => UpscaleBackend::Off,
            UpscaleBackend::Auto => {
                if is_apple {
                    UpscaleBackend::MetalFx
                } else {
                    UpscaleBackend::Fsr31
                }
            }
            UpscaleBackend::MetalFx => {
                if is_apple {
                    UpscaleBackend::MetalFx
                } else {
                    // 非 Apple 设备请求 MetalFX 时安全回退到 FSR 3.1
                    UpscaleBackend::Fsr31
                }
            }
            UpscaleBackend::Fsr31 => UpscaleBackend::Fsr31,
        }
    }

    /// 是否实际启用了任意超分或帧生成管线。
    pub fn is_active(&self, target_os: &str) -> bool {
        self.resolve_backend(target_os) != UpscaleBackend::Off
    }

    /// 导出统一环境变量表，供 iOS `QuartzMetalFXLayer`、Android `:game` 桥、
    /// 桌面 Vulkan Layer 与 Sunrise 引擎读取。
    pub fn to_env_vars(&self, target_os: &str) -> Vec<(&'static str, String)> {
        let resolved = self.resolve_backend(target_os);
        let backend_str = match resolved {
            UpscaleBackend::Off => "off",
            UpscaleBackend::MetalFx => "metalfx",
            UpscaleBackend::Fsr31 => "fsr31",
            UpscaleBackend::Auto => "auto",
        };
        let norm = self.clone().normalized();
        vec![
            ("QUARTZ_UPSCALE_BACKEND", backend_str.to_string()),
            (
                "QUARTZ_UPSCALE_SCALE",
                format!("{:.3}", norm.effective_render_scale()),
            ),
            (
                "QUARTZ_UPSCALE_SHARPNESS",
                format!("{:.3}", norm.sharpness),
            ),
            (
                "QUARTZ_FRAME_GEN",
                if resolved != UpscaleBackend::Off && norm.frame_gen {
                    "1".to_string()
                } else {
                    "0".to_string()
                },
            ),
            (
                "QUARTZ_FRAME_GEN_MIN_FPS",
                norm.frame_gen_min_fps.to_string(),
            ),
            (
                "QUARTZ_UPSCALE_OVERLAY",
                if norm.show_overlay {
                    "1".to_string()
                } else {
                    "0".to_string()
                },
            ),
            ("QUARTZ_METALFX_COLOR_MODE", norm.metalfx_color_mode),
            (
                "QUARTZ_FSR_RCAS_DENOISE",
                if norm.fsr_rcas_denoise {
                    "1".to_string()
                } else {
                    "0".to_string()
                },
            ),
            (
                "QUARTZ_FG_ANTI_JELLY",
                format!("{:.3}", norm.fg_anti_jelly),
            ),
            (
                "QUARTZ_FG_FLOW_SMOOTHNESS",
                format!("{:.3}", norm.fg_flow_smoothness),
            ),
            (
                "QUARTZ_FG_DISOCC_THRESHOLD",
                format!("{:.3}", norm.fg_disocc_threshold),
            ),
            (
                "QUARTZ_FG_HUD_PROTECTION",
                format!("{:.3}", norm.fg_hud_protection),
            ),
            (
                "QUARTZ_FG_MAX_MOTION_PX",
                norm.fg_max_motion_px.to_string(),
            ),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_platform_backends_correctly() {
        let auto = UpscaleConfig {
            backend: UpscaleBackend::Auto,
            ..Default::default()
        };
        assert_eq!(auto.resolve_backend("ios"), UpscaleBackend::MetalFx);
        assert_eq!(auto.resolve_backend("macos"), UpscaleBackend::MetalFx);
        assert_eq!(auto.resolve_backend("android"), UpscaleBackend::Fsr31);
        assert_eq!(auto.resolve_backend("linux"), UpscaleBackend::Fsr31);
        assert_eq!(auto.resolve_backend("windows"), UpscaleBackend::Fsr31);

        let mfx = UpscaleConfig {
            backend: UpscaleBackend::MetalFx,
            ..Default::default()
        };
        assert_eq!(mfx.resolve_backend("android"), UpscaleBackend::Fsr31);
    }

    #[test]
    fn scaled_dimensions_are_even_and_clamped() {
        assert_eq!(
            UpscaleQuality::Quality.scaled_dimensions(2360, 1640),
            (1580, 1098)
        );
        assert_eq!(
            UpscaleQuality::Performance.scaled_dimensions(1920, 1080),
            (960, 540)
        );
    }

    #[test]
    fn env_vars_disable_frame_gen_when_backend_off() {
        let cfg = UpscaleConfig {
            backend: UpscaleBackend::Off,
            frame_gen: true,
            ..Default::default()
        };
        let envs = cfg.to_env_vars("ios");
        assert!(envs.contains(&("QUARTZ_UPSCALE_BACKEND", "off".to_string())));
        assert!(envs.contains(&("QUARTZ_FRAME_GEN", "0".to_string())));
    }

    #[test]
    fn custom_scale_and_advanced_fg_env_vars_export() {
        let cfg = UpscaleConfig {
            backend: UpscaleBackend::MetalFx,
            custom_render_scale: Some(0.82),
            metalfx_color_mode: "linear".to_string(),
            fsr_rcas_denoise: false,
            fg_anti_jelly: 0.85,
            fg_flow_smoothness: 0.80,
            fg_disocc_threshold: 0.14,
            fg_hud_protection: 0.90,
            fg_max_motion_px: 36,
            frame_gen: true,
            ..Default::default()
        };
        let envs = cfg.to_env_vars("ios");
        assert!(envs.contains(&("QUARTZ_UPSCALE_SCALE", "0.820".to_string())));
        assert!(envs.contains(&("QUARTZ_METALFX_COLOR_MODE", "linear".to_string())));
        assert!(envs.contains(&("QUARTZ_FSR_RCAS_DENOISE", "0".to_string())));
        assert!(envs.contains(&("QUARTZ_FG_ANTI_JELLY", "0.850".to_string())));
        assert!(envs.contains(&("QUARTZ_FG_FLOW_SMOOTHNESS", "0.800".to_string())));
        assert!(envs.contains(&("QUARTZ_FG_DISOCC_THRESHOLD", "0.140".to_string())));
        assert!(envs.contains(&("QUARTZ_FG_HUD_PROTECTION", "0.900".to_string())));
        assert!(envs.contains(&("QUARTZ_FG_MAX_MOTION_PX", "36".to_string())));
    }
}
