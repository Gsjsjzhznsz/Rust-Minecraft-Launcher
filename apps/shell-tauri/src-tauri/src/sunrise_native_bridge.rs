//! Sunrise 26.3 引擎安卓 NativeActivity 装载桥（2026-12-08，用户裁定
//! 「iOS也有rust启动器」——iOS 已有进程内 embed 桥（sunrise_bridge.rs），
//! 安卓补齐同款原生路径：crates/sunrise-native（cdylib libsunrise_native.so，
//! isolated workspace：sunrise-embed 的 wgpu 30 + 上游四 fork [patch] 与根
//! workspace 无法共存，见其 Cargo.toml 注释）。
//!
//! 链路与 rustmc_bridge 完全同构（Pojav NativeActivity 装载模式，真实源码
//! 对齐见 docs/OTHER-LAUNCHERS-SCAN.md）：
//! ① 壳层校验修补产物在位（resources_dir + sunrise-resources.json，与 iOS
//!    embed 的 prepared_root 同口径）；
//! ② sunrise-launch.json（resources/home/game_dir 三键，crates/sunrise-native
//!    的 parse_simple 极简平面解析契约）镜像进 filesDir（internal_data_path
//!    同源 —— 公共目录 FUSE 可见性随 ROM/授权波动，内部私有目录是引擎唯一
//!    可靠入口，rustmc-launch.json 同款纪律）；
//! ③ JNI Intent 拉起 Manifest 声明的 SunriseNativeActivity（
//!    .SunriseNativeActivity，meta-data android.app.lib_name=sunrise_native
//!    → 框架 System.loadLibrary("sunrise_native") 装载 cdylib 并跑
//!    android_main）；launchMode=singleTask 防重复实例。
//!
//! 状态与停止：引擎侧落盘 filesDir/sunrise-engine-status.json（1s 节流 +
//! 原子覆写，crates/sunrise-native write_status），本模块 state 命令直读；
//! stop 经 SunriseNativeActivity 静态 finishInstance()（同进程外终止
//! NativeActivity 无干净 JNI 通道，Activity finish → onDestroy → 引擎停机
//! 卸载 cdylib，与系统返回键同路径）。
//!
//! 非 Android 平台：stub 命令（#[tauri::command] 必须保留伴生项，v0.2.65
//! run #69 教训见 lib.rs sunrise_bridge_disabled 注释）。

/// 修补产物根（与 sunrise_bridge.rs prepared_root 逐字同口径：manifest 在位
/// 才算 prepared，缺了给出可执行指引）。
fn prepared_root() -> Result<std::path::PathBuf, String> {
    let root = quartz_core::sunrise::resources_dir();
    let manifest = root.join("sunrise-resources.json");
    if !manifest.is_file() {
        return Err(format!(
            "修补产物不存在：{} —— 请先完成一键配置（下载/导入修补产物）",
            root.display()
        ));
    }
    Ok(root)
}

/// 引擎状态 JSON 直读（filesDir/sunrise-engine-status.json；缺失 = 未启动）。
#[cfg(target_os = "android")]
fn engine_status_json() -> serde_json::Value {
    let files = crate::with_jni(|env, ctx| crate::jni_internal_files_dir(env, ctx));
    let path = match files {
        Some(p) => p.join("sunrise-engine-status.json"),
        None => return serde_json::json!({ "state": "stopped", "secs": 0.0, "error": null }),
    };
    match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text)
            .unwrap_or_else(|_| serde_json::json!({ "state": "stopped", "secs": 0.0 })),
        Err(_) => serde_json::json!({ "state": "stopped", "secs": 0.0 }),
    }
}

