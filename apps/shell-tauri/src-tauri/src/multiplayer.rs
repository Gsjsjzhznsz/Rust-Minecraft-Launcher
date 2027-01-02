//! 多人联机后端：进程内纯 Rust EasyTier 用户态核心（`no_tun` + `smoltcp` + `proxy_network` / `port_forward`）。
//!
//! 架构（iOS / Android / Desktop 全平台统一）：
//! - 不下载外部 `easytier-core` 二进制，不使用 `Command::new().spawn()` 拉起子进程；
//! - 直接在应用进程内通过 `easytier::instance_manager::NetworkInstanceManager` 运行用户态组网，
//!   全程无需 `fork`/`exec`、无需 JIT、无需 root 或 iOS `NEPacketTunnelProvider`（VPN）权限；
//! - **一键联机码模式（`QZ-XXXX-XXXX`）**：
//!   - 邀请码内嵌 20-bit 随机房间号 + 16-bit 房主局域网端口 + 4-bit 校验和（Crockford Base32，共 8 字符），
//!     无需中心匹配服务器；
//!   - 房主节点配置 `ipv4 = "10.144.144.1/24"` + `[[proxy_network]] cidr = "127.0.0.1/32" mapped_cidr = "10.144.145.1/32"`，
//!     将本机 MC 局域网端口映射进虚拟网；
//!   - 访客节点解析联机码后配置 `[[port_forward]] bind_addr = "127.0.0.1:<local_port>" dst_addr = "10.144.145.1:<host_port>"`，
//!     游戏内直连 `127.0.0.1:<local_port>` 即可进入房主世界；
//! - **高级手动模式**：支持自定义中继节点、网络名/密码、房主虚拟 IP 与 TCP/UDP 端口转发。

use easytier::{
    common::config::{ConfigFileControl, TomlConfigLoader},
    instance_manager::NetworkInstanceManager,
};
use quartz_core::paths;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

/// 内置 EasyTier Rust 用户态核心版本（与 Cargo.toml tag 保持一致）。
const MP_VERSION: &str = "2.6.4 (Rust 用户态内置)";
const LOG_FILE: &str = "easytier.log";
/// 状态页返回的日志行数。
const TAIL_LINES: usize = 14;
/// 默认 EasyTier 公共中继节点。
pub const DEFAULT_RELAY_PEER: &str = "tcp://public.easytier.top:11010";
/// 房主本机 127.0.0.1/32 在虚拟网络中的映射 IP（proxy_network mapped_cidr）。
const HOST_LOOPBACK_MAPPED_IP: &str = "10.144.145.1";
/// Crockford Base32 字符表（去除易混淆的 0/O/1/I）。
const INVITE_ALPHABET: &[u8; 32] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";

static INSTANCE_MANAGER: LazyLock<NetworkInstanceManager> =
    LazyLock::new(NetworkInstanceManager::new);

struct ActiveInstance {
    generation: u64,
    has_port_forward: bool,
    local_port: u16,
    room: Option<RoomSession>,
}

static ACTIVE_INST: Mutex<Option<ActiveInstance>> = Mutex::new(None);
static MP_GENERATION: AtomicU64 = AtomicU64::new(0);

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

/// 一键联机房间会话（房主或访客）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomSession {
    /// `"host"` 或 `"guest"`
    pub role: String,
    /// 联机码，如 `QZ-7K4M-9P2X`
    pub invite_code: String,
    /// 房主局域网游戏端口
    pub host_port: u16,
    /// 本机端口（房主为 `host_port`，访客为本机转发端口）
    pub local_port: u16,
    /// 游戏内直连地址（`127.0.0.1:<local_port>`）
    pub join_address: String,
    /// 使用的中继节点地址
    pub relay_peer: String,
    /// EasyTier 虚拟网络名
    pub network_name: String,
}

/// 局域网端口自动探测结果。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LanPortProbe {
    pub detected: bool,
    pub port: Option<u16>,
    pub log_path: Option<String>,
    pub hint: String,
}

