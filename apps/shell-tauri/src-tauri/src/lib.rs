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
    downloading: Arc<std::sync::Mutex<bool>>,
    /// 运行时 pack 下载互斥。
    runtime_busy: Arc<std::sync::atomic::AtomicBool>,
    /// 渲染层 pack 下载互斥。
    renderer_busy: Arc<std::sync::atomic::AtomicBool>,
    /// LWJGL pack 下载互斥。
    lwjgl_busy: Arc<std::sync::atomic::AtomicBool>,
    /// 运行中的游戏进程 pid（None = 空闲）。
    game_pid: Arc<Mutex<Option<u32>>>,
}

// ---------------------------------------------------------------------------
// Android JNI 基础（存储解析 / 权限检测共用）
// ---------------------------------------------------------------------------

#[cfg(target_os = "android")]
fn with_jni<T>(f: impl FnOnce(&mut jni::JNIEnv, &jni::objects::JObject) -> Option<T>) -> Option<T> {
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
fn java_exception_text(env: &mut jni::JNIEnv) -> String {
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
fn with_jni_detailed<T>(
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
fn jni_file_path(env: &mut jni::JNIEnv, file: &jni::objects::JObject) -> Option<PathBuf> {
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
fn jni_external_files_dir(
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
fn jni_internal_files_dir(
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
fn jni_native_library_dir(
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
fn android_storage_permission_granted() -> bool {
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
fn storage_permission_granted() -> bool {
    #[cfg(target_os = "android")]
    {
        android_storage_permission_granted()
    }
    #[cfg(not(target_os = "android"))]
    {
        true
    }
}

/// 权限状态查询。
#[tauri::command]
fn get_permission_state() -> serde_json::Value {
    json!({ "granted": storage_permission_granted() })
}

/// 申请完整文件权限：Android 11+ 跳系统「所有文件访问」设置页（授权不杀进程），
/// Android 10- 触发运行时弹窗。结果不通过本命令返回：UI 在 focus/visibilitychange
/// 时重新查询状态（回到应用后自动重检）。
#[tauri::command]
fn request_storage_permission() -> Result<bool, String> {
    #[cfg(target_os = "android")]
    {
        // MainActivity 伴生对象静态方法（GetStaticMethodID，不依赖接收对象类型）：
        // 内部持有当前 Activity 实例，按系统版本分流（11+「所有文件访问」设置页 /
        // 10- 运行时弹窗）。此前直接在 ndk-context 的 Application 对象上调实例方法
        // requestStorageAccess —— 其上查无此方法，NoSuchMethodError 未清理即 abort。
        let via_kotlin = with_jni(|env, ctx| {
            use jni::objects::JClass;
            use jni::objects::JValue;
            // 注意：FindClass 在 AttachCurrentThread 的原生线程上走系统类加载器，
            // 解析不到 APK 内的应用类；必须经 context.getClassLoader().loadClass()
            // 显式解析壳层 MainActivity（Application 即 Context，链路稳定）。
            let loader = env
                .call_method(ctx, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])
                .ok()?
                .l()
                .ok()?;
            let name = env.new_string("com.quartz.launcher.MainActivity").ok()?;
            let cls_obj = env
                .call_method(
                    &loader,
                    "loadClass",
                    "(Ljava/lang/String;)Ljava/lang/Class;",
                    &[JValue::Object(&name.into())],
                )
                .ok()?
                .l()
                .ok()?;
            let cls = JClass::from(cls_obj);
            env.call_static_method(&cls, "requestStorageAccessStatic", "()V", &[])
                .ok()?;
            Some(())
        });
        if via_kotlin.is_some() {
            return Ok(true);
        }
        // 到这里说明 JNI 链路本身异常（with_jni 已清异常）；给用户明确的手动指引。
        Err(
            "无法唤起系统权限界面。请手动授予：系统设置 → 应用 → Quartz → 权限 → 所有文件访问权限"
                .to_string(),
        )
    }
    #[cfg(not(target_os = "android"))]
    {
        Ok(true)
    }
}

/// Android 方向切换：进入游戏 → 横屏，游戏退出 → 竖屏。
/// 与权限申请同链路（MainActivity 伴生对象静态方法转发到当前 Activity 实例；
/// ndk-context 的 context 是 Application，其上无实例方法）。失败静默：
/// 方向切换绝不阻塞/中止游戏启动。
/// v0.1.5：主链路改由 showGameSurfaceStatic/hideGameSurfaceStatic 承担，保留备用。
#[cfg_attr(target_os = "android", allow(dead_code))]
#[cfg(target_os = "android")]
fn android_set_orientation(landscape: bool) {
    let ok = with_jni(|env, ctx| {
        use jni::objects::{JClass, JValue};
        let loader = env
            .call_method(ctx, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])
            .ok()?
            .l()
            .ok()?;
        let name = env.new_string("com.quartz.launcher.MainActivity").ok()?;
        let cls_obj = env
            .call_method(
                &loader,
                "loadClass",
                "(Ljava/lang/String;)Ljava/lang/Class;",
                &[JValue::Object(&name.into())],
            )
            .ok()?
            .l()
            .ok()?;
        let cls = JClass::from(cls_obj);
        env.call_static_method(
            &cls,
            "setGameOrientationStatic",
            "(Z)V",
            &[JValue::Bool(u8::from(landscape))],
        )
        .ok()?;
        Some(())
    });
    if ok.is_none() {
        eprintln!("[quartz] 方向切换 JNI 调用失败（忽略，不影响启动）");
    }
}

// ---------------------------------------------------------------------------
// Android 存储解析（error13 / os error 13 = EACCES 根因修复 + 权限分级）
// ---------------------------------------------------------------------------

/// 存储诊断信息（启动时确定，UI 经 get_env_info 展示）。
#[derive(Debug, Clone)]
pub struct StorageDiag {
    pub mode: &'static str,
    pub root: PathBuf,
    pub layout_ok: bool,
    pub layout_error: Option<String>,
}

static STORAGE_DIAG: Mutex<Option<StorageDiag>> = Mutex::new(None);

/// 迁移互斥：焦点/可见性事件可能连续触发多次 reinit_storage，防止并发重复拷贝。
static MIGRATING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Android 平台解析真实可写目录；ndk-context 未初始化等异常一律回退硬编码路径。
///
/// 优先级（与授权状态联动）：
/// 1. 已授权完整文件权限 -> 公共标准目录 /storage/emulated/0/Quartz/files（可见、卸载不丢）
/// 2. 应用外部私有目录（getExternalFilesDir，可浏览，卸载丢失）
/// 3. 应用内部私有目录（getFilesDir，必定可写）
#[cfg(target_os = "android")]
fn resolve_android_root() -> (PathBuf, &'static str) {
    if storage_permission_granted() {
        let public = PathBuf::from("/storage/emulated/0/Quartz/files");
        if std::fs::create_dir_all(&public).is_ok() {
            return (public, "public");
        }
        eprintln!("[quartz] 公共标准目录创建失败，回退应用私有目录");
    }
    let result = with_jni(|env, context| {
        // 外部私有目录（用户可用文件管理器查看 .minecraft）
        if let Some(p) = jni_external_files_dir(env, context) {
            return Some((p, "external"));
        }
        // 内部私有目录（必定可写）
        jni_internal_files_dir(env, context).map(|p| (p, "internal"))
    });
    result.unwrap_or_else(|| {
        (
            PathBuf::from(format!(
                "/storage/emulated/0/Android/data/{}/files",
                paths::ANDROID_PACKAGE_ID
            )),
            "fallback",
        )
    })
}

/// Android 内部私有目录（Context.getFilesDir()，任何设备必定可写；exec 可用）。
#[cfg(target_os = "android")]
fn resolve_android_internal() -> Option<PathBuf> {
    with_jni(|env, context| jni_internal_files_dir(env, context))
}

/// 初始化游戏根目录与 JVM pack 目录并创建标准布局；返回诊断信息。
fn init_storage() -> StorageDiag {
    #[cfg(target_os = "android")]
    let (root, mode) = resolve_android_root();
    // iOS：沙盒内标准根（paths::game_root 的 iOS 回退分支 = Documents/quartz-game；
    // UIFileSharingEnabled 已对文件 App 暴露 Documents，整合包/JRE 可从任意位置导入）。
    // 沙盒天然可写且无 Android 的权限分级，无需回退链。
    #[cfg(target_os = "ios")]
    let (root, mode) = (paths::game_root(), "ios-sandbox");
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    let (root, mode) = (paths::game_root(), "desktop");

    // ---- v0.2.59 iOS：root 权威化 + 嵌套污染自愈（必须先于 set_runtime_root）----
    // root 规范化：NSSearchPathForDirectoriesInDomains 直解 Documents（ObjC
    // 权威接口，paths::ios_documents_dir），game_root 的 HOME 拼接结果仅作
    // ObjC 桥缺席时兜底 —— 旧版本正是 HOME 拼接 + 剖前缀再 join 落出了
    // 嵌套树（Documents/Data/Application/<旧容器>/Documents/quartz-game）。
    #[cfg(target_os = "ios")]
    let root = paths::ios_documents_dir()
        .map(|d| d.join("quartz-game"))
        .unwrap_or(root);
    // 嵌套垃圾自愈迁移（Documents/Data 垃圾树 -> 规范根 .minecraft）；
    // 迁移发生时 mode 换 ios-sandbox-migrated，UI/装机日志可判。
    #[cfg(target_os = "ios")]
    let mode = if ios_migrate_nested_junk(&root) {
        "ios-sandbox-migrated"
    } else {
        mode
    };

    let _ = paths::set_runtime_root(root.clone());
    let mut layout = paths::ensure_layout();
    // v0.2.41：game_root 落一份到内部 filesDir（quartz-root.txt）—— Kotlin 侧
    //（GameControls 控件布局 / GameView 灵敏度）与 Rust 侧必须读同一目录，
    // 授权路径/内部回退两种模式都从这份记录解析，防双源漂移。
    // （resolve_android_internal 仅 Android 存在；iOS/桌面由 cfg 排除，
    //  iOS 侧的对等锚点是 QUARTZ_JRES_ROOT env——见下方 iOS 块。）
    #[cfg(target_os = "android")]
    if let Some(internal) = resolve_android_internal() {
        let _ = std::fs::write(
            internal.join("quartz-root.txt"),
            root.to_string_lossy().as_bytes(),
        );
    }

    // 外部目录不可写（EACCES / os error 13）时回退内部私有目录，
    // 保证离线登录与下载在任何设备上永远可用。
    #[cfg(target_os = "android")]
    let mut mode = mode;
    #[cfg(target_os = "android")]
    if layout.is_err() && mode != "internal" {
        eprintln!(
            "[quartz] 当前根目录不可写（{:?}），回退内部存储",
            layout.as_ref().err()
        );
        if let Some(internal) = resolve_android_internal() {
            let _ = paths::set_runtime_root(internal.clone());
            layout = paths::ensure_layout();
            mode = "internal";
        }
    }

    // v0.2.72：内部私有目录注入 paths（日志兜底根）—— 无论主根是否可写，
    // eventlog / launcher_log 都有必定可写的退路（内部沙盒）；list_logs 同扫。
    // 必须在 eventlog::reinit()（setup 里紧随本函数）之前完成注入。
    #[cfg(target_os = "android")]
    if let Some(internal) = resolve_android_internal() {
        paths::set_internal_files_root(internal);
    }

    // JVM pack 必须放在可 exec 的内部目录（FUSE noexec + targetSdk>=29 禁 exec 的约束）
    #[cfg(target_os = "android")]
    if let Some(internal) = resolve_android_internal() {
        paths::set_runtime_jres_root(internal.join("jres"));
    }

    // v0.2.66 移动端修补：注入 nativeLibraryDir —— sunrise-prepare（APK jniLibs
    // 的 libsunrise_prepare.so）与修补材料包（libsunrise_kit.tar.xz）落位此目录，
    // quartz find_prepare_bin / ensure_prepare_kit / java 子进程 LD_LIBRARY_PATH
    // 都从这里解析（见 quartz-core/src/paths.rs 注）。
    #[cfg(target_os = "android")]
    if let Some(lib_dir) = with_jni(|env, context| jni_native_library_dir(env, context)) {
        paths::set_native_lib_dir(lib_dir);
    }

    // iOS：JRE pack 随沙盒容器（dlopen 允许，无 FUSE noexec 问题）；
    // 统一 jres 根同步注入 QUARTZ_JRES_ROOT（对齐 Android quartz-root.txt 惯例）。
    // v0.2.59：新增 QUARTZ_JRE_ROOT（无 S）同步注入 —— ObjC probe
    // （QuartzIosBridge.m quartz_ios_probe_environment）读的是历史接口名
    // QUARTZ_JRE_ROOT，此前从未注入，probe 的 jre_ready 永远为假（两名
    // 漂移事故面，注释在此防再漂移）。值与 runtime::install_dir(17) 单源：
    // bundle 内置 JRE（随包签名）命中即 bundle 路径；该目录 lib/libjli.dylib
    // 缺失时回退 jres/jre17（运行期下载落点，TrollStore 渠道语义）。
    #[cfg(target_os = "ios")]
    {
        let jres = root.join("jres");
        paths::set_runtime_jres_root(jres.clone());
        std::env::set_var("QUARTZ_JRES_ROOT", &jres);
        let jre17 = runtime::install_dir(17);
        let jre17 = if jre17.join("lib/libjli.dylib").exists() {
            jre17
        } else {
            jres.join("jre17")
        };
        std::env::set_var("QUARTZ_JRE_ROOT", &jre17);
    }

    // ---- v0.2.59 iOS：嵌套垃圾自愈迁移（嵌套在本函数内的 cfg 专属 fn）----
    // 旧版本 bug 把持久化过的绝对路径剥掉 /private/var/mobile/Containers
    // 前缀后又 join 到 Documents 下，落盘成
    //   <Documents>/Data/Application/<旧容器>/Documents/quartz-game/.minecraft
    // 嵌套树 —— JRE 全链错位的另一半根因。此处按固定两层模式（Application/
    // <uuid>/Documents/quartz-game/.minecraft，不递归全盘）把垃圾树里规范根
    // 缺失的顶层内容逐项搬回 <root>/.minecraft（已存在不覆盖），全部搬净后
    // 清掉整个垃圾树。返回是否发生了迁移（发现垃圾树即 true，供 mode 标记）。
    // 边界：任何 IO 失败只 eprintln! 不 panic；搬移失败的项会保留垃圾树
    // （下次启动重试），绝不在有丢失风险时删除用户数据。
    #[cfg(target_os = "ios")]
    fn ios_migrate_nested_junk(root: &Path) -> bool {
        let Some(docs) = paths::ios_documents_dir() else {
            return false; // ObjC 桥缺席，无从定位垃圾树
        };
        let junk = docs.join("Data");
        match std::fs::symlink_metadata(&junk) {
            Ok(m) if m.is_dir() => {}
            _ => return false, // 无垃圾树（正常路径），静默跳过
        }
        eprintln!(
            "[quartz] iOS 嵌套污染迁移：发现垃圾树 {}，开始逐项搬移（固定两层模式，不递归全盘）",
            junk.display()
        );
        // 规范 .minecraft 先建好（rename/copy 的落点父目录必须存在）。
        if let Err(e) = std::fs::create_dir_all(root.join(".minecraft")) {
            eprintln!("[quartz] iOS 嵌套污染迁移：创建规范 .minecraft 失败（下次启动重试）：{e}");
            return true;
        }
        let mut failures = 0usize;
        let apps = match std::fs::read_dir(junk.join("Application")) {
            Ok(rd) => rd,
            Err(e) => {
                eprintln!("[quartz] iOS 嵌套污染迁移：读 Application 层失败（下次启动重试）：{e}");
                return true;
            }
        };
        for app in apps.flatten() {
            let nested_mc = app.path().join("Documents/quartz-game/.minecraft");
            if !nested_mc.is_dir() {
                continue;
            }
            let Ok(entries) = std::fs::read_dir(&nested_mc) else {
                eprintln!(
                    "[quartz] iOS 嵌套污染迁移：读 {} 失败（跳过该容器）",
                    nested_mc.display()
                );
                continue;
            };
            for entry in entries.flatten() {
                let dst = root.join(".minecraft").join(entry.file_name());
                if dst.exists() {
                    continue; // 已存在不覆盖（规范根数据优先）
                }
                let moved = match std::fs::rename(entry.path(), &dst) {
                    Ok(()) => true,
                    // rename 优先（同容器同分区 O(1)）；跨设备（EXDEV）rename
                    // 失败则 copy + remove 兜底。
                    Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => {
                        match ios_copy_recursive(&entry.path(), &dst) {
                            Ok(()) => {
                                let _ = std::fs::remove_dir_all(entry.path());
                                true
                            }
                            Err(e2) => {
                                failures += 1;
                                eprintln!(
                                    "[quartz] iOS 嵌套污染迁移：跨设备拷贝 {} 失败（磁盘满？下次启动重试）：{e2}",
                                    entry.path().display()
                                );
                                false
                            }
                        }
                    }
                    Err(e) => {
                        failures += 1;
                        eprintln!(
                            "[quartz] iOS 嵌套污染迁移：搬移 {} 失败（下次启动重试）：{e}",
                            entry.path().display()
                        );
                        false
                    }
                };
                if moved {
                    eprintln!(
                        "[quartz] iOS 嵌套污染迁移：{} -> {}",
                        entry.path().display(),
                        dst.display()
                    );
                }
            }
        }
        if failures > 0 {
            eprintln!("[quartz] iOS 嵌套污染迁移：{failures} 项搬移失败，垃圾树保留待下次启动重试");
            return true;
        }
        match std::fs::remove_dir_all(&junk) {
            Ok(()) => eprintln!(
                "[quartz] iOS 嵌套污染迁移：垃圾树 {} 已清除",
                junk.display()
            ),
            Err(e) => eprintln!(
                "[quartz] iOS 嵌套污染迁移：垃圾树 {} 清除失败（下次启动重试）：{e}",
                junk.display()
            ),
        }
        true
    }

    /// 递归拷贝（跨设备 rename 失败的兜底路径）；IO 错误上抛由调用方记录。
    /// 注意 std::fs::copy 追随符号链接拷贝目标内容 —— 沙盒内 .minecraft 顶层
    /// 出现符号链接的概率可忽略，语义损失可接受。
    #[cfg(target_os = "ios")]
    fn ios_copy_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
        if src.is_dir() {
            std::fs::create_dir_all(dst)?;
            for entry in std::fs::read_dir(src)? {
                let entry = entry?;
                ios_copy_recursive(&entry.path(), &dst.join(entry.file_name()))?;
            }
            Ok(())
        } else {
            std::fs::copy(src, dst).map(|_| ())
        }
    }

    let diag = StorageDiag {
        mode,
        root: paths::game_root(),
        layout_ok: layout.is_ok(),
        layout_error: layout.err().map(|e| format!("{e}")),
    };
    eprintln!(
        "[quartz] 存储初始化：mode={} root={} jres={}",
        diag.mode,
        diag.root.display(),
        paths::runtime_dir().display()
    );
    diag
}

fn storage_json(diag: &StorageDiag) -> serde_json::Value {
    json!({
        "gameDir": diag.root.to_string_lossy(),
        "storageMode": diag.mode,
        "layoutOk": diag.layout_ok,
        "layoutError": diag.layout_error,
        "fullAccess": storage_permission_granted(),
        "freeBytes": quartz_core::space::free_space(&diag.root),
    })
}

// ---------------------------------------------------------------------------
// 崩溃证据落盘 + 启动自愈（v8「一打开就闪退」加固）
// ---------------------------------------------------------------------------
//
// 「闪退」的三类根因都在这里落证据 / 自愈：
// 1. Rust panic（任意线程）：panic hook 追加标记到唯一崩溃日志，下次启动 UI 横幅
//    直接展示原因 —— 不再是黑盒闪退；
// 2. Java/Kotlin 未捕获异常：QuartzApp（gen/android）同一文件追加 JAVA 标记；
// 3. WebView 状态损坏导致的打开即崩：QuartzApp 检测 2 分钟内 ≥2 次崩溃，
//    在 WebView 创建前清理 app_webview（Chromium profile）自愈。
//
// 另：失败下载每次重试都留下大文件（.qz-part/.part/.staging，PoJav APK 154MB /
// JRE pack 38MB），反复失败会把 userdata 分区塞满 —— FUSE 与应用私有目录同分区，
// 塞满后 WebView 无法初始化即「打开就闪退」。启动时自动清理残留 + 下载前空间
// 门槛（space 模块）从根上折断这个循环。

/// 崩溃日志唯一权威路径（run() 最早阶段解析；panic hook 与 get_diagnostics 共用）。
/// Android 用内部私有目录（必定可写，无需任何权限）。
static CRASH_LOG: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

fn crash_log_path() -> PathBuf {
    #[cfg(target_os = "android")]
    {
        if let Some(p) = resolve_android_internal() {
            return p.join("crash").join("quartz-crash.log");
        }
        // JNI 不可用时的壳层回退（应用私有目录固定路径）
        PathBuf::from("/data/data/com.quartz.launcher/files/crash/quartz-crash.log")
    }
    #[cfg(not(target_os = "android"))]
    {
        paths::game_root().join("logs").join("quartz-crash.log")
    }
}

/// 追加一条崩溃标记。格式（Rust/Java 两端约定，QuartzApp.kt 同款解析）：
/// `==== CRASH @<epoch秒> <KIND> ====` 换行正文。失败静默（panic hook 内不能报错）。
fn append_crash_marker(kind: &str, body: &str) {
    let Some(path) = CRASH_LOG.get() else { return };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let epoch = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    use std::io::Write as _;
    let text = format!("==== CRASH @{epoch} {kind} ====\n{body}\n");
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(f, "{text}");
        let _ = f.flush();
    }
    // 授权时同步一份到公共目录：用户可用文件管理器直接取出日志（不依赖 UI）
    #[cfg(target_os = "android")]
    {
        if storage_permission_granted() {
            let public = paths::game_root().join("logs").join("quartz-crash.log");
            if let Some(parent) = public.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(public)
            {
                let _ = writeln!(f, "{text}");
            }
        }
    }
}

/// 安装 panic hook：Rust panic（任意线程）先落盘再交回默认打印（logcat 保留）。
/// 必须在 tauri::Builder 构建前调用 —— setup 钩子/主线程 panic 由此才有证据。
fn install_panic_hook() {
    let _ = CRASH_LOG.set(crash_log_path());
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "未知位置".into());
        let msg = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "非字符串 panic 载荷".into());
        let thread = std::thread::current()
            .name()
            .unwrap_or("<unnamed>")
            .to_string();
        let bt = std::backtrace::Backtrace::force_capture().to_string();
        let bt_tail = bt
            .lines()
            .filter(|l| !l.trim().is_empty())
            .take(40)
            .collect::<Vec<_>>()
            .join("\n");
        append_crash_marker(
            "RUST-PANIC",
            &format!(
                "thread: {thread}\nlocation: {location}\nmessage: {msg}\nbacktrace(40):\n{bt_tail}"
            ),
        );
        eprintln!("[quartz-panic] {msg} @ {location}");
        default_hook(info);
    }));
}

/// 清理失败下载残留的临时文件（*.qz-part / *.part / *.tmp 与 .*.staging 目录）。
/// 只动顶层明确的临时名，绝不碰正常数据。返回回收字节数（eprintln 汇报）。
fn cleanup_stale_partials() {
    let roots = [paths::runtime_dir(), paths::game_root()];
    let mut reclaimed: u64 = 0;
    for root in roots {
        for entry in std::fs::read_dir(&root).into_iter().flatten().flatten() {
            let p = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let is_dir = p.is_dir();
            let stale_part = !is_dir
                && (name.ends_with(".qz-part")
                    || name.ends_with(".part")
                    || name.ends_with(".tmp"));
            let stale_staging = is_dir && name.starts_with('.') && name.ends_with(".staging");
            if stale_part || stale_staging {
                let size = entry
                    .metadata()
                    .map(|m| if m.is_dir() { 0 } else { m.len() })
                    .unwrap_or(0);
                let ok = if is_dir {
                    std::fs::remove_dir_all(&p).is_ok()
                } else {
                    std::fs::remove_file(&p).is_ok()
                };
                if ok {
                    reclaimed += size;
                    eprintln!(
                        "[quartz] 已清理残留下载缓存：{}（{} 字节）",
                        p.display(),
                        size
                    );
                }
            }
        }
    }
    if reclaimed > 0 {
        eprintln!("[quartz] 共回收残留下载缓存 {} 字节", reclaimed);
    }
}

/// 下载类命令的可用空间下限（精确需求在 core 各下载函数内按实际字节数校验）。
const DOWNLOAD_FLOOR: u64 = 200 * 1024 * 1024;

/// 下载前底线检查：可用空间 < 200MB 直接拦（ENOSPC 在 WebView/系统层面后果严重）。
fn check_download_floor(target: &Path) -> Result<(), String> {
    match quartz_core::space::free_space(target) {
        Some(free) if free < DOWNLOAD_FLOOR => Err(quartz_core::space::insufficient(
            DOWNLOAD_FLOOR,
            free,
            "执行下载",
        )),
        _ => Ok(()),
    }
}

/// 字符安全截断（按 char 而非字节，避免切断 UTF-8）。
fn clamp_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    s.chars().take(max).collect()
}

/// 从崩溃日志提取最后一个标记块（含标记行，最多 60 行）。
fn last_crash_summary() -> Option<String> {
    let path = CRASH_LOG.get()?;
    let text = std::fs::read_to_string(path).ok()?;
    let mut blocks: Vec<Vec<&str>> = Vec::new();
    for line in text.lines() {
        if line.starts_with("==== CRASH @") {
            blocks.push(vec![line]);
        } else if let Some(last) = blocks.last_mut() {
            last.push(line);
        }
    }
    let last = blocks.last()?;
    let body = last
        .iter()
        .take(60)
        .copied()
        .collect::<Vec<&str>>()
        .join("\n");
    Some(clamp_chars(&body, 3000))
}

/// 最近一次游戏启动日志尾部（SIGABRT/退出码诊断在 UI 上直达，无需文件管理器）。
fn last_launch_tail() -> Option<String> {
    let dir = paths::game_root().join("logs");
    let mut best: Option<(PathBuf, std::time::SystemTime)> = None;
    for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with("launch-") && name.ends_with(".log") {
            let t = e
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
            if best.as_ref().map(|(_, bt)| t > *bt).unwrap_or(true) {
                best = Some((e.path(), t));
            }
        }
    }
    let (p, _) = best?;
    let text = std::fs::read_to_string(&p).ok()?;
    let lines: Vec<&str> = text.lines().collect();
    let tail = lines.len().saturating_sub(60);
    Some(clamp_chars(&lines[tail..].join("\n"), 3000))
}

/// 启动诊断：上次崩溃原因 + 存储剩余 + 最近启动日志尾部（UI 开屏横幅展示）。
#[tauri::command]
fn get_diagnostics() -> serde_json::Value {
    json!({
        "lastCrash": last_crash_summary(),
        "lastLaunchTail": last_launch_tail(),
        "freeBytes": quartz_core::space::free_space(&paths::game_root()),
        "crashLogPath": CRASH_LOG.get().map(|p| p.display().to_string()),
    })
}

/// 递归收集「源存在且目标缺失/不一致」的文件（不覆盖目标已有的同名同尺寸文件）。
fn collect_migrate_files(src: &Path, dst: &Path, out: &mut Vec<(PathBuf, PathBuf, u64)>) {
    let Ok(entries) = std::fs::read_dir(src) else {
        return;
    };
    for entry in entries.flatten() {
        let sp = entry.path();
        let dp = dst.join(entry.file_name());
        if sp.is_dir() {
            collect_migrate_files(&sp, &dp, out);
        } else if sp.is_file() {
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            let dst_size = std::fs::metadata(&dp).map(|m| m.len()).unwrap_or(u64::MAX);
            if dst_size != size {
                out.push((sp, dp, size));
            }
        }
    }
}

/// 后台迁移：把旧根（私有目录）的数据搬到新根（公共标准目录），
/// 经 `quartz://migrate` 事件上报 {percent,done,error}。
fn migrate_root(from: PathBuf, to: PathBuf, app: AppHandle) {
    let mut plan: Vec<(PathBuf, PathBuf, u64)> = Vec::new();
    collect_migrate_files(&from.join(".minecraft"), &to.join(".minecraft"), &mut plan);
    let old_accounts = from.join("accounts.json");
    let new_accounts = to.join("accounts.json");
    let migrate_accounts = old_accounts.exists() && !new_accounts.exists();
    if migrate_accounts {
        let size = std::fs::metadata(&old_accounts)
            .map(|m| m.len())
            .unwrap_or(0);
        plan.push((old_accounts, new_accounts, size));
    }

    if plan.is_empty() {
        let _ = app.emit(
            "quartz://migrate",
            &json!({ "percent": 100.0, "done": true, "error": null }),
        );
        return;
    }

    let total: u64 = plan.iter().map(|(_, _, s)| *s).sum::<u64>().max(1);
    eprintln!(
        "[quartz] 开始迁移存储：{} 个文件（{} 字节）",
        plan.len(),
        total
    );
    let mut copied: u64 = 0;
    let mut last = std::time::Instant::now() - std::time::Duration::from_secs(1);
    for (src, dst, size) in plan {
        if let Some(parent) = dst.parent() {
            if std::fs::create_dir_all(parent).is_err() {
                let _ = app.emit(
                    "quartz://migrate",
                    &json!({ "percent": (copied as f64 / total as f64) * 100.0, "done": false,
                             "error": format!("无法创建目录 {}", parent.display()) }),
                );
                return;
            }
        }
        if std::fs::copy(&src, &dst).is_err() {
            let _ = app.emit(
                "quartz://migrate",
                &json!({ "percent": (copied as f64 / total as f64) * 100.0, "done": false,
                         "error": format!("复制失败：{} -> {}", src.display(), dst.display()) }),
            );
            return;
        }
        copied += size;
        let now = std::time::Instant::now();
        if now.duration_since(last) >= std::time::Duration::from_millis(150) {
            last = now;
            let _ = app.emit(
                "quartz://migrate",
                &json!({ "percent": (copied as f64 / total as f64) * 100.0, "done": false, "error": null }),
            );
        }
    }
    eprintln!("[quartz] 存储迁移完成");
    let _ = app.emit(
        "quartz://migrate",
        &json!({ "percent": 100.0, "done": true, "error": null }),
    );
}

/// 权限变化后重解析存储根；根变化时后台迁移旧数据（幂等，跳过目标已有文件）。
#[tauri::command]
fn reinit_storage(app: AppHandle, state: State<'_, AppState>) -> Result<serde_json::Value, String> {
    let old_root = paths::game_root();
    let diag = init_storage();
    // v0.2.71：根可能变化（授权/回退切换）——事件日志句柄必须同步重定向，
    // 否则根切换后当天事件继续写旧根文件（同 setup 的根因闭环）。
    quartz_core::eventlog::reinit();
    quartz_core::eventlog::event(
        "APP",
        &format!(
            "存储重解析：{}（mode={}，layout_ok={}）",
            diag.root.display(),
            diag.mode,
            diag.layout_ok
        ),
    );
    *STORAGE_DIAG.lock().map_err(|_| "内部状态锁异常")? = Some(diag.clone());
    let new_root = paths::game_root();
    // 游戏运行中不迁移（避免拷贝正在被 JVM 读写的文件）；同时防并发迁移。
    let game_running = state
        .game_pid
        .lock()
        .map_err(|_| "内部状态锁异常")?
        .is_some();
    let mut do_migrate = old_root != new_root && old_root.exists() && !game_running;
    if do_migrate {
        do_migrate = !MIGRATING.swap(true, std::sync::atomic::Ordering::SeqCst);
    }
    if do_migrate {
        let app2 = app.clone();
        std::thread::spawn(move || {
            migrate_root(old_root, new_root, app2);
            MIGRATING.store(false, std::sync::atomic::Ordering::SeqCst);
        });
    }
    Ok(storage_json(&diag))
}

// ---------------------------------------------------------------------------
// 启动器设置（内存分配等；game_root/quartz-settings.json）
// ---------------------------------------------------------------------------

/// 设置文件路径（游戏根目录，不与 .minecraft 冲突）。
fn settings_file() -> PathBuf {
    paths::game_root().join("quartz-settings.json")
}

/// 按当前设备硬件与平台安全余量（含 iOS Jetsam 上限）计算的推荐堆内存。
fn recommended_memory_mb_inner() -> u32 {
    let hw = quartz_core::jvm_tuner::detect_hardware();
    quartz_core::jvm_tuner::recommended_memory_mb(&hw).clamp(512, 8192)
}

/// 是否启用「内存自动调整」：新装默认开启，已有手动 memoryMb 且未显式开启时保持手动。
fn is_auto_memory_enabled_inner() -> bool {
    let Ok(text) = std::fs::read_to_string(settings_file()) else {
        return true;
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
        return true;
    };
    if let Some(enabled) = v["autoMemory"].as_bool() {
        return enabled;
    }
    v.get("memoryMb").and_then(|x| x.as_u64()).is_none()
}

/// 读取内存分配（自动模式按设备推荐；手动模式读取保存值，越界回退推荐值）。
fn get_memory_mb_inner() -> u32 {
    if is_auto_memory_enabled_inner() {
        return recommended_memory_mb_inner();
    }
    let Ok(text) = std::fs::read_to_string(settings_file()) else {
        return recommended_memory_mb_inner();
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
        return recommended_memory_mb_inner();
    };
    let mb = v["memoryMb"].as_u64().unwrap_or(0) as u32;
    if (512..=8192).contains(&mb) {
        mb
    } else {
        recommended_memory_mb_inner()
    }
}

/// 读取内存分配（UI 设置页）。
#[tauri::command]
fn get_memory_mb() -> u32 {
    get_memory_mb_inner()
}

/// 读取是否开启内存自动调整（UI 设置页）。
#[tauri::command]
fn get_auto_memory() -> bool {
    is_auto_memory_enabled_inner()
}

