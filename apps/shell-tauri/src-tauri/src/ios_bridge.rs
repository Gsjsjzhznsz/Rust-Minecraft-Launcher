//! iOS 游戏启动桥（Rust 侧）—— M-i0 契约层（v0.2.46）。
//!
//! 与 Android game_bridge.rs 的对照：
//! - Android：:game 独立进程，dlopen libjvm.so → JNI_CreateJavaVM，崩溃隔离；
//! - iOS：无独立进程（fork 禁止），同进程 dlopen libjli.dylib → JLI_Launch，
//!   由 gen/apple/Sources/QuartzIosBridge/QuartzIosBridge.m 实现（ObjC），
//!   错误码对齐 Prisma JavaLauncher.h（-2 JLI 符号缺失 / -3 无 JRE / -4 dlopen
//!   失败 / -5 JVM 已创建过 / -100 plan 解析失败 / -101 参数为空）。
//!
//! 渲染链（EGL 桥/IOSurface）与 JIT 引导在 M-i1/M-i2 落地（见
//! docs/IOS-ADAPTATION-PLAN.md §5）；本模块先打通「启动调用 → 诊断回传」，
//! JRE pack 落位后即可验证 JVM/签名/运行时三条根因。
#![cfg(target_os = "ios")]

use crate::LaunchExit;
use crate::LaunchLog;
use quartz_core::runtime;
use std::ffi::{c_char, c_int, CString};
use std::path::Path;
use std::sync::{Arc, Mutex};
use tauri::Emitter;

// ObjC 桥 C ABI（libapp.a 同链接单元，链接期符号解析）。
extern "C" {
    fn quartz_ios_probe_environment(out_buf: *mut c_char, out_len: c_int) -> c_int;
    fn quartz_ios_launch_game(plan_json: *const c_char, jre_root: *const c_char) -> c_int;
    fn quartz_ios_last_error(out_buf: *mut c_char, out_len: c_int) -> c_int;
}

/// ObjC 桥探测结果（quartz_ios_probe_environment 的 JSON）。
pub fn probe_environment() -> serde_json::Value {
    let mut buf = vec![0i8; 4096];
    let rc = unsafe { quartz_ios_probe_environment(buf.as_mut_ptr() as *mut c_char, 4096) };
    if rc != 0 {
        return serde_json::json!({ "probe_rc": rc });
    }
    let text = unsafe { std::ffi::CStr::from_ptr(buf.as_ptr() as *const c_char) }
        .to_string_lossy()
        .to_string();
    serde_json::from_str(&text).unwrap_or_else(|_| serde_json::json!({ "raw": text }))
}

fn last_error_text() -> String {
    let mut buf = vec![0i8; 2048];
    unsafe { quartz_ios_last_error(buf.as_mut_ptr() as *mut c_char, 2048) };
    unsafe { std::ffi::CStr::from_ptr(buf.as_ptr() as *const c_char) }
        .to_string_lossy()
        .to_string()
}

/// iOS 启动环境预检（launch_preflight 的 iOS 分支数据源）。
pub fn preflight_info() -> serde_json::Value {
    let p = probe_environment();
    serde_json::json!({
        "os": "ios",
        "jit_state": p.get("jit_state").cloned().unwrap_or(serde_json::json!(0)),
        "jre_ready": p.get("jre_ready").cloned().unwrap_or(serde_json::json!(false)),
        "jre_root": p.get("jre_root").cloned().unwrap_or(serde_json::json!("")),
        "jvm_used": p.get("jvm_used").cloned().unwrap_or(serde_json::json!(false)),
        "device_model": p.get("device_model").cloned().unwrap_or(serde_json::json!("")),
        "os_version": p.get("os_version").cloned().unwrap_or(serde_json::json!("")),
    })
}

