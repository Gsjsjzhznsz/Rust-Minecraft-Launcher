use crate::*;

/// 权限状态查询。
#[tauri::command]
pub(crate) fn get_permission_state() -> serde_json::Value {
    json!({ "granted": storage_permission_granted() })
}

/// 申请完整文件权限：Android 11+ 跳系统「所有文件访问」设置页（授权不杀进程），
/// Android 10- 触发运行时弹窗。结果不通过本命令返回：UI 在 focus/visibilitychange
/// 时重新查询状态（回到应用后自动重检）。
#[tauri::command]
pub(crate) fn request_storage_permission() -> Result<bool, String> {
    #[cfg(target_os = "android")]
    {
        // MainActivity 伴生对象静态方法（GetStaticMethodID，不依赖接收对象类型）：
        // 内部持有当前 Activity 实例，按系统版本分流（11+「所有文件访问」设置页 /
        // 10- 运行时弹窗）。此前直接在 ndk-context 的 Application 对象上调实例方法
        // requestStorageAccess —— 其上查无此方法，NoSuchMethodError 未清理即 abort。
        let via_kotlin = with_jni(|env, ctx| {
            use jni::objects::JClass;
            use jni::objects::JValue;
            // 注意：FindClass 在 AttachCurrentThread 的原生线程上走系统类加载器，
            // 解析不到 APK 内的应用类；必须经 context.getClassLoader().loadClass()
            // 显式解析壳层 MainActivity（Application 即 Context，链路稳定）。
            let loader = env
                .call_method(ctx, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])
                .ok()?
                .l()
                .ok()?;
            let name = env.new_string("com.quartz.launcher.MainActivity").ok()?;
            let cls_obj = env
                .call_method(
                    &loader,
                    "loadClass",
                    "(Ljava/lang/String;)Ljava/lang/Class;",
                    &[JValue::Object(&name.into())],
                )
                .ok()?
                .l()
                .ok()?;
            let cls = JClass::from(cls_obj);
            env.call_static_method(&cls, "requestStorageAccessStatic", "()V", &[])
                .ok()?;
            Some(())
        });
        if via_kotlin.is_some() {
            return Ok(true);
        }
        // 到这里说明 JNI 链路本身异常（with_jni 已清异常）；给用户明确的手动指引。
        Err(
            "无法唤起系统权限界面。请手动授予：系统设置 → 应用 → Quartz → 权限 → 所有文件访问权限"
                .to_string(),
        )
    }
    #[cfg(not(target_os = "android"))]
    {
        Ok(true)
    }
}

/// Android 方向切换：进入游戏 → 横屏，游戏退出 → 竖屏。
/// 与权限申请同链路（MainActivity 伴生对象静态方法转发到当前 Activity 实例；
/// ndk-context 的 context 是 Application，其上无实例方法）。失败静默：
/// 方向切换绝不阻塞/中止游戏启动。
/// v0.1.5：主链路改由 showGameSurfaceStatic/hideGameSurfaceStatic 承担，保留备用。
#[cfg_attr(target_os = "android", allow(dead_code))]
#[cfg(target_os = "android")]
pub(crate) fn android_set_orientation(landscape: bool) {
    let ok = with_jni(|env, ctx| {
        use jni::objects::{JClass, JValue};
        let loader = env
            .call_method(ctx, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])
            .ok()?
            .l()
            .ok()?;
        let name = env.new_string("com.quartz.launcher.MainActivity").ok()?;
        let cls_obj = env
            .call_method(
                &loader,
                "loadClass",
                "(Ljava/lang/String;)Ljava/lang/Class;",
                &[JValue::Object(&name.into())],
            )
            .ok()?
            .l()
            .ok()?;
        let cls = JClass::from(cls_obj);
        env.call_static_method(
            &cls,
            "setGameOrientationStatic",
            "(Z)V",
            &[JValue::Bool(u8::from(landscape))],
        )
        .ok()?;
        Some(())
    });
    if ok.is_none() {
        eprintln!("[quartz] 方向切换 JNI 调用失败（忽略，不影响启动）");
    }
}

// ---------------------------------------------------------------------------
// Android 存储解析（error13 / os error 13 = EACCES 根因修复 + 权限分级）
// ---------------------------------------------------------------------------

/// 存储诊断信息（启动时确定，UI 经 get_env_info 展示）。
#[derive(Debug, Clone)]
pub struct StorageDiag {
    pub mode: &'static str,
    pub root: PathBuf,
    pub layout_ok: bool,
    pub layout_error: Option<String>,
}

pub(crate) static STORAGE_DIAG: Mutex<Option<StorageDiag>> = Mutex::new(None);

/// 迁移互斥：焦点/可见性事件可能连续触发多次 reinit_storage，防止并发重复拷贝。
pub(crate) static MIGRATING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Android 平台解析真实可写目录；ndk-context 未初始化等异常一律回退硬编码路径。
///
/// 优先级（与授权状态联动）：
/// 1. 已授权完整文件权限 -> 公共标准目录 /storage/emulated/0/Quartz/files（可见、卸载不丢）
/// 2. 应用外部私有目录（getExternalFilesDir，可浏览，卸载丢失）
/// 3. 应用内部私有目录（getFilesDir，必定可写）
#[cfg(target_os = "android")]
pub(crate) fn resolve_android_root() -> (PathBuf, &'static str) {
    if storage_permission_granted() {
        let public = PathBuf::from("/storage/emulated/0/Quartz/files");
        if std::fs::create_dir_all(&public).is_ok() {
            return (public, "public");
        }
        eprintln!("[quartz] 公共标准目录创建失败，回退应用私有目录");
    }
    let result = with_jni(|env, context| {
        // 外部私有目录（用户可用文件管理器查看 .minecraft）
        if let Some(p) = jni_external_files_dir(env, context) {
            return Some((p, "external"));
        }
        // 内部私有目录（必定可写）
        jni_internal_files_dir(env, context).map(|p| (p, "internal"))
    });
    result.unwrap_or_else(|| {
        (
            PathBuf::from(format!(
                "/storage/emulated/0/Android/data/{}/files",
                paths::ANDROID_PACKAGE_ID
            )),
            "fallback",
        )
    })
}

/// Android 内部私有目录（Context.getFilesDir()，任何设备必定可写；exec 可用）。
#[cfg(target_os = "android")]
pub(crate) fn resolve_android_internal() -> Option<PathBuf> {
    with_jni(|env, context| jni_internal_files_dir(env, context))
}

