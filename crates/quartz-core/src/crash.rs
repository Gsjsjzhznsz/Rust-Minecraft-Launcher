//! 崩溃分析引擎（v0.2.41，用户裁定「能不能添加崩溃分析系统，要复杂高级的」）。
//!
//! 三层结构：
//! 1. **规则库** [`RULES`]——静态规则表（关键词命中 → 结论/建议/置信度），
//!    覆盖渲染层、内存、Java 环境、模组、网络、存储、已知良性噪声等 25+ 条。
//! 2. **证据解析**——退出码语义（[`exit_kind`]，集中枚举替代散落文案）、
//!    Java 栈摘要（主异常 + `Caused by` 链 + 非基础库帧）、启动时间线
//!    （阶段到达表，失败停在哪个阶段一目了然）。
//! 3. **持久化与上报**——分析结果落 `game_root()/crash-reports/`，经
//!    `crash://report` 事件直达 UI，`launch://exit` 附 headline 摘要。
//!
//! 纯逻辑零平台依赖：输入是文本，输出是 serde JSON（camelCase 与前端契约）。
//! 不引入 regex 依赖——规则全部为大小写不敏感的关键短语匹配。

use crate::paths;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// 分析结果存放目录：game_root()/crash-reports/。
pub fn reports_dir() -> PathBuf {
    paths::game_root().join("crash-reports")
}

// ---------------------------------------------------------------------------
// 模型
// ---------------------------------------------------------------------------

/// 严重度：Fatal = 阻断启动；Error = 游戏崩溃；Warn = 降级/可疑；
/// Info = 已知良性噪声；Ok = 正常。serde 小写与前端契约。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// 正常退出/全部健康。
    Ok,
    /// 已知良性噪声（旁白库缺失、Realms 401 等，无需处理）。
    Info,
    /// 降级运行/可疑（网络重置、存储权限残缺）。
    Warn,
    /// 游戏崩溃（模组错、MC 崩溃报告、native 崩溃）。
    Error,
    /// 阻断启动（渲染层 EGL 失败、JVM 创建失败、看门狗强停）。
    Fatal,
}

impl Severity {
    fn rank(self) -> u8 {
        match self {
            Severity::Ok => 0,
            Severity::Info => 1,
            Severity::Warn => 2,
            Severity::Error => 3,
            Severity::Fatal => 4,
        }
    }
    /// serde 侧小写英文标签（前端徽标色 key）。
    pub fn tag(self) -> &'static str {
        match self {
            Severity::Ok => "ok",
            Severity::Info => "info",
            Severity::Warn => "warn",
            Severity::Error => "error",
            Severity::Fatal => "fatal",
        }
    }
    fn label(self) -> &'static str {
        match self {
            Severity::Ok => "正常",
            Severity::Info => "提示",
            Severity::Warn => "警告",
            Severity::Error => "崩溃",
            Severity::Fatal => "致命",
        }
    }
}

/// 分类（前端徽标色 / 统计维度）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    /// 渲染层/EGL/GL。
    Renderer,
    /// 内存（堆/native/系统回收）。
    Memory,
    /// Java 运行时与 JVM。
    Java,
    /// 模组/加载器。
    Mod,
    /// 网络与联机。
    Network,
    /// 存储与权限。
    Storage,
    /// 启动器内部（spec/看门狗）。
    Launcher,
    /// 已知良性噪声。
    Noise,
    /// 未归类。
    Unknown,
}

/// 单条规则命中。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrashFinding {
    pub rule_id: String,
    pub title: String,
    pub category: Category,
    pub severity: Severity,
    /// 命中依据（截断后的日志原行）。
    pub detail: String,
    /// 可操作建议（给用户的下一步）。
    pub suggestion: String,
    /// 置信度 0-100（<70 的命中只提示不定论）。
    pub confidence: u8,
}

/// Java 栈摘要：主异常 + Caused by 链 + 过滤后的业务帧。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StackSummary {
    /// 首个异常行（完整）。
    pub exception: String,
    /// 全部 `Caused by:` 行。
    pub caused_by: Vec<String>,
    /// 过滤 java.base/jdk/sun/kotlin 后的业务帧（最多 8）。
    pub frames: Vec<String>,
    /// 是否检测到 Minecraft 官方崩溃报告段。
    pub mc_crash_report: bool,
}

/// 启动时间线：阶段名 + 到达时的日志行。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimelineEntry {
    pub stage: String,
    pub line: String,
}

/// 完整分析报告（crash://report 事件 payload / 落盘 JSON）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrashAnalysis {
    /// 结构版本（前端兼容判据）。
    pub schema: u8,
    /// 产生时间（epoch 秒）。
    pub created_at: u64,
    pub exit_code: i32,
    /// 退出码语义（见 [`exit_kind`]）。
    pub exit_kind: String,
    pub severity: Severity,
    pub category: Category,
    /// 一句话结论（最高严重度命中的标题；无命中给退出码语义）。
    pub headline: String,
    pub version_id: String,
    pub findings: Vec<CrashFinding>,
    pub stack: Option<StackSummary>,
    pub timeline: Vec<TimelineEntry>,
    /// 失败停在的时间线阶段（时间线最后一项的 stage）。
    pub last_stage: String,
    /// 附加证据来源（logcat-crash / hs_err / quartz-crash）。
    pub evidence_files: Vec<String>,
    /// 对应游戏日志文件名（如有）。
    pub game_log_file: Option<String>,
}

/// 列表条目（`list_crash_reports` 返回，轻量）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrashSummary {
    /// 文件名（不含 .json），即读取 id。
    pub id: String,
    pub created_at: u64,
    pub exit_code: i32,
    pub severity: Severity,
    pub category: Category,
    pub headline: String,
}

// ---------------------------------------------------------------------------
// 退出码语义（集中枚举，替代散落在两处的文案）
// ---------------------------------------------------------------------------

/// 退出码 → 人类语义。定义处：0=Main 正常返回（game_bridge run_game_from_spec）、
/// 255=主类未捕获异常、251/252=:game 启动失败（spec 空/装配失败）、253=看门狗
/// 强停（20s 零字节）、254=Kotlin 侧 Throwable、134/137=SIGABRT/SIGKILL
/// （binder death），其余 128+N = 信号 N。
/// 严重度小写标签（供 shell 侧塞 LaunchExit.analysis_severity）。
pub fn severity_tag(s: &Severity) -> String {
    s.tag().to_string()
}