/// 高级手动模式联机配置。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MpConfig {
    /// 初始对端（公共中继或房主直连地址），如 `tcp://public.easytier.top:11010`。
    pub peer: String,
    /// 网络名称（同一网络必一致）。
    pub network_name: String,
    /// 网络密码（同一网络必一致）。
    pub network_secret: String,
    /// 房主虚拟 IP（如 `10.144.144.1` 或 `10.144.145.1`）。
    pub host_vip: String,
    /// 房主游戏端口（MC 25565；LAN 世界端口见房主游戏内提示）。
    pub game_port: u16,
    /// 本机监听端口（游戏内直连 `127.0.0.1:<local_port>`）。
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
    /// 端口转发是否已就位。
    pub forwarded: bool,
    /// 当前一键联机会话（若处于房间模式）。
    pub session: Option<RoomSession>,
    /// 最近一条错误行（无则 null）。
    pub error: Option<String>,
    pub log_tail: Vec<String>,
}

/// 解析后的联机码结构。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedInvite {
    pub room_id: u32,
    pub host_port: u16,
    pub network_name: String,
    pub network_secret: String,
    pub canonical_code: String,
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

fn checksum4(room_id: u32, port: u16) -> u8 {
    let mut x = (room_id ^ ((port as u32) << 4) ^ 0x5A3C9) & 0xF_FFFF;
    let mut acc = 0u8;
    for _ in 0..5 {
        acc ^= (x & 0xF) as u8;
        x >>= 4;
    }
    acc & 0xF
}

fn derive_network_identity(room_id: u32, host_port: u16) -> (String, String) {
    let rid = room_id & 0xF_FFFF;
    let network_name = format!("quartz-lan-{rid:05x}");
    let network_secret = format!("qz-sec-{:05x}-{host_port:04x}", rid ^ 0xA5A5A);
    (network_name, network_secret)
}

/// 生成随机 20-bit 房间号（无额外随机数依赖，基于纳秒时间戳 + 进程 PID + 递增计数器混合）。
fn next_room_id() -> u32 {
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9E37_79B9_7F4A_7C15);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id() as u64;
    let mut z = nanos ^ seq.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ pid.rotate_left(17);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    let rid = (z as u32) & 0xF_FFFF;
    if rid == 0 { 0x1_2345 } else { rid }
}

/// 根据房间号与房主局域网端口编码联机码 `QZ-XXXX-XXXX`。
pub fn generate_invite_code(room_id: u32, host_port: u16) -> String {
    let rid = room_id & 0xF_FFFF;
    let chk = checksum4(rid, host_port) as u64;
    let packed: u64 = ((rid as u64) << 20) | ((host_port as u64) << 4) | chk;
    let mut chars = [b' '; 8];
    for i in 0..8 {
        let shift = (7 - i) * 5;
        let idx = ((packed >> shift) & 0x1F) as usize;
        chars[i] = INVITE_ALPHABET[idx];
    }
    format!(
        "QZ-{}-{}",
        std::str::from_utf8(&chars[0..4]).unwrap(),
        std::str::from_utf8(&chars[4..8]).unwrap()
    )
}

/// 解析并校验联机码（支持大小写、省略 `QZ-` 前缀或短横线）。
pub fn parse_invite_code(code: &str) -> Result<ParsedInvite, String> {
    let cleaned: String = code
        .trim()
        .to_ascii_uppercase()
        .chars()
        .filter(|c| *c != '-' && !c.is_whitespace())
        .collect();
    let body = cleaned.strip_prefix("QZ").unwrap_or(&cleaned);
    if body.len() != 8 {
        return Err(format!(
            "联机码格式错误，应为 QZ-XXXX-XXXX（当前有效字符 {} 位）",
            body.len()
        ));
    }
    let mut packed: u64 = 0;
    for b in body.bytes() {
        let pos = INVITE_ALPHABET
            .iter()
            .position(|&c| c == b)
            .ok_or_else(|| format!("联机码包含无效字符：{}", b as char))?;
        packed = (packed << 5) | (pos as u64);
    }
    let room_id = ((packed >> 20) & 0xF_FFFF) as u32;
    let host_port = ((packed >> 4) & 0xFFFF) as u16;
    let chk = (packed & 0xF) as u8;
    if checksum4(room_id, host_port) != chk {
        return Err("联机码校验失败，请检查是否输入有误".into());
    }
    if host_port == 0 {
        return Err("联机码中的端口无效".into());
    }
    let (network_name, network_secret) = derive_network_identity(room_id, host_port);
    let canonical_code = generate_invite_code(room_id, host_port);
    Ok(ParsedInvite {
        room_id,
        host_port,
        network_name,
        network_secret,
        canonical_code,
    })
}

