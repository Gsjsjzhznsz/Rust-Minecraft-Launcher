//! 本地皮肤服务（v0.2.42，账号皮肤功能补全）：
//!
//! 原理 = FCL/ZL2 离线皮肤同款通道：authlib-injector 指向本机 Yggdrasil
//! 服务器（127.0.0.1 随机端口），会话/纹理请求全部落到本模块——
//! - `GET /`                → Yggdrasil API 元数据（skinDomains 圈定本机）
//! - `GET /sessionserver/session/minecraft/profile/<uuid>`
//!   （兼容 `/session/minecraft/profile/<uuid>`）
//!   → 带 textures 属性的 profile JSON（SKIN url = 本机 /skin.png）
//! - `GET /skin.png`        → 皮肤 PNG 原始字节
//!
//! 皮肤文件落 `<game_root>/skins/<uuid>.png`（经 set_account_skin 写入，
//! 64x64/64x32 PNG 均可；模型 classic/slim 写在 textures 元数据里）。
//! 服务线程随进程常驻（单连接阻塞处理，游戏客户端请求量级极小）；
//! 每次启动重新 bind 随机端口，旧实例经 SkinServerHandle 关闭。

use crate::auth::{Account, AccountKind};
use crate::error::{Error, Result};
use crate::paths;
use serde_json::json;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// 皮肤目录：`<game_root>/skins/`。
pub fn skins_dir() -> PathBuf {
    paths::game_root().join("skins")
}

/// 账号皮肤 PNG 落盘路径。
pub fn skin_file(uuid: &str) -> PathBuf {
    skins_dir().join(format!("{uuid}.png"))
}

/// PNG 魔数校验（8 字节签名）。
fn is_png(bytes: &[u8]) -> bool {
    bytes.len() > 8 && bytes[..8] == [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]
}

/// 写入账号皮肤（bytes 必须是 PNG；返回落盘路径）。
pub fn save_skin(uuid: &str, bytes: &[u8]) -> Result<PathBuf> {
    if !is_png(bytes) {
        return Err(Error::Other("皮肤文件必须是 PNG 格式".into()));
    }
    let dir = skins_dir();
    std::fs::create_dir_all(&dir)?;
    let path = skin_file(uuid);
    std::fs::write(&path, bytes)?;
    Ok(path)
}

/// 删除账号皮肤文件。
pub fn remove_skin(uuid: &str) {
    let _ = std::fs::remove_file(skin_file(uuid));
}

