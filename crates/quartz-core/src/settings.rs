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
    /// v0.2.66 日志保留天数（自动清理口径，夹在 3..=90；None = 14 天）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub log_retention_days: Option<u32>,
    /// 详细启动日志：默认关闭；开启后 host/objc 记录完整 argv、classpath、
    /// renderer/JLI 阶段。启动失败的关键错误始终记录，不受此开关影响。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verbose_log: Option<bool>,
    /// 跳过启动前游戏文件完整性校验（默认 false = 启动前校验客户端 JAR、依赖库与资源文件并自动补全）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skip_integrity_check: Option<bool>,
    /// 用户显式删除但因仍被其他加载器实例依赖而保留在 versions/ 下的基版本 ID，
    /// 防止 import_existing_versions 刷新时立即复活被删实例。
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub dismissed_versions: Vec<String>,
    /// 实验性超分与帧生成配置（Apple MetalFX / 非 Apple FSR 3.1，默认关闭）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upscale: Option<quartz_upscale::UpscaleConfig>,
    /// v0.2.96：JVM 自动调优总开关（None = 默认开启）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub jvm_auto_tune: Option<bool>,
    /// v0.2.96：JVM 自动调优档位（"auto" | "low_mem" | "balanced" | "high_fps"，None = "auto"）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub jvm_tune_profile: Option<String>,
    /// 启动时自动同步游戏语言模式（"launcher" | "system" | "off"，None = "launcher"）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_lang_sync: Option<String>,
    /// 匿名使用数据统计开关（None = 默认开启，可在设置随时关闭）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub telemetry_enabled: Option<bool>,
}

/// 生效的下载并发数：设置 > 自动（数百并发量级，v0.2.66 对齐主流启动器）。
///
/// v0.2.42 的旧口径（CPU 核数 4..=16、手动上限 64）远低于主流启动器：
/// HMCL/PCL/FCL 对 assets/库类海量小文件普遍用数百并发（数百线程/H2 多路）
/// 才能吃满带宽 —— 资源下载慢的核心根因即并发上限过低。新口径：
/// - 手动：1..=1024（UI 提供 64/128/256/512/1024 档）；
/// - 自动：核数 × 16，夹在 64..=256（8 核机 -> 128，16 核+ -> 256）。
///
/// 高并发下的内存安全由 download.rs 流式落盘 + 大文件 Range 分片保证。
pub fn effective_download_concurrency() -> usize {
    let cfg = load().download_threads.unwrap_or(0);
    #[cfg(target_os = "ios")]
    {
        // iOS（尤其开启 VPN 时）ephemeral port 与 utun socket 表远小于桌面端，
        // 超过 64 并发极易触发 Darwin EADDRNOTAVAIL (os error 49)；配合 HTTP/2
        // 多路复用，自动 24 并发即可跑满带宽且不耗尽端口。
        if cfg > 0 {
            return (cfg as usize).clamp(1, 64);
        }
        return 24;
    }
    #[cfg(not(target_os = "ios"))]
    {
        if cfg > 0 {
            return (cfg as usize).clamp(1, 1024);
        }
        // 自动：核数 × 16，数百并发起步（对齐主流启动器 assets 下载量级）。
        std::thread::available_parallelism()
            .map(|n| n.get() * 16)
            .unwrap_or(128)
            .clamp(64, 256)
    }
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

/// 生效的日志保留天数（3..=90；未配置 = 14）。
pub fn effective_log_retention_days() -> u32 {
    load()
        .log_retention_days
        .unwrap_or(crate::eventlog::DEFAULT_RETENTION_DAYS)
        .clamp(3, 90)
}

/// 保存设置。
pub fn save(s: &Settings) -> Result<()> {
    let path = settings_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, serde_json::to_string_pretty(s)?)?;
    // v0.2.66：设置变更是启动器事件，全部入事件日志（敏感值不落盘）。
    crate::eventlog::event("SET", &format!("设置已保存：{}", summarize(s)));
    Ok(())
}