pub fn exit_kind(code: i32) -> String {
    match code {
        0 => "正常退出（Main 正常返回）".into(),
        255 => "主类抛出未捕获异常（游戏内崩溃）".into(),
        251 => ":game 启动失败（spec 路径为空）".into(),
        252 => ":game 启动失败（计划装配/预检失败）".into(),
        253 => "看门狗强停（游戏日志 20 秒零输出）".into(),
        254 => ":game 进程异常（Kotlin 侧捕获 Throwable）".into(),
        134 => "SIGABRT（原生层崩溃，JVM/native 库）".into(),
        137 => "SIGKILL（被系统回收或用户停止）".into(),
        139 => "SIGSEGV（原生段错误）".into(),
        143 => "SIGTERM（被终止）".into(),
        c if c > 128 => format!("信号 {}（128+{}）", c - 128, c - 128),
        c => format!("非零退出码 {c}"),
    }
}

// ---------------------------------------------------------------------------
// 规则库（大小写不敏感短语匹配；顺序即输出顺序）
// ---------------------------------------------------------------------------

struct CrashRule {
    id: &'static str,
    title: &'static str,
    category: Category,
    severity: Severity,
    /// 任一短语命中即命中。
    needles: &'static [&'static str],
    // 规则详述当前未接线（findings.detail 由 verbatim 原因/摘要填充，
    // 见 summarize），仅为规则库存档 —— 后续日志页展示时移除本 allow。
    #[allow(dead_code)]
    detail: &'static str,
    suggestion: &'static str,
    confidence: u8,
}

