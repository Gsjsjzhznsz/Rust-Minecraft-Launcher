//! Sunrise 26.3 引擎进程内宿主（docs/SUNRISE.md 阶段二）：无窗口、无 winit
//! 循环、外部 `SurfaceTarget`。引擎的完整启动链（prepare → mod host →
//! entry::start → run_with）在本 crate 的引擎线程上原样执行，`--headless` 走
//! 同步路径后由上游 `crate::embed` 钩子把 `ClientGame` 停靠给本宿主；输入经
//! 冻结 C ABI 进入队列，在引擎线程逐帧注入（`embed_*` → `InputOrigin::Agent`
//! 合成 winit 事件）。渲染由引擎自建 renderer，present 到宿主递入的
//! CAMetalLayer（iOS）/ ANativeWindow（Android）。
//!
//! 许可注记：引擎代码为 PolyForm Shield + Sunrise Additional Terms 的上游
//! submodule（third_party/sunrise，补丁保持公开）；本 crate 是宿主胶水。
#![allow(unsafe_code)]

pub mod logger;

use std::collections::{HashSet, VecDeque};
use std::ffi::{c_char, c_int, CStr, OsString};
use std::os::raw::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

#[cfg(target_os = "android")]
use raw_window_handle::{
    AndroidDisplayHandle, AndroidNdkWindowHandle, RawDisplayHandle, RawWindowHandle,
};
#[cfg(target_os = "android")]
use std::ptr::NonNull;
#[cfg(any(target_vendor = "apple", target_os = "android"))]
use wgpu::SurfaceTargetUnsafe;
use winit::event::MouseButton;

// ---------------------------------------------------------------------------
// 状态与队列
// ---------------------------------------------------------------------------

/// 触摸相位（与 QuartzRustMcUi.m 的 phase 口径一致）。
const PHASE_BEGAN: c_int = 0;
const PHASE_MOVED: c_int = 1;
const PHASE_ENDED: c_int = 2;
const PHASE_CANCELLED: c_int = 3;
const PHASE_HOVER: c_int = 4;

/// 宿主递入的原始目标类型：0 = iOS CAMetalLayer 指针；1 = Android ANativeWindow 指针。
#[cfg(target_vendor = "apple")]
const SURFACE_METAL_LAYER: c_int = 0;
#[cfg(target_os = "android")]
const SURFACE_ANDROID_WINDOW: c_int = 1;

#[derive(Debug, Clone)]
enum InputEvent {
    Pointer {
        x: f32,
        y: f32,
        phase: c_int,
        id: u64,
    },
    Scroll {
        x: f32,
        y: f32,
        steps: f32,
    },
    Key {
        name: String,
        pressed: bool,
    },
    Turn {
        dyaw: f32,
        dpitch: f32,
    },
    /// 虚拟鼠标键（GLFW 口径 0=左 1=右 2=中）：Java 版控件第二指=右键、
    /// 中键=选取方块（GameIpc.mouse 直转）。与 Pointer 的左键通道并存。
    MouseButton {
        button: c_int,
        pressed: bool,
    },
    Resize {
        w: u32,
        h: u32,
    },
    Focus(bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Starting,
    Running,
    Exited,
    Failed,
    Orphaned,
}

impl Phase {
    fn as_str(self) -> &'static str {
        match self {
            Phase::Starting => "starting",
            Phase::Running => "running",
            Phase::Exited => "exited",
            Phase::Failed => "failed",
            Phase::Orphaned => "orphaned",
        }
    }
}

struct EngineState {
    phase: Phase,
    error: Option<String>,
    started_at: Option<Instant>,
}

static STATE: OnceLock<Mutex<EngineState>> = OnceLock::new();
static INPUTS: OnceLock<Mutex<VecDeque<InputEvent>>> = OnceLock::new();
static ENGINE_THREAD: OnceLock<Mutex<Option<std::thread::JoinHandle<()>>>> = OnceLock::new();
static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);
static GRABBED: AtomicBool = AtomicBool::new(false);

const INPUT_CAP: usize = 256;

fn state() -> &'static Mutex<EngineState> {
    STATE.get_or_init(|| {
        Mutex::new(EngineState {
            phase: Phase::Exited,
            error: None,
            started_at: None,
        })
    })
}

