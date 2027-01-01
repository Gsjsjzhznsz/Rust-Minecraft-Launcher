//! 多人联机后端：EasyTier 内核下载 / 启动 / 停止 / 状态 / 日志。
//!
//! 架构（2026-11-29 实测链路后定稿，沙箱双节点 E2E PASS）：
//! - 房主（PC）跑官方 EasyTier（默认 TUN），世界「对局域网开放」；
//! - 平板侧 `easytier-core --no-tun`（免 VPN 权限）+ `--port-forward`
//!   把 `127.0.0.1:<local>` 转发进虚拟网络 → 房主虚拟 IP:游戏端口；
//! - 游戏内「直接连接」`127.0.0.1:<local>` 即可达房主（MC Java 为 TCP）。
//! - 内核 = EasyTier 官方静态链接 aarch64 二进制（v2.6.4，5.9MB），运行时
//!   下载到 runtime_dir()/multiplayer/ —— v0.2.38 修复「联机不行」：此前落
//!   game_root（/storage/emulated/0，FUSE 挂载 noexec），spawn 必报
//!   PermissionDenied；runtime_dir() 是应用私有内部目录（data 目录
//!   targetSdk 28 允许 exec，与 JVM pack 同通道）。
//!
//! 状态解析基于实测日志行：
//! - 组网成功：`new peer added peer_id=...`（每成功一个对端一行）；
//! - 转发就位：`port forward added local=... proto=TCP`；
//! - 失败：`connect to peer error dst=... error=...` / `ERROR`。

use quartz_core::instance::DownloadProgress;
use quartz_core::paths;
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use tauri::Emitter;

/// 内核版本（与下载 URL 中的 tag 一致；升级时同步改 RELEASE_TAG）。
const MP_VERSION: &str = "2.6.4";
/// EasyTier 官方发布地址（GitHub Releases，静态二进制）。
const RELEASE_TAG: &str = "v2.6.4";
const CORE_FILE: &str = "easytier-core";
const VERSION_FILE: &str = "core-version.txt";
const LOG_FILE: &str = "easytier.log";
/// 状态页返回的日志行数。
const TAIL_LINES: usize = 14;

/// 联机内核进程句柄（pid + 代次；代次防止 stop 误杀新进程）。
struct MpChild {
    pid: u32,
    generation: u64,
}

static MP_CHILD: Mutex<Option<MpChild>> = Mutex::new(None);
static MP_GENERATION: AtomicU64 = AtomicU64::new(0);
/// 内核下载互斥（与 renderer/lwjgl 下载同语义）。
static MP_BUSY: AtomicBool = AtomicBool::new(false);
/// v0.2.43：最近一次启动的联机配置（悬浮球菜单展示直连地址 127.0.0.1:<local_port> 用）。
static LAST_CFG: Mutex<Option<MpConfig>> = Mutex::new(None);

/// 联机目录（v0.2.38：runtime_dir()/multiplayer/，可 exec 的应用私有内部
/// 目录；原 game_root 落在 /storage/emulated/0 FUSE noexec 上无法启动）。
fn mp_dir() -> PathBuf {
    paths::runtime_dir().join("multiplayer")
}

fn core_path() -> PathBuf {
    mp_dir().join(CORE_FILE)
}

fn log_path() -> PathBuf {
    mp_dir().join(LOG_FILE)
}

/// EasyTier 按架构的发布包名（host_arch(): arm64/x86_64）。
fn release_zip_name() -> &'static str {
    match quartz_core::platform::host_arch() {
        "x86_64" => "easytier-linux-x86_64",
        // 官方无 arm 32 位发布包；arm 设备回退 aarch64 包（装不上时 UI 报错）。
        _ => "easytier-linux-aarch64",
    }
}

