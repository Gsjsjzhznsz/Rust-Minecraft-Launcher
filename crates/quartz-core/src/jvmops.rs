//! JVM 编排：把「实例 + 版本 JSON + 过滤后的库 + 账号」装配成一次可执行的启动计划。
//!
//! 产物 `LaunchPlan` 是 UI / FFI / 各平台 HAL 的统一契约：
//! - 桌面端：HAL 用子进程执行（java_path + jvm_args + classpath + main_class + game_args）；
//! - 移动端（Android/iOS/鸿蒙）：JVM 进程内启动，jvm_args/classpath/game_args
//!   原样交给宿主壳层的 `JNI_CreateJavaVM` 封装层。
//!
//! 本模块是纯函数装配，不做 IO；测试全部离线可跑。

use crate::auth::Account;
use crate::error::Result;
use crate::meta;
use crate::model::{ArgEntry, ArgValue, Library, VersionJson};
use crate::rules::RuntimeCtx;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// 平台 natives classifier 的候选顺序（先架构特定，再通用）。
pub fn natives_classifier_candidates(ctx: &RuntimeCtx) -> Vec<String> {
    match ctx.os.as_str() {
        "windows" => {
            if ctx.arch == "arm64" {
                vec!["natives-windows-arm64".into(), "natives-windows".into()]
            } else {
                vec!["natives-windows".into()]
            }
        }
        "osx" => {
            if ctx.arch == "arm64" {
                vec!["natives-macos-arm64".into(), "natives-macos".into()]
            } else {
                vec!["natives-macos".into()]
            }
        }
        "linux" => {
            if ctx.arch == "arm64" {
                vec!["natives-linux-arm64".into(), "natives-linux".into()]
            } else {
                vec!["natives-linux".into()]
            }
        }
        // Android/iOS/鸿蒙：natives 由移植版 LWJGL 的 so/dylib 提供，
        // 不走 Mojang natives 通道。
        _ => Vec::new(),
    }
}

/// 从库列表挑出当前上下文的 natives artifact。
pub fn select_native_artifacts<'a>(
    libs: &[&'a Library],
    ctx: &RuntimeCtx,
) -> Vec<(&'a Library, crate::model::Artifact)> {
    let candidates = natives_classifier_candidates(ctx);
    let mut out = Vec::new();
    for lib in libs {
        let Some(dl) = &lib.downloads else { continue };
        let Some(classifiers) = &dl.classifiers else {
            continue;
        };
        if let Some(c) = candidates.iter().find(|c| classifiers.contains_key(*c)) {
            if let Some(a) = classifiers.get(c) {
                out.push((*lib, a.clone()));
            }
        }
    }
    out
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchPlan {
    /// 桌面端子进程模式使用；移动端为 None（进程内 JVM）。
    pub java_path: Option<PathBuf>,
    pub jvm_args: Vec<String>,
    pub classpath: Vec<PathBuf>,
    pub main_class: String,
    pub game_args: Vec<String>,
    pub natives_dir: PathBuf,
    pub working_dir: PathBuf,
    pub memory_mb: u32,
    pub java_major: u32,
    pub assets_index_name: Option<String>,
}

/// 装配输入。
pub struct PlanInputs<'a> {
    pub ctx: &'a RuntimeCtx,
    pub version: &'a VersionJson,
    /// 已通过 rules 过滤的库（meta::collect_library_tasks 使用同一批）。
    pub allowed_libs: &'a [&'a Library],
    pub libraries_root: &'a Path,
    pub natives_root: &'a Path,
    pub assets_root: &'a Path,
    pub versions_root: &'a Path,
    /// client jar 路径（inheritsFrom 链解析后指向基版本 jar；None = versions/<id>/<id>.jar）。
    pub client_jar_path: Option<PathBuf>,
    pub instance_dir: &'a Path,
    pub account: &'a Account,
    pub memory_mb: u32,
    pub java_major: u32,
    pub java_path: Option<PathBuf>,
    pub window: Option<(u32, u32)>,
    /// Android 专用：移植版 LWJGL 合并类 jar（提供时整体替换 org.lwjgl:* 类路径，
    /// 因 Mojang natives-linux 为 glibc 构建、bionic 无法加载；见 [`crate::lwjgl`]）。
    pub lwjgl_classes_jar: Option<PathBuf>,
    /// 服务器快速启动（v0.2.38）：主页服务器卡的地址（host:port），有值时
    /// 追加 --quickPlayServer（MC 1.20+ / 26.x 语法，门控在壳层 launch_game）。
    pub quick_play_server: Option<String>,
    /// v0.2.42 本地皮肤服务 base URL（skin::ensure_server 返回
    /// http://127.0.0.1:<port>；None = 无本地皮肤，不注入 agent）。
    pub skin_server_url: Option<String>,
}

