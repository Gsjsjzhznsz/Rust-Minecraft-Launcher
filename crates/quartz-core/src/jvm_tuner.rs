//! 原生 JVM 自动调优系统（v0.2.96）。
//!
//! 将原内置插件 `quartz-jvm-tuner`（「JVM 性能调优大师」）收编为启动器核心自动能力：
//! - 默认开启（`jvm_auto_tune = true`，档位 `"auto"`），无需手动安装插件；
//! - 启动时自动探测设备物理内存、CPU 核数、运行平台（iOS/Android/桌面）与目标 Java 主版本，
//!   为 `LaunchPlan` 注入无冲突的低卡顿 GC 参数；
//! - 严格尊重用户自定义 `extra_jvm_args`：若用户已显式指定 GC 或某项 `-XX:` 键，
//!   自动调优会自动跳过冲突项，避免出现 `Multiple garbage collectors selected` 崩溃；
//! - 移动端（iOS/Android）严格禁用 `-XX:+AlwaysPreTouch` 并限制 GC 并发线程数，
//!   防止触发 iOS Jetsam / Android LMK 瞬时 OOM 或抢占渲染线程。

use serde::{Deserialize, Serialize};

/// 支持的调优档位标识。
pub const VALID_PROFILES: [&str; 4] = ["auto", "low_mem", "balanced", "high_fps"];

/// 宿主设备硬件快照（用于自动决策与设置页展示）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HardwareProfile {
    /// 设备物理总内存（MB）；探测失败时返回合理平台默认值。
    pub total_ram_mb: u32,
    /// 可用逻辑 CPU 核心数。
    pub cpu_cores: u32,
    /// 平台标识：`"ios"` / `"android"` / `"macos"` / `"windows"` / `"linux"`。
    pub platform: String,
}

impl HardwareProfile {
    pub fn is_mobile(&self) -> bool {
        self.platform == "ios" || self.platform == "android"
    }
}

/// 设置页实时预览与诊断数据。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JvmTunePreview {
    pub enabled: bool,
    pub profile: String,
    pub resolved_profile: String,
    pub resolved_label: String,
    pub reason: String,
    pub total_ram_mb: u32,
    pub cpu_cores: u32,
    pub platform: String,
    pub memory_mb: u32,
    pub recommended_memory_mb: u32,
    pub java_major: u32,
    pub args: Vec<String>,
}

/// 探测当前设备的物理内存、CPU 核数与平台。
pub fn detect_hardware() -> HardwareProfile {
    let cpu_cores = std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(4)
        .max(1);
    let platform = current_platform().to_string();
    let total_ram_mb = detect_total_ram_mb().unwrap_or_else(|| default_ram_for(&platform));
    HardwareProfile {
        total_ram_mb,
        cpu_cores,
        platform,
    }
}

fn current_platform() -> &'static str {
    #[cfg(target_os = "ios")]
    {
        "ios"
    }
    #[cfg(target_os = "android")]
    {
        "android"
    }
    #[cfg(target_os = "macos")]
    {
        "macos"
    }
    #[cfg(target_os = "windows")]
    {
        "windows"
    }
    #[cfg(not(any(
        target_os = "ios",
        target_os = "android",
        target_os = "macos",
        target_os = "windows"
    )))]
    {
        "linux"
    }
}

fn default_ram_for(platform: &str) -> u32 {
    match platform {
        "ios" => 6144,
        "android" => 6144,
        _ => 8192,
    }
}

fn detect_total_ram_mb() -> Option<u32> {
    #[cfg(any(target_os = "ios", target_os = "macos"))]
    {
        let mut mib: [libc::c_int; 2] = [libc::CTL_HW, libc::HW_MEMSIZE];
        let mut mem_bytes: u64 = 0;
        let mut size = std::mem::size_of::<u64>();
        let rc = unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                2,
                &mut mem_bytes as *mut u64 as *mut libc::c_void,
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        if rc == 0 && mem_bytes > 0 {
            return Some((mem_bytes / (1024 * 1024)).min(u32::MAX as u64) as u32);
        }
        None
    }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        let text = std::fs::read_to_string("/proc/meminfo").ok()?;
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("MemTotal:") {
                let kb: u64 = rest.split_whitespace().next()?.parse().ok()?;
                if kb > 0 {
                    return Some((kb / 1024).min(u32::MAX as u64) as u32);
                }
            }
        }
        None
    }
    #[cfg(not(any(
        target_os = "ios",
        target_os = "macos",
        target_os = "linux",
        target_os = "android"
    )))]
    {
        None
    }
}