/// 初始化游戏根目录与 JVM pack 目录并创建标准布局；返回诊断信息。
pub(crate) fn init_storage() -> StorageDiag {
    #[cfg(target_os = "android")]
    let (root, mode) = resolve_android_root();
    // iOS：沙盒内标准根（paths::game_root 的 iOS 回退分支 = Documents/quartz-game；
    // UIFileSharingEnabled 已对文件 App 暴露 Documents，整合包/JRE 可从任意位置导入）。
    // 沙盒天然可写且无 Android 的权限分级，无需回退链。
    #[cfg(target_os = "ios")]
    let (root, mode) = (paths::game_root(), "ios-sandbox");
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    let (root, mode) = (paths::game_root(), "desktop");

    // ---- v0.2.59 iOS：root 权威化 + 嵌套污染自愈（必须先于 set_runtime_root）----
    // root 规范化：NSSearchPathForDirectoriesInDomains 直解 Documents（ObjC
    // 权威接口，paths::ios_documents_dir），game_root 的 HOME 拼接结果仅作
    // ObjC 桥缺席时兜底 —— 旧版本正是 HOME 拼接 + 剖前缀再 join 落出了
    // 嵌套树（Documents/Data/Application/<旧容器>/Documents/quartz-game）。
    #[cfg(target_os = "ios")]
    let root = paths::ios_documents_dir()
        .map(|d| d.join("quartz-game"))
        .unwrap_or(root);
    // 嵌套垃圾自愈迁移（Documents/Data 垃圾树 -> 规范根 .minecraft）；
    // 迁移发生时 mode 换 ios-sandbox-migrated，UI/装机日志可判。
    #[cfg(target_os = "ios")]
    let mode = if ios_migrate_nested_junk(&root) {
        "ios-sandbox-migrated"
    } else {
        mode
    };

    let _ = paths::set_runtime_root(root.clone());
    let mut layout = paths::ensure_layout();
    // v0.2.41：game_root 落一份到内部 filesDir（quartz-root.txt）—— Kotlin 侧
    //（GameControls 控件布局 / GameView 灵敏度）与 Rust 侧必须读同一目录，
    // 授权路径/内部回退两种模式都从这份记录解析，防双源漂移。
    // （resolve_android_internal 仅 Android 存在；iOS/桌面由 cfg 排除，
    //  iOS 侧的对等锚点是 QUARTZ_JRES_ROOT env——见下方 iOS 块。）
    #[cfg(target_os = "android")]
    if let Some(internal) = resolve_android_internal() {
        let _ = std::fs::write(
            internal.join("quartz-root.txt"),
            root.to_string_lossy().as_bytes(),
        );
    }

    // 外部目录不可写（EACCES / os error 13）时回退内部私有目录，
    // 保证离线登录与下载在任何设备上永远可用。
    #[cfg(target_os = "android")]
    let mut mode = mode;
    #[cfg(target_os = "android")]
    if layout.is_err() && mode != "internal" {
        eprintln!(
            "[quartz] 当前根目录不可写（{:?}），回退内部存储",
            layout.as_ref().err()
        );
        if let Some(internal) = resolve_android_internal() {
            let _ = paths::set_runtime_root(internal.clone());
            layout = paths::ensure_layout();
            mode = "internal";
        }
    }

    // v0.2.72：内部私有目录注入 paths（日志兜底根）—— 无论主根是否可写，
    // eventlog / launcher_log 都有必定可写的退路（内部沙盒）；list_logs 同扫。
    // 必须在 eventlog::reinit()（setup 里紧随本函数）之前完成注入。
    #[cfg(target_os = "android")]
    if let Some(internal) = resolve_android_internal() {
        paths::set_internal_files_root(internal);
    }

    // JVM pack 必须放在可 exec 的内部目录（FUSE noexec + targetSdk>=29 禁 exec 的约束）
    #[cfg(target_os = "android")]
    if let Some(internal) = resolve_android_internal() {
        paths::set_runtime_jres_root(internal.join("jres"));
    }

    // v0.2.66 移动端修补：注入 nativeLibraryDir —— sunrise-prepare（APK jniLibs
    // 的 libsunrise_prepare.so）与修补材料包（libsunrise_kit.tar.xz）落位此目录，
    // quartz find_prepare_bin / ensure_prepare_kit / java 子进程 LD_LIBRARY_PATH
    // 都从这里解析（见 quartz-core/src/paths.rs 注）。
    #[cfg(target_os = "android")]
    if let Some(lib_dir) = with_jni(|env, context| jni_native_library_dir(env, context)) {
        paths::set_native_lib_dir(lib_dir);
    }

    // iOS：JRE pack 随沙盒容器（dlopen 允许，无 FUSE noexec 问题）；
    // 统一 jres 根同步注入 QUARTZ_JRES_ROOT（对齐 Android quartz-root.txt 惯例）。
    // v0.2.59：新增 QUARTZ_JRE_ROOT（无 S）同步注入 —— ObjC probe
    // （QuartzIosBridge.m quartz_ios_probe_environment）读的是历史接口名
    // QUARTZ_JRE_ROOT，此前从未注入，probe 的 jre_ready 永远为假（两名
    // 漂移事故面，注释在此防再漂移）。值与 runtime::install_dir(17) 单源：
    // bundle 内置 JRE（随包签名）命中即 bundle 路径；该目录 lib/libjli.dylib
    // 缺失时回退 jres/jre17（运行期下载落点，TrollStore 渠道语义）。
    #[cfg(target_os = "ios")]
    {
        let jres = root.join("jres");
        paths::set_runtime_jres_root(jres.clone());
        std::env::set_var("QUARTZ_JRES_ROOT", &jres);
        let jre17 = runtime::install_dir(17);
        let jre17 = if jre17.join("lib/libjli.dylib").exists() {
            jre17
        } else {
            jres.join("jre17")
        };
        std::env::set_var("QUARTZ_JRE_ROOT", &jre17);
    }

    // ---- v0.2.59 iOS：嵌套垃圾自愈迁移（嵌套在本函数内的 cfg 专属 fn）----
    // 旧版本 bug 把持久化过的绝对路径剥掉 /private/var/mobile/Containers
    // 前缀后又 join 到 Documents 下，落盘成
    //   <Documents>/Data/Application/<旧容器>/Documents/quartz-game/.minecraft
    // 嵌套树 —— JRE 全链错位的另一半根因。此处按固定两层模式（Application/
    // <uuid>/Documents/quartz-game/.minecraft，不递归全盘）把垃圾树里规范根
    // 缺失的顶层内容逐项搬回 <root>/.minecraft（已存在不覆盖），全部搬净后
    // 清掉整个垃圾树。返回是否发生了迁移（发现垃圾树即 true，供 mode 标记）。
    // 边界：任何 IO 失败只 eprintln! 不 panic；搬移失败的项会保留垃圾树
    // （下次启动重试），绝不在有丢失风险时删除用户数据。
    #[cfg(target_os = "ios")]
    fn ios_migrate_nested_junk(root: &Path) -> bool {
        let Some(docs) = paths::ios_documents_dir() else {
            return false; // ObjC 桥缺席，无从定位垃圾树
        };
        let junk = docs.join("Data");
        match std::fs::symlink_metadata(&junk) {
            Ok(m) if m.is_dir() => {}
            _ => return false, // 无垃圾树（正常路径），静默跳过
        }
        eprintln!(
            "[quartz] iOS 嵌套污染迁移：发现垃圾树 {}，开始逐项搬移（固定两层模式，不递归全盘）",
            junk.display()
        );
        // 规范 .minecraft 先建好（rename/copy 的落点父目录必须存在）。
        if let Err(e) = std::fs::create_dir_all(root.join(".minecraft")) {
            eprintln!("[quartz] iOS 嵌套污染迁移：创建规范 .minecraft 失败（下次启动重试）：{e}");
            return true;
        }
        let mut failures = 0usize;
        let apps = match std::fs::read_dir(junk.join("Application")) {
            Ok(rd) => rd,
            Err(e) => {
                eprintln!("[quartz] iOS 嵌套污染迁移：读 Application 层失败（下次启动重试）：{e}");
                return true;
            }
        };
        for app in apps.flatten() {
            let nested_mc = app.path().join("Documents/quartz-game/.minecraft");
            if !nested_mc.is_dir() {
                continue;
            }
            let Ok(entries) = std::fs::read_dir(&nested_mc) else {
                eprintln!(
                    "[quartz] iOS 嵌套污染迁移：读 {} 失败（跳过该容器）",
                    nested_mc.display()
                );
                continue;
            };
            for entry in entries.flatten() {
                let dst = root.join(".minecraft").join(entry.file_name());
                if dst.exists() {
                    continue; // 已存在不覆盖（规范根数据优先）
                }
                let moved = match std::fs::rename(entry.path(), &dst) {
                    Ok(()) => true,
                    // rename 优先（同容器同分区 O(1)）；跨设备（EXDEV）rename
                    // 失败则 copy + remove 兜底。
                    Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => {
                        match ios_copy_recursive(&entry.path(), &dst) {
                            Ok(()) => {
                                let _ = std::fs::remove_dir_all(entry.path());
                                true
                            }
                            Err(e2) => {
                                failures += 1;
                                eprintln!(
                                    "[quartz] iOS 嵌套污染迁移：跨设备拷贝 {} 失败（磁盘满？下次启动重试）：{e2}",
                                    entry.path().display()
                                );
                                false
                            }
                        }
                    }
                    Err(e) => {
                        failures += 1;
                        eprintln!(
                            "[quartz] iOS 嵌套污染迁移：搬移 {} 失败（下次启动重试）：{e}",
                            entry.path().display()
                        );
                        false
                    }
                };
                if moved {
                    eprintln!(
                        "[quartz] iOS 嵌套污染迁移：{} -> {}",
                        entry.path().display(),
                        dst.display()
                    );
                }
            }
        }
        if failures > 0 {
            eprintln!("[quartz] iOS 嵌套污染迁移：{failures} 项搬移失败，垃圾树保留待下次启动重试");
            return true;
        }
        match std::fs::remove_dir_all(&junk) {
            Ok(()) => eprintln!(
                "[quartz] iOS 嵌套污染迁移：垃圾树 {} 已清除",
                junk.display()
            ),
            Err(e) => eprintln!(
                "[quartz] iOS 嵌套污染迁移：垃圾树 {} 清除失败（下次启动重试）：{e}",
                junk.display()
            ),
        }
        true
    }

    /// 递归拷贝（跨设备 rename 失败的兜底路径）；IO 错误上抛由调用方记录。
    /// 注意 std::fs::copy 追随符号链接拷贝目标内容 —— 沙盒内 .minecraft 顶层
    /// 出现符号链接的概率可忽略，语义损失可接受。
    #[cfg(target_os = "ios")]
    fn ios_copy_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
        if src.is_dir() {
            std::fs::create_dir_all(dst)?;
            for entry in std::fs::read_dir(src)? {
                let entry = entry?;
                ios_copy_recursive(&entry.path(), &dst.join(entry.file_name()))?;
            }
            Ok(())
        } else {
            std::fs::copy(src, dst).map(|_| ())
        }
    }

    let diag = StorageDiag {
        mode,
        root: paths::game_root(),
        layout_ok: layout.is_ok(),
        layout_error: layout.err().map(|e| format!("{e}")),
    };
    eprintln!(
        "[quartz] 存储初始化：mode={} root={} jres={}",
        diag.mode,
        diag.root.display(),
        paths::runtime_dir().display()
    );
    diag
}

