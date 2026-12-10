//! Android NativeActivity 引擎主循环（cdylib librustmc.so 的入口体）。
//!
//! `#[no_mangle] fn android_main` 不在本 crate —— 全仓唯一出处是
//! rustmc-native 装载 crate（cdylib，[lib].name="rustmc"），经
//! [`crate::android_entry`] 转交到 [`run`]。v0.2.60 修复双定义
//! （lib.rs 与本文件各一份 → symbol already defined 编译红）。
//!
//! 启动配置由壳层
//! rustmc_bridge 写 internal_data_path/rustmc-launch.json（filesDir 镜像），
//! 缺失时以内部目录兜底（引擎仍可裸启动，状态写内部目录）。
//!
//! 生命周期：窗口就绪 → 建目录/Gpu → 主循环（poll_events 0 超时轮询 +
//! input_events_iter 消费触摸）→ Pause 挂起渲染、Destroy 退出并写 stopped。

use crate::cfg::LaunchCfg;
use crate::engine::Engine;
use crate::render::{make_instance, surface_for_raw, Gpu};
use crate::status::StatusFields;
use android_activity::input::{InputEvent, MotionAction, MotionEvent};
use android_activity::{AndroidApp, InputStatus, MainEvent, PollEvent};
use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr::NonNull;
use std::time::Duration;

/// NativeActivity 控制流交接点（rustmc-native crate 的 android_main 调入）。
pub(crate) fn run(app: AndroidApp) {
    let cfg = load_cfg(&app);
    let mut eng = Engine::new(cfg.clone(), "auto");
    eng.pregen_spawn();
    let _ = eng.status.write_now(&StatusFields::initing("auto"));

    let instance = make_instance();
    let mut gpu: Option<Gpu> = None;
    let mut win_ptr: usize = 0;
    let mut paused = false;
    let mut quit = false;
    // v0.2.70：GPU 重建连续失败计时（error 持续超 10s 视为永久失败 ——
    // 此前 error 只写状态继续循环，设备不支持/驱动异常时 Activity 黑屏
    // 挂死无出路；超时后写终态 error 并退出 Activity 回启动器）。
    let mut error_since: Option<std::time::Instant> = None;
    // 帧计时由 Engine.frame 内部（last_frame）承担；暂停后 clamp 兜底。

    // 等待首个窗口（Activity onCreate → onResume → surfaceCreated）
    while !quit && app.native_window().is_none() {
        app.poll_events(Some(Duration::from_millis(50)), |ev| {
            if let PollEvent::Main(MainEvent::Destroy) = ev {
                quit = true;
            }
        });
    }

    while !quit {
        app.poll_events(Some(Duration::ZERO), |ev| match ev {
            PollEvent::Main(MainEvent::Destroy) => quit = true,
            PollEvent::Main(MainEvent::Pause) => paused = true,
            PollEvent::Main(MainEvent::Resume { .. }) => paused = false,
            _ => {}
        });
        if quit {
            break;
        }

        // 触摸输入（lending iterator 必须消费完，否则 InputAvailable 不再投递）
        if !paused {
            if let Ok(mut iter) = app.input_events_iter() {
                loop {
                    let mut got = false;
                    let _ = iter.next(|ev| {
                        got = true;
                        if let InputEvent::MotionEvent(m) = ev {
                            feed_motion(&mut eng, m);
                        }
                        InputStatus::Handled
                    });
                    if !got {
                        break;
                    }
                }
            }
        }

        // 游戏内退出按钮（HUD 右上角，与 iOS 同款）：android_main 返回即
        // NativeActivity 结束（系统返回键之外的显式退出通道）。
        if eng.input.take_quit_requested() {
            quit = true;
            break;
        }

        // 窗口就绪/重建 → Surface/Gpu 重建；存活窗口跟随 resize
        if let Some(nw) = app.native_window() {
            let ptr = nw.ptr().as_ptr() as usize;
            let size = [nw.width().max(1) as u32, nw.height().max(1) as u32];
            if ptr != win_ptr || gpu.is_none() {
                win_ptr = ptr;
                match rebuild_surface(&instance, ptr, size) {
                    Ok(g) => {
                        eng.backend = g.backend.clone();
                        gpu = Some(g);
                        error_since = None; // v0.2.70：重建成功清失败计时
                        let f = eng.fields("running", None);
                        let _ = eng.status.write_now(&f);
                    }
                    Err(e) => {
                        gpu = None;
                        let f = eng.fields("error", Some(e));
                        let _ = eng.status.write_now(&f);
                        // v0.2.70：error 连续 >10s = 永久失败（surface/GPU
                        // 建不起来），写终态并退出 Activity 回启动器 ——
                        // 不再黑屏挂死（用户 v0.2.69「启动就黑屏」第二路径）。
                        let since = *error_since.get_or_insert(std::time::Instant::now());
                        if since.elapsed() > Duration::from_secs(10) {
                            let _ = eng.status.write_now(&eng.fields(
                                "error",
                                Some("GPU/Surface 重建持续失败超 10s —— 已自动退出，详见启动器日志页".into()),
                            ));
                            break;
                        }
                    }
                }
            } else if let Some(g) = gpu.as_mut() {
                g.resize(size[0], size[1]);
                error_since = None;
            }
        } else {
            // 窗口被系统回收（TerminateWindow）：等下一次 InitWindow
            gpu = None;
            win_ptr = 0;
            std::thread::sleep(Duration::from_millis(16));
            continue;
        }

        if paused {
            std::thread::sleep(Duration::from_millis(16));
            continue;
        }

        if let Some(g) = gpu.as_mut() {
            eng.frame(g);
        }
    }

    eng.write_stopped();
}

