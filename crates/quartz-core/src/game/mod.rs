//! `game/` —— 启动器游戏域模块族（ZL2 `game/` 包 1:1 架构同构）。
//!
//! 与 ZL2 包位对应：
//! | ZalithLauncher2                                  | Quartz (Rust)                    |
//! |--------------------------------------------------|----------------------------------|
//! | game/launch/GameLaunchFlow.kt                     | game/launch_flow.rs              |
//! | game/download/modpack/install/ModpackImporter.kt  | game/modpack.rs                  |
//! | game/download/addon/platform/Platform.kt          | game/addon.rs                    |
//! | game/download/addon/quick/QuickDownloadPlanner.kt | game/addon.rs::quick_download    |
//! | coroutine/TaskSystem.kt                           | game/task.rs                     |
//!
//! UI 视觉层不在此列（保持 Quartz 自有 21 设计语言体系）；
//! 本族只对齐操作架构与功能语义。

pub mod addon;
pub mod launch_flow;
pub mod modpack;
pub mod task;

pub use launch_flow::{
    verify_account, verify_and_repair, LaunchFlowReport, LaunchStep, StepResult,
};
pub use modpack::{detect_format, extract_overrides, plan_install, PackFormat, PackMeta};
pub use task::{TaskFlow, TaskSystem};