/// 切换内存自动调整；开启时立即按当前设备计算推荐堆内存并返回生效值。
#[tauri::command]
fn set_auto_memory(enabled: bool) -> Result<u32, String> {
    let path = settings_file();
    let mut v = serde_json::from_str::<serde_json::Value>(
        &std::fs::read_to_string(&path).unwrap_or_else(|_| "{}".into()),
    )
    .unwrap_or_else(|_| serde_json::json!({}));
    v["autoMemory"] = serde_json::json!(enabled);
    let resolved = if enabled {
        let rec = recommended_memory_mb_inner();
        v["memoryMb"] = serde_json::json!(rec);
        rec
    } else {
        let saved = v["memoryMb"].as_u64().unwrap_or(0) as u32;
        if (512..=8192).contains(&saved) {
            saved
        } else {
            let rec = recommended_memory_mb_inner();
            v["memoryMb"] = serde_json::json!(rec);
            rec
        }
    };
    std::fs::write(
        &path,
        serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    Ok(resolved)
}

/// 保存手动内存分配（512–8192MB，256MB 步进由 UI 控制；越界拒绝，并关闭自动调整）。
#[tauri::command]
fn set_memory_mb(mb: u32) -> Result<(), String> {
    if !(512..=8192).contains(&mb) {
        return Err("内存范围应为 512–8192 MB".into());
    }
    let path = settings_file();
    let mut v = serde_json::from_str::<serde_json::Value>(
        &std::fs::read_to_string(&path).unwrap_or_else(|_| "{}".into()),
    )
    .unwrap_or_else(|_| serde_json::json!({}));
    v["memoryMb"] = serde_json::json!(mb);
    v["autoMemory"] = serde_json::json!(false);
    std::fs::write(
        &path,
        serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// 资产完整性（v9「资源自动化」）：状态查询 + 一键修复 + 启动前自动补全
// ---------------------------------------------------------------------------

/// 资产完整性状态（stat-only 秒级扫描；设置页展示）。
#[tauri::command]
fn assets_status(version_id: String) -> Result<serde_json::Value, String> {
    match instance::count_missing_assets(&version_id) {
        Ok(s) => Ok(json!({
            "indexPresent": !s.index_id.is_empty(),
            "indexId": s.index_id,
            "total": s.total,
            "missing": s.missing,
            "missingBytes": s.missing_bytes,
        })),
        Err(e) => Err(e.to_string()),
    }
}

/// 一键修复资产（只补缺失对象；进度走 download://progress 事件，与游戏下载同通道）。
#[tauri::command]
async fn repair_assets(
    version_id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<usize, String> {
    {
        let mut busy = state.downloading.lock().map_err(|_| "内部状态锁异常")?;
        if *busy {
            return Err("已有下载任务正在进行，请等待完成后再试".to_string());
        }
        *busy = true;
    }
    check_download_floor(&paths::game_root())?;
    let busy = state.downloading.clone();
    let app2 = app.clone();
    let task_id = format!("repair-{version_id}");
    quartz_core::game::TaskSystem::global().begin(&task_id, "repair", &format!("修复资源 {version_id}"));
    tauri::async_runtime::spawn(async move {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<instance::DownloadProgress>(128);
        let forwarder_app = app2.clone();
        let task_id_events = task_id.clone();
        let forwarder = tokio::spawn(async move {
            while let Some(ev) = rx.recv().await {
                track_task(&task_id_events, &ev);
                let _ = forwarder_app.emit("download://progress", &ev);
            }
        });
        let client = meta::http_client();
        let result = instance::repair_assets(&client, &version_id, tx).await;
        match &result {
            Ok(_) => quartz_core::game::TaskSystem::global().finish(&task_id, "修复完成"),
            Err(e) => quartz_core::game::TaskSystem::global().fail(&task_id, &e.to_string()),
        }
        if let Err(e) = &result {
            let _ = app2.emit(
                "download://progress",
                &instance::DownloadProgress {
                    stage: "error".to_string(),
                    current: 0,
                    total: 0,
                    percent: 0.0,
                    file: String::new(),
                    done: false,
                    error: Some(e.to_string()),
                },
            );
        }
        drop(result);
        if let Ok(mut busy) = busy.lock() {
            *busy = false;
        }
        let _ = forwarder.await;
    });
    Ok(0)
}

/// 启动前自动补全缺失资产（进度写启动控制台；缺失为 0 时瞬时返回）。
/// v0.2.56：block_on 改纯 await —— 此前在 async 命令（launch_game）内嵌套
/// runtime block_on，阻塞 tokio 工作线程且与内部任务抢调度，弱网/大包时
/// 整个启动链表现为「卡死」（用户实测：直接启动卡住，手动点运行时管理页
/// 的下载按钮 —— spawn 非阻塞路径 —— 反而可用）。同款修复：ensure_lwjgl_pack /
/// ensure_renderer / ensure_turnip_pack 三处。
async fn ensure_assets_ready(version_id: &str, app: &AppHandle) -> Result<(), String> {
    let status = instance::count_missing_assets_strict(version_id).map_err(|e| e.to_string())?;
    if status.index_id.is_empty() {
        return Err(format!(
            "版本 {version_id} 清单中未声明资产索引（assetIndex），请重新下载该版本"
        ));
    }
    if status.missing == 0 {
        return Ok(());
    }
    // v0.2.43：同步发结构化阶段事件（launch://progress），主页覆盖层可见。
    emit_launch_phase(
        app,
        "assets",
        "补全游戏资源",
        0.0,
        &format!(
            "缺失 {} 个文件（约 {}）",
            status.missing,
            quartz_core::space::human_bytes(status.missing_bytes)
        ),
    );
    app.emit(
        "launch://log",
        &LaunchLog {
            source: "quartz".into(),
            line: format!(
                "[quartz] 检测到 {} 个缺失资产文件（约 {}），启动前自动补全…",
                status.missing,
                quartz_core::space::human_bytes(status.missing_bytes)
            ),
        },
    )
    .ok();
    let (tx, mut rx) = tokio::sync::mpsc::channel::<instance::DownloadProgress>(128);
    let app2 = app.clone();
    let forwarder = tauri::async_runtime::spawn(async move {
        while let Some(ev) = rx.recv().await {
            // v0.2.43：结构化阶段事件与文本日志同步发（主页 LaunchOverlay 消费前者）。
            if ev.stage == "error" {
                emit_launch_phase(
                    &app2,
                    "error",
                    "资源补全失败",
                    100.0,
                    &ev.error.clone().unwrap_or_default(),
                );
            } else if ev.stage == "done" {
                emit_launch_phase(&app2, "assets", "补全游戏资源", 100.0, "完成");
            } else {
                emit_launch_phase(
                    &app2,
                    "assets",
                    "补全游戏资源",
                    ev.percent,
                    &format!(
                        "{}/{}",
                        quartz_core::space::human_bytes(ev.current),
                        quartz_core::space::human_bytes(ev.total)
                    ),
                );
            }
            let line = if ev.stage == "error" {
                format!("[quartz] 资产修复错误：{}", ev.error.unwrap_or_default())
            } else if ev.stage == "done" {
                "[quartz] 资产补全完成".to_string()
            } else {
                format!(
                    "[quartz] 资产修复 {}%（{}/{}）",
                    ev.percent as u32,
                    quartz_core::space::human_bytes(ev.current),
                    quartz_core::space::human_bytes(ev.total)
                )
            };
            let _ = app2.emit(
                "launch://log",
                &LaunchLog {
                    source: "quartz".into(),
                    line,
                },
            );
        }
    });
    let client = meta::http_client();
    let vid = version_id.to_string();
    instance::repair_assets(&client, &vid, tx)
        .await
        .map(|n| {
            let _ = n;
        })
        .map_err(|e| format!("资产自动补全失败（可在设置页手动重试）：{e}"))?;
    let _ = forwarder.await; // 排空进度事件（含 done/error 终态）
    Ok(())
}

/// 启动前客户端主 JAR 完整性校验（存在性 + 字节数 + SHA-1），缺失或损坏则自动重下。
async fn ensure_client_jar_ready(version_id: &str, app: &AppHandle) -> Result<(), String> {
    let status = instance::check_client_jar(version_id)
        .map_err(|e| format!("客户端主程序完整性检查失败：{e}"))?;
    if status.valid {
        return Ok(());
    }
    launcher_log(&format!(
        "Java 启动前完整性校验：客户端 {}.jar 缺失或 SHA-1 不匹配（约 {}），自动修复",
        status.version_id,
        quartz_core::space::human_bytes(status.missing_bytes)
    ));
    app.emit(
        "launch://log",
        &LaunchLog {
            source: "quartz".into(),
            line: format!(
                "[quartz] 检测到客户端 {}.jar 缺失或损坏（约 {}），启动前自动修复…",
                status.version_id,
                quartz_core::space::human_bytes(status.missing_bytes)
            ),
        },
    )
    .ok();
    emit_launch_phase(
        app,
        "integrity",
        "修复客户端主程序",
        12.0,
        &format!("{}.jar", status.version_id),
    );
    let (tx, mut rx) = tokio::sync::mpsc::channel::<instance::DownloadProgress>(64);
    let app2 = app.clone();
    let jar_label = format!("{}.jar", status.version_id);
    let forwarder = tauri::async_runtime::spawn(async move {
        while let Some(ev) = rx.recv().await {
            if ev.stage == "error" {
                emit_launch_phase(
                    &app2,
                    "error",
                    "客户端主程序修复失败",
                    100.0,
                    &ev.error.clone().unwrap_or_default(),
                );
            } else if ev.stage == "done" {
                emit_launch_phase(&app2, "integrity", "修复客户端主程序", 100.0, "完成");
            } else {
                emit_launch_phase(
                    &app2,
                    "integrity",
                    "修复客户端主程序",
                    ev.percent,
                    &format!(
                        "{} {}/{}",
                        jar_label,
                        quartz_core::space::human_bytes(ev.current),
                        quartz_core::space::human_bytes(ev.total)
                    ),
                );
            }
        }
    });
    let client = meta::http_client();
    let vid = version_id.to_string();
    instance::repair_client_jar(&client, &vid, tx)
        .await
        .map_err(|e| format!("客户端主程序自动修复失败：{e}"))?;
    let _ = forwarder.await;
    app.emit(
        "launch://log",
        &LaunchLog {
            source: "quartz".into(),
            line: format!("[quartz] 客户端 {}.jar 修复完成", status.version_id),
        },
    )
    .ok();
    Ok(())
}

/// 启动前依赖库完整性兜底：当版本是通过 Sunrise 共享仓库下载（只含 26.3.jar + assets，
/// 不含 Java 版 libraries/）或历史安装中断导致 classpath 缺 jar 时，启动前自动补齐
/// 全部缺失 Maven 库，避免 JVM 启动即报 NoClassDefFoundError。
async fn ensure_libraries_ready(version_id: &str, app: &AppHandle) -> Result<(), String> {
    let skip_lwjgl = cfg!(any(target_os = "ios", target_os = "android"));
    let status = instance::count_missing_libraries(version_id, skip_lwjgl)
        .map_err(|e| format!("依赖库完整性检查失败：{e}"))?;
    if status.missing == 0 {
        return Ok(());
    }
    launcher_log(&format!(
        "Java 启动前补全依赖库：v{version_id} 缺失 {} 个库（约 {}）",
        status.missing,
        quartz_core::space::human_bytes(status.missing_bytes)
    ));
    app.emit(
        "launch://log",
        &LaunchLog {
            source: "quartz".into(),
            line: format!(
                "[quartz] 检测到 {} 个缺失依赖库（约 {}），启动前自动补全…",
                status.missing,
                quartz_core::space::human_bytes(status.missing_bytes)
            ),
        },
    )
    .ok();
    emit_launch_phase(
        app,
        "libraries",
        "补全依赖库",
        25.0,
        &format!("缺失 {} 个库", status.missing),
    );
    let (tx, mut rx) = tokio::sync::mpsc::channel::<instance::DownloadProgress>(128);
    let app2 = app.clone();
    let forwarder = tauri::async_runtime::spawn(async move {
        while let Some(ev) = rx.recv().await {
            if ev.stage == "error" {
                emit_launch_phase(
                    &app2,
                    "error",
                    "依赖库补全失败",
                    100.0,
                    &ev.error.clone().unwrap_or_default(),
                );
            } else if ev.stage == "done" {
                emit_launch_phase(&app2, "libraries", "补全依赖库", 100.0, "完成");
            } else {
                emit_launch_phase(
                    &app2,
                    "libraries",
                    "补全依赖库",
                    ev.percent,
                    &format!(
                        "{}/{}",
                        quartz_core::space::human_bytes(ev.current),
                        quartz_core::space::human_bytes(ev.total)
                    ),
                );
            }
            let line = if ev.stage == "error" {
                format!("[quartz] 依赖库补全错误：{}", ev.error.unwrap_or_default())
            } else if ev.stage == "done" {
                "[quartz] 依赖库补全完成".to_string()
            } else {
                format!(
                    "[quartz] 依赖库补全 {}%（{}/{}）",
                    ev.percent as u32,
                    quartz_core::space::human_bytes(ev.current),
                    quartz_core::space::human_bytes(ev.total)
                )
            };
            let _ = app2.emit(
                "launch://log",
                &LaunchLog {
                    source: "quartz".into(),
                    line,
                },
            );
        }
    });
    let client = meta::http_client();
    let vid = version_id.to_string();
    instance::repair_libraries(&client, &vid, skip_lwjgl, tx)
        .await
        .map_err(|e| format!("依赖库自动补全失败：{e}"))?;
    let _ = forwarder.await;
    Ok(())
}

// ---------------------------------------------------------------------------
// 启动器事件日志（launcher-*.log 落盘）
// ---------------------------------------------------------------------------

/// 启动器事件日志落盘（launcher-YYYYMMDD.log，paths::logs_dir =
/// `<根>/.minecraft/logs`，list_logs / read_log_tail 的 launcher-* 分支
/// 已扫该目录 —— v0.2.66 补了读取端，本轮补写入端）。
///
/// 背景（用户 v0.2.69 实机反馈「启动器日志只在 Java 版启动 MC 时才生成，
/// 平时的事件都不会生成启动器日志」实锤）：launch-*.log 是 Java 游戏进程
/// stdout/stderr 重定向文件（game_bridge 启动链创建，只有 Java 启动才存在）；
/// 启动器自身事件（一键配置、原生引擎 JNI 链各步、引擎状态错误）此前只进
/// 内存控制台，重启即丢、排障无从下手。本函数把启动器事件逐条 append 落盘，
/// 重启后日志页「启动日志」列表直接可见，与游戏日志分文件不混淆。
///
/// 无 chrono 依赖：SystemTime epoch 手动换算 UTC（civil_from_days 算法，
/// Howard Hinnant 同名算法逐行移植）；日志价值在时序与内容，时区偏差可接受。
/// 全局 Mutex 串行化防多线程 append 交错；打开失败静默（日志不能拖垮主链路，
/// 存储不可用时 UI 状态卡仍是主诊断通道）。
pub fn launcher_log(line: &str) {
    use std::sync::Mutex;
    static LOCK: std::sync::OnceLock<Mutex<()>> = std::sync::OnceLock::new();
    let _guard = LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());

    fn civil_from_days(z: i64) -> (i64, u32, u32) {
        let z = z + 719_468;
        let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
        let doe = (z - era * 146_097) as u64;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
        let y = yoe as i64 + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        (if m <= 2 { y + 1 } else { y }, m, d)
    }

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let secs = now.as_secs();
    let (y, m, d) = civil_from_days((secs / 86_400) as i64);
    let rem = secs % 86_400;
    let stamp = format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    );
    let dir = paths::logs_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(format!("launcher-{y:04}{m:02}{d:02}.log"));
    // v0.2.72：主根打开失败自动回退内部私有目录（必定可写）——
    // 「启动即落盘」在任何存储语义下成立，不再静默丢失。
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .ok();
    if file.is_none() {
        for dir in paths::log_dirs().into_iter().skip(1) {
            let _ = std::fs::create_dir_all(&dir);
            let p = dir.join(format!("launcher-{y:04}{m:02}{d:02}.log"));
            if let Ok(f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&p)
            {
                file = Some(f);
                break;
            }
        }
    }
    if let Some(mut f) = file {
        use std::io::Write as _;
        let _ = writeln!(f, "[{stamp}] {line}");
    }
}

// ---------------------------------------------------------------------------
// 启动日志查看（设置页：最近日志列表 + 尾部读取）
// ---------------------------------------------------------------------------

/// UI 侧低频事件落盘（v0.2.71）：页面切换、登录动作、引擎启停等前端可见
/// 事件由前端逐条交给本命令进 launcher-YYYYMMDD.log —— 用户裁定「就算
/// 启动器启动什么都不干都必须要有日志」，事件日志不能只覆盖后端链路。
#[tauri::command]
fn log_event(cat: String, msg: String) {
    quartz_core::eventlog::event(&cat, &msg);
}

/// 日志链自诊断（v0.2.72）：主目录/兑底目录/实际成功写入目录/失败计数/
/// 最近错误 —— 日志页自诊断卡数据源。「没有日志」从此可判：写入目标
/// 不可写（看 last_error）还是读取端目录漂移（看 last_ok_dir）。
#[tauri::command]
fn log_diagnostics() -> serde_json::Value {
    quartz_core::eventlog::diagnostics()
}

/// 日志文件条目。
#[derive(Serialize)]
pub struct LogEntry {
    pub name: String,
    pub size: u64,
    pub modified_ms: u64,
}

/// 列出启动日志（launch-*.log / game-*.log / launcher-*.log /
/// quartz-crash.log，按修改时间倒序，最多 16 条）。
/// v0.2.66 热修：同时扫描两个日志目录 —— 游戏日志在 `<根>/logs`，
/// 启动器事件日志（launcher-*.log）在 `<根>/.minecraft/logs`（paths::logs_dir），
/// 此前只扫前者导致日志页面永远看不到启动器日志。
fn collect_hs_err_in_dir(dir: &std::path::Path, depth: usize, out: &mut Vec<(std::time::SystemTime, std::path::PathBuf)>) {
    if depth == 0 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let path = e.path();
        if path.is_dir() {
            collect_hs_err_in_dir(&path, depth - 1, out);
        } else if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            if name.starts_with("hs_err_") && name.ends_with(".log") {
                let mtime = e
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .unwrap_or(std::time::UNIX_EPOCH);
                out.push((mtime, path));
            }
        }
    }
}

fn find_hs_err_logs() -> Vec<std::path::PathBuf> {
    let mut found: Vec<(std::time::SystemTime, std::path::PathBuf)> = Vec::new();
    for dir in [paths::game_root().join("logs"), paths::logs_dir()] {
        collect_hs_err_in_dir(&dir, 1, &mut found);
    }
    collect_hs_err_in_dir(&paths::minecraft_dir().join("instances"), 4, &mut found);
    let legacy_instances = paths::game_root().join(".minecraft").join("instances");
    if legacy_instances != paths::minecraft_dir().join("instances") {
        collect_hs_err_in_dir(&legacy_instances, 4, &mut found);
    }
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found.into_iter().map(|(_, p)| p).collect()
}

fn copy_if_newer(src: &std::path::Path, dst: &std::path::Path) {
    let Ok(s_meta) = std::fs::metadata(src) else {
        return;
    };
    if !s_meta.is_file() {
        return;
    }
    let s_mtime = s_meta.modified().unwrap_or(std::time::UNIX_EPOCH);
    let should_copy = match std::fs::metadata(dst) {
        Ok(d_meta) => s_mtime > d_meta.modified().unwrap_or(std::time::UNIX_EPOCH),
        Err(_) => true,
    };
    if should_copy {
        if let Some(parent) = dst.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::copy(src, dst);
    }
}

/// 将历史或外部模块分散落盘的日志（.minecraft/logs/launcher-*、sunrise/sunrise-engine.log、
/// crash/*、.minecraft/instances/**/hs_err_*）自动集中同步到 `<game_root>/logs/`。
fn centralize_scattered_logs() {
    let unified = paths::logs_dir();
    let _ = std::fs::create_dir_all(&unified);

    for old_dir in [
        paths::minecraft_dir().join("logs"),
        paths::game_root().join("crash"),
    ] {
        if let Ok(rd) = std::fs::read_dir(&old_dir) {
            for e in rd.flatten() {
                let path = e.path();
                if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                    let is_quartz = (name.starts_with("launcher-") && name.ends_with(".log"))
                        || (name.starts_with("launch-") && name.ends_with(".log"))
                        || (name.starts_with("game-") && name.ends_with(".log"))
                        || (name.starts_with("objc-crash-") && name.ends_with(".log"))
                        || name == "signal-crash.log"
                        || name == "quartz-crash.log";
                    if is_quartz {
                        copy_if_newer(&path, &unified.join(name));
                    }
                }
            }
        }
    }

    let old_sunrise = paths::game_root().join("sunrise").join("sunrise-engine.log");
    copy_if_newer(&old_sunrise, &unified.join("sunrise-engine.log"));

    for hp in find_hs_err_logs() {
        if let Some(name) = hp.file_name() {
            let dst = unified.join(name);
            if hp != dst {
                copy_if_newer(&hp, &dst);
            }
        }
    }
}

#[tauri::command]
fn list_logs() -> Vec<LogEntry> {
    centralize_scattered_logs();
    let mut out: Vec<LogEntry> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    // v0.2.72：加扫 Android 内部私有目录（paths::log_dirs 兜底位）——
    // 主根写入失败时 eventlog/launcher_log 会兑底到此，读取端必须同扫。
    let mut dirs = vec![paths::game_root().join("logs"), paths::logs_dir()];
    dirs.extend(paths::log_dirs().into_iter().skip(1));
    for dir in dirs {
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if !(name.starts_with("launch-") && name.ends_with(".log"))
                    && !(name.starts_with("game-") && name.ends_with(".log"))
                    && !(name.starts_with("launcher-") && name.ends_with(".log"))
                    && !(name.starts_with("hs_err_") && name.ends_with(".log"))
                    && !(name.starts_with("objc-crash-") && name.ends_with(".log"))
                    && name != "signal-crash.log"
                    && name != "quartz-crash.log"
                {
                    continue;
                }
                // 两目录可能同时存在同名文件（如 quartz-crash.log）：去重取首个。
                if !seen.insert(name.clone()) {
                    continue;
                }
                let meta = e.metadata().ok();
                let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
                let modified_ms = meta
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                out.push(LogEntry {
                    name,
                    size,
                    modified_ms,
                });
            }
        }
    }
    // v0.2.79：Rust 引擎日志（sunrise-engine.log）纳入日志页 —— 此前引擎
    // 落了盘（v0.2.74 起 Android filesDir 根）但扫描面不认，用户在日志页
    // 永远看不到 Rust 26.3 的启动日志。两个落盘点：Android filesDir 根
    // （NativeActivity / host_jni 两条路径同位置）与 iOS
    // <game_root>/sunrise/（sunrise_embed_set_log_file 桥接）；两候选取
    // mtime 新者入列（同名单条）。
    {
        let candidates = [
            Some(paths::logs_dir().join("sunrise-engine.log")),
            paths::internal_files_root().map(|p| p.join("sunrise-engine.log")),
            Some(paths::game_root().join("sunrise").join("sunrise-engine.log")),
        ];
        let mut best: Option<(std::time::SystemTime, std::path::PathBuf)> = None;
        for cand in candidates.into_iter().flatten() {
            if let Ok(meta) = std::fs::metadata(&cand) {
                let mtime = meta.modified().ok();
                let newer = match &best {
                    None => true,
                    Some((b, _)) => mtime > Some(*b),
                };
                if newer {
                    best = Some((mtime.unwrap_or(std::time::UNIX_EPOCH), cand));
                }
            }
        }
        if let Some((_, path)) = best {
            if let Ok(meta) = std::fs::metadata(&path) {
                out.push(LogEntry {
                    name: "sunrise-engine.log".into(),
                    size: meta.len(),
                    modified_ms: meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_millis() as u64)
                        .unwrap_or(0),
                });
            }
        }
    }
    // 崩溃日志（内部目录）也纳入展示
    if let Some(p) = CRASH_LOG.get() {
        if let Ok(meta) = std::fs::metadata(p) {
            out.push(LogEntry {
                name: "quartz-crash.log".into(),
                size: meta.len(),
                modified_ms: meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0),
            });
        }
    }
    for path in find_hs_err_logs() {
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            continue;
        };
        if !seen.insert(name.clone()) {
            continue;
        }
        if let Ok(meta) = std::fs::metadata(&path) {
            out.push(LogEntry {
                name,
                size: meta.len(),
                modified_ms: meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0),
            });
        }
    }
    out.sort_by_key(|e| std::cmp::Reverse(e.modified_ms));
    out.truncate(16);
    out
}

/// 读取日志尾部（最多 300 行，单行截断 500 字符；读 quartz-crash.log 时取内部目录）。
/// v0.2.66 热修：launcher-*.log 在 `<根>/.minecraft/logs`，与游戏日志分目录解析。
#[tauri::command]
fn read_log_tail(name: String) -> Result<String, String> {
    if name.contains("..") || name.contains('/') || name.contains('\\') {
        return Err("非法日志名".into());
    }
    let path = if name == "quartz-crash.log" {
        CRASH_LOG.get().cloned().ok_or("崩溃日志不可用")?
    } else if name == "sunrise-engine.log" {
        // v0.2.79：Rust 引擎日志双候选（Android filesDir 根 / iOS
        // <game_root>/sunrise/），与 list_logs 同口径。
        let candidates = [
            Some(paths::logs_dir().join("sunrise-engine.log")),
            paths::internal_files_root().map(|p| p.join("sunrise-engine.log")),
            Some(paths::game_root().join("sunrise").join("sunrise-engine.log")),
        ];
        candidates
            .into_iter()
            .flatten()
            .find(|p| p.is_file())
            .ok_or("引擎日志不存在（本机尚未启动过 Rust 26.3）")?
    } else if name.starts_with("hs_err_") && name.ends_with(".log") {
        find_hs_err_logs()
            .into_iter()
            .find(|p| p.file_name().and_then(|n| n.to_str()) == Some(name.as_str()))
            .ok_or("未找到对应 hs_err 日志")?
    } else if name.starts_with("launcher-") {
        paths::logs_dir().join(&name)
    } else {
        paths::game_root().join("logs").join(&name)
    };
    let text = std::fs::read_to_string(&path).map_err(|e| format!("读取失败：{e}"))?;
    let lines: Vec<String> = text
        .lines()
        .rev()
        .take(300)
        .map(|l| clamp_chars(l, 500))
        .collect();
    Ok(lines.into_iter().rev().collect::<Vec<_>>().join("\n"))
}

fn read_tail_file(path: &std::path::Path, max_lines: usize) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let lines: Vec<String> = text
        .lines()
        .rev()
        .take(max_lines)
        .map(|l| clamp_chars(l, 500))
        .collect();
    if lines.is_empty() {
        return None;
    }
    Some(lines.into_iter().rev().collect::<Vec<_>>().join("\n"))
}

fn newest_file_matching(dir: &std::path::Path, prefix: &str, suffix: &str) -> Option<std::path::PathBuf> {
    let rd = std::fs::read_dir(dir).ok()?;
    let mut best: Option<(std::time::SystemTime, std::path::PathBuf)> = None;
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.starts_with(prefix) || !name.ends_with(suffix) {
            continue;
        }
        let mtime = e
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .unwrap_or(std::time::UNIX_EPOCH);
        if best.as_ref().map(|(t, _)| mtime > *t).unwrap_or(true) {
            best = Some((mtime, e.path()));
        }
    }
    best.map(|(_, p)| p)
}

/// 一键汇总排障包：环境信息 + 最新 launch-*.log + 最新 launcher-*.log +
/// sunrise-engine.log + 最新崩溃日志 + 前端控制台尾部，同时落盘到 logs/quartz-diag-latest.txt。
#[tauri::command]
fn export_diagnostic_bundle(console_tail: Option<String>) -> Result<String, String> {
    let hal = platform::default_hal();
    let mut sections: Vec<String> = Vec::new();
    let mut header = format!(
        "=== Quartz 排障汇总 ===\n版本: {} | 系统: {} | 架构: {}\n目录: {}",
        env!("CARGO_PKG_VERSION"),
        hal.os().rule_name(),
        host_arch(),
        paths::game_root().display()
    );
    #[cfg(target_os = "ios")]
    {
        let info = ios_bridge::preflight_info();
        header.push_str(&format!("\niOS 环境: {info}"));
    }
    sections.push(header);

    if let Some(p) = newest_file_matching(&paths::game_root().join("logs"), "launch-", ".log") {
        if let Some(body) = read_tail_file(&p, 150) {
            sections.push(format!("=== 最新游戏启动日志 ({}) ===\n{body}", p.file_name().unwrap_or_default().to_string_lossy()));
        }
    }
    if let Some(p) = newest_file_matching(&paths::logs_dir(), "launcher-", ".log") {
        if let Some(body) = read_tail_file(&p, 100) {
            sections.push(format!("=== 最新启动器日志 ({}) ===\n{body}", p.file_name().unwrap_or_default().to_string_lossy()));
        }
    }
    centralize_scattered_logs();
    for cand in [
        paths::logs_dir().join("sunrise-engine.log"),
        paths::game_root().join("sunrise").join("sunrise-engine.log"),
        paths::internal_files_root()
            .map(|p| p.join("sunrise-engine.log"))
            .unwrap_or_default(),
    ] {
        if !cand.as_os_str().is_empty() && cand.is_file() {
            if let Some(body) = read_tail_file(&cand, 80) {
                sections.push(format!("=== Sunrise 引擎日志 ===\n{body}"));
                break;
            }
        }
    }
    if let Some(hp) = find_hs_err_logs().into_iter().next() {
        if let Ok(text) = std::fs::read_to_string(&hp) {
            let head: String = text
                .lines()
                .take(160)
                .map(|l| clamp_chars(l, 500))
                .collect::<Vec<_>>()
                .join("\n");
            if !head.is_empty() {
                sections.push(format!(
                    "=== JVM 致命错误报告 ({}) ===\n{head}",
                    hp.file_name().unwrap_or_default().to_string_lossy()
                ));
            }
        }
    }
    if let Some(p) = newest_file_matching(&paths::logs_dir(), "objc-crash-", ".log")
        .or_else(|| newest_file_matching(&paths::logs_dir(), "signal-crash", ".log"))
        .or_else(|| newest_file_matching(&paths::game_root().join("crash"), "", ""))
    {
        if let Some(body) = read_tail_file(&p, 80) {
            sections.push(format!("=== 原生崩溃记录 ({}) ===\n{body}", p.file_name().unwrap_or_default().to_string_lossy()));
        }
    } else if let Some(p) = CRASH_LOG.get() {
        if let Some(body) = read_tail_file(p, 80) {
            sections.push(format!("=== quartz-crash.log ===\n{body}"));
        }
    }
    if let Some(ct) = console_tail.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
        sections.push(format!("=== 实时控制台（最近输出） ===\n{ct}"));
    }

    let bundle = sections.join("\n\n");
    let out_dir = paths::game_root().join("logs");
    let _ = std::fs::create_dir_all(&out_dir);
    let _ = std::fs::write(out_dir.join("quartz-diag-latest.txt"), &bundle);
    Ok(bundle)
}

// ---------------------------------------------------------------------------
// 应用信息
// ---------------------------------------------------------------------------

/// 应用基础信息。
#[tauri::command]
fn app_meta() -> serde_json::Value {
    let hal = platform::default_hal();
    json!({
        "name": "Quartz Launcher",
        "version": env!("CARGO_PKG_VERSION"),
        "os": hal.os().rule_name(),
        "arch": host_arch(),
    })
}

/// 存储诊断：根目录绝对路径、是否可写、存储模式、完整文件权限状态。
#[tauri::command]
fn get_env_info() -> serde_json::Value {
    let diag = STORAGE_DIAG
        .lock()
        .map_err(|_| "内部状态锁异常")
        .ok()
        .and_then(|g| g.clone())
        .unwrap_or_else(init_storage);
    storage_json(&diag)
}

/// 渲染器建议：按平台默认能力 + 手动覆盖。
#[tauri::command]
fn renderer_advice(mc: String, caps: Option<serde_json::Value>) -> serde_json::Value {
    let hal = platform::default_hal();
    let os = hal.os().bus_name();
    let caps = caps
        .and_then(|v| serde_json::from_value::<DeviceCaps>(v).ok())
        .unwrap_or_else(|| DeviceCaps::for_os(os));
    let required = renderbus::required_profile(&mc);
    match renderbus::select(os, host_arch(), required, &caps) {
        Some(p) => json!({
            "id": p.id, "backend": p.backend, "provides": p.provides,
            "note": p.note, "required": required,
        }),
        None => json!({ "id": null, "required": required,
            "reason": "设备无满足 GL 语义的加速路径（性能红线）" }),
    }
}

/// 生成启动计划（离线演示：内嵌 1.20.4 样例 + 离线账号）。
#[tauri::command]
fn plan_offline(player: String, memory_mb: u32) -> Result<serde_json::Value, String> {
    let version: model::VersionJson =
        serde_json::from_str(quartz_core::fixtures::VERSION_1_20_4).map_err(|e| e.to_string())?;
    let ctx = RuntimeCtx::new("linux", host_arch());
    let allowed: Vec<&model::Library> = version
        .libraries
        .iter()
        .filter(|l| meta::library_allowed(l, &ctx))
        .collect();
    let account = auth::offline_account(&player);
    let root = paths::minecraft_dir();

    let mut plan = jvmops::build_launch_plan(&jvmops::PlanInputs {
        ctx: &ctx,
        version: &version,
        allowed_libs: &allowed,
        libraries_root: &root.join("libraries"),
        natives_root: &root.join("natives"),
        assets_root: &root.join("assets"),
        versions_root: &root.join("versions"),
        instance_dir: &paths::game_root().join("instances").join("demo"),
        account: &account,
        memory_mb,
        java_major: runtime::normalize_java_major(
            version
                .java_version
                .as_ref()
                .map(|j| j.major_version)
                .unwrap_or_else(|| modkit::loader_requires_jvm_major("", &version.id)),
        ),
        java_path: None,
        window: None,
        client_jar_path: None,
        lwjgl_classes_jar: None,
        quick_play_server: None,
        skin_server_url: None,
    })
    .map_err(|e| e.to_string())?;

    serde_json::to_value(&plan).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// 离线账号
// ---------------------------------------------------------------------------

/// 离线登录：校验用户名 -> MD5 离线 UUID -> 写 files/accounts.json -> 直接进主界面。
#[tauri::command]
fn offline_login(name: String) -> Result<auth::Account, String> {
    // v0.2.66：登录事件入启动器事件日志。
    quartz_core::eventlog::event("AUTH", &format!("离线登录：{name}"));
    match auth::add_offline_account(&name) {
        Ok(acc) => {
            quartz_core::eventlog::event("AUTH", &format!("离线登录成功：{name}"));
            Ok(acc)
        }
        Err(e) => {
            quartz_core::eventlog::error("AUTH", &format!("离线登录失败：{name} —— {e}"));
            Err(e.to_string())
        }
    }
}

/// 当前选中账号；未登录返回 null。
#[tauri::command]
fn get_account() -> Option<auth::Account> {
    auth::active_account().unwrap_or(None)
}

/// 账号列表条目（附选中标记）。
#[derive(Serialize)]
pub struct AccountEntry {
    #[serde(flatten)]
    pub account: auth::Account,
    pub selected: bool,
}

/// 全部账号（供账户页管理）。
#[tauri::command]
fn list_accounts() -> Result<Vec<AccountEntry>, String> {
    let store = auth::load_store().map_err(|e| e.to_string())?;
    Ok(store
        .accounts
        .into_iter()
        .map(|a| {
            let selected = store.selected.as_deref() == Some(a.uuid.as_str());
            AccountEntry {
                account: a,
                selected,
            }
        })
        .collect())
}

/// 切换选中账号。
#[tauri::command]
fn select_account(uuid: String) -> Result<auth::Account, String> {
    let mut store = auth::load_store().map_err(|e| e.to_string())?;
    let account = store
        .accounts
        .iter()
        .find(|a| a.uuid == uuid)
        .cloned()
        .ok_or_else(|| "账号不存在".to_string())?;
    store.selected = Some(uuid);
    auth::save_store(&store).map_err(|e| e.to_string())?;
    Ok(account)
}

/// 删除账号；若删除的是选中账号，则自动选中剩余的最后一个。
#[tauri::command]
fn remove_account(uuid: String) -> Result<bool, String> {
    // v0.2.66：账号删除入事件日志（只记 uuid 前缀，不记用户数据）。
    quartz_core::eventlog::event(
        "AUTH",
        &format!("删除账号：{}…", uuid.chars().take(8).collect::<String>()),
    );
    let mut store = auth::load_store().map_err(|e| e.to_string())?;
    let before = store.accounts.len();
    store.accounts.retain(|a| a.uuid != uuid);
    let removed = store.accounts.len() != before;
    if !removed {
        return Ok(false);
    }
    if store.selected.as_deref() == Some(uuid.as_str()) {
        store.selected = store.accounts.last().map(|a| a.uuid.clone());
    }
    auth::save_store(&store).map_err(|e| e.to_string())?;
    Ok(true)
}

// ---------------------------------------------------------------------------
// 版本列表与下载
// ---------------------------------------------------------------------------

/// 版本列表条目（release 优先排序）。
#[derive(Debug, Clone, Serialize)]
pub struct VersionInfo {
    pub id: String,
    #[serde(rename = "type")]
    pub version_type: String,
    pub url: String,
}

/// 拉取真实 version_manifest_v2 并排序：release -> snapshot -> old_beta -> old_alpha。
#[tauri::command]
async fn list_versions() -> Result<Vec<VersionInfo>, String> {
    let client = meta::http_client();
    let manifest = meta::fetch_version_manifest(&client)
        .await
        .map_err(|e| format!("版本清单拉取失败：{e}"))?;
    const KIND_ORDER: [&str; 4] = ["release", "snapshot", "old_beta", "old_alpha"];
    let mut out = Vec::with_capacity(manifest.versions.len());
    for kind in KIND_ORDER {
        for v in manifest.versions.iter().filter(|v| v.kind == kind) {
            out.push(VersionInfo {
                id: v.id.clone(),
                version_type: v.kind.clone(),
                url: v.url.clone(),
            });
        }
    }
    for v in manifest
        .versions
        .iter()
        .filter(|v| !KIND_ORDER.contains(&v.kind.as_str()))
    {
        out.push(VersionInfo {
            id: v.id.clone(),
            version_type: v.kind.clone(),
            url: v.url.clone(),
        });
    }
    Ok(out)
}

/// 本地已安装版本（versions/<v>/<v>.jar 存在即为已安装）。
/// 检查单个版本 ID 是否可用（原版要求自身 jar；Fabric/Quilt/Forge/NeoForge 等继承版本要求 inheritsFrom 链可解析且基版本 jar 存在）。
fn is_version_playable(name: &str) -> bool {
    if paths::version_jar(name).exists() {
        return true;
    }
    meta::resolve_version_chain(name)
        .map(|r| paths::version_jar(&r.jar_version).exists())
        .unwrap_or(false)
}

/// 根据实例的 mc_version 与 LoaderSpec 查找已安装的加载器版本 ID（例如 `fabric-loader-0.20.1-26.4`）。
fn find_installed_loader_version(
    mc_version: &str,
    loader: &instance::LoaderSpec,
) -> Option<String> {
    let (exact_candidate, keyword, lv) = match loader {
        instance::LoaderSpec::Fabric { loader_version } => (
            Some(format!("fabric-loader-{loader_version}-{mc_version}")),
            "fabric",
            loader_version.as_str(),
        ),
        instance::LoaderSpec::Quilt { loader_version } => (
            Some(format!("quilt-loader-{loader_version}-{mc_version}")),
            "quilt",
            loader_version.as_str(),
        ),
        instance::LoaderSpec::NeoForge { version } => {
            (Some(format!("neoforge-{version}")), "neoforge", version.as_str())
        }
        instance::LoaderSpec::Forge { version } => {
            let legacy_cand = format!("{mc_version}-Forge{version}");
            if is_version_playable(&legacy_cand) {
                return Some(legacy_cand);
            }
            (Some(format!("{mc_version}-forge-{version}")), "forge", version.as_str())
        }
        instance::LoaderSpec::OptiFine { version } => {
            (None, "optifine", version.as_str())
        }
    };
    if let Some(cand) = exact_candidate {
        if is_version_playable(&cand) {
            return Some(cand);
        }
    }
    let dir = paths::versions_dir();
    let lv_lower = lv.to_ascii_lowercase();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        let mut matches = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let lower = name.to_ascii_lowercase();
            if !lower.contains(keyword) || (!lv_lower.is_empty() && !lower.contains(&lv_lower)) {
                continue;
            }
            if let Ok(resolved) = meta::resolve_version_chain(&name) {
                let mc_prefix = format!("{}-", mc_version.to_ascii_lowercase());
                let base_matches = resolved.base_id == mc_version || lower.starts_with(&mc_prefix);
                if base_matches && paths::version_jar(&resolved.jar_version).exists() {
                    matches.push(name);
                }
            }
        }
        matches.sort();
        matches.reverse();
        if let Some(found) = matches.into_iter().next() {
            return Some(found);
        }
    }
    None
}

/// 当指定了实例且调用方传入的是空串、实例 ID 或基版本 `mc_version` 时，
/// 自动解析为该实例绑定的已安装加载器版本 ID（如 `fabric-loader-0.20.1-26.4`），
/// 避免把整合包/模组实例误当成原版启动。
fn resolve_instance_version(version_id: &str, instance_id: Option<&str>) -> String {
    let Some(inst_id) = instance_id else {
        return version_id.to_string();
    };
    let Ok(Some(inst)) = instances_store().get(inst_id) else {
        return version_id.to_string();
    };
    let should_resolve = version_id.is_empty()
        || version_id == inst.mc_version
        || version_id == inst.id;
    if should_resolve {
        if let Some(loader) = &inst.loader {
            if inst.id != inst.mc_version && is_version_playable(&inst.id) {
                return inst.id;
            }
            if let Some(loader_vid) = find_installed_loader_version(&inst.mc_version, loader) {
                return loader_vid;
            }
        }
    }
    version_id.to_string()
}

#[tauri::command]
fn list_installed_versions() -> Vec<String> {
    let dir = paths::versions_dir();
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            if is_version_playable(&name) {
                out.push(name);
            }
        }
    }
    out.sort();
    out.reverse();
    out
}

/// 把 DownloadProgress 同步到全局 TaskSystem（任务菜单唯一数据源）。
/// 所有长操作共用：开始处 begin，事件处 track_task，结束处 finish/fail。
fn track_task(id: &str, ev: &instance::DownloadProgress) {
    let sys = quartz_core::game::TaskSystem::global();
    if let Some(err) = &ev.error {
        sys.fail(id, err);
    } else if ev.done {
        sys.finish(id, "完成");
    } else {
        sys.update(id, &ev.stage, ev.percent);
    }
}