pub(crate) fn storage_json(diag: &StorageDiag) -> serde_json::Value {
    json!({
        "gameDir": diag.root.to_string_lossy(),
        "storageMode": diag.mode,
        "layoutOk": diag.layout_ok,
        "layoutError": diag.layout_error,
        "fullAccess": storage_permission_granted(),
        "freeBytes": quartz_core::space::free_space(&diag.root),
    })
}

// ---------------------------------------------------------------------------
// 崩溃证据落盘 + 启动自愈（v8「一打开就闪退」加固）
// ---------------------------------------------------------------------------
//
// 「闪退」的三类根因都在这里落证据 / 自愈：
// 1. Rust panic（任意线程）：panic hook 追加标记到唯一崩溃日志，下次启动 UI 横幅
//    直接展示原因 —— 不再是黑盒闪退；
// 2. Java/Kotlin 未捕获异常：QuartzApp（gen/android）同一文件追加 JAVA 标记；
// 3. WebView 状态损坏导致的打开即崩：QuartzApp 检测 2 分钟内 ≥2 次崩溃，
//    在 WebView 创建前清理 app_webview（Chromium profile）自愈。
//
// 另：失败下载每次重试都留下大文件（.qz-part/.part/.staging，PoJav APK 154MB /
// JRE pack 38MB），反复失败会把 userdata 分区塞满 —— FUSE 与应用私有目录同分区，
// 塞满后 WebView 无法初始化即「打开就闪退」。启动时自动清理残留 + 下载前空间
// 门槛（space 模块）从根上折断这个循环。

/// 崩溃日志唯一权威路径（run() 最早阶段解析；panic hook 与 get_diagnostics 共用）。
/// Android 用内部私有目录（必定可写，无需任何权限）。
pub(crate) static CRASH_LOG: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

pub(crate) fn crash_log_path() -> PathBuf {
    #[cfg(target_os = "android")]
    {
        if let Some(p) = resolve_android_internal() {
            return p.join("crash").join("quartz-crash.log");
        }
        // JNI 不可用时的壳层回退（应用私有目录固定路径）
        PathBuf::from("/data/data/com.quartz.launcher/files/crash/quartz-crash.log")
    }
    #[cfg(not(target_os = "android"))]
    {
        paths::game_root().join("logs").join("quartz-crash.log")
    }
}

/// 追加一条崩溃标记。格式（Rust/Java 两端约定，QuartzApp.kt 同款解析）：
/// `==== CRASH @<epoch秒> <KIND> ====` 换行正文。失败静默（panic hook 内不能报错）。
pub(crate) fn append_crash_marker(kind: &str, body: &str) {
    let Some(path) = CRASH_LOG.get() else { return };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let epoch = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    use std::io::Write as _;
    let text = format!("==== CRASH @{epoch} {kind} ====\n{body}\n");
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(f, "{text}");
        let _ = f.flush();
    }
    // 授权时同步一份到公共目录：用户可用文件管理器直接取出日志（不依赖 UI）
    #[cfg(target_os = "android")]
    {
        if storage_permission_granted() {
            let public = paths::game_root().join("logs").join("quartz-crash.log");
            if let Some(parent) = public.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(public)
            {
                let _ = writeln!(f, "{text}");
            }
        }
    }
}

/// 安装 panic hook：Rust panic（任意线程）先落盘再交回默认打印（logcat 保留）。
/// 必须在 tauri::Builder 构建前调用 —— setup 钩子/主线程 panic 由此才有证据。
pub(crate) fn install_panic_hook() {
    let _ = CRASH_LOG.set(crash_log_path());
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "未知位置".into());
        let msg = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "非字符串 panic 载荷".into());
        let thread = std::thread::current()
            .name()
            .unwrap_or("<unnamed>")
            .to_string();
        let bt = std::backtrace::Backtrace::force_capture().to_string();
        let bt_tail = bt
            .lines()
            .filter(|l| !l.trim().is_empty())
            .take(40)
            .collect::<Vec<_>>()
            .join("\n");
        append_crash_marker(
            "RUST-PANIC",
            &format!(
                "thread: {thread}\nlocation: {location}\nmessage: {msg}\nbacktrace(40):\n{bt_tail}"
            ),
        );
        eprintln!("[quartz-panic] {msg} @ {location}");
        default_hook(info);
    }));
}

/// 清理失败下载残留的临时文件（*.qz-part / *.part / *.tmp 与 .*.staging 目录）。
/// 只动顶层明确的临时名，绝不碰正常数据。返回回收字节数（eprintln 汇报）。
pub(crate) fn cleanup_stale_partials() {
    let roots = [paths::runtime_dir(), paths::game_root()];
    let mut reclaimed: u64 = 0;
    for root in roots {
        for entry in std::fs::read_dir(&root).into_iter().flatten().flatten() {
            let p = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let is_dir = p.is_dir();
            let stale_part = !is_dir
                && (name.ends_with(".qz-part")
                    || name.ends_with(".part")
                    || name.ends_with(".tmp"));
            let stale_staging = is_dir && name.starts_with('.') && name.ends_with(".staging");
            if stale_part || stale_staging {
                let size = entry
                    .metadata()
                    .map(|m| if m.is_dir() { 0 } else { m.len() })
                    .unwrap_or(0);
                let ok = if is_dir {
                    std::fs::remove_dir_all(&p).is_ok()
                } else {
                    std::fs::remove_file(&p).is_ok()
                };
                if ok {
                    reclaimed += size;
                    eprintln!(
                        "[quartz] 已清理残留下载缓存：{}（{} 字节）",
                        p.display(),
                        size
                    );
                }
            }
        }
    }
    if reclaimed > 0 {
        eprintln!("[quartz] 共回收残留下载缓存 {} 字节", reclaimed);
    }
}

/// 下载类命令的可用空间下限（精确需求在 core 各下载函数内按实际字节数校验）。
pub(crate) const DOWNLOAD_FLOOR: u64 = 200 * 1024 * 1024;

/// 下载前底线检查：可用空间 < 200MB 直接拦（ENOSPC 在 WebView/系统层面后果严重）。
pub(crate) fn check_download_floor(target: &Path) -> Result<(), String> {
    match quartz_core::space::free_space(target) {
        Some(free) if free < DOWNLOAD_FLOOR => Err(quartz_core::space::insufficient(
            DOWNLOAD_FLOOR,
            free,
            "执行下载",
        )),
        _ => Ok(()),
    }
}

/// 字符安全截断（按 char 而非字节，避免切断 UTF-8）。
pub(crate) fn clamp_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    s.chars().take(max).collect()
}

