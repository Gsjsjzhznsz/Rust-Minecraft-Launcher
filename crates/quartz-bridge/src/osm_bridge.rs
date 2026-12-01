//! OSMesa 桥 —— Panfrost / Freedreno / VirGL 渲染层的离屏渲染通道。
//!
//! 参照 Pojav/参照实现 系 `ctxbridges/osm_bridge.c`（149 行）与
//! `ctxbridges/virgl_bridge.c`（245 行）逐语义移植到 Rust：
//! - OSM 模式（gallium_panfrost / gallium_freedreno）：游戏 GL 调用进
//!   libOSMesa（Gallium panfrost/freedreno 驱动），渲染写入 ANativeWindow
//!   锁定的图形缓冲区（ANativeWindow_lock → OSMesaMakeCurrent → glFinish →
//!   unlockAndPost），无 EGL 参与。
//! - VirGL 模式（gallium_virpipe）：游戏 GL 经 OSMesa virpipe 驱动通过
//!   vtest socket 回传给 libvirgl_test_server，服务端在自有线程持 EGL
//!   GLES3 上下文渲染并直出同一 ANativeWindow；游戏侧 swap = glFinish +
//!   vtest_swap_buffers。
//!
//! GL 符号对 LWJGL 的可见性与 EGL 系渲染层同机制：壳层启动预载把渲染层
//! 目录全部 .so 以 RTLD_GLOBAL dlopen（game_bridge 预载扫描），LWJGL 经
//! 全局命名空间 dlsym 命中 libOSMesa 导出的 gl* 入口。
//!
//! 与 参照实现 的差异（有意为之）：
//! - OSMesa 库经 LIB_MESA_NAME 绝对路径 dlopen（Quartz 渲染层住数据目录，
//!   非 参照实现 的 nativeLibraryDir；语义等价，dlsym_OSMesa 同源）。
//! - bundle（RenderWindow）复用 egl::RenderWindow 结构，新增 osm_* 字段。
use crate::bridge::egl::{RenderWindow, STATE_ALIVE, STATE_NEW_WINDOW};
use crate::bridge::{log, ANativeWindow, WINDOW_FORMAT_RGBX_8888};
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU8, Ordering};
use std::sync::Mutex;

pub const MODE_EGL: u8 = 0;
pub const MODE_OSM: u8 = 1;
pub const MODE_VIRGL: u8 = 2;

// GL / OSMesa 常量（Mesa osmesa.h + GL 头真值）
const GL_RGBA: u32 = 0x1908;
const GL_UNSIGNED_BYTE: u32 = 0x1401;
const GL_COLOR_BUFFER_BIT: u32 = 0x4000;
const GL_VENDOR: u32 = 0x1F00;
const GL_RENDERER: u32 = 0x1F01;
const GL_RGB: u32 = 0x1907;
const GL_INT: u32 = 0x1404;
const OSMESA_ROW_LENGTH: i32 = 0x10;
const OSMESA_Y_UP: i32 = 0x11;

pub fn mode_for(renderer: &str) -> u8 {
    match renderer {
        "gallium_panfrost" | "gallium_freedreno" => MODE_OSM,
        "gallium_virgl" => MODE_VIRGL,
        _ => MODE_EGL,
    }
}

pub fn current_mode() -> u8 {
    static MODE: AtomicU8 = AtomicU8::new(MODE_EGL);
    static SET: AtomicBool = AtomicBool::new(false);
    if !SET.load(Ordering::Acquire) {
        let r = std::env::var("POJAV_RENDERER").unwrap_or_default();
        MODE.store(mode_for(&r), Ordering::Release);
        SET.store(true, Ordering::Release);
    }
    MODE.load(Ordering::Acquire)
}

// ---------------------------------------------------------------------------
// libOSMesa 函数表（dlsym_OSMesa 语义）
// ---------------------------------------------------------------------------