/// 后台启动完整下载管线（8 并发 + SHA-1 校验 + 3 次重试 + 原子落盘），
/// 进度经 `download://progress` 事件上报 {stage,current,total,percent,file,done,error}。
#[tauri::command]
async fn download_game(
    version_id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    {
        let mut busy = state.downloading.lock().map_err(|_| "内部状态锁异常")?;
        if *busy {
            return Err("已有下载任务正在进行，请等待完成后再试".to_string());
        }
        *busy = true;
    }
    // 空间底线检查（精确需求在 instance::install_standard 内按缺失任务字节数校验）
    check_download_floor(&paths::game_root())?;
    let busy = state.downloading.clone();
    let app = app.clone();
    let task_id = format!("download-{version_id}");
    quartz_core::game::TaskSystem::global().begin(
        &task_id,
        "download",
        &format!("下载 Minecraft {version_id}"),
    );

    tauri::async_runtime::spawn(async move {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<instance::DownloadProgress>(128);
        let forwarder_app = app.clone();
        let task_id_events = task_id.clone();
        let forwarder = tokio::spawn(async move {
            while let Some(ev) = rx.recv().await {
                track_task(&task_id_events, &ev);
                let _ = forwarder_app.emit("download://progress", &ev);
            }
        });

        let client = meta::http_client();
        let result = instance::install_standard(&client, &version_id, tx).await;
        match &result {
            Ok(()) => quartz_core::game::TaskSystem::global().finish(&task_id, "安装完成"),
            Err(e) => quartz_core::game::TaskSystem::global().fail(&task_id, &e.to_string()),
        }
        if let Err(e) = &result {
            // 失败也走事件通道（UI 红字报错 + 可重试），绝不静默。
            let _ = app.emit(
                "download://progress",
                &instance::DownloadProgress {
                    stage: "error".to_string(),
                    current: 0,
                    total: 0,
                    percent: 0.0,
                    file: String::new(),
                    done: false,
                    error: Some(e.to_string()),
                },
            );
        }
        drop(result);
        if let Ok(mut busy) = busy.lock() {
            *busy = false;
        }
        // forwarder 在 tx 关闭后自然退出
        let _ = forwarder.await;
    });

    Ok(())
}

/// 标准游戏根目录绝对路径（UI 常显）。
#[tauri::command]
fn get_game_dir() -> String {
    paths::game_root().to_string_lossy().into_owned()
}

// ---------------------------------------------------------------------------
// JVM 运行时 pack（M0 启动链路）
// ---------------------------------------------------------------------------

/// JVM pack 状态：installed / version / path / 是否有下载源。
#[tauri::command]
fn get_runtime_status(java_major: u32) -> serde_json::Value {
    let java_major = runtime::normalize_java_major(java_major);
    json!({
        "installed": runtime::is_installed(java_major),
        "version": runtime::installed_version(java_major),
        "path": runtime::install_dir(java_major).to_string_lossy(),
        // M-i1：平台路由收录（iOS 走 ios pack 口径，与下载入口同源）
        "specAvailable": runtime::spec_available(java_major),
    })
}

/// 后台下载 JVM 运行时 pack，进度经 `runtime://progress` 上报（与下载游戏事件同构）。
#[tauri::command]
async fn download_runtime(
    java_major: u32,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let java_major = runtime::normalize_java_major(java_major);
    if state
        .runtime_busy
        .swap(true, std::sync::atomic::Ordering::SeqCst)
    {
        return Err("已有运行时下载任务正在进行".to_string());
    }
    check_download_floor(&paths::runtime_dir())?;
    let busy = state.runtime_busy.clone();
    let app = app.clone();
    let task_id = format!("runtime-{java_major}");
    quartz_core::game::TaskSystem::global().begin(&task_id, "runtime", &format!("Java {java_major} 运行时"));
    tauri::async_runtime::spawn(async move {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<DownloadProgress>(64);
        let forwarder_app = app.clone();
        let task_id_events = task_id.clone();
        let forwarder = tokio::spawn(async move {
            while let Some(ev) = rx.recv().await {
                track_task(&task_id_events, &ev);
                let _ = forwarder_app.emit("runtime://progress", &ev);
            }
        });

        let client = meta::http_client();
        let result = runtime::download_and_install(&client, java_major, host_arch(), tx).await;
        match &result {
            Ok(_) => quartz_core::game::TaskSystem::global().finish(&task_id, "运行时就绪"),
            Err(e) => quartz_core::game::TaskSystem::global().fail(&task_id, &e.to_string()),
        }
        if let Err(e) = &result {
            let _ = app.emit(
                "runtime://progress",
                &DownloadProgress {
                    stage: "error".to_string(),
                    current: 0,
                    total: 0,
                    percent: 0.0,
                    file: String::new(),
                    done: false,
                    error: Some(e.to_string()),
                },
            );
        }
        drop(result);
        busy.store(false, std::sync::atomic::Ordering::SeqCst);
        let _ = forwarder.await;
    });

    Ok(())
}

/// 本地导入 JRE pack（Pojav 式，v0.2.67）：支持 tar.xz / zip。source 缺省时
/// 扫 `<game_root>/jre-import/`（文件 App / adb 放入）取最新的包；也可传
/// 具体文件路径。进度与完成/错误事件走 `runtime://progress`（与在线下载
/// 同通道，UI ProgressCard 直接复用）。iOS 签名渠道语义见
/// runtime::import_local_pack：TrollStore 渠道伪签即可，AltStore/SideStore
/// 用随包内置。
#[tauri::command]
async fn runtime_import_pack(
    source: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<serde_json::Value, String> {
    if state
        .runtime_busy
        .swap(true, std::sync::atomic::Ordering::SeqCst)
    {
        return Err("已有运行时下载/导入任务正在进行".to_string());
    }
    let busy = state.runtime_busy.clone();
    // 落点文件：显式路径 or jre-import/ 目录里最新的 .tar.xz/.zip
    let src = match source {
        Some(p) => std::path::PathBuf::from(p),
        None => {
            let dir = paths::game_root().join("jre-import");
            let mut best: Option<(std::time::SystemTime, std::path::PathBuf)> = None;
            if dir.is_dir() {
                if let Ok(entries) = std::fs::read_dir(&dir) {
                    for e in entries.flatten() {
                        let p = e.path();
                        let name = p
                            .file_name()
                            .map(|n| n.to_string_lossy().to_lowercase())
                            .unwrap_or_default();
                        let supported = name.ends_with(".tar.xz")
                            || name.ends_with(".txz")
                            || name.ends_with(".zip");
                        if p.is_file() && supported {
                            let m = e
                                .metadata()
                                .and_then(|m| m.modified())
                                .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                            if best.as_ref().map(|(t, _)| m > *t).unwrap_or(true) {
                                best = Some((m, p));
                            }
                        }
                    }
                }
            }
            match best {
                Some((_, p)) => p,
                None => {
                    busy.store(false, std::sync::atomic::Ordering::SeqCst);
                    return Err(format!(
                        "导入目录里没有 .tar.xz / .zip 文件：{}（把 JRE 包经文件 App 放进该目录再点导入）",
                        dir.display()
                    ));
                }
            }
        }
    };

    let app = app.clone();
    let busy_in = busy.clone();
    let handle = tauri::async_runtime::spawn(async move {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<DownloadProgress>(64);
        let forwarder_app = app.clone();
        let forwarder = tokio::spawn(async move {
            while let Some(ev) = rx.recv().await {
                let _ = forwarder_app.emit("runtime://progress", &ev);
            }
        });
        let result = tokio::task::spawn_blocking(move || runtime::import_local_pack(&src, tx))
            .await
            .map_err(|e| format!("导入线程崩溃：{e}"))
            .and_then(|r| r.map_err(|e| e.to_string()));
        if let Err(e) = &result {
            let _ = app.emit(
                "runtime://progress",
                &DownloadProgress {
                    stage: "error".to_string(),
                    current: 0,
                    total: 0,
                    percent: 0.0,
                    file: String::new(),
                    done: false,
                    error: Some(e.clone()),
                },
            );
        }
        busy_in.store(false, std::sync::atomic::Ordering::SeqCst);
        let _ = forwarder.await;
        result.map(|dir| {
            json!({
                "installed": dir.display().to_string(),
                "source": "local-import",
            })
        })
    });
    match handle.await {
        Ok(inner) => inner,
        Err(e) => {
            busy.store(false, std::sync::atomic::Ordering::SeqCst);
            Err(format!("导入任务失败：{e}"))
        }
    }
}

// ---------------------------------------------------------------------------
// 渲染层 pack + LWJGL 安卓 pack（全部在线下载，APK 不内置）
// ---------------------------------------------------------------------------

/// 渲染器目录 + 安装状态 + 当前选中。
#[tauri::command]
fn list_renderers() -> serde_json::Value {
    let active = renderers::active();
    json!(renderers::catalog_for_current_platform()
        .iter()
        .map(|s| {
            #[cfg(target_os = "ios")]
            let installed = renderers::ios_renderer_available(s.id);
            #[cfg(not(target_os = "ios"))]
            let installed = renderers::is_installed(s.id);
            json!({
                "id": s.id,
                "name": s.name,
                "note": s.note,
                "eglLib": s.egl_lib,
                "glLib": s.gl_lib,
                "sizeHint": s.size_hint,
                "specAvailable": s.source.is_some(),
                "installed": installed,
                "active": s.id == active,
            })
        })
        .collect::<Vec<_>>())
}

/// 后台下载渲染层 pack，进度经 `renderer://progress` 上报。
#[tauri::command]
async fn download_renderer(
    id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    if state
        .renderer_busy
        .swap(true, std::sync::atomic::Ordering::SeqCst)
    {
        return Err("已有渲染层下载任务正在进行".to_string());
    }
    check_download_floor(&paths::runtime_dir())?;
    let busy = state.renderer_busy.clone();
    let app = app.clone();
    let task_id = format!("renderer-{id}");
    quartz_core::game::TaskSystem::global().begin(&task_id, "renderer", &format!("渲染层 {id}"));
    tauri::async_runtime::spawn(async move {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<DownloadProgress>(64);
        let forwarder_app = app.clone();
        let task_id_events = task_id.clone();
        let forwarder = tokio::spawn(async move {
            while let Some(ev) = rx.recv().await {
                track_task(&task_id_events, &ev);
                let _ = forwarder_app.emit("renderer://progress", &ev);
            }
        });

        let client = meta::http_client();
        let result = renderers::download_and_install(&client, &id, tx).await;
        match &result {
            Ok(_) => quartz_core::game::TaskSystem::global().finish(&task_id, "渲染层就绪"),
            Err(e) => quartz_core::game::TaskSystem::global().fail(&task_id, &e.to_string()),
        }
        if let Err(e) = &result {
            let _ = app.emit(
                "renderer://progress",
                &DownloadProgress {
                    stage: "error".to_string(),
                    current: 0,
                    total: 0,
                    percent: 0.0,
                    file: String::new(),
                    done: false,
                    error: Some(e.to_string()),
                },
            );
        }
        drop(result);
        busy.store(false, std::sync::atomic::Ordering::SeqCst);
        let _ = forwarder.await;
    });

    Ok(())
}

/// 选择当前渲染器（落盘 renderer.json）。
#[tauri::command]
fn set_active_renderer(id: String) -> Result<(), String> {
    renderers::set_active(&id).map_err(|e| e.to_string())
}

/// 删除已下载的外置渲染器。
#[tauri::command]
fn delete_renderer(id: String) -> Result<(), String> {
    renderers::delete_installed(&id).map_err(|e| e.to_string())
}

/// 游戏核心运行库状态（iOS：LWJGL3/SDL3/OpenAL/FreeType/Shaderc/SPIRV-Cross；Android：LWJGL3 移植包）。
#[tauri::command]
fn get_lwjgl_status() -> serde_json::Value {
    #[cfg(target_os = "ios")]
    {
        json!({
            "installed": lwjgl::is_ios_core_installed(),
            "path": lwjgl::ios_core_dir().to_string_lossy(),
            "name": "iOS 游戏核心运行库",
            "note": "含 LWJGL3 (lwjgl-ios.jar)、SDL3、OpenAL、FreeType、Shaderc、SPIRV-Cross 等核心动态库",
            "sizeHint": "~19 MB",
            "platform": "ios",
        })
    }
    #[cfg(not(target_os = "ios"))]
    {
        json!({
            "installed": lwjgl::is_installed(),
            "path": lwjgl::install_dir().to_string_lossy(),
            "name": "LWJGL3 游戏核心运行库",
            "note": "含 LWJGL 3.4.1 类库、OpenAL、FreeType、STB、TinyFD 与多版本 JNA 原生库",
            "sizeHint": "~10 MB",
            "platform": "android",
        })
    }
}

/// 删除已下载的游戏核心运行库（支持在「设置 → 资源」页手动清理与重下）。
#[tauri::command]
fn delete_lwjgl() -> Result<(), String> {
    #[cfg(target_os = "ios")]
    {
        lwjgl::delete_ios_core().map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "ios"))]
    {
        lwjgl::delete_installed().map_err(|e| e.to_string())
    }
}

/// 后台下载游戏核心运行库，进度经 `lwjgl://progress` 上报。
#[tauri::command]
async fn download_lwjgl(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    if state
        .lwjgl_busy
        .swap(true, std::sync::atomic::Ordering::SeqCst)
    {
        return Err("已有运行库下载任务正在进行".to_string());
    }
    check_download_floor(&paths::runtime_dir())?;
    let busy = state.lwjgl_busy.clone();
    let app = app.clone();
    let task_id = "lwjgl".to_string();
    #[cfg(target_os = "ios")]
    let task_label = "iOS 游戏核心运行库";
    #[cfg(not(target_os = "ios"))]
    let task_label = "LWJGL3 核心运行库";
    quartz_core::game::TaskSystem::global().begin(&task_id, "runtime", task_label);
    tauri::async_runtime::spawn(async move {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<DownloadProgress>(64);
        let forwarder_app = app.clone();
        let task_id_events = task_id.clone();
        let forwarder = tokio::spawn(async move {
            while let Some(ev) = rx.recv().await {
                track_task(&task_id_events, &ev);
                let _ = forwarder_app.emit("lwjgl://progress", &ev);
            }
        });

        let client = meta::http_client();
        #[cfg(target_os = "ios")]
        let result = lwjgl::download_and_install_ios_core(&client, tx).await;
        #[cfg(not(target_os = "ios"))]
        let result = lwjgl::download_and_install(&client, tx).await;
        match &result {
            Ok(_) => quartz_core::game::TaskSystem::global().finish(&task_id, "核心运行库就绪"),
            Err(e) => quartz_core::game::TaskSystem::global().fail(&task_id, &e.to_string()),
        }
        if let Err(e) = &result {
            let _ = app.emit(
                "lwjgl://progress",
                &DownloadProgress {
                    stage: "error".to_string(),
                    current: 0,
                    total: 0,
                    percent: 0.0,
                    file: String::new(),
                    done: false,
                    error: Some(e.to_string()),
                },
            );
        }
        drop(result);
        busy.store(false, std::sync::atomic::Ordering::SeqCst);
        let _ = forwarder.await;
    });

    Ok(())
}

// ---------------------------------------------------------------------------
// Modloader 安装 / 实例体系 / 微软与 authlib 登录 / 整合包 / 内容管理 / 设置
// （对标 FCL / 参照实现 的完整启动器功能面；编排全部在 quartz-core，命令层只做接线）
// ---------------------------------------------------------------------------

/// loader 类型校验与映射：fabric / quilt / forge / neoforge / optifine。
fn parse_loader_spec(loader: &str, loader_version: &str) -> Result<instance::LoaderSpec, String> {
    let lv = loader_version.to_string();
    match loader {
        "fabric" => Ok(instance::LoaderSpec::Fabric { loader_version: lv }),
        "quilt" => Ok(instance::LoaderSpec::Quilt { loader_version: lv }),
        "forge" => Ok(instance::LoaderSpec::Forge { version: lv }),
        "neoforge" => Ok(instance::LoaderSpec::NeoForge { version: lv }),
        "optifine" => Ok(instance::LoaderSpec::OptiFine { version: lv }),
        _ => Err(format!(
            "未知 loader 类型：{loader}（支持 fabric/quilt/forge/neoforge/optifine）"
        )),
    }
}

/// loader 版本列表条目。
#[derive(Serialize)]
pub struct LoaderEntry {
    pub version: String,
    pub stable: bool,
}

/// 某 MC 版本可用的 loader 版本列表。
#[tauri::command]
async fn list_loader_versions(loader: String, mc: String) -> Result<Vec<LoaderEntry>, String> {
    let out = match loader.as_str() {
        "fabric" => modkit::loaders::list_fabric_loaders(&mc)
            .await
            .map_err(|e| format!("Fabric 版本列表拉取失败：{e}"))?
            .into_iter()
            .map(|v| LoaderEntry {
                version: v.version,
                stable: v.stable,
            })
            .collect(),
        "quilt" => modkit::loaders::list_quilt_loaders(&mc)
            .await
            .map_err(|e| format!("Quilt 版本列表拉取失败：{e}"))?
            .into_iter()
            .map(|v| LoaderEntry {
                version: v.version,
                stable: v.stable,
            })
            .collect(),
        "forge" => modkit::loaders::list_forge_versions(&mc)
            .await
            .map_err(|e| format!("Forge 版本列表拉取失败：{e}"))?
            .into_iter()
            .map(|v| LoaderEntry {
                version: v,
                stable: true,
            })
            .collect(),
        "neoforge" => modkit::loaders::list_neoforge_versions(&mc)
            .await
            .map_err(|e| format!("NeoForge 版本列表拉取失败：{e}"))?
            .into_iter()
            .map(|v| LoaderEntry {
                version: v,
                stable: true,
            })
            .collect(),
        "optifine" => modkit::loaders::list_optifine_versions(&mc)
            .await
            .map_err(|e| format!("OptiFine 版本列表拉取失败：{e}"))?
            .into_iter()
            .map(|v| LoaderEntry {
                version: v.name.trim_start_matches("OptiFine ").to_string(),
                stable: true,
            })
            .collect(),
        _ => return Err(format!("未知 loader 类型：{loader}")),
    };
    Ok(out)
}

/// 安装 modloader（基版本缺失自动先装原版；进度经 `loader://progress` 上报）。
#[tauri::command]
async fn install_loader_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
    mc: String,
    loader: String,
    loader_version: String,
    installer_mode: Option<String>,
) -> Result<(), String> {
    if state
        .downloading
        .lock()
        .map_err(|_| "内部状态锁异常")?
        .clone()
    {
        return Err("已有下载任务正在进行，请等待完成后再试".to_string());
    }
    let spec = parse_loader_spec(&loader, &loader_version)?;
    check_download_floor(&paths::game_root())?;
    *state.downloading.lock().map_err(|_| "内部状态锁异常")? = true;
    let busy = state.downloading.clone();
    let app = app.clone();
    let task_id = format!("loader-{mc}-{loader}");
    quartz_core::game::TaskSystem::global().begin(
        &task_id,
        "download",
        &format!("安装 {loader}（MC {mc}）"),
    );

    tauri::async_runtime::spawn(async move {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<instance::DownloadProgress>(128);
        let forwarder_app = app.clone();
        let task_id_events = task_id.clone();
        let forwarder = tokio::spawn(async move {
            while let Some(ev) = rx.recv().await {
                track_task(&task_id_events, &ev);
                let _ = forwarder_app.emit("loader://progress", &ev);
            }
        });
        let client = meta::http_client();
        let forge_mode = match installer_mode.as_deref() {
            Some("jvm") | Some("official") | Some("official_jvm") => {
                instance::ForgeInstallerMode::OfficialJvm
            }
            _ => instance::ForgeInstallerMode::Rust,
        };
        let result = instance::install_loader_with_mode(&client, &mc, &spec, forge_mode, tx).await;
        match &result {
            Ok(vid) => {
                // 安装完成后立即登记为实例，避免 Fabric/Quilt 等继承型版本在「版本」页消失。
                let store = instances_store();
                if let Ok(existing) = store.load() {
                    if !existing.iter().any(|i| i.id == *vid) {
                        let loader_label = match &spec {
                            instance::LoaderSpec::Fabric { loader_version } => {
                                format!("Fabric {loader_version}")
                            }
                            instance::LoaderSpec::Quilt { loader_version } => {
                                format!("Quilt {loader_version}")
                            }
                            instance::LoaderSpec::Forge { version } => format!("Forge {version}"),
                            instance::LoaderSpec::NeoForge { version } => {
                                format!("NeoForge {version}")
                            }
                            instance::LoaderSpec::OptiFine { version } => {
                                format!("OptiFine {version}")
                            }
                        };
                        let java_major = runtime::normalize_java_major(
                            meta::resolve_version_chain(vid)
                                .ok()
                                .and_then(|r| r.version.java_version.map(|j| j.major_version))
                                .unwrap_or_else(|| {
                                    quartz_core::modkit::loader_requires_jvm_major(&loader, &mc)
                                }),
                        );
                        let _ = store.create(instance::CreateInstance {
                            id: vid.clone(),
                            name: format!("{mc} · {loader_label}"),
                            mc_version: mc.clone(),
                            loader: Some(spec.clone()),
                            java_major,
                            memory_mb: 0,
                        });
                    }
                }
                quartz_core::game::TaskSystem::global().finish(&task_id, "安装完成");
            }
            Err(e) => quartz_core::game::TaskSystem::global().fail(&task_id, &e.to_string()),
        }
        if let Err(e) = &result {
            let _ = app.emit(
                "loader://progress",
                &instance::DownloadProgress {
                    stage: "error".to_string(),
                    current: 0,
                    total: 0,
                    percent: 0.0,
                    file: String::new(),
                    done: false,
                    error: Some(e.to_string()),
                },
            );
        }
        drop(result);
        if let Ok(mut busy) = busy.lock() {
            *busy = false;
        }
        let _ = forwarder.await;
    });
    Ok(())
}

// ---- 实例体系（FCL 版本隔离语义） ----

fn instances_store() -> instance::InstanceStore {
    instance::InstanceStore::new(paths::minecraft_dir().join("instances"))
}

/// v0.2.42 版本自动识别：扫描 versions/ 目录（含手拷/外部启动器遗留的版本），
/// 把「有 <v>/<v>.json + <v>/<v>.jar 但不在实例登记表」的版本自动注册为实例
///（FCL/ZL2/Pojav 同款「自动识别游戏目录」语义），幂等可重复调用。
fn import_existing_versions() -> Result<Vec<serde_json::Value>, String> {
    let store = instances_store();
    let existing: Vec<instance::Instance> = store.load().map_err(|e| e.to_string())?;
    let have: std::collections::HashSet<String> = existing.iter().map(|i| i.id.clone()).collect();
    let dismissed: std::collections::HashSet<String> = settings::load()
        .dismissed_versions
        .into_iter()
        .collect();
    let vdir = paths::versions_dir();
    let mut imported: Vec<instance::Instance> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&vdir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || name == "instances" || name == "natives" {
                continue;
            }
            let dir = entry.path();
            let json_path = dir.join(format!("{name}.json"));
            let jar_path = dir.join(format!("{name}.jar"));
            if !json_path.is_file() || have.contains(&name) || dismissed.contains(&name) {
                continue;
            }
            // 支持 Fabric/Quilt/Forge 等继承型与旧版 Forge 版本（含无自身 .jar 但可回退基版本 jar）。
            let inherits_ready = if jar_path.is_file() {
                true
            } else {
                is_version_playable(&name)
            };
            if !inherits_ready {
                continue;
            }
            // 版本 JSON 解析失败也照样导入（jar 存在即可启动；mc_version 取目录名）。
            let (mc_version, java_major, loader) = std::fs::read_to_string(&json_path)
                .ok()
                .and_then(|t| serde_json::from_str::<model::VersionJson>(&t).ok())
                .map(|v| {
                    let major = runtime::normalize_java_major(
                        v.java_version
                            .as_ref()
                            .map(|j| j.major_version)
                            .or_else(|| {
                                meta::resolve_version_chain(&name)
                                    .ok()
                                    .and_then(|r| r.version.java_version.map(|j| j.major_version))
                            })
                        .unwrap_or_else(|| {
                            // 无 javaVersion 字段的旧版本：1.17+ = Java 17，其余 = 8。
                            // Mojang 26.x 年份版本号起要求 Java 25。
                            let yearly_modern =
                                v.id.split('.')
                                    .next()
                                    .and_then(|p| p.parse::<u32>().ok())
                                    .map(|y| y >= 26)
                                    .unwrap_or(false);
                            if yearly_modern {
                                25
                            } else {
                                let minor: u32 = v
                                    .id
                                    .split('.')
                                    .nth(1)
                                    .and_then(|s| s.split('.').next().and_then(|s| s.parse().ok()))
                                    .unwrap_or(0);
                                if minor >= 17 && v.id.starts_with("1.") {
                                    17
                                } else {
                                    8
                                }
                            }
                        }),
                    );
                    let loader = detect_loader_from_json(&v);
                    let base_mc = v.inherits_from.clone().unwrap_or_else(|| v.id.clone());
                    (base_mc, major, loader)
                })
                .unwrap_or((name.clone(), 17, None));
            let input = instance::CreateInstance {
                id: name.clone(),
                name: name.clone(),
                mc_version: mc_version.clone(),
                loader,
                java_major,
                memory_mb: 0,
            };
            match store.create(input) {
                Ok(inst) => imported.push(inst),
                Err(_) => continue,
            }
        }
    }
    if !imported.is_empty() {
        eprintln!(
            "[quartz] 版本自动识别：导入 {} 个已装版本（{}）",
            imported.len(),
            imported
                .iter()
                .map(|i| i.id.clone())
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    // 返回合并后的完整列表（与 list_instances 同构，同时触发旧实例 javaMajor 自动修正）。
    list_instances()
}

/// 从版本 JSON 推断 loader（fabric/forge/quilt/neoforge 的 library 特征）。
fn detect_loader_from_json(v: &model::VersionJson) -> Option<instance::LoaderSpec> {
    let hay = v
        .libraries
        .iter()
        .map(|l| l.name.clone())
        .collect::<Vec<_>>()
        .join(" ");
    if hay.contains("net.fabricmc:fabric-loader") {
        // loader 版本无法从基版本 JSON 精确还原 → 宽泛匹配 library 名。
        let ver = v
            .libraries
            .iter()
            .find(|l| l.name.contains("net.fabricmc:fabric-loader"))
            .and_then(|l| l.name.split(':').nth(2).map(String::from));
        return Some(instance::LoaderSpec::Fabric {
            loader_version: ver.unwrap_or_else(|| "unknown".into()),
        });
    }
    if hay.contains("org.quiltmc:quilt-loader") {
        return Some(instance::LoaderSpec::Quilt {
            loader_version: "unknown".into(),
        });
    }
    if hay.contains("net.neoforged:forge") {
        return Some(instance::LoaderSpec::NeoForge {
            version: "unknown".into(),
        });
    }
    if hay.contains("net.minecraftforge:forge") || hay.contains("net.minecraftforge:minecraftforge") {
        let ver = v
            .libraries
            .iter()
            .find(|l| {
                l.name.starts_with("net.minecraftforge:forge:")
                    || l.name.starts_with("net.minecraftforge:minecraftforge:")
            })
            .and_then(|l| l.name.split(':').nth(2).map(String::from))
            .unwrap_or_else(|| "unknown".into());
        return Some(instance::LoaderSpec::Forge { version: ver });
    }
    None
}

/// loader 描述（与 list_instances 同款映射）。
fn loader_desc_of(i: &instance::Instance) -> String {
    i.loader
        .as_ref()
        .map(|l| match l {
            instance::LoaderSpec::Fabric { loader_version } => {
                format!("Fabric {loader_version}")
            }
            instance::LoaderSpec::Quilt { loader_version } => format!("Quilt {loader_version}"),
            instance::LoaderSpec::Forge { version } => format!("Forge {version}"),
            instance::LoaderSpec::NeoForge { version } => format!("NeoForge {version}"),
            instance::LoaderSpec::OptiFine { version } => format!("OptiFine {version}"),
        })
        .unwrap_or_else(|| "原版".to_string())
}

/// 实例列表（附选中标记与 loader 描述）。
#[tauri::command]
fn list_instances() -> Result<Vec<serde_json::Value>, String> {
    let store = instances_store();
    let list = store.load().map_err(|e| e.to_string())?;
    let selected = settings::load().selected_instance;
    Ok(list
        .into_iter()
        .map(|i| {
            let loader_desc = i
                .loader
                .as_ref()
                .map(|l| match l {
                    instance::LoaderSpec::Fabric { loader_version } => {
                        format!("Fabric {loader_version}")
                    }
                    instance::LoaderSpec::Quilt { loader_version } => {
                        format!("Quilt {loader_version}")
                    }
                    instance::LoaderSpec::Forge { version } => format!("Forge {version}"),
                    instance::LoaderSpec::NeoForge { version } => format!("NeoForge {version}"),
                    instance::LoaderSpec::OptiFine { version } => format!("OptiFine {version}"),
                })
                .unwrap_or_else(|| "原版".to_string());
            let loader_version_id = i
                .loader
                .as_ref()
                .and_then(|l| find_installed_loader_version(&i.mc_version, l));
            // 自动修复旧版 instances.json 中残留的过低 javaMajor（如 26.x 之前被写入 8/21）：
            // 仅在记录值低于版本链/MC 最低要求时升级并回写，保留用户显式调高的版本。
            let required_java = runtime::normalize_java_major(
                loader_version_id
                    .as_deref()
                    .and_then(|vid| meta::resolve_version_chain(vid).ok())
                    .and_then(|r| r.version.java_version.map(|j| j.major_version))
                    .or_else(|| {
                        meta::resolve_version_chain(&i.id)
                            .ok()
                            .and_then(|r| r.version.java_version.map(|j| j.major_version))
                    })
                    .or_else(|| {
                        meta::resolve_version_chain(&i.mc_version)
                            .ok()
                            .and_then(|r| r.version.java_version.map(|j| j.major_version))
                    })
                    .unwrap_or_else(|| modkit::loader_requires_jvm_major("", &i.mc_version)),
            );
            let normalized_stored = runtime::normalize_java_major(i.java_major);
            let java_major = normalized_stored.max(required_java);
            if java_major != i.java_major {
                let _ = store.update(&i.id, |inst| inst.java_major = java_major);
            }
            json!({
                "id": i.id,
                "name": i.name,
                "mcVersion": i.mc_version,
                "loaderDesc": loader_desc,
                "loaderVersionId": loader_version_id,
                "javaMajor": java_major,
                "memoryMb": i.memory_mb,
                "renderer": i.renderer,
                "createdAt": i.created_at,
                "selected": selected.as_deref() == Some(i.id.as_str()),
            })
        })
        .collect())
}

/// v0.2.42：版本自动识别（import_existing_versions 的 Tauri 命令门面；
/// list_instances 已内置导入，此命令给 UI 手动「重新扫描」入口）。
#[tauri::command]
fn import_versions_cmd() -> Result<Vec<serde_json::Value>, String> {
    import_existing_versions()
}

// ---- v0.2.42 账号皮肤（本地 Yggdrasil 通道，见 quartz_core::skin） ----

/// 上传/更新账号皮肤（bytes = PNG 原始字节；model = classic|slim）。
#[tauri::command]
fn set_account_skin(uuid: String, model: String, bytes: Vec<u8>) -> Result<(), String> {
    let path = quartz_core::skin::save_skin(&uuid, &bytes).map_err(|e| e.to_string())?;
    let model = if model == "slim" { "slim" } else { "classic" }.to_string();
    let mut store = auth::load_store().map_err(|e| e.to_string())?;
    let acc = store
        .accounts
        .iter_mut()
        .find(|a| a.uuid == uuid)
        .ok_or_else(|| "账号不存在".to_string())?;
    acc.skin = Some(auth::SkinSpec { path, model });
    auth::save_store(&store).map_err(|e| e.to_string())?;
    Ok(())
}

/// 清除账号皮肤（删除 PNG + 摘掉 spec）。
#[tauri::command]
fn clear_account_skin(uuid: String) -> Result<(), String> {
    quartz_core::skin::remove_skin(&uuid);
    let mut store = auth::load_store().map_err(|e| e.to_string())?;
    if let Some(acc) = store.accounts.iter_mut().find(|a| a.uuid == uuid) {
        acc.skin = None;
    }
    auth::save_store(&store).map_err(|e| e.to_string())?;
    Ok(())
}

/// 读取账号皮肤（预览用 data URL；无皮肤 = null；v0.2.52 起附 capeUrl）。
/// v0.2.58 第三方账号皮肤根治：外置登录（authlib）账号本地无皮肤时，由
/// Rust 侧直接拉取皮肤站公开 profile 纹理并落盘回写。此前该拉取在前端
/// （v0.2.55）：APK CSP 无 connect-src 直连必拦 → 兜底 proxy_icon 仅
/// https 且 ≤2MB —— http 纹理站/超限全灭，重登也无济于事。Rust reqwest
/// 无 CSP/CORS 概念、http/https 通吃、无体积门槛，且与启动链
/// sync_account_skin 同源（落盘后 3D 预览/账号卡/启动注入三处一致）。
/// 返回附 source（local|server|none）与 note（失败原因，来源徽章下方展示）。
/// 读取本机已下载的官方 client.jar 内的原版 Steve / Alex 皮肤（带本地缓存），
/// 未下载任何游戏客户端时返回 null，由前端回退到像素纹理兜底图。
#[tauri::command]
fn get_default_skins() -> serde_json::Value {
    let encode = |slim: bool| -> Option<String> {
        let bytes = quartz_core::skin::read_vanilla_default_skin(slim)?;
        let b64s = base64::engine::general_purpose::STANDARD.encode(&bytes);
        Some(format!("data:image/png;base64,{b64s}"))
    };
    json!({
        "steve": encode(false),
        "alex": encode(true),
    })
}

#[tauri::command]
async fn get_account_skin(uuid: String) -> Result<serde_json::Value, String> {
    let store = auth::load_store().map_err(|e| e.to_string())?;
    let Some(acc0) = store.accounts.iter().find(|a| a.uuid == uuid) else {
        return Ok(json!({
            "model": null, "dataUrl": null, "capeUrl": null,
            "source": "none", "note": null,
        }));
    };
    let mut acc = acc0.clone();
    let is_authlib = matches!(acc.kind, auth::AccountKind::Authlib);
    // iOS 重装/更新后沙盒容器 UUID 会变化，旧绝对路径会失效；先按当前容器路径兜底修正，
    // 若本地文件仍不存在则视为缺失并重新从皮肤站拉取。
    if let Some(ref mut spec) = acc.skin {
        if !spec.path.is_file() {
            let current = quartz_core::skin::skin_file(&acc.uuid);
            if current.is_file() {
                spec.path = current;
            }
        }
    }
    if let Some(ref cp) = acc.cape_path {
        if !Path::new(cp).is_file() {
            let current = quartz_core::skin::cape_file(&acc.uuid);
            if current.is_file() {
                acc.cape_path = Some(current.to_string_lossy().into_owned());
            }
        }
    }
    let has_valid_skin = acc.skin.as_ref().is_some_and(|s| s.path.is_file());
    let mut source = if has_valid_skin { "local" } else { "none" };
    let mut note: Option<String> = None;
    if is_authlib && !has_valid_skin {
        match acc.authlib_server.as_deref().filter(|s| !s.is_empty()) {
            None => {
                note = Some("账号缺少认证服务器地址，无法从皮肤站获取".into());
            }
            Some(server) => {
                let client = meta::http_client();
                // 先诊断（区分「站点不可达」与「账号未上传」），再同步落盘。
                match auth::authlib::fetch_profile_textures(&client, server, &acc.uuid).await {
                    Err(e) => {
                        note = Some(format!("皮肤站访问失败：{e:.160}"));
                    }
                    Ok(None) => {
                        note = Some("皮肤站上该账号未上传皮肤（公开 profile 无纹理）".into());
                    }
                    Ok(Some(_)) => match auth::authlib::sync_account_skin(&client, &acc).await {
                        Some(updated) => {
                            acc = updated;
                            source = "server";
                            // 落盘回写（与启动链 sync 同通道）：下次进页秒开。
                            let mut st2 = auth::load_store().map_err(|e| e.to_string())?;
                            if let Some(slot) = st2.accounts.iter_mut().find(|a| a.uuid == uuid) {
                                *slot = acc.clone();
                            }
                            let _ = auth::save_store(&st2);
                        }
                        None => {
                            note = Some("皮肤纹理已取到，但皮肤/披风下载或落盘失败".into());
                        }
                    },
                }
            }
        }
    }
    // 披风：与皮肤互不依赖（可只有披风），读 cape_path 落盘文件转 data URL。
    let cape_url = acc
        .cape_path
        .as_ref()
        .and_then(|p| std::fs::read(p).ok())
        .map(|bytes| {
            let b64s = base64::engine::general_purpose::STANDARD.encode(&bytes);
            format!("data:image/png;base64,{b64s}")
        });
    let Some(spec) = acc.skin.clone() else {
        return Ok(json!({
            "model": null, "dataUrl": null, "capeUrl": cape_url,
            "source": source, "note": note,
        }));
    };
    match std::fs::read(&spec.path) {
        Ok(bytes) => {
            let b64s = base64::engine::general_purpose::STANDARD.encode(&bytes);
            Ok(json!({
                "model": spec.model,
                "dataUrl": format!("data:image/png;base64,{b64s}"),
                "capeUrl": cape_url,
                "source": source,
                "note": note,
            }))
        }
        // 皮肤文件丢失时不整体失败：模型回 null，披风仍可预览。
        Err(_) => Ok(json!({
            "model": null, "dataUrl": null, "capeUrl": cape_url,
            "source": source, "note": note,
        })),
    }
}

// ---- v0.2.52 账号披风（与皮肤同走本机 Yggdrasil CAPE 通道，见 quartz_core::skin） ----

/// 上传/更新账号披风（bytes = PNG 原始字节；落 <game_root>/skins/<uuid>-cape.png）。
#[tauri::command]
fn set_account_cape(uuid: String, bytes: Vec<u8>) -> Result<(), String> {
    let path = quartz_core::skin::save_cape(&uuid, &bytes).map_err(|e| e.to_string())?;
    let mut store = auth::load_store().map_err(|e| e.to_string())?;
    let acc = store
        .accounts
        .iter_mut()
        .find(|a| a.uuid == uuid)
        .ok_or_else(|| "账号不存在".to_string())?;
    acc.cape_path = Some(path.to_string_lossy().into_owned());
    auth::save_store(&store).map_err(|e| e.to_string())?;
    Ok(())
}

/// 清除账号披风（删除 PNG + 摘掉 cape_path；与 clear_account_skin 同构）。
#[tauri::command]
fn clear_account_cape(uuid: String) -> Result<(), String> {
    quartz_core::skin::remove_cape(&uuid);
    let mut store = auth::load_store().map_err(|e| e.to_string())?;
    if let Some(acc) = store.accounts.iter_mut().find(|a| a.uuid == uuid) {
        acc.cape_path = None;
    }
    auth::save_store(&store).map_err(|e| e.to_string())?;
    Ok(())
}

// ---- v0.2.42 设置项：下载线程数 / 版本隔离 ----

#[tauri::command]
fn save_download_threads(threads: u32) -> Result<(), String> {
    // v0.2.66：手动档上限 64 -> 1024（与主流启动器数百并发同量级）。
    let mut s = settings::load();
    s.download_threads = Some(threads.clamp(0, 1024));
    settings::save(&s).map_err(|e| e.to_string())
}

#[tauri::command]
fn save_version_isolation(on: bool) -> Result<(), String> {
    let mut s = settings::load();
    s.version_isolation = Some(on);
    settings::save(&s).map_err(|e| e.to_string())
}

#[tauri::command]
fn save_skip_integrity_check(on: bool) -> Result<(), String> {
    settings::set_skip_integrity_check(on)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// 将当前超分与帧生成配置同步到进程环境变量（及 iOS MetalFX 代理层）。
pub(crate) fn apply_upscale_env_current_process() {
    let cfg = settings::effective_upscale();
    let envs = cfg.to_env_vars(std::env::consts::OS);
    for (k, v) in &envs {
        std::env::set_var(k, v);
    }
    #[cfg(target_os = "ios")]
    {
        extern "C" {
            fn quartz_ios_configure_upscale(
                backend: *const std::os::raw::c_char,
                render_scale: f32,
                sharpness: f32,
                frame_gen: std::os::raw::c_int,
                frame_gen_min_fps: std::os::raw::c_int,
            );
        }
        let resolved = cfg.resolve_backend("ios");
        let backend_str = match resolved {
            quartz_core::upscale::UpscaleBackend::MetalFx => "metalfx",
            quartz_core::upscale::UpscaleBackend::Fsr31 => "fsr31",
            quartz_core::upscale::UpscaleBackend::Auto => "auto",
            quartz_core::upscale::UpscaleBackend::Off => "off",
        };
        if let Ok(c_backend) = std::ffi::CString::new(backend_str) {
            unsafe {
                quartz_ios_configure_upscale(
                    c_backend.as_ptr(),
                    cfg.effective_render_scale(),
                    cfg.sharpness.clamp(0.0, 1.0),
                    if cfg.frame_gen { 1 } else { 0 },
                    cfg.frame_gen_min_fps.clamp(15, 120) as std::os::raw::c_int,
                );
            }
        }
    }
}

#[tauri::command]
fn save_upscale_settings(
    upscale: quartz_core::upscale::UpscaleConfig,
) -> Result<quartz_core::upscale::UpscaleConfig, String> {
    settings::set_upscale(upscale).map_err(|e| e.to_string())?;
    apply_upscale_env_current_process();
    Ok(settings::effective_upscale())
}

/// v0.2.42 模组图标代理：后端拉取图片字节（跟随重定向 + 8s 超时 + UA），
/// 返回 data URL —— WebView 直连 forgecdn/Cloudflare 不稳（用户实测「图片异常」），
/// 后端 reqwest 走与下载一致的候选/重试策略更可靠。
#[tauri::command]
async fn proxy_icon(url: String) -> Result<Option<String>, String> {
    // v0.2.43：放宽为任意 http(s) 图源，限 2MB；新增有界内存缓存（最多 128 条、
    // 单条 ≤ 512KB）与 HTTP 2xx 校验，避免列表回滚重复拉图及 404 HTML 伪装成损坏图片。
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Ok(None);
    }
    static ICON_CACHE: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, String>>> =
        std::sync::OnceLock::new();
    let cache = ICON_CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(hit) = guard.get(&url) {
            return Ok(Some(hit.clone()));
        }
    }
    let client = meta::http_client();
    match client
        .get(&url)
        .timeout(std::time::Duration::from_secs(15))
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => {
            // v0.2.43：透传 Content-Type（此前固定 image/png，jpg/webp 图标会花）。
            let mime = resp
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .map(|s| s.split(';').next().unwrap_or("").trim().to_string())
                .filter(|s| s.starts_with("image/"));
            if let Ok(bytes) = resp.bytes().await {
                if !bytes.is_empty() && bytes.len() < 2 * 1024 * 1024 {
                    let b64s = base64::engine::general_purpose::STANDARD.encode(&bytes);
                    let mime = mime.unwrap_or_else(|| "image/png".into());
                    let data_url = format!("data:{mime};base64,{b64s}");
                    if bytes.len() <= 512 * 1024 {
                        if let Ok(mut guard) = cache.lock() {
                            if guard.len() >= 128 {
                                guard.clear();
                            }
                            guard.insert(url, data_url.clone());
                        }
                    }
                    return Ok(Some(data_url));
                }
            }
            Ok(None)
        }
        _ => Ok(None),
    }
}

