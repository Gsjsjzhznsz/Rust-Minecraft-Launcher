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

/// 首次运行：创建全部标准目录并放置空 options.txt（幂等）。
#[cfg(target_os = "ios")]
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

pub fn ensure_layout() -> std::io::Result<()> {
    #[cfg(target_os = "ios")]
    migrate_ios_hidden_minecraft_dir();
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
}
