//! Android 游戏启动 + 显示桥接线（v0.1.7「崩溃隔离」重构：游戏 JVM 进程化）。
//!
//! 架构（对标 PojavLauncher 的进程内 JVM 方案，但全部用 Rust 实现，且游戏
//! 运行在独立 ：game 进程中）：
//! 1. 主进程（WebView 启动器 UI）把 SurfaceView 的 Surface 经 Binder 传给
//!    :game 进程的 GameService（Surface 是 Parcelable，跨进程共享同一
//!    BufferQueue，ANativeWindow_fromSurface 在 :game 侧照常工作）；
//! 2. :game 进程 dlopen JVM pack 的 libjvm.so -> JNI_CreateJavaVM（与 ART
//!    并存），跑 net.minecraft.client.main.Main；
//! 3. 游戏 LWJGL 类（gladiolus 官方 jar）System.loadLibrary("pojavexec") 时
//!    加载的是我们 Rust 重构的桥（crates/quartz-bridge，以 libpojavexec.so
//!    落位）；
//! 4. 输入：主进程 SurfaceView/虚拟按键 -> Messenger IPC -> GameService ->
//!    QuartzBridge(ART native) -> 桥 C ABI -> 事件队列 -> LWJGL 回调；
//! 5. 渲染：pojavCreateContext 经渲染层自带 EGL 在 ANativeWindow 上建 GLES
//!    上下文，桌面 GL 语义由渲染层转译。
//!
//! 崩溃语义（v0.1.7 核心）：游戏 JVM 运行在独立进程，SIGSEGV/SIGABRT/
//! System.exit 只终止 :game 进程；主进程经 ServiceConnection binder death
//! 回调感知，恢复竖屏启动器 UI 并上报退出码（finish_game_exit）——崩溃
//! 不再陪葬整个 app。退出码走 MSG_EXIT（干净退出）或 binder death（崩溃）。
//! 退出捕获 SecurityManager（quartz-game-hook.jar）保留：拿到 MC 崩溃码。
//! v0.2.47 JEP 486：JDK 24+ SecurityManager 整体移除 —— :game 侧按 spec.major
//! 裁剪 -Djava.security.manager 选项（传 allow 会 VM 初始化直接拒启）并跳过
//! hook 安装，退出码改经进程退出路径上报。

#![cfg(target_os = "android")]

use crate::LaunchExit;
use crate::LaunchLog;
use jni_sys::{jboolean, jint, JNI_OK, JNI_VERSION_1_8};
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use tauri::Emitter;

// v0.2.18~21 曾在此挂载 linker-shim 模块（参照实现 nsbypass.c/loadTurnipVulkan 的
// namespace 旁路移植 + RimDroid 救场链）。v0.2.22 对照 参照实现 2.8.2 实物源码
// 反汇编实锤：driver_helper.c 整段包在 `#ifdef ADRENO_POSSIBLE` 且宏被注释
// —— 参照实现 编译产物中根本不存在这条链路，zink 的 Vulkan 装载是无条件
// dlopen("libvulkan.so")。按用户指令「跟 参照实现 完全一样」，本模块整体删除
//（git 历史保留 v0.2.18~21 移植实现）。

type EnvPtr = *mut jni_sys::JNIEnv;
type VmPtr = *mut jni_sys::JavaVM;

/// 显示桥最近一次装载失败的逐候选诊断（v0.2.50）：
/// 「显示桥装载失败」此前不区分「文件缺失 / dlopen 拒载 / 符号缺失」，
/// 且两候选都缺失时**零日志**（find_map 静默 None），实机 252 只能盲猜。
/// 现在每个候选的 exists()/dlerror/符号状态都记录在此，错误消息直接引用。
/// Mutex<Option>：装载成功即清空、失败可覆写（OnceLock 一次性语义不适配
/// 自愈重试的多次装载尝试）。
static LOAD_DIAG: Mutex<Option<String>> = Mutex::new(None);

/// 读取最近一次 BridgeApi::load 失败的逐候选诊断（成功后为 None）。
pub fn load_diag() -> Option<String> {
    LOAD_DIAG.lock().ok().and_then(|g| g.clone())
}

/// 桥 C ABI（dlopen + dlsym 后的函数指针表）。
pub struct BridgeApi {
    pub init: unsafe extern "C" fn(
        vm: VmPtr,
        class: jni_sys::jobject,
        m_grab: jni_sys::jmethodID,
        m_clip: jni_sys::jmethodID,
    ),
    pub setup_surface: unsafe extern "C" fn(env: EnvPtr, surface: jni_sys::jobject) -> c_int,
    pub release_surface: unsafe extern "C" fn(),
    pub window_ready: unsafe extern "C" fn() -> c_int,
    pub send_cursor_pos: unsafe extern "C" fn(x: f32, y: f32),
    pub send_mouse_button: unsafe extern "C" fn(button: c_int, action: c_int, mods: c_int),
    pub send_key: unsafe extern "C" fn(key: c_int, scancode: c_int, action: c_int, mods: c_int),
    pub send_char: unsafe extern "C" fn(codepoint: c_int, mods: c_int),
    pub send_scroll: unsafe extern "C" fn(dx: f64, dy: f64),
    pub send_screen_size: unsafe extern "C" fn(w: c_int, h: c_int),
    pub is_grabbed: unsafe extern "C" fn() -> c_int,
    pub notify_rt_vm: unsafe extern "C" fn(vm: VmPtr) -> c_int,
}

impl BridgeApi {
    fn load() -> Option<&'static BridgeApi> {
        // v0.2.50：只缓存**成功**装载（OnceLock<Option> 会把首次失败永久
        // 缓存 —— 自愈重落位后的重试永远拿旧 None）。失败不缓存，调用方
        // （bridge_api_with_heal）落位重试即可再次尝试；成功后命中缓存零开销。
        static API: std::sync::OnceLock<BridgeApi> = std::sync::OnceLock::new();
        if let Some(cached) = API.get() {
            return Some(cached);
        }
        let loaded = (|| -> Option<BridgeApi> {
            // v0.1.10 双副本分裂脑修复：本函数与游戏 JVM 的
            // System.loadLibrary("pojavexec") 必须命中**同一个文件**——
            // bionic 按路径缓存 soinfo，两个路径 = 两份独立全局状态
            // （Surface 挂在壳层副本、pojavInit 在 JVM 副本里等窗口到天
            // 荒地老 —— 设备日志实证：稳定窗口检测通过 + pojavInit 8s
            // 超时并存）。故优先 dlopen natives_dir 副本（java.library.path
            // 首目录，JVM 必命中），runtime_dir 副本仅作兼容兜底。
            // v0.2.50：逐候选诊断采集（缺失/拒载/符号缺失分开记录，
            // LOAD_DIAG 供调用方拼进错误消息——此前双缺失时零日志 252）。
            let candidates = [
                super::lwjgl::natives_dir().join("libpojavexec.so"),
                super::paths::runtime_dir().join("libpojavexec.so"),
            ];
            let mut why: Vec<String> = Vec::new();
            let mut result: Option<(PathBuf, *mut c_void)> = None;
            for path in &candidates {
                if !path.exists() {
                    why.push(format!("{} 不存在", path.display()));
                    continue;
                }
                let cpath = CString::new(path.to_string_lossy().into_owned())
                    .map_err(|_| why.push(format!("{} 路径含 NUL", path.display())))
                    .ok()?;
                let handle = unsafe { dlopen(cpath.as_ptr(), RTLD_NOW | RTLD_GLOBAL) };
                if handle.is_null() {
                    let err = unsafe { last_dlerror() };
                    why.push(format!(
                        "{} dlopen 失败：{}",
                        path.display(),
                        short_dl(&err)
                    ));
                    eprintln!("[quartz] 显示桥 dlopen 失败：{}（{err}）", path.display());
                    continue;
                }
                eprintln!("[quartz] 显示桥已加载：{}", path.display());
                result = Some((path.clone(), handle));
                break;
            }
            let Some((path, handle)) = result else {
                if let Ok(mut g) = LOAD_DIAG.lock() {
                    *g = Some(why.join("；"));
                }
                return None;
            };
            let handle = handle;
            macro_rules! sym {
                ($name:literal, $ty:ty) => {{
                    let cname = CString::new($name).unwrap();
                    let p = unsafe { dlsym(handle, cname.as_ptr()) };
                    if p.is_null() {
                        eprintln!("[quartz] 显示桥符号缺失：{}", $name);
                        if let Ok(mut g) = LOAD_DIAG.lock() {
                            *g = Some(format!("{} 已装载但符号缺失：{}", path.display(), $name));
                        }
                        return None;
                    }
                    unsafe { std::mem::transmute::<*mut c_void, $ty>(p) }
                }};
            }
            Some(BridgeApi {
                init: sym!(
                    "quartz_bridge_init",
                    unsafe extern "C" fn(
                        VmPtr,
                        jni_sys::jobject,
                        jni_sys::jmethodID,
                        jni_sys::jmethodID,
                    )
                ),
                setup_surface: sym!(
                    "quartz_bridge_setup_surface",
                    unsafe extern "C" fn(EnvPtr, jni_sys::jobject) -> c_int
                ),
                release_surface: sym!("quartz_bridge_release_surface", unsafe extern "C" fn()),
                window_ready: sym!(
                    "quartz_bridge_window_ready",
                    unsafe extern "C" fn() -> c_int
                ),
                send_cursor_pos: sym!(
                    "quartz_bridge_send_cursor_pos",
                    unsafe extern "C" fn(f32, f32)
                ),
                send_mouse_button: sym!(
                    "quartz_bridge_send_mouse_button",
                    unsafe extern "C" fn(c_int, c_int, c_int)
                ),
                send_key: sym!(
                    "quartz_bridge_send_key",
                    unsafe extern "C" fn(c_int, c_int, c_int, c_int)
                ),
                send_char: sym!(
                    "quartz_bridge_send_char",
                    unsafe extern "C" fn(c_int, c_int)
                ),
                send_scroll: sym!("quartz_bridge_send_scroll", unsafe extern "C" fn(f64, f64)),
                send_screen_size: sym!(
                    "quartz_bridge_send_screen_size",
                    unsafe extern "C" fn(c_int, c_int)
                ),
                is_grabbed: sym!("quartz_bridge_is_grabbed", unsafe extern "C" fn() -> c_int),
                notify_rt_vm: sym!(
                    "quartz_bridge_notify_rt_vm",
                    unsafe extern "C" fn(VmPtr) -> c_int
                ),
            })
        })();
        match loaded {
            Some(api) => {
                // 装载成功：清空诊断（先 set 后清，诊断只反映「最近一次失败」）
                let _ = API.set(api);
                if let Ok(mut g) = LOAD_DIAG.lock() {
                    *g = None;
                }
                API.get()
            }
            None => None,
        }
    }
}

unsafe extern "C" {
    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
}
const RTLD_NOW: c_int = 2;
const RTLD_GLOBAL: c_int = 0x100;
const RTLD_LAZY: c_int = 1;
const RTLD_LOCAL: c_int = 0;

/// dlopen 失败时取 dlerror 文本（安全封装，空串兑底）。
unsafe fn last_dlerror() -> String {
    let p = dlerror();
    if p.is_null() {
        return "（无 dlerror 详情）".into();
    }
    CStr::from_ptr(p).to_string_lossy().into_owned()
}

/// ELF 头摘要（class, machine）—— v0.2.45 退出码 252 诊断：dlopen 失败时
/// 区分「包损坏」与「ABI 不符」（非 aarch64 / glibc 构建误装）。读前 20 字节：
/// e_ident[4]=class（1=32bit/2=64bit），e_machine@18（LE u16，0xB7=AArch64）。
/// 文件过短/非 ELF 返回 None（调用方按「读不了=更深的损坏」处理）。
fn elf_summary(p: &std::path::Path) -> Option<(u8, u16)> {
    let mut hdr = [0u8; 20];
    use std::io::Read;
    let mut f = std::fs::File::open(p).ok()?;
    f.read_exact(&mut hdr).ok()?;
    if &hdr[0..4] != b"\x7fELF" {
        return None;
    }
    Some((hdr[4], u16::from_le_bytes([hdr[18], hdr[19]])))
}

/// dlerror 串压缩：linker namespace 拒载的原文极长（完整报库路径 + 命名
/// 空间链），v0.2.15 实机日志一行超 600 字符把游戏日志行填满。保留定位
/// 要素，160 字符截断。
fn short_dl(s: &str) -> String {
    let s = s.trim();
    if s.chars().count() <= 160 {
        s.to_string()
    } else {
        let cut: String = s.chars().take(160).collect();
        format!("{cut}…")
    }
}

/// v0.2.20：v0.2.16 的 sphal 命名空间加载与 ICD 补载已随探针编队一并删除
///（参照实现 无此机制，详见 1.4.5 段注释）。

/// v0.2.16：Vulkan 探针隔离子进程环境净化。:game 进程带着渲染层 launch_env
/// 启动（GALLIUM_DRIVER/MESA_* 等），fork 子进程原样继承 —— VK_* 变量直接
/// 改变系统 loader 的 ICD/层发现行为，LD_PRELOAD/LD_AUDIT 更是子进程首批
/// 加载对象。探针要的是「贴着 FCL/参照实现 条件」的最小环境。仅在子进程生效
/// （_exit 收尾），游戏进程环境不动。
fn sanitize_vk_probe_env() {
    for k in [
        "VK_ICD_FILENAMES",
        "VK_DRIVER_FILES",
        "VK_LAYER_PATH",
        "VK_LOADER_DEBUG",
        "VK_LOADER_LAYERS_ENABLE",
        "VK_LOADER_DEVICE_SELECT",
        "VK_LOADER_GPU_SELECT",
        "VK_PRESET",
        "LD_PRELOAD",
        "LD_AUDIT",
    ] {
        std::env::remove_var(k);
    }
}

/// v0.2.20：按子进程胜出通道补载 ICD 的 open_icd_handle 已随探针编队删除
///（参照实现 无此机制）。
/// v0.2.22：turnip ICD JSON 绝对路径改写（ensure_turnip_icd_json_absolute）
/// 随 namespace 通道一并删除 —— 参照实现 zink 从不设置 VK_ICD_FILENAMES，系统
/// loader 按平台默认规则发现厂商 ICD。

/// 内嵌资产刷新 = 内容级比对 + 临时文件原子替换（v0.2.27）。
///
/// 事故实锤（game-1795870655964，Mali-G57 MC2，v0.2.26 发布后 12 分钟）：
/// v0.2.26 的 EGL_NONE 修复（0x3053→0x3038）是**等长单字节**改动，旧版
/// 按 `m.len() != BRIDGE_SO.len()` 判定新鲜度 —— 覆盖安装后新旧桥长度
/// 完全相等 → 判「未过期」→ 跳过重写 → 设备继续运行 v0.2.25 旧桥
/// → eglChooseConfig 属性表永不终止 → Mesa 越界解析 →
/// EGL_BAD_ATTRIBUTE(0x3004) → 无 GL 上下文崩溃（v0.2.26 发布 APK 的
/// 修复字节经 sha256 diff 实锤已在内嵌 blob 内，但从未落盘生效）。
/// 教训：嵌入制品的新鲜度必须比对内容本身，长度相等 ≠ 内容相同。
///
/// 原子替换：老 :game 进程若仍 mmap 旧 .so，就地覆写会破坏其映射；
/// rename 只替换目录项，旧 inode 由运行中进程持有直至退出。
/// 返回 true 表示发生了刷新（调用方可据此打日志）。
pub(crate) fn write_if_changed(dst: &Path, bytes: &[u8]) -> Result<bool, String> {
    let unchanged = std::fs::read(dst).map(|cur| cur == bytes).unwrap_or(false);
    if unchanged {
        return Ok(false);
    }
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败：{e}"))?;
    }
    let tmp = PathBuf::from(format!("{}.tmp", dst.to_string_lossy()));
    std::fs::write(&tmp, bytes).map_err(|e| format!("写入临时文件失败：{e}"))?;
    std::fs::rename(&tmp, dst).map_err(|e| format!("原子替换失败：{e}"))?;
    Ok(true)
}

/// 显示桥 .so 落位：runtime_dir()/libpojavexec.so + lwjgl3/natives/libpojavexec.so
/// （后者是 OpenJDK System.loadLibrary("pojavexec") 的 java.library.path 首目录，
/// 必须覆盖掉 Pojav APK 提取的旧 C 版 —— gladiolus 发布包 jar↔so 版本错位）。
/// v0.2.27：新鲜度判定从「比长度」改为「比内容」（见 write_if_changed 事故
/// 实锤）—— 内容不一致必刷新，刷新与否均打日志以便实机日志自证版本。
pub fn ensure_bridge_lib() -> Result<(), String> {
    const BRIDGE_SO: &[u8] = include_bytes!("../bridge/libpojavexec.so");
    let dst1 = super::paths::runtime_dir().join("libpojavexec.so");
    let dst2 = super::lwjgl::natives_dir().join("libpojavexec.so");
    // v0.2.54：双候选彼此独立尽力而为 —— 单候选写失败（FUSE 抖动/并发清理/
    // lwjgl3 目录重装竞态）不再连坐另一候选；只要一处落位成功，装载链按
    // 候选顺序即可恢复。双双失败才报错（自愈链据此触发）。
    let mut errs: Vec<String> = Vec::new();
    for dst in [dst1, dst2] {
        match write_if_changed(&dst, BRIDGE_SO) {
            Ok(true) => eprintln!("[quartz] 显示桥：内容变更，已刷新 {}", dst.display()),
            Ok(false) => eprintln!("[quartz] 显示桥：内容一致 {}", dst.display()),
            Err(e) => {
                eprintln!("[quartz] 显示桥落位失败 {}：{e}", dst.display());
                errs.push(format!("{}：{e}", dst.display()));
            }
        }
    }
    if errs.len() >= 2 {
        return Err(format!("双候选均落位失败：{}", errs.join("；")));
    }
    Ok(())
}

/// 游戏退出捕获 hook jar 落位（自研 SecurityManager：checkExit 否决
/// System.exit/halt 并抛 ExitSignal，让崩溃/退出回到启动器而非杀死进程）。
/// jar 由 scripts/build-android.sh 在构建期用 javac --release 17 编译。
/// v0.2.27：同款内容级刷新（size 判定对 jar 内容等长改动同样漏刷）。
/// v0.2.47 JEP 486：仅 Java<24 安装（JDK 24+ 无 SecurityManager 可装，
/// 见 run_game_from_spec 步骤 8）。
pub fn ensure_hook_jar() -> Result<(), String> {
    const HOOK_JAR: &[u8] = include_bytes!("../bridge/quartz-game-hook.jar");
    let dst = super::paths::runtime_dir().join("quartz-game-hook.jar");
    write_if_changed(&dst, HOOK_JAR)?;
    Ok(())
}

// v0.2.22：libcutils shim（ensure_zink_cutils_shim / bridge/libcutils_shim.c /
// libqzcutils.so）整体删除。shim 是 IronizedZink 时代（v0.2.0-e 实机）的
// 变通 —— 当时 pack 的 libcutils 无 SONAME 且我们的装载链路靠绝对路径
// 预载，DT_NEEDED 按名解析不通。参照实现 2.8.2 实物证明：其自带 libcutils
// 同样无 DT_SONAME（本会话 ELF 解析实锤），zink 照常工作 —— 靠的是
// LD_LIBRARY_PATH 目录按文件名解析（Mesa 补丁版 loader 亦按
// LD_LIBRARY_PATH 搜 libzink_dri.so）。v0.2.22 装载链对齐 参照实现 后，
// shim 沦为「覆盖 参照实现 原版库」的非 1:1 污染，删除。

// ---------------------------------------------------------------------------
// Vulkan 设备就绪探针（v0.2.13，zink 专用）
// ---------------------------------------------------------------------------

/// zink 的 Vulkan 设备探针结果（预检失败信息引用，1.4.5 段写入）。
static VULKAN_PROBE_REPORT: OnceLock<String> = OnceLock::new();

/// Vulkan 探针用 FFI 最小集。语义与 zink 对 VULKAN_PTR 句柄的消费完全同构
/// （上游 voxy 分叉 对 amethyst mesa-fork 的补丁：zink 从句柄只取
/// vkGetInstanceProcAddr，其余函数经 gpa(NULL/instance, ...) 逐级解析）。
#[repr(C)]
struct VkApplicationInfoProbe {
    s_type: u32,
    p_next: *const c_void,
    p_application_name: *const c_char,
    application_version: u32,
    p_engine_name: *const c_char,
    engine_version: u32,
    api_version: u32,
}