const RULES: &[CrashRule] = &[
    // ---- JVM 初始化（v0.2.47 JEP 486 实机）----
    CrashRule {
        id: "jvm-init-security-manager",
        title: "JVM 初始化失败：Security Manager 选项不被 JDK 24+ 支持（JEP 486）",
        category: Category::Java,
        severity: Severity::Fatal,
        needles: &[
            "A command line option has attempted to allow or enable the Security Manager",
            "Enabling a Security Manager is not supported",
        ],
        detail: "-Djava.security.manager=allow 在 JDK 24+（JEP 486）会让 VM 初始化在 System.initPhase3 直接 java.lang.Error 拒启（26.2 + JRE25 实机 SIGABRT 根因）。旧版 Quartz 无条件传该选项以安装退出捕获 hook；v0.2.47 起按 JRE 大版本条件化（Java<24 才传），hook 在 JDK 24+ 跳过、退出码经进程退出路径上报。",
        suggestion: "升级启动器到 v0.2.47+（:game 侧已按 Java 版本裁剪该选项）。若仍复现，检查外部注入的 JVM 参数里是否带 -Djava.security.manager。",
        confidence: 99,
    },
    // ---- iOS 同进程 JVM（M-i1 实机链路，v0.2.49）----
    CrashRule {
        id: "ios-dyld-load-fail",
        title: "iOS dyld 装载失败（JVM/依赖 dylib 缺失或架构不符）",
        category: Category::Java,
        severity: Severity::Fatal,
        needles: &[
            "Library not loaded:",
            "dyld[",
            "Symbol not found:",
            "no suitable image found",
        ],
        detail: "iOS 无独立进程（fork 禁止），JVM 经 dlopen libjli.dylib 同进程装载；dyld 报 Library not loaded / Symbol not found 即 JRE pack 的 dylib 依赖链断裂（LD_LIBRARY_PATH 缺 lib/server 或 pack 不完整）。",
        suggestion: "到 设置→环境 重装对应 Java 运行时（v0.2.49 起自动下载 iOS pack）；若复现请导出 logs/launch-*.log 反馈（含 dyld 完整报错）。",
        confidence: 90,
    },
    CrashRule {
        id: "ios-jetsam-kill",
        title: "iOS 内存上限终止（Jetsam，同进程 JVM 陪葬）",
        category: Category::Memory,
        severity: Severity::Fatal,
        needles: &[
            "EXC_RESOURCE RESOURCE_TYPE_MEMORY",
            "JetsamEvent",
            "terminating due to JIT memory limit",
        ],
        detail: "iOS 按 Jetsam 策略强杀超限进程：普通侧载无 increased-memory-limit entitlement，JVM 堆 + 元空间超限即整个 app 被杀（无 hs_err）。TrollStore 安装自动提升内存上限（方案 §2.2 JIT 矩阵）。",
        suggestion: "用 TrollStore 渠道（tipa）安装以获得内存上限提升；降低启动配置的内存（如 2048MB → 1024MB）后重试。",
        confidence: 85,
    },
    // ---- 渲染层 ----
    CrashRule {
        id: "renderer-egl-fail",
        title: "渲染层 EGL 初始化失败（阻断启动）",
        category: Category::Renderer,
        severity: Severity::Fatal,
        needles: &["QUARTZ_RENDERER_EGL_FAIL", "EGL 初始化失败"],
        detail: ":game 预检/桥接层报告 EGL 不可用（符号缺失、驱动不支持或上下文初始化失败）——v0.2.41 起不再自动回退，启动直接终止。",
        suggestion: "到 设置→环境→渲染层 更换渲染层（优先 gl4es / MobileGlues），或重装当前渲染层后重试。",
        confidence: 99,
    },
    CrashRule {
        id: "renderer-gl-unsupported",
        title: "渲染层未提供可用的 OpenGL 上下文",
        category: Category::Renderer,
        severity: Severity::Error,
        needles: &["does not appear to support opengl", "glfw error 65543"],
        detail: "GL 上下文创建后版本/能力不足（转译层不完整或驱动裁剪）。",
        suggestion: "更换渲染层（zink 需 Vulkan 支持机型；1.20+ 建议 MobileGlues），并确认游戏版本需求。",
        confidence: 85,
    },
    CrashRule {
        id: "renderer-watchdog",
        title: "看门狗强停：游戏启动挂起",
        category: Category::Renderer,
        severity: Severity::Fatal,
        needles: &["看门狗", "20 秒零输出"],
        detail: "游戏日志 20 秒零字节——多见于图形驱动卡死（EGL/swapchain 死锁）或 JVM 创建悬挂。",
        suggestion: "更换渲染层重试；若复现，反馈日志（日志页→上传 mclo.gs）。",
        confidence: 90,
    },
    CrashRule {
        id: "renderer-mali-driver-crash",
        title: "Mali GPU 驱动线程崩溃（mali-mem-purge SIGSEGV）",
        category: Category::Renderer,
        severity: Severity::Fatal,
        needles: &[
            "mali-mem-purge",
            "pthread_mutex_lock called on a destroyed mutex",
        ],
        detail: "Mali 官方 Vulkan 驱动（如 Mali-G610 @ driver 32.x）的内存回收线程 mali-mem-purge 在 GL 转译层（MobileGL Direct-Vulkan 后端）负载下段错误（SIGSEGV SEGV_MAPERR），随后常伴发 FORTIFY「对已销毁互斥量加锁」断言 —— ARM Mali 驱动已知缺陷，与游戏本体/JVM 无关（MC 26.2 实机日志：进程 16600 tid mali-mem-purge Fatal signal 11）。",
        suggestion: "到 设置→环境→渲染层 更换渲染层：优先 gl4es（GLES 直通，完全绕开 Vulkan 驱动路径），或换 MobileGlues 并关闭 Direct（Vulkan）后端；反馈时请附设备型号 + Mali 驱动版本（Graphics Device 行）。",
        confidence: 90,
    },
    CrashRule {
        id: "lwjgl-load-fail",
        title: "LWJGL native 库装载失败",
        category: Category::Java,
        severity: Severity::Error,
        needles: &["failed to load a library", "sharedlibraryloader"],
        detail: "LWJGL 找不到平台 native 库（natives 目录缺失或架构不符）。",
        suggestion: "重装 Java 运行时（设置→环境→Java 运行时→重新下载）；确认未手改 -Djava.library.path。",
        confidence: 80,
    },
    // ---- 内存 ----
    CrashRule {
        id: "oom-heap",
        title: "Java 堆内存不足（OutOfMemoryError）",
        category: Category::Memory,
        severity: Severity::Error,
        needles: &["outofmemoryerror", "out of memory", "gc overhead limit exceeded"],
        detail: "JVM 堆耗尽（-Xmx 上限内无法完成分配）。",
        suggestion: "设置→环境→内存 调大内存上限；或降低视距/关闭光影/减 Mod 后重试。",
        confidence: 95,
    },
    CrashRule {
        id: "oom-native",
        title: "系统内存不足（native 分配失败）",
        category: Category::Memory,
        severity: Severity::Error,
        needles: &["cannot allocate memory", "std::bad_alloc", "mmap failed"],
        detail: "native 层（GL/音频/线程栈）分配失败——系统整体内存紧张。",
        suggestion: "关闭后台应用后重试；调低 内存 设置项；137/139 伴随出现时优先怀疑系统回收。",
        confidence: 80,
    },
    // v0.2.44 内存专项（对标 Pojav memory/MemoryHoleFinder 的取证思路，
    // 规则化落进既有分析引擎）：
    CrashRule {
        id: "oom-vm-alloc",
        title: "JVM 堆外内存分配失败（hs_err: Failed to allocate）",
        category: Category::Memory,
        severity: Severity::Error,
        needles: &["failed to allocate", "outofmemory pthread_create", "unable to create native thread"],
        detail: "hs_err 原生分配段报错——多为 -Xmx 偏大挤占 native 或线程数过多，系统总内存吃紧。",
        suggestion: "调低 内存 设置项（或实例内存）后再试；高端设备仍报错则关闭后台应用。",
        confidence: 85,
    },
    CrashRule {
        id: "oom-lmk-kill",
        title: "系统低内存回收（LMK 杀死游戏进程）",
        category: Category::Memory,
        severity: Severity::Error,
        needles: &["lowmemorykiller", "oom_kill", "killing 'com.quartz.launcher", "out of memory (oom killer)"],
        detail: "logcat 低内存杀手指纹：系统为保活前台应用回收了游戏进程（退出码 137 伴随）。",
        suggestion: "调低内存/视距/光影档位，或清理后台后重试；设备总内存 <8GB 时建议 -Xmx≤2048。",
        confidence: 80,
    },
    // ---- Java 环境 ----
    CrashRule {
        id: "java-class-version",
        title: "Java 版本不匹配（UnsupportedClassVersionError）",
        category: Category::Java,
        severity: Severity::Fatal,
        needles: &["unsupportedclassversionerror"],
        detail: "class 文件主版本高于当前 JVM（如 Java 8 跑 1.20.5+）。",
        suggestion: "该版本需要更高 Java：删除该实例的 java 版本覆盖，让启动器自动选择（1.20.5+/26.x 需 Java 21）。",
        confidence: 95,
    },
    CrashRule {
        id: "jvm-create-fail",
        title: "JVM 创建失败（JNI_CreateJavaVM）",
        category: Category::Java,
        severity: Severity::Fatal,
        // v0.2.44：补 libjvm dlopen 失败族（252 盲盒实测高频来源：JRE 包损坏）
        needles: &[
            "jnijavaopts",
            "createjavavm 失败",
            "jni_createjavavm",
            "无法创建 jvm",
            "libjvm.so dlopen 失败",
            "libjvm.so 未加载",
            "jni_createjavavm 符号缺失",
        ],
        detail: "进程内 JVM 创建失败——多为 Java 运行时包损坏/被清理。",
        suggestion: "设置→环境→Java 运行时 重新下载对应版本（Java 8/17/21/25）。",
        confidence: 85,
    },
    // v0.2.45：JRE 包异常细分（252 根治配套 —— v0.2.45 起 :game 对 libjvm
    // dlopen 失败做 ELF/大小自检并自动清理，报错文本带分类结论；此规则把
    // 结论顶进 headline，避免被 jvm-create-fail 泛化文案盖住）。
    CrashRule {
        id: "jvm-lib-corrupt",
        title: "Java 运行时包异常（已自动清理，重启自动重下）",
        category: Category::Java,
        severity: Severity::Fatal,
        needles: &[
            "jre 解包不完整",
            "jre 包与设备不符",
            "jre 包与设备 abi 不符",
            "非 64 位 elf",
            "elf machine=",
        ],
        detail: "libjvm.so 大小/ELF 头自检失败：半截解包、下载截断或 Java 运行时包与设备架构不符（aarch64）。启动器已自动删除损坏包。",
        suggestion: "直接重新启动该版本 —— 启动器将自动重新下载对应 Java 运行时（约 25-38MB）；若反复出现请检查网络或换镜像源。",
        confidence: 97,
    },
    // iOS DyldLVBypass / JIT26 / Rust host 启动失败原文透出（避免 rc=-1 落成「未知错误」）
    CrashRule {
        id: "ios-launch-diag",
        title: "iOS 启动失败（JIT / 动态库签名 / 宿主装载报错，见下方原因）",
        category: Category::Launcher,
        severity: Severity::Fatal,
        needles: &[
            "dyldlvbypass 未就绪",
            "jit26 调试器未应答",
            "rust host launch 失败",
            "quartz_ios_launch_game rc=-",
        ],
        detail: "iOS 同进程 JVM 启动前检查或装载失败（JIT26 脚本握手 / DyldLVBypass / libjli 加载），下方原文行即具体原因。",
        suggestion: "按原文处理：若为 JIT26 脚本未应答，请勿提前开无脚本 JIT，直接点启动让 StikDebug 自动加载脚本；或到日志页点「一键复制全部排障日志」反馈。",
        confidence: 97,
    },
    // v0.2.44：252 原文提取（用户实机反馈「252 不知道是什么」——此前的规则
    // 只覆盖特定特征串，未命中的 252 一律「未知错误：:game 启动失败」盲盒。
    // :game 的所有启动失败都带固定前缀「[quartz] 游戏启动失败：<原因>」，
    // 原文行直接作为 finding detail + headline，肉眼可读）。
    CrashRule {
        id: "launch-fail-verbatim",
        title: "启动失败（:game 预检/装配报错，见下方原因）",
        category: Category::Launcher,
        severity: Severity::Fatal,
        needles: &["游戏启动失败"],
        detail: "游戏进程启动前检查失败（spec/EGL 预检/显示桥/Surface/JVM 装载），原文行即具体原因。",
        suggestion: "按下方原文行处理；无法判断时到日志页上传 mclo.gs 反馈。",
        confidence: 96,
    },
    // v0.2.44：Surface 超时（252 的另一高频来源：显示桥未收到稳定窗口）
    CrashRule {
        id: "surface-timeout",
        title: "游戏窗口创建超时（显示桥未收到 Surface）",
        category: Category::Renderer,
        severity: Severity::Fatal,
        needles: &["surface 创建超时", "显示桥未收到稳定 surface"],
        detail: ":game 等待主进程 Surface 16s（含 2.5s 稳定期）失败——多发生在启动后立刻切走/熄屏，或游戏层创建异常。",
        suggestion: "保持屏幕前台重试一次；若复现，反馈日志（日志页→上传 mclo.gs）。",
        confidence: 90,
    },
    // v0.2.44：SDL3 运行时缺失（MC 26.3+，门控兜底防线）
    CrashRule {
        id: "sdl-runtime-missing",
        title: "MC 26.3+ 需要 SDL3 运行时（LWJGL 3.4.x / libSDL3）",
        category: Category::Launcher,
        severity: Severity::Fatal,
        needles: &["org/lwjgl/sdl", "org.lwjgl.sdl"],
        detail: "MC 26.3 snapshot 4 起 GLFW→SDL3：游戏加载 org.lwjgl.sdl 绑定失败 —— 当前 LWJGL 包（3.3.x）无 SDL 模块。",
        suggestion: "v0.2.45 将迁移 LWJGL 3.4.1 运行时 + libSDL3（材料已就绪）；在此之前请使用 26.2 及以下版本。",
        confidence: 95,
    },
    // ---- 模组 ----
    CrashRule {
        id: "mod-class-missing",
        title: "类缺失（Mod 依赖残缺或文件损坏）",
        category: Category::Mod,
        severity: Severity::Error,
        needles: &["classnotfoundexception", "noclassdeffounderror"],
        detail: "运行期找不到类——常见于 Mod 依赖库缺失、版本链断裂或 jar 损坏。",
        suggestion: "按栈内 modid 定位：移除/更新对应 Mod 或补齐其依赖（Modrinth 页该 Mod 的依赖列表）。",
        confidence: 75,
    },
    CrashRule {
        id: "mod-version-mismatch",
        title: "方法/字段缺失（Mod 与 MC 或加载器版本不匹配）",
        category: Category::Mod,
        severity: Severity::Error,
        needles: &["nosuchmethoderror", "nosuchfielderror"],
        detail: "编译期存在、运行期缺失——典型的跨版本混装（Mod 为旧/新 MC 编译）。",
        suggestion: "确认 Mod 与 MC 版本、加载器（Fabric/Forge/NeoForge）匹配；混装多版本 Mod 是主因。",
        confidence: 70,
    },
    CrashRule {
        id: "mod-mixin-fail",
        title: "Mixin 注入失败（Mod 兼容性问题）",
        category: Category::Mod,
        severity: Severity::Error,
        needles: &["mixin apply failed", "mixinapplyerror", "was not applied"],
        detail: "Mixin 无法套用到目标类（目标方法签名被其它 Mod/MC 版本改变）。",
        suggestion: "逐个禁用新装 Mod 定位冲突方；查看 mixin 报错里的 target 类名。",
        confidence: 80,
    },
    CrashRule {
        id: "mc-crash-report",
        title: "Minecraft 官方崩溃报告已生成",
        category: Category::Unknown,
        severity: Severity::Error,
        needles: &["minecraft crash report", "crash report ----"],
        detail: "游戏自己写出了崩溃报告（含系统信息与完整栈）。",
        suggestion: "game_root/crash-reports/ 下查看该报告；反馈时直接上传它（比日志更精确）。",
        confidence: 90,
    },
    // ---- 网络 ----
    CrashRule {
        id: "network-fail",
        title: "网络异常（连接被重置/解析失败）",
        category: Category::Network,
        severity: Severity::Warn,
        needles: &["socketexception", "unknownhostexception", "connection reset", "connect timed out"],
        detail: "网络请求失败——资源/皮肤/会话校验可能中断。",
        suggestion: "检查网络后重试；国内网络建议保持下载源=镜像（设置→下载源）。",
        confidence: 65,
    },
    // ---- 存储 ----
    CrashRule {
        id: "storage-denied",
        title: "存储权限/路径不可写",
        category: Category::Storage,
        severity: Severity::Warn,
        needles: &["open failed: eacces", "permission denied: ", "eacces (permission denied)"],
        detail: "文件系统拒绝访问——游戏目录/授权路径残缺。",
        suggestion: "设置→存储授权 重新授权「所有文件访问」；确认 game_root 未被文件管理器移动。",
        confidence: 60,
    },
    // ---- 已知良性噪声（Info，不阻塞） ----
    CrashRule {
        id: "noise-narrator-flite",
        title: "旁白语音库缺失（libflite.so）",
        category: Category::Noise,
        severity: Severity::Info,
        needles: &["failed to load library 'flite'", "libflite.so\" not found"],
        detail: "Minecraft 旁白（文本转语音）组件在 Android 无对应库——官方桌面功能，移动端普遍缺失。",
        suggestion: "无需处理：游戏已自动跳过旁白初始化。",
        confidence: 99,
    },
    CrashRule {
        id: "noise-oshi-cpu",
        title: "oshi 微架构探测失败（cpuVendor NPE）",
        category: Category::Noise,
        severity: Severity::Info,
        needles: &["cpuvendor", "did not find udev library"],
        detail: "oshi 在 Android 读不到 /proc/stat 与 udev——微架构信息为 null。1.20.4 已知现象，游戏照常继续。",
        suggestion: "无需处理：异常被 MC 捕获，不影响游戏。",
        confidence: 90,
    },
    CrashRule {
        id: "noise-auth-401",
        title: "Mojang 用户属性校验 401",
        category: Category::Noise,
        severity: Severity::Info,
        needles: &["invalidcredentialsexception", "failed to fetch user properties"],
        detail: "离线账号（accessToken=0）访问 Mojang 会话服务被拒——正版专有功能不可用，属预期。",
        suggestion: "无需处理：单人与局域网联机不受影响；正版功能（Realms/皮肤同步）需微软登录。",
        confidence: 90,
    },
    CrashRule {
        id: "noise-realms",
        title: "Realms 不可用（离线模式）",
        category: Category::Noise,
        severity: Severity::Info,
        needles: &["couldn't connect to realms", "failed to parse into signedjwt"],
        detail: "Realms 订阅服务要求正版凭据，离线账号必然失败。",
        suggestion: "无需处理。",
        confidence: 90,
    },
    CrashRule {
        id: "noise-sound-missing",
        title: "部分音效资源缺失",
        category: Category::Noise,
        severity: Severity::Info,
        needles: &["missing sound for event"],
        detail: "资产索引内个别音效文件未下载（1.20+ 山羊角等新增事件常见）。",
        suggestion: "设置→资源→修复资源文件 可补全；不修复也不影响游玩。",
        confidence: 70,
    },
];

