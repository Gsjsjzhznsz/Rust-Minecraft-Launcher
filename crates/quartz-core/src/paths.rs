//! 标准目录布局唯一权威（与官方 Minecraft / 参照实现 互通）。
//!
//! Android 端根目录按存储权限分级（壳层启动时解析后注入）：
//! - 已授权 READ/WRITE_EXTERNAL_STORAGE（targetSdk 28 旧模型）->
//!   `/storage/emulated/0/Quartz/files`（文件管理器可见、卸载不丢，推荐）；
//! - 未授权 -> 应用外部私有目录（可浏览，卸载丢失）-> 内部私有目录兜底。
//!
//! ```text
//! <根>/
//! ├── .minecraft/
//! │   ├── versions/<v>/<v>.jar、<v>.json
//! │   ├── libraries/<group>/<artifact>/<ver>/<artifact>-<ver>[-classifier].jar
//! │   ├── assets/{indexes/<id>.json, objects/<hash[:2]>/<hash>}
//! │   ├── saves/  mods/  resourcepacks/  shaderpacks/
//! │   └── config/  logs/  options.txt
//! ├── accounts.json          # 离线账号（auth 模块读写）
//! └── jres/<jre-id>/         # 公共布局侧的运行时目录（桌面端使用）
//! ```
//!
//! 注意：Android 上 JVM pack 必须放在可 exec 的内部目录（见 [`runtime_dir`]），
//! 公共目录 `jres/` 仅作为桌面端与文档布局的落点。
//!
//! 桌面开发态：环境变量 `QUARTZ_GAME_ROOT` 覆盖根目录，否则 `~/.quartz-game`。
//! 所有落盘路径必须经由本模块获取，禁止在别处手拼路径。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Android 应用包名（与 apps/shell-tauri/src-tauri/tauri.conf.json 的 identifier 一致）。
pub const ANDROID_PACKAGE_ID: &str = "com.quartz.launcher";

/// 运行时根目录覆盖（壳层解析后注入；授权状态变化时允许重注入，由壳层负责迁移数据）。
///
/// 背景（error13 / os error 13 = EACCES）：Android 11+ scoped storage 下，
/// 直接手拼 `/storage/emulated/0/Android/data/<pkg>/files` 在部分 ROM 上
/// 无法由应用创建（FUSE 拒绝 mkdir），必须经 `Context.getExternalFilesDir()`
/// 等平台 API 取真实可写路径。硬编码路径只作为最后回退。
static RUNTIME_ROOT: Mutex<Option<PathBuf>> = Mutex::new(None);

/// 可 exec 的 JVM pack 根目录（Android = 内部私有目录；未注入时回退游戏根 jres/）。
///
/// 两个硬性平台约束（M0 启动链路）：
/// 1. Android 10（API 29）起 targetSdk >= 29 禁止 exec() 应用主目录文件 ——
///    壳层 APK 固定 targetSdk 28，`bin/java` 才能作为子进程拉起；
/// 2. `/storage/emulated/0`（FUSE）挂载为 noexec —— JVM pack 不能随游戏根放在公共目录。
static RUNTIME_JRES_ROOT: Mutex<Option<PathBuf>> = Mutex::new(None);

/// 注入运行时游戏根目录（覆盖旧值；壳层在 ensure_layout 之前调用）。
///
/// v0.2.59：iOS 下先过 [`is_suspicious_root`] 嵌套污染判定 —— 命中即拒绝
/// 注入（返回 false、保留旧值）并留痕，交由壳层 init_storage 的自愈迁移
/// 清理后再注入（旧值保留 = 不把坏根带进运行期，JRE 全链不至于错位）。
pub fn set_runtime_root(root: PathBuf) -> bool {
    #[cfg(target_os = "ios")]
    if is_suspicious_root(&root) {
        eprintln!(
            "[quartz] iOS 拒绝注入疑似嵌套污染根目录（Documents 前缀剥除后再 join 的事故形态）：{}",
            root.display()
        );
        return false;
    }
    *RUNTIME_ROOT.lock().expect("RUNTIME_ROOT 锁中毒") = Some(root);
    true
}

/// iOS 权威 Documents 目录（NSSearchPathForDirectoriesInDomains 直解）。
///
/// 经 QuartzIosBridge.m 的 `quartz_ios_documents_dir_c`（libapp.a 同链接单元，
/// 链接期符号解析）取 `NSDocumentDirectory` —— 替代 HOME 拼接：容器地址
/// 重映射（/private/var 前缀）场景下 HOME 拼接可能产出错位路径，是嵌套
/// 污染树的解析侧源头之一（v0.2.59 路径自愈锚点）。
#[cfg(target_os = "ios")]
pub fn ios_documents_dir() -> Option<PathBuf> {
    use std::ffi::{c_char, c_int};
    extern "C" {
        fn quartz_ios_documents_dir_c(out_buf: *mut c_char, out_len: c_int) -> c_int;
    }
    let mut buf = [0u8; 1024];
    let rc =
        unsafe { quartz_ios_documents_dir_c(buf.as_mut_ptr() as *mut c_char, buf.len() as c_int) };
    if rc != 0 {
        return None;
    }
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    let s = std::str::from_utf8(&buf[..end]).ok()?;
    if s.is_empty() {
        None
    } else {
        Some(PathBuf::from(s))
    }
}

