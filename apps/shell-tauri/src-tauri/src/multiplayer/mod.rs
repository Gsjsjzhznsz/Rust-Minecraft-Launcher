//! 多人联机后端：进程内纯 Rust EasyTier 用户态核心 + 官方陶瓦 Scaffolding v2 互通协议。

pub mod invite;
pub mod lan;
pub mod relay;
pub mod scaffolding;
#[cfg(test)]
mod tests;

pub use invite::{generate_invite_code, generate_invite_code_v2, parse_invite_code, ParsedInvite};
pub use lan::{
    detect_lan_port, extract_lan_port_from_log, parse_lan_advertisement, probe_lan_multicast_once,
    probe_mc_tcp_ping, LanPortProbe,
};
pub use relay::{
    build_easytier_toml, build_easytier_toml_with_peers, build_host_toml,
    build_terracotta_guest_toml, build_terracotta_host_toml, precheck_relay_peers,
    refresh_remote_relay_nodes, resolve_relay_peers, DEFAULT_RELAY_PEER, DEFAULT_RELAY_PEERS,
};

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
use lan::{detect_lan_port_from_logs, pick_guest_local_port, spawn_lan_broadcaster};
use relay::HOST_LOOPBACK_MAPPED_IP;
use quartz_core::paths;
use scaffolding::{
    ScaffoldingClient, ScaffoldingServer, SCAFFOLDING_HOSTNAME_PREFIX,
};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MP_VERSION: &str = "2.6.4 (Rust 用户态内置 · Zstd)";
const LOG_FILE: &str = "easytier.log";
const TAIL_LINES: usize = 16;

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
    handshake_error: Option<String>,
}

static ACTIVE_INST: Mutex<Option<ActiveInstance>> = Mutex::new(None);
pub(super) static MP_GENERATION: AtomicU64 = AtomicU64::new(0);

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

fn read_log_lines() -> Vec<String> {
    std::fs::read_to_string(log_path())
        .map(|s| s.lines().map(|l| l.to_string()).collect())
        .unwrap_or_default()
}