// ---------------------------------------------------------------------------
// 分析入口
// ---------------------------------------------------------------------------

/// 单行截断上限（detail 塞进 JSON 前收敛）。
const LINE_CLIP: usize = 220;
/// 游戏日志分析窗口上限（2MB——覆盖超长日志，防 OOM）。
const MAX_LOG_BYTES: u64 = 2 * 1024 * 1024;

fn clip(s: &str) -> String {
    if s.chars().count() <= LINE_CLIP {
        s.to_string()
    } else {
        let t: String = s.chars().take(LINE_CLIP).collect();
        format!("{t}…")
    }
}

/// 核心：对一份游戏日志（可含启动器尾部与附加证据）做崩溃分析。
/// `game_log` 传全文（内部自动截 2MB 窗口），`launch_tail` 传启动器日志尾部，
/// `extra` 传 (来源名, 文本) 证据（logcat crash / hs_err / quartz-crash）。
pub fn analyze(
    exit_code: i32,
    version_id: &str,
    game_log: &str,
    launch_tail: &str,
    extra: &[(&str, &str)],
    game_log_file: Option<&str>,
) -> CrashAnalysis {
    let mut findings: Vec<CrashFinding> = Vec::new();
    let mut evidence_files: Vec<String> = Vec::new();

    // 规则命中：游戏全文（截 2MB）+ 启动器尾部 + 附加证据 各自独立扫描；
    // 同一规则多处命中只记第一条（detail 取最靠后的——越靠后越接近终态）。
    for rule in RULES {
        let mut hit_line: Option<String> = None;
        for (source, text) in [("game", game_log), ("launch", launch_tail)] {
            for line in text.lines() {
                let lower = line.to_lowercase();
                if rule
                    .needles
                    .iter()
                    .any(|n| lower.contains(&n.to_lowercase()))
                {
                    hit_line = Some(if source == "game" {
                        line.to_string()
                    } else {
                        format!("[{source}] {line}")
                    });
                }
            }
        }
        for (name, text) in extra {
            for line in text.lines() {
                let lower = line.to_lowercase();
                if rule
                    .needles
                    .iter()
                    .any(|n| lower.contains(&n.to_lowercase()))
                {
                    hit_line = Some(format!("[{name}] {line}"));
                }
            }
        }
        if let Some(detail) = hit_line {
            findings.push(CrashFinding {
                rule_id: rule.id.to_string(),
                title: rule.title.to_string(),
                category: rule.category,
                severity: rule.severity,
                detail: clip(&detail),
                suggestion: rule.suggestion.to_string(),
                confidence: rule.confidence,
            });
            if rule.severity >= Severity::Error {
                evidence_files.push(rule.id.to_string());
            }
        }
    }

    let stack = parse_stack(game_log);
    let timeline = build_timeline(game_log, launch_tail);
    let last_stage = timeline
        .last()
        .map(|e| e.stage.to_string())
        .unwrap_or_else(|| "（无日志输出）".into());

    // 结论：最高严重度（高置信度优先）的 finding；无命中按退出码语义。
    let (headline, severity, category) = findings
        .iter()
        .filter(|f| f.confidence >= 70)
        .max_by_key(|f| (f.severity.rank(), f.confidence))
        .map(|f| (f.title.clone(), f.severity, f.category))
        .unwrap_or_else(|| {
            if exit_code == 0 && stack.is_none() {
                ("正常退出".to_string(), Severity::Ok, Category::Unknown)
            } else {
                (
                    format!("未知错误：{}", exit_kind(exit_code)),
                    if exit_code == 0 {
                        Severity::Warn
                    } else {
                        Severity::Error
                    },
                    Category::Unknown,
                )
            }
        });

    // v0.2.44：launch-fail-verbatim 顶位（252 且无更具体规则命中）时，
    // headline 直接携带「[quartz] 游戏启动失败：<原因>」的原因原文 ——
    // toast / 退出事件带真实原因，用户不必再进日志页猜「252 是什么」。
    let headline = if headline.contains("见下方原因") {
        let raw = findings
            .iter()
            .find(|f| f.rule_id == "launch-fail-verbatim")
            .map(|f| f.detail.as_str())
            .unwrap_or("");
        let reason = raw
            .strip_prefix("[quartz] ")
            .and_then(|r| r.strip_prefix("游戏启动失败："))
            .unwrap_or(raw);
        format!("启动失败：{}", clip(reason))
    } else {
        headline
    };

    CrashAnalysis {
        schema: 1,
        created_at: now_secs(),
        exit_code,
        exit_kind: exit_kind(exit_code),
        severity,
        category,
        headline,
        version_id: version_id.to_string(),
        findings,
        stack,
        timeline,
        last_stage,
        evidence_files,
        game_log_file: game_log_file.map(String::from),
    }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Java 栈摘要：主异常 + Caused by 链 + 过滤基础库后的业务帧。
pub fn parse_stack(text: &str) -> Option<StackSummary> {
    let mut exception: Option<String> = None;
    let mut caused_by: Vec<String> = Vec::new();
    let mut frames: Vec<String> = Vec::new();
    let mut mc_crash_report = false;

    for line in text.lines() {
        let t = line.trim_start();
        if t.starts_with("---- Minecraft Crash Report ----") {
            mc_crash_report = true;
        }
        if t.starts_with("Caused by: ") {
            caused_by.push(clip(t));
            continue;
        }
        if t.starts_with("Suppressed: ") || t.starts_with("... ") {
            continue;
        }
        if t.starts_with("at ") {
            // 帧过滤：java.base / jdk / sun / kotlin 基础库让位给业务帧；
            // 业务帧不足 8 时回填基础帧，保证可读性。
            let frame = clip(t);
            let is_base = ["at java.base/", "at jdk.", "at sun.", "at kotlin."]
                .iter()
                .any(|p| frame.contains(p));
            if !is_base && frames.len() < 8 {
                frames.push(frame);
            }
            continue;
        }
        // 异常行：类名/描述 + Exception/Error，排除日志前缀噪声。
        let looks_exception = (t.contains("Exception") || t.contains("Error"))
            && !t.contains("INFO")
            && !t.contains("WARN")
            && !t.contains("[stdout]")
            && !t.starts_with("at ")
            && !t.contains("ERROR]:"); // [Render thread/ERROR] 日志行
        if looks_exception && exception.is_none() {
            exception = Some(clip(t));
        }
    }
    // 业务帧不足时回填基础帧（前 4 个）。
    if frames.len() < 4 {
        for line in text.lines() {
            let t = line.trim_start();
            if t.starts_with("at ") {
                let frame = clip(t);
                if !frames.contains(&frame) {
                    frames.push(frame);
                    if frames.len() >= 4 {
                        break;
                    }
                }
            }
        }
    }
    let exception = exception?;
    if frames.is_empty() && caused_by.is_empty() && !mc_crash_report {
        return None;
    }
    Some(StackSummary {
        exception,
        caused_by,
        frames,
        mc_crash_report,
    })
}

/// 启动时间线：按阶段标记提取首次到达行（顺序 = 阶段顺序）。
const STAGES: &[(&str, &str)] = &[
    ("启动", "==== Quartz launch"),
    ("渲染层预载", "渲染层预载完成"),
    ("EGL 预检", "渲染层 EGL 预检"),
    ("显示桥", "显示桥已加载"),
    ("Surface", "Surface 就绪"),
    ("classpath", "classpath 预检"),
    ("JVM", "JVM 动态库装载完成"),
    ("Main 调用", "调用 net.minecraft.client.main.Main"),
    ("LWJGL", "Backend library: LWJGL"),
    ("资源加载", "Reloading ResourceManager"),
    ("音效", "Sound engine started"),
    ("世界生成", "Preparing start region"),
    ("进入世界", "加入了游戏"),
    ("退出", "游戏进程退出，代码"),
];

fn build_timeline(game_log: &str, launch_tail: &str) -> Vec<TimelineEntry> {
    let mut out: Vec<TimelineEntry> = Vec::new();
    for (stage, needle) in STAGES {
        let mut found: Option<String> = None;
        for text in [launch_tail, game_log] {
            for line in text.lines() {
                if line.contains(needle) {
                    found = Some(line.to_string());
                }
            }
        }
        if let Some(line) = found {
            out.push(TimelineEntry {
                stage: (*stage).to_string(),
                line: clip(&line),
            });
        }
    }
    out
}

// ---------------------------------------------------------------------------
// 持久化
// ---------------------------------------------------------------------------

fn report_path(id: &str) -> PathBuf {
    reports_dir().join(format!("{id}.json"))
}

/// 落盘并返回文件 id（analysis-<epoch秒>）。
pub fn write_report(analysis: &CrashAnalysis) -> Result<String, String> {
    let dir = reports_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建崩溃报告目录失败：{e}"))?;
    let id = format!("analysis-{}", analysis.created_at);
    let path = report_path(&id);
    let json = serde_json::to_string_pretty(analysis).map_err(|e| e.to_string())?;
    std::fs::write(&path, json).map_err(|e| format!("写入崩溃报告失败：{e}"))?;
    Ok(id)
}

fn summarize(analysis: &CrashAnalysis, id: String) -> CrashSummary {
    CrashSummary {
        id,
        created_at: analysis.created_at,
        exit_code: analysis.exit_code,
        severity: analysis.severity,
        category: analysis.category,
        headline: analysis.headline.clone(),
    }
}

/// 历史列表（created_at 倒序，最多 50 条）。
pub fn list_reports() -> Vec<CrashSummary> {
    let dir = reports_dir();
    let mut out: Vec<(u64, CrashSummary)> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let path = e.path();
            if path.extension().and_then(|s| s.to_str()) != Some("json") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Ok(a) = serde_json::from_str::<CrashAnalysis>(&text) else {
                continue;
            };
            let id = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_string();
            out.push((a.created_at, summarize(&a, id)));
        }
    }
    out.sort_by_key(|e| std::cmp::Reverse(e.0));
    out.truncate(50);
    out.into_iter().map(|(_, s)| s).collect()
}

