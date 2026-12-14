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
    // v0.2.53 JIT 门禁 + 内存解除（参考 Prisma PLJITGate/ame141/ame173）
    fn quartz_ios_ensure_jit_ready(
        timeout_seconds: c_int,
        out_buf: *mut c_char,
        out_len: c_int,
    ) -> c_int;
    fn quartz_ios_raise_jetsam_limit(limit_mb: c_int) -> c_int;
    // v0.2.55：连续 VA 预检（Prisma validateVirtualMemorySpace 同款，ObjC 侧实现）
    fn quartz_ios_validate_va_space(mb: c_int) -> c_int;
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
        // v0.2.53：JIT 真就绪态 + 权限/内存面透传（UI 状态牌数据源）
        "jit_enabled": p.get("jit_enabled").cloned().unwrap_or(serde_json::json!(false)),
        "is_trollstore": p.get("is_trollstore").cloned().unwrap_or(serde_json::json!(false)),
        "has_memorystatus_ent": p.get("has_memorystatus_ent").cloned().unwrap_or(serde_json::json!(false)),
        "has_increased_mem_ent": p.get("has_increased_mem_ent").cloned().unwrap_or(serde_json::json!(false)),
        // v0.2.55：Pre-Init 权限快照透传（装机日志可判「权限根本没签上」）
        "has_no_sandbox_ent": p.get("has_no_sandbox_ent").cloned().unwrap_or(serde_json::json!(false)),
        "has_dynamic_codesigning_ent": p.get("has_dynamic_codesigning_ent").cloned().unwrap_or(serde_json::json!(false)),
        "has_extended_va_ent": p.get("has_extended_va_ent").cloned().unwrap_or(serde_json::json!(false)),
        "phys_mem_mb": p.get("phys_mem_mb").cloned().unwrap_or(serde_json::json!(0)),
        "safe_heap_ceiling_mb": p.get("safe_heap_ceiling_mb").cloned().unwrap_or(serde_json::json!(0)),
    })
}

// ---------------------------------------------------------------------------
// v0.2.53 JIT 门禁 + 内存解除（参考 Prisma-Minecraft-iOS-Launcher2
// PLJITGate.m / utils.m ame141+ame173+ame223，同口径移植到 Rust 壳层）
// ---------------------------------------------------------------------------

/// -Xmx 参数归一：jvmops 已保证唯一出现，以解析后的安全值原位替换。
fn set_xmx_arg(args: &mut Vec<String>, mb: u32) {
    let new = format!("-Xmx{mb}M");
    match args.iter().position(|a| a.starts_with("-Xmx")) {
        Some(i) => args[i] = new,
        None => args.insert(0, new),
    }
}