type OsmesaCreateCtxFn = unsafe extern "C" fn(u32, *mut c_void) -> *mut c_void;
type OsmesaMakeCurrentFn = unsafe extern "C" fn(*mut c_void, *mut c_void, u32, c_int, c_int) -> u8;
type OsmesaPixelStoreFn = unsafe extern "C" fn(c_int, c_int) -> u8;
type OsmesaDestroyCtxFn = unsafe extern "C" fn(*mut c_void);
type GlFinishFn = unsafe extern "C" fn();
type GlClearFn = unsafe extern "C" fn(u32);
type GlClearColorFn = unsafe extern "C" fn(f32, f32, f32, f32);
type GlGetStringFn = unsafe extern "C" fn(u32) -> *const c_char;
type GlReadPixelsFn = unsafe extern "C" fn(c_int, c_int, c_int, c_int, u32, u32, *mut c_void);

pub struct OsmApi {
    pub create_context: OsmesaCreateCtxFn,
    pub make_current: OsmesaMakeCurrentFn,
    pub pixel_store: OsmesaPixelStoreFn,
    pub destroy_context: OsmesaDestroyCtxFn,
    pub gl_finish: GlFinishFn,
    pub gl_clear: GlClearFn,
    pub gl_clear_color: GlClearColorFn,
    pub gl_get_string: GlGetStringFn,
    pub gl_read_pixels: GlReadPixelsFn,
}

unsafe impl Send for OsmApi {}
unsafe impl Sync for OsmApi {}

extern "C" {
    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
}
const RTLD_NOW: c_int = 2;
const RTLD_LOCAL: c_int = 0;

static OSM_API: Mutex<Option<OsmApi>> = Mutex::new(None);

/// dlopen LIB_MESA_NAME（绝对路径）并解析 OSMesa + 核心 GL 入口。
/// 缺任一符号即失败（调用方打印 dlerror 详情）。
pub fn load_api() -> Result<(), String> {
    let mut guard = OSM_API.lock().unwrap();
    if guard.is_some() {
        return Ok(());
    }
    let mesa_name = std::env::var("LIB_MESA_NAME").unwrap_or_default();
    if mesa_name.is_empty() {
        return Err("LIB_MESA_NAME 未设置".into());
    }
    let cpath = CString::new(mesa_name.clone()).map_err(|_| "LIB_MESA_NAME 含 NUL")?;
    let handle = unsafe { dlopen(cpath.as_ptr(), RTLD_NOW | RTLD_LOCAL) };
    if handle.is_null() {
        let detail = unsafe {
            let p = dlerror();
            if p.is_null() {
                "（无 dlerror 详情）".to_string()
            } else {
                CStr::from_ptr(p).to_string_lossy().into_owned()
            }
        };
        return Err(format!("libOSMesa 加载失败：{mesa_name} —— {detail}"));
    }
    macro_rules! sym {
        ($name:literal, $ty:ty) => {{
            let cname = CString::new($name).unwrap();
            let p = unsafe { dlsym(handle, cname.as_ptr()) };
            if p.is_null() {
                return Err(format!("OSMesa 符号缺失：{}", $name));
            }
            unsafe { std::mem::transmute::<*mut c_void, $ty>(p) }
        }};
    }
    let api = OsmApi {
        create_context: sym!("OSMesaCreateContext", OsmesaCreateCtxFn),
        make_current: sym!("OSMesaMakeCurrent", OsmesaMakeCurrentFn),
        pixel_store: sym!("OSMesaPixelStore", OsmesaPixelStoreFn),
        destroy_context: sym!("OSMesaDestroyContext", OsmesaDestroyCtxFn),
        gl_finish: sym!("glFinish", GlFinishFn),
        gl_clear: sym!("glClear", GlClearFn),
        gl_clear_color: sym!("glClearColor", GlClearColorFn),
        gl_get_string: sym!("glGetString", GlGetStringFn),
        gl_read_pixels: sym!("glReadPixels", GlReadPixelsFn),
    };
    *guard = Some(api);
    Ok(())
}