pub fn build_launch_plan(input: &PlanInputs) -> Result<LaunchPlan> {
    let version = input.version;

    // ---- classpath：过滤后的库 jar + 客户端 jar（顺序重要） ----
    let mut classpath: Vec<PathBuf> = Vec::new();
    // Android：移植版 LWJGL 合并 jar 置于最前，并剔除 Mojang 的 org.lwjgl:*
    //（其 natives-linux so 为 glibc 构建，bionic 加载必败；类路径里的 java 类
    //  也被 lwjgl-glfw-classes.jar 全量替代，避免双实现冲突）。
    // iOS 的 lwjgl-ios.jar 除 org.lwjgl:* 外还内置了 ca.weblite.objc.*；
    // Forge 26.4+ 的 ForgeBootstrap / SecureModuleFinder 会将 -cp 全部 jar 转为 JPMS
    // 自动模块，若同时保留 Mojang osx 规则拉入的 ca.weblite:java-objc-bridge，会触发
    // split-package ResolutionException (lwjgl.ios vs javaobjectivecbridge)。
    let lwjgl_bundles_objc_bridge = input
        .lwjgl_classes_jar
        .as_ref()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .map(|n| n.eq_ignore_ascii_case("lwjgl-ios.jar"))
        .unwrap_or(false);
    // Java 8 (<= 8, no JPMS): lwjgl-ios.jar bundles ca.weblite.objc.* compiled as
    // Java 11 (class major=55), which Java 8 rejects with NoClassDefFoundError when
    // MC 1.12.2 NarratorOSX loads ca.weblite.objc.NSObject. Place Mojang's Java-8-
    // compatible ca.weblite:java-objc-bridge BEFORE lwjgl-ios.jar on Java <= 8;
    // on Java >= 9 (JPMS), keep stripping it to avoid split-package ResolutionException.
    let strip_objc_bridge = lwjgl_bundles_objc_bridge && input.java_major >= 9;
    if lwjgl_bundles_objc_bridge && !strip_objc_bridge {
        for lib in input.allowed_libs {
            if lib.name.starts_with("ca.weblite:java-objc-bridge") {
                if let Some(rel) = meta::library_jar_path(lib) {
                    classpath.push(input.libraries_root.join(rel));
                }
            }
        }
    }
    if let Some(jar) = &input.lwjgl_classes_jar {
        classpath.push(jar.clone());
    }
    for lib in input.allowed_libs {
        if input.lwjgl_classes_jar.is_some() && lib.name.starts_with("org.lwjgl") {
            continue;
        }
        if lwjgl_bundles_objc_bridge && lib.name.starts_with("ca.weblite:java-objc-bridge") {
            continue;
        }
        if let Some(rel) = meta::library_jar_path(lib) {
            classpath.push(input.libraries_root.join(rel));
        }
    }
    let client_jar = match &input.client_jar_path {
        Some(p) => p.clone(),
        None => input
            .versions_root
            .join(&version.id)
            .join(format!("{}.jar", version.id)),
    };
    classpath.push(client_jar);

    // ---- natives 目录：每个 natives jar 独立子目录，避免 so 冲突 ----
    let natives = select_native_artifacts(input.allowed_libs, input.ctx);
    let natives_dir = input.natives_root.join(&version.id);
    let _ = natives; // 提取动作由调用方/HAL 在下载后执行（见 extract_natives）

    // ---- 变量表 ----
    let mut vars: BTreeMap<String, String> = BTreeMap::new();
    vars.insert("auth_player_name".into(), input.account.username.clone());
    vars.insert(
        "auth_access_token".into(),
        input.account.access_token.clone(),
    );
    let auth_uuid = input.account.uuid.replace('-', "");
    vars.insert("auth_uuid".into(), auth_uuid.clone());
    vars.insert(
        "auth_session".into(),
        format!("token:{}:{}", input.account.access_token, auth_uuid),
    );
    let user_type = input.account.user_type.clone().unwrap_or_else(|| {
        match input.account.kind {
            crate::auth::AccountKind::Microsoft => "msa",
            crate::auth::AccountKind::Authlib => "mojang",
            crate::auth::AccountKind::Offline => "legacy",
        }
        .into()
    });
    vars.insert("user_type".into(), user_type);
    if matches!(input.account.kind, crate::auth::AccountKind::Microsoft) {
        if let Some(xuid) =
            crate::auth::microsoft::extract_xuid_from_jwt(&input.account.access_token)
        {
            vars.insert("auth_xuid".into(), xuid);
        }
        vars.insert(
            "clientid".into(),
            crate::auth::microsoft::resolve_client_id(None),
        );
    }
    vars.insert("version_name".into(), version.id.clone());
    vars.insert("version_type".into(), "Quartz".into());
    vars.insert(
        "game_directory".into(),
        input.instance_dir.display().to_string(),
    );
    vars.insert(
        "assets_root".into(),
        input.assets_root.display().to_string(),
    );
    let index_name = meta::assets_index_name(version).unwrap_or_else(|| "legacy".into());
    vars.insert("assets_index_name".into(), index_name.clone());
    vars.insert(
        "game_assets".into(),
        input
            .assets_root
            .join("virtual")
            .join(&index_name)
            .display()
            .to_string(),
    );
    vars.insert(
        "natives_directory".into(),
        natives_dir.display().to_string(),
    );
    vars.insert("launcher_name".into(), "Quartz".into());
    vars.insert("launcher_version".into(), env!("CARGO_PKG_VERSION").into());
    vars.insert("memory_mb".into(), input.memory_mb.to_string());
    if let Some((w, h)) = input.window {
        vars.insert("resolution_width".into(), w.to_string());
        vars.insert("resolution_height".into(), h.to_string());
    }
    vars.insert(
        "classpath".into(),
        std::env::join_paths(&classpath)
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default(),
    );
    // Fabric/Quilt jvm 参数引用的变量（library_directory = 库仓库根）。
    vars.insert(
        "library_directory".into(),
        input.libraries_root.display().to_string(),
    );
    vars.insert("classpath_separator".into(), ":".to_string());
    // authlib-injector：外置登录账号注入 -javaagent（拦截会话请求到 Yggdrasil 服务器）。
    if matches!(input.account.kind, crate::auth::AccountKind::Authlib) {
        if let Some(server) = &input.account.authlib_server {
            vars.insert("authlib_injector".into(), {
                let jar = crate::auth::authlib::injector_jar();
                format!("{}={}", jar.display(), server)
            });
        }
    }
    // v0.2.42 本地皮肤：账号配置了本地皮肤（离线/微软）→ authlib-injector
    // 指向本机皮肤服务（skin::ensure_server 由启动流程先行拉起，端口经
    // skin_server_url 传入）。同一 -javaagent 插槽：皮肤服务优先级低于外置登录
    //（外置登录自带纹理体系，ensure_server 对 Authlib 账号返回 None）。
    if let Some(url) = &input.skin_server_url {
        vars.insert("authlib_injector".into(), {
            let jar = crate::auth::authlib::injector_jar();
            format!("{}={}", jar.display(), url)
        });
    }

    // ---- JVM 参数 ----
    // 现代版本（1.13+）以版本 JSON 的 arguments.jvm 为准，启动器只补缺；
    // 旧版本（无 arguments.jvm）使用缺省集。保证 -Xmx / -cp 各出现一次。
    let mut jvm_args: Vec<String> = Vec::new();
    match &version.arguments {
        Some(args) if !args.jvm.is_empty() => {
            jvm_args.extend(expand_entries(&args.jvm, input.ctx, &vars));
        }
        _ => {
            jvm_args.push(format!("-Djava.library.path={}", natives_dir.display()));
            jvm_args.push(format!("-Djna.tmpdir={}", natives_dir.display()));
        }
    }
    if !jvm_args.iter().any(|s| s.starts_with("-Xmx")) {
        jvm_args.insert(0, format!("-Xmx{}M", input.memory_mb));
    }
    if !jvm_args.iter().any(|s| s == "-cp" || s.starts_with("-cp=")) {
        jvm_args.push("-cp".into());
        jvm_args.push(vars["classpath"].clone());
    }
    // authlib-injector agent 参数置于最前（需在游戏类加载前生效）。
    if let Some(agent) = vars.get("authlib_injector") {
        jvm_args.insert(0, format!("-javaagent:{}", agent));
    }
    // 原生 JVM 自动调优（v0.2.96，默认开启）：在用户自定义参数之前注入，
    // 自动规避与版本 JSON 或用户 extra_jvm_args 冲突的 GC/参数键，确保用户自定义优先。
    let cfg = crate::settings::load();
    let auto_tune_enabled = cfg.jvm_auto_tune.unwrap_or(true);
    let auto_tune_profile = cfg.jvm_tune_profile.as_deref().unwrap_or("auto");
    let tuned = crate::jvm_tuner::tune_jvm_args(
        auto_tune_enabled,
        auto_tune_profile,
        input.memory_mb,
        input.java_major,
        &jvm_args,
        &cfg.extra_jvm_args,
    );
    if !tuned.is_empty() {
        jvm_args.extend(tuned);
    }
    // 用户自定义 JVM 参数：追加在计划之后（重复参数如 -Xmx 以用户为准：
    // Java 实际取后出现的值，因此移除先前的同前缀参数再追加）。
    let extra = cfg.extra_jvm_args;
    if !extra.is_empty() {
        for a in &extra {
            if a.starts_with("-Xmx") || a.starts_with("-Xms") {
                jvm_args.retain(|x| !x.starts_with(&a[..4.min(a.len())]));
            }
        }
        jvm_args.extend(extra);
    }
    // 插件后端 Hook：允许已启用插件移除或追加任意 JVM 参数
    let plugin_hooks = crate::plugins::merged_backend_hooks();
    if !plugin_hooks.remove_jvm_args.is_empty() {
        jvm_args.retain(|arg| !plugin_hooks.remove_jvm_args.iter().any(|r| !r.is_empty() && arg.contains(r)));
    }
    if !plugin_hooks.extra_jvm_args.is_empty() {
        jvm_args.extend(plugin_hooks.extra_jvm_args);
    }

    // ---- 游戏参数 ----
    let mut game_args: Vec<String> = Vec::new();
    if let Some(args) = &version.arguments {
        if !args.game.is_empty() {
            game_args.extend(expand_entries(&args.game, input.ctx, &vars));
        }
    }
    if game_args.is_empty() {
        if let Some(legacy) = &version.minecraft_arguments {
            game_args.extend(legacy.split_whitespace().map(|s| expand_str(s, &vars)));
        }
    }
    // 确保 --userType 始终传递给客户端（部分版本/Fabric 合并清单省略了 --userType，
    // Minecraft Main.java 缺省会回落到 legacy 而非 msa，导致无法识别微软正版凭证）。
    if !game_args.iter().any(|a| a == "--userType") {
        game_args.push("--userType".into());
        game_args.push(vars["user_type"].clone());
    }
    // 服务器快速启动（v0.2.38）：主页服务器卡 → --quickPlayServer host:port。
    if let Some(server) = input
        .quick_play_server
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        game_args.push("--quickPlayServer".into());
        game_args.push(server.to_string());
    }

    Ok(LaunchPlan {
        java_path: input.java_path.clone(),
        jvm_args,
        classpath,
        main_class: version.main_class.clone(),
        game_args,
        natives_dir,
        working_dir: input.instance_dir.to_path_buf(),
        memory_mb: input.memory_mb,
        java_major: input.java_major,
        assets_index_name: Some(index_name),
    })
}