/// v0.2.41：主源收敛到本仓预发行版 runtime-assets（用户裁定「启动器各种资源的
/// 下载链接能不能就指引到仓库的预发行版，不依赖外部不稳定的链接」）——
/// easytier zip 由 scripts/assets_release.py 收进预发行版（digest 一致跳过）。
fn release_zip_url_primary() -> String {
    format!(
        "https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/download/runtime-assets/{}-{MP_VERSION}.zip",
        release_zip_name()
    )
}

/// 官方 GitHub 直链（兜底；同样经 mirror 候选链 = GH 加速代理 + 直连）。
/// v0.2.42：官方资产名带 v 前缀（easytier-linux-aarch64-v2.6.4.zip，
/// 无 v 名 404 —— 本会话 gh 代理实测），预发行版收编名不变（无 v）。
fn release_zip_url() -> String {
    format!(
        "https://github.com/EasyTier/EasyTier/releases/download/{RELEASE_TAG}/{}-{RELEASE_TAG}.zip",
        release_zip_name()
    )
}

/// 联机配置（UI 表单提交；Deserialize 供 Tauri command 参数注入）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MpConfig {
    /// 初始对端（公共中继或房主直连地址），如 tcp://public.easytier.top:11010。
    pub peer: String,
    /// 网络名称（同一网络必一致）。
    pub network_name: String,
    /// 网络密码（同一网络必一致）。
    pub network_secret: String,
    /// 房主虚拟 IP（如 10.144.144.1）。
    pub host_vip: String,
    /// 房主游戏端口（MC 25565；LAN 世界端口见房主游戏内提示）。
    pub game_port: u16,
    /// 本机监听端口（游戏内直连 127.0.0.1:<local_port>）。
    pub local_port: u16,
    /// 同时转发 UDP（Geyser/基岩互通等场景）。
    pub enable_udp: bool,
}

/// 联机状态（UI 状态行数据源）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MpStatus {
    pub core_installed: bool,
    pub core_version: Option<String>,
    pub core_path: String,
    pub running: bool,
    pub pid: Option<u32>,
    /// 已组网对端数（日志 "new peer added" 计数）。
    pub peers: usize,
    /// TCP 端口转发是否已就位。
    pub forwarded: bool,
    /// 最近一条错误行（无则 null）。
    pub error: Option<String>,
    pub log_tail: Vec<String>,
}

fn core_installed() -> bool {
    core_path().is_file()
}

fn core_version() -> Option<String> {
    std::fs::read_to_string(mp_dir().join(VERSION_FILE))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// 进程是否仍在运行（Android/Linux：/proc/<pid> 存在性）。
fn pid_alive(pid: u32) -> bool {
    std::path::Path::new(&format!("/proc/{pid}")).exists()
}

/// 单个输出流 → 日志文件（独立线程；BufWriter 行缓冲落盘）。
fn pipe_to_log<T: std::io::Read + Send + 'static>(stream: T, log: std::fs::File) {
    std::thread::spawn(move || {
        let mut w = std::io::BufWriter::new(log);
        let rd = BufReader::new(stream);
        for line in rd.lines().map_while(Result::ok) {
            let _ = writeln!(w, "{line}");
        }
    });
}

fn running_child() -> Option<u32> {
    let guard = MP_CHILD.lock().ok()?;
    let c = guard.as_ref()?;
    pid_alive(c.pid).then_some(c.pid)
}

fn read_log_lines() -> Vec<String> {
    std::fs::read_to_string(log_path())
        .map(|s| s.lines().map(|l| l.to_string()).collect())
        .unwrap_or_default()
}

/// v0.2.43：游戏内悬浮球联机菜单数据源 —— status 快照落 game_root。
/// runtime_dir 是应用私有目录 Kotlin 壳拿不到；game_root 可经既有
/// quartz-root.txt 机制解析（ControlLayoutStore 同款）。在 multiplayer_status
/// 查询、start/stop 及运行期 5s 心跳时刷新，Kotlin 侧直接读 JSON。
pub fn write_status_snapshot() {
    let s = status();
    let local_port = LAST_CFG
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|c| c.local_port));
    let v = serde_json::json!({
        "running": s.running,
        "peers": s.peers,
        "forwarded": s.forwarded,
        "error": s.error,
        "localPort": local_port,
        "updatedAt": std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
    });
    let path = paths::game_root().join("multiplayer-status.json");
    if let Ok(text) = serde_json::to_string(&v) {
        let _ = std::fs::write(path, text);
    }
}

