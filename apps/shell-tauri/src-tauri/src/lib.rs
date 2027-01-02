//! Quartz Tauri 壳层。
//!
//! 架构契约（方案 A）：UI（WebView/JS）只调用本文件注册的 command；
//! command 是 quartz-core 能力的薄封装，不含业务逻辑。
//!
//! 命令契约（v3 蓝图 + M0 启动接入）：
//! - `offline_login(name)`        离线登录：MD5("OfflinePlayer:"+name) -> accounts.json
//! - `get_account()`              当前选中账号
//! - `list_accounts()`            全部账号 + 选中标记
//! - `select_account(uuid)`       切换选中账号
//! - `remove_account(uuid)`       删除账号
//! - `list_versions()`            真实 manifest 版本列表（release 优先）
//! - `list_installed_versions()`  本地 versions/ 已安装版本
//! - `download_game(version_id)`  后台 spawn 完整下载管线，
//!                                经 `download://progress` 事件上报 {stage,current,total,percent,file}
//! - `get_game_dir()`             标准游戏根目录绝对路径（UI 常显）
//! - `get_env_info()`             存储诊断：根目录 + 可写性 + 存储模式 + 完整文件权限
//! - `get_permission_state()`     存储权限状态 {granted}
//! - `request_storage_permission()` 触发系统权限弹窗（授权后经 focus/visibility 重检）
//! - `reinit_storage()`           权限变化后重解析存储根 + 后台迁移旧数据
//!                                （`quartz://migrate` 事件上报迁移进度）
//! - `launch_preflight(version_id)` 启动前自检（版本/账号/Java 运行时）
//! - `get_runtime_status(java_major)` JVM pack 状态（installed/version/path）
//! - `download_runtime(java_major)` 下载 JVM 运行时 pack（`runtime://progress` 事件）
//! - `launch_game(version_id)`    M0 已接入：JRE pack + LaunchPlan 子进程启动，
//!                                `launch://log` / `launch://exit` 事件实时上报
//!                                （v0.1.8：exit 事件附日志尾部直达 UI）
//! - `stop_game()`                终止游戏进程（SIGKILL）

use base64::Engine as _;
use quartz_core::instance::DownloadProgress;
use quartz_core::renderbus::{self, DeviceCaps};
use quartz_core::{
    aggregate, auth, content, curseforge, host_arch, instance, jvmops, lwjgl, meta, model, modkit,
    modrinth, native_mods,
    paths, platform, renderers, rules, runtime, settings, RuntimeCtx,
};
use serde::Serialize;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State};

#[cfg(target_os = "android")]
mod game_bridge;

// iOS 同进程启动桥（gen/apple/Sources/QuartzIosBridge/QuartzIosBridge.m 的
// Rust 对端；无独立进程，fork 禁止，JLI_Launch 同进程分线程）。
#[cfg(target_os = "ios")]
mod ios_bridge;

mod multiplayer;

// v0.2.59：Rust 原生 MC（非 Java、无 JIT、非网页）命令桥（页面 RustMcPage）
mod rustmc_bridge;

// Sunrise 26.3 引擎安卓 NativeActivity 装载桥（2026-12-08：与 iOS embed 桥
// 并列的原生路径 —— crates/sunrise-native cdylib，链路 rustmc 同构）
mod sunrise_native_bridge;