pub(super) fn append_log(line: &str) {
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
    let (has_active, has_pf, room, lan_broadcasting, mc_health, relay_count, handshake_error) = ACTIVE_INST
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
                    a.handshake_error.clone(),
                )
            })
        })
        .unwrap_or((false, false, None, false, "idle".to_string(), 0, None));

    let running = has_active && live_running;
    let error = handshake_error.or(live_error).or_else(|| {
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
        handshake_error: None,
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
        "[quartz] EasyTier 用户态核心已就绪（no-tun + smoltcp + Zstd，{relay_count} 节点冗余），本机端口 127.0.0.1:{local_port}"
    ));
    let initial_status = assemble_status(true, 0, None);
    write_status_snapshot_from(&initial_status);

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
    let (relay_peers, reachable_count) = match precheck_relay_peers(&resolved_peers, Duration::from_secs(4)) {
        Ok(res) => res,
        Err(warn) => {
            append_log(&format!("[quartz] 警告：{warn}；仍将使用全部 {} 个中继节点尝试后台建连", resolved_peers.len()));
            (resolved_peers, 0)
        }
    };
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
        let fail_handshake = |msg: &str| {
            append_log(&format!("[quartz] ERROR: {msg}"));
            if let Ok(mut guard) = ACTIVE_INST.lock() {
                if let Some(active) = guard.as_mut() {
                    if active.generation == generation {
                        active.handshake_error = Some(msg.to_string());
                    }
                }
            }
            let (live_running, peers, live_error) = inspect_live_instance_sync();
            let st = assemble_status(live_running, peers, live_error);
            write_status_snapshot_from(&st);
        };

        // 1) 等待 EasyTier 路由表发现房主节点 `scaffolding-mc-server-<port>`
        let mut discovered: Option<(Ipv4Addr, u16)> = None;
        for attempt in 1..=40 {
            if !is_still_mine() {
                return;
            }
            if let Some(found) = MP_RUNTIME.block_on(find_scaffolding_host(&inst)) {
                discovered = Some(found);
                break;
            }
            if attempt == 5 || attempt == 15 || attempt == 30 {
                let (_, peers, err) = MP_RUNTIME.block_on(inspect_instance_async(inst.clone()));
                if let Some(e) = err {
                    append_log(&format!("[quartz] 等待房主路由中（{attempt}/40，当前对端={peers}，最近错误={e}）"));
                } else {
                    append_log(&format!("[quartz] 等待房主路由中（{attempt}/40，当前对端={peers}）…"));
                }
            }
            std::thread::sleep(Duration::from_millis(1200));
        }

        let Some((host_ip, remote_scaff_port)) = discovered else {
            fail_handshake("未在虚拟网络中发现房主 Scaffolding 服务，请确认房主房间在线且联机码无误");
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
            fail_handshake("无法分配本地 Scaffolding 控制端口");
            return;
        }
        let scaff_added = MP_RUNTIME.block_on(patch_add_port_forwards(
            &inst,
            vec![(
                SocketAddr::from(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, local_scaff_port)),
                SocketAddr::from(SocketAddrV4::new(host_ip, remote_scaff_port)),
                SocketType::Tcp,
            )],
        ));
        if !scaff_added {
            fail_handshake("动态添加 Scaffolding 控制端口转发失败");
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
            fail_handshake("Scaffolding c:ping 握手超时，无法连接到房主控制服务");
            return;
        };

        let Some(remote_mc_port) = client.fetch_server_port() else {
            fail_handshake("从房主获取 MC 游戏端口失败（c:server_port）");
            return;
        };
        let guest_local_port = pick_guest_local_port(preferred_local, remote_mc_port);

        // 4) 动态添加 MC TCP + UDP 端口转发
        // 对齐官方 Terracotta（room.rs）：绑定 0.0.0.0 与 [::]，
        // 确保 MC 通过局域网组播源 IP（如 192.168.x.x）或 127.0.0.1 / ::1 直连均可命中转发端口。
        let mc_added = MP_RUNTIME.block_on(patch_add_port_forwards(
            &inst,
            vec![
                (
                    SocketAddr::from(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, guest_local_port)),
                    SocketAddr::from(SocketAddrV4::new(host_ip, remote_mc_port)),
                    SocketType::Tcp,
                ),
                (
                    SocketAddr::from(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, guest_local_port)),
                    SocketAddr::from(SocketAddrV4::new(host_ip, remote_mc_port)),
                    SocketType::Udp,
                ),
            ],
        ));
        if !mc_added {
            fail_handshake("动态添加 MC 游戏端口转发失败");
            return;
        }
        let _ = MP_RUNTIME.block_on(patch_add_port_forwards(
            &inst,
            vec![
                (
                    SocketAddr::from(std::net::SocketAddrV6::new(
                        std::net::Ipv6Addr::UNSPECIFIED,
                        guest_local_port,
                        0,
                        0,
                    )),
                    SocketAddr::from(SocketAddrV4::new(host_ip, remote_mc_port)),
                    SocketType::Tcp,
                ),
                (
                    SocketAddr::from(std::net::SocketAddrV6::new(
                        std::net::Ipv6Addr::UNSPECIFIED,
                        guest_local_port,
                        0,
                        0,
                    )),
                    SocketAddr::from(SocketAddrV4::new(host_ip, remote_mc_port)),
                    SocketType::Udp,
                ),
            ],
        ));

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
        let mc_ok = probe_mc_tcp_ping(guest_local_port, Duration::from_secs(2));
        if mc_ok {
            if let Ok(mut guard) = ACTIVE_INST.lock() {
                if let Some(active) = guard.as_mut() {
                    if active.generation == generation {
                        active.mc_health = "healthy".to_string();
                        active.handshake_error = None;
                    }
                }
            }
            append_log(&format!(
                "[quartz] 陶瓦握手成功！MC 连接校验通过：127.0.0.1:{guest_local_port} -> {host_ip}:{remote_mc_port} (TCP+UDP)"
            ));
        } else {
            append_log(&format!(
                "[quartz] 陶瓦握手成功！MC 端口转发已就绪：127.0.0.1:{guest_local_port} -> {host_ip}:{remote_mc_port} (TCP+UDP)，等待 MC 响应…"
            ));
        }
        let (live_running, peers, live_error) = inspect_live_instance_sync();
        let st = assemble_status(live_running, peers, live_error);
        write_status_snapshot_from(&st);

        // 6) 每 5 秒发送 c:player_ping，让 HMCL / FCL / ZL2 / 陶瓦 房主保持访客在线状态（断线自动重连）
        let machine_id = scaffolding::local_machine_id();
        let vendor = format!("Quartz Launcher {}", env!("CARGO_PKG_VERSION"));
        loop {
            if !is_still_mine() {
                break;
            }
            if !client.send_player_ping(&machine_id, "Quartz Guest", &vendor) {
                if let Ok(mut reconnected) = ScaffoldingClient::connect(
                    IpAddr::V4(Ipv4Addr::LOCALHOST),
                    local_scaff_port,
                    Duration::from_secs(4),
                ) {
                    if reconnected.verify_ping() {
                        client = reconnected;
                        let _ = client.send_player_ping(&machine_id, "Quartz Guest", &vendor);
                    }
                }
            }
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
    let (relay_peers, reachable_count) = match precheck_relay_peers(&resolved_peers, Duration::from_secs(4)) {
        Ok(res) => res,
        Err(warn) => {
            append_log(&format!("[quartz] 警告：{warn}；仍将使用全部 {} 个中继节点尝试后台建连", resolved_peers.len()));
            (resolved_peers, 0)
        }
    };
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

