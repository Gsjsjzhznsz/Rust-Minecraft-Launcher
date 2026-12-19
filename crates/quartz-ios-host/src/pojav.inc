// iOS 显示桥 —— quartz-bridge pojavexec 契约的 iOS 版（M-i2 可玩里程碑第一步）。
//
// 契约基准 = 同 crate `bridge.rs`（Android libpojavexec.so）的字节码核对结果：
// MC 侧补丁过的 LWJGL/GLFW natives（gladiolus 系 jar / Prisma javastub 同谱系）
// 按同一符号表调用 pojav* 函数表。iOS 与 Android 的关键差异（方案文档
// docs/IOS-ADAPTATION-PLAN.md §3/§4）：
// - 无独立 :game 进程：游戏 JVM 与启动器同进程（JLI_Launch，M-i1 已落地），
//   显示桥不再有「壳层 dlopen 桥 / 游戏 JVM loadLibrary 桥」的双副本分裂问题
//   —— iOS 上 quartz-bridge 以 rlib 链入壳层 staticlib（libapp.a），ObjC 侧
//   经普通 C 符号直连（无 dlopen、无 dlsym 双份状态）。
// - 无 ART 壳层 JVM：Android 的 quartz_bridge_init(vm, class, ...) 注入的是
//   ART；iOS 壳层是 UIKit，唯一 JVM 是游戏 OpenJDK（经
//   quartz_bridge_ios_attach_runtime_vm 从进程内 dyld 取 JNI_GetCreatedJavaVMs）。
// - Surface：CAMetalLayer + IOSurface（同进程），由 QuartzIosBridge.m 的
//   GameSurfaceView 经 quartz_bridge_ios_set_surface 注册，替代 Android 的
//   ANativeWindow_fromSurface 交接。
// - EGL：iOS 无系统 libEGL —— EGL 实现来自渲染器 dylib（mobilegl-moltenvk /
//   zink / gl4es，规格见 quartz-core renderers.rs catalog_ios），装载链照抄
//   v0.2.50 game_bridge.rs 的 LOAD_DIAG 逐候选诊断模式（候选表构造 / dlerror
//   原文采集 / 失败错误串带全量逐候选详情），只缓存成功装载（v0.2.50 修复
//   OnceLock<Option> 旧坑的同款语义）。
// - 输入：UIKit 触摸（QuartzIosBridge.m touches*）→ 本桥 C ABI
//   quartz_bridge_send_*（签名与 Android 完全一致，计划文档 §5 M-i2 第 3 条
//   硬要求）；点→像素换算在 ObjC 侧一次到位（Prisma 错位坑，见 .m 注释）。
//
// JNI 派发边界（诚实声明）：pojavPumpEvents 的事件消费/队列语义与 Android
// 一致，但「队列事件 → Java GLFW 回调」的直调链依赖 jar 侧 CallbackBridge/
// GLFW 类布局与 JNI_OnLoad 时序 —— iOS jar natives 对齐是实机阶段工作
// （见本文件 pojav_pump_events 注释与报告对照表「待 natives」项）。
//
// 仅 iOS 目标导出 C ABI；`test` 门控让纯逻辑区（事件编码 / 候选表 / 诊断串）
// 在 host 上参与 `cargo test -p quartz-bridge --lib`（对齐 egl_sim.rs 的
// `#![cfg(...)]` 组织手法）。

use std::ffi::c_int;
use std::path::PathBuf;

// ---------------------------------------------------------------------------
// EGL 常量 —— Khronos EGL/egl.h 真值（顶层：host 测试可断言真值，iOS-only
// 区直接消费）。与 bridge.rs egl 模块逐位相同（Android 端两段错值史实见
// bridge.rs 注释：0x12xx 系与 0x3053 都实机崩过，iOS 版照抄真值）。
// ---------------------------------------------------------------------------

pub type EglDisplay = *mut std::ffi::c_void;
pub type EglConfig = *mut std::ffi::c_void;
pub type EglContext = *mut std::ffi::c_void;
pub type EglSurface = *mut std::ffi::c_void;

pub const EGL_TRUE: u32 = 1;
pub const EGL_NO_DISPLAY: EglDisplay = std::ptr::null_mut();
pub const EGL_NO_SURFACE: EglSurface = std::ptr::null_mut();
pub const EGL_NO_CONTEXT: EglContext = std::ptr::null_mut();
pub const EGL_DEFAULT_DISPLAY: *mut std::ffi::c_void = std::ptr::null_mut();
pub const EGL_OPENGL_ES_API: u32 = 0x30A0;
pub const EGL_OPENGL_API: u32 = 0x30A2;
pub const EGL_SURFACE_TYPE: i32 = 0x3033;
pub const EGL_WINDOW_BIT: i32 = 0x0004;
pub const EGL_PBUFFER_BIT: i32 = 0x0001;
pub const EGL_BLUE_SIZE: i32 = 0x3022;
pub const EGL_GREEN_SIZE: i32 = 0x3023;
pub const EGL_RED_SIZE: i32 = 0x3024;
pub const EGL_ALPHA_SIZE: i32 = 0x3021;
pub const EGL_DEPTH_SIZE: i32 = 0x3025;
pub const EGL_RENDERABLE_TYPE: i32 = 0x3040;
pub const EGL_OPENGL_ES2_BIT: i32 = 0x0004;
pub const EGL_OPENGL_BIT: i32 = 0x0008;
pub const EGL_OPENGL_ES3_BIT: i32 = 0x0040;
// 终止符（Khronos：EGL_NONE=0x3038；0x3053 是 EGL_MATCH_NATIVE_PIXMAP ——
// Android v0.2.25 曾误用致属性表不终止 → Mesa 越界解析 → 崩溃）
pub const EGL_NONE: i32 = 0x3038;
pub const EGL_CONTEXT_CLIENT_VERSION: i32 = 0x3098;
pub const EGL_CONTEXT_MAJOR_VERSION: i32 = 0x3098;
pub const EGL_CONTEXT_MINOR_VERSION: i32 = 0x30FB;
pub const EGL_CONTEXT_OPENGL_PROFILE_MASK: i32 = 0x30FD;
pub const EGL_CONTEXT_OPENGL_CORE_PROFILE_BIT: i32 = 0x0001;
pub const EGL_BAD_SURFACE: i32 = 0x300D;
pub const EGL_WIDTH: i32 = 0x3057;
pub const EGL_HEIGHT: i32 = 0x3056;

// ---------------------------------------------------------------------------
// 事件常量（与 bridge.rs 逐位对齐：对齐 Pojav input_bridge_v3.c 的同一套编码）
// ---------------------------------------------------------------------------

pub const EVENT_TYPE_CHAR: i32 = 1000;
pub const EVENT_TYPE_CHAR_MODS: i32 = 1001;
pub const EVENT_TYPE_CURSOR_ENTER: i32 = 1002;
pub const EVENT_TYPE_CURSOR_POS: i32 = 1003;
pub const EVENT_TYPE_KEY: i32 = 1005;
pub const EVENT_TYPE_MOUSE_BUTTON: i32 = 1006;
pub const EVENT_TYPE_SCROLL: i32 = 1007;
pub const EVENT_TYPE_WINDOW_SIZE: i32 = 1008;
pub const EVENT_TYPE_FRAMEBUFFER_SIZE: i32 = 1009;

/// GLFW 输入动作码（UIKit 触摸链按下/抬起的编码基准；GLFW glfw3.h 真值）。
pub const GLFW_RELEASE: c_int = 0;
pub const GLFW_PRESS: c_int = 1;
/// GLFW 鼠标键码：GLFW_MOUSE_BUTTON_LEFT = 0（UIKit 主指映射）。
pub const GLFW_MOUSE_BUTTON_LEFT: c_int = 0;
/// GLFW_MOUSE_BUTTON_RIGHT = 1（UIKit 双指/长按映射，实机阶段接）。
pub const GLFW_MOUSE_BUTTON_RIGHT: c_int = 1;

/// 输入队列容量上限：iOS 上消费端（pump → Java 回调）在 jar natives 对齐前
/// 可能长期缺位，无上限队列会在未启动期堆积 —— 超限丢最旧（与 Android
/// 「输入事件丢一帧无碍」同语义）。
pub const MAX_QUEUE_LEN: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IosEvent {
    pub typ: i32,
    pub i1: i32,
    pub i2: i32,
    pub i3: i32,
    pub i4: i32,
    pub dx: f64,
    pub dy: f64,
}

impl IosEvent {
    fn ints(typ: i32, i1: i32, i2: i32, i3: i32, i4: i32) -> Self {
        IosEvent {
            typ,
            i1,
            i2,
            i3,
            i4,
            dx: 0.0,
            dy: 0.0,
        }
    }
}

// ---------------------------------------------------------------------------
// 输入事件编码（纯逻辑，host 可测）：quartz_bridge_send_* 的实现核心。
// 字段布局与 bridge.rs dispatch_event / parse_send_data 完全一致 ——
// 同一个 gladiolus jar 消费两端事件，编码错位 = 输入全乱。
// ---------------------------------------------------------------------------

/// 光标位置（像素，左上原点；ObjC 侧已按 scale 完成 点→像素 换算）。
pub fn encode_cursor_pos(x: f32, y: f32) -> IosEvent {
    IosEvent {
        typ: EVENT_TYPE_CURSOR_POS,
        i1: 0,
        i2: 0,
        i3: 0,
        i4: 0,
        dx: x as f64,
        dy: y as f64,
    }
}

/// 鼠标键动作：button/action/mods 直接透传（GLFW 编码，调用方换算）。
pub fn encode_mouse_button(button: c_int, action: c_int, mods: c_int) -> IosEvent {
    IosEvent::ints(EVENT_TYPE_MOUSE_BUTTON, button, action, mods, 0)
}

/// 键盘键动作：key/scancode/action/mods 直接透传（GLFW 键码表）。
pub fn encode_key(key: c_int, scancode: c_int, action: c_int, mods: c_int) -> IosEvent {
    IosEvent::ints(EVENT_TYPE_KEY, key, scancode, action, mods)
}

/// 字符输入分流（与 Android send_char 分支同语义）：带修饰键且 CHAR_MODS
/// 回调存在时走 CHAR_MODS，否则 CHAR。iOS 版回调槽未接（jar natives 对齐
/// 前恒缺），先按 mods 分流，回调槽启用后并入同判据。
pub fn encode_char(codepoint: c_int, mods: c_int, char_mods_cb_registered: bool) -> IosEvent {
    if mods != 0 && char_mods_cb_registered {
        IosEvent::ints(EVENT_TYPE_CHAR_MODS, codepoint, mods, 0, 0)
    } else {
        IosEvent::ints(EVENT_TYPE_CHAR, codepoint, 0, 0, 0)
    }
}

/// 滚轮（MFi 手柄/触控板双指滚动，实机阶段接线）。
pub fn encode_scroll(dx: f64, dy: f64) -> IosEvent {
    IosEvent {
        typ: EVENT_TYPE_SCROLL,
        i1: 0,
        i2: 0,
        i3: 0,
        i4: 0,
        dx,
        dy,
    }
}

// ---------------------------------------------------------------------------
// 渲染器 dylib 候选表 + LOAD_DIAG 逐候选诊断（照抄 v0.2.50 game_bridge.rs 模式）
// ---------------------------------------------------------------------------

/// iOS 渲染器 pack_id → EGL 实现库名。
///
/// 与 quartz-core `renderers.rs::catalog_ios()` 同源契约（quartz-bridge 不依赖
/// quartz-core，Android 同款独立桥约束；两侧以各自单测钉死同一映射，发现
/// 漂移先红）。
pub fn egl_lib_for_pack(pack_id: &str) -> Option<&'static str> {
    match pack_id {
        "ios-moltenvk" => Some("libMoltenVK.dylib"),
        "ios-mobilegl-moltenvk" => Some("libMobileGL.dylib"),
        "ios-mobileglues" => Some("libmobileglues.dylib"),
        "ios-zink26" => Some("libOSMesa26.dylib"),
        "ios-zink" => Some("libOSMesa.8.dylib"),
        "ios-mobilegl2611" => Some("libMobileGL.dylib"),
        "ios-metallum" => Some("libmetallum.dylib"),
        "ios-mithril" => Some("libmithril.dylib"),
        "ios-angle" => Some("libEGL.dylib"),
        "ios-nggl4es" => Some("libEGL.dylib"),
        "ios-gl4es" => Some("libgl4es.dylib"),
        _ => None,
    }
}

/// dlopen 候选路径表（纯逻辑，host 可测）。
///
/// 目录约定与 Android 一致：`<runtime_dir>/renderers/<pack_id>/`（quartz-core
/// paths::install_dir 的 iOS 落位路径）。候选顺序：
/// 1. `<base>/renderers/<id>/<egl_lib>` —— pack 落盘原名（quartz-core 规格
///    egl_lib 字段直拼，收编制品布局与规格一致时的主候选）；
/// 2. `<base>/renderers/<id>/lib<egl_lib>.dylib` —— 规格声明省略 lib 前缀/
///    后缀时的补全候选（Android zink 落盘名漂移事故的同款防御）；
/// 3. `lib<egl_lib>.dylib` 裸名 —— dyld 全局搜索兜底（渲染器前置依赖经
///    LD_LIBRARY_PATH/dyld 命名空间已就位时可用）。
pub fn renderer_candidates(base_dir: &str, pack_id: &str, egl_lib: &str) -> Vec<PathBuf> {
    let dir = PathBuf::from(base_dir).join("renderers").join(pack_id);
    let mut out = vec![dir.join(egl_lib)];
    // 规格声明省略 lib 前缀 / .dylib 后缀时的补全候选（归一化后与主候选
    // 同名则跳过，不产生 libEGL_mesa.dylib.dylib 式重复）。
    let full_name = format!(
        "lib{}.dylib",
        egl_lib.trim_start_matches("lib").trim_end_matches(".dylib")
    );
    if full_name != egl_lib {
        out.push(dir.join(&full_name));
    }
    // dyld 全局搜索兜底（渲染器前置依赖经 LD_LIBRARY_PATH/dyld 命名空间
    // 已就位时可用；相对路径交给 dyld 解析）
    out.push(PathBuf::from(full_name));
    out
}

/// Prisma2 的等价布局是单个 `Frameworks/`：渲染器 dylib 与 LWJGL 原生库
/// 同目录。Quartz 的可写 native stage 就是该目录；优先直接从这里装载，
/// 不依赖 `<game_root>/renderers` 软链是否被沙盒/重装破坏。
pub fn native_renderer_candidates(pack_id: &str, egl_lib: &str) -> Vec<PathBuf> {
    let Ok(dir) = std::env::var("QUARTZ_NATIVES_DIR") else {
        return Vec::new();
    };
    if dir.trim().is_empty() {
        return Vec::new();
    }
    let base = PathBuf::from(dir);
    let mut out = vec![base.join(egl_lib)];
    let full_name = format!(
        "lib{}.dylib",
        egl_lib.trim_start_matches("lib").trim_end_matches(".dylib")
    );
    if full_name != egl_lib {
        out.push(base.join(&full_name));
    }
    out.push(base.join(pack_id).join(egl_lib));
    out
}

/// 单个候选的装载尝试记录（诊断串拼装的载体）。
#[derive(Debug, Clone, PartialEq)]
pub enum CandidateOutcome {
    /// 文件不存在（pack 未下载 / 落位路径漂移）。
    Missing,
    /// dlopen 拒载（ABI 不符 / NEEDED 缺失 —— dlerror 原文采集）。
    DlopenError(String),
    /// dlopen 成功（诊断串拼装不使用，成功路径另走符号校验）。
    Loaded,
}

