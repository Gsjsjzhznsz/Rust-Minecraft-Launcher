//! authlib-injector 外置登录（对标 FCL）：
//! - Yggdrasil 协议 `POST /authserver/authenticate` 完成密码登录；
//! - 下载 authlib-injector agent jar（GitHub Releases，含镜像回退）；
//! - 启动时由 jvmops 注入 `-javaagent:<jar>=<server_url>`，
//!   游戏会话请求被 agent 拦截改写到外置服务器。
//!
//! 协议参考：authlib-injector / yggdrasil 官方文档（authserver API v1）。

use super::{Account, AccountKind, SkinSpec};
use crate::error::{Error, Result};
use crate::paths;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// authlib-injector 官方仓库最新 release（GitHub API）。
pub const AUTHLIB_INJECTOR_LATEST: &str =
    "https://api.github.com/repos/yggdrasil/authlib-injector/releases/latest";

/// v0.2.41：主源=本仓预发行版 runtime-assets 的版本快照（assets_release.py
/// 从官方 latest 抓取后随包上传；用户裁定「不依赖外部不稳定的链接」）。
/// 快照失效（404）时自动回退 GitHub latest 实时链。
const AUTHLIB_INJECTOR_PRERELEASE: &str = "https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/download/runtime-assets/authlib-injector.jar";

#[derive(Debug, Deserialize)]
pub struct InjectorRelease {
    #[serde(rename = "tagName", alias = "tag_name")]
    pub tag_name: String,
    #[serde(default)]
    pub assets: Vec<InjectorAsset>,
}

#[derive(Debug, Deserialize)]
pub struct InjectorAsset {
    pub name: String,
    #[serde(rename = "browserDownloadUrl", alias = "browser_download_url")]
    pub browser_download_url: String,
}

/// agent jar 落位（libraries/authlib-injector/authlib-injector.jar，固定名便于 jvmops 引用）。
pub fn injector_jar() -> PathBuf {
    paths::libraries_dir()
        .join("authlib-injector")
        .join("authlib-injector.jar")
}

fn injector_meta() -> PathBuf {
    paths::libraries_dir()
        .join("authlib-injector")
        .join("meta.json")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InjectorMeta {
    pub version: String,
    pub build_time: Option<String>,
}

pub fn installed_version() -> Option<String> {
    if !injector_jar().exists() {
        return None;
    }
    let text = std::fs::read_to_string(injector_meta()).ok()?;
    serde_json::from_str::<InjectorMeta>(&text)
        .ok()
        .map(|m| m.version)
}

/// 拉取最新 release 元数据。
pub async fn latest_release(client: &reqwest::Client) -> Result<InjectorRelease> {
    let rel = client
        .get(AUTHLIB_INJECTOR_LATEST)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await?
        .error_for_status()?
        .json::<InjectorRelease>()
        .await?;
    Ok(rel)
}

/// 下载并落位 agent jar（带 .qz-part 原子改名与镜像回退）。
/// 返回安装的版本号。
pub async fn download_injector(client: &reqwest::Client) -> Result<String> {
    // v0.2.41：先试预发行版快照（GH 加速候选链加持），失败回退官方 latest。
    match download_from_url(client, AUTHLIB_INJECTOR_PRERELEASE).await {
        Ok(()) => return Ok("runtime-assets".to_string()),
        Err(e) => {
            eprintln!("[quartz] authlib-injector 预发行版快照不可用（{e}），回退 GitHub latest");
        }
    }
    let rel = latest_release(client).await?;
    let asset = rel
        .assets
        .iter()
        .find(|a| a.name.starts_with("authlib-injector-") && a.name.ends_with(".jar"))
        .ok_or_else(|| Error::Other("release 资产中未找到 authlib-injector jar".into()))?;

    let url = asset.browser_download_url.clone();
    download_from_url(client, &url).await?;
    serde_json::to_writer_pretty(
        std::fs::File::create(injector_meta())?,
        &InjectorMeta {
            version: rel.tag_name.clone(),
            build_time: None,
        },
    )?;
    Ok(rel.tag_name)
}

/// 按 URL 下载 jar 并原子落位（镜像候选链 + .qz-part 改名）。
async fn download_from_url(client: &reqwest::Client, url: &str) -> Result<()> {
    let mut resp = crate::mirror::get_stream(client, url).await?;
    let mut data: Vec<u8> = Vec::new();
    while let Some(chunk) = crate::mirror::next_chunk(&mut resp).await? {
        data.extend_from_slice(&chunk);
    }
    if data.is_empty() {
        return Err(Error::Other(format!("下载内容为空：{url}")));
    }
    let dir = injector_jar().parent().unwrap().to_path_buf();
    std::fs::create_dir_all(&dir)?;
    let part = dir.join("authlib-injector.jar.qz-part");
    std::fs::write(&part, &data)?;
    std::fs::rename(&part, injector_jar())?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Yggdrasil authenticate
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct YggProfile {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Deserialize)]
pub struct YggAuthResp {
    #[serde(default, rename = "accessToken", alias = "access_token")]
    pub access_token: String,
    #[serde(default, rename = "clientToken", alias = "client_token")]
    pub client_token: String,
    #[serde(default, rename = "availableProfiles", alias = "available_profiles")]
    pub available_profiles: Vec<YggProfile>,
    #[serde(default, rename = "selectedProfile", alias = "selected_profile")]
    pub selected_profile: Option<YggProfile>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default, rename = "errorMessage", alias = "error_message")]
    pub error_message: Option<String>,
}

