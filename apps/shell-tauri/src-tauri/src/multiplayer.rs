//! 多人联机后端：进程内纯 Rust EasyTier 用户态核心（`no_tun` + `smoltcp` + `port_forward`）。
//!
//! 架构（iOS / Android / Desktop 全平台统一）：
//! - 不再下载外部 `easytier-core` 二进制，也不使用 `Command::new().spawn()` 拉起子进程；
//! - 直接在应用进程内通过 `easytier::instance_manager::NetworkInstanceManager` 运行用户态组网，
//!   全程无需 `fork`/`exec`、无需 JIT、无需 root 或 iOS `NEPacketTunnelProvider`（VPN）权限；
//! - `--no-tun` + `use_smoltcp = true` + `port_forward` 将本机 `127.0.0.1:<local_port>`
//!   转发至虚拟网络中的 `<host_vip>:<game_port>`，Minecraft Java 版直接连接 `127.0.0.1:<local_port>` 即可。

use easytier::{
    common::config::{ConfigFileControl, TomlConfigLoader},
    instance_manager::NetworkInstanceManager,
};
use quartz_core::instance::DownloadProgress;
use quartz_core::paths;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use tauri::Emitter;

/// 内置 EasyTier Rust 用户态核心版本（与 Cargo.toml tag 保持一致）。
const MP_VERSION: &str = "2.6.4 (Rust 用户态内置)";
const LOG_FILE: &str = "easytier.log";
/// 状态页返回的日志行数。
const TAIL_LINES: usize = 14;

static INSTANCE_MANAGER: LazyLock<NetworkInstanceManager> =
    LazyLock::new(NetworkInstanceManager::new);

struct ActiveInstance {
    generation: u64,
    has_port_forward: bool,
}

static ACTIVE_INST: Mutex<Option<ActiveInstance>> = Mutex::new(None);
static MP_GENERATION: AtomicU64 = AtomicU64::new(0);
static LAST_CFG: Mutex<Option<MpConfig>> = Mutex::new(None);

fn mp_dir() -> PathBuf {
    paths::runtime_dir().join("multiplayer")
}

fn log_path() -> PathBuf {
    mp_dir().join(LOG_FILE)
}

fn append_log(line: &str) {
    let dir = mp_dir();
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path())
    {
        let _ = writeln!(f, "{line}");
    }
}

/// 联机配置（UI 表单提交；Deserialize 供 Tauri command 参数注入）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MpConfig {
    /// 初始对端（公共中继或房主直连地址），如 tcp://public.easytier.top:11010。
    pub peer: String,
    /// 网络名称（同一网络必一致）。
    pub network_name: String,
    /// 网络密码（同一网络必一致）。
    pub network_secret: String,
    /// 房主虚拟 IP（如 10.144.144.1）。
    pub host_vip: String,
    /// 房主游戏端口（MC 25565；LAN 世界端口见房主游戏内提示）。
    pub game_port: u16,
    /// 本机监听端口（游戏内直连 127.0.0.1:<local_port>）。
    pub local_port: u16,
    /// 同时转发 UDP（Geyser/基岩互通等场景）。
    pub enable_udp: bool,
}

/// 联机状态（UI 状态行数据源）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MpStatus {
    pub core_installed: bool,
    pub core_version: Option<String>,
    pub core_path: String,
    pub running: bool,
    pub pid: Option<u32>,
    /// 已组网对端数。
    pub peers: usize,
    /// TCP 端口转发是否已就位。
    pub forwarded: bool,
    /// 最近一条错误行（无则 null）。
    pub error: Option<String>,
    pub log_tail: Vec<String>,
}

fn read_log_lines() -> Vec<String> {
    std::fs::read_to_string(log_path())
        .map(|s| s.lines().map(|l| l.to_string()).collect())
        .unwrap_or_default()
}

