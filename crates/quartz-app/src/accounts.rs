//! 账号、微软正版设备码登录、外置登录（Yggdrasil / authlib-injector）与皮肤/披风统一后端服务。

use crate::events::EventSink;
use base64::Engine as _;
use quartz_core::auth::{self, Account, AccountKind, SkinSpec};
use quartz_core::skin;
use serde_json::{json, Value};

/// 对外暴露的安全账号视图（剥离 accessToken / refreshToken，防止令牌泄漏到前端或日志）。
pub fn safe_account(a: &Account, selected: Option<&str>) -> Value {
    let kind = match a.kind {
        AccountKind::Microsoft => "microsoft",
        AccountKind::Offline => "offline",
        AccountKind::Authlib => "authlib",
    };
    json!({
        "kind": kind,
        "username": a.username,
        "uuid": a.uuid,
        "selected": selected == Some(a.uuid.as_str()),
        "authlibServer": a.authlib_server,
        "hasSkin": a.skin.is_some(),
        "skinModel": a.skin.as_ref().map(|s| s.model.as_str()),
        "hasCape": a.cape_path.is_some(),
    })
}

pub fn list() -> Result<Value, String> {
    let store = auth::load_store().map_err(|e| e.to_string())?;
    let selected = store.selected.as_deref();
    Ok(json!({
        "selected": store.selected,
        "accounts": store
            .accounts
            .iter()
            .map(|a| safe_account(a, selected))
            .collect::<Vec<_>>(),
    }))
}

pub fn active() -> Result<Value, String> {
    let acc = auth::active_account().map_err(|e| e.to_string())?;
    Ok(match acc {
        Some(a) => safe_account(&a, Some(a.uuid.as_str())),
        None => Value::Null,
    })
}

pub fn offline_login(name: &str) -> Result<Value, String> {
    let acc = auth::add_offline_account(name).map_err(|e| e.to_string())?;
    Ok(safe_account(&acc, Some(acc.uuid.as_str())))
}

pub fn select(uuid: &str) -> Result<Value, String> {
    let uuid = uuid.trim();
    if uuid.is_empty() {
        return Err("uuid 不能为空".into());
    }
    let mut store = auth::load_store().map_err(|e| e.to_string())?;
    if !store.accounts.iter().any(|a| a.uuid == uuid) {
        return Err(format!("账号不存在：{uuid}"));
    }
    store.selected = Some(uuid.to_string());
    auth::save_store(&store).map_err(|e| e.to_string())?;
    list()
}

pub fn remove(uuid: &str) -> Result<Value, String> {
    let uuid = uuid.trim();
    if uuid.is_empty() {
        return Err("uuid 不能为空".into());
    }
    let mut store = auth::load_store().map_err(|e| e.to_string())?;
    let before = store.accounts.len();
    store.accounts.retain(|a| a.uuid != uuid);
    if store.accounts.len() == before {
        return Err(format!("账号不存在：{uuid}"));
    }
    if store.selected.as_deref() == Some(uuid) {
        store.selected = store.accounts.first().map(|a| a.uuid.clone());
    }
    auth::save_store(&store).map_err(|e| e.to_string())?;
    skin::remove_skin(uuid);
    skin::remove_cape(uuid);
    list()
}

/// 微软正版设备码登录（跨平台通用）：
/// 拿到设备码后立刻通过 `EventSink` 推送 `auth://device_code` 供 UI 展示验证码与授权链接，
/// 轮询授权完成后自动落盘并设为当前选中账号。
pub async fn ms_login(client_id_override: Option<&str>, sink: &dyn EventSink) -> Result<Value, String> {
    let client_id = client_id_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .or_else(|| quartz_core::settings::load().azure_client_id)
        .unwrap_or_else(|| auth::microsoft::DEFAULT_CLIENT_ID.to_string());

    let client = quartz_core::meta::http_client();
    let acc = auth::microsoft::device_code_login(&client, &client_id, |dc| {
        sink.emit(
            "auth://device_code",
            json!({
                "userCode": dc.user_code,
                "verificationUri": dc.verification_uri,
                "expiresIn": dc.expires_in,
                "interval": dc.interval,
                "message": dc.message,
            }),
        );
    })
    .await
    .map_err(|e| e.to_string())?;

    let saved = auth::add_account(acc).map_err(|e| e.to_string())?;
    Ok(safe_account(&saved, Some(saved.uuid.as_str())))
}

pub fn authlib_status() -> Value {
    let ver = auth::authlib::installed_version();
    json!({
        "installed": ver.is_some(),
        "version": ver,
        "jarPath": auth::authlib::injector_jar().to_string_lossy(),
    })
}

pub async fn authlib_download() -> Result<Value, String> {
    let client = quartz_core::meta::http_client();
    let version = auth::authlib::download_injector(&client)
        .await
        .map_err(|e| e.to_string())?;
    Ok(json!({
        "installed": true,
        "version": version,
        "jarPath": auth::authlib::injector_jar().to_string_lossy(),
    }))
}

pub fn authlib_normalize(server_url: &str) -> Result<Value, String> {
    let normalized = auth::authlib::normalize_server(server_url).map_err(|e| e.to_string())?;
    Ok(json!({ "serverUrl": normalized }))
}

pub async fn authlib_profiles(
    server_url: &str,
    username: &str,
    password: &str,
) -> Result<Value, String> {
    let client = quartz_core::meta::http_client();
    let list = auth::authlib::available_profiles(&client, server_url, username, password)
        .await
        .map_err(|e| e.to_string())?;
    serde_json::to_value(list).map_err(|e| e.to_string())
}

