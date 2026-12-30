//! FCL 风格下载与镜像路由引擎（对标 `BMCLAPIDownloadProvider` + `MojangDownloadProvider`
//! + `AutoDownloadProvider` + Prisma `PLMirrorCenter`）。
//!
//! 核心机制：
//! 1. **全量 URL 注入表**：覆盖 Mojang（piston-meta / piston-data / launchermeta /
//!    launcher / libraries / resources）、Fabric / Quilt（meta + maven）、
//!    Forge / NeoForge（maven，自动吸收 NeoForge `/releases` 段）、Maven Central
//!    （腾讯云镜像）、Modrinth / CurseForge CDN（MCIM）、authlib-injector 与 GitHub；
//! 2. **细粒度健康冷却桶**：对 `mod.mcimirror.top` 按 `/modrinth`、`/curseforge`、CDN
//!    拆分独立健康桶，避免某一路径超时误伤其他路径；其余按 host 追踪；
//! 3. **实时测速择优（EWMA RTT）**：记录每个健康源的最近响应延迟，`order_by_health`
//!    自动将「健康且延迟最低」的候选排在首位，冷却中候选排在末尾兜底；
//! 4. **多源并发竞速（`get_text_fast`）**：元数据/清单/加载器列表并行请求最多 3 个
//!    健康候选，首个 200 OK 立即胜出并取消慢请求。

use crate::error::{Error, Result};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// 宿主/服务桶健康冷却时长（秒）：连续失败或超时后在冷却期内自动排到末尾。
const HOST_COOLDOWN_SECS: u64 = 180;

fn cooldown_map() -> &'static Mutex<HashMap<String, Instant>> {
    static MAP: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 各服务桶的 EWMA 响应延迟（毫秒）：用于 FCL/Prisma 式测速择优。
fn latency_map() -> &'static Mutex<HashMap<String, u64>> {
    static MAP: OnceLock<Mutex<HashMap<String, u64>>> = OnceLock::new();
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

/// 细粒度服务健康桶：
/// `mod.mcimirror.top` 同时代理 Modrinth API、CurseForge API 与静态 CDN，
/// 拆分为独立桶避免某一路径波动连坐其他路径（例如 Modrinth 镜像超时不应熔断免 Key CF）。
pub fn bucket_of(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    let host = host.trim().to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    if host == "mod.mcimirror.top" {
        if path.starts_with("/modrinth") {
            return Some("mod.mcimirror.top/modrinth".to_string());
        }
        if path.starts_with("/curseforge") {
            return Some("mod.mcimirror.top/curseforge".to_string());
        }
        return Some("mod.mcimirror.top/cdn".to_string());
    }
    Some(host)
}

/// 判断目标 URL 对应服务桶是否正处于失败冷却期。
pub fn is_host_cooling(url: &str) -> bool {
    let Some(bucket) = bucket_of(url) else {
        return false;
    };
    let Ok(mut map) = cooldown_map().lock() else {
        return false;
    };
    if let Some(&until) = map.get(&bucket) {
        if Instant::now() < until {
            return true;
        }
        map.remove(&bucket);
    }
    false
}

/// 标记目标 URL 对应服务桶本次请求失败（进入冷却期）。
pub fn mark_host_failed(url: &str) {
    let Some(bucket) = bucket_of(url) else {
        return;
    };
    if let Ok(mut map) = cooldown_map().lock() {
        map.insert(bucket, Instant::now() + Duration::from_secs(HOST_COOLDOWN_SECS));
    }
}

/// 标记目标 URL 对应服务桶恢复健康（清除冷却期）。
pub fn mark_host_ok(url: &str) {
    let Some(bucket) = bucket_of(url) else {
        return;
    };
    if let Ok(mut map) = cooldown_map().lock() {
        map.remove(&bucket);
    }
}

/// 记录目标 URL 对应服务桶的响应耗时（毫秒），同步清除冷却期并更新 EWMA 延迟。
pub fn record_host_rtt(url: &str, rtt_ms: u64) {
    mark_host_ok(url);
    let Some(bucket) = bucket_of(url) else {
        return;
    };
    let clamped = rtt_ms.clamp(1, 30_000);
    if let Ok(mut map) = latency_map().lock() {
        let ewma = match map.get(&bucket).copied() {
            Some(prev) => (prev * 3 + clamped * 7) / 10,
            None => clamped,
        };
        map.insert(bucket, ewma);
    }
}

