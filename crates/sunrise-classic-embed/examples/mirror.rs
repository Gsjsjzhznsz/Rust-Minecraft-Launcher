#![cfg(feature = "mirror-test")]
//! Sunrise 引擎桌面镜像运行测试（examples/mirror，feature mirror-test 门控）：
//! 在无 GPU 实机的沙箱/CI 里用 Xvfb + lavapipe（软件 Vulkan）驱动
//! **Sunrise 26.3 引擎真实 embed 链**——request_embedded →
//! sunrise_game::main_embedded（完整启动链：mod host → entry → 设备搜索 →
//! surface → 资源加载）→ EmbeddedGame 停靠 → step 循环 → 状态落盘。
//!
//! 与真机唯一差异：渲染目标由 winit/X11 提供（Android 为 ANativeWindow），
//! GPU 由 lavapipe 提供（真机为 Adreno/Mali 硬件驱动）。若真机黑屏根因在
//! 引擎链本体（资源加载/设备搜索/启动逻辑），本镜像会在桌面**复现**：
//! 卡死时 watchdog 线程打印引擎日志尾部（crates/sunrise-embed/src/logger.rs
//! 捕获的上游全链诊断）后 exit 3 —— 此前手机上这份日志全部静默丢弃。
//!
//! 用法：
//!   cargo run --features mirror-test --example mirror -- \
//!     <resources_dir> <home_dir> <game_dir> [run_secs] [status.json]
//! 环境：X11/Xvfb + Vulkan ICD（VK_DRIVER_FILES 指 lvp_icd.json）。
//! 退出码 0 = 引擎停靠 Running 并 step ≥1 帧；2 = 引擎链报错；
//! 3 = 卡死（watchdog 超时，stderr 带引擎日志尾部）。
#![allow(unsafe_code)]

use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use sunrise_game::embed::{request_embedded, EmbeddedGame, ExternalSurface};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

const WIN_SIZE: [u32; 2] = [800, 600];

/// winit 的 Raw*Handle 内含裸指针（NonNull<c_void>，!Send/!Sync），而
/// ExternalSurface::make 要求 Send + Sync 闭包（surface 在引擎渲染线程创建）。
/// 安全性：句柄由本进程唯一的 winit 事件循环持有、整个运行期有效；
/// display 仅被 lavapipe/EGL 的 surface 创建路径使用，不并发访问 ——
/// 与 lib.rs `RawTarget`（真机 ANativeWindow 路径）同款 unsafe 承载。
struct SendSyncHandle<T>(T);
unsafe impl<T> Send for SendSyncHandle<T> {}
unsafe impl<T> Sync for SendSyncHandle<T> {}
impl<T: Copy> SendSyncHandle<T> {
    /// 直读字段（.0）会被闭包按「最小场所」精确捕获成裸枚举值、绕过包装；
    /// 方法接收者强制闭包整体捕获包装体。
    fn get(&self) -> T {
        self.0
    }
}

struct App {
    resources: PathBuf,
    home: PathBuf,
    game_dir: PathBuf,
    run_secs: f32,
    status_path: Option<PathBuf>,
    game: Option<EmbeddedGame>,
    started: Option<Instant>,
    frames: u32,
    parked: Arc<AtomicBool>,
}

/// 引擎状态快照写入 status json（CI artifact / 排障共用）。
fn write_status(path: &Option<PathBuf>, state: &str, secs: f64, error: Option<&str>) {
    let Some(p) = path else { return };
    let err_json = match error {
        Some(e) => serde_json::Value::String(e.to_owned()),
        None => serde_json::Value::Null,
    };
    let json = serde_json::json!({ "state": state, "secs": (secs * 10.0).round() / 10.0, "error": err_json });
    let _ = std::fs::write(p, json.to_string());
}