/// 新建实例（不触发下载；首次启动按需安装版本与 loader）。
#[tauri::command]
fn create_instance_cmd(
    name: String,
    mc_version: String,
    loader: Option<String>,
    loader_version: Option<String>,
) -> Result<serde_json::Value, String> {
    let spec = match (&loader, &loader_version) {
        (Some(l), Some(v)) => Some(parse_loader_spec(l, v)?),
        (Some(_), None) => return Err("指定了 loader 但缺少 loader 版本".to_string()),
        _ => None,
    };
    // java 主版本：优先 loader 要求，其次基版本（安装时由版本 JSON 决定）
    let java_major = spec
        .as_ref()
        .map(|_| modkit::loader_requires_jvm_major(loader.as_ref().unwrap(), &mc_version))
        .unwrap_or_else(|| modkit::loader_requires_jvm_major("", &mc_version));
    let input = instance::CreateInstance {
        id: format!("{}-{}", mc_version.replace('.', "_"), chrono_like_id()),
        name: name.trim().to_string(),
        mc_version: mc_version.clone(),
        loader: spec,
        java_major,
        memory_mb: 0,
    };
    let inst = instances_store().create(input).map_err(|e| e.to_string())?;
    settings::save(&settings::Settings {
        selected_instance: Some(inst.id.clone()),
        ..settings::load()
    })
    .map_err(|e| e.to_string())?;
    Ok(json!({ "id": inst.id, "name": inst.name }))
}

fn chrono_like_id() -> String {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("{n:x}")
}

/// 删除实例（含实例目录与不再被其他实例引用的 versions/<id> 目录，避免下次刷新时被自动重新导入）。
#[tauri::command]
fn delete_instance_cmd(id: String) -> Result<bool, String> {
    let store = instances_store();
    let target = store.get(&id).map_err(|e| e.to_string())?;
    let loader_vid = target.as_ref().and_then(|inst| {
        inst.loader
            .as_ref()
            .and_then(|l| find_installed_loader_version(&inst.mc_version, l))
    });
    let ok = store.delete(&id).map_err(|e| e.to_string())?;

    // 收集仍存活实例所依赖的所有版本目录（自身 id、mc_version、加载器版本及 inheritsFrom 基版本），
    // 仅删除无任何剩余实例引用的 versions/<cand> 目录。
    let remaining = store.load().unwrap_or_default();
    let mut protected: std::collections::HashSet<String> = std::collections::HashSet::new();
    for other in &remaining {
        protected.insert(other.id.clone());
        protected.insert(other.mc_version.clone());
        if let Some(l) = &other.loader {
            if let Some(vid) = find_installed_loader_version(&other.mc_version, l) {
                protected.insert(vid.clone());
                if let Ok(resolved) = meta::resolve_version_chain(&vid) {
                    protected.insert(resolved.base_id);
                    protected.insert(resolved.jar_version);
                }
            }
        }
        if let Ok(resolved) = meta::resolve_version_chain(&other.id) {
            protected.insert(resolved.base_id);
            protected.insert(resolved.jar_version);
        }
    }

    let mut candidates = Vec::new();
    candidates.push(id.clone());
    if let Some(vid) = loader_vid {
        if !candidates.contains(&vid) {
            candidates.push(vid);
        }
    }
    let vdir = paths::versions_dir();
    let mut kept_protected: Vec<String> = Vec::new();
    for cand in candidates {
        if cand.is_empty()
            || cand.contains('/')
            || cand.contains('\\')
            || cand.contains("..")
        {
            continue;
        }
        if protected.contains(&cand) {
            kept_protected.push(cand);
            continue;
        }
        let target_vdir = vdir.join(&cand);
        if target_vdir.is_dir() {
            let _ = std::fs::remove_dir_all(&target_vdir);
        }
    }

    let mut s = settings::load();
    let mut dirty = false;
    if s.selected_instance.as_deref() == Some(id.as_str()) {
        s.selected_instance = None;
        dirty = true;
    }
    for kept in kept_protected {
        if !s.dismissed_versions.contains(&kept) {
            s.dismissed_versions.push(kept);
            dirty = true;
        }
    }
    if dirty {
        settings::save(&s).map_err(|e| e.to_string())?;
    }
    Ok(ok)
}

/// 选中实例（None = 回到全局 .minecraft）。
#[tauri::command]
fn select_instance(id: Option<String>) -> Result<(), String> {
    if let Some(i) = &id {
        let _ = instances_store()
            .get(i)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("实例不存在：{i}"))?;
    }
    settings::save(&settings::Settings {
        selected_instance: id,
        ..settings::load()
    })
    .map_err(|e| e.to_string())
}

/// 修改实例内存分配（0 = 跟随全局设置，512–8192 = 独立覆盖）。
#[tauri::command]
fn set_instance_memory(id: String, memory_mb: u32) -> Result<(), String> {
    if memory_mb != 0 && !(512..=8192).contains(&memory_mb) {
        return Err("实例内存应为 0（跟随全局）或 512–8192 MB".into());
    }
    instances_store()
        .update(&id, |i| i.memory_mb = memory_mb)
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// 修改实例渲染器（None = 自动）。
#[tauri::command]
fn set_instance_renderer(id: String, renderer: Option<String>) -> Result<(), String> {
    instances_store()
        .update(&id, |i| i.renderer = renderer)
        .map_err(|e| e.to_string())?;
    Ok(())
}

// ---- 微软账号（设备码） ----

/// 微软设备码登录：后台轮询直到成功/失败。
/// 事件：`ms://prompt`（DeviceCodeResp，展示 user_code + verification_uri）、
/// `ms://result`（{ ok, account?, error? }）。
/// client_id 必须在设置页配置项目自有 Azure Public Client ID。
/// 在系统浏览器中打开外部链接（微软登录验证页等，iOS 走 UIApplication openURL 直拉 Safari）。
#[tauri::command]
fn open_external_url(url: String) -> Result<(), String> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return Err("仅支持打开 http/https 链接".to_string());
    }
    #[cfg(target_os = "ios")]
    {
        extern "C" {
            fn quartz_ios_open_url(url: *const std::ffi::c_char) -> std::ffi::c_int;
        }
        let c_url = std::ffi::CString::new(trimmed).map_err(|_| "URL 含非法字符".to_string())?;
        let rc = unsafe { quartz_ios_open_url(c_url.as_ptr()) };
        if rc == 1 {
            return Ok(());
        }
        return Err("系统浏览器拉起失败".to_string());
    }
    #[cfg(target_os = "android")]
    {
        let status = std::process::Command::new("am")
            .args(["start", "-a", "android.intent.action.VIEW", "-d", trimmed])
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() {
            return Ok(());
        }
        return Err("Android 浏览器拉起失败".to_string());
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(trimmed)
            .spawn()
            .map_err(|e| e.to_string())?;
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(trimmed)
            .spawn()
            .map_err(|e| e.to_string())?;
        return Ok(());
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", trimmed])
            .spawn()
            .map_err(|e| e.to_string())?;
        return Ok(());
    }
}

#[tauri::command]
fn ms_login(app: AppHandle) -> Result<(), String> {
    let client_id =
        auth::microsoft::resolve_client_id(settings::load().azure_client_id.as_deref());
    // v0.2.66：登录开始事件。
    quartz_core::eventlog::event("AUTH", "微软登录开始（设备码流程）");
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let client = meta::http_client();
        let result = async {
            let dc = auth::microsoft::device_code_request(&client, &client_id)
                .await
                .map_err(|e| format!("设备码申请失败：{e}"))?;
            let _ = app.emit(
                "ms://prompt",
                json!({
                    "userCode": dc.user_code,
                    "verificationUri": dc.verification_uri,
                    "message": dc.message,
                    "expiresIn": dc.expires_in,
                    "interval": dc.interval,
                }),
            );
            // 按 interval 轮询（与 device_code_login 内部一致的语义，但事件化）
            let mut interval = dc.interval.max(1);
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(interval)).await;
                match auth::microsoft::poll_token(&client, &client_id, &dc.device_code)
                    .await
                    .map_err(|e| e.to_string())?
                {
                    auth::microsoft::TokenOutcome::Success(msa) => {
                        let xbl = auth::microsoft::xbl_user_token_for_client(&client, &msa.access_token, &client_id)
                            .await
                            .map_err(|e| format!("XBL 认证失败：{e}"))?;
                        let xsts = auth::microsoft::xsts_authorize(&client, &xbl.token)
                            .await
                            .map_err(|e| format!("XSTS 认证失败：{e}"))?;
                        let uhs = xsts
                            .display_claims
                            .xui
                            .first()
                            .map(|c| c.uhs.clone())
                            .ok_or("XSTS 响应缺少 uhs")?;
                        let mc = auth::microsoft::mc_login(&client, &uhs, &xsts.token)
                            .await
                            .map_err(|e| format!("Minecraft 会话获取失败：{e}"))?;
                        let prof = auth::microsoft::profile(&client, &mc.access_token)
                            .await
                            .map_err(|e| format!("档案获取失败：{e}"))?;
                        let account = auth::add_account(auth::Account {
                            kind: auth::AccountKind::Microsoft,
                            username: prof.name,
                            uuid: auth::microsoft::dashed_uuid(&prof.id),
                            access_token: mc.access_token,
                            refresh_token: msa.refresh_token,
                            user_type: Some("msa".into()),
                            authlib_server: None,
                            skin: None,
                            cape_path: None,
                        })
                        .map_err(|e| e.to_string())?;
                        break Ok(account);
                    }
                    auth::microsoft::TokenOutcome::Pending { interval: i } => {
                        interval = i;
                        continue;
                    }
                    auth::microsoft::TokenOutcome::Failed { error } => {
                        break Err(format!("MSA 授权失败：{error}"));
                    }
                }
            }
        }
        .await;
        // v0.2.66：微软登录成败入事件日志。
        match &result {
            Ok(account) => {
                quartz_core::eventlog::event(
                    "AUTH",
                    &format!("微软登录成功：{}（设备码流程）", account.username),
                );
            }
            Err(e) => {
                quartz_core::eventlog::error("AUTH", &format!("微软登录失败：{e}"));
            }
        }
        let payload = match result {
            Ok(account) => {
                json!({ "ok": true, "account": account, "error": serde_json::Value::Null })
            }
            Err(e) => json!({ "ok": false, "account": serde_json::Value::Null, "error": e }),
        };
        let _ = app.emit("ms://result", &payload);
    });
    Ok(())
}

// ---- authlib-injector 外置登录 ----

/// v0.2.43：authlib 专用客户端 —— http_client 只有连接超时，弱网下登录
/// 请求可无限挂起且 UI 无任何反馈（用户实测「完全使用不了」的一环）。
/// 总超时 30s 保证任何失败都变成可见的报错。
fn auth_client() -> reqwest::Client {
    static SHARED_AUTH_CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    SHARED_AUTH_CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .user_agent("Quartz/0.1.0 (Rust Minecraft Launcher)")
                .connect_timeout(std::time::Duration::from_secs(10))
                .timeout(std::time::Duration::from_secs(30))
                .pool_idle_timeout(std::time::Duration::from_secs(60))
                .tcp_nodelay(true)
                .build()
                .expect("failed to build auth client")
        })
        .clone()
}

/// v0.2.43：外置登录角色列表（两步式第一步）—— authenticate 拿
/// availableProfiles 给 UI 出角色选择器，用户选定后再调 authlib_login
/// (profile=…)。此前多角色账号只会报错列名字，UI 无处可选。
#[derive(serde::Serialize)]
pub struct AuthlibProfile {
    pub id: String,
    pub name: String,
}

#[tauri::command]
async fn authlib_profiles(
    server: String,
    username: String,
    password: String,
) -> Result<Vec<AuthlibProfile>, String> {
    let client = auth_client();
    let list = auth::authlib::available_profiles(&client, &server, &username, &password)
        .await
        .map_err(|e| format!("获取角色列表失败：{e}"))?;
    Ok(list
        .into_iter()
        .map(|p| AuthlibProfile {
            id: p.id,
            name: p.name,
        })
        .collect())
}

/// v0.2.43：外置登录服务器探测 —— 用户高频只填根域名（如 littleskin.cn），
/// 此前必须手填完整 API 根（https://littleskin.cn/api/yggdrasil）否则 404
/// 且报错被前端 bug 静默。探测顺序：原样 → 补 https:// → 追加 /api/yggdrasil，
/// 命中 Yggdrasil 元数据（meta/skinDomains）即返回规范化 API 根 + 站点名。
#[tauri::command]
async fn authlib_detect_server(input: String) -> Result<serde_json::Value, String> {
    let mut base = input.trim().trim_end_matches('/').to_string();
    if base.is_empty() {
        return Err("服务器地址不能为空".into());
    }
    if !base.starts_with("http://") && !base.starts_with("https://") {
        base = format!("https://{base}");
    }
    let client = auth_client();
    let candidates: Vec<String> = if base.ends_with("/api/yggdrasil") {
        vec![base.clone()]
    } else {
        vec![base.clone(), format!("{base}/api/yggdrasil")]
    };
    for url in &candidates {
        let Ok(resp) = client
            .get(url)
            .timeout(std::time::Duration::from_secs(12))
            .send()
            .await
        else {
            continue;
        };
        let Ok(text) = resp.text().await else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
            continue;
        };
        if v.get("meta").is_some() || v.get("skinDomains").is_some() {
            let name = v["meta"]["serverName"]
                .as_str()
                .or_else(|| v["meta"]["hint"].as_str())
                .unwrap_or("")
                .to_string();
            return Ok(json!({
                "server": url.trim_end_matches('/'),
                "name": name,
            }));
        }
    }
    Err(format!(
        "未能识别为 authlib-injector 认证服务器（已试 {} 个候选地址）：{base}",
        candidates.len()
    ))
}

/// authlib 外置登录（Yggdrasil 协议）：成功后写入 accounts.json 并选中。
/// v0.2.38：多角色账号支持 —— `profile` 可选角色名，按名在
/// availableProfiles 里选（不填沿用 selectedProfile/单档案自动选）。
#[tauri::command]
async fn authlib_login(
    server: String,
    username: String,
    password: String,
    profile: Option<String>,
) -> Result<auth::Account, String> {
    // v0.2.66：外置登录事件（密码不落盘）。
    quartz_core::eventlog::event(
        "AUTH",
        &format!("外置登录开始：{server}（用户 {username}）"),
    );
    let client = auth_client();
    let account = auth::authlib::login(&client, &server, &username, &password, profile.as_deref())
        .await
        .map_err(|e| {
            quartz_core::eventlog::error("AUTH", &format!("外置登录失败：{server} —— {e}"));
            format!("外置登录失败：{e}")
        })?;
    // 登录成功后尽力同步皮肤站皮肤与披风（失败不阻塞登录）
    let account = auth::authlib::sync_account_skin(&client, &account)
        .await
        .unwrap_or(account);
    // injector jar 未就绪只警告不阻塞（v0.2.38 起 launch_game 启动前自动补下）
    auth::add_account(account.clone()).map_err(|e| e.to_string())?;
    quartz_core::eventlog::event(
        "AUTH",
        &format!("外置登录成功：{} @ {server}", account.username),
    );
    Ok(account)
}

/// authlib-injector agent 安装状态。
#[tauri::command]
fn authlib_status() -> serde_json::Value {
    json!({
        "installed": auth::authlib::injector_jar().exists(),
        "version": auth::authlib::installed_version(),
    })
}

/// 下载 authlib-injector agent jar（后台；`authlib://progress` 上报）。
#[tauri::command]
async fn download_authlib(app: AppHandle) -> Result<(), String> {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let client = meta::http_client();
        let result = auth::authlib::download_injector(&client).await;
        let payload = match &result {
            Ok(v) => json!({ "done": true, "version": v, "error": serde_json::Value::Null }),
            Err(e) => {
                json!({ "done": false, "version": serde_json::Value::Null, "error": e.to_string() })
            }
        };
        let _ = app.emit("authlib://progress", &payload);
    });
    Ok(())
}

// ---- v0.2.58 Horizon 26.3 Rust 原生 MC（非 Java 引擎，见 quartz_core::horizon） ----

/// Horizon 安装状态（透传 quartz_core::horizon::status）。
#[tauri::command]
fn horizon_status() -> serde_json::Value {
    let st = quartz_core::horizon::status();
    json!({
        "installed": st.installed,
        "version": st.version,
        "bootReady": st.boot_ready,
        "wasmReady": st.wasm_ready,
    })
}

// v0.2.80+：horizon_download 已下线（遵守 Mojang EULA，不再分发第三方提取资产）。

// v0.2.59：horizon_open（WebView 全屏窗口方案）已拆除 —— 原生引擎经
// rustmc_bridge::rustmc_launch 启动（Android NativeActivity / iOS CAMetalLayer）。

// ---- v0.2.63 Sunrise 26.3 完整集成（自动下载 + 自动修补，见 quartz_core::sunrise） ----
// Sunrise = MC Java 26.3 完整 Rust 重写（submodule vendor 于 third_party/sunrise）。
// 管线：ensure_store（官方 piston-meta 下载，sha1 钉住）→ sunrise-prepare
// （官方 CLI 协议修补）→ sunrise-game（Launch API v0.1.1 启动）。

/// Sunrise 安装/修补状态（透传 quartz_core::sunrise::status）。
/// 导入桌面/CI 修补产物（固定落位 `<game_root>/sunrise/import/`，或传入
/// 自定义源路径）：递归并入 `.local/sunrise-client/26.3`，已存在的文件跳过。
#[tauri::command]
async fn sunrise_import_prepared(source: Option<String>) -> Result<serde_json::Value, String> {
    let dir = source
        .map(std::path::PathBuf::from)
        .unwrap_or_else(quartz_core::sunrise::import_dir);
    if !dir.is_dir() {
        return Err(format!(
            "导入目录不存在：{}（把桌面端 sunrise/.local/sunrise-client/ 目录经文件 App 或 adb 同步到设备该路径）",
            dir.display()
        ));
    }
    let report = quartz_core::sunrise::import_prepared(&dir)?;
    Ok(serde_json::json!({
        "source": report.source,
        "dest": report.dest,
        "files_copied": report.files_copied,
        "files_skipped": report.files_skipped,
        "stamp_present": report.stamp_present,
    }))
}

#[tauri::command]
fn sunrise_status() -> serde_json::Value {
    match serde_json::to_value(quartz_core::sunrise::status()) {
        Ok(v) => v,
        Err(_) => json!({}),
    }
}

/// needs 探测（sunrise-prepare needs --json）：修补前预告 server jar / JDK 缺口。
#[tauri::command]
async fn sunrise_needs() -> Result<serde_json::Value, String> {
    let opts = quartz_core::sunrise::PrepareOptions::default();
    let n = quartz_core::sunrise::probe_needs(&opts)
        .await
        .map_err(|e| e.to_string())?;
    Ok(json!({ "serverJar": n.server_jar, "jdk": n.jdk }))
}

/// Sunrise 官方源自动下载：版本 JSON → client/server jar → 资产索引 →
/// 全部对象（含 ~380MB 音效）→ libraries（官方布局 store）。
/// 进度：`sunrise://progress`（stage/current/total/file/done/error，与
/// horizon://progress 同构；current=已完成任务数，total=0 表示不定总量）。
#[tauri::command]
async fn sunrise_download(
    app: AppHandle,
    state: State<'_, AppState>,
    with_server: Option<bool>,
) -> Result<(), String> {
    {
        let mut busy = state.downloading.lock().map_err(|_| "内部状态锁异常")?;
        if *busy {
            return Err("已有下载任务正在进行，请等待完成后再试".to_string());
        }
        *busy = true;
    }
    check_download_floor(&paths::game_root()).map_err(|e| {
        if let Ok(mut busy) = state.downloading.lock() {
            *busy = false;
        }
        e.to_string()
    })?;
    let busy = state.downloading.clone();
    let app2 = app.clone();
    tauri::async_runtime::spawn(async move {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<quartz_core::download::ProgressEvent>(256);
        let fwd_app = app2.clone();
        let forwarder = tokio::spawn(async move {
            let mut done: u64 = 0;
            let mut last_emit = std::time::Instant::now() - std::time::Duration::from_secs(1);
            while let Some(ev) = rx.recv().await {
                match &ev {
                    quartz_core::download::ProgressEvent::TaskFailed { label, error } => {
                        let _ = fwd_app.emit(
                            "sunrise://progress",
                            &json!({
                                "stage": "任务失败（可重试）",
                                "current": done,
                                "total": 0,
                                "file": label,
                                "bytes": 0,
                                "done": false,
                                "error": error,
                            }),
                        );
                        last_emit = std::time::Instant::now();
                    }
                    quartz_core::download::ProgressEvent::TaskDone { label, bytes } => {
                        done += 1;
                        let now = std::time::Instant::now();
                        if now.duration_since(last_emit) >= std::time::Duration::from_millis(100) {
                            last_emit = now;
                            let _ = fwd_app.emit(
                                "sunrise://progress",
                                &json!({
                                    "stage": "下载完成",
                                    "current": done,
                                    "total": 0,
                                    "file": label,
                                    "bytes": bytes,
                                    "done": false,
                                    "error": serde_json::Value::Null,
                                }),
                            );
                        }
                    }
                    quartz_core::download::ProgressEvent::TaskSkipped { label } => {
                        done += 1;
                        let now = std::time::Instant::now();
                        if now.duration_since(last_emit) >= std::time::Duration::from_millis(100) {
                            last_emit = now;
                            let _ = fwd_app.emit(
                                "sunrise://progress",
                                &json!({
                                    "stage": "已就绪（跳过）",
                                    "current": done,
                                    "total": 0,
                                    "file": label,
                                    "bytes": 0,
                                    "done": false,
                                    "error": serde_json::Value::Null,
                                }),
                            );
                        }
                    }
                    quartz_core::download::ProgressEvent::TaskStart { label } => {
                        let now = std::time::Instant::now();
                        if now.duration_since(last_emit) >= std::time::Duration::from_millis(100) {
                            last_emit = now;
                            let _ = fwd_app.emit(
                                "sunrise://progress",
                                &json!({
                                    "stage": "下载中",
                                    "current": done,
                                    "total": 0,
                                    "file": label,
                                    "bytes": 0,
                                    "done": false,
                                    "error": serde_json::Value::Null,
                                }),
                            );
                        }
                    }
                }
            }
        });
        let client = meta::http_client();
        // v0.2.66：并发走 settings 生效档（自动数百量级），不再钉死 8。
        let result = quartz_core::sunrise::ensure_store(
            &client,
            with_server.unwrap_or(true),
            quartz_core::settings::effective_download_concurrency(),
            tx,
        )
        .await;
        // tx 已随 ensure_store 返回而释放：先等转发器排干剩余事件，再发终态。
        let _ = forwarder.await;
        let payload = match &result {
            Ok(_) => {
                // 终态以真实目录状态为准（status() 轻量探测）。
                let st = quartz_core::sunrise::status();
                let missing = st.assets_total.saturating_sub(st.assets_ready);
                // v0.2.66：缺哪些资产直接点名（此前只报数量，用户无法定位）；
                // 每个失败任务的完整错误已在事件日志（DL 行）与 UI 失败事件里。
                let names = st.missing_examples.join("、");
                let stage = if missing > 0 {
                    if names.is_empty() {
                        format!("下载完成（缺 {missing} 项资产，可重跑续传）")
                    } else {
                        format!("下载完成（缺 {missing} 项资产：{names}…，可重跑续传）")
                    }
                } else {
                    "下载完成".to_string()
                };
                if missing > 0 {
                    quartz_core::eventlog::warn(
                        "DL",
                        &format!(
                            "sunrise store 下载完成但缺 {missing}/{total} 项资产（例：{names}）—— 重跑下载续传",
                            total = st.assets_total
                        ),
                    );
                }
                json!({
                    "stage": stage,
                    "current": st.assets_ready,
                    "total": st.assets_total,
                    "file": "",
                    "bytes": 0,
                    "done": true,
                    "error": serde_json::Value::Null,
                })
            }
            Err(e) => json!({
                "stage": "下载失败",
                "current": 0, "total": 0, "file": "", "bytes": 0,
                "done": false,
                "error": e.to_string(),
            }),
        };
        let _ = app2.emit("sunrise://progress", &payload);
        drop(result);
        if let Ok(mut busy) = busy.lock() {
            *busy = false;
        }
    });
    Ok(())
}

/// 自动修补（驱动 sunrise-prepare 官方协议：needs → prepare → sounds →
/// extras → data-file → check）。日志：`sunrise://log` {line}；
/// 结果：`sunrise://progress`（done=true 时携带 report）。
/// v0.2.66 一键化：缺 JDK 自动补装（Android=Termux openjdk-25 deb，
/// 桌面=Mojang java-runtime-epsilon）——「②′ 补装 JDK」不再是前置手工步骤。
#[tauri::command]
async fn sunrise_prepare_run(app: AppHandle, complete: Option<bool>) -> Result<(), String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn(async move {
        match run_prepare_with_auto_jdk(&app2, complete.unwrap_or(true)).await {
            Ok(r) => {
                let ok = r.failed_step.is_none() && r.prepared;
                let _ = app2.emit(
                    "sunrise://progress",
                    &json!({
                        "stage": if ok { "修补完成" } else { "修补未完成" },
                        "current": 0, "total": 0, "file": "", "bytes": 0,
                        "done": ok,
                        "error": r.error.clone(),
                        "report": serde_json::to_value(&r).unwrap_or(serde_json::Value::Null),
                    }),
                );
            }
            Err(e) => {
                let _ = app2.emit(
                    "sunrise://progress",
                    &json!({
                        "stage": "修补失败", "current": 0, "total": 0, "file": "", "bytes": 0,
                        "done": false, "error": e,
                    }),
                );
            }
        }
    });
    Ok(())
}

/// 自动安装 exporter 用的 JDK 25（java-runtime-epsilon）。
/// 桌面/CI：Mojang 官方源；Android：Termux openjdk-25 deb（bionic aarch64，
/// 含 javac，targetSdk 28 放行 exec —— 2026-12-07 用户裁定 termux 方案）；
/// iOS：沙盒禁 exec，明确报错走 CI 预修补导入。
#[tauri::command]
async fn sunrise_java_install(app: AppHandle) -> Result<(), String> {
    let (tx, mut rx) = tokio::sync::mpsc::channel::<quartz_core::download::ProgressEvent>(256);
    let app2 = app.clone();
    let fwd = tokio::spawn(async move {
        while let Some(ev) = rx.recv().await {
            let (stage, file) = match &ev {
                quartz_core::download::ProgressEvent::TaskStart { label } => {
                    ("JDK 下载中", label.clone())
                }
                quartz_core::download::ProgressEvent::TaskDone { label, .. } => {
                    ("JDK 完成", label.clone())
                }
                quartz_core::download::ProgressEvent::TaskSkipped { label } => {
                    ("JDK 已就绪", label.clone())
                }
                quartz_core::download::ProgressEvent::TaskFailed { label, error } => {
                    let _ = app2.emit(
                        "sunrise://progress",
                        &json!({ "stage": "JDK 失败", "current": 0, "total": 0,
                                 "file": label, "bytes": 0, "done": false, "error": error }),
                    );
                    continue;
                }
            };
            let _ = app2.emit(
                "sunrise://progress",
                &json!({ "stage": stage, "current": 0, "total": 0,
                         "file": file, "bytes": 0, "done": false, "error": serde_json::Value::Null }),
            );
        }
    });
    let client = meta::http_client();
    let result = quartz_core::sunrise::ensure_java_runtime(&client, tx).await;
    let _ = fwd.await;
    result.map(|_| ()).map_err(|e| e.to_string())
}

pub(crate) fn emit_sunrise_byte_progress(
    app: &AppHandle,
    last_emit: &mut std::time::Instant,
    stage_prefix: &str,
    file: &str,
    downloaded: u64,
    total: Option<u64>,
) {
    let finished = total.map(|t| t > 0 && downloaded >= t).unwrap_or(false);
    if !finished && downloaded > 0 && last_emit.elapsed() < std::time::Duration::from_millis(120) {
        return;
    }
    *last_emit = std::time::Instant::now();
    let dl_mb = downloaded as f64 / (1024.0 * 1024.0);
    let stage = match total {
        Some(t) if t > 0 => {
            let tot_mb = t as f64 / (1024.0 * 1024.0);
            let pct = ((downloaded as f64 / t as f64) * 100.0).min(100.0).round() as u64;
            format!("{stage_prefix}（{dl_mb:.1} / {tot_mb:.1} MB · {pct}%）")
        }
        _ => format!("{stage_prefix}（{dl_mb:.1} MB）"),
    };
    let _ = app.emit(
        "sunrise://progress",
        &json!({
            "stage": stage,
            "current": downloaded,
            "total": total.unwrap_or(0),
            "file": file,
            "bytes": downloaded,
            "done": false,
            "error": serde_json::Value::Null,
        }),
    );
}