fn inputs() -> &'static Mutex<VecDeque<InputEvent>> {
    INPUTS.get_or_init(|| Mutex::new(VecDeque::with_capacity(INPUT_CAP)))
}

fn engine_thread() -> &'static Mutex<Option<std::thread::JoinHandle<()>>> {
    ENGINE_THREAD.get_or_init(|| Mutex::new(None))
}

fn push_input(event: InputEvent) {
    let mut queue = inputs().lock().unwrap_or_else(|e| e.into_inner());
    if queue.len() >= INPUT_CAP {
        queue.pop_front();
    }
    queue.push_back(event);
}

fn set_phase(phase: Phase, error: Option<String>) {
    let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
    if st.phase == Phase::Orphaned {
        return;
    }
    st.phase = phase;
    if error.is_some() || phase == Phase::Starting {
        st.error = error;
    }
    if phase == Phase::Running {
        st.started_at = Some(Instant::now());
    }
}

fn write_err(out_err: *mut c_char, out_err_len: c_int, message: &str) {
    if out_err.is_null() || out_err_len <= 0 {
        return;
    }
    let bytes = message.as_bytes();
    let take = bytes.len().min(out_err_len as usize - 1);
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr() as *const c_char, out_err, take);
        *out_err.add(take) = 0;
    }
}

// ---------------------------------------------------------------------------
// 引擎线程
// ---------------------------------------------------------------------------

/// 裸目标指针的 Send/Sync 包装：宿主保证 layer/window 在引擎线程使用期间
/// 存活（iOS 侧 stop 先于视图拆除，QuartzRustMcUi 同款约束）。
struct RawTarget(*mut c_void);
unsafe impl Send for RawTarget {}
unsafe impl Sync for RawTarget {}

/// 宿主 surface 的挂号描述：上游渲染栈全程 forbid(unsafe)，`SurfaceTargetUnsafe`
/// 的构造留在宿主侧。设备搜索与 surface 重建（失而复得）都会调用 make。
fn make_external_surface(
    target: RawTarget,
    kind: c_int,
    width: u32,
    height: u32,
) -> horizon_game::embed::ExternalSurface {
    horizon_game::embed::ExternalSurface {
        make: std::sync::Arc::new(move |instance: &wgpu::Instance| {
            let _ = instance;
            // 防闭包字段级拆分捕获：保持 RawTarget 整体（其 unsafe Send/Sync
            // 才能承载线程保证）。
            let _ = &target;
            let ptr = target.0;
            if ptr.is_null() {
                return Err("宿主的渲染目标指针为空".into());
            }
            // `SurfaceTargetUnsafe::CoreAnimationLayer` 在 wgpu 的 `metal` cfg
            // （target_vendor = "apple"）下才存在；Android 走 rwh 的 NDK 口径。
            #[cfg(target_vendor = "apple")]
            if kind == SURFACE_METAL_LAYER {
                let target = SurfaceTargetUnsafe::CoreAnimationLayer(ptr);
                return unsafe { instance.create_surface_unsafe(target) }
                    .map_err(|e| e.to_string());
            }
            #[cfg(target_os = "android")]
            if kind == SURFACE_ANDROID_WINDOW {
                let target = SurfaceTargetUnsafe::RawHandle {
                    raw_display_handle: Some(
                        RawDisplayHandle::Android(AndroidDisplayHandle::new()),
                    ),
                    raw_window_handle: RawWindowHandle::AndroidNdk(AndroidNdkWindowHandle::new(
                        NonNull::new(ptr).expect("checked null above"),
                    )),
                };
                return unsafe { instance.create_surface_unsafe(target) }
                    .map_err(|e| e.to_string());
            }
            let _ = kind;
            Err(format!(
                "渲染目标类型 {kind} 与本平台不符（iOS=0 CAMetalLayer / Android=1 ANativeWindow）"
            ))
        }),
        size: [width.max(1), height.max(1)],
    }
}

/// 触摸队列 → 合成输入。主指针（首个落下的手指）驱动鼠标指针与左键；
/// 第二根手指的纵向拖动合成为滚轮（每 48 物理像素一行）。
struct PointerRouter {
    primary: Option<u64>,
    down: HashSet<u64>,
    second_last_y: Option<f32>,
}

