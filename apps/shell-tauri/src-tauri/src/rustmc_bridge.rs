//! Rust MC 原生引擎（quartz-rustmc）壳层桥接层。
//!
//! v0.2.59 重做：上一版「Rust MC」页经内嵌 WebView（horizon:// 协议 +
//! COOP/COEP 头）加载 WebAssembly 引擎，用户否决 —— 改为本地原生 Rust 引擎
//! （无 JIT、无网页）：引擎 crate `quartz-rustmc` AOT 静态链接进壳层
//! （iOS，经 ObjC UI 胶水的 CAMetalLayer 渲染）；Android 上引擎是独立
//! cdylib `librustmc.so`，由 NativeActivity 经 Manifest meta-data
//! `android.app.lib_name` 自动装载，不经 Rust 命令调用。
//!
//! 本模块是引擎与 UI 之间的命令面（薄封装，业务逻辑在引擎 crate）：
//! - `rustmc_status()`        引擎状态（engine-status.json）+ 本地模组清单
//! - `rustmc_launch(cfg)`     组装冻结契约的启动配置写 launch.json 并拉起引擎
//!                            （Android：JNI Intent 拉起 NativeActivity；
//!                             iOS：ObjC 胶水建 Metal 层后 rustmc_ios_start；
//!                             桌面：明确报「仅支持 Android/iOS」）
//! - `rustmc_stop()`          停止引擎（iOS 主通道；Android 随 Activity 返回
//!                            键自毁，桌面无事可做）
//! - `rustmc_ping(server)`    SLP 直连测速（v1 仅测速，完整进服协议下版）
//! - `rustmc_scan_mods()`     mods-inbox 内 *.hmod/*.smod 装入 mods/
//! - `rustmc_mod_registry()`  模组市场索引（Sunrise v2）原样透传
//!
//! 主线程集成项（本文件不负责）：
//! - lib.rs：`mod rustmc_bridge;` + invoke_handler 注册上述 6 个命令；
//! - gen/android/app/src/main/AndroidManifest.xml：NativeActivity 声明；
//! - gen/apple/project.yml：sources 为目录通配（path: Sources），
//!   QuartzRustMcUi.m 放入 Sources/QuartzIosBridge/ 即自动入编译。
//!
//! 路径纪律：全部经 quartz_core::paths::game_root() 派生，禁止手拼；
//! 数据一律落 <game_root>/rustmc/，不碰 std::env::temp_dir。
//!
//! 引擎冻结 C ABI 契约（crates/quartz-rustmc，lib 名 quartz_rustmc）：
//! ```text
//! rustmc_ios_start(view: *mut c_void, cfg_json: *const c_char,
//!                  out_err: *mut c_char, out_err_len: c_int) -> c_int   （iOS）
//! rustmc_ios_stop() -> c_int                                          （iOS）
//! rustmc_slp_ping(host_json: *const c_char, out_json: *mut c_char,
//!                 out_len: c_int) -> c_int                            （全平台）
//! ```
//! 启动配置 JSON（壳层生成，键序无关）：
//! ```text
//! {"data_dir":"<game_root>/rustmc","seed":<u64>,
//!  "render_distance":<u32>,"backend":"auto|vulkan|gles|metal",
//!  "nickname":"<str>","sensitivity":<f64>,"server":null}
//! （v1 引擎资源内置：程序化材质 + 内嵌中文字形图集，无需外部资产包。）
//! ```
//! 引擎每秒原子覆写 <data_dir>/engine-status.json：
//! ```text
//! {"state":"initing|running|stopped|error","backend":"...","fps":60.0,
//!  "chunks_loaded":49,"chunks_pending":0,"error":null,"uptime_s":12.3}
//! ```

use serde_json::json;
use std::path::PathBuf;
use tauri::AppHandle;

// ---------------------------------------------------------------------------
// 引擎 C ABI（冻结契约）
// ---------------------------------------------------------------------------

// SLP 直连测速：全平台导出的冻结 C ABI。选 C ABI 而非内部 pub fn ——
// 契约只冻结 ABI 形参，pub fn 签名不受冻结保证（rustmc_launch 的 iOS
// 分支同理）。Android 上壳层链接的 rlib 副本与 NativeActivity 装载的
// librustmc.so 是两份独立实例，壳层进程内直调不会与引擎实例串状态。
// 旧版 quartz-rustmc / librustmc.so 已退役；当前 Rust MC 统一使用 Sunrise 26.3 引擎。