#[repr(C)]
struct VkInstanceCreateInfoProbe {
    s_type: u32,
    p_next: *const c_void,
    flags: u32,
    enabled_layer_count: u32,
    pp_enabled_layer_names: *const *const c_char,
    enabled_extension_count: u32,
    pp_enabled_extension_names: *const *const c_char,
    p_application_info: *const VkApplicationInfoProbe,
}

/// 对一个 Vulkan loader 或厂商 ICD 句柄做 vkCreateInstance + 设备枚举探针。
/// Ok("devices=N:gpu0=…(vid=…)") / Err("stage=…:rc=…")。所有调用都有守卫，
/// 失败只返回错误串，绝不 panic（探针失败属于正常诊断路径，直接报错处理）。
unsafe fn probe_vulkan_devices(handle: *mut c_void) -> Result<String, String> {
    if handle.is_null() {
        return Err("stage=null-handle".into());
    }
    let gpa_p = dlsym(
        handle,
        CString::new("vkGetInstanceProcAddr").unwrap().as_ptr(),
    );
    if !gpa_p.is_null() {
        return unsafe { probe_with_gpa(handle, gpa_p) };
    }
    // v0.2.19 诊断加厚：厂商 ICD 按 Vulkan ICD 规范只导出 ICD 接口入口
    // （vk_icdGetInstanceProcAddr，实测小米天玑 mali/mt6895 blob 即如此），
    // 而 zink 消费端从 VULKAN_PTR 句柄 dlsym 的是标准 vkGetInstanceProcAddr
    // —— ICD-only 句柄对 mesa 不可消费，胜负语义不变（仍按失败回退）；
    // 但用 ICD 接口入口把探针跑完，日志留下「ICD 实际可用设备数」证据，
    // 判断厂商 blob 通道是否值得做转发 shim 补链。
    let icd_p = dlsym(
        handle,
        CString::new("vk_icdGetInstanceProcAddr").unwrap().as_ptr(),
    );
    if icd_p.is_null() {
        return Err("stage=dlsym-vkGetInstanceProcAddr（vk_icdGetInstanceProcAddr 亦缺）".into());
    }
    match unsafe { probe_with_gpa(handle, icd_p) } {
        Ok(r) => Err(format!(
            "stage=dlsym-vkGetInstanceProcAddr:icd-gpa-ok:{r}（ICD 仅导出接口入口，需 loader 实例消费）"
        )),
        Err(e) => Err(format!("stage=dlsym-vkGetInstanceProcAddr:icd-gpa-fail:{e}")),
    }
}

/// 以给定 gpa 入口跑完整探针（probe_vulkan_devices 的实现体；loader 实例传
/// 标准 vkGetInstanceProcAddr，ICD-only blob 传 vk_icdGetInstanceProcAddr）。
unsafe fn probe_with_gpa(handle: *mut c_void, gpa_p: *mut c_void) -> Result<String, String> {
    type GetProcAddrFn = unsafe extern "system" fn(*mut c_void, *const c_char) -> *mut c_void;
    let gpa: GetProcAddrFn = std::mem::transmute(gpa_p);
    let gsym = |inst: *mut c_void, name: &str| -> Result<*mut c_void, String> {
        let cs = CString::new(name).unwrap();
        let p = gpa(inst, cs.as_ptr());
        if p.is_null() {
            Err(format!("stage=gpa-{name}"))
        } else {
            Ok(p)
        }
    };
    type CreateInstanceFn = unsafe extern "system" fn(
        *const VkInstanceCreateInfoProbe,
        *const c_void,
        *mut *mut c_void,
    ) -> i32;
    type EnumDevicesFn = unsafe extern "system" fn(*mut c_void, *mut u32, *mut *mut c_void) -> i32;
    type GetPropsFn = unsafe extern "system" fn(*mut c_void, *mut c_void);
    type DestroyFn = unsafe extern "system" fn(*mut c_void, *const c_void);
    let create: CreateInstanceFn = std::mem::transmute(gsym(ptr::null_mut(), "vkCreateInstance")?);
    let app_name = b"quartz-vk-probe\0";
    let app = VkApplicationInfoProbe {
        s_type: 0, // VK_STRUCTURE_TYPE_APPLICATION_INFO
        p_next: ptr::null(),
        p_application_name: app_name.as_ptr().cast(),
        application_version: 1,
        p_engine_name: app_name.as_ptr().cast(),
        engine_version: 1,
        api_version: 0x0040_0000, // VK_API_VERSION_1_0
    };
    let ci = VkInstanceCreateInfoProbe {
        s_type: 1, // VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO
        p_next: ptr::null(),
        flags: 0,
        enabled_layer_count: 0,
        pp_enabled_layer_names: ptr::null(),
        enabled_extension_count: 0,
        pp_enabled_extension_names: ptr::null(),
        p_application_info: &app,
    };
    let mut instance: *mut c_void = ptr::null_mut();
    let rc = create(&ci, ptr::null(), &mut instance);
    if rc != 0 {
        return Err(format!("stage=vkCreateInstance:rc={rc}"));
    }
    let mut result = Err("stage=enum".into());
    if let Ok(enum_devs_raw) = gsym(instance, "vkEnumeratePhysicalDevices") {
        let enum_devs: EnumDevicesFn = std::mem::transmute(enum_devs_raw);
        let mut count: u32 = 0;
        let rc = enum_devs(instance, &mut count, ptr::null_mut());
        if rc == 0 {
            let mut desc = format!("devices={count}");
            if count > 0 {
                let mut devs: Vec<*mut c_void> = vec![ptr::null_mut(); count as usize];
                let rc2 = enum_devs(instance, &mut count, devs.as_mut_ptr());
                if rc2 == 0 && !devs[0].is_null() {
                    if let Ok(get_props_raw) = gsym(instance, "vkGetPhysicalDeviceProperties") {
                        let get_props: GetPropsFn = std::mem::transmute(get_props_raw);
                        // VkPhysicalDeviceProperties 布局自 Vulkan 1.0 起稳定：
                        // vendorID@8，deviceName[256]@20。
                        let mut props = [0u8; 512];
                        get_props(devs[0], props.as_mut_ptr().cast());
                        let vid = u32::from_le_bytes(props[8..12].try_into().unwrap_or([0; 4]));
                        let name = CStr::from_bytes_until_nul(&props[20..276])
                            .map(|c| c.to_string_lossy().into_owned())
                            .unwrap_or_else(|_| "unknown".into());
                        desc += &format!(":gpu0={name}(vid={vid:#06x})");
                    }
                }
            }
            result = Ok(desc);
        } else {
            result = Err(format!("stage=vkEnumeratePhysicalDevices:rc={rc}"));
        }
    }
    if let Ok(destroy_raw) = gsym(instance, "vkDestroyInstance") {
        let destroy: DestroyFn = std::mem::transmute(destroy_raw);
        destroy(instance, ptr::null());
    }
    result
}

/// v0.2.20：厂商 ICD 直连候选（vendor_icd_candidates）已随探针编队删除
///（参照实现 无此机制 —— 系统通道由 loader 自行发现 ICD）。

/// 采集 Mesa 在 logcat 的诊断行（Android 构建的 mesa_log 走
/// __android_log_print 而非 stderr —— 仅靠 MESA_DEBUG 和游戏日志
/// 看不到 zink 失败的驱动侧细节）。best-effort，采集失败静默。
fn capture_mesa_logcat() {
    let out = std::process::Command::new("logcat")
        .args(["-d", "--pid", &std::process::id().to_string(), "-t", "500"])
        .output();
    let Ok(o) = out else {
        return;
    };
    let text = String::from_utf8_lossy(&o.stdout);
    let hits: Vec<&str> = text
        .lines()
        .rev()
        .filter(|l| {
            !l.trim().is_empty()
                && [
                    "zink",
                    "mesa",
                    "MESA",
                    "gallium",
                    "vkCreate",
                    "libvulkan",
                    "dri",
                    "EGL",
                ]
                .iter()
                .any(|k| l.contains(k))
        })
        .take(25)
        .collect();
    for line in hits.into_iter().rev() {
        eprintln!("[quartz][mesa-logcat] {line}");
    }
}

// ---------------------------------------------------------------------------
// fork 隔离探针（v0.2.15，v0.2.14 事故复盘的核心防线）
// ---------------------------------------------------------------------------

/// fork 隔离执行 `body`（**只在子进程**运行），子进程把返回串写入管道后
/// `_exit(0)`（不走 atexit、绝不返回 JVM/线程上下文）。父进程轮询
/// waitpid，超时 SIGKILL。
///
/// 设计动机：vkCreateInstance 在 :game 进程的系统 loader 里存在实测
/// SIGSEGV（v0.2.14 事故：探针裸跑 quartz-game-run 主线程，loader
/// CreateInstance 空指针把整个游戏进程带走，回退链全灭）。任何探针/预检
/// 都不允许再裸跑在游戏进程线程上 —— 崩溃只允许带走 fork 出的子进程。
///
/// 返回 Ok(子进程报告串) / Err(隔离终止原因)；子进程被信号终止时错误串
/// 带信号号（SIGSEGV=11），可直接进游戏日志作设备层死因。
unsafe fn fork_isolated_probe<F>(timeout_ms: u64, body: F) -> Result<String, String>
where
    F: FnOnce() -> String,
{
    let mut fds: [c_int; 2] = [0, 0];
    if libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) != 0 {
        return Err("stage=pipe2:创建管道失败".into());
    }
    let pid = libc::fork();
    if pid < 0 {
        libc::close(fds[0]);
        libc::close(fds[1]);
        return Err("stage=fork:创建隔离子进程失败".into());
    }
    if pid == 0 {
        // ---- 子进程：只跑 body + 写管道 + _exit，不触碰 JVM/线程状态 ----
        libc::close(fds[0]);
        let payload = body();
        let bytes = payload.as_bytes();
        let mut buf = Vec::with_capacity(4 + bytes.len());
        buf.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        buf.extend_from_slice(bytes);
        // 非阻塞管道容量 64K，报告串远小于此，循环写至完整落盘
        let mut off = 0usize;
        while off < buf.len() {
            let n = libc::write(fds[1], buf[off..].as_ptr().cast(), buf.len() - off);
            if n <= 0 {
                break;
            }
            off += n as usize;
        }
        libc::close(fds[1]);
        libc::_exit(0);
    }
    // ---- 父进程（游戏进程本体）：轮询 + 超时击杀 + 收包 ----
    libc::close(fds[1]);
    let started = std::time::Instant::now();
    let mut acc: Vec<u8> = Vec::new();
    let mut status: c_int = 0;
    let mut chunk = [0u8; 4096];
    loop {
        loop {
            let n = libc::read(fds[0], chunk.as_mut_ptr().cast(), chunk.len());
            if n > 0 {
                acc.extend_from_slice(&chunk[..n as usize]);
            } else {
                break; // 0=暂无新数据（O_NONBLOCK）/ 负数=错误
            }
        }
        let w = libc::waitpid(pid, &mut status, libc::WNOHANG);
        if w == pid {
            break;
        }
        if w < 0 {
            libc::close(fds[0]);
            return Err("stage=waitpid:状态回收失败".into());
        }
        if started.elapsed().as_millis() as u64 >= timeout_ms {
            libc::kill(pid, libc::SIGKILL);
            let _ = libc::waitpid(pid, &mut status, 0);
            libc::close(fds[0]);
            return Err(format!(
                "stage=probe-timeout:{timeout_ms}ms 无响应，隔离子进程已终止"
            ));
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    // 子进程已退出：排空管道残余（写端已随退出关闭，读到 EOF 为止）
    loop {
        let n = libc::read(fds[0], chunk.as_mut_ptr().cast(), chunk.len());
        if n <= 0 {
            break;
        }
        acc.extend_from_slice(&chunk[..n as usize]);
    }
    libc::close(fds[0]);
    // 解包：4 字节 LE 长度前缀 + 报告串
    if acc.len() >= 4 {
        let n = u32::from_le_bytes(acc[0..4].try_into().unwrap_or([0; 4])) as usize;
        if n > 0 && acc.len() >= 4 + n {
            if let Ok(s) = String::from_utf8(acc[4..4 + n].to_vec()) {
                return Ok(s);
            }
        }
    }
    if libc::WIFSIGNALED(status) {
        return Err(format!(
            "stage=child-signal:隔离子进程被信号 {} 终止（SIGSEGV=11 → 该 Vulkan 路径在本进程不可用，已隔离）",
            libc::WTERMSIG(status)
        ));
    }
    Err(format!(
        "stage=child-exit:隔离子进程无报告退出（rc={}）",
        libc::WEXITSTATUS(status)
    ))
}

/// 渲染层 EGL 预检（v0.2.7）：预载完成后立刻按桥接层同款语义 dlopen 渲染层
/// EGL 实现 + eglGetDisplay(EGL_DEFAULT_DISPLAY) + eglInitialize 一次。
///
/// 根因（2026-11-24 17:35 实机日志）：zink（Mesa libEGL_mesa）在该设备
/// eglInitialize 返回 0x3001（EGL_NOT_INITIALIZED，Vulkan 驱动/平台初始化
/// 失败），此前预检只看文件存在性 → 一路 CreateJavaVM + MC 启动到
/// pojavCreateContext 返回 NULL → LWJGL IllegalStateException → 退出码 255，
/// 用户只见「直接崩溃」。这里失败即提前干净退出（252 通道），错误行带
/// QUARTZ_RENDERER_EGL_FAIL 标记 —— 主进程 finish_game_exit 捕获后直接报错
/// 渲染层（见 fallback_renderer_after_exit）。预检与后续 load_api 的二次
/// dlopen/eglInitialize 幂等（句柄复用，EGL 对已初始化 display 返回 TRUE）。
fn probe_renderer_egl(id: &str) -> Result<(), String> {
    // v0.2.20：探针 fail-fast 已删除（参照实现 无此机制）—— VULKAN_PTR 无条件
    // 落位后，zink 的成败由本次 EGL 预检实战判定（fork 隔离，崩在子进程
    // 只损失子进程，QUARTZ_RENDERER_EGL_FAIL 直接报错，无自动回退）。

    // v0.2.9 诊断环境：Mesa 的失败原因行（驱动加载/设备创建）输出到 stderr，
    // 经游戏日志直读根因。仅 zink 注入（其他渲染层无 Mesa 诊断路径）。
    if id == "zink" {
        std::env::set_var("MESA_DEBUG", "1");
        std::env::set_var("LIBGL_DEBUG", "verbose");
    }

    // v0.2.9 诊断：/dev/dri/renderD* 可访问性 —— 主线 Mesa 的 DRI 设备发现
    // 要 DRM render node；但 Pojav 系 Mesa fork（IronizedZink）的 zink 走
    // 进程内 Vulkan loader（VULKAN_PTR，见 1.4.5 预载），不依赖它。此诊断
    // 仅用于区分设备发现路径（有 renderD = DRI 路可用；无 = 必须走 Vulkan
    // loader），不再作为设备能否跑 zink 的判据（v0.2.12 修正旧结论）。
    let mut node_report: Vec<String> = Vec::new();
    for i in 0..8u32 {
        let p = std::path::PathBuf::from(format!("/dev/dri/renderD{i}"));
        if !p.exists() {
            continue;
        }
        match std::fs::OpenOptions::new().read(true).write(true).open(&p) {
            Ok(_) => node_report.push(format!("{}=可访问", p.display())),
            Err(e) => node_report.push(format!("{}={}", p.display(), e)),
        }
    }
    if node_report.is_empty() {
        eprintln!(
            "[quartz] EGL 预检诊断：/dev/dri/renderD* 不存在（无 DRI 路径，\
             zink 将走 Vulkan loader 设备发现 —— v0.2.12 起 FCL 同款机制）"
        );
    } else {
        eprintln!(
            "[quartz] EGL 预检诊断：render node -> {}",
            node_report.join(", ")
        );
    }

    // v0.2.41：OSM/VirGL 族（panfrost/freedreno/virgl）的 egl_lib 字段语义是
    // 「仅为复用 is_installed 完整性检查」而指向 OSMesa 本体（renderers.rs
    // catalog 注释），OSMesa 只导 OSMesa*/gl*、不带 EGL 实现 —— EGL 由桥内部
    // 经系统 libEGL 初始化（osm_bridge::virgl_init / gallium 桥，参照实现
    // egl_bridge.c gallium_virgl 分支 virglInit 后直接 return 0）。v0.2.38 的
    // SYSTEM_EGL_LIB 只豁免了 egl_lib=="libEGL.so" 字面值，virgl
    //（egl_lib=libOSMesa_2121.so）落在缝隙里：dlsym(eglGetDisplay) 必败 →
    // QUARTZ_RENDERER_EGL_FAIL（实机 launch-1796118711 复现）。对齐启动路径
    // renderer_is_osm 判据：本族只验证库可装载，跳过 EGL 符号预检。
    if crate::renderers::is_osm_family(id) {
        let gl = crate::renderers::spec_for(id)
            .map(|s| s.gl_lib)
            .unwrap_or("libOSMesa.so");
        let osm_path = crate::renderers::install_dir(id).join(gl);
        let osm_fail = |detail: String| -> Result<(), String> {
            let msg = format!("QUARTZ_RENDERER_EGL_FAIL:renderer={id}:{detail}");
            eprintln!("[quartz] 渲染层预检失败：{msg}");
            Err(msg)
        };
        if !osm_path.exists() {
            return osm_fail(format!("渲染层库缺失 {}", osm_path.display()));
        }
        unsafe {
            let c = CString::new(osm_path.to_string_lossy().into_owned()).unwrap();
            if dlopen(c.as_ptr(), RTLD_NOW | RTLD_GLOBAL).is_null() {
                return osm_fail(format!("dlopen 失败 {}", last_dlerror()));
            }
        }
        eprintln!(
            "[quartz] 渲染层预检（OSM/VirGL 族）：库装载通过，跳过 EGL 符号检查\
             （EGL 由桥内部系统 libEGL 提供，参照实现 egl_bridge gallium 分支同语义）"
        );
        return Ok(());
    }

    let dir = crate::renderers::install_dir(id);
    let egl_lib = crate::renderers::spec_for(id)
        .map(|s| s.egl_lib)
        .unwrap_or("libEGL.so");
    // v0.2.38：egl_lib == "libEGL.so" = 系统 EGL 特殊值（gl4es/nggl4es 包装器
    // 不带 EGL 实现，参照实现 同款走系统 libEGL）—— 按裸名 dlopen，
    // 不做渲染层目录存在性检查。
    let system_egl = egl_lib == "libEGL.so";
    let path = if system_egl {
        std::path::PathBuf::from("libEGL.so")
    } else {
        dir.join(egl_lib)
    };
    let fail = |detail: String| -> Result<(), String> {
        let msg = format!("QUARTZ_RENDERER_EGL_FAIL:renderer={id}:{detail}");
        eprintln!("[quartz] 渲染层 EGL 预检失败：{msg}");
        Err(msg)
    };
    if !system_egl && !path.exists() {
        return fail(format!("渲染层库缺失 {}", path.display()));
    }
    unsafe {
        let c = CString::new(path.to_string_lossy().into_owned()).unwrap();
        let h = dlopen(c.as_ptr(), RTLD_NOW | RTLD_GLOBAL);
        if h.is_null() {
            let e = last_dlerror();
            return fail(format!("dlopen 失败 {e}"));
        }
        type GetDisplay = unsafe extern "system" fn(*mut c_void) -> *mut c_void;
        type Initialize = unsafe extern "system" fn(*mut c_void, *mut i32, *mut i32) -> u32;
        type GetError = unsafe extern "system" fn() -> i32;
        type GetPlatformDisplay =
            unsafe extern "system" fn(u32, *mut c_void, *const c_void) -> *mut c_void;
        let mut fns: Vec<(*mut c_void, &str)> = Vec::new();
        for sym in ["eglGetDisplay", "eglInitialize", "eglGetError"] {
            let cs = CString::new(sym).unwrap();
            let p = dlsym(h, cs.as_ptr());
            if p.is_null() {
                return fail(format!("{sym} 符号缺失"));
            }
            fns.push((p, sym));
        }
        // EGL_MESA_platform_surfaceless（0x31DD）：Mesa Android 构建的
        // eglGetDisplay(NULL) 可能落在 android 平台（需要本地窗口语义），
        // surfaceless 才是 FCL/参照启动器 系 zink 的实际工作面 —— 默认显示
        // 初始化失败后用它重试一次。
        let gpd: Option<GetPlatformDisplay> = {
            let cs = CString::new("eglGetPlatformDisplayEXT").unwrap();
            let p = dlsym(h, cs.as_ptr());
            if p.is_null() {
                let cs = CString::new("eglGetPlatformDisplay").unwrap();
                let p = dlsym(h, cs.as_ptr());
                if p.is_null() {
                    None
                } else {
                    Some(std::mem::transmute(p))
                }
            } else {
                Some(std::mem::transmute(p))
            }
        };
        let get_display: GetDisplay = std::mem::transmute(fns[0].0);
        let initialize: Initialize = std::mem::transmute(fns[1].0);
        let get_error: GetError = std::mem::transmute(fns[2].0);
        const EGL_PLATFORM_SURFACELESS_MESA: u32 = 0x31DD;

        let mut last_err = 0i32;
        let mut ok: Option<(i32, i32)> = None;
        let mut via_surfaceless = false;
        // 尝试一：eglGetDisplay(EGL_DEFAULT_DISPLAY)（与桥接层同款语义）
        let dpy1 = get_display(ptr::null_mut());
        if dpy1.is_null() {
            last_err = get_error();
        } else {
            let (mut mj, mut mn) = (0i32, 0i32);
            if initialize(dpy1, &mut mj, &mut mn) == 1 {
                ok = Some((mj, mn));
            } else {
                last_err = get_error();
            }
        }
        // 尝试二：surfaceless 平台重试（仅默认显示失败时）
        if ok.is_none() {
            if let Some(gpd) = gpd {
                let dpy2 = gpd(EGL_PLATFORM_SURFACELESS_MESA, ptr::null_mut(), ptr::null());
                if !dpy2.is_null() {
                    let (mut mj, mut mn) = (0i32, 0i32);
                    if initialize(dpy2, &mut mj, &mut mn) == 1 {
                        ok = Some((mj, mn));
                        via_surfaceless = true;
                    } else {
                        last_err = get_error();
                    }
                } else {
                    last_err = get_error();
                }
            }
        }
        match ok {
            Some((mj, mn)) => {
                if !via_surfaceless && id != "zink" {
                    std::env::remove_var("MESA_DEBUG");
                    std::env::remove_var("LIBGL_DEBUG");
                }
                eprintln!(
                    "[quartz] 渲染层 EGL 预检通过：{id}（EGL {mj}.{mn}{}）",
                    if via_surfaceless {
                        "，surfaceless 平台"
                    } else {
                        ""
                    }
                );
                Ok(())
            }
            None => {
                let nodes = if node_report.is_empty() {
                    "无 renderD 节点".to_string()
                } else {
                    node_report.join(", ")
                };
                // v0.2.13：Mesa 驱动侧日志在 logcat（不在 stderr），失败即
                // 采集进游戏日志；并附带 Vulkan 探针报告（定位设备层死因）。
                if id == "zink" {
                    capture_mesa_logcat();
                }
                let vk = VULKAN_PROBE_REPORT
                    .get()
                    .cloned()
                    .unwrap_or_else(|| "QUARTZ_VK_PROBE:未执行".into());
                fail(format!(
                    "eglInitialize={last_err:#06x}（含 surfaceless 重试；render node: {nodes}；{vk}）"
                ))
            }
        }
    }
}

// ---------------------------------------------------------------------------
// ART 侧桥接初始化（QuartzBridge 类注入）
// ---------------------------------------------------------------------------

unsafe fn art_vm_raw() -> Option<VmPtr> {
    let ctx = ndk_context::android_context();
    let vm = ctx.vm();
    if vm.is_null() {
        None
    } else {
        Some(vm as VmPtr)
    }
}

/// 装载显示桥 API；首次失败就地在**当前进程**重落位后重试一次（v0.2.50 自愈）。
///
/// 背景（v0.2.48 实机 252「显示桥装载失败」且零 dlopen 日志）：主进程
/// launch_game 里的 ensure_bridge_lib 已确认两候选路径写入成功，但 :game
/// 进程 dlopen 时文件已不在 —— 装载间隙丢失（ROM 清理工具扫数据目录、
/// 覆盖安装时序、存储抖动等）。桥 .so 以 include_bytes 内嵌于壳层
/// libquartz_shell_lib.so，:game 进程本就持有同一份 —— 就地重写即可恢复，
/// 不再把可恢复状态打成 252 死局。
fn bridge_api_with_heal() -> Option<&'static BridgeApi> {
    if let Some(api) = BridgeApi::load() {
        return Some(api);
    }
    eprintln!(
        "[quartz] 显示桥装载失败（{}），当前进程内重落位后重试…",
        load_diag().unwrap_or_else(|| "无候选诊断".into())
    );
    if let Err(e) = ensure_bridge_lib() {
        eprintln!("[quartz] 显示桥自愈落位失败：{e}");
    }
    BridgeApi::load()
}