/// 规范化服务器地址（去尾部斜杠；必须 http/https）。
pub fn normalize_server(url: &str) -> Result<String> {
    let u = url.trim().trim_end_matches('/');
    if !u.starts_with("http://") && !u.starts_with("https://") {
        return Err(Error::Other(format!(
            "认证服务器地址需以 http(s):// 开头：{url}"
        )));
    }
    Ok(u.to_string())
}

/// Yggdrasil 密码登录 -> 账号（写入 accounts.json 并选中）。
///
/// `prefer_profile`：角色名偏好 —— 账号在认证服务器上有多个角色档案时
/// 按名匹配（大小写不敏感）；不匹配/未指定时沿用：单档案自动选，多档案
/// 报错列出可选名（v0.2.38 起 UI 表单带「角色名」可选项，多角色账号不再
/// 无解）。
pub async fn login(
    client: &reqwest::Client,
    server_url: &str,
    username: &str,
    password: &str,
    prefer_profile: Option<&str>,
) -> Result<Account> {
    let server = normalize_server(server_url)?;
    let client_token = client_token();
    // v0.2.44 根因修复（用户实机：LittleSkin 报「agent.name: name must be
    // equal to Minecraft」）：Yggdrasil 协议严格校验 agent.name == "Minecraft"
    //（authlib-injector yggdrasil-server 验证器同名约束），此前写的
    // "MinecraftClient" 是 Microsoft/微软分支的习惯值，在 authlib 服务器
    // 一律 400。两处请求体（login / available_profiles）同步修正。
    let body = serde_json::json!({
        "agent": { "name": "Minecraft", "version": 1 },
        "username": username.trim(),
        "password": password,
        "clientToken": client_token,
    });
    let url = format!("{server}/authserver/authenticate");
    let resp = client.post(&url).json(&body).send().await?;
    let status = resp.status();
    let text = resp.text().await?;
    let parsed: YggAuthResp = serde_json::from_str(&text).map_err(|e| {
        Error::Other(format!(
            "认证服务器响应异常（HTTP {status}）：{e}；{:.200}",
            text
        ))
    })?;
    if !status.is_success() {
        let msg = parsed
            .error_message
            .unwrap_or_else(|| parsed.error.unwrap_or_else(|| status.to_string()));
        return Err(Error::Other(format!("登录失败：{msg}")));
    }
    if parsed.access_token.is_empty() {
        return Err(Error::Other("登录失败：服务器未返回 accessToken".into()));
    }

    let needs_profile_bind = parsed.selected_profile.is_none();
    let profile = if let Some(pref) = prefer_profile.map(str::trim).filter(|s| !s.is_empty()) {
        // 角色名优先：按名匹配（大小写不敏感），匹配不到直接报错列出可选。
        parsed
            .available_profiles
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(pref))
            .cloned()
            .ok_or_else(|| {
                let names: Vec<String> = parsed
                    .available_profiles
                    .iter()
                    .map(|p| p.name.clone())
                    .collect();
                Error::Other(format!(
                    "认证服务器上没有角色「{pref}」，可选：{}",
                    names.join("、")
                ))
            })?
    } else if let Some(p) = parsed.selected_profile {
        p
    } else if parsed.available_profiles.len() == 1 {
        parsed.available_profiles[0].clone()
    } else if parsed.available_profiles.is_empty() {
        return Err(Error::Other("该账号在认证服务器上没有可用角色档案".into()));
    } else {
        let names: Vec<String> = parsed
            .available_profiles
            .iter()
            .map(|p| p.name.clone())
            .collect();
        return Err(Error::Other(format!(
            "账号有多个角色档案，请填写角色名后重试：{}",
            names.join("、")
        )));
    };

    // 多角色账号 authenticate 返回的 accessToken 未绑定角色（selectedProfile=null），
    // 须立即通过 /authserver/refresh 携带 selectedProfile 绑定，否则启动刷新和进服都会报
    // "The access token has no profile assigned, please select a profile."。
    let access_token = if needs_profile_bind {
        refresh_with_profile(
            client,
            &server,
            &parsed.access_token,
            &client_token,
            Some((&profile.id, &profile.name)),
        )
        .await
        .unwrap_or(parsed.access_token)
    } else {
        parsed.access_token
    };

    Ok(Account {
        kind: AccountKind::Authlib,
        username: profile.name,
        uuid: super::microsoft::dashed_uuid(&profile.id),
        access_token,
        // v0.2.56：clientToken 落盘（refresh_token 字段复用）—— yggdrasil
        // /authserver/refresh 要求 clientToken 与登录时一致；旧版本不存
        // → 令牌过期后无法自动刷新（littleskin 令牌有效期 72h，过期即
        // 游戏内 InvalidCredentialsException，第三方账号无皮肤/进不了
        // 正版服 —— 用户实机 launch-1796446345 实锤）。
        refresh_token: Some(client_token),
        user_type: Some("msa".into()),
        authlib_server: Some(server),
        skin: None,
        cape_path: None,
    })
}