// Sunrise 26.3 引擎进程内桥（阶段二）：iOS 专属（libsunrise_embed.a + ObjC
// 包装，不经 src-tauri 的 Rust 依赖图）。桌面/Android 返回「仅 iOS」。
#[cfg(target_os = "ios")]
mod sunrise_bridge;
#[cfg(not(target_os = "ios"))]
mod sunrise_bridge_disabled {
    // v0.2.65 CI 根修（Android run #69 实锤）：generate_handler! 对每个命令
    // 路径展开 __cmd__<name> / __tauri_command_name_<name> 查找，stub 必须
    // 同样挂 #[tauri::command] 才会生成这些伴生项 —— 否则 Android /
    // 桌面构建 E0433 `cannot find __cmd__sunrise_embed_*`。
    #[tauri::command]
    pub async fn sunrise_embed_launch() -> Result<serde_json::Value, String> {
        Err("Sunrise 引擎进程内启动仅支持 iOS".into())
    }
    #[tauri::command]
    pub fn sunrise_embed_state() -> Result<serde_json::Value, String> {
        Err("Sunrise 引擎仅支持 iOS".into())
    }
    #[tauri::command]
    pub async fn sunrise_embed_stop_cmd() -> Result<serde_json::Value, String> {
        Err("Sunrise 引擎仅支持 iOS".into())
    }
    #[tauri::command]
    pub fn sunrise_embed_key(_name: String, _pressed: bool) -> Result<(), String> {
        Err("Sunrise 引擎仅支持 iOS".into())
    }
    #[tauri::command]
    pub fn sunrise_embed_turn(_dyaw: f32, _dpitch: f32) -> Result<(), String> {
        Err("Sunrise 引擎仅支持 iOS".into())
    }
    #[tauri::command]
    pub fn sunrise_embed_scroll(_steps: f32) -> Result<(), String> {
        Err("Sunrise 引擎仅支持 iOS".into())
    }
    #[tauri::command]
    pub fn sunrise_embed_focus(_focused: bool) -> Result<(), String> {
        Err("Sunrise 引擎仅支持 iOS".into())
    }
    #[tauri::command]
    pub fn sunrise_embed_log_path() -> Result<String, String> {
        Err("Sunrise 引擎仅支持 iOS".into())
    }
}
#[cfg(target_os = "ios")]
use sunrise_bridge as sunrise_commands;
#[cfg(not(target_os = "ios"))]
use sunrise_bridge_disabled as sunrise_commands;

/// 下载并发互斥：同一时刻只允许一个下载任务。
#[derive(Default)]
pub struct AppState {
    pub(crate) downloading: Arc<std::sync::Mutex<bool>>,
    /// 运行时 pack 下载互斥。
    pub(crate) runtime_busy: Arc<std::sync::atomic::AtomicBool>,
    /// 渲染层 pack 下载互斥。
    pub(crate) renderer_busy: Arc<std::sync::atomic::AtomicBool>,
    /// LWJGL pack 下载互斥。
    pub(crate) lwjgl_busy: Arc<std::sync::atomic::AtomicBool>,
    /// 运行中的游戏进程 pid（None = 空闲）。
    pub(crate) game_pid: Arc<Mutex<Option<u32>>>,
}

// ---------------------------------------------------------------------------
// Android JNI 基础（存储解析 / 权限检测共用）
// ---------------------------------------------------------------------------

#[cfg(target_os = "android")]
pub(crate) fn with_jni<T>(f: impl FnOnce(&mut jni::JNIEnv, &jni::objects::JObject) -> Option<T>) -> Option<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let ctx = ndk_context::android_context();
        let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }.ok()?;
        let mut env = vm.attach_current_thread().ok()?;
        let context = unsafe { jni::objects::JObject::from_raw(ctx.context().cast()) };
        // 防御：清掉上游遗留的挂起异常。JNIEnv 按线程复用，任何未清理的异常都会让
        // 本闭包内的下一个 JNI 调用（甚至 Tauri 内部调用）在 CheckJNI 下直接 abort。
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
        }
        let result = f(&mut env, &context);
        // 关键：闭包内任何 JNI Err（如 NoSuchMethodError）都会把异常留在挂起态，
        // 若不清掉，下一次 NewStringUTF 等调用即触发
        // "JNI NewStringUTF called with pending exception" abort 闪退。
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
        }
        result
    }))
    .ok()
    .flatten()
}

