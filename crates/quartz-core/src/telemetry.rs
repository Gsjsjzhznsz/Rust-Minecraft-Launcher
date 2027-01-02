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
const DEFAULT_INGEST_TOKEN: &str = "ift_f77e964eb0a93b85ed84c3c88a295f3fcf8bc66fe88c0fd8";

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

fn environment_obj() -> Value {
    json!({
        "device": format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
    })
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
}
