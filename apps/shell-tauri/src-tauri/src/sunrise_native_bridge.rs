//! Sunrise 26.3 引擎安卓 NativeActivity 装载桥（2026-12-08，用户裁定
//! 「iOS也有rust启动器」——iOS 已有进程内 embed 桥（sunrise_bridge.rs），
//! 安卓补齐同款原生路径：crates/sunrise-native（cdylib libsunrise_native.so，
//! isolated workspace：sunrise-embed 的 wgpu 30 + 上游四 fork [patch] 与根
//! workspace 无法共存，见其 Cargo.toml 注释）。
//!
//! v0.2.78 宿主复用（用户裁定四步路线第二步）：启动入口改指
//! GameSunriseActivity（:game 进程普通 Activity，虚拟按键/虚拟鼠标控件系统
//! GameControls 原样复用，GameIpc.sunriseDirect 直调 JNI 层
//! Java_com_quartz_launcher_GameSunriseActivity_* → sunrise_embed_*）；
//! extras 直接传 resources/home/game_dir 三路径（不再依赖 sunrise-launch.json
//! 镜像 —— 但镜像照写：NativeActivity 兜底路径与 load_cfg 契约不变）。
//!
//! 链路（兜底 NativeActivity 路径与 rustmc_bridge 完全同构）：
//! ① 壳层校验修补产物在位（resources_dir + sunrise-resources.json，与 iOS
//!    embed 的 prepared_root 同口径）；
//! ② sunrise-launch.json（resources/home/game_dir 三键，crates/sunrise-native
//!    的 parse_simple 极简平面解析契约）镜像进 filesDir（internal_data_path
//!    同源 —— 公共目录 FUSE 可见性随 ROM/授权波动，内部私有目录是引擎唯一
//!    可靠入口，rustmc-launch.json 同款纪律）；
//! ③ JNI Intent 拉起 Manifest 声明的 GameSunriseActivity（v0.2.78 宿主
//!    复用，extras 直传三路径 → nativeStart）或兜底 SunriseNativeActivity
//!    （meta-data android.app.lib_name=sunrise_native → 框架装载 cdylib
//!    跑 android_main）；launchMode=singleTask 防重复实例。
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

/// Android Locale 语言标签 → MC 语言代码（v0.2.81，用户报障「为什么 mc
/// 不是默认跟随系统语言」）。引擎语义实锤：
/// third_party/sunrise sunrise-client-render/src/settings.rs parse →
/// `language: f.string("lang")`（options.txt 的 lang 键），缺省回退
/// sunrise-game-data/src/lang.rs `pub const DEFAULT: &str = "en_us"`；
/// 加载点 resource_load_client.rs `Language::load(&[...], &settings.language)`。
/// 引擎不带系统 locale 探测 —— 跟随系统必须由启动器落 options.txt。
/// 中文三码特判：MC 语言文件只有 zh_cn/zh_tw/zh_hk（zh_sg 简体归 zh_cn、
/// zh_mo 粤语归 zh_hk）；其余语言 toLanguageTag 小写 + 首两段
/// （zh-CN→zh_cn，en-US→en_us），引擎缺语言文件时自动回退英文，无害。
/// BCP-47 文字子标签（v0.2.83）：Android 7+ 部分机型 Locale.toLanguageTag()
/// 对「中文(简体)」输出三段形式 zh-Hans-CN / zh-Hans —— 旧表产出 zh_hans
/// 等无效 MC 语言码（语言表只有 zh_cn/zh_tw/zh_hk），引擎回退 en_us。
/// 沙盒转录实跑发现（2026-12-13）：简体标志优先于地区、繁体按地区分流。
/// cfg 放宽 any(android, test)：纯函数 + std::fs，CI Linux 腿 cargo test
/// 即可实跑映射与落盘（虚拟机持久验证），Android 构建不受影响。
#[cfg(any(target_os = "android", test))]
fn mc_lang_code(tag: &str) -> String {
    let t = tag.trim().to_ascii_lowercase().replace('-', "_");
    match t.as_str() {
        "zh" | "zh_cn" | "zh_sg" | "zh_hans" | "zh_hans_cn" | "zh_hans_sg" | "zh_hans_mo" => {
            "zh_cn".into()
        }
        "zh_tw" | "zh_hant" | "zh_hant_tw" => "zh_tw".into(),
        "zh_hk" | "zh_mo" | "zh_hant_hk" | "zh_hant_mo" => "zh_hk".into(),
        _ => t.split('_').take(2).collect::<Vec<&str>>().join("_"),
    }
}

