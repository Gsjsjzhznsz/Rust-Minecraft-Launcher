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

#[path = "scaffolding.rs"]
pub mod scaffolding;

use easytier::{
    common::config::{ConfigFileControl, TomlConfigLoader},
    launcher::NetworkInstance,
    proto::{
        api::{
            config::{ConfigPatchAction, InstanceConfigPatch, PatchConfigRequest, PortForwardPatch},
            instance::ListRouteRequest,
        },
        common::{PortForwardConfigPb, SocketType},
        rpc_types::controller::BaseController,
    },
};
use scaffolding::{
    ScaffoldingClient, ScaffoldingServer, SCAFFOLDING_HOSTNAME_PREFIX, TERRACOTTA_HOST_VIP,
};
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use quartz_core::paths;
use serde::{Deserialize, Serialize};
use socket2::{Domain, Protocol, SockAddr, Socket, Type};
use std::io::{Read, Write};
use std::mem::MaybeUninit;
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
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

/// 缓存的远端动态公共节点列表（避免每次开房重复请求）。
static REMOTE_NODES_CACHE: Mutex<Option<Vec<String>>> = Mutex::new(None);

/// 进程内 EasyTier 专用异步运行时（供后台 Scaffolding 握手与动态端口转发 RPC 使用）。
static MP_RUNTIME: LazyLock<tokio::runtime::Runtime> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("multiplayer tokio runtime")
});