/// 设置变更摘要（不含 azure_client_id 等敏感值，只报存在性）。
fn summarize(s: &Settings) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(t) = s.download_threads {
        parts.push(format!(
            "下载线程={}",
            if t == 0 {
                "自动".into()
            } else {
                t.to_string()
            }
        ));
    }
    if let Some(v) = &s.game_source {
        parts.push(format!("游戏源={v}"));
    }
    if let Some(v) = &s.addon_source {
        parts.push(format!("资源源={v}"));
    }
    if let Some(v) = s.memory_mb {
        parts.push(format!("内存={v}MB"));
    }
    if let Some(v) = s.version_isolation {
        parts.push(format!("版本隔离={v}"));
    }
    if let Some(v) = s.skip_integrity_check {
        parts.push(format!("跳过完整性校验={v}"));
    }
    if let Some(v) = s.crash_analysis {
        parts.push(format!("崩溃分析={v}"));
    }
    if let Some(v) = s.log_retention_days {
        parts.push(format!("日志保留={v}天"));
    }
    if !s.extra_jvm_args.is_empty() {
        parts.push(format!("JVM参数={}个", s.extra_jvm_args.len()));
    }
    if s.azure_client_id.is_some() {
        parts.push("AzureID=已设置".into());
    }
    if let Some(u) = &s.upscale {
        parts.push(format!("超分={:?}/{:?}/FG={}", u.backend, u.quality, u.frame_gen));
    }
    if s.jvm_auto_tune.is_some() || s.jvm_tune_profile.is_some() {
        parts.push(format!(
            "JVM自动调优={}/{}",
            s.jvm_auto_tune.unwrap_or(true),
            s.jvm_tune_profile.as_deref().unwrap_or("auto")
        ));
    }
    if parts.is_empty() {
        "（全部默认值）".into()
    } else {
        parts.join("，")
    }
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

/// JVM 自动调优是否启用（默认 true）。
pub fn effective_jvm_auto_tune() -> bool {
    load().jvm_auto_tune.unwrap_or(true)
}

/// JVM 自动调优档位（默认 "auto"）。
pub fn effective_jvm_tune_profile() -> String {
    crate::jvm_tuner::normalize_profile(
        load().jvm_tune_profile.as_deref().unwrap_or("auto"),
    )
    .to_string()
}

/// 保存 JVM 自动调优开关与档位。
pub fn set_jvm_auto_tune(enabled: bool, profile: Option<String>) -> Result<Settings> {
    let mut s = load();
    s.jvm_auto_tune = Some(enabled);
    if let Some(p) = profile {
        s.jvm_tune_profile = Some(crate::jvm_tuner::normalize_profile(&p).to_string());
    }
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

/// 是否跳过启动前完整性校验（默认 false：执行校验与自动补全）。
pub fn skip_integrity_check() -> bool {
    load().skip_integrity_check.unwrap_or(false)
}

pub fn set_skip_integrity_check(skip: bool) -> Result<Settings> {
    let mut s = load();
    s.skip_integrity_check = Some(skip);
    save(&s)?;
    Ok(s)
}

/// 读取生效的超分与帧生成配置（默认关闭）。
pub fn effective_upscale() -> quartz_upscale::UpscaleConfig {
    load().upscale.unwrap_or_default().normalized()
}

/// 保存超分与帧生成配置。
pub fn set_upscale(cfg: quartz_upscale::UpscaleConfig) -> Result<Settings> {
    let mut s = load();
    let norm = cfg.normalized();
    s.upscale = if norm == quartz_upscale::UpscaleConfig::default() {
        None
    } else {
        Some(norm)
    };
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

/// 生效的游戏语言自动同步模式（"launcher" | "system" | "off"，默认 "launcher"）。
pub fn effective_game_lang_sync() -> String {
    match load().game_lang_sync.as_deref() {
        Some("system") => "system".to_string(),
        Some("off") => "off".to_string(),
        _ => "launcher".to_string(),
    }
}

pub fn set_game_lang_sync(mode: &str) -> Result<Settings> {
    let mut s = load();
    let norm = match mode.trim().to_ascii_lowercase().as_str() {
        "system" => "system",
        "off" => "off",
        _ => "launcher",
    };
    s.game_lang_sync = Some(norm.to_string());
    save(&s)?;
    Ok(s)
}

/// 匿名使用数据统计是否开启（默认 true，可在设置关闭）。
pub fn effective_telemetry_enabled() -> bool {
    load().telemetry_enabled.unwrap_or(true)
}

pub fn set_telemetry_enabled(enabled: bool) -> Result<Settings> {
    let mut s = load();
    s.telemetry_enabled = Some(enabled);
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
        assert_eq!(back.skip_integrity_check, None);
    }

    #[test]
    fn skip_integrity_check_roundtrip() {
        let s = Settings {
            skip_integrity_check: Some(true),
            ..Settings::default()
        };
        let text = serde_json::to_string(&s).unwrap();
        assert!(text.contains("\"skipIntegrityCheck\":true"));
        let back: Settings = serde_json::from_str(&text).unwrap();
        assert_eq!(back.skip_integrity_check, Some(true));
    }
}