async fn run_ios_no_jit_prepare(app: &AppHandle) -> Result<(), String> {
    let _ = app.emit(
        "sunrise://progress",
        &json!({
            "stage": "下载 Rust 26.3 派生结构表（QZT1）…",
            "current": 0,
            "total": 0,
            "file": "sunrise-tables-26.3.qzt.xz",
            "bytes": 0,
            "done": false,
            "error": serde_json::Value::Null,
        }),
    );
    let client = meta::http_client();
    let mut last_emit = std::time::Instant::now() - std::time::Duration::from_secs(1);
    quartz_core::sunrise::ensure_tables_bundle_with_progress(&client, |done, total| {
        emit_sunrise_byte_progress(
            app,
            &mut last_emit,
            "下载 Rust 26.3 派生结构表",
            "sunrise-tables-26.3.qzt.xz",
            done,
            total,
        );
    })
    .await
    .map_err(|e| format!("派生表包下载失败：{e}"))?;
    let app_prog = app.clone();
    tokio::task::spawn_blocking(move || {
        quartz_core::sunrise::prepare_device_no_jit(|done, total| {
            let _ = app_prog.emit(
                "sunrise://progress",
                &json!({
                    "stage": format!("C++17 无 JIT 资源装配（{done}/{total}）"),
                    "current": done as u64,
                    "total": total as u64,
                    "file": "",
                    "bytes": 0,
                    "done": false,
                    "error": serde_json::Value::Null,
                }),
            );
        })
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("iOS 无 JIT 导出任务调度失败：{e}"))?
}

/// 设备端修补（sunrise_prepare_run 与一键完成的回退路线共用）：
/// iOS 明确引导 → 缺 JDK 自动补装（Android=Termux openjdk-25 deb；
/// 桌面=Mojang java-runtime-epsilon）→ 修补材料包就位 → 官方
/// sunrise-prepare 全流程。「② 自动修补」自此不再依赖手工「②′ 补装 JDK」。
async fn run_prepare_with_auto_jdk(
    app: &AppHandle,
    complete: bool,
) -> Result<quartz_core::sunrise::PrepareReport, String> {
    let emit = |stage: &str, error: Option<&str>, done: bool| {
        let _ = app.emit(
            "sunrise://progress",
            &json!({
                "stage": stage, "current": 0, "total": 0, "file": "", "bytes": 0,
                "done": done,
                "error": error.map(|e| serde_json::Value::String(e.to_owned()))
                              .unwrap_or(serde_json::Value::Null),
            }),
        );
    };
    if quartz_core::platform::host_os() == quartz_core::platform::HostOs::Ios {
        emit("iOS 无 JIT 本地导出中（28 张原版派生表）…", None, false);
        run_ios_no_jit_prepare(app).await?;
        let st = quartz_core::sunrise::status();
        return Ok(quartz_core::sunrise::PrepareReport {
            prepared: st.prepared,
            sounds_ok: true,
            extras_ok: true,
            data_file_ok: true,
            check_ok: st.prepared,
            failed_step: None,
            error: None,
            ..Default::default()
        });
    }
    // 缺 JDK 自动补装（Android=Termux deb，桌面=Mojang 官方运行时）
    if !quartz_core::sunrise::java_runtime_dir().is_dir() {
        emit("自动补装 JDK 25（Android 用 Termux 构建）…", None, false);
        let client = meta::http_client();
        let (jtx, mut jrx) =
            tokio::sync::mpsc::channel::<quartz_core::download::ProgressEvent>(256);
        let japp = app.clone();
        let jfwd = tokio::spawn(async move {
            while let Some(ev) = jrx.recv().await {
                let (stage, file, err) = match &ev {
                    quartz_core::download::ProgressEvent::TaskStart { label } => {
                        ("JDK 下载中", label.clone(), None)
                    }
                    quartz_core::download::ProgressEvent::TaskDone { label, .. } => {
                        ("JDK 完成", label.clone(), None)
                    }
                    quartz_core::download::ProgressEvent::TaskSkipped { label } => {
                        ("JDK 已就绪", label.clone(), None)
                    }
                    quartz_core::download::ProgressEvent::TaskFailed { label, error } => {
                        ("JDK 任务失败", label.clone(), Some(error.clone()))
                    }
                };
                let _ = japp.emit(
                    "sunrise://progress",
                    &json!({
                        "stage": stage, "current": 0, "total": 0, "file": file,
                        "bytes": 0, "done": false,
                        "error": err.map(serde_json::Value::String)
                                    .unwrap_or(serde_json::Value::Null),
                    }),
                );
            }
        });
        let jdk = quartz_core::sunrise::ensure_java_runtime(&client, jtx).await;
        let _ = jfwd.await;
        jdk.map_err(|e| {
            format!("JDK 自动补装失败：{e} —— 可改用「获取 CI 修补产物」路线（免 JDK）")
        })?;
    }
    // 修补材料包就位（Android：APK jniLibs 解包；桌面：开发树天然具备）
    quartz_core::sunrise::ensure_prepare_kit().map_err(|e| format!("修补材料就位失败：{e}"))?;
    emit("修补中（官方 sunrise-prepare）…", None, false);
    let log_app = app.clone();
    let opts = quartz_core::sunrise::PrepareOptions {
        complete,
        ..Default::default()
    };
    quartz_core::sunrise::prepare(&opts, move |line| {
        let _ = log_app.emit("sunrise://log", &json!({ "line": line }));
    })
    .await
    .map_err(|e| e.to_string())
}

/// 一键完成（2026-12-07 用户裁定：过程太复杂 → 一键；Android 主走预构建
/// 产物、JDK 备用；iOS 后备参考 NCLR 设备端 exporter 方向）：
/// ① ensure_store 全量下载（幂等，已有即跳过）；
/// ② 已修补（status().prepared）→ 直接完成；
/// ③ CI 预构建产物（runtime-assets release，全平台免 JDK）下载导入即解锁；
/// ④ 回退设备端修补：自动补装 JDK（Android=Termux deb / 桌面=Mojang）后跑
///    官方 sunrise-prepare；iOS 无 exec → 明确引导「CI 产物 / 桌面导入」。
/// 进度：`sunrise://progress`（stage 以「一键」前缀），终态 done=true。
#[tauri::command]
async fn sunrise_one_click(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    {
        let mut busy = state.downloading.lock().map_err(|_| "内部状态锁异常")?;
        if *busy {
            return Err("已有下载任务正在进行，请等待完成后再试".to_string());
        }
        *busy = true;
    }
    check_download_floor(&paths::game_root()).map_err(|e| {
        if let Ok(mut busy) = state.downloading.lock() {
            *busy = false;
        }
        e.to_string()
    })?;
    let busy = state.downloading.clone();
    let app2 = app.clone();
    tauri::async_runtime::spawn(async move {
        struct BusyReset(Arc<Mutex<bool>>);
        impl Drop for BusyReset {
            fn drop(&mut self) {
                if let Ok(mut b) = self.0.lock() {
                    *b = false;
                }
            }
        }
        let busy_guard = BusyReset(busy);
        let emit = |stage: &str, file: &str, error: Option<&str>, done: bool| {
            let _ = app2.emit(
                "sunrise://progress",
                &json!({
                    "stage": stage, "current": 0, "total": 0,
                    "file": file, "bytes": 0, "done": done,
                    "error": error.map(|e| serde_json::Value::String(e.to_owned()))
                                  .unwrap_or(serde_json::Value::Null),
                }),
            );
        };
        let run = async {
            let client = meta::http_client();
            if cfg!(target_os = "android") && !quartz_core::sunrise::android_engine_installed() {
                emit(
                    "一键 0/3：在线下载 Rust 26.3 Android 引擎…",
                    "sunrise-android-arm64.zip",
                    None,
                    false,
                );
                let mut last_emit = std::time::Instant::now() - std::time::Duration::from_secs(1);
                quartz_core::sunrise::ensure_android_engine_with_progress(&client, |done, total| {
                    emit_sunrise_byte_progress(
                        &app2,
                        &mut last_emit,
                        "一键 0/3：下载 Rust 26.3 Android 引擎",
                        "sunrise-android-arm64.zip",
                        done,
                        total,
                    );
                })
                .await
                .map_err(|e| format!("Rust 26.3 引擎下载失败：{e}"))?;
            }
            if cfg!(target_os = "ios") && !quartz_core::sunrise::ios_engine_installed() {
                emit(
                    "一键 0/3：在线下载 Rust 26.3 iOS 引擎…",
                    "sunrise-ios-arm64.zip",
                    None,
                    false,
                );
                let mut last_emit = std::time::Instant::now() - std::time::Duration::from_secs(1);
                quartz_core::sunrise::ensure_ios_engine_with_progress(&client, |done, total| {
                    emit_sunrise_byte_progress(
                        &app2,
                        &mut last_emit,
                        "一键 0/3：下载 Rust 26.3 iOS 引擎",
                        "sunrise-ios-arm64.zip",
                        done,
                        total,
                    );
                })
                .await
                .map_err(|e| format!("Rust 26.3 iOS 引擎下载失败：{e}"))?;
            }
            // ① 资产下载：若已通过一次完整校验（store-verified.json）则直接跳过，避免重复全量重检；
            //    iOS 走纯 Rust 无 JIT 导出仅需 client.jar + assets，无需下载 server.jar 与 libraries（省 ~150MB）。
            let is_ios = quartz_core::platform::host_os() == quartz_core::platform::HostOs::Ios;
            let need_server = !is_ios;
            let need_libs = !is_ios;
            if quartz_core::sunrise::is_store_verified(need_server, need_libs) {
                emit("一键 1/2：资源已校验就绪（跳过重复检查）", "", None, false);
            } else {
                emit("一键 1/2：下载游戏与资产（已有自动跳过）", "", None, false);
                let (tx, mut rx) =
                    tokio::sync::mpsc::channel::<quartz_core::download::ProgressEvent>(256);
                let fwd_app = app2.clone();
                let forwarder = tokio::spawn(async move {
                    let mut done: u64 = 0;
                    let mut last_emit =
                        std::time::Instant::now() - std::time::Duration::from_secs(1);
                    while let Some(ev) = rx.recv().await {
                        let (stage, file, err, force) = match &ev {
                            quartz_core::download::ProgressEvent::TaskStart { label } => {
                                ("一键 下载中", label.clone(), None, false)
                            }
                            quartz_core::download::ProgressEvent::TaskDone { label, .. } => {
                                done += 1;
                                ("一键 下载完成", label.clone(), None, false)
                            }
                            quartz_core::download::ProgressEvent::TaskSkipped { label } => {
                                done += 1;
                                ("一键 已就绪（跳过）", label.clone(), None, false)
                            }
                            quartz_core::download::ProgressEvent::TaskFailed { label, error } => (
                                "一键 任务失败（可重试）",
                                label.clone(),
                                Some(error.clone()),
                                true,
                            ),
                        };
                        let now = std::time::Instant::now();
                        if force
                            || now.duration_since(last_emit)
                                >= std::time::Duration::from_millis(100)
                        {
                            last_emit = now;
                            let _ = fwd_app.emit(
                                "sunrise://progress",
                                &json!({
                                    "stage": stage, "current": done, "total": 0,
                                    "file": file, "bytes": 0, "done": false,
                                    "error": err.map(serde_json::Value::String)
                                                .unwrap_or(serde_json::Value::Null),
                                }),
                            );
                        }
                    }
                });
                let store = quartz_core::sunrise::ensure_store_with_opts(
                    &client,
                    need_server,
                    need_libs,
                    quartz_core::settings::effective_download_concurrency(),
                    tx,
                )
                .await;
                let _ = forwarder.await;
                let summary =
                    store.map_err(|e| format!("资产下载失败：{e}（可重跑一键，断点续传）"))?;
                if summary.failed > 0 {
                    emit(
                        &format!("一键 1/2：资产缺 {} 项（重跑一键续传可补）", summary.failed),
                        "",
                        None,
                        false,
                    );
                }
            }
            // ② 已修补 → 直接完成（直接检测 manifest 文件，不再全盘扫 5000+ 资产）
            if quartz_core::sunrise::resources_manifest_path().is_file() {
                return Ok("一键完成（修补产物已就绪）");
            }
            // ③ 设备端本地修补（合规路线：Android 走本地 JDK + sunrise-prepare，iOS 走纯 Swift 无 JIT 导出）
            if quartz_core::platform::host_os() == quartz_core::platform::HostOs::Ios {
                emit("一键 2/2：iOS 无 JIT 本地导出（28 张原版派生表）", "", None, false);
                run_ios_no_jit_prepare(&app2).await?;
                return Ok("一键完成（iOS 无 JIT 本地导出）");
            }
            emit("一键 2/2：设备端本地修补（自动补装 JDK）", "", None, false);
            let report = run_prepare_with_auto_jdk(&app2, true).await?;
            let ok = report.failed_step.is_none() && report.prepared;
            if !ok {
                return Err(report.error.unwrap_or_else(|| "修补流程未走完".to_string()));
            }
            Ok("一键完成（设备端修补）")
        };
        let outcome = run.await;
        // 先释放下载锁再发送终态事件，避免前端收到终态后立即重试时撞锁。
        drop(busy_guard);
        match outcome {
            Ok(msg) => emit(msg, "", None, true),
            Err(e) => emit("一键失败", "", Some(e.as_str()), true),
        }
    });
    Ok(())
}

/// 启动 sunrise-game（官方 Launch API v0.1.1；桌面 spawn 独立进程）。
#[tauri::command]
fn sunrise_launch(width: Option<u32>, height: Option<u32>) -> Result<u32, String> {
    #[cfg(target_os = "ios")]
    {
        let _ = (width, height);
        return Err(
            "iOS 端不支持桌面独立进程 sunrise-game，请改用进程内引擎 sunrise_embed_launch"
                .to_string(),
        );
    }
    #[cfg(target_os = "android")]
    {
        let _ = (width, height);
        return Err(
            "Android 端不支持桌面独立进程 sunrise-game，请改用 sunrise_native_launch".to_string(),
        );
    }
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        quartz_core::crash::mark_session_start("sunrise", "Sunrise 26.3");
        let opts = quartz_core::sunrise::LaunchOptions {
            width: width.unwrap_or(1280),
            height: height.unwrap_or(720),
            ..Default::default()
        };
        apply_upscale_env_current_process();
        let mut cmd = quartz_core::sunrise::launch_command(&opts).map_err(|e| e.to_string())?;
        cmd.envs(settings::effective_upscale().to_env_vars(std::env::consts::OS));
        let child = cmd
            .spawn()
            .map_err(|e| format!("sunrise-game 启动失败：{e}"))?;
        Ok(child.id())
    }
}

/// 读取当前选中的 Rust 26.3 引擎核心（"horizon" | "sunrise"）。
#[tauri::command]
fn sunrise_get_engine() -> String {
    quartz_core::sunrise::active_engine().as_str().to_string()
}

/// 切换 Rust 26.3 引擎核心（"horizon" | "sunrise"）。
#[tauri::command]
fn sunrise_set_engine(engine: String) -> Result<String, String> {
    let parsed = quartz_core::sunrise::Rust26Engine::parse(&engine);
    quartz_core::sunrise::set_active_engine(parsed)
        .map(|e| e.as_str().to_string())
        .map_err(|e| e.to_string())
}

/// 读取 Sunrise 原生引擎高级配置（options.txt / sunrise-graphics.txt / sunrise-extras.txt + 光影包列表）。
#[tauri::command]
fn sunrise_get_options() -> quartz_core::sunrise::SunriseOptions {
    let game_dir = quartz_core::sunrise::dir().join("game");
    quartz_core::sunrise::load_options(&game_dir)
}

/// 保存 Sunrise 原生引擎高级配置（无损写回，保留未知键与按键绑定）。
#[tauri::command]
fn sunrise_save_options(
    options: quartz_core::sunrise::SunriseOptions,
) -> Result<quartz_core::sunrise::SunriseOptions, String> {
    let game_dir = quartz_core::sunrise::dir().join("game");
    quartz_core::sunrise::save_options(&game_dir, &options).map_err(|e| e.to_string())?;
    Ok(quartz_core::sunrise::load_options(&game_dir))
}

// ---- Modrinth 整合包导入 ----

/// 导入 .mrpack 整合包：建实例 -> 装 loader -> 下载内容文件。
/// 进度：`mrpack://progress`（与 download://progress 同构）。
#[tauri::command]
async fn import_mrpack(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
    instance_name: Option<String>,
) -> Result<(), String> {
    if state
        .downloading
        .lock()
        .map_err(|_| "内部状态锁异常")?
        .clone()
    {
        return Err("已有下载任务正在进行，请等待完成后再试".to_string());
    }
    let src = std::path::PathBuf::from(&path);
    if !src.exists() {
        return Err(format!("整合包文件不存在：{path}"));
    }
    // 参照实现 ModpackImporter 1:1：四格式识别（Modrinth/CurseForge/MultiMC/MCBBS）→ 安装计划分派
    let (meta, plan) = quartz_core::game::modpack::plan_install(&src)
        .map_err(|e| format!("整合包解析失败：{e}"))?;
    match plan.as_str() {
        // ① Modrinth 全量安装：索引文件下载 + overrides（原管线）
        "modrinth-full" => {
            let index =
                modkit::mrpack::read_index(&src).map_err(|e| format!("整合包解析失败：{e}"))?;
            let mc = index
                .dependencies
                .get("minecraft")
                .cloned()
                .ok_or("整合包缺少 minecraft 版本依赖")?;
            let loader_kind: Option<(&str, String)> = index
                .dependencies
                .get("fabric-loader")
                .map(|v| ("fabric", v.clone()))
                .or_else(|| {
                    index
                        .dependencies
                        .get("quilt-loader")
                        .map(|v| ("quilt", v.clone()))
                })
                .or_else(|| {
                    index
                        .dependencies
                        .get("forge")
                        .map(|v| ("forge", v.clone()))
                })
                .or_else(|| {
                    index
                        .dependencies
                        .get("neoforge")
                        .map(|v| ("neoforge", v.clone()))
                });
            let name = instance_name.unwrap_or(meta.name);
            let (spec, java_major) = match &loader_kind {
                Some((k, v)) => (
                    Some(parse_loader_spec(k, v)?),
                    modkit::loader_requires_jvm_major(k, &mc),
                ),
                None => (None, modkit::loader_requires_jvm_major("", &mc)),
            };
            let input = instance::CreateInstance {
                id: format!("mrpack-{}", chrono_like_id()),
                name: name.trim().to_string(),
                mc_version: mc,
                loader: spec,
                java_major,
                memory_mb: 0,
            };
            let inst = instances_store().create(input).map_err(|e| e.to_string())?;
            spawn_modpack_install(app, state.downloading.clone(), inst, index);
            Ok(())
        }
        // ② overrides-only：MultiMC / MCBBS（无远程文件依赖，解压即完整安装）
        _ => {
            let (spec, java_major) = match &meta.loader {
                Some((k, v)) => (
                    Some(parse_loader_spec(k, v)?),
                    modkit::loader_requires_jvm_major(k, &meta.mc_version),
                ),
                None => (None, modkit::loader_requires_jvm_major("", &meta.mc_version)),
            };
            let input = instance::CreateInstance {
                id: format!("mrpack-{}", chrono_like_id()),
                name: instance_name.unwrap_or(meta.name).trim().to_string(),
                mc_version: meta.mc_version.clone(),
                loader: spec,
                java_major,
                memory_mb: 0,
            };
            let inst = instances_store().create(input).map_err(|e| e.to_string())?;
            let inst_dir = instances_store().instance_dir(&inst.id);
            let file = std::fs::File::open(&src).map_err(|e| format!("整合包打开失败：{e}"))?;
            let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file))
                .map_err(|e| format!("整合包打开失败：{e}"))?;
            let n = quartz_core::game::modpack::extract_overrides(&mut zip, &inst_dir)
                .map_err(|e| format!("overrides 解压失败：{e}"))?;
            let _ = app.emit(
                "mrpack://progress",
                &DownloadProgress {
                    stage: "done".to_string(),
                    current: 1,
                    total: 1,
                    percent: 100.0,
                    file: format!(
                        "{}（overrides {n} 个文件，{}）",
                        inst.id,
                        meta.format.label()
                    ),
                    done: true,
                    error: None,
                },
            );
            Ok(())
        }
    }
}

/// 整合包安装管线（参照实现 ModpackImporter / FCL ModpackHelper 同款编排）：
/// loader 链式安装 → 基版本 → overrides 内容文件下载。调用方已完成
/// 索引解析与实例创建；busy 由本函数置位并在任务结束时复位。
fn spawn_modpack_install(
    app: AppHandle,
    busy: std::sync::Arc<std::sync::Mutex<bool>>,
    inst: instance::Instance,
    index: modkit::mrpack::MrpackIndex,
) {
    if let Ok(mut b) = busy.lock() {
        *b = true;
    }
    let mc = index
        .dependencies
        .get("minecraft")
        .cloned()
        .unwrap_or_default();
    let inst_dir = instances_store().instance_dir(&inst.id);
    tauri::async_runtime::spawn(async move {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<instance::DownloadProgress>(128);
        let forwarder_app = app.clone();
        let forwarder = tokio::spawn(async move {
            while let Some(ev) = rx.recv().await {
                let _ = forwarder_app.emit("mrpack://progress", &ev);
            }
        });
        let client = meta::http_client();
        let result: Result<(), String> = async {
            // ③ loader 安装（链式先装基版本）
            if let Some(spec) = &inst.loader {
                instance::install_loader(&client, &mc, spec, tx.clone())
                    .await
                    .map_err(|e| format!("loader 安装失败：{e}"))?;
            } else {
                instance::install_standard(&client, &mc, tx.clone())
                    .await
                    .map_err(|e| format!("基版本安装失败：{e}"))?;
            }
            // ④ 内容文件（mods/shaderpacks/config 等，按 env.client 过滤）
            let tasks = modkit::mrpack::client_download_tasks(&index, &inst_dir);
            instance::execute_download_plan(tasks, &tx)
                .await
                .map_err(|e| format!("整合包文件下载失败：{e}"))?;
            Ok(())
        }
        .await;
        if let Err(e) = &result {
            let _ = app.emit(
                "mrpack://progress",
                &instance::DownloadProgress {
                    stage: "error".to_string(),
                    current: 0,
                    total: 0,
                    percent: 0.0,
                    file: String::new(),
                    done: false,
                    error: Some(e.clone()),
                },
            );
        } else {
            let _ = app.emit(
                "mrpack://progress",
                &instance::DownloadProgress {
                    stage: "done".to_string(),
                    current: 1,
                    total: 1,
                    percent: 100.0,
                    file: inst.id.clone(),
                    done: true,
                    error: None,
                },
            );
        }
        if let Ok(mut b) = busy.lock() {
            *b = false;
        }
        let _ = forwarder.await;
    });
}

// ---- 内容生态与实例操作（对标 参照实现/FCL）----

/// 全局任务流快照（任务菜单侧板，参照实现 TaskSystem UI 同款）。
#[tauri::command]
fn task_list() -> Vec<quartz_core::game::TaskFlow> {
    quartz_core::game::TaskSystem::global().list()
}

/// 参照实现 GameLaunchFlow 1:1 启动编排：账号凭据校验 → 模组扫描 → 完整性校验修复。
/// 每步经 task://update 上报；返回步骤报告（UI 打进启动控制台），失败带步骤错误。
#[tauri::command]
async fn launch_flow(
    version_id: String,
    instance_id: Option<String>,
) -> Result<quartz_core::game::LaunchFlowReport, String> {
    use quartz_core::game::launch_flow as flow;
    let version_id = resolve_instance_version(&version_id, instance_id.as_deref());
    let sys = quartz_core::game::TaskSystem::global();
    let task_id = format!("launch-{}", chrono_like_id());
    sys.begin(&task_id, "launch", &format!("启动 Minecraft {version_id}"));

    // ① VerifyAccount
    let account = auth::active_account().unwrap_or(None);
    let s1 = flow::verify_account(account.as_ref());
    sys.update(&task_id, s1.step.label(), if s1.ok { 100.0 } else { 0.0 });
    if !s1.ok {
        sys.fail(&task_id, &s1.detail);
        return Err(s1.detail);
    }

    // ② ScanMods（实例隔离目录优先，与启动时 mods 目录解析一致）
    let mods_dir = match &instance_id {
        Some(id) => instances_store().instance_dir(id).join("mods"),
        None => paths::minecraft_dir().join("mods"),
    };
    let s2 = flow::scan_mods(&mods_dir);
    sys.update(&task_id, s2.step.label(), 100.0);

    // ③ VerifyAndRepair（缺失资源自动补齐，进度直通任务流）
    let client = meta::http_client();
    let s3 = flow::verify_and_repair(&client, &version_id, &task_id)
        .await
        .map_err(|e| {
            let msg = e.to_string();
            sys.fail(&task_id, &msg);
            msg
        })?;
    sys.finish(&task_id, "启动前编排完成");

    Ok(quartz_core::game::LaunchFlowReport {
        version: version_id,
        ok: true,
        steps: vec![s1, s2, s3],
    })
}

/// 网页/移动端通用整合包导入：raw IPC 字节流（WebView 原生文件选择器
/// 读取 .mrpack/.zip 字节 → 落临时文件 → 走 import_mrpack 同一管线）。
#[tauri::command]
async fn import_modpack_bytes(
    app: AppHandle,
    state: State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<(), String> {
    let bytes = match request.body() {
        tauri::ipc::InvokeBody::Raw(b) => b.clone(),
        _ => return Err("导入载荷必须为原始字节流".to_string()),
    };
    if bytes.is_empty() {
        return Err("整合包文件为空".to_string());
    }
    let tmp_dir = app
        .path()
        .app_cache_dir()
        .map_err(|e| format!("缓存目录不可用：{e}"))?;
    let dest = tmp_dir.join(format!("import-{}.mrpack", chrono_like_id()));
    std::fs::write(&dest, &bytes).map_err(|e| format!("临时文件写入失败：{e}"))?;
    import_mrpack(app, state, dest.to_string_lossy().into_owned(), None).await
}

/// pending 导入目录（MainActivity 文件关联接收后落盘的位置）。
fn pending_import_dir(app: &AppHandle) -> Vec<std::path::PathBuf> {
    let id = app.config().identifier.clone();
    let mut candidates = vec![
        std::path::PathBuf::from(format!("/data/data/{id}/files/qz_pending_import")),
        std::path::PathBuf::from(format!(
            "/storage/emulated/0/Android/data/{id}/files/qz_pending_import"
        )),
    ];
    if let Ok(cache) = app.path().app_cache_dir() {
        candidates.push(cache.join("qz_pending_import"));
    }
    candidates
}

/// 检查外部「打开方式」投递的整合包（MainActivity 已复制到 pending 目录）。
/// 返回待导入文件路径；无则 None。
#[tauri::command]
fn take_pending_import(app: AppHandle) -> Option<String> {
    for dir in pending_import_dir(&app) {
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_file() {
                    return Some(p.to_string_lossy().into_owned());
                }
            }
        }
    }
    None
}

/// 导入完成后清理 pending 文件。
#[tauri::command]
fn consume_pending_import(app: AppHandle, path: String) -> bool {
    let p = std::path::PathBuf::from(&path);
    if p.exists() {
        let _ = std::fs::remove_file(&p);
    }
    for dir in pending_import_dir(&app) {
        if dir.parent().is_some() {
            let _ = std::fs::remove_dir(&dir);
        }
    }
    true
}

/// Modrinth 搜索（模组/资源包/光影/整合包聚合下载入口，参照实现/FCL 同款分区）。
#[tauri::command]
async fn modrinth_search(
    query: Option<String>,
    project_type: String,
    loaders: Option<Vec<String>>,
    categories: Option<Vec<String>>,
    game_versions: Option<Vec<String>>,
    index: Option<String>,
    offset: Option<u32>,
    limit: Option<u32>,
) -> Result<modrinth::SearchResp, String> {
    let q = modrinth::SearchQuery {
        query: query.unwrap_or_default(),
        project_type,
        loaders: loaders.unwrap_or_default(),
        categories: categories.unwrap_or_default(),
        game_versions: game_versions.unwrap_or_default(),
        index: index.unwrap_or_else(|| "relevance".to_string()),
        offset: offset.unwrap_or(0),
        limit: limit.unwrap_or(20).min(50),
    };
    modrinth::search(&meta::http_client(), &q)
        .await
        .map_err(|e| e.to_string())
}

/// Modrinth 项目版本列表。
#[tauri::command]
async fn modrinth_versions(
    project_id: String,
    loaders: Option<Vec<String>>,
    game_versions: Option<Vec<String>>,
) -> Result<Vec<modrinth::ProjectVersion>, String> {
    modrinth::versions(
        &meta::http_client(),
        &project_id,
        &loaders.unwrap_or_default(),
        &game_versions.unwrap_or_default(),
    )
    .await
    .map_err(|e| e.to_string())
}

/// Modrinth 项目完整详情（完整描述 body + 截图 gallery，参照实现 详情页同款）。
#[tauri::command]
async fn modrinth_project(project: String) -> Result<modrinth::ProjectDetail, String> {
    modrinth::project(&meta::http_client(), &project)
        .await
        .map_err(|e| e.to_string())
}

/// Modrinth 一键安装：mod/resourcepack/shaderpack 直落内容目录
/// （含 REQUIRED 依赖闭包自动解析）；modpack 下载 .mrpack 后自动走导入管线。
#[tauri::command]
async fn modrinth_install(
    app: AppHandle,
    state: State<'_, AppState>,
    version_id: String,
    kind: String,
    instance_id: Option<String>,
    // 显式依赖版本列表（参照实现 DownloadDialog 勾选语义：勾选即装、取消勾选即跳过；
    // None = 保持核心自动解析 REQUIRED 闭包的历史行为）。
    dep_version_ids: Option<Vec<String>>,
    // 整合包新建实例的自定义名称（仅 kind == "modpack" 使用；为空则回退整合包索引名称）。
    instance_name: Option<String>,
) -> Result<(), String> {
    if state
        .downloading
        .lock()
        .map_err(|_| "内部状态锁异常")?
        .clone()
    {
        return Err("已有下载任务正在进行，请等待完成后再试".to_string());
    }
    if kind != "mod" && kind != "resourcepack" && kind != "shaderpack" && kind != "modpack" {
        return Err(format!("不支持的内容类型：{kind}"));
    }
    let app = app.clone();
    let busy = state.downloading.clone();
    if let Ok(mut b) = busy.lock() {
        *b = true;
    }
    tauri::async_runtime::spawn(async move {
        let emit_app = app.clone();
        let emit = move |stage: &str,
                         current: u64,
                         total: u64,
                         file: &str,
                         done: bool,
                         error: Option<String>| {
            let _ = emit_app.emit(
                "modrinth://progress",
                &DownloadProgress {
                    stage: stage.to_string(),
                    current,
                    total,
                    percent: if total > 0 {
                        (current as f64 / total as f64) * 100.0
                    } else if done {
                        100.0
                    } else {
                        0.0
                    },
                    file: file.to_string(),
                    done,
                    error,
                },
            );
        };
        let result: Result<(), String> = async {
            let client = meta::http_client();
            emit("resolve", 0, 0, "正在解析版本信息…", false, None);
            let v = modrinth::version(&client, &version_id)
                .await
                .map_err(|e| format!("版本解析失败：{e}"))?;
            if kind == "modpack" {
                let tmp_dir = app
                    .path()
                    .app_cache_dir()
                    .map_err(|e| format!("缓存目录不可用：{e}"))?;
                let src = modrinth::download_mrpack_with_progress(
                    &client,
                    &v,
                    &tmp_dir,
                    |cur, tot, fname| {
                        emit("modpack-download", cur, tot, fname, false, None);
                    },
                )
                .await
                .map_err(|e| format!("整合包下载失败：{e}"))?;
                let custom_name = instance_name
                    .map(|n| n.trim().to_string())
                    .filter(|n| !n.is_empty());
                let handoff_name = custom_name
                    .clone()
                    .unwrap_or_else(|| v.name.clone());
                emit("modpack-unpack", 0, 0, &handoff_name, false, None);
                return spawn_modpack_install_from_file(app.clone(), busy.clone(), src, custom_name).await;
            }
            if let Some(dep_ids) = dep_version_ids {
                // 显式依赖列表（参照实现 DownloadDialog 勾选语义）：先依赖后本体
                let dir_kind = match kind.as_str() {
                    "mod" => "mods",
                    "resourcepack" => "resourcepacks",
                    _ => "shaderpacks",
                };
                let base = instance_dir_for(&instance_id).unwrap_or_else(paths::minecraft_dir);
                let dest = base.join(dir_kind);
                let total = dep_ids.len() + 1;
                let mut installed = Vec::new();
                for (i, dep_id) in dep_ids.iter().enumerate() {
                    let dv = match modrinth::version(&client, dep_id).await {
                        Ok(dv) => dv,
                        Err(_) => continue, // 依赖 404 / 下线：跳过不阻塞本体
                    };
                    if let Some(f) = modrinth::pick_primary(&dv) {
                        emit("download", (i + 1) as u64, total as u64, &f.filename, false, None);
                        let r = modrinth::download_file(&client, f, &dest)
                            .await
                            .map_err(|e| format!("依赖下载失败：{e}"))?;
                        installed.push(r.0);
                    }
                }
                if let Some(f) = modrinth::pick_primary(&v) {
                    emit("download", total as u64, total as u64, &f.filename, false, None);
                    let r = modrinth::download_file(&client, f, &dest)
                        .await
                        .map_err(|e| format!("下载失败：{e}"))?;
                    installed.push(r.0);
                }
                emit("done", 1, 1, &installed.join(", "), true, None);
                return Ok(());
            }
            {
                let dir_kind = match kind.as_str() {
                    "mod" => "mods",
                    "resourcepack" => "resourcepacks",
                    _ => "shaderpacks",
                };
                let base = instance_dir_for(&instance_id).unwrap_or_else(paths::minecraft_dir);
                let dest = base.join(dir_kind);
                let r = modrinth::install_version(
                    &client,
                    v,
                    &dest,
                    |p: quartz_core::modrinth::InstallProgress| {
                        emit(
                            if p.stage == "resolve" {
                                "resolve"
                            } else {
                                "download"
                            },
                            p.current as u64,
                            p.total as u64,
                            &p.file,
                            false,
                            None,
                        );
                    },
                )
                .await
                .map_err(|e| format!("安装失败：{e}"))?;
                emit("done", 1, 1, &r.installed.join(", "), true, None);
                Ok(())
            }
        }
        .await;
        if let Err(e) = &result {
            emit("error", 0, 0, "", false, Some(e.clone()));
        }
        // modpack：busy 由整合包安装管线负责复位（下载完成只是导入了开始）
        if kind != "modpack" {
            if let Ok(mut b) = busy.lock() {
                *b = false;
            }
        }
    });
    Ok(())
}


/// Java MC 聚合搜索（Modrinth + CurseForge 并行聚合，单源失败自动降级）。
#[tauri::command]
async fn aggregate_java_search(
    query: Option<String>,
    kind: String,
    categories: Option<Vec<String>>,
    loader: Option<String>,
    game_version: Option<String>,
    index: Option<String>,
    offset: Option<u32>,
    limit: Option<u32>,
) -> Result<aggregate::AggregatedSearchResp, String> {
    let q = aggregate::JavaAggregateQuery {
        query: query.unwrap_or_default(),
        kind,
        categories: categories.unwrap_or_default(),
        loader,
        game_version,
        sort: index.unwrap_or_else(|| "relevance".to_string()),
        offset: offset.unwrap_or(0),
        limit: limit.unwrap_or(50).min(100),
    };
    aggregate::search_java(&meta::http_client(), &q)
        .await
        .map_err(|e| e.to_string())
}

/// Rust MC 聚合搜索（NCLR .hmod WASM + Horizon .hmod + Sunrise .smod 并行聚合）。
#[tauri::command]
async fn aggregate_rust_search(
    query: Option<String>,
    kind: String,
    categories: Option<Vec<String>>,
    loader: Option<String>,
    game_version: Option<String>,
    index: Option<String>,
    offset: Option<u32>,
    limit: Option<u32>,
) -> Result<aggregate::AggregatedSearchResp, String> {
    let q = aggregate::RustAggregateQuery {
        query: query.unwrap_or_default(),
        kind,
        categories: categories.unwrap_or_default(),
        loader,
        game_version,
        sort: index.unwrap_or_else(|| "relevance".to_string()),
        offset: offset.unwrap_or(0),
        limit: limit.unwrap_or(300).min(500),
    };
    aggregate::search_rust(&meta::http_client(), &q)
        .await
        .map_err(|e| e.to_string())
}

/// Sunrise (.smod) / Horizon (.hmod) / NCLR (.hmod WASM) 原生与 WASM 模组源搜索。
#[tauri::command]
async fn native_mods_search(
    source: String,
    query: Option<String>,
    kind: String,
    categories: Option<Vec<String>>,
    loader: Option<String>,
    game_version: Option<String>,
    index: Option<String>,
    offset: Option<u32>,
    limit: Option<u32>,
) -> Result<native_mods::NativeSearchResp, String> {
    let reg = native_mods::NativeRegistry::parse(&source).map_err(|e| e.to_string())?;
    let q = native_mods::NativeSearchQuery {
        query: query.unwrap_or_default(),
        kind,
        categories: categories.unwrap_or_default(),
        loader,
        game_version,
        index: index.unwrap_or_else(|| "relevance".to_string()),
        offset: offset.unwrap_or(0),
        limit: limit.unwrap_or(50).min(100),
    };
    native_mods::search(&meta::http_client(), reg, &q)
        .await
        .map_err(|e| e.to_string())
}

/// 原生/WASM 模组源项目详情。
#[tauri::command]
async fn native_mods_project(
    source: String,
    project: String,
) -> Result<native_mods::NativeProjectDetail, String> {
    let reg = native_mods::NativeRegistry::parse(&source).map_err(|e| e.to_string())?;
    native_mods::project(&meta::http_client(), reg, &project)
        .await
        .map_err(|e| e.to_string())
}

/// 原生/WASM 模组源项目版本列表。
#[tauri::command]
async fn native_mods_versions(
    source: String,
    project_id: String,
) -> Result<Vec<modrinth::ProjectVersion>, String> {
    let reg = native_mods::NativeRegistry::parse(&source).map_err(|e| e.to_string())?;
    native_mods::versions(&meta::http_client(), reg, &project_id)
        .await
        .map_err(|e| e.to_string())
}

/// 原生/WASM 模组源一键安装（SHA-256 校验，进度经 modrinth://progress 回传）。
#[tauri::command]
async fn native_mods_install(
    app: AppHandle,
    state: State<'_, AppState>,
    source: String,
    project_id: String,
    version_id: String,
    kind: String,
    instance_id: Option<String>,
) -> Result<(), String> {
    if state
        .downloading
        .lock()
        .map_err(|_| "内部状态锁异常")?
        .clone()
    {
        return Err("已有下载任务正在进行，请等待完成后再试".to_string());
    }
    let reg = native_mods::NativeRegistry::parse(&source).map_err(|e| e.to_string())?;
    if kind != "mod" && kind != "resourcepack" && kind != "shaderpack" {
        return Err(format!("不支持的内容类型：{kind}"));
    }
    let app = app.clone();
    let busy = state.downloading.clone();
    if let Ok(mut b) = busy.lock() {
        *b = true;
    }
    tauri::async_runtime::spawn(async move {
        let emit_app = app.clone();
        let emit = move |stage: &str,
                         current: usize,
                         total: usize,
                         file: &str,
                         done: bool,
                         error: Option<String>| {
            let _ = emit_app.emit(
                "modrinth://progress",
                &DownloadProgress {
                    stage: stage.to_string(),
                    current: current as u64,
                    total: total as u64,
                    percent: if total > 0 {
                        (current as f64 / total as f64) * 100.0
                    } else if done {
                        100.0
                    } else {
                        0.0
                    },
                    file: file.to_string(),
                    done,
                    error,
                },
            );
        };
        let result: Result<(), String> = async {
            let dir_kind = match kind.as_str() {
                "mod" => content::ContentKind::Mods,
                "resourcepack" => content::ContentKind::ResourcePacks,
                _ => content::ContentKind::ShaderPacks,
            };
            let base = instance_dir_for(&instance_id).unwrap_or_else(paths::minecraft_dir);
            let dest = content::content_dir(dir_kind, Some(&base));
            let report = native_mods::install_version(
                &meta::http_client(),
                reg,
                &project_id,
                &version_id,
                &dest,
                |p: quartz_core::modrinth::InstallProgress| {
                    emit(&p.stage, p.current, p.total, &p.file, false, None);
                },
            )
            .await
            .map_err(|e| format!("安装失败：{e}"))?;
            if dir_kind == content::ContentKind::Mods && quartz_core::sunrise::is_game_dir(&base) {
                let _ = quartz_core::sunrise::sync_sunrise_mods(&base);
            }
            let files = if report.installed.is_empty() {
                report.skipped.join(", ")
            } else {
                report.installed.join(", ")
            };
            emit("done", 1, 1, &files, true, None);
            Ok(())
        }
        .await;
        if let Err(e) = &result {
            emit("error", 0, 0, "", false, Some(e.clone()));
        }
        if let Ok(mut b) = busy.lock() {
            *b = false;
        }
    });
    Ok(())
}

/// CurseForge 依赖文件引用（依赖文件属于其自身项目）。
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CfDepRef {
    pub project_id: i64,
    pub file_id: i64,
}

/// CurseForge 搜索（MCIM 镜像优先 + 官方兜底；参照实现 双平台下载页同款）。
#[tauri::command]
async fn curseforge_search(
    query: Option<String>,
    kind: String,
    categories: Option<Vec<String>>,
    loader: Option<String>,
    game_version: Option<String>,
    index: Option<String>,
    offset: Option<u32>,
    limit: Option<u32>,
) -> Result<curseforge::SearchResp, String> {
    let q = curseforge::CfSearchQuery {
        query: query.unwrap_or_default(),
        kind,
        categories: categories.unwrap_or_default(),
        loader,
        game_version,
        sort: index.unwrap_or_else(|| "relevance".to_string()),
        offset: offset.unwrap_or(0),
        limit: limit.unwrap_or(20).min(50),
    };
    curseforge::search(&meta::http_client(), &q)
        .await
        .map_err(|e| e.to_string())
}

/// CurseForge 项目详情。
#[tauri::command]
async fn curseforge_project(project_id: i64) -> Result<curseforge::CfProject, String> {
    curseforge::project(&meta::http_client(), project_id)
        .await
        .map_err(|e| e.to_string())
}

/// CurseForge 项目版本文件列表。
#[tauri::command]
async fn curseforge_versions(
    project_id: i64,
    game_version: Option<String>,
    loader: Option<String>,
) -> Result<Vec<curseforge::CfFile>, String> {
    curseforge::versions(
        &meta::http_client(),
        project_id,
        game_version.as_deref(),
        loader.as_deref(),
    )
    .await
    .map_err(|e| e.to_string())
}