/// 展开 arguments 数组：先按 rules 过滤，再做 ${var} 替换。
pub fn expand_entries(
    entries: &[ArgEntry],
    ctx: &RuntimeCtx,
    vars: &BTreeMap<String, String>,
) -> Vec<String> {
    let mut out = Vec::new();
    for e in entries {
        let keep = match e {
            ArgEntry::Str(_) => true,
            ArgEntry::Ruled { rules, .. } => crate::rules::evaluate(rules, ctx),
        };
        if !keep {
            continue;
        }
        match e {
            ArgEntry::Str(s) => out.push(expand_str(s, vars)),
            ArgEntry::Ruled { value, .. } => match value {
                ArgValue::One(s) => out.push(expand_str(s, vars)),
                ArgValue::Many(list) => {
                    out.extend(list.iter().map(|s| expand_str(s, vars)));
                }
            },
        }
    }
    out
}

/// `${key}` 占位符替换；未定义的占位符替换为空串（与官方启动器行为一致）。
pub fn expand_str(s: &str, vars: &BTreeMap<String, String>) -> String {
    let mut result = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(start) = rest.find("${") {
        result.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        match after.find('}') {
            Some(end) => {
                let key = &after[..end];
                result.push_str(vars.get(key).map(String::as_str).unwrap_or(""));
                rest = &after[end + 1..];
            }
            None => {
                result.push_str("${");
                rest = after;
            }
        }
    }
    result.push_str(rest);
    result
}

