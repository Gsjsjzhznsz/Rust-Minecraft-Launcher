//! 跨平台统一游戏启动管线（iOS / Android / Desktop 100% 共享纯 Rust 实现）。
//!
//! 设计原则：
//! - **核心完全一致**：账号校验、模组扫描、缺失资产校验/修复、版本继承链解析、
//!   实例与版本隔离目录解析、渲染器环境变量、JVM/游戏参数装配、退出后崩溃分析，
//!   全部收敛于本模块，绝不由 Kotlin 或 Objective-C 各自重写一套；
//! - **平台限制显式建模**：通过 [`PlatformLimits`] 明确声明各操作系统的真实边界
//!   （例如 iOS 进程内 JVM / JIT 门控 / 不可 SIGKILL；Android 独立 Service 进程 /
//!   Vulkan Turnip），让两端跑同一套代码，仅在真实系统限制处分支。

use crate::events::EventSink;
use quartz_core::auth::AccountKind;
use quartz_core::game::launch_flow::{self, LaunchFlowReport, LaunchStep, StepResult};
use quartz_core::{crash, instance, jvmops, meta, paths, renderers, runtime, settings};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;

/// 操作系统级真实限制清单（单一事实源，供两端 UI 与壳层统一读取）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlatformLimits {
    /// `"ios"` | `"android"` | `"desktop"`
    pub platform: &'static str,
    pub arch: &'static str,
    /// `"in_process_jvm"` | `"isolated_service_process"` | `"child_process"`
    pub process_model: &'static str,
    /// `"metal_layer"` | `"android_surface_view"` | `"native_window"`
    pub surface_backend: &'static str,
    /// iOS 需 JIT 就绪才能运行 HotSpot/Zero 之外的高性能模式。
    pub requires_jit: bool,
    /// 进程内 JVM 无法安全 SIGKILL（会连带杀掉主进程）。
    pub can_force_kill_game: bool,
    /// iOS AMFI 要求 dylib 必须携带有效签名（随包内置或预签包）。
    pub requires_signed_jre: bool,
    /// Android 支持 Vulkan Turnip 驱动注入。
    pub supports_vulkan_turnip: bool,
    /// 移动端使用移植版 LWJGL 桥接，桌面端使用官方 Mojang natives。
    pub uses_ported_lwjgl: bool,
    /// 给前端/诊断展示的平台差异说明。
    pub notes: Vec<&'static str>,
}

/// 返回当前编译目标平台的真实系统限制声明。
pub fn platform_limits() -> PlatformLimits {
    #[cfg(target_os = "ios")]
    {
        PlatformLimits {
            platform: "ios",
            arch: std::env::consts::ARCH,
            process_model: "in_process_jvm",
            surface_backend: "metal_layer",
            requires_jit: true,
            can_force_kill_game: false,
            requires_signed_jre: true,
            supports_vulkan_turnip: false,
            uses_ported_lwjgl: true,
            notes: vec![
                "iOS 禁止 fork 子进程，JVM 运行于同进程内，退出需在游戏内关闭或重启应用",
                "iOS 启动游戏前需要 JIT 就绪（StikJIT / SideJITServer / 调试器附加）",
                "iOS AMFI 校验所有动态库签名，JRE 与渲染器需使用随包内置或预签名包",
            ],
        }
    }
    #[cfg(target_os = "android")]
    {
        PlatformLimits {
            platform: "android",
            arch: std::env::consts::ARCH,
            process_model: "isolated_service_process",
            surface_backend: "android_surface_view",
            requires_jit: false,
            can_force_kill_game: true,
            requires_signed_jre: false,
            supports_vulkan_turnip: true,
            uses_ported_lwjgl: true,
            notes: vec![
                "Android 游戏运行于独立进程（GameService），支持安全强停且崩溃不连带启动器",
                "Android 渲染器与 JRE 运行时下载到应用私有可执行目录，规避 FUSE noexec 限制",
            ],
        }
    }
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        PlatformLimits {
            platform: "desktop",
            arch: std::env::consts::ARCH,
            process_model: "child_process",
            surface_backend: "native_window",
            requires_jit: false,
            can_force_kill_game: true,
            requires_signed_jre: false,
            supports_vulkan_turnip: false,
            uses_ported_lwjgl: false,
            notes: vec!["桌面端以独立子进程启动 JVM，直接使用系统原生 OpenGL/GLFW 窗口"],
        }
    }
}