/// 同进程启动（launch_game 的 iOS 分支）。
///
/// 参数与 game_bridge::launch_via_game_process 对齐（同一调用点分流）；
/// 事件契约相同：launch://log 逐行 / launch://exit 终态。
#[allow(clippy::too_many_arguments)]
pub fn launch_in_process(
    version_id: String,
    plan: crate::jvmops::LaunchPlan,
    major: u32,
    app: tauri::AppHandle,
    log_file: Arc<Mutex<Option<std::fs::File>>>,
    log_path: &Path,
) -> Result<(), String> {
    use std::io::Write;

    let jre_root = jre_root_for(plan.java_major);
    // M-i1：就位判定与 quartz-core runtime 同口径（libjli/libjvm dylib），
    // 未就位时返回 RUNTIME_MISSING 让 UI 自动下载（runtime::download_and_install
    // 已平台路由 iOS pack），不再提示手动导入。
    if !jre_root.exists() || !runtime::is_installed(major) {
        return Err(format!("RUNTIME_MISSING:{major}"));
    }

    // plan_json（ObjC 桥 NSJSONSerialization 解析口径）；log_file 供桥 dup2
    // 重定向 JVM stdout/stderr —— 与本文件下方写头的日志同一文件（追加模式）。
    let plan_json = serde_json::json!({
        "jvm_args": plan.jvm_args,
        "classpath": plan.classpath.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>(),
        "main_class": plan.main_class,
        "game_args": plan.game_args,
        "working_dir": plan.working_dir.to_string_lossy(),
        "natives_dir": plan.natives_dir.to_string_lossy(),
        "memory_mb": plan.memory_mb,
        "log_file": log_path.to_string_lossy(),
    })
    .to_string();
    let plan_c = CString::new(plan_json).map_err(|e| format!("plan_json 含 NUL：{e}"))?;
    let root_c = CString::new(jre_root.to_string_lossy().as_ref())
        .map_err(|e| format!("jre_root 含 NUL：{e}"))?;

    // 日志文件头（与 Android :game 模式同格式）
    if let Ok(mut guard) = log_file.lock() {
        if let Some(f) = guard.as_mut() {
            let _ = writeln!(
                f,
                "==== Quartz launch {version_id} (java {}, in-process JLI) ====",
                plan.java_major
            );
            let _ = writeln!(f, "mode: in-process JLI_Launch (iOS, QuartzIosBridge.m)");
            let _ = writeln!(f, "main_class: {}", plan.main_class);
            let _ = writeln!(f, "jre_root: {}", jre_root.display());
            let _ = f.flush();
        }
    }
    let _ = app.emit(
        "launch://log",
        &LaunchLog {
            source: "quartz".into(),
            line: format!(
                "[quartz] 启动模式：iOS 同进程 JLI_Launch（{version_id}，java {}）",
                plan.java_major
            ),
        },
    );

    let rc = unsafe { quartz_ios_launch_game(plan_c.as_ptr(), root_c.as_ptr()) };
    // 诊断信息先读回（launch 失败时 last_error 有原文）
    let diag = last_error_text();
    let _ = app.emit(
        "launch://log",
        &LaunchLog {
            source: "quartz".into(),
            line: format!("[quartz] quartz_ios_launch_game rc={rc} diag={diag}"),
        },
    );

    if rc < 0 {
        // 负数 = 启动器侧错误（Prisma 错误码族）；JLI_Launch 阶段失败即终态。
        // M-i1 崩溃基线：复用 crash 引擎分析（日志全文含 dup2 后的 JVM
        // stdout/stderr + dyld 报错；桥诊断作 launch 尾部）—— 规则库随此引用
        // 进入 iOS 链接（此前 analyze 无调用点被链接器整表剥离）。
        let reason = if diag.is_empty() {
            format!("iOS 启动失败（rc={rc}）")
        } else {
            format!("iOS 启动失败：{diag}")
        };
        let mut analysis_headline: Option<String> = None;
        let mut analysis_severity: Option<String> = None;
        let mut analysis_id: Option<String> = None;
        if quartz_core::settings::load().crash_analysis.unwrap_or(true) {
            let game_log = std::fs::read_to_string(log_path).unwrap_or_default();
            let jit_state = probe_environment()
                .get("jit_state")
                .and_then(|v| v.as_i64())
                .unwrap_or(-1)
                .to_string();
            let log_file_name = log_path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned());
            let extra = [
                ("jre_root", jre_root.to_string_lossy().into_owned()),
                ("jit_state", jit_state),
            ];
            let extra_refs: Vec<(&str, &str)> =
                extra.iter().map(|(a, b)| (*a, b.as_str())).collect();
            let analysis = quartz_core::crash::analyze(
                rc,
                &version_id,
                &game_log,
                &format!("[quartz] quartz_ios_launch_game rc={rc} diag={diag}"),
                &extra_refs,
                log_file_name.as_deref(),
            );
            analysis_headline = Some(analysis.headline.clone());
            analysis_severity = Some(quartz_core::crash::severity_tag(&analysis.severity));
            match quartz_core::crash::write_report(&analysis) {
                Ok(id) => analysis_id = Some(id),
                Err(e) => {
                    let _ = app.emit(
                        "launch://log",
                        &LaunchLog {
                            source: "quartz".into(),
                            line: format!("[quartz] 崩溃报告落盘失败：{e}"),
                        },
                    );
                }
            }
            let _ = app.emit("crash://report", &analysis);
        }
        let _ = app.emit(
            "launch://exit",
            &LaunchExit {
                code: rc,
                version: version_id.clone(),
                log_file: Some(log_path.to_string_lossy().into_owned()),
                log_tail: Some(reason.clone()),
                analysis_headline,
                analysis_severity,
                analysis_id,
            },
        );
        return Err(reason);
    }
    // rc >= 0：JVM 已在独立线程运行（JLI_Launch 返回即启动完成）。
    // M-i0 无渲染链，JVM 进程内生命周期由游戏自驱；M-i1 接 exit 抑制与
    // stdout/stderr 重定向后此处转为等待语义。
    let _ = app.emit(
        "launch://exit",
        &LaunchExit {
            code: 0,
            version: version_id.clone(),
            log_file: Some(log_path.to_string_lossy().into_owned()),
            log_tail: Some(format!(
                "JVM 已启动（M-i0 无渲染链，游戏画面待 M-i2）rc={rc}"
            )),
            analysis_headline: None,
            analysis_severity: None,
            analysis_id: None,
        },
    );
    Ok(())
}

