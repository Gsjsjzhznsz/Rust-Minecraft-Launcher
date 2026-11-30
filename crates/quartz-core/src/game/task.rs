//! 全局任务流系统（参照实现 `coroutine/TaskSystem.kt` + `TaskFlowExecutor.kt` 1:1 架构）。
//!
//! 所有长时操作（游戏下载 / 整合包导入 / 资产修复 / Java 运行时 / 渲染层 /
//! 启动编排）注册为一条 TaskFlow；UI 的「任务菜单」侧板实时渲染全部任务卡
//! （label / stage / percent / 失败态），与 参照实现 顶部任务菜单同款交互。
//!
//! 进度通知经 [`TaskSystem::set_notifier`] 注入（壳层把它接到 `task://update`
//! 事件通道），核心自身不依赖任何 UI 框架。

use std::sync::{Mutex, OnceLock};

/// 一条任务流（UI 任务卡的全部字段）。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskFlow {
    pub id: String,
    /// download / import / repair / runtime / renderer / launch
    pub kind: String,
    pub label: String,
    pub stage: String,
    pub percent: f64,
    pub done: bool,
    pub error: Option<String>,
    pub created_ms: u64,
    pub updated_ms: u64,
}

type Notifier = Box<dyn Fn(&TaskFlow) + Send + Sync>;

/// 全局任务流注册表（进程内单例；壳层启动时注入事件通知器）。
pub struct TaskSystem {
    flows: Mutex<Vec<TaskFlow>>,
    notifier: Mutex<Option<Notifier>>,
}

static SYSTEM: OnceLock<TaskSystem> = OnceLock::new();

impl TaskSystem {
    /// 全局单例。
    pub fn global() -> &'static TaskSystem {
        SYSTEM.get_or_init(|| TaskSystem {
            flows: Mutex::new(Vec::new()),
            notifier: Mutex::new(None),
        })
    }

    /// 注入任务变更通知（幂等：后设覆盖前设）。
    pub fn set_notifier(&self, f: Notifier) {
        if let Ok(mut n) = self.notifier.lock() {
            *n = Some(f);
        }
    }

    fn notify(&self, flow: &TaskFlow) {
        if let Ok(n) = self.notifier.lock() {
            if let Some(f) = n.as_ref() {
                f(flow);
            }
        }
    }

    /// 开始一条任务（重复 id 会顶替旧任务，保持列表干净）。
    pub fn begin(&self, id: &str, kind: &str, label: &str) {
        let now = now_ms();
        let flow = TaskFlow {
            id: id.to_string(),
            kind: kind.to_string(),
            label: label.to_string(),
            stage: "准备中".into(),
            percent: 0.0,
            done: false,
            error: None,
            created_ms: now,
            updated_ms: now,
        };
        if let Ok(mut flows) = self.flows.lock() {
            flows.retain(|f| f.id != id);
            flows.push(flow.clone());
            // 最多保留 8 条历史（参照实现 任务侧板同款有限列表）
            while flows.len() > 8 {
                flows.remove(0);
            }
        }
        self.notify(&flow);
    }

    /// 更新进度（stage / percent）。
    pub fn update(&self, id: &str, stage: &str, percent: f64) {
        let snapshot = self.flows.lock().ok().and_then(|mut flows| {
            let f = flows.iter_mut().find(|f| f.id == id)?;
            f.stage = stage.to_string();
            f.percent = percent.clamp(0.0, 100.0);
            f.updated_ms = now_ms();
            Some(f.clone())
        });
        if let Some(flow) = snapshot {
            self.notify(&flow);
        }
    }

    /// 完成任务（保留在列表中供任务卡展示「完成」态）。
    pub fn finish(&self, id: &str, note: &str) {
        let snapshot = self.flows.lock().ok().and_then(|mut flows| {
            let f = flows.iter_mut().find(|f| f.id == id)?;
            f.done = true;
            f.percent = 100.0;
            f.stage = note.to_string();
            f.updated_ms = now_ms();
            Some(f.clone())
        });
        if let Some(flow) = snapshot {
            self.notify(&flow);
        }
    }

    /// 任务失败。
    pub fn fail(&self, id: &str, error: &str) {
        let snapshot = self.flows.lock().ok().and_then(|mut flows| {
            let f = flows.iter_mut().find(|f| f.id == id)?;
            f.done = true;
            f.error = Some(error.to_string());
            f.stage = "出错".into();
            f.updated_ms = now_ms();
            Some(f.clone())
        });
        if let Some(flow) = snapshot {
            self.notify(&flow);
        }
    }

    /// 当前任务列表快照（新任务在前）。
    pub fn list(&self) -> Vec<TaskFlow> {
        let mut flows = self.flows.lock().map(|f| f.clone()).unwrap_or_default();
        flows.reverse();
        flows
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn begin_update_finish_flow() {
        let sys = TaskSystem::global();
        let hits = std::sync::Arc::new(AtomicUsize::new(0));
        let counter = hits.clone();
        sys.set_notifier(Box::new(move |_| {
            counter.fetch_add(1, Ordering::SeqCst);
        }));
        sys.begin("flow-t1", "download", "下载 1.20.4");
        sys.update("flow-t1", "客户端 jar", 42.0);
        let flow = sys.list().into_iter().find(|f| f.id == "flow-t1").unwrap();
        assert_eq!(flow.percent, 42.0);
        assert!(!flow.done);
        sys.finish("flow-t1", "完成");
        let flow = sys.list().into_iter().find(|f| f.id == "flow-t1").unwrap();
        assert!(flow.done);
        assert!(flow.error.is_none());
        assert!(hits.load(Ordering::SeqCst) >= 3);
    }

    #[test]
    fn fail_marks_error_and_rebegin_replaces() {
        let sys = TaskSystem::global();
        sys.begin("flow-t2", "import", "导入整合包");
        sys.fail("flow-t2", "整合包解析失败");
        let flow = sys.list().into_iter().find(|f| f.id == "flow-t2").unwrap();
        assert_eq!(flow.error.as_deref(), Some("整合包解析失败"));
        // 重开同 id：旧失败态被顶替
        sys.begin("flow-t2", "import", "导入整合包（重试）");
        let flows: Vec<TaskFlow> = sys
            .list()
            .into_iter()
            .filter(|f| f.id == "flow-t2")
            .collect();
        assert_eq!(flows.len(), 1);
        assert!(flows[0].error.is_none());
        assert_eq!(flows[0].label, "导入整合包（重试）");
    }
}