/// 统一启动参数（iOS / Android / Desktop 契约一致）。
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchOptions {
    pub version: String,
    #[serde(default, alias = "instance_id")]
    pub instance_id: Option<String>,
    #[serde(default, alias = "quick_play_server")]
    pub quick_play_server: Option<String>,
    /// 为 true 时在构造启动计划前自动补齐缺失的 assets 文件。
    #[serde(default, alias = "verify_and_repair")]
    pub verify_and_repair: bool,
    #[serde(default, alias = "window_width")]
    pub window_width: Option<u32>,
    #[serde(default, alias = "window_height")]
    pub window_height: Option<u32>,
    #[serde(default, alias = "skin_server_url")]
    pub skin_server_url: Option<String>,
    #[serde(default, alias = "lwjgl_classes_jar")]
    pub lwjgl_classes_jar: Option<String>,
    /// iOS Jetsam 权威安全堆顶（由 os_proc_available_memory 传入，启用 jetsamGuard 时自动钳制）。
    #[serde(default, alias = "safe_heap_ceiling_mb")]
    pub safe_heap_ceiling_mb: Option<u32>,
}

/// 启动前体检报告（不执行实际启动，供 UI 展示就绪状态与缺失项）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreflightReport {
    pub ready: bool,
    pub version_id: String,
    pub jar_version: Option<String>,
    pub java_major: u32,
    pub jre_installed: bool,
    pub client_jar_exists: bool,
    pub renderer: String,
    pub renderer_installed: bool,
    pub working_dir: PathBuf,
    pub memory_mb: u32,
    pub account_step: StepResult,
    pub mod_scan: StepResult,
    pub missing_assets: Option<u64>,
    pub blockers: Vec<String>,
    pub warnings: Vec<String>,
    pub limits: PlatformLimits,
}

/// 跨平台统一启动规格（纯 Rust 产出，平台壳层只需按此启动 JVM 即可，禁止重写逻辑）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchSpec {
    pub version_id: String,
    pub jar_version: String,
    pub instance_id: Option<String>,
    pub working_dir: PathBuf,
    pub java_major: u32,
    pub jre_root: PathBuf,
    pub renderer: String,
    pub renderer_env: Vec<(String, String)>,
    pub jvm_args: Vec<String>,
    pub classpath: Vec<PathBuf>,
    pub main_class: String,
    pub game_args: Vec<String>,
    pub log_file: PathBuf,
    pub flow: LaunchFlowReport,
    pub limits: PlatformLimits,
    pub warnings: Vec<String>,
}

impl LaunchSpec {
    /// 转换为宿主执行层（iOS `quartz_ios_launch_game` / Android `game_bridge`）
    /// 直接消费的扁平 JSON 契约。
    pub fn to_host_plan_json(&self) -> Value {
        json!({
            "version_id": self.version_id,
            "jar_version": self.jar_version,
            "jvm_args": self.jvm_args,
            "classpath": self.classpath.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>(),
            "main_class": self.main_class,
            "game_args": self.game_args,
            "working_dir": self.working_dir.to_string_lossy(),
            "log_file": self.log_file.to_string_lossy(),
            "java_major": self.java_major,
            "jre_root": self.jre_root.to_string_lossy(),
            "renderer": self.renderer,
            "renderer_env": self.renderer_env,
        })
    }
}

/// 统一解析工作目录、内存与渲染器：
/// 优先级：显式实例 > 全局 `version_isolation` > 全局 `.minecraft`。
fn resolve_runtime_context(
    version_id: &str,
    instance_id: Option<&str>,
) -> Result<(PathBuf, u32, String), String> {
    let cfg = settings::load();
    let inst_id = instance_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or(cfg.selected_instance.as_deref());

    let global_iso = cfg.version_isolation.unwrap_or(false);
    if let Some(id) = inst_id {
        let store = crate::instances::store();
        if let Some(inst) = store.get(id).map_err(|e| e.to_string())? {
            let renderer = inst.renderer.unwrap_or_else(renderers::active);
            let dir = paths::resolve_game_dir(Some(id), global_iso);
            return Ok((
                dir,
                inst.memory_mb.clamp(512, 8192),
                renderer,
            ));
        }
        // 仅当调用方显式指定了不存在的 instance_id 时报错；全局配置悬挂则回退默认目录。
        if instance_id.is_some() {
            return Err(format!("实例不存在：{id}"));
        }
    }

    let dir = paths::resolve_game_dir(Some(version_id), global_iso);
    let memory = cfg.memory_mb.unwrap_or(2048).clamp(512, 8192);
    let renderer = renderers::active();
    Ok((dir, memory, renderer))
}