/// iOS JRE pack 根（M-i1 已实装：runtime::download_and_install 平台路由到
/// ios pack，落位路径与 Android 同约定 runtime_dir()/jre{major}）。
///
/// jres 根 = init_storage 注入的统一根（QUARTZ_JRES_ROOT env 与
/// paths::runtime_dir() 双写同步，见 lib.rs init_storage）；iOS 沙盒无 FUSE
/// noexec 约束，dlopen 即可（bin/java 本就不可 exec，装载全走 dylib）。
pub fn jre_root_for(java_major: u32) -> std::path::PathBuf {
    if let Ok(root) = std::env::var("QUARTZ_JRES_ROOT") {
        if !root.trim().is_empty() {
            return Path::new(&root).join(format!("jre{java_major}"));
        }
    }
    quartz_core::paths::runtime_dir().join(format!("jre{java_major}"))
}

/// iOS 端停止游戏：同进程 JVM 无法 SIGKILL（会带走启动器），M-i0 返回未支持；
/// M-i1 接 exit 抑制 + MC 优雅退出通道后实现真停止。
pub fn stop_game() -> Result<bool, String> {
    Ok(false)
}

// ---------------------------------------------------------------------------
// 桥符号锚点（M-i2，链接期需求链收口）
//
// 为什么需要：rustc 产 staticlib 时**不捆绑零引用 rlib 成员**（v0.2.52 首跑
// CI 实锤：ObjC 直连的 quartz_bridge_send_cursor_pos / send_mouse_button
// 缺席 libapp.a → xcodebuild「Undefined symbols for architecture arm64」，
// 最小复现同样成立）。因此 QuartzIosBridge.m 与 MC patched natives（运行时
// dlopen 绑定）消费的全部桥符号必须经本锚点制造确定性引用：
//   ObjC 调锚点（编译期符号需求）→ 锚点成员拉入 final link → 锚点内的
//   函数地址重定位逐符号拉 quartz-bridge 成员 → pojav* / 输入注入全表落地。
// 取地址即引用（`fn as usize`），black_box 防止数组被常量折叠掉重定位；
// 锚点本体在壳层 crate（staticlib 顶层 crate，全部成员必然随包），
// QuartzIosBridge.m 于 launch_game / surface_create 各调一次（幂等，空转）。
// ---------------------------------------------------------------------------
#[no_mangle]
pub extern "C" fn quartz_shell_ios_bridge_anchor() {
    use quartz_bridge::ios_bridge as b;
    std::hint::black_box([
        // pojav* 函数表（MC patched LWJGL/GLFW natives 运行时绑定面）
        b::pojav_init as usize,
        b::pojav_create_context as usize,
        b::pojav_get_current_context as usize,
        b::pojav_make_current as usize,
        b::pojav_swap_buffers as usize,
        b::pojav_swap_interval as usize,
        b::pojav_set_window_hint as usize,
        b::pojav_terminate as usize,
        b::pojav_start_pumping as usize,
        b::pojav_pump_events as usize,
        b::pojav_stop_pumping as usize,
        // iOS Surface 控制面（QuartzIosBridge.m 编译期直连面）
        b::quartz_bridge_ios_set_surface as usize,
        b::quartz_bridge_ios_clear_surface as usize,
        b::quartz_bridge_ios_surface_ready as usize,
        b::quartz_bridge_ios_load_renderer as usize,
        b::quartz_bridge_ios_load_diag as usize,
        b::quartz_bridge_ios_attach_runtime_vm as usize,
        // 输入注入（签名与 Android 完全一致，ObjC touches 直连面）
        b::quartz_bridge_send_cursor_pos as usize,
        b::quartz_bridge_send_mouse_button as usize,
        b::quartz_bridge_send_key as usize,
        b::quartz_bridge_send_char as usize,
        b::quartz_bridge_send_scroll as usize,
        b::quartz_bridge_send_screen_size as usize,
        b::quartz_bridge_is_grabbed as usize,
        b::quartz_bridge_api_version as usize,
        b::quartz_bridge_window_ready as usize,
    ]);
}
