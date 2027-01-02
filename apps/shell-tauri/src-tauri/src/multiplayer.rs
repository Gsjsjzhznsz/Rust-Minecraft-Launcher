//! 多人联机后端：进程内纯 Rust EasyTier 用户态核心（`no_tun` + `smoltcp` + `proxy_network` / `port_forward`）。
//!
//! 架构（iOS / Android / Desktop 全平台统一）：
//! - 不下载外部 `easytier-core` 二进制，不使用 `Command::new().spawn()` 拉起子进程；
//! - 直接在应用进程内通过 `easytier::instance_manager::NetworkInstanceManager` 运行用户态组网，
//!   全程无需 `fork`/`exec`、无需 JIT、无需 root 或 iOS `NEPacketTunnelProvider`（VPN）权限；
//! - **稳定性优化（参考 Terracotta / HMCL / FCL / ZL2）**：
//!   - 启用 `latency_first`（低延迟优先路由）、`enable_kcp_proxy`（弱网抗丢包）、
//!     `data_compress_algo = 2`（Zstd 压缩）、`multi_thread`（多线程转发）及动态 UDP/TCP 监听口提升 P2P 打洞率；
//!   - 内置多公共中继节点冗余 + 支持动态拉取公共节点列表 + 用户自定义多节点；
//!   - 后台每 5 秒对 MC 端口执行 `0xFE -> 0xFF` 真实探活，连续 3 次失败输出链路断开提醒；
//! - **游戏内自动探测 & 零配置自动联机**：
//!   - 房主侧双轨探测：优先监听 Minecraft 局域网 UDP 组播 `224.0.2.60:4445`（`[MOTD]...[AD]<port>[/AD]`），
//!     iOS 等受组播权限限制环境自动回退 `latest.log` 日志提取；支持「等待开房自动建房」模式；
//!   - 访客侧自动广播：优先复用房主同端口并同时转发 TCP + UDP（兼容语音等模组），
//!     后台每 1.5 秒向 `224.0.2.60:4445` 广播局域网房间，打开游戏「多人游戏」列表底部直接双击即进，
//!     同时保留 `127.0.0.1:<local_port>` 直连兜底。

use easytier::{
    common::config::{ConfigFileControl, TomlConfigLoader},
    instance_manager::NetworkInstanceManager,
};
use quartz_core::paths;
use serde::{Deserialize, Serialize};
use socket2::{Domain, Protocol, SockAddr, Socket, Type};
use std::io::{Read, Write};
use std::mem::MaybeUninit;
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener, UdpSocket};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// 内置 EasyTier Rust 用户态核心版本（与 Cargo.toml tag 保持一致）。
const MP_VERSION: &str = "2.6.4 (Rust 用户态内置 · KCP+Zstd)";
const LOG_FILE: &str = "easytier.log";
/// 状态页返回的日志行数。
const TAIL_LINES: usize = 16;

/// 默认首选公共中继节点（兼容前端默认配置与单节点展示）。
pub const DEFAULT_RELAY_PEER: &str = "tcp://public.easytier.top:11010";

/// 内置多公共中继节点冗余池（与 Terracotta 公共节点保持一致，单节点拥堵/宕机自动容灾）。
pub const DEFAULT_RELAY_PEERS: &[&str] = &[
    "tcp://public.easytier.top:11010",
    "tcp://public2.easytier.cn:54321",
    "https://etnode.zkitefly.eu.org/node1",
    "https://etnode.zkitefly.eu.org/node2",
];

/// Terracotta / HMCL / FCL / ZL2 社区维护的动态公共节点列表地址。
const REMOTE_NODE_LIST_URL: &str = "https://terracotta.glavo.site/nodes";

/// 房主本机 127.0.0.1/32 在虚拟网络中的映射 IP（proxy_network mapped_cidr）。
const HOST_LOOPBACK_MAPPED_IP: &str = "10.144.145.1";

/// Minecraft 局域网组播地址与端口（IPv4）。
const MC_LAN_MULTICAST_V4: Ipv4Addr = Ipv4Addr::new(224, 0, 2, 60);
const MC_LAN_MULTICAST_PORT: u16 = 4445;

/// Quartz 访客侧本地假服务器广播 MOTD 前缀（用于房主扫描器过滤自身广播，防止自扫自连）。
const QUARTZ_FAKE_SERVER_MOTD_PREFIX: &str = "§b§lQuartz 联机房间";

/// Crockford Base32 字符表（去除易混淆的 0/O/1/I）。
const INVITE_ALPHABET: &[u8; 32] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";