impl PointerRouter {
    fn new() -> Self {
        Self {
            primary: None,
            down: HashSet::new(),
            second_last_y: None,
        }
    }

    fn feed(
        &mut self,
        game: &mut horizon_game::embed::EmbeddedGame,
        x: f32,
        y: f32,
        phase: c_int,
        id: u64,
    ) {
        match phase {
            PHASE_BEGAN => {
                if self.down.is_empty() {
                    self.primary = Some(id);
                    game.pointer_move(x, y);
                    game.mouse_button(MouseButton::Left, true);
                } else {
                    self.second_last_y = Some(y);
                }
                self.down.insert(id);
            }
            PHASE_MOVED => {
                if self.primary == Some(id) {
                    game.pointer_move(x, y);
                } else if let Some(last) = self.second_last_y {
                    // 第二指拖动 → 滚轮（向上拖 = 向上滚）。
                    let steps = (last - y) / 48.0;
                    if steps.abs() >= 0.25 {
                        game.scroll(x, y, steps.clamp(-3.0, 3.0));
                        self.second_last_y = Some(y);
                    }
                }
            }
            PHASE_ENDED | PHASE_CANCELLED => {
                if self.down.remove(&id) && self.primary == Some(id) {
                    game.mouse_button(MouseButton::Left, false);
                    self.primary = None;
                    self.second_last_y = None;
                }
            }
            PHASE_HOVER => {
                game.pointer_move(x, y);
            }
            _ => {}
        }
    }
}

/// 引擎线程主体（panic 边界）：v0.2.70 —— 引擎链任何 panic（wgpu 设备
/// 枚举 / surface 配置 / 资源加载等）此前直接杀死线程，phase 永远停在
/// starting，宿主（Android NativeActivity）黑屏挂死无终态。catch_unwind
/// 转 Failed + 错误落状态文件，宿主读 failed 即退出回启动器（黑屏秒级
/// 收敛为可见错误）。
fn engine_main(args: Vec<OsString>, target: RawTarget, kind: c_int, width: u32, height: u32) {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        engine_main_inner(args, target, kind, width, height);
    }));
    if let Err(payload) = result {
        let msg = if let Some(s) = payload.downcast_ref::<&str>() {
            (*s).to_owned()
        } else if let Some(s) = payload.downcast_ref::<String>() {
            s.clone()
        } else {
            "未知 panic（非字符串负载）".to_owned()
        };
        log::error!("sunrise-embed: engine thread panicked: {msg}");
        set_phase(
            Phase::Failed,
            Some(format!(
                "引擎线程 panic：{msg}（最后日志：{}）",
                logger::tail(3)
            )),
        );
    }
}