/// 组装状态（读日志 + 进程表）。
pub fn status() -> MpStatus {
    let lines = read_log_lines();
    let peers = lines
        .iter()
        .filter(|l| l.contains("new peer added"))
        .count();
    let forwarded = lines
        .iter()
        .any(|l| l.contains("port forward added") && l.contains("proto=TCP"));
    let error = lines
        .iter()
        .rev()
        .find(|l| l.contains("ERROR") || l.contains("connect to peer error"))
        .cloned();
    MpStatus {
        core_installed: core_installed(),
        core_version: core_version(),
        core_path: core_path().to_string_lossy().into_owned(),
        running: running_child().is_some(),
        pid: running_child(),
        peers,
        forwarded,
        error,
        log_tail: lines.iter().rev().take(TAIL_LINES).rev().cloned().collect(),
    }
}

/// 配置合法性（启动前拦截，错误直达 UI）。
fn validate(cfg: &MpConfig) -> Result<(), String> {
    if cfg.peer.trim().is_empty() {
        return Err("节点地址不能为空（如 tcp://public.easytier.top:11010）".into());
    }
    if cfg.network_name.trim().is_empty() {
        return Err("网络名称不能为空".into());
    }
    if cfg.host_vip.trim().is_empty() {
        return Err("房主虚拟 IP 不能为空（如 10.144.144.1）".into());
    }
    if cfg.game_port == 0 || cfg.local_port == 0 {
        return Err("端口必须为 1-65535".into());
    }
    Ok(())
}

/// 组装内核参数（实测 E2E 同款）。
pub fn build_args(cfg: &MpConfig) -> Vec<String> {
    let mut args = vec![
        "--no-tun".to_string(),
        "--network-name".to_string(),
        cfg.network_name.trim().to_string(),
        "--network-secret".to_string(),
        cfg.network_secret.clone(),
        "-p".to_string(),
        cfg.peer.trim().to_string(),
        "--instance-name".to_string(),
        "quartz".to_string(),
        "--hostname".to_string(),
        "quartz-android".to_string(),
        "--latency-first".to_string(),
        "true".to_string(),
        "--port-forward".to_string(),
        format!(
            "tcp://127.0.0.1:{}/{}:{}",
            cfg.local_port,
            cfg.host_vip.trim(),
            cfg.game_port
        ),
    ];
    if cfg.enable_udp {
        args.push("--port-forward".to_string());
        args.push(format!(
            "udp://127.0.0.1:{}/{}:{}",
            cfg.local_port,
            cfg.host_vip.trim(),
            cfg.game_port
        ));
    }
    args
}