/// 查询目标 URL 对应服务桶的已测延迟（毫秒）；未测过返回 `None`。
pub fn host_rtt_ms(url: &str) -> Option<u64> {
    let bucket = bucket_of(url)?;
    latency_map().lock().ok()?.get(&bucket).copied()
}

/// 按「健康优先 + 测速延迟升序」重排候选列表：
/// - 健康源排在前，冷却中源排在末尾兜底；
/// - 健康源中，若多个源均有历史测速记录，按 EWMA 延迟升序排在前面；
///   尚未测速的源保持原始优先级。
pub fn order_by_health(urls: Vec<String>) -> Vec<String> {
    if urls.len() <= 1 {
        return urls;
    }
    let mut healthy: Vec<(usize, Option<u64>, String)> = Vec::with_capacity(urls.len());
    let mut cooling: Vec<String> = Vec::new();
    for (idx, u) in urls.into_iter().enumerate() {
        if is_host_cooling(&u) {
            cooling.push(u);
        } else {
            let rtt = host_rtt_ms(&u);
            healthy.push((idx, rtt, u));
        }
    }
    // 只有当健康列表里存在已测速项时，才按延迟排序；未测速项以适中基准（1500ms）参与比较，
    // 这样实测极快（如 100-400ms）的源会自然升到首位，极慢（>2000ms）的源会自动让位。
    const UNMEASURED_BASELINE_MS: u64 = 1500;
    if healthy.iter().any(|(_, rtt, _)| rtt.is_some()) {
        healthy.sort_by_key(|(idx, rtt, _)| (rtt.unwrap_or(UNMEASURED_BASELINE_MS), *idx));
    }
    let mut out: Vec<String> = healthy.into_iter().map(|(_, _, u)| u).collect();
    out.extend(cooling);
    out
}

/// GitHub 加速代理（镜像优先；前缀拼接原始完整 URL）。
const GH_PROXIES: &[&str] = &[
    "https://ghproxy.net",
    "https://gh-proxy.org",
    "https://gh-proxy.com",
    "https://ghfast.top",
    "https://github.akams.cn",
];

/// 所有需要套加速源的 GitHub 资源域名前缀。
const GH_ORIGINS: &[&str] = &[
    "https://raw.githubusercontent.com/",
    "https://github.com/",
    "https://release-assets.githubusercontent.com/",
    "https://objects.githubusercontent.com/",
    "https://codeload.github.com/",
    "https://gist.githubusercontent.com/",
    "https://gist.github.com/",
    "https://avatars.githubusercontent.com/",
];

/// Mojang / Modloader 官方源国内镜像（BMCLAPI，对标 FCL `BMCLAPIDownloadProvider`）。
pub const BMCLAPI_BASE: &str = "https://bmclapi2.bangbang93.com";

/// Maven Central 腾讯云镜像（FCL `BMCLAPIDownloadProvider` 原版映射）。
pub const TENCENT_MAVEN: &str = "https://mirrors.cloud.tencent.com/nexus/repository/maven-public";

/// Maven Central 官方仓库（FCL `MojangDownloadProvider` 对缺失 Mojang 库的兜底源）。
pub const MAVEN_CENTRAL: &str = "https://repo1.maven.org/maven2";

/// MCIM 文件镜像（mod.mcimirror.top）：Modrinth / CurseForge CDN 的社区镜像。
pub const MCIM_CDN: &str = "https://mod.mcimirror.top";

/// 流停滞超时（秒）：读流间隔超过该值视为连接死亡（小区网络/代理抖动兜底）。
const STALL_SECS: u64 = 30;

/// 生成候选 URL 列表（按设置的镜像档位；保序去重）。
/// game_source = "official" 时仅官方直连（FCL `MojangDownloadProvider` 语义，仍保留
/// libraries.minecraft.net 的 Maven Central 兜底）；auto / mirror = 镜像优先 + 直连兜底。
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