/// CurseForge 安装：本体 + 勾选依赖文件落内容目录；存档 zip 自动解压。
/// （参照实现 DownloadDialog 语义：目标版本/依赖勾选由 UI 层决定后传入。）
#[tauri::command]
async fn curseforge_install(
    app: AppHandle,
    state: State<'_, AppState>,
    project_id: i64,
    file_id: i64,
    // 勾选的依赖文件（各自所属项目 id + 文件 id；参照实现 DownloadDialog 勾选语义）
    dep_files: Option<Vec<CfDepRef>>,
    kind: String,
    instance_id: Option<String>,
) -> Result<(), String> {
    if state
        .downloading
        .lock()
        .map_err(|_| "内部状态锁异常")?
        .clone()
    {
        return Err("已有下载任务正在进行，请等待完成后再试".to_string());
    }
    if !["mod", "resourcepack", "shaderpack", "saves"].contains(&kind.as_str()) {
        return Err(format!("不支持的内容类型：{kind}"));
    }
    let app = app.clone();
    let busy = state.downloading.clone();
    if let Ok(mut b) = busy.lock() {
        *b = true;
    }
    tauri::async_runtime::spawn(async move {
        let emit_app = app.clone();
        let emit = move |stage: &str,
                         current: usize,
                         total: usize,
                         file: &str,
                         done: bool,
                         error: Option<String>| {
            let _ = emit_app.emit(
                "curseforge://progress",
                &instance::DownloadProgress {
                    stage: stage.to_string(),
                    current: current as u64,
                    total: total as u64,
                    percent: if total > 0 {
                        (current as f64 / total as f64) * 100.0
                    } else if done {
                        100.0
                    } else {
                        0.0
                    },
                    file: file.to_string(),
                    done,
                    error,
                },
            );
        };
        let result: Result<(), String> = async {
            let client = meta::http_client();
            emit(
                "resolve",
                0,
                0,
                "正在解析 CurseForge 文件信息…",
                false,
                None,
            );
            let main = curseforge::file_detail(&client, project_id, file_id)
                .await
                .map_err(|e| format!("文件解析失败：{e}"))?;
            let mut deps = Vec::new();
            for d in dep_files.unwrap_or_default() {
                match curseforge::file_detail(&client, d.project_id, d.file_id).await {
                    Ok(f) => deps.push(f),
                    Err(_) => continue, // 依赖文件失效：跳过不阻塞本体
                }
            }
            let dir_kind = match kind.as_str() {
                "mod" => "mods",
                "resourcepack" => "resourcepacks",
                "shaderpack" => "shaderpacks",
                _ => "saves",
            };
            let base = instance_dir_for(&instance_id).unwrap_or_else(paths::minecraft_dir);
            let dest = base.join(dir_kind);
            let r = curseforge::install_files(
                &client,
                main,
                deps,
                &dest,
                &kind,
                |p: quartz_core::curseforge::CfInstallProgress| {
                    emit(&p.stage, p.current, p.total, &p.file, false, None);
                },
            )
            .await
            .map_err(|e| format!("安装失败：{e}"))?;
            emit("done", 1, 1, &r.installed.join(", "), true, None);
            Ok(())
        }
        .await;
        if let Err(e) = &result {
            emit("error", 0, 0, "", false, Some(e.clone()));
        }
        if let Ok(mut b) = busy.lock() {
            *b = false;
        }
    });
    Ok(())
}

/// 从本地 .mrpack 文件解析索引并创建实例后进入安装管线（供 Modrinth
/// 整合包下载与外部导入共用）。下载/解析错误转为 Err；管线自身异步执行。
async fn spawn_modpack_install_from_file(
    app: AppHandle,
    busy: std::sync::Arc<std::sync::Mutex<bool>>,
    src: std::path::PathBuf,
    instance_name: Option<String>,
) -> Result<(), String> {
    let index = modkit::mrpack::read_index(&src).map_err(|e| format!("整合包解析失败：{e}"))?;
    if index.game != "minecraft" {
        return Err(format!("不支持的整合包游戏：{}", index.game));
    }
    let mc = index
        .dependencies
        .get("minecraft")
        .cloned()
        .ok_or("整合包缺少 minecraft 版本依赖")?;
    let loader_kind: Option<(&str, String)> = index
        .dependencies
        .get("fabric-loader")
        .map(|v| ("fabric", v.clone()))
        .or_else(|| {
            index
                .dependencies
                .get("quilt-loader")
                .map(|v| ("quilt", v.clone()))
        })
        .or_else(|| {
            index
                .dependencies
                .get("forge")
                .map(|v| ("forge", v.clone()))
        })
        .or_else(|| {
            index
                .dependencies
                .get("neoforge")
                .map(|v| ("neoforge", v.clone()))
        });
    let name = instance_name.unwrap_or_else(|| index.name.clone());
    let (spec, java_major) = match &loader_kind {
        Some((k, v)) => (
            Some(parse_loader_spec(k, v)?),
            modkit::loader_requires_jvm_major(k, &mc),
        ),
        None => (None, modkit::loader_requires_jvm_major("", &mc)),
    };
    let input = instance::CreateInstance {
        id: format!("mrpack-{}", chrono_like_id()),
        name: name.trim().to_string(),
        mc_version: mc,
        loader: spec,
        java_major,
        memory_mb: 0,
    };
    let inst = instances_store().create(input).map_err(|e| e.to_string())?;
    let app2 = app.clone();
    let busy2 = busy.clone();
    // 交给 tauri 异步运行时：管线较长，避免阻塞当前 worker
    tauri::async_runtime::spawn(async move {
        spawn_modpack_install(app2, busy2, inst, index);
    });
    Ok(())
}

/// 实例重命名（FCL/参照实现 同款：仅改显示名，目录 id 不变）。
#[tauri::command]
fn rename_instance_cmd(id: String, name: String) -> Result<(), String> {
    instances_store()
        .update(&id, |i| i.name = name.trim().to_string())
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// 复制实例（FCL「复制实例」/ 参照实现「复制版本」同款）。返回新实例 id。
#[tauri::command]
fn duplicate_instance_cmd(id: String, new_name: Option<String>) -> Result<String, String> {
    let src = instances_store()
        .get(&id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("实例不存在：{id}"))?;
    let new_id = format!("{}-copy-{}", src.id, chrono_like_id());
    let name = new_name.unwrap_or_else(|| format!("{} 副本", src.name));
    instances_store()
        .duplicate(&id, &new_id, name.trim())
        .map(|i| i.id)
        .map_err(|e| e.to_string())
}

/// 内容启用/禁用（FCL/参照实现 同款语义：改名 .disabled，不删文件）。
/// 返回切换后的新文件名。
#[tauri::command]
fn toggle_content_cmd(
    kind: String,
    name: String,
    instance_id: Option<String>,
) -> Result<String, String> {
    let k = content::ContentKind::parse(&kind).ok_or_else(|| format!("未知内容类型：{kind}"))?;
    let dir = instance_dir_for(&instance_id);
    content::toggle_content(k, &name, dir.as_deref()).map_err(|e| e.to_string())
}

// ---- 内容管理 ----

/// 列出某类内容（mods/resourcepacks/shaderpacks/saves/screenshots/logs）。
/// instance_id 有值时列出实例目录下的内容。
#[tauri::command]
fn list_content_cmd(
    kind: String,
    instance_id: Option<String>,
) -> Result<Vec<content::ContentEntry>, String> {
    let k = content::ContentKind::parse(&kind).ok_or_else(|| format!("未知内容类型：{kind}"))?;
    let dir = instance_dir_for(&instance_id);
    content::list_content(k, dir.as_deref()).map_err(|e| e.to_string())
}

/// 删除内容项。
#[tauri::command]
fn delete_content_cmd(
    kind: String,
    name: String,
    instance_id: Option<String>,
) -> Result<bool, String> {
    let k = content::ContentKind::parse(&kind).ok_or_else(|| format!("未知内容类型：{kind}"))?;
    let dir = instance_dir_for(&instance_id);
    content::delete_content(k, &name, dir.as_deref()).map_err(|e| e.to_string())
}

/// 读取截图原图（base64 data URL 前端直接展示；参照实现 ScreenshotsManager
/// 大图预览同位）。名称经白名单校验（禁路径分隔符/..），30MB 上限防误读。
#[tauri::command]
fn read_screenshot_data(instance_id: Option<String>, name: String) -> Result<String, String> {
    if name.is_empty()
        || name.contains('/')
        || name.contains('\\')
        || name.contains("..")
        || name.starts_with('.')
    {
        return Err("非法截图文件名".to_string());
    }
    let dir = instance_dir_for(&instance_id);
    let screenshots = content::content_dir(content::ContentKind::Screenshots, dir.as_deref());
    let path = screenshots.join(&name);
    let meta = std::fs::metadata(&path).map_err(|_| "截图不存在".to_string())?;
    if !meta.is_file() {
        return Err("非法截图路径".to_string());
    }
    if meta.len() > 30 * 1024 * 1024 {
        return Err("截图过大（>30MB），无法预览".to_string());
    }
    let bytes = std::fs::read(&path).map_err(|e| format!("截图读取失败：{e}"))?;
    let ext = name
        .rsplit('.')
        .next()
        .unwrap_or("png")
        .to_ascii_lowercase();
    let mime = match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        _ => "image/png",
    };
    Ok(format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}

/// 导入本地资源文件（.jar / .smod / .zip 等）到对应内容目录。
#[tauri::command]
fn import_content_bytes_cmd(
    kind: String,
    filename: String,
    bytes: Vec<u8>,
    instance_id: Option<String>,
) -> Result<content::ContentEntry, String> {
    let k = content::ContentKind::parse(&kind).ok_or_else(|| format!("未知内容类型：{kind}"))?;
    let dir = instance_dir_for(&instance_id);
    content::import_content_bytes(k, &filename, &bytes, dir.as_deref()).map_err(|e| e.to_string())
}

/// 实例内容目录解析（None = 全局 .minecraft；"__sunrise__" = Sunrise 引擎 game 目录）。
fn instance_dir_for(instance_id: &Option<String>) -> Option<std::path::PathBuf> {
    instance_id.as_ref().map(|id| {
        if id == "__sunrise__" {
            quartz_core::sunrise::dir().join("game")
        } else {
            instances_store().instance_dir(id)
        }
    })
}

// ---- 多人联机（进程内纯 Rust EasyTier 用户态核心：联机码开房 / 加入 / 手动组网 / 状态 / 日志） ----
// 架构见 multiplayer.rs 模块头（no-tun + smoltcp + proxy_network / port_forward，实测双节点 E2E PASS）。

/// 联机状态（进程内 EasyTier 运行态 + 组网对端数 + 当前房间会话 + 日志尾）。
#[tauri::command]
async fn multiplayer_status() -> serde_json::Value {
    tokio::spawn(async {
        let _ = multiplayer::refresh_remote_relay_nodes().await;
    });
    json!(multiplayer::status_async().await)
}

/// 房主进入「等待游戏开放局域网自动建房」模式（UDP 224.0.2.60:4445 + latest.log 双轨监听）。
#[tauri::command]
async fn multiplayer_start_auto_scan(
    relay_peer: Option<String>,
    instance_id: Option<String>,
) -> Result<serde_json::Value, String> {
    multiplayer::start_host_auto_scan(relay_peer, instance_id)?;
    Ok(json!(multiplayer::status_async().await))
}

/// 取消房主自动等待开房扫描。
#[tauri::command]
async fn multiplayer_cancel_auto_scan() -> serde_json::Value {
    multiplayer::cancel_host_auto_scan();
    json!(multiplayer::status_async().await)
}

/// 自动探测游戏最新日志中的局域网开放端口。
#[tauri::command]
fn multiplayer_detect_lan_port(instance_id: Option<String>) -> serde_json::Value {
    json!(multiplayer::detect_lan_port(instance_id.as_deref()))
}

/// 房主一键开房：生成 `QZ-XXXX-XXXX` 联机码并启动进程内 EasyTier 用户态 Host 节点。
#[tauri::command]
async fn multiplayer_create_room(
    port: Option<u16>,
    relay_peer: Option<String>,
    instance_id: Option<String>,
) -> Result<serde_json::Value, String> {
    let session = multiplayer::create_room(port, relay_peer, instance_id.as_deref())?;
    let status = multiplayer::status_async().await;
    Ok(json!({ "session": session, "status": status }))
}

/// 访客输入联机码一键加入：解析 `QZ-XXXX-XXXX` 并启动进程内 EasyTier 用户态 Guest 节点。
#[tauri::command]
async fn multiplayer_join_room(
    invite_code: String,
    local_port: Option<u16>,
    relay_peer: Option<String>,
) -> Result<serde_json::Value, String> {
    let session = multiplayer::join_room(&invite_code, local_port, relay_peer)?;
    let status = multiplayer::status_async().await;
    Ok(json!({ "session": session, "status": status }))
}

/// 退出当前联机房间并停止进程内 EasyTier 用户态实例。
#[tauri::command]
async fn multiplayer_leave_room() -> Result<serde_json::Value, String> {
    multiplayer::stop()?;
    Ok(json!(multiplayer::status_async().await))
}

/// 高级手动模式启动联机内核（no-tun + smoltcp + port_forward），返回启动后即时状态。
#[tauri::command]
async fn multiplayer_start(cfg: multiplayer::MpConfig) -> Result<serde_json::Value, String> {
    multiplayer::start(&cfg)?;
    Ok(json!(multiplayer::status_async().await))
}

/// 停止联机内核。
#[tauri::command]
fn multiplayer_stop() -> Result<(), String> {
    multiplayer::stop()
}

/// 联机内核日志尾部（分享排查）。
#[tauri::command]
fn multiplayer_log_tail(max: Option<u32>) -> Vec<String> {
    multiplayer::log_tail(max.unwrap_or(40).max(1) as usize)
}

// ---- 设置 ----

/// 当前设置（不含敏感字段原文：azure_client_id 只返回是否已配置）。
#[tauri::command]
fn get_settings() -> serde_json::Value {
    let s = settings::load();
    json!({
        "extraJvmArgs": s.extra_jvm_args,
        "azureClientIdSet": s.azure_client_id.is_some(),
        "azureClientId": s.azure_client_id,
        "memoryMb": s.memory_mb,
        "selectedInstance": s.selected_instance,
        "gameSource": s.game_source.clone().unwrap_or_else(|| "auto".into()),
        "addonSource": s.addon_source.clone().unwrap_or_else(|| "auto".into()),
        "curseforgeApiKeySet": s.curseforge_api_key.is_some(),
        // v0.2.42：下载线程数（0 = 自动）/ 版本隔离开关。
        "downloadThreads": s.download_threads.unwrap_or(0),
        "versionIsolation": s.version_isolation.unwrap_or(false),
        "verboseLog": s.verbose_log.unwrap_or(false),
        "skipIntegrityCheck": s.skip_integrity_check.unwrap_or(false),
        "upscale": s.upscale.clone().unwrap_or_default().normalized(),
        "jvmAutoTune": s.jvm_auto_tune.unwrap_or(true),
        "jvmTuneProfile": quartz_core::jvm_tuner::normalize_profile(
            s.jvm_tune_profile.as_deref().unwrap_or("auto"),
        ),
    })
}

/// 读取镜像源档位（游戏源 / 资源平台源）。
#[tauri::command]
fn get_mirror_sources() -> serde_json::Value {
    let s = settings::load();
    json!({
        "gameSource": s.game_source.clone().unwrap_or_else(|| "auto".into()),
        "addonSource": s.addon_source.clone().unwrap_or_else(|| "auto".into()),
    })
}

/// 设置镜像源档位（参照实现 三档：auto / official / mirror）。
#[tauri::command]
fn set_mirror_sources(game: Option<String>, addon: Option<String>) -> Result<(), String> {
    let mut s = settings::load();
    if let Some(g) = &game {
        if !["auto", "official", "mirror"].contains(&g.as_str()) {
            return Err(format!("不支持的档位：{g}"));
        }
        s.game_source = Some(g.clone());
    }
    if let Some(a) = &addon {
        if !["auto", "official", "mirror"].contains(&a.as_str()) {
            return Err(format!("不支持的档位：{a}"));
        }
        s.addon_source = Some(a.clone());
    }
    settings::save(&s).map_err(|e| e.to_string())
}

/// 详细启动日志开关（默认关闭）。
#[tauri::command]
fn set_verbose_logging(enabled: bool) -> Result<(), String> {
    let mut s = settings::load();
    s.verbose_log = Some(enabled);
    settings::save(&s).map_err(|e| e.to_string())
}

/// 覆盖式设置用户自定义 JVM 参数。
#[tauri::command]
fn set_jvm_args_cmd(args: Vec<String>) -> Result<(), String> {
    settings::set_jvm_args(args)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// 切换 JVM 自动调优开关/档位，并返回最新实时预览。
#[tauri::command]
fn set_jvm_auto_tune(
    enabled: bool,
    profile: Option<String>,
) -> Result<quartz_core::jvm_tuner::JvmTunePreview, String> {
    let s = settings::set_jvm_auto_tune(enabled, profile).map_err(|e| e.to_string())?;
    let mem = get_memory_mb_inner();
    let prof = s.jvm_tune_profile.as_deref().unwrap_or("auto");
    Ok(quartz_core::jvm_tuner::preview(
        s.jvm_auto_tune.unwrap_or(true),
        prof,
        mem,
        17,
        &s.extra_jvm_args,
    ))
}

/// 获取当前硬件与内存分配下的 JVM 自动调优实时预览。
#[tauri::command]
fn get_jvm_tune_preview(
    java_major: Option<u32>,
    memory_mb: Option<u32>,
) -> quartz_core::jvm_tuner::JvmTunePreview {
    let s = settings::load();
    let mem = memory_mb.unwrap_or_else(get_memory_mb_inner);
    let major = java_major.unwrap_or(17);
    let prof = s.jvm_tune_profile.as_deref().unwrap_or("auto");
    quartz_core::jvm_tuner::preview(
        s.jvm_auto_tune.unwrap_or(true),
        prof,
        mem,
        major,
        &s.extra_jvm_args,
    )
}

// ==================== v0.2.41 崩溃分析 / 控件布局 / 灵敏度 ====================

/// 崩溃报告历史（crash-reports/*.json，created_at 倒序，最多 50 条）。
#[tauri::command]
fn list_crash_reports() -> Vec<quartz_core::crash::CrashSummary> {
    quartz_core::crash::list_reports()
}

/// 读取单份崩溃分析报告。
#[tauri::command]
fn read_crash_report(id: String) -> Option<quartz_core::crash::CrashAnalysis> {
    quartz_core::crash::read_report(&id)
}

/// 删除崩溃报告。
#[tauri::command]
fn delete_crash_report(id: String) -> Result<bool, String> {
    let p = quartz_core::crash::reports_dir().join(format!("{id}.json"));
    if !p.exists() {
        return Err("报告不存在".into());
    }
    std::fs::remove_file(&p)
        .map(|_| true)
        .map_err(|e| e.to_string())
}

/* ============ 插件系统（前端热重载 / WASM / 原生后端 Hook） ============ */

#[tauri::command]
fn plugin_list() -> Vec<quartz_core::plugins::PluginSummary> {
    quartz_core::plugins::list_plugins()
}

#[tauri::command]
fn plugin_load_bundle(id: String) -> Result<quartz_core::plugins::PluginBundle, String> {
    quartz_core::plugins::load_plugin_bundle(&id)
}

#[tauri::command]
fn plugin_save_file(
    id: String,
    rel_path: String,
    content: String,
) -> Result<quartz_core::plugins::PluginBundle, String> {
    quartz_core::plugins::save_plugin_file(&id, &rel_path, &content)
}

#[tauri::command]
fn plugin_save_wasm_base64(
    id: String,
    wasm_base64: String,
) -> Result<quartz_core::plugins::PluginBundle, String> {
    let bytes = quartz_core::plugins::b64_decode(wasm_base64.trim())
        .map_err(|e| format!("WASM Base64 解码失败：{e}"))?;
    quartz_core::plugins::save_plugin_wasm(&id, &bytes)
}

#[tauri::command]
fn plugin_import_zip_base64(
    zip_base64: String,
) -> Result<quartz_core::plugins::PluginBundle, String> {
    let bytes = quartz_core::plugins::b64_decode(zip_base64.trim())
        .map_err(|e| format!("插件包 Base64 解码失败：{e}"))?;
    quartz_core::plugins::import_plugin_zip(&bytes)
}

#[tauri::command]
fn plugin_set_enabled(id: String, enabled: bool) -> Result<bool, String> {
    quartz_core::plugins::set_plugin_enabled(&id, enabled)
}

#[tauri::command]
fn plugin_delete(id: String) -> Result<bool, String> {
    quartz_core::plugins::delete_plugin(&id)
}

#[tauri::command]
fn plugin_create_blank(
    id: String,
    name: String,
) -> Result<quartz_core::plugins::PluginBundle, String> {
    quartz_core::plugins::create_blank_plugin(&id, &name)
}

#[tauri::command]
fn plugin_create_sample() -> Result<quartz_core::plugins::PluginBundle, String> {
    quartz_core::plugins::create_sample_plugin()
}

#[tauri::command]
async fn cleaner_scan() -> Result<quartz_core::cleaner::CleanScanReport, String> {
    tokio::task::spawn_blocking(quartz_core::cleaner::scan_junk)
        .await
        .map_err(|e| format!("垃圾扫描线程异常：{e}"))
}

#[tauri::command]
async fn cleaner_clean(categories: Vec<String>) -> Result<quartz_core::cleaner::CleanResult, String> {
    tokio::task::spawn_blocking(move || quartz_core::cleaner::clean_junk(&categories))
        .await
        .map_err(|e| format!("垃圾清理线程异常：{e}"))
}

#[tauri::command]
async fn plugin_list_repo() -> Vec<quartz_core::plugins::BuiltinPluginCatalogItem> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(6))
        .user_agent("Quartz-Launcher")
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());
    quartz_core::plugins::fetch_online_plugin_catalog(&client).await
}

#[tauri::command]
async fn plugin_install_repo(
    id: String,
    download_url: Option<String>,
) -> Result<quartz_core::plugins::PluginBundle, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .user_agent("Quartz-Launcher")
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());
    quartz_core::plugins::install_repo_plugin_online(&client, &id, download_url.as_deref()).await
}

#[tauri::command]
fn plugin_get_storage(id: String) -> Result<serde_json::Value, String> {
    quartz_core::plugins::get_plugin_storage(&id)
}

#[tauri::command]
fn plugin_set_storage(id: String, data: serde_json::Value) -> Result<(), String> {
    quartz_core::plugins::set_plugin_storage(&id, data)
}

#[tauri::command]
fn plugin_sync_backend_hooks(
    patch: quartz_core::plugins::BackendHookPatch,
) -> Result<quartz_core::plugins::MergedBackendHooks, String> {
    quartz_core::plugins::sync_backend_hooks(patch)
}

#[tauri::command]
fn plugin_clear_backend_hooks(plugin_id: String) {
    quartz_core::plugins::clear_backend_hooks(&plugin_id);
}

#[tauri::command]
fn plugin_get_backend_hooks() -> quartz_core::plugins::MergedBackendHooks {
    quartz_core::plugins::merged_backend_hooks()
}

#[tauri::command]
fn plugin_detect_environments() -> quartz_core::plugins::EnvironmentSnapshot {
    quartz_core::plugins::detect_environments()
}

#[tauri::command]
fn plugin_get_env_config() -> quartz_core::plugins::PluginEnvConfig {
    quartz_core::plugins::load_env_config()
}

#[tauri::command]
fn plugin_save_env_config(
    config: quartz_core::plugins::PluginEnvConfig,
) -> Result<quartz_core::plugins::PluginEnvConfig, String> {
    quartz_core::plugins::save_env_config(&config)
}

#[tauri::command]
fn plugin_register_custom_renderer(
    renderer: quartz_core::plugins::CustomPluginRenderer,
) -> Result<quartz_core::plugins::PluginEnvConfig, String> {
    quartz_core::plugins::register_custom_renderer(renderer)
}

#[tauri::command]
fn plugin_remove_custom_renderer(
    id: String,
) -> Result<quartz_core::plugins::PluginEnvConfig, String> {
    quartz_core::plugins::remove_custom_renderer(&id)
}

#[tauri::command]
async fn plugin_download_runtime(
    kind: String,
    url: String,
) -> Result<quartz_core::plugins::DetectedRuntimeInfo, String> {
    let rewritten = quartz_core::plugins::rewrite_url(url.trim());
    if !rewritten.starts_with("http://") && !rewritten.starts_with("https://") {
        return Err("请输入有效的 http/https 便携包 (.zip) 下载地址".to_string());
    }
    let client = quartz_core::meta::http_client();
    let resp = client
        .get(&rewritten)
        .send()
        .await
        .map_err(|e| format!("下载运行环境失败：{e}"))?;
    if !resp.status().is_success() {
        return Err(format!("下载失败，HTTP {}", resp.status()));
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("读取下载内容失败：{e}"))?;
    quartz_core::plugins::install_runtime_zip(&kind, &bytes)
}

/// 冷启动检测上次是否因崩溃突然关闭启动器；若是则自动分析磁盘最新日志/官方崩溃报告并落盘。
#[tauri::command]
fn check_unhandled_crash() -> Option<quartz_core::crash::CrashAnalysis> {
    quartz_core::crash::check_unhandled_crash()
}

/// 手动或退出后立即分析磁盘上最新的 Java / Sunrise 崩溃日志与官方崩溃报告，并广播 crash://report。
#[tauri::command]
fn analyze_latest_crash(
    engine: Option<String>,
    app: AppHandle,
) -> Result<quartz_core::crash::CrashAnalysis, String> {
    let analysis =
        quartz_core::crash::analyze_latest_from_disk(engine.as_deref(), None, false)?;
    quartz_core::crash::mark_session_clean_exit();
    let _ = app.emit("crash://report", &analysis);
    Ok(analysis)
}

/// 崩溃分析开关（设置→诊断；默认开）。
#[tauri::command]
fn set_crash_analysis_enabled(enabled: bool) -> Result<(), String> {
    quartz_core::settings::set_crash_analysis(enabled)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// 控件布局列表（不含 classic；编辑器主列表）。
#[tauri::command]
fn list_control_layouts() -> Vec<quartz_core::controls::ControlLayout> {
    quartz_core::controls::list_layouts()
}

/// 读控件布局（classic 报错：内置无文件）。
#[tauri::command]
fn read_control_layout(id: String) -> Result<quartz_core::controls::ControlLayout, String> {
    quartz_core::controls::read_layout(&id)
}

/// 写控件布局（校验先行；同时覆盖同名）。
#[tauri::command]
fn write_control_layout(layout: quartz_core::controls::ControlLayout) -> Result<(), String> {
    quartz_core::controls::write_layout(&layout)
}

/// 删除控件布局（classic 保护；active 指针联动清理）。
#[tauri::command]
fn delete_control_layout(id: String) -> Result<(), String> {
    quartz_core::controls::delete_layout(&id)
}

/// 设置 active 控件布局（classic = 内置经典布局，清指针）。
#[tauri::command]
fn set_active_control_layout(id: String) -> Result<(), String> {
    quartz_core::controls::set_active_layout(&id)
}

/// 当前 active 控件布局 id（None = classic）。
#[tauri::command]
fn active_control_layout() -> Option<String> {
    quartz_core::controls::active_id()
}

/// 内置默认布局 JSON（编辑器「从默认新建」种子）。
#[tauri::command]
fn default_control_layout() -> serde_json::Value {
    serde_json::from_str(quartz_core::controls::default_layout_json())
        .unwrap_or(serde_json::Value::Null)
}

/// 按真实视口尺寸与安全区实时求值指定布局（用于跨机型预览或运行前求值）。
#[tauri::command]
fn controls_resolve_for_screen(
    id: Option<String>,
    viewport: quartz_core::control_import::ViewportSpec,
) -> Result<Option<quartz_core::controls::ControlLayout>, String> {
    if let Some(lid) = id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let layout = quartz_core::controls::read_layout(lid)?;
        Ok(Some(quartz_core::control_runtime::resolve_layout_for_viewport(&layout, viewport)))
    } else {
        quartz_core::control_runtime::resolve_active_layout_for_viewport(viewport)
    }
}

/// 按真实视口尺寸预生成当前激活布局的 `<id>.resolved.json` 供 Android/iOS 原生游戏层零开销读取。
#[tauri::command]
fn controls_prepare_active_for_screen(
    viewport: quartz_core::control_import::ViewportSpec,
) -> Result<Option<String>, String> {
    let p = quartz_core::control_runtime::prepare_resolved_active_for_viewport(viewport)?;
    Ok(p.map(|path| path.to_string_lossy().into_owned()))
}

/// 导出控件的无损原始 JSON（若存在 rawPayload 则原样导出）。
#[tauri::command]
fn controls_export_raw(id: String) -> Result<String, String> {
    quartz_core::control_runtime::export_raw_layout(&id)
}