/// v0.2.43：外置登录两步式第一步 —— 取账号在认证服务器上的角色列表
/// （availableProfiles），供 UI 出角色选择器后再调 login(prefer_profile)。
/// 响应/错误处理与 login 同构；不落盘、不建账号。
pub async fn available_profiles(
    client: &reqwest::Client,
    server_url: &str,
    username: &str,
    password: &str,
) -> Result<Vec<YggProfile>> {
    let server = normalize_server(server_url)?;
    // v0.2.44：agent.name 同步修正为 "Minecraft"（见 login 内注释）。
    let body = serde_json::json!({
        "agent": { "name": "Minecraft", "version": 1 },
        "username": username.trim(),
        "password": password,
        "clientToken": client_token(),
    });
    let url = format!("{server}/authserver/authenticate");
    let resp = client.post(&url).json(&body).send().await?;
    let status = resp.status();
    let text = resp.text().await?;
    let parsed: YggAuthResp = serde_json::from_str(&text).map_err(|e| {
        Error::Other(format!(
            "认证服务器响应异常（HTTP {status}）：{e}；{:.200}",
            text
        ))
    })?;
    if !status.is_success() {
        let msg = parsed
            .error_message
            .unwrap_or_else(|| parsed.error.unwrap_or_else(|| status.to_string()));
        return Err(Error::Other(format!("登录失败：{msg}")));
    }
    Ok(parsed.available_profiles)
}

/// clientToken：无需强随机，一次安装稳定即可（服务器用于识别客户端）。
fn client_token() -> String {
    use md5::{Digest, Md5};
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut h = Md5::new();
    h.update(format!("quartz-{nanos}"));
    hex::encode(h.finalize())
}

// ---------------------------------------------------------------------------
// Token 刷新 + 公开 profile 纹理（v0.2.56，第三方账号皮肤链路）
// ---------------------------------------------------------------------------