// ---------------------------------------------------------------------------
// 路径与文件 helpers（quartz-core paths 唯一权威派生）
// ---------------------------------------------------------------------------

/// Rust MC 数据目录：<game_root>/rustmc（launch.json / engine-status.json /
/// mods/ / mods-inbox/）。
fn data_dir() -> PathBuf {
    quartz_core::paths::game_root().join("rustmc")
}

/// 读引擎状态文件（引擎每秒原子覆写）。不存在 / 损坏 → state:"stopped"
/// （UI 视角：引擎未在运行，engine-status.json 是运行态唯一事实来源）。
///
/// v0.2.62 陈旧自愈：state=running/initing 但文件 >6s 未被续写（引擎
/// 心跳节拍 ≤1s，含暂停/慢启动路径的全覆盖心跳）→ 引擎已死/被杀/卡死，
/// 运行态不可信 → 返回 stopped。此前进程被杀（或引擎卡死）后文件永远
/// 停在 running，UI 永远显示「运行中」：停止按钮点了无数次无效、启动
/// 按钮根本不渲染 —— 即真机「无法停止且无法再启动」的直接根因。
fn read_engine_status() -> serde_json::Value {
    let path = data_dir().join("engine-status.json");
    let value = std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .unwrap_or_else(|| json!({ "state": "stopped" }));
    let state = value.get("state").and_then(|s| s.as_str());
    if matches!(state, Some("running") | Some("initing")) {
        let fresh = std::fs::metadata(&path)
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.elapsed().ok())
            .map(|age| age < std::time::Duration::from_secs(6))
            .unwrap_or(false);
        if !fresh {
            return json!({
                "state": "stopped",
                "backend": value.get("backend").cloned().unwrap_or(json!("unknown")),
                "fps": 0.0,
                "chunks_loaded": 0,
                "chunks_pending": 0,
                "error": serde_json::Value::Null,
                "uptime_s": 0.0,
            });
        }
    }
    value
}

/// 列目录下普通文件名（mods 清单；子目录与不可读项忽略，名字排序稳定）。
fn list_dir_file_names(dir: &std::path::Path) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            if entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
                out.push(entry.file_name().to_string_lossy().into_owned());
            }
        }
    }
    out.sort();
    out
}

/// 随机种子兜底：纳秒时间戳（UI 留空 = 每次启动不同世界）。
fn random_seed() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
}

/// 组装冻结契约的启动配置 JSON。cfg（UI 设置区透传）字段缺省 / 非法时逐项
/// 取默认并钳制，任何分支都不 panic：
/// - seed：UI 未传/解析不出 → 随机（接受 u64 数字或纯数字字符串）；
/// - render_distance：4..=16 钳制（默认 8）；
/// - backend：白名单 auto|vulkan|gles|metal（默认 auto）；
/// - sensitivity：0.2..=3.0 钳制（默认 1.0）；
/// - nickname：空串回退 Steve；
/// - server：联机区地址（非空才带，null = 单机）。
fn build_launch_cfg(cfg: &serde_json::Value) -> serde_json::Value {
    let seed = cfg.get("seed").and_then(|v| {
        v.as_u64()
            .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
    });
    let render_distance = cfg
        .get("render_distance")
        .and_then(|v| v.as_u64())
        .map(|v| v.clamp(4, 16) as u32)
        .unwrap_or(8);
    let backend = cfg
        .get("backend")
        .and_then(|v| v.as_str())
        .filter(|s| matches!(*s, "auto" | "vulkan" | "gles" | "metal"))
        .unwrap_or("auto")
        .to_string();
    let nickname = cfg
        .get("nickname")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Steve")
        .to_string();
    let sensitivity = cfg
        .get("sensitivity")
        .and_then(|v| v.as_f64())
        .map(|v| v.clamp(0.2, 3.0))
        .unwrap_or(1.0);
    let server = cfg
        .get("server")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);

    json!({
        "data_dir": data_dir(),
        "seed": seed.unwrap_or_else(random_seed),
        "render_distance": render_distance,
        "backend": backend,
        "nickname": nickname,
        "sensitivity": sensitivity,
        "server": server,
    })
}

// ---------------------------------------------------------------------------
// 命令：状态
// ---------------------------------------------------------------------------