/// 引擎线程实体：完整启动链 + 步进循环 + 输入注入。
fn engine_main_inner(args: Vec<OsString>, target: RawTarget, kind: c_int, width: u32, height: u32) {
    set_phase(Phase::Starting, None);
    STOP_REQUESTED.store(false, Ordering::Relaxed);
    GRABBED.store(false, Ordering::Relaxed);

    // 若宿主未显式设置 HORIZON_WASM_STD_DIR（例如 Android :game 独立进程），
    // 自动探测 home 相邻的 engine/horizon-wasm-std 或 sunrise-engine/horizon-wasm-std。
    if std::env::var_os("HORIZON_WASM_STD_DIR").is_none() {
        let mut iter = args.iter();
        while let Some(arg) = iter.next() {
            if arg == "--home" {
                if let Some(home) = iter.next() {
                    let home_path = std::path::Path::new(home);
                    let candidates = [
                        home_path.parent().map(|p| p.join("engine").join("horizon-wasm-std")),
                        home_path.parent().map(|p| p.join("sunrise-engine").join("horizon-wasm-std")),
                        home_path.parent().and_then(|p| p.parent()).map(|p| p.join("sunrise-engine").join("horizon-wasm-std")),
                    ];
                    for cand in candidates.into_iter().flatten() {
                        if cand.join("manifest.json").is_file() {
                            std::env::set_var("HORIZON_WASM_STD_DIR", &cand);
                            log::info!("sunrise-embed: auto-detected HORIZON_WASM_STD_DIR={}", cand.display());
                            break;
                        }
                    }
                }
                break;
            }
        }
    }

    // 宿主递入的 surface：先挂号，引擎链的 desktop 分支据此停靠游戏。
    horizon_game::embed::request_embedded(make_external_surface(target, kind, width, height));

    let started = Instant::now();
    log::info!("sunrise-embed: engine chain starting ({} args)", args.len());
    let mut game = match horizon_game::main_embedded(args) {
        Ok(game) => game,
        Err(error) => {
            log::error!("sunrise-embed: engine start failed: {error}");
            set_phase(Phase::Failed, Some(error));
            return;
        }
    };
    log::info!(
        "sunrise-embed: engine parked in {:.1}s; running",
        started.elapsed().as_secs_f32()
    );
    set_phase(Phase::Running, None);
    game.focus(true);
    game.resized(width.max(1), height.max(1));

    let mut router = PointerRouter::new();
    loop {
        // 输入注入：逐帧、在 step 之前。
        let batch: Vec<InputEvent> = {
            let mut queue = inputs().lock().unwrap_or_else(|e| e.into_inner());
            queue.drain(..).collect()
        };
        for event in batch {
            match event {
                InputEvent::Pointer { x, y, phase, id } => router.feed(&mut game, x, y, phase, id),
                InputEvent::Scroll { x, y, steps } => game.scroll(x, y, steps),
                InputEvent::Key { name, pressed } => {
                    if let Err(error) = game.key(&name, pressed) {
                        log::warn!("sunrise-embed: key {name}: {error}");
                    }
                }
                InputEvent::Turn { dyaw, dpitch } => game.turn(dyaw, dpitch),
                InputEvent::MouseButton { button, pressed } => {
                    use MouseButton::Left;
                    use MouseButton::Middle;
                    use MouseButton::Right;
                    let btn = match button {
                        0 => Left,
                        1 => Right,
                        2 => Middle,
                        _ => {
                            log::warn!("sunrise-embed: mouse button {button} 超出 GLFW 口径，丢弃");
                            continue;
                        }
                    };
                    game.mouse_button(btn, pressed);
                }
                InputEvent::Resize { w, h } => game.resized(w.max(1), h.max(1)),
                InputEvent::Focus(focused) => game.focus(focused),
            }
        }
        if STOP_REQUESTED.swap(false, Ordering::Relaxed) {
            break;
        }
        match game.step() {
            horizon_game::embed::Step::Continue(wait) => {
                GRABBED.store(game.grabbed(), Ordering::Relaxed);
                if !wait.is_zero() {
                    std::thread::sleep(wait.min(Duration::from_millis(16)));
                }
            }
            horizon_game::embed::Step::Exited => break,
        }
    }
    log::info!("sunrise-embed: game exited; finishing (closing save)");
    let finish_res = game.finish();
    GRABBED.store(false, Ordering::Relaxed);
    match finish_res {
        Ok(()) => set_phase(Phase::Exited, None),
        Err(err) => {
            log::error!("sunrise-embed: game exited with error: {err}");
            set_phase(Phase::Failed, Some(err));
        }
    }
}

// ---------------------------------------------------------------------------
// 冻结 C ABI（与 rustmc_ios_* 同口径；契约只冻结形参）
// ---------------------------------------------------------------------------

