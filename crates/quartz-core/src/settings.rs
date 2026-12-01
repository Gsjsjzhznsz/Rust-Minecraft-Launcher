//! 启动器设置（settings.json）：非启动必需的用户偏好，全部可选。
//!
//! - extra_jvm_args：追加在版本 JSON JVM 参数之后（-cp/-Xmx 等核心参数除外）；
//! - azure_client_id：微软登录用项目自有 Azure Public Client ID；
//! - global_game_dir 是否使用实例隔离由 instance 体系决定，不在此存储。

use crate::error::Result;
use crate::paths;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// 用户自定义 JVM 参数（追加于启动计划之后）。
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub extra_jvm_args: Vec<String>,
    /// 微软设备码登录的 Azure 应用 client id（必须项目自有，禁止借用第三方）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub azure_client_id: Option<String>,
    /// 全局内存分配兜底（实例未单独设置时使用）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_mb: Option<u32>,
    /// 当前选中的游戏实例 id（None = 使用全局 .minecraft 目录）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected_instance: Option<String>,
    /// 游戏源镜像档位（参照实现 settings_launcher_mirror_game_source 同款三档）：
    /// "auto"（镜像优先+官方兜底）/ "official"（仅官方）/ "mirror"（镜像优先）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_source: Option<String>,
    /// 资源平台镜像档位（参照实现 settings_launcher_mirror_addon_platform_source 同款三档）：
    /// Modrinth/CurseForge 走 MCIM（mod.mcimirror.top，参照实现 MCIMMirror.kt 同款镜像位）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub addon_source: Option<String>,
    /// CurseForge 官方 API 密钥（可选；MCIM 镜像免 key，官方源无 key 时自动回退镜像）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub curseforge_api_key: Option<String>,
    /// 崩溃分析开关（v0.2.41，默认开）：退出即分析并落盘 crash-reports + crash://report。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crash_analysis: Option<bool>,
    /// 视角灵敏度（v0.2.41 控件持久化，GameView.lookSensitivity 启动时读，默认 1.0）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub look_sensitivity: Option<f32>,
    /// 光标灵敏度（v0.2.41 控件持久化，菜单模式虚拟光标移动倍率，默认 1.0）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cursor_sensitivity: Option<f32>,
    /// v0.2.42 多线程下载线程数（0/None = 自动：CPU 核数对齐 FCL 同款口径）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download_threads: Option<u32>,
    /// v0.2.42 版本隔离（FCL/HMCL 同款语义）：未选实例时 gameDir 落
    /// versions/<v>/（saves/mods/config 按版本独立），false = 共享 .minecraft。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version_isolation: Option<bool>,
}

/// 生效的下载并发数：设置 > 自动（CPU 核数，夹在 4..=16）。
/// v0.2.42 多线程下载：既有管线（8 并发窗口）升级为可配置 + 自动档。
pub fn effective_download_concurrency() -> usize {
    let cfg = load().download_threads.unwrap_or(0);
    if cfg > 0 {
        return (cfg as usize).clamp(1, 64);
    }
    // 自动：按可用核数对齐（FCL/主流启动器同款口径：核数即并发）。
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(8)
        .clamp(4, 16)
}

fn settings_path() -> PathBuf {
    paths::config_dir().join("quartz-settings.json")
}

/// 读取设置；缺失/损坏返回默认值（设置不应阻塞启动）。
pub fn load() -> Settings {
    std::fs::read_to_string(settings_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// 保存设置。
pub fn save(s: &Settings) -> Result<()> {
    let path = settings_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, serde_json::to_string_pretty(s)?)?;
    Ok(())
}

/// 合并追加 JVM 参数（去重：与现有集合相同的参数不重复加入）。
pub fn add_jvm_args(args: Vec<String>) -> Result<Settings> {
    let mut s = load();
    for a in args {
        let a = a.trim().to_string();
        if a.is_empty() {
            continue;
        }
        if !s.extra_jvm_args.contains(&a) {
            s.extra_jvm_args.push(a);
        }
    }
    save(&s)?;
    Ok(s)
}

pub fn set_jvm_args(args: Vec<String>) -> Result<Settings> {
    let mut s = load();
    s.extra_jvm_args = args
        .into_iter()
        .map(|a| a.trim().to_string())
        .filter(|a| !a.is_empty())
        .collect();
    save(&s)?;
    Ok(s)
}

pub fn set_azure_client_id(id: Option<String>) -> Result<Settings> {
    let mut s = load();
    s.azure_client_id = id.map(|x| x.trim().to_string()).filter(|x| !x.is_empty());
    save(&s)?;
    Ok(s)
}

pub fn set_crash_analysis(enabled: bool) -> Result<Settings> {
    let mut s = load();
    s.crash_analysis = Some(enabled);
    save(&s)?;
    Ok(s)
}

pub fn set_sensitivity(look: Option<f32>, cursor: Option<f32>) -> Result<Settings> {
    let mut s = load();
    if let Some(v) = look {
        s.look_sensitivity = Some(v.clamp(0.2, 3.0));
    }
    if let Some(v) = cursor {
        s.cursor_sensitivity = Some(v.clamp(0.2, 3.0));
    }
    save(&s)?;
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_defaults() {
        let s = Settings::default();
        let text = serde_json::to_string(&s).unwrap();
        assert_eq!(text, "{}");
        let back: Settings = serde_json::from_str(&text).unwrap();
        assert!(back.extra_jvm_args.is_empty());
    }
}