/// Rust MC 页状态卡数据源：引擎状态（engine-status.json 原样字段）+ 本地
/// 模组清单。engine-status.json 不存在时 engine.state = "stopped"。
#[tauri::command]
pub fn rustmc_status() -> serde_json::Value {
    let engine = read_engine_status();
    // v0.2.70：读到 error/failed 状态时去重落盘 launcher 日志（GPU 重建失败
    // /引擎错误等黑屏根因，重启 App 后日志页 launcher-*.log 直接可见）。
    {
        let state = engine["state"].as_str().unwrap_or("");
        let error = engine["error"].as_str().unwrap_or("");
        if (state == "error" || state == "failed") && !error.is_empty() {
            use std::sync::Mutex;
            use std::sync::OnceLock;
            static LAST: OnceLock<Mutex<String>> = OnceLock::new();
            let last = LAST.get_or_init(|| Mutex::new(String::new()));
            let mut g = last.lock().unwrap_or_else(|e| e.into_inner());
            if *g != error {
                *g = error.to_owned();
                crate::launcher_log(&format!("Rust MC 引擎状态 {state}：{error}"));
            }
        }
    }
    let mods = list_dir_file_names(&data_dir().join("mods"));
    json!({
        "engine": engine,
        "mods": mods,
    })
}

// ---------------------------------------------------------------------------
// 命令：启动 / 停止
// ---------------------------------------------------------------------------

/// 启动 Rust MC 原生引擎（Android = NativeActivity，iOS = 同进程引擎线程）。
#[tauri::command]
pub async fn rustmc_launch(app: AppHandle, cfg: serde_json::Value) -> Result<(), String> {
    // 公共前置：组装配置 + 落盘 <game_root>/rustmc/launch.json（引擎读 &
    // UI 排查共用一份事实；目录不存在则建，已存在直接覆写）。
    let body = serde_json::to_string(&build_launch_cfg(&cfg))
        .map_err(|e| format!("启动配置序列化失败：{e}"))?;
    let dir = data_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建 rustmc 数据目录失败：{e}"))?;
    std::fs::write(dir.join("launch.json"), &body)
        .map_err(|e| format!("写入 launch.json 失败：{e}"))?;

    // 引擎拉起放 blocking 线程：iOS 侧 dispatch_sync 主线程建 Metal 层 +
    // 引擎建 wgpu Surface 是重活，Android 侧 JNI 调用也不该卡 IPC/async
    // 运行时（与 horizon_download 的 spawn 用法同源）。
    let launch = tauri::async_runtime::spawn_blocking(move || {
        #[cfg(target_os = "android")]
        {
            let _ = &app;
            android_launch(&body)
        }
        #[cfg(target_os = "ios")]
        {
            let _ = &app;
            ios_launch(&body)
        }
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        {
            let _ = &app;
            let _ = &body;
            Err("Rust MC 原生引擎仅支持 Android/iOS（桌面壳层无原生引擎）".into())
        }
    })
    .await;
    // v0.2.70：启动事件/失败根因落盘 launcher 日志（与 sunrise 链同款）。
    let launch = match &launch {
        Ok(Ok(_)) => {
            crate::launcher_log("Rust MC 原生引擎启动：装载链已发出");
            launch
        }
        Ok(Err(e)) => {
            crate::launcher_log(&format!("Rust MC 原生引擎启动失败：{e}"));
            launch
        }
        Err(e) => {
            crate::launcher_log(&format!("Rust MC 原生引擎启动失败（调度层）：{e}"));
            launch
        }
    };
    // v0.2.72：引擎状态后台轮询落盘（与 sunrise 链同款）—— 引擎状态变化
    //（initing/running/stopped/错误文案）黑屏期间无人读状态卡，后台 1s 一读
    // engine-status.json，变化即落盘；黑屏排障时序闭环。
    #[cfg(target_os = "android")]
    std::thread::spawn(watch_rustmc_engine_status);
    launch.map_err(|e| format!("启动任务调度失败：{e}"))?
}