/// 极小 base64 解码器（标准字母表；textures 元数据唯一解码点，
/// quartz-core 不引 base64 依赖 —— 与 skin.rs 的 b64 编码器互为镜像）。
fn b64_decode(s: &str) -> Result<Vec<u8>> {
    const TBL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in s.bytes() {
        // 跳过 padding 与空白（多行 base64 载荷）
        if c == b'=' || c == b'\n' || c == b'\r' || c == b' ' || c == b'\t' {
            continue;
        }
        let v =
            TBL.iter().position(|&t| t == c).ok_or_else(|| {
                Error::Other(format!("textures 元数据 base64 含非法字符 {c:#04x}"))
            })? as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Ok(out)
}

/// 标准 base64 编码器（用于 authlib-injector prefetched 元数据编码，与 b64_decode 互为镜像）。
pub fn b64_encode(bytes: &[u8]) -> String {
    const TBL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TBL[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TBL[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TBL[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TBL[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// 预取 Yggdrasil 认证服务器根元数据并编码为 base64（供 `-Dauthlibinjector.yggdrasil.prefetched=...` 使用）。
/// 避免移动端 JVM 启动期 authlib-injector 同步阻塞请求认证站超时或 TLS 失败；失败返回 None（回退实时拉取）。
pub async fn prefetch_metadata_b64(client: &reqwest::Client, server_url: &str) -> Option<String> {
    let server = normalize_server(server_url).ok()?;
    let resp = client
        .get(&server)
        .timeout(std::time::Duration::from_secs(8))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let body = resp.bytes().await.ok()?;
    if body.is_empty() {
        return None;
    }
    // 确认返回的是合法 JSON 元数据再透传，避免把网关 HTML 错误页当 prefetched 塞给 agent。
    let _: serde_json::Value = serde_json::from_slice(&body).ok()?;
    Some(b64_encode(&body))
}

/// Yggdrasil refresh（yggdrasil spec /authserver/refresh）：旧 accessToken 作废、
/// 发新 accessToken。clientToken 必须与登录一致（v0.2.56 起存 refresh_token
/// 字段；对仍有效的令牌调用同样合法 = 启动前无条件轮换的标准用法）。
pub async fn refresh(
    client: &reqwest::Client,
    server_url: &str,
    access_token: &str,
    client_token: &str,
) -> Result<String> {
    refresh_with_profile(client, server_url, access_token, client_token, None).await
}

/// Yggdrasil refresh（支持未绑定角色的令牌自动附带 selectedProfile 重试）。
pub async fn refresh_with_profile(
    client: &reqwest::Client,
    server_url: &str,
    access_token: &str,
    client_token: &str,
    selected_profile: Option<(&str, &str)>,
) -> Result<String> {
    let server = normalize_server(server_url)?;
    let url = format!("{server}/authserver/refresh");

    async fn send_refresh(
        client: &reqwest::Client,
        url: &str,
        body: &serde_json::Value,
    ) -> Result<std::result::Result<String, String>> {
        let resp = client.post(url).json(body).send().await?;
        let status = resp.status();
        let text = resp.text().await?;
        let parsed: YggAuthResp = serde_json::from_str(&text).map_err(|e| {
            Error::Other(format!(
                "认证服务器响应异常（HTTP {status}）：{e}；{:.120}",
                text
            ))
        })?;
        if !status.is_success() {
            let msg = parsed
                .error_message
                .unwrap_or_else(|| parsed.error.unwrap_or_else(|| status.to_string()));
            return Ok(Err(msg));
        }
        if parsed.access_token.is_empty() {
            return Err(Error::Other(
                "令牌刷新失败：服务器未返回新 accessToken".into(),
            ));
        }
        Ok(Ok(parsed.access_token))
    }

    let body = serde_json::json!({
        "accessToken": access_token,
        "clientToken": client_token,
    });
    match send_refresh(client, &url, &body).await? {
        Ok(token) => Ok(token),
        Err(msg) => {
            let needs_profile = msg.contains("未绑定角色")
                || msg.to_ascii_lowercase().contains("no profile")
                || msg.to_ascii_lowercase().contains("select a profile");
            if needs_profile {
                if let Some((pid, pname)) = selected_profile {
                    let nd = pid.replace('-', "");
                    let body_with_profile = serde_json::json!({
                        "accessToken": access_token,
                        "clientToken": client_token,
                        "selectedProfile": {
                            "id": nd,
                            "name": pname,
                        },
                    });
                    return match send_refresh(client, &url, &body_with_profile).await? {
                        Ok(token) => Ok(token),
                        Err(msg2) => Err(Error::Other(format!("令牌刷新失败：{msg2}"))),
                    };
                }
            }
            Err(Error::Other(format!("令牌刷新失败：{msg}")))
        }
    }
}

/// 启动前令牌轮换：有 clientToken → 无条件 refresh 换新令牌（返回更新后的
/// 账号，调用方负责 add_account 落盘）；旧版登录账号（无 clientToken）→
/// 报可操作错误（提示重登）。绝不静默 —— 游戏内皮肤/联机都依赖有效令牌。
pub async fn ensure_fresh_token(client: &reqwest::Client, account: &Account) -> Result<Account> {
    let server = account
        .authlib_server
        .as_deref()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| Error::Other("外置账号缺少认证服务器地址".into()))?;
    let Some(ct) = account
        .refresh_token
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return Err(Error::Other(
            "该账号为旧版本登录（未存 clientToken），无法自动刷新 —— 请在账户页重新登录（重登后游戏内皮肤即恢复）".into(),
        ));
    };
    let new_token = refresh_with_profile(client, server, &account.access_token, ct, Some((&account.uuid, &account.username))).await?;
    let mut out = account.clone();
    out.access_token = new_token;
    Ok(out)
}

/// 公开 profile 纹理（`?unsigned=true`，无需令牌 —— v0.2.55 前端通道用
/// unsigned=false 被服务器 401 拒绝，即「第三方账号没皮肤」预览侧根因）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileTextures {
    pub skin_url: Option<String>,
    /// "slim"（Alex 3px 臂）/ "classic"（Steve 4px 臂）；无 SKIN 条目时 None。
    pub model: Option<String>,
    pub cape_url: Option<String>,
}

/// 拉取账号在认证服务器上的公开纹理。无纹理/账号不存在 → Ok(None)；
/// 服务器异常 → Err（调用方决定降级，绝不阻塞启动）。
pub async fn fetch_profile_textures(
    client: &reqwest::Client,
    server_url: &str,
    uuid: &str,
) -> Result<Option<ProfileTextures>> {
    use reqwest::StatusCode;
    let server = normalize_server(server_url)?;
    let nd = uuid.replace('-', "");
    let url = format!("{server}/sessionserver/session/minecraft/profile/{nd}?unsigned=true");
    let resp = client.get(&url).send().await?;
    let status = resp.status();
    if matches!(status, StatusCode::NOT_FOUND | StatusCode::NO_CONTENT) {
        return Ok(None); // 该账号无公开纹理（皮肤站未上传）
    }
    let text = resp.text().await?;
    if !status.is_success() {
        return Err(Error::Other(format!(
            "profile 纹理拉取失败（HTTP {status}）：{:.120}",
            text
        )));
    }
    #[derive(Deserialize)]
    struct Prop {
        name: String,
        value: String,
    }
    #[derive(Deserialize)]
    struct Prof {
        #[serde(default)]
        properties: Vec<Prop>,
    }
    let prof: Prof = serde_json::from_str(&text)
        .map_err(|e| Error::Other(format!("profile 响应解析失败：{e}；{:.120}", text)))?;
    let Some(value) = prof
        .properties
        .iter()
        .find(|p| p.name == "textures")
        .map(|p| p.value.clone())
    else {
        return Ok(None);
    };
    let raw = b64_decode(&value)?;
    let tex: serde_json::Value = serde_json::from_slice(&raw)
        .map_err(|e| Error::Other(format!("textures JSON 解析失败：{e}")))?;
    let skin_url = tex["textures"]["SKIN"]["url"].as_str().map(String::from);
    let model = tex["textures"]["SKIN"]["metadata"]["model"]
        .as_str()
        .map(|m| if m == "slim" { "slim" } else { "classic" }.to_string());
    let cape_url = tex["textures"]["CAPE"]["url"].as_str().map(String::from);
    if skin_url.is_none() && cape_url.is_none() {
        return Ok(None);
    }
    Ok(Some(ProfileTextures {
        skin_url,
        model,
        cape_url,
    }))
}

/// 按 URL 拉原始字节（镜像候选链，与 agent jar 下载同通道）。
async fn download_bytes(client: &reqwest::Client, url: &str) -> Result<Vec<u8>> {
    let mut resp = crate::mirror::get_stream(client, url).await?;
    let mut data = Vec::new();
    while let Some(chunk) = crate::mirror::next_chunk(&mut resp).await? {
        data.extend_from_slice(&chunk);
    }
    if data.is_empty() {
        return Err(Error::Other(format!("下载内容为空：{url}")));
    }
    Ok(data)
}

/// 第三方账号皮肤同步（尽力而为，任何一步失败 → None，不阻塞启动）：
/// ① 公开 profile 纹理 → ② 皮肤/披风 PNG 经 skin::save_skin/save_cape 落盘
/// → ③ 写回 Account.skin / cape_path（模型一并修正 —— 此前登录通道不带
/// 模型信息，预览与账号卡默认 Steve/4px 臂）。游戏内皮肤仍走
/// authlib-injector 原服务器通道（skin::ensure_server 对 Authlib 账号
/// 透明）；本地 PNG 服务启动器侧预览/展示，并为离线场景兜底。
pub async fn sync_account_skin(client: &reqwest::Client, account: &Account) -> Option<Account> {
    let server = account.authlib_server.as_deref()?.to_string();
    let tex = fetch_profile_textures(client, &server, &account.uuid)
        .await
        .ok()??;
    let mut out = account.clone();
    if let Some(skin_url) = tex.skin_url {
        if let Ok(bytes) = download_bytes(client, &skin_url).await {
            if let Ok(path) = crate::skin::save_skin(&account.uuid, &bytes) {
                out.skin = Some(SkinSpec {
                    path,
                    model: tex.model.clone().unwrap_or_else(|| "classic".into()),
                });
            }
        }
    }
    if let Some(cape_url) = tex.cape_url {
        if let Ok(bytes) = download_bytes(client, &cape_url).await {
            if crate::skin::save_cape(&account.uuid, &bytes).is_ok() {
                out.cape_path = Some(
                    crate::skin::cape_file(&account.uuid)
                        .to_string_lossy()
                        .into_owned(),
                );
            }
        }
    }
    (out.skin.is_some() || out.cape_path.is_some()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_release_json() {
        let json = r#"{
            "tagName": "v1.2.5",
            "assets": [
                { "name": "authlib-injector-1.2.5.jar",
                  "browserDownloadUrl": "https://github.com/yggdrasil/authlib-injector/releases/download/v1.2.5/authlib-injector-1.2.5.jar" }
            ]
        }"#;
        let rel: InjectorRelease = serde_json::from_str(json).unwrap();
        assert_eq!(rel.tag_name, "v1.2.5");
        assert!(rel.assets[0].name.starts_with("authlib-injector-"));
    }

    #[test]
    fn parses_ygg_auth_resp_snake_and_camel() {
        // 部分服务器用 availableProfiles（驼峰），实现按驼峰为主、蛇形别名兼容。
        let camel = r#"{
            "accessToken": "tok",
            "clientToken": "ct",
            "availableProfiles": [{ "id": "854c63d102bc4d4c9c0cafa0e141ac6d", "name": "Steve" }],
            "selectedProfile": { "id": "854c63d102bc4d4c9c0cafa0e141ac6d", "name": "Steve" }
        }"#;
        let r: YggAuthResp = serde_json::from_str(camel).unwrap();
        assert_eq!(r.access_token, "tok");
        assert_eq!(r.selected_profile.as_ref().unwrap().name, "Steve");
    }

    #[test]
    fn normalize_server_rejects_bad() {
        assert!(normalize_server("example.com").is_err());
        assert_eq!(
            normalize_server("https://littleskin.cn/api/yggdrasil/").unwrap(),
            "https://littleskin.cn/api/yggdrasil"
        );
    }
}