fn finish(state: &str, secs: f64, error: Option<&str>, code: i32) -> ! {
    println!("mirror: {state} uptime={secs:.1}s {}", error.unwrap_or(""));
    println!("mirror: LOGTAIL_BEGIN");
    println!("{}", sunrise_embed::logger::tail(60));
    println!("mirror: LOGTAIL_END");
    std::process::exit(code);
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.game.is_some() {
            return;
        }
        let started = Instant::now();
        self.started = Some(started);

        // 窗口（Xvfb）+ 宿主 surface 挂号 —— 与真机 make_external_surface
        // 同构，只是 RawHandle 来自 winit/X11 而非 ANativeWindow。
        let attrs = Window::default_attributes()
            .with_title("sunrise-embed mirror-test")
            .with_inner_size(winit::dpi::PhysicalSize::new(WIN_SIZE[0], WIN_SIZE[1]));
        let window = match el.create_window(attrs) {
            Ok(w) => w,
            Err(e) => finish("failed", 0.0, Some(&format!("创建窗口失败：{e}")), 1),
        };
        let display = SendSyncHandle(window.display_handle().expect("display handle").as_raw());
        let win = SendSyncHandle(window.window_handle().expect("window handle").as_raw());
        let size = [WIN_SIZE[0], WIN_SIZE[1]];
        let make = Box::new(move |instance: &wgpu::Instance| {
            // 安全性：RawHandle 指向的 X11 Display/Window 由本进程 winit
            // 事件循环持有且整个运行期有效（见 SendSyncHandle 注释）。
            unsafe {
                instance
                    .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                        raw_display_handle: Some(display.get()),
                        raw_window_handle: win.get(),
                    })
                    .map_err(|e| e.to_string())
            }
        });
        request_embedded(ExternalSurface { make, size });

        // 引擎完整启动链（阻塞到停靠）。卡死由 watchdog 线程兜底 ——
        // 真机上这一段挂起就是黑屏 starting 永驻。
        let args: Vec<OsString> = [
            "--headless".to_owned(),
            "--resources".to_owned(),
            self.resources.to_string_lossy().into_owned(),
            "--home".to_owned(),
            self.home.to_string_lossy().into_owned(),
            "--game-dir".to_owned(),
            self.game_dir.to_string_lossy().into_owned(),
            "--width".to_owned(),
            size[0].to_string(),
            "--height".to_owned(),
            size[1].to_string(),
        ]
        .into_iter()
        .map(OsString::from)
        .collect();
        let parked = self.parked.clone();
        let parked_watch = parked.clone();
        std::thread::spawn(move || {
            // watchdog：主线程阻塞在启动链里时，只有本线程能救场。
            std::thread::sleep(Duration::from_secs(150));
            if !parked_watch.load(Ordering::SeqCst) {
                finish("hung", 150.0, Some("引擎启动链 150s 未停靠（黑屏复现）"), 3);
            }
        });

        eprintln!("mirror: 引擎启动链开始（阻塞到停靠）");
        let game = match sunrise_game::main_embedded(args, &[]) {
            Ok(game) => game,
            Err(error) => {
                write_status(
                    &self.status_path,
                    "failed",
                    started.elapsed().as_secs_f64(),
                    Some(&error),
                );
                finish("failed", started.elapsed().as_secs_f64(), Some(&error), 2);
            }
        };
        parked.store(true, Ordering::SeqCst);
        eprintln!(
            "mirror: 引擎停靠（{}s）—— 真机从此点转 running",
            started.elapsed().as_secs_f32()
        );
        write_status(
            &self.status_path,
            "running",
            started.elapsed().as_secs_f64(),
            None,
        );
        self.game = Some(game);
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let Some(started) = self.started else { return };
        if started.elapsed().as_secs_f32() >= self.run_secs {
            let frames = self.frames;
            write_status(
                &self.status_path,
                "stopped",
                started.elapsed().as_secs_f64(),
                None,
            );
            if frames == 0 {
                finish(
                    "failed",
                    started.elapsed().as_secs_f64(),
                    Some("0 帧 step（引擎停靠但未渲染推进）"),
                    2,
                );
            }
            println!(
                "mirror: DONE frames={frames} uptime={:.1}s",
                started.elapsed().as_secs_f32()
            );
            println!("mirror: LOGTAIL_BEGIN");
            println!("{}", sunrise_embed::logger::tail(60));
            println!("mirror: LOGTAIL_END");
            std::process::exit(0);
        }
        let Some(game) = self.game.as_mut() else {
            return;
        };
        match game.step() {
            sunrise_game::embed::Step::Continue(wait) => {
                self.frames += 1;
                el.set_control_flow(ControlFlow::WaitUntil(
                    Instant::now() + wait.min(Duration::from_millis(100)),
                ));
            }
            sunrise_game::embed::Step::Exit => {
                write_status(
                    &self.status_path,
                    "exited",
                    started.elapsed().as_secs_f64(),
                    None,
                );
                finish("exited", started.elapsed().as_secs_f64(), None, 0);
            }
        }
    }

    fn window_event(&mut self, _el: &ActiveEventLoop, _id: WindowId, _event: WindowEvent) {}
}

fn main() {
    let mut args = std::env::args().skip(1);
    let resources = args
        .next()
        .expect("用法：mirror <resources> <home> <game> [run_secs] [status.json]");
    let home = args.next().expect("缺 home");
    let game_dir = args.next().expect("缺 game_dir");
    let run_secs: f32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(10.0);
    let status_path = args.next().map(PathBuf::from);

    let _ = std::fs::create_dir_all(&home);
    let _ = std::fs::create_dir_all(&game_dir);
    sunrise_embed::logger::install();
    if let Some(p) = &status_path {
        sunrise_embed::logger::set_file(&p.with_extension("engine.log"));
    }

    let event_loop = EventLoop::new().expect("事件循环");
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App {
        resources: PathBuf::from(resources),
        home: PathBuf::from(home),
        game_dir: PathBuf::from(game_dir),
        run_secs,
        status_path,
        game: None,
        started: None,
        frames: 0,
        parked: Arc::new(std::sync::atomic::AtomicBool::new(false)),
    };
    if let Err(e) = event_loop.run_app(&mut app) {
        eprintln!("mirror: 事件循环错误：{e}");
        std::process::exit(1);
    }
}
