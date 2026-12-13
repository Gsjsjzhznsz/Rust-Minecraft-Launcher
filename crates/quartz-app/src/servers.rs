//! 服务器收藏夹（快捷直连进服）与纯 Rust Minecraft SLP 1.7+ 状态测速。
//!
//! 对标 PCL2 / HMCL / Zalith 的主页服务器卡片与一键直连功能：
//! - 持久化于 `config_dir()/quartz-servers.json`；
//! - `servers.ping` 纯 Rust 实现标准 Minecraft Server List Ping（VarInt 握手 + 状态 JSON + 延迟 ms），
//!   iOS / Android / Desktop 零原生依赖通用。

use quartz_core::paths;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerBookmark {
    pub id: String,
    pub name: String,
    /// `host` 或 `host:port`（默认端口 25565）。
    pub address: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance_id: Option<String>,
}

fn servers_file() -> PathBuf {
    paths::config_dir().join("quartz-servers.json")
}

fn load_servers() -> Vec<ServerBookmark> {
    std::fs::read_to_string(servers_file())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn save_servers(list: &[ServerBookmark]) -> Result<(), String> {
    let p = servers_file();
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(list).map_err(|e| e.to_string())?;
    std::fs::write(&p, text).map_err(|e| e.to_string())
}

pub fn list() -> Value {
    json!({ "servers": load_servers() })
}

pub fn add(args: &Value) -> Result<Value, String> {
    let name = args
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "服务器名称不能为空".to_string())?;
    let address = args
        .get("address")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "服务器地址不能为空".to_string())?;
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let item = ServerBookmark {
        id: args
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("srv-{ts}")),
        name: name.to_string(),
        address: address.to_string(),
        notes: args
            .get("notes")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string),
        instance_id: args
            .get("instanceId")
            .or_else(|| args.get("instance_id"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string),
    };
    let mut list = load_servers();
    list.retain(|s| s.id != item.id);
    list.push(item.clone());
    save_servers(&list)?;
    serde_json::to_value(item).map_err(|e| e.to_string())
}

pub fn remove(id: &str) -> Result<Value, String> {
    let mut list = load_servers();
    let before = list.len();
    list.retain(|s| s.id != id);
    let deleted = list.len() != before;
    save_servers(&list)?;
    Ok(json!({ "deleted": deleted, "id": id }))
}

fn parse_host_port(address: &str) -> Result<(String, u16), String> {
    let addr = address.trim();
    if addr.is_empty() {
        return Err("服务器地址不能为空".into());
    }
    if let Some((host, port_str)) = addr.rsplit_once(':') {
        if !host.is_empty() && !port_str.contains(']') {
            let port: u16 = port_str
                .parse()
                .map_err(|_| format!("无效端口号：{port_str}"))?;
            return Ok((host.to_string(), port));
        }
    }
    Ok((addr.to_string(), 25565))
}

fn write_varint(buf: &mut Vec<u8>, mut v: i32) {
    loop {
        let mut temp = (v & 0x7f) as u8;
        v = ((v as u32) >> 7) as i32;
        if v != 0 {
            temp |= 0x80;
        }
        buf.push(temp);
        if v == 0 {
            break;
        }
    }
}

async fn read_varint<R: AsyncReadExt + Unpin>(r: &mut R) -> Result<i32, String> {
    let mut num_read = 0u32;
    let mut result = 0i32;
    loop {
        let mut byte = [0u8; 1];
        r.read_exact(&mut byte)
            .await
            .map_err(|e| format!("读取响应失败：{e}"))?;
        let val = (byte[0] & 0x7f) as i32;
        result |= val << (7 * num_read);
        num_read += 1;
        if num_read > 5 {
            return Err("VarInt 超过最大长度".into());
        }
        if (byte[0] & 0x80) == 0 {
            break;
        }
    }
    Ok(result)
}

/// 纯 Rust Minecraft Server List Ping（SLP 1.7+），返回在线人数、版本、MOTD 与延迟（ms）。
pub async fn ping(address: &str, timeout_ms: u64) -> Result<Value, String> {
    let (host, port) = parse_host_port(address)?;
    let timeout = Duration::from_millis(timeout_ms.clamp(500, 15_000));
    let start = Instant::now();

    let mut stream = tokio::time::timeout(timeout, TcpStream::connect((host.as_str(), port)))
        .await
        .map_err(|_| format!("连接超时：{host}:{port}"))?
        .map_err(|e| format!("无法连接服务器 {host}:{port}：{e}"))?;

    // 1. Handshake packet (id=0x00, protocol=765, host, port, next_state=1)
    let mut handshake = Vec::new();
    write_varint(&mut handshake, 0x00);
    write_varint(&mut handshake, 765);
    write_varint(&mut handshake, host.len() as i32);
    handshake.extend_from_slice(host.as_bytes());
    handshake.extend_from_slice(&port.to_be_bytes());
    write_varint(&mut handshake, 1);

    let mut packet = Vec::new();
    write_varint(&mut packet, handshake.len() as i32);
    packet.extend_from_slice(&handshake);
    // 2. Status request packet (len=1, id=0x00)
    packet.push(0x01);
    packet.push(0x00);

    tokio::time::timeout(timeout, stream.write_all(&packet))
        .await
        .map_err(|_| "发送状态请求超时".to_string())?
        .map_err(|e| format!("发送状态请求失败：{e}"))?;

    let status_json: Value = tokio::time::timeout(timeout, async {
        let _packet_len = read_varint(&mut stream).await?;
        let packet_id = read_varint(&mut stream).await?;
        if packet_id != 0x00 {
            return Err(format!("异常状态包 ID：{packet_id}"));
        }
        let json_len = read_varint(&mut stream).await?;
        if !(0..=1_048_576).contains(&json_len) {
            return Err(format!("异常状态响应长度：{json_len}"));
        }
        let mut buf = vec![0u8; json_len as usize];
        stream
            .read_exact(&mut buf)
            .await
            .map_err(|e| format!("读取状态 JSON 失败：{e}"))?;
        serde_json::from_slice::<Value>(&buf).map_err(|e| format!("解析状态 JSON 失败：{e}"))
    })
    .await
    .map_err(|_| "等待服务器状态响应超时".to_string())??;

    let latency_ms = start.elapsed().as_millis() as u64;
    Ok(json!({
        "online": true,
        "address": format!("{host}:{port}"),
        "latencyMs": latency_ms,
        "version": status_json.get("version"),
        "players": status_json.get("players"),
        "description": status_json.get("description"),
        "favicon": status_json.get("favicon"),
    }))
}
