//! 下载源镜像回退：GitHub 与 Mojang 官方源的可用性兜底（国内网络优先）。
//!
//! 真机网络现实（2026-11 逐 URL 验证）：GitHub Releases / raw.githubusercontent.com
//! 直连在国内网络下极易握手超时或传输中途重置；Mojang 官方源（piston-meta /
//! piston-data / libraries / resources）可达但慢。BMCLAPI 与 GitHub 加速代理
//! 为社区镜像，稳定性随时间波动 —— 因此本模块生成「候选源列表」，镜像优先、
//! 官方直连兜底：镜像失效时自动回退直连，镜像生效时国内体验显著提升。
//!
//! 候选策略（已验证）：
//! - Mojang 四类官方源 -> BMCLAPI（bmclapi2.bangbang93.com）宿主替换 + 直连；
//! - GitHub（release / raw）-> ghfast.top -> gh-proxy.com -> ghproxy.net -> 直连；
//! - 其余源（maven.fabricmc.net 等可达）-> 直连。
//!
//! 下载执行器对候选列表逐个尝试并做流停滞检测（[`next_chunk`]）：
//! 任一候选成功即返回；全部失败时保留最后一个错误（含 URL）供 UI 呈现。

use crate::error::{Error, Result};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// 宿主健康冷却时长（秒）：某个镜像/代理连续失败或超时后，在冷却期内自动排到末尾
/// 或被快速跳过，避免每次切页/搜索都重复干等 8–15 秒。
const HOST_COOLDOWN_SECS: u64 = 180;

fn cooldown_map() -> &'static Mutex<HashMap<String, Instant>> {
    static MAP: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 从 URL 提取 host（含端口），小写；无法解析时返回 None。
pub fn host_of(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let host = rest.split('/').next()?.trim();
    if host.is_empty() {
        None
    } else {
        Some(host.to_ascii_lowercase())
    }
}

/// 判断目标 URL 对应宿主是否正处于失败冷却期。
pub fn is_host_cooling(url: &str) -> bool {
    let Some(host) = host_of(url) else {
        return false;
    };
    let Ok(mut map) = cooldown_map().lock() else {
        return false;
    };
    if let Some(&until) = map.get(&host) {
        if Instant::now() < until {
            return true;
        }
        map.remove(&host);
    }
    false
}

/// 标记目标 URL 对应宿主本次请求失败（进入冷却期）。
pub fn mark_host_failed(url: &str) {
    let Some(host) = host_of(url) else {
        return;
    };
    if let Ok(mut map) = cooldown_map().lock() {
        map.insert(host, Instant::now() + Duration::from_secs(HOST_COOLDOWN_SECS));
    }
}

/// 标记目标 URL 对应宿主恢复健康（清除冷却期）。
pub fn mark_host_ok(url: &str) {
    let Some(host) = host_of(url) else {
        return;
    };
    if let Ok(mut map) = cooldown_map().lock() {
        map.remove(&host);
    }
}

/// 按宿主健康状态重排候选列表：健康宿主保持原序在前，冷却中宿主排在末尾兜底。
pub fn order_by_health(urls: Vec<String>) -> Vec<String> {
    if urls.len() <= 1 {
        return urls;
    }
    let mut healthy = Vec::with_capacity(urls.len());
    let mut cooling = Vec::new();
    for u in urls {
        if is_host_cooling(&u) {
            cooling.push(u);
        } else {
            healthy.push(u);
        }
    }
    healthy.extend(cooling);
    healthy
}

/// GitHub 加速代理（镜像优先；前缀拼接原始完整 URL）。
/// 2026-11 实测可用性：ghfast.top / gh-proxy.com / ghproxy.net 均 206；
/// mirror.ghproxy.com、github.moeyy.xyz 已失效故不收录。
const GH_PROXIES: &[&str] = &[
    // v0.2.41：github.akams.cn（用户点名「涉及 github 的链接添加类似于
    // https://github.akams.cn/ 的系统」）置于队首，后接既有存活代理。
    "https://github.akams.cn",
    "https://ghfast.top",
    "https://gh-proxy.com",
    "https://ghproxy.net",
];

/// Mojang 官方源国内镜像（BMCLAPI）。
const BMCLAPI_BASE: &str = "https://bmclapi2.bangbang93.com";

