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

/// ③ 完整性校验并修复（客户端 JAR SHA-1 + 依赖库 SHA-1 + 资产索引与对象大小校验；缺失或损坏则自动补全）。
/// 若用户开启「跳过完整性校验」设置，则直接跳过并放行。
pub async fn verify_and_repair(
    client: &reqwest::Client,
    version_id: &str,
    task_id: &str,
) -> Result<StepResult> {
    if crate::settings::skip_integrity_check() {
        return Ok(StepResult {
            step: LaunchStep::VerifyAndRepair,
            ok: true,
            detail: "已跳过完整性校验（设置已开启）".into(),
            count: 0,
            flags: vec!["skipped".into()],
        });
    }

    let mut repaired_client: usize = 0;
    let client_status = crate::instance::check_client_jar(version_id)?;
    if !client_status.valid {
        let tid = task_id.to_string();
        let (tx, mut rx) = tokio::sync::mpsc::channel::<crate::instance::DownloadProgress>(32);
        let sys = TaskSystem::global();
        let forwarder = tokio::spawn(async move {
            while let Some(ev) = rx.recv().await {
                sys.update(&tid, &ev.stage, ev.percent);
            }
        });
        let res = crate::instance::repair_client_jar(client, version_id, tx).await;
        let _ = forwarder.await;
        if res? {
            repaired_client = 1;
        }
    }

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

    let status = crate::instance::count_missing_assets_strict(version_id)?;
    let mut repaired_assets: usize = 0;
    if status.missing > 0 {
        let tid = task_id.to_string();
        let (tx, mut rx) = tokio::sync::mpsc::channel::<crate::instance::DownloadProgress>(64);
        let sys = TaskSystem::global();
        let forwarder = tokio::spawn(async move {
            while let Some(ev) = rx.recv().await {
                sys.update(&tid, &ev.stage, ev.percent);
            }
        });
        let res = crate::instance::repair_assets(client, version_id, tx).await;
        let _ = forwarder.await;
        repaired_assets = res?;
    }

    let total_repaired = repaired_client + repaired_libs + repaired_assets;
    let detail = if total_repaired == 0 {
        format!(
            "游戏文件完整（客户端、{} 个依赖库、索引 {} 共 {} 个资源对象）",
            lib_status.total, status.index_id, status.total
        )
    } else {
        let mut parts = Vec::new();
        if repaired_client > 0 {
            parts.push("客户端主程序".to_string());
        }
        if repaired_libs > 0 {
            parts.push(format!("{repaired_libs} 个依赖库"));
        }
        if repaired_assets > 0 {
            parts.push(format!("{repaired_assets} 个资源文件"));
        }
        format!("已校验并修复 {}", parts.join("、"))
    };
    Ok(StepResult {
        step: LaunchStep::VerifyAndRepair,
        ok: true,
        detail,
        count: total_repaired as u64,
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