/// iOS 原生悬浮层直调 FFI：按真实视口像素与安全区实时求值当前激活布局，返回 JSON 字符串。
#[no_mangle]
pub extern "C" fn quartz_controls_resolve_active_json(
    width: f32,
    height: f32,
    density: f32,
    safe_left: f32,
    safe_top: f32,
    safe_right: f32,
    safe_bottom: f32,
) -> *mut std::os::raw::c_char {
    let vp = quartz_core::control_import::ViewportSpec {
        width: width as f64,
        height: height as f64,
        density: density as f64,
        safe_left: safe_left as f64,
        safe_top: safe_top as f64,
        safe_right: safe_right as f64,
        safe_bottom: safe_bottom as f64,
    };
    let Ok(Some(layout)) = quartz_core::control_runtime::resolve_active_layout_for_viewport(vp) else {
        return std::ptr::null_mut();
    };
    let Ok(json) = serde_json::to_string(&layout) else {
        return std::ptr::null_mut();
    };
    match std::ffi::CString::new(json) {
        Ok(cs) => cs.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

/// Android 端原生悬浮层直调 JNI：按真机物理像素与安全区实时求值当前激活布局，返回 JSON 字符串。
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn Java_com_quartz_launcher_ControlLayoutStore_nativeResolveActiveJson(
    mut env: jni::JNIEnv,
    _class: jni::objects::JClass,
    game_root: jni::objects::JString,
    width: jni::sys::jfloat,
    height: jni::sys::jfloat,
    density: jni::sys::jfloat,
    safe_left: jni::sys::jfloat,
    safe_top: jni::sys::jfloat,
    safe_right: jni::sys::jfloat,
    safe_bottom: jni::sys::jfloat,
) -> jni::sys::jstring {
    let Ok(root_str) = env.get_string(&game_root) else {
        return std::ptr::null_mut();
    };
    let root_path = std::path::PathBuf::from(root_str.to_string_lossy().as_ref());
    let vp = quartz_core::control_import::ViewportSpec {
        width: width as f64,
        height: height as f64,
        density: density as f64,
        safe_left: safe_left as f64,
        safe_top: safe_top as f64,
        safe_right: safe_right as f64,
        safe_bottom: safe_bottom as f64,
    };
    let Ok(Some(layout)) = quartz_core::control_runtime::resolve_active_layout_in_root(&root_path, vp) else {
        return std::ptr::null_mut();
    };
    let Ok(json) = serde_json::to_string(&layout) else {
        return std::ptr::null_mut();
    };
    match env.new_string(json) {
        Ok(s) => s.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

/// 释放 `quartz_controls_resolve_active_json` 返回的字符串。
#[no_mangle]
pub extern "C" fn quartz_controls_free_string(ptr: *mut std::os::raw::c_char) {
    if !ptr.is_null() {
        unsafe {
            let _ = std::ffi::CString::from_raw(ptr);
        }
    }
}

/// 通用第三方启动器控件导入（自动识别 Quartz / Pojav / Mojo / Amethyst / FCL / ZL2）。
#[tauri::command]
fn import_control_layout(
    payload: String,
    id: Option<String>,
    name: Option<String>,
    activate: Option<bool>,
) -> Result<quartz_core::control_import::ImportReport, String> {
    let report = quartz_core::control_import::import_any_layout(
        &payload,
        id.as_deref(),
        name.as_deref(),
    )?;
    quartz_core::controls::write_layout(&report.layout)?;
    if activate.unwrap_or(false) {
        quartz_core::controls::set_active_layout(&report.layout.id)?;
    }
    Ok(report)
}

/// 拉取全网主流启动器控件仓库目录（FCL / Prisma iOS / Pojav / ZL2）。
#[tauri::command]
async fn list_remote_control_repos(
    source: Option<String>,
) -> Result<Vec<quartz_core::control_repo::RemoteControlItem>, String> {
    quartz_core::control_repo::fetch_repo_catalog(source.as_deref()).await
}

/// 下载并无损转换一个远端控件条目到本地控件库。
#[tauri::command]
async fn download_remote_control(
    item: quartz_core::control_repo::RemoteControlItem,
    id: Option<String>,
    name: Option<String>,
    activate: Option<bool>,
) -> Result<quartz_core::control_repo::RemoteControlDownloadResult, String> {
    quartz_core::control_repo::download_and_import_remote_control(
        &item,
        id.as_deref(),
        name.as_deref(),
        activate.unwrap_or(false),
    )
    .await
}

/// 灵敏度（视角/滚动）写回 quartz-settings.json（Kotlin GameView 启动读）。
#[tauri::command]
fn set_sensitivity_cmd(look: Option<f32>, cursor: Option<f32>) -> Result<(), String> {
    quartz_core::settings::set_sensitivity(look, cursor)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// 设置 Azure Public Client ID（None 清除）。
#[tauri::command]

fn set_azure_client_id(id: Option<String>) -> Result<(), String> {
    settings::set_azure_client_id(id)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// 游戏启动（M0 已接入）
// ---------------------------------------------------------------------------

/// 启动日志事件（stdout / stderr / quartz 系统行）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchLog {
    pub source: String,
    pub line: String,
}

/// v0.2.43：启动阶段结构化进度事件（launch://progress）——此前启动期
/// 资产补全/运行时/LWJGL/渲染层下载进度全部降级为 launch://log 文本行，
/// 主页无任何可见进度（用户实测「启动游戏调资源的过程中完全不知道
/// 在什么地方」）。前端 LaunchOverlay 消费本事件做阶段条。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchPhase {
    /// 阶段 id：assets / runtime / lwjgl / renderer / turnip / bridge / plan / launch / done / error
    pub stage: String,
    /// 中文阶段名（直接展示）。
    pub label: String,
    /// 0-100 阶段进度；下载型阶段为真实百分比，门控型阶段用粗粒度里程碑。
    pub percent: f64,
    /// 附加信息（当前文件/字节数/原因）。
    pub detail: String,
}

/// 发射启动阶段事件（失败不阻塞启动链路，进度只是可观测性）。
fn emit_launch_phase(app: &AppHandle, stage: &str, label: &str, percent: f64, detail: &str) {
    let _ = app.emit(
        "launch://progress",
        &LaunchPhase {
            stage: stage.into(),
            label: label.into(),
            percent,
            detail: detail.into(),
        },
    );
}

/// 退出事件。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchExit {
    pub code: i32,
    pub version: String,
    /// 本次启动的完整日志文件路径（UI 可直接展示/复制）。
    pub log_file: Option<String>,
    /// 退出时日志尾部（游戏进程 + 启动器）：崩溃证据直达 UI，用户反馈可直接粘贴。
    pub log_tail: Option<String>,
    /// v0.2.41 崩溃分析一句话结论（crash-reports 对应报告 headline，非 0 退出必有）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub analysis_headline: Option<String>,
    /// 崩溃分析严重度（fatal/error/warn/info/ok）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub analysis_severity: Option<String>,
    /// 崩溃报告 id（crash-reports/analysis-*.json 文件名）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub analysis_id: Option<String>,
}

/// 启动前自检：版本文件（含继承链）/ Java 主版本 / 账号 / 运行时状态。
#[tauri::command]
fn launch_preflight(version_id: String) -> serde_json::Value {
    let chain_ok = meta::resolve_version_chain(&version_id).ok();
    let java_major = runtime::normalize_java_major(
        chain_ok
            .as_ref()
            .and_then(|r| r.version.java_version.as_ref().map(|j| j.major_version))
            .unwrap_or_else(|| {
                let mc = chain_ok
                    .as_ref()
                    .map(|r| r.jar_version.as_str())
                    .unwrap_or(version_id.as_str());
                modkit::loader_requires_jvm_major("", mc)
            }),
    );
    let jar_installed = chain_ok
        .as_ref()
        .map(|r| {
            paths::versions_dir()
                .join(&r.jar_version)
                .join(format!("{}.jar", r.jar_version))
                .exists()
        })
        .unwrap_or(false);
    let account_ok = auth::active_account().unwrap_or(None).is_some();
    let mut pf = json!({
        "versionInstalled": chain_ok.is_some() && jar_installed,
        "versionJsonOk": chain_ok.is_some(),
        "javaMajor": java_major,
        "accountOk": account_ok,
        "runtimeInstalled": runtime::is_installed(java_major),
        "runtimeSpecAvailable": runtime::spec_available(java_major),
        "runtimeVersion": runtime::installed_version(java_major),
        "runtimeDir": runtime::install_dir(java_major).to_string_lossy(),
    });
    // M-i1：iOS 追加桥探测（JIT 状态 / JRE 就位 / 设备信息）—— UI 启动页
    // 可直接展示「TrollStore JIT 就绪 / 需侧载工具」与运行时下载引导。
    #[cfg(target_os = "ios")]
    {
        let probe = ios_bridge::preflight_info();
        if let Some(obj) = pf.as_object_mut() {
            for (k, v) in probe.as_object().unwrap_or(&serde_json::Map::new()) {
                obj.insert(k.clone(), v.clone());
            }
        }
    }
    pf
}

/// --quickPlayServer 版本门控：1.20+（旧式版本号 1.x.y）与 26.x（新版式）。
fn supports_quick_play(version_id: &str) -> bool {
    // --quickPlayServer：MC 1.20+（1.7.x~1.19.x 用 --server/--port 且需自定义
    // Connect 逻辑，不提供）；2026 起新版式 26.x 同样支持。
    if let Some(rest) = version_id.strip_prefix("1.") {
        let minor = rest.split(['.', '-']).next().unwrap_or("");
        return minor.parse::<u32>().map(|n| n >= 20).unwrap_or(false);
    }
    version_id
        .split(['.', '-'])
        .next()
        .unwrap_or("")
        .parse::<u32>()
        .map(|n| n >= 26)
        .unwrap_or(false)
}

/// v0.2.44：MC 26.3+ 需要 SDL3 运行时（LWJGL 3.4.x）。
///
/// 实证（2026-11 下游）：MC 26.3 snapshot 4 起 GLFW→SDL3（窗口/输入/系统集成
/// 全迁移；Mojira MC-311954、Modrinth Free Cursor 1.3.1+mc26.3 变更注记、
/// Controlify#920 多源一致；26.2 及以前仍 GLFW 不受影响）。SDL3 依赖
/// org.lwjgl.sdl 绑定（LWJGL 3.4.1，512 类）+ libSDL3.so + 启动器 SDL JNI
/// v0.2.44：实例记录缺失时的启动目录回退（版本隔离开 → versions/<v>/，否则
/// .minecraft 根）。与 build_plan_for 的 None 分支同语义。
fn fallback_instance_dir(version_id: &str, mc_dir: &std::path::Path) -> std::path::PathBuf {
    if settings::load().version_isolation.unwrap_or(false) {
        let iso_dir = paths::versions_dir().join(version_id);
        let _ = std::fs::create_dir_all(&iso_dir);
        iso_dir
    } else {
        mc_dir.to_path_buf()
    }
}

/// 解析版本 JSON（含 inheritsFrom 链）并装配 LaunchPlan。
/// 实例隔离：instance_id 有值时游戏目录 = 实例目录（saves/mods/config 隔离，
/// 资产/库仍全局共享，与 FCL 的版本隔离语义一致）。
/// iOS 内置 LWJGL pack 根目录（Xcode folder reference 复制到 .app/ios-lwjgl）。
/// 桌面/Android 不会调用；保留函数便于单元/条件编译。
/// iOS 外部下载的游戏核心运行库目录（LWJGL3 / SDL3 / OpenAL / FreeType / Shaderc / SPIRV-Cross）。
/// 若沙盒中已下载则优先使用外部目录，否则回落到 .app/ios-lwjgl（兼容本地开发态）。
fn ios_lwjgl_root() -> PathBuf {
    let ext = lwjgl::ios_core_dir();
    if ext.join("lwjgl-ios.jar").is_file() {
        return ext;
    }
    ios_bundle_glue_root()
}

/// iOS .app 内置轻量胶水目录（仅含 JNA ABI 5/6/7、Caciocavallo、Compat Agent 与 SPIRV-Tools 桩）。
fn ios_bundle_glue_root() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("ios-lwjgl")
}

/// iOS：把只读 app bundle 内的 LWJGL pack 复制到沙盒可写目录。
///
/// 不能直接把 `natives_root` 指向 `.app/ios-lwjgl/natives/26.2`：
/// MC 26.2 的 `NativeLibrariesBootstrap` 会在这里创建 `lwjgl/` 子目录并
/// 解压 native，而 iOS app bundle 只读 → `FileSystemException: Operation
/// not permitted`（launch-1796926458 实机崩溃）。复制一次后后续启动只做
/// 存在性/大小校验。
#[cfg(target_os = "ios")]
fn resolve_ios_lwjgl_natives_src(version_id: &str) -> Result<PathBuf, String> {
    let natives_dir = ios_lwjgl_root().join("natives");
    let exact = natives_dir.join(version_id);
    if exact.is_dir() {
        return Ok(exact);
    }
    // 包内只内置一套通用 LWJGL3 arm64 natives（当前目录名为 26.2），
    // 启动 1.20.4 / 1.21.x 等其他版本时自动回落到包内可用 natives 目录。
    let preferred = natives_dir.join("26.2");
    if preferred.is_dir() {
        eprintln!(
            "[quartz] iOS LWJGL: 无 natives/{version_id}，回落复用内置 {}",
            preferred.display()
        );
        return Ok(preferred);
    }
    if let Ok(rd) = std::fs::read_dir(&natives_dir) {
        let mut candidates: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        candidates.sort();
        if let Some(fallback) = candidates.pop() {
            eprintln!(
                "[quartz] iOS LWJGL: 无 natives/{version_id}，回落复用内置 {}",
                fallback.display()
            );
            return Ok(fallback);
        }
    }
    Err(format!(
        "iOS LWJGL pack 缺少 natives/{version_id} 且未找到可用回落目录：{}",
        exact.display()
    ))
}

#[cfg(target_os = "ios")]
fn prepare_ios_lwjgl_natives(mc_dir: &Path, version_id: &str) -> Result<PathBuf, String> {
    let src = resolve_ios_lwjgl_natives_src(version_id)?;
    let root = mc_dir.join("ios-lwjgl").join("natives");
    let dst = root.join(version_id);
    std::fs::create_dir_all(&dst)
        .map_err(|e| format!("创建可写 natives 目录 {} 失败：{e}", dst.display()))?;
    let mut copied = 0usize;
    for entry in std::fs::read_dir(&src)
        .map_err(|e| format!("读取 iOS LWJGL pack {} 失败：{e}", src.display()))?
    {
        let entry = entry.map_err(|e| format!("读取 pack 条目失败：{e}"))?;
        let ft = entry.file_type().map_err(|e| e.to_string())?;
        if !ft.is_file() {
            continue;
        }
        let sp = entry.path();
        let dp = dst.join(entry.file_name());
        let need = match (std::fs::metadata(&sp), std::fs::metadata(&dp)) {
            (Ok(sm), Ok(dm)) => sm.len() != dm.len(),
            (Ok(_), Err(_)) => true,
            (Err(_), _) => false,
        };
        if need {
            std::fs::copy(&sp, &dp)
                .map_err(|e| format!("复制 {} -> {} 失败：{e}", sp.display(), dp.display()))?;
            copied += 1;
        }
    }
    // NativeLibrariesBootstrap / JNA 会尝试创建这些子目录；提前建好并确保
    // 父目录可写，避免下一次又落到 app bundle 只读路径。
    for sub in ["lwjgl", "jna"] {
        std::fs::create_dir_all(dst.join(sub))
            .map_err(|e| format!("创建 natives/{sub} 失败：{e}"))?;
    }
    if copied > 0 {
        eprintln!(
            "[quartz] iOS LWJGL: 复制 {copied} 个 native 到可写目录 {}",
            dst.display()
        );
    }

    // 所有渲染器均由用户自行在线下载并手动选择；不再内置或默认软链 MobileGL 等渲染器。
    let game_root = paths::game_root();
    let _ = &game_root;
    // 将用户在线下载的当前选中 iOS 渲染器（含 Prisma2 插件包 dylib / metallum_agent.jar）
    // 同步覆写到可写 natives 目录，确保 LWJGL 与 QuartzIosBridge 均可直接加载。
    let active_ios_pack = renderers::active();
    if active_ios_pack.is_empty() {
        return Err("尚未选择渲染器。请先前往「设置 → 资源」下载渲染器，再到「设置 → 渲染器」中选择后再启动游戏。".into());
    }
    let downloaded_dir = renderers::install_dir(&active_ios_pack);
    if !downloaded_dir.is_dir() {
        return Err(format!("渲染器「{active_ios_pack}」尚未下载。请先前往「设置 → 资源」下载该渲染器后再启动游戏。"));
    }
    {
        if let Ok(rd) = std::fs::read_dir(&downloaded_dir) {
            for entry in rd.flatten() {
                let p = entry.path();
                if !p.is_file() {
                    continue;
                }
                let name = entry.file_name();
                let name_s = name.to_string_lossy();
                if name_s.ends_with(".dylib") || name_s.ends_with(".jar") || name_s.ends_with(".metallib") {
                    let dp = dst.join(&name);
                    let _ = std::fs::copy(&p, &dp);
                }
            }
        }
    }
    Ok(root)
}

/// → JNA；iOS 没有 macOS JNA，直接 ClassNotFound/UnsatisfiedLink。Quartz
/// 先走 Prisma 的 iOS 主推 Vulkan/MoltenVK 后端，绕开 MacosUtil；
/// options.txt 明确指定 preferredGraphicsBackend:"vulkan"。
#[cfg(target_os = "ios")]
fn ensure_ios_vulkan_option(game_dir: &Path) {
    let path = game_dir.join("options.txt");
    let mut text = std::fs::read_to_string(&path).unwrap_or_default();
    let mut replaced = false;
    let mut lines = Vec::new();
    for line in text.lines() {
        if line.starts_with("preferredGraphicsBackend:") {
            lines.push("preferredGraphicsBackend:\"vulkan\"".to_string());
            replaced = true;
        } else {
            lines.push(line.to_string());
        }
    }
    if !replaced {
        lines.push("preferredGraphicsBackend:\"vulkan\"".to_string());
    }
    text = lines.join("\n") + "\n";
    if let Err(e) = std::fs::write(&path, text) {
        eprintln!("[quartz] iOS options.txt 写入失败（{}）：{e}", path.display());
    }
}

fn build_plan_for(
    version_id: &str,
    instance_id: Option<&str>,
    quick_play_server: Option<&str>,
    // v0.2.45：SDL3 运行时就绪（launch_game 已 ensure；false = 下载失败未拦截成功）
    sdl_runtime_ok: bool,
) -> Result<(model::VersionJson, jvmops::LaunchPlan, u32), String> {
    let resolved =
        meta::resolve_version_chain(version_id).map_err(|e| format!("版本解析失败：{e}"))?;
    let version = resolved.version;
    let jar_path = paths::versions_dir()
        .join(&resolved.jar_version)
        .join(format!("{}.jar", resolved.jar_version));
    if !jar_path.exists() {
        return Err(format!(
            "版本 {} 的 client jar 缺失，请重新下载",
            resolved.jar_version
        ));
    }
    let major = runtime::normalize_java_major(
        version
            .java_version
            .as_ref()
            .map(|j| j.major_version)
            .unwrap_or_else(|| modkit::loader_requires_jvm_major("", &resolved.jar_version)),
    );

    let ctx = instance::standard_rules_ctx();
    let allowed: Vec<&model::Library> = version
        .libraries
        .iter()
        .filter(|l| rules::evaluate(&l.rules, &ctx))
        .collect();

    let mc_dir = paths::minecraft_dir();
    #[cfg(target_os = "ios")]
    let natives_root = prepare_ios_lwjgl_natives(&mc_dir, version_id)
        .map_err(|e| format!("iOS LWJGL 原生目录准备失败：{e}"))?;
    #[cfg(not(target_os = "ios"))]
    let natives_root = mc_dir.join("natives");
    // v0.2.42 版本隔离（FCL/HMCL 同款语义）：设置开启且未选实例 → gameDir
    // 落 versions/<v>/（saves/mods/config 按版本独立；assets/libraries 仍全局共享）。
    // 实例优先：选了实例沿用 instances/<id>（实例本身即隔离）。
    let version_isolation = settings::load().version_isolation.unwrap_or(false);
    // v0.2.43：实例级内存优先（此前 `let _ = found;` 把实例记录丢弃，
    // 实例内存设置恒被全局值覆盖 → 实例内存无法生效，用户实测报障）。
    let mut instance_memory: Option<u32> = None;
    // v0.2.44：实例记录缺失不再硬失败整个启动（v0.2.43 改硬失败后，选中实例
    // 的记录被删/损坏 = 直接「启动失败」，用户视角无路可走）。回退语义：
    // 记录在 → 实例目录 + 实例内存；记录丢失 → 按版本隔离开关回退目录，
    // 内存回全局值，日志留痕。实例目录本身有文件，回退不影响启动成功率。
    let instance_dir = match instance_id {
        Some(id) => {
            let store = instance::InstanceStore::new(mc_dir.join("instances"));
            match store.get(id) {
                Ok(Some(found)) => {
                    instance_memory = if found.memory_mb > 0 { Some(found.memory_mb) } else { None };
                    store.instance_dir(id)
                }
                Ok(None) => {
                    eprintln!(
                        "[quartz] 实例 {id} 记录不存在（可能已被删除/存储损坏），回退默认目录启动"
                    );
                    fallback_instance_dir(version_id, &mc_dir)
                }
                Err(e) => {
                    eprintln!("[quartz] 实例 {id} 读取失败（{e}），回退默认目录启动");
                    fallback_instance_dir(version_id, &mc_dir)
                }
            }
        }
        None if version_isolation => {
            let iso_dir = paths::versions_dir().join(version_id);
            let _ = std::fs::create_dir_all(&iso_dir);
            iso_dir
        }
        None => mc_dir.clone(),
    };
    // Android：移植版 LWJGL 合并 jar 替换 Mojang org.lwjgl:*（glibc natives 不可用）
    // v0.2.51：旧版 pack（修订版<3，缺 GLFW 3.4 API）先清后判 —— 清理后
    // is_installed()==false 返回 None，启动链在装配前阻塞重下（见
    // launch_game 的 ensure_lwjgl_pack 前置），杜绝「计划里引用已删 jar」竞态。
    // v0.2.45：SDL 模式（26.3+ 且 SDL3 运行时就绪）→ LWJGL 3.4.1 官方合并 jar
    //（org.lwjgl.sdl ≥500 类在内）替代 3.3.x glfw-classes —— classpath 最前插
    // + 剔除 Mojang org.lwjgl:* 同语义（jvmops lwjgl_classes_jar 机制复用）。
    let lwjgl_jar = if cfg!(target_os = "ios") {
        // iOS 的 lwjgl-ios.jar 已内置 LWJGL 3.4.1 全量模块（含 org.lwjgl.sdl 512 类、
        // org.lwjgl.util.spvc 44 类、org.lwjgl.vulkan 3842 类），26.2/26.3+/26.4 通用。
        let jar = ios_lwjgl_root().join("lwjgl-ios.jar");
        jar.exists().then_some(jar)
    } else if quartz_core::sdl::needs_sdl(version_id) && sdl_runtime_ok {
        Some(quartz_core::sdl::merged_jar())
    } else if cfg!(target_os = "android") {
        let _ = lwjgl::upgrade_in_place();
        if lwjgl::is_installed() {
            Some(lwjgl::classes_jar())
        } else {
            None
        }
    } else {
        None
    };
    let account = auth::active_account()
        .map_err(|e| e.to_string())?
        .ok_or("尚未登录，请先在「账户」页添加账号")?;
    // v0.2.42 本地皮肤：账号配置了皮肤（离线/微软）→ 拉起本机皮肤服务，
    // 端口经 skin_server_url 传给 jvmops 注入 -javaagent（authlib-injector）。
    let skin_server_url =
        quartz_core::skin::ensure_server(&account).map_err(|e| format!("皮肤服务启动失败：{e}"))?;
    let mut plan = jvmops::build_launch_plan(&jvmops::PlanInputs {
        ctx: &ctx,
        version: &version,
        allowed_libs: &allowed,
        libraries_root: &paths::libraries_dir(),
        natives_root: &natives_root,
        assets_root: &paths::assets_dir(),
        versions_root: &paths::versions_dir(),
        client_jar_path: Some(jar_path),
        instance_dir: &instance_dir,
        account: &account,
        memory_mb: if is_auto_memory_enabled_inner() {
            match instance_memory {
                Some(mb) if mb != 1024 => mb,
                _ => get_memory_mb_inner(),
            }
        } else {
            instance_memory.unwrap_or_else(get_memory_mb_inner)
        },
        java_major: major,
        java_path: None,
        window: None,
        lwjgl_classes_jar: lwjgl_jar,
        quick_play_server: quick_play_server.map(String::from),
        skin_server_url,
    })
    .map_err(|e| format!("启动计划装配失败：{e}"))?;

    // iOS：Prisma/Amethyst 同源 LWJGL pack 的显式 native 属性。仅靠
    // java.library.path 不够：liblwjgl 的 OpenAL/OpenGL/SPIR-V 加载器读
    // 专属 Configuration 属性，且依赖 @rpath 解析。
    #[cfg(target_os = "ios")]
    {
        let nd = plan.natives_dir.display().to_string();
        plan.jvm_args.push(format!("-Djava.library.path={nd}"));
        // iOS JNA 引导库：MC 26.3 (JNA 5.17.0) 与 MC 26.4 (JNA 5.19.1-mojang) 若缺
        // 签名 iOS libjnidispatch.dylib，JNA 会从 jar 解包 macOS Mach-O → dlopen
        // incompatible platform (have 'macOS', need 'iOS') 必崩。
        // 直接指向 .app 只读 bundle 内已签名的 ios-lwjgl/jna/<6|7>/（JNA 只读不写
        // boot path；临时目录显式指到可写 {nd}/jna），并禁 jar 解包。
        let jna_abi = jvmops::jna_native_abi_from_classpath(&plan.classpath);
        let bundle_jna_dir = ios_bundle_glue_root().join("jna").join(jna_abi);
        if bundle_jna_dir.join("libjnidispatch.dylib").is_file() {
            plan.jvm_args
                .push(format!("-Djna.boot.library.path={}", bundle_jna_dir.display()));
            plan.jvm_args.push("-Djna.nounpack=true".into());
        } else {
            plan.jvm_args.push(format!("-Djna.boot.library.path={nd}"));
        }
        plan.jvm_args.push(format!("-Djna.tmpdir={nd}/jna"));
        // iOS 兼容 Agent：屏蔽 MC 26.3+ MacosUtil 对 AppKit / macOS libjcocoa.dylib 的调用，
        // 避免 JNA 就绪后在 Window.<init> -> MacosUtil.disableCloseWindowMenuItem 处二次崩溃。
        let compat_agent = ios_bundle_glue_root().join("quartz-ios-compat-agent.jar");
        if compat_agent.is_file() {
            plan.jvm_args
                .push(format!("-javaagent:{}", compat_agent.display()));
        }
        // Java 8 旧版 MC（如 1.5.2 LaunchWrapper/VanillaTweaker）会在 Minecraft.main 创建 AWT Frame，
        // iOS 无 AppKit WindowServer 默认触发 java.awt.HeadlessException；注入 Caciocavallo 虚拟 AWT
        // Toolkit（对齐 Prisma2 JavaLauncher.m），使旧版客户端正常初始化并由 LWJGL/GLFW 接管渲染。
        if plan.java_major <= 8 {
            // Forge 1.12.2 等旧版的 SplashProgress 会在独立线程 (Thread-2) 持有 EGL 上下文并
            // 在资源加载尾声切回 Client thread，iOS GL4ES (libgl4eszl2.dylib) 多线程上下文交接
            // 易触发 SIGSEGV；启动前自动禁用 splash.properties + 禁用 stencil（对齐 Pojav/Amethyst）。
            let cfg_dir = plan.working_dir.join("config");
            let splash_file = cfg_dir.join("splash.properties");
            if std::fs::create_dir_all(&cfg_dir).is_ok() {
                match std::fs::read_to_string(&splash_file) {
                    Ok(existing) => {
                        if existing.contains("enabled=true") {
                            let _ = std::fs::write(
                                &splash_file,
                                existing.replace("enabled=true", "enabled=false"),
                            );
                        } else if !existing.contains("enabled=") {
                            let _ = std::fs::write(
                                &splash_file,
                                format!("{existing}
enabled=false
"),
                            );
                        }
                    }
                    Err(_) => {
                        let _ = std::fs::write(&splash_file, "enabled=false
");
                    }
                }
            }
            plan.jvm_args.push("-Dforge.forceNoStencil=true".into());
            plan.jvm_args.push("-Dforge.splash.enabled=false".into());
            let cacio_dir = ios_bundle_glue_root().join("caciocavallo");
            let cacio_jars: Vec<String> = [
                "ResConfHack.jar",
                "cacio-shared-1.10-SNAPSHOT.jar",
                "cacio-androidnw-1.10-SNAPSHOT.jar",
            ]
            .iter()
            .map(|name| cacio_dir.join(name))
            .filter(|jar| jar.is_file())
            .map(|jar| jar.display().to_string())
            .collect();
            if !cacio_jars.is_empty() {
                // OpenJDK 8 在 -Djava.awt.headless=false 时会由 libawt.dylib 加载 <jre>/lib/libawt_xawt.dylib；
                // 将随包编译的 Caciocavallo libawt_xawt.dylib 复制到 JRE lib 目录，使 @loader_path 命中同目录的 libawt_headless.dylib。
                let cacio_xawt_src = cacio_dir.join("libawt_xawt.dylib");
                if cacio_xawt_src.is_file() {
                    let jre_lib_dir = runtime::install_dir(plan.java_major).join("lib");
                    if jre_lib_dir.is_dir() {
                        let jre_xawt_dst = jre_lib_dir.join("libawt_xawt.dylib");
                        let _ = std::fs::remove_file(&jre_xawt_dst);
                        if let Err(err) = std::fs::copy(&cacio_xawt_src, &jre_xawt_dst) {
                            eprintln!(
                                "[quartz-ios] copy libawt_xawt.dylib -> {} failed: {err}",
                                jre_xawt_dst.display()
                            );
                        }
                    }
                }
                if std::env::var_os("LD_LIBRARY_PATH").is_none() {
                    std::env::set_var("LD_LIBRARY_PATH", "");
                }
                plan.jvm_args
                    .push(format!("-Xbootclasspath/p:{}", cacio_jars.join(":")));
                plan.jvm_args.push("-Djava.awt.headless=false".into());
                plan.jvm_args
                    .push("-Dcacio.font.fontmanager=sun.awt.X11FontManager".into());
                plan.jvm_args
                    .push("-Dcacio.font.fontscaler=sun.font.FreetypeFontScaler".into());
                plan.jvm_args
                    .push("-Dcacio.managed.screensize=1280x720".into());
                plan.jvm_args
                    .push("-Dswing.defaultlaf=javax.swing.plaf.metal.MetalLookAndFeel".into());
                plan.jvm_args
                    .push("-Dawt.toolkit=net.java.openjdk.cacio.ctc.CTCToolkit".into());
                plan.jvm_args.push(
                    "-Djava.awt.graphicsenv=net.java.openjdk.cacio.ctc.CTCGraphicsEnvironment"
                        .into(),
                );
            }
        }
        let openal_lib = if plan.natives_dir.join("libopenal_impl.dylib").is_file() {
            "libopenal_impl.dylib"
        } else {
            "libopenal.dylib"
        };
        plan.jvm_args.push(format!("-Dorg.lwjgl.openal.libname={nd}/{openal_lib}"));
        let requested_ios_pack = renderers::active();
        let (ios_pack, compat_note) =
            renderers::resolve_effective_renderer(&requested_ios_pack, &version.id, true);
        if let Some(note) = compat_note {
            eprintln!("[quartz-ios] 渲染器版本自动适配：{note}");
        }
        std::env::set_var("POJAV_RENDERER", &ios_pack);
        for (k, v) in renderers::launch_env(&ios_pack) {
            std::env::set_var(k, v);
        }
        let ios_spec = renderers::spec_for_ios_renderer(&ios_pack).ok_or_else(|| {
            format!("未找到已选择的渲染器「{ios_pack}」，请前往「设置 → 渲染层」重新下载并选择。")
        })?;
        let ios_egl = ios_spec.egl_lib;
        let ios_gl = ios_spec.gl_lib;
        std::env::set_var("QUARTZ_IOS_GL_LIB", format!("{nd}/{ios_gl}"));
        plan.jvm_args.push(format!("-Dorg.lwjgl.egl.libname={nd}/{ios_egl}"));
        plan.jvm_args.push(format!("-Dorg.lwjgl.opengl.libname={nd}/{ios_gl}"));
        plan.jvm_args.push(format!("-Dorg.lwjgl.vulkan.libname={nd}/libMoltenVK.dylib"));
        if plan.natives_dir.join("libSDL3.dylib").is_file() {
            plan.jvm_args.push(format!("-Dorg.lwjgl.sdl.libname={nd}/libSDL3.dylib"));
        }
        let spvc_lib = if plan.natives_dir.join("libspirv-cross-c-shared.0.impl.dylib").is_file() {
            "libspirv-cross-c-shared.0.impl.dylib"
        } else if plan.natives_dir.join("libspirv-cross-c-shared.0.dylib").is_file() {
            "libspirv-cross-c-shared.0.dylib"
        } else {
            "libspirv-cross.dylib"
        };
        plan.jvm_args.push(format!("-Dorg.lwjgl.spvc.libname={nd}/{spvc_lib}"));
        // MC 26.4 RenderPearl PipelineValidator.validateSPIRV 调用 LWJGL SPV（SPIRV-Tools C API），
        // 而内置 libshaderc_impl.dylib 仅导出 shaderc_*；指向随包签名的 iOS SPIRV-Tools 桩库。
        let spv_stub = ios_bundle_glue_root().join("libquartz_spirv_tools_stub.dylib");
        if spv_stub.is_file() {
            let spv_path = spv_stub.display().to_string();
            plan.jvm_args
                .push(format!("-Dorg.lwjgl.shaderc.spirv_tools.libname={spv_path}"));
            plan.jvm_args.push(format!(
                "-Dorg.lwjgl.shaderc.spirv_tools_optimizer.libname={spv_path}"
            ));
        }
        if ios_pack == "ios-metallum" {
            let agent = plan.natives_dir.join("metallum_agent.jar");
            if agent.is_file() {
                plan.jvm_args.push(format!("-javaagent:{}", agent.display()));
            }
        }
        plan.jvm_args.push("-Dorg.lwjgl.system.allocator=system".into());
        // Prisma GLFW 叠层的 <clinit> 直接读这两个属性；Quartz 直接 JLI
        // 启动 Main（不经 PojavLauncher 包装），必须自己补，否则 GLFW 类
        // 初始化时 NPE（launch-1796963133：String.split on null）。
        plan.jvm_args.push("-Dglfw.windowSize=1280x720".into());
        plan.jvm_args.push("-DUIScreen.maximumFramesPerSecond=120".into());
        plan.jvm_args.push("-Dorg.lwjgl.glfw.checkThread0=false".into());
        if std::env::var("QUARTZ_LWJGL_DEBUG").as_deref() == Ok("1") {
            plan.jvm_args.push("-Dorg.lwjgl.util.Debug=true".into());
        }
        let detected_lwjgl_ver = version
            .libraries
            .iter()
            .find_map(|lib| {
                let mut parts = lib.name.split(':');
                let group = parts.next()?;
                let artifact = parts.next()?;
                let ver = parts.next()?;
                if group == "org.lwjgl" && artifact == "lwjgl" && !ver.is_empty() {
                    Some(ver.to_string())
                } else {
                    None
                }
            })
            .unwrap_or_else(|| {
                if quartz_core::sdl::needs_sdl(version_id) {
                    "3.4.3".to_string()
                } else {
                    "3.3.3".to_string()
                }
            });
        plan.jvm_args.push(format!("-Dorg.lwjgl.version.report={detected_lwjgl_ver}"));
        plan.jvm_args.push("-Dpojav.lwjgl.version=341".into());
    }
    // 尊重用户所选渲染器与游戏内 options.txt 设置，不再强制改写 preferredGraphicsBackend:"vulkan"。
    Ok((version, plan, major))
}

/// Android 12+ tagged-pointer 兼容层 shim 落盘（源码：scripts/tagfix/quartz_tagfix.c）。
///
/// Android 12（API 31）起 AArch64 堆指针最高字节被系统保留，OpenJDK top-byte
/// 用途与之冲突 -> scudo CHECK 失败 abort（SIGABRT，退出码 134，典型崩在 GC
/// 工作线程）。修复 = java 进程早期 mallopt(M_BIONIC_SET_HEAP_TAGGING_LEVEL,
/// NONE)（Termux openjdk-17 PR#10347 同款方案）；shim 以 include_bytes 编入
/// 壳层，启动前写到 JVM pack 私有目录，经 LD_PRELOAD 注入 java 进程。
#[cfg(target_os = "android")]
fn ensure_tagfix_lib() -> Option<PathBuf> {
    const SHIM: &[u8] = include_bytes!("../tagfix/libqztagfix.so");
    let dst = paths::runtime_dir().join("libqztagfix.so");
    // v0.2.27：新鲜度判定从「比长度」改为「比内容」（write_if_changed，
    // 事故实锤见其文档：v0.2.26 等长单字节修复因 size 判定漏刷未生效）。
    match game_bridge::write_if_changed(&dst, SHIM) {
        Ok(refreshed) => {
            if refreshed {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&dst, std::fs::Permissions::from_mode(0o644));
            }
            Some(dst)
        }
        Err(_) => None,
    }
}

/// 拉起 JVM 子进程并托管日志/退出（`launch://log` / `launch://exit` 事件）。
/// v0.1.7 起 Android 走 game_bridge::launch_via_game_process（:game 独立进程）；
/// v0.2.46 起 iOS 走 ios_bridge::launch_in_process（同进程 JLI_Launch），
/// 本函数仅供桌面 target（macOS ARM / Windows ARM / Linux）。
#[cfg_attr(any(target_os = "android", target_os = "ios"), allow(dead_code))]
fn spawn_game(
    version_id: String,
    plan: jvmops::LaunchPlan,
    major: u32,
    game_pid: Arc<Mutex<Option<u32>>>,
    app: AppHandle,
) -> Result<(), String> {
    use std::io::BufRead;
    use std::io::Write;
    use std::process::{Command, Stdio};

    let java = runtime::java_bin(major);
    let jre_home = runtime::install_dir(major);
    let game_dir = paths::minecraft_dir();

    // ---- 持久化启动日志（完整证据链）----
    // stdout/stderr/quartz 行 + 完整命令行/环境 全部落盘 <game_root>/logs/launch-*.log。
    // 原生崩溃（SIGABRT 等）的 JVM 报告只写 hs_err 文件 / logcat，不会进 stderr ——
    // 因此异常退出时自动摘录 hs_err 到本日志，下次运行即可拿到全部诊断信息。
    let logs_dir = paths::game_root().join("logs");
    let _ = std::fs::create_dir_all(&logs_dir);
    let log_path = logs_dir.join(format!(
        "launch-{}.log",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    ));
    let log_file: Arc<Mutex<Option<std::fs::File>>> =
        Arc::new(Mutex::new(std::fs::File::create(&log_path).ok()));

    // 控制台 + 文件双写。
    let qlog = {
        let app = app.clone();
        let log_file = log_file.clone();
        move |source: &str, line: &str| {
            let _ = app.emit(
                "launch://log",
                &LaunchLog {
                    source: source.into(),
                    line: line.into(),
                },
            );
            if let Ok(mut guard) = log_file.lock() {
                if let Some(f) = guard.as_mut() {
                    let _ = writeln!(f, "[{source}] {line}");
                    let _ = f.flush();
                }
            }
        }
    };

    // ---- JVM 动态库搜索路径（必须先于 smoke test 计算，两处共用） ----
    // bionic linker 不认 RUNPATH，bin/java 找 libjli.so 完全依赖 LD_LIBRARY_PATH。
    // 顺序（先者优先）：渲染层目录 -> LWJGL 安卓 natives -> 游戏 natives ->
    // JRE lib / lib/jli / lib/server / lib/client。
    let mut ld_parts: Vec<String> = Vec::new();
    #[cfg(target_os = "android")]
    let active_renderer = {
        let id = renderers::active();
        let spec = renderers::spec_for(&id);
        if renderers::is_installed(&id) {
            ld_parts.push(renderers::install_dir(&id).to_string_lossy().into_owned());
        }
        if lwjgl::is_installed() {
            ld_parts.push(lwjgl::natives_dir().to_string_lossy().into_owned());
        }
        qlog(
            "quartz",
            &format!(
                "[quartz] 渲染层：{}（{}）｜ LWJGL 安卓包：{}",
                spec.map(|s| s.name).unwrap_or("未知"),
                id,
                if lwjgl::is_installed() {
                    "已就绪"
                } else {
                    "未安装"
                },
            ),
        );
        id
    };
    #[cfg(not(target_os = "android"))]
    let active_renderer = String::new();
    ld_parts.push(jre_home.join("lib").display().to_string());
    ld_parts.push(jre_home.join("lib/jli").display().to_string());
    ld_parts.push(jre_home.join("lib/server").display().to_string());
    ld_parts.push(jre_home.join("lib/client").display().to_string());
    ld_parts.push(plan.natives_dir.display().to_string());
    let ld_library_path = ld_parts.join(":");

    // Android 无 /tmp：JVM 的 hsperfdata / 临时文件目录必须显式指向内部可写目录
    //（tmpdir 初始化失败是 Pojav 系 JRE 早期 abort 的常见诱因）。
    #[cfg(target_os = "android")]
    let tmp_dir = {
        let d = paths::runtime_dir().join("tmp");
        let _ = std::fs::create_dir_all(&d);
        d
    };
    #[cfg(not(target_os = "android"))]
    let tmp_dir = std::env::temp_dir();

    // ---- Android JVM 参数包：java.library.path 私有目录优先 + 渲染层接线 ----
    // FUSE（/storage/emulated/0）挂载为 noexec，System.loadLibrary/dlopen 无法从
    // 公共目录装载 native：顺序必须是 LWJGL natives（含 pojavexec/jnidispatch）->
    // 渲染层 -> 游戏 natives（FUSE，仅兜底）。附加在 plan 参数之后（同名 -D 后者生效）。
    #[cfg(target_os = "android")]
    let (jlp, android_jvm_extra) = {
        let jlp = format!(
            "{}:{}:{}",
            lwjgl::natives_dir().display(),
            renderers::install_dir(&active_renderer).display(),
            plan.natives_dir.display(),
        );
        let gl_lib = renderers::spec_for(&active_renderer)
            .map(|s| s.gl_lib)
            .unwrap_or("libgl4es_114.so");
        let extra = vec![
            format!("-Djava.library.path={jlp}"),
            // liblwjgl_opengl 按该属性 dlopen 渲染器 GL 库；PojavRendererInit 也据它识别渲染层
            format!("-Dorg.lwjgl.opengl.libname={gl_lib}"),
            // tmpdir 显式内部化 + 关闭 hsperfdata（部分安卓构建在 /tmp 缺失时初始化 abort）
            format!("-Djava.io.tmpdir={}", tmp_dir.display()),
            "-XX:-UsePerfData".to_string(),
            // JVM 崩溃报告定向到日志目录（默认写 CWD，FUSE 上难定位）
            format!("-XX:ErrorFile={}", logs_dir.join("hs_err_%p.log").display()),
            // 早期初始化诊断：abort 若发生在 JVM 初始化阶段，stderr 会留下最后一步
            "-Xlog:init=info:stderr".to_string(),
        ];
        (jlp, extra)
    };
    #[cfg_attr(not(target_os = "android"), allow(unused_variables))]
    #[cfg(not(target_os = "android"))]
    let (jlp, android_jvm_extra): (String, Vec<String>) = (String::new(), Vec::new());

    // ---- Android 12+ tagged-pointer 兼容层（JRE GC 线程 SIGABRT 修复）----
    // 落盘 shim 并以 LD_PRELOAD 注入（smoke test / 二分自检 / 真实启动共用）。
    #[cfg(target_os = "android")]
    let tagfix_lib = ensure_tagfix_lib();
    #[cfg(target_os = "android")]
    {
        match tagfix_lib.as_ref() {
            Some(p) => qlog(
                "quartz",
                &format!(
                    "[quartz] tagged-pointer 兼容层：{}（LD_PRELOAD 注入）",
                    p.display()
                ),
            ),
            None => qlog(
                "quartz",
                "[quartz] tagged-pointer 兼容层落盘失败（跳过注入）",
            ),
        }
    }

    // ---- 头部：完整命令行 + 环境（诊断核心：一眼看出坏参数/坏路径） ----
    if let Ok(mut guard) = log_file.lock() {
        if let Some(f) = guard.as_mut() {
            let _ = writeln!(f, "==== Quartz launch {version_id} (java {major}) ====");
            let _ = writeln!(f, "java: {}", java.display());
            let _ = writeln!(f, "cwd: {}", plan.working_dir.display());
            let _ = writeln!(f, "JAVA_HOME: {}", jre_home.display());
            let _ = writeln!(f, "LD_LIBRARY_PATH: {ld_library_path}");
            let _ = writeln!(f, "TMPDIR: {}", tmp_dir.display());
            #[cfg(target_os = "android")]
            {
                let _ = writeln!(f, "java.library.path: {jlp}");
                let gl_lib = renderers::spec_for(&active_renderer)
                    .map(|s| s.gl_lib)
                    .unwrap_or("libgl4es_114.so");
                let _ = writeln!(f, "org.lwjgl.opengl.libname: {gl_lib}");
                let _ = writeln!(
                    f,
                    "LD_PRELOAD: {}",
                    tagfix_lib
                        .as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_else(|| "未启用".to_string())
                );
            }
            let _ = writeln!(f, "---- jvm args ({} 个) ----", plan.jvm_args.len());
            for a in &plan.jvm_args {
                let _ = writeln!(f, "  {a}");
            }
            let _ = writeln!(f, "---- classpath ({} jars) ----", plan.classpath.len());
            for c in &plan.classpath {
                let _ = writeln!(f, "  {}", c.display());
            }
            let _ = writeln!(f, "main_class: {}", plan.main_class);
            let _ = writeln!(f, "---- game args ({} 个) ----", plan.game_args.len());
            for a in &plan.game_args {
                let _ = writeln!(f, "  {a}");
            }
            let _ = writeln!(f, "========================================");
            let _ = f.flush();
        }
    }

    // ---- smoke test：JRE 可执行性（与真实启动同 LD_LIBRARY_PATH/JAVA_HOME）----
    // Pojav android-openjdk 的 bin/java 无 RUNPATH，裸跑必报 CANNOT LINK。
    // 自检失败直接终止启动并回显全部输出（可诊断，不静默）。
    qlog(
        "quartz",
        &format!("[quartz] JRE {major}：{}", jre_home.display()),
    );
    let mut smoke = Command::new(&java);
    smoke
        .arg("-version")
        .env("JAVA_HOME", &jre_home)
        .env("LD_LIBRARY_PATH", &ld_library_path);
    #[cfg(target_os = "android")]
    {
        if let Some(p) = &tagfix_lib {
            smoke.env("LD_PRELOAD", p);
        }
    }
    match smoke.output() {
        Ok(out) if out.status.success() => {
            let text = String::from_utf8_lossy(&out.stderr);
            for line in text.lines().filter(|l| !l.trim().is_empty()).take(2) {
                qlog("quartz", &format!("[quartz] {line}"));
            }
        }
        Ok(out) => {
            // 自检退出码非 0：把完整输出带回给 UI（linker 报错 / JVM 初始化错误都在这里）
            let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
            text.push_str(&String::from_utf8_lossy(&out.stderr));
            let tail: String = text
                .lines()
                .filter(|l| !l.trim().is_empty())
                .collect::<Vec<_>>()
                .join(" | ");
            qlog("quartz", &format!("[quartz] JVM 自检失败：{tail}"));
            return Err(format!(
                "JVM 自检失败（退出码 {}，LD_LIBRARY_PATH={}）：{}",
                out.status.code().unwrap_or(-1),
                ld_library_path,
                if tail.is_empty() {
                    "无输出（进程可能被信号杀死）"
                } else {
                    &tail
                }
            ));
        }
        Err(e) => {
            return Err(format!(
                "无法执行 JVM（{e}）。JVM pack 需位于可执行目录：{}",
                jre_home.display()
            ))
        }
    }

    // ---- 二分自检：完整 JVM 参数 + 相同环境/cwd，仅无 classpath 与主类 ----
    // 通过 => 崩溃（若有）必然在游戏类加载或原生库装载层，stderr 会留下痕迹；
    // 失败 => JVM 参数/环境层问题，当场带回证据报错，避免游戏进程静默 134 退出。
    #[cfg(target_os = "android")]
    {
        let mut probe = Command::new(&java);
        probe
            .args(&android_jvm_extra)
            .arg("-version")
            .env("JAVA_HOME", &jre_home)
            .env("LD_LIBRARY_PATH", &ld_library_path)
            .env("TMPDIR", &tmp_dir)
            .env("HOME", &game_dir)
            .current_dir(&plan.working_dir);
        for (k, v) in renderers::launch_env(&active_renderer) {
            probe.env(k, v);
        }
        if let Some(p) = &tagfix_lib {
            probe.env("LD_PRELOAD", p);
        }
        match probe.output() {
            Ok(out) if out.status.success() => {
                qlog("quartz", "[quartz] JVM 二分自检（完整参数）：通过");
            }
            Ok(out) => {
                let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
                text.push_str(&String::from_utf8_lossy(&out.stderr));
                let tail: String = text
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                    .take(12)
                    .collect::<Vec<_>>()
                    .join(" | ");
                let code = out.status.code().unwrap_or(-1);
                qlog(
                    "quartz",
                    &format!("[quartz] JVM 二分自检失败（退出码 {code}）：{tail}"),
                );
                if tail.is_empty() {
                    dump_crash_evidence(None, &qlog, &log_file);
                }
                return Err(format!(
                    "JVM 二分自检失败（退出码 {code}）：完整 JVM 参数即触发崩溃，详情见启动日志"
                ));
            }
            Err(e) => {
                return Err(format!("JVM 二分自检无法执行：{e}"));
            }
        }
    }

    // ---- 组装命令：jvm_args + main_class + game_args ----
    let mut cmd = Command::new(&java);
    cmd.args(&plan.jvm_args);
    #[cfg(target_os = "android")]
    {
        // 安卓 JVM 参数包在上方计算（二分自检与真实启动共用），此处直接复用。
        for a in &android_jvm_extra {
            cmd.arg(a);
        }
        for (k, v) in renderers::launch_env(&active_renderer) {
            cmd.env(k, v);
        }
        cmd.env("TMPDIR", &tmp_dir);
    }
    cmd.arg(&plan.main_class)
        .args(&plan.game_args)
        .current_dir(&plan.working_dir)
        .env("HOME", &game_dir)
        .env("JAVA_HOME", &jre_home)
        .env("LD_LIBRARY_PATH", &ld_library_path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(target_os = "android")]
    {
        if let Some(p) = &tagfix_lib {
            cmd.env("LD_PRELOAD", p);
        }
    }

    // 进入游戏自动切横屏（游戏退出时在退出看护线程切回竖屏）。
    // 放在全部前置就绪之后：JVM/渲染层/LWJGL 任一失败都不切方向，用户仍处竖屏 UI。
    #[cfg(target_os = "android")]
    android_set_orientation(true);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            #[cfg(target_os = "android")]
            android_set_orientation(false);
            return Err(format!("游戏进程启动失败：{e}"));
        }
    };
    let pid = child.id();
    if let Ok(mut slot) = game_pid.lock() {
        *slot = Some(pid);
    }
    qlog(
        "quartz",
        &format!(
            "[quartz] 游戏进程已启动 (pid {pid})，工作目录：{}",
            plan.working_dir.display()
        ),
    );

    // ---- 日志泵：stdout / stderr -> launch://log + 启动日志文件 ----
    if let Some(stdout) = child.stdout.take() {
        let qlog2 = qlog.clone();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stdout)
                .lines()
                .map_while(Result::ok)
            {
                qlog2("stdout", &line);
            }
        });
    }
    if let Some(stderr) = child.stderr.take() {
        let qlog2 = qlog.clone();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stderr)
                .lines()
                .map_while(Result::ok)
            {
                qlog2("stderr", &line);
            }
        });
    }

    // ---- 退出看护：wait -> launch://exit -> hs_err 摘录 -> 清理 pid 槽位 ----
    // 退出码语义：正常退出 = code；信号死亡 = 128+信号号（137=SIGKILL，134=SIGABRT）。
    let game_pid_exit = game_pid;
    std::thread::spawn(move || {
        let code = child.wait().map(|st| exit_status_code(&st)).unwrap_or(-1);
        // 游戏已退出：立即切回竖屏（启动器 UI 恢复竖屏布局）。
        #[cfg(target_os = "android")]
        android_set_orientation(false);
        if let Ok(mut slot) = game_pid_exit.lock() {
            // stop_game 已 take 时这里已是 None，避免覆盖后续新进程
            if slot.is_some() {
                *slot = None;
            }
        }
        qlog("quartz", &format!("[quartz] 游戏进程退出，代码 {code}"));
        if code == 137 {
            qlog("quartz", "[quartz] 退出码 137 = SIGKILL：常见于系统低内存回收（尝试调小内存）或 Android 12+ 幽灵进程限制");
        } else if code == 134 {
            qlog("quartz", "[quartz] 退出码 134 = SIGABRT：原生层崩溃，详细信息在 JVM 崩溃报告（hs_err）与 logcat，不进 stderr");
        }
        // 异常退出：先摘 logcat 崩溃证据（SIGABRT 不进 stderr/hs_err），再摘 hs_err。
        if code != 0 {
            #[cfg(target_os = "android")]
            dump_crash_evidence(Some(pid), &qlog, &log_file);
            let mut hs_errs: Vec<(PathBuf, std::time::SystemTime)> = Vec::new();
            for dir in [&logs_dir, &plan.working_dir, &game_dir, &jre_home] {
                if let Ok(rd) = std::fs::read_dir(dir) {
                    for e in rd.flatten() {
                        let name = e.file_name().to_string_lossy().into_owned();
                        if name.starts_with("hs_err_pid") && name.ends_with(".log") {
                            let mtime = e
                                .metadata()
                                .and_then(|m| m.modified())
                                .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                            hs_errs.push((e.path(), mtime));
                        }
                    }
                }
            }
            if let Some((hp, _)) = hs_errs.into_iter().max_by_key(|(_, t)| *t) {
                qlog(
                    "quartz",
                    &format!("[quartz] 发现 JVM 崩溃报告：{}", hp.display()),
                );
                if let Ok(text) = std::fs::read_to_string(&hp) {
                    let excerpt: Vec<&str> = text.lines().take(60).collect();
                    if let Some(first) = excerpt.first() {
                        qlog("stderr", &format!("hs_err: {first}"));
                    }
                    if let Ok(mut guard) = log_file.lock() {
                        if let Some(f) = guard.as_mut() {
                            let _ = writeln!(f, "==== hs_err 摘录（前 60 行）====");
                            for l in &excerpt {
                                let _ = writeln!(f, "{l}");
                            }
                            let _ = f.flush();
                        }
                    }
                }
            }
            qlog(
                "quartz",
                &format!("[quartz] 完整启动日志：{}", log_path.display()),
            );
        }
        let _ = app.emit(
            "launch://exit",
            &LaunchExit {
                code,
                version: version_id,
                log_file: Some(log_path.to_string_lossy().into_owned()),
                log_tail: None,
                analysis_headline: None,
                analysis_severity: None,
                analysis_id: None,
            },
        );
    });
    Ok(())
}

