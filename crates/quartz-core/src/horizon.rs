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

/// 资产包镜像直链（可替换的分发通道常量；本模块不做任何上游归属声明 ——
/// 镜像内容与原生引擎无关，原生链路不消费本模块，见模块头注释）。
pub const BUNDLE_URL: &str =
    "https://codeload.github.com/Gsjsjzhznsz/horizon-26-3-web/tar.gz/refs/heads/main";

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

/// 下载资产包 → 临时文件 → 解包到 dir()（覆盖旧文件 = 幂等重装）。
/// 进度回调 (已收字节, 总字节)（总字节 0 = 服务器未报长度，UI 走不定进度）。
pub async fn download_bundle<F: Fn(u64, u64)>(
    client: &reqwest::Client,
    on_progress: F,
) -> Result<()> {
    use tokio::io::AsyncWriteExt;
    let resp = crate::mirror::get_stream(client, BUNDLE_URL).await?;
    let total = resp.content_length().unwrap_or(0);
    let tmp = std::env::temp_dir().join("quartz-horizon-bundle.tar.gz");
    let mut file = tokio::fs::File::create(&tmp).await?;
    let mut stream = resp;
    let mut cur: u64 = 0;
    while let Some(chunk) = crate::mirror::next_chunk(&mut stream).await? {
        file.write_all(&chunk).await?;
        cur += chunk.len() as u64;
        on_progress(cur, total);
    }
    file.flush().await?;
    drop(file);
    if cur == 0 {
        return Err(Error::Other(format!("下载内容为空：{BUNDLE_URL}")));
    }
    // 解包为纯同步 IO（百 MB 级），放 blocking 线程池避免卡 async 运行时。
    let tmp2 = tmp.clone();
    let dest = dir();
    tokio::task::spawn_blocking(move || unpack_tar_gz(&tmp2, &dest))
        .await
        .map_err(|e| Error::Other(format!("解包任务调度失败：{e}")))??;
    let _ = std::fs::remove_file(&tmp);
    Ok(())
}

/// 解包 tar.gz：去 tarball 首层目录（horizon-26-3-web-main/…），逐条目
/// 安全校验（仅普通相对组件，拒绝对/绝对/前缀穿越），覆盖写入 dest。
fn unpack_tar_gz(archive: &std::path::Path, dest: &std::path::Path) -> Result<()> {
    let f = std::fs::File::open(archive)?;
    let gz = flate2::read::GzDecoder::new(std::io::BufReader::new(f));
    let mut tar = tar::Archive::new(gz);
    std::fs::create_dir_all(dest)?;
    for entry in tar.entries()? {
        let mut entry = entry.map_err(|e| Error::Other(format!("tar 条目读取失败：{e}")))?;
        let path = match entry.path() {
            Ok(p) => p.to_path_buf(),
            Err(_) => continue,
        };
        let mut comps = path.components();
        match comps.next() {
            None | Some(std::path::Component::Normal(_)) => {}
            // 绝对路径 / Windows 前缀开头：跳过（unpack 拒绝语义同 runtime.rs）
            _ => continue,
        }
        let rel: PathBuf = comps.collect();
        if rel.as_os_str().is_empty() {
            continue; // 首层目录条目本身
        }
        if rel
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
        {
            continue; // 拒绝 .. 穿越与任何非常规组件
        }
        let dest_path = dest.join(&rel);
        if let Some(p) = dest_path.parent() {
            let _ = std::fs::create_dir_all(p);
        }
        // 单条目失败不中断整体（与 runtime.rs extract_tar_xz 宽松语义一致）
        let _ = entry.unpack(&dest_path);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 构造一个带首层目录的内存 tar.gz（根文件 + 子目录文件），
    /// 验证 unpack_tar_gz：去首层目录落地 + 嵌套目录自动创建。
    /// （.. 穿越防护由过滤逻辑承担；tar::Builder 在打包侧本就拒绝 .. 路径，
    /// 无法在测试夹具里构造该条目。）
    #[test]
    fn unpack_strips_root_and_creates_dirs() {
        let mut builder = tar::Builder::new(Vec::new());
        // ① 根级条目：<root>/index.html
        let hello = b"<html>hz</html>";
        let mut h = tar::Header::new_gnu();
        h.set_size(hello.len() as u64);
        h.set_mode(0o644);
        h.set_cksum();
        builder
            .append_data(&mut h, "horizon-main/index.html", &hello[..])
            .unwrap();
        // ② 嵌套条目：<root>/pkg/client_bg.wasm
        let wasm = b"\0asm-fake-payload";
        let mut h2 = tar::Header::new_gnu();
        h2.set_size(wasm.len() as u64);
        h2.set_mode(0o644);
        h2.set_cksum();
        builder
            .append_data(&mut h2, "horizon-main/pkg/client_bg.wasm", &wasm[..])
            .unwrap();
        let tar_bytes = builder.into_inner().unwrap();
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        std::io::Write::write_all(&mut gz, &tar_bytes).unwrap();
        let gz_bytes = gz.finish().unwrap();

        let tmp = std::env::temp_dir().join(format!("qz-hz-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::write(tmp.with_extension("tgz"), &gz_bytes).unwrap();
        unpack_tar_gz(&tmp.with_extension("tgz"), &tmp).unwrap();

        assert_eq!(
            std::fs::read(tmp.join("index.html")).unwrap(),
            b"<html>hz</html>"
        );
        assert_eq!(
            std::fs::read(tmp.join("pkg/client_bg.wasm")).unwrap(),
            b"\0asm-fake-payload"
        );
        let _ = std::fs::remove_dir_all(&tmp);
        let _ = std::fs::remove_file(tmp.with_extension("tgz"));
    }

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