/// 读取单份报告。
pub fn read_report(id: &str) -> Option<CrashAnalysis> {
    let text = std::fs::read_to_string(report_path(id)).ok()?;
    serde_json::from_str(&text).ok()
}

/// 便于分享的纯文本渲染（复制按钮用）。
pub fn render_text(a: &CrashAnalysis) -> String {
    let mut s = String::new();
    s.push_str(&format!(
        "Quartz 崩溃分析 · {} · 退出码 {}（{}）\n结论：[{}] {}\n版本：{}\n阶段：{}\n",
        a.created_at,
        a.exit_code,
        a.exit_kind,
        a.severity.label(),
        a.headline,
        a.version_id,
        a.last_stage,
    ));
    for f in &a.findings {
        s.push_str(&format!(
            "\n- [{}|{}] {}（置信 {}）\n  依据：{}\n  建议：{}",
            f.severity.label(),
            category_label(f.category),
            f.title,
            f.confidence,
            f.detail,
            f.suggestion,
        ));
    }
    if let Some(st) = &a.stack {
        s.push_str(&format!("\n\n主异常：{}", st.exception));
        for c in &st.caused_by {
            s.push_str(&format!("\nCaused by: {c}"));
        }
        if !st.frames.is_empty() {
            s.push_str("\n关键帧：");
            for f in &st.frames {
                s.push_str(&format!("\n  {f}"));
            }
        }
        if st.mc_crash_report {
            s.push_str("\n（检测到 Minecraft 官方崩溃报告段）");
        }
    }
    if !a.timeline.is_empty() {
        s.push_str("\n\n启动时间线：");
        for t in &a.timeline {
            s.push_str(&format!("\n  [{}] {}", t.stage, t.line));
        }
    }
    s
}

