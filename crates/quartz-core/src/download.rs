//! 下载编排：任务模型、哈希校验（SHA-1/SHA-256/SHA-512）、断点跳过、并发执行与进度事件。
//!
//! 设计要点：
//! - `Source::Url` 走 HTTP（reqwest，rustls）；`Source::Local` 支持从本地缓存/已解压
//!   运行时包复制，方便打包与离线分发，也让执行器可以完全离线测试。
//! - Mojang 元数据用 SHA-1（piston-meta），Modrinth mrpack 可选 SHA-512，
//!   ui-pack 协议用 SHA-256 —— 统一由 [`HashSpec`] 表达。
//! - 每个任务写入前先校验「已存在且哈希正确」则跳过，天然实现断点续传。
//! - 哈希不匹配报 `Error::ShaMismatch`，交由上层决定重试或清理。

use crate::error::{Error, Result};
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha512};
use std::path::{Path, PathBuf};
use tokio::sync::mpsc;

/// 下载校验哈希算法。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HashAlgo {
    Sha1,
    Sha256,
    Sha512,
}

/// 期望哈希（算法 + hex 编码值），任务校验的唯一表达。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HashSpec {
    pub algo: HashAlgo,
    pub value: String,
}

impl HashSpec {
    pub fn sha1(value: impl Into<String>) -> Self {
        Self {
            algo: HashAlgo::Sha1,
            value: value.into(),
        }
    }

    pub fn sha256(value: impl Into<String>) -> Self {
        Self {
            algo: HashAlgo::Sha256,
            value: value.into(),
        }
    }

    pub fn sha512(value: impl Into<String>) -> Self {
        Self {
            algo: HashAlgo::Sha512,
            value: value.into(),
        }
    }

    /// 校验一段数据是否与期望哈希一致（大小写不敏感）。
    pub fn matches(&self, data: &[u8]) -> bool {
        hash_hex(self.algo, data).eq_ignore_ascii_case(&self.value)
    }
}

fn hash_hex(algo: HashAlgo, data: &[u8]) -> String {
    match algo {
        // sha1 与 sha2 共享 RustCrypto 的 digest::Digest trait，统一用 sha2::Digest。
        HashAlgo::Sha1 => hex::encode(Sha1::digest(data)),
        HashAlgo::Sha256 => hex::encode(Sha256::digest(data)),
        HashAlgo::Sha512 => hex::encode(Sha512::digest(data)),
    }
}

#[derive(Debug, Clone)]
pub enum Source {
    Url(String),
    Local(PathBuf),
}

impl Source {
    pub fn source_url(&self) -> String {
        match self {
            Source::Url(u) => u.clone(),
            Source::Local(p) => format!("file://{}", p.display()),
        }
    }
}

#[derive(Debug, Clone)]
pub struct DownloadTask {
    pub source: Source,
    pub dest: PathBuf,
    /// 期望哈希；None 表示不校验（仅离线演示路径）。
    pub hash: Option<HashSpec>,
    pub size: Option<u64>,
    /// 人类可读的任务标签，如 "lib:org.lwjgl:lwjgl:3.3.1"。
    pub label: String,
}

#[derive(Debug, Clone, Default)]
pub struct DownloadPlan {
    pub tasks: Vec<DownloadTask>,
}

impl DownloadPlan {
    pub fn new(tasks: Vec<DownloadTask>) -> Self {
        Self { tasks }
    }
    pub fn total_bytes(&self) -> u64 {
        self.tasks.iter().filter_map(|t| t.size).sum()
    }
}

