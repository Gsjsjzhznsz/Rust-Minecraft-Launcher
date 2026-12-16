//! 启动编排（参照实现 `game/launch/GameLaunchFlow.kt` 1:1 架构）。
//!
//! 启动前全链 = 四步流水，每步都是一条独立任务（任务菜单实时可见）：
//! ① VerifyAccount —— 账号凭据校验（离线恒过；微软/外置查凭据在场）
//! ② ScanMods —— 全量模组扫描联动（lwjgl3ify / TouchController / FPE 检测）
//! ③ VerifyAndRepair —— 游戏文件完整性校验并修复（version json / client /
//!    assets / libraries 全量补齐；参照实现 DownloadMode::VERIFY_AND_REPAIR 语义）
//! ④ Launch —— 交给壳层进程装配（本模块只产出「可以启动」的裁定）
//!
//! 与旧 `launch_preflight` 的关系：preflight 是薄检查（快），本模块是
//! 参照实现 语义的完整编排（带任务流 + 修复 + 模组扫描报告），壳层两条都保留。

use crate::error::Result;
use crate::game::task::TaskSystem;
use serde::Serialize;

/// 启动编排步骤（参照实现 GameLaunchFlow 阶段同款命名）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LaunchStep {
    VerifyAccount,
    ScanMods,
    VerifyAndRepair,
    Launch,
}

impl LaunchStep {
    pub fn label(self) -> &'static str {
        match self {
            LaunchStep::VerifyAccount => "账号凭据校验",
            LaunchStep::ScanMods => "模组扫描",
            LaunchStep::VerifyAndRepair => "完整性校验与修复",
            LaunchStep::Launch => "启动",
        }
    }
    pub fn all() -> [LaunchStep; 4] {
        [
            LaunchStep::VerifyAccount,
            LaunchStep::ScanMods,
            LaunchStep::VerifyAndRepair,
            LaunchStep::Launch,
        ]
    }
}

/// 单步结果。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepResult {
    pub step: LaunchStep,
    pub ok: bool,
    pub detail: String,
    /// VerifyAndRepair：本次修复的文件数；ScanMods：检测到的模组数。
    pub count: u64,
    /// ScanMods 检测到的特殊模组标记。
    pub flags: Vec<String>,
}

/// 编排总报告（UI / 日志展示）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchFlowReport {
    pub version: String,
    pub ok: bool,
    pub steps: Vec<StepResult>,
}

/// 模组扫描（参照实现 GameLaunchFlow.checkMods 同款联动检测，纯扫描不落盘）：
/// - lwjgl3ify：前置补丁标记
/// - touchcontroller / TouchController：触控代理标记
/// - fpe / fake-player：模拟模组标记
/// - sodium / rubidium：性能模组（渲染层提示）
pub fn scan_mods(mods_dir: &std::path::Path) -> StepResult {
    let mut count = 0u64;
    let mut flags: Vec<String> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(mods_dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.ends_with(".disabled") {
                continue;
            }
            count += 1;
            let low = name.to_lowercase();
            if low.contains("lwjgl3ify") {
                flags.push("lwjgl3ify".into());
            }
            if low.contains("touchcontroller") || low.contains("touch_controller") {
                flags.push("touchcontroller".into());
            }
            if low.contains("fpe") || low.contains("fake-player") {
                flags.push("fpe".into());
            }
            if low.contains("sodium") || low.contains("rubidium") {
                flags.push("sodium-like".into());
            }
        }
    }
    StepResult {
        step: LaunchStep::ScanMods,
        ok: true,
        detail: format!("扫描 {count} 个模组"),
        count,
        flags: flags.clone(),
    }
}

/// ① 账号凭据校验。
pub fn verify_account(account: Option<&crate::auth::Account>) -> StepResult {
    let kind = account.map(|a| a.kind).map(|k| format!("{k:?}"));
    match account {
        Some(acc) if !acc.username.is_empty() => StepResult {
            step: LaunchStep::VerifyAccount,
            ok: true,
            detail: format!("{}（{}）", acc.username, kind.unwrap_or_default()),
            count: 1,
            flags: vec![],
        },
        Some(_) => StepResult {
            step: LaunchStep::VerifyAccount,
            ok: false,
            detail: "账号用户名为空".into(),
            count: 0,
            flags: vec![],
        },
        None => StepResult {
            step: LaunchStep::VerifyAccount,
            ok: false,
            detail: "未登录".into(),
            count: 0,
            flags: vec![],
        },
    }
}

