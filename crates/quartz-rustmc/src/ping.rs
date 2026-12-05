//! # SLP（Server List Ping）联机测速模块
//!
//! 实现 Minecraft Java Edition 的服务器列表 Ping（SLP）协议，供启动器
//! "Rust MC" 页（联机测速卡片）使用：输入 `host + port`，一次性完成
//! "TCP 连接 → 握手 → 状态请求 → 取回状态 JSON" 全流程，输出版本号、
//! 协议号、端到端延迟、在线人数与 MOTD。本模块由 lib.rs 以 `mod ping;`
//! 引入（C ABI 包装 `rustmc_slp_ping` 在 lib.rs 侧完成）。
//!
//! 实现约束：
//! - 纯阻塞式 `std::net::TcpStream`：无异步运行时、无线程池；调用方若在
//!   async 上下文中使用，须自行放入阻塞线程（壳层 rustmc_bridge 已用
//!   spawn_blocking 包裹）；
//! - 连接超时与流上的读写超时均由 `ping` 的 `timeout` 参数约束，任何一段
//!   IO 都不会超过该超时，不存在无限期阻塞路径；
//! - 除 `std` 外仅依赖 `serde_json`（解析状态 JSON 与组装桥接输出）；
//! - 对恶意 / 畸形服务器输出做防御：varint 超限、包体超限（2 MiB）、
//!   JSON 字符串超限（1 MiB）、非 UTF-8、非 JSON 一律返回 `PingError`，
//!   绝不 panic、不做大额内存分配（OOM 防护）。
//!
//! ## 协议帧格式（SLP framing）
//!
//! 所有长度前缀均为 Minecraft varint（标准 LEB128，最多 5 字节；负数按
//! u32 位型展开恒占 5 字节，例如协议版本占位 -1 编码为 FF FF FF FF 0F）。
//!
//! 1. 握手包（client → server）：
//! ```text
//! varint N            包体长度 N（不含本前缀自身）
//! varint 0x00         包 ID：Handshake
//! varint -1           协议版本占位（"未知"，由服务器自行判断）
//! varint L            主机名字节数 L
//! [L 字节]            UTF-8 主机名（不含端口）
//! u16(大端)           目标端口
//! varint 0x01         next_state = 1（切换到"状态查询"状态机）
//! ```
//! 2. 状态请求包（client → server）：
//! ```text
//! varint 1            包体长度 1
//! varint 0x01         包 ID：Status Request（无附加字段）
//! ```
//! 3. 状态响应包（server → client）：
//! ```text
//! varint N            包体长度 N
//! varint 0x00         包 ID：Status Response
//! varint S            状态 JSON 的 UTF-8 字节数 S
//! [S 字节]            UTF-8 JSON（version / players / description 等）
//! ```
//!
//! 防御上限：整包体 N ≤ 2 MiB、状态字符串 S ≤ 1 MiB，超限一律按协议错误
//! 处理，避免恶意服务器诱导大额分配。
//!
//! ## 延迟口径
//!
//! `latency_ms` 为端到端 RTT：从紧贴首个 `TcpStream::connect_timeout`
//! 之前取 `Instant::now()`，到状态 JSON 完整读回为止（覆盖连接、握手、
//! 请求、响应全程；DNS 解析不计入）。毫秒值按 u64 饱和截断。
//!
//! ## 与 UI 的契约
//!
//! `ping_to_json` 输出 JSON 的键名与壳层 UI `types.ts` 的
//! `RustMcPingResult` 主读字段完全一致（snake_case）：`version` /
//! `protocol` / `latency_ms` / `players_online` / `players_max` / `motd`；
//! 前端 RustMcPage.svelte 按这几个键渲染中文测速卡片（版本 / 延迟 /
//! 人数 / MOTD 四行）。

use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

/// 缺省端口：Minecraft Java Edition 官方端口（桥接入参 port 缺省值）。
const DEFAULT_PORT: u16 = 25565;

/// 桥接默认测速超时：同时约束连接与每段读写。
/// C ABI 入口（rustmc_slp_ping）不透传超时参数，故取 5 秒保守值。
const DEFAULT_PING_TIMEOUT: Duration = Duration::from_secs(5);

/// `ping_to_json` 成功返回码（与壳层 rustmc_bridge 的 rc 契约一致）。
const RC_OK: i32 = 0;
/// `ping_to_json` 失败返回码（恒为 1，非 0 即失败；具体原因见中文错误文本）。
const RC_FAILURE: i32 = 1;

/// varint 最大字节数：Minecraft 协议规定 5 字节（32 位数值）。
const MAX_VARINT_BYTES: usize = 5;