pub async fn authlib_login(
    server_url: &str,
    username: &str,
    password: &str,
    prefer_profile: Option<&str>,
) -> Result<Value, String> {
    let client = quartz_core::meta::http_client();
    let mut acc = auth::authlib::login(&client, server_url, username, password, prefer_profile)
        .await
        .map_err(|e| e.to_string())?;
    if let Some(synced) = auth::authlib::sync_account_skin(&client, &acc).await {
        acc = synced;
    }
    let saved = auth::add_account(acc).map_err(|e| e.to_string())?;
    Ok(safe_account(&saved, Some(saved.uuid.as_str())))
}

pub async fn authlib_refresh(uuid: &str) -> Result<Value, String> {
    let store = auth::load_store().map_err(|e| e.to_string())?;
    let acc = store
        .accounts
        .iter()
        .find(|a| a.uuid == uuid)
        .cloned()
        .ok_or_else(|| format!("账号不存在：{uuid}"))?;
    if acc.kind != AccountKind::Authlib {
        return Err("仅外置登录账号支持 Yggdrasil 令牌刷新".into());
    }
    let client = quartz_core::meta::http_client();
    let refreshed = auth::authlib::ensure_fresh_token(&client, &acc)
        .await
        .map_err(|e| e.to_string())?;
    let saved = auth::add_account(refreshed).map_err(|e| e.to_string())?;
    Ok(safe_account(&saved, Some(saved.uuid.as_str())))
}

fn decode_base64_png(input: &str) -> Result<Vec<u8>, String> {
    let raw = input
        .trim()
        .strip_prefix("data:image/png;base64,")
        .unwrap_or(input.trim());
    base64::engine::general_purpose::STANDARD
        .decode(raw)
        .map_err(|e| format!("皮肤/披风 Base64 解码失败：{e}"))
}

pub fn skin_get(uuid: &str) -> Result<Value, String> {
    let store = auth::load_store().map_err(|e| e.to_string())?;
    let acc = store
        .accounts
        .iter()
        .find(|a| a.uuid == uuid)
        .ok_or_else(|| format!("账号不存在：{uuid}"))?;
    let skin_data_url = acc
        .skin
        .as_ref()
        .and_then(|s| std::fs::read(&s.path).ok())
        .map(|bytes| {
            format!(
                "data:image/png;base64,{}",
                base64::engine::general_purpose::STANDARD.encode(bytes)
            )
        });
    let cape_data_url = acc
        .cape_path
        .as_ref()
        .and_then(|p| std::fs::read(p).ok())
        .map(|bytes| {
            format!(
                "data:image/png;base64,{}",
                base64::engine::general_purpose::STANDARD.encode(bytes)
            )
        });
    Ok(json!({
        "uuid": acc.uuid,
        "hasSkin": skin_data_url.is_some(),
        "model": acc.skin.as_ref().map(|s| s.model.as_str()).unwrap_or("classic"),
        "skinDataUrl": skin_data_url,
        "hasCape": cape_data_url.is_some(),
        "capeDataUrl": cape_data_url,
    }))
}

pub fn skin_set(uuid: &str, png_base64: &str, model: &str) -> Result<Value, String> {
    let bytes = decode_base64_png(png_base64)?;
    let path = skin::save_skin(uuid, &bytes).map_err(|e| e.to_string())?;
    let model = if model.eq_ignore_ascii_case("slim") {
        "slim"
    } else {
        "classic"
    };
    let mut store = auth::load_store().map_err(|e| e.to_string())?;
    let acc = store
        .accounts
        .iter_mut()
        .find(|a| a.uuid == uuid)
        .ok_or_else(|| format!("账号不存在：{uuid}"))?;
    acc.skin = Some(SkinSpec {
        path,
        model: model.to_string(),
    });
    auth::save_store(&store).map_err(|e| e.to_string())?;
    skin_get(uuid)
}

pub fn skin_clear(uuid: &str) -> Result<Value, String> {
    skin::remove_skin(uuid);
    let mut store = auth::load_store().map_err(|e| e.to_string())?;
    let acc = store
        .accounts
        .iter_mut()
        .find(|a| a.uuid == uuid)
        .ok_or_else(|| format!("账号不存在：{uuid}"))?;
    acc.skin = None;
    auth::save_store(&store).map_err(|e| e.to_string())?;
    skin_get(uuid)
}

pub fn cape_set(uuid: &str, png_base64: &str) -> Result<Value, String> {
    let bytes = decode_base64_png(png_base64)?;
    let path = skin::save_cape(uuid, &bytes).map_err(|e| e.to_string())?;
    let mut store = auth::load_store().map_err(|e| e.to_string())?;
    let acc = store
        .accounts
        .iter_mut()
        .find(|a| a.uuid == uuid)
        .ok_or_else(|| format!("账号不存在：{uuid}"))?;
    acc.cape_path = Some(path.to_string_lossy().into_owned());
    auth::save_store(&store).map_err(|e| e.to_string())?;
    skin_get(uuid)
}

pub fn cape_clear(uuid: &str) -> Result<Value, String> {
    skin::remove_cape(uuid);
    let mut store = auth::load_store().map_err(|e| e.to_string())?;
    let acc = store
        .accounts
        .iter_mut()
        .find(|a| a.uuid == uuid)
        .ok_or_else(|| format!("账号不存在：{uuid}"))?;
    acc.cape_path = None;
    auth::save_store(&store).map_err(|e| e.to_string())?;
    skin_get(uuid)
}

pub fn skin_server_ensure() -> Result<Value, String> {
    let acc = auth::active_account()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "尚未选中账号".to_string())?;
    let url = skin::ensure_server(&acc).map_err(|e| e.to_string())?;
    Ok(json!({ "url": url }))
}

pub fn skin_server_stop() -> Value {
    skin::stop_server();
    json!({ "stopped": true })
}
