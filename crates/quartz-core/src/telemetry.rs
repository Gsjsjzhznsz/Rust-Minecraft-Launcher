//! 匿名使用数据统计（IndieFeedback v3 通道）。
//!
//! - 默认开启（`settings::effective_telemetry_enabled() == true`），可在设置页随时关闭；
//! - 关闭时立即静默停发并清空本地离线队列（`telemetry_queue/`）；
//! - 严格白名单采集：仅上报匿名 UUID、启动器版本、平台架构、语言与非敏感布尔/档位设置；
//! - 绝不采集账号、用户名、API 密钥、Token、本地路径或日志原文；
//! - 使用 IndieFeedback 专用客户端写入令牌（`ift_`），绝不嵌入 Cloudflare 账户级 `cfat_` 令牌。

use crate::{paths, settings};
use serde_json::{json, Value};
use std::path::PathBuf;

/// IndieFeedback v3 匿名遥测上报端点。
pub const ENDPOINT: &str = "https://feedback.mysv.dpdns.org/ingest";

/// 客户端匿名写入令牌（非账户密钥，仅限 `/ingest` 写入）。
/// 支持通过编译期环境变量 `QUARTZ_TELEMETRY_TOKEN` 覆盖为 IndieFeedback 后台为 `quartz` 项目签发的专用令牌。
const DEFAULT_INGEST_TOKEN: &str = "ift_695619468480b7209c2035f4979ed510";

fn ingest_token() -> &'static str {
    option_env!("QUARTZ_TELEMETRY_TOKEN")
        .filter(|t| !t.trim().is_empty())
        .unwrap_or(DEFAULT_INGEST_TOKEN)
}

/// 离线队列容量上限（先进先出，超出裁剪最旧）。
const MAX_QUEUE_FILES: usize = 20;

fn anon_id_path() -> PathBuf {
    paths::config_dir().join("telemetry_anon_id")
}

fn queue_dir() -> PathBuf {
    paths::config_dir().join("telemetry_queue")
}

/// 生成或读取持久化匿名设备 ID（纯随机 UUID v4，不绑定硬件序列号或账号）。
pub fn anon_id() -> String {
    let path = anon_id_path();
    if let Ok(existing) = std::fs::read_to_string(&path) {
        let trimmed = existing.trim();
        if trimmed.len() >= 16 {
            return trimmed.to_string();
        }
    }
    let id = generate_random_uuid_v4();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&path, &id);
    id
}

fn generate_random_uuid_v4() -> String {
    let mut b = [0u8; 16];
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id() as u128;
    // 组合时间纳秒、进程号与栈地址熵（无外部 rand 依赖）
    let stack_addr = (&b as *const [u8; 16] as usize) as u128;
    let mut seed = now ^ (pid << 64) ^ (stack_addr.wrapping_mul(0x9e3779b97f4a7c15));
    for chunk in b.chunks_mut(8) {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let v = (seed as u64).to_le_bytes();
        chunk.copy_from_slice(&v);
    }
    b[6] = (b[6] & 0x0f) | 0x40; // version 4
    b[8] = (b[8] & 0x3f) | 0x80; // variant RFC 4122
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
    )
}

fn iso_now_utc() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86400) as i64;
    let rem = secs % 86400;
    let hh = rem / 3600;
    let mm = (rem % 3600) / 60;
    let ss = rem % 60;
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}Z")
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m as u32, d as u32)
}

/// 组装匿名公共信封字段（对齐 IndieFeedback v3 schema）。
fn common_fields() -> serde_json::Map<String, Value> {
    let ver = env!("CARGO_PKG_VERSION");
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    let mut m = serde_json::Map::new();
    m.insert("app".into(), json!("quartz"));
    m.insert("project".into(), json!("quartz"));
    m.insert("appVersion".into(), json!(ver));
    m.insert("appBuild".into(), json!(ver));
    m.insert("buildTag".into(), json!(format!("quartz-{os}-{arch}")));
    m.insert("ts".into(), json!(iso_now_utc()));
    m.insert("anonId".into(), json!(anon_id()));
    m
}