/// 状态响应整包（长度前缀之后的包体）上限：2 MiB，防恶意服务器撑爆内存。
const MAX_TOTAL_PACKET_BYTES: u32 = 2 * 1024 * 1024;

/// 状态 JSON 字符串上限：1 MiB。
const MAX_JSON_BYTES: u32 = 1024 * 1024;

/// 握手包主机名字节数上限（DNS 域名实际 ≤ 253 字节，取整 255 防呆）。
const MAX_HOST_BYTES: usize = 255;

/// 一次 SLP 测速的结果快照。
///
/// 各字段在服务器未提供对应信息时的缺省值：版本 `"未知"`、协议号 `-1`、
/// 人数 `0`、MOTD `"未知服务器"`；延迟总是本次实测值。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PingResult {
    /// 服务器版本名（状态 JSON 的 `version.name`），缺省 `"未知"`。
    pub version: String,
    /// 服务器协议号（`version.protocol`），缺省 `-1`（未知）。
    pub protocol: i64,
    /// 端到端延迟（毫秒）：连接 + 握手 + 取回状态全程 RTT，u64 饱和截断。
    pub latency_ms: u64,
    /// 在线玩家数（`players.online`），缺省 `0`。
    pub players_online: u64,
    /// 玩家人数上限（`players.max`），缺省 `0`。
    pub players_max: u64,
    /// MOTD：`description` 扁平化（对象则 `text` + 递归拼接 `extra` 项；
    /// 字符串则原样），缺省回退旧式顶层 `motd`，再兜底 `"未知服务器"`。
    pub motd: String,
}

/// SLP 测速失败原因（按阶段分类；详情字符串为可直接展示的中文文案）。
#[derive(Debug)]
pub enum PingError {
    /// 地址解析失败（域名无法解析、主机名过长、无候选地址等）。
    Addr(String),
    /// 连接失败或超时（端口未开放、网络不可达、connect 超时）。
    Connect(String),
    /// 连接建立后的读写 IO 错误或超时（对端异常断开、读写超时等）。
    Io(String),
    /// 协议帧不合法（varint 超限、包体超限、包 ID 不对、非 JSON、非 UTF-8 等）。
    Protocol(String),
}

impl std::fmt::Display for PingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PingError::Addr(s) => write!(f, "地址解析失败：{s}"),
            PingError::Connect(s) => write!(f, "连接失败：{s}"),
            PingError::Io(s) => write!(f, "网络读写错误：{s}"),
            PingError::Protocol(s) => write!(f, "协议错误：{s}"),
        }
    }
}

impl std::error::Error for PingError {}

/// 阻塞式 SLP 测速：对 `host:port` 完成一次完整的服务器列表 Ping。
///
/// `timeout` 同时约束连接超时（每个候选地址各一次 `connect_timeout`）
/// 与流上的读写超时；整个调用最坏耗时的量级为 `timeout` 的数倍
/// （多候选地址逐个尝试 + 分段读写），但任何一段 IO 都不会超过 `timeout`，
/// 不会无限期阻塞。DNS 解析本身不受该超时约束（std 无异步解析）。
///
/// 失败按阶段返回 [`PingError`]：地址解析（Addr）→ 连接（Connect）→
/// 读写（Io）→ 协议帧（Protocol）。
pub fn ping(host: &str, port: u16, timeout: Duration) -> Result<PingResult, PingError> {
    // 1. 解析地址：域名 / IP 字面量统一走 ToSocketAddrs，取全部候选地址。
    let addrs: Vec<SocketAddr> = (host, port)
        .to_socket_addrs()
        .map_err(|e| PingError::Addr(format!("解析 {host}:{port} 失败：{e}")))?
        .collect();
    if addrs.is_empty() {
        return Err(PingError::Addr(format!("{host}:{port} 没有可用的解析结果")));
    }

    // 2. 端到端延迟计时起点：紧贴首次 connect 之前（DNS 解析不计入延迟）。
    let started = Instant::now();

    // 3. 逐个候选地址尝试连接，任一成功即用之；全部失败则回报最后一次错误。
    let mut stream: Option<TcpStream> = None;
    let mut last_err: Option<std::io::Error> = None;
    for addr in &addrs {
        match TcpStream::connect_timeout(addr, timeout) {
            Ok(s) => {
                stream = Some(s);
                break;
            }
            Err(e) => last_err = Some(e),
        }
    }
    let mut stream = match stream {
        Some(s) => s,
        None => {
            let detail = last_err
                .map(|e| e.to_string())
                .unwrap_or_else(|| "未知原因".to_string());
            return Err(PingError::Connect(format!(
                "连接 {host}:{port} 失败：{detail}"
            )));
        }
    };

    // 4. 读写超时兜底 + 关闭 Nagle：测速小包立即发出，延迟口径更真实。
    stream
        .set_read_timeout(Some(timeout))
        .map_err(|e| PingError::Io(format!("设置读超时失败：{e}")))?;
    stream
        .set_write_timeout(Some(timeout))
        .map_err(|e| PingError::Io(format!("设置写超时失败：{e}")))?;
    let _ = stream.set_nodelay(true);

    // 5. 发送握手包与状态请求。
    send_handshake(&mut stream, host, port)?;
    send_status_request(&mut stream)?;

    // 6. 读回状态 JSON；读完整包后计时结束（端到端口径）。
    let text = read_status_response(&mut stream)?;
    let latency_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);

    // 7. 解析状态 JSON 并回填实测延迟。
    let root: Value = serde_json::from_str(&text)
        .map_err(|e| PingError::Protocol(format!("状态 JSON 解析失败：{e}")))?;
    let mut result = parse_status_json(&root);
    result.latency_ms = latency_ms;
    Ok(result)
}