/// options.txt 缺 lang 行时按系统语言补一行（「默认跟随系统、用户选择
/// 优先」：用户在游戏内改过语言后 options.txt 含 lang 行，此处不覆盖；
/// 文件缺失/写失败静默 —— 语言跟随是体验增强，不得阻塞启动链）。
#[cfg(any(target_os = "android", test))]
fn ensure_options_lang(game_dir: &str, code: &str) {
    if code.is_empty() {
        return;
    }
    let path = std::path::Path::new(game_dir).join("options.txt");
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    if text.lines().any(|l| l.trim_start().starts_with("lang:")) {
        return;
    }
    let mut out = text;
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&format!("lang:{code}\n"));
    let _ = std::fs::write(&path, out);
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

        // v0.2.81：MC 语言默认跟随系统（用户报障「为什么 mc 不是默认跟随
        // 系统语言」）。JNI 取系统 Locale → toLanguageTag → MC 代码，写
        // game_dir/options.txt 的 lang 行（仅缺行时写，用户游戏内选择优先；
        // 任何失败静默 —— 增强不得阻塞启动链）。
        let locale_tag: Option<String> = (|| -> Option<String> {
            let loc = env
                .call_static_method(
                    "java/util/Locale",
                    "getDefault",
                    "()Ljava/util/Locale;",
                    &[],
                )
                .ok()?
                .l()
                .ok()?;
            let tag = env
                .call_method(&loc, "toLanguageTag", "()Ljava/lang/String;", &[])
                .ok()?
                .l()
                .ok()?;
            env.get_string((&tag).into()).ok().map(|s| s.into())
        })();
        if let Some(tag) = locale_tag {
            ensure_options_lang(game_dir, &mc_lang_code(&tag));
        }

        // ② 应用自有类经 context ClassLoader 装载（新 attach 线程的
        //    FindClass 只查系统加载器 —— 实锤根因，见函数头注释）。
        let loader = env
            .call_method(ctx, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])
            .map_err(|e| format!("getClassLoader 调用失败：{e}"))?
            .l()
            .map_err(|e| format!("getClassLoader 返回转换失败：{e}"))?;
        // v0.2.78 宿主复用：GameSunriseActivity（:game 进程，GameControls
        // 控件系统原样复用）；兜底类 SunriseNativeActivity 保留（Manifest
        // 与 load_cfg 契约不变，switch 回切只改本类名）。
        let act_name = env
            .new_string("com.quartz.launcher.GameSunriseActivity")
            .map_err(|e| format!("Activity 类名构造失败：{e}"))?;
        let cls_obj = env
            .call_method(
                &loader,
                "loadClass",
                "(Ljava/lang/String;)Ljava/lang/Class;",
                &[JValue::Object(&act_name)],
            )
            .map_err(|e| format!("loadClass(GameSunriseActivity) 失败：{e}"))?
            .l()
            .map_err(|e| format!("loadClass 返回转换失败：{e}"))?;
        // AutoLocal：JNI 局部引用随闭包线程复用会累积，显式管理（与
        // with_jni 挂起异常防御同款线程卫生）。
        let cls = AutoLocal::new(cls_obj, env);

        // ③ Intent(Context, Class) + NEW_TASK + extras（v0.2.78：三路径
        //    直传宿主，nativeStart 直用）+ startActivity。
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
        // v0.2.78 宿主复用：resources/home/game_dir 三路径 extras
        // （GameSunriseActivity.startEngine → nativeStart 直用；兜底
        // NativeActivity 路径仍读 sunrise-launch.json 镜像，互不干扰）。
        for (k, v) in [
            ("resources", resources),
            ("home", home),
            ("game_dir", game_dir),
        ] {
            let jk = env
                .new_string(k)
                .map_err(|e| format!("extras 键 {k} 构造失败：{e}"))?;
            let jv = env
                .new_string(v)
                .map_err(|e| format!("extras 值 {k} 构造失败：{e}"))?;
            env.call_method(
                &intent,
                "putExtra",
                "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;",
                &[JValue::Object(&jk), JValue::Object(&jv)],
            )
            .map_err(|e| format!("putExtra({k}) 失败：{e}"))?;
        }
        env.call_method(
            ctx,
            "startActivity",
            "(Landroid/content/Intent;)V",
            &[JValue::Object(&intent)],
        )
        .map_err(|e| format!("startActivity 调用失败：{e}"))?;
        Ok(())
    })
    .map_err(|e| format!("启动 GameSunriseActivity 失败：{e}"))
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
        // v0.2.72：引擎状态后台轮询落盘 —— 黑屏期间启动器进程仍活着
        //（NativeActivity 同进程新栈），但无人读状态卡 → 引擎 starting 卡住
        // / running / failed 的全链时序没人写 launcher-*.log，用户杀 App
        // 重开进日志页只能看到零碎片段（或空列表）。后台线程 1s 一读
        // filesDir/sunrise-engine-status.json，状态变化即落盘（30s starting
        // 心跳），failed/exited/orphaned 或 300s 超时即止。日志页从此能完整
        // 还原「点了启动之后引擎到底发生了什么」。
        std::thread::spawn(watch_engine_status);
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