fn api() -> &'static OsmApi {
    let guard = OSM_API.lock().unwrap();
    guard.as_ref().expect("OSMesa API 未加载").clone_ref()
}

impl OsmApi {
    fn clone_ref(&self) -> &'static OsmApi {
        unsafe { &*(self as *const OsmApi) }
    }
}

// ---------------------------------------------------------------------------
// ANativeWindow_Buffer 与锁帧（libandroid）
// ---------------------------------------------------------------------------

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ANativeWindow_Buffer {
    pub width: i32,
    pub height: i32,
    /// 像素单位的行距（非字节）。
    pub stride: i32,
    pub bits: *mut c_void,
}

unsafe impl Send for ANativeWindow_Buffer {}

extern "C" {
    fn ANativeWindow_lock(
        window: *mut ANativeWindow,
        out: *mut ANativeWindow_Buffer,
        in_out: *mut c_void,
    ) -> c_int;
    fn ANativeWindow_unlockAndPost(window: *mut ANativeWindow) -> c_int;
    fn ANativeWindow_acquire(window: *mut ANativeWindow);
    fn ANativeWindow_release(window: *mut ANativeWindow);
    fn ANativeWindow_setBuffersGeometry(
        window: *mut ANativeWindow,
        width: c_int,
        height: c_int,
        format: c_int,
    ) -> c_int;
}

// ---------------------------------------------------------------------------
// OSM 渲染窗口扩展状态（挂在 RenderWindow 上）
// ---------------------------------------------------------------------------

/// 极小兜底缓冲：无 Surface 时游戏照常渲染 1x1。
static mut NO_RENDER_BUFFER: [u8; 4] = [0; 4];

fn no_render_buffer() -> ANativeWindow_Buffer {
    ANativeWindow_Buffer {
        width: 1,
        height: 1,
        stride: 0,
        bits: unsafe { NO_RENDER_BUFFER.as_mut_ptr().cast() },
    }
}

pub fn osm_buffer(bundle: &RenderWindow) -> ANativeWindow_Buffer {
    bundle.osm_buffer.get()
}

fn set_no_render_buffer(bundle: &RenderWindow) {
    bundle.osm_buffer.set(no_render_buffer());
    bundle.osm_disable.set(true);
}

/// osm_swap_surfaces 1:1：换绑新 Surface 或回退无渲染缓冲。
unsafe fn osm_swap_surfaces(bundle: &RenderWindow) {
    let native = bundle.native_surface.get();
    let new_native = bundle.new_native_surface.get();
    if !native.is_null() && new_native != native {
        if !bundle.osm_disable.get() {
            ANativeWindow_unlockAndPost(native);
        }
        ANativeWindow_release(native);
    }
    if !new_native.is_null() {
        bundle.new_native_surface.set(ptr::null_mut());
        bundle.native_surface.set(new_native);
        ANativeWindow_acquire(new_native);
        ANativeWindow_setBuffersGeometry(new_native, 0, 0, WINDOW_FORMAT_RGBX_8888);
        bundle.osm_disable.set(false);
        return;
    }
    bundle.native_surface.set(ptr::null_mut());
    set_no_render_buffer(bundle);
}

/// osm_apply_current_ll 1:1：把当前上下文绑到 bundle 缓冲。
unsafe fn osm_apply_current(bundle: &RenderWindow) {
    let api = api();
    let buffer = bundle.osm_buffer.get();
    (api.make_current)(
        bundle.context.get(),
        buffer.bits,
        GL_UNSIGNED_BYTE,
        buffer.width,
        buffer.height,
    );
    if buffer.stride != bundle.osm_last_stride.get() {
        (api.pixel_store)(OSMESA_ROW_LENGTH, buffer.stride);
        bundle.osm_last_stride.set(buffer.stride);
    }
}