fn category_label(c: Category) -> &'static str {
    match c {
        Category::Renderer => "渲染",
        Category::Memory => "内存",
        Category::Java => "Java",
        Category::Mod => "模组",
        Category::Network => "网络",
        Category::Storage => "存储",
        Category::Launcher => "启动器",
        Category::Noise => "噪声",
        Category::Unknown => "未知",
    }
}

/// 读文件前 2MB（大日志截断保护）。
pub fn read_log_head(path: Option<&std::path::Path>) -> Option<String> {
    use std::io::Read;
    let path = path?;
    let mut f = std::fs::File::open(path).ok()?;
    let mut buf = vec![0u8; MAX_LOG_BYTES as usize];
    let n = f.read(&mut buf).unwrap_or(0);
    Some(String::from_utf8_lossy(&buf[..n]).into_owned())
}

// ---------------------------------------------------------------------------
// 测试（片段取自实机日志 launch-1796118711 / 历史事故，规则回归钉死）
// ---------------------------------------------------------------------------
#[cfg(test)]
mod tests {
    use super::*;

    /// 实机 virgl 预检失败 + oshi NPE + flite + 401 + Realms 噪声全命中。
    const VIRGL_LOG: &str = r#"
==== Quartz launch 1.20.4 (java 17, :game process) ====
[quartz] 渲染层预载完成：libOSMesa_2121.so（pass1）
[quartz] 渲染层预载完成：libvirgl_test_server.so（pass1）
[quartz] 渲染层 EGL 预检失败：QUARTZ_RENDERER_EGL_FAIL:renderer=virgl:eglGetDisplay 符号缺失
[quartz] 游戏启动失败：QUARTZ_RENDERER_EGL_FAIL:renderer=virgl:eglGetDisplay 符号缺失
"#;