static INSTANCE_MANAGER: LazyLock<NetworkInstanceManager> =
    LazyLock::new(NetworkInstanceManager::new);

/// 缓存的远端动态公共节点列表（避免每次开房重复请求）。
static REMOTE_NODES_CACHE: Mutex<Option<Vec<String>>> = Mutex::new(None);

struct ActiveInstance {
    generation: u64,
    has_port_forward: bool,
    local_port: u16,
    room: Option<RoomSession>,
    lan_broadcasting: bool,
    /// `"waiting"` | `"healthy"` | `"lost"`
    mc_health: String,
    relay_count: usize,
}

static ACTIVE_INST: Mutex<Option<ActiveInstance>> = Mutex::new(None);
static MP_GENERATION: AtomicU64 = AtomicU64::new(0);

/// 房主「等待游戏开放局域网自动建房」扫描器状态。
static HOST_SCANNING: AtomicBool = AtomicBool::new(false);
static HOST_SCAN_GEN: AtomicU64 = AtomicU64::new(0);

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
    /// 本机端口（房主为 `host_port`，访客优先复用 `host_port`，冲突时回退空闲端口）
    pub local_port: u16,
    /// 游戏内直连地址（`127.0.0.1:<local_port>`）
    pub join_address: String,
    /// 使用的主中继节点地址
    pub relay_peer: String,
    /// 实际接入的全部中继节点列表（多节点冗余）
    #[serde(default)]
    pub relay_peers: Vec<String>,
    /// EasyTier 虚拟网络名
    pub network_name: String,
}

/// 局域网端口自动探测结果。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LanPortProbe {
    pub detected: bool,
    pub port: Option<u16>,
    /// 探测来源：`"udp-multicast"` | `"latest.log"` | `"none"`
    pub source: String,
    /// UDP 组播探测到的世界 MOTD（若有）
    pub motd: Option<String>,
    pub log_path: Option<String>,
    pub hint: String,
}

/// 高级手动模式联机配置。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MpConfig {
    /// 初始对端（支持单个或多个，用逗号/换行/分号分隔），如 `tcp://public.easytier.top:11010`。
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
    /// 同时转发 UDP（SimpleVoiceChat / Geyser 等场景）。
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
    /// 房主是否正在自动监听游戏内「对局域网开放」（UDP 组播 + 日志双轨）
    pub scanning: bool,
    /// 访客是否正在向本地局域网广播（让游戏「多人游戏」列表自动刷出房间）
    pub lan_broadcasting: bool,
    /// MC 端口实时探活状态：`"idle"` | `"waiting"` | `"healthy"` | `"lost"`
    pub mc_health: String,
    /// 当前接入的中继节点数量
    pub relay_count: usize,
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

#[derive(Debug, Deserialize)]
struct RemoteNodeItem {
    url: Option<String>,
    #[allow(dead_code)]
    region: Option<String>,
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

/// 解析用户输入的中继节点字符串（支持逗号、分号、换行、空格分隔），并合并默认/远端冗余节点。
pub fn resolve_relay_peers(custom_input: Option<&str>, include_fallbacks: bool) -> Vec<String> {
    let mut peers: Vec<String> = Vec::new();
    let push_unique = |list: &mut Vec<String>, raw: &str| {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        // 只接受带协议头的 EasyTier URI（tcp://, udp://, ws://, wss://, wg://, http://, https://）
        if !trimmed.contains("://") {
            return;
        }
        if !list.iter().any(|existing| existing == trimmed) {
            list.push(trimmed.to_string());
        }
    };

    if let Some(raw) = custom_input {
        for part in raw.split(|c: char| c == ',' || c == ';' || c == '\n' || c == '\r' || c.is_whitespace()) {
            push_unique(&mut peers, part);
        }
    }

    if include_fallbacks || peers.is_empty() {
        for &builtin in DEFAULT_RELAY_PEERS {
            push_unique(&mut peers, builtin);
        }
        if let Ok(guard) = REMOTE_NODES_CACHE.lock() {
            if let Some(remote) = guard.as_ref() {
                for url in remote {
                    push_unique(&mut peers, url);
                }
            }
        }
    }

    if peers.is_empty() {
        peers.push(DEFAULT_RELAY_PEER.to_string());
    }
    peers
}

/// 异步拉取社区动态公共节点列表（3 秒超时，失败静默回退内置 4 节点，绝不阻塞联机启动）。
pub async fn refresh_remote_relay_nodes() -> Vec<String> {
    if let Ok(guard) = REMOTE_NODES_CACHE.lock() {
        if let Some(cached) = guard.as_ref() {
            return cached.clone();
        }
    }

    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(3))
        .build()
    {
        Ok(c) => c,
        Err(_) => return Vec::new(),
    };