/// 从崩溃日志提取最后一个标记块（含标记行，最多 60 行）。
pub(crate) fn last_crash_summary() -> Option<String> {
    let path = CRASH_LOG.get()?;
    let text = std::fs::read_to_string(path).ok()?;
    let mut blocks: Vec<Vec<&str>> = Vec::new();
    for line in text.lines() {
        if line.starts_with("==== CRASH @") {
            blocks.push(vec![line]);
        } else if let Some(last) = blocks.last_mut() {
            last.push(line);
        }
    }
    let last = blocks.last()?;
    let body = last
        .iter()
        .take(60)
        .copied()
        .collect::<Vec<&str>>()
        .join("\n");
    Some(clamp_chars(&body, 3000))
}

/// 最近一次游戏启动日志尾部（SIGABRT/退出码诊断在 UI 上直达，无需文件管理器）。
pub(crate) fn last_launch_tail() -> Option<String> {
    let dir = paths::game_root().join("logs");
    let mut best: Option<(PathBuf, std::time::SystemTime)> = None;
    for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with("launch-") && name.ends_with(".log") {
            let t = e
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
            if best.as_ref().map(|(_, bt)| t > *bt).unwrap_or(true) {
                best = Some((e.path(), t));
            }
        }
    }
    let (p, _) = best?;
    let text = std::fs::read_to_string(&p).ok()?;
    let lines: Vec<&str> = text.lines().collect();
    let tail = lines.len().saturating_sub(60);
    Some(clamp_chars(&lines[tail..].join("\n"), 3000))
}

/// 启动诊断：上次崩溃原因 + 存储剩余 + 最近启动日志尾部（UI 开屏横幅展示）。
#[tauri::command]
pub(crate) fn get_diagnostics() -> serde_json::Value {
    json!({
        "lastCrash": last_crash_summary(),
        "lastLaunchTail": last_launch_tail(),
        "freeBytes": quartz_core::space::free_space(&paths::game_root()),
        "crashLogPath": CRASH_LOG.get().map(|p| p.display().to_string()),
    })
}

/// 递归收集「源存在且目标缺失/不一致」的文件（不覆盖目标已有的同名同尺寸文件）。
pub(crate) fn collect_migrate_files(src: &Path, dst: &Path, out: &mut Vec<(PathBuf, PathBuf, u64)>) {
    let Ok(entries) = std::fs::read_dir(src) else {
        return;
    };
    for entry in entries.flatten() {
        let sp = entry.path();
        let dp = dst.join(entry.file_name());
        if sp.is_dir() {
            collect_migrate_files(&sp, &dp, out);
        } else if sp.is_file() {
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            let dst_size = std::fs::metadata(&dp).map(|m| m.len()).unwrap_or(u64::MAX);
            if dst_size != size {
                out.push((sp, dp, size));
            }
        }
    }
}

/// 后台迁移：把旧根（私有目录）的数据搬到新根（公共标准目录），
/// 经 `quartz://migrate` 事件上报 {percent,done,error}。
pub(crate) fn migrate_root(from: PathBuf, to: PathBuf, app: AppHandle) {
    let mut plan: Vec<(PathBuf, PathBuf, u64)> = Vec::new();
    collect_migrate_files(&from.join(".minecraft"), &to.join(".minecraft"), &mut plan);
    let old_accounts = from.join("accounts.json");
    let new_accounts = to.join("accounts.json");
    let migrate_accounts = old_accounts.exists() && !new_accounts.exists();
    if migrate_accounts {
        let size = std::fs::metadata(&old_accounts)
            .map(|m| m.len())
            .unwrap_or(0);
        plan.push((old_accounts, new_accounts, size));
    }

    if plan.is_empty() {
        let _ = app.emit(
            "quartz://migrate",
            &json!({ "percent": 100.0, "done": true, "error": null }),
        );
        return;
    }

    let total: u64 = plan.iter().map(|(_, _, s)| *s).sum::<u64>().max(1);
    eprintln!(
        "[quartz] 开始迁移存储：{} 个文件（{} 字节）",
        plan.len(),
        total
    );
    let mut copied: u64 = 0;
    let mut last = std::time::Instant::now() - std::time::Duration::from_secs(1);
    for (src, dst, size) in plan {
        if let Some(parent) = dst.parent() {
            if std::fs::create_dir_all(parent).is_err() {
                let _ = app.emit(
                    "quartz://migrate",
                    &json!({ "percent": (copied as f64 / total as f64) * 100.0, "done": false,
                             "error": format!("无法创建目录 {}", parent.display()) }),
                );
                return;
            }
        }
        if std::fs::copy(&src, &dst).is_err() {
            let _ = app.emit(
                "quartz://migrate",
                &json!({ "percent": (copied as f64 / total as f64) * 100.0, "done": false,
                         "error": format!("复制失败：{} -> {}", src.display(), dst.display()) }),
            );
            return;
        }
        copied += size;
        let now = std::time::Instant::now();
        if now.duration_since(last) >= std::time::Duration::from_millis(150) {
            last = now;
            let _ = app.emit(
                "quartz://migrate",
                &json!({ "percent": (copied as f64 / total as f64) * 100.0, "done": false, "error": null }),
            );
        }
    }
    eprintln!("[quartz] 存储迁移完成");
    let _ = app.emit(
        "quartz://migrate",
        &json!({ "percent": 100.0, "done": true, "error": null }),
    );
}

/// 权限变化后重解析存储根；根变化时后台迁移旧数据（幂等，跳过目标已有文件）。
#[tauri::command]
pub(crate) fn reinit_storage(app: AppHandle, state: State<'_, AppState>) -> Result<serde_json::Value, String> {
    let old_root = paths::game_root();
    let diag = init_storage();
    // v0.2.71：根可能变化（授权/回退切换）——事件日志句柄必须同步重定向，
    // 否则根切换后当天事件继续写旧根文件（同 setup 的根因闭环）。
    quartz_core::eventlog::reinit();
    quartz_core::eventlog::event(
        "APP",
        &format!(
            "存储重解析：{}（mode={}，layout_ok={}）",
            diag.root.display(),
            diag.mode,
            diag.layout_ok
        ),
    );
    *STORAGE_DIAG.lock().map_err(|_| "内部状态锁异常")? = Some(diag.clone());
    let new_root = paths::game_root();
    // 游戏运行中不迁移（避免拷贝正在被 JVM 读写的文件）；同时防并发迁移。
    let game_running = state
        .game_pid
        .lock()
        .map_err(|_| "内部状态锁异常")?
        .is_some();
    let mut do_migrate = old_root != new_root && old_root.exists() && !game_running;
    if do_migrate {
        do_migrate = !MIGRATING.swap(true, std::sync::atomic::Ordering::SeqCst);
    }
    if do_migrate {
        let app2 = app.clone();
        std::thread::spawn(move || {
            migrate_root(old_root, new_root, app2);
            MIGRATING.store(false, std::sync::atomic::Ordering::SeqCst);
        });
    }
    Ok(storage_json(&diag))
}

// ---------------------------------------------------------------------------
// 启动器设置（内存分配等；game_root/quartz-settings.json）
// ---------------------------------------------------------------------------

/// 设置文件路径（游戏根目录，不与 .minecraft 冲突）。
pub(crate) fn settings_file() -> PathBuf {
    paths::game_root().join("quartz-settings.json")
}

/// 按当前设备硬件与平台安全余量（含 iOS Jetsam 上限）计算的推荐堆内存。
pub(crate) fn recommended_memory_mb_inner() -> u32 {
    let hw = quartz_core::jvm_tuner::detect_hardware();
    quartz_core::jvm_tuner::recommended_memory_mb(&hw).clamp(512, 8192)
}

/// 是否启用「内存自动调整」：新装默认开启，已有手动 memoryMb 且未显式开启时保持手动。
pub(crate) fn is_auto_memory_enabled_inner() -> bool {
    let Ok(text) = std::fs::read_to_string(settings_file()) else {
        return true;
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
        return true;
    };
    if let Some(enabled) = v["autoMemory"].as_bool() {
        return enabled;
    }
    v.get("memoryMb").and_then(|x| x.as_u64()).is_none()
}