/// 嵌套污染根目录判定（平台无关纯函数，v0.2.59 路径自愈锚点）。
///
/// 旧版本 bug：把持久化过的绝对路径剥掉 `/private/var/mobile/Containers`
/// 前缀后又 join 到 Documents 下，落盘成嵌套树
/// `Documents/Data/Application/<旧容器>/Documents/quartz-game` —— 该形态
/// 再次注入会让 JRE 全链（libjli 探测 / launch_env / 存档迁移）整体错位。
/// 判定：Documents 段出现 >= 2 次（合法沙盒路径只可能有一次），或存在
/// 污染树的标志性相邻段 (`Documents`, `Data`) / (`Documents`, `Application`)
/// —— 合法 iOS 路径的 Documents 后面跟的是 quartz-game，绝不跟这两者。
pub fn is_suspicious_root(p: &Path) -> bool {
    let comps: Vec<String> = p
        .components()
        .filter_map(|c| match c {
            std::path::Component::Normal(seg) => Some(seg.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    if comps.iter().filter(|s| s.as_str() == "Documents").count() >= 2 {
        return true;
    }
    comps.windows(2).any(|w| {
        (w[0] == "Documents" && w[1] == "Data") || (w[0] == "Documents" && w[1] == "Application")
    })
}

/// 运行时注入的根目录（未注入返回 None）。
pub fn runtime_root() -> Option<PathBuf> {
    RUNTIME_ROOT.lock().expect("RUNTIME_ROOT 锁中毒").clone()
}

/// 壳层 nativeLibraryDir（APK jniLibs 解包落位目录，可 exec）。
///
/// Android 用途（v0.2.66 移动端修补）：
/// 1. CI 以 `libsunrise_prepare.so` 把 sunrise-prepare 打进 APK jniLibs，
///    安装后落位本目录 —— [`crate::sunrise::find_prepare_bin`] 在此查找；
/// 2. 修补材料包 `libsunrise_kit.tar.xz`（research-lock + parity 源）同落位，
///    首次修补前解包到 sunrise/；
/// 3. Termux openjdk 的 libandroid-spawn.so 依赖 libc++_shared.so —— 同在
///    本目录，java 子进程 LD_LIBRARY_PATH 兜底解析（壳层 JNI 注入）。
static NATIVE_LIB_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Android 内部私有目录（Context.getFilesDir()，v0.2.72 注入）。
///
/// 日志兜底根：注入根（公共/外部目录）的可写性随 ROM/授权/FUSE 波动，而
/// 内部私有目录在**任何设备上必定可写**（应用沙盒）。eventlog 与
/// launcher_log 的写入失败不再静默 —— 主根打开失败自动回退本目录同名
/// 文件；list_logs 同时扫描两处，保证「启动即落盘」在任何存储语义下成立。
/// 壳层 init_storage 经 resolve_android_internal() 注入；桌面/iOS 恒 None。
static INTERNAL_FILES_ROOT: Mutex<Option<PathBuf>> = Mutex::new(None);

/// 注入壳层 nativeLibraryDir（Android 壳层启动时经 JNI 取 ApplicationInfo）。
pub fn set_native_lib_dir(dir: PathBuf) {
    *NATIVE_LIB_DIR.lock().expect("NATIVE_LIB_DIR 锁中毒") = Some(dir);
}

/// 壳层 nativeLibraryDir（未注入返回 None；桌面/CI 恒 None）。
pub fn native_lib_dir() -> Option<PathBuf> {
    NATIVE_LIB_DIR
        .lock()
        .expect("NATIVE_LIB_DIR 锁中毒")
        .clone()
}

/// 注入可 exec 的 JVM pack 根目录（Android 壳层注入内部私有目录）。
pub fn set_runtime_jres_root(root: PathBuf) {
    *RUNTIME_JRES_ROOT.lock().expect("RUNTIME_JRES_ROOT 锁中毒") = Some(root);
}

/// 注入 Android 内部私有目录（v0.2.72 日志兜底根；壳层 init_storage 调用）。
pub fn set_internal_files_root(root: PathBuf) {
    *INTERNAL_FILES_ROOT
        .lock()
        .expect("INTERNAL_FILES_ROOT 锁中毒") = Some(root);
}

/// Android 内部私有目录（未注入返回 None；桌面/iOS 恒 None）。
pub fn internal_files_root() -> Option<PathBuf> {
    INTERNAL_FILES_ROOT
        .lock()
        .expect("INTERNAL_FILES_ROOT 锁中毒")
        .clone()
}

/// 日志写入/读取目录序列（v0.2.72）：主目录（`<根>/.minecraft/logs`）优先，
/// Android 内部私有目录（必定可写）兜底 —— 写入端失败即回退，读取端全扫。
/// 「启动即落盘」从「应该会写对」变为「任何存储语义下都有处可写」。
pub fn log_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![logs_dir(), minecraft_dir().join("logs")];
    if let Some(internal) = internal_files_root() {
        dirs.push(internal.join("logs"));
        dirs.push(internal.join(".minecraft").join("logs"));
    }
    let mut dedup = Vec::new();
    for d in dirs {
        if !dedup.contains(&d) {
            dedup.push(d);
        }
    }
    dedup
}

/// 清除 JVM pack 根目录注入（仅测试用：验证回退行为）。
#[cfg(test)]
pub(crate) fn clear_runtime_jres_root() {
    *RUNTIME_JRES_ROOT.lock().expect("RUNTIME_JRES_ROOT 锁中毒") = None;
}

/// JVM pack 安装根目录（exec 必须可用）：注入值优先，回退游戏根 jres/。
pub fn runtime_dir() -> PathBuf {
    if let Some(p) = RUNTIME_JRES_ROOT
        .lock()
        .expect("RUNTIME_JRES_ROOT 锁中毒")
        .clone()
    {
        return p;
    }
    game_root().join("jres")
}

/// 渲染层 pack 内文件的绝对路径（renderers::install_dir 的 paths 侧快捷方式，
/// 供 launch_env 动态注入 LIB_MESA_NAME 等绝对路径环境变量）。
pub fn install_dir_abs(renderer_id: &str, file: &str) -> String {
    runtime_dir()
        .join("renderers")
        .join(renderer_id)
        .join(file)
        .to_string_lossy()
        .into_owned()
}

/// 游戏根目录（唯一权威）。优先级：运行时注入 > 环境变量 > 平台默认。
pub fn game_root() -> PathBuf {
    if let Some(root) = runtime_root() {
        return root;
    }
    if let Ok(root) = std::env::var("QUARTZ_GAME_ROOT") {
        if !root.trim().is_empty() {
            return PathBuf::from(root);
        }
    }
    #[cfg(target_os = "android")]
    {
        PathBuf::from(format!(
            "/storage/emulated/0/Android/data/{ANDROID_PACKAGE_ID}/files"
        ))
    }
    // iOS：无 runtime_root 注入时的回退。壳层（init_storage）会经
    // set_runtime_root 注入真实可写根；此处回退只兜「早于注入的调用」。
    // iOS 沙盒里 Documents 经 Info.plist UIFileSharingEnabled 对文件 App
    // 暴露 —— 用户可从任意位置导入整合包/JRE tar.xz/模组。
    // v0.2.59：优先 ObjC 权威接口直解 Documents（ios_documents_dir ——
    // NSSearchPathForDirectoriesInDomains，替代 HOME 拼接；HOME 拼接是嵌套
    // 污染树的解析侧源头），None（ObjC 桥缺席）才回退 HOME 拼接兜底
    // （原逻辑保留，优先级：注入 > 权威 Documents > HOME）。
    #[cfg(target_os = "ios")]
    {
        if let Some(docs) = ios_documents_dir() {
            return docs.join("quartz-game");
        }
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
        PathBuf::from(home).join("Documents").join("quartz-game")
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
        PathBuf::from(home).join(".quartz-game")
    }
}

/// 游戏数据目录（iOS 使用无前导点的 `minecraft`，避免被苹果「文件」App 当成隐藏目录屏蔽；其余平台沿用 `.minecraft`）。
pub fn minecraft_dir() -> PathBuf {
    #[cfg(target_os = "ios")]
    {
        game_root().join("minecraft")
    }
    #[cfg(not(target_os = "ios"))]
    {
        game_root().join(".minecraft")
    }
}

/// versions/<v>/
pub fn version_dir(version: &str) -> PathBuf {
    versions_dir().join(version)
}

/// versions/
pub fn versions_dir() -> PathBuf {
    minecraft_dir().join("versions")
}

/// versions/<v>/<v>.json
pub fn version_json(version: &str) -> PathBuf {
    version_dir(version).join(format!("{version}.json"))
}

/// versions/<v>/<v>.jar
pub fn version_jar(version: &str) -> PathBuf {
    version_dir(version).join(format!("{version}.jar"))
}

/// 每版本独立原生库目录：`versions/<v>/<v>-natives/`（与 HMCL / PCL2 / FCL / ZL2 一致）。
pub fn version_natives_dir(version: &str) -> PathBuf {
    version_dir(version).join(format!("{version}-natives"))
}

/// 查找版本目录内的主版本 JSON（兼容目录名与 `.json` 名不一致的场景）：
/// 1. 优先 `<dir>/<dir_name>.json`；
/// 2. 回退扫描目录内首个包含 `"id"` 且包含 `"mainClass"` / `"inheritsFrom"` / `"patches"`
///    的 `.json` 文件（自动跳过 `quartz_version.json` 等启动器配置文件）。
pub fn find_version_json(version_dir: &Path) -> Option<PathBuf> {
    if let Some(dir_name) = version_dir.file_name().and_then(|n| n.to_str()) {
        let exact = version_dir.join(format!("{dir_name}.json"));
        if exact.is_file() {
            return Some(exact);
        }
    }
    let mut candidates: Vec<PathBuf> = fs::read_dir(version_dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("json"))
                    .unwrap_or(false)
        })
        .filter(|p| {
            let fname = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            fname != "quartz_version.json" && fname != "instances.json"
        })
        .collect();
    candidates.sort();
    for path in candidates {
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) else {
            continue;
        };
        let has_id = val.get("id").and_then(|v| v.as_str()).is_some();
        let has_marker = val.get("mainClass").is_some()
            || val.get("inheritsFrom").is_some()
            || val.get("patches").and_then(|v| v.as_array()).map(|a| !a.is_empty()).unwrap_or(false);
        if has_id && has_marker {
            return Some(path);
        }
    }
    None
}