    let fetched = match client.get(REMOTE_NODE_LIST_URL).send().await {
        Ok(resp) if resp.status().is_success() => match resp.json::<Vec<RemoteNodeItem>>().await {
            Ok(items) => items
                .into_iter()
                .filter_map(|item| item.url)
                .map(|u| u.trim().to_string())
                .filter(|u| u.contains("://"))
                .take(8)
                .collect::<Vec<_>>(),
            Err(_) => Vec::new(),
        },
        _ => Vec::new(),
    };

    if !fetched.is_empty() {
        if let Ok(mut guard) = REMOTE_NODES_CACHE.lock() {
            *guard = Some(fetched.clone());
        }
    }
    fetched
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

/// 解析 Minecraft 局域网 UDP 广播包 `[MOTD]...[/MOTD][AD]<port>[/AD]`。
/// 自动过滤 Quartz 自身发出的假服务器广播，防止自扫自连死循环。
pub fn parse_lan_advertisement(payload: &str) -> Option<(String, u16)> {
    let motd_begin = payload.find("[MOTD]")?;
    let motd_end = payload.find("[/MOTD]")?;
    if motd_end <= motd_begin + "[MOTD]".len() {
        return None;
    }
    let motd = payload[motd_begin + "[MOTD]".len()..motd_end].trim();
    if motd.is_empty() || motd.starts_with(QUARTZ_FAKE_SERVER_MOTD_PREFIX) {
        return None;
    }

    let ad_begin = payload.find("[AD]")?;
    let ad_end = payload.find("[/AD]")?;
    if ad_end <= ad_begin + "[AD]".len() {
        return None;
    }
    let port_str = payload[ad_begin + "[AD]".len()..ad_end].trim();
    let port = port_str.parse::<u16>().ok()?;
    if port == 0 {
        return None;
    }
    Some((motd.to_string(), port))
}

/// 监听一次 Minecraft 局域网 UDP 组播 `224.0.2.60:4445`（参考 Terracotta `MinecraftScanner`）。
/// 在允许组播的桌面/Android/iOS 环境中可实时捕获「对局域网开放」端口；受限时静默返回 `None`。
pub fn probe_lan_multicast_once(timeout: Duration) -> Option<(u16, String)> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)).ok()?;
    let _ = socket.set_reuse_address(true);
    #[cfg(all(unix, not(target_os = "solaris"), not(target_os = "illumos")))]
    {
        let _ = socket.set_reuse_port(true);
    }
    socket
        .bind(&SockAddr::from(SocketAddrV4::new(
            Ipv4Addr::UNSPECIFIED,
            MC_LAN_MULTICAST_PORT,
        )))
        .ok()?;
    socket
        .join_multicast_v4(&MC_LAN_MULTICAST_V4, &Ipv4Addr::UNSPECIFIED)
        .ok()?;
    let _ = socket.set_read_timeout(Some(Duration::from_millis(250)));

    let deadline = Instant::now() + timeout;
    let mut buf = [MaybeUninit::<u8>::uninit(); 2048];
    while Instant::now() < deadline {
        if let Ok((len, _addr)) = socket.recv_from(&mut buf) {
            if len > 0 {
                // SAFETY: `recv_from` initializes `0..len` bytes.
                let bytes = unsafe {
                    std::slice::from_raw_parts(buf.as_ptr() as *const u8, len)
                };
                let text = String::from_utf8_lossy(bytes);
                if let Some((motd, port)) = parse_lan_advertisement(&text) {
                    return Some((port, motd));
                }
            }
        }
    }
    None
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

fn detect_lan_port_from_logs(instance_id: Option<&str>) -> Option<(u16, String)> {
    let mut candidates = Vec::new();
    if let Some(id) = instance_id.map(str::trim).filter(|s| !s.is_empty()) {
        candidates.push(paths::version_dir(id).join("logs").join("latest.log"));
    }
    candidates.push(paths::logs_dir().join("latest.log"));

    for path in candidates {
        if let Ok(text) = std::fs::read_to_string(&path) {
            if let Some(port) = extract_lan_port_from_log(&text) {
                return Some((port, path.to_string_lossy().into_owned()));
            }
        }
    }
    None
}