/// 安卓启动链（与 rustmc_bridge::android_launch 逐条同构）：
/// ① filesDir 解析 + sunrise-launch.json 镜像；
/// ② Intent(.SunriseNativeActivity) + FLAG_ACTIVITY_NEW_TASK + startActivity。
///
/// v0.2.69 重写（真机报「JNI 链路异常」实锤两处结构性问题）：
/// ① 错误全部被 .ok()? 吞掉 → UI 只剩笼统文案，真机无 logcat 无从排查
///    ——改为 with_jni_detailed 全链 map_err 透传（每步带操作标签 + 挂起
///    Java 异常类名/消息）；
/// ② find_class("com/quartz/launcher/SunriseNativeActivity") 在
///    spawn_blocking 新 attach 的线程上走系统 ClassLoader，应用自有类必抛
///    ClassNotFoundException（JNI 规范：AttachCurrentThread 的原生线程
///    无 calling class，FindClass 退回系统加载器；framework 类如
///    android.app.NativeActivity 不受影响，rustmc 链因此未炸）——
///    改经 context.getClassLoader().loadClass(...) 装载（任何线程正确），
///    与 PojavLauncher Java 侧 Activity.class 直引的语义等价。
#[cfg(target_os = "android")]
fn android_launch(resources: &str, home: &str, game_dir: &str) -> Result<(), String> {
    let body = serde_json::json!({
        "resources": resources,
        "home": home,
        "game_dir": game_dir,
    })
    .to_string();
    use jni::objects::{AutoLocal, JValue};
    crate::with_jni_detailed(|env, ctx| {
        // ① filesDir 镜像（internal_data_path 同源，crates/sunrise-native
        //    load_cfg 唯一入口）。
        let file = env
            .call_method(ctx, "getFilesDir", "()Ljava/io/File;", &[])
            .map_err(|e| format!("getFilesDir 调用失败：{e}"))?
            .l()
            .map_err(|e| format!("getFilesDir 返回转换失败：{e}"))?;
        if file.is_null() {
            return Err("getFilesDir 返回 null（存储不可用）".into());
        }
        let path = env
            .call_method(&file, "getAbsolutePath", "()Ljava/lang/String;", &[])
            .map_err(|e| format!("getAbsolutePath 调用失败：{e}"))?
            .l()
            .map_err(|e| format!("getAbsolutePath 返回转换失败：{e}"))?;
        let files_dir: String = env
            .get_string((&path).into())
            .map_err(|e| format!("filesDir 字符串转换失败：{e}"))?
            .into();
        if files_dir.is_empty() {
            return Err("getFilesDir 返回空路径（存储不可用）".into());
        }
        let mirror = std::path::Path::new(&files_dir).join("sunrise-launch.json");
        std::fs::write(&mirror, &body)
            .map_err(|e| format!("写入内部目录 {} 失败：{e}", mirror.display()))?;

        // ② 应用自有类经 context ClassLoader 装载（新 attach 线程的
        //    FindClass 只查系统加载器 —— 实锤根因，见函数头注释）。
        let loader = env
            .call_method(ctx, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])
            .map_err(|e| format!("getClassLoader 调用失败：{e}"))?
            .l()
            .map_err(|e| format!("getClassLoader 返回转换失败：{e}"))?;
        let act_name = env
            .new_string("com.quartz.launcher.SunriseNativeActivity")
            .map_err(|e| format!("Activity 类名构造失败：{e}"))?;
        let cls_obj = env
            .call_method(
                &loader,
                "loadClass",
                "(Ljava/lang/String;)Ljava/lang/Class;",
                &[JValue::Object(&act_name)],
            )
            .map_err(|e| format!("loadClass(SunriseNativeActivity) 失败：{e}"))?
            .l()
            .map_err(|e| format!("loadClass 返回转换失败：{e}"))?;
        // AutoLocal：JNI 局部引用随闭包线程复用会累积，显式管理（与
        // with_jni 挂起异常防御同款线程卫生）。
        let cls = AutoLocal::new(cls_obj, env);

        // ③ Intent(Context, Class) + NEW_TASK + startActivity。
        let intent = env
            .new_object(
                "android/content/Intent",
                "(Landroid/content/Context;Ljava/lang/Class;)V",
                &[JValue::Object(ctx), JValue::Object(&cls)],
            )
            .map_err(|e| format!("Intent 构造失败：{e}"))?;
        // Application context startActivity 必须带 FLAG_ACTIVITY_NEW_TASK
        //（0x10000000），否则 ActivityNotFoundException（rustmc 同款）。
        env.call_method(
            &intent,
            "addFlags",
            "(I)Landroid/content/Intent;",
            &[JValue::Int(0x1000_0000)],
        )
        .map_err(|e| format!("addFlags(NEW_TASK) 失败：{e}"))?;
        env.call_method(
            ctx,
            "startActivity",
            "(Landroid/content/Intent;)V",
            &[JValue::Object(&intent)],
        )
        .map_err(|e| format!("startActivity 调用失败：{e}"))?;
        Ok(())
    })
    .map_err(|e| format!("启动 SunriseNativeActivity 失败：{e}"))
}