/// 构造并发送握手包（帧格式见模块头第 1 条）。
fn send_handshake(stream: &mut TcpStream, host: &str, port: u16) -> Result<(), PingError> {
    let host_bytes = host.as_bytes();
    if host_bytes.len() > MAX_HOST_BYTES {
        return Err(PingError::Addr(format!(
            "主机名过长（{} 字节，上限 {MAX_HOST_BYTES} 字节）",
            host_bytes.len()
        )));
    }
    // 包体：包 ID + 协议版本占位 + 主机名 + 端口 + next_state。
    let mut body = Vec::with_capacity(host_bytes.len() + 16);
    write_varint(&mut body, 0x00); // 包 ID：Handshake
    write_varint(&mut body, -1); // 协议版本占位：未知
    write_varint(&mut body, host_bytes.len() as i32);
    body.extend_from_slice(host_bytes);
    body.extend_from_slice(&port.to_be_bytes());
    write_varint(&mut body, 0x01); // next_state：状态查询

    // 整帧：varint 包体长度 + 包体。
    let mut frame = Vec::with_capacity(body.len() + MAX_VARINT_BYTES);
    write_varint(&mut frame, body.len() as i32);
    frame.extend_from_slice(&body);
    stream
        .write_all(&frame)
        .map_err(|e| PingError::Io(format!("发送握手包失败：{e}")))?;
    stream
        .flush()
        .map_err(|e| PingError::Io(format!("刷新握手包失败：{e}")))?;
    Ok(())
}

/// 构造并发送状态请求包（整帧仅两字节：varint(1) + 包 ID 0x01）。
fn send_status_request(stream: &mut TcpStream) -> Result<(), PingError> {
    let frame: [u8; 2] = [0x01, 0x01];
    stream
        .write_all(&frame)
        .map_err(|e| PingError::Io(format!("发送状态请求失败：{e}")))?;
    stream
        .flush()
        .map_err(|e| PingError::Io(format!("刷新状态请求失败：{e}")))?;
    Ok(())
}

/// 读取并校验状态响应包，返回其中的 UTF-8 JSON 文本。
///
/// 帧格式见模块头第 3 条。包 ID 必须为 0x00；整包体 ≤ 2 MiB、
/// JSON 字符串 ≤ 1 MiB；声明长度与包体不符、非 UTF-8 均按协议错误处理。
fn read_status_response(stream: &mut TcpStream) -> Result<String, PingError> {
    // 总长度前缀（包体字节数，不含前缀自身；可能跨 TCP 分段，逐字节解码）。
    let total_len = read_varint_stream(stream)?;
    if total_len < 0 || total_len as u32 > MAX_TOTAL_PACKET_BYTES {
        return Err(PingError::Protocol(format!(
            "状态包长度不合法（{total_len} 字节，上限 {MAX_TOTAL_PACKET_BYTES} 字节）"
        )));
    }
    let mut body = vec![0u8; total_len as usize];
    stream
        .read_exact(&mut body)
        .map_err(|e| PingError::Io(format!("读取状态包体失败：{e}")))?;

    // 包 ID 必须是 0x00（Status Response）。
    let (packet_id, used) = read_varint_slice(&body)?;
    if packet_id != 0x00 {
        return Err(PingError::Protocol(format!(
            "状态响应包 ID 非 0x00（实际 {packet_id:#x}）"
        )));
    }
    let mut pos = used;

    // JSON 字符串长度前缀。
    let (str_len, used) = read_varint_slice(&body[pos..])?;
    pos += used;
    if str_len < 0 || str_len as u32 > MAX_JSON_BYTES {
        return Err(PingError::Protocol(format!(
            "状态 JSON 长度不合法（{str_len} 字节，上限 {MAX_JSON_BYTES} 字节）"
        )));
    }
    let str_len = str_len as usize;
    if body.len() - pos < str_len {
        return Err(PingError::Protocol(format!(
            "状态 JSON 长度与包体不符（声明 {str_len} 字节，包体仅剩 {} 字节）",
            body.len() - pos
        )));
    }

    std::str::from_utf8(&body[pos..pos + str_len])
        .map(|s| s.to_string())
        .map_err(|_| PingError::Protocol("状态 JSON 不是合法 UTF-8".to_string()))
}