/// 捕获并清掉当前线程挂起的 Java 异常，返回可读描述（类名 + 消息）。
/// 无挂起异常返回空串。with_jni_detailed 每次闭包返回后调用一次 ——
/// v0.2.69 实机教训：FindClass(应用自有类) 在 spawn_blocking 新 attach
/// 线程走系统 ClassLoader 必抛 ClassNotFoundException，被 .ok()? 吞成
/// 「JNI 链路异常」笼统文案，用户在 UI 与日志页都看不到真根因。
#[cfg(target_os = "android")]
pub(crate) fn java_exception_text(env: &mut jni::JNIEnv) -> String {
    if !env.exception_check().unwrap_or(false) {
        return String::new();
    }
    let mut text = "Java 异常（详情未取到）".to_string();
    // jni 0.22：exception_occurred 返回 JThrowable（非 Option）。异常的
    // toString() 一步给出「类名: 消息」（如 java.lang.ClassNotFoundException:
    // com.quartz.launcher.SunriseNativeActivity），比逐字段取更稳。
    if let Ok(ex) = env.exception_occurred() {
        if let Ok(sval) = env.call_method(&ex, "toString", "()Ljava/lang/String;", &[]) {
            if let Ok(js) = sval.l() {
                if let Ok(s) = env.get_string((&js).into()) {
                    text = format!("Java 异常：{}", String::from(s));
                }
            }
        }
    }
    let _ = env.exception_clear();
    text
}

/// with_jni 的错误透传版：闭包返回 Result<T, String>，JNI 调用失败的
/// 具体错误（含挂起 Java 异常的类名/消息）原样带到命令层 → UI 状态行 +
/// 日志页控制台可见。骨架（attach / 挂起异常防御 / catch_unwind）与
/// with_jni 逐行同构；rustmc_bridge / sunrise_native_bridge 的 launch
/// 链均用本版本（v0.2.69：错误文案必须可定位，笼统文案等于没有错误）。
#[cfg(target_os = "android")]
pub(crate) fn with_jni_detailed<T>(
    f: impl FnOnce(&mut jni::JNIEnv, &jni::objects::JObject) -> Result<T, String>,
) -> Result<T, String> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let ctx = ndk_context::android_context();
        let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }
            .map_err(|e| format!("JavaVM 获取失败：{e}"))?;
        let mut env = vm
            .attach_current_thread()
            .map_err(|e| format!("线程 attach 失败：{e}"))?;
        let context = unsafe { jni::objects::JObject::from_raw(ctx.context().cast()) };
        // 上游遗留挂起异常防御（with_jni 同款注释：CheckJNI 下直接 abort）。
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
        }
        let r = f(&mut env, &context);
        let pending = java_exception_text(&mut env);
        match r {
            Ok(v) => Ok(v),
            Err(e) => Err(if pending.is_empty() {
                e
            } else {
                format!("{e}；{pending}")
            }),
        }
    })) {
        Ok(inner) => {
            // v0.2.70：JNI 链错误同步落盘 launcher 日志（内存控制台重启即丢，
            // 用户实锤「平时的事件都不会生成启动器日志」——真机黑屏/启动失败
            // 后重启 App，日志页 launcher-*.log 直接可见全链根因）。
            if let Err(e) = &inner {
                launcher_log(&format!("JNI 链失败：{e}"));
            }
            inner
        }
        Err(_) => {
            let msg = "JNI 调用 panic（详见系统崩溃日志）";
            launcher_log(&format!("JNI 链失败：{msg}"));
            Err(msg.into())
        }
    }
}

#[cfg(target_os = "android")]
pub(crate) fn jni_file_path(env: &mut jni::JNIEnv, file: &jni::objects::JObject) -> Option<PathBuf> {
    let path = env
        .call_method(file, "getAbsolutePath", "()Ljava/lang/String;", &[])
        .ok()?
        .l()
        .ok()?;
    let s: String = env.get_string((&path).into()).ok()?.into();
    if s.is_empty() {
        None
    } else {
        Some(PathBuf::from(s))
    }
}

#[cfg(target_os = "android")]
pub(crate) fn jni_external_files_dir(
    env: &mut jni::JNIEnv,
    context: &jni::objects::JObject,
) -> Option<PathBuf> {
    use jni::objects::JValue;
    let file = env
        .call_method(
            context,
            "getExternalFilesDir",
            "(Ljava/lang/String;)Ljava/io/File;",
            &[JValue::Object(&jni::objects::JObject::null())],
        )
        .ok()?
        .l()
        .ok()?;
    if file.is_null() {
        return None;
    }
    jni_file_path(env, &file)
}