struct ActiveInstance {
    generation: u64,
    instance: Arc<Mutex<NetworkInstance>>,
    scaffolding_server: Option<ScaffoldingServer>,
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

// iOS 后台联机静音音频保活（对齐 Prisma Ⅱ SilentAudioPlayer，实现位于 QuartzLifecycle.m）。
// 联机会话或自动等待扫描期间保持音频会话活跃，避免切换至微信/QQ 分享联机码时被系统挂起断连。
#[cfg(target_os = "ios")]
extern "C" {
    fn quartz_ios_mp_keepalive_start();
    fn quartz_ios_mp_keepalive_stop();
}

#[inline]
fn ios_keepalive_start() {
    #[cfg(target_os = "ios")]
    unsafe {
        quartz_ios_mp_keepalive_start();
    }
}

#[inline]
fn ios_keepalive_stop() {
    #[cfg(target_os = "ios")]
    unsafe {
        quartz_ios_mp_keepalive_stop();
    }
}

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

/// 解析 EasyTier 节点 URI 为 `(scheme, host, port)`，用于并发可达性预检。
fn parse_relay_uri(uri: &str) -> Option<(String, String, u16)> {
    let trimmed = uri.trim();
    let (scheme_raw, rest) = trimmed.split_once("://")?;
    let scheme = scheme_raw.to_ascii_lowercase();
    let authority = rest.split('/').next()?.trim();
    if authority.is_empty() {
        return None;
    }
    let default_port = match scheme.as_str() {
        "https" | "wss" => 443,
        "http" | "ws" => 80,
        _ => 11010,
    };
    let (host, port) = if let Some(after_bracket) = authority.strip_prefix('[') {
        let (ipv6_host, tail) = after_bracket.split_once(']')?;
        let port = tail
            .strip_prefix(':')
            .and_then(|p| p.parse::<u16>().ok())
            .unwrap_or(default_port);
        (ipv6_host.to_string(), port)
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        match p.parse::<u16>() {
            Ok(port) if port > 0 => (h.to_string(), port),
            _ => (authority.to_string(), default_port),
        }
    } else {
        (authority.to_string(), default_port)
    };
    if host.is_empty() {
        return None;
    }
    Some((scheme, host, port))
}

/// 探测单个中继节点是否在超时内可达（TCP/HTTP/HTTPS/WS 走非阻塞 TCP 握手，UDP/WG 校验 DNS 解析）。
fn probe_single_relay_peer(uri: &str, timeout: Duration) -> bool {
    let Some((scheme, host, port)) = parse_relay_uri(uri) else {
        return false;
    };
    let Ok(addrs_iter) = (host.as_str(), port).to_socket_addrs() else {
        return false;
    };
    let addrs: Vec<_> = addrs_iter.take(3).collect();
    if addrs.is_empty() {
        return false;
    }
    if scheme == "udp" || scheme == "wg" {
        return true;
    }
    for addr in addrs {
        if TcpStream::connect_timeout(&addr, timeout).is_ok() {
            return true;
        }
    }
    false
}

/// 并发预检全部中继节点（参考 Prisma Ⅱ TerracottaManager Task223/255）：
/// - 所有节点在独立线程中并发探测，总耗时不超过单次 `timeout`（默认 2 秒）；
/// - 只要有任意 1 个节点可达，立即放行并将可达节点排在最前面优先连接；
/// - 若所有节点全部不可达，立即快速失败并给出明确中文排查提示，避免用户干等 15-30 秒。
pub fn precheck_relay_peers(peers: &[String], timeout: Duration) -> Result<(Vec<String>, usize), String> {
    if peers.is_empty() {
        return Err("未配置任何中继节点".into());
    }
    let results: Vec<(usize, bool)> = std::thread::scope(|scope| {
        let handles: Vec<_> = peers
            .iter()
            .enumerate()
            .map(|(idx, uri)| {
                let uri = uri.as_str();
                scope.spawn(move || (idx, probe_single_relay_peer(uri, timeout)))
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap_or((usize::MAX, false)))
            .collect()
    });

    let mut reachable = Vec::new();
    let mut unreachable = Vec::new();
    for (idx, ok) in results {
        if let Some(uri) = peers.get(idx) {
            if ok {
                reachable.push(uri.clone());
            } else {
                unreachable.push(uri.clone());
            }
        }
    }

    let reachable_count = reachable.len();
    if reachable_count == 0 {
        return Err(format!(
            "无法连接任何公共中继节点（已并发探测 {} 个节点均超时或不可达），请检查网络连接、关闭干扰代理或更换自定义中继节点",
            peers.len()
        ));
    }

    // 可达节点优先排前，其余节点仍保留作为后续断线重连备选
    reachable.extend(unreachable);
    Ok((reachable, reachable_count))
}

fn checksum4_v1(room_id: u32, port: u16) -> u8 {
    let mut x = (room_id ^ ((port as u32) << 4) ^ 0x5A3C9) & 0xF_FFFF;
    let mut acc = 0u8;
    for _ in 0..5 {
        acc ^= (x & 0xF) as u8;
        x >>= 4;
    }
    acc & 0xF
}

fn checksum4_v2(room_id: u32, port: u16, secret_key: u64) -> u8 {
    let mut x = ((room_id as u64) << 40)
        ^ ((port as u64) << 24)
        ^ (secret_key & 0xFF_FFFF_FFFF)
        ^ 0x9E37_79B9_7F4A_7C15;
    let mut acc = 0u8;
    for _ in 0..16 {
        acc ^= (x & 0xF) as u8;
        x >>= 4;
    }
    acc & 0xF
}

fn splitmix64(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// 不可逆密钥派生：基于联机码内携带的 40-bit 独立随机密钥 `secret_key` + `room_id` + `host_port`
/// 派生 128-bit `network_secret`，杜绝通过公共中继上可见的 `network_name`（仅含 `room_id`）反推密码。
fn derive_network_identity_v2(room_id: u32, host_port: u16, secret_key: u64) -> (String, String) {
    let rid = room_id & 0xF_FFFF;
    let sk = secret_key & 0xFF_FFFF_FFFF;
    let network_name = format!("quartz-lan-{rid:05x}");
    let seed_a = sk
        ^ ((rid as u64).wrapping_mul(0xD6E8_FEB8_6659_FD93))
        ^ ((host_port as u64).rotate_left(37))
        ^ 0x517C_C1B7_2722_0A95;
    let h1 = splitmix64(seed_a);
    let h2 = splitmix64(h1 ^ sk.rotate_left(19) ^ 0xA24B_AED4_963E_E407);
    let network_secret = format!("qz2-{h1:016x}-{h2:016x}");
    (network_name, network_secret)
}

/// 兼容旧版 8 字符联机码 `QZ-XXXX-XXXX` 的密钥派生（仅用于解析旧客户端发来的邀请码）。
fn derive_network_identity_v1(room_id: u32, host_port: u16) -> (String, String) {
    let rid = room_id & 0xF_FFFF;
    let network_name = format!("quartz-lan-{rid:05x}");
    let network_secret = format!("qz-sec-{:05x}-{host_port:04x}", rid ^ 0xA5A5A);
    (network_name, network_secret)
}

/// 从操作系统 CSPRNG（`/dev/urandom`）读取 64-bit 随机熵；不可用时退回高精度时间戳 + PID + 计数器混合。
fn next_random_u64() -> u64 {
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    #[cfg(unix)]
    {
        if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
            let mut buf = [0u8; 8];
            if f.read_exact(&mut buf).is_ok() {
                return u64::from_le_bytes(buf);
            }
        }
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9E37_79B9_7F4A_7C15);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id() as u64;
    splitmix64(nanos ^ seq.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ pid.rotate_left(17))
}

/// 生成随机 20-bit 房间号与 40-bit 独立随机密钥。
fn next_room_credentials() -> (u32, u64) {
    let r1 = next_random_u64();
    let r2 = next_random_u64();
    let rid = (r1 as u32) & 0xF_FFFF;
    let room_id = if rid == 0 { 0x1_2345 } else { rid };
    let sk = r2 & 0xFF_FFFF_FFFF;
    let secret_key = if sk == 0 { 0xA5_5A3C_91F2 } else { sk };
    (room_id, secret_key)
}

/// 根据房间号、端口与 40-bit 独立随机密钥编码高熵 v2 联机码 `QZ-XXXX-XXXX-XXXX-XXXX`（80 bit）。
pub fn generate_invite_code_v2(room_id: u32, host_port: u16, secret_key: u64) -> String {
    let rid = (room_id & 0xF_FFFF) as u128;
    let port = host_port as u128;
    let sk = (secret_key & 0xFF_FFFF_FFFF) as u128;
    let chk = checksum4_v2(room_id & 0xF_FFFF, host_port, secret_key & 0xFF_FFFF_FFFF) as u128;
    // 80-bit payload: [20b room_id][16b host_port][40b secret_key][4b checksum]
    let packed: u128 = (rid << 60) | (port << 44) | (sk << 4) | chk;
    let mut chars = [b' '; 16];
    for i in 0..16 {
        let shift = (15 - i) * 5;
        let idx = ((packed >> shift) & 0x1F) as usize;
        chars[i] = INVITE_ALPHABET[idx];
    }
    format!(
        "QZ-{}-{}-{}-{}",
        std::str::from_utf8(&chars[0..4]).unwrap(),
        std::str::from_utf8(&chars[4..8]).unwrap(),
        std::str::from_utf8(&chars[8..12]).unwrap(),
        std::str::from_utf8(&chars[12..16]).unwrap(),
    )
}

/// 兼容旧签名：使用独立随机密钥生成高熵 v2 联机码。
pub fn generate_invite_code(room_id: u32, host_port: u16) -> String {
    let (_, secret_key) = next_room_credentials();
    generate_invite_code_v2(room_id, host_port, secret_key)
}

/// 解析并校验联机码（支持新版高熵 16 位 `QZ-XXXX-XXXX-XXXX-XXXX` 及兼容旧版 8 位 `QZ-XXXX-XXXX`）。
pub fn parse_invite_code(code: &str) -> Result<ParsedInvite, String> {
    let cleaned: String = code
        .trim()
        .to_ascii_uppercase()
        .chars()
        .filter(|c| *c != '-' && !c.is_whitespace())
        .collect();
    let body = cleaned.strip_prefix("QZ").unwrap_or(&cleaned);
    match body.len() {
        16 => {
            let mut packed: u128 = 0;
            for b in body.bytes() {
                let pos = INVITE_ALPHABET
                    .iter()
                    .position(|&c| c == b)
                    .ok_or_else(|| format!("联机码包含无效字符：{}", b as char))?;
                packed = (packed << 5) | (pos as u128);
            }
            let room_id = ((packed >> 60) & 0xF_FFFF) as u32;
            let host_port = ((packed >> 44) & 0xFFFF) as u16;
            let secret_key = ((packed >> 4) & 0xFF_FFFF_FFFF) as u64;
            let chk = (packed & 0xF) as u8;
            if checksum4_v2(room_id, host_port, secret_key) != chk {
                return Err("联机码校验失败，请检查是否输入有误".into());
            }
            if host_port == 0 {
                return Err("联机码中的端口无效".into());
            }
            let (network_name, network_secret) =
                derive_network_identity_v2(room_id, host_port, secret_key);
            let canonical_code = generate_invite_code_v2(room_id, host_port, secret_key);
            Ok(ParsedInvite {
                room_id,
                host_port,
                network_name,
                network_secret,
                canonical_code,
            })
        }
        8 => {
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
            if checksum4_v1(room_id, host_port) != chk {
                return Err("联机码校验失败，请检查是否输入有误".into());
            }
            if host_port == 0 {
                return Err("联机码中的端口无效".into());
            }
            let (network_name, network_secret) = derive_network_identity_v1(room_id, host_port);
            let mut chars = [b' '; 8];
            for i in 0..8 {
                let shift = (7 - i) * 5;
                let idx = ((packed >> shift) & 0x1F) as usize;
                chars[i] = INVITE_ALPHABET[idx];
            }
            let canonical_code = format!(
                "QZ-{}-{}",
                std::str::from_utf8(&chars[0..4]).unwrap(),
                std::str::from_utf8(&chars[4..8]).unwrap()
            );
            Ok(ParsedInvite {
                room_id,
                host_port,
                network_name,
                network_secret,
                canonical_code,
            })
        }
        other => Err(format!(
            "联机码格式错误，应为 QZ-XXXX-XXXX-XXXX-XXXX（当前有效字符 {other} 位）"
        )),
    }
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

fn parse_port_after(tail: &str, max_skip_chars: usize) -> Option<u16> {
    let mut skipped = 0usize;
    let mut iter = tail.chars().peekable();
    while let Some(&c) = iter.peek() {
        if c.is_ascii_digit() {
            break;
        }
        if skipped >= max_skip_chars {
            return None;
        }
        iter.next();
        skipped += 1;
    }
    let digits: String = iter.take_while(|c| c.is_ascii_digit()).collect();
    if digits.len() < 2 || digits.len() > 5 {
        return None;
    }
    let port = digits.parse::<u16>().ok()?;
    (port > 0).then_some(port)
}

/// 匹配 `"hosted on 0.0.0.0:54321"` / `"hosted on *:54321"` 等 IP/通配符加端口格式。
fn parse_port_from_host_colon(tail: &str) -> Option<u16> {
    let trimmed = tail.trim_start();
    let mut chars = trimmed.chars().peekable();
    let mut host_len = 0usize;
    while let Some(&c) = chars.peek() {
        if c.is_ascii_digit() || c == '.' || c == '*' {
            chars.next();
            host_len += 1;
        } else {
            break;
        }
    }
    if host_len == 0 {
        return None;
    }
    match chars.next() {
        Some(':') | Some('：') => {
            let rest: String = chars.collect();
            parse_port_after(&rest, 2)
        }
        _ => None,
    }
}

/// 从 Minecraft `latest.log` 内容中提取最近一次「对局域网开放」的端口号。
/// 全面覆盖 MC 1.x–26.x 英文、简体中文、繁体中文及 IP:端口格式（对齐 Prisma Ⅱ LanPortDetector Task251）。
pub fn extract_lan_port_from_log(log_text: &str) -> Option<u16> {
    for line in log_text.lines().rev() {
        // 1) 简体/繁体中文实机日志格式（含 MC 26.x 聊天行「此世界现已对局域网开放。端口号为[65488]」）
        for (marker, max_skip) in [
            ("端口号为", 4),
            ("本地游戏已在端口", 4),
            ("本機遊戲已在連接埠", 4),
            ("本機遊戲已在端口", 4),
            ("已在連接埠", 4),
            ("已在端口", 4),
            ("现已对局域网开放", 12),
        ] {
            if let Some(idx) = line.find(marker) {
                let tail = &line[idx + marker.len()..];
                if let Some(port) = parse_port_after(tail, max_skip) {
                    return Some(port);
                }
            }
        }

        // 2) 英文日志格式（大小写不敏感，含 MC 26.x "Published LAN server on port 65488"）
        let lower = line.to_ascii_lowercase();
        for (marker, max_skip) in [
            ("published lan server on port", 6),
            ("local game hosted on port", 6),
            ("lan server started on port", 6),
            ("started serving on", 6),
        ] {
            if let Some(idx) = lower.find(marker) {
                let tail = &lower[idx + marker.len()..];
                if let Some(port) = parse_port_after(tail, max_skip) {
                    return Some(port);
                }
            }
        }

        // 3) IP/通配符格式："Local game hosted on 0.0.0.0:54321" / "hosted on *:54321"
        if let Some(idx) = lower.find("hosted on ") {
            let tail = &lower[idx + "hosted on ".len()..];
            if let Some(port) = parse_port_from_host_colon(tail) {
                return Some(port);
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

/// 组装标准陶瓦（Terracotta）房主 EasyTier 用户态 TOML（与 HMCL / FCL / ZL2 / 陶瓦 100% 互通）。
pub fn build_terracotta_host_toml(
    network_name: &str,
    network_secret: &str,
    scaffolding_port: u16,
    mc_port: u16,
    relay_peers: &[String],
) -> String {
    let hostname = format!("{SCAFFOLDING_HOSTNAME_PREFIX}{scaffolding_port}");
    let mut toml = format!(
        "instance_name = \"quartz-host\"\n\
         hostname = {}\n\
         ipv4 = \"{TERRACOTTA_HOST_VIP}/24\"\n\
         listeners = [\"udp://0.0.0.0:0\", \"tcp://0.0.0.0:0\"]\n\
         tcp_whitelist = [\"{scaffolding_port}\", \"{mc_port}\"]\n\
         udp_whitelist = [\"{mc_port}\"]\n\
         \n\
         [network_identity]\n\
         network_name = {}\n\
         network_secret = {}\n",
        toml_escape(&hostname),
        toml_escape(network_name.trim()),
        toml_escape(network_secret.trim()),
    );
    append_peers_toml(&mut toml, relay_peers);
    append_optimized_flags_toml(&mut toml);
    toml
}

/// 组装标准陶瓦（Terracotta）访客 EasyTier 用户态 TOML（端口转发在发现房主 Scaffolding 后通过 RPC 动态添加）。
pub fn build_terracotta_guest_toml(
    network_name: &str,
    network_secret: &str,
    relay_peers: &[String],
) -> String {
    let mut toml = format!(
        "instance_name = \"quartz-guest\"\n\
         dhcp = true\n\
         listeners = [\"udp://0.0.0.0:0\", \"tcp://0.0.0.0:0\"]\n\
         tcp_whitelist = [\"0\"]\n\
         udp_whitelist = [\"0\"]\n\
         \n\
         [network_identity]\n\
         network_name = {}\n\
         network_secret = {}\n",
        toml_escape(network_name.trim()),
        toml_escape(network_secret.trim()),
    );
    append_peers_toml(&mut toml, relay_peers);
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

/// 查询指定 EasyTier 实例的运行态、对端路由数与错误信息。
async fn inspect_instance_async(inst: Arc<Mutex<NetworkInstance>>) -> (bool, usize, Option<String>) {
    let (running, error, api_service) = {
        let Ok(guard) = inst.lock() else {
            return (false, 0, None);
        };
        let running = guard.is_easytier_running();
        let error = guard
            .get_latest_error_msg()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let api = guard.get_api_service();
        (running, error, api)
    };
    let peers = if let Some(service) = api_service {
        service
            .get_peer_manage_service()
            .list_route(BaseController::default(), ListRouteRequest::default())
            .await
            .map(|r| r.routes.len())
            .unwrap_or(0)
    } else {
        0
    };
    (running, peers, error)
}

/// 异步安全地查询进程内 EasyTier 实时运行状态。
async fn inspect_live_instance_async() -> (bool, usize, Option<String>) {
    let inst = ACTIVE_INST
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|a| a.instance.clone()));
    match inst {
        Some(i) => inspect_instance_async(i).await,
        None => (false, 0, None),
    }
}

/// 同步线程查询（仅用于非 Tokio 后台心跳线程）。
fn inspect_live_instance_sync() -> (bool, usize, Option<String>) {
    let inst = ACTIVE_INST
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|a| a.instance.clone()));
    match inst {
        Some(i) => MP_RUNTIME.block_on(inspect_instance_async(i)),
        None => (false, 0, None),
    }
}

/// 在 EasyTier 路由表中查找陶瓦房主节点（`hostname = "scaffolding-mc-server-<port>"`）。
async fn find_scaffolding_host(inst: &Arc<Mutex<NetworkInstance>>) -> Option<(Ipv4Addr, u16)> {
    let service = inst.lock().ok()?.get_api_service()?;
    let resp = service
        .get_peer_manage_service()
        .list_route(BaseController::default(), ListRouteRequest::default())
        .await
        .ok()?;
    for route in resp.routes {
        if let Some(port_str) = route.hostname.strip_prefix(SCAFFOLDING_HOSTNAME_PREFIX) {
            if let Ok(port) = port_str.parse::<u16>() {
                if port > 0 {
                    let ip = route
                        .ipv4_addr
                        .and_then(|inet| inet.address)
                        .map(|addr| Ipv4Addr::from(addr.addr.to_be_bytes()))
                        .unwrap_or(Ipv4Addr::new(10, 144, 144, 1));
                    return Some((ip, port));
                }
            }
        }
    }
    None
}

/// 通过 EasyTier ConfigService RPC 动态追加端口转发规则（免重启实例，与官方 Terracotta 一致）。
async fn patch_add_port_forwards(
    inst: &Arc<Mutex<NetworkInstance>>,
    forwards: Vec<(SocketAddr, SocketAddr, SocketType)>,
) -> bool {
    let Some(service) = inst.lock().ok().and_then(|g| g.get_api_service()) else {
        return false;
    };
    let patches = forwards
        .into_iter()
        .map(|(local, remote, proto)| PortForwardPatch {
            action: ConfigPatchAction::Add as i32,
            cfg: Some(PortForwardConfigPb {
                bind_addr: Some(local.into()),
                dst_addr: Some(remote.into()),
                socket_type: proto as i32,
            }),
        })
        .collect();
    service
        .get_config_service()
        .patch_config(
            BaseController::default(),
            PatchConfigRequest {
                patch: Some(InstanceConfigPatch {
                    port_forwards: patches,
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .await
        .is_ok()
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
    scaffolding_server: Option<ScaffoldingServer>,
) -> Result<(u64, Arc<Mutex<NetworkInstance>>), String> {
    let _ = stop();

    let dir = mp_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("联机目录创建失败：{e}"))?;
    let _ = std::fs::write(log_path(), summary_log);

    let loader = TomlConfigLoader::new_from_str(toml_str).map_err(|e| {
        let msg = format!("EasyTier 配置解析失败：{e}");
        append_log(&format!("[quartz] ERROR: {msg}"));
        msg
    })?;

    let mut instance = NetworkInstance::new(loader, ConfigFileControl::STATIC_CONFIG);
    instance.start().map_err(|e| {
        let msg = format!("EasyTier 用户态实例启动失败：{e}");
        append_log(&format!("[quartz] ERROR: {msg}"));
        msg
    })?;
    let inst_arc = Arc::new(Mutex::new(instance));

    ios_keepalive_start();

    let generation = MP_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let invite_code_for_broadcast = room
        .as_ref()
        .map(|r| r.invite_code.clone())
        .unwrap_or_else(|| "LAN".to_string());

    *ACTIVE_INST.lock().map_err(|_| "联机状态锁中毒")? = Some(ActiveInstance {
        generation,
        instance: inst_arc.clone(),
        scaffolding_server,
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

            let active_port = ACTIVE_INST
                .lock()
                .ok()
                .and_then(|g| g.as_ref().filter(|a| a.generation == generation).map(|a| a.local_port))
                .unwrap_or(local_port);
            let reachable = active_port > 0 && probe_mc_tcp_ping(active_port, Duration::from_secs(2));
            let next_health = if reachable {
                if !ever_healthy || fail_streak >= 3 {
                    append_log(&format!(
                        "[quartz] MC 端口 127.0.0.1:{active_port} 探活正常（0xFE -> 0xFF）"
                    ));
                }
                ever_healthy = true;
                fail_streak = 0;
                "healthy"
            } else if ever_healthy {
                fail_streak = fail_streak.saturating_add(1);
                if fail_streak == 3 {
                    append_log(&format!(
                        "[quartz] 警告：连续 3 次探测 MC 端口 127.0.0.1:{active_port} 无响应，请确认房主世界未关闭"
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

    Ok((generation, inst_arc))
}

/// 停止房主自动等待扫描（不影响已建好的房间）。
pub fn cancel_host_auto_scan() {
    HOST_SCAN_GEN.fetch_add(1, Ordering::SeqCst);
    HOST_SCANNING.store(false, Ordering::SeqCst);
    let has_active = ACTIVE_INST
        .lock()
        .ok()
        .map(|g| g.is_some())
        .unwrap_or(false);
    if !has_active {
        ios_keepalive_stop();
    }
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
    ios_keepalive_start();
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

/// 房主一键开房：生成标准陶瓦（Terracotta）联机码 `U/XXXX-XXXX-XXXX-XXXX`，
/// 启动进程内 Scaffolding TCP 服务端 + EasyTier Host 节点，与 HMCL / FCL / ZL2 / 陶瓦 100% 互通。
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

    let resolved_peers = resolve_relay_peers(relay_peer.as_deref(), true);
    let (relay_peers, reachable_count) = precheck_relay_peers(&resolved_peers, Duration::from_secs(2))?;
    let primary_relay = relay_peers
        .first()
        .cloned()
        .unwrap_or_else(|| DEFAULT_RELAY_PEER.to_string());

    let tc = scaffolding::generate_terracotta_code();
    let scaff_server = ScaffoldingServer::start(host_port, None)
        .map_err(|e| format!("陶瓦 Scaffolding 控制服务启动失败：{e}"))?;
    let scaff_port = scaff_server.port();

    let toml_str = build_terracotta_host_toml(
        &tc.network_name,
        &tc.network_secret,
        scaff_port,
        host_port,
        &relay_peers,
    );

    let session = RoomSession {
        role: "host".to_string(),
        invite_code: tc.code.clone(),
        host_port,
        local_port: host_port,
        join_address: format!("127.0.0.1:{host_port}"),
        relay_peer: primary_relay.clone(),
        relay_peers: relay_peers.clone(),
        network_name: tc.network_name.clone(),
    };

    let summary = format!(
        "[quartz] 启动房主模式 EasyTier + 陶瓦 Scaffolding 互通核心 ({MP_VERSION})\n\
         [quartz] 陶瓦联机码={} (兼容 HMCL/FCL/ZL2/陶瓦) 中继预检={reachable_count}/{} 可达 (首选 {primary_relay}) Scaffolding={scaff_port} MC端口={host_port}\n",
        tc.code,
        relay_peers.len()
    );
    let _ = spawn_instance_with_toml(
        &toml_str,
        summary,
        host_port,
        true,
        Some(session.clone()),
        relay_peers.len(),
        false,
        Some(scaff_server),
    )?;
    Ok(session)
}

fn spawn_terracotta_guest_handshake(
    generation: u64,
    inst: Arc<Mutex<NetworkInstance>>,
    invite_code: String,
    preferred_local: Option<u16>,
) {
    std::thread::spawn(move || {
        let is_still_mine = || {
            ACTIVE_INST
                .lock()
                .ok()
                .and_then(|g| g.as_ref().map(|a| a.generation == generation))
                .unwrap_or(false)
        };

        // 1) 等待 EasyTier 路由表发现房主节点 `scaffolding-mc-server-<port>`
        let mut discovered: Option<(Ipv4Addr, u16)> = None;
        for _ in 0..40 {
            if !is_still_mine() {
                return;
            }
            if let Some(found) = MP_RUNTIME.block_on(find_scaffolding_host(&inst)) {
                discovered = Some(found);
                break;
            }
            std::thread::sleep(Duration::from_millis(1200));
        }

        let Some((host_ip, remote_scaff_port)) = discovered else {
            append_log("[quartz] ERROR: 未在虚拟网络中发现房主 Scaffolding 服务，请确认房主房间在线且联机码无误");
            return;
        };
        append_log(&format!(
            "[quartz] 已发现陶瓦房主节点 {host_ip}（Scaffolding 端口 {remote_scaff_port}），正在建立控制隧道…"
        ));

        // 2) 动态添加 Scaffolding 控制端口转发
        let local_scaff_port = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0))
            .ok()
            .and_then(|l| l.local_addr().ok())
            .map(|a| a.port())
            .unwrap_or(0);
        if local_scaff_port == 0 {
            append_log("[quartz] ERROR: 无法分配本地 Scaffolding 控制端口");
            return;
        }
        let scaff_added = MP_RUNTIME.block_on(patch_add_port_forwards(
            &inst,
            vec![(
                SocketAddr::from(SocketAddrV4::new(Ipv4Addr::LOCALHOST, local_scaff_port)),
                SocketAddr::from(SocketAddrV4::new(host_ip, remote_scaff_port)),
                SocketType::Tcp,
            )],
        ));
        if !scaff_added {
            append_log("[quartz] ERROR: 动态添加 Scaffolding 控制端口转发失败");
            return;
        }

        // 3) 连接 Scaffolding 服务端：校验 c:ping 指纹并查询 c:server_port
        let mut client_opt: Option<ScaffoldingClient> = None;
        for _ in 0..25 {
            if !is_still_mine() {
                return;
            }
            if let Ok(mut cli) = ScaffoldingClient::connect(
                IpAddr::V4(Ipv4Addr::LOCALHOST),
                local_scaff_port,
                Duration::from_secs(4),
            ) {
                if cli.verify_ping() {
                    client_opt = Some(cli);
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(1200));
        }

        let Some(mut client) = client_opt else {
            append_log("[quartz] ERROR: Scaffolding c:ping 握手超时，无法连接到房主控制服务");
            return;
        };

        let Some(remote_mc_port) = client.fetch_server_port() else {
            append_log("[quartz] ERROR: 从房主获取 MC 游戏端口失败（c:server_port）");
            return;
        };
        let guest_local_port = pick_guest_local_port(preferred_local, remote_mc_port);

        // 4) 动态添加 MC TCP + UDP 端口转发
        let mc_added = MP_RUNTIME.block_on(patch_add_port_forwards(
            &inst,
            vec![
                (
                    SocketAddr::from(SocketAddrV4::new(Ipv4Addr::LOCALHOST, guest_local_port)),
                    SocketAddr::from(SocketAddrV4::new(host_ip, remote_mc_port)),
                    SocketType::Tcp,
                ),
                (
                    SocketAddr::from(SocketAddrV4::new(Ipv4Addr::LOCALHOST, guest_local_port)),
                    SocketAddr::from(SocketAddrV4::new(host_ip, remote_mc_port)),
                    SocketType::Udp,
                ),
            ],
        ));
        if !mc_added {
            append_log("[quartz] ERROR: 动态添加 MC 游戏端口转发失败");
            return;
        }

        // 5) 更新会话端口并开启本地局域网广播（让游戏「多人游戏」列表自动刷出房间）
        let lan_ok = spawn_lan_broadcaster(guest_local_port, invite_code.clone(), generation);
        if let Ok(mut guard) = ACTIVE_INST.lock() {
            if let Some(active) = guard.as_mut() {
                if active.generation == generation {
                    active.local_port = guest_local_port;
                    active.has_port_forward = true;
                    active.lan_broadcasting = lan_ok;
                    if let Some(room) = active.room.as_mut() {
                        room.host_port = remote_mc_port;
                        room.local_port = guest_local_port;
                        room.join_address = format!("127.0.0.1:{guest_local_port}");
                    }
                }
            }
        }
        append_log(&format!(
            "[quartz] 陶瓦握手成功！MC 端口转发已就绪：127.0.0.1:{guest_local_port} -> {host_ip}:{remote_mc_port} (TCP+UDP)"
        ));

        // 6) 每 5 秒发送 c:player_ping，让 HMCL / FCL / ZL2 / 陶瓦 房主保持访客在线状态
        let machine_id = scaffolding::local_machine_id();
        let vendor = format!("Quartz Launcher {}", env!("CARGO_PKG_VERSION"));
        loop {
            if !is_still_mine() {
                break;
            }
            let _ = client.send_player_ping(&machine_id, "Quartz Guest", &vendor);
            std::thread::sleep(Duration::from_secs(5));
        }
    });
}

/// 访客输入联机码一键加入：
/// - 优先识别标准陶瓦联机码 `U/XXXX-XXXX-XXXX-XXXX`（与 HMCL / FCL / ZL2 / 陶瓦 100% 互通）；
/// - 同时兼容旧版 Quartz 联机码 `QZ-...`。
pub fn join_room(
    invite_code: &str,
    local_port: Option<u16>,
    relay_peer: Option<String>,
) -> Result<RoomSession, String> {
    cancel_host_auto_scan();

    let resolved_peers = resolve_relay_peers(relay_peer.as_deref(), true);
    let (relay_peers, reachable_count) = precheck_relay_peers(&resolved_peers, Duration::from_secs(2))?;
    let primary_relay = relay_peers
        .first()
        .cloned()
        .unwrap_or_else(|| DEFAULT_RELAY_PEER.to_string());

    // 1) 标准陶瓦（Terracotta）联机码通道
    if let Some(tc) = scaffolding::parse_terracotta_code(invite_code) {
        let toml_str = build_terracotta_guest_toml(&tc.network_name, &tc.network_secret, &relay_peers);
        let session = RoomSession {
            role: "guest".to_string(),
            invite_code: tc.code.clone(),
            host_port: 0,
            local_port: local_port.unwrap_or(0),
            join_address: local_port
                .filter(|&p| p > 0)
                .map(|p| format!("127.0.0.1:{p}"))
                .unwrap_or_else(|| "正在通过陶瓦协议获取房主端口…".to_string()),
            relay_peer: primary_relay.clone(),
            relay_peers: relay_peers.clone(),
            network_name: tc.network_name.clone(),
        };
        let summary = format!(
            "[quartz] 启动访客模式 EasyTier + 陶瓦 Scaffolding 互通核心 ({MP_VERSION})\n\
             [quartz] 陶瓦联机码={} 中继预检={reachable_count}/{} 可达 (首选 {primary_relay}) 网络={}，正在发现房主并自动建立转发…\n",
            tc.code,
            relay_peers.len(),
            tc.network_name
        );
        let (generation, inst_arc) = spawn_instance_with_toml(
            &toml_str,
            summary,
            0,
            false,
            Some(session.clone()),
            relay_peers.len(),
            false,
            None,
        )?;
        spawn_terracotta_guest_handshake(generation, inst_arc, tc.code, local_port);
        return Ok(session);
    }

    // 2) 兼容旧版 Quartz 联机码 `QZ-...`
    let parsed = parse_invite_code(invite_code)?;
    let guest_local_port = pick_guest_local_port(local_port, parsed.host_port);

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
         [quartz] 联机码={} 中继预检={reachable_count}/{} 可达 (首选 {primary_relay}) 网络={} 端口转发=127.0.0.1:{guest_local_port} -> {HOST_LOOPBACK_MAPPED_IP}:{} (TCP+UDP)\n",
        parsed.canonical_code,
        relay_peers.len(),
        parsed.network_name,
        parsed.host_port
    );
    let _ = spawn_instance_with_toml(
        &toml_str,
        summary,
        guest_local_port,
        true,
        Some(session.clone()),
        relay_peers.len(),
        true,
        None,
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
    let resolved_peers = resolve_relay_peers(Some(&cfg.peer), false);
    let (peers, _reachable_count) = precheck_relay_peers(&resolved_peers, Duration::from_secs(2))?;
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
    let _ = spawn_instance_with_toml(
        &toml_str,
        summary,
        cfg.local_port,
        true,
        None,
        peers.len(),
        true,
        None,
    )?;
    Ok(())
}

/// 停止进程内 EasyTier Rust 用户态实例（同时退出房间与自动扫描）。
pub fn stop() -> Result<(), String> {
    cancel_host_auto_scan();
    let prev = ACTIVE_INST
        .lock()
        .map_err(|_| "联机状态锁中毒")?
        .take();
    let was_active = prev.is_some();
    if let Some(mut active) = prev {
        if let Some(srv) = active.scaffolding_server.take() {
            srv.stop();
        }
        if let Ok(inst) = active.instance.lock() {
            if let Some(notifier) = inst.get_stop_notifier() {
                notifier.notify_one();
            }
        }
    }
    ios_keepalive_stop();
    if was_active {
        append_log("[quartz] 已停止 EasyTier + 陶瓦联机核心");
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
        let code = generate_invite_code_v2(0x7B3E1, 54321, 0x12_3456_789A);
        assert!(code.starts_with("QZ-"));
        assert_eq!(code.len(), 22); // QZ-XXXX-XXXX-XXXX-XXXX

        let parsed = parse_invite_code(&code).expect("valid v2 invite code");
        assert_eq!(parsed.room_id, 0x7B3E1);
        assert_eq!(parsed.host_port, 54321);
        assert_eq!(parsed.canonical_code, code);
        assert!(parsed.network_secret.starts_with("qz2-"));

        // 相同 room_id + host_port 但不同独立密钥必须派生完全不同的 network_secret（杜绝由 network_name 反推密码）
        let code_b = generate_invite_code_v2(0x7B3E1, 54321, 0xFE_DCBA_9876);
        let parsed_b = parse_invite_code(&code_b).expect("valid v2 invite code b");
        assert_eq!(parsed_b.network_name, parsed.network_name);
        assert_ne!(parsed_b.network_secret, parsed.network_secret);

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
        // MC 26.x 实机日志格式（英文 / 简体中文聊天行 / 繁体中文 / IP:端口）
        assert_eq!(
            extract_lan_port_from_log("[12:00:03] [Server thread/INFO]: Published LAN server on port 65488\n"),
            Some(65488)
        );
        assert_eq!(
            extract_lan_port_from_log("[12:00:04] [Render thread/INFO]: [CHAT] 此世界现已对局域网开放。端口号为[65488]\n"),
            Some(65488)
        );
        assert_eq!(
            extract_lan_port_from_log("[12:00:05] [Render thread/INFO]: 本機遊戲已在連接埠 51234 上開啟\n"),
            Some(51234)
        );
        assert_eq!(
            extract_lan_port_from_log("[12:00:06] [Server thread/INFO]: Local game hosted on 0.0.0.0:54321\n"),
            Some(54321)
        );
        assert_eq!(
            extract_lan_port_from_log("[12:00:07] [Server thread/INFO]: Local game hosted on *:49152\n"),
            Some(49152)
        );
        assert_eq!(
            extract_lan_port_from_log("[12:00:08] [Server thread/INFO]: Local game hosted on port [38888]\n"),
            Some(38888)
        );
    }

    #[test]
    fn relay_precheck_prioritizes_reachable_and_fails_fast_when_all_down() {
        // 启动一个本机临时 TCP 监听模拟可达中继
        let listener = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0)).unwrap();
        let good_port = listener.local_addr().unwrap().port();
        // 找一个已关闭的本机端口模拟不可达中继
        let dead_port = {
            let tmp = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0)).unwrap();
            tmp.local_addr().unwrap().port()
        };

        let mixed = vec![
            format!("tcp://127.0.0.1:{dead_port}"),
            format!("tcp://127.0.0.1:{good_port}"),
        ];
        let (ordered, ok_count) =
            precheck_relay_peers(&mixed, Duration::from_millis(500)).expect("one peer reachable");
        assert_eq!(ok_count, 1);
        assert_eq!(ordered[0], format!("tcp://127.0.0.1:{good_port}"));
        assert_eq!(ordered.len(), 2);

        // 全部不可达时应快速失败并返回中文错误
        let all_dead = vec![format!("tcp://127.0.0.1:{dead_port}")];
        let err = precheck_relay_peers(&all_dead, Duration::from_millis(400)).unwrap_err();
        assert!(err.contains("无法连接任何公共中继节点"));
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

    #[test]
    fn terracotta_invite_code_roundtrip_and_chat_extraction() {
        let tc = scaffolding::generate_terracotta_code();
        assert!(tc.code.starts_with("U/"));
        assert_eq!(tc.code.len(), 21); // U/XXXX-XXXX-XXXX-XXXX
        assert!(tc.network_name.starts_with("scaffolding-mc-"));
        assert_eq!(tc.network_secret.len(), 9); // XXXX-XXXX

        // 直接粘贴整段聊天消息也能自动提取陶瓦联机码（含小写和 O/I 容错）
        let chat_msg = format!("快来玩！房间码：{} 记得进多人游戏", tc.code.to_lowercase());
        let parsed = scaffolding::parse_terracotta_code(&chat_msg).expect("should parse from chat");
        assert_eq!(parsed, tc);

        // 篡改一个字符后（大概率破坏 % 7 == 0）或非法前缀应失败
        assert!(scaffolding::parse_terracotta_code("U/INVALID-CODE").is_none());
    }

    #[test]
    fn terracotta_scaffolding_server_client_protocol_roundtrip() {
        let server = ScaffoldingServer::start(54321, Some("TestHost".into())).unwrap();
        let mut cli = ScaffoldingClient::connect(
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            server.port(),
            Duration::from_secs(2),
        )
        .unwrap();
        assert!(cli.verify_ping());
        assert_eq!(cli.fetch_server_port(), Some(54321));
        assert!(cli.send_player_ping("mid-guest-1", "Steve", "HMCL 3.6"));
        let (status, list_bytes) = cli.call("c:player_profiles_list", &[]).unwrap();
        assert_eq!(status, 0);
        let list: serde_json::Value = serde_json::from_slice(&list_bytes).unwrap();
        let arr = list.as_array().unwrap();
        assert_eq!(arr.len(), 2);
        assert_eq!(arr[0]["kind"], "HOST");
        assert_eq!(arr[1]["name"], "Steve");
        assert_eq!(arr[1]["kind"], "GUEST");
        server.stop();
    }

    #[test]
    fn terracotta_host_and_guest_toml_parse_cleanly() {
        let tc = scaffolding::generate_terracotta_code();
        let peers = resolve_relay_peers(None, true);
        let host_toml = build_terracotta_host_toml(&tc.network_name, &tc.network_secret, 34567, 54321, &peers);
        let host_loader = TomlConfigLoader::new_from_str(&host_toml).expect("terracotta host toml valid");
        assert!(host_loader.get_flags().no_tun);
        assert_eq!(host_loader.get_hostname(), "scaffolding-mc-server-34567");

        let guest_toml = build_terracotta_guest_toml(&tc.network_name, &tc.network_secret, &peers);
        let guest_loader = TomlConfigLoader::new_from_str(&guest_toml).expect("terracotta guest toml valid");
        assert!(guest_loader.get_flags().no_tun);
    }
}