/// iOS 内存解析（Prisma ame141 + ame173 + ame223 三合同一口径）：
/// 实例配置优先 → 无配置回退自动比例（有 memorystatus / increased-memory-limit
/// 权限 0.5，否则 0.25）→ 256MB 下限 → 有 memorystatus 权限走「jetsam 限额自抬
/// 到 mem+1024MB + 堆不钳」；无权限钳到安全堆顶（os_proc_available_memory +
/// phys_footprint 权威口径，ObjC 侧 quartz_ios_safe_heap_ceiling_mb）。
/// 返回解析后的 -Xmx 值；决策全程 launch://log 留痕。
fn resolve_memory_ios(configured_mb: u32, app: &tauri::AppHandle) -> u32 {
    let p = probe_environment();
    let geti = |k: &str| p.get(k).and_then(|v| v.as_i64()).unwrap_or(0);
    let getb = |k: &str| p.get(k).and_then(|v| v.as_bool()).unwrap_or(false);
    let phys = geti("phys_mem_mb").max(1024) as u32;
    let ceiling = geti("safe_heap_ceiling_mb");
    let has_ms = getb("has_memorystatus_ent");
    let has_iml = getb("has_increased_mem_ent");

    let mut mem: i64 = if configured_mb > 0 {
        configured_mb as i64
    } else {
        let ratio = if has_ms || has_iml { 0.5 } else { 0.25 };
        ((phys as f64) * ratio).round() as i64
    };
    if mem < 256 {
        mem = 256;
    }

    // ---- v0.2.55：连续 VA 预检 + 512MB 步进降档（Prisma
    //      validateVirtualMemorySpace 同款；两渠道统一 —— jetsam 限额与
    //      -Xmx 必须同源，降档后的 mem 再喂限额）：M 系设备 VA 总额有限
    //      （extended-virtual-addressing 未授权约 27GB），大滑条下 JVM
    //      地址空间预留失败会「永远停在主页」，启动前压到实际可预留档位
    //      （下限 1024MB；1024 也不可行仍尝试启动 —— 崩溃分析可取回诊断）。----
    if mem > 1024 {
        let orig = mem;
        while mem > 1024 && unsafe { quartz_ios_validate_va_space(mem as c_int) } != 1 {
            mem -= 512;
        }
        if mem != orig {
            let _ = app.emit(
                "launch://log",
                &LaunchLog {
                    source: "quartz".into(),
                    line: format!(
                        "[quartz] VA 预检：{orig}MB 连续地址空间不可预留，-Xmx 降档 -> {mem}MB（512MB 步进，Prisma validateVirtualMemorySpace 口径）"
                    ),
                },
            );
        }
    }
    if unsafe { quartz_ios_validate_va_space(1024) } != 1 {
        let _ = app.emit(
            "launch://log",
            &LaunchLog {
                source: "quartz".into(),
                line: "[quartz] VA 预检：1024MB 亦不可预留（缺 increased-memory-limit / extended-virtual-addressing 授权？仍尝试启动）".into(),
            },
        );
    }

    if has_ms {
        // TrollStore/越狱渠道：jetsam 限额可自改 —— 提到 mem + 1024MB（ame223
        // 口径），堆不做钳制（钳制会把用户手动调大的实例内存压回未抬升口径）。
        let rc = unsafe { quartz_ios_raise_jetsam_limit((mem + 1024) as c_int) };
        let _ = app.emit(
            "launch://log",
            &LaunchLog {
                source: "quartz".into(),
                line: format!(
                    "[quartz] 内存解除：jetsam 限额 -> {}MB（mem {}MB + 原生预留 1024MB，memorystatus rc={rc}）；-Xmx={mem}MB（不钳制）",
                    mem + 1024,
                    mem
                ),
            },
        );
        return mem as u32;
    }
    if ceiling > 0 && mem > ceiling {
        let _ = app.emit(
            "launch://log",
            &LaunchLog {
                source: "quartz".into(),
                line: format!(
                    "[quartz] 内存 {mem}MB 超过 Jetsam 安全堆顶 {ceiling}MB（os_proc_available_memory+footprint 口径），启动前钳制（实例设置保留）"
                ),
            },
        );
        mem = ceiling;
    }

    // ---- v0.2.56 动态堆上限（Prisma ame141 语义，quartz-bridge ios_bridge
    // 移植）：os_proc_available_memory（ jetsam 剩余字节）与物理内存/2 取
    // 小、减 384MB 非堆预留、clamp 256..8192（saturating 防溢出）。仅收口
    // 不放大：动态值更小时才收口并留痕（[quartz-ios] 动态堆上限行）；
    // has_ms 抬升路径在上方提前 return，不经过此处 —— v0.2.53「jetsam
    // 抬升不钳堆」语义保留。这就是任务口径的 -Xmx 源头动态化。
    if let Some((dyn_mb, avail, phys)) = quartz_bridge::ios_bridge::ios_dynamic_heap() {
        if (dyn_mb as i64) < mem {
            let _ = app.emit(
                "launch://log",
                &LaunchLog {
                    source: "quartz".into(),
                    line: format!(
                        "[quartz-ios] 动态堆上限 -Xmx{dyn_mb}M（可用 {avail}M / 物理 {phys}M，参照 Prisma ame141 语义）"
                    ),
                },
            );
            mem = dyn_mb as i64;
        }
    }
    mem.max(256) as u32
}

/// JIT 门禁（Prisma PLJITGate invokeAfterJITEnabled 的壳层对位）：就绪快路径
/// 直通；未开启时 ObjC 侧分发开启工具深链（auto：TrollStore → apple-magnifier://，
/// iOS>=17.4 → stikjit://，旧版 → sidestore://）+ 后台断言 + 120s 有界等待环
///（挂起间隙不计预算）。超时返回 Err（UI 走既有错误通道；逐阶段经 launch://log
/// 可见）。JVM 与启动器同进程 —— 无 JIT 时 HotSpot 无法分配可执行页，启动必败，
/// 故这是 iOS 启动链的硬前提而非可选项。
fn ensure_jit_ios(app: &tauri::AppHandle) -> Result<(), String> {
    let p = probe_environment();
    if p.get("jit_enabled")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        let _ = app.emit(
            "launch://log",
            &LaunchLog {
                source: "quartz".into(),
                line: "[quartz] JIT 已就绪（entitlement 快路径 / CS_DEBUGGED 已置位）".into(),
            },
        );
        return Ok(());
    }
    let _ = app.emit(
        "launch://log",
        &LaunchLog {
            source: "quartz".into(),
            line: "[quartz] JIT 未开启：分发开启工具深链（stikjit/apple-magnifier/sidestore auto 口径）并等待，最长 120s（切回启动器即续链）…".into(),
        },
    );
    let mut buf = vec![0i8; 2048];
    let rc = unsafe { quartz_ios_ensure_jit_ready(120, buf.as_mut_ptr() as *mut c_char, 2048) };
    let text = unsafe { std::ffi::CStr::from_ptr(buf.as_ptr() as *const c_char) }
        .to_string_lossy()
        .to_string();
    let _ = app.emit(
        "launch://log",
        &LaunchLog {
            source: "quartz".into(),
            line: format!("[quartz] JIT 门禁结果 rc={rc} {text}"),
        },
    );
    if rc != 1 {
        return Err(format!(
            "JIT_TIMEOUT: JIT 未能开启（开启工具未安装/未接管？）。请安装 StikJIT 或 SideStore 后重试；TrollStore 渠道请更新 TrollStore 后重试。门禁详情：{text}"
        ));
    }
    Ok(())
}