/// 拼装逐候选诊断串（LOAD_DIAG 载体；照抄 game_bridge.rs `why.join("；")` 格式）：
/// 「A 不存在；B dlopen 失败：<dlerror 原文>」—— 三类失败（缺失/拒载/符号缺失）
/// 从此可区分，双缺失不再零日志。
pub fn assemble_load_diag(attempts: &[(String, CandidateOutcome)]) -> String {
    let mut why: Vec<String> = Vec::new();
    for (path, outcome) in attempts {
        match outcome {
            CandidateOutcome::Missing => why.push(format!("{path} 不存在")),
            CandidateOutcome::DlopenError(e) => why.push(format!("{path} dlopen 失败：{e}")),
            CandidateOutcome::Loaded => why.push(format!("{path} 已装载")),
        }
    }
    why.join("；")
}

// ---------------------------------------------------------------------------
// 动态 -Xmx 算术核（Prisma ame141 语义；纯函数 host 可测，iOS-only 消费点
// 见下方 ios_impl::ios_dynamic_heap —— 壳层 launch_in_process 在 JLI_Launch
// 前经其把动态值写进 JVM 参数）
// ---------------------------------------------------------------------------

/// 动态 -Xmx 档位：可用内存减 384MB 非堆预留，与物理内存一半取小，
/// clamp 256..=8192MB。全程 saturating 防溢出（u64::MAX 输入亦不 panic；
/// u64 除法本身无溢出路径）。返回值恒 ≤ 8192，u32 转换无截断。
pub fn ios_dynamic_heap_xmx(avail_mb: u64, phys_mb: u64) -> u32 {
    avail_mb
        .saturating_sub(384)
        .min(phys_mb / 2)
        .clamp(256, 8192) as u32
}

// ---------------------------------------------------------------------------
// iOS-only：全局状态 / EGL 函数表 / Surface 注册表 / C ABI 导出
// ---------------------------------------------------------------------------

#[cfg(target_os = "ios")]
mod ios_impl {
    use super::*;
    use jni_sys::{
        jclass, jdouble, jdoubleArray, jint, jlong, jmethodID, jobject, jsize, jvalue, JNIEnv,
        JavaVM, JNI_EDETACHED, JNI_OK, JNI_VERSION_1_4,
    };
    use std::collections::HashMap;
    use std::ffi::{c_char, c_void, CStr, CString};
    use std::sync::atomic::{AtomicBool, AtomicI32, AtomicPtr, AtomicU32, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};

    pub fn log(line: &str) {
        // stderr 经 ObjC 桥 dup2 进 logs/launch-*.log（M-i1 重定向链），app
        // 崩溃后可取证；主线程日志同时进 os_log（NSLog）由 Xcode/控制台可见。
        eprintln!("[quartz-bridge-ios] {line}");
    }