/// 启动内核（stdout/stderr 落日志；watcher 线程记录退出码并清句柄）。
pub fn start(cfg: &MpConfig) -> Result<(), String> {
    #[cfg(target_os = "ios")]
    {
        let _ = (&cfg,);
        return Err("iOS 受系统沙盒与 NetworkExtension 限制，暂不支持内置 EasyTier 虚拟网卡联机。".into());
    }

    validate(cfg)?;
    if running_child().is_some() {
        return Err("联机内核已在运行".into());
    }
    if !core_installed() {
        return Err("请先下载联机内核".into());
    }
    // v0.2.43：记录配置快照（悬浮球菜单 + 状态文件直连地址用）。
    if let Ok(mut guard) = LAST_CFG.lock() {
        *guard = Some(cfg.clone());
    }
    let _ = std::fs::create_dir_all(mp_dir());
    let log_file =
        std::fs::File::create(log_path()).map_err(|e| format!("日志文件创建失败：{e}"))?;

    let mut cmd = std::process::Command::new(core_path());
    cmd.args(build_args(cfg))
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| {
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            // v0.2.38：FUSE noexec（旧版本内核在 /storage/emulated/0 时）或
            // 内核损坏都会走到这里 —— 提示重新下载（新版本已落到可 exec 目录）。
            "内核无法执行（PermissionDenied）：请删除旧内核后重新下载联机内核".to_string()
        } else {
            format!("内核启动失败：{e}")
        }
    })?;
    let pid = child.id();
    let generation = MP_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    *MP_CHILD.lock().map_err(|_| "联机状态锁中毒")? = Some(MpChild { pid, generation });

    // stdout/stderr → 日志（两线程各读一行写一行；进程生命周期内运行）
    if let Some(s) = stdout {
        pipe_to_log(
            s,
            log_file
                .try_clone()
                .map_err(|e| format!("日志复用失败：{e}"))?,
        );
    }
    if let Some(s) = stderr {
        pipe_to_log(
            s,
            log_file
                .try_clone()
                .map_err(|e| format!("日志复用失败：{e}"))?,
        );
    }

    // 退出观察：记录退出码；仅当代次未变时清句柄（防误清新进程）
    std::thread::spawn(move || {
        let code = match child.wait() {
            Ok(st) => st.code().unwrap_or(-1),
            Err(_) => -1,
        };
        if let Ok(mut guard) = MP_CHILD.lock() {
            if guard.as_ref().is_some_and(|c| c.generation == generation) {
                *guard = None;
            }
        }
        if let Ok(mut f) = std::fs::OpenOptions::new().append(true).open(log_path()) {
            let _ = writeln!(f, "[quartz] 联机内核已退出（code {code}）");
        }
        // v0.2.43：退出后刷新状态文件（悬浮球菜单立即反映已停止）。
        write_status_snapshot();
    });

    // v0.2.43：立即写状态快照，并起 5s 心跳线程持续刷新
    //（游戏内悬浮球菜单无 Tauri 命令通道，只能靠文件获知组网状态）。
    write_status_snapshot();
    std::thread::spawn(|| loop {
        std::thread::sleep(std::time::Duration::from_secs(5));
        let running = MP_CHILD
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|c| pid_alive(c.pid)))
            .unwrap_or(false);
        write_status_snapshot();
        if !running {
            break;
        }
    });

    Ok(())
}

/// 停止内核（SIGKILL，与 stop_game 同语义）。
pub fn stop() -> Result<(), String> {
    #[cfg(target_os = "ios")]
    {
        return Err("iOS 暂不支持内置 EasyTier 联机。".into());
    }

    let taken = MP_CHILD.lock().map_err(|_| "联机状态锁中毒")?.take();
    match taken {
        Some(c) if pid_alive(c.pid) => {
            #[cfg(unix)]
            {
                unsafe { libc::kill(c.pid as i32, libc::SIGKILL) };
            }
            #[cfg(not(unix))]
            {
                let _ = c.pid;
            }
        }
        _ => {}
    }
    // v0.2.43：停止后刷新状态文件（悬浮球菜单立即反映已停止）。
    write_status_snapshot();
    Ok(())
}