#[derive(Debug, Clone)]
pub enum ProgressEvent {
    TaskStart { label: String },
    TaskDone { label: String, bytes: u64 },
    TaskSkipped { label: String },
    TaskFailed { label: String, error: String },
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ExecSummary {
    pub done: u32,
    pub skipped: u32,
    pub failed: u32,
    pub bytes: u64,
}

// ---------------------------------------------------------------------------
// v0.2.66 下载引擎：流式落盘 + 大文件 Range 分片并发 + 数百并发窗口
// ---------------------------------------------------------------------------

/// 大文件阈值：超过则尝试 Range 分片并发下载（单片 2-8MB、至多 64 片）。
const BIG_FILE_BYTES: u64 = 8 * 1024 * 1024;
/// 单片下限：分片不小于 2MB（控片数）。
const CHUNK_MIN_BYTES: u64 = 2 * 1024 * 1024;
/// 单文件最多分片数。
const MAX_CHUNKS: u64 = 64;
/// 单文件分片并发上限（叠加全局任务窗口后整体仍为数百并发）。
const MAX_CHUNK_PARALLEL: usize = 32;
/// 流式哈希/拷贝的读盘缓冲（1MB）。
const READ_BUF: usize = 1024 * 1024;

/// 流式计算文件哈希（分块读盘，大文件不进内存；阻塞 IO，调用方需放
/// spawn_blocking）。返回 hex 摘要。
fn hash_file_blocking(path: &Path, spec: &HashSpec) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut buf = vec![0u8; READ_BUF];
    match spec.algo {
        HashAlgo::Sha1 => {
            let mut h = Sha1::default();
            loop {
                let n = f.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                Digest::update(&mut h, &buf[..n]);
            }
            Ok(hex::encode(h.finalize()))
        }
        HashAlgo::Sha256 => {
            let mut h = Sha256::default();
            loop {
                let n = f.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                Digest::update(&mut h, &buf[..n]);
            }
            Ok(hex::encode(h.finalize()))
        }
        HashAlgo::Sha512 => {
            let mut h = Sha512::default();
            loop {
                let n = f.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                Digest::update(&mut h, &buf[..n]);
            }
            Ok(hex::encode(h.finalize()))
        }
    }
}

use std::io::Read as _;

/// 异步校验本地文件哈希（spawn_blocking 流式读盘，不占内存）。
async fn file_hash_matches(path: &Path, hash: &Option<HashSpec>) -> Result<bool> {
    let Some(spec) = hash else { return Ok(true) };
    let p = path.to_path_buf();
    let spec = spec.clone();
    let hex = tokio::task::spawn_blocking(move || hash_file_blocking(&p, &spec))
        .await
        .map_err(|e| Error::Other(format!("哈希计算任务失败：{e}")))??;
    Ok(hex.eq_ignore_ascii_case(&hash.as_ref().expect("已判空").value))
}

/// 单个 Range 分片下载：GET bytes=start-end，206 流式 seek 写入预分配文件，
/// 短读/非 206/网络错误重试 3 次。
async fn download_chunk(
    client: reqwest::Client,
    url: String,
    part: PathBuf,
    start: u64,
    end: u64,
) -> Result<()> {
    use tokio::io::{AsyncSeekExt, AsyncWriteExt};
    let want = end - start + 1;
    let mut last_err: Option<Error> = None;
    for attempt in 0..3u8 {
        if attempt > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        }
        let resp = match client
            .get(&url)
            .header(reqwest::header::RANGE, format!("bytes={start}-{end}"))
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                last_err = Some(e.into());
                continue;
            }
        };
        if resp.status() != reqwest::StatusCode::PARTIAL_CONTENT {
            last_err = Some(Error::Other(format!("分片响应非 206：{}", resp.status())));
            continue;
        }
        let mut stream = resp;
        let mut f = match tokio::fs::OpenOptions::new().write(true).open(&part).await {
            Ok(f) => f,
            Err(e) => return Err(Error::Io(e)),
        };
        if let Err(e) = f.seek(std::io::SeekFrom::Start(start)).await {
            return Err(Error::Io(e));
        }
        let mut written: u64 = 0;
        let mut io_err: Option<std::io::Error> = None;
        loop {
            match crate::mirror::next_chunk(&mut stream).await {
                Ok(Some(bytes)) => {
                    if let Err(e) = f.write_all(&bytes).await {
                        io_err = Some(e);
                        break;
                    }
                    written += bytes.len() as u64;
                }
                Ok(None) => break,
                Err(e) => {
                    last_err = Some(e);
                    break;
                }
            }
        }
        if let Some(e) = io_err {
            return Err(Error::Io(e));
        }
        if written == want {
            return Ok(());
        }
        // 不足期望长度：无网络错误时才记短读（保留真实网络错误优先）。
        if last_err.is_none() {
            last_err = Some(Error::Other(format!("分片短读：{written}/{want} 字节")));
        }
    }
    Err(last_err.unwrap_or_else(|| Error::Other("分片下载失败".into())))
}