/// 解析版本的实际 JSON 路径（支持目录名与 `.json` 不一致时自动回退）。
pub fn version_json_resolved(version: &str) -> PathBuf {
    find_version_json(&version_dir(version)).unwrap_or_else(|| version_json(version))
}

/// 查找版本目录内的主客户端 `.jar`（兼容重命名无 inheritsFrom 的原版目录）：
/// 1. 优先 `<dir>/<dir_name>.jar`；
/// 2. 回退扫描目录顶层唯一 `.jar` 文件。
pub fn find_version_jar(version_dir: &Path) -> Option<PathBuf> {
    if let Some(dir_name) = version_dir.file_name().and_then(|n| n.to_str()) {
        let exact = version_dir.join(format!("{dir_name}.jar"));
        if exact.is_file() {
            return Some(exact);
        }
    }
    let jars: Vec<PathBuf> = fs::read_dir(version_dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("jar"))
                    .unwrap_or(false)
        })
        .collect();
    if jars.len() == 1 {
        return jars.into_iter().next();
    }
    None
}

/// 解析版本的实际客户端 `.jar` 路径（支持重命名目录时回退发现唯一 `.jar`）。
pub fn version_jar_resolved(version: &str) -> PathBuf {
    find_version_jar(&version_dir(version)).unwrap_or_else(|| version_jar(version))
}