/// 转义 TOML 基本字符串，避免用户输入引号或反斜杠破坏配置。
fn toml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// 组装 EasyTier 用户态 TOML 配置（`no_tun = true` + `use_smoltcp = true` + `port_forward`）。
pub fn build_easytier_toml(cfg: &MpConfig) -> String {
    let bind = format!("127.0.0.1:{}", cfg.local_port);
    let dst = format!("{}:{}", cfg.host_vip.trim(), cfg.game_port);
    let mut toml = format!(
        "instance_name = \"quartz-mp\"\n\
         dhcp = true\n\
         listeners = []\n\
         \n\
         [network_identity]\n\
         network_name = {}\n\
         network_secret = {}\n\
         \n\
         [[peer]]\n\
         uri = {}\n\
         \n\
         [[port_forward]]\n\
         bind_addr = {}\n\
         dst_addr = {}\n\
         proto = \"tcp\"\n",
        toml_escape(cfg.network_name.trim()),
        toml_escape(cfg.network_secret.trim()),
        toml_escape(cfg.peer.trim()),
        toml_escape(&bind),
        toml_escape(&dst),
    );
    if cfg.enable_udp {
        toml.push_str(&format!(
            "\n[[port_forward]]\n\
             bind_addr = {}\n\
             dst_addr = {}\n\
             proto = \"udp\"\n",
            toml_escape(&bind),
            toml_escape(&dst),
        ));
    }
    toml.push_str(
        "\n[flags]\n\
         no_tun = true\n\
         use_smoltcp = true\n\
         disable_p2p = false\n",
    );
    toml
}

/// 从 `INSTANCE_MANAGER.collect_network_infos_sync()` 提取实时运行状态、对端数与错误信息。
fn inspect_live_instance() -> (bool, usize, Option<String>) {
    let Ok(infos) = INSTANCE_MANAGER.collect_network_infos_sync() else {
        return (false, 0, None);
    };
    let Some((_id, info)) = infos.iter().next() else {
        return (false, 0, None);
    };
    let Ok(val) = serde_json::to_value(info) else {
        return (true, 0, None);
    };
    let running = val
        .get("running")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let error = val
        .get("error_msg")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    // 统计已知对端：优先读取 peer_route_pairs / routes / peers 数组长度
    let peers = if let Some(arr) = val.get("peer_route_pairs").and_then(|v| v.as_array()) {
        arr.len()
    } else if let Some(arr) = val.get("routes").and_then(|v| v.as_array()) {
        arr.len()
    } else if let Some(arr) = val.get("peers").and_then(|v| v.as_array()) {
        arr.len()
    } else {
        0
    };
    (running, peers, error)
}

/// 游戏内悬浮球联机菜单数据源 —— status 快照落 `game_root/multiplayer-status.json`。
pub fn write_status_snapshot() {
    let s = status();
    let local_port = LAST_CFG
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|c| c.local_port));
    let v = serde_json::json!({
        "running": s.running,
        "peers": s.peers,
        "forwarded": s.forwarded,
        "error": s.error,
        "localPort": local_port,
        "updatedAt": std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
    });
    let path = paths::game_root().join("multiplayer-status.json");
    if let Ok(text) = serde_json::to_string(&v) {
        let _ = std::fs::write(path, text);
    }
}

/// 组装状态（直接查询进程内 EasyTier Rust 用户态实例 + 日志尾部）。
pub fn status() -> MpStatus {
    let lines = read_log_lines();
    let active_guard = ACTIVE_INST.lock().ok();
    let has_active = active_guard.as_ref().and_then(|g| g.as_ref()).is_some();
    let has_pf = active_guard
        .as_ref()
        .and_then(|g| g.as_ref())
        .map(|a| a.has_port_forward)
        .unwrap_or(false);
    drop(active_guard);

    let (live_running, peers, live_error) = if has_active {
        inspect_live_instance()
    } else {
        (false, 0, None)
    };
    let running = has_active && live_running;
    let error = live_error.or_else(|| {
        lines
            .iter()
            .rev()
            .find(|l| l.contains("ERROR") || l.contains("失败"))
            .cloned()
    });

    MpStatus {
        core_installed: true,
        core_version: Some(MP_VERSION.to_string()),
        core_path: "builtin://easytier-rust-userspace".to_string(),
        running,
        pid: running.then(std::process::id),
        peers,
        forwarded: running && has_pf,
        error,
        log_tail: lines.iter().rev().take(TAIL_LINES).rev().cloned().collect(),
    }
}

