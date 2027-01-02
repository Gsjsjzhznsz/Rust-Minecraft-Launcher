//! Terracotta（陶瓦）Scaffolding v2 联机码与 TCP 控制协议纯 Rust 实现。
//!
//! 与官方 Terracotta / HMCL / FCL / Zalith Launcher 2 / Prisma 保持字节级兼容：
//! - 联机码格式：`U/XXXX-XXXX-XXXX-XXXX`（Base34 字符表 `0-9A-HJ-NP-Z`，总值 `value % 7 == 0`）；
//!   - `network_name` = `scaffolding-mc-XXXX-XXXX`（前 8 位）
//!   - `network_secret` = `XXXX-XXXX`（后 8 位）
//! - 房主 EasyTier 节点名：`scaffolding-mc-server-<scaffolding_port>`，虚拟 IP `10.144.144.1/24`；
//! - TCP 帧格式：
//!   - 请求：`[1B kind_len][kind UTF-8][4B BE body_len][body]`
//!   - 响应：`[1B status (0=Ok)][4B BE resp_len][resp]`
//! - 标准协议：`c:ping`、`c:protocols`、`c:server_port`、`c:player_ping`、`c:player_profiles_list`。

use serde_json::{json, Value};
use socket2::{Domain, Protocol, SockAddr, Socket, Type};
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// 官方 Terracotta Base34 字符表（不含 I / O，解析时 I→1、O→0）。
pub const TERRACOTTA_CHARS: &[u8; 34] = b"0123456789ABCDEFGHJKLMNPQRSTUVWXYZ";

/// 官方 Terracotta `c:ping` 16 字节固定指纹。
pub const SCAFFOLDING_PING_FINGERPRINT: [u8; 16] = [
    0x41, 0x57, 0x48, 0x44, 0x86, 0x37, 0x40, 0x59,
    0x57, 0x44, 0x92, 0x43, 0x96, 0x99, 0x85, 0x01,
];

/// 官方 Terracotta 房主节点主机名前缀。
pub const SCAFFOLDING_HOSTNAME_PREFIX: &str = "scaffolding-mc-server-";

/// 官方 Terracotta 房主虚拟 IP。
pub const TERRACOTTA_HOST_VIP: &str = "10.144.144.1";

const SCAFFOLDING_IO_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_PACKET_BODY: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerracottaRoomCode {
    /// 规范格式：`U/XXXX-XXXX-XXXX-XXXX`
    pub code: String,
    /// EasyTier 网络名：`scaffolding-mc-XXXX-XXXX`
    pub network_name: String,
    /// EasyTier 网络密钥：`XXXX-XXXX`
    pub network_secret: String,
}

fn lookup_char(ch: char) -> Option<u8> {
    let normalized = match ch {
        'I' => '1',
        'O' => '0',
        c => c,
    };
    TERRACOTTA_CHARS
        .iter()
        .position(|&c| c as char == normalized)
        .map(|i| i as u8)
}

fn from_value(mut value: u128) -> TerracottaRoomCode {
    let mut code = String::with_capacity("U/XXXX-XXXX-XXXX-XXXX".len());
    code.push_str("U/");
    let mut network_name = String::with_capacity("scaffolding-mc-XXXX-XXXX".len());
    network_name.push_str("scaffolding-mc-");
    let mut network_secret = String::with_capacity("XXXX-XXXX".len());

    for i in 0..16 {
        let v = TERRACOTTA_CHARS[(value % 34) as usize] as char;
        value /= 34;

        if i == 4 || i == 8 || i == 12 {
            code.push('-');
        }
        code.push(v);

        if i < 8 {
            if i == 4 {
                network_name.push('-');
            }
            network_name.push(v);
        } else {
            if i == 12 {
                network_secret.push('-');
            }
            network_secret.push(v);
        }
    }

    TerracottaRoomCode {
        code,
        network_name,
        network_secret,
    }
}