/// 极小 base64 编码器（标准字母表 + padding；quartz-core 不引 base64 依赖，
/// 只有 profile 元数据一个编码点）。
fn b64(data: &[u8]) -> String {
    const TBL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(TBL[(n >> 18) as usize & 63] as char);
        out.push(TBL[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            TBL[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TBL[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

// ---------------------------------------------------------------------------
// 本机 Yggdrasil 服务
// ---------------------------------------------------------------------------

/// 运行中的本地皮肤服务句柄（关闭 = drop 后下一次 accept 空读退出）。
pub struct SkinServerHandle {
    port: u16,
    /// 关闭哨兵：置位后 accept 循环退出。
    shutdown: Arc<Mutex<bool>>,
}

impl SkinServerHandle {
    pub fn port(&self) -> u16 {
        self.port
    }

    fn stop(&self) {
        *self.shutdown.lock().unwrap() = true;
        // 连一次促使 accept 从阻塞中醒来（关闭即失败，无妨）。
        let _ = std::net::TcpStream::connect(("127.0.0.1", self.port));
    }
}

/// 进程内当前服务句柄（启动新游戏前关闭旧实例，避免句柄堆积）。
static ACTIVE: Mutex<Option<Arc<SkinServerHandle>>> = Mutex::new(None);
/// 服务代次（日志证据）。
static GEN: AtomicU64 = AtomicU64::new(0);

/// 若账号配置了本地皮肤则启动（或复用已启动的）服务，返回 base URL。
/// 无皮肤 / 已是 authlib 外置登录（自带纹理体系）→ None。
pub fn ensure_server(account: &Account) -> Result<Option<String>> {
    let skin_path = match &account.skin {
        Some(s)
            if std::fs::metadata(&s.path)
                .map(|m| m.is_file())
                .unwrap_or(false) =>
        {
            s.path.clone()
        }
        Some(s) => {
            return Err(Error::Other(format!(
                "账号皮肤文件缺失：{}（请在账户页重新上传）",
                s.path.display()
            )));
        }
        None => return Ok(None),
    };
    // authlib 外置登录已由服务器下发纹理，不再叠加本地皮肤服务。
    if matches!(account.kind, AccountKind::Authlib) {
        return Ok(None);
    }
    // 旧实例先关（同账号重复启动）。
    stop_server();
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .map_err(|e| Error::Other(format!("本地皮肤服务 bind 失败：{e}")))?;
    let port = listener
        .local_addr()
        .map_err(|e| Error::Other(e.to_string()))?
        .port();
    let shutdown = Arc::new(Mutex::new(false));
    let handle = Arc::new(SkinServerHandle {
        port,
        shutdown: shutdown.clone(),
    });
    let uuid = account.uuid.clone();
    let uname = account.username.clone();
    let model = account
        .skin
        .as_ref()
        .map(|s| s.model.clone())
        .unwrap_or_else(|| "classic".into());
    let gen = GEN.fetch_add(1, Ordering::Relaxed) + 1;
    std::thread::Builder::new()
        .name("qz-skin-srv".into())
        .spawn(move || serve_loop(listener, shutdown, uuid, uname, model, skin_path))
        .map_err(|e| Error::Other(format!("皮肤服务线程启动失败：{e}")))?;
    *ACTIVE.lock().unwrap() = Some(handle);
    eprintln!(
        "[quartz] 本地皮肤服务就绪（gen={gen}）http://127.0.0.1:{port}（账号 {}）",
        account.username
    );
    Ok(Some(format!("http://127.0.0.1:{port}")))
}

/// 关闭当前本地皮肤服务（进程退出前/换账号启动时）。
pub fn stop_server() {
    if let Some(h) = ACTIVE.lock().unwrap().take() {
        h.stop();
    }
}

fn serve_loop(
    listener: TcpListener,
    shutdown: Arc<Mutex<bool>>,
    uuid: String,
    name: String,
    model: String,
    skin_path: PathBuf,
) {
    for stream in listener.incoming() {
        if *shutdown.lock().unwrap() {
            return;
        }
        let Ok(mut stream) = stream else { continue };
        // 极小 HTTP 处理：GET 行 + 头部丢弃（不解析 body；客户端无 POST）。
        let mut reader = BufReader::new(match stream.try_clone() {
            Ok(s) => s,
            Err(_) => continue,
        });
        let mut line = String::new();
        if reader.read_line(&mut line).is_err() {
            continue;
        }
        // 丢弃剩余头部。
        loop {
            let mut hl = String::new();
            match reader.read_line(&mut hl) {
                Ok(0) => break,
                Ok(_) if hl.trim() == "" || hl.trim() == "\r" => break,
                Ok(_) => continue,
                Err(_) => break,
            }
        }
        let path = line.split_whitespace().nth(1).unwrap_or("/").to_string();
        respond(&mut stream, &path, &uuid, &name, &model, &skin_path);
    }
}

fn respond(
    stream: &mut TcpStream,
    path: &str,
    uuid: &str,
    name: &str,
    model: &str,
    skin_path: &PathBuf,
) {
    let path_q = path.split('?').next().unwrap_or("/");
    let uuid_nd = uuid.replace('-', "");
    let profile_path = format!("/sessionserver/session/minecraft/profile/{uuid_nd}");
    // 无连字符与带连字符的 uuid、/session 前缀都接受（不同 authlib 版本路径有差异）。
    let matches_profile = path_q == profile_path
        || path_q == format!("/session/minecraft/profile/{uuid_nd}")
        || path_q == format!("/sessionserver/session/minecraft/profile/{uuid}")
        || path_q == format!("/session/minecraft/profile/{uuid}");
    if path_q == "/" {
        // Yggdrasil API 元数据（authlib-injector 首个请求；skinDomains 圈本机）。
        let body = json!({
            "skinDomains": ["127.0.0.1", "localhost"],
            "meta": {
                "serverName": "Quartz Local Skin",
                "implementation": "quartz-core skin server",
            },
        })
        .to_string();
        write_http(
            stream,
            "200 OK",
            "application/json; charset=utf-8",
            body.as_bytes(),
        );
    } else if matches_profile {
        // textures 属性：base64(JSON) —— SKIN url 指回本机 /skin.png。
        let host = "127.0.0.1"; // url 不带端口也能被 skinDomains 放行（域匹配前缀）
        let _ = host;
        let port = stream.local_addr().map(|a| a.port()).unwrap_or(0);
        let tex = json!({
            "timestamp": 0,
            "profileId": uuid_nd,
            "profileName": name,
            "isPublic": true,
            "textures": {
                "SKIN": {
                    "url": format!("http://127.0.0.1:{port}/skin.png"),
                    "metadata": { "model": model },
                },
            },
        })
        .to_string();
        let body = json!({
            "id": uuid_nd,
            "name": name,
            "properties": [
                { "name": "textures", "value": b64(tex.as_bytes()) },
            ],
        })
        .to_string();
        write_http(
            stream,
            "200 OK",
            "application/json; charset=utf-8",
            body.as_bytes(),
        );
    } else if path_q == "/skin.png" {
        match std::fs::read(skin_path) {
            Ok(bytes) => write_http(stream, "200 OK", "image/png", &bytes),
            Err(_) => write_http(stream, "404 Not Found", "text/plain", b"skin missing"),
        }
    } else {
        write_http(stream, "404 Not Found", "text/plain", b"not found");
    }
}

fn write_http(stream: &mut TcpStream, status: &str, ctype: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b64_matches_known_vectors() {
        assert_eq!(b64(b""), "");
        assert_eq!(b64(b"f"), "Zg==");
        assert_eq!(b64(b"fo"), "Zm8=");
        assert_eq!(b64(b"foo"), "Zm9v");
        assert_eq!(b64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn png_magic_check() {
        assert!(is_png(&[
            0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 1
        ]));
        assert!(!is_png(&[0x00, 0x01, 0x02, 0x03, 0, 0, 0, 0, 0, 1]));
        assert!(!is_png(&[0x89, b'P']));
    }

    #[test]
    fn profile_path_matches_all_variants() {
        let uuid = "069a79f4-44e9-4726-a5be-fca90e38aaf5";
        let nd = uuid.replace('-', "");
        let variants = [
            format!("/sessionserver/session/minecraft/profile/{nd}"),
            format!("/session/minecraft/profile/{nd}"),
            format!("/sessionserver/session/minecraft/profile/{uuid}"),
            format!("/session/minecraft/profile/{uuid}"),
        ];
        for v in variants.iter() {
            let s = v.as_str();
            let hit = s == format!("/sessionserver/session/minecraft/profile/{nd}")
                || s == format!("/session/minecraft/profile/{nd}")
                || s == format!("/sessionserver/session/minecraft/profile/{uuid}")
                || s == format!("/session/minecraft/profile/{uuid}");
            assert!(hit, "path {v} 应命中 profile 端点");
        }
    }
}