/// 读取内存分配（自动模式按设备推荐；手动模式读取保存值，越界回退推荐值）。
pub(crate) fn get_memory_mb_inner() -> u32 {
    if is_auto_memory_enabled_inner() {
        return recommended_memory_mb_inner();
    }
    let Ok(text) = std::fs::read_to_string(settings_file()) else {
        return recommended_memory_mb_inner();
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
        return recommended_memory_mb_inner();
    };
    let mb = v["memoryMb"].as_u64().unwrap_or(0) as u32;
    if (512..=8192).contains(&mb) {
        mb
    } else {
        recommended_memory_mb_inner()
    }
}

/// 读取内存分配（UI 设置页）。
#[tauri::command]
pub(crate) fn get_memory_mb() -> u32 {
    get_memory_mb_inner()
}

/// 读取是否开启内存自动调整（UI 设置页）。
#[tauri::command]
pub(crate) fn get_auto_memory() -> bool {
    is_auto_memory_enabled_inner()
}

/// 切换内存自动调整；开启时立即按当前设备计算推荐堆内存并返回生效值。
#[tauri::command]
pub(crate) fn set_auto_memory(enabled: bool) -> Result<u32, String> {
    let path = settings_file();
    let mut v = serde_json::from_str::<serde_json::Value>(
        &std::fs::read_to_string(&path).unwrap_or_else(|_| "{}".into()),
    )
    .unwrap_or_else(|_| serde_json::json!({}));
    v["autoMemory"] = serde_json::json!(enabled);
    let resolved = if enabled {
        let rec = recommended_memory_mb_inner();
        v["memoryMb"] = serde_json::json!(rec);
        rec
    } else {
        let saved = v["memoryMb"].as_u64().unwrap_or(0) as u32;
        if (512..=8192).contains(&saved) {
            saved
        } else {
            let rec = recommended_memory_mb_inner();
            v["memoryMb"] = serde_json::json!(rec);
            rec
        }
    };
    std::fs::write(
        &path,
        serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    Ok(resolved)
}

/// 保存手动内存分配（512–8192MB，256MB 步进由 UI 控制；越界拒绝，并关闭自动调整）。
#[tauri::command]
pub(crate) fn set_memory_mb(mb: u32) -> Result<(), String> {
    if !(512..=8192).contains(&mb) {
        return Err("内存范围应为 512–8192 MB".into());
    }
    let path = settings_file();
    let mut v = serde_json::from_str::<serde_json::Value>(
        &std::fs::read_to_string(&path).unwrap_or_else(|_| "{}".into()),
    )
    .unwrap_or_else(|_| serde_json::json!({}));
    v["memoryMb"] = serde_json::json!(mb);
    v["autoMemory"] = serde_json::json!(false);
    std::fs::write(
        &path,
        serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// 资产完整性（v9「资源自动化」）：状态查询 + 一键修复 + 启动前自动补全
// ---------------------------------------------------------------------------

/// 资产完整性状态（stat-only 秒级扫描；设置页展示）。
#[tauri::command]
pub(crate) fn assets_status(version_id: String) -> Result<serde_json::Value, String> {
    match instance::count_missing_assets(&version_id) {
        Ok(s) => Ok(json!({
            "indexPresent": !s.index_id.is_empty(),
            "indexId": s.index_id,
            "total": s.total,
            "missing": s.missing,
            "missingBytes": s.missing_bytes,
        })),
        Err(e) => Err(e.to_string()),
    }
}

/// 一键修复资产（只补缺失对象；进度走 download://progress 事件，与游戏下载同通道）。
#[tauri::command]
pub(crate) async fn repair_assets(
    version_id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<usize, String> {
    {
        let mut busy = state.downloading.lock().map_err(|_| "内部状态锁异常")?;
        if *busy {
            return Err("已有下载任务正在进行，请等待完成后再试".to_string());
        }
        *busy = true;
    }
    check_download_floor(&paths::game_root())?;
    let busy = state.downloading.clone();
    let app2 = app.clone();
    let task_id = format!("repair-{version_id}");
    quartz_core::game::TaskSystem::global().begin(&task_id, "repair", &format!("修复资源 {version_id}"));
    tauri::async_runtime::spawn(async move {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<instance::DownloadProgress>(128);
        let forwarder_app = app2.clone();
        let task_id_events = task_id.clone();
        let forwarder = tokio::spawn(async move {
            while let Some(ev) = rx.recv().await {
                track_task(&task_id_events, &ev);
                let _ = forwarder_app.emit("download://progress", &ev);
            }
        });
        let client = meta::http_client();
        let result = instance::repair_assets(&client, &version_id, tx).await;
        match &result {
            Ok(_) => quartz_core::game::TaskSystem::global().finish(&task_id, "修复完成"),
            Err(e) => quartz_core::game::TaskSystem::global().fail(&task_id, &e.to_string()),
        }
        if let Err(e) = &result {
            let _ = app2.emit(
                "download://progress",
                &instance::DownloadProgress {
                    stage: "error".to_string(),
                    current: 0,
                    total: 0,
                    percent: 0.0,
                    file: String::new(),
                    done: false,
                    error: Some(e.to_string()),
                },
            );
        }
        drop(result);
        if let Ok(mut busy) = busy.lock() {
            *busy = false;
        }
        let _ = forwarder.await;
    });
    Ok(0)
}

/// 启动前自动补全缺失资产（进度写启动控制台；缺失为 0 时瞬时返回）。
/// v0.2.56：block_on 改纯 await —— 此前在 async 命令（launch_game）内嵌套
/// runtime block_on，阻塞 tokio 工作线程且与内部任务抢调度，弱网/大包时
/// 整个启动链表现为「卡死」（用户实测：直接启动卡住，手动点运行时管理页
/// 的下载按钮 —— spawn 非阻塞路径 —— 反而可用）。同款修复：ensure_lwjgl_pack /
/// ensure_renderer / ensure_turnip_pack 三处。
pub(crate) async fn ensure_assets_ready(version_id: &str, app: &AppHandle) -> Result<(), String> {
    let status = instance::count_missing_assets_strict(version_id).map_err(|e| e.to_string())?;
    if status.index_id.is_empty() {
        return Err(format!(
            "版本 {version_id} 清单中未声明资产索引（assetIndex），请重新下载该版本"
        ));
    }
    if status.missing == 0 {
        return Ok(());
    }
    // v0.2.43：同步发结构化阶段事件（launch://progress），主页覆盖层可见。
    emit_launch_phase(
        app,
        "assets",
        "补全游戏资源",
        0.0,
        &format!(
            "缺失 {} 个文件（约 {}）",
            status.missing,
            quartz_core::space::human_bytes(status.missing_bytes)
        ),
    );
    app.emit(
        "launch://log",
        &LaunchLog {
            source: "quartz".into(),
            line: format!(
                "[quartz] 检测到 {} 个缺失资产文件（约 {}），启动前自动补全…",
                status.missing,
                quartz_core::space::human_bytes(status.missing_bytes)
            ),
        },
    )
    .ok();
    let (tx, mut rx) = tokio::sync::mpsc::channel::<instance::DownloadProgress>(128);
    let app2 = app.clone();
    let forwarder = tauri::async_runtime::spawn(async move {
        while let Some(ev) = rx.recv().await {
            // v0.2.43：结构化阶段事件与文本日志同步发（主页 LaunchOverlay 消费前者）。
            if ev.stage == "error" {
                emit_launch_phase(
                    &app2,
                    "error",
                    "资源补全失败",
                    100.0,
                    &ev.error.clone().unwrap_or_default(),
                );
            } else if ev.stage == "done" {
                emit_launch_phase(&app2, "assets", "补全游戏资源", 100.0, "完成");
            } else {
                emit_launch_phase(
                    &app2,
                    "assets",
                    "补全游戏资源",
                    ev.percent,
                    &format!(
                        "{}/{}",
                        quartz_core::space::human_bytes(ev.current),
                        quartz_core::space::human_bytes(ev.total)
                    ),
                );
            }
            let line = if ev.stage == "error" {
                format!("[quartz] 资产修复错误：{}", ev.error.unwrap_or_default())
            } else if ev.stage == "done" {
                "[quartz] 资产补全完成".to_string()
            } else {
                format!(
                    "[quartz] 资产修复 {}%（{}/{}）",
                    ev.percent as u32,
                    quartz_core::space::human_bytes(ev.current),
                    quartz_core::space::human_bytes(ev.total)
                )
            };
            let _ = app2.emit(
                "launch://log",
                &LaunchLog {
                    source: "quartz".into(),
                    line,
                },
            );
        }
    });
    let client = meta::http_client();
    let vid = version_id.to_string();
    instance::repair_assets(&client, &vid, tx)
        .await
        .map(|n| {
            let _ = n;
        })
        .map_err(|e| format!("资产自动补全失败（可在设置页手动重试）：{e}"))?;
    let _ = forwarder.await; // 排空进度事件（含 done/error 终态）
    Ok(())
}

/// 启动前客户端主 JAR 完整性校验（存在性 + 字节数 + SHA-1），缺失或损坏则自动重下。
pub(crate) async fn ensure_client_jar_ready(version_id: &str, app: &AppHandle) -> Result<(), String> {
    let status = instance::check_client_jar(version_id)
        .map_err(|e| format!("客户端主程序完整性检查失败：{e}"))?;
    if status.valid {
        return Ok(());
    }
    launcher_log(&format!(
        "Java 启动前完整性校验：客户端 {}.jar 缺失或 SHA-1 不匹配（约 {}），自动修复",
        status.version_id,
        quartz_core::space::human_bytes(status.missing_bytes)
    ));
    app.emit(
        "launch://log",
        &LaunchLog {
            source: "quartz".into(),
            line: format!(
                "[quartz] 检测到客户端 {}.jar 缺失或损坏（约 {}），启动前自动修复…",
                status.version_id,
                quartz_core::space::human_bytes(status.missing_bytes)
            ),
        },
    )
    .ok();
    emit_launch_phase(
        app,
        "integrity",
        "修复客户端主程序",
        12.0,
        &format!("{}.jar", status.version_id),
    );
    let (tx, mut rx) = tokio::sync::mpsc::channel::<instance::DownloadProgress>(64);
    let app2 = app.clone();
    let jar_label = format!("{}.jar", status.version_id);
    let forwarder = tauri::async_runtime::spawn(async move {
        while let Some(ev) = rx.recv().await {
            if ev.stage == "error" {
                emit_launch_phase(
                    &app2,
                    "error",
                    "客户端主程序修复失败",
                    100.0,
                    &ev.error.clone().unwrap_or_default(),
                );
            } else if ev.stage == "done" {
                emit_launch_phase(&app2, "integrity", "修复客户端主程序", 100.0, "完成");
            } else {
                emit_launch_phase(
                    &app2,
                    "integrity",
                    "修复客户端主程序",
                    ev.percent,
                    &format!(
                        "{} {}/{}",
                        jar_label,
                        quartz_core::space::human_bytes(ev.current),
                        quartz_core::space::human_bytes(ev.total)
                    ),
                );
            }
        }
    });
    let client = meta::http_client();
    let vid = version_id.to_string();
    instance::repair_client_jar(&client, &vid, tx)
        .await
        .map_err(|e| format!("客户端主程序自动修复失败：{e}"))?;
    let _ = forwarder.await;
    app.emit(
        "launch://log",
        &LaunchLog {
            source: "quartz".into(),
            line: format!("[quartz] 客户端 {}.jar 修复完成", status.version_id),
        },
    )
    .ok();
    Ok(())
}

/// 启动前依赖库完整性兜底：当版本是通过 Sunrise 共享仓库下载（只含 26.3.jar + assets，
/// 不含 Java 版 libraries/）或历史安装中断导致 classpath 缺 jar 时，启动前自动补齐
/// 全部缺失 Maven 库，避免 JVM 启动即报 NoClassDefFoundError。
pub(crate) async fn ensure_libraries_ready(version_id: &str, app: &AppHandle) -> Result<(), String> {
    let skip_lwjgl = cfg!(any(target_os = "ios", target_os = "android"));
    let status = instance::count_missing_libraries(version_id, skip_lwjgl)
        .map_err(|e| format!("依赖库完整性检查失败：{e}"))?;
    if status.missing == 0 {
        return Ok(());
    }
    launcher_log(&format!(
        "Java 启动前补全依赖库：v{version_id} 缺失 {} 个库（约 {}）",
        status.missing,
        quartz_core::space::human_bytes(status.missing_bytes)
    ));
    app.emit(
        "launch://log",
        &LaunchLog {
            source: "quartz".into(),
            line: format!(
                "[quartz] 检测到 {} 个缺失依赖库（约 {}），启动前自动补全…",
                status.missing,
                quartz_core::space::human_bytes(status.missing_bytes)
            ),
        },
    )
    .ok();
    emit_launch_phase(
        app,
        "libraries",
        "补全依赖库",
        25.0,
        &format!("缺失 {} 个库", status.missing),
    );
    let (tx, mut rx) = tokio::sync::mpsc::channel::<instance::DownloadProgress>(128);
    let app2 = app.clone();
    let forwarder = tauri::async_runtime::spawn(async move {
        while let Some(ev) = rx.recv().await {
            if ev.stage == "error" {
                emit_launch_phase(
                    &app2,
                    "error",
                    "依赖库补全失败",
                    100.0,
                    &ev.error.clone().unwrap_or_default(),
                );
            } else if ev.stage == "done" {
                emit_launch_phase(&app2, "libraries", "补全依赖库", 100.0, "完成");
            } else {
                emit_launch_phase(
                    &app2,
                    "libraries",
                    "补全依赖库",
                    ev.percent,
                    &format!(
                        "{}/{}",
                        quartz_core::space::human_bytes(ev.current),
                        quartz_core::space::human_bytes(ev.total)
                    ),
                );
            }
            let line = if ev.stage == "error" {
                format!("[quartz] 依赖库补全错误：{}", ev.error.unwrap_or_default())
            } else if ev.stage == "done" {
                "[quartz] 依赖库补全完成".to_string()
            } else {
                format!(
                    "[quartz] 依赖库补全 {}%（{}/{}）",
                    ev.percent as u32,
                    quartz_core::space::human_bytes(ev.current),
                    quartz_core::space::human_bytes(ev.total)
                )
            };
            let _ = app2.emit(
                "launch://log",
                &LaunchLog {
                    source: "quartz".into(),
                    line,
                },
            );
        }
    });
    let client = meta::http_client();
    let vid = version_id.to_string();
    instance::repair_libraries(&client, &vid, skip_lwjgl, tx)
        .await
        .map_err(|e| format!("依赖库自动补全失败：{e}"))?;
    let _ = forwarder.await;
    Ok(())
}

// ---------------------------------------------------------------------------
// 启动器事件日志（launcher-*.log 落盘）
// ---------------------------------------------------------------------------

/// 启动器事件日志落盘（launcher-YYYYMMDD.log，paths::logs_dir =
/// `<根>/.minecraft/logs`，list_logs / read_log_tail 的 launcher-* 分支
/// 已扫该目录 —— v0.2.66 补了读取端，本轮补写入端）。
///
/// 背景（用户 v0.2.69 实机反馈「启动器日志只在 Java 版启动 MC 时才生成，
/// 平时的事件都不会生成启动器日志」实锤）：launch-*.log 是 Java 游戏进程
/// stdout/stderr 重定向文件（game_bridge 启动链创建，只有 Java 启动才存在）；
/// 启动器自身事件（一键配置、原生引擎 JNI 链各步、引擎状态错误）此前只进
/// 内存控制台，重启即丢、排障无从下手。本函数把启动器事件逐条 append 落盘，
/// 重启后日志页「启动日志」列表直接可见，与游戏日志分文件不混淆。
///
/// 无 chrono 依赖：SystemTime epoch 手动换算 UTC（civil_from_days 算法，
/// Howard Hinnant 同名算法逐行移植）；日志价值在时序与内容，时区偏差可接受。
/// 全局 Mutex 串行化防多线程 append 交错；打开失败静默（日志不能拖垮主链路，
/// 存储不可用时 UI 状态卡仍是主诊断通道）。
pub fn launcher_log(line: &str) {
    use std::sync::Mutex;
    static LOCK: std::sync::OnceLock<Mutex<()>> = std::sync::OnceLock::new();
    let _guard = LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());

    fn civil_from_days(z: i64) -> (i64, u32, u32) {
        let z = z + 719_468;
        let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
        let doe = (z - era * 146_097) as u64;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
        let y = yoe as i64 + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        (if m <= 2 { y + 1 } else { y }, m, d)
    }

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let secs = now.as_secs();
    let (y, m, d) = civil_from_days((secs / 86_400) as i64);
    let rem = secs % 86_400;
    let stamp = format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    );
    let dir = paths::logs_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(format!("launcher-{y:04}{m:02}{d:02}.log"));
    // v0.2.72：主根打开失败自动回退内部私有目录（必定可写）——
    // 「启动即落盘」在任何存储语义下成立，不再静默丢失。
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .ok();
    if file.is_none() {
        for dir in paths::log_dirs().into_iter().skip(1) {
            let _ = std::fs::create_dir_all(&dir);
            let p = dir.join(format!("launcher-{y:04}{m:02}{d:02}.log"));
            if let Ok(f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&p)
            {
                file = Some(f);
                break;
            }
        }
    }
    if let Some(mut f) = file {
        use std::io::Write as _;
        let _ = writeln!(f, "[{stamp}] {line}");
    }
}

// ---------------------------------------------------------------------------
// 启动日志查看（设置页：最近日志列表 + 尾部读取）
// ---------------------------------------------------------------------------

/// UI 侧低频事件落盘（v0.2.71）：页面切换、登录动作、引擎启停等前端可见
/// 事件由前端逐条交给本命令进 launcher-YYYYMMDD.log —— 用户裁定「就算
/// 启动器启动什么都不干都必须要有日志」，事件日志不能只覆盖后端链路。
#[tauri::command]
pub(crate) fn log_event(cat: String, msg: String) {
    quartz_core::eventlog::event(&cat, &msg);
}

/// 日志链自诊断（v0.2.72）：主目录/兑底目录/实际成功写入目录/失败计数/
/// 最近错误 —— 日志页自诊断卡数据源。「没有日志」从此可判：写入目标
/// 不可写（看 last_error）还是读取端目录漂移（看 last_ok_dir）。
#[tauri::command]
pub(crate) fn log_diagnostics() -> serde_json::Value {
    quartz_core::eventlog::diagnostics()
}

/// 日志文件条目。
#[derive(Serialize)]
pub struct LogEntry {
    pub name: String,
    pub size: u64,
    pub modified_ms: u64,
}

/// 列出启动日志（launch-*.log / game-*.log / launcher-*.log /
/// quartz-crash.log，按修改时间倒序，最多 16 条）。
/// v0.2.66 热修：同时扫描两个日志目录 —— 游戏日志在 `<根>/logs`，
/// 启动器事件日志（launcher-*.log）在 `<根>/.minecraft/logs`（paths::logs_dir），
/// 此前只扫前者导致日志页面永远看不到启动器日志。
pub(crate) fn collect_hs_err_in_dir(dir: &std::path::Path, depth: usize, out: &mut Vec<(std::time::SystemTime, std::path::PathBuf)>) {
    if depth == 0 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let path = e.path();
        if path.is_dir() {
            collect_hs_err_in_dir(&path, depth - 1, out);
        } else if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            if name.starts_with("hs_err_") && name.ends_with(".log") {
                let mtime = e
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .unwrap_or(std::time::UNIX_EPOCH);
                out.push((mtime, path));
            }
        }
    }
}