/// 装载失败的用户可见错误串：带上 LOAD_DIAG 逐候选详情（252 不再盲猜）。
fn bridge_load_err(prefix: &str) -> String {
    match load_diag() {
        Some(d) if d.is_empty() => prefix.to_string(),
        Some(d) => format!("{prefix}（{d}）"),
        None => prefix.to_string(),
    }
}

/// dlopen 显示桥并注入 ART JavaVM + QuartzBridge 全局引用与回调方法 ID。
pub fn ensure_bridge_loaded() -> Result<(), String> {
    let Some(api) = bridge_api_with_heal() else {
        return Err(bridge_load_err("显示桥装载失败"));
    };
    static INITED: AtomicBool = AtomicBool::new(false);
    if INITED.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    let Some(vm) = (unsafe { art_vm_raw() }) else {
        return Err("ART JavaVM 不可用".into());
    };
    crate::with_jni(|env, ctx| {
        use jni::objects::JValue;
        unsafe {
            let loader = env
                .call_method(ctx, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])
                .ok()?
                .l()
                .ok()?;
            let name = env.new_string("com.quartz.launcher.QuartzBridge").ok()?;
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
            let gref = env.new_global_ref(&cls_obj).ok()?;
            let cls: jni::objects::JClass = cls_obj.into();
            let m_grab = env
                .get_static_method_id(&cls, "onGrabStateChanged", "(Z)V")
                .ok()?;
            let m_clip = env
                .get_static_method_id(
                    &cls,
                    "accessAndroidClipboard",
                    "(ILjava/lang/String;)Ljava/lang/String;",
                )
                .ok()?;
            let m_grab_raw: jni_sys::jmethodID = std::mem::transmute(m_grab);
            let m_clip_raw: jni_sys::jmethodID = std::mem::transmute(m_clip);
            let cls_raw = gref.as_obj().as_raw();
            std::mem::forget(gref); // 全局引用随进程存活，不释放
            (api.init)(vm, cls_raw, m_grab_raw, m_clip_raw);
            Some(())
        }
    })
    .ok_or_else(|| "QuartzBridge 类注入失败".to_string())
}

// ---------------------------------------------------------------------------
// Kotlin 壳层静态方法（Surface 视图显隐 / 方向 / 服务绑定）
// ---------------------------------------------------------------------------

fn call_activity_static(method: &str, sig: &str, args: &[JValueOwned]) -> bool {
    use jni::objects::JClass;
    use jni::objects::JValue;
    crate::with_jni(|env, ctx| unsafe {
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
        let values: Vec<JValue> = args.iter().map(|v| v.borrow()).collect();
        env.call_static_method(&cls, method, sig, &values).ok()?;
        Some(())
    })
    .is_some()
}

/// with_jni 便捷传参（暂存值，借用转发）。
enum JValueOwned {
    Bool(bool),
    Int(i32),
}

impl JValueOwned {
    fn borrow(&self) -> jni::objects::JValue {
        match self {
            JValueOwned::Bool(b) => jni::objects::JValue::Bool(u8::from(*b)),
            JValueOwned::Int(i) => jni::objects::JValue::Int(*i),
        }
    }
}

/// 显示游戏 Surface（Kotlin 创建 SurfaceView + 切横屏）。
pub fn show_game_surface() {
    if !call_activity_static("showGameSurfaceStatic", "()V", &[]) {
        eprintln!("[quartz] showGameSurfaceStatic 调用失败");
    }
}

/// 隐藏游戏 Surface（Kotlin 移除 SurfaceView + 恢复竖屏）。
pub fn hide_game_surface() {
    if !call_activity_static("hideGameSurfaceStatic", "()V", &[]) {
        eprintln!("[quartz] hideGameSurfaceStatic 调用失败");
    }
}

/// 带一个 String 参数的 MainActivity 静态方法调用（startGameServiceStatic）。
fn call_activity_string(method: &str, sig: &str, arg: &str) -> bool {
    use jni::objects::{JClass, JValue};
    crate::with_jni(|env, ctx| unsafe {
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
        let jarg = env.new_string(arg).ok()?;
        env.call_static_method(&cls, method, sig, &[JValue::Object(&jarg)])
            .ok()?;
        Some(())
    })
    .is_some()
}

// ---------------------------------------------------------------------------
// ART 侧 QuartzBridge native 转发（Kotlin external fun 绑到本库）
// ---------------------------------------------------------------------------

#[no_mangle]
pub unsafe extern "C" fn Java_com_quartz_launcher_QuartzBridge_setupSurface(
    env: *mut jni_sys::JNIEnv,
    _class: jni_sys::jclass,
    surface: jni_sys::jobject,
) -> jint {
    match BridgeApi::load() {
        Some(api) => (api.setup_surface)(env, surface),
        None => 0,
    }
}

#[no_mangle]
pub unsafe extern "C" fn Java_com_quartz_launcher_QuartzBridge_releaseSurface(
    _env: *mut jni_sys::JNIEnv,
    _class: jni_sys::jclass,
) {
    if let Some(api) = BridgeApi::load() {
        (api.release_surface)();
    }
}

#[no_mangle]
pub unsafe extern "C" fn Java_com_quartz_launcher_QuartzBridge_sendCursorPos(
    _env: *mut jni_sys::JNIEnv,
    _class: jni_sys::jclass,
    x: f32,
    y: f32,
) {
    if let Some(api) = BridgeApi::load() {
        (api.send_cursor_pos)(x, y);
    }
}

#[no_mangle]
pub unsafe extern "C" fn Java_com_quartz_launcher_QuartzBridge_sendMouseButton(
    _env: *mut jni_sys::JNIEnv,
    _class: jni_sys::jclass,
    button: jint,
    action: jint,
    mods: jint,
) {
    if let Some(api) = BridgeApi::load() {
        (api.send_mouse_button)(button, action, mods);
    }
}

#[no_mangle]
pub unsafe extern "C" fn Java_com_quartz_launcher_QuartzBridge_sendKey(
    _env: *mut jni_sys::JNIEnv,
    _class: jni_sys::jclass,
    key: jint,
    scancode: jint,
    action: jint,
    mods: jint,
) {
    if let Some(api) = BridgeApi::load() {
        (api.send_key)(key, scancode, action, mods);
    }
}

#[no_mangle]
pub unsafe extern "C" fn Java_com_quartz_launcher_QuartzBridge_sendChar(
    _env: *mut jni_sys::JNIEnv,
    _class: jni_sys::jclass,
    codepoint: jint,
    mods: jint,
) {
    if let Some(api) = BridgeApi::load() {
        (api.send_char)(codepoint, mods);
    }
}

#[no_mangle]
pub unsafe extern "C" fn Java_com_quartz_launcher_QuartzBridge_sendScroll(
    _env: *mut jni_sys::JNIEnv,
    _class: jni_sys::jclass,
    dx: f64,
    dy: f64,
) {
    if let Some(api) = BridgeApi::load() {
        (api.send_scroll)(dx, dy);
    }
}

#[no_mangle]
pub unsafe extern "C" fn Java_com_quartz_launcher_QuartzBridge_sendScreenSize(
    _env: *mut jni_sys::JNIEnv,
    _class: jni_sys::jclass,
    w: jint,
    h: jint,
) {
    if let Some(api) = BridgeApi::load() {
        (api.send_screen_size)(w, h);
    }
}

#[no_mangle]
pub unsafe extern "C" fn Java_com_quartz_launcher_QuartzBridge_isGrabbed(
    _env: *mut jni_sys::JNIEnv,
    _class: jni_sys::jclass,
) -> jboolean {
    match BridgeApi::load() {
        Some(api) => (api.is_grabbed)() as jboolean,
        None => 0,
    }
}

// ---------------------------------------------------------------------------
// :game 独立进程启动（v0.1.7 崩溃隔离）
// ---------------------------------------------------------------------------

/// 游戏运行中标记（launch 发起 -> 退出回调确认）。
static GAME_RUNNING: AtomicBool = AtomicBool::new(false);
/// 本次启动是否已上报退出（MSG_EXIT 与 binder death 双路径幂等）。
static EXIT_EMITTED: AtomicBool = AtomicBool::new(false);
/// 用户主动停止标记（区分崩溃 134 与停止 137）。
static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);
static SESSION_START_EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// 日志 tail 线程活跃标记。
static TAIL_ACTIVE: AtomicBool = AtomicBool::new(false);
/// 主进程 AppHandle（GameHost 回调 emit 事件用；launch 时注入）。
static APP_HANDLE: OnceLock<tauri::AppHandle> = OnceLock::new();
/// 当前启动版本号（退出事件负载）。
static STATE_VERSION: Mutex<String> = Mutex::new(String::new());
/// 当前启动日志文件句柄（qlog_emit 写入目标）。
static STATE_LOG_FILE: Mutex<Option<Arc<Mutex<Option<std::fs::File>>>>> = Mutex::new(None);
/// 当前游戏进程日志路径（:game stdout/stderr 直写；退出摘要 + 看门狗判定用）。
static STATE_GAME_LOG_PATH: Mutex<Option<PathBuf>> = Mutex::new(None);
/// 当前启动器侧日志路径（退出摘要第二段）。
static STATE_MAIN_LOG_PATH: Mutex<Option<PathBuf>> = Mutex::new(None);
/// tail 线程已读偏移（退出时同步排干剩余行，避免 250ms 轮询竞态丢掉最后的
/// 错误详情 —— 252 盲盒的根因之一：nativeRunGame 的 eprintln 与 MSG_EXIT
/// 几乎同时写入，tail 线程来不及读）。
static GAME_LOG_POS: Mutex<u64> = Mutex::new(0);

// v0.2.41：LastLaunch / RENDER_RETRY_USED / ensure_renderer_installed_for_retry
// / maybe_fallback_renderer_after_exit 全链路删除 —— 渲染层失败不再自动回退
// MobileGlues、不再自动重跑（用户裁定「能不能删除回退机制，直接报错」）：
// 选什么渲染层是用户的决定，启动器只负责把失败讲清楚（
// report_renderer_failure_if_any + 设置页渲染层卡片）。

pub fn game_running() -> bool {
    GAME_RUNNING.load(Ordering::SeqCst)
}

/// 读日志尾部（最多 max_lines 行，单行截断 400 字符）。
fn log_tail_text(path: Option<&Path>, max_lines: usize) -> Option<String> {
    let path = path?;
    let text = std::fs::read_to_string(path).ok()?;
    let lines: Vec<String> = text
        .lines()
        .rev()
        .take(max_lines)
        .map(|l| {
            if l.chars().count() > 400 {
                format!("{}…", l.chars().take(400).collect::<String>())
            } else {
                l.to_string()
            }
        })
        .collect();
    if lines.is_empty() {
        return None;
    }
    Some(lines.into_iter().rev().collect::<Vec<_>>().join("\n"))
}

/// 退出前把游戏日志尚未 tail 到的行同步写进控制台流（防秒退竞态丢错误详情）。
fn drain_game_log_to_console() {
    let path = match STATE_GAME_LOG_PATH.lock().ok().and_then(|g| g.clone()) {
        Some(p) => p,
        None => return,
    };
    let pos = GAME_LOG_POS.lock().ok().map(|p| *p).unwrap_or(0);
    let meta = match std::fs::metadata(&path) {
        Ok(m) => m,
        Err(_) => return,
    };
    if meta.len() <= pos {
        return;
    }
    let Ok(mut f) = std::fs::File::open(&path) else {
        return;
    };
    use std::io::{Read, Seek, SeekFrom};
    if f.seek(SeekFrom::Start(pos)).is_err() {
        return;
    }
    let mut buf = Vec::new();
    if f.read_to_end(&mut buf).is_err() {
        return;
    }
    if let Ok(mut p) = GAME_LOG_POS.lock() {
        *p = pos + buf.len() as u64;
    }
    let text = String::from_utf8_lossy(&buf);
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    if let Some(app) = APP_HANDLE.get() {
        if let Ok(g) = STATE_LOG_FILE.lock() {
            if let Some(lf) = g.as_ref() {
                // 最多补 100 行，且保持原顺序
                for line in lines
                    .iter()
                    .rev()
                    .take(100)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                {
                    qlog_emit(app, lf, "stdout", line);
                }
            }
        }
    }
}

/// 统一退出上报：隐藏游戏层 + 恢复竖屏 + emit launch://exit（附日志尾部）。幂等。
/// 调用方：GameHost.gameExited（:game 正常结束）/ gameProcessGone（崩溃/停止）/ 看门狗。
pub fn finish_game_exit(code: i32) {
    if EXIT_EMITTED.swap(true, Ordering::SeqCst) {
        return;
    }
    // 同步排干游戏日志剩余行：nativeRunGame 的错误详情（如 JNI_CreateJavaVM
    // 失败原因）与 MSG_EXIT 同窗期落盘，tail 线程轮询赶不上 —— 不排干就是盲盒。
    drain_game_log_to_console();
    // v0.2.41：渲染层失败直接报错（v0.2.7 自动回退 + v0.2.9 即时重试已删，
    // 用户裁定「能不能删除回退机制，直接报错」）—— 只写明失败与操作指引，
    // 不切渲染层、不自动重跑，随后照常 emit launch://exit。
    report_renderer_failure_if_any();
    GAME_RUNNING.store(false, Ordering::SeqCst);
    TAIL_ACTIVE.store(false, Ordering::SeqCst);
    hide_game_surface();
    if let Some(app) = APP_HANDLE.get() {
        let version = STATE_VERSION
            .lock()
            .ok()
            .map(|g| g.clone())
            .unwrap_or_default();
        // 崩溃证据直达 UI：游戏进程日志尾部 + 启动器日志尾部（用户下次反馈可直接粘贴）。
        let game_tail = log_tail_text(
            STATE_GAME_LOG_PATH
                .lock()
                .ok()
                .and_then(|g| g.clone())
                .as_deref(),
            40,
        );
        let main_tail = log_tail_text(
            STATE_MAIN_LOG_PATH
                .lock()
                .ok()
                .and_then(|g| g.clone())
                .as_deref(),
            16,
        );
        // v0.2.41 崩溃分析（用户裁定「能不能添加崩溃分析系统，要复杂高级的」）：
        // 退出即分析 —— 游戏全文（截 2MB）+ 启动器尾部 + logcat crash / hs_err
        // 证据 → 规则库 + 栈摘要 + 启动时间线 → 落盘 game_root/crash-reports/
        // + crash://report 事件；headline/severity/id 随 launch://exit 直达退出卡。
        // 开关：设置→诊断（默认开）。
        let user_stopped = STOP_REQUESTED.swap(false, Ordering::SeqCst);
        let effective_code = if user_stopped { 0 } else { code };
        let session_start = SESSION_START_EPOCH.load(Ordering::SeqCst);
        let mut analysis_headline: Option<String> = None;
        let mut analysis_severity: Option<String> = None;
        let mut analysis_id: Option<String> = None;
        if quartz_core::settings::load().crash_analysis.unwrap_or(true) {
            let game_log = quartz_core::crash::read_log_head(
                STATE_GAME_LOG_PATH
                    .lock()
                    .ok()
                    .and_then(|g| g.clone())
                    .as_deref(),
            )
            .unwrap_or_default();
            let game_log_file = STATE_GAME_LOG_PATH
                .lock()
                .ok()
                .and_then(|g| g.clone())
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
            let evidence = if user_stopped || effective_code == 0 {
                Vec::new()
            } else {
                collect_crash_evidence(session_start)
            };
            let extra: Vec<(&str, &str)> = evidence
                .iter()
                .map(|(a, b)| (a.as_str(), b.as_str()))
                .collect();
            let analysis = quartz_core::crash::analyze_with_options(
                effective_code,
                &version,
                &game_log,
                main_tail.as_deref().unwrap_or(""),
                &extra,
                game_log_file.as_deref(),
                user_stopped,
            );
            analysis_headline = Some(analysis.headline.clone());
            analysis_severity = Some(quartz_core::crash::severity_tag(&analysis.severity));
            quartz_core::crash::mark_session_clean_exit();
            let is_real_crash = !user_stopped
                && matches!(
                    analysis.severity,
                    quartz_core::crash::Severity::Fatal | quartz_core::crash::Severity::Error
                );
            if is_real_crash {
                match quartz_core::crash::write_report(&analysis) {
                    Ok(id) => analysis_id = Some(id),
                    Err(e) => append_state_log(&format!("[quartz] 崩溃报告落盘失败：{e}")),
                }
                let _ = app.emit("crash://report", &analysis);
                append_state_log(&format!(
                    "[quartz] 崩溃分析完成：{}（详情见日志页「崩溃分析」卡）",
                    analysis.headline
                ));
                // 真实崩溃异步上报匿名遥测摘要（仅规则 ID + 严重度 + MC 版本，受遥测总开关门控）
                let rule_id = analysis
                    .findings
                    .iter()
                    .find(|f| f.severity >= quartz_core::crash::Severity::Error)
                    .map(|f| f.rule_id.clone())
                    .unwrap_or_else(|| format!("exit_{effective_code}"));
                let sev_str = quartz_core::crash::severity_tag(&analysis.severity);
                let mc_ver = version.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = quartz_core::telemetry::report_crash(
                        "java_crash",
                        &rule_id,
                        &sev_str,
                        &mc_ver,
                    )
                    .await;
                });
            }
        }
        let mut tail = String::new();
        match game_tail {
            Some(t) => tail.push_str(&format!("--- 游戏进程日志尾部 ---\n{t}")),
            None => tail.push_str("--- 游戏进程日志为空（进程未产出任何输出） ---"),
        }
        if let Some(t) = main_tail {
            tail.push_str(&format!("\n\n--- 启动器日志尾部 ---\n{t}"));
        }
        let _ = app.emit(
            "launch://exit",
            &LaunchExit {
                code: effective_code,
                version,
                log_file: None,
                log_tail: if tail.is_empty() { None } else { Some(tail) },
                analysis_headline,
                analysis_severity,
                analysis_id,
            },
        );
    }
}

