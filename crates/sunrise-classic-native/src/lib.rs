//! Sunrise 26.3 Android NativeActivity 装载入口（cdylib `libsunrise_native.so`）。
//!
//! 装载链（与 librustmc.so 完全同构，见 rustmc-native）：Manifest 声明
//! `SunriseNativeActivity : android.app.NativeActivity` + meta-data
//! `android.app.lib_name=sunrise_native` → 框架 System.loadLibrary →
//! android-activity 的 ANativeActivity_onCreate → 本 crate
//! `android_main`。启动配置由壳层 sunrise_bridge_android.rs 写
//! internal_data_path/sunrise-launch.json（filesDir 镜像，rustmc-launch.json
//! 同款 —— 公共目录 FUSE 可见性随 ROM/授权波动，内部私有目录是唯一可靠入口）。
//!
//! 引擎本体（sunrise-embed rlib：--headless 同步路径 → 上游 embed 钩子停靠
//! ClientGame → 引擎线程自驱渲染）在本 .so 内：窗口就绪后以
//! surface_kind=SURFACE_ANDROID_WINDOW + ANativeWindow 指针调
//! `sunrise_embed_start`；本线程只做事件泵（poll_events）+ 输入路由 +
//! 生命周期转发 + 引擎状态落盘（shell dlsym 不可达时的兜底读取通道）。
//!
//! 触屏路由（iOS QuartzSunriseUi.m 逐条对齐，Starling「摇杆×准星」口径）：
//! - 左半屏起点 → 鼠标指针：sunrise_embed_touch（0=Began 按下点击 / 1=Moved
//!   移动指针 / 2=Ended / 3=Cancelled）—— 菜单/界面交互与桌面鼠标一致；
//! - 右半屏起点拖动 → 视角：sunrise_embed_turn（每逻辑像素 0.5 度，
//!   dy 取负 —— 引擎 apply_player_turn 桌面灵敏度口径）；
//! - 第二根（并发）手指 → 纵向滚轮：sunrise_embed_scroll（48 逻辑像素/行，
//!   步长阈值 0.25）；
//! - 左下角摇杆区（x < 30% 宽 且 y > 60% 高）→ 虚拟摇杆：以落点为圆心的
//!   方向向量按 0.35 死区合成 WASD 键（sunrise_embed_key），抬指全松 ——
//!   NativeActivity 无视图层，控制区即手势区（Starling 同款隐区方案）。
//!
//! 坐标纪律（v0.2.80 实修：Android MotionEvent 的 p.x()/p.y() 本身就是
//! 物理像素 —— AMotionEvent_getX 零转换、android-activity 直传，此前误当
//! 逻辑像素再乘 dpi/160 属双重缩放（2.75x 机型光标被报出窗外 ~2.75 倍，
//! 触屏鼠标竖屏横屏皆废，用户实机「虚拟鼠标无法使用」根因）：touch/scroll
//! 的 x,y 直传原始物理像素（iOS points × scale 同口径）；turn 增量与
//! scroll 步长按逻辑像素换算（物理 delta ÷ scale，iOS points 直算灵敏度
//! 逐条一致）。分区判定全用物理比例，竖横屏同构。
//!
//! 生命周期：Pause/LostFocus → focus(0)；Resume/GainedFocus → focus(1)；
//! TerminateWindow（旋转/折叠：Manifest configChanges 全套使 Activity 不重建，
//! 但 NativeActivity surface 必毁）→ 有界停引擎；InitWindow → 重建窗口后
//! 重新 sunrise_embed_start（引擎完整启动链秒级，桌面口径）—— 窗口指针
//! 变化只能重建面，无 set-surface ABI，阶段三再优化热迁移；Destroy →
//! stop（关单保存 10s 上界）→ android_main 返回即 Activity 结束。
//! 引擎自退（状态 exited/orphaned）→ 本线程同样 stop 后退出 Activity，
//! 回到启动器 UI。
#![allow(unsafe_code)]