/// 大文件 Range 分片并发下载：预分配 part 文件，按 2-8MB 切片、至多 64 片、
/// 片间至多 32 并发；任一片最终失败即整体报错（调用方回退整流候选链）。
async fn try_chunked_download(
    client: &reqwest::Client,
    url: &str,
    size: u64,
    part: &Path,
) -> Result<()> {
    use tokio::task::JoinSet;

    // Range 支持探测：0-0 探针必须回 206，且 Content-Range 总长与预期一致。
    let probe = client
        .get(url)
        .header(reqwest::header::RANGE, "bytes=0-0")
        .send()
        .await?;
    let probe = probe.error_for_status()?;
    if probe.status() != reqwest::StatusCode::PARTIAL_CONTENT {
        return Err(Error::Other("源不支持断点分片（未返回 206）".into()));
    }
    if let Some(cr) = probe
        .headers()
        .get(reqwest::header::CONTENT_RANGE)
        .and_then(|v| v.to_str().ok())
    {
        if let Some(total) = cr.rsplit('/').next().and_then(|t| t.parse::<u64>().ok()) {
            if total != size {
                return Err(Error::Other(format!("分片总长不符：{total} ≠ {size}")));
            }
        }
    }

    let chunk_len = size.div_ceil(MAX_CHUNKS).max(CHUNK_MIN_BYTES);
    let n = size.div_ceil(chunk_len);

    // 预分配目标大小（避免分片写盘时反复扩容）。
    let pf = tokio::fs::File::create(part).await?;
    pf.set_len(size).await?;
    drop(pf);

    let part = part.to_path_buf();
    let url = url.to_string();
    let mut set: JoinSet<std::result::Result<(), Error>> = JoinSet::new();
    let mut inflight = 0usize;
    let mut next = 0u64;
    let mut finished = 0u64;
    loop {
        while inflight < MAX_CHUNK_PARALLEL {
            if next >= n {
                break;
            }
            let start = next * chunk_len;
            let end = ((next + 1) * chunk_len).min(size) - 1;
            set.spawn(download_chunk(
                client.clone(),
                url.clone(),
                part.clone(),
                start,
                end,
            ));
            next += 1;
            inflight += 1;
        }
        let Some(r) = set.join_next().await else {
            break;
        };
        inflight -= 1;
        r.map_err(|e| Error::Other(format!("分片任务崩溃：{e}")))??;
        finished += 1;
        crate::eventlog::event(
            "DL",
            &format!("分片进度：{finished}/{n}（单片 {chunk_len} 字节）"),
        );
    }
    Ok(())
}

/// 增量流式哈希器：边下载边计算，省去落盘后再全盘重读一次。
enum StreamHasher {
    Sha1(Sha1),
    Sha256(Sha256),
    Sha512(Sha512),
}