/// 追加一个 Minecraft varint（标准 LEB128）到 `buf`。
///
/// 数值按 32 位无符号位型编码：负数（如协议版本占位 -1）恒占 5 字节
/// （-1 → FF FF FF FF 0F）；非负数按常规 LEB128 最短编码。
pub(crate) fn write_varint(buf: &mut Vec<u8>, v: i32) {
    let mut value = v as u32;
    loop {
        let mut byte = (value & 0x7F) as u8;
        value >>= 7;
        if value != 0 {
            byte |= 0x80; // 续位：后续还有字节
        }
        buf.push(byte);
        if value == 0 {
            break;
        }
    }
}

/// varint 单字节步进：把 `byte` 累计进 `value`（第 `index` 个字节，从 0 起）。
///
/// 返回 `Some(v)` 表示 varint 在本字节终止（终值 `v`）；`Ok(None)` 表示
/// 需要继续读下一字节；越界（超过 5 字节）或数值超出 32 位表示范围返回
/// 协议错误。
fn varint_step(value: &mut u32, index: usize, byte: u8) -> Result<Option<i32>, PingError> {
    if index >= MAX_VARINT_BYTES {
        return Err(PingError::Protocol("varint 超过 5 字节上限".to_string()));
    }
    let low = byte & 0x7F;
    // 第 5 字节的低 4 位以上若仍有数值位，将超出 32 位（最高保留 4 位）。
    if index == MAX_VARINT_BYTES - 1 && (low & 0x70) != 0 {
        return Err(PingError::Protocol(
            "varint 数值超出 32 位表示范围".to_string(),
        ));
    }
    *value |= (low as u32) << (7 * index);
    if byte & 0x80 == 0 {
        Ok(Some(*value as i32))
    } else {
        Ok(None)
    }
}

/// 从字节切片解码一个 varint，返回 `(数值, 消耗字节数)`。
///
/// 最多读 5 字节；切片提前结束（截断）、超过 5 字节或数值超出 32 位
/// 表示范围均返回协议错误。用于解析已整包读入内存的包体。
pub(crate) fn read_varint_slice(buf: &[u8]) -> Result<(i32, usize), PingError> {
    let mut value: u32 = 0;
    for (index, byte) in buf.iter().enumerate() {
        if let Some(v) = varint_step(&mut value, index, *byte)? {
            return Ok((v, index + 1));
        }
    }
    Err(PingError::Protocol(
        "varint 数据不完整（字节流提前结束）".to_string(),
    ))
}

/// 从任意 `Read`（网络流）逐字节解码一个 varint，返回数值。
///
/// 每次最多读 1 字节、共最多 5 字节；流超时 / 断开归为 IO 错误，
/// 超限 / 溢出归为协议错误。用于读取可能跨 TCP 分段的长度前缀。
fn read_varint_stream(reader: &mut impl Read) -> Result<i32, PingError> {
    let mut value: u32 = 0;
    for index in 0..MAX_VARINT_BYTES {
        let mut byte_buf = [0u8; 1];
        reader
            .read_exact(&mut byte_buf)
            .map_err(|e| PingError::Io(format!("读取长度前缀失败：{e}")))?;
        if let Some(v) = varint_step(&mut value, index, byte_buf[0])? {
            return Ok(v);
        }
    }
    Err(PingError::Protocol("varint 超过 5 字节上限".to_string()))
}