/// 触摸事件映射：Down/Up/Cancel 取动作指针，Move 广播全部指针。
/// 坐标即画布像素（原点左上，y 向下），与 InputState 口径一致。
fn feed_motion(eng: &mut Engine, m: &MotionEvent) {
    let push = |eng: &mut Engine, x: f32, y: f32, id: u64, phase: crate::input::Phase| {
        eng.input.feed(crate::input::TouchEv { x, y, phase, id });
    };
    match m.action() {
        MotionAction::Down => {
            let p = m.pointer_at_index(m.pointer_index());
            push(
                eng,
                p.x(),
                p.y(),
                p.pointer_id() as u64,
                crate::input::Phase::Began,
            );
        }
        MotionAction::Move => {
            for i in 0..m.pointer_count() {
                let p = m.pointer_at_index(i);
                push(
                    eng,
                    p.x(),
                    p.y(),
                    p.pointer_id() as u64,
                    crate::input::Phase::Moved,
                );
            }
        }
        MotionAction::Up | MotionAction::Cancel => {
            let phase = if m.action() == MotionAction::Up {
                crate::input::Phase::Ended
            } else {
                crate::input::Phase::Cancelled
            };
            let p = m.pointer_at_index(m.pointer_index());
            push(eng, p.x(), p.y(), p.pointer_id() as u64, phase);
        }
        _ => {}
    }
}

/// 窗口句柄 → Surface → Gpu（ANativeWindow 口径）。
fn rebuild_surface(
    instance: &wgpu::Instance,
    window_ptr: usize,
    size: [u32; 2],
) -> Result<Gpu, String> {
    let win = NonNull::new(window_ptr as *mut c_void).ok_or("ANativeWindow 为空")?;
    let display = wgpu::rwh::AndroidDisplayHandle::new().into();
    let window = wgpu::rwh::AndroidNdkWindowHandle::new(win).into();
    let surface = surface_for_raw(instance, display, window)?;
    crate::engine::block_on(Gpu::new(instance, surface, size))
}

/// 启动配置：壳层镜像优先，缺失则以内部目录裸启动（状态写内部目录）。
fn load_cfg(app: &AndroidApp) -> LaunchCfg {
    let internal = app
        .internal_data_path()
        .unwrap_or_else(|| PathBuf::from("."));
    let mirror = internal.join("rustmc-launch.json");
    if let Ok(text) = std::fs::read_to_string(&mirror) {
        if let Ok(c) = LaunchCfg::from_json(&text) {
            return c;
        }
    }
    // 兜底：内部目录 rustmc（此时 UI 读不到状态文件 —— 仅排障用）
    LaunchCfg {
        data_dir: internal.join("rustmc"),
        seed: crate::cfg::fallback_seed(),
        render_distance: 8,
        backend: crate::cfg::Backend::Auto,
        nickname: "Steve".into(),
        sensitivity: 1.0,
        server: None,
    }
}
