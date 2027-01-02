//! Quartz Tauri 命令与辅助实现按领域拆分的独立 Rust 模块树。
//!
//! 取代原有的 `include!("sections/...")` 文本拼装，实现独立命名空间与编译器级模块隔离。

pub(crate) mod accounts_auth;
pub(crate) mod bootstrap_versions;
pub(crate) mod multiplayer_crash_controls;
pub(crate) mod plugins_instances_export;
pub(crate) mod runtime_renderers;
pub(crate) mod sunrise_mods;

pub(crate) use accounts_auth::*;
pub(crate) use bootstrap_versions::*;
pub(crate) use multiplayer_crash_controls::*;
pub(crate) use plugins_instances_export::*;
pub(crate) use runtime_renderers::*;
pub(crate) use sunrise_mods::*;