/// 单版本三态隔离模式（与 FCL / ZL2 / PCL2 / HMCL 对齐）：
/// - `Global`：跟随全局设置（并兼容自动识别外部启动器隔离配置）；
/// - `On`：强制隔离到 `.minecraft/versions/<v>/`；
/// - `Off`：强制共享 `.minecraft/`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VersionIsolationMode {
    #[default]
    Global,
    On,
    Off,
}

impl VersionIsolationMode {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "global" | "follow_global" | "default" => Some(Self::Global),
            "on" | "enable" | "enabled" | "true" | "1" => Some(Self::On),
            "off" | "disable" | "disabled" | "false" | "0" => Some(Self::Off),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Global => "global",
            Self::On => "on",
            Self::Off => "off",
        }
    }
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionIsolationConfig {
    #[serde(default)]
    pub isolation: VersionIsolationMode,
}

/// 单版本隔离配置文件路径：`versions/<v>/quartz_version.json`。
pub fn version_config_path(version: &str) -> PathBuf {
    version_dir(version).join("quartz_version.json")
}

/// 读取单版本三态隔离模式（缺省为 `Global`）。
pub fn read_version_isolation_mode(version: &str) -> VersionIsolationMode {
    let path = version_config_path(version);
    fs::read_to_string(&path)
        .ok()
        .and_then(|t| serde_json::from_str::<VersionIsolationConfig>(&t).ok())
        .map(|c| c.isolation)
        .unwrap_or(VersionIsolationMode::Global)
}

/// 写入单版本三态隔离模式到 `versions/<v>/quartz_version.json`。
pub fn write_version_isolation_mode(
    version: &str,
    mode: VersionIsolationMode,
) -> std::io::Result<()> {
    let dir = version_dir(version);
    fs::create_dir_all(&dir)?;
    let cfg = VersionIsolationConfig { isolation: mode };
    let text = serde_json::to_string_pretty(&cfg)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
    fs::write(version_config_path(version), text)
}

fn dir_has_entries(dir: &Path) -> bool {
    fs::read_dir(dir)
        .ok()
        .and_then(|mut rd| rd.next())
        .is_some()
}

