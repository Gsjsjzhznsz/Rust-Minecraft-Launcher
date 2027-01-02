//! Quartz 联机邀请码编解码与独立密钥派生（v2 高熵 80-bit + v1 向后兼容）。

use std::io::Read;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Crockford Base32 字符表（去除易混淆的 0/O/1/I）。
pub(super) const INVITE_ALPHABET: &[u8; 32] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";

/// 解析后的联机码结构。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedInvite {
    pub room_id: u32,
    pub host_port: u16,
    pub network_name: String,
    pub network_secret: String,
    pub canonical_code: String,
}

pub(super) fn checksum4_v1(room_id: u32, port: u16) -> u8 {
    let mut x = (room_id ^ ((port as u32) << 4) ^ 0x5A3C9) & 0xF_FFFF;
    let mut acc = 0u8;
    for _ in 0..5 {
        acc ^= (x & 0xF) as u8;
        x >>= 4;
    }
    acc & 0xF
}

pub(super) fn checksum4_v2(room_id: u32, port: u16, secret_key: u64) -> u8 {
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

pub(super) fn splitmix64(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// 不可逆密钥派生：基于联机码内携带的 40-bit 独立随机密钥 `secret_key` + `room_id` + `host_port`
/// 派生 128-bit `network_secret`，杜绝通过公共中继上可见的 `network_name`（仅含 `room_id`）反推密码。
pub(super) fn derive_network_identity_v2(room_id: u32, host_port: u16, secret_key: u64) -> (String, String) {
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
pub(super) fn derive_network_identity_v1(room_id: u32, host_port: u16) -> (String, String) {
    let rid = room_id & 0xF_FFFF;
    let network_name = format!("quartz-lan-{rid:05x}");
    let network_secret = format!("qz-sec-{:05x}-{host_port:04x}", rid ^ 0xA5A5A);
    (network_name, network_secret)
}

/// 从操作系统 CSPRNG（`/dev/urandom`）读取 64-bit 随机熵；不可用时退回高精度时间戳 + PID + 计数器混合。
pub(super) fn next_random_u64() -> u64 {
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
pub(super) fn next_room_credentials() -> (u32, u64) {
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