pub(crate) fn find_hs_err_logs() -> Vec<std::path::PathBuf> {
    let mut found: Vec<(std::time::SystemTime, std::path::PathBuf)> = Vec::new();
    for dir in [paths::game_root().join("logs"), paths::logs_dir()] {
        collect_hs_err_in_dir(&dir, 1, &mut found);
    }
    collect_hs_err_in_dir(&paths::minecraft_dir().join("instances"), 4, &mut found);
    let legacy_instances = paths::game_root().join(".minecraft").join("instances");
    if legacy_instances != paths::minecraft_dir().join("instances") {
        collect_hs_err_in_dir(&legacy_instances, 4, &mut found);
    }
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found.into_iter().map(|(_, p)| p).collect()
}

pub(crate) fn copy_if_newer(src: &std::path::Path, dst: &std::path::Path) {
    let Ok(s_meta) = std::fs::metadata(src) else {
        return;
    };
    if !s_meta.is_file() {
        return;
    }
    let s_mtime = s_meta.modified().unwrap_or(std::time::UNIX_EPOCH);
    let should_copy = match std::fs::metadata(dst) {
        Ok(d_meta) => s_mtime > d_meta.modified().unwrap_or(std::time::UNIX_EPOCH),
        Err(_) => true,
    };
    if should_copy {
        if let Some(parent) = dst.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::copy(src, dst);
    }
}

