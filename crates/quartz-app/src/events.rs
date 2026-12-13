//! 平台无关的事件下沉接口（`EventSink`）。
//!
//! - Android / Desktop（Tauri）：由 `AppHandle::emit` 实现；
//! - iOS（UIKit FFI）：由 C 回调函数 `qz_progress_cb` 实现；
//! - CLI / 单元测试：由 `NoopSink` 或 `FnSink` 实现。

use serde_json::Value;

/// 跨平台事件下沉抽象：所有长耗时任务（版本安装、加载器安装、资源下载、
/// Java/渲染器安装、资产修复）统一经此 trait 上报进度与终态。
pub trait EventSink: Send + Sync {
    fn emit(&self, event: &str, payload: Value);
}

/// 静默丢弃事件的空实现（用于同步命令与单元测试）。
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopSink;

impl EventSink for NoopSink {
    fn emit(&self, _event: &str, _payload: Value) {}
}

/// 闭包适配器：便于宿主壳层按需桥接事件。
pub struct FnSink<F>(pub F)
where
    F: Fn(&str, Value) + Send + Sync;

impl<F> EventSink for FnSink<F>
where
    F: Fn(&str, Value) + Send + Sync,
{
    fn emit(&self, event: &str, payload: Value) {
        (self.0)(event, payload);
    }
}