/// v0.2.78 宿主复用：:game 进程 GameSunriseActivity 的 JNI 入口层
/// （宿主 Activity 直调 sunrise_embed_*，与 android_main NativeActivity
/// 路径并存；见 host_jni.rs 头注）。
#[cfg(target_os = "android")]
mod host_jni;

#[cfg(target_os = "android")]
mod android {
    use android_activity::input::{InputEvent, MotionAction, MotionEvent};
    // InputStatus 在 crate 根（android-activity 0.6.1 的 input 模块内是私有
    // re-import，E0603 实锤 —— 消费 input_events_iter 闭包返回值必须走根路径）。
    use android_activity::{AndroidApp, InputStatus, MainEvent, PollEvent};
    use std::collections::HashMap;
    use std::ffi::{c_char, c_int, c_void, CString};
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    // ---- 引擎宿主 C ABI（sunrise-embed rlib 链入本 cdylib，符号随之导出，
    //      壳层 dlsym 可达 —— 本模块全部实调，无未引用符号可被剔除）----
    extern "C" {
        fn sunrise_embed_start(
            resources: *const c_char,
            home: *const c_char,
            game_dir: *const c_char,
            surface_kind: c_int,
            surface_ptr: *mut c_void,
            width: u32,
            height: u32,
            out_err: *mut c_char,
            out_err_len: c_int,
        ) -> c_int;
        fn sunrise_embed_stop() -> c_int;
        fn sunrise_embed_status(out_json: *mut c_char, out_len: c_int) -> c_int;
        fn sunrise_embed_touch(x: f32, y: f32, phase: c_int, pointer_id: i64);
        fn sunrise_embed_scroll(x: f32, y: f32, steps: f32);
        fn sunrise_embed_key(name: *const c_char, pressed: c_int);
        fn sunrise_embed_turn(dyaw: f32, dpitch: f32);
        fn sunrise_embed_resize(width: u32, height: u32);
        fn sunrise_embed_focus(focused: c_int);
    }

    // 匿名引用：① 消 unused_dependencies 警告（本模块经 extern "C" 直调
    // sunrise_embed_* C ABI，无 Rust 名字解析引用）；② 显式保证 rlib 链入
    // cdylib —— sunrise_embed_* 的 #[no_mangle] 目标码随本 .so 导出，
    // 壳层 dlsym 可达（Cargo.toml 注释同口径）。
    use sunrise_embed as _;

    /// 宿主递入目标：1 = Android ANativeWindow（sunrise-embed SURFACE_ANDROID_WINDOW）。
    const SURFACE_ANDROID_WINDOW: c_int = 1;
    /// 触摸相位（QuartzSunriseUi.m 口径）。
    const PHASE_BEGAN: c_int = 0;
    const PHASE_MOVED: c_int = 1;
    const PHASE_ENDED: c_int = 2;
    const PHASE_CANCELLED: c_int = 3;
    /// 视角：每逻辑像素 0.5 度（QuartzSunriseUi.m dx*0.5f / -dy*0.5f）。
    const TURN_DEG_PER_LOGICAL_PX: f32 = 0.5;
    /// 滚轮：48 逻辑像素一行（QuartzSunriseUi.m 同款），步长阈值 0.25。
    const SCROLL_PX_PER_LINE: f32 = 48.0;
    const SCROLL_STEP_THRESHOLD: f32 = 0.25;
    /// 虚拟摇杆（NativeActivity 无视图层，控制区即手势区）：
    /// 左下角区（x < 30% 宽 且 y > 60% 高）+ 半径 10% 宽 + 0.35 死区。
    const STICK_ZONE_X: f32 = 0.30;
    const STICK_ZONE_Y: f32 = 0.60;
    const STICK_RADIUS_X: f32 = 0.10;
    const STICK_DEADZONE: f32 = 0.35;