impl StreamHasher {
    fn new(algo: HashAlgo) -> Self {
        match algo {
            HashAlgo::Sha1 => Self::Sha1(Sha1::default()),
            HashAlgo::Sha256 => Self::Sha256(Sha256::default()),
            HashAlgo::Sha512 => Self::Sha512(Sha512::default()),
        }
    }
    fn update(&mut self, data: &[u8]) {
        match self {
            Self::Sha1(h) => Digest::update(h, data),
            Self::Sha256(h) => Digest::update(h, data),
            Self::Sha512(h) => Digest::update(h, data),
        }
    }
    fn finalize_hex(self) -> String {
        match self {
            Self::Sha1(h) => hex::encode(h.finalize()),
            Self::Sha256(h) => hex::encode(h.finalize()),
            Self::Sha512(h) => hex::encode(h.finalize()),
        }
    }
}

/// 单候选整流流式下载（FCL `FileDownloadTask` 语义）：直发该候选 URL 不二次展开候选链，
/// 边写盘边计算哈希；若读流中途停滞/断流则立即标记该候选源冷却。
async fn stream_url_to_file(
    client: &reqwest::Client,
    url: &str,
    part: &Path,
    hash_algo: Option<HashAlgo>,
) -> Result<(u64, Option<String>)> {
    use tokio::io::AsyncWriteExt;
    let mut resp = crate::mirror::get_stream_direct(client, url).await?;
    let mut out = tokio::fs::File::create(part).await?;
    let mut hasher = hash_algo.map(StreamHasher::new);
    let mut total: u64 = 0;
    loop {
        match crate::mirror::next_chunk(&mut resp).await {
            Ok(Some(bytes)) => {
                out.write_all(&bytes).await?;
                if let Some(h) = hasher.as_mut() {
                    h.update(&bytes);
                }
                total += bytes.len() as u64;
            }
            Ok(None) => break,
            Err(e) => {
                crate::mirror::mark_host_failed(url);
                return Err(e);
            }
        }
    }
    out.flush().await?;
    Ok((total, hasher.map(StreamHasher::finalize_hex)))
}

