//! 实例游玩时长与最近启动时间统计模块。
//!
//! 持久化至 `<quartz_root>/playtime.json`，按实例 ID（或版本 ID）累计总游玩秒数、
//! 启动次数与最后一次游玩时间戳，供首页与版本页展示。

use crate::paths;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PlaytimeRecord {
    pub total_secs: u64,
    pub sessions: u64,
    pub last_played_secs: u64,
}

static ACTIVE_SESSION: Mutex<Option<(String, Instant)>> = Mutex::new(None);

fn playtime_path() -> PathBuf {
    paths::game_root().join("playtime.json")
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// 读取全部实例游玩时长记录。
pub fn get_all_playtime() -> BTreeMap<String, PlaytimeRecord> {
    let path = playtime_path();
    let Ok(text) = std::fs::read_to_string(&path) else {
        return BTreeMap::new();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

fn save_all_playtime(map: &BTreeMap<String, PlaytimeRecord>) {
    let path = playtime_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(text) = serde_json::to_string_pretty(map) {
        let _ = std::fs::write(&path, text);
    }
}

/// 标记实例启动：立即更新最后游玩时间与会话数，并在内存中开始计时。
pub fn record_session_start(instance_key: &str) {
    let key = instance_key.trim();
    if key.is_empty() {
        return;
    }
    let mut map = get_all_playtime();
    let entry = map.entry(key.to_string()).or_default();
    entry.sessions = entry.sessions.saturating_add(1);
    entry.last_played_secs = now_unix_secs();
    save_all_playtime(&map);

    if let Ok(mut guard) = ACTIVE_SESSION.lock() {
        *guard = Some((key.to_string(), Instant::now()));
    }
}

/// 标记当前会话结束：把本次运行时长累加进 `total_secs` 并落盘。
pub fn record_session_end() -> Option<(String, u64)> {
    let active = ACTIVE_SESSION
        .lock()
        .ok()
        .and_then(|mut guard| guard.take())?;
    let (key, started) = active;
    let elapsed = started.elapsed().as_secs();
    let mut map = get_all_playtime();
    let entry = map.entry(key.clone()).or_default();
    entry.total_secs = entry.total_secs.saturating_add(elapsed);
    entry.last_played_secs = now_unix_secs();
    save_all_playtime(&map);
    Some((key, elapsed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playtime_session_start_end_persists_and_accumulates() {
        let prev = std::env::var_os("QUARTZ_HOME");
        let tmp = std::env::temp_dir().join(format!("qz-playtime-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::env::set_var("QUARTZ_HOME", &tmp);
        crate::paths::set_runtime_root(tmp.clone());

        record_session_start("inst-1.21.4");
        let after_start = get_all_playtime();
        assert_eq!(after_start["inst-1.21.4"].sessions, 1);
        assert!(after_start["inst-1.21.4"].last_played_secs > 0);

        let ended = record_session_end();
        assert!(ended.is_some());
        assert_eq!(ended.unwrap().0, "inst-1.21.4");

        if let Some(p) = prev {
            std::env::set_var("QUARTZ_HOME", p);
        } else {
            std::env::remove_var("QUARTZ_HOME");
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