/// 双轨自动探测局域网端口：优先监听 UDP `224.0.2.60:4445` 局域网组播，未捕获则回退扫描 `latest.log`。
pub fn detect_lan_port(instance_id: Option<&str>) -> LanPortProbe {
    if let Some((port, motd)) = probe_lan_multicast_once(Duration::from_millis(1600)) {
        return LanPortProbe {
            detected: true,
            port: Some(port),
            source: "udp-multicast".to_string(),
            motd: Some(motd.clone()),
            log_path: None,
            hint: format!("已通过局域网组播实时检测到世界「{motd}」端口 {port}"),
        };
    }

    if let Some((port, path)) = detect_lan_port_from_logs(instance_id) {
        return LanPortProbe {
            detected: true,
            port: Some(port),
            source: "latest.log".to_string(),
            motd: None,
            log_path: Some(path),
            hint: format!("已从游戏日志检测到局域网端口 {port}"),
        };
    }

    LanPortProbe {
        detected: false,
        port: None,
        source: "none".to_string(),
        motd: None,
        log_path: None,
        hint: "未检测到开放中的局域网世界；请在游戏内点击「对局域网开放」，或开启「自动等待开房」".into(),
    }
}

/// 对本机 MC 端口执行 Legacy Server List Ping（`0xFE -> 0xFF`）真实探活（参考 Terracotta `check_mc_conn`）。
pub fn probe_mc_tcp_ping(port: u16, timeout: Duration) -> bool {
    let addr = SocketAddrV4::new(Ipv4Addr::LOCALHOST, port);
    let Ok(socket) = Socket::new(Domain::IPV4, Type::STREAM, Some(Protocol::TCP)) else {
        return false;
    };
    let _ = socket.set_read_timeout(Some(timeout));
    let _ = socket.set_write_timeout(Some(timeout));
    if socket.connect_timeout(&SockAddr::from(addr), timeout).is_err() {
        return false;
    }
    let mut stream: std::net::TcpStream = socket.into();
    if stream.write_all(&[0xFE]).is_err() {
        return false;
    }
    let mut first = [0u8; 1];
    matches!(stream.read(&mut first), Ok(n) if n >= 1 && first[0] == 0xFF)
}

/// 访客侧本地端口优选：优先复用与房主相同的端口（兼容 SimpleVoiceChat 等要求同端口 UDP 的模组），
/// 冲突时依次回退 25565 或系统自动分配的空闲端口。
fn pick_guest_local_port(preferred_local: Option<u16>, host_port: u16) -> u16 {
    if let Some(p) = preferred_local.filter(|&p| p > 0) {
        return p;
    }
    if TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, host_port)).is_ok() {
        return host_port;
    }
    if host_port != 25565
        && TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 25565)).is_ok()
    {
        return 25565;
    }
    TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0))
        .ok()
        .and_then(|l| l.local_addr().ok())
        .map(|a| a.port())
        .unwrap_or(25565)
}

/// 启动访客侧本地局域网广播线程（参考 Terracotta `FakeServer`）：
/// 每 1.5 秒向 `224.0.2.60:4445` 发送 `[MOTD]...[/MOTD][AD]<local_port>[/AD]`，
/// 让本机 Minecraft 客户端「多人游戏」界面底部自动刷出房间，双击直进。
fn spawn_lan_broadcaster(local_port: u16, invite_code: String, generation: u64) -> bool {
    let socket = match UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0)) {
        Ok(s) => s,
        Err(e) => {
            append_log(&format!("[quartz] 局域网广播 socket 创建失败（可继续用直连地址）：{e}"));
            return false;
        }
    };
    let _ = socket.set_broadcast(true);
    let _ = socket.set_multicast_ttl_v4(4);
    let _ = socket.set_multicast_loop_v4(true);

    let dest = SocketAddrV4::new(MC_LAN_MULTICAST_V4, MC_LAN_MULTICAST_PORT);
    let payload = format!(
        "[MOTD]{QUARTZ_FAKE_SERVER_MOTD_PREFIX} ({invite_code})[/MOTD][AD]{local_port}[/AD]"
    );

    std::thread::spawn(move || {
        append_log(&format!(
            "[quartz] 已开启本地局域网自动广播 (224.0.2.60:4445 -> 127.0.0.1:{local_port})，打开游戏「多人游戏」列表即可双击进入"
        ));
        loop {
            let still_mine = ACTIVE_INST
                .lock()
                .ok()
                .and_then(|g| g.as_ref().map(|a| a.generation == generation))
                .unwrap_or(false);
            if !still_mine {
                break;
            }
            let _ = socket.send_to(payload.as_bytes(), dest);
            std::thread::sleep(Duration::from_millis(1500));
        }
    });
    true
}