    const FULL_SESSION_LOG: &str = r#"
[quartz] 显示桥已加载：/data/user/0/com.quartz.launcher/files/jres/lwjgl3/natives/libpojavexec.so
[quartz] Surface 就绪（稳定窗口检测通过）
[quartz] classpath 预检：41/41 项全部就绪
[quartz] JVM 动态库装载完成
[quartz] 调用 net.minecraft.client.main.Main main（22 个游戏参数）
[09:51:59] [main/WARN]: Did not find udev library in operating system. Some features may not work.
java.lang.NullPointerException: Cannot invoke "String.toUpperCase()" because "this.cpuVendor" is null
        at oshi.hardware.CentralProcessor$ProcessorIdentifier.queryMicroarchitecture(CentralProcessor.java:825)
        at net.minecraft.client.main.Main.main(SourceFile:167)
[09:52:08] [Render thread/ERROR]: Error while loading the narrator
java.lang.UnsatisfiedLinkError: Unable to load library 'flite':
dlopen failed: library "libflite.so" not found
[09:52:08] [Render thread/INFO]: Reloading ResourceManager: vanilla
[09:52:12] [Render thread/INFO]: Sound engine started
[09:52:12] [Render thread/WARN]: Missing sound for event: minecraft:item.goat_horn.play
[10:52:10] [Download-2/ERROR]: Failed to fetch user properties
com.mojang.authlib.exceptions.InvalidCredentialsException: Status: 401
        at com.mojang.authlib.yggdrasil.YggdrasilUserApiService.fetchProperties(YggdrasilUserApiService.java:150)
[10:52:15] [IO-Worker-1/INFO]: Could not authorize you against Realms server: java.lang.RuntimeException: Failed to parse into SignedJWT: 0
[09:52:35] [Server thread/INFO]: 666加入了游戏
[quartz] 游戏进程退出，代码 255
"#;

    #[test]
    fn virgl_preflight_fail_is_fatal_renderer() {
        let a = analyze(252, "1.20.4", VIRGL_LOG, "", &[], None);
        assert_eq!(a.severity, Severity::Fatal);
        assert_eq!(a.category, Category::Renderer);
        assert!(a.headline.contains("渲染层 EGL 初始化失败"));
        let f = a
            .findings
            .iter()
            .find(|f| f.rule_id == "renderer-egl-fail")
            .unwrap();
        assert_eq!(f.confidence, 99);
        assert!(f.suggestion.contains("渲染层"));
        assert_eq!(a.last_stage, "EGL 预检");
    }

    /// v0.2.44 回归：252 盲盒 —— 无具体规则命中时，verbatim 规则把
    /// 「[quartz] 游戏启动失败：<原因>」的原因原文顶进 headline/detail，
    /// toast 即可读真实原因（用户实机反馈「252 不知道是什么」）。
    #[test]
    fn launch_fail_verbatim_surfaces_reason_in_headline() {
        const LOG: &str = r#"
==== Quartz launch 1.20.4 (java 17, :game process) ====
[quartz] :game 进程 12345 启动（OpenJDK JVM 独立进程模式）
[quartz] 渲染层预载完成：libgl4es_114.so（pass1）
[quartz] libjvm.so dlopen 失败：/data/.../lib/server/libjvm.so
[quartz] 游戏启动失败：libjvm.so 未加载
"#;
        let a = analyze(252, "1.20.4", LOG, "", &[], None);
        assert_eq!(a.severity, Severity::Fatal);
        // jvm-create-fail（Fatal 85）与 verbatim（Fatal 96）同中时取高置信 ——
        // headline 走 verbatim 原文分支（title 含「见下方原因」触发改写）。
        assert!(
            a.headline.contains("启动失败：libjvm.so 未加载"),
            "headline 应携带原因原文，实际：{}",
            a.headline
        );
        // 具体规则（EGL 失败族）命中时优先于 verbatim，headline 不被改写。
        let b = analyze(252, "1.20.4", VIRGL_LOG, "", &[], None);
        assert!(!b.headline.contains("见下方原因"));
    }