/// 将历史或外部模块分散落盘的日志（.minecraft/logs/launcher-*、sunrise/sunrise-engine.log、
/// crash/*、.minecraft/instances/**/hs_err_*）自动集中同步到 `<game_root>/logs/`。
pub(crate) fn centralize_scattered_logs() {
    let unified = paths::logs_dir();
    let _ = std::fs::create_dir_all(&unified);

    for old_dir in [
        paths::minecraft_dir().join("logs"),
        paths::game_root().join("crash"),
    ] {
        if let Ok(rd) = std::fs::read_dir(&old_dir) {
            for e in rd.flatten() {
                let path = e.path();
                if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                    let is_quartz = (name.starts_with("launcher-") && name.ends_with(".log"))
                        || (name.starts_with("launch-") && name.ends_with(".log"))
                        || (name.starts_with("game-") && name.ends_with(".log"))
                        || (name.starts_with("objc-crash-") && name.ends_with(".log"))
                        || name == "signal-crash.log"
                        || name == "quartz-crash.log";
                    if is_quartz {
                        copy_if_newer(&path, &unified.join(name));
                    }
                }
            }
        }
    }

    let old_sunrise = paths::game_root().join("sunrise").join("sunrise-engine.log");
    copy_if_newer(&old_sunrise, &unified.join("sunrise-engine.log"));

    for hp in find_hs_err_logs() {
        if let Some(name) = hp.file_name() {
            let dst = unified.join(name);
            if hp != dst {
                copy_if_newer(&hp, &dst);
            }
        }
    }
}

#[tauri::command]
pub(crate) fn list_logs() -> Vec<LogEntry> {
    centralize_scattered_logs();
    let mut out: Vec<LogEntry> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    // v0.2.72：加扫 Android 内部私有目录（paths::log_dirs 兜底位）——
    // 主根写入失败时 eventlog/launcher_log 会兑底到此，读取端必须同扫。
    let mut dirs = vec![paths::game_root().join("logs"), paths::logs_dir()];
    dirs.extend(paths::log_dirs().into_iter().skip(1));
    for dir in dirs {
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if !(name.starts_with("launch-") && name.ends_with(".log"))
                    && !(name.starts_with("game-") && name.ends_with(".log"))
                    && !(name.starts_with("launcher-") && name.ends_with(".log"))
                    && !(name.starts_with("hs_err_") && name.ends_with(".log"))
                    && !(name.starts_with("objc-crash-") && name.ends_with(".log"))
                    && name != "signal-crash.log"
                    && name != "quartz-crash.log"
                {
                    continue;
                }
                // 两目录可能同时存在同名文件（如 quartz-crash.log）：去重取首个。
                if !seen.insert(name.clone()) {
                    continue;
                }
                let meta = e.metadata().ok();
                let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
                let modified_ms = meta
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                out.push(LogEntry {
                    name,
                    size,
                    modified_ms,
                });
            }
        }
    }
    // v0.2.79：Rust 引擎日志（sunrise-engine.log）纳入日志页 —— 此前引擎
    // 落了盘（v0.2.74 起 Android filesDir 根）但扫描面不认，用户在日志页
    // 永远看不到 Rust 26.3 的启动日志。两个落盘点：Android filesDir 根
    // （NativeActivity / host_jni 两条路径同位置）与 iOS
    // <game_root>/sunrise/（sunrise_embed_set_log_file 桥接）；两候选取
    // mtime 新者入列（同名单条）。
    {
        let candidates = [
            Some(paths::logs_dir().join("sunrise-engine.log")),
            paths::internal_files_root().map(|p| p.join("sunrise-engine.log")),
            Some(paths::game_root().join("sunrise").join("sunrise-engine.log")),
        ];
        let mut best: Option<(std::time::SystemTime, std::path::PathBuf)> = None;
        for cand in candidates.into_iter().flatten() {
            if let Ok(meta) = std::fs::metadata(&cand) {
                let mtime = meta.modified().ok();
                let newer = match &best {
                    None => true,
                    Some((b, _)) => mtime > Some(*b),
                };
                if newer {
                    best = Some((mtime.unwrap_or(std::time::UNIX_EPOCH), cand));
                }
            }
        }
        if let Some((_, path)) = best {
            if let Ok(meta) = std::fs::metadata(&path) {
                out.push(LogEntry {
                    name: "sunrise-engine.log".into(),
                    size: meta.len(),
                    modified_ms: meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_millis() as u64)
                        .unwrap_or(0),
                });
            }
        }
    }
    // 崩溃日志（内部目录）也纳入展示
    if let Some(p) = CRASH_LOG.get() {
        if let Ok(meta) = std::fs::metadata(p) {
            out.push(LogEntry {
                name: "quartz-crash.log".into(),
                size: meta.len(),
                modified_ms: meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0),
            });
        }
    }
    for path in find_hs_err_logs() {
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            continue;
        };
        if !seen.insert(name.clone()) {
            continue;
        }
        if let Ok(meta) = std::fs::metadata(&path) {
            out.push(LogEntry {
                name,
                size: meta.len(),
                modified_ms: meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0),
            });
        }
    }
    out.sort_by_key(|e| std::cmp::Reverse(e.modified_ms));
    out.truncate(16);
    out
}