/// 判断候选是否为第三方国内镜像/代理（official 档位下会被过滤掉）。
fn is_mirror_candidate(url: &str) -> bool {
    url.starts_with(BMCLAPI_BASE)
        || url.starts_with(MCIM_CDN)
        || url.starts_with(TENCENT_MAVEN)
        || GH_PROXIES.iter().any(|p| url.starts_with(p))
}

/// 全量候选（FCL `BMCLAPIDownloadProvider` + `MojangDownloadProvider` + Prisma `PLMirrorCenter`
/// 完整 URL 注入表：镜像优先、直连兜底；保序去重）。
fn candidates_all(url: &str) -> Vec<String> {
    const PISTON_META: &str = "https://piston-meta.mojang.com/";
    const PISTON_DATA: &str = "https://piston-data.mojang.com/";
    const LAUNCHER_META: &str = "https://launchermeta.mojang.com/";
    const LAUNCHER_MOJANG: &str = "https://launcher.mojang.com/";
    const LIBRARIES: &str = "https://libraries.minecraft.net/";
    const RESOURCES_HTTPS: &str = "https://resources.download.minecraft.net/";
    const RESOURCES_HTTP: &str = "http://resources.download.minecraft.net/";
    const FABRIC_META: &str = "https://meta.fabricmc.net/";
    const FABRIC_MAVEN: &str = "https://maven.fabricmc.net/";
    const QUILT_META: &str = "https://meta.quiltmc.org/";
    const QUILT_MAVEN: &str = "https://maven.quiltmc.org/";
    const FORGE_MAVEN: &str = "https://maven.minecraftforge.net/";
    const FORGE_FILES_HTTPS: &str = "https://files.minecraftforge.net/maven/";
    const FORGE_FILES_HTTP: &str = "http://files.minecraftforge.net/maven/";
    const NEOFORGE_MAVEN_RELEASES: &str = "https://maven.neoforged.net/releases/";
    const NEOFORGE_MAVEN: &str = "https://maven.neoforged.net/";
    const MAVEN_CENTRAL_PREFIX: &str = "https://repo1.maven.org/maven2/";
    const AUTHLIB_INJECTOR: &str = "https://authlib-injector.yushi.moe/";
    const MODRINTH_CDN: &str = "https://cdn.modrinth.com/";
    const FORGECDN_EDGE: &str = "https://edge.forgecdn.net/";
    const FORGECDN_MEDIAFILEZ: &str = "https://mediafilez.forgecdn.net/";
    const FORGECDN_MEDIA: &str = "https://media.forgecdn.net/";

    let mut out: Vec<String> = Vec::new();
    let mut push = |u: String| {
        if !out.contains(&u) {
            out.push(u);
        }
    };

    if let Some(rest) = url
        .strip_prefix(PISTON_META)
        .or_else(|| url.strip_prefix(PISTON_DATA))
        .or_else(|| url.strip_prefix(LAUNCHER_META))
        .or_else(|| url.strip_prefix(LAUNCHER_MOJANG))
    {
        push(format!("{BMCLAPI_BASE}/{rest}"));
        push(url.to_string());
    } else if let Some(rest) = url.strip_prefix(LIBRARIES) {
        // FCL BMCLAPI + MojangDownloadProvider 增强：BMCLAPI /maven -> 官方 -> Maven Central 兜底
        // （补齐 1.7.10 Forge Scala/Akka 等官方库未托管的依赖）。
        push(format!("{BMCLAPI_BASE}/maven/{rest}"));
        push(url.to_string());
        push(format!("{MAVEN_CENTRAL}/{rest}"));
    } else if let Some(rest) = url
        .strip_prefix(RESOURCES_HTTPS)
        .or_else(|| url.strip_prefix(RESOURCES_HTTP))
    {
        push(format!("{BMCLAPI_BASE}/assets/{rest}"));
        push(format!("https://resources.download.minecraft.net/{rest}"));
    } else if let Some(rest) = url.strip_prefix(FABRIC_META) {
        push(format!("{BMCLAPI_BASE}/fabric-meta/{rest}"));
        push(url.to_string());
    } else if let Some(rest) = url.strip_prefix(QUILT_META) {
        push(format!("{BMCLAPI_BASE}/quilt-meta/{rest}"));
        push(url.to_string());
    } else if let Some(rest) = url
        .strip_prefix(NEOFORGE_MAVEN_RELEASES)
        .or_else(|| url.strip_prefix(NEOFORGE_MAVEN))
        .or_else(|| url.strip_prefix(FORGE_MAVEN))
        .or_else(|| url.strip_prefix(FORGE_FILES_HTTPS))
        .or_else(|| url.strip_prefix(FORGE_FILES_HTTP))
        .or_else(|| url.strip_prefix(FABRIC_MAVEN))
        .or_else(|| url.strip_prefix(QUILT_MAVEN))
    {
        // FCL / ZL2 / Prisma 标准：NeoForge 先吸收 /releases 段再映射到 BMCLAPI /maven/
        push(format!("{BMCLAPI_BASE}/maven/{rest}"));
        push(url.to_string());
    } else if let Some(rest) = url.strip_prefix(MAVEN_CENTRAL_PREFIX) {
        push(format!("{TENCENT_MAVEN}/{rest}"));
        push(url.to_string());
    } else if let Some(rest) = url.strip_prefix(AUTHLIB_INJECTOR) {
        push(format!("{BMCLAPI_BASE}/mirrors/authlib-injector/{rest}"));
        push(url.to_string());
    } else if let Some(rest) = url
        .strip_prefix(MODRINTH_CDN)
        .or_else(|| url.strip_prefix(FORGECDN_EDGE))
        .or_else(|| url.strip_prefix(FORGECDN_MEDIAFILEZ))
        .or_else(|| url.strip_prefix(FORGECDN_MEDIA))
    {
        push(format!("{MCIM_CDN}/{rest}"));
        push(url.to_string());
    } else if GH_ORIGINS.iter().any(|prefix| url.starts_with(prefix)) {
        for p in GH_PROXIES {
            push(format!("{p}/{url}"));
        }
        push(url.to_string());
    } else {
        push(url.to_string());
    }
    out
}