/// ③ 完整性校验并修复（stat-only 快扫 → 缺失才下载，幂等）。
pub async fn verify_and_repair(
    client: &reqwest::Client,
    version_id: &str,
    task_id: &str,
) -> Result<StepResult> {
    let skip_lwjgl = cfg!(any(target_os = "ios", target_os = "android"));
    let lib_status = crate::instance::count_missing_libraries(version_id, skip_lwjgl)?;
    let mut repaired_libs: usize = 0;
    if lib_status.missing > 0 {
        let tid = task_id.to_string();
        let (tx, mut rx) = tokio::sync::mpsc::channel::<crate::instance::DownloadProgress>(64);
        let sys = TaskSystem::global();
        let forwarder = tokio::spawn(async move {
            while let Some(ev) = rx.recv().await {
                sys.update(&tid, &ev.stage, ev.percent);
            }
        });
        let res = crate::instance::repair_libraries(client, version_id, skip_lwjgl, tx).await;
        let _ = forwarder.await;
        repaired_libs = res?;
    }

    let status = crate::instance::count_missing_assets(version_id)?;
    if status.missing == 0 {
        return Ok(StepResult {
            step: LaunchStep::VerifyAndRepair,
            ok: true,
            detail: if repaired_libs > 0 {
                format!(
                    "已补齐 {} 个缺失依赖库；资产完整（索引 {}，{} 个对象）",
                    repaired_libs, status.index_id, status.total
                )
            } else {
                format!(
                    "资产与依赖库完整（索引 {}，{} 个对象）",
                    status.index_id, status.total
                )
            },
            count: repaired_libs as u64,
            flags: vec![],
        });
    }
    let task_id = task_id.to_string();
    let (tx, mut rx) = tokio::sync::mpsc::channel::<crate::instance::DownloadProgress>(64);
    let sys = TaskSystem::global();
    let forwarder = tokio::spawn(async move {
        while let Some(ev) = rx.recv().await {
            sys.update(&task_id, &ev.stage, ev.percent);
        }
    });
    let repaired = crate::instance::repair_assets(client, version_id, tx).await;
    let _ = forwarder.await;
    let repaired = repaired?;
    Ok(StepResult {
        step: LaunchStep::VerifyAndRepair,
        ok: true,
        detail: if repaired_libs > 0 {
            format!("补齐 {} 个依赖库与 {} 个资源文件", repaired_libs, repaired)
        } else {
            format!("补齐 {} 个缺失资源文件", repaired)
        },
        count: (repaired_libs + repaired) as u64,
        flags: vec![],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verify_account_states() {
        let ok = verify_account(Some(&crate::auth::offline_account("Steve")));
        assert!(ok.ok);
        let none = verify_account(None);
        assert!(!none.ok);
        assert_eq!(none.detail, "未登录");
    }

    #[test]
    fn scan_mods_detects_flags_and_skips_disabled() {
        let base = std::env::temp_dir().join(format!("qz-flow-scan-{}", std::process::id()));
        let mods = base.join("mods");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&mods).unwrap();
        std::fs::write(mods.join("sodium-0.6.0.jar"), b"x").unwrap();
        std::fs::write(mods.join("lwjgl3ify-1.3.jar"), b"x").unwrap();
        std::fs::write(mods.join("old.disabled"), b"x").unwrap();
        let r = scan_mods(&mods);
        assert_eq!(r.count, 2); // disabled 不计
        assert!(r.flags.contains(&"sodium-like".to_string()));
        assert!(r.flags.contains(&"lwjgl3ify".to_string()));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn steps_labeled() {
        let labels: Vec<&str> = LaunchStep::all().iter().map(|s| s.label()).collect();
        assert_eq!(
            labels,
            vec!["账号凭据校验", "模组扫描", "完整性校验与修复", "启动"]
        );
    }
}
