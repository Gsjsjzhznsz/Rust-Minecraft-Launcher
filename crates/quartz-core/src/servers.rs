//! Minecraft `servers.dat` NBT 读写与真实 Server List Ping (SLP) 探测模块。
//!
//! - 零外部依赖实现标准未压缩 Java NBT 读写（`servers.dat` 根 Compound 内含 `servers` List）。
//! - 实现 Minecraft 1.7+ 标准 VarInt TCP Status Ping（Handshake + Status Request），
//!   实时获取服务器 MOTD、在线人数、上限、服务端版本与 TCP 延迟（ms）。

use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ServerEntry {
    pub name: String,
    pub ip: String,
    #[serde(default)]
    pub accept_textures: Option<bool>,
    #[serde(default)]
    pub icon: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerPingResult {
    pub ip: String,
    pub online: bool,
    pub latency_ms: Option<u64>,
    pub motd: String,
    pub online_players: Option<i64>,
    pub max_players: Option<i64>,
    pub version_name: Option<String>,
    pub favicon: Option<String>,
    pub error: Option<String>,
}

pub fn servers_dat_path(game_dir: &Path) -> PathBuf {
    game_dir.join("servers.dat")
}

// ---------------------------------------------------------------------------
// 轻量未压缩 Java NBT 读/写（专用于 servers.dat）
// ---------------------------------------------------------------------------

struct NbtReader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> NbtReader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }
    fn read_u8(&mut self) -> Option<u8> {
        let b = *self.buf.get(self.pos)?;
        self.pos += 1;
        Some(b)
    }
    fn read_u16(&mut self) -> Option<u16> {
        let s = self.buf.get(self.pos..self.pos + 2)?;
        self.pos += 2;
        Some(u16::from_be_bytes([s[0], s[1]]))
    }
    fn read_i32(&mut self) -> Option<i32> {
        let s = self.buf.get(self.pos..self.pos + 4)?;
        self.pos += 4;
        Some(i32::from_be_bytes([s[0], s[1], s[2], s[3]]))
    }
    fn read_str(&mut self) -> Option<String> {
        let len = self.read_u16()? as usize;
        let s = self.buf.get(self.pos..self.pos + len)?;
        self.pos += len;
        Some(String::from_utf8_lossy(s).into_owned())
    }
    fn skip(&mut self, n: usize) -> Option<()> {
        if self.pos.checked_add(n)? > self.buf.len() {
            return None;
        }
        self.pos += n;
        Some(())
    }
    fn skip_payload(&mut self, tag: u8, depth: usize) -> Option<()> {
        if depth > 24 {
            return None;
        }
        match tag {
            0 => Some(()),
            1 => self.skip(1),
            2 => self.skip(2),
            3 | 5 => self.skip(4),
            4 | 6 => self.skip(8),
            7 => {
                let len = self.read_i32()?.max(0) as usize;
                self.skip(len)
            }
            8 => {
                let len = self.read_u16()? as usize;
                self.skip(len)
            }
            9 => {
                let elem = self.read_u8()?;
                let len = self.read_i32()?.max(0) as usize;
                for _ in 0..len {
                    self.skip_payload(elem, depth + 1)?;
                }
                Some(())
            }
            10 => {
                loop {
                    let t = self.read_u8()?;
                    if t == 0 {
                        break;
                    }
                    let _ = self.read_str()?;
                    self.skip_payload(t, depth + 1)?;
                }
                Some(())
            }
            11 => {
                let len = self.read_i32()?.max(0) as usize;
                self.skip(len.checked_mul(4)?)
            }
            12 => {
                let len = self.read_i32()?.max(0) as usize;
                self.skip(len.checked_mul(8)?)
            }
            _ => None,
        }
    }
    fn read_server_compound(&mut self) -> Option<ServerEntry> {
        let mut name = String::new();
        let mut ip = String::new();
        let mut accept_textures = None;
        let mut icon = None;
        loop {
            let tag = self.read_u8()?;
            if tag == 0 {
                break;
            }
            let key = self.read_str()?;
            match (tag, key.as_str()) {
                (8, "name") => name = self.read_str()?,
                (8, "ip") => ip = self.read_str()?,
                (8, "icon") => icon = Some(self.read_str()?),
                (1, "acceptTextures") => accept_textures = Some(self.read_u8()? != 0),
                _ => self.skip_payload(tag, 1)?,
            }
        }
        if ip.trim().is_empty() {
            return None;
        }
        if name.trim().is_empty() {
            name = ip.clone();
        }
        Some(ServerEntry {
            name,
            ip,
            accept_textures,
            icon,
        })
    }
}