/// 解析状态 JSON（[`Value`]）为 [`PingResult`]。
///
/// 缺省语义：`version.name` 缺省 `"未知"`、`version.protocol` 缺省 `-1`、
/// `players.online` / `players.max` 缺省 `0`；MOTD 取 `description`
/// 扁平化结果，缺失或为空时回退旧式顶层 `motd` 字符串，再兜底
/// `"未知服务器"`。`latency_ms` 恒为 0，由调用方回填实测值。
/// 根节点非对象（如数组、字符串）时全部走缺省值，不报错。
pub(crate) fn parse_status_json(root: &Value) -> PingResult {
    // version：允许字符串直接给出（部分代理如此），否则取对象里的 name。
    let version_field = root.get("version");
    let version = match version_field {
        Some(Value::String(s)) => s.clone(),
        Some(v) => v
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("未知")
            .to_string(),
        None => "未知".to_string(),
    };
    let protocol = version_field
        .and_then(|v| v.get("protocol"))
        .and_then(Value::as_i64)
        .unwrap_or(-1);

    // players：online / max，负数或类型不符一律按缺省 0。
    let players_field = root.get("players");
    let players_online = players_field
        .and_then(|p| p.get("online"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let players_max = players_field
        .and_then(|p| p.get("max"))
        .and_then(Value::as_u64)
        .unwrap_or(0);

    // MOTD：description（字符串或 text+extra 对象）优先；缺失或扁平化为空
    // 时回退旧式顶层 "motd" 字符串；仍为空则兜底固定文案。
    let mut motd = String::new();
    if let Some(desc) = root.get("description") {
        motd = flatten_description(desc);
    }
    if motd.is_empty() {
        if let Some(legacy) = root.get("motd").and_then(Value::as_str) {
            motd = legacy.to_string();
        }
    }
    if motd.is_empty() {
        motd = "未知服务器".to_string();
    }

    PingResult {
        version,
        protocol,
        latency_ms: 0,
        players_online,
        players_max,
        motd,
    }
}

/// `description` 字段扁平化为纯文本：
/// - 字符串：原样返回；
/// - 对象：取 `text`，再按序递归拼接 `extra` 各项（每项可为字符串或
///   带 `text` 的对象，嵌套层数不限）；
/// - 其他类型（数字 / 数组 / null 等）：空串，由上层走兜底文案。
fn flatten_description(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Object(_) => {
            let mut out = String::new();
            if let Some(text) = value.get("text").and_then(Value::as_str) {
                out.push_str(text);
            }
            if let Some(extra) = value.get("extra").and_then(Value::as_array) {
                for item in extra {
                    out.push_str(&flatten_description(item));
                }
            }
            out
        }
        _ => String::new(),
    }
}

/// 桥接辅助：解析 `{"host":"...","port":25565}`（port 可缺省，缺省取
/// 25565），执行 [`ping`]，返回 `(rc, json_text)`。
///
/// - `rc = 0`：成功，`json_text` 为测速结果 JSON，键名与壳层 UI
///   `types.ts` 的 `RustMcPingResult` 主读字段完全一致（snake_case）：
///   `version` / `protocol` / `latency_ms` / `players_online` /
///   `players_max` / `motd`；
/// - `rc != 0`（恒为 1）：失败，`json_text` 为中文错误信息（可直接展示）。
///
/// 注意：MOTD 按服务器返回原样输出（上限 1 MiB）；C ABI 侧输出缓冲区
/// 不足时由集成方（lib.rs 包装层）负责截断并保证 NUL 结尾。
pub fn ping_to_json(host_json: &str) -> (i32, String) {
    // 1. 入参必须是合法 JSON。
    let parsed: Value = match serde_json::from_str(host_json) {
        Ok(v) => v,
        Err(e) => return (RC_FAILURE, format!("测连入参不是合法 JSON：{e}")),
    };

    // 2. host 必填（去除首尾空白后不得为空）。
    let host = match parsed.get("host").and_then(Value::as_str) {
        Some(h) if !h.trim().is_empty() => h.trim().to_string(),
        _ => return (RC_FAILURE, "测连入参缺少 host 字段".to_string()),
    };

    // 3. port 可缺省（缺省 25565）；给出时必须是非负 16 位整数。
    let port = match parsed.get("port").filter(|v| !v.is_null()) {
        Some(v) => match v.as_u64().and_then(|p| u16::try_from(p).ok()) {
            Some(p) => p,
            None => return (RC_FAILURE, format!("测连入参 port 不合法：{v}")),
        },
        None => DEFAULT_PORT,
    };

    // 4. 执行测速并按 UI 契约键名组装输出。
    match ping(&host, port, DEFAULT_PING_TIMEOUT) {
        Ok(r) => {
            let payload = json!({
                "version": r.version,
                "protocol": r.protocol,
                "latency_ms": r.latency_ms,
                "players_online": r.players_online,
                "players_max": r.players_max,
                "motd": r.motd,
            });
            (RC_OK, payload.to_string())
        }
        Err(e) => (RC_FAILURE, e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    /// 测试辅助：读取客户端发来的握手包与状态请求包，校验帧内容符合
    /// SLP 规范（包 ID / 协议占位 -1 / next_state=1 / 请求包体恰为 0x01），
    /// 返回握手包中声明的 `(host, port)`。
    fn mock_expect_handshake_and_request(stream: &mut TcpStream) -> (String, u16) {
        let hs_len = read_varint_stream(stream).unwrap();
        assert!(hs_len > 0 && hs_len < 1024, "握手包体长度异常：{hs_len}");
        let mut hs = vec![0u8; hs_len as usize];
        stream.read_exact(&mut hs).unwrap();

        let (packet_id, mut pos) = read_varint_slice(&hs).unwrap();
        assert_eq!(packet_id, 0x00, "握手包 ID 应为 0x00");
        let (protocol, used) = read_varint_slice(&hs[pos..]).unwrap();
        assert_eq!(protocol, -1, "协议版本应为 -1 占位");
        pos += used;
        let (host_len, used) = read_varint_slice(&hs[pos..]).unwrap();
        pos += used;
        let host_len = host_len as usize;
        assert!(
            host_len > 0 && pos + host_len + 2 <= hs.len(),
            "握手包主机名越界"
        );
        let host = String::from_utf8(hs[pos..pos + host_len].to_vec()).unwrap();
        pos += host_len;
        let port = u16::from_be_bytes([hs[pos], hs[pos + 1]]);
        pos += 2;
        let (next_state, used) = read_varint_slice(&hs[pos..]).unwrap();
        assert_eq!(next_state, 1, "next_state 应为 1（状态查询）");
        assert_eq!(pos + used, hs.len(), "握手包应恰好在 next_state 后结束");

        let req_len = read_varint_stream(stream).unwrap();
        assert_eq!(req_len, 1, "状态请求包体长度应为 1");
        let mut req = [0u8; 1];
        stream.read_exact(&mut req).unwrap();
        assert_eq!(req[0], 0x01, "状态请求包 ID 应为 0x01");

        (host, port)
    }

    /// 测试辅助：把任意包体按 varint 长度前缀封帧写出。
    fn mock_write_frame(stream: &mut TcpStream, body: &[u8]) {
        let mut frame = Vec::with_capacity(body.len() + MAX_VARINT_BYTES);
        write_varint(&mut frame, body.len() as i32);
        frame.extend_from_slice(body);
        stream.write_all(&frame).unwrap();
        stream.flush().unwrap();
    }

    /// 测试辅助：按 SLP 帧格式回送状态 JSON（包 ID 0x00 + varint 长度 + UTF-8）。
    fn mock_write_status(stream: &mut TcpStream, status: &Value) {
        let payload = serde_json::to_vec(status).unwrap();
        let mut body = Vec::with_capacity(payload.len() + MAX_VARINT_BYTES * 2);
        write_varint(&mut body, 0x00);
        write_varint(&mut body, payload.len() as i32);
        body.extend_from_slice(&payload);
        mock_write_frame(stream, &body);
    }

    #[test]
    fn ping_mock_server_full_flow() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let status = json!({
            "version": {"name": "Paper 1.21", "protocol": 777},
            "players": {"online": 3, "max": 42},
            "description": {"text": "Hi ", "extra": [{"text": "there"}]}
        });
        thread::scope(|s| {
            s.spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let (host, port) = mock_expect_handshake_and_request(&mut stream);
                assert_eq!(host, "127.0.0.1");
                assert_eq!(port, addr.port());
                mock_write_status(&mut stream, &status);
            });
            let result = ping("127.0.0.1", addr.port(), Duration::from_secs(5)).unwrap();
            assert_eq!(result.version, "Paper 1.21");
            assert_eq!(result.protocol, 777);
            assert_eq!(result.players_online, 3);
            assert_eq!(result.players_max, 42);
            assert_eq!(result.motd, "Hi there");
            assert!(result.latency_ms < 5000, "本机回环延迟应远小于 5 秒");
        });
    }

    #[test]
    fn ping_description_plain_string_variant() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let status = json!({
            "version": {"name": "Vanilla 1.20.4", "protocol": 765},
            "players": {"online": 1, "max": 20},
            "description": "纯文本 MOTD"
        });
        thread::scope(|s| {
            s.spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                mock_expect_handshake_and_request(&mut stream);
                mock_write_status(&mut stream, &status);
            });
            let result = ping("127.0.0.1", addr.port(), Duration::from_secs(5)).unwrap();
            assert_eq!(result.motd, "纯文本 MOTD");
            assert_eq!(result.version, "Vanilla 1.20.4");
            assert_eq!(result.protocol, 765);
            assert_eq!(result.players_online, 1);
            assert_eq!(result.players_max, 20);
        });
    }

    #[test]
    fn ping_connect_refused_returns_err() {
        // 绑定后立即 drop：端口无人监听 → 连接被拒（Connect 或 Addr）。
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        let result = ping("127.0.0.1", addr.port(), Duration::from_secs(2));
        assert!(
            matches!(result, Err(PingError::Connect(_)) | Err(PingError::Addr(_))),
            "实际：{result:?}"
        );
    }

    #[test]
    fn ping_server_closes_immediately_is_err() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        thread::scope(|s| {
            s.spawn(move || {
                // accept 后立即关闭：客户端读侧收到 EOF（或写侧收到 RST）。
                let (_stream, _) = listener.accept().unwrap();
            });
            let result = ping("127.0.0.1", addr.port(), Duration::from_secs(5));
            assert!(
                matches!(result, Err(PingError::Protocol(_)) | Err(PingError::Io(_))),
                "实际：{result:?}"
            );
        });
    }

    #[test]
    fn ping_garbage_json_is_protocol_error() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        thread::scope(|s| {
            s.spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                mock_expect_handshake_and_request(&mut stream);
                // 合法帧 + 合法包 ID（0x00）+ 合法字符串长度（3），但内容非 JSON。
                mock_write_frame(&mut stream, &[0x00, 0x03, b'x', b'y', b'z']);
            });
            let result = ping("127.0.0.1", addr.port(), Duration::from_secs(5)).unwrap_err();
            assert!(matches!(result, PingError::Protocol(_)), "实际：{result:?}");
        });
    }

    #[test]
    fn ping_oversized_packet_is_protocol_error() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        thread::scope(|s| {
            s.spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                mock_expect_handshake_and_request(&mut stream);
                // 声明一个超过 2 MiB 上限的包体长度（不实际发送数据）。
                let mut frame = Vec::new();
                write_varint(&mut frame, (MAX_TOTAL_PACKET_BYTES + 1) as i32);
                stream.write_all(&frame).unwrap();
                stream.flush().unwrap();
            });
            let result = ping("127.0.0.1", addr.port(), Duration::from_secs(5)).unwrap_err();
            assert!(matches!(result, PingError::Protocol(_)), "实际：{result:?}");
        });
    }

    #[test]
    fn varint_roundtrip_known_values() {
        for value in [0, 1, 127, 128, 300, 65535, i32::MAX, i32::MIN] {
            let mut buf = Vec::new();
            write_varint(&mut buf, value);
            assert!(buf.len() <= MAX_VARINT_BYTES, "编码超限：值 {value}");
            let (decoded, used) = read_varint_slice(&buf).unwrap();
            assert_eq!(decoded, value, "往返不一致：值 {value}");
            assert_eq!(used, buf.len(), "消耗字节数应恰好等于编码长度：值 {value}");
        }
    }

    #[test]
    fn varint_known_encodings() {
        let cases: &[(i32, &[u8])] = &[
            (0, &[0x00]),
            (127, &[0x7F]),
            (128, &[0x80, 0x01]),
            (300, &[0xAC, 0x02]),
            (65535, &[0xFF, 0xFF, 0x03]),
            // 协议版本占位 -1：按 u32 位型展开恒为 5 字节。
            (-1, &[0xFF, 0xFF, 0xFF, 0xFF, 0x0F]),
            (i32::MIN, &[0x80, 0x80, 0x80, 0x80, 0x08]),
        ];
        for (value, expect) in cases {
            let mut buf = Vec::new();
            write_varint(&mut buf, *value);
            assert_eq!(&buf, expect, "值 {value} 编码不符");
        }
    }

    #[test]
    fn varint_rejects_malformed_input() {
        // 6 字节（第 5 字节仍带续位）→ 超限。
        assert!(read_varint_slice(&[0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x01]).is_err());
        // 第 5 字节低 5 位有数值位 → 超出 32 位表示范围。
        assert!(read_varint_slice(&[0xFF, 0xFF, 0xFF, 0xFF, 0x7F]).is_err());
        // 5 字节全部带续位（第 5 字节数值位合法）→ 仍超限。
        assert!(read_varint_slice(&[0x80, 0x80, 0x80, 0x80, 0x8F]).is_err());
        // 截断：续位未终结即流结束。
        assert!(read_varint_slice(&[0x80, 0x80]).is_err());
        // 空输入。
        assert!(read_varint_slice(&[]).is_err());
    }

    #[test]
    fn parse_status_defaults_and_legacy_motd() {
        // 全缺省：空对象 → 固定兜底文案与缺省数值。
        let r = parse_status_json(&json!({}));
        assert_eq!(r.version, "未知");
        assert_eq!(r.protocol, -1);
        assert_eq!(r.players_online, 0);
        assert_eq!(r.players_max, 0);
        assert_eq!(r.motd, "未知服务器");

        // 根节点非对象：同样走缺省，不报错。
        let r = parse_status_json(&json!("纯字符串根节点"));
        assert_eq!(r.motd, "未知服务器");

        // 旧式顶层 motd 字符串回退。
        let r = parse_status_json(&json!({"motd": "旧式 MOTD"}));
        assert_eq!(r.motd, "旧式 MOTD");

        // extra 项可为字符串或对象，且支持多层嵌套。
        let r = parse_status_json(&json!({
            "version": {"name": "Velocity", "protocol": 4},
            "players": {"online": 7, "max": 100},
            "description": {
                "text": "A",
                "extra": ["B", {"text": "C", "extra": [{"text": "D"}]}]
            }
        }));
        assert_eq!(r.version, "Velocity");
        assert_eq!(r.protocol, 4);
        assert_eq!(r.players_online, 7);
        assert_eq!(r.players_max, 100);
        assert_eq!(r.motd, "ABCD");

        // 负数 / 类型不符的玩家数按缺省 0 处理。
        let r = parse_status_json(&json!({"players": {"online": -5, "max": "x"}}));
        assert_eq!(r.players_online, 0);
        assert_eq!(r.players_max, 0);
    }

    #[test]
    fn ping_to_json_failure_paths() {
        // 入参非 JSON。
        let (rc, msg) = ping_to_json("不是JSON");
        assert_eq!(rc, RC_FAILURE);
        assert!(!msg.is_empty(), "失败时应有中文错误信息");

        // 缺 host 字段。
        let (rc, msg) = ping_to_json("{\"port\": 25565}");
        assert_eq!(rc, RC_FAILURE);
        assert!(msg.contains("host"), "错误信息应指出 host 问题：{msg}");

        // port 类型不合法。
        let (rc, msg) = ping_to_json("{\"host\": \"127.0.0.1\", \"port\": \"abc\"}");
        assert_eq!(rc, RC_FAILURE);
        assert!(msg.contains("port"), "错误信息应指出 port 问题：{msg}");

        // host 存在但端口无人监听（绑定即释放）→ rc 非 0。
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let (rc, msg) = ping_to_json(&format!("{{\"host\":\"127.0.0.1\",\"port\":{port}}}"));
        assert_eq!(rc, RC_FAILURE);
        assert!(!msg.is_empty());
    }

    #[test]
    fn ping_to_json_success_keys_follow_types_ts() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let status = json!({
            "version": {"name": "BridgeTest", "protocol": 340},
            "players": {"online": 5, "max": 50},
            "description": {"text": "桥接", "extra": [{"text": "测速"}]}
        });
        thread::scope(|s| {
            s.spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                mock_expect_handshake_and_request(&mut stream);
                mock_write_status(&mut stream, &status);
            });
            let host_json = format!("{{\"host\":\"127.0.0.1\",\"port\":{}}}", addr.port());
            let (rc, out) = ping_to_json(&host_json);
            assert_eq!(rc, RC_OK, "成功路径 rc 应为 0：{out}");
            let v: Value = serde_json::from_str(&out).unwrap();

            // 键名必须与 UI types.ts 的 RustMcPingResult 主读字段一致（snake_case）。
            assert_eq!(v.get("version").and_then(Value::as_str), Some("BridgeTest"));
            assert_eq!(v.get("protocol").and_then(Value::as_i64), Some(340));
            assert!(v.get("latency_ms").and_then(Value::as_u64).is_some());
            assert_eq!(v.get("players_online").and_then(Value::as_u64), Some(5));
            assert_eq!(v.get("players_max").and_then(Value::as_u64), Some(50));
            assert_eq!(v.get("motd").and_then(Value::as_str), Some("桥接测速"));

            // 恰好六个键、无多余字段，便于壳层 4096 字节出参缓冲区完整承载。
            let obj = v.as_object().unwrap();
            assert_eq!(obj.len(), 6, "输出键集合应恰为 UI 契约的 6 个：{obj:?}");
        });
    }
}