/// 从 natives jar 提取动态库（跳过 META-INF 与目录项）。
pub fn extract_natives(jar: &Path, dest: &Path) -> Result<usize> {
    let file = std::fs::File::open(jar)?;
    let mut archive = zip::ZipArchive::new(std::io::BufReader::new(file))?;
    std::fs::create_dir_all(dest)?;
    let mut count = 0usize;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let Some(name) = entry.enclosed_name() else {
            continue;
        };
        let name_str = name.to_string_lossy();
        if name_str.starts_with("META-INF/") || name_str.ends_with('/') {
            continue;
        }
        let out_path = dest.join(&name);
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut out = std::fs::File::create(&out_path)?;
        std::io::copy(&mut entry, &mut out)?;
        count += 1;
    }
    Ok(count)
}

/// 从 jar 文件名中解析 JNA 主版本号（例如 `jna-5.17.0.jar` -> `"5.17.0"`，
/// `jna-5.19.1-mojang.jar` -> `"5.19.1"`）。
/// 排除 `jna-platform-*` / `jna-jpms-*` / `jna-test-*` 等非核心包。
pub fn parse_jna_version_from_jar_name(filename: &str) -> Option<String> {
    let stem = filename.strip_suffix(".jar")?;
    let rest = stem.strip_prefix("jna-")?;
    let numeric = rest.split('-').next().unwrap_or("");
    let mut parts = numeric.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next()?.parse::<u32>().ok()?;
    let _ = (major, minor);
    if !numeric.split('.').all(|seg| !seg.is_empty() && seg.parse::<u32>().is_ok()) {
        return None;
    }
    Some(numeric.to_string())
}