#[cfg(target_os = "android")]
pub(crate) fn jni_internal_files_dir(
    env: &mut jni::JNIEnv,
    context: &jni::objects::JObject,
) -> Option<PathBuf> {
    let file = env
        .call_method(context, "getFilesDir", "()Ljava/io/File;", &[])
        .ok()?
        .l()
        .ok()?;
    if file.is_null() {
        return None;
    }
    jni_file_path(env, &file)
}

/// 壳层 nativeLibraryDir（APK jniLibs 解包落位目录，可 exec）。
///
/// ApplicationInfo.nativeLibraryDir 直解。v0.2.66 修补用途：
/// 1. CI 以 libsunrise_prepare.so 随 APK jniLibs 分发 sunrise-prepare，
///    quartz 的 find_prepare_bin 在此目录按名查找（见 paths.rs 注）；
/// 2. 修补材料包 libsunrise_kit.tar.xz 同落位（首修前解包到 sunrise/）；
/// 3. Termux openjdk 的 libandroid-spawn.so → libc++_shared.so 依赖链
///    在此解析（java 子进程 LD_LIBRARY_PATH 兜底项）。
#[cfg(target_os = "android")]
pub(crate) fn jni_native_library_dir(
    env: &mut jni::JNIEnv,
    context: &jni::objects::JObject,
) -> Option<PathBuf> {
    let info = env
        .call_method(
            context,
            "getApplicationInfo",
            "()Landroid/content/pm/ApplicationInfo;",
            &[],
        )
        .ok()?
        .l()
        .ok()?;
    if info.is_null() {
        return None;
    }
    let dir = env
        .get_field(&info, "nativeLibraryDir", "Ljava/lang/String;")
        .ok()?
        .l()
        .ok()?;
    if dir.is_null() {
        return None;
    }
    let s: String = env.get_string((&dir).into()).ok()?.into();
    (!s.is_empty()).then(|| PathBuf::from(s))
}

// ---------------------------------------------------------------------------
// 存储权限（完整文件权限）
// ---------------------------------------------------------------------------
//
// 设计：APK 固定 targetSdk 28（Android 10 前的存储模型 + 允许 exec() 应用目录
// 内的 JVM —— Pojav/Termux 同款方案）。
//
// 授权通道按系统版本分流（MainActivity.requestStorageAccess）:
// - Android 11+（API 30+）：MANAGE_EXTERNAL_STORAGE「所有文件访问」系统设置页。
//   不走 WRITE 弹窗的原因：targetSdk<=29 应用在 Android 11+ 经弹窗授予存储权限时，
//   系统会杀掉应用进程刷新 FUSE 挂载视图 —— 用户视角即「授权后闪退」。
//   所有文件访问页授权不杀进程，返回后 focus 重检即可切换标准目录。
// - Android 10 及以下（API <= 29）：READ/WRITE_EXTERNAL_STORAGE 运行时弹窗
//   （旧存储模型，授权即时生效不杀进程）。
// 游戏文件即可放在文件管理器可见的标准目录 /storage/emulated/0/Quartz/files。