/// v0.2.41 崩溃证据采集（同步轻量，仅退出时一次）：
/// logcat crash 缓冲尾 40 行 + 最近一份 JVM hs_err 头 40 行。
/// 失败静默（证据缺失只影响分析置信度，不影响退出流程）。
fn collect_crash_evidence(session_start_epoch: u64) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Ok(o) = std::process::Command::new("logcat")
        .args(["-d", "-b", "crash", "-t", "40"])
        .output()
    {
        let text = String::from_utf8_lossy(&o.stdout).into_owned();
        if !text.trim().is_empty() {
            out.push(("logcat-crash".into(), text));
        }
    }
    if let Some(hs) = latest_hs_err(40, session_start_epoch) {
        out.push(("hs_err".into(), hs));
    }
    out
}

/// game_root/logs/ 下本次会话启动之后新产生的 hs_err_*.log 头部（防止历史旧崩溃串台误报）。
fn latest_hs_err(head_lines: usize, session_start_epoch: u64) -> Option<String> {
    let dir = quartz_core::paths::game_root().join("logs");
    let min_time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(session_start_epoch.saturating_sub(2));
    let mut best: Option<(std::time::SystemTime, std::path::PathBuf)> = None;
    for e in std::fs::read_dir(&dir).ok()?.flatten() {
        let p = e.path();
        let is_hs_err = p
            .file_name()
            .and_then(|n| n.to_str())
            .map_or(false, |n| n.starts_with("hs_err_"));
        if !is_hs_err {
            continue;
        }
        // 单条 metadata 失败跳过该条目（不能 ? —— 会丢整份证据）
        let Ok(mt) = e.metadata().and_then(|m| m.modified()) else {
            continue;
        };
        if session_start_epoch > 0 && mt < min_time {
            continue;
        }
        if best.as_ref().map_or(true, |(t, _)| mt > *t) {
            best = Some((mt, p));
        }
    }
    let (_, path) = best?;
    let text = std::fs::read_to_string(&path).ok()?;
    Some(text.lines().take(head_lines).collect::<Vec<_>>().join("\n"))
}

fn append_state_log(line: &str) {
    if let Some(app) = APP_HANDLE.get() {
        if let Ok(g) = STATE_LOG_FILE.lock() {
            if let Some(lf) = g.as_ref() {
                qlog_emit(app, lf, "quartz", line);
            }
        }
    }
}

// v0.2.41 渲染层失败直接报错（替代 v0.2.7 自动回退 + v0.2.9 即时重试，用户
// 裁定「能不能删除回退机制，直接报错」）：检测 :game 退出日志中的渲染层 EGL
// 失败标记（QUARTZ_RENDERER_EGL_FAIL 来自 :game 内预检 probe_renderer_egl；
// 兼容桥接层迟败路径的「EGL 初始化失败」行），只写明报错与操作指引，
// 不再切换渲染层、不再自动重跑。
fn report_renderer_failure_if_any() {
    let Some(path) = STATE_GAME_LOG_PATH.lock().ok().and_then(|g| g.clone()) else {
        return;
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return;
    };
    // 只扫退出前的尾部（预检标记在末尾；桥接层迟败标记距尾部 ≤100 行）。
    let tail: String = text
        .lines()
        .rev()
        .take(120)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join("\n");
    if !(tail.contains("QUARTZ_RENDERER_EGL_FAIL") || tail.contains("EGL 初始化失败")) {
        return;
    }
    let active = crate::renderers::active();
    append_state_log(&format!(
        "[quartz] 渲染层「{active}」在该设备 EGL 初始化失败（详见上方错误）。\
         v0.2.41 起不再自动回退：请到 设置→环境→渲染层 更换其它渲染层\
         （如 gl4es / MobileGlues），或重装当前渲染层后重试"
    ));
}

/// 停止游戏：向 :game 进程服务发 MSG_STOP（服务自杀进程），
/// UI 恢复由 binder death 回调（gameProcessGone）完成。
pub fn stop_game_process() {
    STOP_REQUESTED.store(true, Ordering::SeqCst);
    let _ = call_activity_static("stopGameServiceStatic", "()V", &[]);
}

/// 【v0.2.7 已移除】致命信号拦截（SIGABRT/SIGBUS/SIGFPE/SIGILL 干净退出）。
/// 移除原因（两个独立的实锤）：
/// ① 采集实现有 aarch64 结构体错位 —— SigMContext 首字段 fault_address 在
///    kernel arm64 sigcontext（regs[31], sp, pc, pstate, __reserved）里**不存在**
///    （那是 x86 布局），整体移位 8 字节：记录的 fault 实为 x0、lr 实为 sp、
///    pc 实为 pstate……v0.2.4/v0.2.6 全部「fatal signal」记录（pc=0xb8、sp=0、
///    fault=0x80001204）因此都是移位垃圾，v0.2.5/v0.2.6 的「设备 ucontext 不可信」
///    结论也源于这个 bug（两次启动逐位一致 = 真实寄存器本就确定，不是假快照）。
/// ② 拦截本身吞掉 tombstone：SIGILL/SIGABRT 走本拦截即 _exit，debuggerd 不产
///    报告，只剩错位寄存器；而 SIGSEGV（不拦）的 19:10 tombstone 反而完整可用
///    （pc=0、lr=匿名段+0x99a8 指纹即由它定位）。HyperOS 实测 :game 崩溃走
///    debuggerd 不影响启动器 UI（binder death 恢复，2026-11-24 19:10 验证）。
/// 结论：所有致命信号统一交还原生链 → debuggerd tombstone（logcat crash 缓冲
/// 由下方 gameProcessGone 兜底采集进 launch 日志），下轮崩溃可精确符号化。
/// SIGSEGV 不插桩的 v0.2.6 结论不变（HotSpot 隐式空检查依赖原生处理链）。

// 【v0.2.6 已移除】SIGSEGV pc=0 专诊处理器（v0.2.5 引入，实机为害）：
// 设计上 pc!=0 转发原处理器、pc==0 落盘现场，但设备实机（Android 15 / MTK，
// ART sigchain 与 HotSpot 信号处理链并存）证明其 ucontext 读取不可信 ——
// 两次独立启动的「寄存器现场」逐位一致（真实快照不可能），fault=0x80001204
// 恰为 HotSpot 堆基址 0x800000000+offset 的隐式空检查指纹，却被按「pc=0
// 调空指针」误杀 —— 游戏在 FindClass(主类) 的类加载期第一次隐式空检查处
// 直接退出（「直接崩溃」，MC 未进 main）。结论：**SIGSEGV 一律不插桩**，
// HotSpot/aarch64 的隐式空检查、栈守卫、安全点轮询依赖原生处理链
// （sigchain → HotSpot javaSignalHandler）完整工作；真实 pc=0 崩溃的取证
// 走 debuggerd tombstone（v0.2.3/v0.2.4 实测可靠，0x99a8 闭包指纹即由它定位）。

/// 主进程回调：:game 进程正常结束（GameService 发 MSG_EXIT 后自杀）。
#[no_mangle]
pub unsafe extern "C" fn Java_com_quartz_launcher_GameHost_gameExited(
    _env: *mut jni_sys::JNIEnv,
    _obj: jni_sys::jobject,
    code: jint,
) {
    append_state_log(&format!("[quartz] 游戏进程退出，代码 {code}"));
    finish_game_exit(code as i32);
}

/// 主进程回调：:game 进程死亡（binder death：原生崩溃 / killProcess）。
#[no_mangle]
pub unsafe extern "C" fn Java_com_quartz_launcher_GameHost_gameProcessGone(
    _env: *mut jni_sys::JNIEnv,
    _obj: jni_sys::jobject,
) {
    let stopped = STOP_REQUESTED.load(Ordering::SeqCst);
    // v0.2.16：正常退出（gameExited 已收尾，EXIT_EMITTED=true）不再采集
    // crash 缓冲 —— v0.2.15 实机教训：zink 预检 252 干净退出后 binder death
    // 仍触发本回调，把探针隔离子进程的预期 tombstone（fork 子进程 SIGSEGV，
    // 符合设计）当游戏崩溃证据整段搬进启动日志，用户误读为「游戏又崩了」。
    // 只有「进程本身异常死亡」（EXIT_EMITTED 仍为 false）才值得采证。
    let clean_exit = EXIT_EMITTED.load(Ordering::SeqCst);
    if !EXIT_EMITTED.load(Ordering::SeqCst) {
        append_state_log(if stopped {
            "[quartz] 游戏进程已停止"
        } else {
            "[quartz] 游戏进程异常终止（原生崩溃），已自动恢复启动器界面"
        });
    }
    finish_game_exit(if stopped { 137 } else { 134 });
    // 崩溃证据补充采集（异步，不拖慢 UI 恢复）：v0.2.7 起致命信号一律交还
    // 原生链（拦截器已移除），debuggerd tombstone 会落 logcat crash 缓冲，
    // 此处把缓冲采集进 launch 日志；JVM hs_err 同步回收（SIGABRT 家族）。
    if !stopped && !clean_exit {
        std::thread::spawn(|| {
            let out = std::process::Command::new("logcat")
                .args(["-d", "-b", "crash", "-t", "200"])
                .output();
            if let Ok(o) = out {
                let text = String::from_utf8_lossy(&o.stdout);
                // 40 行才能覆盖异常头（FATAL EXCEPTION / 异常类名 / Process 行）：
                // 只取 12 行会把栈中部留下、根因行丢掉（设备日志曾验证此坑）。
                let recent: Vec<&str> = text.lines().rev().take(40).collect();
                for line in recent.into_iter().rev() {
                    if line.trim().is_empty() {
                        continue;
                    }
                    append_state_log(&format!("[logcat-crash] {line}"));
                }
            }
            // v0.2.4 新增：回收 HotSpot hs_err（SIGABRT 家族崩溃时 JVM 先写完
            // hs_err 再 abort，本拦截把进程转为干净退出 —— hs_err 是唯一含
            // 完整崩溃现场（SIGSEGV pc=0 / 空函数指针调用帧）的证据文件）。
            // 只取 15 分钟内新写的文件，避免混入历史运行的旧报告。
            let cutoff = std::time::SystemTime::now() - std::time::Duration::from_secs(15 * 60);
            let mut best: Option<(std::time::SystemTime, std::path::PathBuf)> = None;
            if let Ok(rd) = std::fs::read_dir(crate::paths::game_root().join("logs")) {
                for e in rd.flatten() {
                    let name = e.file_name().to_string_lossy().into_owned();
                    if !(name.starts_with("hs_err_") && name.ends_with(".log")) {
                        continue;
                    }
                    if let Ok(mt) = e.metadata().and_then(|m| m.modified()) {
                        if mt < cutoff {
                            continue;
                        }
                        if best.as_ref().map(|(t, _)| mt > *t).unwrap_or(true) {
                            best = Some((mt, e.path()));
                        }
                    }
                }
            }
            if let Some((_, p)) = best {
                if let Ok(text) = std::fs::read_to_string(&p) {
                    append_state_log(&format!("[hs_err] 来源：{}", p.display()));
                    for line in text.lines().take(80) {
                        append_state_log(&format!("[hs_err] {line}"));
                    }
                }
            }
        });
    }
}

/// 主进程回调：:game 进程上报鼠标 grab 状态（GameService 转发桥回调）。
#[no_mangle]
pub unsafe extern "C" fn Java_com_quartz_launcher_GameHost_grabChanged(
    _env: *mut jni_sys::JNIEnv,
    _obj: jni_sys::jobject,
    grabbed: jboolean,
) {
    // grab 状态的 UI 反馈由 Kotlin 侧 GameHost Handler 直接处理，
    // 这里仅留 JNI 挂点（未来 Rust 侧需要感知时使用）。
    let _ = grabbed;
}

/// 实时控制台单行上限（v0.2.44）：模组/崩溃打印巨型单行（数 MB 的 JSON/
/// base64/映射表）经 launch://log 直达 WebView，Svelte 每行一个 .console-line
/// div 无上限渲染 —— WebView 布局冻结 = 用户视角「日志页面打不开、整个 UI
/// 点不动」（演示站数据小无法复现，实机 v0.2.43 反馈实锤场景）。日志文件
/// 仍写全文（截断只影响 UI 转发），退出摘要另有 400 字符/行上限。
const QLOG_LINE_MAX: usize = 2000;

fn qlog_emit(
    app: &tauri::AppHandle,
    log_file: &Arc<Mutex<Option<std::fs::File>>>,
    source: &str,
    line: &str,
) {
    // UI 转发截断（文件写全文）；超长行尾缀标记实际长度便于用户理解。
    let ui_line = if line.chars().count() > QLOG_LINE_MAX {
        let skipped = line.chars().count() - QLOG_LINE_MAX;
        let mut s: String = line.chars().take(QLOG_LINE_MAX).collect();
        s.push_str(&format!(
            "…〔超长行已截断，省略 {skipped} 字符；全文见日志文件〕"
        ));
        s
    } else {
        line.to_string()
    };
    let _ = app.emit(
        "launch://log",
        &LaunchLog {
            source: source.into(),
            line: ui_line,
        },
    );
    // v0.2.66：启动流程事件同步写入启动器事件日志（launcher-*.log）。
    // stdout 是游戏进程输出，已有独立 game-*.log 全量落盘，此处不重复记录；
    // 其余 source（quartz / 崩溃证据 / 看门狗等）均为启动器自身事件。
    if source != "stdout" {
        quartz_core::eventlog::event("LAUNCH", &format!("[{source}] {line}"));
    }
    if let Ok(mut guard) = log_file.lock() {
        if let Some(f) = guard.as_mut() {
            use std::io::Write;
            let _ = writeln!(f, "[{source}] {line}");
            let _ = f.flush();
        }
    }
}

/// 启动规格（主进程装配 -> spec 文件 -> :game 进程读取执行）。
/// game_root/runtime_dir（v0.1.8）：:game 是独立进程，paths 模块的进程级注入
/// static 在该进程不存在 —— 必须随 spec 传入并在 run_game_from_spec 顶部
/// 重新注入，否则 tagfix/hook jar/tmp/java.library.path/渲染层全部解析到
/// 错误回退路径（v0.1.7 游戏秒崩的根因）。
#[derive(serde::Serialize, serde::Deserialize)]
pub struct GameSpec {
    pub version_id: String,
    pub main_class: String,
    pub workdir: String,
    pub jre_home: String,
    /// 原始 JVM 参数（-cp 对；tmp/library.path 相关项在 :game 侧重新注入）
    pub jvm_args: Vec<String>,
    pub game_args: Vec<String>,
    /// Mojang 版本 natives 目录（含在 java.library.path 尾部）
    pub natives_dir: String,
    pub log_path: String,
    /// 主进程解析的游戏根目录（含 .minecraft / logs / accounts.json）
    pub game_root: String,
    /// 主进程解析的可 exec 运行时目录（JVM pack / 渲染层 / LWJGL / 桥 / hook jar）
    pub runtime_dir: String,
    /// v0.2.45：MC 26.3+ SDL3 模式（LWJGL 3.4.1 运行时 + libSDL3 + 官方
    /// org.libsdl.app Java 层 + GameSdlActivity 透明窗口）。默认 false =
    /// 经典 GLFW 管线（pojavexec 显示桥），向后兼容旧 spec 文件。
    #[serde(default)]
    pub sdl: bool,
    /// v0.2.47 JEP 486：JRE 大版本随 spec 下发 —— JDK 24+ 彻底移除
    /// SecurityManager，:game 侧据此裁剪 -Djava.security.manager 选项并
    /// 跳过退出捕获 hook 安装。serde default 0 兼容旧 spec（0 < 24 → 旧路径）。
    #[serde(default)]
    pub major: u32,
}

