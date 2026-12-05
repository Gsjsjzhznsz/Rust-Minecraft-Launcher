//! 引擎状态上报：engine-status.json 每秒原子覆写（tmp + rename），是 UI
//! 轮询的唯一事实来源（rustmc_bridge::rustmc_status 原样透传字段）。
//!
//! JSON 契约（键序无关，缺省 null）：
//! `{"state":"initing|running|stopped|error","backend":"...","fps":60.0,
//!   "chunks_loaded":49,"chunks_pending":0,"error":null,"uptime_s":12.3}`

use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// 状态字段集合（引擎每帧更新，writer 控频落盘）。
#[derive(Debug, Clone)]
pub struct StatusFields {
    /// initing | running | stopped | error
    pub state: String,
    /// 实际启用的 wgpu 后端（metal/vulkan/gl/…），initing 阶段可为 "auto"。
    pub backend: String,
    pub fps: f32,
    pub chunks_loaded: u32,
    pub chunks_pending: u32,
    pub error: Option<String>,
    pub uptime_s: f32,
}

impl StatusFields {
    pub fn initing(backend: &str) -> StatusFields {
        StatusFields {
            state: "initing".into(),
            backend: backend.to_string(),
            fps: 0.0,
            chunks_loaded: 0,
            chunks_pending: 0,
            error: None,
            uptime_s: 0.0,
        }
    }

    fn to_json(&self) -> serde_json::Value {
        json!({
            "state": self.state,
            "backend": self.backend,
            "fps": self.fps,
            "chunks_loaded": self.chunks_loaded,
            "chunks_pending": self.chunks_pending,
            "error": self.error,
            "uptime_s": self.uptime_s,
        })
    }
}

/// 原子落盘 writer（同目录 tmp + rename，避免 UI 读到半截 JSON）。
pub struct StatusWriter {
    path: PathBuf,
    last: Option<Instant>,
    cadence: Duration,
    last_state: String,
}

impl StatusWriter {
    pub fn new(path: PathBuf) -> StatusWriter {
        StatusWriter {
            path,
            last: None,
            cadence: Duration::from_secs(1),
            last_state: String::new(),
        }
    }

    /// 立即写入（忽略节流）。
    pub fn write_now(&self, f: &StatusFields) -> std::io::Result<()> {
        let text = f.to_json().to_string();
        let tmp = self.path.with_extension("json.tmp");
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, &self.path)?;
        Ok(())
    }

    /// 节流写入：距上次 ≥1s 或状态机变化（initing→running 等切换必须
    /// 立即可见，UI 启动按钮依赖）才落盘。错误状态由调用方 write_now。
    pub fn maybe_write(&mut self, f: &StatusFields) {
        let state_changed = f.state != self.last_state;
        let due = self
            .last
            .map(|t| t.elapsed() >= self.cadence)
            .unwrap_or(true);
        if due || state_changed {
            if self.write_now(f).is_ok() {
                self.last = Some(Instant::now());
                self.last_state = f.state.clone();
            }
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields(state: &str) -> StatusFields {
        StatusFields {
            state: state.into(),
            backend: "metal".into(),
            fps: 59.5,
            chunks_loaded: 49,
            chunks_pending: 3,
            error: None,
            uptime_s: 12.3,
        }
    }

    #[test]
    fn write_and_read_back() {
        let dir = std::env::temp_dir().join(format!("qmc-status-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let w = StatusWriter::new(dir.join("engine-status.json"));
        w.write_now(&fields("running")).unwrap();

        let text = std::fs::read_to_string(dir.join("engine-status.json")).unwrap();
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["state"], "running");
        assert_eq!(v["backend"], "metal");
        assert_eq!(v["chunks_loaded"], 49);
        assert_eq!(v["chunks_pending"], 3);
        assert!(v["error"].is_null());
        assert!((v["uptime_s"].as_f64().unwrap() - 12.3).abs() < 1e-3);
        // 无残留 tmp
        assert!(!dir.join("engine-status.json.tmp").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn maybe_write_throttles_and_flushes_on_state_change() {
        let dir = std::env::temp_dir().join(format!("qmc-status2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("engine-status.json");
        let mut w = StatusWriter::new(path.clone());
        w.maybe_write(&fields("initing"));
        assert!(path.exists());
        // 同状态 + 未到节流周期 → 不重写（mtime 粒度不可靠，改查内部节拍）
        let before = w.last.unwrap();
        w.maybe_write(&fields("initing"));
        assert_eq!(w.last.unwrap(), before);
        // 状态机变化 → 立即重写
        w.maybe_write(&fields("running"));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"state\":\"running\""));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn error_state_serializes() {
        let mut f = fields("error");
        f.error = Some("后端不可用".into());
        let v = f.to_json();
        assert_eq!(v["error"], "后端不可用");
        let text = v.to_string();
        assert!(text.contains("后端不可用"));
    }
}