fn parse_servers_dat(bytes: &[u8]) -> Vec<ServerEntry> {
    let mut r = NbtReader::new(bytes);
    let Some(root_tag) = r.read_u8() else {
        return Vec::new();
    };
    if root_tag != 10 {
        return Vec::new();
    }
    if r.read_str().is_none() {
        return Vec::new();
    }
    let mut out = Vec::new();
    while let Some(tag) = r.read_u8() {
        if tag == 0 {
            break;
        }
        let Some(key) = r.read_str() else {
            break;
        };
        if tag == 9 && key == "servers" {
            let Some(elem_tag) = r.read_u8() else {
                break;
            };
            let Some(len) = r.read_i32() else {
                break;
            };
            for _ in 0..len.max(0) {
                if elem_tag == 10 {
                    if let Some(entry) = r.read_server_compound() {
                        out.push(entry);
                    }
                } else if r.skip_payload(elem_tag, 1).is_none() {
                    break;
                }
            }
        } else if r.skip_payload(tag, 1).is_none() {
            break;
        }
    }
    out
}

fn write_nbt_str(out: &mut Vec<u8>, s: &str) {
    let b = s.as_bytes();
    let len = b.len().min(u16::MAX as usize) as u16;
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&b[..len as usize]);
}

fn encode_servers_dat(entries: &[ServerEntry]) -> Vec<u8> {
    let mut out = Vec::new();
    // Root TAG_Compound ""
    out.push(10);
    write_nbt_str(&mut out, "");
    // TAG_List "servers" of TAG_Compound
    out.push(9);
    write_nbt_str(&mut out, "servers");
    out.push(10);
    out.extend_from_slice(&(entries.len() as i32).to_be_bytes());
    for e in entries {
        out.push(8);
        write_nbt_str(&mut out, "name");
        write_nbt_str(&mut out, &e.name);

        out.push(8);
        write_nbt_str(&mut out, "ip");
        write_nbt_str(&mut out, &e.ip);

        if let Some(acc) = e.accept_textures {
            out.push(1);
            write_nbt_str(&mut out, "acceptTextures");
            out.push(if acc { 1 } else { 0 });
        }
        if let Some(icon) = &e.icon {
            out.push(8);
            write_nbt_str(&mut out, "icon");
            write_nbt_str(&mut out, icon);
        }
        // End of server compound
        out.push(0);
    }
    // End of root compound
    out.push(0);
    out
}

pub fn list_servers(game_dir: &Path) -> Vec<ServerEntry> {
    let path = servers_dat_path(game_dir);
    let Ok(bytes) = std::fs::read(&path) else {
        return Vec::new();
    };
    parse_servers_dat(&bytes)
}

pub fn save_servers(game_dir: &Path, entries: &[ServerEntry]) -> Result<(), String> {
    std::fs::create_dir_all(game_dir).map_err(|e| format!("创建游戏目录失败：{e}"))?;
    let bytes = encode_servers_dat(entries);
    std::fs::write(servers_dat_path(game_dir), bytes)
        .map_err(|e| format!("写入 servers.dat 失败：{e}"))
}

pub fn add_server(game_dir: &Path, name: &str, ip: &str) -> Result<Vec<ServerEntry>, String> {
    let clean_ip = ip.trim();
    if clean_ip.is_empty() {
        return Err("服务器地址不能为空".into());
    }
    let clean_name = if name.trim().is_empty() {
        clean_ip.to_string()
    } else {
        name.trim().to_string()
    };
    let mut list = list_servers(game_dir);
    if let Some(existing) = list.iter_mut().find(|s| s.ip.eq_ignore_ascii_case(clean_ip)) {
        existing.name = clean_name;
    } else {
        list.insert(
            0,
            ServerEntry {
                name: clean_name,
                ip: clean_ip.to_string(),
                accept_textures: None,
                icon: None,
            },
        );
    }
    save_servers(game_dir, &list)?;
    Ok(list)
}