/// 归一化档位字符串（非法值回退为 `"auto"`）。
pub fn normalize_profile(profile: &str) -> &'static str {
    match profile.trim() {
        "low_mem" => "low_mem",
        "balanced" => "balanced",
        "high_fps" => "high_fps",
        _ => "auto",
    }
}

/// 按设备硬件与平台计算安全的推荐堆内存（MB）。
pub fn recommended_memory_mb(hw: &HardwareProfile) -> u32 {
    match hw.platform.as_str() {
        // iOS 受 Jetsam 严格限制：单进程物理内存过高会直接被系统终止。
        "ios" => match hw.total_ram_mb {
            0..=3072 => 1024,
            3073..=4096 => 1280,
            4097..=6144 => 1536,
            6145..=8192 => 2048,
            _ => 3072,
        },
        "android" => match hw.total_ram_mb {
            0..=4096 => 1280,
            4097..=6144 => 1792,
            6145..=8192 => 2560,
            8193..=12288 => 3072,
            _ => 4096,
        },
        _ => match hw.total_ram_mb {
            0..=4096 => 1536,
            4097..=8192 => 3072,
            8193..=16384 => 4096,
            _ => 6144,
        },
    }
}

/// 解析最终生效的调优档位及可读说明。
pub fn resolve_profile(
    requested: &str,
    hw: &HardwareProfile,
    memory_mb: u32,
) -> (&'static str, &'static str, String) {
    match normalize_profile(requested) {
        "low_mem" => (
            "low_mem",
            "低内存防闪退",
            "手动指定低内存策略：紧凑 G1GC 区域与低停顿目标，降低内存峰值与闪退风险".into(),
        ),
        "balanced" => (
            "balanced",
            "均衡低卡顿",
            "手动指定均衡策略：G1GC 配合字符串去重与并行引用处理，兼顾帧率与流畅度".into(),
        ),
        "high_fps" => (
            "high_fps",
            "高帧率低停顿",
            if hw.is_mobile() {
                "手动指定高帧率策略（移动端安全模式：已自动规避 AlwaysPreTouch 防 OOM）".into()
            } else {
                "手动指定高帧率策略：大内存低停顿 GC 调优（Java 21+ 桌面大内存自动启用分代 ZGC）".into()
            },
        ),
        _ => {
            if hw.is_mobile() {
                if memory_mb <= 1536 || hw.total_ram_mb <= 4096 {
                    (
                        "low_mem",
                        "低内存防闪退（自动）",
                        format!(
                            "检测到{}设备（{} MB 内存，分配 {} MB），自动启用低内存紧凑 G1GC 防止系统强杀",
                            platform_label(&hw.platform),
                            hw.total_ram_mb,
                            memory_mb
                        ),
                    )
                } else {
                    (
                        "balanced",
                        "均衡低卡顿（自动）",
                        format!(
                            "检测到{}设备（{} MB 内存 / {} 核，分配 {} MB），自动启用移动端均衡 G1GC 并限制 GC 并发线程",
                            platform_label(&hw.platform),
                            hw.total_ram_mb,
                            hw.cpu_cores,
                            memory_mb
                        ),
                    )
                }
            } else if memory_mb <= 1536 || hw.total_ram_mb <= 4096 {
                (
                    "low_mem",
                    "低内存防闪退（自动）",
                    format!(
                        "检测到当前分配内存较小（{} MB / 设备 {} MB），自动启用低内存紧凑 G1GC",
                        memory_mb, hw.total_ram_mb
                    ),
                )
            } else if memory_mb >= 4096 && hw.total_ram_mb >= 12288 {
                (
                    "high_fps",
                    "高帧率低停顿（自动）",
                    format!(
                        "检测到桌面大内存环境（{} MB / 分配 {} MB），自动启用高帧率低停顿策略",
                        hw.total_ram_mb, memory_mb
                    ),
                )
            } else {
                (
                    "balanced",
                    "均衡低卡顿（自动）",
                    format!(
                        "检测到{}环境（{} MB 内存 / {} 核，分配 {} MB），自动启用均衡 G1GC",
                        platform_label(&hw.platform),
                        hw.total_ram_mb,
                        hw.cpu_cores,
                        memory_mb
                    ),
                )
            }
        }
    }
}

fn platform_label(p: &str) -> &'static str {
    match p {
        "ios" => "iOS",
        "android" => "Android",
        "macos" => "macOS",
        "windows" => "Windows",
        _ => "Linux",
    }
}

