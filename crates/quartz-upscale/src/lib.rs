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
        }
    }
}

impl UpscaleConfig {
    /// 规范化边界值。
    pub fn normalized(mut self) -> Self {
        self.sharpness = self.sharpness.clamp(0.0, 1.0);
        self.frame_gen_min_fps = self.frame_gen_min_fps.clamp(15, 120);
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
                format!("{:.3}", norm.quality.render_scale()),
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
}