pub fn remove_server(game_dir: &Path, ip: &str) -> Result<Vec<ServerEntry>, String> {
    let clean_ip = ip.trim();
    let mut list = list_servers(game_dir);
    list.retain(|s| !s.ip.eq_ignore_ascii_case(clean_ip));
    save_servers(game_dir, &list)?;
    Ok(list)
}

// ---------------------------------------------------------------------------
// Minecraft 1.7+ Server List Ping (SLP) TCP 协议探测
// ---------------------------------------------------------------------------

fn write_varint(out: &mut Vec<u8>, mut val: i32) {
    let mut v = val as u32;
    loop {
        if (v & !0x7F) == 0 {
            out.push(v as u8);
            return;
        }
        out.push(((v & 0x7F) as u8) | 0x80);
        v >>= 7;
        val = v as i32;
        let _ = val;
    }
}

fn read_varint<R: Read>(r: &mut R) -> Result<i32, String> {
    let mut num_read = 0u32;
    let mut result = 0i32;
    loop {
        let mut buf = [0u8; 1];
        r.read_exact(&mut buf).map_err(|e| format!("读取 VarInt 失败：{e}"))?;
        let read = buf[0];
        let value = (read & 0x7F) as i32;
        result |= value << (7 * num_read);
        num_read += 1;
        if num_read > 5 {
            return Err("VarInt 超过最大长度".into());
        }
        if (read & 0x80) == 0 {
            break;
        }
    }
    Ok(result)
}

fn parse_host_port(addr: &str) -> (String, u16) {
    let trimmed = addr.trim();
    if let Some(rest) = trimmed.strip_prefix('[') {
        if let Some((h, p)) = rest.split_once("]:") {
            if let Ok(port) = p.parse::<u16>() {
                return (h.to_string(), port);
            }
        }
        return (rest.trim_end_matches(']').to_string(), 25565);
    }
    if let Some((h, p)) = trimmed.rsplit_once(':') {
        if let Ok(port) = p.parse::<u16>() {
            return (h.to_string(), port);
        }
    }
    (trimmed.to_string(), 25565)
}

fn strip_mc_codes(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            let _ = chars.next();
        } else {
            out.push(c);
        }
    }
    out.trim().to_string()
}

fn extract_motd(val: &serde_json::Value) -> String {
    if let Some(s) = val.as_str() {
        return strip_mc_codes(s);
    }
    let mut parts = Vec::new();
    if let Some(t) = val["text"].as_str() {
        parts.push(t.to_string());
    }
    if let Some(arr) = val["extra"].as_array() {
        for item in arr {
            if let Some(s) = item.as_str() {
                parts.push(s.to_string());
            } else if let Some(t) = item["text"].as_str() {
                parts.push(t.to_string());
            }
        }
    }
    strip_mc_codes(&parts.join(""))
}

