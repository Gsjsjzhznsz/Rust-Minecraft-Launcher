//! 账号体系：离线账号（含离线 UUID 算法）、微软账号（设备码 + XBL 链路）
//! 与 authlib-injector 外置登录（Yggdrasil 协议，对标 FCL）。
//!
//! 合规边界：
//! - 不缓存明文长期令牌到公共目录；生产实现应接入 OS keychain（iOS Keychain /
//!   Android Keystore / macOS Keychain）。
//! - `microsoft::DEFAULT_CLIENT_ID` 必须使用项目自己在 Azure 注册的
//!   Public Client ID，禁止硬编码第三方应用的 client_id。

pub mod authlib;
pub mod microsoft;

use crate::error::{Error, Result};
use crate::paths;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountKind {
    Microsoft,
    Offline,
    /// authlib-injector 外置登录（Yggdrasil 服务器）。
    Authlib,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub kind: AccountKind,
    pub username: String,
    /// 带连字符的标准 UUID 字符串。
    pub uuid: String,
    /// 会话令牌；离线账号固定为 "0"（与社区惯例一致）。
    pub access_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_type: Option<String>,
    /// authlib 账号：Yggdrasil 认证服务器地址（注入 -javaagent 时使用）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub authlib_server: Option<String>,
    /// v0.2.42 本地皮肤（账号皮肤功能）：PNG 落盘路径 + 模型（classic/slim）。
    /// 离线/微软账号经本地 Yggdrasil 皮肤服务（skin.rs）注入游戏。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skin: Option<SkinSpec>,
    /// v0.2.52 本地披风：PNG 落盘路径（`<uuid>-cape.png`，无模型概念）。
    /// 与皮肤同通道（skin.rs 的 CAPE textures 条目）注入游戏；serde default
    /// 兼容旧 accounts.json（无该字段的旧文件读入为 None）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cape_path: Option<String>,
}

/// v0.2.42 账号皮肤规格（文件路径 + 玩家模型）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinSpec {
    pub path: PathBuf,
    /// "classic"（Steve 4px 臂）或 "slim"（Alex 3px 臂）。
    pub model: String,
}

/// Java `UUID.nameUUIDFromBytes` 的等价实现：MD5 -> RFC4122 v3。
/// Minecraft 离线 UUID = nameUUIDFromBytes("OfflinePlayer:<name>")。
pub fn offline_uuid(name: &str) -> String {
    use md5::{Digest, Md5};
    let mut hasher = Md5::new();
    hasher.update(format!("OfflinePlayer:{name}").as_bytes());
    let digest = hasher.finalize();
    let mut b: [u8; 16] = digest.into();
    // version 3
    b[6] = (b[6] & 0x0f) | 0x30;
    // variant IETF (10xx)
    b[8] = (b[8] & 0x3f) | 0x80;
    format_uuid(&b)
}

fn format_uuid(b: &[u8; 16]) -> String {
    let h = hex::encode(b);
    format!(
        "{}-{}-{}-{}-{}",
        &h[0..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..32]
    )
}

pub fn offline_account(name: &str) -> Account {
    Account {
        kind: AccountKind::Offline,
        username: name.to_string(),
        uuid: offline_uuid(name),
        access_token: "0".to_string(),
        refresh_token: None,
        user_type: Some("legacy".to_string()),
        authlib_server: None,
        skin: None,
        cape_path: None,
    }
}

// ---------------------------------------------------------------------------
// accounts.json 持久化（离线登录 = 写账号文件 -> 直接进主界面，无任何前置检查）
// ---------------------------------------------------------------------------

/// files/accounts.json 的内容模型。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountsStore {
    #[serde(default)]
    pub accounts: Vec<Account>,
    /// 当前选中账号的 UUID。
    #[serde(default)]
    pub selected: Option<String>,
}

/// 校验离线用户名（与正版规则一致：3-16 位字母/数字/下划线）。
pub fn validate_username(name: &str) -> Result<String> {
    let name = name.trim();
    let len = name.chars().count();
    if !(3..=16).contains(&len) {
        return Err(Error::Other(format!(
            "用户名长度需为 3-16 个字符（当前 {len} 个）"
        )));
    }
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(Error::Other(
            "用户名只能包含英文字母、数字和下划线".to_string(),
        ));
    }
    Ok(name.to_string())
}

/// 读取 accounts.json；文件不存在返回空 store。
pub fn load_store() -> Result<AccountsStore> {
    let path = paths::accounts_file();
    if !path.exists() {
        return Ok(AccountsStore::default());
    }
    let text = std::fs::read_to_string(&path)?;
    Ok(serde_json::from_str(&text)?)
}

/// 写回 accounts.json（自动创建父目录）。
pub fn save_store(store: &AccountsStore) -> Result<()> {
    let path = paths::accounts_file();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_string_pretty(store)?;
    std::fs::write(&path, text)?;
    Ok(())
}

/// 离线登录：按 UUID 去重写入/更新账号并置为选中，持久化到 accounts.json。
pub fn add_offline_account(name: &str) -> Result<Account> {
    let name = validate_username(name)?;
    let account = offline_account(&name);
    add_account(account)
}

/// 写入/更新任意账号并置为选中（微软 / authlib 登录成功后调用）。
pub fn add_account(account: Account) -> Result<Account> {
    let mut store = load_store()?;
    store.accounts.retain(|a| a.uuid != account.uuid);
    store.accounts.push(account.clone());
    store.selected = Some(account.uuid.clone());
    save_store(&store)?;
    Ok(account)
}

/// 当前选中的账号（无账号或文件缺失返回 None）。
pub fn active_account() -> Result<Option<Account>> {
    let store = load_store()?;
    let Some(uuid) = store.selected else {
        return Ok(None);
    };
    Ok(store.accounts.into_iter().find(|a| a.uuid == uuid))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_uuid_is_v3_deterministic() {
        let a = offline_uuid("Steve");
        let b = offline_uuid("Steve");
        assert_eq!(a, b);
        // version nibble = 3
        assert_eq!(&a[14..15], "3");
        // variant top bits = 10 => 首字符为 8/9/a/b
        assert!("89ab".contains(a[19..20].to_lowercase().to_string().as_str()));
        // 大小写不同输入应产生不同 UUID（与 Java 语义一致，字节不同）
        assert_ne!(offline_uuid("Steve"), offline_uuid("steve"));
        assert_eq!(a.len(), 36);
    }
}