/// MCIM 文件镜像（mod.mcimirror.top）：Modrinth / CurseForge CDN 的社区镜像
///（官方规则：cdn.modrinth.com -> mod.mcimirror.top；edge.forgecdn.net ->
/// mod.mcimirror.top —— CF 侧候选由 curseforge::map_mcim_mirror 生成，走本常量）。
/// MCIM 只缓存 Mod（≤20MB），整合包/资源包/大文件未缓存会 40x —— 候选链
/// 自动落到官方直连，无害。
pub const MCIM_CDN: &str = "https://mod.mcimirror.top";
/// Modrinth CDN 宿主。
const MODRINTH_CDN: &str = "https://cdn.modrinth.com/";

/// 流停滞超时（秒）：读流间隔超过该值视为连接死亡（小区网络/代理抖动兜底）。
const STALL_SECS: u64 = 30;

/// 生成候选 URL 列表（按设置的镜像档位；保序去重）。
/// game_source = "official" 时仅官方直连（参照实现 MirrorPriority.OFFICIAL 同款语义）；
/// auto / mirror = 镜像优先 + 直连兜底。
pub fn candidates(url: &str) -> Vec<String> {
    let all = candidates_all(url);
    match crate::settings::load()
        .game_source
        .unwrap_or_else(|| "auto".into())
        .as_str()
    {
        "official" => all
            .into_iter()
            .filter(|u| !is_mirror_candidate(u))
            .collect(),
        _ => all,
    }
}

/// 判断候选是否为镜像/代理（official 档位下会被过滤掉）。
fn is_mirror_candidate(url: &str) -> bool {
    url.starts_with(BMCLAPI_BASE)
        || url.starts_with(MCIM_CDN)
        || GH_PROXIES.iter().any(|p| url.starts_with(p))
}

/// 全量候选（镜像优先、直连兜底；保序去重）。
fn candidates_all(url: &str) -> Vec<String> {
    const PISTON_META: &str = "https://piston-meta.mojang.com/";
    const PISTON_DATA: &str = "https://piston-data.mojang.com/";
    const LIBRARIES: &str = "https://libraries.minecraft.net/";
    const RESOURCES: &str = "https://resources.download.minecraft.net/";
    const GH_RAW: &str = "https://raw.githubusercontent.com/";
    const GH_MAIN: &str = "https://github.com/";

    let mut out: Vec<String> = Vec::new();
    let mut push = |u: String| {
        if !out.contains(&u) {
            out.push(u);
        }
    };

    if let Some(rest) = url.strip_prefix(PISTON_META) {
        push(format!("{BMCLAPI_BASE}/{rest}"));
        push(url.to_string());
    } else if let Some(rest) = url.strip_prefix(PISTON_DATA) {
        push(format!("{BMCLAPI_BASE}/{rest}"));
        push(url.to_string());
    } else if let Some(rest) = url.strip_prefix(LIBRARIES) {
        push(format!("{BMCLAPI_BASE}/maven/{rest}"));
        push(url.to_string());
    } else if let Some(rest) = url.strip_prefix(RESOURCES) {
        push(format!("{BMCLAPI_BASE}/assets/{rest}"));
        push(url.to_string());
    } else if let Some(rest) = url.strip_prefix(MODRINTH_CDN) {
        // v0.2.39：Modrinth 文件下载接入 MCIM 镜像（此前只直连 cdn.modrinth.com
        // —— Cloudflare 国内慢/抖动，模组下载是「各种资源不行」的常见受害者；
        // 与 curseforge.rs 的 MCIM 候选同语义：镜像优先，直连兜底）。
        push(format!("{MCIM_CDN}/{rest}"));
        push(url.to_string());
    } else if url.starts_with(GH_RAW) || url.starts_with(GH_MAIN) {
        for p in GH_PROXIES {
            push(format!("{p}/{url}"));
        }
        push(url.to_string());
    } else {
        push(url.to_string());
    }
    out
}