/// 同进程启动（launch_game 的 iOS 分支）。
///
/// 参数与 game_bridge::launch_via_game_process 对齐（同一调用点分流）；
/// 事件契约相同：launch://log 逐行 / launch://exit 终态。
#[allow(clippy::too_many_arguments)]
pub fn launch_in_process(
    version_id: String,
    mut plan: crate::jvmops::LaunchPlan,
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

    // ---- v0.2.53 内存解除（-Xmx 与 jetsam 限额同源，错配 = 启动即 SIGKILL）----
    let resolved_mem = resolve_memory_ios(plan.memory_mb, &app);
    // v0.2.56：resolved_mem 已在 resolve_memory_ios 尾部叠加动态堆上限
    //（Prisma ame141 口径，见该函数尾部注释）；set_xmx_arg 对既有 "-Xmx"
    // 参数原位替换（quartz-core jvmops 保证唯一出现），无则插入队首 ——
    // 替换/插入语义与既有 -Xmx 处理逻辑对齐，动态值即最终值。
    set_xmx_arg(&mut plan.jvm_args, resolved_mem);

    // ---- v0.2.53 JIT 门禁（同进程 JVM 无 JIT 必败，硬前提）----
    ensure_jit_ios(&app)?;

    // ---- v0.2.56 JIT 门禁最终快照（Prisma 实测口径：JVM dlsym pJLI_Launch
    // 同进程启动，必须在 JLI_Launch 前探测并告警；csops 只读 CS_DEBUGGED，
    // 不自己打标志 —— 授予只能来自外部调试器附加）----
    // 状态行双通道：stderr（quartz-bridge ios_bridge 日志机制）+
    // launch://log（本壳层启动日志通道），同字符串便于日志 grep。
    // 未解锁不阻塞启动：上方 ensure_jit_ios 深链门禁已尽力开启，此处
    // 如实记录遗留状态（不阻塞 = Prisma 同款非硬门禁语义）。
    let jit_line = quartz_bridge::ios_bridge::ios_jit_status_line();
    let _ = app.emit(
        "launch://log",
        &LaunchLog {
            source: "quartz".into(),
            line: jit_line.into(),
        },
    );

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

/// iOS JRE pack 根（v0.2.59 单源化）。
///
/// 平台说明（保留）：iOS 沙盒无 FUSE noexec 约束，dlopen 即可（bin/java
/// 本就不可 exec，装载全走 dylib）；落位路径与 Android 同约定
/// runtime_dir()/jre{major}，bundle 命中时为 <bundle>/jres/jre{major}。
///
/// v0.2.59：整个解析收敛到 [`runtime::install_dir`] 单源 —— 其内部 bundle
/// 优先（随包签名 JRE：运行期下载的 dylib 无签名，AMFI 必拒）→ 注入的
/// runtime_dir。废弃 QUARTZ_JRES_ROOT env 直读 —— 双源漂移正是嵌套路径
/// 事故面（env 链与 runtime_dir 链各自 join 出不同根，污染树即由此落盘）；
/// init_storage 仍注入该 env 仅供 quartz-bridge 渲染器基目录等既有消费点，
/// 不再作为 JRE 路径源。
pub fn jre_root_for(java_major: u32) -> std::path::PathBuf {
    quartz_core::runtime::install_dir(java_major)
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

// Q5 only. Resolve the same Java 17 root as launch_game and reuse Quartz's
// iOS pack selection, download checks and installer. Never bundle a runtime.
#[no_mangle]
pub extern "C" fn quartz_q5_prepare_java() {
    extern "C" {
        fn quartz_q5_java_ready(root: *const c_char, error: *const c_char);
    }
    tauri::async_runtime::spawn(async move {
        let result: Result<_, String> = async {
            if !runtime::is_installed(17) {
                crate::check_download_floor(&crate::paths::runtime_dir())?;
                let (tx, mut rx) = tokio::sync::mpsc::channel(32);
                tokio::spawn(async move { while rx.recv().await.is_some() {} });
                runtime::download_and_install(&crate::meta::http_client(), 17, crate::host_arch(), tx)
                    .await
                    .map_err(|e| e.to_string())?;
            }
            if !runtime::is_installed(17) {
                return Err("Java 17 incomplete".into());
            }
            CString::new(jre_root_for(17).to_string_lossy().as_bytes()).map_err(|e| e.to_string())
        }
        .await;
        // Callback copies either string synchronously before dispatching.
        match result {
            Ok(path) => unsafe { quartz_q5_java_ready(path.as_ptr(), std::ptr::null()) },
            Err(msg) => {
                let error = CString::new(msg.replace('\0', " ")).unwrap_or_default();
                unsafe { quartz_q5_java_ready(std::ptr::null(), error.as_ptr()) };
            }
        }
    });
}