    /// JNI 导出函数内 panic 会 abort 整个 app（同进程无崩溃隔离）—— 与
    /// bridge.rs guard! 同款吞掉留痕。宏体进闭包（guard 内 `return` = 提前
    /// 退出导出函数体逻辑）；闭包非 unsafe 上下文，调用点各自显式 unsafe
    ///（Android 版宏内整体包 unsafe，调用点内层 unsafe 块全数冗余告警 ——
    /// iOS 版边界更清晰）。
    macro_rules! guard {
        ($body:block) => {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| $body));
        };
    }

    type EnvPtr = *mut JNIEnv;
    type VmPtr = *mut JavaVM;

    #[inline]
    unsafe fn env_tbl(env: EnvPtr) -> &'static jni_sys::JNINativeInterface_ {
        &**env
    }

    #[inline]
    unsafe fn vm_tbl(vm: VmPtr) -> &'static jni_sys::JNIInvokeInterface_ {
        &**vm
    }

    /// 在任意 JNI 入口自动捕获游戏 OpenJDK JavaVM（若尚未由 attach_runtime_vm 注入）。
    pub(crate) unsafe fn capture_vm_from_env(env: EnvPtr) {
        if env.is_null() {
            return;
        }
        let s = state();
        if !s.rt_vm.load(Ordering::Acquire).is_null() {
            return;
        }
        let tbl = env_tbl(env);
        if let Some(get_vm) = tbl.GetJavaVM {
            let mut vm: VmPtr = std::ptr::null_mut();
            if get_vm(env, &mut vm) == JNI_OK && !vm.is_null() {
                if s.rt_vm
                    .compare_exchange(
                        std::ptr::null_mut(),
                        vm,
                        Ordering::AcqRel,
                        Ordering::Acquire,
                    )
                    .is_ok()
                {
                    log("JNI 入口自动捕获游戏 OpenJDK JavaVM");
                }
            }
        }
    }

    /// 获取当前线程附着的 OpenJDK JNIEnv（未附着则 AttachCurrentThread）。
    unsafe fn runtime_env() -> Option<EnvPtr> {
        let s = state();
        let vm = s.rt_vm.load(Ordering::Acquire);
        if vm.is_null() {
            return None;
        }
        let iface = vm_tbl(vm);
        let mut env: EnvPtr = std::ptr::null_mut();
        let rc = (iface.GetEnv?)(
            vm,
            &mut env as *mut EnvPtr as *mut *mut c_void,
            JNI_VERSION_1_4,
        );
        if rc == JNI_OK && !env.is_null() {
            return Some(env);
        }
        if rc == JNI_EDETACHED {
            let rc = (iface.AttachCurrentThread?)(
                vm,
                &mut env as *mut EnvPtr as *mut *mut c_void,
                std::ptr::null_mut(),
            );
            if rc == JNI_OK && !env.is_null() {
                return Some(env);
            }
        }
        None
    }

    /// EGL 渲染窗口（bridge.rs egl::RenderWindow 的 iOS 精简版：无 ANativeWindow
    /// 跨进程换绑，native window = 注册的 CAMetalLayer 指针，resize 走 NEW_WINDOW
    /// 换绑语义）。裸指针 Cell：RenderWindow 仅经 windows/main_window 锁访问，
    /// 与 Android 同款手工 Send/Sync 受控声明。
    pub struct RenderWindow {
        /// STATE_ALIVE / STATE_NEW_WINDOW（换绑标记，语义与 bridge.rs 相同）。
        pub state: std::cell::Cell<i32>,
        pub config: std::cell::Cell<*mut c_void>,
        pub context: std::cell::Cell<*mut c_void>,
        pub surface: std::cell::Cell<*mut c_void>,
        /// 注册的 CAMetalLayer（EGL native window；quartz_bridge_ios_set_surface 更新）。
        pub native_layer: std::cell::Cell<*mut c_void>,
        /// 当前 EGLSurface 是否 1x1 pbuffer 兜底（is_pbuffer：swap 丢帧语义同 Android）。
        pub is_pbuffer: std::cell::Cell<bool>,
    }

    // 受控 Send/Sync（与 bridge.rs RenderWindow 同款声明，访问点全部持锁）
    unsafe impl Send for RenderWindow {}
    unsafe impl Sync for RenderWindow {}

    pub const STATE_ALIVE: i32 = 0;
    pub const STATE_NEW_WINDOW: i32 = 1;

    struct IosState {
        /// 游戏 OpenJDK（唯一 JVM；quartz_bridge_ios_attach_runtime_vm 注入）。
        rt_vm: AtomicPtr<JavaVM>,
        /// GameSurfaceView 的 CAMetalLayer（ObjC __bridge 裸指针，非所有权）。
        surface_layer: AtomicPtr<c_void>,
        /// IOSurface 句柄（MobileGL 系 IOSurface 直连模式备用；常规 EGL on
        /// CAMetalLayer 路径为 NULL —— 诚实语义，见 ios_bridge 模块头注）。
        surface_iosurface: AtomicPtr<c_void>,
        surface_w: AtomicI32,
        surface_h: AtomicI32,
        /// 输入注入闸门：surface 注册成功即置位（游戏未启动时 UIKit 注入直接
        /// no-op，防无消费端堆积）。
        input_ready: AtomicBool,
        queue: Mutex<Vec<IosEvent>>,
        pump_buf: Mutex<Vec<IosEvent>>,
        cursor: Mutex<(f64, f64)>,
        upd_mouse: AtomicBool,
        saved_w: AtomicI32,
        saved_h: AtomicI32,
        upd_monitor: AtomicBool,
        monitor_consumed: AtomicBool,
        cb_char: AtomicUsize,
        cb_char_mods: AtomicUsize,
        cb_cursor_enter: AtomicUsize,
        cb_cursor_pos: AtomicUsize,
        cb_framebuffer_size: AtomicUsize,
        cb_key: AtomicUsize,
        cb_mouse_button: AtomicUsize,
        cb_scroll: AtomicUsize,
        cb_window_size: AtomicUsize,
        cb_cbcls: AtomicPtr<c_void>,
        cb_get_mid: AtomicPtr<c_void>,
        cb_char_obj: AtomicPtr<c_void>,
        mid_char: AtomicPtr<c_void>,
        cb_char_mods_obj: AtomicPtr<c_void>,
        mid_char_mods: AtomicPtr<c_void>,
        cb_cursor_enter_obj: AtomicPtr<c_void>,
        mid_cursor_enter: AtomicPtr<c_void>,
        cb_cursor_pos_obj: AtomicPtr<c_void>,
        mid_cursor_pos: AtomicPtr<c_void>,
        cb_framebuffer_size_obj: AtomicPtr<c_void>,
        mid_framebuffer_size: AtomicPtr<c_void>,
        cb_key_obj: AtomicPtr<c_void>,
        mid_key: AtomicPtr<c_void>,
        cb_mouse_button_obj: AtomicPtr<c_void>,
        mid_mouse_button: AtomicPtr<c_void>,
        cb_scroll_obj: AtomicPtr<c_void>,
        mid_scroll: AtomicPtr<c_void>,
        cb_window_size_obj: AtomicPtr<c_void>,
        mid_window_size: AtomicPtr<c_void>,
        windows: Mutex<HashMap<usize, Arc<RenderWindow>>>,
        main_window: Mutex<Option<usize>>,
    }

    static STATE: OnceLock<IosState> = OnceLock::new();

    fn state() -> &'static IosState {
        STATE.get_or_init(|| IosState {
            rt_vm: AtomicPtr::new(std::ptr::null_mut()),
            surface_layer: AtomicPtr::new(std::ptr::null_mut()),
            surface_iosurface: AtomicPtr::new(std::ptr::null_mut()),
            surface_w: AtomicI32::new(0),
            surface_h: AtomicI32::new(0),
            input_ready: AtomicBool::new(false),
            queue: Mutex::new(Vec::new()),
            pump_buf: Mutex::new(Vec::new()),
            cursor: Mutex::new((0.0, 0.0)),
            upd_mouse: AtomicBool::new(false),
            saved_w: AtomicI32::new(0),
            saved_h: AtomicI32::new(0),
            upd_monitor: AtomicBool::new(false),
            monitor_consumed: AtomicBool::new(false),
            cb_char: AtomicUsize::new(0),
            cb_char_mods: AtomicUsize::new(0),
            cb_cursor_enter: AtomicUsize::new(0),
            cb_cursor_pos: AtomicUsize::new(0),
            cb_framebuffer_size: AtomicUsize::new(0),
            cb_key: AtomicUsize::new(0),
            cb_mouse_button: AtomicUsize::new(0),
            cb_scroll: AtomicUsize::new(0),
            cb_window_size: AtomicUsize::new(0),
            cb_cbcls: AtomicPtr::new(std::ptr::null_mut()),
            cb_get_mid: AtomicPtr::new(std::ptr::null_mut()),
            cb_char_obj: AtomicPtr::new(std::ptr::null_mut()),
            mid_char: AtomicPtr::new(std::ptr::null_mut()),
            cb_char_mods_obj: AtomicPtr::new(std::ptr::null_mut()),
            mid_char_mods: AtomicPtr::new(std::ptr::null_mut()),
            cb_cursor_enter_obj: AtomicPtr::new(std::ptr::null_mut()),
            mid_cursor_enter: AtomicPtr::new(std::ptr::null_mut()),
            cb_cursor_pos_obj: AtomicPtr::new(std::ptr::null_mut()),
            mid_cursor_pos: AtomicPtr::new(std::ptr::null_mut()),
            cb_framebuffer_size_obj: AtomicPtr::new(std::ptr::null_mut()),
            mid_framebuffer_size: AtomicPtr::new(std::ptr::null_mut()),
            cb_key_obj: AtomicPtr::new(std::ptr::null_mut()),
            mid_key: AtomicPtr::new(std::ptr::null_mut()),
            cb_mouse_button_obj: AtomicPtr::new(std::ptr::null_mut()),
            mid_mouse_button: AtomicPtr::new(std::ptr::null_mut()),
            cb_scroll_obj: AtomicPtr::new(std::ptr::null_mut()),
            mid_scroll: AtomicPtr::new(std::ptr::null_mut()),
            cb_window_size_obj: AtomicPtr::new(std::ptr::null_mut()),
            mid_window_size: AtomicPtr::new(std::ptr::null_mut()),
            windows: Mutex::new(HashMap::new()),
            main_window: Mutex::new(None),
        })
    }

    /// 事件入队（容量上限保护：超限丢最旧 —— 见 MAX_QUEUE_LEN 注释）。
    fn push_event(s: &IosState, ev: IosEvent) {
        let mut q = s.queue.lock().unwrap();
        if q.len() >= MAX_QUEUE_LEN {
            let drop = q.len() / 4;
            q.drain(..drop);
        }
        q.push(ev);
    }

    /// 入口派发（bridge.rs dispatch_event 的 iOS 精简版：无 jar 直读按键缓冲
    /// —— key_buf/mouse_buf 由 jar 静态字段地址提供，iOS jar natives 对齐前
    /// 恒空指针，null 检查天然跳过；cursor-pos 仅更新状态 + upd_mouse）。
    fn dispatch_event(ev: IosEvent) {
        let s = state();
        match ev.typ {
            EVENT_TYPE_CURSOR_POS => {
                *s.cursor.lock().unwrap() = (ev.dx, ev.dy);
                s.upd_mouse.store(true, Ordering::Release);
            }
            EVENT_TYPE_WINDOW_SIZE | EVENT_TYPE_FRAMEBUFFER_SIZE => {
                s.saved_w.store(ev.i1, Ordering::Release);
                s.saved_h.store(ev.i2, Ordering::Release);
                s.upd_monitor.store(true, Ordering::Release);
                s.monitor_consumed.store(false, Ordering::Release);
            }
            _ => push_event(s, ev),
        }
    }

    thread_local! {
        /// 当前线程绑定的窗口句柄（pojavGetCurrentContext / SwapBuffers 消费）。
        static CURRENT_WINDOW: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    // -----------------------------------------------------------------------
    // 渲染器 dylib 装载（dlopen 候选表 + LOAD_DIAG；只缓存成功装载）
    // -----------------------------------------------------------------------

    type EglMakeCurrentFn =
        unsafe extern "system" fn(EglDisplay, EglSurface, EglSurface, EglContext) -> u32;
    type EglDisplayFn = unsafe extern "system" fn(*mut c_void) -> EglDisplay;
    type EglInitializeFn = unsafe extern "system" fn(EglDisplay, *mut i32, *mut i32) -> u32;
    type EglChooseConfigFn =
        unsafe extern "system" fn(EglDisplay, *const i32, *mut EglConfig, i32, *mut i32) -> u32;
    type EglGetConfigsFn =
        unsafe extern "system" fn(EglDisplay, *mut EglConfig, i32, *mut i32) -> u32;
    type EglConfigAttribFn = unsafe extern "system" fn(EglDisplay, EglConfig, i32, *mut i32) -> u32;
    type EglBindApiFn = unsafe extern "system" fn(u32) -> u32;
    type EglCreateContextFn =
        unsafe extern "system" fn(EglDisplay, EglConfig, EglContext, *const i32) -> EglContext;
    type EglCreateWindowSurfaceFn =
        unsafe extern "system" fn(EglDisplay, EglConfig, *mut c_void, *const i32) -> EglSurface;
    type EglCreatePbufferSurfaceFn =
        unsafe extern "system" fn(EglDisplay, EglConfig, *const i32) -> EglSurface;
    type EglDestroyFn = unsafe extern "system" fn(EglDisplay, EglSurface) -> u32;
    type EglTerminateFn = unsafe extern "system" fn(EglDisplay) -> u32;
    type EglSwapBuffersFn = unsafe extern "system" fn(EglDisplay, EglSurface) -> u32;
    type EglSwapIntervalFn = unsafe extern "system" fn(EglDisplay, i32) -> u32;
    type EglGetErrorFn = unsafe extern "system" fn() -> i32;

    /// 渲染器 dylib 的 EGL 函数表（dlsym 全齐才缓存 —— 任一符号缺失即装载失败，
    /// 不留半残 API）。
    #[derive(Clone, Copy)]
    pub struct IosEglApi {
        pub get_display: EglDisplayFn,
        pub initialize: EglInitializeFn,
        pub choose_config: EglChooseConfigFn,
        pub get_configs: EglGetConfigsFn,
        pub get_config_attrib: EglConfigAttribFn,
        pub bind_api: EglBindApiFn,
        pub create_context: EglCreateContextFn,
        pub create_window_surface: EglCreateWindowSurfaceFn,
        pub create_pbuffer_surface: EglCreatePbufferSurfaceFn,
        pub make_current: EglMakeCurrentFn,
        pub destroy_surface: EglDestroyFn,
        pub destroy_context: EglDestroyFn,
        pub terminate: EglTerminateFn,
        pub swap_buffers: EglSwapBuffersFn,
        pub swap_interval: EglSwapIntervalFn,
        pub get_error: EglGetErrorFn,
    }

    unsafe extern "C" {
        fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        fn dlerror() -> *const c_char;
    }
    const RTLD_NOW: c_int = 2;
    const RTLD_GLOBAL: c_int = 8;

    /// 取 dlerror 原文（安全封装，空串兑底；game_bridge.rs last_dlerror 同款）。
    unsafe fn last_dlerror() -> String {
        let p = unsafe { dlerror() };
        if p.is_null() {
            return "（无 dlerror 详情）".into();
        }
        unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
    }

    /// 渲染器 EGL API 缓存：**只缓存成功装载**（OnceLock<IosEglApi> 而非
    /// OnceLock<Option> —— v0.2.50 旧坑语义：失败不占坑，重落位/重下载后
    /// 重试可成功；成功后命中缓存零开销）。
    static RENDERER_API: OnceLock<IosEglApi> = OnceLock::new();
    static IS_DESKTOP_GL: AtomicBool = AtomicBool::new(false);
    static EGL_DISPLAY: Mutex<Option<usize>> = Mutex::new(None);

    fn is_desktop_gl_pack(pack_id: &str, egl_lib: &str) -> bool {
        matches!(
            pack_id,
            "ios-mobilegl-moltenvk" | "ios-mobilegl2611" | "ios-mobilegl-gles" | "ios-mobileglues" | "ios-metallum" | "ios-mithril"
        ) || matches!(egl_lib, "libMobileGL.dylib" | "libmobileglues.dylib" | "libmetallum.dylib" | "libmithril.dylib")
    }

    /// 最近一次装载失败的逐候选诊断（成功后清空；Mutex<Option> 与
    /// game_bridge.rs LOAD_DIAG 同款 —— OnceLock 一次性语义不适配多次尝试）。
    static LOAD_DIAG: Mutex<Option<String>> = Mutex::new(None);

    /// 读取最近一次装载失败诊断（成功后为 None）。
    pub fn load_diag() -> Option<String> {
        LOAD_DIAG.lock().ok().and_then(|g| g.clone())
    }

    /// 装载渲染器 dylib 并解析 EGL 函数表。
    ///
    /// LOAD_DIAG 逐候选诊断模式（v0.2.50 照抄）：每个候选的 exists()/dlerror/
    /// 符号状态都采集；失败错误串带全量逐候选详情，不再盲猜。
    pub fn load_renderer(base_dir: &str, pack_id: &str) -> Result<(), String> {
        let Some(egl_lib) = egl_lib_for_pack(pack_id) else {
            let msg = format!("未知 iOS 渲染器 pack：{pack_id}");
            if let Ok(mut g) = LOAD_DIAG.lock() {
                *g = Some(msg.clone());
            }
            log(&msg);
            return Err(msg);
        };
        if RENDERER_API.get().is_some() {
            return Ok(()); // 幂等：已装载成功
        }
        if pack_id == "ios-mobilegl-gles" {
            std::env::set_var("MOBILEGL_BACKEND_TYPE", "DirectGLES");
        } else if pack_id == "ios-mobilegl-moltenvk"
            && std::env::var("MOBILEGL_BACKEND_TYPE")
                .map(|v| v.trim().is_empty())
                .unwrap_or(true)
        {
            std::env::set_var("MOBILEGL_BACKEND_TYPE", "DirectVulkan");
        }

        let mut candidates = renderer_candidates(base_dir, pack_id, egl_lib);
        for p in native_renderer_candidates(pack_id, egl_lib) {
            if !candidates.contains(&p) {
                candidates.push(p);
            }
        }
        let mut attempts: Vec<(String, CandidateOutcome)> = Vec::new();
        let mut handle: *mut c_void = std::ptr::null_mut();
        for path in &candidates {
            let shown = path.display().to_string();
            if !path.exists() {
                attempts.push((shown.clone(), CandidateOutcome::Missing));
                log(&format!("渲染器候选不存在：{shown}"));
                continue;
            }
            let cpath = match CString::new(path.to_string_lossy().into_owned()) {
                Ok(p) => p,
                Err(_) => {
                    attempts.push((
                        shown.clone(),
                        CandidateOutcome::DlopenError("路径含 NUL".into()),
                    ));
                    continue;
                }
            };
            let h = unsafe { dlopen(cpath.as_ptr(), RTLD_NOW | RTLD_GLOBAL) };
            if h.is_null() {
                let err = unsafe { last_dlerror() };
                log(&format!("渲染器 dlopen 失败：{shown}（{err}）"));
                attempts.push((shown.clone(), CandidateOutcome::DlopenError(err)));
                continue;
            }
            log(&format!("渲染器已加载：{shown}"));
            attempts.push((shown.clone(), CandidateOutcome::Loaded));
            handle = h;
            break;
        }
        if handle.is_null() {
            let diag = assemble_load_diag(&attempts);
            if let Ok(mut g) = LOAD_DIAG.lock() {
                *g = Some(diag.clone());
            }
            return Err(format!("渲染器 dylib 装载失败：{diag}"));
        }

        let handle = handle;
        macro_rules! sym {
            ($name:literal) => {{
                let cname = CString::new($name).unwrap();
                let p = unsafe { dlsym(handle, cname.as_ptr()) };
                if p.is_null() {
                    let msg = format!("{} 已装载但符号缺失：{}", egl_lib, $name);
                    if let Ok(mut g) = LOAD_DIAG.lock() {
                        *g = Some(msg.clone());
                    }
                    log(&msg);
                    unsafe { dlclose_ptr(handle) };
                    return Err(msg);
                }
                unsafe { std::mem::transmute::<*mut c_void, _>(p) }
            }};
        }
        let api = IosEglApi {
            get_display: sym!("eglGetDisplay"),
            initialize: sym!("eglInitialize"),
            choose_config: sym!("eglChooseConfig"),
            get_configs: sym!("eglGetConfigs"),
            get_config_attrib: sym!("eglGetConfigAttrib"),
            bind_api: sym!("eglBindAPI"),
            create_context: sym!("eglCreateContext"),
            create_window_surface: sym!("eglCreateWindowSurface"),
            create_pbuffer_surface: sym!("eglCreatePbufferSurface"),
            make_current: sym!("eglMakeCurrent"),
            destroy_surface: sym!("eglDestroySurface"),
            destroy_context: sym!("eglDestroyContext"),
            terminate: sym!("eglTerminate"),
            swap_buffers: sym!("eglSwapBuffers"),
            swap_interval: sym!("eglSwapInterval"),
            get_error: sym!("eglGetError"),
        };
        // 并发装载竞态：后到者落败（首次成功者占坑即语义正确）
        IS_DESKTOP_GL.store(is_desktop_gl_pack(pack_id, egl_lib), Ordering::Release);
        let _ = RENDERER_API.set(api);
        if let Ok(mut g) = LOAD_DIAG.lock() {
            *g = None;
        }
        log(&format!("渲染器 EGL 就绪：{pack_id}（{egl_lib}）"));
        Ok(())
    }

    unsafe fn dlclose_ptr(handle: *mut c_void) {
        unsafe extern "C" {
            fn dlclose(handle: *mut c_void) -> c_int;
        }
        unsafe { dlclose(handle) };
    }

    fn api() -> Option<&'static IosEglApi> {
        RENDERER_API.get()
    }

    fn display() -> Option<EglDisplay> {
        EGL_DISPLAY
            .lock()
            .ok()
            .and_then(|g| g.map(|v| v as EglDisplay))
    }

    // -----------------------------------------------------------------------
    // pojav* 函数表（iOS 版；符号名与 Android bridge.rs 完全一致）
    // -----------------------------------------------------------------------

    /// `int pojavInit(void)` —— glfwInit。
    /// 流程：等 Surface（最多 8s，同 Android 旋转窗口期语义）→ 装载渲染器
    /// dylib（显式 quartz_bridge_ios_load_renderer 已成功则跳过；否则按
    /// POJAV_RENDERER env 兜底，基目录 = QUARTZ_JRES_ROOT 的父目录，见
    /// ios_renderer_base_dir）→ eglGetDisplay + eglInitialize。
    /// 恒返 1（与 Pojav/Android 一致；失败细节已写日志，MC 会再报错）。
    #[export_name = "pojavInit"]
    pub extern "C" fn pojav_init() -> c_int {
        let mut ok = false;
        guard!({
            let s = state();
            let mut w = s.surface_w.load(Ordering::Acquire);
            let mut h = s.surface_h.load(Ordering::Acquire);
            // 旋转/首次进入的 Surface 空档等待（8s 窗口期，同 bridge.rs）
            for i in 0..160 {
                if w > 0 && h > 0 {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
                w = s.surface_w.load(Ordering::Acquire);
                h = s.surface_h.load(Ordering::Acquire);
                if i % 40 == 39 {
                    log("pojavInit：仍在等待 GameSurfaceView…（8s 窗口期已过 2s）");
                }
            }
            if w > 0 && h > 0 {
                s.saved_w.store(w, Ordering::Release);
                s.saved_h.store(h, Ordering::Release);
                s.upd_monitor.store(true, Ordering::Release);
                s.monitor_consumed.store(false, Ordering::Release);
            } else {
                log("pojavInit：等待 GameSurfaceView 超时（8s），以无窗口模式继续");
            }

            // 渲染器装载：显式入口（quartz_bridge_ios_load_renderer，ObjC 在
            // launch 前调）优先；未装载则按 POJAV_RENDERER env 兜底。
            if api().is_none() {
                let renderer = std::env::var("POJAV_RENDERER")
                    .ok()
                    .filter(|v| !v.trim().is_empty())
                    .unwrap_or_else(|| "ios-mobilegl-moltenvk".into());
                let base = ios_renderer_base_dir();
                log(&format!(
                    "pojavInit：显式装载未见效，兜底装载渲染器 {renderer}（base={base}）"
                ));
                if let Err(e) = load_renderer(&base, &renderer) {
                    log(&format!("pojavInit：渲染器装载失败：{e}"));
                }
            }
            if let Some(a) = api() {
                let d = unsafe { (a.get_display)(EGL_DEFAULT_DISPLAY) };
                if d != EGL_NO_DISPLAY
                    && unsafe { (a.initialize)(d, std::ptr::null_mut(), std::ptr::null_mut()) }
                        == EGL_TRUE
                {
                    *EGL_DISPLAY.lock().unwrap() = Some(d as usize);
                    log("EGL 桥就绪（iOS 渲染器 dylib）");
                    ok = true;
                } else {
                    let err = unsafe { (a.get_error)() };
                    log(&format!("EGL 初始化失败：{err:#06x}"));
                }
            }
            log(&format!(
                "pojavInit：窗口 {w}x{h}，surface_layer={:p}",
                s.surface_layer.load(Ordering::Acquire)
            ));
        });
        if ok {
            1
        } else {
            1
        } // 与 Pojav 一致恒返 1
    }

    /// iOS 渲染器基目录：QUARTZ_JRES_ROOT（= <game_root>/jres，shell
    /// init_storage 注入）的父目录 —— 渲染器与 JVM pack 同居 runtime 根
    ///（paths::install_dir = runtime_dir()/renderers/<id>，目录约定与 Android
    /// 一致）。显式 C ABI（quartz_bridge_ios_load_renderer 传参）不受此兜底约束。
    fn ios_renderer_base_dir() -> String {
        if let Ok(jres) = std::env::var("QUARTZ_JRES_ROOT") {
            if !jres.trim().is_empty() {
                let p = PathBuf::from(&jres);
                if let Some(parent) = p.parent() {
                    return parent.to_string_lossy().into_owned();
                }
            }
        }
        String::new()
    }

    /// `void* pojavCreateContext(void* share)` —— nglfwCreateContext。
    ///
    /// config 选择保留 Quartz 回退阶梯（Android 八档史实见 bridge.rs；
    /// iOS 渲染器实机属性支持未知，先落 ES2 完整 / ES3 完整 / 空属性三档 +
    /// eglGetConfigs 扫描兜底，实机落地后按行为扩充）。
    #[export_name = "pojavCreateContext"]
    pub extern "C" fn pojav_create_context(share: *mut c_void) -> *mut c_void {
        let mut result: *mut c_void = std::ptr::null_mut();
        guard!({
            let s = state();
            let Some(a) = api() else {
                log("pojavCreateContext：渲染器 dylib 未装载");
                return;
            };
            let Some(display) = display() else {
                log("pojavCreateContext：EGL 未初始化");
                return;
            };
            struct Ladder {
                attrs: [i32; 16],
                es_bit: i32,
            }
            let desktop_gl = IS_DESKTOP_GL.load(Ordering::Acquire);
            const A_GL: i32 = EGL_OPENGL_BIT;
            const A_ES2: i32 = EGL_OPENGL_ES2_BIT;
            const A_ES3: i32 = EGL_OPENGL_ES3_BIT;
            let make_ladder = |bit: i32| Ladder {
                attrs: [
                    EGL_BLUE_SIZE,
                    8,
                    EGL_GREEN_SIZE,
                    8,
                    EGL_RED_SIZE,
                    8,
                    EGL_ALPHA_SIZE,
                    8,
                    EGL_DEPTH_SIZE,
                    24,
                    EGL_SURFACE_TYPE,
                    EGL_WINDOW_BIT | EGL_PBUFFER_BIT,
                    EGL_RENDERABLE_TYPE,
                    bit,
                    EGL_NONE,
                    0,
                ],
                es_bit: bit,
            };
            let ladders = if desktop_gl {
                [
                    // #0 Desktop GL 3.3 Core（MobileGL / Mithril 主路径，对齐 Prisma gl_init_context）
                    make_ladder(A_GL),
                    // #1 ES3 回退
                    make_ladder(A_ES3),
                    // #2 ES2 回退
                    make_ladder(A_ES2),
                    // #3 空属性兜底
                    Ladder {
                        attrs: [EGL_NONE, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
                        es_bit: A_GL,
                    },
                ]
            } else {
                [
                    // #0 ES2 完整：RGBA8888 + 深度 24 + WINDOW|PBUFFER
                    make_ladder(A_ES2),
                    // #1 ES3 完整
                    make_ladder(A_ES3),
                    // #2 ES3 再兜底
                    make_ladder(A_ES3),
                    // #3 空属性（spec 合规形态，任何实现必须接受）
                    Ladder {
                        attrs: [EGL_NONE, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
                        es_bit: A_ES3,
                    },
                ]
            };
            let mut config: EglConfig = std::ptr::null_mut();
            let mut matched_es_bit: i32 = 0;
            let mut matched_tier: i32 = -1;
            for (tier, lad) in ladders.iter().enumerate() {
                let mut num_configs: i32 = 0;
                let rc = unsafe {
                    (a.choose_config)(
                        display,
                        lad.attrs.as_ptr(),
                        std::ptr::null_mut(),
                        0,
                        &mut num_configs,
                    )
                };
                if rc == EGL_TRUE && num_configs > 0 {
                    let mut got: i32 = 0;
                    unsafe {
                        (a.choose_config)(display, lad.attrs.as_ptr(), &mut config, 1, &mut got);
                    }
                    matched_es_bit = lad.es_bit;
                    matched_tier = tier as i32;
                    if tier > 0 {
                        log(&format!(
                            "eglChooseConfig：使用回退阶梯 #{tier}（configs={num_configs}）"
                        ));
                    }
                    break;
                }
                let err = unsafe { (a.get_error)() };
                log(&format!(
                    "eglChooseConfig 阶梯 #{tier} 未命中：rc={rc} configs={num_configs} err={err:#06x}"
                ));
            }
            if config.is_null() {
                // 全阶梯未命中：eglGetConfigs 扫描兜底（选首个「可渲染 ES2/ES3 且
                // 支持窗口表面」的 config —— Android v9 扫描语义同款，盲目取第一
                // 个常踩 renderable=0 的无语义项）。
                log("eglChooseConfig 全阶梯未命中，eglGetConfigs 兜底");
                let mut num_configs: i32 = 0;
                if unsafe { (a.get_configs)(display, std::ptr::null_mut(), 0, &mut num_configs) }
                    == EGL_TRUE
                    && num_configs > 0
                {
                    let n = num_configs.min(64) as usize;
                    let mut buf: Vec<EglConfig> = vec![std::ptr::null_mut(); n];
                    let mut got: i32 = 0;
                    unsafe { (a.get_configs)(display, buf.as_mut_ptr(), n as i32, &mut got) };
                    for cfg in buf.iter().take(got.max(0) as usize) {
                        if cfg.is_null() {
                            continue;
                        }
                        let mut renderable: i32 = 0;
                        let mut surface_bits: i32 = 0;
                        unsafe {
                            (a.get_config_attrib)(
                                display,
                                *cfg,
                                EGL_RENDERABLE_TYPE,
                                &mut renderable,
                            );
                            (a.get_config_attrib)(
                                display,
                                *cfg,
                                EGL_SURFACE_TYPE,
                                &mut surface_bits,
                            );
                        }
                        let wanted_bits = if desktop_gl {
                            EGL_OPENGL_BIT | EGL_OPENGL_ES3_BIT | EGL_OPENGL_ES2_BIT
                        } else {
                            EGL_OPENGL_ES3_BIT | EGL_OPENGL_ES2_BIT
                        };
                        if renderable & wanted_bits != 0
                            && surface_bits & EGL_WINDOW_BIT != 0
                        {
                            config = *cfg;
                            matched_es_bit = renderable;
                            matched_tier = -2;
                            break;
                        }
                    }
                }
            }
            if config.is_null() {
                let err = unsafe { (a.get_error)() };
                log(&format!(
                    "eglChooseConfig 失败：{err:#06x}（含 eglGetConfigs 兜底仍无 config）"
                ));
                return;
            }

            let use_desktop_api = desktop_gl && (matched_es_bit & EGL_OPENGL_BIT != 0);
            unsafe {
                (a.bind_api)(if use_desktop_api {
                    EGL_OPENGL_API
                } else {
                    EGL_OPENGL_ES_API
                })
            };

            // 共享上下文（share 句柄查表，同 Android）
            let share_ctx = if share.is_null() {
                EGL_NO_CONTEXT
            } else {
                s.windows
                    .lock()
                    .unwrap()
                    .get(&(share as usize))
                    .map(|w| w.context.get())
                    .unwrap_or(EGL_NO_CONTEXT)
            };
            let es = std::env::var("LIBGL_ES")
                .ok()
                .and_then(|v| v.trim().parse::<i32>().ok())
                .filter(|v| (1..=3).contains(v))
                .unwrap_or(if matched_es_bit & EGL_OPENGL_ES3_BIT != 0 {
                    3
                } else {
                    2
                });
            let desktop_ctx_attrs = [
                EGL_CONTEXT_MAJOR_VERSION,
                3,
                EGL_CONTEXT_MINOR_VERSION,
                3,
                EGL_CONTEXT_OPENGL_PROFILE_MASK,
                EGL_CONTEXT_OPENGL_CORE_PROFILE_BIT,
                EGL_NONE,
            ];
            let es_ctx_attrs = [EGL_CONTEXT_CLIENT_VERSION, es, EGL_NONE, 0, 0, 0, 0];
            let ctx_attrs_ptr = if use_desktop_api {
                desktop_ctx_attrs.as_ptr()
            } else {
                es_ctx_attrs.as_ptr()
            };
            let context =
                unsafe { (a.create_context)(display, config, share_ctx, ctx_attrs_ptr) };
            if context == EGL_NO_CONTEXT {
                let err = unsafe { (a.get_error)() };
                log(&format!(
                    "eglCreateContext 失败：{err:#06x}（desktop={use_desktop_api} client_version={es}）"
                ));
                return;
            }
            let bundle = Arc::new(RenderWindow {
                state: std::cell::Cell::new(STATE_ALIVE),
                config: std::cell::Cell::new(config),
                context: std::cell::Cell::new(context),
                surface: std::cell::Cell::new(std::ptr::null_mut()),
                native_layer: std::cell::Cell::new(std::ptr::null_mut()),
                is_pbuffer: std::cell::Cell::new(false),
            });
            let handle = Arc::as_ptr(&bundle) as usize;
            s.windows.lock().unwrap().insert(handle, bundle);
            let api_label = if use_desktop_api {
                "DesktopGL3.3".to_string()
            } else {
                format!("GLES{es}")
            };
            log(&format!(
                "pojavCreateContext：窗口 {handle:#x}（{api_label}，阶梯#{matched_tier}，renderable={matched_es_bit:#06x}）"
            ));
            result = handle as *mut c_void;
        });
        result
    }

    /// `void* pojavGetCurrentContext(void)`。
    #[export_name = "pojavGetCurrentContext"]
    pub extern "C" fn pojav_get_current_context() -> *mut c_void {
        let cur = CURRENT_WINDOW.with(|c| c.get());
        if cur == 0 {
            std::ptr::null_mut()
        } else {
            cur as *mut c_void
        }
    }

    /// 主窗口 EGLSurface 创建/换绑：native window = 注册的 CAMetalLayer
    ///（EGL on IOSurface 经渲染器呈现，方案 §4「EGL 挂 IOSurface」的落点）。
    fn swap_to_registered_layer(
        bundle: &Arc<RenderWindow>,
        a: &IosEglApi,
        display: EglDisplay,
        width: i32,
        height: i32,
    ) {
        if !bundle.surface.get().is_null() {
            unsafe { (a.destroy_surface)(display, bundle.surface.get()) };
            bundle.surface.set(std::ptr::null_mut());
        }
        let layer = bundle.native_layer.get();
        if !layer.is_null() {
            bundle.is_pbuffer.set(false);
            log(&format!("eglCreateWindowSurface 开始：layer={layer:p}"));
            // MobileGL does not infer the surface size from CAMetalLayer; Prisma
            // always passes EGL_WIDTH/EGL_HEIGHT for the MobileGL renderer.
            // ANGLE (libEGL.dylib, used by ios-nggl4es) strictly enforces EGL 1.5
            // and rejects EGL_WIDTH/EGL_HEIGHT on window surfaces with EGL_BAD_ATTRIBUTE (0x3004),
            // so retry with [EGL_NONE] when that happens.
            let attrs = [EGL_WIDTH, width.max(1), EGL_HEIGHT, height.max(1), EGL_NONE];
            let mut surface = unsafe {
                (a.create_window_surface)(
                    display,
                    bundle.config.get(),
                    layer,
                    attrs.as_ptr(),
                )
            };
            if surface.is_null() {
                let err = unsafe { (a.get_error)() };
                if err == 0x3004 {
                    let empty_attrs = [EGL_NONE];
                    surface = unsafe {
                        (a.create_window_surface)(
                            display,
                            bundle.config.get(),
                            layer,
                            empty_attrs.as_ptr(),
                        )
                    };
                    if !surface.is_null() {
                        log(&format!(
                            "eglCreateWindowSurface 降级空属性成功（ANGLE）：surface={surface:p}"
                        ));
                    } else {
                        let err2 = unsafe { (a.get_error)() };
                        log(&format!(
                            "eglCreateWindowSurface 失败（含空属性重试）：{err:#06x} -> {err2:#06x}"
                        ));
                    }
                } else {
                    log(&format!("eglCreateWindowSurface 失败：{err:#06x}"));
                }
            } else {
                log(&format!("eglCreateWindowSurface 成功：surface={surface:p}"));
            }
            bundle.surface.set(surface);
        } else {
            // 无注册层：1x1 pbuffer 兜底（丢帧输出，层注册后自动恢复 ——
            // 与 Android 无新 Surface 时同语义）
            log("无注册 CAMetalLayer，切 1x1 pbuffer 兜底（丢帧输出）");
            let pbuf_attrs = [EGL_WIDTH, 1, EGL_HEIGHT, 1, EGL_NONE];
            bundle.surface.set(unsafe {
                (a.create_pbuffer_surface)(display, bundle.config.get(), pbuf_attrs.as_ptr())
            });
            bundle.is_pbuffer.set(true);
        }
    }


    // 对齐 Prisma2 egl_bridge.m（Task204/208/211）：libgl4eszl2.dylib 以
    // -DNO_INIT_CONSTRUCTOR 构建，不会在 dlopen 时自动跑 initialize_gl4es()；
    // 必须在真实 EGL 上下文 current 后：① 用 set_getprocaddress 将 gl*/egl*
    // 钉死在包内 ANGLE Frameworks（绝不回落到系统 /usr/lib/libGLESv2 导致
    // 无上下文 NULL 崩溃）；② 显式调用 initialize_gl4es() 完成硬件能力探测。
    static GL4ES_BOOT_DONE: std::sync::atomic::AtomicBool =
        std::sync::atomic::AtomicBool::new(false);
    static GL4ES_GLES2_HANDLE: std::sync::atomic::AtomicPtr<c_void> =
        std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());
    static GL4ES_EGL_HANDLE: std::sync::atomic::AtomicPtr<c_void> =
        std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());
    static GL4ES_EGPA_PTR: std::sync::atomic::AtomicPtr<c_void> =
        std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());
    static GL4ES_FLUSH_PTR: std::sync::atomic::AtomicPtr<c_void> =
        std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

    extern "C" fn gl4es_angle_proc_resolver(name: *const std::ffi::c_char) -> *mut c_void {
        if name.is_null() {
            return std::ptr::null_mut();
        }
        let s = unsafe { std::ffi::CStr::from_ptr(name) }.to_bytes();
        if s.starts_with(b"gl") {
            let gles = GL4ES_GLES2_HANDLE.load(Ordering::Acquire);
            if !gles.is_null() {
                let p = unsafe { libc::dlsym(gles, name) };
                if !p.is_null() {
                    return p;
                }
            }
            let egpa = GL4ES_EGPA_PTR.load(Ordering::Acquire);
            if !egpa.is_null() {
                let f: extern "C" fn(*const std::ffi::c_char) -> *mut c_void =
                    unsafe { std::mem::transmute(egpa) };
                let p = f(name);
                if !p.is_null() {
                    return p;
                }
            }
            // 绝不回落 RTLD_DEFAULT（会命中 iOS 系统 /usr/lib/libGLESv2 无上下文镜像）
            return std::ptr::null_mut();
        }
        if s.starts_with(b"egl") {
            let egl = GL4ES_EGL_HANDLE.load(Ordering::Acquire);
            if !egl.is_null() {
                let p = unsafe { libc::dlsym(egl, name) };
                if !p.is_null() {
                    return p;
                }
            }
        }
        unsafe { libc::dlsym(libc::RTLD_DEFAULT, name) }
    }

    fn boot_gl4eszl2_if_needed() {
        if GL4ES_BOOT_DONE.load(Ordering::Acquire) {
            return;
        }
        let renderer = std::env::var("POJAV_RENDERER").unwrap_or_default();
        if renderer != "ios-nggl4es" {
            return;
        }
        // 查找已加载的 libgl4eszl2.dylib（LWJGL 加载后或通过 rpath/绝对路径）
        let mut g4_handle: *mut c_void = std::ptr::null_mut();
        let mut candidates: Vec<String> = vec![
            "@rpath/libgl4eszl2.dylib".into(),
            "libgl4eszl2.dylib".into(),
        ];
        if let Ok(gl_path) = std::env::var("QUARTZ_IOS_GL_LIB") {
            if !gl_path.is_empty() {
                candidates.insert(0, gl_path);
            }
        }
        for c in &candidates {
            if let Ok(cs) = CString::new(c.as_str()) {
                let h = unsafe { libc::dlopen(cs.as_ptr(), libc::RTLD_NOW | libc::RTLD_NOLOAD | libc::RTLD_GLOBAL) };
                if !h.is_null() {
                    g4_handle = h;
                    break;
                }
            }
        }
        if g4_handle.is_null() {
            // LWJGL 尚未 dlopen libgl4eszl2.dylib 时延后到下一次 pojavMakeCurrent
            return;
        }
        if GL4ES_GLES2_HANDLE.load(Ordering::Acquire).is_null() {
            for p in [
                "@executable_path/Frameworks/libGLESv2.framework/libGLESv2",
                "@rpath/libGLESv2.framework/libGLESv2",
            ] {
                if let Ok(cs) = CString::new(p) {
                    let h = unsafe { libc::dlopen(cs.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
                    if !h.is_null() {
                        GL4ES_GLES2_HANDLE.store(h, Ordering::Release);
                        break;
                    }
                }
            }
        }
        if GL4ES_EGL_HANDLE.load(Ordering::Acquire).is_null() {
            for p in [
                "@executable_path/Frameworks/libEGL.framework/libEGL",
                "@rpath/libEGL.framework/libEGL",
            ] {
                if let Ok(cs) = CString::new(p) {
                    let h = unsafe { libc::dlopen(cs.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
                    if !h.is_null() {
                        GL4ES_EGL_HANDLE.store(h, Ordering::Release);
                        let egpa = unsafe { libc::dlsym(h, c"eglGetProcAddress".as_ptr()) };
                        if !egpa.is_null() {
                            GL4ES_EGPA_PTR.store(egpa, Ordering::Release);
                        }
                        break;
                    }
                }
            }
        }
        let sgpa = unsafe { libc::dlsym(g4_handle, c"set_getprocaddress".as_ptr()) };
        if !sgpa.is_null() {
            let f: extern "C" fn(extern "C" fn(*const std::ffi::c_char) -> *mut c_void) =
                unsafe { std::mem::transmute(sgpa) };
            f(gl4es_angle_proc_resolver);
        }
        let flush_fn = unsafe {
            let p = libc::dlsym(g4_handle, c"gl4es_glFlush".as_ptr());
            if !p.is_null() { p } else { libc::dlsym(g4_handle, c"glFlush".as_ptr()) }
        };
        if !flush_fn.is_null() {
            GL4ES_FLUSH_PTR.store(flush_fn, Ordering::Release);
        }
        let init_fn = unsafe { libc::dlsym(g4_handle, c"initialize_gl4es".as_ptr()) };
        if !init_fn.is_null() {
            let f: extern "C" fn() = unsafe { std::mem::transmute(init_fn) };
            f();
            GL4ES_BOOT_DONE.store(true, Ordering::Release);
            log("gl4eszl2：已在真实 EGL 上下文完成 set_getprocaddress + initialize_gl4es()");
        }
    }

    /// `void pojavMakeCurrent(void* window)`。
    #[export_name = "pojavMakeCurrent"]
    pub extern "C" fn pojav_make_current(window: *mut c_void) {
        guard!({
            let s = state();
            if window.is_null() {
                if let (Some(a), Some(display)) = (api(), display()) {
                    unsafe {
                        (a.make_current)(display, EGL_NO_SURFACE, EGL_NO_SURFACE, EGL_NO_CONTEXT)
                    };
                }
                CURRENT_WINDOW.with(|c| c.set(0));
                return;
            }
            let handle = window as usize;
            let Some(bundle) = s.windows.lock().unwrap().get(&handle).cloned() else {
                return;
            };
            let Some(a) = api() else { return };
            let Some(display) = display() else { return };
            let mut first_main = false;
            {
                let mut main_slot = s.main_window.lock().unwrap();
                if main_slot.is_none() {
                    *main_slot = Some(handle);
                    first_main = true;
                    bundle
                        .native_layer
                        .set(s.surface_layer.load(Ordering::Acquire));
                    log(&format!("主窗口 bundle = {handle:#x}"));
                }
            }
            if bundle.surface.get().is_null() {
                log(&format!(
                    "pojavMakeCurrent：首帧建 surface（layer={:p}）",
                    bundle.native_layer.get()
                ));
                swap_to_registered_layer(
                    &bundle,
                    a,
                    display,
                    s.surface_w.load(Ordering::Acquire),
                    s.surface_h.load(Ordering::Acquire),
                );
            }
            log("pojavMakeCurrent：eglMakeCurrent 开始");
            if unsafe {
                (a.make_current)(
                    display,
                    bundle.surface.get(),
                    bundle.surface.get(),
                    bundle.context.get(),
                )
            } == EGL_TRUE
            {
                CURRENT_WINDOW.with(|c| c.set(handle));
                log(&format!("pojavMakeCurrent：成功（首帧={first_main}）"));
                boot_gl4eszl2_if_needed();
            } else {
                let err = unsafe { (a.get_error)() };
                log(&format!(
                    "eglMakeCurrent 失败：{err:#06x}（首帧={first_main}）"
                ));
                if first_main {
                    s.main_window.lock().unwrap().take();
                }
            }
        });
    }

    /// `void pojavSwapBuffers(void* window)`。
    #[export_name = "pojavSwapBuffers"]
    pub extern "C" fn pojav_swap_buffers(_window: *mut c_void) {
        static SWAP_COUNT: AtomicU32 = AtomicU32::new(0);
        guard!({
            let n = SWAP_COUNT.fetch_add(1, Ordering::Relaxed);
            if n < 3 || n == 9 || n == 59 || (n > 0 && n % 600 == 0) {
                log(&format!("pojavSwapBuffers：第 {} 次", n + 1));
            }
            let s = state();
            let Some(a) = api() else { return };
            let Some(display) = display() else { return };
            let handle = CURRENT_WINDOW.with(|c| c.get());
            if handle == 0 {
                return;
            }
            let Some(bundle) = s.windows.lock().unwrap().get(&handle).cloned() else {
                return;
            };
            // NEW_WINDOW 换绑（resize：ObjC set_surface 更新层/尺寸 → 标记 →
            // 渲染线程本帧安全换绑，语义同 Android surfaceChanged）
            if bundle.state.get() == STATE_NEW_WINDOW {
                unsafe {
                    (a.make_current)(display, EGL_NO_SURFACE, EGL_NO_SURFACE, EGL_NO_CONTEXT)
                };
                bundle
                    .native_layer
                    .set(s.surface_layer.load(Ordering::Acquire));
                swap_to_registered_layer(
                    &bundle,
                    a,
                    display,
                    s.surface_w.load(Ordering::Acquire),
                    s.surface_h.load(Ordering::Acquire),
                );
                unsafe {
                    (a.make_current)(
                        display,
                        bundle.surface.get(),
                        bundle.surface.get(),
                        bundle.context.get(),
                    )
                };
                bundle.state.set(STATE_ALIVE);
            }
            if bundle.is_pbuffer.get() {
                return; // pbuffer 兜底：丢帧输出
            }
            if bundle.surface.get().is_null() {
                if n < 3 {
                    log("pojavSwapBuffers：surface 为空，跳过");
                }
                return;
            }
            // gl4eszl2 批处理绘制在调用 glFlush 后才提交给底层 ANGLE GLES，
            // 直接调 ANGLE eglSwapBuffers 会导致未冲刷而黑屏。
            let flush_ptr = GL4ES_FLUSH_PTR.load(Ordering::Acquire);
            if !flush_ptr.is_null() {
                let flush_fn: extern "C" fn() = unsafe { std::mem::transmute(flush_ptr) };
                flush_fn();
            }
            let swap_rc = unsafe { (a.swap_buffers)(display, bundle.surface.get()) };
            if n < 3 {
                log(&format!(
                    "pojavSwapBuffers：eglSwapBuffers rc={swap_rc} err={:#06x}",
                    unsafe { (a.get_error)() }
                ));
            }
            if swap_rc == 0
                && unsafe { (a.get_error)() } == EGL_BAD_SURFACE
            {
                log("EGL surface 失效（resize/层更换），重绑注册层");
                unsafe {
                    (a.make_current)(display, EGL_NO_SURFACE, EGL_NO_SURFACE, EGL_NO_CONTEXT)
                };
                swap_to_registered_layer(
                    &bundle,
                    a,
                    display,
                    s.surface_w.load(Ordering::Acquire),
                    s.surface_h.load(Ordering::Acquire),
                );
                unsafe {
                    (a.make_current)(
                        display,
                        bundle.surface.get(),
                        bundle.surface.get(),
                        bundle.context.get(),
                    )
                };
            }
        });
    }

    /// `void pojavSwapInterval(int)` —— 帧率解锁三层为 M-i3（Java 选项 /
    /// eglSwapInterval(0) / glfwSwapInterval 拦截），当前按请求直传渲染器。
    #[export_name = "pojavSwapInterval"]
    pub extern "C" fn pojav_swap_interval(interval: c_int) {
        guard!({
            if let (Some(a), Some(display)) = (api(), display()) {
                unsafe { (a.swap_interval)(display, interval) };
            }
        });
    }

    /// `void pojavSetWindowHint(int, int)` —— hint 全部 Java 侧消化。
    #[export_name = "pojavSetWindowHint"]
    pub extern "C" fn pojav_set_window_hint(_hint: c_int, _value: c_int) {}

    /// `void pojavTerminate(void)`。
    #[export_name = "pojavTerminate"]
    pub extern "C" fn pojav_terminate() {
        guard!({
            let s = state();
            s.input_ready.store(false, Ordering::Release);
            if let (Some(a), Some(display)) = (api(), display()) {
                unsafe {
                    (a.make_current)(display, EGL_NO_SURFACE, EGL_NO_SURFACE, EGL_NO_CONTEXT)
                };
                let mut windows = s.windows.lock().unwrap();
                for (_, bundle) in windows.iter() {
                    if !bundle.surface.get().is_null() {
                        unsafe { (a.destroy_surface)(display, bundle.surface.get()) };
                    }
                    unsafe { (a.destroy_context)(display, bundle.context.get()) };
                }
                windows.clear();
                s.main_window.lock().unwrap().take();
                unsafe { (a.terminate)(display) };
            }
            *EGL_DISPLAY.lock().unwrap() = None;
            log("pojavTerminate 完成");
        });
    }

    /// `void pojavStartPumping(void)` —— 快照队列（语义同 Android）。
    #[export_name = "pojavStartPumping"]
    pub extern "C" fn pojav_start_pumping() {
        let s = state();
        let mut queue = s.queue.lock().unwrap();
        let mut pump = s.pump_buf.lock().unwrap();
        pump.clear();
        std::mem::swap(&mut *queue, &mut *pump);
    }

    /// `void pojavPumpEvents(void* window)`。
    ///
    /// iOS 边界（诚实声明）：本帧事件消费 + 光标状态更新与 Android 一致；
    /// 「事件 → Java GLFW 回调」的派发链（CallbackBridge 直调 / 回调对象反查）
    /// 依赖 jar 侧类布局与 rt_vm 时序 —— iOS jar natives 对齐（实机）后接
    /// bridge.rs pump_dispatch 同款直调实现，此前事件在消费后丢弃（防堆积）。
    /// MC 侧 GLFW 输入在补丁 jar 的 C 层蹦床路径（Prisma javastub 谱系）下
    /// 不经本派发，由 natives 直读 state（cursor 等）—— 两条路径的实机判别
    /// 属 jar 对齐工作。
    #[export_name = "pojavPumpEvents"]
    pub extern "C" fn pojav_pump_events(window: *mut c_void) {
        guard!({
            static PUMP_LOGGED: AtomicBool = AtomicBool::new(false);
            let s = state();
            // lwjgl-ios.jar 的 glfwPollEvents 直调 pojavPumpEvents 而不调 pojavStartPumping，
            // 因此此处必须同时消费 pump_buf 与 queue，避免事件永久滞留 queue。
            let mut events: Vec<IosEvent> = std::mem::take(&mut *s.pump_buf.lock().unwrap());
            {
                let mut q = s.queue.lock().unwrap();
                if !q.is_empty() {
                    events.append(&mut *q);
                }
            }
            let win = window as usize as jlong;
            // iOS 上严格走 JNI CallVoidMethodA 直调 Java 回调对象（Callback.get 反查），
            // 绝不把 LWJGL libffi 闭包指针强转 C 函数指针调用（W^X 移动端必崩/失效）。
            if s.upd_mouse.swap(false, Ordering::AcqRel) {
                let (cx, cy) = *s.cursor.lock().unwrap();
                let args = [jvalue { j: win }, jvalue { d: cx }, jvalue { d: cy }];
                unsafe { invoke_direct(&s.cb_cursor_pos_obj, &s.mid_cursor_pos, &args) };
            }
            if s.upd_monitor.swap(false, Ordering::AcqRel) {
                let w = s.saved_w.load(Ordering::Acquire);
                let h = s.saved_h.load(Ordering::Acquire);
                if w > 0 && h > 0 {
                    let args = [jvalue { j: win }, jvalue { i: w }, jvalue { i: h }];
                    unsafe { invoke_direct(&s.cb_window_size_obj, &s.mid_window_size, &args) };
                    unsafe {
                        invoke_direct(&s.cb_framebuffer_size_obj, &s.mid_framebuffer_size, &args)
                    };
                    s.monitor_consumed.store(true, Ordering::Release);
                }
            }
            if !events.is_empty() && !PUMP_LOGGED.swap(true, Ordering::Relaxed) {
                log(&format!(
                    "pump：首次派发 {} 条事件（mouse_obj={:?} key_obj={:?} cursor_obj={:?} rt_vm={:?}）",
                    events.len(),
                    s.cb_mouse_button_obj.load(Ordering::Acquire),
                    s.cb_key_obj.load(Ordering::Acquire),
                    s.cb_cursor_pos_obj.load(Ordering::Acquire),
                    s.rt_vm.load(Ordering::Acquire),
                ));
            }
            for ev in events {
                match ev.typ {
                    EVENT_TYPE_MOUSE_BUTTON => {
                        let args = [
                            jvalue { j: win },
                            jvalue { i: ev.i1 },
                            jvalue { i: ev.i2 },
                            jvalue { i: ev.i3 },
                        ];
                        unsafe { invoke_direct(&s.cb_mouse_button_obj, &s.mid_mouse_button, &args) };
                    }
                    EVENT_TYPE_KEY => {
                        let args = [
                            jvalue { j: win },
                            jvalue { i: ev.i1 },
                            jvalue { i: ev.i2 },
                            jvalue { i: ev.i3 },
                            jvalue { i: ev.i4 },
                        ];
                        unsafe { invoke_direct(&s.cb_key_obj, &s.mid_key, &args) };
                    }
                    EVENT_TYPE_CHAR => {
                        let args = [jvalue { j: win }, jvalue { i: ev.i1 }];
                        unsafe { invoke_direct(&s.cb_char_obj, &s.mid_char, &args) };
                    }
                    EVENT_TYPE_CHAR_MODS => {
                        let args = [jvalue { j: win }, jvalue { i: ev.i1 }, jvalue { i: ev.i2 }];
                        unsafe { invoke_direct(&s.cb_char_mods_obj, &s.mid_char_mods, &args) };
                    }
                    EVENT_TYPE_SCROLL => {
                        let args = [jvalue { j: win }, jvalue { d: ev.dx }, jvalue { d: ev.dy }];
                        unsafe { invoke_direct(&s.cb_scroll_obj, &s.mid_scroll, &args) };
                    }
                    EVENT_TYPE_CURSOR_ENTER => {
                        let args = [
                            jvalue { j: win },
                            jvalue { z: if ev.i1 != 0 { 1 } else { 0 } },
                        ];
                        unsafe { invoke_direct(&s.cb_cursor_enter_obj, &s.mid_cursor_enter, &args) };
                    }
                    _ => {}
                }
            }
        });
    }

    /// `void pojavRewindEvents(void)` —— Prisma GLFW Functions 表必需。
    /// 事件队列当前不提供倒带语义；Java 侧仅在窗口/输入重置时调用，no-op
    /// 不改变启动；后续做输入直调链时再实现。
    #[export_name = "pojavRewindEvents"]
    pub extern "C" fn pojav_rewind_events() {}

    /// `void pojavStopPumping(void)`。
    #[export_name = "pojavStopPumping"]
    pub extern "C" fn pojav_stop_pumping() {
        let s = state();
        s.pump_buf.lock().unwrap().clear();
        if s.upd_monitor.load(Ordering::Acquire) && s.monitor_consumed.load(Ordering::Acquire) {
            s.upd_monitor.store(false, Ordering::Release);
            s.monitor_consumed.store(false, Ordering::Release);
        }
    }

    // -----------------------------------------------------------------------
    // C 控制面（QuartzIosBridge.m 经同链接单元符号直调）
    // -----------------------------------------------------------------------

    /// Surface 注册（ObjC GameSurfaceView → 本桥）：CAMetalLayer 指针 + 可选
    /// IOSurface 句柄 + 像素尺寸。返回 1 = 注册成功（同时置位输入闸门）。
    ///
    /// 双向选择说明（任务契约「二选一并写清注释」）：采用 **ObjC 调 Rust 导出
    /// 符号** 方向 —— libapp.a 同链接单元，无 dlopen/dlsym；Rust 不回调 ObjC，
    /// 呈现循环（CADisplayLink）由 ObjC 侧驱动，Rust 只被 MC 渲染线程驱动。
    #[no_mangle]
    pub extern "C" fn quartz_bridge_ios_set_surface(
        layer: *mut c_void,
        iosurface: *mut c_void,
        width: c_int,
        height: c_int,
    ) -> c_int {
        let s = state();
        s.surface_layer.store(layer, Ordering::Release);
        s.surface_iosurface.store(iosurface, Ordering::Release);
        s.surface_w.store(width, Ordering::Release);
        s.surface_h.store(height, Ordering::Release);
        s.saved_w.store(width, Ordering::Release);
        s.saved_h.store(height, Ordering::Release);
        s.upd_monitor.store(true, Ordering::Release);
        s.monitor_consumed.store(false, Ordering::Release);
        // 主窗口换绑标记（已创建 context 时 resize 语义）
        let main_handle = *s.main_window.lock().unwrap();
        if let Some(handle) = main_handle {
            if let Some(bundle) = s.windows.lock().unwrap().get(&handle).cloned() {
                bundle.native_layer.set(layer);
                bundle.state.set(STATE_NEW_WINDOW);
            }
        }
        if !layer.is_null() {
            s.input_ready.store(true, Ordering::Release);
            log(&format!(
                "surface 已注册：{width}x{height}（layer={:?} iosurface={:?}，输入注入开启）",
                layer as usize, iosurface as usize
            ));
            1
        } else {
            s.input_ready.store(false, Ordering::Release);
            0
        }
    }

    /// Surface 注销（ObjC dispose）：清层 + 关输入闸门；EGL 换绑由渲染线程
    /// 下帧经 pbuffer 兜底（与 Android releaseSurface 同语义）。
    #[no_mangle]
    pub extern "C" fn quartz_bridge_ios_clear_surface() {
        let s = state();
        s.surface_layer
            .store(std::ptr::null_mut(), Ordering::Release);
        s.surface_iosurface
            .store(std::ptr::null_mut(), Ordering::Release);
        s.surface_w.store(0, Ordering::Release);
        s.surface_h.store(0, Ordering::Release);
        s.input_ready.store(false, Ordering::Release);
        log("surface 已注销（等 GameSurfaceView 重新注册）");
    }

    /// Surface 就绪（层已注册且尺寸有效）。
    #[no_mangle]
    pub extern "C" fn quartz_bridge_ios_surface_ready() -> c_int {
        let s = state();
        if !s.surface_layer.load(Ordering::Acquire).is_null()
            && s.surface_w.load(Ordering::Acquire) > 0
            && s.surface_h.load(Ordering::Acquire) > 0
        {
            1
        } else {
            0
        }
    }

    /// 渲染器 dylib 显式装载入口（ObjC quartz_ios_renderer_load 转发）。
    /// 返回 1 = 成功；0 = 失败（逐候选诊断经 quartz_bridge_ios_load_diag 读回
    /// —— 错误串带全量逐候选详情，与 v0.2.50 bridge_load_err 语义一致）。
    #[no_mangle]
    pub extern "C" fn quartz_bridge_ios_load_renderer(
        base_dir: *const c_char,
        pack_id: *const c_char,
    ) -> c_int {
        if base_dir.is_null() || pack_id.is_null() {
            return 0;
        }
        let base = unsafe { CStr::from_ptr(base_dir) }
            .to_string_lossy()
            .into_owned();
        let pack = unsafe { CStr::from_ptr(pack_id) }
            .to_string_lossy()
            .into_owned();
        match load_renderer(&base, &pack) {
            Ok(()) => 1,
            Err(e) => {
                log(&format!("quartz_bridge_ios_load_renderer：{e}"));
                0
            }
        }
    }

    /// 最近一次渲染器装载失败的 LOAD_DIAG 逐候选诊断（UTF-8 + NUL 终止；
    /// 成功后为空串）。ObjC quartz_ios_renderer_load 失败时读取，写入
    /// quartz_ios_last_error 通道回传 UI —— 「显示桥装载失败」从此可区分
    /// 缺失/拒载/符号缺失（v0.2.50 同款语义）。
    #[no_mangle]
    pub extern "C" fn quartz_bridge_ios_load_diag(out_buf: *mut c_char, out_len: c_int) -> c_int {
        let text = load_diag().unwrap_or_default();
        if !out_buf.is_null() && out_len > 0 {
            let bytes = text.as_bytes();
            let n = bytes.len().min(out_len as usize - 1);
            unsafe {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), out_buf as *mut u8, n);
                *out_buf.add(n) = 0;
            }
        }
        0
    }

    /// 游戏侧 OpenJDK VM 注入：从进程内 dyld 取 JNI_GetCreatedJavaVMs
    ///（libjvm 已被 JLI_Launch 装载，RTLD_DEFAULT dlsym 命中）—— iOS 无 ART
    /// 注入链（Android quartz_bridge_init 的 vm 参数语义），这是 iOS 版唯一
    /// JVM 获取方式。返回 1 = 已注入。
    #[no_mangle]
    pub extern "C" fn quartz_bridge_ios_attach_runtime_vm() -> c_int {
        let mut ok = 0;
        guard!({
            type GetCreatedVMs = unsafe extern "C" fn(*mut VmPtr, jint, *mut jint) -> jint;
            unsafe extern "C" {
                fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
            }
            let p = unsafe { dlsym(std::ptr::null_mut(), c"JNI_GetCreatedJavaVMs".as_ptr()) };
            if p.is_null() {
                log("attach_runtime_vm：JNI_GetCreatedJavaVMs 符号缺失（libjvm 未装载？）");
                return;
            }
            let f: GetCreatedVMs = unsafe { std::mem::transmute(p) };
            let mut vm: VmPtr = std::ptr::null_mut();
            let mut n: jint = 0;
            let rc = unsafe { f(&mut vm, 1, &mut n) };
            if rc == JNI_OK && n > 0 && !vm.is_null() {
                state().rt_vm.store(vm, Ordering::Release);
                log("attach_runtime_vm：游戏 OpenJDK 已注入（iOS 唯一 JVM）");
                ok = 1;
            } else {
                log("attach_runtime_vm：进程内无已创建 JVM（JLI_Launch 未跑或失败）");
            }
        });
        ok
    }

    // -----------------------------------------------------------------------
    // v0.2.56 JIT 门禁探测 + 动态堆上限（Prisma 实测口径移植）
    //
    // 为什么在 Rust 桥再做一份 csops 探测：QuartzIosBridge.m 已有 ObjC 版
    //（quartz_ios_cs_debugged），但壳层 launch_in_process（JLI_Launch 前
    // 唯一 Rust 链路点）只消费本 crate 的 pub 面 —— 依据 Prisma 实测结论
    //「JVM 经 dlsym pJLI_Launch 同进程启动，必须在 JLI_Launch 前探测并
    // 日志告警」，探测原语下沉到本桥，壳层启动链直接取用。
    // -----------------------------------------------------------------------

    // libSystem 直链原型（本 crate 无 libc 依赖 —— Cargo.toml 已声明移除；
    // 原型按 <sys/codesign.h> / <unistd.h> / libSystem os/proc.h 手写，
    // 不 include 头文件）：
    unsafe extern "C" {
        /// csops（libsystem_kernel）：进程 codesign flags 只读查询，
        /// 返回 0 = 成功（flags 已写入 userent）。
        fn csops(pid: i32, ops: u32, userent: *mut u32, userentlen: usize) -> i32;
        /// getpid（unistd.h；pid_t 在 iOS 上恰为 i32）。
        fn getpid() -> i32;
        /// os_proc_available_memory（libSystem，iOS 13+）：「距 jetsam 击杀
        /// 还剩多少字节」的权威读数（size_t，arm64 = u64）。
        fn os_proc_available_memory() -> u64;
        /// sysconf（unistd.h）：Darwin 返回 c_long（arm64 = i64；
        /// std::ffi::c_long 按目标自适配宽度）。
        fn sysconf(name: std::ffi::c_int) -> std::ffi::c_long;
    }

    /// <sys/codesign.h>：CS_OPS_STATUS = 读进程 flags；CS_DEBUGGED =
    /// 0x10000000（外部调试器 StikJIT/SideStore/TrollStore 附加时由内核置位）。
    const CS_OPS_STATUS: u32 = 0;
    const CS_DEBUGGED: u32 = 0x1000_0000;
    /// Apple unistd.h sysconf 名真值（与 libc crate apple 常量同源）。
    const SC_PAGESIZE: std::ffi::c_int = 29;
    const SC_PHYS_PAGES: std::ffi::c_int = 200;

    /// JIT 门禁探测（Prisma PLJITGate 实测口径）：只读 csops flags 判
    /// CS_DEBUGGED。App 端绝不自己打标志 —— iOS 无公开 API 可自授
    /// CS_DEBUGGED，授予只能来自外部调试器附加。
    pub fn ios_jit_debugged() -> bool {
        let mut flags: u32 = 0;
        // SAFETY: csops 是 libsystem_kernel 的进程内只读 syscall 封装：
        // 传 getpid() 的当前 pid、容量恰为 sizeof::<u32>() 的可写栈缓冲，
        // userentlen 与缓冲严格一致；失败返回非零且缓冲保持 0 初始化值，
        // 无指针越界、无并发副作用。
        let rc = unsafe {
            csops(
                getpid(),
                CS_OPS_STATUS,
                &mut flags,
                std::mem::size_of::<u32>(),
            )
        };
        rc == 0 && (flags & CS_DEBUGGED) != 0
    }

    /// JIT 状态行（JLI_Launch 前调用）：已解锁 → 已置位说明；未解锁 →
    /// 告警但不阻塞启动（JIT 由外部工具授予，App 端只能事后留痕）。
    /// 沿用本文件日志机制（log() 同族 stderr —— dup2 链入 launch-*.log /
    /// os_log）；[quartz-ios] 为跨层统一 grep 标签（壳层 launch://log 同
    /// 字符串复用，两侧日志可对账）。
    pub fn ios_jit_status_line() -> &'static str {
        let line: &'static str = if ios_jit_debugged() {
            "[quartz-ios] JIT 状态：CS_DEBUGGED 已置位（调试器已附加）"
        } else {
            "[quartz-ios] JIT 状态：未解锁 —— 请用 StikJIT/SideStore/TrollStore 附加调试器，否则 JVM 无法 MAP_JIT（不阻塞启动）"
        };
        eprintln!("{line}");
        line
    }

    /// 动态堆上限探测（Prisma ame141 语义）：os_proc_available_memory 与
    /// 物理内存（sysconf(_SC_PHYS_PAGES) × _SC_PAGESIZE）双口径，档位算术
    /// 见顶层 ios_dynamic_heap_xmx（host 可测）。返回
    /// Some((xmx_mb, avail_mb, phys_mb))；os_proc_available_memory 为 0
    ///（iOS < 13 / 读数不可用）时返回 None —— 调用方跳过注入，不写死。
    pub fn ios_dynamic_heap() -> Option<(u32, u64, u64)> {
        // SAFETY: os_proc_available_memory 为 libSystem 无参只读查询，
        // 无指针参数、无副作用。
        let avail_mb = unsafe { os_proc_available_memory() } / 1_048_576;
        if avail_mb == 0 {
            return None;
        }
        // SAFETY: sysconf 为只读系统配置查询；名字取 Apple unistd.h 真值，
        // 非法名返回 -1，由下方非负判断兜底，不触碰指针。
        let page: u64 = unsafe { sysconf(SC_PAGESIZE) }.max(1) as u64;
        let pages = unsafe { sysconf(SC_PHYS_PAGES) };
        let phys_mb = if pages > 0 {
            (pages as u64).saturating_mul(page) / 1_048_576
        } else {
            0
        };
        let xmx = ios_dynamic_heap_xmx(avail_mb, phys_mb);
        Some((xmx, avail_mb, phys_mb))
    }

    // ---- 输入注入（签名与 Android bridge.rs 完全一致，硬契约）----

    #[no_mangle]
    pub extern "C" fn quartz_bridge_send_cursor_pos(x: f32, y: f32) {
        let s = state();
        if !s.input_ready.load(Ordering::Acquire) {
            return;
        }
        dispatch_event(encode_cursor_pos(x, y));
    }

    #[no_mangle]
    pub extern "C" fn quartz_bridge_send_mouse_button(button: c_int, action: c_int, mods: c_int) {
        let s = state();
        if !s.input_ready.load(Ordering::Acquire) {
            return;
        }
        dispatch_event(encode_mouse_button(button, action, mods));
    }

    #[no_mangle]
    pub extern "C" fn quartz_bridge_send_key(
        key: c_int,
        scancode: c_int,
        action: c_int,
        mods: c_int,
    ) {
        let s = state();
        if !s.input_ready.load(Ordering::Acquire) {
            return;
        }
        dispatch_event(encode_key(key, scancode, action, mods));
    }

    #[no_mangle]
    pub extern "C" fn quartz_bridge_send_char(codepoint: c_int, mods: c_int) {
        let s = state();
        if !s.input_ready.load(Ordering::Acquire) {
            return;
        }
        let has_char_mods = s.cb_char_mods.load(Ordering::Acquire) != 0;
        dispatch_event(encode_char(codepoint, mods, has_char_mods));
    }

    #[no_mangle]
    pub extern "C" fn quartz_bridge_send_scroll(dx: f64, dy: f64) {
        let s = state();
        if !s.input_ready.load(Ordering::Acquire) {
            return;
        }
        dispatch_event(encode_scroll(dx, dy));
    }

    #[no_mangle]
    pub extern "C" fn quartz_bridge_send_screen_size(w: c_int, h: c_int) {
        dispatch_event(IosEvent::ints(EVENT_TYPE_WINDOW_SIZE, w, h, 0, 0));
    }

    pub(crate) static QUARTZ_IOS_GRABBED: std::sync::atomic::AtomicBool =
        std::sync::atomic::AtomicBool::new(false);

    unsafe fn ensure_cb_get_mid(env: EnvPtr) -> jmethodID {
        let s = state();
        let cached = s.cb_get_mid.load(Ordering::Acquire) as jmethodID;
        if !cached.is_null() {
            return cached;
        }
        let tbl = env_tbl(env);
        let (Some(find_cls), Some(get_smid), Some(new_gref), Some(del_lref)) = (
            tbl.FindClass,
            tbl.GetStaticMethodID,
            tbl.NewGlobalRef,
            tbl.DeleteLocalRef,
        ) else {
            return std::ptr::null_mut();
        };
        let cls = find_cls(env, c"org/lwjgl/system/Callback".as_ptr());
        if cls.is_null() {
            if let Some(clear) = tbl.ExceptionClear {
                clear(env);
            }
            return std::ptr::null_mut();
        }
        let mid = get_smid(
            env,
            cls,
            c"get".as_ptr(),
            c"(J)Lorg/lwjgl/system/CallbackI;".as_ptr(),
        );
        if mid.is_null() {
            if let Some(clear) = tbl.ExceptionClear {
                clear(env);
            }
        }
        let gcls = new_gref(env, cls);
        del_lref(env, cls);
        if !gcls.is_null() && !mid.is_null() {
            s.cb_cbcls.store(gcls as *mut c_void, Ordering::Release);
            s.cb_get_mid.store(mid as *mut c_void, Ordering::Release);
        }
        mid
    }

    unsafe fn ensure_invoke_mid(
        env: EnvPtr,
        iface: &str,
        sig: &str,
        slot: &AtomicPtr<c_void>,
    ) -> jmethodID {
        let cached = slot.load(Ordering::Acquire) as jmethodID;
        if !cached.is_null() {
            return cached;
        }
        let tbl = env_tbl(env);
        let (Some(find_cls), Some(get_mid), Some(del_lref)) =
            (tbl.FindClass, tbl.GetMethodID, tbl.DeleteLocalRef)
        else {
            return std::ptr::null_mut();
        };
        let Ok(cls_name) = CString::new(iface) else {
            return std::ptr::null_mut();
        };
        let cls = find_cls(env, cls_name.as_ptr());
        if cls.is_null() {
            if let Some(clear) = tbl.ExceptionClear {
                clear(env);
            }
            return std::ptr::null_mut();
        }
        let Ok(sig_c) = CString::new(sig) else {
            del_lref(env, cls);
            return std::ptr::null_mut();
        };
        let mid = get_mid(env, cls, c"invoke".as_ptr(), sig_c.as_ptr());
        if mid.is_null() {
            if let Some(clear) = tbl.ExceptionClear {
                clear(env);
            }
        }
        del_lref(env, cls);
        if !mid.is_null() {
            slot.store(mid as *mut c_void, Ordering::Release);
        }
        mid
    }

    unsafe fn register_callback_object(
        env: EnvPtr,
        obj_slot: &AtomicPtr<c_void>,
        mid_slot: &AtomicPtr<c_void>,
        ptr: jlong,
        iface: &str,
        sig: &str,
    ) {
        if env.is_null() {
            return;
        }
        capture_vm_from_env(env);
        let tbl = env_tbl(env);
        let old = obj_slot.swap(std::ptr::null_mut(), Ordering::AcqRel);
        if !old.is_null() {
            if let Some(del_gref) = tbl.DeleteGlobalRef {
                del_gref(env, old as jobject);
            }
        }
        if ptr == 0 {
            return;
        }
        let get_mid = ensure_cb_get_mid(env);
        if get_mid.is_null() {
            log(&format!("Callback.get 未解析（{iface}）"));
            return;
        }
        let cls = state().cb_cbcls.load(Ordering::Acquire) as jclass;
        if cls.is_null() {
            return;
        }
        let (Some(call_static), Some(new_gref), Some(del_lref)) = (
            tbl.CallStaticObjectMethodA,
            tbl.NewGlobalRef,
            tbl.DeleteLocalRef,
        ) else {
            return;
        };
        let args = [jvalue { j: ptr }];
        let obj = call_static(env, cls, get_mid, args.as_ptr());
        if let Some(check) = tbl.ExceptionCheck {
            if check(env) != 0 {
                if let Some(clear) = tbl.ExceptionClear {
                    clear(env);
                }
                log(&format!("Callback.get 调用异常（{iface}）"));
                return;
            }
        }
        if obj.is_null() {
            return;
        }
        let gref = new_gref(env, obj);
        del_lref(env, obj);
        if gref.is_null() {
            return;
        }
        let mid = ensure_invoke_mid(env, iface, sig, mid_slot);
        if mid.is_null() {
            log(&format!("invoke methodID 未解析（{iface}）"));
            if let Some(del_gref) = tbl.DeleteGlobalRef {
                del_gref(env, gref);
            }
            return;
        }
        obj_slot.store(gref as *mut c_void, Ordering::Release);
        log(&format!("回调直调就绪（{iface}）"));
    }

    unsafe fn invoke_direct(
        obj_slot: &AtomicPtr<c_void>,
        mid_slot: &AtomicPtr<c_void>,
        args: &[jvalue],
    ) -> bool {
        let obj = obj_slot.load(Ordering::Acquire) as jobject;
        let mid = mid_slot.load(Ordering::Acquire) as jmethodID;
        if obj.is_null() || mid.is_null() {
            return false;
        }
        let Some(env) = runtime_env() else {
            return false;
        };
        let tbl = env_tbl(env);
        let Some(call) = tbl.CallVoidMethodA else {
            return false;
        };
        if let Some(check) = tbl.ExceptionCheck {
            if check(env) != 0 {
                if let Some(clear) = tbl.ExceptionClear {
                    clear(env);
                }
            }
        }
        call(env, obj, mid, args.as_ptr());
        if let Some(check) = tbl.ExceptionCheck {
            if check(env) != 0 {
                if let Some(clear) = tbl.ExceptionClear {
                    clear(env);
                }
                log("Java 回调异常已清除（iOS JNI 直调路径）");
            }
        }
        true
    }

    pub(crate) fn swap_cb_char(env: EnvPtr, ptr: jlong) -> jlong {
        let s = state();
        let prev = s.cb_char.swap(ptr as usize, Ordering::AcqRel) as jlong;
        guard!({
            unsafe {
                register_callback_object(
                    env,
                    &s.cb_char_obj,
                    &s.mid_char,
                    ptr,
                    "org/lwjgl/glfw/GLFWCharCallbackI",
                    "(JI)V",
                );
            }
        });
        prev
    }
    pub(crate) fn swap_cb_char_mods(env: EnvPtr, ptr: jlong) -> jlong {
        let s = state();
        let prev = s.cb_char_mods.swap(ptr as usize, Ordering::AcqRel) as jlong;
        guard!({
            unsafe {
                register_callback_object(
                    env,
                    &s.cb_char_mods_obj,
                    &s.mid_char_mods,
                    ptr,
                    "org/lwjgl/glfw/GLFWCharModsCallbackI",
                    "(JII)V",
                );
            }
        });
        prev
    }
    pub(crate) fn swap_cb_cursor_enter(env: EnvPtr, ptr: jlong) -> jlong {
        let s = state();
        let prev = s.cb_cursor_enter.swap(ptr as usize, Ordering::AcqRel) as jlong;
        guard!({
            unsafe {
                register_callback_object(
                    env,
                    &s.cb_cursor_enter_obj,
                    &s.mid_cursor_enter,
                    ptr,
                    "org/lwjgl/glfw/GLFWCursorEnterCallbackI",
                    "(JZ)V",
                );
            }
        });
        prev
    }
    pub(crate) fn swap_cb_cursor_pos(env: EnvPtr, ptr: jlong) -> jlong {
        let s = state();
        let prev = s.cb_cursor_pos.swap(ptr as usize, Ordering::AcqRel) as jlong;
        guard!({
            unsafe {
                register_callback_object(
                    env,
                    &s.cb_cursor_pos_obj,
                    &s.mid_cursor_pos,
                    ptr,
                    "org/lwjgl/glfw/GLFWCursorPosCallbackI",
                    "(JDD)V",
                );
            }
        });
        prev
    }
    pub(crate) fn swap_cb_framebuffer_size(env: EnvPtr, ptr: jlong) -> jlong {
        let s = state();
        let prev = s.cb_framebuffer_size.swap(ptr as usize, Ordering::AcqRel) as jlong;
        guard!({
            unsafe {
                register_callback_object(
                    env,
                    &s.cb_framebuffer_size_obj,
                    &s.mid_framebuffer_size,
                    ptr,
                    "org/lwjgl/glfw/GLFWFramebufferSizeCallbackI",
                    "(JII)V",
                );
            }
        });
        if ptr != 0 && s.saved_w.load(Ordering::Acquire) > 0 && s.saved_h.load(Ordering::Acquire) > 0 {
            s.upd_monitor.store(true, Ordering::Release);
        }
        prev
    }
    pub(crate) fn swap_cb_key(env: EnvPtr, ptr: jlong) -> jlong {
        let s = state();
        let prev = s.cb_key.swap(ptr as usize, Ordering::AcqRel) as jlong;
        guard!({
            unsafe {
                register_callback_object(
                    env,
                    &s.cb_key_obj,
                    &s.mid_key,
                    ptr,
                    "org/lwjgl/glfw/GLFWKeyCallbackI",
                    "(JIIII)V",
                );
            }
        });
        prev
    }
    pub(crate) fn swap_cb_mouse_button(env: EnvPtr, ptr: jlong) -> jlong {
        let s = state();
        let prev = s.cb_mouse_button.swap(ptr as usize, Ordering::AcqRel) as jlong;
        guard!({
            unsafe {
                register_callback_object(
                    env,
                    &s.cb_mouse_button_obj,
                    &s.mid_mouse_button,
                    ptr,
                    "org/lwjgl/glfw/GLFWMouseButtonCallbackI",
                    "(JIII)V",
                );
            }
        });
        prev
    }
    pub(crate) fn swap_cb_scroll(env: EnvPtr, ptr: jlong) -> jlong {
        let s = state();
        let prev = s.cb_scroll.swap(ptr as usize, Ordering::AcqRel) as jlong;
        guard!({
            unsafe {
                register_callback_object(
                    env,
                    &s.cb_scroll_obj,
                    &s.mid_scroll,
                    ptr,
                    "org/lwjgl/glfw/GLFWScrollCallbackI",
                    "(JDD)V",
                );
            }
        });
        prev
    }
    pub(crate) fn swap_cb_window_size(env: EnvPtr, ptr: jlong) -> jlong {
        let s = state();
        let prev = s.cb_window_size.swap(ptr as usize, Ordering::AcqRel) as jlong;
        guard!({
            unsafe {
                register_callback_object(
                    env,
                    &s.cb_window_size_obj,
                    &s.mid_window_size,
                    ptr,
                    "org/lwjgl/glfw/GLFWWindowSizeCallbackI",
                    "(JII)V",
                );
            }
        });
        if ptr != 0 && s.saved_w.load(Ordering::Acquire) > 0 && s.saved_h.load(Ordering::Acquire) > 0 {
            s.upd_monitor.store(true, Ordering::Release);
        }
        prev
    }
    pub(crate) fn set_cursor_pos(x: f64, y: f64) {
        let s = state();
        *s.cursor.lock().unwrap() = (x, y);
    }
    pub(crate) fn write_cursor_pos_buffer(env: EnvPtr, xpos: jobject, ypos: jobject) {
        if env.is_null() {
            return;
        }
        guard!({
            let (cx, cy) = *state().cursor.lock().unwrap();
            let tbl = unsafe { env_tbl(env) };
            if let Some(get_addr) = tbl.GetDirectBufferAddress {
                if !xpos.is_null() {
                    let p = unsafe { get_addr(env, xpos) };
                    if !p.is_null() {
                        unsafe { *(p as *mut f64) = cx };
                    }
                }
                if !ypos.is_null() {
                    let p = unsafe { get_addr(env, ypos) };
                    if !p.is_null() {
                        unsafe { *(p as *mut f64) = cy };
                    }
                }
            }
        });
    }
    pub(crate) fn write_cursor_pos_array(
        env: EnvPtr,
        xpos: jdoubleArray,
        ypos: jdoubleArray,
    ) {
        if env.is_null() {
            return;
        }
        guard!({
            let (cx, cy) = *state().cursor.lock().unwrap();
            let tbl = unsafe { env_tbl(env) };
            if let Some(set_region) = tbl.SetDoubleArrayRegion {
                if !xpos.is_null() {
                    let val: jdouble = cx;
                    unsafe { set_region(env, xpos, 0 as jsize, 1 as jsize, &val) };
                }
                if !ypos.is_null() {
                    let val: jdouble = cy;
                    unsafe { set_region(env, ypos, 0 as jsize, 1 as jsize, &val) };
                }
                if let Some(check) = tbl.ExceptionCheck {
                    if unsafe { check(env) } != 0 {
                        if let Some(clear) = tbl.ExceptionClear {
                            unsafe { clear(env) };
                        }
                    }
                }
            }
        });
    }

    /// 返回游戏当前是否处于第一人称鼠标抓取态（1=游戏内 / 0=菜单UI）。
    #[no_mangle]
    pub extern "C" fn quartz_bridge_is_grabbed() -> c_int {
        if QUARTZ_IOS_GRABBED.load(std::sync::atomic::Ordering::Acquire) { 1 } else { 0 }
    }

    #[no_mangle]
    pub extern "C" fn quartz_bridge_api_version() -> c_int {
        1
    }

    /// 窗口就绪（同 Android 签名；iOS 语义 = 层已注册）。
    #[no_mangle]
    pub extern "C" fn quartz_bridge_window_ready() -> c_int {
        quartz_bridge_ios_surface_ready()
    }
}

