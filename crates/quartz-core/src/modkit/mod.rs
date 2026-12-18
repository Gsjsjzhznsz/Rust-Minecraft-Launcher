//! 内容生态：整合包（Modrinth .mrpack）与 modloader 元数据。

pub mod forge_installer;
pub mod forge_native;
pub mod loaders;
pub mod mrpack;

use crate::error::Result;
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Fabric / Quilt / NeoForge 元数据（meta.fabricmc.net 等公开 API）
// ---------------------------------------------------------------------------

pub const FABRIC_META: &str = "https://meta.fabricmc.net/v2";
pub const QUILT_META: &str = "https://meta.quiltmc.org/v3";
pub const NEOFORGE_MAVEN: &str = "https://maven.neoforged.net/releases";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoaderVersion {
    pub version: String,
    #[serde(default)]
    pub stable: bool,
}

/// 最新稳定 Fabric loader 版本（需要网络）。
pub async fn latest_fabric_loader(client: &reqwest::Client) -> Result<LoaderVersion> {
    let list = client
        .get(format!("{FABRIC_META}/versions/loader"))
        .send()
        .await?
        .error_for_status()?
        .json::<Vec<LoaderVersion>>()
        .await?;
    list.into_iter()
        .find(|v| v.stable)
        .ok_or_else(|| crate::error::Error::Other("no stable fabric loader".into()))
}

/// 稳定性检查与版本路由的公共入口（后续接入 Forge/NeoForge 安装器编排）。
/// v0.2.58：接收 MC 版本精确路由 JVM 大版本 —— 此前恒返 17，1.20.5+
/// 与 26.x 年份制式（Mojang 2026 起弃用 "1.x" 前缀，如 26.3）加载器
/// 实例被降到 Java 17 → 实机 UnsupportedClassVersionError。精确路由
/// 仍由版本 JSON javaVersion 优先，本函数仅创建实例时的经验起点。
pub fn loader_requires_jvm_major(loader: &str, mc_version: &str) -> u32 {
    let _ = loader;
    let parts: Vec<u32> = mc_version
        .split('.')
        .map(|p| p.parse::<u32>().unwrap_or(0))
        .collect();
    if parts.first().map(|y| *y >= 26).unwrap_or(false) {
        // 年份版本号（26.1/26.3/26.4…）：Mojang 26.x 一代起要求 Java 25
        return 25;
    }
    if parts.first() == Some(&1) {
        let minor = parts.get(1).copied().unwrap_or(0);
        let patch = parts.get(2).copied().unwrap_or(0);
        if minor > 20 || (minor == 20 && patch >= 5) {
            21 // 1.20.5+ 需要 21
        } else if minor >= 17 {
            17 // 1.17 ~ 1.20.4
        } else {
            8 // 更老版本
        }
    } else {
        17 // 快照/未知格式兜底
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_loader_version() {
        let json = r#"[{"url":"","maven":"","version":"0.15.11","stable":true},{"version":"0.16.0-beta.1","stable":false}]"#;
        let list: Vec<LoaderVersion> = serde_json::from_str(json).unwrap();
        assert_eq!(list.len(), 2);
        assert!(list[0].stable);
        assert!(!list[1].stable);
    }

    #[test]
    fn loader_requires_jvm_major_routes_26x_to_java_25() {
        assert_eq!(loader_requires_jvm_major("forge", "26.4.1"), 25);
        assert_eq!(loader_requires_jvm_major("neoforge", "26.1"), 25);
        assert_eq!(loader_requires_jvm_major("forge", "1.21.1"), 21);
        assert_eq!(loader_requires_jvm_major("fabric", "1.20.5"), 21);
        assert_eq!(loader_requires_jvm_major("forge", "1.20.4"), 17);
        assert_eq!(loader_requires_jvm_major("forge", "1.16.5"), 8);
    }
}