/// Rust MC 引擎状态后台轮询（v0.2.72，Android）：1s 一读
/// <game_root>/rustmc/engine-status.json，状态/错误变化即落盘 launcher log；
/// 终止：stopped 终态连续 5s 或 300s 上限（read_engine_status 的 6s 陈旧
/// 自愈口径 —— 文件停更即视为引擎已死）。
#[cfg(target_os = "android")]
fn watch_rustmc_engine_status() {
    use std::sync::Mutex;
    use std::sync::OnceLock;
    static LAST_LOGGED: OnceLock<Mutex<(String, String)>> = OnceLock::new();
    let last = LAST_LOGGED.get_or_init(|| Mutex::new((String::new(), String::new())));
    let started = std::time::Instant::now();
    let mut stopped_since: Option<std::time::Instant> = None;
    loop {
        if started.elapsed() > std::time::Duration::from_secs(300) {
            crate::launcher_log("Rust MC 引擎状态轮询 300s 上限到，退出");
            return;
        }
        let path = data_dir().join("engine-status.json");
        let st = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .unwrap_or_else(|| serde_json::json!({ "state": "stopped" }));
        let state = st["state"].as_str().unwrap_or("stopped").to_owned();
        let error = st["error"].as_str().unwrap_or("").to_owned();
        let elapsed = started.elapsed().as_secs();
        {
            let mut g = last.lock().unwrap_or_else(|e| e.into_inner());
            if *g != (state.clone(), error.clone()) {
                *g = (state.clone(), error.clone());
                if error.is_empty() {
                    crate::launcher_log(&format!(
                        "Rust MC 引擎状态 → {state}（启动后 {elapsed}s）"
                    ));
                } else {
                    crate::launcher_log(&format!("Rust MC 引擎状态 → {state}：{error}"));
                }
            }
        }
        // stopped 连续 5s（陈旧自愈同口径）→ 引擎已退出，轮询收尾。
        if state == "stopped" {
            let since = *stopped_since.get_or_insert(std::time::Instant::now());
            if since.elapsed() > std::time::Duration::from_secs(5) {
                return;
            }
        } else {
            stopped_since = None;
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
}

/// Android 启动链（cfg 已写 <game_root>/rustmc/launch.json 之后执行）：
/// ① launch.json 镜像进 filesDir（NativeActivity 的 internal_data_path 同源，
///    公共目录 FUSE 可见性随 ROM/授权状态波动，内部私有目录是引擎唯一可靠
///    入口）；② 构造 Intent(android.app.NativeActivity) + NEW_TASK flag，
///    startActivity 拉起。引擎本体不经壳层调用：NativeActivity onCreate 时
///    经 Manifest meta-data android.app.lib_name=rustmc 自动
///    System.loadLibrary("rustmc") 装载引擎 cdylib 并启动引擎线程。
///
/// v0.2.69 重写（与 sunrise_native_bridge::android_launch 逐条同构）：
/// 错误 .ok()? 全吞 → 笼统文案无可见根因；改为 with_jni_detailed 全链
/// map_err 透传 + ClassLoader.loadClass 统一装载（framework 类经
/// PathClassLoader 委托链可达，任何线程正确；与 sunrise 链代码同款，
/// 排查体验一致）。
#[cfg(target_os = "android")]
fn android_launch(_cfg_json: &str) -> Result<(), String> {
    Err("旧版 Rust MC 引擎（librustmc.so）已移除，请使用 Sunrise 26.3 引擎启动".into())
}

#[cfg(target_os = "ios")]
fn ios_launch(_cfg_json: &str) -> Result<(), String> {
    Err("旧版 Rust MC 引擎（quartz-rustmc）已移除，请使用 Sunrise 26.3 引擎启动".into())
}

#[tauri::command]
pub async fn rustmc_stop(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        #[cfg(target_os = "ios")]
        {
            let _ = &app;
            Ok(())
        }
        #[cfg(target_os = "android")]
        {
            let _ = &app;
            Ok(())
        }
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        {
            let _ = &app;
            Ok(())
        }
    })
    .await
    .map_err(|e| format!("停止任务调度失败：{e}"))?
}

// ---------------------------------------------------------------------------
// 命令：联机测速
// ---------------------------------------------------------------------------

/// host:port 解析（缺省端口 25565）。兼容 `host`、`host:25565`、
/// `[2001:db8::1]:25565`（IPv6 带括号）；裸 IPv6 无括号不猜，返回 None
/// 让上层报格式错误（避免 "::1" 被切成 "::"/"1"）。
fn parse_host_port(input: &str) -> Option<(String, u16)> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }
    // IPv6：[addr] 或 [addr]:port
    if let Some(rest) = s.strip_prefix('[') {
        let end = rest.find(']')?;
        let host = rest.get(..end)?.to_string();
        if host.is_empty() {
            return None;
        }
        let port = rest[end + 1..]
            .strip_prefix(':')
            .and_then(|p| p.parse().ok())
            .unwrap_or(25565);
        return Some((host, port));
    }
    match s.rsplit_once(':') {
        Some((host, port_str)) => {
            if host.contains(':') || host.is_empty() || port_str.is_empty() {
                return None;
            }
            let port = port_str.parse::<u16>().ok()?;
            Some((host.to_string(), port))
        }
        None => Some((s.to_string(), 25565)),
    }
}