/// Android 端存储权限是否已授权（纯系统 API，不依赖 Activity 实例）。
///
/// 注意：ndk-context 给到的 context 是 **Application** 对象（不是 MainActivity），
/// 其上不存在任何自定义方法 —— 在它上面 GetMethodID("isStorageAccessGranted")
/// 必抛 NoSuchMethodError。故全部改用静态方法 / Context 自有方法：
/// - Android 11+（API 30+）：静态 Environment.isExternalStorageManager()
///   （MANAGE_EXTERNAL_STORAGE「所有文件访问」）
/// - Android 10 及以下：Context.checkSelfPermission(WRITE_EXTERNAL_STORAGE)
///   （targetSdk 28 旧存储模型，Application 即 Context，可直接调）
#[cfg(target_os = "android")]
pub(crate) fn android_storage_permission_granted() -> bool {
    use jni::objects::JValue;
    with_jni(|env, ctx| {
        let sdk = env
            .get_static_field("android/os/Build$VERSION", "SDK_INT", "I")
            .ok()?
            .i()
            .ok()?;
        if sdk >= 30 {
            let granted = env
                .call_static_method(
                    "android/os/Environment",
                    "isExternalStorageManager",
                    "()Z",
                    &[],
                )
                .ok()?
                .z()
                .ok()?;
            Some(granted)
        } else {
            let perm = env
                .new_string("android.permission.WRITE_EXTERNAL_STORAGE")
                .ok()?;
            let granted = env
                .call_method(
                    ctx,
                    "checkSelfPermission",
                    "(Ljava/lang/String;)I",
                    &[JValue::Object(&perm.into())],
                )
                .ok()?
                .i()
                .ok()?;
            // PackageManager.PERMISSION_GRANTED == 0
            Some(granted == 0)
        }
    })
    .unwrap_or(false)
}

/// 存储权限是否已授权（桌面端恒真）。
pub(crate) fn storage_permission_granted() -> bool {
    #[cfg(target_os = "android")]
    {
        android_storage_permission_granted()
    }
    #[cfg(not(target_os = "android"))]
    {
        true
    }
}