/// 最大并发 Scaffolding TCP 连接数（防止异常客户端或恶意节点耗尽 iOS 沙盒线程配额）。
const MAX_CONCURRENT_CONNECTIONS: usize = 32;

struct ConnSlotGuard {
    active: Arc<AtomicUsize>,
}

impl Drop for ConnSlotGuard {
    fn drop(&mut self) {
        self.active.fetch_sub(1, Ordering::SeqCst);
    }
}

fn random_u128() -> u128 {
    let mut buf = [0u8; 16];
    if getrandom::getrandom(&mut buf).is_ok() {
        return u128::from_be_bytes(buf);
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0x9E37_79B9_7F4A_7C15_D6E8_FEB8_6659_FD93);
    let pid = std::process::id() as u128;
    nanos ^ pid.rotate_left(41) ^ 0x517C_C1B7_2722_0A95_A24B_AED4_963E_E407
}

/// 生成标准陶瓦（Terracotta）联机码 `U/XXXX-XXXX-XXXX-XXXX`（78.6 bit 真随机熵）。
pub fn generate_terracotta_code() -> TerracottaRoomCode {
    let modulus = 34u128.pow(16);
    let raw = random_u128() % modulus;
    let value = raw - (raw % 7);
    from_value(value)
}

/// 解析标准陶瓦联机码（支持直接粘贴整段聊天消息，自动滑动窗口提取 `U/XXXX-XXXX-XXXX-XXXX`）。
pub fn parse_terracotta_code(input: &str) -> Option<TerracottaRoomCode> {
    let chars: Vec<char> = input.to_ascii_uppercase().chars().collect();
    const SEG_LEN: usize = "U/XXXX-XXXX-XXXX-XXXX".len();
    if chars.len() < SEG_LEN {
        return None;
    }

    for window in chars.windows(SEG_LEN) {
        if window[0] != 'U' || window[1] != '/' {
            continue;
        }
        let body = &window[2..];
        let mut value: u128 = 0;
        let mut valid = true;
        for i in (0..body.len()).rev() {
            if i == 4 || i == 9 || i == 14 {
                if body[i] != '-' {
                    valid = false;
                    break;
                }
            } else if let Some(v) = lookup_char(body[i]) {
                value = value * 34 + v as u128;
            } else {
                valid = false;
                break;
            }
        }
        if valid && value % 7 == 0 {
            return Some(from_value(value));
        }
    }
    None
}

/// 生成稳定的本机 `machine_id`（用于 `c:player_ping` 与 `c:player_profiles_list`）。
pub fn local_machine_id() -> String {
    format!("quartz-{:016x}", (random_u128() as u64) ^ (std::process::id() as u64))
}

#[derive(Debug, Clone)]
struct GuestProfile {
    last_seen: Instant,
    machine_id: String,
    name: String,
    vendor: String,
}

struct HostState {
    mc_port: u16,
    host_machine_id: String,
    host_name: String,
    host_vendor: String,
    guests: Vec<GuestProfile>,
}

/// 房主侧进程内 Terracotta Scaffolding TCP 控制服务端。
pub struct ScaffoldingServer {
    port: u16,
    alive: Arc<AtomicBool>,
}

impl ScaffoldingServer {
    pub fn start(mc_port: u16, host_name: Option<String>) -> io::Result<Self> {
        let socket = Socket::new(Domain::IPV4, Type::STREAM, Some(Protocol::TCP))?;
        let _ = socket.set_reuse_address(true);
        socket.bind(&SockAddr::from(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0)))?;
        socket.listen(64)?;
        let port = socket.local_addr()?.as_socket().ok_or_else(|| {
            io::Error::new(io::ErrorKind::AddrNotAvailable, "scaffolding local_addr unavailable")
        })?.port();

        let alive = Arc::new(AtomicBool::new(true));
        let alive_accept = alive.clone();

        let state = Arc::new(Mutex::new(HostState {
            mc_port,
            host_machine_id: local_machine_id(),
            host_name: host_name.unwrap_or_else(|| "Quartz Host".to_string()),
            host_vendor: format!("Quartz Launcher {}", env!("CARGO_PKG_VERSION")),
            guests: Vec::new(),
        }));