/// 按候选列表取流（跟随镜像回退；返回第一个校验通过的成功响应）。
/// v0.2.66：候选回退是启动器事件，逐次写入事件日志（可观测镜像健康度）。
pub async fn get_stream(client: &reqwest::Client, url: &str) -> Result<reqwest::Response> {
    let urls = order_by_health(candidates(url));
    let mut last_err: Option<Error> = None;
    for (idx, u) in urls.iter().enumerate() {
        match client.get(u).send().await {
            Ok(resp) => match resp.error_for_status() {
                Ok(resp) => {
                    mark_host_ok(u);
                    if idx > 0 {
                        crate::eventlog::event(
                            "DL",
                            &format!("镜像回退生效：第 {} 候选命中 —— {u}", idx + 1),
                        );
                    }
                    return Ok(resp);
                }
                Err(e) => {
                    mark_host_failed(u);
                    if urls.len() > 1 {
                        crate::eventlog::warn(
                            "DL",
                            &format!("候选源失败（{}/{}）：{u} —— {e}", idx + 1, urls.len()),
                        );
                    }
                    last_err = Some(e.into());
                }
            },
            Err(e) => {
                mark_host_failed(u);
                if urls.len() > 1 {
                    crate::eventlog::warn(
                        "DL",
                        &format!("候选源失败（{}/{}）：{u} —— {e}", idx + 1, urls.len()),
                    );
                }
                last_err = Some(e.into());
            }
        }
    }
    Err(Error::Other(format!(
        "下载失败（已尝试 {} 个来源，含镜像）：{}",
        urls.len(),
        last_err
            .map(|e| e.to_string())
            .unwrap_or_else(|| "未知错误".into())
    )))
}

/// 读一个响应 chunk，带流停滞超时；返回 None 表示流结束。
pub async fn next_chunk(resp: &mut reqwest::Response) -> Result<Option<Vec<u8>>> {
    match tokio::time::timeout(std::time::Duration::from_secs(STALL_SECS), resp.chunk()).await {
        Err(_elapsed) => Err(Error::Other(format!(
            "连接停滞超过 {STALL_SECS} 秒，已中止（网络不稳，请重试；下载会从断点继续）"
        ))),
        Ok(Ok(None)) => Ok(None),
        Ok(Ok(Some(bytes))) => Ok(Some(bytes.to_vec())),
        Ok(Err(e)) => Err(e.into()),
    }
}

/// 按候选列表取全量文本（清单 / 版本 JSON 等小文件）。
pub async fn get_text(client: &reqwest::Client, url: &str) -> Result<String> {
    let mut resp = get_stream(client, url).await?;
    let mut data: Vec<u8> = Vec::new();
    while let Some(chunk) = next_chunk(&mut resp).await? {
        data.extend_from_slice(&chunk);
    }
    Ok(String::from_utf8_lossy(&data).into_owned())
}

/// 并发竞速拉取小文本（version_manifest_v2 / 版本 JSON 等元数据）：
/// 同时向最多 3 个健康候选发请求（如 BMCLAPI 与 Mojang 官方并行），首个 200 OK
/// 立即胜出并取消其余慢请求；全部超时/失败时回退到串行 `get_text`。
pub async fn get_text_fast(client: &reqwest::Client, url: &str) -> Result<String> {
    let urls = order_by_health(candidates(url));
    if urls.len() <= 1 {
        return get_text(client, url).await;
    }
    let race_urls: Vec<String> = urls.iter().take(3).cloned().collect();
    let mut set: tokio::task::JoinSet<(String, Result<String>)> = tokio::task::JoinSet::new();
    for u in race_urls {
        let c = client.clone();
        set.spawn(async move {
            let res = async {
                let resp = c
                    .get(&u)
                    .timeout(Duration::from_secs(6))
                    .send()
                    .await?
                    .error_for_status()?;
                let bytes = tokio::time::timeout(Duration::from_secs(6), resp.bytes())
                    .await
                    .map_err(|_| Error::Other("读取元数据响应超时".into()))??;
                Ok::<String, Error>(String::from_utf8_lossy(&bytes).into_owned())
            }
            .await;
            (u, res)
        });
    }
    let mut last_err: Option<Error> = None;
    while let Some(joined) = set.join_next().await {
        match joined {
            Ok((u, Ok(text))) => {
                mark_host_ok(&u);
                set.abort_all();
                return Ok(text);
            }
            Ok((u, Err(e))) => {
                mark_host_failed(&u);
                last_err = Some(e);
            }
            Err(e) => {
                last_err = Some(Error::Other(format!("竞速任务异常：{e}")));
            }
        }
    }
    if urls.len() > 3 {
        return get_text(client, url).await;
    }
    Err(last_err.unwrap_or_else(|| Error::Other("获取元数据失败".into())))
}