/// SLP 直连测速：host:port → 引擎 C ABI 出 JSON（版本 / 延迟 / 人数 / MOTD，
/// UI 中文标签渲染）。v1 仅测速不进服 —— 完整协议在后续版本（页面同步标注）。
/// C ABI 是阻塞 TCP 调用（引擎内带超时），放 blocking 线程防卡 IPC。
#[tauri::command]
pub async fn rustmc_ping(server: String) -> Result<serde_json::Value, String> {
    let (host, port) = parse_host_port(&server)
        .ok_or_else(|| "地址格式应为 host:port（如 mc.example.com:25565）".to_string())?;
    let _ = (host, port);
    Err("旧版 Rust MC SLP 测速已随 librustmc 移除，请使用联机页测速".into())
}

// ---------------------------------------------------------------------------
// 命令：模组
// ---------------------------------------------------------------------------

/// 扫描安装：mods-inbox 内 *.hmod/*.smod 移入 mods/（重名覆盖 = 重装语义）。
/// 返回 {installed:[文件名], skipped:[...]}：
/// - installed：成功移入的文件名；
/// - skipped：非模组扩展名（原位保留，不误吞用户随手放的其他文件）与
///   移动失败条目（rename 跨挂载点 EXDEV 时回退 copy+remove 仍失败才计入）。
#[tauri::command]
pub fn rustmc_scan_mods() -> Result<serde_json::Value, String> {
    let base = data_dir();
    let inbox = base.join("mods-inbox");
    let mods = base.join("mods");
    std::fs::create_dir_all(&inbox).map_err(|e| format!("创建 mods-inbox 目录失败：{e}"))?;
    std::fs::create_dir_all(&mods).map_err(|e| format!("创建 mods 目录失败：{e}"))?;

    let mut installed: Vec<String> = Vec::new();
    let mut skipped: Vec<String> = Vec::new();
    let entries = std::fs::read_dir(&inbox).map_err(|e| format!("读取 mods-inbox 失败：{e}"))?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let ext = entry
            .path()
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase());
        if !matches!(ext.as_deref(), Some("hmod") | Some("smod")) {
            skipped.push(name);
            continue;
        }
        let dest = mods.join(&name);
        match std::fs::rename(entry.path(), &dest) {
            Ok(()) => installed.push(name),
            Err(_) => match std::fs::copy(entry.path(), &dest)
                .and_then(|_| std::fs::remove_file(entry.path()))
            {
                Ok(()) => installed.push(name),
                Err(e) => skipped.push(format!("{name}（移动失败：{e}）")),
            },
        }
    }
    Ok(json!({ "installed": installed, "skipped": skipped }))
}

/// 模组市场索引 URL（Sunrise 官方 v2，原样透传不做二次加工）。
const RUSTMC_REGISTRY_URL: &str = "https://sunrise-org.github.io/sunrise-mods/v2/index.json";

/// 模组市场列表：GET Sunrise v2 index.json（总超时 15s）原样透传。
/// v1 只浏览不下载 —— 条目带 url 时 UI 亦仅展示「手动下载放入 mods-inbox」
/// 指引（应用内下载安装的自动化在后续版本，避免超范围）。
#[tauri::command]
pub async fn rustmc_mod_registry() -> Result<serde_json::Value, String> {
    // 与 auth_client 同款：连接超时 + 总超时双保险，弱网下任何失败都变成
    // 可见的报错而不是无限挂起。
    let client = reqwest::Client::builder()
        .user_agent("Quartz/0.1.0 (Rust Minecraft Launcher)")
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| format!("HTTP 客户端构建失败：{e}"))?;
    let text = client
        .get(RUSTMC_REGISTRY_URL)
        .send()
        .await
        .map_err(|e| format!("模组市场不可达（检查网络后重试）：{e}"))?
        .text()
        .await
        .map_err(|e| format!("模组市场响应读取失败：{e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("模组市场索引不是合法 JSON：{e}"))
}