/// 生成原始候选调优参数（不含冲突过滤）。
pub fn build_tuned_args(
    resolved_profile: &str,
    hw: &HardwareProfile,
    memory_mb: u32,
    java_major: u32,
) -> Vec<String> {
    let mut args: Vec<String> = Vec::new();
    let parallel_gc = (hw.cpu_cores / 2).clamp(2, 4);
    let conc_gc = (parallel_gc / 2).clamp(1, 2);

    // iOS OpenJDK 8（MC 1.12.2 / Forge 1.12.2 等）在 iOS 26+ TXM -XX:+MirrorMappedCodeCache 下：
    // 1. G1GC 的 G1ParCopyClosure::do_oop_work 会写 RX CodeCache 触发 SIGBUS；
    // 2. 多线程 ParallelGC + C2 编译会在双映射 128m CodeCache 与 safepoint 阶段卡死或耗尽 CodeCache；
    // 因此使用单线程 SerialGC + C1-only (TieredStopAtLevel=1)，既避免 SIGBUS 也避免 Forge 启动/运行卡死。
    if hw.platform == "ios" && java_major <= 8 {
        args.push("-XX:+UseSerialGC".into());
        args.push("-XX:TieredStopAtLevel=1".into());
        args.push("-XX:-UsePerfData".into());
        args.push("-XX:+OptimizeStringConcat".into());
        return args;
    }

    // Java 21+ 桌面大内存高帧率档：优先使用分代 ZGC（极低停顿）。
    if resolved_profile == "high_fps" && !hw.is_mobile() && java_major >= 21 && memory_mb >= 4096 {
        args.push("-XX:+UseZGC".into());
        args.push("-XX:+ZGenerational".into());
        args.push("-XX:+AlwaysPreTouch".into());
        return args;
    }

    // G1NewSizePercent / G1MaxNewSizePercent 在 OpenJDK 8/17/21 属实验项，
    // 解锁项必须位于所有实验项之前。
    args.push("-XX:+UnlockExperimentalVMOptions".into());
    args.push("-XX:+UseG1GC".into());

    args.push("-XX:+DisableExplicitGC".into());
    match resolved_profile {
        "low_mem" => {
            let region = if memory_mb <= 1536 { "4M" } else { "8M" };
            args.push("-XX:MaxGCPauseMillis=25".into());
            args.push("-XX:G1NewSizePercent=20".into());
            args.push("-XX:G1MaxNewSizePercent=30".into());
            args.push("-XX:G1ReservePercent=15".into());
            args.push(format!("-XX:G1HeapRegionSize={region}"));
            args.push("-XX:InitiatingHeapOccupancyPercent=25".into());
            args.push("-XX:+ParallelRefProcEnabled".into());
            if !hw.is_mobile() {
                args.push("-XX:+UseStringDeduplication".into());
            }
        }
        "high_fps" => {
            let region = if hw.is_mobile() || memory_mb <= 3072 {
                "8M"
            } else {
                "32M"
            };
            args.push("-XX:MaxGCPauseMillis=20".into());
            args.push("-XX:G1NewSizePercent=30".into());
            args.push("-XX:G1MaxNewSizePercent=40".into());
            args.push("-XX:G1ReservePercent=20".into());
            args.push(format!("-XX:G1HeapRegionSize={region}"));
            args.push("-XX:InitiatingHeapOccupancyPercent=15".into());
            args.push("-XX:+ParallelRefProcEnabled".into());
            if !hw.is_mobile() {
                args.push("-XX:+UseStringDeduplication".into());
                args.push("-XX:+AlwaysPreTouch".into());
            }
        }
        _ => {
            // balanced
            let region = if hw.is_mobile() || memory_mb <= 3072 {
                "8M"
            } else {
                "32M"
            };
            args.push("-XX:MaxGCPauseMillis=25".into());
            args.push("-XX:G1NewSizePercent=25".into());
            args.push("-XX:G1MaxNewSizePercent=35".into());
            args.push("-XX:G1ReservePercent=20".into());
            args.push(format!("-XX:G1HeapRegionSize={region}"));
            args.push("-XX:InitiatingHeapOccupancyPercent=20".into());
            args.push("-XX:+ParallelRefProcEnabled".into());
            args.push("-XX:+UseStringDeduplication".into());
        }
    }

    if hw.is_mobile() {
        args.push("-XX:-UsePerfData".into());
        args.push(format!("-XX:ParallelGCThreads={parallel_gc}"));
        args.push(format!("-XX:ConcGCThreads={conc_gc}"));
    }

    if java_major <= 8 {
        args.push("-XX:+OptimizeStringConcat".into());
        args.push("-XX:+UseCodeCacheFlushing".into());
    }

    args
}

