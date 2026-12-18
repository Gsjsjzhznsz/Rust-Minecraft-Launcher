//! Thin adapter between Quartz's selected account and the native iOS launch worker.
use quartz_core::auth;
use std::ffi::{c_char, c_int, CString};

extern "C" {
    fn quartz_ios_probe_environment(out_buf: *mut c_char, out_len: c_int, required: u32) -> c_int;
    fn quartz_ios_start_vanilla(
        name: *const c_char,
        uuid: *const c_char,
        token: *const c_char,
        offline: c_int,
        directory: *const c_char,
        memory: u32,
        required: u32,
    ) -> c_int;
}

pub fn required_java(version: &str) -> Option<u32> {
    match version {
        "1.20.1" => Some(17),
        "1.21.11" => Some(21),
        "26.2" => Some(25),
        _ => None,
    }
}

pub fn probe_environment(required: u32) -> serde_json::Value {
    let mut buf = vec![0i8; 4096];
    let rc =
        unsafe { quartz_ios_probe_environment(buf.as_mut_ptr() as *mut c_char, 4096, required) };
    if rc != 0 {
        return serde_json::json!({ "probe_rc": rc });
    }
    let text = unsafe { std::ffi::CStr::from_ptr(buf.as_ptr() as *const c_char) }
        .to_string_lossy()
        .to_string();
    serde_json::from_str(&text).unwrap_or_else(|_| serde_json::json!({ "raw": text }))
}

pub fn preflight_info(required: u32) -> serde_json::Value {
    let p = probe_environment(required);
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

pub fn start_vanilla(instance_id: Option<String>, version: &str) -> Result<(), String> {
    let required = required_java(version).ok_or("请选择原版 1.20.1、1.21.11 或 26.2")?;
    let account = auth::active_account()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "请先选择账号".to_string())?;
    let offline = match account.kind {
        auth::AccountKind::Offline => true,
        auth::AccountKind::Microsoft => false,
        auth::AccountKind::Authlib => return Err("当前 iOS 后端支持离线或微软账号".into()),
    };
    let field = |s: &str| CString::new(s).map_err(|_| "账号字段含无效字符".to_string());
    let name = field(&account.username)?;
    let uuid = field(&account.uuid.replace('-', ""))?;
    let token = field(if offline { "0" } else { &account.access_token })?;
    let (directory, memory) = if let Some(id) = instance_id {
        if id.is_empty() || id.contains('/') || id.contains('\\') || id == "." || id == ".." {
            return Err("无效实例目录".into());
        }
        let store = crate::instances_store();
        let instance = store
            .get(&id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "实例已不存在，请重新选择".to_string())?;
        if instance.mc_version != version || instance.loader.is_some() {
            return Err(format!("请选择匹配的原版 {version} 实例"));
        }
        (store.instance_dir(&id), instance.memory_mb)
    } else {
        let folder = if required == 25 {
            "quartz-vanilla-26.2"
        } else if required == 21 {
            "quartz-vanilla-1.21.11"
        } else {
            "quartz-vanilla"
        };
        (quartz_core::paths::game_root().join(folder), 1536)
    };
    let directory = field(&directory.to_string_lossy())?;
    let status = unsafe {
        quartz_ios_start_vanilla(
            name.as_ptr(),
            uuid.as_ptr(),
            token.as_ptr(),
            offline as c_int,
            directory.as_ptr(),
            memory,
            required,
        )
    };
    let reason = match status {
        0 => return Ok(()),
        1 => "游戏正在启动或 JVM 已使用，请重启 Quartz",
        2 => "请开启 JIT。使用 StikDebug 时请开启本地 VPN，连接后重试",
        3 => "游戏桥接组件缺失，请检查安装包",
        4 => "原版客户端、版本信息或依赖缺失，请在下载页修复游戏",
        5 => "账号数据不完整，请重新选择账号",
        6 => "请在设置 → Java 管理中下载对应版本的 Java 或重新选择运行时",
        _ => "无法准备 iOS 启动参数，请查看 quartz-probe.log",
    };
    Err(reason.to_string())
}

pub fn stop_game() -> Result<bool, String> {
    Err("请在游戏内保存并退出".into())
}