/// 真实探测 Minecraft 服务器状态（MOTD、在线人数、版本与延迟 ms）。
pub fn ping_server(ip: &str) -> ServerPingResult {
    let (host, port) = parse_host_port(ip);
    let timeout = Duration::from_secs(3);
    let addrs = match (host.as_str(), port).to_socket_addrs() {
        Ok(it) => it.collect::<Vec<_>>(),
        Err(e) => {
            return ServerPingResult {
                ip: ip.to_string(),
                online: false,
                latency_ms: None,
                motd: String::new(),
                online_players: None,
                max_players: None,
                version_name: None,
                favicon: None,
                error: Some(format!("域名解析失败：{e}")),
            };
        }
    };
    let Some(sock_addr) = addrs.first().copied() else {
        return ServerPingResult {
            ip: ip.to_string(),
            online: false,
            latency_ms: None,
            motd: String::new(),
            online_players: None,
            max_players: None,
            version_name: None,
            favicon: None,
            error: Some("无法解析服务器地址".into()),
        };
    };

    let t0 = Instant::now();
    let mut stream = match TcpStream::connect_timeout(&sock_addr, timeout) {
        Ok(s) => s,
        Err(e) => {
            return ServerPingResult {
                ip: ip.to_string(),
                online: false,
                latency_ms: None,
                motd: String::new(),
                online_players: None,
                max_players: None,
                version_name: None,
                favicon: None,
                error: Some(format!("连接超时或被拒绝：{e}")),
            };
        }
    };
    let latency_ms = t0.elapsed().as_millis() as u64;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));

    // 1. Handshake packet (ID = 0x00, protocol = 767, host, port, next_state = 1)
    let mut handshake = Vec::new();
    write_varint(&mut handshake, 0x00);
    write_varint(&mut handshake, 767);
    write_varint(&mut handshake, host.len() as i32);
    handshake.extend_from_slice(host.as_bytes());
    handshake.extend_from_slice(&port.to_be_bytes());
    write_varint(&mut handshake, 1);

    let mut framed = Vec::new();
    write_varint(&mut framed, handshake.len() as i32);
    framed.extend_from_slice(&handshake);
    // 2. Status Request packet (length = 1, ID = 0x00)
    framed.push(0x01);
    framed.push(0x00);

    if let Err(e) = stream.write_all(&framed) {
        return ServerPingResult {
            ip: ip.to_string(),
            online: false,
            latency_ms: Some(latency_ms),
            motd: String::new(),
            online_players: None,
            max_players: None,
            version_name: None,
            favicon: None,
            error: Some(format!("发送探测包失败：{e}")),
        };
    }

    let parse_res = (|| -> Result<serde_json::Value, String> {
        let _packet_len = read_varint(&mut stream)?;
        let packet_id = read_varint(&mut stream)?;
        if packet_id != 0x00 {
            return Err(format!("意外的响应包 ID：{packet_id}"));
        }
        let json_len = read_varint(&mut stream)?;
        if json_len <= 0 || json_len > 1024 * 1024 {
            return Err("状态 JSON 长度异常".into());
        }
        let mut buf = vec![0u8; json_len as usize];
        stream
            .read_exact(&mut buf)
            .map_err(|e| format!("读取服务器状态 JSON 失败：{e}"))?;
        serde_json::from_slice(&buf).map_err(|e| format!("解析服务器状态 JSON 失败：{e}"))
    })();

    match parse_res {
        Ok(val) => ServerPingResult {
            ip: ip.to_string(),
            online: true,
            latency_ms: Some(latency_ms),
            motd: extract_motd(&val["description"]),
            online_players: val["players"]["online"].as_i64(),
            max_players: val["players"]["max"].as_i64(),
            version_name: val["version"]["name"].as_str().map(strip_mc_codes),
            favicon: val["favicon"].as_str().map(|s| s.to_string()),
            error: None,
        },
        Err(e) => ServerPingResult {
            ip: ip.to_string(),
            online: false,
            latency_ms: Some(latency_ms),
            motd: String::new(),
            online_players: None,
            max_players: None,
            version_name: None,
            favicon: None,
            error: Some(e),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn servers_dat_nbt_roundtrip_add_and_remove() {
        let dir = std::env::temp_dir().join(format!("qz-servers-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let list1 = add_server(&dir, "Hypixel", "mc.hypixel.net").unwrap();
        assert_eq!(list1.len(), 1);
        assert_eq!(list1[0].name, "Hypixel");
        assert_eq!(list1[0].ip, "mc.hypixel.net");

        let list2 = add_server(&dir, "本地测试服", "127.0.0.1:25565").unwrap();
        assert_eq!(list2.len(), 2);

        let reloaded = list_servers(&dir);
        assert_eq!(reloaded, list2);

        let after_rm = remove_server(&dir, "mc.hypixel.net").unwrap();
        assert_eq!(after_rm.len(), 1);
        assert_eq!(after_rm[0].ip, "127.0.0.1:25565");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn strip_mc_color_codes_and_parse_host_port() {
        assert_eq!(strip_mc_codes("§a§lQuartz §eServer"), "Quartz Server");
        assert_eq!(parse_host_port("play.example.com"), ("play.example.com".into(), 25565));
        assert_eq!(parse_host_port("play.example.com:25566"), ("play.example.com".into(), 25566));
    }
}