/// 执行单个任务（v0.2.66 重写）：
/// ① 已存在 + 大小/流式哈希校验通过 -> 跳过（断点续传，不整读内存）；
/// ② 大文件（>8MB 且 size 已知）先走 Range 分片并发，失败回退候选链整流；
/// ③ 全链路流式落盘（.qz-part 原子改名），高并发下内存 O(1)；
/// ④ size + SHA 校验统一在落盘前完成。
async fn run_task(task: DownloadTask, client: reqwest::Client) -> Result<(u64, bool)> {
    // ① 断点跳过：所有已落位文件均经 .qz-part 校验后原子改名写入；
    //    已知期望 size 时，单次 stat 且长度一致直接跳过（避免数千文件反复全盘重算 SHA）；
    //    未声明 size 时退回流式哈希校验。
    if let Ok(meta) = tokio::fs::metadata(&task.dest).await {
        if meta.is_file() {
            match task.size {
                Some(expected) if meta.len() == expected => {
                    return Ok((expected, true));
                }
                Some(_) => {
                    // 长度不符（损坏/旧版本），继续重下
                }
                None => {
                    if file_hash_matches(&task.dest, &task.hash).await? {
                        return Ok((meta.len(), true));
                    }
                }
            }
        }
    }

    let part = task.dest.with_extension("qz-part");
    let _ = tokio::fs::remove_file(&part).await;
    // v0.2.66 热修：part 文件写入前必须先建父目录 —— 此前目录只在
    // verify_and_commit（下载成功后）才创建，全新 store 的首个任务
    // File::create(part) 直接「No such file or directory (os error 2)」，
    // 连锁触发中止 → 整批资产全部缺失（缺 5148 项的根因）。
    if let Some(parent) = part.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| Error::Other(crate::error::io_context(&e, parent)))?;
    }

    // 候选源按 FCL 风格健康 + 测速延迟排序（镜像优先、快源自动置顶、故障源排尾）。
    let ordered_urls = match &task.source {
        Source::Local(_) => Vec::new(),
        Source::Url(u) => crate::mirror::order_by_health(crate::mirror::candidates(u)),
    };

    // ②③ 分片快路径：size 已知且 > 阈值时，用当前最优健康候选尝试 Range 分片并发下载；
    // 校验失败则标记该候选源失败并回退到完整候选链。
    if let (Source::Url(_), Some(size)) = (&task.source, task.size) {
        if size > BIG_FILE_BYTES {
            if let Some(best_url) = ordered_urls.first() {
                match try_chunked_download(&client, best_url, size, &part).await {
                    Ok(()) => {
                        match verify_and_commit(&task, &part).await {
                            Ok(len) => {
                                crate::eventlog::event(
                                    "DL",
                                    &format!("分片下载完成：{}（{}，64 片内并发）", task.label, best_url),
                                );
                                return Ok((len, false));
                            }
                            Err(e) => {
                                crate::mirror::mark_host_failed(best_url);
                                crate::eventlog::warn(
                                    "DL",
                                    &format!("分片下载校验失败，切回候选链：{}（{e}）", task.label),
                                );
                                let _ = tokio::fs::remove_file(&part).await;
                            }
                        }
                    }
                    Err(e) => {
                        crate::eventlog::warn(
                            "DL",
                            &format!("分片下载不可用，回退整流：{}（{e}）", task.label),
                        );
                        let _ = tokio::fs::remove_file(&part).await;
                    }
                }
            }
        }
    }

    // FCL FileDownloadTask 风格候选链重试：逐候选直发，任一候选在连接/流读取/SHA 校验
    // 失败时立即标记该候选冷却并无缝切到下一候选，全部失败后再做一轮瞬态重试。
    let mut last_err: Option<Error> = None;
    for round in 0..3u8 {
        if round > 0 {
            let is_port_exhausted = last_err
                .as_ref()
                .map(|e| {
                    let msg = e.to_string();
                    msg.contains("os error 49")
                        || msg.contains("Can't assign requested address")
                        || msg.contains("EADDRNOTAVAIL")
                })
                .unwrap_or(false);
            let delay_ms = if is_port_exhausted {
                1000 * u64::from(round)
            } else {
                500 * u64::from(round)
            };
            tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
        }
        let sources: Vec<Source> = match &task.source {
            Source::Local(_) => vec![task.source.clone()],
            Source::Url(u) => crate::mirror::order_by_health(crate::mirror::candidates(u))
                .into_iter()
                .map(Source::Url)
                .collect(),
        };
        let hash_algo = task.hash.as_ref().map(|h| h.algo);
        for src in sources {
            let fetched = match &src {
                Source::Local(p) => tokio::fs::copy(p, &part)
                    .await
                    .map(|len| (len, None))
                    .map_err(Error::Io),
                Source::Url(u) => stream_url_to_file(&client, u, &part, hash_algo).await,
            };
            match fetched {
                Ok((len, precomputed_hash)) => {
                    match verify_and_commit_with_hash(&task, &part, Some(len), precomputed_hash)
                        .await
                    {
                        Ok(len) => return Ok((len, false)),
                        Err(e) => {
                            if let Source::Url(u) = &src {
                                crate::mirror::mark_host_failed(u);
                            }
                            last_err = Some(e);
                        }
                    }
                }
                Err(e) => last_err = Some(e),
            }
        }
    }
    Err(last_err.unwrap_or_else(|| Error::Other(format!("task failed: {}", task.label))))
}

/// 统一校验（size + 流式哈希）并原子落盘：通过则 .qz-part 改名到目标，
/// 失败则清理临时文件并返回带任务标签的错误。
async fn verify_and_commit(task: &DownloadTask, part: &Path) -> Result<u64> {
    verify_and_commit_with_hash(task, part, None, None).await
}