/// 从 Minecraft `latest.log` 内容中提取最近一次「对局域网开放」的端口号。
pub fn extract_lan_port_from_log(log_text: &str) -> Option<u16> {
    for line in log_text.lines().rev() {
        for marker in [
            "Local game hosted on port ",
            "本地游戏已在端口 ",
            "Started serving on ",
            "LAN server started on port ",
        ] {
            if let Some(idx) = line.find(marker) {
                let tail = &line[idx + marker.len()..];
                let digits: String = tail
                    .chars()
                    .skip_while(|c| !c.is_ascii_digit())
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                if let Ok(port) = digits.parse::<u16>() {
                    if port > 0 {
                        return Some(port);
                    }
                }
            }
        }
    }
    None
}

/// 自动扫描游戏日志，探测当前是否已开放局域网世界。
pub fn detect_lan_port(instance_id: Option<&str>) -> LanPortProbe {
    let mut candidates = Vec::new();
    if let Some(id) = instance_id.map(str::trim).filter(|s| !s.is_empty()) {
        candidates.push(paths::instance_dir(id).join("logs").join("latest.log"));
    }
    candidates.push(paths::game_root().join("logs").join("latest.log"));

    for path in candidates {
        if let Ok(text) = std::fs::read_to_string(&path) {
            if let Some(port) = extract_lan_port_from_log(&text) {
                return LanPortProbe {
                    detected: true,
                    port: Some(port),
                    log_path: Some(path.to_string_lossy().into_owned()),
                    hint: format!("已自动检测到局域网端口 {port}"),
                };
            }
        }
    }
    LanPortProbe {
        detected: false,
        port: None,
        log_path: None,
        hint: "未在最新日志中检测到局域网端口；请在游戏内点「对局域网开放」后重试，或直接开房使用默认端口 25565".into(),
    }
}

/// 组装房主 EasyTier 用户态 TOML（`no_tun = true` + `use_smoltcp = true` + `proxy_network` 映射本机 127.0.0.1）。
pub fn build_host_toml(network_name: &str, network_secret: &str, relay_peer: &str) -> String {
    format!(
        "instance_name = \"quartz-host\"\n\
         ipv4 = \"10.144.144.1/24\"\n\
         listeners = []\n\
         \n\
         [network_identity]\n\
         network_name = {}\n\
         network_secret = {}\n\
         \n\
         [[peer]]\n\
         uri = {}\n\
         \n\
         [[proxy_network]]\n\
         cidr = \"127.0.0.1/32\"\n\
         mapped_cidr = \"{HOST_LOOPBACK_MAPPED_IP}/32\"\n\
         \n\
         [flags]\n\
         no_tun = true\n\
         use_smoltcp = true\n\
         disable_p2p = false\n",
        toml_escape(network_name.trim()),
        toml_escape(network_secret.trim()),
        toml_escape(relay_peer.trim()),
    )
}

/// 组装访客 EasyTier 用户态 TOML（`no_tun = true` + `use_smoltcp = true` + `port_forward`）。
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

fn parse_live_info_map<K, V: Serialize>(
    infos: std::collections::BTreeMap<K, V>,
) -> (bool, usize, Option<String>) {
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

/// 异步安全地查询进程内 EasyTier 实时运行状态（在 Tokio 运行时中不会触发嵌套 `block_on` panic）。
async fn inspect_live_instance_async() -> (bool, usize, Option<String>) {
    match INSTANCE_MANAGER.collect_network_infos().await {
        Ok(infos) => parse_live_info_map(infos),
        Err(_) => (false, 0, None),
    }
}

/// 同步线程查询（仅用于非 Tokio 后台心跳线程）。
fn inspect_live_instance_sync() -> (bool, usize, Option<String>) {
    match INSTANCE_MANAGER.collect_network_infos_sync() {
        Ok(infos) => parse_live_info_map(infos),
        Err(_) => (false, 0, None),
    }
}

fn assemble_status(live_running: bool, peers: usize, live_error: Option<String>) -> MpStatus {
    let lines = read_log_lines();
    let (has_active, has_pf, room) = ACTIVE_INST
        .lock()
        .ok()
        .and_then(|g| {
            g.as_ref()
                .map(|a| (true, a.has_port_forward, a.room.clone()))
        })
        .unwrap_or((false, false, None));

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
        session: if has_active { room } else { None },
        error,
        log_tail: lines.iter().rev().take(TAIL_LINES).rev().cloned().collect(),
    }
}

/// 异步获取联机状态（供 Tauri async command 直接调用）。
pub async fn status_async() -> MpStatus {
    let has_active = ACTIVE_INST
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|_| true))
        .unwrap_or(false);
    let (live_running, peers, live_error) = if has_active {
        inspect_live_instance_async().await
    } else {
        (false, 0, None)
    };
    let st = assemble_status(live_running, peers, live_error);
    write_status_snapshot_from(&st);
    st
}