/// 单候选直发取流（不再二次展开 `candidates`，供 `download.rs` 候选循环直接调用）。
pub async fn get_stream_direct(client: &reqwest::Client, url: &str) -> Result<reqwest::Response> {
    let started = Instant::now();
    match client.get(url).send().await {
        Ok(resp) => match resp.error_for_status() {
            Ok(resp) => {
                record_host_rtt(url, started.elapsed().as_millis() as u64);
                Ok(resp)
            }
            Err(e) => {
                mark_host_failed(url);
                Err(e.into())
            }
        },
        Err(e) => {
            mark_host_failed(url);
            Err(e.into())
        }
    }
}

/// 按候选列表取流（跟随健康择优与镜像回退；返回第一个校验通过的成功响应）。
pub async fn get_stream(client: &reqwest::Client, url: &str) -> Result<reqwest::Response> {
    let urls = order_by_health(candidates(url));
    let mut last_err: Option<Error> = None;
    for (idx, u) in urls.iter().enumerate() {
        let started = Instant::now();
        match client.get(u).send().await {
            Ok(resp) => match resp.error_for_status() {
                Ok(resp) => {
                    record_host_rtt(u, started.elapsed().as_millis() as u64);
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

/// 并发竞速拉取小文本（version_manifest_v2 / 版本 JSON / 加载器列表等元数据）：
/// 同时向最多 3 个健康候选发请求（如 BMCLAPI 与官方并行），首个 200 OK
/// 立即胜出、记录测速延迟并取消其余慢请求；全部超时/失败时回退到串行 `get_text`。
pub async fn get_text_fast(client: &reqwest::Client, url: &str) -> Result<String> {
    let urls = order_by_health(candidates(url));
    if urls.len() <= 1 {
        return get_text(client, url).await;
    }
    let race_urls: Vec<String> = urls.iter().take(3).cloned().collect();
    let mut set: tokio::task::JoinSet<(String, u64, Result<String>)> = tokio::task::JoinSet::new();
    for u in race_urls {
        let c = client.clone();
        set.spawn(async move {
            let started = Instant::now();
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
            (u, started.elapsed().as_millis() as u64, res)
        });
    }
    let mut last_err: Option<Error> = None;
    while let Some(joined) = set.join_next().await {
        match joined {
            Ok((u, rtt_ms, Ok(text))) => {
                record_host_rtt(&u, rtt_ms);
                set.abort_all();
                return Ok(text);
            }
            Ok((u, _, Err(e))) => {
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

/// 按候选列表取全量字节，并在每个分片回调 `(已下载字节, 总字节 Option<u64>)`。
/// 建连失败或流中途停滞/断连时自动熔断当前镜像并回退下一个候选源。
pub async fn get_bytes_with_progress<F>(
    client: &reqwest::Client,
    url: &str,
    mut on_progress: F,
) -> Result<Vec<u8>>
where
    F: FnMut(u64, Option<u64>),
{
    let urls = order_by_health(candidates(url));
    let mut last_err: Option<Error> = None;
    for (idx, u) in urls.iter().enumerate() {
        let started = Instant::now();
        let resp_res = client.get(u).send().await.and_then(|r| r.error_for_status());
        let mut resp = match resp_res {
            Ok(r) => {
                record_host_rtt(u, started.elapsed().as_millis() as u64);
                if idx > 0 {
                    crate::eventlog::event(
                        "DL",
                        &format!("镜像回退生效：第 {} 候选命中 —— {u}", idx + 1),
                    );
                }
                r
            }
            Err(e) => {
                mark_host_failed(u);
                crate::eventlog::warn(
                    "DL",
                    &format!("候选源失败（{}/{}）：{u} —— {e}", idx + 1, urls.len()),
                );
                last_err = Some(e.into());
                continue;
            }
        };
        let total = resp.content_length();
        let mut data: Vec<u8> = total
            .and_then(|n| usize::try_from(n).ok())
            .map(|n| Vec::with_capacity(n.min(64 * 1024 * 1024)))
            .unwrap_or_default();
        on_progress(0, total);
        let mut stream_err: Option<Error> = None;
        loop {
            match next_chunk(&mut resp).await {
                Ok(Some(chunk)) => {
                    data.extend_from_slice(&chunk);
                    on_progress(data.len() as u64, total);
                }
                Ok(None) => break,
                Err(e) => {
                    stream_err = Some(e);
                    break;
                }
            }
        }
        if let Some(e) = stream_err {
            mark_host_failed(u);
            crate::eventlog::warn(
                "DL",
                &format!(
                    "候选源流中断（{}/{}，已收 {} 字节）：{u} —— {e}",
                    idx + 1,
                    urls.len(),
                    data.len()
                ),
            );
            last_err = Some(e);
            continue;
        }
        return Ok(data);
    }
    Err(Error::Other(format!(
        "下载失败（已尝试 {} 个来源，含镜像）：{}",
        urls.len(),
        last_err
            .map(|e| e.to_string())
            .unwrap_or_else(|| "未知错误".into())
    )))
}

/// 按候选列表取全量字节。
pub async fn get_bytes(client: &reqwest::Client, url: &str) -> Result<Vec<u8>> {
    get_bytes_with_progress(client, url, |_, _| {}).await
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
    fn mcim_buckets_isolate_modrinth_from_curseforge() {
        let mr = "https://mod.mcimirror.top/modrinth/v2/search";
        let cf = "https://mod.mcimirror.top/curseforge/v1/mods/search";
        let cdn = "https://mod.mcimirror.top/data/foo/bar.jar";
        mark_host_ok(mr);
        mark_host_ok(cf);
        mark_host_ok(cdn);
        mark_host_failed(mr);
        assert!(is_host_cooling(mr));
        assert!(!is_host_cooling(cf), "Modrinth 镜像冷却不应误伤免 Key CF");
        assert!(!is_host_cooling(cdn), "Modrinth 镜像冷却不应误伤 CDN");
        mark_host_ok(mr);
    }

    #[test]
    fn latency_ranking_promotes_faster_healthy_source() {
        let slow = "https://slow-source.example.invalid/a";
        let fast = "https://fast-source.example.invalid/a";
        record_host_rtt(slow, 2800);
        record_host_rtt(fast, 120);
        let ordered = order_by_health(vec![slow.to_string(), fast.to_string()]);
        assert_eq!(ordered, vec![fast.to_string(), slow.to_string()]);
    }

    #[test]
    fn github_release_mirror_first_direct_last() {
        let url = "https://github.com/PojavLauncherTeam/android-openjdk-build-multiarch/releases/download/jre17-ec28559/jre17-arm64-20210825-release.tar.xz";
        let c = candidates(url);
        assert_eq!(c.len(), GH_PROXIES.len() + 1, "全部 GitHub 加速镜像 + 1 直连");
        assert!(c[0].starts_with("https://ghproxy.net/https://github.com/"));
        assert!(c[1].starts_with("https://gh-proxy.org/https://github.com/"));
        assert!(c[2].starts_with("https://gh-proxy.com/"));
        assert!(c[3].starts_with("https://ghfast.top/"));
        assert_eq!(c.last().map(String::as_str), Some(url));
    }

    #[test]
    fn github_raw_mirror_first() {
        let url = "https://raw.githubusercontent.com/FCL-Team/FoldCraftLauncher/main/FCL/src/main/jniLibs/arm64-v8a/libvgpu.so";
        let c = candidates(url);
        assert_eq!(c.len(), GH_PROXIES.len() + 1);
        assert!(c[0].contains("ghproxy.net/https://raw.githubusercontent.com/"));
        assert_eq!(c.last().map(String::as_str), Some(url));
    }

    #[test]
    fn modrinth_and_curseforge_cdn_mcim_first_direct_fallback() {
        let url = "https://cdn.modrinth.com/data/AANobbMI/versions/abc/sodium.jar";
        let c = candidates(url);
        assert_eq!(c.len(), 2, "1 MCIM 镜像 + 1 直连");
        assert_eq!(
            c[0],
            "https://mod.mcimirror.top/data/AANobbMI/versions/abc/sodium.jar"
        );
        assert_eq!(c[1], url);

        let cf_url = "https://mediafilez.forgecdn.net/files/4000/100/mod.jar";
        let cf_c = candidates(cf_url);
        assert_eq!(cf_c[0], "https://mod.mcimirror.top/files/4000/100/mod.jar");
        assert_eq!(cf_c[1], cf_url);
    }

    #[test]
    fn mojang_and_modloader_fcl_bmclapi_injection() {
        let m = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
        assert_eq!(
            candidates(m)[0],
            "https://bmclapi2.bangbang93.com/mc/game/version_manifest_v2.json"
        );
        assert_eq!(candidates(m)[1], m);

        let l = "https://libraries.minecraft.net/com/mojang/brigadier/1.1.8/brigadier-1.1.8.jar";
        let lc = candidates(l);
        assert_eq!(
            lc[0],
            "https://bmclapi2.bangbang93.com/maven/com/mojang/brigadier/1.1.8/brigadier-1.1.8.jar"
        );
        assert_eq!(lc[1], l);
        assert_eq!(
            lc[2],
            "https://repo1.maven.org/maven2/com/mojang/brigadier/1.1.8/brigadier-1.1.8.jar"
        );

        let fm = "https://meta.fabricmc.net/v2/versions/loader/1.21.4";
        assert_eq!(
            candidates(fm)[0],
            "https://bmclapi2.bangbang93.com/fabric-meta/v2/versions/loader/1.21.4"
        );

        let nf = "https://maven.neoforged.net/releases/net/neoforged/neoforge/maven-metadata.xml";
        assert_eq!(
            candidates(nf)[0],
            "https://bmclapi2.bangbang93.com/maven/net/neoforged/neoforge/maven-metadata.xml"
        );
    }

    #[test]
    fn github_all_asset_hosts_get_proxies() {
        for url in [
            "https://objects.githubusercontent.com/github-production-release-asset/foo.zip",
            "https://release-assets.githubusercontent.com/github-production-release-asset/bar.qzt.xz",
            "https://codeload.github.com/NativeCraftLauncherRust/NCLR-Android/tar.gz/main",
            "https://gist.githubusercontent.com/user/id/raw/file.json",
        ] {
            let cands = candidates_all(url);
            assert!(cands.len() > 1, "expected proxies for {url}");
            assert!(cands[0].starts_with("https://ghproxy.net/"));
            assert_eq!(cands.last().map(String::as_str), Some(url));
        }
    }

    #[test]
    fn other_sources_direct_only() {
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