/// 判断参数列表中是否已指定任意 GC 选择器。
pub fn has_gc_selector(args: &[String]) -> bool {
    args.iter().any(|a| is_gc_selector(a))
}

fn is_gc_selector(arg: &str) -> bool {
    matches!(
        arg.trim(),
        "-XX:+UseG1GC"
            | "-XX:+UseZGC"
            | "-XX:+UseShenandoahGC"
            | "-XX:+UseParallelGC"
            | "-XX:+UseParallelOldGC"
            | "-XX:+UseSerialGC"
            | "-XX:+UseConcMarkSweepGC"
    )
}

fn is_gc_tuning_flag(arg: &str) -> bool {
    let t = arg.trim();
    is_gc_selector(t)
        || t.starts_with("-XX:G1")
        || t.starts_with("-XX:MaxGCPauseMillis=")
        || t.starts_with("-XX:InitiatingHeapOccupancyPercent=")
        || t.starts_with("-XX:ParallelGCThreads=")
        || t.starts_with("-XX:ConcGCThreads=")
        || t == "-XX:+ZGenerational"
        || t == "-XX:+ParallelRefProcEnabled"
        || t == "-XX:+UseStringDeduplication"
        || t == "-XX:+UnlockExperimentalVMOptions"
}

fn flag_key(arg: &str) -> String {
    let t = arg.trim();
    if let Some(rest) = t.strip_prefix("-XX:") {
        if let Some(name) = rest.strip_prefix('+').or_else(|| rest.strip_prefix('-')) {
            return format!("-XX:{name}");
        }
        if let Some((k, _)) = rest.split_once('=') {
            return format!("-XX:{k}");
        }
        return t.to_string();
    }
    if let Some(rest) = t.strip_prefix("-D") {
        if let Some((k, _)) = rest.split_once('=') {
            return format!("-D{k}");
        }
    }
    t.to_string()
}

/// 过滤掉与 `existing_args` 或 `user_args` 冲突的候选参数。
pub fn filter_non_conflicting(
    candidates: Vec<String>,
    existing_args: &[String],
    user_args: &[String],
) -> Vec<String> {
    let user_has_gc = has_gc_selector(existing_args) || has_gc_selector(user_args);
    let mut occupied: std::collections::HashSet<String> = std::collections::HashSet::new();
    for a in existing_args.iter().chain(user_args.iter()) {
        occupied.insert(flag_key(a));
    }

    candidates
        .into_iter()
        .filter(|cand| {
            if user_has_gc && is_gc_tuning_flag(cand) {
                return false;
            }
            let key = flag_key(cand);
            !occupied.contains(&key)
        })
        .collect()
}

/// 启动管线入口：根据当前设置与目标版本参数，计算应注入的自动调优 JVM 参数。
pub fn tune_jvm_args(
    enabled: bool,
    profile: &str,
    memory_mb: u32,
    java_major: u32,
    existing_args: &[String],
    user_args: &[String],
) -> Vec<String> {
    if !enabled {
        return Vec::new();
    }
    let hw = detect_hardware();
    let (resolved, _, _) = resolve_profile(profile, &hw, memory_mb);
    let raw = build_tuned_args(resolved, &hw, memory_mb, java_major);
    filter_non_conflicting(raw, existing_args, user_args)
}

