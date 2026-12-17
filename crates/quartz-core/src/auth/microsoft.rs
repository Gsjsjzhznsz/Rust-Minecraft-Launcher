//! 微软账号登录链路：设备码授权 -> MSA 令牌 -> Xbox Live -> XSTS ->
//! Minecraft Services 会话 -> 档案。
//!
//! 默认使用微软官方 Live 设备码公开客户端（免配置一键登录，无需用户自建 Azure 应用）；
//! 也支持在设置页填写自定义 Azure Public Client ID 或构建期注入 `QUARTZ_AZURE_CLIENT_ID`。

use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};

pub const DEVICE_CODE_URL: &str =
    "https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode";
pub const TOKEN_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/token";

pub const LIVE_DEVICE_CODE_URL: &str = "https://login.live.com/oauth20_connect.srf";
pub const LIVE_TOKEN_URL: &str = "https://login.live.com/oauth20_token.srf";
pub const LIVE_SCOPE: &str = "service::user.auth.xboxlive.com::MBI_SSL";

pub const XBL_USER_AUTH_URL: &str = "https://user.auth.xboxlive.com/user/authenticate";
pub const XSTS_AUTH_URL: &str = "https://xsts.auth.xboxlive.com/xsts/authorize";
pub const MC_LOGIN_URL: &str = "https://api.minecraftservices.com/authentication/login_with_xbox";
pub const MC_PROFILE_URL: &str = "https://api.minecraftservices.com/minecraft/profile";

/// 微软官方 Live 设备码公开客户端 ID（Minecraft Nintendo Switch 公开端，免 Azure 配置）。
pub const LIVE_DEFAULT_CLIENT_ID: &str = "00000000441cc96b";

/// 默认客户端 ID：优先构建期注入的 `QUARTZ_AZURE_CLIENT_ID`，否则回落官方 Live 设备码客户端。
pub const DEFAULT_CLIENT_ID: &str = match option_env!("QUARTZ_AZURE_CLIENT_ID") {
    Some(id) if !id.is_empty() => id,
    _ => LIVE_DEFAULT_CLIENT_ID,
};

/// 解析实际使用的 client_id（用户自定义 > 构建期注入 > 内置 Live 默认）。
pub fn resolve_client_id(custom: Option<&str>) -> String {
    if let Some(id) = custom.map(str::trim).filter(|s| !s.is_empty()) {
        return id.to_string();
    }
    DEFAULT_CLIENT_ID.to_string()
}

/// 是否走微软 Live 设备码端点（`login.live.com/oauth20_connect.srf`）。
pub fn is_live_client_id(client_id: &str) -> bool {
    let trimmed = client_id.trim();
    trimmed.is_empty() || trimmed.eq_ignore_ascii_case(LIVE_DEFAULT_CLIENT_ID)
}

/// 构造 XBL `RpsTicket`：Live MBI_SSL 令牌直传，Azure AD v2.0 令牌需加 `d=` 前缀。
pub fn xbl_rps_ticket(msa_access_token: &str, client_id: &str) -> String {
    if is_live_client_id(client_id) {
        msa_access_token.to_string()
    } else {
        format!("d={msa_access_token}")
    }
}

// ---------------------------------------------------------------------------
// 设备码授权
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceCodeResp {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    #[serde(default = "default_interval")]
    pub interval: u64,
    #[serde(default)]
    pub expires_in: u64,
    #[serde(default)]
    pub message: Option<String>,
}