fn renderer_ready(id: &str) -> bool {
    if cfg!(target_os = "ios") {
        renderers::ios_renderer_available(id)
    } else if cfg!(target_os = "android") {
        renderers::is_installed(id)
    } else {
        true
    }
}

/// 跨平台统一启动体检（纯只读，无副作用）。
pub fn preflight(opts: &LaunchOptions) -> PreflightReport {
    let limits = platform_limits();
    let version_id = opts.version.trim().to_string();
    let mut blockers: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();

    if version_id.is_empty() {
        blockers.push("版本号不能为空".into());
    }

    // 1. 账号体检
    let account = quartz_core::auth::active_account().ok().flatten();
    let account_step = launch_flow::verify_account(account.as_ref());
    if !account_step.ok {
        blockers.push(format!("账号未就绪：{}", account_step.detail));
    } else if let Some(acc) = &account {
        if acc.kind == AccountKind::Authlib && !quartz_core::auth::authlib::injector_jar().exists()
        {
            blockers.push("外置登录需要 authlib-injector.jar，请先下载".into());
        }
    }

    // 2. 工作目录、内存与渲染器
    let (working_dir, memory_mb, renderer) =
        match resolve_runtime_context(&version_id, opts.instance_id.as_deref()) {
            Ok(v) => v,
            Err(e) => {
                blockers.push(e);
                (
                    paths::minecraft_dir(),
                    settings::load().memory_mb.unwrap_or(2048).clamp(512, 8192),
                    renderers::active(),
                )
            }
        };

    // 3. 模组扫描
    let mod_scan = launch_flow::scan_mods(&working_dir.join("mods"));
    if mod_scan.flags.iter().any(|f| f == "sodium-like") && limits.uses_ported_lwjgl {
        warnings.push("检测到 Sodium/Rubidium 类性能模组，请确保选用支持 OpenGL 3.2+ 的渲染器".into());
    }

    // 4. 版本继承链、client jar 与 Java 版本
    let (jar_version, java_major, client_jar_exists) = match meta::resolve_version_chain(&version_id)
    {
        Ok(resolved) => {
            let jar_path = paths::versions_dir()
                .join(&resolved.jar_version)
                .join(format!("{}.jar", resolved.jar_version));
            let exists = jar_path.is_file();
            if !exists {
                blockers.push(format!("版本 {} 的 client jar 缺失，请先下载", resolved.jar_version));
            }
            let major = quartz_core::runtime::normalize_java_major(
                resolved
                    .version
                    .java_version
                    .as_ref()
                    .map(|j| j.major_version)
                    .unwrap_or(17),
            );
            (Some(resolved.jar_version), major, exists)
        }
        Err(e) => {
            blockers.push(format!("版本元数据不可用：{e}"));
            (None, 17, false)
        }
    };

    // 5. JRE 与渲染器就绪度
    let jre_installed = runtime::is_installed(java_major);
    if !jre_installed {
        if limits.uses_ported_lwjgl {
            blockers.push(format!("缺少 Java {java_major} 运行时，请先安装"));
        } else {
            warnings.push(format!(
                "内置 Java {java_major} 未安装，桌面端将回退尝试系统 PATH 中的 java"
            ));
        }
    }

    let renderer_installed = renderer_ready(&renderer);
    if !renderer_installed && limits.uses_ported_lwjgl {
        warnings.push(format!("当前渲染器「{renderer}」尚未安装，启动前请先下载"));
    }

    // 6. 缺失资产快扫
    let missing_assets = instance::count_missing_assets(&version_id)
        .ok()
        .map(|s| s.missing);
    if let Some(m) = missing_assets {
        if m > 0 {
            warnings.push(format!("检测到 {m} 个缺失资产文件，可在启动时自动修复"));
        }
    }

    PreflightReport {
        ready: blockers.is_empty(),
        version_id,
        jar_version,
        java_major,
        jre_installed,
        client_jar_exists,
        renderer,
        renderer_installed,
        working_dir,
        memory_mb,
        account_step,
        mod_scan,
        missing_assets,
        blockers,
        warnings,
        limits,
    }
}