/// C ABI 全表再导出：壳层（quartz-shell-tauri staticlib）的锚点函数经此路径
/// 逐符号取地址 —— 见壳层 ios_bridge.rs 的 `quartz_shell_ios_bridge_anchor`。
/// 为什么必须锚点：rustc 产 staticlib 时**不捆绑零引用 rlib 成员**（v0.2.52
/// 首跑 CI 实锤：ObjC 引用的 send_cursor_pos/send_mouse_button 缺席
/// libapp.a → xcodebuild 链接失败；/tmp 最小复现同样成立）。ObjC 直连的
/// 6/8 符号能解析纯属 CGU 排布运气，`pojav*` 全表无任何 Rust 引用者，
/// 运行时 dlopen 绑定（MC patched natives）必然全灭 —— 锚点把「引用权」
/// 收口到壳层一处，需求链确定化：ObjC 调锚点 → 锚点成员拉入 → 重定位
/// 逐符号拉本 crate 成员 → 全表落地 final binary。
#[cfg(target_os = "ios")]
pub use ios_impl::*;

// ---------------------------------------------------------------------------
// 单测（纯逻辑区，host 可跑）：事件编码 / 候选表 / 诊断串 / EGL 真值 /
// pack 映射契约。iOS-only 区（#[cfg(target_os = "ios")]）不经 host 测试，
// 由 aarch64-apple-ios 交叉检查（cargo check）覆盖编译面。
// ---------------------------------------------------------------------------
#[cfg(test)]
mod tests {
    use super::*;