/// 配置合法性（启动前拦截，错误直达 UI）。
fn validate(cfg: &MpConfig) -> Result<(), String> {
    if cfg.peer.trim().is_empty() {
        return Err("节点地址不能为空（如 tcp://public.easytier.top:11010）".into());
    }
    if cfg.network_name.trim().is_empty() {
        return Err("网络名称不能为空".into());
    }
    if cfg.host_vip.trim().is_empty() {
        return Err("房主虚拟 IP 不能为空（如 10.144.144.1）".into());
    }
    if cfg.game_port == 0 || cfg.local_port == 0 {
        return Err("端口必须为 1-65535".into());
    }
    Ok(())
}

/// 启动进程内 EasyTier Rust 用户态核心（iOS / Android / Desktop 全平台原生支持）。
pub fn start(cfg: &MpConfig) -> Result<(), String> {
    validate(cfg)?;

    // 若已有旧实例，先干净停止
    let _ = stop();

    let dir = mp_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("联机目录创建失败：{e}"))?;

    // 清空上次日志并写入本次启动摘要
    let _ = std::fs::write(
        log_path(),
        format!(
            "[quartz] 启动内置 EasyTier Rust 用户态核心 ({MP_VERSION})\n\
             [quartz] 节点={} 网络={} 端口转发=127.0.0.1:{} -> {}:{}{}\n",
            cfg.peer.trim(),
            cfg.network_name.trim(),
            cfg.local_port,
            cfg.host_vip.trim(),
            cfg.game_port,
            if cfg.enable_udp { " (TCP+UDP)" } else { " (TCP)" }
        ),
    );

    let toml_str = build_easytier_toml(cfg);
    let loader = TomlConfigLoader::new_from_str(&toml_str).map_err(|e| {
        let msg = format!("EasyTier 配置解析失败：{e}");
        append_log(&format!("[quartz] ERROR: {msg}"));
        msg
    })?;

    INSTANCE_MANAGER
        .run_network_instance(loader, false, ConfigFileControl::STATIC_CONFIG)
        .map_err(|e| {
            let msg = format!("EasyTier 用户态实例启动失败：{e}");
            append_log(&format!("[quartz] ERROR: {msg}"));
            msg
        })?;

    let generation = MP_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    *ACTIVE_INST.lock().map_err(|_| "联机状态锁中毒")? = Some(ActiveInstance {
        generation,
        has_port_forward: true,
    });
    if let Ok(mut last) = LAST_CFG.lock() {
        *last = Some(cfg.clone());
    }

    append_log(&format!(
        "[quartz] EasyTier 用户态核心已就绪（no-tun + smoltcp），游戏内请直连 127.0.0.1:{}",
        cfg.local_port
    ));
    write_status_snapshot();

    // 5 秒心跳刷新状态快照（供游戏内悬浮球菜单读取），代次变化或停止时退出
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_secs(5));
        let still_mine = ACTIVE_INST
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|a| a.generation == generation))
            .unwrap_or(false);
        write_status_snapshot();
        if !still_mine {
            break;
        }
    });

    Ok(())
}

/// 停止进程内 EasyTier Rust 用户态实例。
pub fn stop() -> Result<(), String> {
    let was_active = ACTIVE_INST
        .lock()
        .map_err(|_| "联机状态锁中毒")?
        .take()
        .is_some();
    let _ = INSTANCE_MANAGER.retain_network_instance(Vec::new());
    if was_active {
        append_log("[quartz] 已停止 EasyTier Rust 用户态核心");
    }
    write_status_snapshot();
    Ok(())
}

/// 兼容旧前端按钮：Rust 用户态核心已直接内置，无需下载外部二进制。
pub async fn download_core(app: tauri::AppHandle) -> Result<(), String> {
    let _ = app.emit(
        "mp://progress",
        &DownloadProgress {
            stage: "done".to_string(),
            current: 1,
            total: 1,
            percent: 100.0,
            file: format!("已内置 EasyTier {MP_VERSION}，无需下载"),
            done: true,
            error: None,
        },
    );
    Ok(())
}

/// 联机日志尾部（分享排查用）。
pub fn log_tail(max: usize) -> Vec<String> {
    let lines = read_log_lines();
    lines.iter().rev().take(max.max(1)).rev().cloned().collect()
}