/// 根据 classpath 中的 `jna-<ver>.jar` 选择对应的 JNA 原生 ABI 大版本：
/// - JNA < 5.15（如 5.12.x / 5.13.0 / 5.14.0）期望 JNI ABI 6.x（`"6"`）
/// - JNA >= 5.15（如 5.15.0 / 5.17.0 / 5.19.1-mojang）期望 JNI ABI 7.x（`"7"`）
/// 未命中时默认 `"7"`（适配 MC 1.21.1+ / 26.x）。
pub fn jna_native_abi_from_classpath(classpath: &[PathBuf]) -> &'static str {
    let mut detected: Option<(u32, u32)> = None;
    for entry in classpath {
        let Some(name) = entry.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if let Some(ver) = parse_jna_version_from_jar_name(name) {
            let mut it = ver.split('.');
            if let (Some(maj), Some(min)) = (
                it.next().and_then(|s| s.parse::<u32>().ok()),
                it.next().and_then(|s| s.parse::<u32>().ok()),
            ) {
                detected = Some((maj, min));
            }
        }
    }
    match detected {
        Some((maj, _)) if maj < 5 => "5",
        Some((5, min)) if min < 15 => "6",
        _ => "7",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::offline_account;
    use crate::fixtures;
    use crate::model::maven_rel_path;
    use std::io::Write;

    fn ctx() -> RuntimeCtx {
        RuntimeCtx::new("osx", "arm64")
    }

    fn version() -> VersionJson {
        serde_json::from_str(fixtures::VERSION_1_20_4).unwrap()
    }

    fn allowed_libs<'a>(v: &'a VersionJson, c: &RuntimeCtx) -> Vec<&'a Library> {
        v.libraries
            .iter()
            .filter(|l| crate::rules::evaluate(&l.rules, c))
            .collect()
    }

    #[test]
    fn plan_contains_classpath_and_substituted_args() {
        let root = std::env::temp_dir().join("qz-jvmops");
        let v = version();
        let libs = allowed_libs(&v, &ctx());
        let account = offline_account("Steve");
        let inst = root.join("instances/dev");

        let plan = build_launch_plan(&PlanInputs {
            ctx: &ctx(),
            version: &v,
            allowed_libs: &libs,
            libraries_root: &root.join("libraries"),
            natives_root: &root.join("natives"),
            assets_root: &root.join("assets"),
            versions_root: &root.join("versions"),
            client_jar_path: None,
            instance_dir: &inst,
            account: &account,
            memory_mb: 2048,
            java_major: 17,
            java_path: None,
            window: None,
            lwjgl_classes_jar: None,
            quick_play_server: None,
            skin_server_url: None,
        })
        .unwrap();

        // JVM 参数包含内存与 natives 路径
        assert!(plan.jvm_args.iter().any(|s| s == "-Xmx2048M"));
        assert!(plan
            .jvm_args
            .iter()
            .any(|s| s.contains("Djava.library.path=")));

        // classpath：过滤后的库 + 客户端 jar，顺序正确
        let brigadier = root
            .join("libraries")
            .join(maven_rel_path("com.mojang:brigadier:1.1.8", None).unwrap());
        assert!(plan.classpath.contains(&brigadier));
        assert_eq!(
            plan.classpath.last().unwrap(),
            &root.join("versions/1.20.4/1.20.4.jar")
        );

        // 游戏参数已完成变量替换
        let joined = plan.game_args.join(" ");
        assert!(joined.contains("--username Steve"));
        assert!(joined.contains("--gameDir"));
        assert!(joined.contains(inst.display().to_string().as_str()));
        assert!(joined.contains("--accessToken 0"));
        // 未开启的特性规则被过滤
        assert!(!joined.contains("--demo"));
        assert!(!joined.contains("--width"));

        // main class 与 main class 前不混淆
        assert_eq!(plan.main_class, "net.minecraft.client.main.Main");
        assert_eq!(plan.java_major, 17);
    }

    #[test]
    fn natives_selection_by_os_and_arch() {
        let v = version();
        let libs = allowed_libs(&v, &ctx());
        let natives = select_native_artifacts(&libs, &ctx());
        assert!(!natives.is_empty());
        // lwjgl 的 macos natives 被选中（fixture 中 natives-macos 存在）
        assert!(natives
            .iter()
            .any(|(l, _)| l.name.starts_with("org.lwjgl:lwjgl:")));

        // windows arm64 优先 natives-windows-arm64（fixture 未提供 -> 空或回退）
        let wctx = RuntimeCtx::new("windows", "arm64");
        let wlibs = allowed_libs(&v, &wctx);
        let wnatives = select_native_artifacts(&wlibs, &wctx);
        if let Some((_, art)) = wnatives
            .iter()
            .find(|(l, _)| l.name.starts_with("org.lwjgl:lwjgl:"))
        {
            assert!(art.path.contains("natives-windows"));
        }
    }

    #[test]
    fn android_lwjgl_classpath_swap() {
        let root = std::env::temp_dir().join("qz-jvmops-swap");
        let v = version();
        let libs = allowed_libs(&v, &ctx());
        let account = offline_account("Steve");
        let inst = root.join("instances/dev");
        let fake_jar = root.join("lwjgl3/lwjgl-glfw-classes.jar");

        let plan = build_launch_plan(&PlanInputs {
            ctx: &ctx(),
            version: &v,
            allowed_libs: &libs,
            libraries_root: &root.join("libraries"),
            natives_root: &root.join("natives"),
            assets_root: &root.join("assets"),
            versions_root: &root.join("versions"),
            client_jar_path: None,
            instance_dir: &inst,
            account: &account,
            memory_mb: 2048,
            java_major: 17,
            java_path: None,
            window: None,
            lwjgl_classes_jar: Some(fake_jar.clone()),
            quick_play_server: None,
            skin_server_url: None,
        })
        .unwrap();

        // 移植版 jar 位于最前；org.lwjgl:* 全部被剔除
        assert_eq!(plan.classpath.first().unwrap(), &fake_jar);
        assert!(plan
            .classpath
            .iter()
            .all(|p| !p.to_string_lossy().contains("org/lwjgl")));
        // 其余库仍在（brigadier 由 fixture 提供）
        assert!(plan
            .classpath
            .iter()
            .any(|p| p.to_string_lossy().contains("brigadier")));
    }

    #[test]
    fn ios_lwjgl_strips_java_objc_bridge_to_avoid_jpms_split_package() {
        let root = std::env::temp_dir().join("qz-jvmops-ios-swap");
        let v = version();
        let osx_ctx = ctx();
        let libs = allowed_libs(&v, &osx_ctx);
        let account = offline_account("Steve");
        let inst = root.join("instances/dev");
        let ios_jar = root.join("ios-lwjgl/lwjgl-ios.jar");

        // iOS：lwjgl-ios.jar 内置 ca.weblite.objc.*，必须剔除 Mojang 的 java-objc-bridge
        let ios_plan = build_launch_plan(&PlanInputs {
            ctx: &osx_ctx,
            version: &v,
            allowed_libs: &libs,
            libraries_root: &root.join("libraries"),
            natives_root: &root.join("natives"),
            assets_root: &root.join("assets"),
            versions_root: &root.join("versions"),
            client_jar_path: None,
            instance_dir: &inst,
            account: &account,
            memory_mb: 2048,
            java_major: 25,
            java_path: None,
            window: None,
            lwjgl_classes_jar: Some(ios_jar.clone()),
            quick_play_server: None,
            skin_server_url: None,
        })
        .unwrap();

        assert_eq!(ios_plan.classpath.first().unwrap(), &ios_jar);
        assert!(ios_plan
            .classpath
            .iter()
            .all(|p| !p.to_string_lossy().contains("org/lwjgl")));
        assert!(ios_plan
            .classpath
            .iter()
            .all(|p| !p.to_string_lossy().contains("java-objc-bridge")));

        // 桌面 macOS（无 lwjgl-ios.jar）：保留 Mojang 的 java-objc-bridge
        let mac_plan = build_launch_plan(&PlanInputs {
            ctx: &osx_ctx,
            version: &v,
            allowed_libs: &libs,
            libraries_root: &root.join("libraries"),
            natives_root: &root.join("natives"),
            assets_root: &root.join("assets"),
            versions_root: &root.join("versions"),
            client_jar_path: None,
            instance_dir: &inst,
            account: &account,
            memory_mb: 2048,
            java_major: 25,
            java_path: None,
            window: None,
            lwjgl_classes_jar: None,
            quick_play_server: None,
            skin_server_url: None,
        })
        .unwrap();

        assert!(mac_plan
            .classpath
            .iter()
            .any(|p| p.to_string_lossy().contains("java-objc-bridge")));

        // iOS Java 8（MC 1.12.2 等）：必须保留 Mojang 的 java-objc-bridge 并置于 lwjgl-ios.jar 之前
        let ios_j8_plan = build_launch_plan(&PlanInputs {
            ctx: &osx_ctx,
            version: &v,
            allowed_libs: &libs,
            libraries_root: &root.join("libraries"),
            natives_root: &root.join("natives"),
            assets_root: &root.join("assets"),
            versions_root: &root.join("versions"),
            client_jar_path: None,
            instance_dir: &inst,
            account: &account,
            memory_mb: 1024,
            java_major: 8,
            java_path: None,
            window: None,
            lwjgl_classes_jar: Some(ios_jar.clone()),
            quick_play_server: None,
            skin_server_url: None,
        })
        .unwrap();

        let objc_idx = ios_j8_plan
            .classpath
            .iter()
            .position(|p| p.to_string_lossy().contains("java-objc-bridge"))
            .expect("java-objc-bridge must be present for iOS Java 8");
        let lwjgl_idx = ios_j8_plan
            .classpath
            .iter()
            .position(|p| p == &ios_jar)
            .expect("lwjgl-ios.jar must be present");
        assert!(
            objc_idx < lwjgl_idx,
            "java-objc-bridge ({objc_idx}) must precede lwjgl-ios.jar ({lwjgl_idx}) on Java 8"
        );
    }

    #[test]
    fn expand_str_replaces_known_and_blanks_unknown() {
        let mut vars = BTreeMap::new();
        vars.insert("a".to_string(), "1".to_string());
        assert_eq!(expand_str("${a}-${b}", &vars), "1-");
        assert_eq!(expand_str("no vars", &vars), "no vars");
        assert_eq!(expand_str("unclosed ${a", &vars), "unclosed ${a");
    }

    #[test]
    fn extract_natives_skips_meta_inf() {
        let root = std::env::temp_dir().join(format!("qz-nat-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let jar = root.join("natives.jar");
        let file = std::fs::File::create(&jar).unwrap();
        let mut zw = zip::ZipWriter::new(file);
        let opts: zip::write::SimpleFileOptions = Default::default();
        zw.start_file("META-INF/MANIFEST.MF", opts).unwrap();
        zw.write_all(b"Manifest-Version: 1.0").unwrap();
        zw.start_file("libtest.dylib", opts).unwrap();
        zw.write_all(b"binary").unwrap();
        zw.finish().unwrap();

        let dest = root.join("out");
        let n = extract_natives(&jar, &dest).unwrap();
        assert_eq!(n, 1);
        assert!(dest.join("libtest.dylib").exists());
        assert!(!dest.join("META-INF").exists());
    }

    #[test]
    fn parse_jna_version_handles_standard_and_mojang_suffix() {
        assert_eq!(
            parse_jna_version_from_jar_name("jna-5.13.0.jar").as_deref(),
            Some("5.13.0")
        );
        assert_eq!(
            parse_jna_version_from_jar_name("jna-5.17.0.jar").as_deref(),
            Some("5.17.0")
        );
        assert_eq!(
            parse_jna_version_from_jar_name("jna-5.19.1-mojang.jar").as_deref(),
            Some("5.19.1")
        );
        assert_eq!(parse_jna_version_from_jar_name("jna-platform-5.17.0.jar"), None);
        assert_eq!(parse_jna_version_from_jar_name("jna-jpms-5.19.1.jar"), None);
        assert_eq!(parse_jna_version_from_jar_name("oshi-core-6.6.5.jar"), None);
    }

    #[test]
    fn jna_native_abi_selects_6_or_7() {
        let cp44 = vec![PathBuf::from("/libs/net/java/dev/jna/jna/4.4.0/jna-4.4.0.jar")];
        assert_eq!(jna_native_abi_from_classpath(&cp44), "5");

        let cp13 = vec![PathBuf::from("/libs/net/java/dev/jna/jna/5.13.0/jna-5.13.0.jar")];
        assert_eq!(jna_native_abi_from_classpath(&cp13), "6");

        let cp17 = vec![
            PathBuf::from("/libs/net/java/dev/jna/jna/5.17.0/jna-5.17.0.jar"),
            PathBuf::from("/libs/net/java/dev/jna/jna-platform/5.17.0/jna-platform-5.17.0.jar"),
        ];
        assert_eq!(jna_native_abi_from_classpath(&cp17), "7");

        let cp19 = vec![PathBuf::from(
            "/libs/net/java/dev/jna/jna/5.19.1-mojang/jna-5.19.1-mojang.jar",
        )];
        assert_eq!(jna_native_abi_from_classpath(&cp19), "7");

        assert_eq!(jna_native_abi_from_classpath(&[]), "7");
    }

    #[test]
    fn microsoft_account_passes_msa_user_type_undashed_uuid_and_xuid() {
        let root = std::env::temp_dir().join("qz-jvmops-msa");
        let mut v = version();
        // 模拟 MC 26.x / Fabric 清单不含 --userType 但含 --xuid / --clientId 的情形
        if let Some(args) = v.arguments.as_mut() {
            args.game = vec![
                ArgEntry::Str("--username".into()),
                ArgEntry::Str("${auth_player_name}".into()),
                ArgEntry::Str("--uuid".into()),
                ArgEntry::Str("${auth_uuid}".into()),
                ArgEntry::Str("--accessToken".into()),
                ArgEntry::Str("${auth_access_token}".into()),
                ArgEntry::Str("--clientId".into()),
                ArgEntry::Str("${clientid}".into()),
                ArgEntry::Str("--xuid".into()),
                ArgEntry::Str("${auth_xuid}".into()),
            ];
        }
        let libs = allowed_libs(&v, &ctx());
        let account = crate::Account {
            kind: crate::auth::AccountKind::Microsoft,
            username: "yiqiuis".into(),
            uuid: "2b0e2205-e913-42b1-9892-3134b107f269".into(),
            access_token: "eyJhbGciOiJSUzI1NiJ9.eyJ4dWlkIjoiMjUzNTQxMjM0NTY3ODkwMSJ9.sig".into(),
            refresh_token: None,
            user_type: Some("msa".into()),
            authlib_server: None,
            skin: None,
            cape_path: None,
        };
        let plan = build_launch_plan(&PlanInputs {
            ctx: &ctx(),
            version: &v,
            allowed_libs: &libs,
            libraries_root: &root.join("libraries"),
            natives_root: &root.join("natives"),
            assets_root: &root.join("assets"),
            versions_root: &root.join("versions"),
            client_jar_path: None,
            instance_dir: &root.join("instances/dev"),
            account: &account,
            memory_mb: 2048,
            java_major: 25,
            java_path: None,
            window: None,
            lwjgl_classes_jar: None,
            quick_play_server: None,
            skin_server_url: None,
        })
        .unwrap();
        let joined = plan.game_args.join(" ");
        assert!(joined.contains("--uuid 2b0e2205e91342b198923134b107f269"));
        assert!(joined.contains("--xuid 2535412345678901"));
        assert!(joined.contains("--userType msa"));
    }
}