    /// GLFW 动作/键码常量真值：ObjC 触摸链（QuartzIosBridge.m）按此编码，
    /// 与 Android QuartzBridge.kt 的 GLFW_PRESS=1 语义同源，改值即断链。
    #[test]
    fn glfw_action_constants() {
        assert_eq!(GLFW_RELEASE, 0);
        assert_eq!(GLFW_PRESS, 1);
        assert_eq!(GLFW_MOUSE_BUTTON_LEFT, 0);
        assert_eq!(GLFW_MOUSE_BUTTON_RIGHT, 1);
    }

    /// 事件编码与 bridge.rs dispatch_event 字段布局逐位一致（同一 jar 消费
    /// 两端事件）。
    #[test]
    fn input_event_encoding() {
        let ev = encode_cursor_pos(123.5, 456.25);
        assert_eq!(ev.typ, EVENT_TYPE_CURSOR_POS);
        assert_eq!((ev.dx, ev.dy), (123.5, 456.25));
        assert_eq!((ev.i1, ev.i2, ev.i3, ev.i4), (0, 0, 0, 0));

        let ev = encode_mouse_button(GLFW_MOUSE_BUTTON_LEFT, GLFW_PRESS, 0);
        assert_eq!(ev.typ, EVENT_TYPE_MOUSE_BUTTON);
        assert_eq!((ev.i1, ev.i2, ev.i3), (0, 1, 0));

        let ev = encode_key(32, 0, GLFW_RELEASE, 1);
        assert_eq!(ev.typ, EVENT_TYPE_KEY);
        assert_eq!((ev.i1, ev.i2, ev.i3, ev.i4), (32, 0, 0, 1));

        let ev = encode_scroll(1.0, -2.5);
        assert_eq!(ev.typ, EVENT_TYPE_SCROLL);
        assert_eq!((ev.dx, ev.dy), (1.0, -2.5));

        assert_eq!(encode_cursor_pos(-0.0, 0.0).typ, EVENT_TYPE_CURSOR_POS);
    }