/// 跨平台统一启动准备：执行四步 `launch_flow` 并生成完整 [`LaunchSpec`]。
pub async fn prepare(opts: &LaunchOptions, sink: &dyn EventSink) -> Result<LaunchSpec, String> {
    let version_id = opts.version.trim();
    if version_id.is_empty() {
        return Err("版本号不能为空".into());
    }

    let limits = platform_limits();
    let mut steps: Vec<StepResult> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();

    // ① VerifyAccount
    let account = quartz_core::auth::active_account()
        .map_err(|e| e.to_string())?;
    let acc_step = launch_flow::verify_account(account.as_ref());
    sink.emit("launch://step", serde_json::to_value(&acc_step).unwrap_or(Value::Null));
    if !acc_step.ok {
        return Err(format!("尚未登录或账号无效：{}", acc_step.detail));
    }
    let account = account.expect("verified account exists");
    steps.push(acc_step);

    if account.kind == AccountKind::Authlib && !quartz_core::auth::authlib::injector_jar().exists()
    {
        return Err("外置登录账号需要 authlib-injector.jar，请先在账号设置中下载".into());
    }

    // 解析实例 / 版本隔离目录 / 内存 / 渲染器
    let (working_dir, raw_memory_mb, raw_renderer) =
        resolve_runtime_context(version_id, opts.instance_id.as_deref())?;
    std::fs::create_dir_all(&working_dir).map_err(|e| e.to_string())?;

    // iOS 深度适配（Prisma 2 方案）：自动渲染器解析、Jetsam 堆顶钳制与 AFK 限帧解锁
    let ios_cfg = crate::ios::load();
    let renderer = if cfg!(target_os = "ios") && (raw_renderer == "auto" || raw_renderer.is_empty())
    {
        crate::ios::resolve_auto_renderer(version_id).to_string()
    } else {
        raw_renderer
    };
    let (memory_mb, jetsam_warn) = crate::ios::clamp_memory_for_jetsam(
        raw_memory_mb,
        opts.safe_heap_ceiling_mb,
        ios_cfg.jetsam_guard,
    );
    if let Some(w) = jetsam_warn {
        warnings.push(w);
    }
    if cfg!(target_os = "ios") && ios_cfg.unlock_afk_fps {
        let _ = crate::ios::patch_options_txt_afk_fps(&working_dir);
    }

    // ② ScanMods
    let mod_step = launch_flow::scan_mods(&working_dir.join("mods"));
    sink.emit("launch://step", serde_json::to_value(&mod_step).unwrap_or(Value::Null));
    if mod_step.flags.iter().any(|f| f == "sodium-like") && limits.uses_ported_lwjgl {
        warnings.push("检测到 Sodium/Rubidium 类性能模组，请确认当前渲染器兼容 OpenGL 3.2+".into());
    }
    steps.push(mod_step);

    // ③ VerifyAndRepair（按需自动补齐缺失资产）
    let repair_step = if opts.verify_and_repair {
        let client = meta::http_client();
        let task_id = format!("launch-repair-{version_id}");
        match launch_flow::verify_and_repair(&client, version_id, &task_id).await {
            Ok(st) => st,
            Err(e) => {
                warnings.push(format!("资产自动修复未完成（继续启动）：{e}"));
                StepResult {
                    step: LaunchStep::VerifyAndRepair,
                    ok: true,
                    detail: format!("跳过修复：{e}"),
                    count: 0,
                    flags: vec![],
                }
            }
        }
    } else {
        match instance::count_missing_assets(version_id) {
            Ok(st) => StepResult {
                step: LaunchStep::VerifyAndRepair,
                ok: true,
                detail: if st.missing == 0 {
                    format!("资产完整（{} 个对象）", st.total)
                } else {
                    warnings.push(format!("存在 {} 个缺失资产文件", st.missing));
                    format!("存在 {} 个缺失资产文件（未开启自动修复）", st.missing)
                },
                count: st.missing as u64,
                flags: vec![],
            },
            Err(_) => StepResult {
                step: LaunchStep::VerifyAndRepair,
                ok: true,
                detail: "无资产索引（跳过）".into(),
                count: 0,
                flags: vec![],
            },
        }
    };
    sink.emit(
        "launch://step",
        serde_json::to_value(&repair_step).unwrap_or(Value::Null),
    );
    steps.push(repair_step);

    // ④ 装配完整 LaunchPlan（版本链 + 规则过滤 + extra_jvm_args + authlib + 渲染器环境）
    let resolved = meta::resolve_version_chain(version_id).map_err(|e| e.to_string())?;
    let version = resolved.version;
    let jar_path = paths::versions_dir()
        .join(&resolved.jar_version)
        .join(format!("{}.jar", resolved.jar_version));
    if !jar_path.is_file() {
        return Err(format!(
            "版本 {} 的 client jar 缺失，请先下载",
            resolved.jar_version
        ));
    }
    let java_major = quartz_core::runtime::normalize_java_major(
        version
            .java_version
            .as_ref()
            .map(|j| j.major_version)
            .unwrap_or(17),
    );
    let ctx = instance::standard_rules_ctx();
    let allowed: Vec<&quartz_core::model::Library> = version
        .libraries
        .iter()
        .filter(|l| meta::library_allowed(l, &ctx))
        .collect();

    let window = match (opts.window_width, opts.window_height) {
        (Some(w), Some(h)) if w > 0 && h > 0 => Some((w, h)),
        _ => None,
    };
    let lwjgl_jar = opts
        .lwjgl_classes_jar
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from);
    let java_path = if !limits.uses_ported_lwjgl && runtime::is_installed(java_major) {
        Some(runtime::java_bin(java_major))
    } else {
        None
    };

    let mut plan = jvmops::build_launch_plan(&jvmops::PlanInputs {
        ctx: &ctx,
        version: &version,
        allowed_libs: &allowed,
        libraries_root: &paths::libraries_dir(),
        natives_root: &paths::minecraft_dir().join("natives"),
        assets_root: &paths::assets_dir(),
        versions_root: &paths::versions_dir(),
        client_jar_path: Some(jar_path),
        instance_dir: &working_dir,
        account: &account,
        memory_mb,
        java_major,
        java_path,
        window,
        lwjgl_classes_jar: lwjgl_jar,
        quick_play_server: opts.quick_play_server.clone(),
        skin_server_url: opts.skin_server_url.clone(),
    })
    .map_err(|e| e.to_string())?;

    // 合并用户在 settings 中配置的 extra_jvm_args（去重，跨平台完全一致）
    let cfg = settings::load();
    for arg in cfg.extra_jvm_args {
        if !plan.jvm_args.contains(&arg) {
            plan.jvm_args.push(arg);
        }
    }

    let jre_root = runtime::install_dir(java_major);
    let mut renderer_env = renderers::launch_env(&renderer);
    // 跨平台 FSR 1.0 + RCAS + 分辨率缩放 + MobileGL 后端（Android & iOS 均生效）
    let gfx_cfg = crate::graphics::load();
    renderer_env.extend(crate::graphics::build_graphics_launch_env(&gfx_cfg, &renderer));
    if cfg!(target_os = "ios") {
        renderer_env.extend(crate::ios::build_ios_launch_env(&ios_cfg, &renderer));
    }
    std::fs::create_dir_all(paths::logs_dir()).ok();
    let log_file = paths::logs_dir().join(format!(
        "launch-{}.log",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    ));

    let launch_step = StepResult {
        step: LaunchStep::Launch,
        ok: true,
        detail: format!("已生成启动计划（Java {java_major} / {memory_mb}MB / {renderer}）"),
        count: plan.classpath.len() as u64,
        flags: vec![],
    };
    sink.emit(
        "launch://step",
        serde_json::to_value(&launch_step).unwrap_or(Value::Null),
    );
    steps.push(launch_step);

    let flow = LaunchFlowReport {
        version: version_id.to_string(),
        ok: true,
        steps,
    };

    Ok(LaunchSpec {
        version_id: version_id.to_string(),
        jar_version: resolved.jar_version,
        instance_id: opts.instance_id.clone(),
        working_dir: plan.working_dir,
        java_major,
        jre_root,
        renderer,
        renderer_env,
        jvm_args: plan.jvm_args,
        classpath: plan.classpath,
        main_class: plan.main_class,
        game_args: plan.game_args,
        log_file,
        flow,
        limits,
        warnings,
    })
}

/// 跨平台统一退出后崩溃分析（iOS 与 Android 游戏退出后调用同一套 Rust 规则引擎）。
pub fn analyze_exit(
    exit_code: i32,
    version_id: &str,
    log_file: Option<&str>,
    sink: &dyn EventSink,
) -> Result<Value, String> {
    let game_log = log_file
        .and_then(|p| std::fs::read_to_string(p).ok())
        .unwrap_or_default();
    let analysis = crash::analyze(exit_code, version_id, &game_log, "", &[], log_file);
    let rendered = crash::render_text(&analysis);
    let report_id = if settings::load().crash_analysis.unwrap_or(true) {
        crash::write_report(&analysis).ok()
    } else {
        None
    };

    let mut val = serde_json::to_value(&analysis).map_err(|e| e.to_string())?;
    if let Some(obj) = val.as_object_mut() {
        obj.insert("renderedText".into(), Value::String(rendered));
        obj.insert(
            "reportId".into(),
            report_id.map(Value::String).unwrap_or(Value::Null),
        );
    }
    sink.emit("crash://report", val.clone());
    Ok(val)
}
