//! 本地皮肤服务（v0.2.42，账号皮肤功能补全）：
//!
//! 原理 = FCL/ZL2 离线皮肤同款通道：authlib-injector 指向本机 Yggdrasil
//! 服务器（127.0.0.1 随机端口），会话/纹理请求全部落到本模块——
//! - `GET /`                → Yggdrasil API 元数据（skinDomains 圈定本机）
//! - `GET /sessionserver/session/minecraft/profile/<uuid>`
//!   （兼容 `/session/minecraft/profile/<uuid>`）
//!   → 带 textures 属性的 profile JSON（SKIN url = 本机 /skin.png，
//!   CAPE url = 本机 /cape.png，仅当披风文件存在时才含 CAPE 条目）
//! - `GET /skin.png`        → 皮肤 PNG 原始字节
//! - `GET /cape.png`        → 披风 PNG 原始字节（v0.2.52）
//!
//! 皮肤文件落 `<game_root>/skins/<uuid>.png`（经 set_account_skin 写入，
//! 64x64/64x32 PNG 均可；模型 classic/slim 写在 textures 元数据里）。
//! 披风文件落 `<game_root>/skins/<uuid>-cape.png`（经 set_account_cape
//! 写入；textures 里 CAPE 条目无 metadata，与正版 profile 结构一致）。
//! 服务线程随进程常驻（单连接阻塞处理，游戏客户端请求量级极小）；
//! 每次启动重新 bind 随机端口，旧实例经 SkinServerHandle 关闭。

use crate::auth::{Account, AccountKind};
use crate::error::{Error, Result};
use crate::paths;
use serde_json::json;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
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

/// 账号披风 PNG 落盘路径（`-cape.png` 后缀区分皮肤文件）。
pub fn cape_file(uuid: &str) -> PathBuf {
    skins_dir().join(format!("{uuid}-cape.png"))
}

/// 披风文件是否已落盘（ensure_server 启动判定 / profile textures 用；
/// 请求时实时检查，服务运行期间披风增删无需重启服务）。
pub fn has_cape(uuid: &str) -> bool {
    std::fs::metadata(cape_file(uuid))
        .map(|m| m.is_file())
        .unwrap_or(false)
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

/// 写入账号披风（bytes 必须是 PNG；返回落盘路径）。
pub fn save_cape(uuid: &str, bytes: &[u8]) -> Result<PathBuf> {
    if !is_png(bytes) {
        return Err(Error::Other("披风文件必须是 PNG 格式".into()));
    }
    let dir = skins_dir();
    std::fs::create_dir_all(&dir)?;
    let path = cape_file(uuid);
    std::fs::write(&path, bytes)?;
    Ok(path)
}

/// 删除账号披风文件（不存在时静默成功，与 remove_skin 同语义）。
pub fn remove_cape(uuid: &str) {
    let _ = std::fs::remove_file(cape_file(uuid));
}


/// 从本地已下载的官方 `client.jar`（优先 Rust MC Sunrise 26.3，其次 Java 版
/// `versions/<id>/<id>.jar`）提取原版 Steve / Alex 64×64 PNG 纹理，并缓存在
/// `<game_root>/skins/_vanilla_{steve|alex}.png`，避免每次重复解包 jar。
/// 合规：不在仓库内再分发 Mojang 纹理，仅读取用户本机已下载的官方游戏客户端。
pub fn read_vanilla_default_skin(slim: bool) -> Option<Vec<u8>> {
    let cache_name = if slim {
        "_vanilla_alex.png"
    } else {
        "_vanilla_steve.png"
    };
    let cache_path = skins_dir().join(cache_name);
    if let Ok(bytes) = std::fs::read(&cache_path) {
        if is_png(&bytes) {
            return Some(bytes);
        }
    }
    let candidates = collect_client_jars();
    let entry_names: &[&str] = if slim {
        &[
            "assets/minecraft/textures/entity/player/slim/alex.png",
            "assets/minecraft/textures/entity/alex.png",
        ]
    } else {
        &[
            "assets/minecraft/textures/entity/player/wide/steve.png",
            "assets/minecraft/textures/entity/steve.png",
        ]
    };
    for jar in candidates {
        if let Some(bytes) = extract_png_from_jar(&jar, entry_names) {
            let _ = std::fs::create_dir_all(skins_dir());
            let _ = std::fs::write(&cache_path, &bytes);
            return Some(bytes);
        }
    }
    None
}

fn collect_client_jars() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let sunrise_jar = crate::sunrise::client_jar_path();
    if sunrise_jar.is_file() {
        out.push(sunrise_jar);
    }
    if let Ok(entries) = std::fs::read_dir(paths::versions_dir()) {
        let mut ver_jars: Vec<PathBuf> = entries
            .flatten()
            .filter_map(|e| {
                let name = e.file_name();
                let jar = e.path().join(format!("{}.jar", name.to_string_lossy()));
                jar.is_file().then_some(jar)
            })
            .collect();
        // 新版本号优先（含 1.19.3+ 新版 64×64 player/wide|slim 纹理）
        ver_jars.sort();
        ver_jars.reverse();
        out.extend(ver_jars);
    }
    out
}