mod sections;
pub(crate) use sections::*;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // v0.2.66：启动器事件日志最先就位（此后每个事件都落 launcher-YYYYMMDD.log），
    // 崩溃证据落盘次之（panic hook 也会经事件日志留痕）。
    quartz_core::eventlog::init();
    quartz_core::eventlog::event(
        "APP",
        &format!(
            "启动器启动 v{}（{} / {}）",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH
        ),
    );
    // 崩溃证据落盘必须先于一切：setup/主线程 panic 与后续任何线程 panic 都有据可查
    install_panic_hook();
    tauri::Builder::default()
        .manage(AppState::default())
        // v0.2.59：horizon:// WebView 方案（COOP/COEP 协议伺服 + 全屏窗口）已整体
        // 拆除 —— 用户裁定「不要网页，要本地无 JIT 运行 Rust」。原生链路：
        // quartz-rustmc 引擎 crate（AOT 原生码）+ rustmc_bridge 命令组 +
        // Android NativeActivity / iOS CAMetalLayer 直渲染（见 QuartzRustMcUi.m）。
        .setup(|_app| {
            // 启动即清理失败下载的残留缓存（回收空间，断「塞满分区 → 闪退」循环），
            // 再解析真实可写存储并创建标准目录布局（诊断信息供 UI 展示）。
            cleanup_stale_partials();
            let diag = init_storage();
            // v0.2.71 黑屏/日志双报告的真正根因闭环：run() 最先
            // eventlog::init() 时根还是回退路径，init_storage 已把根切到
            // 公共/外部/内部目录 —— 此刻必须重定向事件日志句柄，否则当天
            // 全部启动器事件（启动/任务/登录/设置变更）都写进旧根文件，
            // 日志页只扫当前根，用户永远看不到（实锤「平时的事件都不会
            // 生成启动器日志」）。
            quartz_core::eventlog::reinit();
            // 启动器启动 + 存储诊断在根注入之后落盘：真实根的
            // launcher-YYYYMMDD.log 从第一行起就在日志页可见（用户裁定
            // 「就算启动器启动什么都不干都必须要有日志」）。
            launcher_log(&format!(
                "启动器启动 v{}（os={}，root={}，mode={}，layout_ok={}）",
                env!("CARGO_PKG_VERSION"),
                platform::default_hal().os().rule_name(),
                diag.root.display(),
                diag.mode,
                diag.layout_ok
            ));
            *STORAGE_DIAG.lock().expect("锁中毒") = Some(diag);
            // 参照实现 TaskSystem 1:1 接线：全局任务流变更 → task://update 事件（任务菜单侧板）
            let handle = _app.handle().clone();
            quartz_core::game::TaskSystem::global().set_notifier(Box::new(move |flow| {
                // v0.2.71：任务流事件同步落盘（下载/导入/修复/运行时/启动编排
                // 全链）——按 (id, stage, error) 去重，阶段推进与终态各记一条，
                // 防百分比高频刷新刷爆日志文件。
                static LOGGED_TASK_STAGES: std::sync::OnceLock<
                    std::sync::Mutex<std::collections::HashSet<String>>,
                > = std::sync::OnceLock::new();
                // 去掉阶段文案中的动态字节/百分比数字（如「下载引擎 12.3 MB / 66.5 MB」→「下载引擎」），
                // 避免进度刷新刷爆启动器日志文件，同时保留每次阶段切换与出错日志。
                let stage_key = flow
                    .stage
                    .find(|c: char| c.is_ascii_digit())
                    .map(|i| flow.stage[..i].trim())
                    .filter(|s| !s.is_empty())
                    .unwrap_or(flow.stage.as_str());
                let mark = format!(
                    "{}|{}|{}",
                    flow.id,
                    stage_key,
                    flow.error.as_deref().unwrap_or("")
                );
                let fresh = LOGGED_TASK_STAGES
                    .get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()))
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(mark);
                if fresh {
                    quartz_core::eventlog::event(
                        "TASK",
                        &format!(
                            "{}（{}）：stage={}{}",
                            flow.label,
                            flow.kind,
                            flow.stage,
                            flow.error
                                .as_deref()
                                .map(|e| format!("，错误={e}"))
                                .unwrap_or_default()
                        ),
                    );
                }
                let _ = handle.emit("task://update", flow);
            }));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            export_modpack_cmd,
            check_mod_updates_cmd,
            apply_mod_updates_cmd,
            preflight_mods_cmd,
            list_saves_detailed_cmd,
            backup_save_cmd,
            list_save_backups_cmd,
            restore_save_backup_cmd,
            list_save_datapacks_cmd,
            toggle_save_datapack_cmd,
            list_servers_cmd,
            add_server_cmd,
            remove_server_cmd,
            ping_server_cmd,
            get_playtime_map_cmd,
            quartz_dispatch,
            app_meta,
            renderer_advice,
            plan_offline,
            offline_login,
            get_account,
            list_accounts,
            select_account,
            remove_account,
            list_versions,
            list_installed_versions,
            download_game,
            get_game_dir,
            get_env_info,
            get_diagnostics,
            get_permission_state,
            request_storage_permission,
            reinit_storage,
            get_runtime_status,
            download_runtime,
            runtime_import_pack,
            launch_preflight,
            launch_game,
            stop_game,
            list_renderers,
            download_renderer,
            set_active_renderer,
            delete_renderer,
            get_lwjgl_status,
            download_lwjgl,
            delete_lwjgl,
            get_memory_mb,
            set_memory_mb,
            get_auto_memory,
            set_auto_memory,
            assets_status,
            repair_assets,
            list_logs,
            read_log_tail,
            export_diagnostic_bundle,
            log_event,
            log_diagnostics,
            list_loader_versions,
            install_loader_cmd,
            list_instances,
            proxy_icon,
            save_version_isolation,
            get_version_isolation_cmd,
            set_version_isolation_cmd,
            save_skip_integrity_check,
            save_game_lang_sync,
            save_telemetry_enabled,
            telemetry_bootstrap_cmd,
            save_upscale_settings,
            save_download_threads,
            get_default_skins,
            get_account_skin,
            clear_account_skin,
            set_account_skin,
            set_account_cape,
            list_skin_wardrobe_cmd,
            save_skin_wardrobe_cmd,
            delete_skin_wardrobe_cmd,
            apply_skin_wardrobe_cmd,
            fetch_mojang_skin_for_account_cmd,
            upload_microsoft_skin_cmd,
            list_microsoft_capes_cmd,
            set_microsoft_cape_cmd,
            clear_account_cape,
            import_versions_cmd,
            create_instance_cmd,
            delete_instance_cmd,
            select_instance,
            set_instance_memory,
            set_instance_renderer,
            open_external_url,
            ms_login,
            authlib_login,
            authlib_profiles,
            authlib_detect_server,
            authlib_status,
            download_authlib,
            horizon_status,
            sunrise_status,
            sunrise_needs,
            sunrise_download,
            sunrise_prepare_run,
            sunrise_one_click,
            sunrise_java_install,
            sunrise_launch,
            sunrise_get_engine,
            sunrise_set_engine,
            sunrise_get_options,
            sunrise_save_options,
            import_mrpack,
            import_modpack_bytes,
            take_pending_import,
            consume_pending_import,
            task_list,
            launch_flow,
            modrinth_search,
            modrinth_versions,
            modrinth_project,
            modrinth_install,
            curseforge_search,
            curseforge_project,
            curseforge_versions,
            curseforge_install,
            aggregate_java_search,
            aggregate_rust_search,
            native_mods_search,
            native_mods_project,
            native_mods_versions,
            native_mods_install,
            get_mirror_sources,
            set_mirror_sources,
            rename_instance_cmd,
            duplicate_instance_cmd,
            toggle_content_cmd,
            list_content_cmd,
            delete_content_cmd,
            import_content_bytes_cmd,
            read_screenshot_data,
            multiplayer_status,
            multiplayer_start_auto_scan,
            multiplayer_cancel_auto_scan,
            multiplayer_detect_lan_port,
            multiplayer_create_room,
            multiplayer_join_room,
            multiplayer_leave_room,
            multiplayer_start,
            multiplayer_stop,
            multiplayer_log_tail,
            get_settings,
            set_jvm_args_cmd,
            set_jvm_auto_tune,
            get_jvm_tune_preview,
            set_azure_client_id,
            list_crash_reports,
            read_crash_report,
            delete_crash_report,
            check_unhandled_crash,
            analyze_latest_crash,
            plugin_list,
            plugin_load_bundle,
            plugin_save_file,
            plugin_save_wasm_base64,
            plugin_import_zip_base64,
            plugin_set_enabled,
            plugin_delete,
            plugin_create_blank,
            plugin_create_sample,
            plugin_list_repo,
            plugin_install_repo,
            plugin_get_storage,
            plugin_set_storage,
            plugin_sync_backend_hooks,
            plugin_clear_backend_hooks,
            plugin_get_backend_hooks,
            plugin_detect_environments,
            plugin_get_env_config,
            plugin_save_env_config,
            plugin_register_custom_renderer,
            plugin_remove_custom_renderer,
            plugin_download_runtime,
            set_crash_analysis_enabled,
            set_verbose_logging,
            list_control_layouts,
            read_control_layout,
            write_control_layout,
            delete_control_layout,
            set_active_control_layout,
            active_control_layout,
            default_control_layout,
            import_control_layout,
            controls_resolve_for_screen,
            controls_prepare_active_for_screen,
            controls_export_raw,
            list_remote_control_repos,
            download_remote_control,
            set_sensitivity_cmd,
            // v0.2.59：Rust 原生 MC（quartz-rustmc 引擎，rustmc_bridge.rs）
            rustmc_bridge::rustmc_status,
            rustmc_bridge::rustmc_launch,
            rustmc_bridge::rustmc_stop,
            // Sunrise 引擎安卓 NativeActivity 装载（sunrise_native_bridge.rs）
            sunrise_native_bridge::sunrise_native_launch,
            sunrise_native_bridge::sunrise_native_state,
            sunrise_native_bridge::sunrise_native_stop,
            // Sunrise 引擎进程内（阶段二）
            sunrise_import_prepared,
            sunrise_commands::sunrise_embed_launch,
            sunrise_commands::sunrise_embed_state,
            sunrise_commands::sunrise_embed_stop_cmd,
            sunrise_commands::sunrise_embed_key,
            sunrise_commands::sunrise_embed_turn,
            sunrise_commands::sunrise_embed_scroll,
            sunrise_commands::sunrise_embed_focus,
            sunrise_commands::sunrise_embed_log_path,
            rustmc_bridge::rustmc_ping,
            rustmc_bridge::rustmc_scan_mods,
            rustmc_bridge::rustmc_mod_registry,
            cleaner_scan,
            cleaner_clean,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
