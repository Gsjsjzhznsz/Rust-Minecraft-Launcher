#![cfg(feature = "mirror-test")]
//! 桌面镜像运行测试（examples/mirror）：在无 GPU 实机的沙箱/CI 里用
//! lavapipe（软件 Vulkan）驱动 quartz-rustmc 引擎全链——surface → 设备 →
//! 管线 → 世界生成/网格化 → draw_frame → engine-status.json 落盘，
//! 结束时离屏截帧回读 PNG（像素级黑屏/花屏定论）。
//!
//! 用法：cargo run --features mirror-test --example mirror -- \
//!         <data_dir> [capture.png] [run_secs]
//! 环境：需要 Vulkan ICD（如 mesa-vulkan-drivers 的 lvp）+ X11/Xvfb。
//! 退出码 0 = 引擎链路全通；非 0 = 失败（stderr 带根因）。

use quartz_rustmc::cfg::LaunchCfg;
use quartz_rustmc::engine::Engine;
use quartz_rustmc::render::{make_instance, surface_for_raw, ChunkDraw, Gpu};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

/// 与 engine.rs `SKY` 同值（clear 色一致性；engine 私有常量不外泄）。
const SKY: [f32; 4] = [0.62, 0.80, 0.95, 1.0];
const WIN_SIZE: [u32; 2] = [800, 600];

struct RunState {
    window: Window,
    gpu: Gpu,
    engine: Engine,
    started: Instant,
    frames: u32,
    next_report: Instant,
}

struct App {
    cfg: LaunchCfg,
    capture_path: Option<PathBuf>,
    run_secs: f32,
    state: Option<RunState>,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("quartz-rustmc mirror-test")
            .with_inner_size(winit::dpi::PhysicalSize::new(WIN_SIZE[0], WIN_SIZE[1]));
        let window = match el.create_window(attrs) {
            Ok(w) => w,
            Err(e) => {
                eprintln!("mirror: 创建窗口失败：{e}");
                std::process::exit(1);
            }
        };
        let instance = make_instance();
        let surface = match surface_for_raw(
            &instance,
            window.display_handle().expect("display handle").as_raw(),
            window.window_handle().expect("window handle").as_raw(),
        ) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("mirror: {e}");
                std::process::exit(1);
            }
        };
        let size = window.inner_size();
        let gpu = match pollster::block_on(Gpu::new(&instance, surface, [size.width, size.height]))
        {
            Ok(g) => g,
            Err(e) => {
                eprintln!("mirror: GPU 初始化失败：{e}");
                std::process::exit(1);
            }
        };
        eprintln!(
            "mirror: backend={} screen={}x{} seed={} rd={}",
            gpu.backend, gpu.screen[0], gpu.screen[1], self.cfg.seed, self.cfg.render_distance
        );
        let mut engine = Engine::new(self.cfg.clone(), &gpu.backend);
        engine.pregen_spawn();
        let started = Instant::now();
        let next_report = started + Duration::from_secs(2);
        self.state = Some(RunState {
            window,
            gpu,
            engine,
            started,
            frames: 0,
            next_report,
        });
        self.state.as_ref().unwrap().window.request_redraw();
    }

    fn window_event(&mut self, _el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(st) = self.state.as_mut() else {
            return;
        };
        match event {
            WindowEvent::Resized(size) => {
                if size.width > 0 && size.height > 0 {
                    st.gpu.resize(size.width, size.height);
                }
            }
            WindowEvent::RedrawRequested => {
                st.engine.frame(&mut st.gpu);
                st.frames += 1;
                let now = Instant::now();
                if now >= st.next_report {
                    st.next_report = now + Duration::from_secs(2);
                    eprintln!(
                        "mirror: frames={} fps={:.1} loaded={} pending={} uptime={:.1}s",
                        st.frames,
                        st.engine.fps,
                        st.engine.loaded,
                        st.engine.pending,
                        st.started.elapsed().as_secs_f32()
                    );
                }
                st.window.request_redraw();
            }
            WindowEvent::CloseRequested => {
                std::process::exit(0);
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _el: &ActiveEventLoop) {
        let Some(st) = self.state.as_ref() else {
            return;
        };
        if st.started.elapsed().as_secs_f32() < self.run_secs {
            return;
        }
        let st = self.state.as_mut().unwrap();

        // 离屏截帧（不依赖 X11 截图工具）：全部已网格化区块 + HUD。
        let draws: Vec<ChunkDraw> = st
            .engine
            .bufs
            .iter()
            .map(|(_, (buf, verts))| ChunkDraw { buf, verts: *verts })
            .collect();
        let hud = st.engine.build_hud(st.gpu.screen[0] as f32);
        let capture_result = st.gpu.capture_frame_png(&draws, &hud, SKY);
        st.engine.write_stopped();

        let fields = st.engine.fields("stopped", None);
        let uptime = st.started.elapsed().as_secs_f32();
        match capture_result {
            Ok((png, stats)) => {
                if let Some(path) = self.capture_path.as_ref() {
                    if let Err(e) = std::fs::write(path, &png) {
                        eprintln!("mirror: capture 写盘失败 {path:?}：{e}");
                    }
                }
                eprintln!(
                    "mirror: pixels nonblack={:.1}% colors={} bytes={}",
                    stats.nonblack_frac * 100.0,
                    stats.colors,
                    png.len()
                );
                // CI 像素断言：世界+HUD 真实渲染 → 非黑占比与色数必须达标
                //（纯黑屏 = 0%；花屏/纯色 = 色数极低）。
                if stats.nonblack_frac < 0.5 || stats.colors < 64 {
                    eprintln!(
                        "mirror: 像素断言失败（疑似黑屏/花屏）：nonblack={:.1}% colors={}",
                        stats.nonblack_frac * 100.0,
                        stats.colors
                    );
                    std::process::exit(2);
                }
            }
            Err(e) => {
                eprintln!("mirror: capture 失败：{e}");
                std::process::exit(1);
            }
        }
        eprintln!(
            "mirror: DONE frames={} uptime={:.1}s fps={:.1} loaded={} pending={} state={} backend={} status={}",
            st.frames,
            uptime,
            fields.fps,
            fields.chunks_loaded,
            fields.chunks_pending,
            fields.state,
            fields.backend,
            st.engine.status.path().display()
        );
        std::process::exit(0);
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let data_dir = args
        .next()
        .expect("用法：mirror <data_dir> [capture.png] [run_secs]");
    let capture_path = args.next().map(PathBuf::from);
    let run_secs: f32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(8.0);

    std::fs::create_dir_all(&data_dir).expect("创建 data_dir");
    let cfg_json = format!(
        r#"{{"data_dir":"{}","seed":42,"render_distance":4,"backend":"auto","nickname":"Mirror"}}"#,
        data_dir.replace('\\', "/")
    );
    let cfg = LaunchCfg::from_json(&cfg_json).expect("launch.json 解析失败");

    let event_loop = EventLoop::new().expect("事件循环");
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App {
        cfg,
        capture_path,
        run_secs,
        state: None,
    };
    if let Err(e) = event_loop.run_app(&mut app) {
        eprintln!("mirror: 事件循环错误：{e}");
        std::process::exit(1);
    }
}