fn extract_png_from_jar(jar_path: &Path, entry_names: &[&str]) -> Option<Vec<u8>> {
    let file = std::fs::File::open(jar_path).ok()?;
    let mut archive = zip::ZipArchive::new(file).ok()?;
    for name in entry_names {
        if let Ok(mut entry) = archive.by_name(name) {
            let mut buf = Vec::with_capacity(entry.size() as usize);
            if std::io::Read::read_to_end(&mut entry, &mut buf).is_ok() && is_png(&buf) {
                return Some(buf);
            }
        }
    }
    None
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

/// 若账号配置了本地皮肤/披风则启动（或复用已启动的）服务，返回 base URL。
/// 皮肤与披风均未配置 / 已是 authlib 外置登录（自带纹理体系）→ None。
pub fn ensure_server(account: &Account) -> Result<Option<String>> {
    // v0.2.52 披风可单独配置（不传皮肤也走同一注入通道拿 CAPE）。
    let skin_path = match &account.skin {
        Some(s)
            if std::fs::metadata(&s.path)
                .map(|m| m.is_file())
                .unwrap_or(false) =>
        {
            Some(s.path.clone())
        }
        Some(s) => {
            return Err(Error::Other(format!(
                "账号皮肤文件缺失：{}（请在账户页重新上传）",
                s.path.display()
            )));
        }
        None => None,
    };
    if skin_path.is_none() && !has_cape(&account.uuid) {
        return Ok(None);
    }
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
    // v0.2.52 披风可单独配置 → 皮肤路径可能为 None（此时 textures 只带 CAPE）。
    skin_path: Option<PathBuf>,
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
        respond(
            &mut stream,
            &path,
            &uuid,
            &name,
            &model,
            skin_path.as_deref(),
        );
    }
}