    /// char 分流（Android send_char 同语义）：mods!=0 且 CHAR_MODS 回调已注册
    /// → CHAR_MODS；否则 CHAR。iOS 回调槽未接时（jar natives 对齐前）恒 CHAR。
    #[test]
    fn char_event_mods_split() {
        let ev = encode_char(65, 0, false);
        assert_eq!(ev.typ, EVENT_TYPE_CHAR);
        assert_eq!(ev.i1, 65);
        let ev = encode_char(65, 1, false);
        assert_eq!(
            ev.typ, EVENT_TYPE_CHAR,
            "回调未注册时 mods 不得走 CHAR_MODS"
        );
        let ev = encode_char(65, 2, true);
        assert_eq!(ev.typ, EVENT_TYPE_CHAR_MODS);
        assert_eq!(ev.i2, 2);
        let ev = encode_char(65, 0, true);
        assert_eq!(ev.typ, EVENT_TYPE_CHAR);
    }

    /// pack_id → EGL 库名映射：与 quartz-core renderers.rs catalog_ios() 的
    /// egl_lib 字段同源（quartz-bridge 不依赖 quartz-core，以本测试 + 对侧
    /// 测试双向钉死；漂移先红）。
    #[test]
    fn egl_lib_mapping_contract() {
        assert_eq!(
            egl_lib_for_pack("ios-mobilegl-moltenvk"),
            Some("libMobileGL.dylib")
        );
        assert_eq!(egl_lib_for_pack("ios-zink"), Some("libOSMesa.8.dylib"));
        assert_eq!(egl_lib_for_pack("ios-moltenvk"), Some("libMoltenVK.dylib"));
        assert_eq!(egl_lib_for_pack("ios-zink26"), Some("libOSMesa26.dylib"));
        assert_eq!(egl_lib_for_pack("ios-mobileglues"), Some("libmobileglues.dylib"));
        assert_eq!(egl_lib_for_pack("ios-nggl4es"), Some("libEGL.dylib"));
        assert_eq!(egl_lib_for_pack("ios-gl4es"), Some("libgl4es.dylib"));
        assert_eq!(
            egl_lib_for_pack("mobilegl"),
            None,
            "Android id 不得命中 iOS 映射"
        );
        assert_eq!(egl_lib_for_pack(""), None);
    }