/// 读取日志尾部（最多 300 行，单行截断 500 字符；读 quartz-crash.log 时取内部目录）。
/// v0.2.66 热修：launcher-*.log 在 `<根>/.minecraft/logs`，与游戏日志分目录解析。
#[tauri::command]
pub(crate) fn read_log_tail(name: String) -> Result<String, String> {
    if name.contains("..") || name.contains('/') || name.contains('\\') {
        return Err("非法日志名".into());
    }
    let path = if name == "quartz-crash.log" {
        CRASH_LOG.get().cloned().ok_or("崩溃日志不可用")?
    } else if name == "sunrise-engine.log" {
        // v0.2.79：Rust 引擎日志双候选（Android filesDir 根 / iOS
        // <game_root>/sunrise/），与 list_logs 同口径。
        let candidates = [
            Some(paths::logs_dir().join("sunrise-engine.log")),
            paths::internal_files_root().map(|p| p.join("sunrise-engine.log")),
            Some(paths::game_root().join("sunrise").join("sunrise-engine.log")),
        ];
        candidates
            .into_iter()
            .flatten()
            .find(|p| p.is_file())
            .ok_or("引擎日志不存在（本机尚未启动过 Rust 26.3）")?
    } else if name.starts_with("hs_err_") && name.ends_with(".log") {
        find_hs_err_logs()
            .into_iter()
            .find(|p| p.file_name().and_then(|n| n.to_str()) == Some(name.as_str()))
            .ok_or("未找到对应 hs_err 日志")?
    } else if name.starts_with("launcher-") {
        paths::logs_dir().join(&name)
    } else {
        paths::game_root().join("logs").join(&name)
    };
    let text = std::fs::read_to_string(&path).map_err(|e| format!("读取失败：{e}"))?;
    let lines: Vec<String> = text
        .lines()
        .rev()
        .take(300)
        .map(|l| clamp_chars(l, 500))
        .collect();
    Ok(lines.into_iter().rev().collect::<Vec<_>>().join("\n"))
}

pub(crate) fn read_tail_file(path: &std::path::Path, max_lines: usize) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let lines: Vec<String> = text
        .lines()
        .rev()
        .take(max_lines)
        .map(|l| clamp_chars(l, 500))
        .collect();
    if lines.is_empty() {
        return None;
    }
    Some(lines.into_iter().rev().collect::<Vec<_>>().join("\n"))
}

pub(crate) fn newest_file_matching(dir: &std::path::Path, prefix: &str, suffix: &str) -> Option<std::path::PathBuf> {
    let rd = std::fs::read_dir(dir).ok()?;
    let mut best: Option<(std::time::SystemTime, std::path::PathBuf)> = None;
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.starts_with(prefix) || !name.ends_with(suffix) {
            continue;
        }
        let mtime = e
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .unwrap_or(std::time::UNIX_EPOCH);
        if best.as_ref().map(|(t, _)| mtime > *t).unwrap_or(true) {
            best = Some((mtime, e.path()));
        }
    }
    best.map(|(_, p)| p)
}

/// 一键汇总排障包：环境信息 + 最新 launch-*.log + 最新 launcher-*.log +
/// sunrise-engine.log + 最新崩溃日志 + 前端控制台尾部，同时落盘到 logs/quartz-diag-latest.txt。
#[tauri::command]
pub(crate) fn export_diagnostic_bundle(console_tail: Option<String>) -> Result<String, String> {
    let hal = platform::default_hal();
    let mut sections: Vec<String> = Vec::new();
    let mut header = format!(
        "=== Quartz 排障汇总 ===\n版本: {} | 系统: {} | 架构: {}\n目录: {}",
        env!("CARGO_PKG_VERSION"),
        hal.os().rule_name(),
        host_arch(),
        paths::game_root().display()
    );
    #[cfg(target_os = "ios")]
    {
        let info = ios_bridge::preflight_info();
        header.push_str(&format!("\niOS 环境: {info}"));
    }
    sections.push(header);

    if let Some(p) = newest_file_matching(&paths::game_root().join("logs"), "launch-", ".log") {
        if let Some(body) = read_tail_file(&p, 150) {
            sections.push(format!("=== 最新游戏启动日志 ({}) ===\n{body}", p.file_name().unwrap_or_default().to_string_lossy()));
        }
    }
    if let Some(p) = newest_file_matching(&paths::logs_dir(), "launcher-", ".log") {
        if let Some(body) = read_tail_file(&p, 100) {
            sections.push(format!("=== 最新启动器日志 ({}) ===\n{body}", p.file_name().unwrap_or_default().to_string_lossy()));
        }
    }
    centralize_scattered_logs();
    for cand in [
        paths::logs_dir().join("sunrise-engine.log"),
        paths::game_root().join("sunrise").join("sunrise-engine.log"),
        paths::internal_files_root()
            .map(|p| p.join("sunrise-engine.log"))
            .unwrap_or_default(),
    ] {
        if !cand.as_os_str().is_empty() && cand.is_file() {
            if let Some(body) = read_tail_file(&cand, 80) {
                sections.push(format!("=== Sunrise 引擎日志 ===\n{body}"));
                break;
            }
        }
    }
    if let Some(hp) = find_hs_err_logs().into_iter().next() {
        if let Ok(text) = std::fs::read_to_string(&hp) {
            let head: String = text
                .lines()
                .take(160)
                .map(|l| clamp_chars(l, 500))
                .collect::<Vec<_>>()
                .join("\n");
            if !head.is_empty() {
                sections.push(format!(
                    "=== JVM 致命错误报告 ({}) ===\n{head}",
                    hp.file_name().unwrap_or_default().to_string_lossy()
                ));
            }
        }
    }
    if let Some(p) = newest_file_matching(&paths::logs_dir(), "objc-crash-", ".log")
        .or_else(|| newest_file_matching(&paths::logs_dir(), "signal-crash", ".log"))
        .or_else(|| newest_file_matching(&paths::game_root().join("crash"), "", ""))
    {
        if let Some(body) = read_tail_file(&p, 80) {
            sections.push(format!("=== 原生崩溃记录 ({}) ===\n{body}", p.file_name().unwrap_or_default().to_string_lossy()));
        }
    } else if let Some(p) = CRASH_LOG.get() {
        if let Some(body) = read_tail_file(p, 80) {
            sections.push(format!("=== quartz-crash.log ===\n{body}"));
        }
    }
    if let Some(ct) = console_tail.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
        sections.push(format!("=== 实时控制台（最近输出） ===\n{ct}"));
    }

    let bundle = sections.join("\n\n");
    let out_dir = paths::game_root().join("logs");
    let _ = std::fs::create_dir_all(&out_dir);
    let _ = std::fs::write(out_dir.join("quartz-diag-latest.txt"), &bundle);
    Ok(bundle)
}

// ---------------------------------------------------------------------------
// 应用信息
// ---------------------------------------------------------------------------