    /// 单指针路由元数据：起点（物理 px，分区判定）+ 上一帧（物理 px，
    /// 视角/滚轮增量的换算基准）+ 角色。id 为 Android pointer_id（与 iOS
    /// 自增序号语义不同：id 在本会话内稳定唯一，作 embed pointer_id 直传）。
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Role {
        Mouse,
        Turn,
        Scroll,
        Stick,
    }
    struct PointerMeta {
        x0: f32,
        y0: f32,
        last_x: f32,
        last_y: f32,
        role: Role,
    }

    /// 引擎状态落盘：shell dlsym 兜底通道（1s 节流 + 状态字变化即写）。
    fn status_json() -> String {
        let mut buf = vec![0i8; 2048];
        let rc =
            unsafe { sunrise_embed_status(buf.as_mut_ptr() as *mut c_char, buf.len() as c_int) };
        if rc != 0 {
            return r#"{"state":"stopped","secs":0.0,"error":null}"#.to_owned();
        }
        unsafe { std::ffi::CStr::from_ptr(buf.as_ptr() as *const c_char) }
            .to_string_lossy()
            .into_owned()
    }

    /// 引擎日志尾部 → JSON 字符串安全转义（v0.2.74）：状态文件是手工
    /// format! 拼的 JSON，日志文本里的引号/反斜杠/换行不转义会把整个
    /// 状态文件弄坏（bridge serde 解析失败 → 状态卡永远 stopped）。
    fn escape_json(text: &str) -> String {
        let mut out = String::with_capacity(text.len() + 16);
        for ch in text.chars() {
            match ch {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if (c as u32) < 0x20 => {
                    out.push_str(&format!("\\u{:04x}", c as u32));
                }
                c => out.push(c),
            }
        }
        out
    }