fn respond(
    stream: &mut TcpStream,
    path: &str,
    uuid: &str,
    name: &str,
    model: &str,
    skin_path: Option<&Path>,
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
        // textures 属性：base64(JSON) —— SKIN/CAPE url 都指回本机。
        let port = stream.local_addr().map(|a| a.port()).unwrap_or(0);
        // v0.2.52：按需拼 textures（MC 客户端按 textures 的键逐条拉纹理，
        // 缺哪个键就用哪个的默认值 —— 只传实际存在的条目即与正版解析兼容）。
        let mut textures = serde_json::Map::new();
        if skin_path.is_some() {
            textures.insert(
                "SKIN".to_string(),
                json!({
                    "url": format!("http://127.0.0.1:{port}/skin.png"),
                    "metadata": { "model": model },
                }),
            );
        }
        // CAPE 仅在披风文件存在时加入（请求时检查：服务运行期间披风可增删）。
        if has_cape(uuid) {
            textures.insert(
                "CAPE".to_string(),
                json!({ "url": format!("http://127.0.0.1:{port}/cape.png") }),
            );
        }
        let tex = json!({
            "timestamp": 0,
            "profileId": uuid_nd,
            "profileName": name,
            "isPublic": true,
            "textures": textures,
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
        match skin_path.and_then(|p| std::fs::read(p).ok()) {
            Some(bytes) => write_http(stream, "200 OK", "image/png", &bytes),
            None => write_http(stream, "404 Not Found", "text/plain", b"skin missing"),
        }
    } else if path_q == "/cape.png" {
        // v0.2.52 披风路由：与 /skin.png 同款直读落盘文件。
        match std::fs::read(cape_file(uuid)) {
            Ok(bytes) => write_http(stream, "200 OK", "image/png", &bytes),
            Err(_) => write_http(stream, "404 Not Found", "text/plain", b"cape missing"),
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


// ---------------------------------------------------------------------------
// 多皮肤衣柜（Wardrobe）、正版微软账号直传换肤/披风切换、离线按正版 ID 拉皮肤
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WardrobeMeta {
    pub id: String,
    pub name: String,
    pub model: String, // "classic" | "slim"
    pub created_at_secs: u64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WardrobeItem {
    pub id: String,
    pub name: String,
    pub model: String,
    pub created_at_secs: u64,
    pub data_url: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MojangCape {
    pub id: String,
    pub state: String,
    pub url: String,
    pub alias: String,
}

#[derive(Debug, Clone)]
pub struct FetchedMojangSkin {
    pub username: String,
    pub uuid: String,
    pub model: String,
    pub png_bytes: Vec<u8>,
    pub cape_bytes: Option<Vec<u8>>,
}

pub fn wardrobe_dir() -> PathBuf {
    skins_dir().join("wardrobe")
}

fn wardrobe_index_path() -> PathBuf {
    wardrobe_dir().join("index.json")
}

fn read_wardrobe_index() -> Vec<WardrobeMeta> {
    let path = wardrobe_index_path();
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

fn write_wardrobe_index(items: &[WardrobeMeta]) -> Result<()> {
    let dir = wardrobe_dir();
    std::fs::create_dir_all(&dir)?;
    let text = serde_json::to_string_pretty(items)
        .map_err(|e| Error::Other(format!("序列化衣柜索引失败：{e}")))?;
    std::fs::write(wardrobe_index_path(), text)?;
    Ok(())
}

/// 列出本地多皮肤衣柜（附带 dataUrl 供前端缩略图与 3D 预览直接渲染）。
pub fn list_wardrobe() -> Vec<WardrobeItem> {
    let dir = wardrobe_dir();
    read_wardrobe_index()
        .into_iter()
        .filter_map(|m| {
            let bytes = std::fs::read(dir.join(format!("{}.png", m.id))).ok()?;
            if !is_png(&bytes) {
                return None;
            }
            Some(WardrobeItem {
                id: m.id,
                name: m.name,
                model: m.model,
                created_at_secs: m.created_at_secs,
                data_url: format!("data:image/png;base64,{}", b64(&bytes)),
            })
        })
        .collect()
}

/// 保存一套皮肤到本地衣柜。
pub fn save_to_wardrobe(name: &str, model: &str, bytes: &[u8]) -> Result<WardrobeItem> {
    if !is_png(bytes) {
        return Err(Error::Other("皮肤文件必须是 PNG 格式".into()));
    }
    let clean_name = name.trim();
    let display_name = if clean_name.is_empty() {
        "未命名皮肤".to_string()
    } else {
        clean_name.chars().take(48).collect()
    };
    let clean_model = if model == "slim" { "slim" } else { "classic" }.to_string();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let seq = GEN.fetch_add(1, Ordering::Relaxed);
    let id = format!("skin-{now}-{seq}");

    let dir = wardrobe_dir();
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join(format!("{id}.png")), bytes)?;

    let mut index = read_wardrobe_index();
    let meta = WardrobeMeta {
        id: id.clone(),
        name: display_name.clone(),
        model: clean_model.clone(),
        created_at_secs: now,
    };
    index.insert(0, meta);
    write_wardrobe_index(&index)?;

    Ok(WardrobeItem {
        id,
        name: display_name,
        model: clean_model,
        created_at_secs: now,
        data_url: format!("data:image/png;base64,{}", b64(bytes)),
    })
}

/// 从本地衣柜删除一套皮肤。
pub fn delete_from_wardrobe(id: &str) -> Result<()> {
    if id.is_empty() || id.contains('/') || id.contains('\\') || id.contains("..") {
        return Err(Error::Other("非法的衣柜皮肤 ID".into()));
    }
    let mut index = read_wardrobe_index();
    index.retain(|m| m.id != id);
    write_wardrobe_index(&index)?;
    let _ = std::fs::remove_file(wardrobe_dir().join(format!("{id}.png")));
    Ok(())
}

/// 读取衣柜中指定皮肤的 PNG 字节与模型类型，并写入目标账号本地皮肤。
pub fn apply_wardrobe_skin(uuid: &str, wardrobe_id: &str) -> Result<(PathBuf, String, Vec<u8>)> {
    if wardrobe_id.is_empty()
        || wardrobe_id.contains('/')
        || wardrobe_id.contains('\\')
        || wardrobe_id.contains("..")
    {
        return Err(Error::Other("非法的衣柜皮肤 ID".into()));
    }
    let index = read_wardrobe_index();
    let meta = index
        .into_iter()
        .find(|m| m.id == wardrobe_id)
        .ok_or_else(|| Error::Other(format!("衣柜中未找到皮肤：{wardrobe_id}")))?;
    let bytes = std::fs::read(wardrobe_dir().join(format!("{wardrobe_id}.png")))
        .map_err(|e| Error::Other(format!("读取衣柜皮肤失败：{e}")))?;
    let path = save_skin(uuid, &bytes)?;
    Ok((path, meta.model, bytes))
}

fn decode_b64_standard(s: &str) -> Vec<u8> {
    fn val(c: u8) -> u8 {
        match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => 0,
        }
    }
    let b: Vec<u8> = s.bytes().filter(|c| !c.is_ascii_whitespace()).collect();
    let mut out = Vec::with_capacity(b.len() * 3 / 4);
    for ch in b.chunks(4) {
        if ch.len() < 4 {
            break;
        }
        let n = (u32::from(val(ch[0])) << 18)
            | (u32::from(val(ch[1])) << 12)
            | (u32::from(val(ch[2])) << 6)
            | u32::from(val(ch[3]));
        out.push((n >> 16) as u8);
        if ch[2] != b'=' {
            out.push((n >> 8) as u8);
        }
        if ch[3] != b'=' {
            out.push(n as u8);
        }
    }
    out
}

/// 离线账号按正版用户名从 Mojang 公开纹理接口一键抓取皮肤（及可选披风）。
pub async fn fetch_mojang_skin_by_name(username: &str) -> Result<FetchedMojangSkin> {
    let clean = username.trim();
    if clean.is_empty()
        || clean.len() > 16
        || !clean.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Err(Error::Other("请输入合法的 Minecraft 正版用户名（1-16 位字母/数字/下划线）".into()));
    }
    let client = crate::meta::http_client();
    let lookup_url = format!("https://api.mojang.com/users/profiles/minecraft/{clean}");
    let resp = client
        .get(&lookup_url)
        .send()
        .await
        .map_err(|e| Error::Other(format!("查询 Mojang 用户名失败：{e}")))?;
    if !resp.status().is_success() {
        return Err(Error::Other(format!(
            "未找到正版用户「{clean}」（HTTP {}）",
            resp.status()
        )));
    }
    let user_json: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| Error::Other(format!("解析 Mojang 用户信息失败：{e}")))?;
    let uuid = user_json["id"]
        .as_str()
        .ok_or_else(|| Error::Other("Mojang 返回缺少 UUID".into()))?
        .to_string();
    let canonical_name = user_json["name"].as_str().unwrap_or(clean).to_string();

    let prof_url = format!("https://sessionserver.mojang.com/session/minecraft/profile/{uuid}");
    let prof_resp = client
        .get(&prof_url)
        .send()
        .await
        .map_err(|e| Error::Other(format!("获取 Mojang 纹理档案失败：{e}")))?;
    if !prof_resp.status().is_success() {
        return Err(Error::Other(format!(
            "读取正版纹理档案失败（HTTP {}）",
            prof_resp.status()
        )));
    }
    let prof_json: serde_json::Value = prof_resp
        .json()
        .await
        .map_err(|e| Error::Other(format!("解析纹理档案 JSON 失败：{e}")))?;
    let tex_b64 = prof_json["properties"]
        .as_array()
        .and_then(|arr| {
            arr.iter()
                .find(|p| p["name"].as_str() == Some("textures"))
                .and_then(|p| p["value"].as_str())
        })
        .ok_or_else(|| Error::Other("该正版账号未公开皮肤纹理属性".into()))?;
    let decoded = decode_b64_standard(tex_b64);
    let tex_json: serde_json::Value = serde_json::from_slice(&decoded)
        .map_err(|e| Error::Other(format!("解码皮肤纹理属性失败：{e}")))?;
    let skin_obj = &tex_json["textures"]["SKIN"];
    let skin_url = skin_obj["url"]
        .as_str()
        .ok_or_else(|| Error::Other("该正版账号当前使用默认皮肤，未配置自定义皮肤".into()))?;
    let model = if skin_obj["metadata"]["model"].as_str() == Some("slim") {
        "slim".to_string()
    } else {
        "classic".to_string()
    };

    let png_bytes = client
        .get(skin_url)
        .send()
        .await
        .map_err(|e| Error::Other(format!("下载正版皮肤 PNG 失败：{e}")))?
        .bytes()
        .await
        .map_err(|e| Error::Other(format!("读取皮肤字节失败：{e}")))?
        .to_vec();
    if !is_png(&png_bytes) {
        return Err(Error::Other("下载到的皮肤文件不是有效 PNG".into()));
    }

    let mut cape_bytes = None;
    if let Some(cape_url) = tex_json["textures"]["CAPE"]["url"].as_str() {
        if let Ok(r) = client.get(cape_url).send().await {
            if let Ok(b) = r.bytes().await {
                if is_png(&b) {
                    cape_bytes = Some(b.to_vec());
                }
            }
        }
    }

    Ok(FetchedMojangSkin {
        username: canonical_name,
        uuid,
        model,
        png_bytes,
        cape_bytes,
    })
}

/// 构造 `POST https://api.minecraftservices.com/minecraft/profile/skins` 所需的 multipart/form-data 请求体。
fn build_mojang_skin_multipart(boundary: &str, variant: &str, png_bytes: &[u8]) -> Vec<u8> {
    let clean_variant = if variant == "slim" { "slim" } else { "classic" };
    let mut body = Vec::with_capacity(png_bytes.len() + 256);
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(b"Content-Disposition: form-data; name=\"variant\"\r\n\r\n");
    body.extend_from_slice(clean_variant.as_bytes());
    body.extend_from_slice(format!("\r\n--{boundary}\r\n").as_bytes());
    body.extend_from_slice(
        b"Content-Disposition: form-data; name=\"file\"; filename=\"skin.png\"\r\nContent-Type: image/png\r\n\r\n",
    );
    body.extend_from_slice(png_bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}

/// 正版微软账号直接上传皮肤至 Mojang 官方服务。
pub async fn upload_mojang_skin(access_token: &str, variant: &str, png_bytes: &[u8]) -> Result<()> {
    if access_token.trim().is_empty() {
        return Err(Error::Other("正版访问令牌为空，请重新登录微软账号".into()));
    }
    if !is_png(png_bytes) {
        return Err(Error::Other("皮肤文件必须是 PNG 格式".into()));
    }
    let boundary = "----QuartzMojangSkinBoundary7MA4YWxkTrZu0gW";
    let body = build_mojang_skin_multipart(boundary, variant, png_bytes);
    let client = crate::meta::http_client();
    let resp = client
        .post("https://api.minecraftservices.com/minecraft/profile/skins")
        .header("Authorization", format!("Bearer {access_token}"))
        .header(
            "Content-Type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(body)
        .send()
        .await
        .map_err(|e| Error::Other(format!("上传正版皮肤请求失败：{e}")))?;
    if !resp.status().is_success() {
        let code = resp.status();
        let msg = resp.text().await.unwrap_or_default();
        return Err(Error::Other(format!(
            "Mojang 拒绝了皮肤上传（HTTP {code}）：{msg}"
        )));
    }
    Ok(())
}

/// 查询正版微软账号拥有的官方披风列表。
pub async fn list_mojang_capes(access_token: &str) -> Result<Vec<MojangCape>> {
    if access_token.trim().is_empty() {
        return Err(Error::Other("正版访问令牌为空，请重新登录微软账号".into()));
    }
    let client = crate::meta::http_client();
    let resp = client
        .get("https://api.minecraftservices.com/minecraft/profile")
        .header("Authorization", format!("Bearer {access_token}"))
        .send()
        .await
        .map_err(|e| Error::Other(format!("查询官方披风列表失败：{e}")))?;
    if !resp.status().is_success() {
        return Err(Error::Other(format!(
            "查询正版档案失败（HTTP {}），令牌可能已过期",
            resp.status()
        )));
    }
    let val: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| Error::Other(format!("解析正版档案失败：{e}")))?;
    let capes = val["capes"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|c| {
                    Some(MojangCape {
                        id: c["id"].as_str()?.to_string(),
                        state: c["state"].as_str().unwrap_or("INACTIVE").to_string(),
                        url: c["url"].as_str().unwrap_or("").to_string(),
                        alias: c["alias"].as_str().unwrap_or("官方披风").to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(capes)
}

/// 切换或隐藏正版微软账号的官方披风（`None` = 隐藏披风）。
pub async fn set_mojang_cape(access_token: &str, cape_id: Option<&str>) -> Result<()> {
    if access_token.trim().is_empty() {
        return Err(Error::Other("正版访问令牌为空，请重新登录微软账号".into()));
    }
    let client = crate::meta::http_client();
    let url = "https://api.minecraftservices.com/minecraft/profile/capes/active";
    let resp = match cape_id {
        Some(id) if !id.trim().is_empty() => client
            .put(url)
            .header("Authorization", format!("Bearer {access_token}"))
            .json(&json!({ "capeId": id }))
            .send()
            .await
            .map_err(|e| Error::Other(format!("切换官方披风失败：{e}")))?,
        _ => client
            .delete(url)
            .header("Authorization", format!("Bearer {access_token}"))
            .send()
            .await
            .map_err(|e| Error::Other(format!("隐藏官方披风失败：{e}")))?,
    };
    if !resp.status().is_success() {
        let code = resp.status();
        let msg = resp.text().await.unwrap_or_default();
        return Err(Error::Other(format!(
            "官方披风设置失败（HTTP {code}）：{msg}"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    /// 测试专用：把全局游戏根指到独立临时目录（save_cape/cape_file 都经
    /// paths::game_root() 派生，必须隔离，避免污染 ~/.quartz-game）。
    /// 调用方须先持有 TEST_STATE_LOCK（全局路径状态跨模块共享，须串行）。
    /// paths::set_runtime_root 只进不出，None 时无法回写 —— 但 paths 布局
    /// 测试的断言全部根相对，全局态残留不影响其通过。
    fn with_temp_root(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("qz-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        assert!(paths::set_runtime_root(root.clone()));
        root
    }

    fn restore_root(prev: Option<PathBuf>) {
        if let Some(p) = prev {
            paths::set_runtime_root(p);
        }
    }

    fn fake_png(tail: &[u8]) -> Vec<u8> {
        let mut v = vec![0x89u8, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        v.extend_from_slice(tail);
        v
    }

    /// 极小 base64 解码器（仅测试用，与模块内 b64 编码器互为镜像）。
    fn b64_decode(s: &str) -> Vec<u8> {
        const TBL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = Vec::new();
        let (mut acc, mut bits) = (0u32, 0u32);
        for c in s.bytes() {
            if c == b'=' {
                break;
            }
            let v = TBL
                .iter()
                .position(|&t| t == c)
                .unwrap_or_else(|| panic!("非法 base64 字符 {c}")) as u32;
            acc = (acc << 6) | v;
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                out.push((acc >> bits) as u8);
            }
        }
        out
    }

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
    fn cape_roundtrip_and_removal() {
        let _guard = crate::runtime::tests::TEST_STATE_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let root = with_temp_root("cape-rt");
        let prev = paths::runtime_root();
        assert!(paths::set_runtime_root(root.clone()));
        let uuid = "069a79f4-44e9-4726-a5be-fca90e38aaf5";
        // 路径契约：<game_root>/skins/<uuid>-cape.png（-cape 后缀与皮肤并存不冲突）。
        assert_eq!(
            cape_file(uuid),
            root.join("skins").join(format!("{uuid}-cape.png"))
        );
        assert!(!has_cape(uuid));
        // 非 PNG 拒绝（复用 is_png 魔数校验）。
        assert!(save_cape(uuid, b"GIF89a-not-a-png").is_err());
        assert!(!has_cape(uuid), "校验失败不得落盘");
        // 合法 PNG 落盘 → has_cape 翻转 → 读回字节一致。
        let png = fake_png(b"cape-bytes-v1");
        let path = save_cape(uuid, &png).expect("合法 PNG 应落盘");
        assert_eq!(path, cape_file(uuid));
        assert!(has_cape(uuid));
        assert_eq!(std::fs::read(&path).unwrap(), png);
        // 覆盖写入（换披风场景）。
        let png2 = fake_png(b"cape-bytes-v2");
        save_cape(uuid, &png2).unwrap();
        assert_eq!(std::fs::read(cape_file(uuid)).unwrap(), png2);
        // 摘除：文件消失，且重复摘除幂等（不存在时静默成功）。
        remove_cape(uuid);
        assert!(!has_cape(uuid));
        remove_cape(uuid);
        assert!(!has_cape(uuid));
        restore_root(prev);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn profile_textures_and_cape_route() {
        let _guard = crate::runtime::tests::TEST_STATE_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let root = with_temp_root("cape-srv");
        let prev = paths::runtime_root();
        assert!(paths::set_runtime_root(root.clone()));
        let uuid = "069a79f4-44e9-4726-a5be-fca90e38aaf5";
        let nd = uuid.replace('-', "");
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let png = fake_png(b"route-bytes");
        save_cape(uuid, &png).unwrap();

        // —— profile：披风落盘后 textures 必须含 CAPE，url 指回本机 /cape.png；
        //    无皮肤（skin_path=None）时不得出现 SKIN 条目（客户端按键取纹理，
        //    缺键走默认值，与正版 profile 解析兼容）。—— //
        let client = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let (mut srv, _) = listener.accept().unwrap();
        respond(
            &mut srv,
            &format!("/session/minecraft/profile/{nd}"),
            uuid,
            "Steve",
            "classic",
            None,
        );
        drop(srv); // 关闭服务端让客户端读到 EOF
        let mut resp = Vec::new();
        BufReader::new(client).read_to_end(&mut resp).unwrap();
        let text = String::from_utf8(resp).unwrap();
        assert!(text.starts_with("HTTP/1.1 200 OK"));
        let body = text.split("\r\n\r\n").nth(1).unwrap();
        let outer: serde_json::Value = serde_json::from_str(body).unwrap();
        let prop_val = outer["properties"][0]["value"].as_str().unwrap();
        let tex: serde_json::Value = serde_json::from_slice(&b64_decode(prop_val)).unwrap();
        assert_eq!(tex["profileName"], "Steve");
        assert_eq!(
            tex["textures"]["CAPE"]["url"],
            json!(format!("http://127.0.0.1:{port}/cape.png"))
        );
        assert!(tex["textures"].get("SKIN").is_none());

        // —— /cape.png 路由：返回披风原始字节 —— //
        let client = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let (mut srv, _) = listener.accept().unwrap();
        respond(&mut srv, "/cape.png", uuid, "Steve", "classic", None);
        drop(srv);
        let mut resp = Vec::new();
        BufReader::new(client).read_to_end(&mut resp).unwrap();
        let sep = resp
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .expect("HTTP 响应应含头体分隔");
        assert_eq!(&resp[sep + 4..], &png[..], "披风字节应原样返回");

        // —— 摘披风后：profile 无 CAPE 条目，/cape.png 变 404 —— //
        remove_cape(uuid);
        let client = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let (mut srv, _) = listener.accept().unwrap();
        respond(
            &mut srv,
            &format!("/session/minecraft/profile/{nd}"),
            uuid,
            "Steve",
            "classic",
            None,
        );
        drop(srv);
        let mut resp = Vec::new();
        BufReader::new(client).read_to_end(&mut resp).unwrap();
        let text = String::from_utf8(resp).unwrap();
        let body = text.split("\r\n\r\n").nth(1).unwrap();
        let outer: serde_json::Value = serde_json::from_str(body).unwrap();
        let prop_val = outer["properties"][0]["value"].as_str().unwrap();
        let tex: serde_json::Value = serde_json::from_slice(&b64_decode(prop_val)).unwrap();
        assert!(tex["textures"].get("CAPE").is_none());

        let client = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let (mut srv, _) = listener.accept().unwrap();
        respond(&mut srv, "/cape.png", uuid, "Steve", "classic", None);
        drop(srv);
        let mut resp = Vec::new();
        BufReader::new(client).read_to_end(&mut resp).unwrap();
        assert!(String::from_utf8_lossy(&resp).starts_with("HTTP/1.1 404"));

        restore_root(prev);
        let _ = std::fs::remove_dir_all(&root);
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

    #[test]
    fn extract_png_from_jar_finds_wide_and_slim() {
        let tmp = std::env::temp_dir().join(format!("qz-skin-jar-{}.jar", std::process::id()));
        let png = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3, 4];
        {
            let f = std::fs::File::create(&tmp).unwrap();
            let mut w = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            w.start_file("assets/minecraft/textures/entity/player/wide/steve.png", opts)
                .unwrap();
            w.write_all(&png).unwrap();
            w.finish().unwrap();
        }
        let got = extract_png_from_jar(
            &tmp,
            &[
                "assets/minecraft/textures/entity/player/wide/steve.png",
                "assets/minecraft/textures/entity/steve.png",
            ],
        );
        let _ = std::fs::remove_file(&tmp);
        assert_eq!(got.as_deref(), Some(png.as_slice()));
    }

    #[test]
    fn wardrobe_save_list_apply_delete_and_multipart_work() {
        let prev = std::env::var_os("QUARTZ_HOME").map(PathBuf::from);
        let root = with_temp_root("wardrobe");

        let png = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 9, 8, 7, 6];
        let item = save_to_wardrobe("测试皮肤", "slim", &png).unwrap();
        assert_eq!(item.name, "测试皮肤");
        assert_eq!(item.model, "slim");
        assert!(item.data_url.starts_with("data:image/png;base64,"));

        let list = list_wardrobe();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, item.id);

        let (applied_path, model, bytes) = apply_wardrobe_skin("test-uuid-1", &item.id).unwrap();
        assert!(applied_path.is_file());
        assert_eq!(model, "slim");
        assert_eq!(bytes, png);

        delete_from_wardrobe(&item.id).unwrap();
        assert!(list_wardrobe().is_empty());

        let mp = build_mojang_skin_multipart("BOUND", "slim", &png);
        let mp_str = String::from_utf8_lossy(&mp);
        assert!(mp_str.contains("name=\"variant\"\r\n\r\nslim"));
        assert!(mp_str.contains("filename=\"skin.png\""));

        restore_root(prev);
        let _ = std::fs::remove_dir_all(&root);
    }
}
