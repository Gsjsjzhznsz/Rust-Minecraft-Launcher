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
#[cfg(target_os = "android")]
fn android_launch(resources: &str, home: &str, game_dir: &str) -> Result<(), String> {
    let body = serde_json::json!({
        "resources": resources,
        "home": home,
        "game_dir": game_dir,
    })
    .to_string();
    let started = crate::with_jni(|env, ctx| {
        // ① filesDir 镜像（internal_data_path 同源，crates/sunrise-native
        //    load_cfg 唯一入口）。
        let files_dir = crate::jni_internal_files_dir(env, ctx)?;
        let mirror = files_dir.join("sunrise-launch.json");
        std::fs::write(&mirror, &body)
            .map_err(|e| format!("写入内部目录 sunrise-launch.json 失败：{e}"))
            .ok()?;

        // ② Intent(Context, Class<SunriseNativeActivity>)：显式组件落
        //    Manifest 声明（meta-data lib_name=sunrise_native → 框架自动
        //    System.loadLibrary("sunrise_native")）。
        use jni::objects::JValue;
        let cls = env
            .find_class("com/quartz/launcher/SunriseNativeActivity")
            .ok()?;
        let intent = env
            .new_object(
                "android/content/Intent",
                "(Landroid/content/Context;Ljava/lang/Class;)V",
                &[JValue::Object(ctx), JValue::Object(&cls.into())],
            )
            .ok()?;
        // Application context startActivity 必须带 FLAG_ACTIVITY_NEW_TASK
        //（0x10000000），否则 ActivityNotFoundException（rustmc 同款）。
        env.call_method(
            &intent,
            "addFlags",
            "(I)Landroid/content/Intent;",
            &[JValue::Int(0x1000_0000)],
        )
        .ok()?;
        env.call_method(
            ctx,
            "startActivity",
            "(Landroid/content/Intent;)V",
            &[JValue::Object(&intent)],
        )
        .ok()?;
        Some(())
    });
    started.ok_or_else(|| {
        "启动 SunriseNativeActivity 失败：JNI 链路异常（filesDir 解析或 Intent 启动未通过，详见系统日志）"
            .into()
    })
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
        // JNI 调用不卡 IPC/async 运行时（rustmc_launch spawn_blocking 同源）。
        tauri::async_runtime::spawn_blocking(move || android_launch(&r, &h, &g))
            .await
            .map_err(|e| format!("启动任务调度失败：{e}"))??;
        Ok(serde_json::json!({ "state": "starting", "secs": 0.0 }))
    }
    #[cfg(not(target_os = "android"))]
    {
        Err("Sunrise 安卓原生启动仅支持 Android".into())
    }
}

/// 引擎状态（安卓：直读引擎落盘状态文件；其它平台 stopped）。
#[tauri::command]
pub fn sunrise_native_state() -> Result<serde_json::Value, String> {
    #[cfg(target_os = "android")]
    {
        Ok(engine_status_json())
    }
    #[cfg(not(target_os = "android"))]
    {
        Ok(serde_json::json!({ "state": "stopped", "secs": 0.0 }))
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
            env.call_static_method(
                cls,
                "finishInstance",
                "()V",
                &[],
            )
            .ok()?;
            Some(())
        });
        if stopped.is_none() {
            return Err(
                "停止 Sunrise 引擎失败：JNI 链路异常（引擎可能未运行）".into(),
            );
        }
        Ok(engine_status_json())
    }
    #[cfg(not(target_os = "android"))]
    {
        Err("Sunrise 安卓原生停止仅支持 Android".into())
    }
}