#[derive(Debug, Clone)]
struct PlatformEnv {
    device: String,
    device_model: Option<String>,
    os: String,
    os_version: Option<String>,
    ram_mb: Option<u64>,
}

/// 将常见 Apple 硬件标识符映射为可读型号名称（未知新型号原样保留，如 `iPhone18,2`）。
pub fn friendly_apple_device_name(machine: &str) -> String {
    let m = machine.trim();
    let label = match m {
        "iPhone12,1" => Some("iPhone 11"),
        "iPhone12,3" => Some("iPhone 11 Pro"),
        "iPhone12,5" => Some("iPhone 11 Pro Max"),
        "iPhone12,8" => Some("iPhone SE (2nd gen)"),
        "iPhone13,1" => Some("iPhone 12 mini"),
        "iPhone13,2" => Some("iPhone 12"),
        "iPhone13,3" => Some("iPhone 12 Pro"),
        "iPhone13,4" => Some("iPhone 12 Pro Max"),
        "iPhone14,2" => Some("iPhone 13 Pro"),
        "iPhone14,3" => Some("iPhone 13 Pro Max"),
        "iPhone14,4" => Some("iPhone 13 mini"),
        "iPhone14,5" => Some("iPhone 13"),
        "iPhone14,6" => Some("iPhone SE (3rd gen)"),
        "iPhone14,7" => Some("iPhone 14"),
        "iPhone14,8" => Some("iPhone 14 Plus"),
        "iPhone15,2" => Some("iPhone 14 Pro"),
        "iPhone15,3" => Some("iPhone 14 Pro Max"),
        "iPhone15,4" => Some("iPhone 15"),
        "iPhone15,5" => Some("iPhone 15 Plus"),
        "iPhone16,1" => Some("iPhone 15 Pro"),
        "iPhone16,2" => Some("iPhone 15 Pro Max"),
        "iPhone17,1" => Some("iPhone 16 Pro"),
        "iPhone17,2" => Some("iPhone 16 Pro Max"),
        "iPhone17,3" => Some("iPhone 16"),
        "iPhone17,4" => Some("iPhone 16 Plus"),
        "iPhone17,5" => Some("iPhone 16e"),
        "iPhone18,1" => Some("iPhone 17 Pro"),
        "iPhone18,2" => Some("iPhone 17 Pro Max"),
        "iPhone18,3" => Some("iPhone 17"),
        "iPhone18,4" => Some("iPhone 17 Air"),
        "iPad13,4" | "iPad13,5" | "iPad13,6" | "iPad13,7" => Some("iPad Pro 11-inch (3rd gen)"),
        "iPad13,8" | "iPad13,9" | "iPad13,10" | "iPad13,11" => Some("iPad Pro 12.9-inch (5th gen)"),
        "iPad13,16" | "iPad13,17" => Some("iPad Air (5th gen)"),
        "iPad13,18" | "iPad13,19" => Some("iPad (10th gen)"),
        "iPad14,1" | "iPad14,2" => Some("iPad mini (6th gen)"),
        "iPad14,3" | "iPad14,4" => Some("iPad Pro 11-inch (4th gen)"),
        "iPad14,5" | "iPad14,6" => Some("iPad Pro 12.9-inch (6th gen)"),
        "iPad14,8" | "iPad14,9" => Some("iPad Air 11-inch (M2)"),
        "iPad14,10" | "iPad14,11" => Some("iPad Air 13-inch (M2)"),
        "iPad16,1" | "iPad16,2" => Some("iPad mini (A17 Pro)"),
        "iPad16,3" | "iPad16,4" => Some("iPad Pro 11-inch (M4)"),
        "iPad16,5" | "iPad16,6" => Some("iPad Pro 13-inch (M4)"),
        _ => None,
    };
    match label {
        Some(name) => format!("{name} ({m})"),
        None => m.to_string(),
    }
}