fn append_peers_toml(toml: &mut String, relay_peers: &[String]) {
    for peer in relay_peers {
        toml.push_str("\n[[peer]]\nuri = ");
        toml.push_str(&toml_escape(peer));
        toml.push('\n');
    }
}

fn append_optimized_flags_toml(toml: &mut String) {
    // 稳定性调优参数（对齐 Terracotta）：
    // - no_tun + use_smoltcp：全平台纯用户态，免 VPN 权限
    // - latency_first：低延迟优先选路
    // - enable_kcp_proxy：KCP 代理抗弱网丢包
    // - data_compress_algo = 2：Zstd 压缩减少区块传输流量
    // - multi_thread：多线程转发
    // - disable_p2p = false：优先 P2P 直连，NAT 不通时自动回退中继
    toml.push_str(
        "\n[flags]\n\
         no_tun = true\n\
         use_smoltcp = true\n\
         disable_p2p = false\n\
         latency_first = true\n\
         enable_kcp_proxy = true\n\
         data_compress_algo = 2\n\
         multi_thread = true\n",
    );
}

/// 组装房主 EasyTier 用户态 TOML（多中继冗余 + KCP/Zstd/低延迟路由 + `proxy_network` 映射本机 127.0.0.1）。
pub fn build_host_toml(network_name: &str, network_secret: &str, relay_peers: &[String]) -> String {
    let mut toml = format!(
        "instance_name = \"quartz-host\"\n\
         ipv4 = \"10.144.144.1/24\"\n\
         listeners = [\"udp://0.0.0.0:0\", \"tcp://0.0.0.0:0\"]\n\
         \n\
         [network_identity]\n\
         network_name = {}\n\
         network_secret = {}\n",
        toml_escape(network_name.trim()),
        toml_escape(network_secret.trim()),
    );
    append_peers_toml(&mut toml, relay_peers);
    toml.push_str(&format!(
        "\n[[proxy_network]]\n\
         cidr = \"127.0.0.1/32\"\n\
         mapped_cidr = \"{HOST_LOOPBACK_MAPPED_IP}/32\"\n"
    ));
    append_optimized_flags_toml(&mut toml);
    toml
}

/// 组装访客/手动模式 EasyTier 用户态 TOML（多中继冗余 + KCP/Zstd/低延迟路由 + `port_forward`）。
pub fn build_easytier_toml_with_peers(cfg: &MpConfig, relay_peers: &[String]) -> String {
    let bind = format!("127.0.0.1:{}", cfg.local_port);
    let dst = format!("{}:{}", cfg.host_vip.trim(), cfg.game_port);
    let mut toml = format!(
        "instance_name = \"quartz-mp\"\n\
         dhcp = true\n\
         listeners = [\"udp://0.0.0.0:0\", \"tcp://0.0.0.0:0\"]\n\
         \n\
         [network_identity]\n\
         network_name = {}\n\
         network_secret = {}\n",
        toml_escape(cfg.network_name.trim()),
        toml_escape(cfg.network_secret.trim()),
    );
    append_peers_toml(&mut toml, relay_peers);
    toml.push_str(&format!(
        "\n[[port_forward]]\n\
         bind_addr = {}\n\
         dst_addr = {}\n\
         proto = \"tcp\"\n",
        toml_escape(&bind),
        toml_escape(&dst),
    ));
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
    append_optimized_flags_toml(&mut toml);
    toml
}