/// 启动引擎（异步）：spawn 引擎线程后立即返回。成功 rc=0（随后经
/// [`sunrise_embed_status`] 轮询 starting→running）；已在运行 rc=1；参数非法
/// rc=2（out_err 写明）；线程创建失败 rc=3。
///
/// # Safety
/// - 三个路径指针必须为合法 C 字符串。
/// - `surface_ptr`：iOS 为当前 CAMetalLayer（`view.layer`），Android 为
///   ANativeWindow；宿主保证其在停止链路完成前存活。
/// - `out_err`/`out_err_len` 可为 NULL/0。
#[no_mangle]
pub extern "C" fn sunrise_embed_start(
    resources: *const c_char,
    home: *const c_char,
    game_dir: *const c_char,
    surface_kind: c_int,
    surface_ptr: *mut c_void,
    width: u32,
    height: u32,
    out_err: *mut c_char,
    out_err_len: c_int,
) -> c_int {
    // 引擎日志捕获先于引擎线程安装（2026-12-12 镜像运行测试裁定）：上游
    // 全链 log:: 诊断（设备搜索失败原因/资源加载阶段/panic 摘要）从此
    // 进环形缓冲 + 宿主递入的落盘文件，黑屏卡死不再是无观测黑洞。
    logger::install();

    let read_path = |ptr: *const c_char, what: &str| -> Result<String, c_int> {
        if ptr.is_null() {
            write_err(out_err, out_err_len, &format!("{what} 为空"));
            return Err(2);
        }
        match unsafe { CStr::from_ptr(ptr) }.to_str() {
            Ok(text) => Ok(text.to_owned()),
            Err(_) => {
                write_err(out_err, out_err_len, &format!("{what} 含非 UTF-8 字节"));
                Err(2)
            }
        }
    };
    let resources = match read_path(resources, "resources") {
        Ok(path) => path,
        Err(rc) => return rc,
    };
    let home = match read_path(home, "home") {
        Ok(path) => path,
        Err(rc) => return rc,
    };
    let game_dir = match read_path(game_dir, "game_dir") {
        Ok(path) => path,
        Err(rc) => return rc,
    };

    // 幂等：已在运行/启动中 → rc=1。孤儿线程（上局卡死）由 stop 的有界 join 清理。
    let mut thread_slot = engine_thread().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(handle) = thread_slot.as_ref() {
        if !handle.is_finished() {
            let st = state().lock().unwrap_or_else(|e| e.into_inner());
            if st.phase == Phase::Starting || st.phase == Phase::Running {
                write_err(out_err, out_err_len, "引擎已在运行");
                return 1;
            }
        }
    }
    {
        let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
        st.error = None;
    }
    inputs().lock().unwrap_or_else(|e| e.into_inner()).clear();
    let args: Vec<OsString> = [
        "--headless".to_owned(),
        "--resources".to_owned(),
        resources,
        "--home".to_owned(),
        home,
        "--game-dir".to_owned(),
        game_dir,
        "--width".to_owned(),
        width.max(1).to_string(),
        "--height".to_owned(),
        height.max(1).to_string(),
    ]
    .into_iter()
    .map(OsString::from)
    .collect();
    set_phase(Phase::Starting, None);
    let target = RawTarget(surface_ptr);
    // NCLR Horizon 26.3 的 horizon_mod_wasm 要求引擎线程栈满足 guest stack 预算
    // （iOS 72 MiB / Android 137 MiB），直接复用上游 horizon_guest_stack::builder()
    // 对齐双端策略，避免 WASM 模组因 GuestStackUnavailable 被拒载。
    let handle = horizon_guest_stack::builder()
        .name("sunrise-embed".to_owned())
        .spawn(move || engine_main(args, target, surface_kind, width, height));
    match handle {
        Ok(handle) => {
            *thread_slot = Some(handle);
        }
        Err(error) => {
            set_phase(Phase::Failed, Some(format!("引擎线程创建失败：{error}")));
            write_err(out_err, out_err_len, &format!("引擎线程创建失败：{error}"));
            return 3;
        }
    }
    0
}

/// 触摸事件（物理像素坐标）：phase 0=Begin 1=Move 2=End 3=Cancel。
/// 主指针驱动鼠标（按下即点击、拖动即移动指针）；第二指纵向拖动为滚轮。
#[no_mangle]
pub extern "C" fn sunrise_embed_touch(x: f32, y: f32, phase: c_int, pointer_id: i64) {
    if !(PHASE_BEGAN..=PHASE_HOVER).contains(&phase) {
        return;
    }
    push_input(InputEvent::Pointer {
        x,
        y,
        phase,
        id: u64::from_ne_bytes(pointer_id.to_ne_bytes()),
    });
}

/// 滚轮：`steps` 行，正为向上。
#[no_mangle]
pub extern "C" fn sunrise_embed_scroll(x: f32, y: f32, steps: f32) {
    push_input(InputEvent::Scroll { x, y, steps });
}