/// 按候选列表取全量字节。
pub async fn get_bytes(client: &reqwest::Client, url: &str) -> Result<Vec<u8>> {
    let mut resp = get_stream(client, url).await?;
    let mut data: Vec<u8> = Vec::new();
    while let Some(chunk) = next_chunk(&mut resp).await? {
        data.extend_from_slice(&chunk);
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_health_cooldown_demotes_failed_mirrors() {
        let bad = "https://bad-mirror.example.invalid/foo";
        let good = "https://good-origin.example.invalid/foo";
        mark_host_ok(bad);
        mark_host_ok(good);
        assert!(!is_host_cooling(bad));
        mark_host_failed(bad);
        assert!(is_host_cooling(bad));
        let ordered = order_by_health(vec![bad.to_string(), good.to_string()]);
        assert_eq!(ordered, vec![good.to_string(), bad.to_string()]);
        mark_host_ok(bad);
        assert!(!is_host_cooling(bad));
    }

    #[test]
    fn github_release_mirror_first_direct_last() {
        let url = "https://github.com/PojavLauncherTeam/android-openjdk-build-multiarch/releases/download/jre17-ec28559/jre17-arm64-20210825-release.tar.xz";
        let c = candidates(url);
        // v0.2.41：akams 置队首（用户点名），后接 3 个既有代理。
        assert_eq!(c.len(), 5, "4 镜像 + 1 直连");
        assert!(c[0].starts_with("https://github.akams.cn/https://github.com/"));
        assert!(c[1].starts_with("https://ghfast.top/https://github.com/"));
        assert!(c[2].starts_with("https://gh-proxy.com/"));
        assert!(c[3].starts_with("https://ghproxy.net/"));
        assert_eq!(c[4], url);
    }

    #[test]
    fn github_raw_mirror_first() {
        let url = "https://raw.githubusercontent.com/FCL-Team/FoldCraftLauncher/main/FCL/src/main/jniLibs/arm64-v8a/libvgpu.so";
        let c = candidates(url);
        assert_eq!(c.len(), 5);
        assert!(c[0].contains("github.akams.cn/https://raw.githubusercontent.com/"));
        assert_eq!(c[4], url);
    }

    /// v0.2.39：Modrinth CDN 接入 MCIM 镜像（镜像优先、直连兜底）。
    #[test]
    fn modrinth_cdn_mcim_first_direct_fallback() {
        let url = "https://cdn.modrinth.com/data/AANobbMI/versions/abc/sodium.jar";
        let c = candidates(url);
        assert_eq!(c.len(), 2, "1 MCIM 镜像 + 1 直连");
        assert_eq!(
            c[0],
            "https://mod.mcimirror.top/data/AANobbMI/versions/abc/sodium.jar"
        );
        assert_eq!(c[1], url);
    }

    #[test]
    fn mojang_official_bmclapi_first() {
        let m = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
        assert_eq!(
            candidates(m)[0],
            "https://bmclapi2.bangbang93.com/mc/game/version_manifest_v2.json"
        );
        assert_eq!(candidates(m)[1], m);

        let d = "https://piston-data.mojang.com/v1/objects/fd19469fed4a4b4c15b2d5133985f0e3e7816a8a/client.jar";
        assert_eq!(
            candidates(d)[0],
            "https://bmclapi2.bangbang93.com/v1/objects/fd19469fed4a4b4c15b2d5133985f0e3e7816a8a/client.jar"
        );

        let l = "https://libraries.minecraft.net/com/mojang/brigadier/1.1.8/brigadier-1.1.8.jar";
        assert_eq!(
            candidates(l)[0],
            "https://bmclapi2.bangbang93.com/maven/com/mojang/brigadier/1.1.8/brigadier-1.1.8.jar"
        );

        let r =
            "https://resources.download.minecraft.net/b6/b62ca8ec10d07e6bf5ac8dae0c8c1d2e6a1e3356";
        assert_eq!(
            candidates(r)[0],
            "https://bmclapi2.bangbang93.com/assets/b6/b62ca8ec10d07e6bf5ac8dae0c8c1d2e6a1e3356"
        );
    }

    #[test]
    fn other_sources_direct_only() {
        let u = "https://maven.fabricmc.net/net/fabricmc/fabric-loader/maven-metadata.xml";
        assert_eq!(candidates(u), vec![u]);
        let h = "https://example.com/file.bin";
        assert_eq!(candidates(h), vec![h]);
    }

    #[test]
    fn no_duplicates() {
        let c = candidates("https://github.com/a/b/releases/download/v1/x.jar");
        let uniq: std::collections::BTreeSet<_> = c.iter().collect();
        assert_eq!(uniq.len(), c.len());
    }
}