/// 兼容单 peer 字符串签名的手动模式 TOML 组装。
pub fn build_easytier_toml(cfg: &MpConfig) -> String {
    let peers = resolve_relay_peers(Some(&cfg.peer), false);
    build_easytier_toml_with_peers(cfg, &peers)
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
    let scanning = HOST_SCANNING.load(Ordering::SeqCst);
    let (has_active, has_pf, room, lan_broadcasting, mc_health, relay_count) = ACTIVE_INST
        .lock()
        .ok()
        .and_then(|g| {
            g.as_ref().map(|a| {
                (
                    true,
                    a.has_port_forward,
                    a.room.clone(),
                    a.lan_broadcasting,
                    a.mc_health.clone(),
                    a.relay_count,
                )
            })
        })
        .unwrap_or((false, false, None, false, "idle".to_string(), 0));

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
        scanning,
        lan_broadcasting: running && lan_broadcasting,
        mc_health: if running { mc_health } else { "idle".to_string() },
        relay_count,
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
        "scanning": s.scanning,
        "lanBroadcasting": s.lan_broadcasting,
        "mcHealth": s.mc_health,
        "relayCount": s.relay_count,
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
    relay_count: usize,
    enable_lan_broadcast: bool,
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
    let invite_code_for_broadcast = room
        .as_ref()
        .map(|r| r.invite_code.clone())
        .unwrap_or_else(|| "LAN".to_string());

    *ACTIVE_INST.lock().map_err(|_| "联机状态锁中毒")? = Some(ActiveInstance {
        generation,
        has_port_forward,
        local_port,
        room,
        lan_broadcasting: false,
        mc_health: "waiting".to_string(),
        relay_count,
    });

    if enable_lan_broadcast {
        let ok = spawn_lan_broadcaster(local_port, invite_code_for_broadcast, generation);
        if ok {
            if let Ok(mut guard) = ACTIVE_INST.lock() {
                if let Some(inst) = guard.as_mut() {
                    if inst.generation == generation {
                        inst.lan_broadcasting = true;
                    }
                }
            }
        }
    }

    append_log(&format!(
        "[quartz] EasyTier 用户态核心已就绪（no-tun + smoltcp + KCP + Zstd，{relay_count} 节点冗余），本机端口 127.0.0.1:{local_port}"
    ));

    // 5 秒心跳线程：刷新状态快照 + 对本机 MC 端口执行 0xFE -> 0xFF 真实探活
    std::thread::spawn(move || {
        let mut ever_healthy = false;
        let mut fail_streak: u8 = 0;

        loop {
            std::thread::sleep(Duration::from_secs(5));
            let still_mine = ACTIVE_INST
                .lock()
                .ok()
                .and_then(|g| g.as_ref().map(|a| a.generation == generation))
                .unwrap_or(false);
            if !still_mine {
                break;
            }

            let reachable = probe_mc_tcp_ping(local_port, Duration::from_secs(2));
            let next_health = if reachable {
                if !ever_healthy || fail_streak >= 3 {
                    append_log(&format!(
                        "[quartz] MC 端口 127.0.0.1:{local_port} 探活正常（0xFE -> 0xFF）"
                    ));
                }
                ever_healthy = true;
                fail_streak = 0;
                "healthy"
            } else if ever_healthy {
                fail_streak = fail_streak.saturating_add(1);
                if fail_streak == 3 {
                    append_log(&format!(
                        "[quartz] 警告：连续 3 次探测 MC 端口 127.0.0.1:{local_port} 无响应，请确认房主世界未关闭"
                    ));
                }
                if fail_streak >= 3 { "lost" } else { "healthy" }
            } else {
                "waiting"
            };

            if let Ok(mut guard) = ACTIVE_INST.lock() {
                if let Some(inst) = guard.as_mut() {
                    if inst.generation == generation {
                        inst.mc_health = next_health.to_string();
                    }
                }
            }

            let (live_running, peers, live_error) = inspect_live_instance_sync();
            let st = assemble_status(live_running, peers, live_error);
            write_status_snapshot_from(&st);
        }
    });

    Ok(())
}

/// 停止房主自动等待扫描（不影响已建好的房间）。
pub fn cancel_host_auto_scan() {
    HOST_SCAN_GEN.fetch_add(1, Ordering::SeqCst);
    HOST_SCANNING.store(false, Ordering::SeqCst);
}