/// ExitStatus -> 退出码：正常退出取 code()；信号死亡取 128+signal。
#[cfg_attr(target_os = "android", allow(dead_code))]
fn exit_status_code(st: &std::process::ExitStatus) -> i32 {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        st.code()
            .or_else(|| st.signal().map(|sig| 128 + sig))
            .unwrap_or(-1)
    }
    #[cfg(not(unix))]
    {
        st.code().unwrap_or(-1)
    }
}

/// 原生层崩溃（SIGABRT 等）的证据摘录。
///
/// bionic 的 abort 不写 stderr、JVM 不写 hs_err，唯一记录在 logd：
/// crash 缓冲（Fatal signal / Abort message）与 main 缓冲（同 uid 可读）。
/// 另附运行时组件清单，验证 pack 落位与 so 齐全。
/// （v0.1.5 起仅桌面子进程路径使用；Android 进程内模式崩溃即进程死亡，
/// 证据由启动日志 + QuartzApp 崩溃落盘承接。）
#[cfg_attr(target_os = "android", allow(dead_code))]
#[cfg(target_os = "android")]
fn dump_crash_evidence(
    pid: Option<u32>,
    qlog: &impl Fn(&str, &str),
    log_file: &Arc<Mutex<Option<std::fs::File>>>,
) {
    use std::io::Write;
    let write_log = |text: &str| {
        if let Ok(mut guard) = log_file.lock() {
            if let Some(f) = guard.as_mut() {
                let _ = writeln!(f, "{text}");
                let _ = f.flush();
            }
        }
    };
    // ---- logcat：crash 缓冲优先，main 缓冲兜底（各限 30 行防刷屏） ----
    for buf in ["crash", "main"] {
        let out = std::process::Command::new("logcat")
            .args(["-d", "-b", buf, "-t", "300"])
            .output();
        match out {
            Ok(out) => {
                let text = String::from_utf8_lossy(&out.stdout);
                let mut kept = 0usize;
                for line in text.lines().rev() {
                    if kept >= 30 {
                        break;
                    }
                    let hit = match pid {
                        // threadtime 格式：date time PID TID level tag: msg
                        Some(p) => line
                            .split_whitespace()
                            .nth(2)
                            .is_some_and(|f| f == p.to_string()),
                        None => {
                            line.contains("Fatal signal")
                                || line.contains("Abort message")
                                || line.contains("SIGABRT")
                                || line.contains("SIGSEGV")
                                || line.contains("SIGBUS")
                                || line.contains("CheckJNI")
                        }
                    };
                    if hit {
                        qlog("logcat", line);
                        write_log(&format!("[logcat-{buf}] {line}"));
                        kept += 1;
                    }
                }
                if kept == 0 {
                    qlog(
                        "quartz",
                        &format!("[quartz] logcat {buf} 缓冲无匹配记录（可能已被滚动或无权限）"),
                    );
                }
            }
            Err(e) => {
                qlog("quartz", &format!("[quartz] logcat 不可用（{e}）"));
            }
        }
    }
    // ---- 组件清单：确认运行时 pack 实际落位 ----
    let dirs: [(&str, PathBuf); 4] = [
        ("lwjgl3/natives", lwjgl::natives_dir()),
        (
            "renderers/active",
            renderers::install_dir(&renderers::active()),
        ),
        (
            "jre lib/server",
            runtime::install_dir(17).join("lib/server"),
        ),
        ("game natives", paths::minecraft_dir().join("natives")),
    ];
    for (label, dir) in dirs {
        let mut names: Vec<String> = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten().take(40) {
                let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                names.push(format!("{}({})", e.file_name().to_string_lossy(), size));
            }
        }
        let line = if names.is_empty() {
            format!("[quartz] 组件清单 {label}：空或不可读（{}）", dir.display())
        } else {
            format!("[quartz] 组件清单 {label}：{}", names.join(", "))
        };
        qlog("quartz", &line);
        write_log(&line);
    }
}

/// Android 启动前置：LWJGL 安卓 pack 缺失时阻塞在线下载（进度写启动控制台）。
/// v0.2.56：async 化（block_on 嵌套 async 命令 = 启动卡死根因，见
/// ensure_assets_ready 文档）。
#[cfg(target_os = "android")]
async fn ensure_lwjgl_pack(app: &AppHandle) -> Result<(), String> {
    if lwjgl::is_installed() {
        return Ok(());
    }
    let _ = app.emit(
        "launch://log",
        &LaunchLog {
            source: "quartz".into(),
            line: "[quartz] 首次启动：在线获取 LWJGL 安卓包…".into(),
        },
    );
    let (tx, mut rx) = tokio::sync::mpsc::channel::<DownloadProgress>(64);
    let app2 = app.clone();
    let forwarder = tauri::async_runtime::spawn(async move {
        while let Some(ev) = rx.recv().await {
            // v0.2.43：结构化阶段事件同步发。
            if ev.stage == "error" {
                emit_launch_phase(
                    &app2,
                    "error",
                    "LWJGL 下载失败",
                    100.0,
                    &ev.error.clone().unwrap_or_default(),
                );
            } else {
                emit_launch_phase(&app2, "lwjgl", "获取 LWJGL 安卓包", ev.percent, "");
            }
            let line = if ev.stage == "error" {
                format!("[quartz] LWJGL 下载错误：{}", ev.error.unwrap_or_default())
            } else {
                format!("[quartz] LWJGL 下载 {}%", ev.percent as u32)
            };
            let _ = app2.emit(
                "launch://log",
                &LaunchLog {
                    source: "quartz".into(),
                    line,
                },
            );
        }
    });
    let client = meta::http_client();
    lwjgl::download_and_install(&client, tx)
        .await
        .map_err(|e| format!("LWJGL 安卓包下载失败：{e}"))?;
    let _ = forwarder.await;
    Ok(())
}

/// 启动前置渲染器校验：严格尊重用户选择，绝不自动下载或默认预设渲染器。
/// 若尚未选择或尚未下载，直接返回明确提示，引导用户前往「设置 → 渲染层」下载并选择。
#[cfg(target_os = "android")]
async fn ensure_renderer(_app: &AppHandle) -> Result<(), String> {
    let active = renderers::active();
    if active.is_empty() {
        return Err("尚未选择渲染器。请先前往「设置 → 资源」下载渲染器，再到「设置 → 渲染器」中选择后再启动游戏。".into());
    }
    if !renderers::is_installed(&active) {
        return Err(format!(
            "渲染器「{active}」尚未下载。请先前往「设置 → 资源」下载该渲染器后再启动游戏。"
        ));
    }
    Ok(())
}

/// iOS 启动前置：校验用户已下载并选择渲染器，然后按需在线下载外部游戏核心运行库
/// （LWJGL3 / SDL3 / OpenAL / FreeType / Shaderc / SPIRV-Cross）。
#[cfg(target_os = "ios")]
async fn ensure_ios_runtime_and_renderer(app: &AppHandle) -> Result<(), String> {
    let active = renderers::active();
    if active.is_empty() {
        return Err("尚未选择渲染器。请先前往「设置 → 资源」下载渲染器，再到「设置 → 渲染器」中选择后再启动游戏。".into());
    }
    if !renderers::ios_renderer_available(&active) {
        return Err(format!(
            "渲染器「{active}」尚未下载。请先前往「设置 → 资源」下载该渲染器后再启动游戏。"
        ));
    }
    if lwjgl::is_ios_core_installed() {
        return Ok(());
    }
    let _ = app.emit(
        "launch://log",
        &LaunchLog {
            source: "quartz".into(),
            line: "[quartz] 首次启动：正在从发行版下载 iOS 游戏核心运行库（LWJGL / SDL3 / OpenAL）…".into(),
        },
    );
    let (tx, mut rx) = tokio::sync::mpsc::channel::<DownloadProgress>(64);
    let app2 = app.clone();
    let forwarder = tauri::async_runtime::spawn(async move {
        while let Some(ev) = rx.recv().await {
            if ev.stage == "error" {
                emit_launch_phase(
                    &app2,
                    "error",
                    "iOS 运行库下载失败",
                    100.0,
                    &ev.error.clone().unwrap_or_default(),
                );
            } else {
                emit_launch_phase(&app2, "lwjgl", "下载游戏核心运行库", ev.percent, "");
            }
            let _ = app2.emit("lwjgl://progress", &ev);
        }
    });
    let client = meta::http_client();
    lwjgl::download_and_install_ios_core(&client, tx)
        .await
        .map_err(|e| format!("iOS 游戏核心运行库下载失败：{e}"))?;
    let _ = forwarder.await;
    Ok(())
}

/// v0.2.17：zink 启动前确保 Turnip 驱动包就绪（骁龙免 root Vulkan）。
/// 仅在 ①当前渲染层为 zink ②主机有 KGSL 节点（/dev/kgsl-3d0，免 root
/// Adreno 的现实接口）时下载；Mali 等设备直接跳过，行为与 v0.2.16 一致。
/// 下载失败不阻塞启动（探针仍会尝试厂商 ICD/loader，全败则干净回退）。
/// v0.2.56：async 化（同 ensure_lwjgl_pack）。
#[cfg(target_os = "android")]
async fn ensure_turnip_pack(app: &AppHandle) {
    if renderers::active() != "zink" || !renderers::turnip_host_gate() {
        return;
    }
    if renderers::is_installed(renderers::TURNIP_PACK_ID) {
        return;
    }
    let log = |line: String| {
        let _ = app.emit(
            "launch://log",
            &LaunchLog {
                source: "quartz".into(),
                line,
            },
        );
    };
    log(
        "[quartz] zink：在线获取 Turnip 开源驱动（Mesa KGSL，骁龙免 root Vulkan，约 3.5MB）……"
            .into(),
    );
    let (tx, mut rx) = tokio::sync::mpsc::channel::<DownloadProgress>(64);
    let app2 = app.clone();
    let forwarder = tauri::async_runtime::spawn(async move {
        while let Some(ev) = rx.recv().await {
            let line = if ev.stage == "error" {
                format!(
                    "[quartz] Turnip 驱动下载错误：{}",
                    ev.error.unwrap_or_default()
                )
            } else {
                format!("[quartz] Turnip 驱动下载 {}%", ev.percent as u32)
            };
            let _ = app2.emit(
                "launch://log",
                &LaunchLog {
                    source: "quartz".into(),
                    line,
                },
            );
        }
    });
    let client = meta::http_client();
    let r = renderers::download_and_install(&client, renderers::TURNIP_PACK_ID, tx).await;
    let _ = forwarder.await;
    match r {
        Ok(_) => log("[quartz] Turnip 驱动就绪（本次启动即可被 zink 探测）".into()),
        Err(e) => log(format!(
            "[quartz] Turnip 驱动获取失败：{e}（zink 将仅尝试厂商驱动；若都不可用会自动回退 MobileGlues）"
        )),
    }
}

/// 真实启动：版本 JSON -> LaunchPlan -> 游戏运行（M0 已接入）。
/// Android：进程内 JVM + 显示桥（SurfaceView + EGL，v0.1.5 游戏显示接入）；
/// 桌面：JVM 子进程。JVM pack 缺失时返回 `RUNTIME_MISSING:<major>`，UI 自动触发下载。
/// instance_id 有值时启动到实例隔离目录（FCL 版本隔离语义）。
#[tauri::command]
async fn launch_game(
    version_id: String,
    instance_id: Option<String>,
    quick_play_server: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let running = {
        #[cfg(target_os = "android")]
        {
            crate::game_bridge::game_running()
        }
        #[cfg(not(target_os = "android"))]
        {
            state
                .game_pid
                .lock()
                .map_err(|_| "内部状态锁异常")?
                .is_some()
        }
    };
    if running {
        launcher_log("Java 版启动被拒：已有游戏进程在运行");
        return Err("已有游戏进程在运行，请先停止后再启动".to_string());
    }
    let requested_version_id = version_id;
    let version_id = resolve_instance_version(&requested_version_id, instance_id.as_deref());
    if version_id != requested_version_id {
        launcher_log(&format!(
            "实例自动解析加载器版本：{requested_version_id} -> {version_id}（instance={instance_id:?}）"
        ));
    }
    quartz_core::crash::mark_session_start("java", &version_id);
    // v0.2.77：启动请求落盘 —— 此前 Java 链只有 launch-*.log（:game 进程
    // stdout 重定向，spawn 成功才存在），「点了启动但没走到 spawn」的失败
    // （预检 / 下载 / 门控 / 快速启动版本不支持）在日志页无据可查。
    launcher_log(&format!(
        "Java 版启动请求：v{version_id}（instance={instance_id:?}，quickPlay={quick_play_server:?}）"
    ));
    // v0.2.43：启动阶段事件链（launch://progress）——用户在主页可见当前阶段。
    emit_launch_phase(&app, "plan", "准备启动", 5.0, &version_id);
    // v0.2.38：服务器快速启动版本门控 —— --quickPlayServer 为 1.20+（旧式
    // 版本号）与 26.x（新版式）语法，更老版本直接报错（否则静默不带参启动，
    // 用户以为已连接）。
    if let Some(qs) = quick_play_server
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let qp_ver = meta::resolve_version_chain(&version_id)
            .map(|r| r.base_id)
            .unwrap_or_else(|_| version_id.clone());
        if !supports_quick_play(&qp_ver) {
            return Err(format!(
                "版本 {version_id} 不支持服务器快速启动（需 1.20+ / 26.x）：{qs}"
            ));
        }
    }
    // v0.2.45：MC 26.3+ SDL3 全量适配（LWJGL 3.4.1 运行时 + libSDL3 + 官方
    // org.libsdl.app Java 层 + GameSdlActivity 透明窗口）—— v0.2.44 的拦截
    // 改为运行时保障：ensure 幂等下载校验（runtime-assets/lwjgl34-sdl-aarch64.zip），
    // 成功则 build_plan_for 自动切 merged jar（classpath 携带 org.lwjgl.sdl），
    // spec.sdl=true 驱动 :game 侧 SDL 窗口管线；失败保留可执行指引。
    // iOS（M-i0）：SDL pack（lwjgl34-sdl-aarch64.zip）是 Android bionic 产物，
    // 下载到 iOS 也无法 dlopen —— 26.3+ 在 iOS 上先给明确门控说明（M-i2 接
    // Prisma sdl3_hook.m 同款通路后再解除，见 docs/IOS-ADAPTATION-PLAN.md §5）。
    let mut sdl_available = false;
    #[cfg(target_os = "ios")]
    if quartz_core::sdl::needs_sdl(&version_id) {
        sdl_available = true;
        let _ = app.emit(
            "launch://log",
            &LaunchLog {
                source: "quartz".into(),
                line: "[quartz] iOS SDL3 + SPVC 运行时就绪（LWJGL 3.4.1 + libSDL3.dylib + spirv-cross，适配 MC 26.3+/26.4）".into(),
            },
        );
    }
    #[cfg(not(target_os = "ios"))]
    if quartz_core::sdl::needs_sdl(&version_id) {
        emit_launch_phase(&app, "sdl", "检查 SDL3 运行时（MC 26.3+）", 20.0, "");
        match quartz_core::sdl::ensure_installed().await {
            Ok(()) => {
                sdl_available = true;
                let _ = app.emit(
                    "launch://log",
                    &LaunchLog {
                        source: "quartz".into(),
                        line:
                            "[quartz] SDL3 运行时就绪（LWJGL 3.4.1 + libSDL3，26.3 起 GLFW→SDL3）"
                                .into(),
                    },
                );
            }
            Err(e) => {
                return Err(format!(
                    "MC {version_id} 需要 SDL3 运行时，但获取失败：{e}\n可稍后重试，或改用 26.2 及以下版本。"
                ));
            }
        }
    }
    // v0.2.38：外置登录账号启动前自动补装 authlib-injector agent —— 此前
    // 只依赖用户手动点「下载 agent」，漏点则 -javaagent 指向不存在的 jar，
    // JVM 直接起不来（用户视角 =「外置登录用不了」）。
    if let Ok(Some(acc)) = auth::active_account() {
        // v0.2.42：本地皮肤账号同样需要 authlib-injector（-javaagent 指向本机
        // 皮肤服务），与外置登录共用补装逻辑。
        let needs_agent = matches!(acc.kind, auth::AccountKind::Authlib) || acc.skin.is_some();
        if needs_agent && !auth::authlib::injector_jar().exists() {
            let _ = app.emit(
                "launch://log",
                &LaunchLog {
                    source: "quartz".into(),
                    line: "[quartz] 外置登录账号：authlib-injector agent 未就绪，自动下载…".into(),
                },
            );
            let client = meta::http_client();
            let ver = auth::authlib::download_injector(&client)
                .await
                .map_err(|e| {
                    format!(
                        "authlib-injector agent 下载失败：{e}（外置登录必需，可在账户页手动重试）"
                    )
                })?;
            let _ = app.emit(
                "launch://log",
                &LaunchLog {
                    source: "quartz".into(),
                    line: format!("[quartz] authlib-injector agent 就绪（{ver}）"),
                },
            );
        }
    }
    // v0.2.56：外置登录令牌启动前轮换 + 皮肤同步（launch-1796446345 根因：
    // littleskin accessToken 72h 有效期、启动器从不刷新 —— 过期 47h 后游戏内
    // InvalidCredentialsException「Failed to fetch user properties」→ 第三方
    // 账号无皮肤/进不了正版服）。刷新失败不阻塞启动（离线/服务器不可达时
    // 照常进游戏，仅失去会话语义），但错误文案给出明确自救动作。
    let mut authlib_prefetched: Option<String> = None;
    {
        let needs_auth = auth::active_account()
            .ok()
            .flatten()
            .map(|acc| matches!(acc.kind, auth::AccountKind::Authlib))
            .unwrap_or(false);
        if needs_auth {
            if let Ok(Some(acc)) = auth::active_account() {
                let client = meta::http_client();
                if let Some(server) = acc.authlib_server.as_deref() {
                    if let Some(b64) = auth::authlib::prefetch_metadata_b64(&client, server).await {
                        authlib_prefetched = Some(b64);
                        let _ = app.emit(
                            "launch://log",
                            &LaunchLog {
                                source: "quartz".into(),
                                line: "[quartz] 已预取外置登录服务器元数据（yggdrasil prefetched）".into(),
                            },
                        );
                    }
                }
                match auth::authlib::ensure_fresh_token(&client, &acc).await {
                    Ok(updated) => {
                        // 尽力而为皮肤同步（公开 profile 纹理 → 本地 PNG + 模型回写；
                        // 3D 预览与账号卡即时生效，失败仅提示不阻塞）。
                        let skin_synced = auth::authlib::sync_account_skin(&client, &updated)
                            .await
                            .is_some();
                        if auth::add_account(updated).is_ok() {
                            let _ = app.emit(
                                "launch://log",
                                &LaunchLog {
                                    source: "quartz".into(),
                                    line: if skin_synced {
                                        "[quartz] 外置登录令牌已自动轮换，皮肤已同步（yggdrasil）"
                                            .into()
                                    } else {
                                        "[quartz] 外置登录令牌已自动轮换（yggdrasil refresh）"
                                            .into()
                                    },
                                },
                            );
                        }
                    }
                    Err(e) => {
                        let _ = app.emit(
                            "launch://log",
                            &LaunchLog {
                                source: "quartz".into(),
                                line: format!(
                                    "[quartz] 外置登录令牌校验失败：{e}；游戏将使用现有凭据继续启动"
                                ),
                            },
                        );
                    }
                }
            }
        }
    }
    #[cfg(target_os = "android")]
    {
        // v0.2.51：旧版 LWJGL pack（修订版<3，缺 GLFW 3.4 API → MC 26.2
        // glfwPlatformSupported 闪退）在装配启动计划**之前**清理并阻塞重下
        //（4.3MB，进度照常上报）—— build_plan_for 读 classes_jar() 必须看到
        // 新包，先删后装再装配，杜绝「计划里的 jar 已被删」竞态。
        let _ = lwjgl::upgrade_in_place();
        ensure_lwjgl_pack(&app).await?;
    }
    #[cfg(target_os = "ios")]
    {
        ensure_ios_runtime_and_renderer(&app).await?;
    }
    let skip_integrity = settings::skip_integrity_check();
    if skip_integrity {
        launcher_log(&format!(
            "Java 启动跳过完整性校验（用户已开启「跳过完整性校验」）：v{version_id}"
        ));
        let _ = app.emit(
            "launch://log",
            &LaunchLog {
                source: "quartz".into(),
                line: "[quartz] 已开启「跳过完整性校验」，跳过启动前客户端/依赖库/资源文件校验".into(),
            },
        );
    } else {
        emit_launch_phase(&app, "integrity", "校验游戏文件完整性", 10.0, &version_id);
        let _ = app.emit(
            "launch://log",
            &LaunchLog {
                source: "quartz".into(),
                line: "[quartz] 正在校验游戏文件完整性（客户端 JAR / 依赖库 / 资源文件）…".into(),
            },
        );
        // 客户端主 JAR 校验放在 build_plan_for 之前，缺失或 SHA-1 损坏时自动修复后再装配计划。
        ensure_client_jar_ready(&version_id, &app).await?;
    }
    let (version, mut plan, major) = build_plan_for(
        &version_id,
        instance_id.as_deref(),
        quick_play_server
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty()),
        sdl_available,
    )?;
    if let Some(b64) = authlib_prefetched {
        plan.jvm_args
            .insert(0, format!("-Dauthlibinjector.yggdrasil.prefetched={b64}"));
    }
    emit_launch_phase(&app, "plan", "装配启动计划", 15.0, &version_id);
    if !runtime::is_installed(major) {
        return Err(format!("RUNTIME_MISSING:{major}"));
    }
    // 启动前完整性校验（参考 HMCL/PCL2/FCL）：校验依赖库（SHA-1/大小）与资源索引及对象（大小），
    // 缺失或损坏则自动补全；若用户开启「跳过完整性校验」则跳过此步。
    if !skip_integrity {
        ensure_libraries_ready(&version_id, &app).await?;
        ensure_assets_ready(&version_id, &app).await?;
        let _ = app.emit(
            "launch://log",
            &LaunchLog {
                source: "quartz".into(),
                line: "[quartz] 游戏文件完整性校验通过".into(),
            },
        );
    }
    #[cfg(target_os = "android")]
    {
        emit_launch_phase(&app, "renderer", "检查渲染层", 45.0, "");
        ensure_renderer(&app).await?;
        // v0.2.17：骁龙（KGSL）+ zink 时预取 Turnip 开源驱动包
        //（不阻塞失败，探针层面有完整兑底链）
        emit_launch_phase(&app, "renderer", "检查 Turnip 驱动包", 60.0, "");
        ensure_turnip_pack(&app).await;
        // 显示桥落位（:game 进程 dlopen）：覆盖 Pojav APK 提取的旧 C 版 pojavexec
        //（jar↔so 错位根因）。
        let _ = &state;
        game_bridge::ensure_bridge_lib()?;
        // tagged-pointer 兼容层落盘（:game 进程 dlopen 用，Android 12+ GC SIGABRT 修复）
        if ensure_tagfix_lib().is_none() {
            eprintln!("[quartz] tagfix 落盘失败（Android 12+ 可能 GC abort）");
        }
    }
    std::fs::create_dir_all(&plan.working_dir).ok();
    std::fs::create_dir_all(&plan.natives_dir).ok();
    // Legacy Forge 1.5.2 的 FML 会尝试从已失效的 files.minecraftforge.net/fmllibs/ 下载
    // deobfuscation_data_1.5.2.zip 并因校验失败黑屏退出；启动前从可用镜像预落盘。
    if quartz_core::modkit::forge_installer::is_legacy_forge_1_5_2(&version_id) {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .unwrap_or_default();
        match quartz_core::modkit::forge_installer::ensure_legacy_fml_1_5_2_deobf(
            &plan.working_dir,
            &client,
        )
        .await
        {
            Ok(true) => {
                let msg = format!(
                    "已从镜像预下载并校验 FML 1.5.2 所需 deobfuscation_data_1.5.2.zip -> {}",
                    plan.working_dir.join("lib/deobfuscation_data_1.5.2.zip").display()
                );
                quartz_core::eventlog::event("INST", &msg);
                let _ = app.emit(
                    "launch://log",
                    &LaunchLog {
                        source: "quartz".into(),
                        line: format!("[quartz] {msg}"),
                    },
                );
            }
            Ok(false) => {
                quartz_core::eventlog::event(
                    "INST",
                    &format!(
                        "FML 1.5.2 deobfuscation_data_1.5.2.zip 已就绪：{}",
                        plan.working_dir.join("lib/deobfuscation_data_1.5.2.zip").display()
                    ),
                );
            }
            Err(e) => {
                let msg = format!("预下载 deobfuscation_data_1.5.2.zip 失败：{e}");
                quartz_core::eventlog::warn("INST", &msg);
                let _ = app.emit(
                    "launch://log",
                    &LaunchLog {
                        source: "quartz".into(),
                        line: format!("[quartz] WARN: {msg}"),
                    },
                );
            }
        }
        // MC 1.5.2 (pre-1.6) 不解析 --gameDir，FMLRelauncher.setupHome 调用
        // Minecraft.getAppDir("minecraft")，按 System.getProperty("user.home") 拼接：
        // - macOS/iOS: <user.home>/Library/Application Support/minecraft/lib/
        // - Linux/Android: <user.home>/.minecraft/lib/
        // 显式注入 -Duser.home=<working_dir> 并同步拷贝至候选路径（含原 $HOME）。
        let mut homes = vec![plan.working_dir.clone()];
        if let Ok(h) = std::env::var("HOME") {
            if !h.is_empty() {
                homes.push(std::path::PathBuf::from(h));
            }
        }
        let synced = quartz_core::modkit::forge_installer::sync_legacy_fml_1_5_2_deobf_to_app_dirs(
            &plan.working_dir,
            &homes,
        );
        quartz_core::eventlog::event(
            "INST",
            &format!("FML 1.5.2 deobf 已同步至 {} 个 pre-1.6 appDir 候选路径", synced.len()),
        );
        if !plan.jvm_args.iter().any(|a| a.starts_with("-Duser.home=")) {
            plan.jvm_args
                .push(format!("-Duser.home={}", plan.working_dir.display()));
        }
    }
    apply_upscale_env_current_process();
    emit_launch_phase(&app, "launch", "正在启动游戏进程", 75.0, &version_id);

    #[cfg(target_os = "android")]
    {
        // 持久化启动日志（:game 进程直写本文件，主进程 tail 转发到 WebView）
        let logs_dir = paths::game_root().join("logs");
        let _ = std::fs::create_dir_all(&logs_dir);
        if !plan.jvm_args.iter().any(|a| a.starts_with("-XX:ErrorFile=")) {
            plan.jvm_args.push(format!(
                "-XX:ErrorFile={}",
                logs_dir.join("hs_err_%p.log").display()
            ));
        }
        let log_path = logs_dir.join(format!(
            "launch-{}.log",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0)
        ));
        let log_file: Arc<Mutex<Option<std::fs::File>>> =
            Arc::new(Mutex::new(std::fs::File::create(&log_path).ok()));
        if let Ok(mut guard) = log_file.lock() {
            if let Some(f) = guard.as_mut() {
                use std::io::Write;
                let _ = writeln!(
                    f,
                    "==== Quartz launch {version_id} (java {major}, :game process) ===="
                );
                let _ = writeln!(
                    f,
                    "mode: separate :game process JVM + quartz-bridge (Rust display bridge)"
                );
                let _ = writeln!(f, "main_class: {}", plan.main_class);
                let _ = writeln!(f, "---- jvm options ({} 个) ----", plan.jvm_args.len());
                for a in &plan.jvm_args {
                    let _ = writeln!(f, "  {a}");
                }
                let _ = writeln!(f, "---- game args ({} 个) ----", plan.game_args.len());
                for a in &plan.game_args {
                    let _ = writeln!(f, "  {a}");
                }
                let _ = f.flush();
            }
        }
        let _ = app.emit(
            "launch://log",
            &LaunchLog {
                source: "quartz".into(),
                line: format!(
                    "[quartz] 启动模式：:game 独立进程 JVM + Rust 显示桥（{version_id}）"
                ),
            },
        );
        game_bridge::launch_via_game_process(
            version_id.clone(),
            plan,
            major,
            app.clone(),
            log_file,
            &log_path,
        )?;
        return Ok(());
    }

    // iOS：同进程 JLI_Launch（无独立进程，fork 禁止；QuartzIosBridge.m 装载）。
    // M-i0 契约层：JRE pack 就位即可验证 JVM/签名/运行时根因；渲染链 M-i2。
    // 日志文件独立创建（Android 的 log_path/log_file 在其 cfg 块内，iOS 不可见）。
    #[cfg(target_os = "ios")]
    {
        use std::io::Write;
        let logs_dir = paths::game_root().join("logs");
        let _ = std::fs::create_dir_all(&logs_dir);
        let log_path = logs_dir.join(format!(
            "launch-{}.log",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0)
        ));
        let log_file: Arc<Mutex<Option<std::fs::File>>> =
            Arc::new(Mutex::new(std::fs::File::create(&log_path).ok()));
        // 让出调度并留出短暂刷新窗口，确保前端先收到 launch://progress 更新
        // 再进入阻塞式 ObjC/JIT 握手，避免界面视觉停留在 2%「装配启动计划」。
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
        let version_id_for_ios = version_id.clone();
        let app_for_ios = app.clone();
        let log_path_for_ios = log_path.clone();
        tokio::task::spawn_blocking(move || {
            ios_bridge::launch_in_process(
                version_id_for_ios,
                plan,
                major,
                app_for_ios,
                log_file,
                &log_path_for_ios,
            )
        })
        .await
        .map_err(|e| format!("iOS 启动线程异常：{e}"))??;
        return Ok(());
    }

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        spawn_game(
            version_id.clone(),
            plan,
            major,
            state.game_pid.clone(),
            app.clone(),
        )?;
        Ok(())
    }
}

/// 终止运行中的游戏。
/// Android（:game 独立进程）：向服务发 MSG_STOP，进程自杀，UI 由 binder
/// death 回调恢复；桌面：SIGKILL 游戏子进程；iOS：同进程 JVM 无法 SIGKILL
/// （会带走启动器自身），M-i0 返回未终止 + 提示（M-i1 接优雅退出通道）。
#[tauri::command]
fn stop_game(state: State<'_, AppState>, app: AppHandle) -> Result<bool, String> {
    #[cfg(target_os = "android")]
    {
        let _ = &state;
        let _ = &app;
        if crate::game_bridge::game_running() {
            crate::game_bridge::stop_game_process();
            return Ok(true);
        }
        return Ok(false);
    }
    #[cfg(target_os = "ios")]
    {
        let _ = &state;
        let _ = &app;
        ios_bridge::stop_game()
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let _ = &app;
        let pid = state.game_pid.lock().map_err(|_| "内部状态锁异常")?.take();
        match pid {
            Some(pid) => {
                #[cfg(unix)]
                unsafe {
                    libc::kill(pid as libc::pid_t, libc::SIGKILL);
                }
                Ok(true)
            }
            None => Ok(false),
        }
    }
}

/// 桥接跨平台统一后端 `quartz-app` 到 Tauri 事件总线。
struct TauriEventSink(tauri::AppHandle);

impl quartz_app::EventSink for TauriEventSink {
    fn emit(&self, event: &str, payload: serde_json::Value) {
        let _ = self.0.emit(event, payload);
    }
}

/// 跨平台统一后端分发命令（与 iOS `qz_uikit_dispatch` 共享同一套 `quartz-app` 实现）。
#[tauri::command]
async fn quartz_dispatch(
    app: tauri::AppHandle,
    cmd: String,
    args: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let sink = TauriEventSink(app);
    quartz_app::dispatch(&cmd, args.unwrap_or(serde_json::Value::Null), &sink).await
}

/// 导出实例为 Modrinth 标准 `.mrpack` 整合包，默认落盘到 `<game_root>/exports/<name>.mrpack`。
#[tauri::command]
async fn export_modpack_cmd(
    version_id: String,
    instance_id: Option<String>,
    pack_name: Option<String>,
) -> Result<serde_json::Value, String> {
    let inst_dir = match instance_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(id) => paths::game_root().join("instances").join(id),
        None => paths::version_dir(&version_id),
    };
    let name = pack_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&version_id)
        .to_string();
    let safe_name: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' { c } else { '_' })
        .collect();
    let out_path = paths::game_root()
        .join("exports")
        .join(format!("{safe_name}.mrpack"));
    let summary = tokio::task::spawn_blocking(move || {
        quartz_core::game::modpack::export_mrpack(
            &inst_dir,
            &version_id,
            None,
            None,
            &name,
            &out_path,
        )
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("整合包导出线程异常：{e}"))??;
    Ok(json!({
        "outputPath": summary.output_path,
        "fileCount": summary.file_count,
        "totalBytes": summary.total_bytes,
    }))
}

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
            save_skip_integrity_check,
            save_upscale_settings,
            save_download_threads,
            get_default_skins,
            get_account_skin,
            clear_account_skin,
            set_account_skin,
            set_account_cape,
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