/// 下载内核 zip（流式落盘 + 进度事件 `mp://progress`）→ 解出 easytier-core。
/// 官方发布包内路径 `easytier-linux-<arch>/easytier-core`（实测目录名按包名）。
pub async fn download_core(app: tauri::AppHandle) -> Result<(), String> {
    #[cfg(target_os = "ios")]
    {
        let _ = &app;
        return Err("iOS 受系统沙盒与 NetworkExtension 限制，暂不支持下载或运行 EasyTier 联机核心。".into());
    }

    if MP_BUSY.swap(true, Ordering::SeqCst) {
        return Err("已有联机内核下载任务正在进行".to_string());
    }
    let result = async {
        let dir = mp_dir();
        std::fs::create_dir_all(&dir).map_err(|e| format!("目录创建失败：{e}"))?;
        let zip_path = dir.join(format!("easytier-{MP_VERSION}.zip"));
        let url_primary = release_zip_url_primary();
        let url = release_zip_url();

        let client = quartz_core::meta::http_client();
        // v0.2.41：主源=本仓预发行版（easytier zip 已收进 runtime-assets），
        // 全候选失败回退官方 GitHub 直链。v0.2.39 起每段各自走镜像候选链
        //（GH 加速代理 + 直连 + 30s 流停滞检测）。
        let mut resp = None;
        let mut last_err = String::new();
        for u in [&url_primary, &url] {
            match quartz_core::mirror::get_stream(&client, u).await {
                Ok(r) => {
                    resp = Some(r);
                    break;
                }
                Err(e) => {
                    eprintln!("[quartz] 联机内核源不可用：{u}（{e}），尝试下一候选");
                    last_err = e.to_string();
                }
            }
        }
        let mut resp =
            resp.ok_or_else(|| format!("联机内核下载失败（已尝试预发行版与官方源）：{last_err}"))?;
        let total = resp.content_length().unwrap_or(0);
        let mut file =
            std::fs::File::create(&zip_path).map_err(|e| format!("临时文件创建失败：{e}"))?;
        let mut got: u64 = 0;
        while let Some(chunk) = quartz_core::mirror::next_chunk(&mut resp)
            .await
            .map_err(|e| format!("下载中断：{e}"))?
        {
            let _ = file.write_all(&chunk);
            got += chunk.len() as u64;
            if total > 0 {
                let _ = app.emit(
                    "mp://progress",
                    &DownloadProgress {
                        stage: "download".to_string(),
                        current: got,
                        total,
                        percent: (got as f64 / total as f64 * 100.0).min(100.0),
                        file: format!("easytier-core（{MP_VERSION}）"),
                        done: false,
                        error: None,
                    },
                );
            }
        }
        let _ = file.flush();

        // 解出 easytier-core（zip 内带一级目录）
        let f = std::fs::File::open(&zip_path).map_err(|e| format!("包打开失败：{e}"))?;
        let mut archive = zip::ZipArchive::new(std::io::BufReader::new(f))
            .map_err(|e| format!("包解析失败：{e}"))?;
        let mut found: Option<(usize, u64)> = None;
        for i in 0..archive.len() {
            let entry = archive
                .by_index(i)
                .map_err(|e| format!("包读取失败：{e}"))?;
            if !entry.is_dir()
                && entry.name().ends_with(CORE_FILE)
                && entry.name().rsplit('/').next() == Some(CORE_FILE)
            {
                found = Some((i, entry.size()));
                break;
            }
        }
        let Some((idx, size)) = found else {
            return Err("发布包内未找到 easytier-core".to_string());
        };
        {
            let mut entry = archive
                .by_index(idx)
                .map_err(|e| format!("包读取失败：{e}"))?;
            let out_path = core_path();
            let mut out =
                std::fs::File::create(&out_path).map_err(|e| format!("内核写入失败：{e}"))?;
            std::io::copy(&mut entry, &mut out).map_err(|e| format!("内核解压失败：{e}"))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&out_path, std::fs::Permissions::from_mode(0o755));
            }
        }
        let _ = std::fs::write(mp_dir().join(VERSION_FILE), MP_VERSION);
        let _ = std::fs::remove_file(&zip_path);
        let _ = app.emit(
            "mp://progress",
            &DownloadProgress {
                stage: "done".to_string(),
                current: size,
                total: size,
                percent: 100.0,
                file: format!("easytier-core {MP_VERSION} 就绪"),
                done: true,
                error: None,
            },
        );
        Ok(())
    }
    .await;
    MP_BUSY.store(false, Ordering::SeqCst);
    result
}

/// 联机日志尾部（分享排查用）。
pub fn log_tail(max: usize) -> Vec<String> {
    let lines = read_log_lines();
    lines.iter().rev().take(max.max(1)).rev().cloned().collect()
}