async fn verify_and_commit_with_hash(
    task: &DownloadTask,
    part: &Path,
    known_len: Option<u64>,
    precomputed_hash: Option<String>,
) -> Result<u64> {
    let len = match known_len {
        Some(l) => l,
        None => tokio::fs::metadata(part).await?.len(),
    };
    if let Some(size) = task.size {
        if len != size {
            let _ = tokio::fs::remove_file(part).await;
            return Err(Error::SizeMismatch(task.label.clone(), size, len));
        }
    }
    if let Some(spec) = &task.hash {
        let got = match precomputed_hash {
            Some(h) => h,
            None => {
                let p = part.to_path_buf();
                let s = spec.clone();
                tokio::task::spawn_blocking(move || hash_file_blocking(&p, &s))
                    .await
                    .map_err(|e| Error::Other(format!("哈希计算任务失败：{e}")))??
            }
        };
        if !got.eq_ignore_ascii_case(&spec.value) {
            let _ = tokio::fs::remove_file(part).await;
            return Err(Error::ShaMismatch(
                task.label.clone(),
                spec.value.clone(),
                got,
            ));
        }
    }
    if let Some(parent) = task.dest.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| Error::Other(crate::error::io_context(&e, parent)))?;
    }
    tokio::fs::rename(part, &task.dest).await?;
    Ok(len)
}

/// 并发执行下载计划，事件通过 mpsc 上报。返回汇总。
/// v0.2.66：每个任务级事件（开始/完成/跳过/失败）同步写入启动器事件日志；
/// 并发窗口由 settings::effective_download_concurrency() 决定（自动 64..=256，
/// 手动至 1024）——与主流启动器数百并发同量级。
pub async fn execute(
    plan: &DownloadPlan,
    client: &reqwest::Client,
    concurrency: usize,
    events: mpsc::Sender<ProgressEvent>,
) -> Result<ExecSummary> {
    use tokio::task::JoinSet;

    let concurrency = concurrency.max(1);
    crate::eventlog::event(
        "DL",
        &format!(
            "下载计划开始：{} 个任务 / {} / 并发 {concurrency}",
            plan.tasks.len(),
            crate::space::human_bytes(plan.total_bytes()),
        ),
    );
    let mut summary = ExecSummary::default();
    let mut pending: Vec<DownloadTask> = plan.tasks.clone();
    let mut final_failures: Vec<(String, String)> = Vec::new();

    // 主波次按目标并发执行；若存在瞬态失败（如 iOS/VPN 临时端口耗尽 os error 49），
    // 等待端口回收后以低并发（<= 8）自动补漏最多 2 轮，避免个别资产抖动拖垮整次安装。
    for pass in 0..3u8 {
        if pending.is_empty() {
            break;
        }
        let pass_conc = if pass == 0 {
            concurrency
        } else {
            let cooldown_ms = 1200 * u64::from(pass);
            crate::eventlog::event(
                "DL",
                &format!(
                    "低并发补漏第 {pass} 轮：{} 个待重试文件（冷却 {cooldown_ms}ms，并发 ≤ 8）",
                    pending.len()
                ),
            );
            tokio::time::sleep(std::time::Duration::from_millis(cooldown_ms)).await;
            concurrency.min(8).max(1)
        };

        let mut set: JoinSet<(DownloadTask, std::result::Result<(u64, bool), Error>)> =
            JoinSet::new();
        let mut inflight = 0usize;
        let mut iter = std::mem::take(&mut pending).into_iter();
        let mut retry_next: Vec<DownloadTask> = Vec::new();

        loop {
            while inflight < pass_conc {
                let Some(task) = iter.next() else { break };
                let label = task.label.clone();
                let _ = events
                    .send(ProgressEvent::TaskStart {
                        label: label.clone(),
                    })
                    .await;
                let client = client.clone();
                set.spawn(async move {
                    let res = run_task(task.clone(), client).await;
                    (task, res)
                });
                inflight += 1;
            }
            let Some(next) = set.join_next().await else {
                break;
            };
            inflight -= 1;
            match next {
                Ok((task, Ok((bytes, skipped)))) => {
                    let label = task.label;
                    if skipped {
                        summary.skipped += 1;
                        let _ = events.send(ProgressEvent::TaskSkipped { label }).await;
                    } else {
                        summary.done += 1;
                        summary.bytes += bytes;
                        crate::eventlog::event(
                            "DL",
                            &format!("完成：{label}（{}）", crate::space::human_bytes(bytes)),
                        );
                        let _ = events.send(ProgressEvent::TaskDone { label, bytes }).await;
                    }
                }
                Ok((task, Err(e))) => {
                    if pass < 2 {
                        crate::eventlog::warn(
                            "DL",
                            &format!("待补漏：{} —— {e}", task.label),
                        );
                        retry_next.push(task);
                    } else {
                        let label = task.label;
                        let err_msg = e.to_string();
                        crate::eventlog::warn("DL", &format!("失败：{label} —— {err_msg}"));
                        final_failures.push((label, err_msg));
                    }
                }
                Err(join_err) => {
                    let err_msg = join_err.to_string();
                    crate::eventlog::warn("DL", &format!("任务崩溃：{err_msg}"));
                    final_failures.push(("task(panic)".to_string(), err_msg));
                }
            }
        }
        pending = retry_next;
    }

    for (label, error) in final_failures {
        summary.failed += 1;
        let _ = events
            .send(ProgressEvent::TaskFailed { label, error })
            .await;
    }
    crate::eventlog::event(
        "DL",
        &format!(
            "下载计划结束：成功 {} / 跳过 {} / 失败 {}（实下 {}）",
            summary.done,
            summary.skipped,
            summary.failed,
            crate::space::human_bytes(summary.bytes),
        ),
    );
    Ok(summary)
}