        let active_conns = Arc::new(AtomicUsize::new(0));
        let listener: TcpListener = socket.into();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                if !alive_accept.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(mut stream) = stream else {
                    continue;
                };
                let prev = active_conns.fetch_add(1, Ordering::SeqCst);
                if prev >= MAX_CONCURRENT_CONNECTIONS {
                    active_conns.fetch_sub(1, Ordering::SeqCst);
                    drop(stream);
                    continue;
                }
                let _ = stream.set_read_timeout(Some(SCAFFOLDING_IO_TIMEOUT));
                let _ = stream.set_write_timeout(Some(SCAFFOLDING_IO_TIMEOUT));
                let state_conn = state.clone();
                let alive_conn = alive_accept.clone();
                let guard = ConnSlotGuard {
                    active: active_conns.clone(),
                };
                std::thread::spawn(move || {
                    let _guard = guard;
                    while alive_conn.load(Ordering::SeqCst) {
                        if handle_server_packet(&mut stream, &state_conn).is_err() {
                            break;
                        }
                    }
                });
            }
        });

        Ok(Self { port, alive })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn stop(&self) {
        if self.alive.swap(false, Ordering::SeqCst) {
            // 触发一次本机短连以立即唤醒阻塞中的 accept() 线程
            let _ = TcpStream::connect_timeout(
                &SocketAddr::from(SocketAddrV4::new(Ipv4Addr::LOCALHOST, self.port)),
                Duration::from_millis(150),
            );
        }
    }
}

impl Drop for ScaffoldingServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn handle_server_packet(stream: &mut TcpStream, state: &Arc<Mutex<HostState>>) -> io::Result<()> {
    let mut kind_len = [0u8; 1];
    stream.read_exact(&mut kind_len)?;
    let mut kind_buf = vec![0u8; kind_len[0] as usize];
    stream.read_exact(&mut kind_buf)?;
    let kind = String::from_utf8(kind_buf)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

    let mut body_len_buf = [0u8; 4];
    stream.read_exact(&mut body_len_buf)?;
    let body_len = u32::from_be_bytes(body_len_buf) as usize;
    if body_len > MAX_PACKET_BODY {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "packet body too large"));
    }
    let mut body = vec![0u8; body_len];
    if body_len > 0 {
        stream.read_exact(&mut body)?;
    }

    let (status, payload): (u8, Vec<u8>) = match kind.as_str() {
        "c:ping" => (0, body),
        "c:protocols" => (
            0,
            b"c:ping\0c:protocols\0c:server_port\0c:player_ping\0c:player_profiles_list".to_vec(),
        ),
        "c:server_port" => {
            let port = state.lock().map(|s| s.mc_port).unwrap_or(0);
            if port > 0 {
                (0, port.to_be_bytes().to_vec())
            } else {
                (32, Vec::new())
            }
        }
        "c:player_ping" => {
            if let Ok(val) = serde_json::from_slice::<Value>(&body) {
                let name = val.get("name").and_then(|v| v.as_str()).unwrap_or("Guest");
                let mid = val.get("machine_id").and_then(|v| v.as_str()).unwrap_or("");
                let vendor = val.get("vendor").and_then(|v| v.as_str()).unwrap_or("Unknown");
                if !mid.is_empty() {
                    if let Ok(mut s) = state.lock() {
                        if mid != s.host_machine_id {
                            if let Some(existing) = s.guests.iter_mut().find(|g| g.machine_id == mid) {
                                existing.last_seen = Instant::now();
                                existing.name = name.to_string();
                                existing.vendor = vendor.to_string();
                            } else {
                                s.guests.push(GuestProfile {
                                    last_seen: Instant::now(),
                                    machine_id: mid.to_string(),
                                    name: name.to_string(),
                                    vendor: vendor.to_string(),
                                });
                            }
                        }
                    }
                }
                (0, Vec::new())
            } else {
                (255, b"invalid player_ping json".to_vec())
            }
        }
        "c:player_profiles_list" => {
            let json_bytes = if let Ok(mut s) = state.lock() {
                let now = Instant::now();
                s.guests.retain(|g| now.duration_since(g.last_seen) < Duration::from_secs(15));
                let mut list = Vec::with_capacity(1 + s.guests.len());
                list.push(json!({
                    "name": s.host_name,
                    "machine_id": s.host_machine_id,
                    "vendor": s.host_vendor,
                    "kind": "HOST",
                }));
                for g in &s.guests {
                    list.push(json!({
                        "name": g.name,
                        "machine_id": g.machine_id,
                        "vendor": g.vendor,
                        "kind": "GUEST",
                    }));
                }
                serde_json::to_vec(&list).unwrap_or_else(|_| b"[]".to_vec())
            } else {
                b"[]".to_vec()
            };
            (0, json_bytes)
        }
        _ => (255, b"Requested protocol hasn't been implemented.".to_vec()),
    };

    let mut frame = Vec::with_capacity(5 + payload.len());
    frame.push(status);
    frame.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    frame.extend_from_slice(&payload);
    stream.write_all(&frame)?;
    stream.flush()?;
    Ok(())
}