/// 启动 Sunrise 26.3（安卓 = NativeActivity；其它平台 stub 报错 ——
/// 单按钮 UI 按平台分派，iOS 走 sunrise_embed_launch，桌面走 sunrise_launch）。
#[tauri::command]
pub async fn sunrise_native_launch() -> Result<serde_json::Value, String> {
    #[cfg(target_os = "android")]
    {
        let resources = prepared_root()?;
        let home = quartz_core::sunrise::dir().join("home");
        let game_dir = quartz_core::sunrise::dir().join("game");
        let _ = std::fs::create_dir_all(&home);
        let _ = std::fs::create_dir_all(&game_dir);
        let (r, h, g) = (
            resources.to_string_lossy().into_owned(),
            home.to_string_lossy().into_owned(),
            game_dir.to_string_lossy().into_owned(),
        );
        let r_for_log = r.clone(); // 闭包 move 原值后日志仍可用
                                   // JNI 调用不卡 IPC/async 运行时（rustmc_launch spawn_blocking 同源）。
        let launch = tauri::async_runtime::spawn_blocking(move || android_launch(&r, &h, &g))
            .await
            .map_err(|e| format!("启动任务调度失败：{e}"));
        // v0.2.70：启动事件/失败根因落盘 launcher 日志（内存控制台重启即丢，
        // 用户实锤「平时的事件都不会生成启动器日志」——黑屏排障靠重启后看）。
        let launch = match &launch {
            Ok(Ok(_)) => {
                crate::launcher_log(&format!(
                    "Sunrise 原生引擎启动：Intent 已发出（resources={r_for_log}）"
                ));
                launch
            }
            Ok(Err(e)) => {
                crate::launcher_log(&format!("Sunrise 原生引擎启动失败：{e}"));
                launch
            }
            Err(e) => {
                crate::launcher_log(&format!("Sunrise 原生引擎启动失败（调度层）：{e}"));
                launch
            }
        };
        launch??;
        Ok(serde_json::json!({ "state": "starting", "secs": 0.0 }))
    }
    #[cfg(not(target_os = "android"))]
    {
        Err("Sunrise 安卓原生启动仅支持 Android".into())
    }
}

/// 引擎状态（安卓：直读引擎落盘状态文件；其它平台 stopped）。
/// v0.2.70：读到 failed/orphaned 时去重落盘 launcher 日志（引擎侧黑屏根因
/// —— sunrise_embed_start 失败 / 引擎线程 panic / 启动超时 —— 重启 App 后
/// 日志页 launcher-*.log 直接可见，不依赖状态卡被看过）。
#[tauri::command]
pub fn sunrise_native_state() -> Result<serde_json::Value, String> {
    #[cfg(target_os = "android")]
    {
        let st = engine_status_json();
        let state = st["state"].as_str().unwrap_or("");
        let error = st["error"].as_str().unwrap_or("");
        if (state == "failed" || state == "orphaned") && !error.is_empty() {
            log_engine_error_once(state, error);
        }
        Ok(st)
    }
    #[cfg(not(target_os = "android"))]
    {
        Ok(serde_json::json!({ "state": "stopped", "secs": 0.0 }))
    }
}

/// 引擎错误去重落盘（同一次错误只记一条：static 缓存上次已记录内容）。
#[cfg(target_os = "android")]
fn log_engine_error_once(state: &str, error: &str) {
    use std::sync::Mutex;
    use std::sync::OnceLock;
    static LAST: OnceLock<Mutex<String>> = OnceLock::new();
    let last = LAST.get_or_init(|| Mutex::new(String::new()));
    let mut g = last.lock().unwrap_or_else(|e| e.into_inner());
    if *g != error {
        *g = error.to_owned();
        crate::launcher_log(&format!("Sunrise 引擎状态 {state}：{error}"));
    }
}

/// 停止引擎（安卓：SunriseNativeActivity.finishInstance() → onDestroy →
/// 引擎停机卸载 cdylib；其它平台 stub）。
#[tauri::command]
pub async fn sunrise_native_stop() -> Result<serde_json::Value, String> {
    #[cfg(target_os = "android")]
    {
        let stopped = crate::with_jni(|env, _ctx| {
            let cls = env
                .find_class("com/quartz/launcher/SunriseNativeActivity")
                .ok()?;
            env.call_static_method(cls, "finishInstance", "()V", &[])
                .ok()?;
            Some(())
        });
        if stopped.is_none() {
            let msg = "停止 Sunrise 引擎失败：JNI 链路异常（引擎可能未运行）";
            crate::launcher_log(msg);
            return Err(msg.into());
        }
        crate::launcher_log("Sunrise 原生引擎停止：finishInstance 已发出");
        Ok(engine_status_json())
    }
    #[cfg(not(target_os = "android"))]
    {
        Err("Sunrise 安卓原生停止仅支持 Android".into())
    }
}