fn default_interval() -> u64 {
    5
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MsaTokenResp {
    #[serde(default)]
    pub token_type: String,
    #[serde(default)]
    pub expires_in: u64,
    #[serde(default)]
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub error_description: Option<String>,
}

pub enum TokenOutcome {
    Success(MsaTokenResp),
    /// 尚未授权，按 interval 重试。
    Pending {
        interval: u64,
    },
    /// 明确失败（authorization_expired / authorization_denied 等）。
    Failed {
        error: String,
    },
}

pub async fn device_code_request(
    client: &reqwest::Client,
    client_id: &str,
) -> Result<DeviceCodeResp> {
    let effective_id = if client_id.trim().is_empty() {
        DEFAULT_CLIENT_ID
    } else {
        client_id.trim()
    };
    let resp = if is_live_client_id(effective_id) {
        client
            .post(LIVE_DEVICE_CODE_URL)
            .form(&[
                ("client_id", effective_id),
                ("scope", LIVE_SCOPE),
                ("response_type", "device_code"),
            ])
            .send()
            .await?
    } else {
        client
            .post(DEVICE_CODE_URL)
            .form(&[
                ("client_id", effective_id),
                ("scope", "XboxLive.signin offline_access"),
            ])
            .send()
            .await?
    };
    let status = resp.status();
    let raw = resp.text().await?;
    if !status.is_success() {
        if let Ok(err_body) = serde_json::from_str::<MsaTokenResp>(&raw) {
            let code = err_body.error.unwrap_or_else(|| status.to_string());
            let detail = err_body
                .error_description
                .map(|d| format!("（{d}）"))
                .unwrap_or_default();
            return Err(Error::Other(format!("{code}{detail}")));
        }
        return Err(Error::Other(format!("HTTP {status}: {raw}")));
    }
    let parsed: DeviceCodeResp = serde_json::from_str(&raw)?;
    Ok(parsed)
}

pub async fn poll_token(
    client: &reqwest::Client,
    client_id: &str,
    device_code: &str,
) -> Result<TokenOutcome> {
    let effective_id = if client_id.trim().is_empty() {
        DEFAULT_CLIENT_ID
    } else {
        client_id.trim()
    };
    let token_url = if is_live_client_id(effective_id) {
        LIVE_TOKEN_URL
    } else {
        TOKEN_URL
    };
    let resp = client
        .post(token_url)
        .form(&[
            ("client_id", effective_id),
            ("device_code", device_code),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ])
        .send()
        .await?;

    let status = resp.status();
    let raw = resp.text().await?;
    let body: MsaTokenResp = serde_json::from_str(&raw).map_err(|e| {
        Error::Other(format!("令牌响应解析失败（HTTP {status}）：{e}"))
    })?;

    if status.is_success() && !body.access_token.is_empty() {
        return Ok(TokenOutcome::Success(body));
    }
    let err = body.error.clone().unwrap_or_else(|| status.to_string());
    if err == "authorization_pending" {
        return Ok(TokenOutcome::Pending {
            interval: default_interval(),
        });
    }
    if err == "slow_down" {
        return Ok(TokenOutcome::Pending {
            interval: default_interval() + 5,
        });
    }
    let detail = body
        .error_description
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(|d| format!("{err}（{d}）"))
        .unwrap_or(err);
    Ok(TokenOutcome::Failed { error: detail })
}

// ---------------------------------------------------------------------------
// XBL / XSTS / Minecraft 会话
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct XboxAuthResp {
    #[serde(rename = "Token")]
    pub token: String,
    #[serde(rename = "DisplayClaims")]
    pub display_claims: DisplayClaims,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DisplayClaims {
    #[serde(rename = "xui", default)]
    pub xui: Vec<XuiClaim>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct XuiClaim {
    #[serde(rename = "uhs")]
    pub uhs: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McLoginResp {
    #[serde(default)]
    pub access_token: String,
    #[serde(default)]
    pub expires_in: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McProfile {
    pub id: String,
    pub name: String,
}

/// XBL 用户令牌（按 client_id 自动区分 Live 直传与 Azure AD `d=` 前缀）。
pub async fn xbl_user_token_for_client(
    client: &reqwest::Client,
    msa_access_token: &str,
    client_id: &str,
) -> Result<XboxAuthResp> {
    let body = serde_json::json!({
        "Properties": {
            "AuthMethod": "RPS",
            "SiteName": "user.auth.xboxlive.com",
            "RpsTicket": xbl_rps_ticket(msa_access_token, client_id)
        },
        "RelyingParty": "http://auth.xboxlive.com",
        "TokenType": "JWT"
    });
    post_json(client, XBL_USER_AUTH_URL, &body).await
}

/// XBL 用户令牌（RPS ticket 前缀 "d="，Azure AD 消费者账号）。
pub async fn xbl_user_token(
    client: &reqwest::Client,
    msa_access_token: &str,
) -> Result<XboxAuthResp> {
    let body = serde_json::json!({
        "Properties": {
            "AuthMethod": "RPS",
            "SiteName": "user.auth.xboxlive.com",
            "RpsTicket": format!("d={msa_access_token}")
        },
        "RelyingParty": "http://auth.xboxlive.com",
        "TokenType": "JWT"
    });
    post_json(client, XBL_USER_AUTH_URL, &body).await
}

/// XSTS 令牌（依赖 XBL 用户令牌）。
pub async fn xsts_authorize(client: &reqwest::Client, xbl_token: &str) -> Result<XboxAuthResp> {
    let body = serde_json::json!({
        "Properties": {
            "UserTokens": [xbl_token],
            "SandboxId": "RETAIL"
        },
        "RelyingParty": "rp://api.minecraftservices.com/",
        "TokenType": "JWT"
    });
    post_json(client, XSTS_AUTH_URL, &body).await
}

/// 用 XBL3.0 令牌换 Minecraft 会话。
pub async fn mc_login(
    client: &reqwest::Client,
    uhs: &str,
    xsts_token: &str,
) -> Result<McLoginResp> {
    let body = serde_json::json!({
        "identityToken": format!("XBL3.0 x={uhs};{xsts_token}")
    });
    post_json(client, MC_LOGIN_URL, &body).await
}

pub async fn profile(client: &reqwest::Client, mc_access_token: &str) -> Result<McProfile> {
    let resp = client
        .get(MC_PROFILE_URL)
        .bearer_auth(mc_access_token)
        .send()
        .await?
        .error_for_status()?;
    Ok(resp.json::<McProfile>().await?)
}

async fn post_json<T: serde::de::DeserializeOwned>(
    client: &reqwest::Client,
    url: &str,
    body: &serde_json::Value,
) -> Result<T> {
    let resp = client
        .post(url)
        .header("Content-Type", "application/json")
        .header("Accept", "application/json")
        .json(body)
        .send()
        .await?;
    let resp = resp.error_for_status()?;
    Ok(resp.json::<T>().await?)
}

/// 完整设备码登录流程：返回可直接用于启动的账号。
pub async fn device_code_login(
    client: &reqwest::Client,
    client_id: &str,
    mut on_prompt: impl FnMut(&DeviceCodeResp) + Send,
) -> Result<crate::Account> {
    let effective_id = resolve_client_id(Some(client_id));
    let dc = device_code_request(client, &effective_id).await?;
    on_prompt(&dc);

    let msa = loop {
        match poll_token(client, &effective_id, &dc.device_code).await? {
            TokenOutcome::Success(m) => break m,
            TokenOutcome::Pending { interval } => {
                tokio::time::sleep(std::time::Duration::from_secs(interval)).await;
            }
            TokenOutcome::Failed { error } => {
                return Err(Error::Other(format!("MSA 授权失败: {error}")));
            }
        }
    };

    let xbl = xbl_user_token_for_client(client, &msa.access_token, &effective_id).await?;
    let xsts = xsts_authorize(client, &xbl.token).await?;
    let uhs = xsts
        .display_claims
        .xui
        .first()
        .map(|c| c.uhs.clone())
        .ok_or_else(|| Error::Other("XSTS 响应缺少 uhs".into()))?;
    let mc = mc_login(client, &uhs, &xsts.token).await?;
    let prof = profile(client, &mc.access_token).await?;

    Ok(crate::Account {
        kind: crate::auth::AccountKind::Microsoft,
        username: prof.name,
        // Mojang 返回不带连字符的 UUID，补齐标准格式。
        uuid: dashed_uuid(&prof.id),
        access_token: mc.access_token,
        refresh_token: msa.refresh_token.clone(),
        user_type: Some("msa".to_string()),
        authlib_server: None,
        skin: None,
        cape_path: None,
    })
}

/// "aa11bb22..." -> "aaaaaaaa-bbbb-..."（8-4-4-4-12）。
pub fn dashed_uuid(no_dash: &str) -> String {
    let s: String = no_dash.chars().filter(|c| *c != '-').collect();
    if s.len() != 32 {
        return s;
    }
    format!(
        "{}-{}-{}-{}-{}",
        &s[0..8],
        &s[8..12],
        &s[12..16],
        &s[16..20],
        &s[20..32]
    )
}


/// 从 Minecraft access_token JWT 的 payload 中提取 `xuid`（无需额外网络请求）。
/// 兼容已落盘的历史微软账号，非 JWT 或无 `xuid` 字段时返回 `None`。
pub fn extract_xuid_from_jwt(access_token: &str) -> Option<String> {
    let payload_b64 = access_token.split('.').nth(1)?;
    let bytes = decode_base64url(payload_b64)?;
    let val: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    match val.get("xuid") {
        Some(serde_json::Value::String(s)) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Some(serde_json::Value::Number(n)) => Some(n.to_string()),
        _ => None,
    }
}

fn decode_base64url(input: &str) -> Option<Vec<u8>> {
    let mut buf = Vec::with_capacity(input.len() * 3 / 4);
    let mut acc: u32 = 0;
    let mut bits: u8 = 0;
    for b in input.bytes() {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            b'=' | b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(val);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            buf.push(((acc >> bits) & 0xff) as u8);
        }
    }
    Some(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_default_live_client_and_rps_ticket() {
        assert_eq!(resolve_client_id(None), DEFAULT_CLIENT_ID);
        assert_eq!(resolve_client_id(Some("   ")), DEFAULT_CLIENT_ID);
        assert!(is_live_client_id(LIVE_DEFAULT_CLIENT_ID));
        assert_eq!(
            xbl_rps_ticket("tok_live", LIVE_DEFAULT_CLIENT_ID),
            "tok_live"
        );

        let custom = "12345678-1234-1234-1234-1234567890ab";
        assert_eq!(resolve_client_id(Some(custom)), custom);
        assert!(!is_live_client_id(custom));
        assert_eq!(xbl_rps_ticket("tok_aad", custom), "d=tok_aad");
    }

    #[test]
    fn parses_device_code_resp() {
        let json = r#"{
            "device_code": "DAQABAAEAAADSwE",
            "user_code": "ABCD1234E",
            "verification_uri": "https://www.microsoft.com/link",
            "expires_in": 900,
            "interval": 5,
            "message": "To sign in, use a web browser to open the page ..."
        }"#;
        let dc: DeviceCodeResp = serde_json::from_str(json).unwrap();
        assert_eq!(dc.interval, 5);
        assert_eq!(dc.verification_uri, "https://www.microsoft.com/link");
    }

    #[test]
    fn parses_pending_error_without_token_fields() {
        let j = r#"{
            "error": "authorization_pending",
            "error_description": "AADSTS70016: OAuth 2.0 device flow error. Authorization is pending."
        }"#;
        let resp: MsaTokenResp = serde_json::from_str(j).unwrap();
        assert_eq!(resp.error.as_deref(), Some("authorization_pending"));
        assert!(resp.access_token.is_empty());
    }

    #[test]
    fn parses_xbox_resp() {
        let json = r#"{
            "IssueInstant": "2020-12-07T19:52:08.4464055Z",
            "NotAfter": "2020-12-21T19:52:08.4464055Z",
            "Token": "eyJhbGciOiJIUzI1NiIs",
            "DisplayClaims": { "xui": [ { "uhs": "1234567890" } ] }
        }"#;
        let resp: XboxAuthResp = serde_json::from_str(json).unwrap();
        assert_eq!(resp.token, "eyJhbGciOiJIUzI1NiIs");
        assert_eq!(resp.display_claims.xui[0].uhs, "1234567890");
    }

    #[test]
    fn dashed_uuid_formatting() {
        assert_eq!(
            dashed_uuid("854c63d102bc4d4c9c0cafa0e141ac6d"),
            "854c63d1-02bc-4d4c-9c0c-afa0e141ac6d"
        );
    }

    #[test]
    fn parses_mc_profile() {
        let json = r#"{ "id": "854c63d102bc4d4c9c0cafa0e141ac6d", "name": "Steve" }"#;
        let p: McProfile = serde_json::from_str(json).unwrap();
        assert_eq!(p.name, "Steve");
    }

    #[test]
    fn extracts_xuid_from_mc_jwt_payload() {
        // payload: {"xuid":"2535412345678901","sub":"abc"}
        let payload = "eyJ4dWlkIjoiMjUzNTQxMjM0NTY3ODkwMSIsInN1YiI6ImFiYyJ9";
        let jwt = format!("eyJhbGciOiJSUzI1NiJ9.{payload}.sig");
        assert_eq!(
            extract_xuid_from_jwt(&jwt).as_deref(),
            Some("2535412345678901")
        );
        assert_eq!(extract_xuid_from_jwt("0"), None);
        assert_eq!(extract_xuid_from_jwt("not.valid_json.sig"), None);
    }
}