/// 同步工具：校验一个本地文件哈希。
pub fn verify_file(path: &Path, expected: Option<&HashSpec>) -> Result<()> {
    let data = std::fs::read(path)?;
    let Some(spec) = expected else {
        return Ok(());
    };
    let actual = hash_hex(spec.algo, &data);
    if actual.eq_ignore_ascii_case(&spec.value) {
        Ok(())
    } else {
        Err(Error::ShaMismatch(
            path.display().to_string(),
            spec.value.clone(),
            actual,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn sha1_of(b: &[u8]) -> String {
        hash_hex(HashAlgo::Sha1, b)
    }

    #[test]
    fn hash_spec_nist_vectors_and_case_insensitive() {
        // NIST 标准测试向量：SHA-1("abc") 与 SHA-256("abc")
        let sha1_vec = "a9993e364706816aba3e25717850c26c9cd0d89d";
        let sha256_vec = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(HashSpec::sha1(sha1_vec).matches(b"abc"));
        assert!(HashSpec::sha256(sha256_vec).matches(b"abc"));
        // 大写期望值同样匹配（eq_ignore_ascii_case）
        assert!(HashSpec::sha256(sha256_vec.to_ascii_uppercase()).matches(b"abc"));
        assert!(!HashSpec::sha1(sha1_vec).matches(b"abcd"));
        // SHA-512 自一致性
        let sha512 = hash_hex(HashAlgo::Sha512, b"abc");
        assert!(HashSpec::sha512(sha512).matches(b"abc"));
    }

    #[tokio::test]
    async fn local_tasks_copy_skip_and_fail_on_bad_sha() {
        let dir = tempfile_dir("local-tasks");
        let src = dir.join("src.bin");
        let good = dir.join("good.bin");
        let good256 = dir.join("good256.bin");
        let bad = dir.join("bad.bin");
        std::fs::File::create(&src)
            .unwrap()
            .write_all(b"hello quartz")
            .unwrap();

        let plan = DownloadPlan::new(vec![
            DownloadTask {
                source: Source::Local(src.clone()),
                dest: good.clone(),
                hash: Some(HashSpec::sha1(sha1_of(b"hello quartz"))),
                size: None,
                label: "good".into(),
            },
            DownloadTask {
                source: Source::Local(src.clone()),
                dest: good256.clone(),
                hash: Some(HashSpec::sha256(hash_hex(
                    HashAlgo::Sha256,
                    b"hello quartz",
                ))),
                size: None,
                label: "good-sha256".into(),
            },
            DownloadTask {
                source: Source::Local(src.clone()),
                dest: bad.clone(),
                hash: Some(HashSpec::sha1("0000000000000000000000000000000000000000")),
                size: None,
                label: "bad".into(),
            },
        ]);

        let (tx, mut rx) = mpsc::channel(64);
        let client = reqwest::Client::new();
        let summary = execute(&plan, &client, 2, tx).await.unwrap();
        assert_eq!(summary.done, 2);
        assert_eq!(summary.failed, 1);
        assert_eq!(std::fs::read(&good).unwrap(), b"hello quartz");
        assert_eq!(std::fs::read(&good256).unwrap(), b"hello quartz");
        assert!(!bad.exists());

        // 事件流里应有一次 Done 一次 Failed。
        let mut done = false;
        let mut failed = false;
        while let Ok(ev) = rx.try_recv() {
            match ev {
                ProgressEvent::TaskDone { .. } => done = true,
                ProgressEvent::TaskFailed { .. } => failed = true,
                _ => {}
            }
        }
        assert!(done && failed);
    }

    #[tokio::test]
    async fn skips_existing_verified_file() {
        let dir = tempfile_dir("skip-existing");
        let dest = dir.join("cache.bin");
        std::fs::File::create(&dest)
            .unwrap()
            .write_all(b"stable")
            .unwrap();
        let plan = DownloadPlan::new(vec![DownloadTask {
            source: Source::Local(dir.join("whatever.bin")),
            dest: dest.clone(),
            hash: Some(HashSpec::sha1(sha1_of(b"stable"))),
            size: None,
            label: "cached".into(),
        }]);
        let (tx, _rx) = mpsc::channel(64);
        let summary = execute(&plan, &reqwest::Client::new(), 1, tx)
            .await
            .unwrap();
        assert_eq!(summary.skipped, 1);
        assert_eq!(summary.done, 0);
        assert_eq!(std::fs::read(&dest).unwrap(), b"stable");
    }

    #[tokio::test]
    async fn creates_missing_parent_dirs_before_write() {
        // v0.2.66 回归：全新 store 首个任务的目标目录不存在时，part 文件
        // 写入前必须先建目录 —— 此前报「No such file or directory (os
        // error 2)」并连锁中止整个计划（缺 5148 项资产的根因）。
        let dir = tempfile_dir("mkdir-parents");
        let src = dir.join("src.bin");
        std::fs::File::create(&src)
            .unwrap()
            .write_all(b"asset bytes")
            .unwrap();
        // 深层嵌套且完全不存在：assets/objects/ab/<sha1>（模拟资产布局）。
        let dest = dir
            .join("store")
            .join("assets")
            .join("objects")
            .join("ab")
            .join(sha1_of(b"asset bytes"));
        assert!(!dest.parent().unwrap().exists());
        let plan = DownloadPlan::new(vec![DownloadTask {
            source: Source::Local(src.clone()),
            dest: dest.clone(),
            hash: Some(HashSpec::sha1(sha1_of(b"asset bytes"))),
            size: None,
            label: "asset:first".into(),
        }]);
        let (tx, _rx) = mpsc::channel(64);
        let summary = execute(&plan, &reqwest::Client::new(), 1, tx)
            .await
            .unwrap();
        assert_eq!(summary.done, 1, "首个任务必须成功（目录自动创建）");
        assert_eq!(summary.failed, 0);
        assert_eq!(std::fs::read(&dest).unwrap(), b"asset bytes");
    }

    fn tempfile_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("qz-test-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}