    /// 候选表顺序契约：pack 落盘原名 → lib 前缀/后缀补全（归一化去重）→
    /// dyld 裸名兜底。
    #[test]
    fn renderer_candidates_order() {
        // 规格 egl_lib 已是完整 dylib 名：归一化同名，补全候选跳过（不产生
        // libEGL_mesa.dylib.dylib 式重复），只剩 主候选 + 裸名兜底
        let c = renderer_candidates("/base", "ios-zink", "libEGL_mesa.dylib");
        assert_eq!(c.len(), 2);
        assert_eq!(
            c[0],
            PathBuf::from("/base/renderers/ios-zink/libEGL_mesa.dylib")
        );
        assert_eq!(c[1], PathBuf::from("libEGL_mesa.dylib"));

        // 规格声明省略 lib 前缀/.dylib 后缀：三候选全出
        let c = renderer_candidates("/base", "ios-gl4es", "gl4es");
        assert_eq!(c.len(), 3);
        assert_eq!(c[0], PathBuf::from("/base/renderers/ios-gl4es/gl4es"));
        assert_eq!(
            c[1],
            PathBuf::from("/base/renderers/ios-gl4es/libgl4es.dylib")
        );
        assert_eq!(c[2], PathBuf::from("libgl4es.dylib"));
    }

