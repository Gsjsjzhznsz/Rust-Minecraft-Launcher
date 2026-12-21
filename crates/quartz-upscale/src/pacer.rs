//! 帧生成节奏控制器（Frame Generation Pacer）与卡顿/低帧率熔断器。
//!
//! 同时服务 Apple MetalFX 代理层与非 Apple FSR 3.1 Vulkan 代理层：
//! - 维护指数移动平均（EMA）帧时间；
//! - 当原生帧率低于 `min_base_fps`（默认 35 FPS）或出现单帧卡顿（> 80ms 或 > 2x EMA）
//!   时自动熔断返回 [`FrameDecision::PassThrough`]，避免低帧率下插帧放大延迟与伪影；
//! - 场景切换（切维度、开关菜单）由调用方触发 `reset_history()`，下一帧直出并重建历史。

/// 单帧调度决策。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FrameDecision {
    /// 直接呈现真实帧（未开启帧生成、首帧、历史重置、低帧率熔断或卡顿熔断）。
    PassThrough { reset_history: bool },
    /// 先呈现插值帧（N - 0.5），再延迟 `present_delay_secs` 呈现真实帧（N）。
    Interpolate {
        /// 真实帧相对插值帧的最小呈现间隔（秒），如 60→120Hz 约为 0.00833s。
        present_delay_secs: f64,
        /// 传递给 MetalFX / FSR 3.1 的 deltaTime（秒）。
        delta_time_secs: f32,
    },
}

/// 跨平台帧生成节奏器。
#[derive(Debug, Clone)]
pub struct FrameGenPacer {
    enabled: bool,
    min_base_fps: u32,
    ema_dt_secs: f64,
    has_history: bool,
    consecutive_good_frames: u32,
}

impl FrameGenPacer {
    /// 熔断绝对卡顿阈值：单帧超过 80ms 立刻退回直出。
    pub const HITCH_ABS_SECS: f64 = 0.080;
    /// 熔断相对卡顿倍数：单帧超过 2.0x EMA 且 > 25ms 退回直出。
    pub const HITCH_REL_FACTOR: f64 = 2.0;
    /// 历史重建后至少连续稳定 2 帧再恢复插帧。
    pub const WARMUP_FRAMES: u32 = 2;

    pub fn new(enabled: bool, min_base_fps: u32) -> Self {
        Self {
            enabled,
            min_base_fps: min_base_fps.clamp(20, 120),
            ema_dt_secs: 1.0 / 60.0,
            has_history: false,
            consecutive_good_frames: 0,
        }
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            self.reset_history();
        }
    }

    pub fn set_min_base_fps(&mut self, min_base_fps: u32) {
        self.min_base_fps = min_base_fps.clamp(20, 120);
    }

    /// 场景突变、分辨率变化或窗口失焦时重置历史帧。
    pub fn reset_history(&mut self) {
        self.has_history = false;
        self.consecutive_good_frames = 0;
    }

    /// 当前估算原生 FPS。
    pub fn estimated_native_fps(&self) -> f64 {
        if self.ema_dt_secs > 1e-6 {
            1.0 / self.ema_dt_secs
        } else {
            0.0
        }
    }

    /// 输入上一真实帧到本真实帧的间隔 `dt_secs`（秒），输出调度决策。
    pub fn step(&mut self, dt_secs: f64) -> FrameDecision {
        if !self.enabled {
            self.has_history = false;
            return FrameDecision::PassThrough {
                reset_history: true,
            };
        }

        let clamped_dt = dt_secs.clamp(0.001, 1.0);
        let prev_ema = self.ema_dt_secs;
        if !self.has_history {
            self.ema_dt_secs = clamped_dt;
            self.has_history = true;
            self.consecutive_good_frames = 1;
            return FrameDecision::PassThrough {
                reset_history: true,
            };
        }

        // 指数移动平均平滑帧时间
        self.ema_dt_secs = prev_ema * 0.85 + clamped_dt * 0.15;

        // 1. 严重卡顿检测（> 80ms 或 > 2x EMA 且 > 25ms）
        let is_hitch = clamped_dt >= Self::HITCH_ABS_SECS
            || (clamped_dt > prev_ema * Self::HITCH_REL_FACTOR && clamped_dt > 0.025);
        if is_hitch {
            self.consecutive_good_frames = 0;
            return FrameDecision::PassThrough {
                reset_history: true,
            };
        }

        // 2. 原生基础帧率门控
        let max_allowed_dt = 1.0 / (self.min_base_fps as f64);
        if self.ema_dt_secs > max_allowed_dt {
            self.consecutive_good_frames = 0;
            return FrameDecision::PassThrough {
                reset_history: false,
            };
        }

        self.consecutive_good_frames = self.consecutive_good_frames.saturating_add(1);
        if self.consecutive_good_frames < Self::WARMUP_FRAMES {
            return FrameDecision::PassThrough {
                reset_history: false,
            };
        }

        // 半帧节奏延迟（钳在 3ms..16.6ms，兼容 60Hz–240Hz 显示器）
        let half_frame = (self.ema_dt_secs * 0.5).clamp(0.003, 0.01667);
        FrameDecision::Interpolate {
            present_delay_secs: half_frame,
            delta_time_secs: clamped_dt as f32,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interpolates_at_stable_60fps() {
        let mut p = FrameGenPacer::new(true, 35);
        assert_eq!(
            p.step(1.0 / 60.0),
            FrameDecision::PassThrough {
                reset_history: true
            }
        );
        match p.step(1.0 / 60.0) {
            FrameDecision::Interpolate {
                present_delay_secs,
                delta_time_secs,
            } => {
                assert!((present_delay_secs - 1.0 / 120.0).abs() < 0.001);
                assert!((delta_time_secs - (1.0 / 60.0)).abs() < 0.001);
            }
            other => panic!("expected Interpolate, got {other:?}"),
        }
    }

    #[test]
    fn bails_out_below_min_fps() {
        let mut p = FrameGenPacer::new(true, 35);
        for _ in 0..10 {
            let d = p.step(1.0 / 22.0);
            assert!(matches!(d, FrameDecision::PassThrough { .. }));
        }
    }

    #[test]
    fn bails_out_on_hitch_and_recovers() {
        let mut p = FrameGenPacer::new(true, 35);
        p.step(1.0 / 60.0);
        assert!(matches!(
            p.step(1.0 / 60.0),
            FrameDecision::Interpolate { .. }
        ));
        // 100ms hitch triggers bailout & history reset
        assert_eq!(
            p.step(0.100),
            FrameDecision::PassThrough {
                reset_history: true
            }
        );
        // 1st good frame warms up
        assert_eq!(
            p.step(1.0 / 60.0),
            FrameDecision::PassThrough {
                reset_history: false
            }
        );
        // 2nd good frame resumes interpolation
        assert!(matches!(
            p.step(1.0 / 60.0),
            FrameDecision::Interpolate { .. }
        ));
    }
}
