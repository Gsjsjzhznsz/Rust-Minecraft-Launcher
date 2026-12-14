//! Horizon 26.3 资产包下载/状态层（v0.2.58 引入，v0.2.59 重定位）。
//!
//! Horizon = Rust 重写的 Minecraft Java 26.3 客户端（上游 horizon-rust 已
//! 归档，社区接棒 Sunrise 专注桌面原生、无移动端构建；用户仓库
//! Gsjsjzhznsz/horizon-26-3-web 为其浏览器快照：wasm 引擎 + fs/boot.tar.gz
//! 游戏资源 + bitmap 字体页）。v0.2.58 曾以「内嵌 WebView + horizon://
//! 协议（COOP/COEP）」运行该快照 —— v0.2.59 按用户裁定整体拆除
//! （「不要网页，要本地无 JIT 运行 Rust」），改为 quartz-rustmc 原生
//! AOT 引擎（crates/quartz-rustmc，Android NativeActivity / iOS
//! CAMetalLayer 直渲染）。
//!
//! 本层职责收窄为两件事，命令面（status/download）不变：
//!   - 资产包 = 该仓 main 分支 codeload tarball，解包到
//!     <game_root>/horizon/（tarball 去首层目录）；
//!   - 原生引擎消费其中引擎无关的资产：default-font.json /
//!     cjk-default.json（bitmap 字形页，中文 HUD）与 fs/boot.tar.gz
//!     （unifont 等）；pkg/*.wasm 引擎本体原生链路不再使用（下载保留
//!     完整包，便于切回/对照）。

use crate::error::{Error, Result};
use serde::Serialize;
use std::path::PathBuf;

/// 注：为遵守 Mojang EULA / Usage Guidelines，已下线第三方 Horizon 资产包
/// 在线镜像分发；原生引擎（quartz-rustmc）完全使用内置程序化资产。

/// 资产目录：<game_root>/horizon/（与 Java 侧 .minecraft 平行，互不污染）。
pub fn dir() -> PathBuf {
    crate::paths::game_root().join("horizon")
}

/// 安装状态（src-tauri horizon_status_cmd 直接透传 UI）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HorizonStatus {
    /// index.html + 引擎 wasm 均在位 = 可启动。
    pub installed: bool,
    /// build.json 哈希前 8 位（上游内容寻址指纹），无则 None。
    pub version: Option<String>,
    /// fs/boot.tar.gz + fs/manifest.txt 就绪（游戏资源，首次进游戏由引擎解包）。
    pub boot_ready: bool,
    /// pkg/horizon-client_bg.wasm 就绪（引擎本体）。
    pub wasm_ready: bool,
}

/// 读取本地安装状态（不发起任何网络请求）。
pub fn status() -> HorizonStatus {
    let d = dir();
    let wasm = d.join("pkg/horizon-client_bg.wasm");
    let boot = d.join("fs/boot.tar.gz");
    let manifest = d.join("fs/manifest.txt");
    let installed = d.join("index.html").is_file() && wasm.is_file();
    let version = std::fs::read_to_string(d.join("build.json"))
        .ok()
        .and_then(|t| {
            serde_json::from_str::<serde_json::Value>(&t)
                .ok()
                .and_then(|v| {
                    v.get("hash")
                        .and_then(|h| h.as_str())
                        .map(|s| s.chars().take(8).collect::<String>())
                        .or_else(|| v.get("version").and_then(|s| s.as_str()).map(String::from))
                })
        });
    HorizonStatus {
        installed,
        version,
        boot_ready: boot.is_file() && manifest.is_file(),
        wasm_ready: wasm.is_file(),
    }
}

/// 已下线第三方 Horizon 资产包在线下载（遵守 Mojang EULA / Usage Guidelines）。
pub async fn download_bundle<F: Fn(u64, u64)>(
    _client: &reqwest::Client,
    _on_progress: F,
) -> Result<()> {
    Err(Error::Other(
        "为遵守 Mojang EULA，已停用第三方 Horizon 资产包下载；原生引擎请使用内置程序化资产。".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_matches_filesystem_truth() {
        // installed 字段必须与真实文件系统一致（不 panic、不自洽矛盾）
        let st = status();
        let d = dir();
        let expect =
            d.join("index.html").is_file() && d.join("pkg/horizon-client_bg.wasm").is_file();
        assert_eq!(st.installed, expect);
    }
}