/// :game 独立进程启动主流程（v0.1.7 崩溃隔离重构）。
/// 主进程侧只做：装配 spec -> 落盘 -> 显示游戏视图 -> 绑定 :game 服务；
/// JVM 的创建与运行全部在 :game 进程（GameService.nativeRunGame）。
/// 前置：JVM pack / LWJGL pack / 渲染层 / 显示桥文件均已就位。
pub fn launch_via_game_process(
    version_id: String,
    plan: crate::jvmops::LaunchPlan,
    major: u32,
    app: tauri::AppHandle,
    log_file: Arc<Mutex<Option<std::fs::File>>>,
    log_path: &Path,
) -> Result<(), String> {
    let _ = APP_HANDLE.set(app.clone());
    EXIT_EMITTED.store(false, Ordering::SeqCst);
    STOP_REQUESTED.store(false, Ordering::SeqCst);
    SESSION_START_EPOCH.store(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
        Ordering::SeqCst,
    );
    TAIL_ACTIVE.store(true, Ordering::SeqCst);
    GAME_RUNNING.store(true, Ordering::SeqCst);
    if let Ok(mut g) = STATE_VERSION.lock() {
        *g = version_id.clone();
    }
    if let Ok(mut g) = STATE_LOG_FILE.lock() {
        *g = Some(log_file.clone());
    }

    let jre_home = crate::runtime::install_dir(major);
    // 游戏进程输出独立落盘（与启动器日志分离）：tail 只跟游戏输出，
    // 看门狗以“游戏日志是否产出内容”判定 :game 是否真的跑起来了。
    let game_log_path = log_path
        .parent()
        .map(|dir| {
            dir.join(format!(
                "game-{}.log",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0)
            ))
        })
        .unwrap_or_else(|| log_path.to_path_buf());
    if let Ok(mut g) = STATE_GAME_LOG_PATH.lock() {
        *g = Some(game_log_path.clone());
    }
    if let Ok(mut g) = STATE_MAIN_LOG_PATH.lock() {
        *g = Some(log_path.to_path_buf());
    }
    let spec = GameSpec {
        version_id: version_id.clone(),
        main_class: plan.main_class.clone(),
        workdir: plan.working_dir.to_string_lossy().into_owned(),
        jre_home: jre_home.to_string_lossy().into_owned(),
        jvm_args: plan.jvm_args.clone(),
        game_args: plan.game_args.clone(),
        natives_dir: plan.natives_dir.to_string_lossy().into_owned(),
        log_path: game_log_path.to_string_lossy().into_owned(),
        game_root: crate::paths::game_root().to_string_lossy().into_owned(),
        runtime_dir: crate::paths::runtime_dir().to_string_lossy().into_owned(),
        // v0.2.45：SDL3 模式（MC 26.3+ 且运行时就绪，主进程已 ensure）——
        // :game 侧据此切 SDL 窗口管线（GameSdlActivity + LWJGL 3.4.1 + libSDL3）
        sdl: quartz_core::sdl::needs_sdl(&version_id) && quartz_core::sdl::is_installed(),
        // v0.2.47 JEP 486：JRE 大版本随 spec 下发（:game 侧裁剪 SM 选项用）
        major,
    };

    // spec 落盘（内部目录，:game 进程同 uid 可读）
    let spec_path = crate::paths::runtime_dir().join("game-spec.json");
    let json = serde_json::to_string(&spec).map_err(|e| format!("spec 序列化失败：{e}"))?;
    std::fs::write(&spec_path, json).map_err(|e| format!("spec 写入失败：{e}"))?;

    qlog_emit(
        &app,
        &log_file,
        "quartz",
        &format!(
            "[quartz] 启动模式：:game 独立进程 JVM + Rust 显示桥（崩溃不影响启动器 UI）；游戏输出：{}",
            game_log_path.display()
        ),
    );

    // 显示游戏视图（横屏 SurfaceView）+ 绑定 :game 服务
    show_game_surface();
    let ok = call_activity_string(
        "startGameServiceStatic",
        "(Ljava/lang/String;)V",
        &spec_path.to_string_lossy(),
    );
    if !ok {
        TAIL_ACTIVE.store(false, Ordering::SeqCst);
        GAME_RUNNING.store(false, Ordering::SeqCst);
        hide_game_surface();
        return Err("绑定 :game 游戏进程服务失败".into());
    }

    // tail 线程：:game 进程把 stdout/stderr 直写游戏日志文件，主进程跟踪新行
    // -> launch://log（WebView 实时控制台）。退出回调会把 TAIL_ACTIVE 置否。
    let tail_app = app.clone();
    let tail_lf = log_file.clone();
    let tail_path = game_log_path.clone();
    std::thread::spawn(move || {
        use std::io::{Read, Seek, SeekFrom};
        let mut pos: u64 = std::fs::metadata(&tail_path).map(|m| m.len()).unwrap_or(0);
        // 上限 40 分钟（游戏长跑时 tail 静默停止，日志文件仍在实时落盘）
        for _ in 0..(40 * 60 * 4) {
            if !TAIL_ACTIVE.load(Ordering::SeqCst) {
                break;
            }
            if let Ok(meta) = std::fs::metadata(&tail_path) {
                if meta.len() > pos {
                    if let Ok(mut f) = std::fs::File::open(&tail_path) {
                        let _ = f.seek(SeekFrom::Start(pos));
                        let mut buf = Vec::new();
                        if f.read_to_end(&mut buf).is_ok() {
                            pos += buf.len() as u64;
                            if let Ok(mut p) = GAME_LOG_POS.lock() {
                                *p = pos;
                            }
                            let text = String::from_utf8_lossy(&buf);
                            for line in text.lines() {
                                if line.trim().is_empty() {
                                    continue;
                                }
                                qlog_emit(&tail_app, &tail_lf, "stdout", line);
                            }
                        }
                    }
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
    });

    // 看门狗：正常路径下 :game 进程在 MSG_INIT 后 1 秒内就会向游戏日志写入
    // 首行输出（日志重定向先于一切）。20 秒仍空 = 服务没起来 / spec 未送达 /
    // 进程秒死（失败于 loadLibrary 等极早期阶段，binder 死亡都来不及触发）——
    // 强制结束并恢复启动器 UI，避免黑屏 Surface 永久悬挂。
    std::thread::spawn(move || {
        let game_log = game_log_path.clone();
        let stop_app = app.clone();
        for _ in 0..40 {
            std::thread::sleep(std::time::Duration::from_millis(500));
            if !TAIL_ACTIVE.load(Ordering::SeqCst) {
                return; // 已退出（MSG_EXIT / binder death），看门狗退位
            }
            if std::fs::metadata(&game_log)
                .map(|m| m.len() > 0)
                .unwrap_or(false)
            {
                return; // 游戏进程已产出输出，启动正常
            }
        }
        if EXIT_EMITTED.load(Ordering::SeqCst) {
            return;
        }
        qlog_emit(
            &stop_app,
            &log_file,
            "quartz",
            "[quartz] 看门狗：游戏进程 20 秒无任何输出（服务未启动 / spec 未送达 / 进程秒死），强制恢复启动器",
        );
        let _ = call_activity_static("stopGameServiceStatic", "()V", &[]);
        finish_game_exit(253);
    });
    Ok(())
}

// ---------------------------------------------------------------------------
// :game 进程执行体（GameService.nativeRunGame）
// ---------------------------------------------------------------------------

/// 显示桥注入（:game 进程版）：以给定 env/ctx（GameService 实例）注册
/// grab/剪贴板回调。与 ensure_bridge_loaded 逻辑一致，但不依赖 ndk-context
///（:game 进程没有 Tauri 胶水，ndk_context 为空）。
/// v0.2.50：装载失败先自愈（:game 进程内重落位内嵌桥 .so）再重试一次，
/// 最终失败带逐候选诊断 —— 见 bridge_api_with_heal。
unsafe fn bridge_init_with(env: EnvPtr, ctx: jni_sys::jobject) -> Result<(), String> {
    let api = bridge_api_with_heal().ok_or_else(|| bridge_load_err("显示桥装载失败"))?;
    static INITED: AtomicBool = AtomicBool::new(false);
    if INITED.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    let tbl = &**env;
    // 防御：清上游遗留挂起异常（同 with_jni 教训）
    if (tbl.ExceptionCheck.unwrap())(env) != 0 {
        (tbl.ExceptionClear.unwrap())(env);
    }
    // ctx.getClassLoader()
    let ctx_cls = (tbl.GetObjectClass.unwrap())(env, ctx);
    let get_loader_mid = (tbl.GetMethodID.unwrap())(
        env,
        ctx_cls,
        c"getClassLoader".as_ptr(),
        c"()Ljava/lang/ClassLoader;".as_ptr(),
    );
    let loader = (tbl.CallObjectMethodA.unwrap())(env, ctx, get_loader_mid, ptr::null());
    if loader.is_null() {
        (tbl.ExceptionClear.unwrap())(env);
        return Err("ClassLoader 获取失败".into());
    }
    // loader.loadClass("com.quartz.launcher.QuartzBridge")
    let str_cls = (tbl.FindClass.unwrap())(env, c"java/lang/String".as_ptr());
    if str_cls.is_null() {
        (tbl.ExceptionClear.unwrap())(env);
        return Err("java/lang/String 未找到".into());
    }
    let name = (tbl.NewStringUTF.unwrap())(env, c"com.quartz.launcher.QuartzBridge".as_ptr());
    let cls_cls = (tbl.GetObjectClass.unwrap())(env, loader);
    let load_mid = (tbl.GetMethodID.unwrap())(
        env,
        cls_cls,
        c"loadClass".as_ptr(),
        c"(Ljava/lang/String;)Ljava/lang/Class;".as_ptr(),
    );
    let jargs = jni_sys::jvalue { l: name };
    let cls_obj = (tbl.CallObjectMethodA.unwrap())(env, loader, load_mid, &jargs);
    if cls_obj.is_null() {
        (tbl.ExceptionClear.unwrap())(env);
        return Err("QuartzBridge 类加载失败".into());
    }
    let gref = (tbl.NewGlobalRef.unwrap())(env, cls_obj);
    if gref.is_null() {
        (tbl.ExceptionClear.unwrap())(env);
        return Err("全局引用创建失败".into());
    }
    let m_grab = (tbl.GetStaticMethodID.unwrap())(
        env,
        gref,
        c"onGrabStateChanged".as_ptr(),
        c"(Z)V".as_ptr(),
    );
    let m_clip = (tbl.GetStaticMethodID.unwrap())(
        env,
        gref,
        c"accessAndroidClipboard".as_ptr(),
        c"(ILjava/lang/String;)Ljava/lang/String;".as_ptr(),
    );
    if m_grab.is_null() || m_clip.is_null() {
        (tbl.ExceptionClear.unwrap())(env);
        return Err("回调方法注入失败".into());
    }
    // ART JavaVM（从当前 env 取，不依赖 ndk-context）
    let mut vm: VmPtr = ptr::null_mut();
    let rc = (tbl.GetJavaVM.unwrap())(env, &mut vm);
    if rc != JNI_OK || vm.is_null() {
        return Err("ART JavaVM 获取失败".into());
    }
    (api.init)(vm, gref, m_grab, m_clip);
    eprintln!("[quartz] 显示桥已注入 :game 进程 ART 侧");
    Ok(())
}

/// 调用 QuartzBridge.latestSurface()（静态，返回最近收到的有效 Surface 或 null）。
unsafe fn quartz_bridge_latest_surface(
    env: EnvPtr,
    ctx: jni_sys::jobject,
) -> Option<jni_sys::jobject> {
    let tbl = &**env;
    if (tbl.ExceptionCheck.unwrap())(env) != 0 {
        (tbl.ExceptionClear.unwrap())(env);
    }
    let ctx_cls = (tbl.GetObjectClass.unwrap())(env, ctx);
    let get_loader_mid = (tbl.GetMethodID.unwrap())(
        env,
        ctx_cls,
        c"getClassLoader".as_ptr(),
        c"()Ljava/lang/ClassLoader;".as_ptr(),
    );
    let loader = (tbl.CallObjectMethodA.unwrap())(env, ctx, get_loader_mid, ptr::null());
    if loader.is_null() {
        (tbl.ExceptionClear.unwrap())(env);
        return None;
    }
    let str_cls = (tbl.FindClass.unwrap())(env, c"java/lang/String".as_ptr());
    if str_cls.is_null() {
        (tbl.ExceptionClear.unwrap())(env);
        return None;
    }
    let name = (tbl.NewStringUTF.unwrap())(env, c"com.quartz.launcher.QuartzBridge".as_ptr());
    let cls_cls = (tbl.GetObjectClass.unwrap())(env, loader);
    let load_mid = (tbl.GetMethodID.unwrap())(
        env,
        cls_cls,
        c"loadClass".as_ptr(),
        c"(Ljava/lang/String;)Ljava/lang/Class;".as_ptr(),
    );
    let jargs = jni_sys::jvalue { l: name };
    let cls_obj = (tbl.CallObjectMethodA.unwrap())(env, loader, load_mid, &jargs);
    if cls_obj.is_null() {
        (tbl.ExceptionClear.unwrap())(env);
        return None;
    }
    let mid = (tbl.GetStaticMethodID.unwrap())(
        env,
        cls_obj,
        c"latestSurface".as_ptr(),
        c"()Landroid/view/Surface;".as_ptr(),
    );
    if mid.is_null() {
        (tbl.ExceptionClear.unwrap())(env);
        return None;
    }
    let out = (tbl.CallStaticObjectMethodA.unwrap())(env, cls_obj, mid, ptr::null());
    if (tbl.ExceptionCheck.unwrap())(env) != 0 {
        (tbl.ExceptionClear.unwrap())(env);
        return None;
    }
    if out.is_null() {
        None
    } else {
        Some(out)
    }
}

/// JNI 返回码符号化（设备日志直读，不再对着 252 猜）。
fn jvm_rc_name(rc: jint) -> &'static str {
    match rc {
        0 => "JNI_OK",
        -1 => "JNI_ERR",
        -2 => "JNI_EDETACHED",
        -3 => "JNI_EVERSION",
        -4 => "JNI_ENOMEM（内存/地址空间预留失败）",
        -5 => "JNI_EEXIST（VM 已存在）",
        -6 => "JNI_EINVAL（参数非法）",
        _ => "未知返回码",
    }
}

/// 进程内存态势（CreateJavaVM 失败诊断用）。
fn memory_profile() -> String {
    let mut out = Vec::new();
    if let Ok(s) = std::fs::read_to_string("/proc/self/status") {
        for l in s.lines() {
            if l.starts_with("VmSize") || l.starts_with("VmRSS") {
                out.push(l.trim().to_string());
            }
        }
    }
    if let Ok(s) = std::fs::read_to_string("/proc/meminfo") {
        if let Some(l) = s.lines().find(|l| l.starts_with("MemAvailable")) {
            out.push(l.trim().to_string());
        }
    }
    if out.is_empty() {
        out.push("(内存信息不可读)".into());
    }
    out.join(" | ")
}

/// :game 进程入口（GameService.nativeRunGame JNI 调用）：
/// 读取启动规格 -> 日志重定向 -> 环境准备 -> Surface 等待 ->
/// dlopen JVM -> CreateJavaVM（失败带诊断+最小集重试）-> 退出捕获 -> 调用 main。
unsafe fn run_game_from_spec(
    env: EnvPtr,
    ctx: jni_sys::jobject,
    spec_path: &str,
) -> Result<i32, String> {
    let raw = std::fs::read_to_string(spec_path).map_err(|e| format!("spec 读取失败：{e}"))?;
    let spec: GameSpec = serde_json::from_str(&raw).map_err(|e| format!("spec 解析失败：{e}"))?;

    // 0) 路径重注入（v0.1.8 根因修复，必须先于一切路径使用）：:game 是独立
    //    进程，quartz-core 的 RUNTIME_ROOT/RUNTIME_JRES_ROOT 在本进程为空 ——
    //    不注入则 tagfix/hook jar/tmp/java.library.path/渲染层/LWJGL 全部解析
    //    到错误的回退路径（Android 11+ FUSE 上甚至不可写）→ JVM/游戏秒崩。
    //    重注入后 quartz-core 全部路径/渲染层/LWJGL 函数在本进程即恢复正确。
    crate::paths::set_runtime_root(PathBuf::from(&spec.game_root));
    crate::paths::set_runtime_jres_root(PathBuf::from(&spec.runtime_dir));

    // 0) stdout/stderr 直写日志文件（先于一切：本函数所有输出都进日志）
    {
        let c = CString::new(spec.log_path.clone()).map_err(|_| "日志路径含 NUL")?;
        let fd = libc::open(
            c.as_ptr(),
            libc::O_WRONLY | libc::O_CREAT | libc::O_APPEND,
            0o644,
        );
        if fd >= 0 {
            libc::dup2(fd, 1);
            libc::dup2(fd, 2);
            if fd > 2 {
                libc::close(fd);
            }
        } else {
            eprintln!("[quartz] 日志文件打开失败（输出将进 logcat）");
        }
    }
    eprintln!(
        "[quartz] :game 进程 {} 启动（OpenJDK JVM 独立进程模式）",
        std::process::id()
    );
    eprintln!("[quartz] 本次游戏崩溃将只终止本进程，启动器 UI 不受影响");
    eprintln!(
        "[quartz] 路径重注入完成：game_root={} | runtime_dir={}",
        spec.game_root, spec.runtime_dir
    );
    // 0.5) 显示桥 .so 前置补位（v0.2.54 TOCTOU 保险）：主进程 launch_game 的
    //    ensure_bridge_lib 与本进程 BridgeApi::load 之间存在装载间隙（v0.2.48
    //    实机 252：两候选在本进程 dlopen 时已消失 —— ROM 清理/覆盖安装时序/
    //    存储抖动）。本进程持有同一份内嵌字节，无条件补位一次（内容一致时
    //    零写入），可恢复状态不再交给 252；失败也不断链 —— 后续
    //    bridge_api_with_heal 自愈仍在。
    if let Err(e) = ensure_bridge_lib() {
        eprintln!("[quartz] 显示桥前置补位失败（自愈链兜底）：{e}");
    }
    // 【v0.2.7】不装任何致命信号拦截：SIGABRT/SIGBUS/SIGFPE/SIGILL 全部交还
    // 原生链 → debuggerd tombstone（HyperOS 实测不影响启动器 UI，2026-11-24
    // 19:10 SIGSEGV 验证）。SIGSEGV 本就不插桩（v0.2.6 结论：HotSpot 隐式空
    // 检查/栈守卫/安全点依赖原生处理链）。历史拦截器的 aarch64 ucontext
    // 结构体错位 bug 与取证策略变更详见文件中部【v0.2.7 已移除】注释块。

    // 1) 当前目录 + 环境变量
    let workdir = std::path::PathBuf::from(&spec.workdir);
    let jre_home = std::path::PathBuf::from(&spec.jre_home);
    let cwd = CString::new(spec.workdir.clone()).unwrap();
    libc::chdir(cwd.as_ptr());
    std::env::set_var("JAVA_HOME", &jre_home);
    std::env::set_var("HOME", &workdir);
    let requested_renderer = crate::renderers::active();
    let (active_renderer, compat_note) = crate::renderers::resolve_effective_renderer(
        &requested_renderer,
        &spec.version_id,
        false,
    );
    if let Some(note) = compat_note {
        eprintln!("[quartz] Android 渲染器版本自动适配：{note}");
    }
    // LD_LIBRARY_PATH = 参照实现 Launcher.kt getLibraryPath() 同款顺序（角色映射：
    // lwjglNativesDir→lwjgl natives；RendererPlugin.path→渲染层安装目录；
    // DIR_NATIVE_LIB→runtime_dir；mod 运行时目录无对应物，省略）。amethyst
    // kopper_zink 构建的 Mesa loader 按 {LIBGL_DRIVERS_PATH, LD_LIBRARY_PATH}
    // 逐目录搜 libzink_dri.so（格式 dir/tls/<n>_dri.so → dir/<n>_dri.so →
    // dir/lib<n>_dri.so，第三式为补丁新增）—— 渲染层目录在列即 参照实现 同款
    // 发现路径；/system_ext/lib64 兼顾厂商包装层依赖。
    //
    // 【v0.2.23 机制注记】:game 是 Zygote 派生的 Android 子进程，Rust 壳层
    // 跑在 APK PathClassLoader 的 classloader namespace（clns）里：其搜索
    // 路径 = nativeLibraryDir，在进程创建时就冻结 —— 这里的 set_var 改
    // LD_LIBRARY_PATH 只影响「自己读环境变量再拼绝对路径」的读者（Mesa
    // loader，正合需求），对 clns 的按名解析**无效**。因此无 SONAME 的
    // 按名依赖（libcutils.so，libEGL_mesa/libzink_dri 的 DT_NEEDED）必须
    // 由 APK jniLibs 携带（= 参照实现 的做法：其 APK lib/arm64-v8a 原样带着
    // libcutils.so，finalize_apk.py 注入 lib/arm64-v8a/，sha256 锁定）。
    // v0.2.45：SDL 模式把 LWJGL 3.4.1 natives + SDL3 目录前插 —— 与 3.3.x
    // 同名的 liblwjgl.so 必须命中 3.4.1（org.lwjgl.sdl 绑定在 core），
    // java.library.path 顺序决定 System.loadLibrary("lwjgl") 的解析结果。
    let sdl_natives = if spec.sdl {
        format!(
            "{}:{}:",
            quartz_core::sdl::lwjgl34_natives_dir().display(),
            quartz_core::sdl::sdl3_so().parent().unwrap().display()
        )
    } else {
        String::new()
    };
    let ld = [
        format!("{sdl_natives}{}", crate::lwjgl::natives_dir().display()),
        "/system/lib64".to_string(),
        "/vendor/lib64".to_string(),
        "/vendor/lib64/hw".to_string(),
        "/system_ext/lib64".to_string(),
        crate::renderers::install_dir(&active_renderer)
            .display()
            .to_string(),
        crate::paths::runtime_dir().display().to_string(),
    ]
    .join(":");
    std::env::set_var("LD_LIBRARY_PATH", ld);
    let tmp_dir = crate::paths::runtime_dir().join("tmp");
    let _ = std::fs::create_dir_all(&tmp_dir);
    std::env::set_var("TMPDIR", &tmp_dir);
    // POJAVEXEC_EGL = 绝对路径（v0.2.23 回滚 v0.2.22 的「参照实现 裸名」改动）。
    // 参照实现 GameLauncher.kt:469 的裸名（libEGL_mesa.so）能在它的进程里成立，
    // 是因为 参照实现 把 Mesa 六件库打进自家 APK lib/arm64-v8a —— nativeLibraryDir
    // 天生在 classloader namespace 搜索路径里，按名 dlopen 直接命中。Quartz
    // 的 Mesa 在数据目录（renderers/zink/），clns 搜索路径里没有它，裸名
    // dlopen 必败（v0.2.23 修 jniLibs 只补 libcutils 一件，EGL 库仍走数据
    // 目录绝对路径）。SDL_EGL_LIBRARY = 参照实现 同款绝对路径（eglName 拼库目录）。
    let renderer_is_osm = crate::renderers::is_osm_family(&active_renderer);
    let egl_lib = crate::renderers::spec_for(&active_renderer)
        .map(|s| s.egl_lib)
        .unwrap_or("libEGL.so");
    // v0.2.38：egl_lib == "libEGL.so" = 系统 EGL 特殊值（gl4es/nggl4es 包装器
    // 同款，参照实现 dlsym_EGL 默认分支）—— 不设 POJAVEXEC_EGL，桥接层
    // load_api 空值兜底自然落到系统 libEGL.so；SDL_EGL_LIBRARY 同理不设
    // （渲染层目录下不存在该文件，is_file() 恒 false）。
    let renderer_is_system_egl = egl_lib == "libEGL.so";
    // v0.2.37：OSM/VirGL 渲染层不设 POJAVEXEC_EGL（无 EGL 实现；VirGL 服务端
    // 由桥内部经系统 libEGL.so 初始化，见 quartz-bridge osm_bridge::virgl_init）。
    if !renderer_is_osm && !renderer_is_system_egl {
        std::env::set_var(
            "POJAVEXEC_EGL",
            crate::renderers::install_dir(&active_renderer).join(egl_lib),
        );
    }
    let sdl_egl = crate::renderers::install_dir(&active_renderer).join(egl_lib);
    if sdl_egl.is_file() {
        std::env::set_var("SDL_EGL_LIBRARY", &sdl_egl);
    }
    // v0.2.45：SDL3 hint 环境变量兜底（SDL_GetHint 未设置时读同名环境变量）。
    // SDL 模式下窗口/上下文全部由 SDL 自己创建，必须用渲染层库替代系统
    // libEGL/libGLESv2 —— 否则 SDL_EGL_LoadLibrary dlopen("libEGL.so") 命中
    // 系统 GLES，MC 拿到的 GL 函数表与渲染层脱钩（黑屏/蓝屏）。系统 EGL
    // 特殊值（gl4es 包装器）按名 dlopen（clns 有系统库）。
    // 有效的 SetHintWithPriority（OVERRIDE）在步骤 5.5 dlopen 后落位，
    // 环境变量作双保险。
    if spec.sdl {
        let rdir = crate::renderers::install_dir(&active_renderer);
        let gl = crate::renderers::spec_for(&active_renderer)
            .map(|s| s.gl_lib)
            .unwrap_or("libgl4es_114.so");
        if renderer_is_osm {
            // OSM 离屏渲染无窗口语义，SDL 模式不支持 —— 门控已拦，此处仅日志
            eprintln!("[quartz] SDL3 模式与 OSM 渲染层组合未支持（门控兜底）");
        } else {
            let egl_path = if renderer_is_system_egl {
                "libEGL.so".to_string()
            } else {
                rdir.join(egl_lib).to_string_lossy().into_owned()
            };
            let gl_path = if renderer_is_system_egl {
                "libGLESv2.so".to_string()
            } else {
                rdir.join(gl).to_string_lossy().into_owned()
            };
            std::env::set_var("SDL_VIDEO_EGL_DRIVER", &egl_path);
            std::env::set_var("SDL_VIDEO_GL_DRIVER", &gl_path);
            std::env::set_var("SDL_OPENGL_FORCE_SRGB_FRAMEBUFFER", "0");
            std::env::set_var("SDL_RETURN_KEY_HIDES_IME", "1");
            eprintln!("[quartz] SDL3 hint env：EGL={egl_path} GL={gl_path}（ZL2 实机坑位：SRGB=0 / 回车收 IME）");
        }
    }
    // Zink（Mesa GL4.6→Vulkan）走真桌面 GL 上下文（参照实现 gl_bridge.c 1:1，
    // v0.2.25：桥按 POJAV_RENDERER 19 字符前缀 "opengles3_desktopgl" 分流，
    // 与 参照实现 gl_bridge.c:114 strncmp 逐字符同语义）；其余渲染层维持 GLES 语义。
    if active_renderer == "zink" {
        // v0.2.12：POJAV_RENDERER 对齐 FCL/参照实现 完整同款值（= 参照实现
        // KopperZinkRenderer.getRendererId）。桥接层按前缀分流（v0.2.25 起
        // 参照实现 gl_bridge 同款 19 字符前缀判断，改值不影响）；尾部 _kopper 是
        // Pojav 系 Mesa fork 的窗口层门控 —— kopper 用 Vulkan swapchain
        // 作窗口系统（绕过 DRM），设备发现走进程内 Vulkan loader。
        std::env::set_var("POJAV_RENDERER", "opengles3_desktopgl_zink_kopper");
        // LIBGL_DRIVERS_PATH：参照实现 不设（amethyst loader 的 search_path_vars
        // = {LIBGL_DRIVERS_PATH, LD_LIBRARY_PATH}，首项未设时自然落到
        // LD_LIBRARY_PATH —— 与 参照实现 运行时路径完全一致，v0.2.22 删除本
        // set_var，驱动发现统一走 LD_LIBRARY_PATH）。
    } else {
        // v0.2.37：各渲染层 POJAV_RENDERER = 参照实现 getRendererId() 1:1
        //（NG-GL4ES 走 opengles3 EGL 桥；Panfrost/Freedreno/VirGL 走
        // gallium_* 离屏桥，quartz-bridge 按 gallium 前缀分流）。
        let pojav_renderer = match active_renderer.as_str() {
            // v0.2.38：gl4es/nggl4es 对齐 参照实现 getRendererId（GL4ESRenderer
            // = opengles2，NGGL4ESRenderer = opengles3）。
            "nggl4es" => "opengles3".to_string(),
            "gl4es" => "opengles2".to_string(),
            "panfrost" => "gallium_panfrost".to_string(),
            "freedreno" => "gallium_freedreno".to_string(),
            "virgl" => "gallium_virgl".to_string(),
            other => format!("opengles_{other}"),
        };
        std::env::set_var("POJAV_RENDERER", pojav_renderer);
    }
    for (k, v) in crate::renderers::launch_env(&active_renderer) {
        // v0.2.42：VTEST_SOCKET_NAME 的父目录必须存在，否则 vtest 服务端
        // bind() 直接 ENOENT（「Failed to setup socket.: No such file or
        // directory」→ Mesa virpipe 客户端 lost connection → SIGABRT）。
        // socket 落 runtime_dir/virgl/（内部存储可 bind），这里兜底 mkdir -p。
        if k == "VTEST_SOCKET_NAME" {
            if let Some(parent) = std::path::Path::new(&v).parent() {
                let _ = std::fs::create_dir_all(parent);
                eprintln!(
                    "[quartz] virgl：vtest socket 目录就绪 {}（v={v}）",
                    parent.display()
                );
            }
        }
        std::env::set_var(k, v);
    }

    // 1.4) zink：Vulkan 装载 + VULKAN_PTR 落位（v0.2.22 = 参照实现 egl_bridge.c
    //        load_vulkan() 完全 1:1，用户指令「跟 参照实现 完全一样」）。
    //
    // 参照实现 原文（参照启动器 2.8.2 jni/egl_bridge.c）：
    //   pojavInitOpenGL() kopper 分支：
    //     load_vulkan(); GALLIUM_DRIVER=zink; MESA_ANDROID_NO_KMS_SWRAST=1;
    //   load_vulkan()：
    //     if (zinkPreferSystemDriver == NULL && api >= 28) {
    //         /* ADRENO_POSSIBLE 未定义 → 空块（loadTurnipVulkan 不存在） */
    //     }
    //     void* vulkanPtr = dlopen("libvulkan.so", RTLD_LAZY | RTLD_LOCAL);
    //     set_vulkan_ptr(vulkanPtr);   // 无条件落位，NULL 也照设
    //
    // 实锤链（本会话反汇编 + 源码对照）：driver_helper.c 整段在
    // #ifdef ADRENO_POSSIBLE 内且宏被注释 —— 参照实现 2.8.2 编译产物中
    // namespace 旁路/loadTurnipVulkan/救场链一律不存在。v0.2.18~21 的
    // linker-shim 模块（含 RimDroid 三级救场链）与 VK_ICD_FILENAMES 设置
    // 全部删除；探针编队（厂商 ICD 直连/厂商自动发现/验证制 loader）
    // 与 ZINK_SKIP_PRECHECK fail-fast 维持已删。参照实现 的哲学：把 loader
    // 交给 Mesa，成败由 EGL 初始化实战说话。fork 隔离的 EGL 预检保留为
    // 安全网（真失败 → QUARTZ_RENDERER_EGL_FAIL → 启动失败直接报错），成功路径
    // 与 参照实现 完全一致。
    if active_renderer == "zink" {
        // 参照实现 GameLauncher.kt:189 同款：选了驱动插件（turnip 包 = 我们的
        // 驱动插件等位物）时设 DRIVER_PATH = 插件库目录。参照实现 2.8.2 的
        // native 端不消费该变量（消费点 driver_helper.c 已被 ifdef 关闭）
        // —— 1:1 = 仅设不读。
        if crate::renderers::is_installed(crate::renderers::TURNIP_PACK_ID) {
            std::env::set_var(
                "DRIVER_PATH",
                crate::renderers::install_dir(crate::renderers::TURNIP_PACK_ID),
            );
        }

        // POJAV_ZINK_PREFER_SYSTEM_DRIVER（参照实现 egl_bridge.c:115 读取）：
        // ADRENO_POSSIBLE 未编译时该开关在 参照实现 编译产物里不产生行为差异，
        // 这里读取仅作日志证据。
        let prefer_system = std::env::var_os("POJAV_ZINK_PREFER_SYSTEM_DRIVER").is_some();
        eprintln!(
            "[quartz] zink：load_vulkan（参照实现 1:1）POJAV_ZINK_PREFER_SYSTEM_DRIVER={}",
            if prefer_system { "1" } else { "0" }
        );
        // 系统 loader 通道（参照实现 唯一路径）：默认命名空间 dlopen("libvulkan.so")，
        // VULKAN_PTR 无条件落位 —— 句柄为 NULL 也照设（set_vulkan_ptr(NULL)
        // 同款，Mesa 内部自兜底）。天玑/Mali 的系统 libvulkan 包装层
        //（DT_NEEDED libgpud_sys.so，本体在 /system_ext/lib64）在默认命名
        // 空间天然解析 —— 这正是 参照实现 在该设备跑通 zink 的通路。
        let loader = CString::new("libvulkan.so").unwrap();
        let vh = dlopen(loader.as_ptr(), RTLD_LAZY | RTLD_LOCAL);
        if !vh.is_null() {
            std::env::set_var("VULKAN_PTR", format!("{:x}", vh as usize));
            eprintln!(
                "[quartz] zink：VULKAN_PTR=系统 loader（默认命名空间 dlopen libvulkan.so，参照实现 OSMDroid 通道）"
            );
        } else {
            std::env::set_var("VULKAN_PTR", "0");
            eprintln!(
                "[quartz] zink：libvulkan.so 默认命名空间 dlopen 失败（{}）—— VULKAN_PTR=0 照设（参照实现 set_vulkan_ptr(NULL) 同款，Mesa 内部自兜底）",
                short_dl(&last_dlerror())
            );
        }
        // 诊断探针（仅日志证据，不参与任何胜负 —— 参照实现 无探针，Mesa 成败由
        // EGL 预检实战说话）：隔离子进程枚举设备，devices=N 证据落日志。
        let report = if !vh.is_null() {
            match fork_isolated_probe(4000, move || unsafe {
                sanitize_vk_probe_env();
                match probe_vulkan_devices(vh) {
                    Ok(r) => format!("OK|{r}"),
                    Err(e) => format!("ERR|{e}"),
                }
            }) {
                Ok(p) if p.starts_with("OK|") => {
                    format!("QUARTZ_VK_PROBE:OK:system {}", p.trim_start_matches("OK|"))
                }
                Ok(p) => format!(
                    "QUARTZ_VK_PROBE:FAIL(log-only):system {}",
                    p.trim_start_matches("ERR|")
                ),
                Err(e) => format!("QUARTZ_VK_PROBE:FAIL(log-only):system {e}"),
            }
        } else {
            "QUARTZ_VK_PROBE:FAIL(log-only):system dlopen 失败".to_string()
        };
        let _ = VULKAN_PROBE_REPORT.set(report);
    }

    // 1.5) 渲染层依赖预载（v0.2.22 落盘名 = 参照实现 原名；本预载为 Quartz 侧
    //      诊断加厚 —— 参照实现 等价动作是 Java 侧 dlopen libglxshim + Mesa
    //      loader 按 LD_LIBRARY_PATH 搜 libzink_dri.so）。两遍执行：第一遍
    //      失败的多为依赖未就绪，第二遍补刀；仍失败则记录 dlerror 详情
    //      （设备日志可直读根因）。
    //      v0.2.23：libcutils.so 的按名解析改由 APK jniLibs 携带（见 1)
    //      机制注记）—— 数据目录这份预载只为诊断与 soinfo 占位，真正的
    //      DT_NEEDED 命中走 nativeLibraryDir 的同名文件（无 SONAME，按
    //      clns 搜索路径按文件名解析，参照实现 同款）。
    {
        let rdir = crate::renderers::install_dir(&active_renderer);
        let mut list: Vec<String> = crate::renderers::preload_libs(&active_renderer)
            .iter()
            .map(|s| s.to_string())
            .collect();
        // 兑底：预载清单外，把目录里全部 .so 也扫一遍（pack 更新新增依赖时
        // 不改代码也能命中；顺序无关——第二遍会补齐先后依赖）。
        if let Ok(rd) = std::fs::read_dir(&rdir) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.ends_with(".so") && !list.contains(&name) {
                    list.push(name);
                }
            }
        }
        let mut failed: Vec<String> = Vec::new();
        for pass in 1..=2 {
            let try_list = if pass == 1 {
                list.clone()
            } else {
                failed.clone()
            };
            failed.clear();
            for lib in &try_list {
                let p = rdir.join(lib);
                if !p.exists() {
                    eprintln!("[quartz] 渲染层预载文件缺失：{}（pass{pass}）", p.display());
                    continue;
                }
                let c = CString::new(p.to_string_lossy().into_owned()).unwrap();
                if dlopen(c.as_ptr(), RTLD_NOW | RTLD_GLOBAL).is_null() {
                    let err = unsafe { last_dlerror() };
                    eprintln!("[quartz] 渲染层预载失败：{lib}（pass{pass}）：{err}");
                    failed.push(lib.clone());
                } else {
                    eprintln!("[quartz] 渲染层预载完成：{lib}（pass{pass}）");
                }
            }
            if failed.is_empty() {
                break;
            }
        }
        if !failed.is_empty() {
            eprintln!(
                "[quartz] 渲染层预载最终未就绪：{}（渲染层 EGL 可能初始化失败）",
                failed.join(", ")
            );
        }
    }
    // 1.6) 渲染层 EGL 预检（v0.2.7）：zink/Mesa EGL 初始化失败（实机 0x3001）
    //      在此处立即干净退出（QUARTZ_RENDERER_EGL_FAIL 标记 → 主进程检测后
    //      报错退出），不再带病 CreateJavaVM 撞 LWJGL 空上下文 255。
    //      v0.2.12：Mesa 着色器缓存目录提前到预检前（FCL 同款时序，zink
    //      初始化期即可能写缓存）；driconf 三项随 launch_env 注入。
    if active_renderer == "zink" {
        let mesa_cache = crate::paths::game_root().join(".cache").join("mesa");
        let _ = std::fs::create_dir_all(&mesa_cache);
        std::env::set_var("MESA_GLSL_CACHE_DIR", &mesa_cache);
        // v0.2.15：诊断环境提前到父进程（预检 fork 后只在子进程跑，
        // 但后续真实渲染初始化仍需要这些 env 才能把 Mesa 诊断打进日志）。
        std::env::set_var("MESA_DEBUG", "1");
        std::env::set_var("LIBGL_DEBUG", "verbose");
    }
    if active_renderer == "zink" {
        // v0.2.15：zink 预检 fork 隔离（事故纵深防御）—— 即便 VULKAN_PTR
        // 手持子进程验证过的句柄，Mesa EGL 初始化仍可能走进未知崩溃路径
        // （驱动里没跑过的分支）。崩在子进程，父进程合成同款
        // QUARTZ_RENDERER_EGL_FAIL 直接报错（v0.2.41 起无自动回退）；子进程 stderr 与其
        // mesa-logcat 采集照常落游戏日志（fd 继承）。
        match fork_isolated_probe(8000, || match probe_renderer_egl("zink") {
            Ok(()) => "OK|".to_string(),
            Err(e) => format!("ERR|{e}"),
        }) {
            Ok(p) if p.starts_with("OK|") => {}
            Ok(p) => {
                return Err(p.strip_prefix("ERR|").unwrap_or(&p).to_string());
            }
            Err(e) => {
                return Err(format!(
                    "QUARTZ_RENDERER_EGL_FAIL:renderer=zink:预检子进程异常终止（{e}）—— 已隔离，直接报错"
                ));
            }
        }
    } else if let Err(e) = probe_renderer_egl(&active_renderer) {
        return Err(e);
    }

    // 2) 显示桥注入 ART（grab/剪贴板回调注册；ctx = GameService 实例）
    //    v0.2.45：SDL 模式跳过 —— GLFW 管线（pojavexec 显示桥）不参与。
    if !spec.sdl {
        bridge_init_with(env, ctx)?;
    }

    // 2.5) Surface 重挂载兜底：MSG_SURFACE 可能先于本线程的路径重注入到达
    //      （主线程 handler 那时显示桥尚未就绪/路径回退，挂载失败被静默吞掉）。
    //      QuartzBridge.latestSurface() 保存了最近一条有效 Surface —— 这里在
    //      显示桥就绪后重试一次，再进入稳定窗口等待。
    //      v0.2.45：SDL 模式窗口由 GameSdlActivity 承载，此段不参与。
    if !spec.sdl {
        if let Some(api) = BridgeApi::load() {
            if (api.window_ready)() != 1 {
                match quartz_bridge_latest_surface(env, ctx) {
                    Some(surface) => {
                        let rc = (api.setup_surface)(env, surface);
                        eprintln!("[quartz] Surface 重挂载兜底完成（rc={rc}）");
                    }
                    None => eprintln!("[quartz] 无待挂载 Surface（主进程尚未发送）"),
                }
            }
        }
    }

    // 3) tagged-pointer 兼容层（Android 12+ GC SIGABRT 修复）—— 最先于 JVM dlopen
    let tagfix = crate::paths::runtime_dir().join("libqztagfix.so");
    if tagfix.exists() {
        let c = CString::new(tagfix.to_string_lossy().into_owned()).unwrap();
        if dlopen(c.as_ptr(), RTLD_NOW | RTLD_GLOBAL).is_null() {
            eprintln!("[quartz] tagfix dlopen 失败（继续，Android 12+ 可能崩溃）");
        } else {
            eprintln!("[quartz] tagged-pointer 兼容层已加载");
        }
    }

    // 4) 等 Surface（主进程 MSG_SURFACE 先于/伴随 MSG_INIT 到达；横屏旋转需时间）
    //    v0.2.45：SDL 模式等 GameSdlActivity 的 SDLSurface 标记文件
    //    （surfaceCreated 后 :game ART 侧写入 tmp/sdl-surface-ready）。
    if spec.sdl {
        let flag = crate::paths::runtime_dir()
            .join("tmp")
            .join("sdl-surface-ready");
        // 注意：不能在这里删除 flag —— MainActivity 在 startActivity(GameSdlActivity) 之前
        // 已经清理旧标记；这里再删会误删刚写入的就绪信号，导致稳定 20s 超时。
        let mut waited_ms = 0u32;
        while waited_ms < 20_000 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            waited_ms += 50;
            if flag.exists() {
                break;
            }
            if waited_ms % 4000 == 0 {
                eprintln!("[quartz] 等待 SDL SDLSurface 就绪…（GameSdlActivity/libSDL3 加载中）");
            }
        }
        if !flag.exists() {
            return Err(
                "SDL 窗口创建超时（20s）：GameSdlActivity 未报告 SDLSurface 就绪（libSDL3.so 加载或 SDL.setupJNI 失败，见 logcat SDL tag）".into(),
            );
        }
        eprintln!("[quartz] SDL Surface 就绪（SDLSurface 稳定窗口通过）");
    } else {
        if let Some(api) = BridgeApi::load() {
            // v0.1.9-c 稳定窗口检测：主进程切横屏会销毁重建 Surface（surfaceDestroyed
            // -> surfaceCreated），首条 Surface 常在方向切换完成前送达 —— 实机日志
            // 显示「Surface 就绪」后窗口被释放、MC 的 pojavInit 又等了 8s 全程 NULL，
            // 最终无窗口跑崩。改为：窗口就绪后保持 2.5s 未被释放才算就绪；中途被
            // 释放（方向切换空档）则重新计时等待。
            let step = std::time::Duration::from_millis(50);
            let stable_need = 50; // 2.5s 稳定期（50ms × 50）
            let mut stable: u32 = 0;
            let mut waited: u32 = 0;
            let mut ever_ready = false;
            let mut ready = false;
            while waited < 16_000 / 50 {
                std::thread::sleep(step);
                waited += 1;
                if (api.window_ready)() == 1 {
                    ever_ready = true;
                    stable += 1;
                    if stable >= stable_need {
                        ready = true;
                        break;
                    }
                } else {
                    if ever_ready && stable > 0 {
                        eprintln!(
                        "[quartz] Surface 被主进程释放（方向切换销毁重建），重新等待…（已稳定 {}/2.5s）",
                        stable as f32 * 0.05
                    );
                    }
                    ever_ready = false;
                    stable = 0;
                }
                if waited % 80 == 0 && !ever_ready {
                    eprintln!("[quartz] 等待 Surface 创建…");
                }
            }
            if !ready {
                return Err(
                    "游戏 Surface 创建超时（16s 含 2.5s 稳定期）：显示桥未收到稳定 Surface".into(),
                );
            }
            eprintln!("[quartz] Surface 就绪（稳定窗口检测通过）");
        }
    }

    // 5) JVM 参数装配：-cp 对转 -Djava.class.path + 追加退出捕获 hook jar；
    //    jna.tmpdir / SharedLibraryExtractPath / java.library.path 统一改指
    //    内部可 exec 目录（/storage/emulated/0 挂载 noexec，从那里 dlopen
    //    提取出的 .so 必败 —— JNA/oshi NPE 与 LWJGL 版本错乱的根因）。
    ensure_hook_jar()?;
    let hook_jar = crate::paths::runtime_dir().join("quartz-game-hook.jar");
    let mut options: Vec<String> = Vec::new();
    let mut args_iter = spec.jvm_args.iter().cloned().peekable();
    while let Some(arg) = args_iter.next() {
        if arg == "-cp" {
            if let Some(cp) = args_iter.next() {
                options.push(format!("-Djava.class.path={cp}:{}", hook_jar.display()));
            }
            continue;
        }
        if arg.starts_with("-cp=") {
            options.push(format!(
                "-Djava.class.path={}:{}",
                &arg[4..],
                hook_jar.display()
            ));
            continue;
        }
        if arg.starts_with("-Djna.tmpdir=")
            || arg.starts_with("-Dorg.lwjgl.system.SharedLibraryExtractPath=")
            || arg.starts_with("-Djava.library.path=")
        {
            continue;
        }
        options.push(arg);
    }
    let gl_lib = crate::renderers::spec_for(&active_renderer)
        .map(|s| s.gl_lib)
        .unwrap_or("libgl4es_114.so");
    // v0.2.45：SDL 模式 java.library.path 前插 LWJGL 3.4.1 natives + SDL3 目录
    //（与 LD_LIBRARY_PATH 同序 —— System.loadLibrary("lwjgl") 必须命中 3.4.1）。
    let sdl_jlp_prefix = if spec.sdl {
        format!(
            "{}:{}:",
            quartz_core::sdl::lwjgl34_natives_dir().display(),
            quartz_core::sdl::sdl3_so().parent().unwrap().display()
        )
    } else {
        String::new()
    };
    let jlp = format!(
        "{sdl_jlp_prefix}{}:{}:{}",
        crate::lwjgl::natives_dir().display(),
        crate::renderers::install_dir(&active_renderer).display(),
        spec.natives_dir
    );
    options.push(format!("-Djava.library.path={jlp}"));
    options.push(format!("-Dorg.lwjgl.opengl.libname={gl_lib}"));
    if spec.sdl {
        let sdl3_path = quartz_core::sdl::sdl3_so();
        if sdl3_path.is_file() {
            options.push(format!("-Dorg.lwjgl.sdl.libname={}", sdl3_path.display()));
        }
        // MC 26.4+ SPVC（SPIRV-Cross）显式定位，避免 LWJGL 在 bionic 上回退系统库名失败
        for dir in [
            quartz_core::sdl::lwjgl34_natives_dir(),
            crate::lwjgl::natives_dir(),
            crate::renderers::install_dir(&active_renderer),
        ] {
            if let Some(spvc) = [
                "libspirv-cross-c-shared.so",
                "libspirv-cross-c-shared.so.0",
                "libspirv-cross.so",
            ]
            .iter()
            .map(|n| dir.join(n))
            .find(|p| p.is_file())
            {
                options.push(format!("-Dorg.lwjgl.spvc.libname={}", spvc.display()));
                break;
            }
        }
    }
    options.push(format!("-Djava.io.tmpdir={}", tmp_dir.display()));
    options.push(format!("-Djna.tmpdir={}", tmp_dir.display()));
    // JNA 引导库修复（v9）：jna.jar 自带的 linux-aarch64 libjnidispatch 是
    // glibc 构建，bionic 拒载 → com.sun.jna.Native 类初始化失败 →
    // oshi/text2speech 全线 NoClassDefFoundError。jna.boot.library.path
    // 优先级高于 jar 解包。
    // v0.2.51：按 MC classpath 的 jna 版本选配套构建 —— 包内 jna/<ver>/ 目录
    // 携带 5.13.0–5.19.1 逐版本 bionic libjnidispatch.so（26.x 的 5.17.0 期望
    // JNI 7.0.4，旧包只带 6.1.6 →「Incompatible JNA native library」脏日志 +
    // oshi 硬件信息缺失）。从 java.class.path 解析 jna-<ver>.jar 得出版本。
    let jna_boot = {
        let mut ver: Option<String> = None;
        for o in &options {
            if let Some(cp) = o.strip_prefix("-Djava.class.path=") {
                for entry in cp.split(':') {
                    // .../net/sf/jna/jna/5.17.0/jna-5.17.0.jar —— 按文件名精确
                    // 解析（"/jna-" 前缀会误命中 jna-platform/jna-win32 等）。
                    let file = entry.rsplit('/').next().unwrap_or("");
                    if let Some(parsed) = quartz_core::jvmops::parse_jna_version_from_jar_name(file)
                    {
                        ver = Some(parsed);
                    }
                }
            }
        }
        ver.and_then(|v| crate::lwjgl::jna_dir_for(&v))
            .unwrap_or_else(|| crate::lwjgl::natives_dir())
    };
    options.push(format!("-Djna.boot.library.path={}", jna_boot.display()));
    options.push("-Djna.nounpack=true".into());
    options.push(format!(
        "-Dorg.lwjgl.system.SharedLibraryExtractPath={}",
        tmp_dir.display()
    ));
    // G1 调优兜底：若原生 JVM 自动调优或用户自定义参数尚未指定 GC，再注入默认低停顿配方。
    // v0.2.0-e 修复：G1NewSizePercent 在 OpenJDK17 为 experimental —— 解锁项
    // 必须位于所有实验项之前（缺它则全参数集 rc=-6，退化到最小集回退路径）。
    if !quartz_core::jvm_tuner::has_gc_selector(&options) {
        options.push("-XX:+UnlockExperimentalVMOptions".into());
        options.push("-XX:+UseG1GC".into());
        options.push("-XX:G1NewSizePercent=20".into());
        options.push("-XX:G1ReservePercent=20".into());
        options.push("-XX:MaxGCPauseMillis=50".into());
        options.push("-XX:G1HeapRegionSize=16M".into());
    }
    if !options.iter().any(|o| o == "-XX:-UsePerfData") {
        options.push("-XX:-UsePerfData".into());
    }
    options.push(format!(
        "-XX:ErrorFile={}",
        crate::paths::game_root()
            .join("logs")
            .join("hs_err_%p.log")
            .display()
    ));
    options.push("-Xlog:init=info:stderr".into());
    // JEP 486（JDK 24+）：SecurityManager 彻底移除 —— 任何
    // -Djava.security.manager=allow/default 都会在 VM 初始化
    // （System.initPhase3）直接 java.lang.Error 拒启（26.2 + JRE25 实机
    // SIGABRT 根因，v0.2.47 修复）。Java 17/21 默认 disallow，退出捕获
    // hook 仍需 allow 才能安装，故仅 Java<24 保留本选项。
    if spec.major < 24 {
        options.push("-Djava.security.manager=allow".into());
    }

    // classpath 预检（v0.2.0-e）：逐 jar 存在性/非空 —— 下载管线漏项、
    // client jar 缺失（「主类未找到」头号嫌疑）在 CreateJavaVM 前直报。
    for o in &options {
        if let Some(cp) = o.strip_prefix("-Djava.class.path=") {
            let entries: Vec<&str> = cp.split(':').collect();
            let mut missing: Vec<String> = Vec::new();
            let mut ok = 0usize;
            for (i, entry) in entries.iter().enumerate() {
                match std::fs::metadata(entry) {
                    Ok(m) if m.len() > 0 => ok += 1,
                    Ok(_) => missing.push(format!("[{i}] {entry}（0 字节）")),
                    Err(e) => missing.push(format!("[{i}] {entry}（{e}）")),
                }
            }
            if missing.is_empty() {
                eprintln!("[quartz] classpath 预检：{ok}/{} 项全部就绪", entries.len());
            } else {
                eprintln!(
                    "[quartz] classpath 预检：{}/{} 项就绪，{} 项异常：",
                    ok,
                    entries.len(),
                    missing.len()
                );
                for m in &missing {
                    eprintln!("[quartz] classpath 异常：{m}");
                }
            }
        }
    }

    // 5.5) SDL3 装载 + hint 落位（v0.2.45 MC 26.3 SDL 全量，spec.sdl=true 时）：
    //      libSDL3.so 已由 GameSdlActivity（:game ART 侧）System.load —— 此处
    //      dlopen 同路径命中同一 soinfo（bionic 按路径缓存句柄），SDL 全局状态
    //      一份；LWJGL org.lwjgl.sdl（JVM 侧）直调 C ABI 与 SDL Java 层
    //      （SDL.setupJNI 已注册）互通。随后 SDL_SetHintWithPriority(OVERRIDE)
    //      落位渲染层接管 + ZL2 实机坑位（SDL_Init 前必败 hint 均在此设置）。
    if spec.sdl {
        let sdl3_path = quartz_core::sdl::sdl3_so();
        let c3 = CString::new(sdl3_path.to_string_lossy().into_owned())
            .map_err(|_| "SDL3 路径含 NUL")?;
        let sdl3_handle = dlopen(c3.as_ptr(), RTLD_NOW | RTLD_GLOBAL);
        if sdl3_handle.is_null() {
            let err = unsafe { last_dlerror() };
            return Err(format!(
                "libSDL3.so dlopen 失败：{}（{err}）—— SDL3 运行时损坏，请删除运行时目录重试",
                sdl3_path.display()
            ));
        }
        eprintln!("[quartz] libSDL3.so 已装载（与 GameSdlActivity 同 soinfo）");
        let set_hint: unsafe extern "C" fn(*const c_char, *const c_char, c_int) -> u8 = {
            let cname = CString::new("SDL_SetHintWithPriority").unwrap();
            let p = dlsym(sdl3_handle, cname.as_ptr());
            if p.is_null() {
                return Err("SDL_SetHintWithPriority 符号缺失（libSDL3.so 完整性异常）".into());
            }
            std::mem::transmute(p)
        };
        let set = |name: &str, value: &str| {
            let n = CString::new(name).unwrap();
            let v = CString::new(value).unwrap();
            // SDL_HintPriority: DEFAULT=0 / NORMAL=1 / OVERRIDE=2 —— OVERRIDE
            // 防游戏内部 SetHint(NORMAL) 覆盖渲染层接管（ZL2 sdl_hook 内联语义）
            let rc = unsafe { set_hint(n.as_ptr(), v.as_ptr(), 2) };
            eprintln!("[quartz] SDL hint {name}={value}（rc={rc}）");
        };
        let rdir = crate::renderers::install_dir(&active_renderer);
        let gl = crate::renderers::spec_for(&active_renderer)
            .map(|s| s.gl_lib)
            .unwrap_or("libgl4es_114.so");
        if renderer_is_osm {
            return Err(
                "SDL3 模式不支持 OSM 离屏渲染层（无窗口语义），请切换 MobileGL/MobileGlues/zink"
                    .into(),
            );
        }
        if renderer_is_system_egl {
            set("SDL_VIDEO_EGL_DRIVER", "libEGL.so");
            set("SDL_VIDEO_GL_DRIVER", "libGLESv2.so");
        } else {
            set(
                "SDL_VIDEO_EGL_DRIVER",
                &rdir.join(egl_lib).to_string_lossy(),
            );
            set("SDL_VIDEO_GL_DRIVER", &rdir.join(gl).to_string_lossy());
        }
        set("SDL_OPENGL_FORCE_SRGB_FRAMEBUFFER", "0");
        set("SDL_RETURN_KEY_HIDES_IME", "1");
    }

    // 5.6) libc++_shared.so 先行装载（v0.2.46 退出码 252 第三根治）：
    //      JRE 8/21/25（参照实现内置包谱系）全部 JNI 库 DT_NEEDED
    //      libc++_shared.so（NDK C++ 运行时）。参照实现把它放进 APK jniLibs
    //      → 落位 nativeLibraryDir（classloader 命名空间搜索路径），JRE 库的
    //      依赖解析自动命中；本工程 APK 是纯 Rust/Tauri 链路，历史构建不带
    //      该件，历史 JRE 包也没有 → clns-7 命名空间报
    //      「library "libc++_shared.so" not found」→ libjli/libjava/…/libjvm
    //      全线 dlopen 失败（252）。
    //      三层修复（2026-12-02）：
    //      ① APK：gen/android/app/quartz-jni/ 入库 libc++_shared.so +
    //        sourceSets 并入打包 → soname 装载即命中（兑底旧 JRE 包，免重下）；
    //      ② JRE 包：assets_release.py merge_jre 注入该件（新包自含，绝对
    //        路径装载兑底）；
    //      ③ libjvm 失败分支（下方 d 段）：预载未命中 + 包内无此件 → 自动
    //        清理旧包重下（runtime.rs 安装判定无哈希钉扎，旧包不会自愈）。
    //      bionic 语义：同命名空间内已装载 soinfo 按 soname 满足后续
    //      DT_NEEDED（LD_PRELOAD 同款机制），故先行装载一次即全链生效。
    let mut cxx_preloaded: Option<String> = None;
    let mut cxx_probe_err = String::new();
    {
        let soname = CString::new("libc++_shared.so").unwrap();
        if !dlopen(soname.as_ptr(), RTLD_NOW | RTLD_GLOBAL).is_null() {
            cxx_preloaded = Some("nativeLibraryDir（APK quartz-jni 内置，命名空间 soname）".into());
        } else {
            cxx_probe_err = unsafe { last_dlerror() };
        }
    }
    if cxx_preloaded.is_none() {
        // 包内绝对路径候选（jre8 老布局 lib/<arch>/，JDK9+ lib/）：
        for rel in [
            "lib/libc++_shared.so",
            "lib/server/libc++_shared.so",
            "lib/aarch64/libc++_shared.so",
            "lib/aarch64/server/libc++_shared.so",
        ] {
            let p = jre_home.join(rel);
            if !p.exists() {
                continue;
            }
            let c = CString::new(p.to_string_lossy().into_owned()).unwrap();
            if !dlopen(c.as_ptr(), RTLD_NOW | RTLD_GLOBAL).is_null() {
                cxx_preloaded = Some(p.display().to_string());
                break;
            }
            cxx_probe_err = unsafe { last_dlerror() };
        }
    }
    match &cxx_preloaded {
        Some(where_) => eprintln!(
            "[quartz] libc++_shared.so 预载成功（{where_}）—— JRE 库 DT_NEEDED 命名空间内可解析"
        ),
        None => eprintln!(
            "[quartz] libc++_shared.so 预载未命中（{cxx_probe_err}）—— JRE 库若因 C++ 运行时失败将自动清理重下"
        ),
    }

    // 6) dlopen JRE 依赖（绝对路径，绕开 bionic 启动期缓存的 LD_LIBRARY_PATH）
    //    v0.2.45 退出码 252 根治：实机「libjvm.so dlopen 失败：…/jre25/lib/server/
    //    libjvm.so」无 dlerror 只给路径 —— 失败模式分类诊断：
    //    a) 符号未解析（RTLD_NOW 即时拒绝）：RTLD_LAZY 重试兜底（下方 d 段
    //       之后的 h2 分支）；
    //    b) 包损坏/半截解包（文件过小）：点名 + 自动清理 jre 目录（下次启动
    //       自动重下，JRE 可再生）；
    //    c) ABI 不符（非 aarch64/glibc 构建）：读 ELF 头点名 machine 类型 +
    //       自动清理。所有失败消息带 dlerror 文本。
    //    d) C++ 运行时缺失（libc++_shared.so，8/21/25 包谱系共性，见 5.6）：
    //       预载未命中 + 包内无件 → 点名 + 自动清理重下。
    //    v0.2.47 装载顺序根治（26.2 实机 SIGABRT）：「被依赖者先行」——
    //    bionic 对 dlopen 的 DT_NEEDED 是强制即时解析（RTLD_LAZY 只延迟
    //    PLT 符号，不延迟依赖库），同命名空间内按 soname 命中已装载
    //    soinfo。v0.2.45 曾按「libjvm 引用 libjava/libverify 符号」假设
    //    依赖先行（verify/java/zip 排在 jvm 之前），实机证伪：jre25 的
    //    libjvm.so 零 JRE 侧未解析符号（NOW 模式在仅 libc++_shared 在场时
    //    直接成功），反向排序反而令 libverify/libjava/libzip/libnet/
    //    libnio/libawt/libawt_headless/libfontmanager 全线断链（「library
    //    "libjvm.so" not found: needed by … in namespace clns-7」），
    //    libjava 缺席进一步连累 VM 初始化期的 agent 装载（见下
    //    libinstrument 注）。
    //    libinstrument（java.instrument 代理库，-javaagent=authlib-injector
    //    小皮肤验证硬依赖）：JVM 在 VM 初始化期按 jvmtiAgent.cpp
    //    load_agent_from_relative_path 先试 $JAVA_HOME/lib 全路径 dlopen，
    //    其 DT_NEEDED [libc++_shared,libjava,libjli,libjvm,libz] 缺
    //    libjava → 失败后回落裸名（clns-7 搜索路径仅 nativeLibraryDir）
    //    也失败 → 「Could not find agent library instrument」vm_exit
    //    SIGABRT（26.2 实机日志）。随链预载后两路均命中（全路径=同路径
    //    句柄复用，裸名=soname 命中）；包内已确认 lib/libinstrument.so 与
    //    java.instrument 模块齐备（tar + modules 扫描，runtime-assets 包
    //    无需重打包）。
    let mut jvm_handle: *mut c_void = ptr::null_mut();
    let libs = [
        "lib/jli/libjli.so",
        "lib/libjli.so",
        // 被依赖者先行：jvm → java →（verify/instrument/zip/net/nio/jimage
        // → awt → awt_headless/freetype/fontmanager，逐级满足 DT_NEEDED）
        "lib/server/libjvm.so",
        "lib/libjava.so",
        "lib/libverify.so",
        "lib/libinstrument.so",
        "lib/libzip.so",
        "lib/libnet.so",
        "lib/libnio.so",
        "lib/libjimage.so",
        "lib/libawt.so",
        "lib/libawt_headless.so",
        "lib/libfreetype.so",
        "lib/libfontmanager.so",
    ];
    for rel in libs {
        let p = jre_home.join(rel);
        if !p.exists() {
            continue;
        }
        let c = CString::new(p.to_string_lossy().into_owned()).unwrap();
        let h = dlopen(c.as_ptr(), RTLD_NOW | RTLD_GLOBAL);
        if h.is_null() {
            let err = unsafe { last_dlerror() };
            if rel.ends_with("libjvm.so") {
                // b) 大小自检：正常 libjvm.so 十余 MB，半截解包常见 KB 级
                let size = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
                if size < 1_000_000 {
                    let _ = std::fs::remove_dir_all(&jre_home);
                    return Err(format!(
                        "JRE 解包不完整（libjvm.so 仅 {size} 字节）：{} 已自动清理，重新启动将自动重下（dlerror={err}）",
                        jre_home.display()
                    ));
                }
                // c) ELF 自检：magic/class/machine 点名
                if let Some((class, machine)) = elf_summary(&p) {
                    if class != 2 {
                        let _ = std::fs::remove_dir_all(&jre_home);
                        return Err(format!(
                            "JRE 包与设备不符（libjvm.so 非 64 位 ELF，class={class}）：{} 已自动清理，重新启动将自动重下（dlerror={err}）",
                            jre_home.display()
                        ));
                    }
                    if machine != 0xB7 {
                        let _ = std::fs::remove_dir_all(&jre_home);
                        return Err(format!(
                            "JRE 包与设备 ABI 不符（libjvm.so ELF machine=0x{machine:X}，需 0xB7/aarch64）：{} 已自动清理，重新启动将自动重下（dlerror={err}）",
                            jre_home.display()
                        ));
                    }
                }
                // d) C++ 运行时缺失族（v0.2.46 第三根治）：JRE 8/21/25 全部 JNI
                //    库 DT_NEEDED libc++_shared.so —— 旧包无此件 + 预载（5.6）
                //    未命中 + 包内四候选均无 → 252 死局。runtime.rs 安装判定
                //    只看文件存在（无哈希钉扎），旧包不会自愈：点名 + 自动清理，
                //    下次启动重下已内置该件的 v0.2.46 包（assets_release.py
                //    merge_jre 注入）。
                let cxx_missing = err.contains("libc++_shared")
                    && cxx_preloaded.is_none()
                    && ![
                        "lib/libc++_shared.so",
                        "lib/server/libc++_shared.so",
                        "lib/aarch64/libc++_shared.so",
                        "lib/aarch64/server/libc++_shared.so",
                    ]
                    .iter()
                    .any(|rel| jre_home.join(rel).exists());
                if cxx_missing {
                    let _ = std::fs::remove_dir_all(&jre_home);
                    return Err(format!(
                        "JRE 包过旧（缺 NDK C++ 运行时 libc++_shared.so）：{} 已自动清理，重新启动将自动重下内置该件的新包（dlerror={err}）",
                        jre_home.display()
                    ));
                }
                // a) RTLD_LAZY 重试（未引用符号延迟解析，覆盖「符号未就绪」族）
                let h2 = dlopen(c.as_ptr(), RTLD_LAZY | RTLD_GLOBAL);
                if h2.is_null() {
                    let err2 = unsafe { last_dlerror() };
                    return Err(format!(
                        "libjvm.so dlopen 失败：{}（dlerror={err}；LAZY 重试：{err2}）—— JRE 已重新校验完整性，若反复出现请在 设置→环境 删除 Java 25 重下",
                        p.display()
                    ));
                }
                jvm_handle = h2;
                eprintln!("[quartz] libjvm.so RTLD_LAZY 重试成功（NOW 模式符号未就绪族已覆盖）");
            } else {
                eprintln!("[quartz] {} dlopen 失败（跳过）：{err}", p.display());
            }
        } else {
            if rel.ends_with("libjvm.so") {
                jvm_handle = h;
            } else if rel.ends_with("libinstrument.so") {
                eprintln!(
                    "[quartz] libinstrument.so 预载成功 —— -javaagent（authlib-injector）代理装载命名空间内可解析"
                );
            }
        }
    }
    if jvm_handle.is_null() {
        return Err(format!(
            "libjvm.so 未加载（{}）：JRE pack 缺 lib/server/libjvm.so —— 请在 设置→环境 重新下载 Java 运行时",
            jre_home.display()
        ));
    }
    eprintln!("[quartz] JVM 动态库装载完成");

    // 7) JNI_CreateJavaVM
    let create: unsafe extern "C" fn(
        *mut VmPtr,
        *mut *mut jni_sys::JNIEnv,
        *mut jni_sys::JavaVMInitArgs,
    ) -> jint = {
        let cname = CString::new("JNI_CreateJavaVM").unwrap();
        let p = dlsym(jvm_handle, cname.as_ptr());
        if p.is_null() {
            return Err("JNI_CreateJavaVM 符号缺失".into());
        }
        std::mem::transmute(p)
    };
    let make_args =
        |opts: &[String]| -> Result<(Vec<jni_sys::JavaVMOption>, Vec<CString>), String> {
            let mut vopts: Vec<jni_sys::JavaVMOption> = Vec::new();
            let mut leaked: Vec<CString> = Vec::new();
            for opt in opts {
                let cs = CString::new(opt.clone()).map_err(|_| "JVM 参数含 NUL".to_string())?;
                vopts.push(jni_sys::JavaVMOption {
                    optionString: cs.as_ptr() as *mut c_char,
                    extraInfo: ptr::null_mut(),
                });
                leaked.push(cs); // 保活
            }
            Ok((vopts, leaked))
        };
    let (mut jvm_options, _leaked) = make_args(&options)?;
    let mut init_args = jni_sys::JavaVMInitArgs {
        version: JNI_VERSION_1_8,
        nOptions: jvm_options.len() as jint,
        options: jvm_options.as_mut_ptr(),
        ignoreUnrecognized: 0,
    };
    let mut vm: VmPtr = ptr::null_mut();
    let mut jenv: EnvPtr = ptr::null_mut();
    let rc = create(&mut vm, &mut jenv, &mut init_args);
    if rc != JNI_OK || vm.is_null() || jenv.is_null() {
        // 诊断直达游戏日志（退出时同步排干进控制台）：rc 符号名 + 内存态势，
        // 并用最小参数集自动重试 —— 区分「JVM 起不来」与「某参数不被接受」。
        eprintln!(
            "[quartz] JNI_CreateJavaVM 失败：rc={rc}（{}）；进程内存：{}；参数 {} 项",
            jvm_rc_name(rc),
            memory_profile(),
            options.len()
        );
        let mut minimal: Vec<String> = Vec::new();
        // v0.2.0-e 最小集扩充：除 classpath/library.path/tmpdir 等硬需求外，
        // 保留 JNA/LWJGL/Netty 路径与启动器标识 —— 历史版本最小集过瘦，
        // 回退成功后 JNA 引导库缺失会让 oshi/text2speech 全线炸。
        // Xmx 用 spec 原值（-Xmx 前缀匹配），不再硬编码 512M。
        for o in &options {
            let keep = o.starts_with("-Djava.class.path=")
                || o.starts_with("-Djava.library.path=")
                || o.starts_with("-Djava.io.tmpdir=")
                || o.starts_with("-Djna.tmpdir=")
                || o.starts_with("-Djna.boot.library.path=")
                || o.starts_with("-Djna.nounpack=")
                || o.starts_with("-Dorg.lwjgl.")
                || o.starts_with("-Dio.netty.native.workdir=")
                || o.starts_with("-Dminecraft.launcher.")
                || o.starts_with("-Xmx")
                || o.starts_with("-Djava.security.manager=")
                || o.starts_with("-XX:ErrorFile=");
            if keep {
                minimal.push(o.clone());
            }
        }
        minimal.push("-XX:-UsePerfData".into());
        minimal.push("-XX:+UnlockExperimentalVMOptions".into());
        eprintln!(
            "[quartz] 最小参数集（{} 项）重试 CreateJavaVM…",
            minimal.len()
        );
        let (mut opts2, _leaked2) = make_args(&minimal)?;
        let mut args2 = jni_sys::JavaVMInitArgs {
            version: JNI_VERSION_1_8,
            nOptions: opts2.len() as jint,
            options: opts2.as_mut_ptr(),
            ignoreUnrecognized: 0,
        };
        vm = ptr::null_mut();
        jenv = ptr::null_mut();
        let rc2 = create(&mut vm, &mut jenv, &mut args2);
        if rc2 != JNI_OK || vm.is_null() || jenv.is_null() {
            return Err(format!(
                "JNI_CreateJavaVM 失败：全参数 rc={rc}（{}），最小集 rc={rc2}（{}）；内存：{}",
                jvm_rc_name(rc),
                jvm_rc_name(rc2),
                memory_profile()
            ));
        }
        eprintln!(
            "[quartz] 最小参数集重试成功 —— 全参数集存在该 JVM 构建不接受的项（首次 rc={rc}，{}）",
            jvm_rc_name(rc)
        );
    }
    eprintln!("[quartz] :game 进程内 JVM 创建成功（OpenJDK 17，与 ART 并存）");

    // 【v0.2.7】不重装信号拦截（已整体移除，见文件中部注释块）：HotSpot 写完
    // hs_err 后 abort() 直接落 debuggerd tombstone，取证完整。

    // 7.5) 显式注入 runtime VM：统一桥路径后，壳层先 dlopen 了桥库，libart
    //      的 System.loadLibrary 发现库已载会跳过 JNI_OnLoad —— rt_vm/GLFW
    //      缓存必须由这里补齐（quartz_bridge_notify_rt_vm，幂等）。
    if let Some(api) = BridgeApi::load() {
        let rc = (api.notify_rt_vm)(vm);
        eprintln!("[quartz] runtime VM 注入显示桥（rc={rc}）");
    }

    // 之后所有 JNI（hook 安装 / 主类定位 / main 调用）都必须在**游戏 JVM 侧**
    // 执行（用 CreateJavaVM 返回的 jenv）。v0.1.7 重构曾误用 ART env ——
    // ART 的类加载器找不到 hook jar 与游戏主类（此前设备从未走到此处，
    // CreateJavaVM 先失败了；不修则修好 JVM 后必然报「主类未找到」）。
    let env = jenv;

    // v0.2.48 修复：tbl 必须回到函数作用域 —— 854f7a0 重排第 8 节（JEP 486
    // 分支化）时误将绑定挪进 else 分支，第 9 节（主类定位 / main 调用）的
    // tbl 全部失联（E0425 ×16，Android CI 三连败根因）。恢复 5f024d4 之前
    // 的函数级绑定，第 8/9 两节共用。
    let tbl = &**env;
    // 8) 安装退出捕获 SecurityManager（自研 hook jar）：System.exit/halt 被
    //    否决并转为 ExitSignal，崩溃码沿调用栈返回本函数而非 os::exit。
    //    v0.2.47 JEP 486：JDK 24+ 已移除 SecurityManager（setSecurityManager
    //    抛 UnsupportedOperationException），hook 无法安装 —— 跳过（非致命，
    //    且不传 allow 选项；退出码由 :game 进程退出码 + binder death 路径
    //    上报主进程，功能不回退）。
    if spec.major >= 24 {
        eprintln!(
            "[quartz] JDK {} ≥ 24（JEP 486）：SecurityManager 已移除，退出捕获 hook 跳过（退出码经进程退出路径上报）",
            spec.major
        );
    } else {
        {
            let sm_name = CString::new("com/quartz/game/QuartzExitManager").unwrap();
            let sm_cls = (tbl.FindClass.unwrap())(env, sm_name.as_ptr());
            if sm_cls.is_null() {
                // v0.2.0-e：先打印真实异常堆栈再清除（诊断「找不到」的真实原因）
                (tbl.ExceptionDescribe.unwrap())(env);
                (tbl.ExceptionClear.unwrap())(env);
                eprintln!("[quartz] 退出捕获类未找到（hook jar 未进 classpath？）");
            } else {
                let mid = (tbl.GetStaticMethodID.unwrap())(
                    env,
                    sm_cls,
                    c"install".as_ptr(),
                    c"()V".as_ptr(),
                );
                if mid.is_null() {
                    (tbl.ExceptionClear.unwrap())(env);
                    eprintln!("[quartz] 退出捕获 install 未找到");
                } else {
                    (tbl.CallStaticVoidMethodA.unwrap())(env, sm_cls, mid, ptr::null());
                    if (tbl.ExceptionCheck.unwrap())(env) != 0 {
                        (tbl.ExceptionClear.unwrap())(env);
                        eprintln!(
                            "[quartz] 退出捕获安装失败（Java<24 需 -Djava.security.manager=allow）"
                        );
                    } else {
                        eprintln!("[quartz] 退出捕获已安装（崩溃/退出将回报启动器）");
                    }
                }
            }
            if (tbl.ExceptionCheck.unwrap())(env) != 0 {
                (tbl.ExceptionClear.unwrap())(env);
            }
        }
    }

    // v0.2.0-e 诊断：回读 JVM 侧 java.class.path / java.library.path 实际值 ——
    // 「主类未找到」时区分「属性未生效」与「jar 不可读」两类根因。
    {
        let tbl = &**env;
        let sys_cls = (tbl.FindClass.unwrap())(env, c"java/lang/System".as_ptr());
        if sys_cls.is_null() {
            (tbl.ExceptionClear.unwrap())(env);
            eprintln!("[quartz][diag] java/lang/System 定位失败（异常环境）");
        } else if let Some(mid) = {
            let m = (tbl.GetStaticMethodID.unwrap())(
                env,
                sys_cls,
                c"getProperty".as_ptr(),
                c"(Ljava/lang/String;)Ljava/lang/String;".as_ptr(),
            );
            if m.is_null() {
                (tbl.ExceptionClear.unwrap())(env);
                None
            } else {
                Some(m)
            }
        } {
            for key in ["java.class.path", "java.library.path"] {
                let jkey = (tbl.NewStringUTF.unwrap())(env, key.as_ptr());
                let jargs = [jni_sys::jvalue { l: jkey }];
                let jval =
                    (tbl.CallStaticObjectMethodA.unwrap())(env, sys_cls, mid, jargs.as_ptr());
                if (tbl.ExceptionCheck.unwrap())(env) != 0 {
                    (tbl.ExceptionClear.unwrap())(env);
                    continue;
                }
                if jval.is_null() {
                    eprintln!("[quartz][diag] JVM 属性 {key} = <null>（未生效！）");
                    continue;
                }
                let p = (tbl.GetStringUTFChars.unwrap())(env, jval, ptr::null_mut());
                if p.is_null() {
                    (tbl.ExceptionClear.unwrap())(env);
                    continue;
                }
                let s = CStr::from_ptr(p).to_string_lossy().into_owned();
                (tbl.ReleaseStringUTFChars.unwrap())(env, jval, p);
                let head: String = s.chars().take(240).collect();
                eprintln!("[quartz][diag] JVM 属性 {key}：len={} head={head}", s.len());
            }
        }
        if (tbl.ExceptionCheck.unwrap())(env) != 0 {
            (tbl.ExceptionClear.unwrap())(env);
        }
    }

    // v0.2.4 修复：-D 属性硬回写。实机诊断（2026-11-24 launch 日志）显示
    // CreateJavaVM 后 System.getProperty(java.class.path/java.library.path)
    // 返回 null —— 部分设备 OpenJDK 17 构建（"17-internal"）在 ART 并存场景
    // 丢弃 -D 系统属性（JVM Flags 列表亦无 -D 项），但 AppClassLoader 已在
    // 创建期缓存 classpath（主类能加载），于是只有「运行期才读属性」的库受害：
    // LWJGL 解析 natives（java.library.path / org.lwjgl.librarypath）、
    // JNA 引导库（jna.boot.library.path）、Netty workdir 全部落空 ——
    // 设备日志的「Incompatible Java and native library versions」刷屏即此根因。
    // 对策：调 main 前经 JNI 调 System.setProperty 把全部 -D 属性无条件落位
    // （幂等；已生效时为无害重写）。
    {
        let tbl = &**env;
        let sys_cls = (tbl.FindClass.unwrap())(env, c"java/lang/System".as_ptr());
        if sys_cls.is_null() {
            (tbl.ExceptionClear.unwrap())(env);
        } else {
            let mid = (tbl.GetStaticMethodID.unwrap())(
                env,
                sys_cls,
                c"setProperty".as_ptr(),
                c"(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;".as_ptr(),
            );
            if mid.is_null() {
                (tbl.ExceptionClear.unwrap())(env);
            } else {
                let mut applied = 0usize;
                for o in &options {
                    if !o.starts_with("-D") {
                        continue;
                    }
                    let Some(eq) = o.find('=') else { continue };
                    let key = CString::new(&o[2..eq]).unwrap();
                    let val = CString::new(&o[eq + 1..]).unwrap();
                    let jk = (tbl.NewStringUTF.unwrap())(env, key.as_ptr());
                    let jv = (tbl.NewStringUTF.unwrap())(env, val.as_ptr());
                    if jk.is_null() || jv.is_null() {
                        (tbl.ExceptionClear.unwrap())(env);
                        continue;
                    }
                    let jargs = [jni_sys::jvalue { l: jk }, jni_sys::jvalue { l: jv }];
                    (tbl.CallStaticObjectMethodA.unwrap())(env, sys_cls, mid, jargs.as_ptr());
                    if (tbl.ExceptionCheck.unwrap())(env) != 0 {
                        (tbl.ExceptionClear.unwrap())(env);
                    } else {
                        applied += 1;
                    }
                }
                eprintln!(
                    "[quartz] JVM 属性硬回写完成：{applied} 项 -D 落位（对抗 CreateJavaVM 丢属性）"
                );
            }
            if (tbl.ExceptionCheck.unwrap())(env) != 0 {
                (tbl.ExceptionClear.unwrap())(env);
            }
        }
    }

    // 9) 定位主类并调用 main
    let main_path = format!("{}", spec.main_class.replace('.', "/"));
    let cls_c = CString::new(main_path.clone()).unwrap();
    let cls = (tbl.FindClass.unwrap())(env, cls_c.as_ptr());
    if cls.is_null() {
        // v0.2.0-e：打印真实异常（ClassNotFoundException 详情）再清除 ——
        // 区分「类缺失」与「加载器初始化失败」；上方 [diag] 回读可交叉验证。
        (tbl.ExceptionDescribe.unwrap())(env);
        (tbl.ExceptionClear.unwrap())(env);
        return Err(format!(
            "主类 {} 未找到（classpath 配置错误？）",
            spec.main_class
        ));
    }
    let mid = (tbl.GetStaticMethodID.unwrap())(
        env,
        cls,
        c"main".as_ptr(),
        c"([Ljava/lang/String;)V".as_ptr(),
    );
    if mid.is_null() {
        (tbl.ExceptionClear.unwrap())(env);
        return Err("main 方法未找到".into());
    }
    let str_cls = (tbl.FindClass.unwrap())(env, c"java/lang/String".as_ptr());
    if str_cls.is_null() {
        (tbl.ExceptionClear.unwrap())(env);
        return Err("java/lang/String 未找到".into());
    }
    let arr =
        (tbl.NewObjectArray.unwrap())(env, spec.game_args.len() as i32, str_cls, ptr::null_mut());
    if arr.is_null() {
        (tbl.ExceptionClear.unwrap())(env);
        return Err("参数数组创建失败".into());
    }
    let mut cstrs: Vec<CString> = Vec::new();
    for (i, a) in spec.game_args.iter().enumerate() {
        let cs = CString::new(a.clone()).map_err(|_| "游戏参数含 NUL".to_string())?;
        let js = (tbl.NewStringUTF.unwrap())(env, cs.as_ptr());
        cstrs.push(cs);
        if js.is_null() {
            (tbl.ExceptionClear.unwrap())(env);
            return Err("参数字符串创建失败".into());
        }
        (tbl.SetObjectArrayElement.unwrap())(env, arr, i as i32, js);
    }
    let arg_value = jni_sys::jvalue { l: arr };
    eprintln!(
        "[quartz] 调用 {} main（{} 个游戏参数）",
        spec.main_class,
        spec.game_args.len()
    );
    let call = tbl.CallStaticVoidMethodA.unwrap();
    call(env, cls, mid, &arg_value);
    let threw = (tbl.ExceptionCheck.unwrap())(env) != 0;
    if threw {
        // 异常逃逸主类（MC 崩溃且 ExitSignal 未被吞的路径）：打印后按 255 处理
        (tbl.ExceptionDescribe.unwrap())(env);
        (tbl.ExceptionClear.unwrap())(env);
        eprintln!("[quartz] 主类抛出未捕获异常（详见上方 stderr）");
        return Ok(255);
    }
    eprintln!("[quartz] main 返回（游戏正常退出）");
    Ok(0)
}

// ---------------------------------------------------------------------------
// JNI 入口（Kotlin -> Rust）
// ---------------------------------------------------------------------------

/// :game 进程执行入口 —— GameService.nativeRunGame(specPath)。
/// 返回游戏退出码；错误路径返回 251/252（详情写 stderr -> 日志文件）。
#[no_mangle]
pub unsafe extern "C" fn Java_com_quartz_launcher_GameService_nativeRunGame(
    env: EnvPtr,
    service: jni_sys::jobject,
    spec_path: jni_sys::jstring,
) -> jint {
    let tbl = &**env;
    let p = (tbl.GetStringUTFChars.unwrap())(env, spec_path, ptr::null_mut());
    if p.is_null() {
        return 251;
    }
    let path = CStr::from_ptr(p).to_string_lossy().into_owned();
    (tbl.ReleaseStringUTFChars.unwrap())(env, spec_path, p);
    match run_game_from_spec(env, service, &path) {
        Ok(code) => code as jint,
        Err(e) => {
            eprintln!("[quartz] 游戏启动失败：{e}");
            252
        }
    }
}