/// osm_make_current 1:1。返回 false = 上下文创建失败侧（调用方记日志）。
pub unsafe fn osm_make_current(bundle: &RenderWindow, is_main: bool) {
    let api = api();
    if bundle.native_surface.get().is_null() {
        osm_swap_surfaces(bundle);
        if is_main {
            bundle.state.set(STATE_ALIVE);
        }
    }
    osm_apply_current(bundle);
    (api.pixel_store)(OSMESA_Y_UP, 0);
}

/// osm_swap_buffers 1:1（Panfrost/Freedreno 每帧呈现）。
pub unsafe fn osm_swap_buffers(bundle: &RenderWindow) {
    let api = api();
    if bundle.state.get() == STATE_NEW_WINDOW {
        osm_swap_surfaces(bundle);
        bundle.state.set(STATE_ALIVE);
    }
    let native = bundle.native_surface.get();
    if !native.is_null() && !bundle.osm_disable.get() {
        let mut buffer = ANativeWindow_Buffer {
            width: 0,
            height: 0,
            stride: 0,
            bits: ptr::null_mut(),
        };
        if ANativeWindow_lock(native, &mut buffer, ptr::null_mut()) == 0 {
            bundle.osm_buffer.set(buffer);
        } else {
            // 锁帧失败：surface 已死，走 release_window 等价链
            bundle.new_native_surface.set(ptr::null_mut());
            osm_swap_surfaces(bundle);
            if bundle.native_surface.get().is_null() {
                bundle.state.set(STATE_ALIVE);
            }
            return;
        }
    }
    osm_apply_current(bundle);
    (api.gl_finish)();
    let native = bundle.native_surface.get();
    if !native.is_null() && !bundle.osm_disable.get() {
        if ANativeWindow_unlockAndPost(native) != 0 {
            bundle.new_native_surface.set(ptr::null_mut());
            osm_swap_surfaces(bundle);
            if bundle.native_surface.get().is_null() {
                bundle.state.set(STATE_ALIVE);
            }
        }
    }
}

/// OSMesaCreateContext（GL_RGBA，可共享）。
pub fn osm_create_context(share: *mut c_void) -> *mut c_void {
    let api = api();
    unsafe { (api.create_context)(GL_RGBA, share) }
}

/// osm_make_current(NULL) 1:1：OSMesa 无真正解绑，按 参照实现 语义传空参。
pub fn osm_make_current_null() {
    if load_api().is_err() {
        return;
    }
    let api = api();
    unsafe { (api.make_current)(ptr::null_mut(), ptr::null_mut(), 0, 0, 0) };
}

/// OSMesaDestroyContext。
pub fn osm_destroy_context(ctx: *mut c_void) {
    if ctx.is_null() {
        return;
    }
    if load_api().is_err() {
        return;
    }
    let api = api();
    unsafe { (api.destroy_context)(ctx) }
}

// ---------------------------------------------------------------------------
// VirGL（vtest 服务端直出）
// ---------------------------------------------------------------------------

type EglMakeCurrentSimpleFn =
    unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void, *mut c_void) -> u32;
type EglSwapIntervalSimpleFn = unsafe extern "system" fn(*mut c_void, c_int) -> u32;
type VtestMainFn = unsafe extern "C" fn(c_int, *const *const c_char) -> c_int;
type VtestSwapFn = unsafe extern "C" fn();

struct VirglState {
    /// vtest 服务端专用（display, surface, context）
    display: usize,
    surface: usize,
    context: usize,
    swap_interval: EglSwapIntervalSimpleFn,
}
static VIRGL: Mutex<Option<VirglState>> = Mutex::new(None);
static VTEST_SWAP: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());
static VIRGL_FIRST_SWAP: AtomicBool = AtomicBool::new(false);