/// 自动识别外部启动器（FCL / HMCL / Zalith Launcher 2 / PCL2）的隔离标记或已有版本内游戏数据：
/// 1. `fclversion.cfg`（FCL）：`usesGlobal == true` -> `None`；否则按 `isolateGameDir` / `gameDirType`；
/// 2. `hmclversion.cfg`（HMCL）：`usesGlobal == true` -> `None`；否则 `gameDirType == 1 || 2` -> `Some(true)`，`0` -> `Some(false)`；
/// 3. `zalith_version.cfg`（ZL2）：`isolationType == "ENABLE"` -> `Some(true)`，`"DISABLE"` -> `Some(false)`；
/// 4. `PCL/Setup.ini`（PCL2）：`VersionArgumentIndieV2` / `VersionArgumentIndie`：`1`/`True` -> `Some(true)`，`2`/`False` -> `Some(false)`，`0` -> `None`（跟随全局）；
/// 5. 启发式检测：版本目录内存在非空 `mods/`、`saves/`、`config/` 或存在 `options.txt` -> `Some(true)`。
pub fn detect_external_isolation(vdir: &Path) -> Option<bool> {
    // 1. FoldCraftLauncher: fclversion.cfg
    let fcl_cfg = vdir.join("fclversion.cfg");
    if let Ok(text) = fs::read_to_string(&fcl_cfg) {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) {
            if val.get("usesGlobal").and_then(|v| v.as_bool()) == Some(true) {
                return None;
            }
            if let Some(b) = val.get("isolateGameDir").and_then(|v| v.as_bool()) {
                return Some(b);
            }
            if let Some(t) = val.get("gameDirType").and_then(|v| v.as_i64()) {
                return match t {
                    1 | 2 => Some(true),
                    0 => Some(false),
                    _ => None,
                };
            }
        }
    }

    // 2. HMCL: hmclversion.cfg（先判 usesGlobal == true，避免把跟随全局的版本误判为独立覆盖）
    let hmcl_cfg = vdir.join("hmclversion.cfg");
    if let Ok(text) = fs::read_to_string(&hmcl_cfg) {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) {
            if val.get("usesGlobal").and_then(|v| v.as_bool()) == Some(true) {
                return None;
            }
            if let Some(t) = val.get("gameDirType").and_then(|v| v.as_i64()) {
                return match t {
                    1 | 2 => Some(true),
                    0 => Some(false),
                    _ => None,
                };
            }
        }
    }

    // 3. Zalith Launcher 2: zalith_version.cfg
    let zl2_cfg = vdir.join("zalith_version.cfg");
    if let Ok(text) = fs::read_to_string(&zl2_cfg) {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(t) = val.get("isolationType").and_then(|v| v.as_str()) {
                match t.trim().to_ascii_uppercase().as_str() {
                    "ENABLE" | "ON" | "TRUE" => return Some(true),
                    "DISABLE" | "OFF" | "FALSE" => return Some(false),
                    _ => {} // FOLLOW_GLOBAL -> 继续走启发式或全局设置
                }
            }
        }
    }

    // 4. PCL2: PCL/Setup.ini（0 = 跟随全局，1/True = 开启隔离，2/False = 关闭隔离）
    let pcl_ini = vdir.join("PCL").join("Setup.ini");
    if let Ok(text) = fs::read_to_string(&pcl_ini) {
        for line in text.lines() {
            let trimmed = line.trim();
            if let Some(val) = trimmed
                .strip_prefix("VersionArgumentIndieV2:")
                .or_else(|| trimmed.strip_prefix("VersionArgumentIndie:"))
            {
                match val.trim().to_ascii_lowercase().as_str() {
                    "1" | "true" => return Some(true),
                    "2" | "false" => return Some(false),
                    "0" => return None,
                    _ => {}
                }
            }
        }
    }

    // 4. 启发式检测：版本目录下已存在实际游玩内容（避免空目录误判）
    if vdir.join("options.txt").is_file()
        || dir_has_entries(&vdir.join("mods"))
        || dir_has_entries(&vdir.join("saves"))
        || dir_has_entries(&vdir.join("config"))
    {
        return Some(true);
    }

    None
}

/// 计算指定版本最终是否启用版本隔离。
pub fn effective_version_isolation(version: &str, global_isolation: bool) -> bool {
    match read_version_isolation_mode(version) {
        VersionIsolationMode::On => true,
        VersionIsolationMode::Off => false,
        VersionIsolationMode::Global => {
            detect_external_isolation(&version_dir(version)).unwrap_or(global_isolation)
        }
    }
}

/// 全仓唯一权威的 `gameDir` 解析器（Version = Instance 语义，与 FCL / ZL2 / PCL2 / HMCL 完全对齐）：
/// - `version_id == Some("__sunrise__")` -> Sunrise 引擎独立 `game/` 目录；
/// - `version_id == Some(v)` 且 `effective_version_isolation(v, global_isolation)` 为 true -> `.minecraft/versions/<v>/`；
/// - 其余场景 -> `.minecraft/`。
pub fn resolve_game_dir(version_id: Option<&str>, global_isolation: bool) -> PathBuf {
    if let Some(v) = version_id.map(str::trim).filter(|s| !s.is_empty()) {
        if v == "__sunrise__" {
            return crate::sunrise::dir().join("game");
        }
        if effective_version_isolation(v, global_isolation) {
            return version_dir(v);
        }
    }
    minecraft_dir()
}

/// libraries/
pub fn libraries_dir() -> PathBuf {
    minecraft_dir().join("libraries")
}

/// libraries/<maven 相对路径>
pub fn library_path(maven_relative: &str) -> PathBuf {
    libraries_dir().join(maven_relative)
}

/// assets/
pub fn assets_dir() -> PathBuf {
    minecraft_dir().join("assets")
}

/// assets/indexes/
pub fn asset_indexes_dir() -> PathBuf {
    assets_dir().join("indexes")
}

/// assets/indexes/<id>.json
pub fn asset_index_file(index_id: &str) -> PathBuf {
    asset_indexes_dir().join(format!("{index_id}.json"))
}

/// assets/objects/
pub fn asset_objects_dir() -> PathBuf {
    assets_dir().join("objects")
}

/// assets/objects/<hash[:2]>/<hash>
pub fn asset_object_path(hash: &str) -> PathBuf {
    let prefix = hash.get(..2).unwrap_or(hash);
    asset_objects_dir().join(prefix).join(hash)
}