/// 虚拟按键（控制套接字命名：`w` `space` `esc` `shift` `f3` …）。
///
/// # Safety
/// `name` 必须为合法 C 字符串。
#[no_mangle]
pub extern "C" fn sunrise_embed_key(name: *const c_char, pressed: c_int) {
    let Ok(name) = unsafe { CStr::from_ptr(name) }.to_str() else {
        return;
    };
    if name.is_empty() {
        return;
    }
    push_input(InputEvent::Key {
        name: name.to_ascii_lowercase(),
        pressed: pressed != 0,
    });
}

/// 虚拟鼠标键（GLFW 口径：0=左 1=右 2=中）。Java 版控件层的
/// 第二指=右键、中键=选取方块、长按=右键等经 GameIpc.mouse 直转。
#[no_mangle]
pub extern "C" fn sunrise_embed_mouse(button: c_int, pressed: c_int) {
    if !(0..=2).contains(&button) {
        return;
    }
    push_input(InputEvent::MouseButton {
        button,
        pressed: pressed != 0,
    });
}

/// 视角增量（度）：拖动转视角（无原生鼠标 delta 的触屏口径）。
#[no_mangle]
pub extern "C" fn sunrise_embed_turn(dyaw: f32, dpitch: f32) {
    if dyaw == 0.0 && dpitch == 0.0 {
        return;
    }
    push_input(InputEvent::Turn { dyaw, dpitch });
}

/// 当前是否处于游戏内（无标题界面、无菜单/背包界面，需要锁定视角并显示游戏内控件）。
#[no_mangle]
pub extern "C" fn sunrise_embed_is_grabbed() -> c_int {
    if GRABBED.load(Ordering::Relaxed) { 1 } else { 0 }
}

/// 宿主 surface 尺寸变化（物理像素）。
#[no_mangle]
pub extern "C" fn sunrise_embed_resize(width: u32, height: u32) {
    push_input(InputEvent::Resize {
        w: width,
        h: height,
    });
}

/// 前后台切换（true = 回到前台；false = 进后台，按住的键由引擎焦点链释放）。
#[no_mangle]
pub extern "C" fn sunrise_embed_focus(focused: c_int) {
    push_input(InputEvent::Focus(focused != 0));
}

/// 请求退出（关单保存 → 循环退出 → finish）。有界等待 10 s；超时则孤儿化
/// 线程并标记 Orphaned（下次 start 的幂等检查放行）。
#[no_mangle]
pub extern "C" fn sunrise_embed_stop() -> c_int {
    STOP_REQUESTED.store(true, Ordering::Relaxed);
    let handle = {
        let mut slot = engine_thread().lock().unwrap_or_else(|e| e.into_inner());
        slot.take()
    };
    let Some(handle) = handle else {
        return 0;
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    while !handle.is_finished() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    if handle.is_finished() {
        let _ = handle.join();
        0
    } else {
        set_phase(Phase::Orphaned, Some("停止超时，引擎线程已孤儿化".into()));
        2
    }
}

/// 状态查询（JSON 写入 out_json，含 NUL 终止；返回 0）：
/// `{"state":"starting|running|exited|failed|orphaned","secs":12.3,"error":null|"…"}`
///
/// # Safety
/// `out_json` 必须指向 `out_len` 字节可写缓冲。
#[no_mangle]
pub extern "C" fn sunrise_embed_status(out_json: *mut c_char, out_len: c_int) -> c_int {
    if out_json.is_null() || out_len <= 0 {
        return 1;
    }
    let st = state().lock().unwrap_or_else(|e| e.into_inner());
    let secs = st
        .started_at
        .map(|at| at.elapsed().as_secs_f64())
        .unwrap_or(0.0);
    let json = serde_json::json!({
        "state": st.phase.as_str(),
        "secs": (secs * 10.0).round() / 10.0,
        "error": st.error,
    })
    .to_string();
    drop(st);
    let bytes = json.as_bytes();
    let take = bytes.len().min(out_len as usize - 1);
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr() as *const c_char, out_json, take);
        *out_json.add(take) = 0;
    }
    0
}

const _: () = {
    assert!(
        std::mem::size_of::<c_int>() == 4,
        "c_int must be 4 bytes for the frozen ABI"
    );
};