    /// LOAD_DIAG 诊断串拼装（game_bridge.rs `why.join("；")` 同格式）：
    /// 缺失 / 拒载 / 已装载三类可区分 —— 双缺失不再零日志。
    #[test]
    fn load_diag_assembly() {
        let empty: Vec<(String, CandidateOutcome)> = Vec::new();
        assert_eq!(assemble_load_diag(&empty), "");

        let attempts = vec![
            (
                "/base/renderers/ios-zink/libEGL_mesa.dylib".to_string(),
                CandidateOutcome::Missing,
            ),
            (
                "libEGL_mesa.dylib".to_string(),
                CandidateOutcome::DlopenError("dlopen(...): no suitable image found".to_string()),
            ),
        ];
        let diag = assemble_load_diag(&attempts);
        assert_eq!(
            diag,
            "/base/renderers/ios-zink/libEGL_mesa.dylib 不存在；\
             libEGL_mesa.dylib dlopen 失败：dlopen(...): no suitable image found"
        );
    }

    /// EGL 常量 Khronos spec 真值（与 bridge.rs egl 模块逐位相同；iOS 版照抄
    /// 真值防 Android 两段错值史实重演）。
    #[test]
    fn egl_constants_match_khronos_spec() {
        assert_eq!(EGL_SURFACE_TYPE, 0x3033);
        assert_eq!(EGL_BLUE_SIZE, 0x3022);
        assert_eq!(EGL_GREEN_SIZE, 0x3023);
        assert_eq!(EGL_RED_SIZE, 0x3024);
        assert_eq!(EGL_ALPHA_SIZE, 0x3021);
        assert_eq!(EGL_DEPTH_SIZE, 0x3025);
        assert_eq!(EGL_RENDERABLE_TYPE, 0x3040);
        assert_eq!(EGL_NONE, 0x3038);
        assert_eq!(EGL_WINDOW_BIT, 0x0004);
        assert_eq!(EGL_PBUFFER_BIT, 0x0001);
        assert_eq!(EGL_OPENGL_ES2_BIT, 0x0004);
        assert_eq!(EGL_OPENGL_ES3_BIT, 0x0040);
        assert_eq!(EGL_OPENGL_ES_API, 0x30A0);
        assert_eq!(EGL_CONTEXT_CLIENT_VERSION, 0x3098);
        assert_eq!(EGL_BAD_SURFACE, 0x300D);
        assert_eq!(EGL_WIDTH, 0x3057);
        assert_eq!(EGL_HEIGHT, 0x3056);
    }

    /// 动态 -Xmx 算术核（ame141 语义）：384MB 非堆预留 + 物理/2 取小 +
    /// clamp 256..8192（saturating 防溢出 —— 极端输入不 panic、不回绕）。
    #[test]
    fn ios_dynamic_heap_xmx_formula() {
        // 8GB 设备典型：6144-384=5760，物理/2=4096 → min 命中物理口径
        assert_eq!(ios_dynamic_heap_xmx(6144, 8192), 4096);
        // 4GB 设备：3584-384=3200，物理/2=2048
        assert_eq!(ios_dynamic_heap_xmx(3584, 4096), 2048);
        // 可用 < 384MB 预留：saturating_sub 归零，仍钳到下限 256
        assert_eq!(ios_dynamic_heap_xmx(100, 8192), 256);
        // 极端输入：顶格 8192（saturating 防溢出路径）
        assert_eq!(ios_dynamic_heap_xmx(u64::MAX, u64::MAX), 8192);
    }
}

// ---------------------------------------------------------------------------
// Prisma/Amethyst iOS LWJGL overlay 的 JNI 入口
//
// Prisma 的 `org.lwjgl.glfw.GLFW` 叠层不是纯 C 函数表：它还声明了
// `private static native long nglfwSet*Callback(...)`、`nglfwGetCursorPos*`
// 与 `CallbackBridge.native*`。quartz-bridge 的 Android 版在 bridge.rs 里
// 有这些 JNI 导出，iOS 版历史上只有 pojav* C ABI；PRISMA jar 一旦真正加载
// GLFW，JNI 解析就会找不到符号。
//
// 这里先提供启动所需的最小实现：回调用指针原样返回/保存由 Java 侧字段
// 管理，cursor 读写为 no-op。后续输入直调链再把 UIKit 事件接到这些指针。
// 名称/签名必须与 Prisma jar 的 GLFW.java / CallbackBridge.java 对应。
// ---------------------------------------------------------------------------
#[cfg(target_os = "ios")]
mod ios_jni {
    use jni_sys::{jboolean, jclass, jdoubleArray, jint, jlong, jobject, JNIEnv};

    type Env = *mut JNIEnv;
    type Class = jclass;
    type Obj = jobject;
    type JLong = jlong;
    type JInt = jint;
    type JBoolean = jboolean;

    #[no_mangle]
    pub extern "system" fn Java_org_lwjgl_glfw_GLFW_nglfwSetCharCallback(
        env: Env, _class: Class, _window: JLong, ptr: JLong,
    ) -> JLong {
        crate::pojav::ios_impl::swap_cb_char(env, ptr)
    }

    #[no_mangle]
    pub extern "system" fn Java_org_lwjgl_glfw_GLFW_nglfwSetCharModsCallback(
        env: Env, _class: Class, _window: JLong, ptr: JLong,
    ) -> JLong {
        crate::pojav::ios_impl::swap_cb_char_mods(env, ptr)
    }

    #[no_mangle]
    pub extern "system" fn Java_org_lwjgl_glfw_GLFW_nglfwSetCursorEnterCallback(
        env: Env, _class: Class, _window: JLong, ptr: JLong,
    ) -> JLong {
        crate::pojav::ios_impl::swap_cb_cursor_enter(env, ptr)
    }

    #[no_mangle]
    pub extern "system" fn Java_org_lwjgl_glfw_GLFW_nglfwSetCursorPosCallback(
        env: Env, _class: Class, _window: JLong, ptr: JLong,
    ) -> JLong {
        crate::pojav::ios_impl::swap_cb_cursor_pos(env, ptr)
    }

    #[no_mangle]
    pub extern "system" fn Java_org_lwjgl_glfw_GLFW_nglfwSetFramebufferSizeCallback(
        env: Env, _class: Class, _window: JLong, ptr: JLong,
    ) -> JLong {
        crate::pojav::ios_impl::swap_cb_framebuffer_size(env, ptr)
    }

    #[no_mangle]
    pub extern "system" fn Java_org_lwjgl_glfw_GLFW_nglfwSetKeyCallback(
        env: Env, _class: Class, _window: JLong, ptr: JLong,
    ) -> JLong {
        crate::pojav::ios_impl::swap_cb_key(env, ptr)
    }

    #[no_mangle]
    pub extern "system" fn Java_org_lwjgl_glfw_GLFW_nglfwSetMouseButtonCallback(
        env: Env, _class: Class, _window: JLong, ptr: JLong,
    ) -> JLong {
        crate::pojav::ios_impl::swap_cb_mouse_button(env, ptr)
    }

    #[no_mangle]
    pub extern "system" fn Java_org_lwjgl_glfw_GLFW_nglfwSetScrollCallback(
        env: Env, _class: Class, _window: JLong, ptr: JLong,
    ) -> JLong {
        crate::pojav::ios_impl::swap_cb_scroll(env, ptr)
    }

    #[no_mangle]
    pub extern "system" fn Java_org_lwjgl_glfw_GLFW_nglfwSetWindowSizeCallback(
        env: Env, _class: Class, _window: JLong, ptr: JLong,
    ) -> JLong {
        crate::pojav::ios_impl::swap_cb_window_size(env, ptr)
    }

    #[no_mangle]
    pub extern "system" fn Java_org_lwjgl_glfw_GLFW_nglfwSetShowingWindow(
        env: Env, _class: Class, _window: JLong,
    ) {
        unsafe { crate::pojav::ios_impl::capture_vm_from_env(env) };
    }

    #[no_mangle]
    pub extern "system" fn Java_org_lwjgl_glfw_GLFW_nglfwGetCursorPos(
        env: Env, _class: Class, _window: JLong, xpos: Obj, ypos: Obj,
    ) {
        crate::pojav::ios_impl::write_cursor_pos_buffer(env, xpos, ypos);
    }

    #[no_mangle]
    pub extern "system" fn Java_org_lwjgl_glfw_GLFW_nglfwGetCursorPosA(
        env: Env, _class: Class, _window: JLong, xpos: jdoubleArray, ypos: jdoubleArray,
    ) {
        crate::pojav::ios_impl::write_cursor_pos_array(env, xpos, ypos);
    }

    #[no_mangle]
    pub extern "system" fn Java_org_lwjgl_glfw_GLFW_glfwSetCursorPos(
        _env: Env, _class: Class, _window: JLong, xpos: f64, ypos: f64,
    ) {
        crate::pojav::ios_impl::set_cursor_pos(xpos, ypos);
    }

    #[no_mangle]
    pub extern "system" fn Java_org_lwjgl_glfw_CallbackBridge_nativeClipboard(
        _env: Env, _class: Class, _action: JInt, _copy: Obj,
    ) -> Obj { std::ptr::null_mut() }

    #[no_mangle]
    pub extern "system" fn Java_org_lwjgl_glfw_CallbackBridge_nativeSetGrabbing(
        _env: Env, _class: Class, grab: JBoolean,
    ) {
        crate::pojav::ios_impl::QUARTZ_IOS_GRABBED.store(grab != 0, std::sync::atomic::Ordering::Release);
    }

    #[no_mangle]
    pub extern "system" fn Java_org_lwjgl_glfw_CallbackBridge_nativeSetModifiers(
        _env: Env, _class: Class, _mods: JInt,
    ) {}

    /// 把本模块对象从 libapp.a 里拉进最终链接（ObjC 侧调用一次）。
    /// 这里用运行期函数指针数组，不能用 `#[used] static [fn as usize]`
    /// —— Rust 1.100 的 const eval 禁止指针转整数（run 48718790799）。
    #[no_mangle]
    pub extern "C" fn quartz_bridge_ios_jni_keepalive() {
        let keep: [usize; 16] = [
            Java_org_lwjgl_glfw_GLFW_nglfwSetCharCallback as usize,
            Java_org_lwjgl_glfw_GLFW_nglfwSetCharModsCallback as usize,
            Java_org_lwjgl_glfw_GLFW_nglfwSetCursorEnterCallback as usize,
            Java_org_lwjgl_glfw_GLFW_nglfwSetCursorPosCallback as usize,
            Java_org_lwjgl_glfw_GLFW_nglfwSetFramebufferSizeCallback as usize,
            Java_org_lwjgl_glfw_GLFW_nglfwSetKeyCallback as usize,
            Java_org_lwjgl_glfw_GLFW_nglfwSetMouseButtonCallback as usize,
            Java_org_lwjgl_glfw_GLFW_nglfwSetScrollCallback as usize,
            Java_org_lwjgl_glfw_GLFW_nglfwSetWindowSizeCallback as usize,
            Java_org_lwjgl_glfw_GLFW_nglfwSetShowingWindow as usize,
            Java_org_lwjgl_glfw_GLFW_nglfwGetCursorPos as usize,
            Java_org_lwjgl_glfw_GLFW_nglfwGetCursorPosA as usize,
            Java_org_lwjgl_glfw_GLFW_glfwSetCursorPos as usize,
            Java_org_lwjgl_glfw_CallbackBridge_nativeClipboard as usize,
            Java_org_lwjgl_glfw_CallbackBridge_nativeSetGrabbing as usize,
            Java_org_lwjgl_glfw_CallbackBridge_nativeSetModifiers as usize,
        ];
        std::hint::black_box(keep);
    }}