/// saves/ mods/ resourcepacks/ shaderpacks/ config/ logs/
pub fn saves_dir() -> PathBuf {
    minecraft_dir().join("saves")
}
pub fn mods_dir() -> PathBuf {
    minecraft_dir().join("mods")
}
pub fn resourcepacks_dir() -> PathBuf {
    minecraft_dir().join("resourcepacks")
}
pub fn shaderpacks_dir() -> PathBuf {
    minecraft_dir().join("shaderpacks")
}
pub fn config_dir() -> PathBuf {
    minecraft_dir().join("config")
}
/// 统一日志目录（`<game_root>/logs`）：launch-* / launcher-* / sunrise-engine / hs_err / crash 全部集中于此。
pub fn logs_dir() -> PathBuf {
    game_root().join("logs")
}

/// .minecraft/options.txt
pub fn options_txt() -> PathBuf {
    minecraft_dir().join("options.txt")
}

/// files/accounts.json（注意：在游戏根，不在 .minecraft 内）
pub fn accounts_file() -> PathBuf {
    game_root().join("accounts.json")
}

/// files/jres/<jre-id>/
pub fn jres_dir() -> PathBuf {
    game_root().join("jres")
}

/// 无损递归合并迁移目录（目标不存在才移动，避免覆盖已有数据；全平台复用）。
fn merge_dir_move(src: &std::path::Path, dst: &std::path::Path) {
    let Ok(rd) = fs::read_dir(src) else {
        return;
    };
    let _ = fs::create_dir_all(dst);
    for e in rd.flatten() {
        let sp = e.path();
        let dp = dst.join(e.file_name());
        if sp.is_dir() {
            if !dp.exists() {
                if fs::rename(&sp, &dp).is_err() {
                    merge_dir_move(&sp, &dp);
                }
            } else {
                merge_dir_move(&sp, &dp);
            }
        } else if !dp.exists() {
            if fs::rename(&sp, &dp).is_err() {
                let _ = fs::copy(&sp, &dp);
                let _ = fs::remove_file(&sp);
            }
        }
    }
    let _ = fs::remove_dir(src);
}

#[cfg(target_os = "ios")]
fn migrate_ios_hidden_minecraft_dir() {
    let legacy = game_root().join(".minecraft");
    let target = minecraft_dir();
    if !legacy.exists() || legacy == target {
        return;
    }
    if !target.exists() {
        if fs::rename(&legacy, &target).is_ok() {
            return;
        }
    }
    merge_dir_move(&legacy, &target);
}

/// 启动时一次性无损自愈迁移：
/// 将旧版本双层嵌套目录（`.minecraft/instances/instances/<id>/`）、
/// 旧实例目录（`.minecraft/instances/<id>/`）以及 Wave 1/3 误落盘目录（`<game_root>/instances/<id>/`）
/// 中的非空游戏数据合并迁移至标准 `.minecraft/versions/<id>/`，并自动为迁移版本写入 `isolation: "on"`。
/// 同时将旧索引 `instances.json` 迁移至 `.minecraft/quartz-instances.json`。
pub fn migrate_legacy_instance_dirs() -> usize {
    let mc = minecraft_dir();
    let root = game_root();
    let mut migrated = 0usize;

    // ① 迁移旧索引文件 -> .minecraft/quartz-instances.json
    let target_index = mc.join("quartz-instances.json");
    if !target_index.exists() {
        for legacy_idx in [
            mc.join("instances").join("instances").join("instances.json"),
            mc.join("instances").join("instances.json"),
            root.join("instances").join("instances.json"),
        ] {
            if legacy_idx.is_file() {
                let _ = fs::create_dir_all(&mc);
                if fs::copy(&legacy_idx, &target_index).is_ok() {
                    break;
                }
            }
        }
    }

    // ② 迁移旧实例数据目录 -> .minecraft/versions/<id>/
    let legacy_roots = [
        mc.join("instances").join("instances"),
        root.join("instances"),
        mc.join("instances"),
    ];
    for legacy_root in legacy_roots {
        if !legacy_root.is_dir() {
            continue;
        }
        let Ok(entries) = fs::read_dir(&legacy_root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(String::from) else {
                continue;
            };
            if name.starts_with('.') || name == "instances" {
                continue;
            }
            // 仅迁移包含实际数据的目录（避免空壳目录污染 versions/）
            let has_real_data = path.join("options.txt").is_file()
                || ["mods", "saves", "config", "resourcepacks", "shaderpacks", "screenshots", "logs", "crash-reports"]
                    .iter()
                    .any(|sub| dir_has_entries(&path.join(sub)))
                || fs::read_dir(&path)
                    .ok()
                    .map(|rd| {
                        rd.flatten().any(|e| {
                            let p = e.path();
                            p.is_file()
                        })
                    })
                    .unwrap_or(false);
            if !has_real_data {
                continue;
            }
            let dst = version_dir(&name);
            merge_dir_move(&path, &dst);
            if read_version_isolation_mode(&name) == VersionIsolationMode::Global {
                let _ = write_version_isolation_mode(&name, VersionIsolationMode::On);
            }
            migrated += 1;
        }
        // 若旧根已清空则顺手移除
        let _ = fs::remove_dir(&legacy_root);
    }
    migrated
}