/// VirGL 模式初始化：OSMesa 符号 + EGL（系统 libEGL）+ vtest 服务线程。
/// 语义 = 参照实现 virgl_bridge.c virglInit 1:1（RGBA8888/DEPTH24/ES2 config、
/// client version 3 上下文、vtest_main 线程 + 100ms 静置）。
pub fn virgl_init(window: *mut ANativeWindow) -> Result<(), String> {
    load_api()?;
    let api = crate::bridge::egl::load_api().ok_or("系统 libEGL 加载失败（VirGL 服务端需要）")?;
    let (display, surface, ctx) = unsafe {
        let display = (api.get_display.unwrap())(crate::bridge::egl::EGL_DEFAULT_DISPLAY);
        if display == crate::bridge::egl::EGL_NO_DISPLAY {
            return Err("VirGL: eglGetDisplay 失败".into());
        }
        if (api.initialize.unwrap())(display, ptr::null_mut(), ptr::null_mut())
            != crate::bridge::egl::EGL_TRUE
        {
            return Err("VirGL: eglInitialize 失败".into());
        }
        let attribs = [
            crate::bridge::egl::EGL_RED_SIZE,
            8,
            crate::bridge::egl::EGL_GREEN_SIZE,
            8,
            crate::bridge::egl::EGL_BLUE_SIZE,
            8,
            crate::bridge::egl::EGL_ALPHA_SIZE,
            8,
            crate::bridge::egl::EGL_DEPTH_SIZE,
            24,
            crate::bridge::egl::EGL_RENDERABLE_TYPE,
            crate::bridge::egl::EGL_OPENGL_ES2_BIT,
            crate::bridge::egl::EGL_NONE,
        ];
        let mut config = ptr::null_mut();
        let mut num: i32 = 0;
        if (api.choose_config.unwrap())(display, attribs.as_ptr(), &mut config, 1, &mut num)
            != crate::bridge::egl::EGL_TRUE
            || num < 1
            || config.is_null()
        {
            return Err("VirGL: eglChooseConfig 失败".into());
        }
        let mut vid: i32 = 0;
        (api.get_config_attrib.unwrap())(
            display,
            config,
            crate::bridge::egl::EGL_NATIVE_VISUAL_ID,
            &mut vid,
        );
        ANativeWindow_setBuffersGeometry(window, 0, 0, vid);
        (api.bind_api.unwrap())(crate::bridge::egl::EGL_OPENGL_ES_API);
        let surface = (api.create_window_surface.unwrap())(
            display,
            config,
            window as *mut c_void,
            ptr::null(),
        );
        if surface == crate::bridge::egl::EGL_NO_SURFACE {
            return Err("VirGL: eglCreateWindowSurface 失败".into());
        }
        let ctx_attribs = [
            crate::bridge::egl::EGL_CONTEXT_CLIENT_VERSION,
            3,
            crate::bridge::egl::EGL_NONE,
        ];
        let ctx =
            (api.create_context.unwrap())(display, config, ptr::null_mut(), ctx_attribs.as_ptr());
        if ctx == crate::bridge::egl::EGL_NO_CONTEXT {
            return Err("VirGL: eglCreateContext 失败".into());
        }
        (display, surface, ctx)
    };

    // dlopen libvirgl_test_server.so（与 libOSMesa 同目录；LIB_MESA_NAME 给了路径）
    let mesa_path = std::env::var("LIB_MESA_NAME").unwrap_or_default();
    let server_path = std::path::Path::new(&mesa_path)
        .parent()
        .map(|d| d.join("libvirgl_test_server.so"))
        .ok_or("LIB_MESA_NAME 无父目录")?;
    let cserver = CString::new(server_path.to_string_lossy().into_owned()).unwrap();
    let handle = unsafe { dlopen(cserver.as_ptr(), RTLD_NOW | RTLD_LOCAL) };
    if handle.is_null() {
        let detail = unsafe {
            let p = dlerror();
            if p.is_null() {
                "（无 dlerror 详情）".to_string()
            } else {
                CStr::from_ptr(p).to_string_lossy().into_owned()
            }
        };
        return Err(format!("libvirgl_test_server 加载失败 —— {detail}"));
    }
    macro_rules! vsym {
        ($name:literal, $ty:ty) => {{
            let cname = CString::new($name).unwrap();
            let p = unsafe { dlsym(handle, cname.as_ptr()) };
            if p.is_null() {
                return Err(format!("virgl 符号缺失：{}", $name));
            }
            unsafe { std::mem::transmute::<*mut c_void, $ty>(p) }
        }};
    }
    let vtest_main: VtestMainFn = vsym!("vtest_main", VtestMainFn);
    let vtest_swap: VtestSwapFn = vsym!("vtest_swap_buffers", VtestSwapFn);
    VTEST_SWAP.store(vtest_swap as *mut c_void, Ordering::Release);

    let display_us = display as usize;
    let surface_us = surface as usize;
    let ctx_us = ctx as usize;
    *VIRGL.lock().unwrap() = Some(VirglState {
        display: display_us,
        surface: surface_us,
        context: ctx_us,
        swap_interval: unsafe {
            std::mem::transmute::<*mut c_void, EglSwapIntervalSimpleFn>(
                api.swap_interval.unwrap() as *mut c_void
            )
        },
    });

    // v0.2.42：socket 父目录兜底（launch_env 已建过，这里再兜一层）+ 服务端
    // 就绪校验 —— v0.2.41 实机「Failed to setup socket.: No such file or
    // directory」时 init 仍返回 Ok，游戏侧 virpipe 连接即丢 → SIGABRT（无回退
    // 直接报错策略下必须把失败拦在这里，转成明确的启动错误）。
    let sock_path = std::env::var("VTEST_SOCKET_NAME").unwrap_or_default();
    if !sock_path.is_empty() {
        if let Some(parent) = std::path::Path::new(&sock_path).parent() {
            let _ = std::fs::create_dir_all(parent);
        }
    }

    // vtest 服务线程：先 eglMakeCurrent（持有 ES3 上下文）再进服务主循环
    //（永不返回；进程退出时随进程回收 —— 与 参照实现 同语义）。
    std::thread::spawn(move || unsafe {
        let api = crate::bridge::egl::load_api();
        if let Some(api) = api {
            let ok = (api.make_current.unwrap())(
                display_us as *mut c_void,
                surface_us as *mut c_void,
                surface_us as *mut c_void,
                ctx_us as *mut c_void,
            );
            log(&format!("VirGL: 服务线程 eglMakeCurrent rc={ok}"));
        }
        let prog = CString::new("vtest").unwrap();
        let arg1 = CString::new("--no-loop-or-fork").unwrap();
        let arg2 = CString::new("--use-gles").unwrap();
        let argv: [*const c_char; 5] = [
            prog.as_ptr(),
            arg1.as_ptr(),
            arg2.as_ptr(),
            ptr::null(),
            ptr::null(),
        ];
        log("VirGL: 进入 vtest 服务主循环");
        vtest_main(3, argv.as_ptr());
    });
    // v0.2.42：轮询 socket 文件就绪（最多 2s）；未就绪 = 服务端创建失败
    //（目录不存在/libvirgl_test_server 内部错误），返回明确错误而不是让游戏
    // 随后 native 崩溃。
    let mut ready = false;
    for _ in 0..40 {
        let ok = if sock_path.is_empty() {
            // 无 VTEST_SOCKET_NAME（异常路径）：默认 socket 在 /tmp —— 无法
            // 在 Android 验证，保留 100ms 静置语义。
            false
        } else {
            std::path::Path::new(&sock_path).exists()
        };
        if ok {
            ready = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    if !ready {
        if sock_path.is_empty() {
            // 与 v0.2.41 之前一致：无 socket 路径环境时退回 100ms 静置放行
            std::thread::sleep(std::time::Duration::from_millis(100));
            log("VirGL: VTEST_SOCKET_NAME 未设置（放行，由服务端默认路径决定）");
        } else {
            return Err(format!(
                "VirGL vtest 服务启动失败：socket {sock_path} 未创建（{sock_dir_hint}）",
                sock_dir_hint = "服务端 bind 失败，通常是父目录不可写"
            ));
        }
    } else {
        log("VirGL: vtest socket 就绪");
    }
    Ok(())
}

/// virglMakeCurrent 1:1：OSMesa 绑 CPU 兜底缓冲（真呈现走 vtest 服务端）。
pub unsafe fn virgl_make_current(bundle: &RenderWindow, width: i32, height: i32) {
    let api = api();
    static FB: Mutex<Option<(i32, i32, Vec<u8>)>> = Mutex::new(None);
    let mut fb_guard = FB.lock().unwrap();
    let need_new = match fb_guard.as_ref() {
        Some((w, h, _)) => *w != width || *h != height,
        None => true,
    };
    if need_new && width > 0 && height > 0 {
        *fb_guard = Some((
            width,
            height,
            vec![0u8; (width as usize) * (height as usize) * 4],
        ));
    }
    let Some((_, _, buf)) = fb_guard.as_mut() else {
        return;
    };
    let ctx = bundle.context.get();
    (api.make_current)(
        ctx,
        buf.as_mut_ptr().cast(),
        GL_UNSIGNED_BYTE,
        width,
        height,
    );
    (api.gl_clear)(GL_COLOR_BUFFER_BIT);
    (api.gl_clear_color)(0.4, 0.4, 0.4, 1.0);
    let mut px: [i32; 4] = [0; 4];
    (api.gl_read_pixels)(0, 0, 1, 1, GL_RGB, GL_INT, px.as_mut_ptr().cast());
    if !VIRGL_FIRST_SWAP.swap(true, Ordering::AcqRel) {
        let vendor = (api.gl_get_string)(GL_VENDOR);
        let renderer = (api.gl_get_string)(GL_RENDERER);
        let vs = if vendor.is_null() {
            "?".to_string()
        } else {
            CStr::from_ptr(vendor).to_string_lossy().into_owned()
        };
        let rs = if renderer.is_null() {
            "?".to_string()
        } else {
            CStr::from_ptr(renderer).to_string_lossy().into_owned()
        };
        log(&format!("VirGL: vendor={vs} renderer={rs}"));
        virgl_swap_buffers();
    }
}

/// virglSwapBuffers 1:1：glFinish（OSMesa virpipe 冲刷命令）+ vtest 呈现。
pub unsafe fn virgl_swap_buffers() {
    let api = api();
    (api.gl_finish)();
    let swap = VTEST_SWAP.load(Ordering::Acquire);
    if !swap.is_null() {
        let f: VtestSwapFn = std::mem::transmute::<*mut c_void, VtestSwapFn>(swap);
        f();
    } else {
        log("VirGL: vtest_swap_buffers 未就绪（服务线程未完成初始化）");
    }
}

/// VirGL 帧率：服务端 EGL surface 的 swapInterval。
pub fn virgl_swap_interval(interval: c_int) {
    let guard = VIRGL.lock().unwrap();
    if let Some(st) = guard.as_ref() {
        unsafe { (st.swap_interval)(st.display as *mut c_void, interval) };
    }
}

/// VirGL 优雅收尾（进程退出前尽力而为；vtest 线程不 join —— 参照实现 同语义）。
pub fn virgl_terminate() {
    let mut guard = VIRGL.lock().unwrap();
    if let Some(st) = guard.take() {
        if let Some(api) = crate::bridge::egl::load_api() {
            unsafe {
                (api.make_current.unwrap())(
                    st.display as *mut c_void,
                    crate::bridge::egl::EGL_NO_SURFACE,
                    crate::bridge::egl::EGL_NO_SURFACE,
                    crate::bridge::egl::EGL_NO_CONTEXT,
                );
                (api.destroy_surface.unwrap())(
                    st.display as *mut c_void,
                    st.surface as *mut c_void,
                );
                (api.destroy_context.unwrap())(
                    st.display as *mut c_void,
                    st.context as *mut c_void,
                );
                (api.terminate.unwrap())(st.display as *mut c_void);
            }
        }
    }
}