fn write_status_snapshot_from(s: &MpStatus) {
    let local_port = ACTIVE_INST
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|a| a.local_port));
    let v = serde_json::json!({
        "running": s.running,
        "peers": s.peers,
        "forwarded": s.forwarded,
        "inviteCode": s.session.as_ref().map(|r| &r.invite_code),
        "role": s.session.as_ref().map(|r| &r.role),
        "error": s.error,
        "localPort": local_port,
        "updatedAt": SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
    });
    let path = paths::game_root().join("multiplayer-status.json");
    if let Ok(text) = serde_json::to_string(&v) {
        let _ = std::fs::write(path, text);
    }
}

fn spawn_instance_with_toml(
    toml_str: &str,
    summary_log: String,
    local_port: u16,
    has_port_forward: bool,
    room: Option<RoomSession>,
) -> Result<(), String> {
    let _ = stop();

    let dir = mp_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("联机目录创建失败：{e}"))?;
    let _ = std::fs::write(log_path(), summary_log);

    let loader = TomlConfigLoader::new_from_str(toml_str).map_err(|e| {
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
        has_port_forward,
        local_port,
        room,
    });

    append_log(&format!(
        "[quartz] EasyTier 用户态核心已就绪（no-tun + smoltcp），本机端口 127.0.0.1:{local_port}"
    ));

    // 5 秒心跳刷新状态快照（供游戏内悬浮球菜单读取），代次变化或停止时退出
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_secs(5));
        let still_mine = ACTIVE_INST
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|a| a.generation == generation))
            .unwrap_or(false);
        let (live_running, peers, live_error) = if still_mine {
            inspect_live_instance_sync()
        } else {
            (false, 0, None)
        };
        let st = assemble_status(live_running, peers, live_error);
        write_status_snapshot_from(&st);
        if !still_mine {
            break;
        }
    });

    Ok(())
}

/// 房主一键开房：生成联机码 `QZ-XXXX-XXXX` 并启动进程内 EasyTier 用户态 Host 节点。
pub fn create_room(
    port: Option<u16>,
    relay_peer: Option<String>,
    instance_id: Option<&str>,
) -> Result<RoomSession, String> {
    let host_port = port
        .filter(|&p| p > 0)
        .or_else(|| detect_lan_port(instance_id).port)
        .unwrap_or(25565);
    let relay = relay_peer
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_RELAY_PEER.to_string());

    let room_id = next_room_id();
    let invite_code = generate_invite_code(room_id, host_port);
    let (network_name, network_secret) = derive_network_identity(room_id, host_port);
    let toml_str = build_host_toml(&network_name, &network_secret, &relay);

    let session = RoomSession {
        role: "host".to_string(),
        invite_code: invite_code.clone(),
        host_port,
        local_port: host_port,
        join_address: format!("127.0.0.1:{host_port}"),
        relay_peer: relay.clone(),
        network_name: network_name.clone(),
    };

    let summary = format!(
        "[quartz] 启动房主模式 EasyTier Rust 用户态核心 ({MP_VERSION})\n\
         [quartz] 联机码={invite_code} 中继={relay} 网络={network_name} 本机端口=127.0.0.1:{host_port} -> {HOST_LOOPBACK_MAPPED_IP}:{host_port}\n"
    );
    spawn_instance_with_toml(&toml_str, summary, host_port, true, Some(session.clone()))?;
    Ok(session)
}