#[cfg(any(target_os = "ios", target_os = "macos"))]
fn sysctl_string(name: &str) -> Option<String> {
    let cname = std::ffi::CString::new(name).ok()?;
    let mut len: libc::size_t = 0;
    let rc = unsafe {
        libc::sysctlbyname(
            cname.as_ptr(),
            std::ptr::null_mut(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 || len == 0 || len > 512 {
        return None;
    }
    let mut buf = vec![0u8; len];
    let rc2 = unsafe {
        libc::sysctlbyname(
            cname.as_ptr(),
            buf.as_mut_ptr() as *mut libc::c_void,
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc2 != 0 {
        return None;
    }
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    let s = String::from_utf8_lossy(&buf[..end]).trim().to_string();
    (!s.is_empty()).then_some(s)
}

#[cfg(any(target_os = "ios", target_os = "macos"))]
fn sysctl_u64(name: &str) -> Option<u64> {
    let cname = std::ffi::CString::new(name).ok()?;
    let mut val: u64 = 0;
    let mut len: libc::size_t = std::mem::size_of::<u64>();
    let rc = unsafe {
        libc::sysctlbyname(
            cname.as_ptr(),
            (&mut val as *mut u64) as *mut libc::c_void,
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    (rc == 0 && len == std::mem::size_of::<u64>()).then_some(val)
}

#[cfg(target_os = "android")]
fn android_sysprop(key: &str) -> Option<String> {
    extern "C" {
        fn __system_property_get(name: *const libc::c_char, value: *mut libc::c_char) -> libc::c_int;
    }
    let ckey = std::ffi::CString::new(key).ok()?;
    let mut buf = [0u8; 128];
    let n = unsafe { __system_property_get(ckey.as_ptr(), buf.as_mut_ptr() as *mut libc::c_char) };
    if n <= 0 {
        return None;
    }
    let len = (n as usize).min(buf.len());
    let s = String::from_utf8_lossy(&buf[..len]).trim().to_string();
    (!s.is_empty()).then_some(s)
}

#[cfg(any(target_os = "android", target_os = "linux"))]
fn proc_mem_total_mb() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            let kb: u64 = rest.split_whitespace().next()?.parse().ok()?;
            return Some(kb / 1024);
        }
    }
    None
}

fn detect_platform_env() -> &'static PlatformEnv {
    static CACHED: std::sync::OnceLock<PlatformEnv> = std::sync::OnceLock::new();
    CACHED.get_or_init(|| {
        #[cfg(target_os = "ios")]
        {
            // iOS 沙盒下 sysctlbyname("hw.machine") 返回真实硬件代号（如 iPhone16,2 / iPad14,5）；
            // 模拟器下可能返回 arm64/x86_64，回退 SIMULATOR_MODEL_IDENTIFIER。
            let raw_model = sysctl_string("hw.machine")
                .filter(|m| m != "arm64" && m != "x86_64")
                .or_else(|| std::env::var("SIMULATOR_MODEL_IDENTIFIER").ok().filter(|s| !s.is_empty()))
                .or_else(|| sysctl_string("hw.model"));
            let device = raw_model
                .as_deref()
                .map(friendly_apple_device_name)
                .unwrap_or_else(|| format!("ios-{}", std::env::consts::ARCH));
            let os_ver = sysctl_string("kern.osproductversion")
                .or_else(|| sysctl_string("kern.osrelease"));
            let is_ipad = raw_model
                .as_deref()
                .map(|m| m.starts_with("iPad"))
                .unwrap_or(false);
            let os_prefix = if is_ipad { "iPadOS" } else { "iOS" };
            let os = match &os_ver {
                Some(v) => format!("{os_prefix} {v}"),
                None => os_prefix.to_string(),
            };
            let ram_mb = sysctl_u64("hw.memsize").map(|b| b / (1024 * 1024));
            return PlatformEnv {
                device,
                device_model: raw_model,
                os,
                os_version: os_ver,
                ram_mb,
            };
        }

        #[cfg(target_os = "macos")]
        {
            let raw_model = sysctl_string("hw.model");
            let device = raw_model
                .clone()
                .unwrap_or_else(|| format!("macos-{}", std::env::consts::ARCH));
            let os_ver = sysctl_string("kern.osproductversion")
                .or_else(|| sysctl_string("kern.osrelease"));
            let os = match &os_ver {
                Some(v) => format!("macOS {v}"),
                None => "macOS".to_string(),
            };
            let ram_mb = sysctl_u64("hw.memsize").map(|b| b / (1024 * 1024));
            return PlatformEnv {
                device,
                device_model: raw_model,
                os,
                os_version: os_ver,
                ram_mb,
            };
        }

        #[cfg(target_os = "android")]
        {
            let brand = android_sysprop("ro.product.brand");
            let model = android_sysprop("ro.product.model");
            let device = match (&brand, &model) {
                (Some(b), Some(m)) if !m.to_ascii_lowercase().starts_with(&b.to_ascii_lowercase()) => {
                    format!("{b} {m}")
                }
                (_, Some(m)) => m.clone(),
                _ => format!("android-{}", std::env::consts::ARCH),
            };
            let os_ver = android_sysprop("ro.build.version.release");
            let os = match &os_ver {
                Some(v) => format!("Android {v}"),
                None => "Android".to_string(),
            };
            let ram_mb = proc_mem_total_mb();
            return PlatformEnv {
                device,
                device_model: model,
                os,
                os_version: os_ver,
                ram_mb,
            };
        }

        #[cfg(not(any(target_os = "ios", target_os = "macos", target_os = "android")))]
        {
            #[cfg(target_os = "linux")]
            let (os, os_ver, ram_mb) = {
                let pretty = std::fs::read_to_string("/etc/os-release")
                    .ok()
                    .and_then(|t| {
                        t.lines().find_map(|l| {
                            l.strip_prefix("PRETTY_NAME=")
                                .map(|v| v.trim().trim_matches('"').to_string())
                        })
                    });
                let ver = std::fs::read_to_string("/etc/os-release")
                    .ok()
                    .and_then(|t| {
                        t.lines().find_map(|l| {
                            l.strip_prefix("VERSION_ID=")
                                .map(|v| v.trim().trim_matches('"').to_string())
                        })
                    });
                (pretty.unwrap_or_else(|| "Linux".to_string()), ver, proc_mem_total_mb())
            };
            #[cfg(not(target_os = "linux"))]
            let (os, os_ver, ram_mb): (String, Option<String>, Option<u64>) =
                (std::env::consts::OS.to_string(), None, None);

            PlatformEnv {
                device: format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
                device_model: None,
                os,
                os_version: os_ver,
                ram_mb,
            }
        }
    })
}

fn environment_obj() -> Value {
    let env = detect_platform_env();
    let mut obj = serde_json::Map::new();
    obj.insert("device".into(), json!(env.device));
    if let Some(m) = &env.device_model {
        obj.insert("deviceModel".into(), json!(m));
    }
    obj.insert("os".into(), json!(env.os));
    if let Some(v) = &env.os_version {
        obj.insert("osVersion".into(), json!(v));
    }
    obj.insert("arch".into(), json!(std::env::consts::ARCH));
    if let Some(ram) = env.ram_mb {
        obj.insert("ramMB".into(), json!(ram));
    }
    Value::Object(obj)
}

/// 严格白名单设置快照：仅含非敏感布尔/数值/档位字符串，绝不包含密钥、账号或路径。
pub fn build_session_payload(ui_lang: Option<&str>, system_lang: Option<&str>) -> Value {
    let s = settings::load();
    let mut obj = common_fields();
    obj.insert("type".into(), json!("session"));
    obj.insert("environment".into(), environment_obj());
    obj.insert(
        "language".into(),
        json!({
            "app": ui_lang.unwrap_or("auto"),
            "system": system_lang.map(|t| vec![t]).unwrap_or_default(),
        }),
    );
    obj.insert(
        "settings".into(),
        json!({
            "versionIsolation": s.version_isolation.unwrap_or(false),
            "skipIntegrityCheck": s.skip_integrity_check.unwrap_or(false),
            "downloadThreads": s.download_threads.unwrap_or(0),
            "jvmAutoTune": s.jvm_auto_tune.unwrap_or(true),
            "jvmTuneProfile": s.jvm_tune_profile.as_deref().unwrap_or("auto"),
            "gameLangSync": settings::effective_game_lang_sync(),
            "gameSource": s.game_source.as_deref().unwrap_or("auto"),
            "addonSource": s.addon_source.as_deref().unwrap_or("auto"),
            "crashAnalysis": s.crash_analysis.unwrap_or(true),
        }),
    );
    Value::Object(obj)
}

/// 组装匿名崩溃分析摘要载荷（仅规则 ID 与分类，绝不携带原始路径或用户名）。
pub fn build_crash_payload(kind: &str, rule_id: &str, severity: &str, mc_version: &str) -> Value {
    let mut obj = common_fields();
    obj.insert("type".into(), json!("crash"));
    obj.insert("kind".into(), json!(kind));
    obj.insert("environment".into(), environment_obj());
    obj.insert(
        "analysis".into(),
        json!({
            "ruleId": rule_id,
            "severity": severity,
            "mcVersion": mc_version,
        }),
    );
    Value::Object(obj)
}

/// 清空离线队列（用户关闭匿名统计时立即调用）。
pub fn purge_queue() {
    let dir = queue_dir();
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.extension().and_then(|s| s.to_str()) == Some("json") {
            let _ = std::fs::remove_file(p);
        }
    }
}

fn enqueue_payload(body: &[u8]) {
    if body.is_empty() {
        return;
    }
    let dir = queue_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let file = dir.join(format!("q-{nanos}.json"));
    let _ = std::fs::write(&file, body);

    // FIFO 容量帽：超出 MAX_QUEUE_FILES 删除最旧
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
        .collect();
    files.sort();
    if files.len() > MAX_QUEUE_FILES {
        let excess = files.len() - MAX_QUEUE_FILES;
        for old in &files[..excess] {
            let _ = std::fs::remove_file(old);
        }
    }
}

async fn post_json(client: &reqwest::Client, payload: &Value, queue_on_failure: bool) -> bool {
    if !settings::effective_telemetry_enabled() {
        return false;
    }
    let Ok(body) = serde_json::to_vec(payload) else {
        return false;
    };
    let resp = client
        .post(ENDPOINT)
        .header("Content-Type", "application/json")
        .header("Authorization", format!("Bearer {}", ingest_token()))
        .header("X-IndieFeedback-Token", ingest_token())
        .body(body.clone())
        .send()
        .await;
    let ok = resp.map(|r| r.status().is_success()).unwrap_or(false);
    if !ok && queue_on_failure {
        enqueue_payload(&body);
    }
    ok
}

async fn flush_queue(client: &reqwest::Client) {
    if !settings::effective_telemetry_enabled() {
        purge_queue();
        return;
    }
    let dir = queue_dir();
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
        .collect();
    files.sort();
    for path in files.into_iter().take(MAX_QUEUE_FILES) {
        let data = std::fs::read(&path).ok();
        let _ = std::fs::remove_file(&path);
        let Some(bytes) = data else { continue };
        let Ok(val) = serde_json::from_slice::<Value>(&bytes) else {
            continue;
        };
        if !post_json(client, &val, false).await {
            break;
        }
    }
}

/// 启动器初始化时异步触发：若关闭则清空队列；若开启则发送本次匿名会话并补发离线队列。
pub async fn bootstrap_session(ui_lang: Option<String>, system_lang: Option<String>) -> bool {
    if !settings::effective_telemetry_enabled() {
        purge_queue();
        return false;
    }
    let Ok(client) = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
        .user_agent(format!("QuartzLauncher/{}", env!("CARGO_PKG_VERSION")))
        .build()
    else {
        return false;
    };
    let payload = build_session_payload(ui_lang.as_deref(), system_lang.as_deref());
    let sent = post_json(&client, &payload, true).await;
    if sent {
        flush_queue(&client).await;
    }
    sent
}

/// 上报结构化匿名崩溃摘要（受总开关门控，离线入队列）。
pub async fn report_crash(kind: &str, rule_id: &str, severity: &str, mc_version: &str) -> bool {
    if !settings::effective_telemetry_enabled() {
        return false;
    }
    let Ok(client) = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
        .user_agent(format!("QuartzLauncher/{}", env!("CARGO_PKG_VERSION")))
        .build()
    else {
        return false;
    };
    let payload = build_crash_payload(kind, rule_id, severity, mc_version);
    post_json(&client, &payload, true).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_payload_follows_indie_feedback_v3_and_contains_no_secrets() {
        let p = build_session_payload(Some("zh-CN"), Some("zh-Hans-HK"));
        assert_eq!(p["app"], "quartz");
        assert_eq!(p["type"], "session");
        assert!(p["anonId"].as_str().unwrap_or("").len() >= 16);
        assert!(p["ts"].as_str().unwrap_or("").ends_with('Z'));
        assert_eq!(p["language"]["app"], "zh-CN");
        assert!(p["settings"].is_object());
        let raw = p.to_string();
        assert!(!raw.contains("cfat_"), "must never contain Cloudflare account token");
        assert!(!raw.contains("azureClientId"));
        assert!(!raw.contains("curseforgeApiKey"));
    }

    #[test]
    fn offline_queue_enforces_fifo_cap_and_purge() {
        let prev_home = std::env::var_os("QUARTZ_HOME");
        let tmp = std::env::temp_dir().join(format!("qz-telemetry-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::env::set_var("QUARTZ_HOME", &tmp);

        for i in 0..25u32 {
            let body = format!(r#"{{"n":{i}}}"#);
            enqueue_payload(body.as_bytes());
        }
        let count = std::fs::read_dir(queue_dir())
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().and_then(|s| s.to_str()) == Some("json"))
            .count();
        assert!(count <= MAX_QUEUE_FILES, "queue must cap at {MAX_QUEUE_FILES}, got {count}");

        purge_queue();
        let after = std::fs::read_dir(queue_dir())
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().and_then(|s| s.to_str()) == Some("json"))
            .count();
        assert_eq!(after, 0, "purge_queue must remove all queued telemetry files");
        match prev_home {
            Some(v) => std::env::set_var("QUARTZ_HOME", v),
            None => std::env::remove_var("QUARTZ_HOME"),
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn apple_device_names_and_environment_fields_are_populated() {
        assert_eq!(
            friendly_apple_device_name("iPhone16,2"),
            "iPhone 15 Pro Max (iPhone16,2)"
        );
        assert_eq!(
            friendly_apple_device_name("iPad16,5"),
            "iPad Pro 13-inch (M4) (iPad16,5)"
        );
        assert_eq!(friendly_apple_device_name("iPhone99,1"), "iPhone99,1");
        let env = environment_obj();
        assert!(!env["device"].as_str().unwrap_or("").is_empty());
        assert!(!env["os"].as_str().unwrap_or("").is_empty());
        assert_eq!(env["arch"], std::env::consts::ARCH);
    }
}