/// 引擎状态后台轮询（v0.2.72）：launch 成功后由后台线程执行，1s 一读
/// filesDir/sunrise-engine-status.json，**任何状态变化**（starting/running/
/// failed/exited/orphaned）落盘 launcher-*.log；starting 超 30s 起 30s 一条
/// 心跳（「启动中已 Xs」），让慢启动/卡死在日志页时序里可分辨。终止：
/// failed / exited / orphaned 或 300s 上限。黑屏排障闭环的关键拼图 ——
/// 此前引擎状态只在用户主动进日志页（读状态卡）时才被读到，黑屏期间
/// 全链时序无人落盘。
#[cfg(target_os = "android")]
fn watch_engine_status() {
    use std::sync::Mutex;
    use std::sync::OnceLock;
    static LAST_LOGGED: OnceLock<Mutex<(String, String)>> = OnceLock::new();
    let last = LAST_LOGGED.get_or_init(|| Mutex::new((String::new(), String::new())));
    let started = std::time::Instant::now();
    let mut last_heartbeat = 0u64;
    loop {
        if started.elapsed() > std::time::Duration::from_secs(300) {
            crate::launcher_log("Sunrise 引擎状态轮询 300s 上限到，退出（引擎仍未终态，若仍在黑屏请进日志页看状态卡）");
            return;
        }
        let st = engine_status_json();
        let state = st["state"].as_str().unwrap_or("").to_owned();
        let error = st["error"].as_str().unwrap_or("").to_owned();
        let elapsed = started.elapsed().as_secs();
        {
            let mut g = last.lock().unwrap_or_else(|e| e.into_inner());
            if *g != (state.clone(), error.clone()) {
                *g = (state.clone(), error.clone());
                if error.is_empty() {
                    crate::launcher_log(&format!(
                        "Sunrise 引擎状态 → {state}（启动后 {elapsed}s）"
                    ));
                } else {
                    crate::launcher_log(&format!("Sunrise 引擎状态 → {state}：{error}"));
                }
            }
        }
        // starting 心跳：慢启动/初始化挂起在日志里可分辨（30s 步进）。
        if state == "starting" && elapsed >= 30 && elapsed / 30 > last_heartbeat {
            last_heartbeat = elapsed / 30;
            crate::launcher_log(&format!(
                "Sunrise 引擎启动心跳：starting 已 {elapsed}s（180s 无进展将自动退出回启动器）"
            ));
        }
        if matches!(state.as_str(), "failed" | "exited" | "orphaned") {
            return;
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
}

/// 停止引擎（安卓：GameSunriseActivity.requestFinish() → nativeStop +
/// finish → onDestroy → 引擎停机；兜底 SunriseNativeActivity.finishInstance。
/// 两类都经 context ClassLoader 装载 —— with_jni 新 attach 线程的 FindClass
/// 只查系统加载器，v0.2.69 实锤同款；其它平台 stub）。
#[tauri::command]
pub async fn sunrise_native_stop() -> Result<serde_json::Value, String> {
    #[cfg(target_os = "android")]
    {
        let stopped = crate::with_jni(|env, ctx| {
            // v0.2.78：新宿主 GameSunriseActivity 优先。
            for (name, method) in [
                ("com.quartz.launcher.GameSunriseActivity", "requestFinish"),
                ("com.quartz.launcher.SunriseNativeActivity", "finishInstance"),
            ] {
                let ok = (|| {
                    let loader = env
                        .call_method(ctx, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])
                        .ok()?
                        .l()
                        .ok()?;
                    let jname = env.new_string(name).ok()?;
                    let cls = env
                        .call_method(
                            &loader,
                            "loadClass",
                            "(Ljava/lang/String;)Ljava/lang/Class;",
                            &[jni::objects::JValue::Object(&jname)],
                        )
                        .ok()?
                        .l()
                        .ok()?;
                    env.call_static_method(
                        jni::objects::JClass::from(cls),
                        method,
                        "()V",
                        &[],
                    )
                    .ok()?;
                    Some(())
                })();
                if ok.is_some() {
                    return Some(());
                }
            }
            None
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

#[cfg(test)]
mod sunrise_lang_tests {
    use super::{ensure_options_lang, mc_lang_code};

    /// mc_lang_code 全映射表：四类中文标签 + BCP-47 文字子标签（v0.2.83
    /// 补的漏网 case：Android 7+ 部分机型输出 zh-Hans-CN 三段形式）+ 非
    /// 中文小写化。CI Linux 腿 cargo test 实跑（cfg any(android, test)）。
    #[test]
    fn mc_lang_code_maps_all_zh_variants() {
        for tag in ["zh", "zh-CN", "zh_CN", "zh-SG", "zh-Hans-CN", "zh-Hans", "zh-Hans-SG"] {
            assert_eq!(mc_lang_code(tag), "zh_cn", "tag={tag}");
        }
        for tag in ["zh-TW", "zh_TW", "zh-Hant-TW", "zh-Hant"] {
            assert_eq!(mc_lang_code(tag), "zh_tw", "tag={tag}");
        }
        for tag in ["zh-HK", "zh_MO", "zh-Hant-HK", "zh-Hant-MO"] {
            assert_eq!(mc_lang_code(tag), "zh_hk", "tag={tag}");
        }
        for tag in ["en-US", "pt-BR", "ja-JP"] {
            let want = tag.trim().to_ascii_lowercase().replace('-', "_");
            assert_eq!(mc_lang_code(tag), want, "tag={tag}");
        }
    }

    /// ensure_options_lang 三场景（真机 filesDir 的 options.txt 同款行为）：
    /// ① 缺 lang 行 → 补写且原文保留；② 已有 lang 行（用户选择优先）→
    /// 不覆盖；③ options.txt 不存在 → 新建。写失败静默由 std::fs 语义保证。
    #[test]
    fn ensure_options_lang_writes_once_and_respects_user_choice() {
        let dir = std::env::temp_dir().join(format!(
            "quartz_lang_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("options.txt");
        std::fs::write(&path, "musicVolume:0.5\n").unwrap();
        ensure_options_lang(dir.to_str().unwrap(), "zh_cn");
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text, "musicVolume:0.5\nlang:zh_cn\n", "缺 lang 行补写且原文保留");
        ensure_options_lang(dir.to_str().unwrap(), "en_us");
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text, "musicVolume:0.5\nlang:zh_cn\n", "已有 lang 行不覆盖");
        let dir2 = dir.join("fresh");
        std::fs::create_dir_all(&dir2).unwrap();
        ensure_options_lang(dir2.to_str().unwrap(), "zh_cn");
        let text = std::fs::read_to_string(dir2.join("options.txt")).unwrap();
        assert_eq!(text, "lang:zh_cn\n", "文件不存在时新建");
        std::fs::remove_dir_all(&dir).ok();
    }
}