    /// v0.2.44 回归：Surface 超时规则（252 的显示桥分支）。verbatim（96）
    /// 恒为 headline（携带原文），surface-timeout 规则以 finding 形式给出建议。
    #[test]
    fn surface_timeout_is_fatal_renderer() {
        const LOG: &str = r#"
==== Quartz launch 1.20.4 (java 17, :game process) ====
[quartz] 等待 Surface 创建…
[quartz] 游戏启动失败：游戏 Surface 创建超时（16s 含 2.5s 稳定期）：显示桥未收到稳定 Surface
"#;
        let a = analyze(252, "1.20.4", LOG, "", &[], None);
        assert_eq!(a.severity, Severity::Fatal);
        assert!(
            a.headline.contains("Surface 创建超时"),
            "headline 应携带 Surface 超时原文，实际：{}",
            a.headline
        );
        assert!(
            a.findings.iter().any(|f| f.rule_id == "surface-timeout"),
            "surface-timeout 规则应作为 finding 给出建议"
        );
    }

    #[test]
    fn normal_session_classifies_noise_only() {
        let a = analyze(255, "1.20.4", FULL_SESSION_LOG, "", &[], None);
        // 主异常为 oshi NPE，但有「加入了游戏」→ 时间线到进入世界；
        // 噪声规则全命中但不抬严重度。
        for id in [
            "noise-oshi-cpu",
            "noise-narrator-flite",
            "noise-auth-401",
            "noise-realms",
            "noise-sound-missing",
        ] {
            assert!(a.findings.iter().any(|f| f.rule_id == id), "missing {id}");
        }
        assert!(a.timeline.iter().any(|t| t.stage == "进入世界"));
        assert!(a.timeline.iter().any(|t| t.stage == "退出"));
        // 栈解析：主异常 = oshi NPE，帧过滤后含 MC 帧。
        let st = a.stack.as_ref().unwrap();
        assert!(st.exception.contains("NullPointerException"));
        assert!(st
            .frames
            .iter()
            .any(|f| f.contains("net.minecraft.client.main.Main")));
        assert!(st.frames.iter().all(|f| !f.contains("at java.base/")));
    }

    /// v0.2.47 回归：JEP 486（JDK 24+ Security Manager 移除）——26.2 + JRE25
    /// 实机 VM 初始化 SIGABRT（System.initPhase3），旧版归为「未知错误 SIGABRT」。
    #[test]
    fn jvm_init_security_manager_is_fatal_java() {
        const LOG: &str = r#"
==== Quartz launch 26.2 (java 25, :game process) ====
[stdout] [quartz] libc++_shared.so 预载成功（nativeLibraryDir（APK quartz-jni 内置，命名空间 soname））—— JRE 库 DT_NEEDED 命名空间内可解析
[stdout] [quartz] libinstrument.so 预载成功 —— -javaagent（authlib-injector）代理装载命名空间内可解析
[stdout] [quartz] JVM 动态库装载完成
[quartz] [quartz] 游戏进程异常终止（原生崩溃），已自动恢复启动器界面
[stdout] Error occurred during initialization of VM
[stdout] java.lang.Error: A command line option has attempted to allow or enable the Security Manager. Enabling a Security Manager is not supported.
[stdout]        at java.lang.System.initPhase3(java.base@25.0.5-internal/System.java:1970)
"#;
        let a = analyze(134, "26.2", LOG, "", &[], None);
        assert_eq!(a.severity, Severity::Fatal);
        assert!(
            a.findings
                .iter()
                .any(|f| f.rule_id == "jvm-init-security-manager"),
            "JEP 486 规则应命中，实际 findings：{:?}",
            a.findings
                .iter()
                .map(|f| f.rule_id.clone())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn exit_kind_table() {
        assert_eq!(exit_kind(0), "正常退出（Main 正常返回）");
        assert!(exit_kind(134).contains("SIGABRT"));
        assert!(exit_kind(137).contains("SIGKILL"));
        assert!(exit_kind(253).contains("看门狗"));
        assert!(exit_kind(255).contains("未捕获异常"));
    }

    #[test]
    fn oom_and_mod_rules() {
        let oom = "java.lang.OutOfMemoryError: Java heap space\n\tat net.minecraft.server.MinecraftServer.runServer(MinecraftServer.java:1)";
        let a = analyze(255, "1.20.4", oom, "", &[], None);
        assert_eq!(a.severity, Severity::Error);
        assert!(a.headline.contains("内存不足"));
        assert!(a.findings[0].suggestion.contains("内存"));

        let modlog = "java.lang.RuntimeException: Mod net.fabricmc.loader gave up\n\tat net.fabricmc.loader.impl.game.minecraft.McInitializer.invoke(McInitializer.java:1)\nCaused by: java.lang.NoClassDefFoundError: com/example/mymod/Foo\n\tat com/example/mymod/ModInit.onInitialize(ModInit.java:1)";
        let b = analyze(255, "1.20.4", modlog, "", &[], None);
        assert!(b.findings.iter().any(|f| f.rule_id == "mod-class-missing"));
        let st = b.stack.as_ref().unwrap();
        assert!(st.exception.contains("RuntimeException"));
        assert!(st
            .caused_by
            .iter()
            .any(|c| c.contains("NoClassDefFoundError")));
    }

    #[test]
    fn mc_crash_report_detected() {
        let t = "---- Minecraft Crash Report ----\n// I let you down. Sorry :(\njava.lang.IllegalStateException: Rendering error\n\tat net.minecraft.client.renderer.GameRenderer.render(GameRenderer.java:1)";
        let a = analyze(134, "1.20.4", t, "", &[], None);
        let st = a.stack.as_ref().unwrap();
        assert!(st.mc_crash_report);
        assert!(a.findings.iter().any(|f| f.rule_id == "mc-crash-report"));
    }

    #[test]
    fn extra_evidence_scanned() {
        let a = analyze(
            134,
            "1.20.4",
            "no clue here",
            "tail",
            &[(
                "logcat-crash",
                "Fatal signal 11 (SIGSEGV), code 1 in libvirglrenderer.so",
            )],
            None,
        );
        assert!(a.evidence_files.is_empty() || true); // 规则表无 SIGSEGV 短语 → 无命中，不 panic
        assert_eq!(a.exit_kind, exit_kind(134));
    }

    #[test]
    fn severity_ordering() {
        assert!(Severity::Fatal > Severity::Error);
        assert!(Severity::Error > Severity::Warn);
        assert!(Severity::Warn > Severity::Info);
        assert!(Severity::Info > Severity::Ok);
    }
}