/// 访客输入联机码一键加入：解析 `QZ-XXXX-XXXX` 并启动进程内 EasyTier 用户态 Guest 节点。
pub fn join_room(
    invite_code: &str,
    local_port: Option<u16>,
    relay_peer: Option<String>,
) -> Result<RoomSession, String> {
    let parsed = parse_invite_code(invite_code)?;
    let guest_local_port = local_port.filter(|&p| p > 0).unwrap_or(25565);
    let relay = relay_peer
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_RELAY_PEER.to_string());

    let cfg = MpConfig {
        peer: relay.clone(),
        network_name: parsed.network_name.clone(),
        network_secret: parsed.network_secret.clone(),
        host_vip: HOST_LOOPBACK_MAPPED_IP.to_string(),
        game_port: parsed.host_port,
        local_port: guest_local_port,
        enable_udp: false,
    };
    let toml_str = build_easytier_toml(&cfg);

    let session = RoomSession {
        role: "guest".to_string(),
        invite_code: parsed.canonical_code.clone(),
        host_port: parsed.host_port,
        local_port: guest_local_port,
        join_address: format!("127.0.0.1:{guest_local_port}"),
        relay_peer: relay.clone(),
        network_name: parsed.network_name.clone(),
    };

    let summary = format!(
        "[quartz] 启动访客模式 EasyTier Rust 用户态核心 ({MP_VERSION})\n\
         [quartz] 联机码={} 中继={relay} 网络={} 端口转发=127.0.0.1:{guest_local_port} -> {HOST_LOOPBACK_MAPPED_IP}:{}\n",
        parsed.canonical_code, parsed.network_name, parsed.host_port
    );
    spawn_instance_with_toml(
        &toml_str,
        summary,
        guest_local_port,
        true,
        Some(session.clone()),
    )?;
    Ok(session)
}

/// 高级手动模式配置校验。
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

/// 高级手动模式启动进程内 EasyTier Rust 用户态核心。
pub fn start(cfg: &MpConfig) -> Result<(), String> {
    validate(cfg)?;
    let toml_str = build_easytier_toml(cfg);
    let summary = format!(
        "[quartz] 启动手动模式 EasyTier Rust 用户态核心 ({MP_VERSION})\n\
         [quartz] 节点={} 网络={} 端口转发=127.0.0.1:{} -> {}:{}{}\n",
        cfg.peer.trim(),
        cfg.network_name.trim(),
        cfg.local_port,
        cfg.host_vip.trim(),
        cfg.game_port,
        if cfg.enable_udp { " (TCP+UDP)" } else { " (TCP)" }
    );
    spawn_instance_with_toml(&toml_str, summary, cfg.local_port, true, None)
}

/// 停止进程内 EasyTier Rust 用户态实例（同时退出房间）。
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
    let st = assemble_status(false, 0, None);
    write_status_snapshot_from(&st);
    Ok(())
}

/// 联机日志尾部（分享排查用）。
pub fn log_tail(max: usize) -> Vec<String> {
    let lines = read_log_lines();
    lines.iter().rev().take(max.max(1)).rev().cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invite_code_roundtrip_and_validation() {
        let code = generate_invite_code(0x7B3E1, 54321);
        assert!(code.starts_with("QZ-"));
        assert_eq!(code.len(), 12);

        let parsed = parse_invite_code(&code).expect("valid invite code");
        assert_eq!(parsed.room_id, 0x7B3E1);
        assert_eq!(parsed.host_port, 54321);
        assert_eq!(parsed.canonical_code, code);

        // 支持小写、去掉前缀和短横线
        let relaxed = code.strip_prefix("QZ-").unwrap().replace('-', "").to_lowercase();
        let parsed2 = parse_invite_code(&relaxed).expect("relaxed invite code");
        assert_eq!(parsed2, parsed);

        // 篡改单字符应被校验和拦截
        let mut tampered = code.clone().into_bytes();
        tampered[4] = if tampered[4] == b'A' { b'B' } else { b'A' };
        assert!(parse_invite_code(&String::from_utf8(tampered).unwrap()).is_err());
    }

    #[test]
    fn extract_lan_port_from_cn_and_en_logs() {
        assert_eq!(
            extract_lan_port_from_log("[12:00:01] [Render thread/INFO]: 本地游戏已在端口 54321 上开启\n"),
            Some(54321)
        );
        assert_eq!(
            extract_lan_port_from_log("[12:00:02] [Server thread/INFO]: Local game hosted on port 41982\n"),
            Some(41982)
        );
    }

    #[test]
    fn host_and_guest_toml_parse_cleanly() {
        let host_toml = build_host_toml("quartz-lan-7b3e1", "qz-sec-1", DEFAULT_RELAY_PEER);
        assert!(TomlConfigLoader::new_from_str(&host_toml).is_ok());

        let guest_cfg = MpConfig {
            peer: DEFAULT_RELAY_PEER.to_string(),
            network_name: "quartz-lan-7b3e1".to_string(),
            network_secret: "qz-sec-1".to_string(),
            host_vip: HOST_LOOPBACK_MAPPED_IP.to_string(),
            game_port: 54321,
            local_port: 25565,
            enable_udp: false,
        };
        let guest_toml = build_easytier_toml(&guest_cfg);
        assert!(TomlConfigLoader::new_from_str(&guest_toml).is_ok());
    }
}