/// 生成设置页实时预览信息。
pub fn preview(
    enabled: bool,
    profile: &str,
    memory_mb: u32,
    java_major: u32,
    user_args: &[String],
) -> JvmTunePreview {
    let hw = detect_hardware();
    let norm_profile = normalize_profile(profile).to_string();
    let (resolved_profile, resolved_label, reason) = resolve_profile(&norm_profile, &hw, memory_mb);
    let args = if enabled {
        let raw = build_tuned_args(resolved_profile, &hw, memory_mb, java_major);
        filter_non_conflicting(raw, &[], user_args)
    } else {
        Vec::new()
    };
    JvmTunePreview {
        enabled,
        profile: norm_profile,
        resolved_profile: resolved_profile.to_string(),
        resolved_label: resolved_label.to_string(),
        reason,
        total_ram_mb: hw.total_ram_mb,
        cpu_cores: hw.cpu_cores,
        platform: hw.platform.clone(),
        memory_mb,
        recommended_memory_mb: recommended_memory_mb(&hw),
        java_major,
        args,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hw(platform: &str, ram: u32, cores: u32) -> HardwareProfile {
        HardwareProfile {
            total_ram_mb: ram,
            cpu_cores: cores,
            platform: platform.into(),
        }
    }

    #[test]
    fn ios_never_gets_always_pretouch_and_caps_gc_threads() {
        let dev = hw("ios", 6144, 6);
        for prof in ["low_mem", "balanced", "high_fps"] {
            let args = build_tuned_args(prof, &dev, 2048, 17);
            assert!(
                !args.iter().any(|a| a.contains("AlwaysPreTouch")),
                "iOS must not use AlwaysPreTouch in profile {prof}"
            );
            assert!(args.iter().any(|a| a == "-XX:+UnlockExperimentalVMOptions"));
            assert!(args.iter().any(|a| a == "-XX:+UseG1GC"));
            assert!(args.iter().any(|a| a.starts_with("-XX:ParallelGCThreads=")));
            assert!(args.iter().any(|a| a.starts_with("-XX:ConcGCThreads=")));
        }
    }

    #[test]
    fn auto_profile_adapts_to_mobile_and_desktop() {
        let ios_4g = hw("ios", 4096, 6);
        assert_eq!(resolve_profile("auto", &ios_4g, 1280).0, "low_mem");

        let ios_8g = hw("ios", 8192, 6);
        assert_eq!(resolve_profile("auto", &ios_8g, 2048).0, "balanced");

        let desk_16g = hw("macos", 16384, 10);
        assert_eq!(resolve_profile("auto", &desk_16g, 4096).0, "high_fps");
        let args = build_tuned_args("high_fps", &desk_16g, 4096, 21);
        assert!(args.contains(&"-XX:+UseZGC".to_string()));
        assert!(args.contains(&"-XX:+ZGenerational".to_string()));
    }

    #[test]
    fn java8_gets_code_cache_flushing_and_string_concat() {
        let dev = hw("android", 6144, 6);
        let args = build_tuned_args("balanced", &dev, 1536, 8);
        assert!(args.contains(&"-XX:+OptimizeStringConcat".to_string()));
        assert!(args.contains(&"-XX:+UseCodeCacheFlushing".to_string()));
    }

    #[test]
    fn ios_java8_uses_serial_gc_and_c1_for_txm_safety() {
        let dev = hw("ios", 6144, 6);
        for prof in ["low_mem", "balanced", "high_fps"] {
            let args = build_tuned_args(prof, &dev, 1024, 8);
            assert!(args.contains(&"-XX:+UseSerialGC".to_string()));
            assert!(args.contains(&"-XX:TieredStopAtLevel=1".to_string()));
            assert!(args.contains(&"-XX:+OptimizeStringConcat".to_string()));
            assert!(!args.iter().any(|a| a.contains("UseParallelGC")));
            assert!(!args.iter().any(|a| a.contains("UseG1GC") || a.starts_with("-XX:G1")));
            assert!(!args.iter().any(|a| a.contains("UseCodeCacheFlushing")));
        }
    }

    #[test]
    fn user_gc_override_skips_auto_gc_flags() {
        let dev = hw("linux", 16384, 8);
        let raw = build_tuned_args("balanced", &dev, 4096, 17);
        let user = vec!["-XX:+UseShenandoahGC".to_string()];
        let filtered = filter_non_conflicting(raw, &[], &user);
        assert!(
            !filtered.iter().any(|a| a.contains("UseG1GC") || a.contains("G1NewSizePercent")),
            "GC tuning flags should be skipped when user specifies a GC: {filtered:?}"
        );
    }

    #[test]
    fn user_flag_key_override_wins() {
        let dev = hw("ios", 8192, 6);
        let raw = build_tuned_args("balanced", &dev, 2048, 17);
        let user = vec!["-XX:MaxGCPauseMillis=80".to_string()];
        let filtered = filter_non_conflicting(raw, &[], &user);
        assert!(!filtered.iter().any(|a| a.starts_with("-XX:MaxGCPauseMillis=")));
        assert!(filtered.contains(&"-XX:+UseG1GC".to_string()));
    }

    #[test]
    fn recommended_memory_respects_ios_jetsam_headroom() {
        assert_eq!(recommended_memory_mb(&hw("ios", 4096, 6)), 1280);
        assert_eq!(recommended_memory_mb(&hw("ios", 6144, 6)), 1536);
        assert_eq!(recommended_memory_mb(&hw("ios", 8192, 6)), 2048);
        assert_eq!(recommended_memory_mb(&hw("macos", 16384, 10)), 4096);
    }
}