    fn write_status(
        path: &PathBuf,
        last_state: &mut String,
        last_write: &mut Instant,
        engine_started_at: Option<Instant>,
    ) {
        let mut text = status_json();
        // 粗提 state 字段做变化检测（正则免了 —— 找 "state":"..." 即可）
        let state = text
            .split("\"state\":\"")
            .nth(1)
            .and_then(|s| s.split('"').next())
            .unwrap_or("")
            .to_owned();
        // v0.2.72：starting 心跳 —— 引擎侧 Running 才设 started_at（secs
        // 恒 0），宿主写盘时把启动耗时注入 error 字段，状态卡/轮询日志
        // 能看到「启动中已 Xs」，慢启动与初始化挂起首次可分辨（180s
        // 无进展即超时退出，见下方兑底分支）。只在引擎未自带 error 时
        // 注入，不覆盖引擎真实错误。
        if state == "starting" {
            if let Some(at) = engine_started_at {
                let elapsed = at.elapsed().as_secs();
                if elapsed >= 10 && !text.contains("\"error\":\"") {
                    // v0.2.74：心跳携带引擎最新一行日志 —— 卡在哪个阶段
                    // 从状态卡/轮询日志就能看出（不再等 180s 终态）。
                    let latest = escape_json(sunrise_embed::logger::tail(1).trim());
                    let stage = if latest.is_empty() {
                        String::new()
                    } else {
                        format!("；最新：{latest}")
                    };
                    text = format!(
                        "{{\"state\":\"starting\",\"secs\":{elapsed}.0,\"error\":\"引擎启动中，已 {elapsed}s（180s 无进展将自动退出回启动器）{stage}\"}}"
                    );
                }
            }
        }
        let changed = *last_state != state;
        if !changed && last_write.elapsed() < Duration::from_secs(1) {
            return;
        }
        *last_state = state;
        *last_write = Instant::now();
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, &text).is_ok() {
            // 原子覆写（engine-status.json 同款纪律），读到半份文件不存在
            let _ = std::fs::rename(&tmp, path);
        }
    }

    /// 启动配置：壳层镜像优先（sunrise-launch.json），缺失即失败落盘
    /// （与 rustmc 不同：引擎需要真实修补产物路径，无裸启动语义）。
    fn load_cfg(app: &AndroidApp) -> Option<(String, String, String)> {
        let internal = app.internal_data_path()?;
        let mirror = internal.join("sunrise-launch.json");
        let text = std::fs::read_to_string(&mirror).ok()?;
        Some(parse_simple(&text)?)
    }

    /// 极简 JSON 平面解析（三键字符串对象）—— 不引 serde_json（独立
    /// workspace 依赖最小化，壳层已保证镜像文件由它自己序列化产生）。
    fn parse_simple(text: &str) -> Option<(String, String, String)> {
        let grab = |key: &str| -> Option<String> {
            let pat = format!("\"{key}\":\"");
            let idx = text.find(&pat)? + pat.len();
            let rest = &text[idx..];
            let end = rest.find('"')?;
            // JSON 转义仅 shell 写入的路径可能含 \" —— 路径来自自身
            // paths API，不含引号，朴素处理足够。
            Some(rest[..end].to_owned())
        };
        Some((grab("resources")?, grab("home")?, grab("game_dir")?))
    }

    /// WASD 摇杆合成：向量归一后按死区上/下沿出键。返回本帧应按住的键集。
    fn stick_keys(vx: f32, vy: f32) -> [bool; 4] {
        // 上=y 减小（w），下=y 增大（s）；deadzone 内视为回中。
        let dead = |v: f32| v.abs() > STICK_DEADZONE;
        [
            dead(vy) && vy < 0.0,
            dead(vx) && vx < 0.0,
            dead(vy) && vy > 0.0,
            dead(vx) && vx > 0.0,
        ]
    }

    /// NativeActivity 入口（#[no_mangle] 由 android-activity 契约要求）。
    #[no_mangle]
    fn android_main(app: AndroidApp) {
        let internal = app
            .internal_data_path()
            .unwrap_or_else(|| PathBuf::from("."));
        let status_path = internal.join("sunrise-engine-status.json");

        let (resources, home, game_dir) = match load_cfg(&app) {
            Some(v) => v,
            None => {
                let _ = std::fs::write(
                    &status_path,
                    r#"{"state":"failed","secs":0.0,"error":"sunrise-launch.json 缺失（须先由壳层写启动配置）"}"#,
                );
                return;
            }
        };
        for p in [&home, &game_dir] {
            let _ = std::fs::create_dir_all(p);
        }

        // 摇杆当前按住的键（w a s d 顺序），逐帧对账出键入键。
        let mut held = [false; 4];
        let mut pointers: HashMap<i64, PointerMeta> = HashMap::new();
        let mut last_state = String::from("stopped");
        let mut last_write = Instant::now() - Duration::from_secs(2);
        let mut win_ptr: usize = 0;
        let mut started = false;
        let mut quit = false;
        // v0.2.70：starting 超时兜底锚点（sunrise_embed_start 成功返回时刻）。
        // 引擎线程 panic / wgpu 初始化死锁等会让 phase 永远停在 starting，
        // 此前 Activity 黑屏挂死无任何出路（用户 v0.2.69 实机反馈「启动就黑屏」
        // 的高危路径之一）；超时后主动 stop + failed 终态 + 退出 Activity 回启动器。
        let mut engine_started_at: Option<Instant> = None;

        // ---- 等待首窗（Activity onCreate → onResume → surfaceCreated）----
        while !quit && app.native_window().is_none() {
            app.poll_events(Some(Duration::from_millis(50)), |ev| {
                if let PollEvent::Main(MainEvent::Destroy) = ev {
                    quit = true;
                }
            });
        }
        if quit {
            return;
        }

        while !quit {
            // 阻塞式事件泵（8ms 超时）：本线程不渲染，引擎线程自驱 ——
            // 比忙轮询 + sleep 更低延迟（事件到达即醒）且不空转 CPU。
            app.poll_events(Some(Duration::from_millis(8)), |ev| match ev {
                PollEvent::Main(MainEvent::Destroy) => quit = true,
                PollEvent::Main(MainEvent::Pause) | PollEvent::Main(MainEvent::LostFocus) => {
                    unsafe { sunrise_embed_focus(0) };
                }
                PollEvent::Main(MainEvent::Resume { .. })
                | PollEvent::Main(MainEvent::GainedFocus) => {
                    unsafe { sunrise_embed_focus(1) };
                }
                _ => {}
            });
            if quit {
                break;
            }

            // 窗口就绪/重建：指针变化 → 引擎（重）启动；同指针 resize → Resize ABI。
            if let Some(nw) = app.native_window() {
                let ptr = nw.ptr().as_ptr() as usize;
                let size = [nw.width().max(1) as u32, nw.height().max(1) as u32];
                if ptr != win_ptr {
                    // 上一局未清（TerminateWindow 只处理了 stop）→ 有界 join。
                    if started {
                        unsafe { sunrise_embed_stop() };
                        started = false;
                    }
                    win_ptr = ptr;
                    // v0.2.74：引擎日志落盘（filesDir/sunrise-engine.log）——
                    // 上游全链启动诊断（设备搜索/资源加载阶段）从此可选回查，
                    // watchdog failed 终态同步携带尾部（见下方超时分支）。
                    sunrise_embed::logger::set_file(&internal.join("sunrise-engine.log"));
                    let res_c = CString::new(resources.as_str()).unwrap_or_default();
                    let home_c = CString::new(home.as_str()).unwrap_or_default();
                    let game_c = CString::new(game_dir.as_str()).unwrap_or_default();
                    let mut err_buf = vec![0i8; 1024];
                    let rc = unsafe {
                        sunrise_embed_start(
                            res_c.as_ptr(),
                            home_c.as_ptr(),
                            game_c.as_ptr(),
                            SURFACE_ANDROID_WINDOW,
                            ptr as *mut c_void,
                            size[0],
                            size[1],
                            err_buf.as_mut_ptr() as *mut c_char,
                            err_buf.len() as c_int,
                        )
                    };
                    if rc != 0 {
                        let err =
                            unsafe { std::ffi::CStr::from_ptr(err_buf.as_ptr() as *const c_char) }
                                .to_string_lossy();
                        let _ = std::fs::write(
                            &status_path,
                            format!(
                                r#"{{"state":"failed","secs":0.0,"error":"sunrise_embed_start rc={rc}: {err}（最后日志：{}）"}}"#,
                                escape_json(&sunrise_embed::logger::tail(6))
                            ),
                        );
                        break;
                    }
                    started = true;
                    engine_started_at = Some(Instant::now());
                    pointers.clear();
                    held = [false; 4];
                } else if started {
                    unsafe { sunrise_embed_resize(size[0], size[1]) };
                }
            } else {
                // TerminateWindow（旋转/折叠面必毁）：有界停引擎，等 InitWindow
                // 重建后再 start（引擎完整启动链秒级；窗口指针无热迁移 ABI）。
                if started {
                    unsafe { sunrise_embed_stop() };
                    started = false;
                }
                win_ptr = 0;
                std::thread::sleep(Duration::from_millis(16));
                continue;
            }

            // 引擎状态落盘（1s 节流 + 变化即写）。
            write_status(
                &status_path,
                &mut last_state,
                &mut last_write,
                engine_started_at,
            );

            // v0.2.70：starting 超时兜底（180s = 引擎完整启动链桌面口径秒级
            // 的 30 倍裕量）——超时即卡死（panic 已被 sunrise-embed 转成
            // failed，此分支只兜 wgpu 初始化死锁等静默挂起），有界 stop 后
            // failed 终态落盘 + 退出 Activity 回启动器，不再无限黑屏。
            if started && last_state == "starting" {
                if let Some(at) = engine_started_at {
                    if at.elapsed() > Duration::from_secs(180) {
                        let _ = std::fs::write(
                            &status_path,
                            format!(
                                r#"{{"state":"failed","secs":0.0,"error":"引擎启动超时（starting 超 180s，疑似初始化挂起）——已自动退出。卡死前最后日志：{}"}}"#,
                                escape_json(&sunrise_embed::logger::tail(12))
                            ),
                        );
                        unsafe { sunrise_embed_stop() };
                        started = false;
                        break;
                    }
                }
            }

            // 引擎自退（exited/orphaned/failed）→ 有界 join 后回启动器。
            // v0.2.70：补 failed —— 引擎启动失败（资源缺失 / wgpu 不支持 /
            // panic 转写）此前只写状态不退出，Activity 永久黑屏挂死（注释
            // 一直声称 failed 会退出，代码漏了，用户实机「启动就黑屏」）。
            if started
                && (last_state == "exited" || last_state == "orphaned" || last_state == "failed")
            {
                unsafe { sunrise_embed_stop() };
                started = false;
                break;
            }

            // ---- 触摸输入（lending iterator 必须消费完，否则不再投递）----
            let dpi = app.config().density().unwrap_or(160) as f32;
            let scale = if dpi > 0.0 { dpi / 160.0 } else { 1.0 };
            let (phys_w, phys_h): (f32, f32) = app
                .native_window()
                .map(|nw| (nw.width().max(1) as f32, nw.height().max(1) as f32))
                .unwrap_or((1.0, 1.0));

            if let Ok(mut iter) = app.input_events_iter() {
                loop {
                    let mut got = false;
                    let _ = iter.next(|ev| {
                        got = true;
                        if let InputEvent::MotionEvent(m) = ev {
                            feed_motion(m, scale, phys_w, phys_h, &mut pointers, &mut held);
                        }
                        InputStatus::Handled
                    });
                    if !got {
                        break;
                    }
                }
            }
        }

        // 收尾：有界停引擎 + 终态落盘（下次进页读到 exited 而非陈旧 running）。
        if started {
            unsafe { sunrise_embed_stop() };
        }
        let _ = std::fs::write(&status_path, status_json());
    }

    /// 触摸路由（QuartzSunriseUi.m routeTouch 逐条对齐）。
    /// 摇杆键出入账（held 对账）走 sunrise_embed_key；touch/turn/scroll 直投。
    fn feed_motion(
        m: &MotionEvent,
        scale: f32,
        phys_w: f32,
        phys_h: f32,
        pointers: &mut HashMap<i64, PointerMeta>,
        held: &mut [bool; 4],
    ) {
        let key = |name: &str, pressed: bool| {
            if let Ok(c) = CString::new(name) {
                unsafe { sunrise_embed_key(c.as_ptr(), pressed as c_int) };
            }
        };
        // 摇杆出账：把 held 里不在 keys 里的键松掉。
        let reconcile = |keys: [bool; 4], held: &mut [bool; 4]| {
            const NAMES: [&str; 4] = ["w", "a", "s", "d"];
            for i in 0..4 {
                if held[i] && !keys[i] {
                    key(NAMES[i], false);
                    held[i] = false;
                } else if !held[i] && keys[i] {
                    key(NAMES[i], true);
                    held[i] = true;
                }
            }
        };

        let action = m.action();
        let concurrent = m.pointer_count() > 1;
        match action {
            MotionAction::Down | MotionAction::PointerDown => {
                let p = m.pointer_at_index(m.pointer_index());
                let (id, lx, ly) = (p.pointer_id() as i64, p.x(), p.y());
                // 分区判定全部用物理比例（lx/ly 与 phys_w/phys_h 本就同一
                // 坐标系，竖横屏同构）：左下角区 → 摇杆；第二并发指 = 滚轮；
                // 起点横坐标分鼠标/视角（iOS p0.x*scale < bounds.width*0.5
                // 同口径 —— Android p.x() 已是物理像素，v0.2.80 前误乘 scale
                // 把分界线挤到 ~18% 宽（2.75x 机型）、摇杆区缩到 1/scale，
                // 视角区吞掉半屏点击）。
                let role = if lx < phys_w * STICK_ZONE_X && ly > phys_h * STICK_ZONE_Y {
                    Role::Stick
                } else if concurrent {
                    Role::Scroll
                } else if lx < phys_w * 0.5 {
                    Role::Mouse
                } else {
                    Role::Turn
                };
                pointers.insert(
                    id,
                    PointerMeta {
                        x0: lx,
                        y0: ly,
                        last_x: lx,
                        last_y: ly,
                        role,
                    },
                );
                if role == Role::Mouse {
                    unsafe { sunrise_embed_touch(lx, ly, PHASE_BEGAN, id) };
                }
                if role == Role::Stick {
                    reconcile([false; 4], held); // 新摇杆落点先回中，向量从落点起算
                }
            }
            MotionAction::Move => {
                for i in 0..m.pointer_count() {
                    let p = m.pointer_at_index(i);
                    let (id, lx, ly) = (p.pointer_id() as i64, p.x(), p.y());
                    let Some(meta) = pointers.get_mut(&id) else {
                        continue;
                    };
                    match meta.role {
                        Role::Mouse => unsafe {
                            // 物理 px 直传（embed ABI / host_jni.rs「物理像素坐标」/
                            // iOS points × scale 三方同口径）
                            sunrise_embed_touch(lx, ly, PHASE_MOVED, id)
                        },
                        Role::Turn => {
                            // 物理 delta ÷ scale → 逻辑 px × 0.5°（iOS points
                            // 直算同灵敏度；此前物理像素当逻辑像素，视角快 scale 倍）
                            let dx = (lx - meta.last_x) / scale;
                            let dy = (ly - meta.last_y) / scale;
                            if dx != 0.0 || dy != 0.0 {
                                unsafe {
                                    sunrise_embed_turn(
                                        dx * TURN_DEG_PER_LOGICAL_PX,
                                        -dy * TURN_DEG_PER_LOGICAL_PX,
                                    )
                                };
                            }
                        }
                        Role::Scroll => {
                            // 48 逻辑像素一行（iOS 同口径）：物理 delta 先 ÷ scale
                            let steps = (meta.last_y - ly) / scale / SCROLL_PX_PER_LINE;
                            if steps.abs() >= SCROLL_STEP_THRESHOLD {
                                unsafe { sunrise_embed_scroll(lx, ly, steps) };
                            }
                        }
                        Role::Stick => {
                            let vx = (lx - meta.x0) / (phys_w * STICK_RADIUS_X);
                            let vy = (ly - meta.y0) / (phys_w * STICK_RADIUS_X);
                            reconcile(stick_keys(vx, vy), held);
                        }
                    }
                    meta.last_x = lx;
                    meta.last_y = ly;
                }
            }
            MotionAction::Up | MotionAction::PointerUp | MotionAction::Cancel => {
                let phase = if action == MotionAction::Cancel {
                    PHASE_CANCELLED
                } else {
                    PHASE_ENDED
                };
                let ids: Vec<i64> = if action == MotionAction::Cancel {
                    pointers.keys().copied().collect()
                } else {
                    let p = m.pointer_at_index(m.pointer_index());
                    vec![p.pointer_id() as i64]
                };
                for id in ids {
                    if let Some(meta) = pointers.remove(&id) {
                        if meta.role == Role::Mouse {
                            unsafe {
                                // Up/Cancel 的动作指针坐标即该指末位
                                let p = m.pointer_at_index(m.pointer_index());
                                let (lx, ly) = (p.x(), p.y());
                                sunrise_embed_touch(lx, ly, phase, id);
                            }
                        }
                        if meta.role == Role::Stick {
                            reconcile([false; 4], held);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}
