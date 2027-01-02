//! Minecraft 局域网自动探测（UDP 组播 + latest.log 正则）、MC 0xFE 探活与访客侧 FakeServer 广播。

use super::{append_log, ACTIVE_INST};
use quartz_core::paths;
use serde::{Deserialize, Serialize};
use socket2::{Domain, Protocol, SockAddr, Socket, Type};
use std::io::{Read, Write};
use std::mem::MaybeUninit;
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener, UdpSocket};
use std::time::{Duration, Instant};

/// Minecraft 局域网组播地址与端口（IPv4）。
pub(super) const MC_LAN_MULTICAST_V4: Ipv4Addr = Ipv4Addr::new(224, 0, 2, 60);
pub(super) const MC_LAN_MULTICAST_PORT: u16 = 4445;

/// Quartz 访客侧本地假服务器广播 MOTD 前缀（用于房主扫描器过滤自身广播，防止自扫自连）。
pub(super) const QUARTZ_FAKE_SERVER_MOTD_PREFIX: &str = "§b§lQuartz 联机房间";

#[derive(Debug, Clone, Serialize, Deserialize)]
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

pub(super) fn detect_lan_port_from_logs(instance_id: Option<&str>) -> Option<(u16, String)> {
    let mut candidates = Vec::new();
    let global_iso = quartz_core::settings::load()
        .version_isolation
        .unwrap_or(false);
    let game_dir = paths::resolve_game_dir(instance_id, global_iso);
    candidates.push(game_dir.join("logs").join("latest.log"));
    let mc_log = paths::minecraft_dir().join("logs").join("latest.log");
    if !candidates.contains(&mc_log) {
        candidates.push(mc_log);
    }
    let root_log = paths::logs_dir().join("latest.log");
    if !candidates.contains(&root_log) {
        candidates.push(root_log);
    }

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
pub(super) fn pick_guest_local_port(preferred_local: Option<u16>, host_port: u16) -> u16 {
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
pub(super) fn spawn_lan_broadcaster(local_port: u16, invite_code: String, generation: u64) -> bool {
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