/// 房主进入「等待游戏开放局域网自动建房」模式（参考 Terracotta `HostScanning`）：
/// 后台持续双轨监听 UDP `224.0.2.60:4445` + `latest.log`，一旦检测到游戏点击「对局域网开放」，
/// 自动启动房主房间并生成联机码 `QZ-XXXX-XXXX`。
pub fn start_host_auto_scan(
    relay_peer: Option<String>,
    instance_id: Option<String>,
) -> Result<(), String> {
    let _ = stop();
    let scan_gen = HOST_SCAN_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    HOST_SCANNING.store(true, Ordering::SeqCst);
    append_log("[quartz] 已开启自动等待开房：正在监听局域网组播 224.0.2.60:4445 与游戏日志…");

    std::thread::spawn(move || {
        while HOST_SCANNING.load(Ordering::SeqCst)
            && HOST_SCAN_GEN.load(Ordering::SeqCst) == scan_gen
        {
            if let Some((port, motd)) = probe_lan_multicast_once(Duration::from_millis(1500)) {
                if HOST_SCAN_GEN.load(Ordering::SeqCst) != scan_gen {
                    break;
                }
                HOST_SCANNING.store(false, Ordering::SeqCst);
                append_log(&format!(
                    "[quartz] 自动捕获局域网世界「{motd}」端口 {port}，正在自动创建房间…"
                ));
                let _ = create_room(Some(port), relay_peer.clone(), instance_id.as_deref());
                break;
            }
            if let Some((port, _)) = detect_lan_port_from_logs(instance_id.as_deref()) {
                if probe_mc_tcp_ping(port, Duration::from_millis(500)) {
                    if HOST_SCAN_GEN.load(Ordering::SeqCst) != scan_gen {
                        break;
                    }
                    HOST_SCANNING.store(false, Ordering::SeqCst);
                    append_log(&format!(
                        "[quartz] 从游戏日志并经探活确认局域网端口 {port}，正在自动创建房间…"
                    ));
                    let _ = create_room(Some(port), relay_peer.clone(), instance_id.as_deref());
                    break;
                }
            }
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
    cancel_host_auto_scan();
    let host_port = port
        .filter(|&p| p > 0)
        .or_else(|| detect_lan_port(instance_id).port)
        .unwrap_or(25565);

    let relay_peers = resolve_relay_peers(relay_peer.as_deref(), true);
    let primary_relay = relay_peers
        .first()
        .cloned()
        .unwrap_or_else(|| DEFAULT_RELAY_PEER.to_string());

    let room_id = next_room_id();
    let invite_code = generate_invite_code(room_id, host_port);
    let (network_name, network_secret) = derive_network_identity(room_id, host_port);
    let toml_str = build_host_toml(&network_name, &network_secret, &relay_peers);

    let session = RoomSession {
        role: "host".to_string(),
        invite_code: invite_code.clone(),
        host_port,
        local_port: host_port,
        join_address: format!("127.0.0.1:{host_port}"),
        relay_peer: primary_relay.clone(),
        relay_peers: relay_peers.clone(),
        network_name: network_name.clone(),
    };

    let summary = format!(
        "[quartz] 启动房主模式 EasyTier Rust 用户态核心 ({MP_VERSION})\n\
         [quartz] 联机码={invite_code} 中继池={} 个 ({primary_relay}) 网络={network_name} 本机端口=127.0.0.1:{host_port} -> {HOST_LOOPBACK_MAPPED_IP}:{host_port}\n",
        relay_peers.len()
    );
    spawn_instance_with_toml(
        &toml_str,
        summary,
        host_port,
        true,
        Some(session.clone()),
        relay_peers.len(),
        false,
    )?;
    Ok(session)
}

/// 访客输入联机码一键加入：解析 `QZ-XXXX-XXXX`，优先同端口 TCP+UDP 转发，并开启本地局域网自动广播。
pub fn join_room(
    invite_code: &str,
    local_port: Option<u16>,
    relay_peer: Option<String>,
) -> Result<RoomSession, String> {
    cancel_host_auto_scan();
    let parsed = parse_invite_code(invite_code)?;
    let guest_local_port = pick_guest_local_port(local_port, parsed.host_port);

    let relay_peers = resolve_relay_peers(relay_peer.as_deref(), true);
    let primary_relay = relay_peers
        .first()
        .cloned()
        .unwrap_or_else(|| DEFAULT_RELAY_PEER.to_string());

    let cfg = MpConfig {
        peer: primary_relay.clone(),
        network_name: parsed.network_name.clone(),
        network_secret: parsed.network_secret.clone(),
        host_vip: HOST_LOOPBACK_MAPPED_IP.to_string(),
        game_port: parsed.host_port,
        local_port: guest_local_port,
        enable_udp: true,
    };
    let toml_str = build_easytier_toml_with_peers(&cfg, &relay_peers);

    let session = RoomSession {
        role: "guest".to_string(),
        invite_code: parsed.canonical_code.clone(),
        host_port: parsed.host_port,
        local_port: guest_local_port,
        join_address: format!("127.0.0.1:{guest_local_port}"),
        relay_peer: primary_relay.clone(),
        relay_peers: relay_peers.clone(),
        network_name: parsed.network_name.clone(),
    };

    let summary = format!(
        "[quartz] 启动访客模式 EasyTier Rust 用户态核心 ({MP_VERSION})\n\
         [quartz] 联机码={} 中继池={} 个 ({primary_relay}) 网络={} 端口转发=127.0.0.1:{guest_local_port} -> {HOST_LOOPBACK_MAPPED_IP}:{} (TCP+UDP)\n",
        parsed.canonical_code,
        relay_peers.len(),
        parsed.network_name,
        parsed.host_port
    );
    spawn_instance_with_toml(
        &toml_str,
        summary,
        guest_local_port,
        true,
        Some(session.clone()),
        relay_peers.len(),
        true,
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
    cancel_host_auto_scan();
    validate(cfg)?;
    let peers = resolve_relay_peers(Some(&cfg.peer), false);
    let toml_str = build_easytier_toml_with_peers(cfg, &peers);
    let summary = format!(
        "[quartz] 启动手动模式 EasyTier Rust 用户态核心 ({MP_VERSION})\n\
         [quartz] 节点={} 个 ({}) 网络={} 端口转发=127.0.0.1:{} -> {}:{}{}\n",
        peers.len(),
        peers.first().map(String::as_str).unwrap_or(DEFAULT_RELAY_PEER),
        cfg.network_name.trim(),
        cfg.local_port,
        cfg.host_vip.trim(),
        cfg.game_port,
        if cfg.enable_udp { " (TCP+UDP)" } else { " (TCP)" }
    );
    spawn_instance_with_toml(
        &toml_str,
        summary,
        cfg.local_port,
        true,
        None,
        peers.len(),
        true,
    )
}

/// 停止进程内 EasyTier Rust 用户态实例（同时退出房间与自动扫描）。
pub fn stop() -> Result<(), String> {
    cancel_host_auto_scan();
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
    use easytier::common::config::ConfigLoader;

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
    fn parse_lan_advertisement_and_filter_self() {
        assert_eq!(
            parse_lan_advertisement("[MOTD]Steve - 新的世界[/MOTD][AD]51234[/AD]"),
            Some(("Steve - 新的世界".to_string(), 51234))
        );
        // 必须过滤掉 Quartz 自身发出的假服务器广播，避免房主自扫自连
        assert_eq!(
            parse_lan_advertisement(&format!(
                "[MOTD]{QUARTZ_FAKE_SERVER_MOTD_PREFIX} (QZ-7K4M-9P2X)[/MOTD][AD]25565[/AD]"
            )),
            None
        );
        assert_eq!(parse_lan_advertisement("[MOTD]Bad[/MOTD][AD]0[/AD]"), None);
    }

    #[test]
    fn resolve_multi_relay_peers_dedup_and_fallback() {
        let peers = resolve_relay_peers(
            Some("tcp://my.relay.example:11010, tcp://public.easytier.top:11010\ninvalid-entry"),
            true,
        );
        assert_eq!(peers[0], "tcp://my.relay.example:11010");
        assert!(peers.len() >= DEFAULT_RELAY_PEERS.len() + 1);
        assert_eq!(
            peers.iter().filter(|p| *p == "tcp://public.easytier.top:11010").count(),
            1
        );
    }

    #[test]
    fn host_and_guest_optimized_toml_parse_cleanly() {
        let peers = resolve_relay_peers(None, true);
        let host_toml = build_host_toml("quartz-lan-7b3e1", "qz-sec-1", &peers);
        let host_loader = TomlConfigLoader::new_from_str(&host_toml).expect("host toml valid");
        let host_flags = host_loader.get_flags();
        assert!(host_flags.no_tun);
        assert!(host_flags.latency_first);
        assert!(host_flags.enable_kcp_proxy);
        assert!(host_flags.multi_thread);

        let guest_cfg = MpConfig {
            peer: DEFAULT_RELAY_PEER.to_string(),
            network_name: "quartz-lan-7b3e1".to_string(),
            network_secret: "qz-sec-1".to_string(),
            host_vip: HOST_LOOPBACK_MAPPED_IP.to_string(),
            game_port: 54321,
            local_port: 54321,
            enable_udp: true,
        };
        let guest_toml = build_easytier_toml_with_peers(&guest_cfg, &peers);
        let guest_loader = TomlConfigLoader::new_from_str(&guest_toml).expect("guest toml valid");
        let guest_flags = guest_loader.get_flags();
        assert!(guest_flags.latency_first);
        assert!(guest_flags.enable_kcp_proxy);
    }

    #[test]
    fn mc_legacy_ping_probe_works() {
        let listener = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut req = [0u8; 1];
                if stream.read_exact(&mut req).is_ok() && req[0] == 0xFE {
                    let _ = stream.write_all(&[0xFF, 0x00, 0x01]);
                }
            }
        });
        assert!(probe_mc_tcp_ping(port, Duration::from_secs(2)));
        let _ = handle.join();
    }
}