pub fn ensure_layout() -> std::io::Result<()> {
    #[cfg(target_os = "ios")]
    migrate_ios_hidden_minecraft_dir();
    let _ = migrate_legacy_instance_dirs();
    let dirs = [
        minecraft_dir(),
        versions_dir(),
        libraries_dir(),
        asset_indexes_dir(),
        asset_objects_dir(),
        saves_dir(),
        mods_dir(),
        resourcepacks_dir(),
        shaderpacks_dir(),
        config_dir(),
        logs_dir(),
        jres_dir(),
    ];
    for dir in &dirs {
        fs::create_dir_all(dir)?;
    }
    let options = options_txt();
    if !options.exists() {
        fs::write(&options, "")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // 单测试函数串行执行：RUNTIME_ROOT 是进程级全局状态，
    // 拆成多个并行测试会互相污染（先验证默认布局，再验证运行时覆盖）。
    // 跨模块共享：runtime/lwjgl/renderers 的测试也触碰同一全局，须同锁。
    #[test]
    fn layout_and_runtime_override() {
        let _guard = crate::runtime::tests::TEST_STATE_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        // —— 默认布局：全部派生路径相对同一根 —— //
        let root = game_root();
        assert!(root.ends_with(".minecraft") || root.join(".minecraft").is_absolute());
        assert_eq!(
            version_jar("1.20.4"),
            versions_dir().join("1.20.4/1.20.4.jar")
        );
        assert_eq!(
            asset_object_path("abcdef12"),
            asset_objects_dir().join("ab/abcdef12")
        );
        assert_eq!(
            library_path("org/lwjgl/lwjgl/3.3.1/lwjgl-3.3.1.jar"),
            libraries_dir().join("org/lwjgl/lwjgl/3.3.1/lwjgl-3.3.1.jar")
        );
        // accounts.json 与 jres 位于游戏根（而非 .minecraft 内）
        assert_eq!(accounts_file(), root.join("accounts.json"));
        assert_eq!(jres_dir(), root.join("jres"));

        // —— 运行时覆盖（Android 壳层注入场景，可重入以支持授权后切换根目录）—— //
        let override_root = std::env::temp_dir().join("quartz-test-root");
        assert!(set_runtime_root(override_root.clone()));
        assert_eq!(game_root(), override_root);
        assert_eq!(runtime_root(), Some(override_root.clone()));
        assert_eq!(minecraft_dir(), override_root.join(".minecraft"));
        assert_eq!(accounts_file(), override_root.join("accounts.json"));

        // —— 授权后切换根目录（重注入覆盖旧值）—— //
        let public_root = std::env::temp_dir().join("quartz-test-public");
        assert!(set_runtime_root(public_root.clone()));
        assert_eq!(game_root(), public_root);

        // —— JVM pack 目录：清除注入后回退游戏根 jres/，注入后用注入值 —— //
        clear_runtime_jres_root();
        let jres_root = public_root.join("jres");
        assert_eq!(runtime_dir(), jres_root);
        let exec_root = std::env::temp_dir().join("quartz-test-jres");
        set_runtime_jres_root(exec_root.clone());
        assert_eq!(runtime_dir(), exec_root);
        set_runtime_jres_root(jres_root.clone());
        assert_eq!(runtime_dir(), jres_root);
        // 恢复中性状态，避免影响其他测试
        set_runtime_jres_root(exec_root.clone());
    }

    #[test]
    fn isolation_modes_external_compat_and_migration() {
        let _guard = crate::runtime::tests::TEST_STATE_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let prev_root = runtime_root();
        let root = std::env::temp_dir().join(format!("quartz-iso-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        assert!(set_runtime_root(root.clone()));

        // 1. version_natives_dir
        assert_eq!(
            version_natives_dir("1.21.4"),
            version_dir("1.21.4").join("1.21.4-natives")
        );

        // 2. find_version_json fallback when dir name != json name (skips quartz_version.json)
        let renamed = version_dir("MyCustomPack");
        fs::create_dir_all(&renamed).unwrap();
        write_version_isolation_mode("MyCustomPack", VersionIsolationMode::Global).unwrap();
        fs::write(
            renamed.join("fabric-1.21.1.json"),
            r#"{"id":"fabric-1.21.1","type":"release","inheritsFrom":"1.21.1","mainClass":"net.fabricmc.loader.impl.launch.knot.KnotClient"}"#,
        )
        .unwrap();
        assert_eq!(
            find_version_json(&renamed).unwrap(),
            renamed.join("fabric-1.21.1.json")
        );

        // 3. Empty mods/ must NOT falsely trigger isolation heuristic
        let empty_v = version_dir("1.20.4-clean");
        fs::create_dir_all(empty_v.join("mods")).unwrap();
        assert_eq!(detect_external_isolation(&empty_v), None);
        assert!(!effective_version_isolation("1.20.4-clean", false));
        assert!(effective_version_isolation("1.20.4-clean", true));

        // 4. Non-empty mods/ triggers heuristic isolation
        fs::write(empty_v.join("mods").join("sodium.jar"), b"jar").unwrap();
        assert_eq!(detect_external_isolation(&empty_v), Some(true));
        assert!(effective_version_isolation("1.20.4-clean", false));

        // 5. Explicit Off overrides heuristic
        write_version_isolation_mode("1.20.4-clean", VersionIsolationMode::Off).unwrap();
        assert!(!effective_version_isolation("1.20.4-clean", true));
        assert_eq!(resolve_game_dir(Some("1.20.4-clean"), true), minecraft_dir());

        // 6. HMCL / ZL2 / PCL2 external configs
        let hmcl_v = version_dir("hmcl-ver");
        fs::create_dir_all(&hmcl_v).unwrap();
        fs::write(hmcl_v.join("hmclversion.cfg"), r#"{"gameDirType": 1}"#).unwrap();
        assert_eq!(detect_external_isolation(&hmcl_v), Some(true));
        assert_eq!(resolve_game_dir(Some("hmcl-ver"), false), hmcl_v);

        let zl2_v = version_dir("zl2-ver");
        fs::create_dir_all(&zl2_v).unwrap();
        fs::write(zl2_v.join("zalith_version.cfg"), r#"{"isolationType": "DISABLE"}"#).unwrap();
        assert_eq!(detect_external_isolation(&zl2_v), Some(false));
        assert!(!effective_version_isolation("zl2-ver", true));

        let pcl_v = version_dir("pcl-ver");
        fs::create_dir_all(pcl_v.join("PCL")).unwrap();
        fs::write(
            pcl_v.join("PCL").join("Setup.ini"),
            "VersionArgumentIndieV2:1
",
        )
        .unwrap();
        assert_eq!(detect_external_isolation(&pcl_v), Some(true));

        // HMCL usesGlobal: true 必须返回 None（跟随全局），不能误读残留 gameDirType
        let hmcl_global = version_dir("hmcl-global");
        fs::create_dir_all(&hmcl_global).unwrap();
        fs::write(
            hmcl_global.join("hmclversion.cfg"),
            r#"{"usesGlobal": true, "gameDirType": 0}"#,
        )
        .unwrap();
        assert_eq!(detect_external_isolation(&hmcl_global), None);
        assert!(effective_version_isolation("hmcl-global", true));
        assert!(!effective_version_isolation("hmcl-global", false));

        // FCL fclversion.cfg
        let fcl_v = version_dir("fcl-ver");
        fs::create_dir_all(&fcl_v).unwrap();
        fs::write(
            fcl_v.join("fclversion.cfg"),
            r#"{"usesGlobal": false, "isolateGameDir": true}"#,
        )
        .unwrap();
        assert_eq!(detect_external_isolation(&fcl_v), Some(true));

        // PCL2 Setup.ini: 0 -> None(跟随全局), True -> Some(true), False -> Some(false)
        fs::write(
            pcl_v.join("PCL").join("Setup.ini"),
            "VersionArgumentIndieV2:0\n",
        )
        .unwrap();
        assert_eq!(detect_external_isolation(&pcl_v), None);
        assert!(effective_version_isolation("pcl-ver", true));
        fs::write(
            pcl_v.join("PCL").join("Setup.ini"),
            "VersionArgumentIndieV2:True\n",
        )
        .unwrap();
        assert_eq!(detect_external_isolation(&pcl_v), Some(true));
        fs::write(
            pcl_v.join("PCL").join("Setup.ini"),
            "VersionArgumentIndieV2:False\n",
        )
        .unwrap();
        assert_eq!(detect_external_isolation(&pcl_v), Some(false));

        // 重命名原版目录 .jar 回退发现
        let renamed_vanilla = version_dir("MyVanilla");
        fs::create_dir_all(&renamed_vanilla).unwrap();
        fs::write(renamed_vanilla.join("1.20.4.jar"), b"jar").unwrap();
        assert_eq!(
            find_version_jar(&renamed_vanilla).unwrap(),
            renamed_vanilla.join("1.20.4.jar")
        );

        // 7. Legacy double-nested & root/instances lossless migration
        let double_nested = minecraft_dir().join("instances").join("instances").join("legacy-pack");
        fs::create_dir_all(double_nested.join("mods")).unwrap();
        fs::write(double_nested.join("mods").join("iris.jar"), b"iris-bytes").unwrap();
        let root_inst = root.join("instances").join("wave1-pack");
        fs::create_dir_all(root_inst.join("saves").join("world1")).unwrap();
        fs::write(root_inst.join("saves").join("world1").join("level.dat"), b"nbt").unwrap();

        let count = migrate_legacy_instance_dirs();
        assert_eq!(count, 2);
        assert!(version_dir("legacy-pack").join("mods").join("iris.jar").is_file());
        assert_eq!(read_version_isolation_mode("legacy-pack"), VersionIsolationMode::On);
        assert!(version_dir("wave1-pack").join("saves").join("world1").join("level.dat").is_file());
        assert_eq!(read_version_isolation_mode("wave1-pack"), VersionIsolationMode::On);

        let _ = fs::remove_dir_all(&root);
        if let Some(prev) = prev_root {
            let _ = set_runtime_root(prev);
        } else {
            *RUNTIME_ROOT.lock().expect("RUNTIME_ROOT 锁中毒") = None;
        }
    }
}
