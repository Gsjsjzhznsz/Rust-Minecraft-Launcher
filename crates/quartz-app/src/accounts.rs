//! 账号与外置登录（authlib-injector）统一后端服务。

use quartz_core::auth::{self, Account, AccountKind};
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
    list()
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