/// 访客侧 Terracotta Scaffolding TCP 客户端。
pub struct ScaffoldingClient {
    stream: TcpStream,
}

impl ScaffoldingClient {
    pub fn connect(addr: IpAddr, port: u16, timeout: Duration) -> io::Result<Self> {
        let socket = Socket::new(
            match addr {
                IpAddr::V4(_) => Domain::IPV4,
                IpAddr::V6(_) => Domain::IPV6,
            },
            Type::STREAM,
            Some(Protocol::TCP),
        )?;
        socket.set_read_timeout(Some(timeout))?;
        socket.set_write_timeout(Some(timeout))?;
        socket.connect_timeout(&SockAddr::from(SocketAddr::new(addr, port)), timeout)?;
        Ok(Self {
            stream: socket.into(),
        })
    }

    pub fn call(&mut self, kind: &str, body: &[u8]) -> io::Result<(u8, Vec<u8>)> {
        let mut req = Vec::with_capacity(1 + kind.len() + 4 + body.len());
        req.push(kind.len() as u8);
        req.extend_from_slice(kind.as_bytes());
        req.extend_from_slice(&(body.len() as u32).to_be_bytes());
        req.extend_from_slice(body);
        self.stream.write_all(&req)?;
        self.stream.flush()?;

        let mut hdr = [0u8; 5];
        self.stream.read_exact(&mut hdr)?;
        let status = hdr[0];
        let resp_len = u32::from_be_bytes([hdr[1], hdr[2], hdr[3], hdr[4]]) as usize;
        if resp_len > MAX_PACKET_BODY {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "response too large"));
        }
        let mut resp = vec![0u8; resp_len];
        if resp_len > 0 {
            self.stream.read_exact(&mut resp)?;
        }
        Ok((status, resp))
    }

    pub fn verify_ping(&mut self) -> bool {
        matches!(
            self.call("c:ping", &SCAFFOLDING_PING_FINGERPRINT),
            Ok((0, data)) if data.as_slice() == SCAFFOLDING_PING_FINGERPRINT
        )
    }

    pub fn fetch_server_port(&mut self) -> Option<u16> {
        match self.call("c:server_port", &[]) {
            Ok((0, data)) if data.len() == 2 => {
                let port = u16::from_be_bytes([data[0], data[1]]);
                (port > 0).then_some(port)
            }
            _ => None,
        }
    }

    pub fn send_player_ping(&mut self, machine_id: &str, name: &str, vendor: &str) -> bool {
        let payload = serde_json::to_vec(&json!({
            "machine_id": machine_id,
            "name": name,
            "vendor": vendor,
        }))
        .unwrap_or_default();
        matches!(self.call("c:player_ping", &payload), Ok((0, _)))
    }
}
