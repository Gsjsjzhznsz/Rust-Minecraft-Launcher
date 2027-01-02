//! Quartz 插件系统核心层（存储 / 清单 / ZIP 导入 / WASM 校验 / 后端原生 Hook 补丁）。
//!
//! 目录布局：
//! `<quartz_root>/plugins/`
//! ├── `plugins_state.json`          # 启用/禁用状态持久化
//! ├── `<plugin_id>/`
//! │   ├── `plugin.json`             # 清单（id/name/version/author/entry/style/wasm/permissions/hooks）
//! │   ├── `index.js`                # 前端 ES 模块（支持零刷新热重载 + Hook 注册）
//! │   ├── `style.css`               # 可选热重载样式表
//! │   ├── `main.wasm`               # 可选 WebAssembly 模块（校验 `\0asm` 头，零 JIT 跨全端运行）
//! │   └── `storage.json`            # 插件独立持久化 KV 存储

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

use crate::paths;

/// 内置示例插件的真实可运行 WebAssembly 模块（113 字节，导出：
/// `plugin_api_version() -> i32`, `add(i32, i32) -> i32`, `calc_recommended_ram_mb(i32) -> i32`）。
pub const SAMPLE_PLUGIN_WASM: &[u8] = &[
    0, 97, 115, 109, 1, 0, 0, 0, 1, 16, 3, 96, 0, 1, 127, 96, 2, 127, 127, 1, 127, 96, 1, 127, 1,
    127, 3, 4, 3, 0, 1, 2, 7, 54, 3, 18, 112, 108, 117, 103, 105, 110, 95, 97, 112, 105, 95, 118,
    101, 114, 115, 105, 111, 110, 0, 0, 3, 97, 100, 100, 0, 1, 23, 99, 97, 108, 99, 95, 114, 101,
    99, 111, 109, 109, 101, 110, 100, 101, 100, 95, 114, 97, 109, 95, 109, 98, 0, 2, 10, 23, 3, 4,
    0, 65, 2, 11, 7, 0, 32, 0, 32, 1, 106, 11, 8, 0, 32, 0, 65, 128, 4, 106, 11,
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub entry: Option<String>,
    #[serde(default)]
    pub style: Option<String>,
    #[serde(default)]
    pub wasm: Option<String>,
    #[serde(default)]
    pub min_quartz_version: Option<String>,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub hooks: Vec<String>,
    #[serde(default)]
    pub environments: Vec<PluginEnvRequirement>,
    #[serde(default)]
    pub renderers: Vec<CustomPluginRenderer>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PluginEnvRequirement {
    pub kind: String,
    #[serde(default)]
    pub min_version: Option<String>,
    #[serde(default)]
    pub optional: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct EnvRuntimeOverride {
    pub kind: String,
    #[serde(default)]
    pub custom_bin: String,
    #[serde(default)]
    pub home_dir: String,
    #[serde(default)]
    pub download_url: String,
    #[serde(default)]
    pub extra_args: Vec<String>,
    #[serde(default)]
    pub env_vars: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CustomPluginRenderer {
    pub id: String,
    pub name: String,
    #[serde(default = "default_platform_all")]
    pub platform: String,
    #[serde(default)]
    pub lib_name: String,
    #[serde(default)]
    pub download_url: String,
    #[serde(default)]
    pub env_vars: BTreeMap<String, String>,
    #[serde(default)]
    pub description: String,
}

fn default_platform_all() -> String {
    "all".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PluginEnvConfig {
    #[serde(default)]
    pub active_jre: String,
    #[serde(default)]
    pub active_renderer: String,
    #[serde(default)]
    pub runtimes: BTreeMap<String, EnvRuntimeOverride>,
    #[serde(default)]
    pub custom_renderers: Vec<CustomPluginRenderer>,
    #[serde(default)]
    pub global_env: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedRuntimeInfo {
    pub kind: String,
    pub label: String,
    pub available: bool,
    pub source: String,
    pub path: String,
    pub version: String,
    pub configured_bin: String,
    pub configured_home: String,
    pub download_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedRendererInfo {
    pub id: String,
    pub name: String,
    pub platform: String,
    pub installed: bool,
    pub active: bool,
    pub custom: bool,
    pub download_url: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentSnapshot {
    pub platform: String,
    pub arch: String,
    pub runtimes: Vec<DetectedRuntimeInfo>,
    pub renderers: Vec<DetectedRendererInfo>,
    pub config: PluginEnvConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginSummary {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub enabled: bool,
    pub has_js: bool,
    pub has_css: bool,
    pub has_wasm: bool,
    pub wasm_size: usize,
    pub permissions: Vec<String>,
    pub hooks: Vec<String>,
    pub revision: u64,
    pub dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginBundle {
    pub manifest: PluginManifest,
    pub enabled: bool,
    pub revision: u64,
    pub js_code: Option<String>,
    pub css_code: Option<String>,
    pub wasm_base64: Option<String>,
    pub wasm_size: usize,
    pub files: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UrlRewriteRule {
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CustomCrashRule {
    pub id: String,
    pub title: String,
    pub pattern: String,
    pub suggestion: String,
    #[serde(default = "default_severity")]
    pub severity: String,
}

fn default_severity() -> String {
    "error".to_string()
}

/// 单个插件同步到 Rust 原生层的 Hook 补丁（修改 JVM 参数、环境变量、下载 URL、Sunrise 选项、自定义崩溃规则）。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BackendHookPatch {
    pub plugin_id: String,
    #[serde(default)]
    pub extra_jvm_args: Vec<String>,
    #[serde(default)]
    pub remove_jvm_args: Vec<String>,
    #[serde(default)]
    pub extra_env: BTreeMap<String, String>,
    #[serde(default)]
    pub url_rewrites: Vec<UrlRewriteRule>,
    #[serde(default)]
    pub sunrise_options: BTreeMap<String, String>,
    #[serde(default)]
    pub custom_crash_rules: Vec<CustomCrashRule>,
}

/// 合并所有已启用插件后的原生层 Hook 视图。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MergedBackendHooks {
    pub extra_jvm_args: Vec<String>,
    pub remove_jvm_args: Vec<String>,
    pub extra_env: BTreeMap<String, String>,
    pub url_rewrites: Vec<UrlRewriteRule>,
    pub sunrise_options: BTreeMap<String, String>,
    pub custom_crash_rules: Vec<CustomCrashRule>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct PluginsStateFile {
    #[serde(default)]
    disabled: BTreeSet<String>,
}

static BACKEND_HOOKS: OnceLock<Mutex<BTreeMap<String, BackendHookPatch>>> = OnceLock::new();

fn backend_hooks_store() -> &'static Mutex<BTreeMap<String, BackendHookPatch>> {
    BACKEND_HOOKS.get_or_init(|| Mutex::new(BTreeMap::new()))
}


pub fn b64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((input.len() + 2) / 3 * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(n & 63) as usize] as char } else { '=' });
    }
    out
}

pub fn b64_decode(input: &str) -> Result<Vec<u8>, String> {
    fn val(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if bytes.len() % 4 != 0 {
        return Err("Base64 长度非法".to_string());
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for chunk in bytes.chunks(4) {
        let v0 = val(chunk[0]).ok_or_else(|| "Base64 字符非法".to_string())? as u32;
        let v1 = val(chunk[1]).ok_or_else(|| "Base64 字符非法".to_string())? as u32;
        let pad2 = chunk[2] == b'=';
        let pad3 = chunk[3] == b'=';
        let v2 = if pad2 { 0 } else { val(chunk[2]).ok_or_else(|| "Base64 字符非法".to_string())? as u32 };
        let v3 = if pad3 { 0 } else { val(chunk[3]).ok_or_else(|| "Base64 字符非法".to_string())? as u32 };
        let n = (v0 << 18) | (v1 << 12) | (v2 << 6) | v3;
        out.push(((n >> 16) & 0xff) as u8);
        if !pad2 { out.push(((n >> 8) & 0xff) as u8); }
        if !pad3 { out.push((n & 0xff) as u8); }
    }
    Ok(out)
}

pub fn plugins_dir() -> PathBuf {
    paths::game_root().join("plugins")
}

fn state_file_path() -> PathBuf {
    plugins_dir().join("plugins_state.json")
}

fn read_state_file() -> PluginsStateFile {
    fs::read_to_string(state_file_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn write_state_file(st: &PluginsStateFile) -> Result<(), String> {
    let dir = plugins_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("创建插件目录失败：{e}"))?;
    let json = serde_json::to_string_pretty(st).map_err(|e| e.to_string())?;
    fs::write(state_file_path(), json).map_err(|e| format!("保存插件状态失败：{e}"))
}

pub const CURRENT_QUARTZ_VERSION: &str = "0.2.109";

fn parse_semver_tuple(v: &str) -> (u32, u32, u32) {
    let clean = v.trim().trim_start_matches('v').split(['-', '+']).next().unwrap_or("");
    let mut parts = clean.split('.').map(|s| s.parse::<u32>().unwrap_or(0));
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

/// 校验插件清单要求的 `min_quartz_version` 是否兼容当前启动器版本。
pub fn check_min_quartz_version(min_ver: Option<&str>) -> Result<(), String> {
    let Some(req) = min_ver.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(());
    };
    if parse_semver_tuple(CURRENT_QUARTZ_VERSION) < parse_semver_tuple(req) {
        return Err(format!(
            "该插件需要 Quartz Launcher v{req} 及以上版本（当前版本：v{CURRENT_QUARTZ_VERSION}）"
        ));
    }
    Ok(())
}

pub fn validate_plugin_id(id: &str) -> Result<(), String> {
    if id.is_empty() || id.len() > 64 {
        return Err("插件 ID 长度需在 1~64 之间".to_string());
    }
    if !id
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
        || id.starts_with('.')
        || id.contains("..")
    {
        return Err("插件 ID 仅允许字母、数字、连字符、下划线与单点".to_string());
    }
    Ok(())
}

fn sanitize_rel_path(rel: &str) -> Result<PathBuf, String> {
    let p = Path::new(rel);
    if p.is_absolute() {
        return Err("不允许绝对路径".to_string());
    }
    let mut clean = PathBuf::new();
    for comp in p.components() {
        match comp {
            Component::Normal(seg) => clean.push(seg),
            Component::CurDir => {}
            _ => return Err("路径包含非法跳转（..）".to_string()),
        }
    }
    if clean.as_os_str().is_empty() {
        return Err("文件路径不能为空".to_string());
    }
    Ok(clean)
}

pub fn validate_wasm_bytes(bytes: &[u8]) -> Result<(), String> {
    if bytes.len() < 8 || &bytes[0..4] != b"\0asm" {
        return Err("无效的 WebAssembly 文件（缺少 \\0asm 魔数头）".to_string());
    }
    Ok(())
}

fn dir_revision(dir: &Path) -> u64 {
    let mut max_ms = 0u64;
    if let Ok(entries) = fs::read_dir(dir) {
        for e in entries.flatten() {
            if let Ok(md) = e.metadata() {
                if let Ok(modified) = md.modified() {
                    if let Ok(dur) = modified.duration_since(UNIX_EPOCH) {
                        max_ms = max_ms.max(dur.as_millis() as u64);
                    }
                }
            }
        }
    }
    max_ms
}

fn resolve_entry_file(dir: &Path, custom: Option<&str>, fallback: &str) -> Option<PathBuf> {
    let rel = custom.unwrap_or(fallback);
    let clean = sanitize_rel_path(rel).ok()?;
    let p = dir.join(clean);
    if p.is_file() {
        Some(p)
    } else {
        None
    }
}

pub fn list_plugins() -> Vec<PluginSummary> {
    let root = plugins_dir();
    let Ok(entries) = fs::read_dir(&root) else {
        return Vec::new();
    };
    let st = read_state_file();
    let mut out = Vec::new();

    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let manifest_path = dir.join("plugin.json");
        let Ok(raw) = fs::read_to_string(&manifest_path) else {
            continue;
        };
        let Ok(manifest) = serde_json::from_str::<PluginManifest>(&raw) else {
            continue;
        };
        if validate_plugin_id(&manifest.id).is_err() {
            continue;
        }
        let has_js = resolve_entry_file(&dir, manifest.entry.as_deref(), "index.js").is_some();
        let has_css = resolve_entry_file(&dir, manifest.style.as_deref(), "style.css").is_some();
        let wasm_path = resolve_entry_file(&dir, manifest.wasm.as_deref(), "main.wasm");
        let wasm_size = wasm_path
            .as_ref()
            .and_then(|p| fs::metadata(p).ok())
            .map(|m| m.len() as usize)
            .unwrap_or(0);

        out.push(PluginSummary {
            enabled: !st.disabled.contains(&manifest.id),
            id: manifest.id,
            name: manifest.name,
            version: manifest.version,
            author: manifest.author,
            description: manifest.description,
            has_js,
            has_css,
            has_wasm: wasm_path.is_some(),
            wasm_size,
            permissions: manifest.permissions,
            hooks: manifest.hooks,
            revision: dir_revision(&dir),
            dir: dir.to_string_lossy().into_owned(),
        });
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

pub fn load_plugin_bundle(id: &str) -> Result<PluginBundle, String> {
    validate_plugin_id(id)?;
    let dir = plugins_dir().join(id);
    if !dir.is_dir() {
        return Err(format!("插件不存在：{id}"));
    }
    let manifest_raw =
        fs::read_to_string(dir.join("plugin.json")).map_err(|e| format!("读取 plugin.json 失败：{e}"))?;
    let manifest: PluginManifest =
        serde_json::from_str(&manifest_raw).map_err(|e| format!("解析 plugin.json 失败：{e}"))?;
    let st = read_state_file();

    let js_code = resolve_entry_file(&dir, manifest.entry.as_deref(), "index.js")
        .and_then(|p| fs::read_to_string(p).ok());
    let css_code = resolve_entry_file(&dir, manifest.style.as_deref(), "style.css")
        .and_then(|p| fs::read_to_string(p).ok());

    let (wasm_base64, wasm_size) =
        if let Some(wp) = resolve_entry_file(&dir, manifest.wasm.as_deref(), "main.wasm") {
            let bytes = fs::read(&wp).map_err(|e| format!("读取 WASM 失败：{e}"))?;
            validate_wasm_bytes(&bytes)?;
            let b64 = b64_encode(&bytes);
            (Some(b64), bytes.len())
        } else {
            (None, 0)
        };

    let mut files = Vec::new();
    if let Ok(rd) = fs::read_dir(&dir) {
        for e in rd.flatten() {
            if let Some(name) = e.file_name().to_str() {
                files.push(name.to_string());
            }
        }
    }
    files.sort();

    Ok(PluginBundle {
        enabled: !st.disabled.contains(&manifest.id),
        revision: dir_revision(&dir),
        manifest,
        js_code,
        css_code,
        wasm_base64,
        wasm_size,
        files,
    })
}

pub fn save_plugin_file(id: &str, rel_path: &str, content: &str) -> Result<PluginBundle, String> {
    validate_plugin_id(id)?;
    let clean = sanitize_rel_path(rel_path)?;
    let dir = plugins_dir().join(id);
    fs::create_dir_all(&dir).map_err(|e| format!("创建插件目录失败：{e}"))?;
    let target = dir.join(&clean);
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    if clean == Path::new("plugin.json") {
        let parsed: PluginManifest =
            serde_json::from_str(content).map_err(|e| format!("plugin.json 格式错误：{e}"))?;
        validate_plugin_id(&parsed.id)?;
    }
    fs::write(&target, content).map_err(|e| format!("写入文件失败：{e}"))?;
    load_plugin_bundle(id)
}

pub fn save_plugin_wasm(id: &str, wasm_bytes: &[u8]) -> Result<PluginBundle, String> {
    validate_plugin_id(id)?;
    validate_wasm_bytes(wasm_bytes)?;
    let dir = plugins_dir().join(id);
    if !dir.is_dir() {
        return Err(format!("插件不存在：{id}"));
    }
    fs::write(dir.join("main.wasm"), wasm_bytes).map_err(|e| format!("写入 main.wasm 失败：{e}"))?;
    load_plugin_bundle(id)
}

pub fn set_plugin_enabled(id: &str, enabled: bool) -> Result<bool, String> {
    validate_plugin_id(id)?;
    let mut st = read_state_file();
    if enabled {
        st.disabled.remove(id);
    } else {
        st.disabled.insert(id.to_string());
        clear_backend_hooks(id);
    }
    write_state_file(&st)?;
    Ok(enabled)
}

pub fn delete_plugin(id: &str) -> Result<bool, String> {
    validate_plugin_id(id)?;
    clear_backend_hooks(id);
    let dir = plugins_dir().join(id);
    if dir.is_dir() {
        fs::remove_dir_all(&dir).map_err(|e| format!("删除插件目录失败：{e}"))?;
    }
    let mut st = read_state_file();
    st.disabled.remove(id);
    let _ = write_state_file(&st);
    Ok(true)
}

/// 导入 `.qplugin` / `.zip` 插件压缩包（支持根目录或单层子目录内含 `plugin.json`）。
pub fn import_plugin_zip(bytes: &[u8]) -> Result<PluginBundle, String> {
    let reader = Cursor::new(bytes);
    let mut archive = zip::ZipArchive::new(reader).map_err(|e| format!("无法解压插件包：{e}"))?;

    // 查找 plugin.json 并判断是否有公共前缀目录
    let mut manifest_idx: Option<usize> = None;
    let mut prefix = String::new();
    for i in 0..archive.len() {
        let f = archive.by_index(i).map_err(|e| e.to_string())?;
        let name = f.name().replace('\\', "/");
        if name == "plugin.json" {
            manifest_idx = Some(i);
            prefix.clear();
            break;
        }
        if name.ends_with("/plugin.json") && name.matches('/').count() == 1 {
            manifest_idx = Some(i);
            prefix = name.trim_end_matches("plugin.json").to_string();
        }
    }
    let idx = manifest_idx.ok_or_else(|| "插件包缺少 plugin.json 清单".to_string())?;
    let manifest_text = {
        let mut f = archive.by_index(idx).map_err(|e| e.to_string())?;
        let mut s = String::new();
        f.read_to_string(&mut s).map_err(|e| format!("读取 plugin.json 失败：{e}"))?;
        s
    };
    let manifest: PluginManifest =
        serde_json::from_str(&manifest_text).map_err(|e| format!("解析 plugin.json 失败：{e}"))?;
    validate_plugin_id(&manifest.id)?;
    check_min_quartz_version(manifest.min_quartz_version.as_deref())?;

    let target_dir = plugins_dir().join(&manifest.id);
    fs::create_dir_all(&target_dir).map_err(|e| format!("创建插件目录失败：{e}"))?;

    for i in 0..archive.len() {
        let mut f = archive.by_index(i).map_err(|e| e.to_string())?;
        if f.is_dir() {
            continue;
        }
        let raw_name = f.name().replace('\\', "/");
        let stripped = if !prefix.is_empty() {
            match raw_name.strip_prefix(&prefix) {
                Some(rest) => rest,
                None => continue,
            }
        } else {
            raw_name.as_str()
        };
        if stripped.is_empty() || stripped.starts_with("__MACOSX/") {
            continue;
        }
        let clean = sanitize_rel_path(stripped)?;
        let out_path = target_dir.join(&clean);
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut buf = Vec::new();
        f.read_to_end(&mut buf).map_err(|e| e.to_string())?;
        if clean.extension().and_then(|e| e.to_str()) == Some("wasm") {
            validate_wasm_bytes(&buf)?;
        }
        fs::write(&out_path, &buf).map_err(|e| format!("写入文件失败：{e}"))?;
    }

    let mut st = read_state_file();
    st.disabled.remove(&manifest.id);
    let _ = write_state_file(&st);

    load_plugin_bundle(&manifest.id)
}

/// 创建空白插件脚手架。
pub fn create_blank_plugin(id: &str, name: &str) -> Result<PluginBundle, String> {
    validate_plugin_id(id)?;
    let dir = plugins_dir().join(id);
    if dir.exists() {
        return Err(format!("插件 {id} 已存在"));
    }
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let manifest = PluginManifest {
        id: id.to_string(),
        name: if name.trim().is_empty() {
            id.to_string()
        } else {
            name.trim().to_string()
        },
        version: "0.1.0".to_string(),
        author: "User".to_string(),
        description: "自定义热重载与 Hook 插件".to_string(),
        entry: Some("index.js".to_string()),
        style: Some("style.css".to_string()),
        wasm: None,
        min_quartz_version: Some("0.2.100".into()),
        permissions: vec![
            "hooks".into(),
            "ipc".into(),
            "ui".into(),
            "backend".into(),
            "i18n".into(),
            "storage".into(),
        ],
        hooks: vec!["ipc:before".into(), "ui:home_widgets".into()],
        environments: Vec::new(),
        renderers: Vec::new(),
    };
    fs::write(
        dir.join("plugin.json"),
        serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let js = r#"// Quartz 热重载插件模板
export async function activate(ctx) {
  ctx.log("插件已激活:", ctx.id);

  // 示例：监听所有 IPC 请求
  ctx.hooks.register("ipc:before", (payload) => {
    // 可修改 payload.args 或调用 payload.cancel(mockResult) 拦截请求
    return payload;
  }, { priority: 10 });

  // 示例：在主页注入自定义卡片
  ctx.ui.addHomeWidget({
    id: "hello-card",
    title: ctx.manifest.name,
    badge: "Plugin",
    html: `<p style="margin:0;opacity:.85;font-size:13px">插件已通过热重载加载，修改 index.js 后点「保存并热重载」立即生效。</p>`,
  });
}

export function deactivate() {
  // ctx.hooks / ctx.ui / style.css 会自动清理，此处可释放额外资源
}
"#;
    fs::write(dir.join("index.js"), js).map_err(|e| e.to_string())?;
    fs::write(dir.join("style.css"), "/* 在此编写热重载 CSS，保存后即时生效 */\n")
        .map_err(|e| e.to_string())?;
    load_plugin_bundle(id)
}

/// 一键生成官方示例插件（含前端热重载 JS + CSS + 真实 WASM 模块 + 全链路 Hook 演示）。
pub fn create_sample_plugin() -> Result<PluginBundle, String> {
    let id = "quartz-demo-powerpack";
    let dir = plugins_dir().join(id);
    fs::create_dir_all(&dir).map_err(|e| format!("创建示例插件目录失败：{e}"))?;

    let manifest = PluginManifest {
        id: id.to_string(),
        name: "Quartz PowerPack (WASM + Hook 示例)".to_string(),
        version: "1.0.0".to_string(),
        author: "Quartz Team".to_string(),
        description: "演示前端热重载 UI 注入、真实 WebAssembly 计算、IPC/启动 Hook 拦截与原生后端 JVM/崩溃规则补丁。".to_string(),
        entry: Some("index.js".to_string()),
        style: Some("style.css".to_string()),
        wasm: Some("main.wasm".to_string()),
        min_quartz_version: Some("0.2.100".into()),
        permissions: vec![
            "full".into(),
            "hooks".into(),
            "ipc".into(),
            "ui".into(),
            "wasm".into(),
            "backend".into(),
            "i18n".into(),
            "storage".into(),
        ],
        hooks: vec![
            "ipc:before".into(),
            "launch:before".into(),
            "ui:home_widgets".into(),
            "ui:page_render".into(),
            "crash:after_analyze".into(),
        ],
        environments: vec![PluginEnvRequirement { kind: "jre".into(), min_version: Some("17".into()), optional: true }],
        renderers: Vec::new(),
    };

    fs::write(
        dir.join("plugin.json"),
        serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    fs::write(dir.join("main.wasm"), SAMPLE_PLUGIN_WASM).map_err(|e| e.to_string())?;

    let sample_js = r##"// Quartz PowerPack：前端热重载 + WASM + 全权限 Hook 示例插件
export async function activate(ctx) {
  const apiVer = ctx.wasm?.exports?.plugin_api_version?.() ?? 0;
  const wasmSum = ctx.wasm?.exports?.add?.(19, 23) ?? 0;
  const recRam = ctx.wasm?.exports?.calc_recommended_ram_mb?.(2048) ?? 2560;

  ctx.log(`WASM 已就绪：API v${apiVer}, add(19,23)=${wasmSum}, recRam=${recRam}MB`);

  // 1. 注册全局 IPC Hook（拥有启动器所有 Tauri 命令的读写与拦截权限）
  ctx.hooks.register("ipc:before", (req) => {
    if (req.cmd === "launch_game") {
      ctx.log("Hook 捕获到 Java 启动请求：", JSON.stringify(req.args));
    }
    return req;
  }, { priority: 100 });

  // 2. 注册崩溃报告后处理 Hook（追加插件自定义建议）
  ctx.hooks.register("crash:after_analyze", (report) => {
    if (report && Array.isArray(report.findings)) {
      ctx.log("Hook 检查崩溃报告：", report.headline);
    }
    return report;
  }, { priority: 50 });

  // 3. 同步原生后端 Hook 补丁（注入环境变量 + 自定义崩溃规则）
  await ctx.backend.setHooks({
    extraJvmArgs: [],
    removeJvmArgs: [],
    extraEnv: { QUARTZ_POWERPACK_ACTIVE: "1" },
    urlRewrites: [],
    sunriseOptions: {},
    customCrashRules: [
      {
        id: "powerpack-demo-rule",
        title: "PowerPack 插件自定义规则命中",
        pattern: "QUARTZ_PLUGIN_TEST_CRASH",
        suggestion: "这是由插件注入到 Rust 原生崩溃引擎的自定义规则示例。",
        severity: "warn",
      },
    ],
  });

  // 4. 在主页注入实时热重载卡片（显示 WASM 计算结果）
  ctx.ui.addHomeWidget({
    id: "powerpack-card",
    title: "PowerPack · WASM + Hook 运行中",
    badge: `WASM v${apiVer}`,
    html: `
      <div class="pp-card-body">
        <div>WASM <code>add(19, 23)</code> = <b>${wasmSum}</b> · 推荐内存 = <b>${recRam} MB</b></div>
        <div class="pp-sub">已挂载 IPC / 崩溃 / 后端原生 Hook · 修改代码点「保存并热重载」即刻生效</div>
      </div>
    `,
  });

  // 5. 注册独立自定义插件页面（可在导航或插件中心打开）
  ctx.ui.registerPage({
    id: "powerpack-lab",
    title: "PowerPack 实验室",
    icon: "spark",
    mount(container) {
      let count = 0;
      const render = () => {
        const res = ctx.wasm?.exports?.add?.(count, 100) ?? count + 100;
        container.innerHTML = `
          <div class="pp-lab">
            <h3>WASM + Hook 实时实验室</h3>
            <p>当前计数：<b>${count}</b> → WASM <code>add(${count}, 100)</code> = <b>${res}</b></p>
            <button id="pp-inc" class="btn btn-sm btn-primary">+1 调用 WASM</button>
            <button id="pp-toast" class="btn btn-sm btn-ghost">触发插件 Toast</button>
          </div>
        `;
        container.querySelector("#pp-inc")?.addEventListener("click", () => {
          count += 1;
          render();
        });
        container.querySelector("#pp-toast")?.addEventListener("click", () => {
          ctx.toast(`PowerPack WASM 计算结果：${res}`, "ok");
        });
      };
      render();
    },
  });
}

export function deactivate() {
  // 自动回收全部 Hook、页面、卡片与 CSS
}
"##;

    let sample_css = r#"/* PowerPack 热重载样式 */
.pp-card-body { display: flex; flex-direction: column; gap: 4px; font-size: 13px; }
.pp-sub { font-size: 12px; opacity: 0.72; }
.pp-lab { display: flex; flex-direction: column; gap: 10px; padding: 14px; border-radius: 12px; background: rgba(99, 102, 241, 0.08); border: 1px solid rgba(99, 102, 241, 0.25); }
"#;

    fs::write(dir.join("index.js"), sample_js).map_err(|e| e.to_string())?;
    fs::write(dir.join("style.css"), sample_css).map_err(|e| e.to_string())?;

    let mut st = read_state_file();
    st.disabled.remove(id);
    let _ = write_state_file(&st);

    load_plugin_bundle(id)
}

pub fn get_plugin_storage(id: &str) -> Result<serde_json::Value, String> {
    validate_plugin_id(id)?;
    let p = plugins_dir().join(id).join("storage.json");
    if !p.exists() {
        return Ok(serde_json::json!({}));
    }
    let raw = fs::read_to_string(&p).map_err(|e| e.to_string())?;
    serde_json::from_str(&raw).map_err(|e| e.to_string())
}

pub fn set_plugin_storage(id: &str, data: serde_json::Value) -> Result<(), String> {
    validate_plugin_id(id)?;
    let dir = plugins_dir().join(id);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let raw = serde_json::to_string_pretty(&data).map_err(|e| e.to_string())?;
    fs::write(dir.join("storage.json"), raw).map_err(|e| e.to_string())
}

pub fn sync_backend_hooks(patch: BackendHookPatch) -> Result<MergedBackendHooks, String> {
    validate_plugin_id(&patch.plugin_id)?;
    if let Ok(mut guard) = backend_hooks_store().lock() {
        guard.insert(patch.plugin_id.clone(), patch);
    }
    Ok(merged_backend_hooks())
}

pub fn clear_backend_hooks(plugin_id: &str) {
    if let Ok(mut guard) = backend_hooks_store().lock() {
        guard.remove(plugin_id);
    }
}

pub fn merged_backend_hooks() -> MergedBackendHooks {
    let mut merged = MergedBackendHooks::default();
    let Ok(guard) = backend_hooks_store().lock() else {
        return merged;
    };
    for patch in guard.values() {
        merged.extra_jvm_args.extend(patch.extra_jvm_args.iter().cloned());
        merged.remove_jvm_args.extend(patch.remove_jvm_args.iter().cloned());
        for (k, v) in &patch.extra_env {
            merged.extra_env.insert(k.clone(), v.clone());
        }
        merged.url_rewrites.extend(patch.url_rewrites.iter().cloned());
        for (k, v) in &patch.sunrise_options {
            merged.sunrise_options.insert(k.clone(), v.clone());
        }
        merged
            .custom_crash_rules
            .extend(patch.custom_crash_rules.iter().cloned());
    }
    let env_cfg = load_env_config();
    for (k, v) in env_cfg.global_env {
        merged.extra_env.entry(k).or_insert(v);
    }
    if !env_cfg.active_renderer.is_empty() {
        if let Some(cr) = env_cfg
            .custom_renderers
            .iter()
            .find(|r| r.id == env_cfg.active_renderer)
        {
            for (k, v) in &cr.env_vars {
                merged.extra_env.insert(k.clone(), v.clone());
            }
        }
    }
    merged
}

/// 应用插件注册的 URL 重写规则（下载镜像/自定义代理）。
pub fn rewrite_url(url: &str) -> String {
    let hooks = merged_backend_hooks();
    let mut cur = url.to_string();
    for rule in hooks.url_rewrites {
        if !rule.from.is_empty() && cur.contains(&rule.from) {
            cur = cur.replace(&rule.from, &rule.to);
        }
    }
    cur
}


/* ============ 插件运行环境（JRE / Node / Go / Python / Rust / Deno / Bun）与渲染器配置 ============ */

fn env_config_path() -> PathBuf {
    plugins_dir().join("env_config.json")
}

pub fn plugin_runtimes_dir() -> PathBuf {
    plugins_dir().join("runtimes")
}

pub fn load_env_config() -> PluginEnvConfig {
    fs::read_to_string(env_config_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_env_config(cfg: &PluginEnvConfig) -> Result<PluginEnvConfig, String> {
    let dir = plugins_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("创建插件目录失败：{e}"))?;
    let json = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    fs::write(env_config_path(), json).map_err(|e| format!("保存环境配置失败：{e}"))?;
    Ok(cfg.clone())
}

pub fn register_custom_renderer(renderer: CustomPluginRenderer) -> Result<PluginEnvConfig, String> {
    validate_plugin_id(&renderer.id)?;
    let mut cfg = load_env_config();
    cfg.custom_renderers.retain(|r| r.id != renderer.id);
    cfg.custom_renderers.push(renderer);
    save_env_config(&cfg)
}

pub fn remove_custom_renderer(id: &str) -> Result<PluginEnvConfig, String> {
    let mut cfg = load_env_config();
    cfg.custom_renderers.retain(|r| r.id != id);
    if cfg.active_renderer == id {
        cfg.active_renderer.clear();
    }
    save_env_config(&cfg)
}

fn probe_command_version(bin: &str, args: &[&str]) -> Option<String> {
    #[cfg(target_os = "ios")]
    {
        let _ = (bin, args);
        return None;
    }
    #[cfg(not(target_os = "ios"))]
    {
        let out = std::process::Command::new(bin).args(args).output().ok()?;
        if !out.status.success() && out.stdout.is_empty() && out.stderr.is_empty() {
            return None;
        }
        let combined = if !out.stdout.is_empty() {
            String::from_utf8_lossy(&out.stdout).into_owned()
        } else {
            String::from_utf8_lossy(&out.stderr).into_owned()
        };
        let first = combined
            .lines()
            .find(|l| !l.trim().is_empty())
            .map(|l| l.trim().to_string())?;
        Some(first)
    }
}

fn find_plugin_installed_bin(kind: &str, exe_names: &[&str]) -> Option<PathBuf> {
    let base = plugin_runtimes_dir().join(kind);
    if !base.is_dir() {
        return None;
    }
    for exe in exe_names {
        let direct = base.join(exe);
        if direct.is_file() {
            return Some(direct);
        }
        let in_bin = base.join("bin").join(exe);
        if in_bin.is_file() {
            return Some(in_bin);
        }
    }
    // 检查一层子目录（如解压后的 node-v22-.../bin/node）
    if let Ok(rd) = fs::read_dir(&base) {
        for e in rd.flatten() {
            let sub = e.path();
            if sub.is_dir() {
                for exe in exe_names {
                    let p1 = sub.join(exe);
                    if p1.is_file() {
                        return Some(p1);
                    }
                    let p2 = sub.join("bin").join(exe);
                    if p2.is_file() {
                        return Some(p2);
                    }
                }
            }
        }
    }
    None
}

fn probe_bundled_jre() -> Option<(String, String)> {
    let rt_dir = paths::runtime_dir();
    let rd = fs::read_dir(&rt_dir).ok()?;
    for entry in rd.flatten() {
        let p = entry.path();
        if !p.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("jre") || name.contains("java") || name.contains("jdk") {
            let bin = p.join("bin").join("java");
            if bin.is_file() || p.join("lib").is_dir() {
                return Some((p.to_string_lossy().into_owned(), format!("Quartz 内置 ({name})")));
            }
        }
    }
    None
}

pub fn detect_environments() -> EnvironmentSnapshot {
    let cfg = load_env_config();
    let specs: &[(&str, &str, &[&str], &[&str])] = &[
        ("jre", "Java / JRE", &["java", "java.exe"], &["-version"]),
        ("node", "Node.js", &["node", "node.exe"], &["-v"]),
        ("go", "Go", &["go", "go.exe"], &["version"]),
        ("python", "Python", &["python3", "python", "python.exe"], &["--version"]),
        ("rust", "Rust / Cargo", &["cargo", "cargo.exe"], &["--version"]),
        ("deno", "Deno", &["deno", "deno.exe"], &["--version"]),
        ("bun", "Bun", &["bun", "bun.exe"], &["--version"]),
    ];

    let mut runtimes = Vec::with_capacity(specs.len());
    for &(kind, label, exes, ver_args) in specs {
        let ov = cfg.runtimes.get(kind);
        let configured_bin = ov.map(|o| o.custom_bin.clone()).unwrap_or_default();
        let configured_home = ov.map(|o| o.home_dir.clone()).unwrap_or_default();
        let download_url = ov.map(|o| o.download_url.clone()).unwrap_or_default();

        let mut available = false;
        let mut source = "missing".to_string();
        let mut path = String::new();
        let mut version = String::new();

        if !configured_bin.trim().is_empty() {
            let p = Path::new(configured_bin.trim());
            if p.exists() {
                available = true;
                source = "custom".to_string();
                path = configured_bin.trim().to_string();
                version = probe_command_version(&path, ver_args)
                    .unwrap_or_else(|| "自定义路径已配置".to_string());
            }
        }

        if !available && kind == "jre" {
            if let Some((bpath, bver)) = probe_bundled_jre() {
                available = true;
                source = "bundled".to_string();
                path = bpath;
                version = bver;
            }
        }

        if !available {
            if let Some(p) = find_plugin_installed_bin(kind, exes) {
                available = true;
                source = "plugin-installed".to_string();
                path = p.to_string_lossy().into_owned();
                version = probe_command_version(&path, ver_args)
                    .unwrap_or_else(|| "插件便携包已安装".to_string());
            }
        }

        if !available {
            for &exe in exes {
                if let Some(ver) = probe_command_version(exe, ver_args) {
                    available = true;
                    source = "system".to_string();
                    path = exe.to_string();
                    version = ver;
                    break;
                }
            }
        }

        runtimes.push(DetectedRuntimeInfo {
            kind: kind.to_string(),
            label: label.to_string(),
            available,
            source,
            path,
            version,
            configured_bin,
            configured_home,
            download_url,
        });
    }

    let active_renderer = if !cfg.active_renderer.is_empty() {
        cfg.active_renderer.clone()
    } else {
        crate::renderers::active()
    };

    let mut renderers = Vec::new();
    for spec in crate::renderers::catalog_for_current_platform() {
        let installed = crate::renderers::is_installed(spec.id);
        renderers.push(DetectedRendererInfo {
            id: spec.id.to_string(),
            name: spec.name.to_string(),
            platform: format!("{:?}", crate::platform::host_os()).to_ascii_lowercase(),
            installed,
            active: active_renderer == spec.id,
            custom: false,
            download_url: String::new(),
            description: spec.note.to_string(),
        });
    }
    for cr in &cfg.custom_renderers {
        renderers.push(DetectedRendererInfo {
            id: cr.id.clone(),
            name: cr.name.clone(),
            platform: cr.platform.clone(),
            installed: true,
            active: active_renderer == cr.id,
            custom: true,
            download_url: cr.download_url.clone(),
            description: cr.description.clone(),
        });
    }

    EnvironmentSnapshot {
        platform: format!("{:?}", crate::platform::host_os()).to_ascii_lowercase(),
        arch: crate::platform::host_arch().to_string(),
        runtimes,
        renderers,
        config: cfg,
    }
}

/// 将便携环境压缩包（.zip）解压安装到 `<quartz_root>/plugins/runtimes/<kind>/`。
pub fn install_runtime_zip(kind: &str, zip_bytes: &[u8]) -> Result<DetectedRuntimeInfo, String> {
    validate_plugin_id(kind)?;
    let target_dir = plugin_runtimes_dir().join(kind);
    if target_dir.exists() {
        let _ = fs::remove_dir_all(&target_dir);
    }
    fs::create_dir_all(&target_dir).map_err(|e| format!("创建运行环境目录失败：{e}"))?;

    let reader = Cursor::new(zip_bytes);
    let mut archive = zip::ZipArchive::new(reader).map_err(|e| format!("解压运行环境包失败：{e}"))?;
    for i in 0..archive.len() {
        let mut f = archive.by_index(i).map_err(|e| e.to_string())?;
        if f.is_dir() {
            continue;
        }
        let raw_name = f.name().replace('\\', "/");
        if raw_name.starts_with("__MACOSX/") {
            continue;
        }
        let clean = sanitize_rel_path(&raw_name)?;
        let out_path = target_dir.join(&clean);
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut buf = Vec::new();
        f.read_to_end(&mut buf).map_err(|e| e.to_string())?;
        fs::write(&out_path, &buf).map_err(|e| format!("写入文件失败：{e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let s = clean.to_string_lossy();
            if s.contains("/bin/") || s.starts_with("bin/") {
                let _ = fs::set_permissions(&out_path, fs::Permissions::from_mode(0o755));
            }
        }
    }

    let snap = detect_environments();
    snap.runtimes
        .into_iter()
        .find(|r| r.kind == kind)
        .ok_or_else(|| format!("已解压至 {}，但未识别环境类型 {kind}", target_dir.display()))
}


/// 仓库在线插件清单地址（经 mirror 自动走国内 GitHub 镜像 + 直连回退）。
pub const ONLINE_PLUGIN_REPO_URL: &str =
    "https://raw.githubusercontent.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/main/plugins/registry.json";

fn default_plugin_source() -> String {
    "builtin".to_string()
}

/// 官方插件仓库条目描述（兼容仓库在线清单与内置离线兜底）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuiltinPluginCatalogItem {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub category: String,
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub has_wasm: bool,
    #[serde(default)]
    pub min_quartz_version: Option<String>,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub hooks: Vec<String>,
    #[serde(default)]
    pub download_url: Option<String>,
    #[serde(default = "default_plugin_source")]
    pub source: String,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum OnlinePluginRegistryPayload {
    Wrapped { plugins: Vec<BuiltinPluginCatalogItem> },
    List(Vec<BuiltinPluginCatalogItem>),
}

/// 解析仓库在线插件索引 JSON 并与内置列表合并（在线条目优先，离线自动兜底）。
pub fn merge_online_plugin_registry(raw_json: &str) -> Result<Vec<BuiltinPluginCatalogItem>, String> {
    let parsed: OnlinePluginRegistryPayload =
        serde_json::from_str(raw_json).map_err(|e| format!("解析在线插件清单失败：{e}"))?;
    let mut online_items = match parsed {
        OnlinePluginRegistryPayload::Wrapped { plugins } => plugins,
        OnlinePluginRegistryPayload::List(plugins) => plugins,
    };
    let mut seen = std::collections::HashSet::new();
    let mut merged = Vec::new();
    for mut item in online_items.drain(..) {
        if item.id.trim().is_empty() {
            continue;
        }
        item.source = "online".to_string();
        if seen.insert(item.id.clone()) {
            merged.push(item);
        }
    }
    for item in list_builtin_plugin_catalog() {
        if seen.insert(item.id.clone()) {
            merged.push(item);
        }
    }
    Ok(merged)
}

/// 在线拉取 GitHub 仓库 `plugins/registry.json`（失败或离线时无感回退到本地内置清单）。
pub async fn fetch_online_plugin_catalog(client: &reqwest::Client) -> Vec<BuiltinPluginCatalogItem> {
    match crate::mirror::get_text(client, ONLINE_PLUGIN_REPO_URL).await {
        Ok(text) => match merge_online_plugin_registry(&text) {
            Ok(items) if !items.is_empty() => items,
            _ => list_builtin_plugin_catalog(),
        },
        Err(_) => list_builtin_plugin_catalog(),
    }
}

/// 安装仓库插件：若条目提供在线 `.zip`/`.qplugin` 下载地址则在线下载安装，否则安装对应官方内置包。
pub async fn install_repo_plugin_online(
    client: &reqwest::Client,
    id: &str,
    download_url: Option<&str>,
) -> Result<PluginBundle, String> {
    if let Some(url) = download_url.map(str::trim).filter(|u| !u.is_empty()) {
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return Err("插件下载地址仅支持 http/https".into());
        }
        let bytes = crate::mirror::get_bytes(client, url)
            .await
            .map_err(|e| format!("在线下载插件失败：{e}"))?;
        return import_plugin_zip(&bytes);
    }
    install_builtin_plugin(id)
}

/// 返回内置官方插件仓库列表（8 款实用插件，支持一键安装与热重载）。
pub fn list_builtin_plugin_catalog() -> Vec<BuiltinPluginCatalogItem> {
    vec![
        BuiltinPluginCatalogItem {
            id: "quartz-junk-cleaner".into(),
            name: "启动器专业清理助手".into(),
            version: "1.0.0".into(),
            author: "Quartz Team".into(),
            category: "维护".into(),
            description: "专业分类扫描与一键清理：安全清理过期日志、崩溃转储、下载残留、Sunrise 装配临时目录与渲染缓存，严格保护存档、模组与活跃日志。".into(),
            tags: vec!["垃圾清理".into(), "空间释放".into(), "安全扫描".into()],
            has_wasm: false,
            min_quartz_version: Some("0.2.100".into()),
            permissions: vec!["ui".into(), "storage".into()],
            hooks: vec!["ui:home_widgets".into(), "ui:page".into()],
            download_url: None,
            source: "builtin".into(),
        },
        BuiltinPluginCatalogItem {
            id: "quartz-sunrise-optimizer".into(),
            name: "Sunrise 移动端防卡顿助手".into(),
            version: "1.0.0".into(),
            author: "Quartz Team".into(),
            category: "Sunrise".into(),
            description: "针对安卓 / iOS 设备一键下发 Sunrise 低视距、低模拟距离与省电渲染选项，缓解创建世界卡顿与内存峰值。".into(),
            tags: vec!["Sunrise".into(), "防卡顿".into(), "Hook".into()],
            has_wasm: false,
            min_quartz_version: Some("0.2.100".into()),
            permissions: vec!["ui".into(), "storage".into()],
            hooks: vec!["backend:sunrise_options".into(), "backend:crash_rules".into(), "ui:page".into()],
            download_url: None,
            source: "builtin".into(),
        },
        BuiltinPluginCatalogItem {
            id: "quartz-mirror-booster".into(),
            name: "国内镜像与下载加速引擎".into(),
            version: "1.0.0".into(),
            author: "Quartz Team".into(),
            category: "网络".into(),
            description: "通过后端 URL 重写 Hook 将 Mojang、Fabric 与 Maven 官方地址自动切换至 BMCLAPI 高速镜像，支持一键启停。".into(),
            tags: vec!["BMCLAPI".into(), "URL Hook".into(), "下载加速".into()],
            has_wasm: false,
            min_quartz_version: Some("0.2.100".into()),
            permissions: vec!["ui".into(), "storage".into()],
            hooks: vec!["backend:url_rewrite".into(), "ui:home_widgets".into(), "ui:page".into()],
            download_url: None,
            source: "builtin".into(),
        },
        BuiltinPluginCatalogItem {
            id: "quartz-crash-doctor".into(),
            name: "扩展崩溃诊断规则包".into(),
            version: "1.0.0".into(),
            author: "Quartz Team".into(),
            category: "诊断".into(),
            description: "内置 8 条高频崩溃规则（Sodium/Iris 冲突、Mixin 注入失败、Java 主版本错配、Vulkan/EGL 丢失、Sunrise 世界生成 OOM 等）。".into(),
            tags: vec!["崩溃分析".into(), "正则规则".into(), "Hook".into()],
            has_wasm: false,
            min_quartz_version: Some("0.2.100".into()),
            permissions: vec!["ui".into(), "storage".into()],
            hooks: vec!["crash:after_analyze".into(), "backend:crash_rules".into()],
            download_url: None,
            source: "builtin".into(),
        },
        BuiltinPluginCatalogItem {
            id: "quartz-theme-studio".into(),
            name: "极简描边主题工坊".into(),
            version: "1.0.0".into(),
            author: "Quartz Team".into(),
            category: "外观".into(),
            description: "零刷新 CSS 热重载配色器：内置黑曜冰蓝、暗夜翡翠、极光紫晶、琥珀流金、纯白极简 5 套描边主题与顶栏一键切换。".into(),
            tags: vec!["CSS 热重载".into(), "主题".into(), "UI".into()],
            has_wasm: false,
            min_quartz_version: Some("0.2.100".into()),
            permissions: vec!["ui".into(), "storage".into()],
            hooks: vec!["ui:topbar".into(), "ui:page".into()],
            download_url: None,
            source: "builtin".into(),
        },
        BuiltinPluginCatalogItem {
            id: "quartz-launch-guard".into(),
            name: "启动统计与 IPC 审计器".into(),
            version: "1.0.0".into(),
            author: "Quartz Team".into(),
            category: "工具".into(),
            description: "实时拦截并统计启动器 IPC 调用与启动次数、最近版本与耗时，在主页展示轻量数据面板并写入独立存储。".into(),
            tags: vec!["IPC Hook".into(), "统计".into(), "持久化".into()],
            has_wasm: false,
            min_quartz_version: Some("0.2.100".into()),
            permissions: vec!["ui".into(), "storage".into()],
            hooks: vec!["ipc:before".into(), "ui:home_widgets".into()],
            download_url: None,
            source: "builtin".into(),
        },
        BuiltinPluginCatalogItem {
            id: "quartz-demo-powerpack".into(),
            name: "Quartz PowerPack (WASM + Hook 示例)".into(),
            version: "1.0.0".into(),
            author: "Quartz Team".into(),
            category: "开发".into(),
            description: "官方全链路开发脚手架：演示前端热重载 UI 注入、真实 WebAssembly 计算、IPC Hook 拦截与原生后端补丁。".into(),
            tags: vec!["WASM".into(), "开发模板".into(), "全权限".into()],
            has_wasm: true,
            min_quartz_version: Some("0.2.100".into()),
            permissions: vec!["ui".into(), "storage".into()],
            hooks: vec!["ipc:before".into(), "crash:after_analyze".into(), "ui:home_widgets".into()],
            download_url: None,
            source: "builtin".into(),
        },
        BuiltinPluginCatalogItem {
            id: "quartz-mcmod-zh".into(),
            name: "MCMOD 模组中文译名映射".into(),
            version: "1.0.0".into(),
            author: "Quartz Team".into(),
            category: "效率".into(),
            description: "内置 40+ 热门模组（钠/锂/机械动力/农夫乐事/应用能源/通用机械等）中英文对照词库，自动为模组列表与搜索提供中文译名辅助。".into(),
            tags: vec!["MCMOD".into(), "中文译名".into(), "官方精选".into()],
            has_wasm: false,
            min_quartz_version: Some("0.2.100".into()),
            permissions: vec!["ui".into(), "storage".into()],
            hooks: vec!["ui:home_widgets".into(), "modrinth:search".into()],
            download_url: None,
            source: "builtin".into(),
        },
        BuiltinPluginCatalogItem {
            id: "quartz-screenshot-hub".into(),
            name: "截图一键导出与画廊".into(),
            version: "1.0.0".into(),
            author: "Quartz Team".into(),
            category: "效率".into(),
            description: "在首页挂载快捷截图入口，支持按实例快速预览、导出与整理游戏内 F2 截图。".into(),
            tags: vec!["截图".into(), "官方精选".into()],
            has_wasm: false,
            min_quartz_version: Some("0.2.100".into()),
            permissions: vec!["ui".into(), "storage".into()],
            hooks: vec!["ui:home_widgets".into()],
            download_url: None,
            source: "builtin".into(),
        },
        BuiltinPluginCatalogItem {
            id: "quartz-skin-site-presets".into(),
            name: "外置皮肤站快捷切换".into(),
            version: "1.0.0".into(),
            author: "Quartz Team".into(),
            category: "皮肤".into(),
            description: "一键切换 LittleSkin、Blessing Skin、MUA 皮肤站与 Ely.by 外置认证地址预设。".into(),
            tags: vec!["皮肤站".into(), "外置登录".into(), "官方精选".into()],
            has_wasm: false,
            min_quartz_version: Some("0.2.100".into()),
            permissions: vec!["ui".into(), "network".into()],
            hooks: vec!["ui:home_widgets".into()],
            download_url: None,
            source: "builtin".into(),
        },
    ]
}

fn write_builtin_plugin(
    manifest: PluginManifest,
    js_code: &str,
    css_code: &str,
    wasm_bytes: Option<&[u8]>,
) -> Result<PluginBundle, String> {
    validate_plugin_id(&manifest.id)?;
    let dir = plugins_dir().join(&manifest.id);
    fs::create_dir_all(&dir).map_err(|e| format!("创建插件目录失败：{e}"))?;
    fs::write(
        dir.join("plugin.json"),
        serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    fs::write(dir.join("index.js"), js_code).map_err(|e| e.to_string())?;
    fs::write(dir.join("style.css"), css_code).map_err(|e| e.to_string())?;
    if let Some(wasm) = wasm_bytes {
        validate_wasm_bytes(wasm)?;
        fs::write(dir.join("main.wasm"), wasm).map_err(|e| e.to_string())?;
    }
    let mut st = read_state_file();
    st.disabled.remove(&manifest.id);
    let _ = write_state_file(&st);
    load_plugin_bundle(&manifest.id)
}

/// 按仓库 ID 一键安装内置插件。
pub fn install_builtin_plugin(id: &str) -> Result<PluginBundle, String> {
    match id {
        "quartz-demo-powerpack" => create_sample_plugin(),
        "quartz-mcmod-zh" => write_builtin_plugin(
            PluginManifest {
                id: "quartz-mcmod-zh".into(),
                name: "MCMOD 模组中文译名映射".into(),
                version: "1.0.0".into(),
                author: "Quartz Team".into(),
                description: "内置热门 Minecraft 模组中英文译名映射表，辅助中文玩家快速检索与辨识模组。".into(),
                entry: Some("index.js".into()),
                style: Some("style.css".into()),
                wasm: None,
                min_quartz_version: Some("0.2.100".into()),
                permissions: vec!["ui".into(), "storage".into()],
                hooks: vec!["ui:home_widgets".into(), "modrinth:search".into()],
                environments: vec![],
                renderers: vec![],
            },
            r#"const MCMOD_ZH = {
  "sodium": "钠 (Sodium)",
  "lithium": "锂 (Lithium)",
  "iris": "鸢尾花光影 (Iris Shaders)",
  "create": "机械动力 (Create)",
  "jei": "物品管理器 (JEI)",
  "emi": "EMI 物品管理器",
  "rei": "大致足够物品 (REI)",
  "cobblemon": "方块的宝可梦 (Cobblemon)",
  "xaeros-minimap": "Xaero 的小地图",
  "xaeros-world-map": "Xaero 的世界地图",
  "journeymap": "旅行地图 (JourneyMap)",
  "farmers-delight": "农夫乐事 (Farmer's Delight)",
  "ae2": "应用能源 2 (AE2)",
  "mekanism": "通用机械 (Mekanism)",
  "twilightforest": "暮色森林 (Twilight Forest)",
  "waystones": "指路石 (Waystones)",
  "appleskin": "苹果皮 (AppleSkin)",
  "modmenu": "模组菜单 (Mod Menu)",
  "fabric-api": "Fabric 核心库",
  "cloth-config": "Cloth 配置库",
  "architectury-api": "Architectury 核心库",
  "ferrite-core": "铁氧体核心 (内存优化)",
  "modernfix": "现代修复 (ModernFix)",
  "entityculling": "实体剔除 (Entity Culling)",
  "immediatelyfast": "极速渲染 (ImmediatelyFast)",
  "terralith": "泰拉世界地形 (Terralith)",
  "biomes-o-plenty": "超多生物群系",
  "alexs-mobs": "Alex 的生物",
  "ice-and-fire-dragons": "冰与火之歌",
  "botania": "植物魔法 (Botania)",
  "sophisticated-backpacks": "精妙背包",
  "storage-drawers": "储物抽屉",
  "simple-voice-chat": "简易语音聊天",
  "distant-horizons": "遥远的地平线 (LOD)",
  "oculus": "Oculus 光影",
  "embeddium": "嵌入钠 (Embeddium)",
  "jade": "玉 · 方块信息 (Jade)",
  "wthit": "这是什么？(WTHIT)",
  "sodium-extra": "钠扩展 (Sodium Extra)",
  "reeses-sodium-options": "钠选项界面优化"
};
export function activate(ctx) {
  window.__QUARTZ_MCMOD_ZH__ = MCMOD_ZH;
  ctx.ui.registerHomeWidget({
    id: "mcmod-zh-card",
    title: "MCMOD 中文译名词库",
    badge: Object.keys(MCMOD_ZH).length + " 词条",
    html: "已启用热门模组中英文对照映射（钠 / 机械动力 / 农夫乐事 / 通用机械等），点击浏览对照表。"
  });
  ctx.ui.registerPage({
    id: "mcmod-zh-dict",
    title: "MCMOD 模组中文译名表",
    render(el) {
      const rows = Object.entries(MCMOD_ZH)
        .map(([k, v]) => `<div style="display:flex;justify-content:space-between;padding:6px 0;border-bottom:1px solid var(--border)"><code>${k}</code><b>${v}</b></div>`)
        .join("");
      el.innerHTML = `<div style="padding:12px"><h3>MCMOD 热门模组中英文对照</h3><div>${rows}</div></div>`;
    }
  });
}
"#,
            "",
            None,
        ),
        "quartz-screenshot-hub" => write_builtin_plugin(
            PluginManifest {
                id: "quartz-screenshot-hub".into(),
                name: "截图一键导出与画廊".into(),
                version: "1.0.0".into(),
                author: "Quartz Team".into(),
                description: "在首页提供游戏截图快捷管理与导出入口。".into(),
                entry: Some("index.js".into()),
                style: Some("style.css".into()),
                wasm: None,
                min_quartz_version: Some("0.2.100".into()),
                permissions: vec!["ui".into(), "storage".into()],
                hooks: vec!["ui:home_widgets".into()],
                environments: vec![],
                renderers: vec![],
            },
            r#"export function activate(ctx) {
  ctx.ui.registerHomeWidget({
    id: "screenshot-hub-card",
    title: "游戏截图快捷画廊",
    badge: "官方插件",
    html: "前往「版本管理 → 截图」即可一键预览与导出各实例的 F2 游戏截图。"
  });
}
"#,
            "",
            None,
        ),
        "quartz-skin-site-presets" => write_builtin_plugin(
            PluginManifest {
                id: "quartz-skin-site-presets".into(),
                name: "外置皮肤站快捷切换".into(),
                version: "1.0.0".into(),
                author: "Quartz Team".into(),
                description: "内置 LittleSkin、Blessing Skin、MUA 与 Ely.by 外置认证地址预设。".into(),
                entry: Some("index.js".into()),
                style: Some("style.css".into()),
                wasm: None,
                min_quartz_version: Some("0.2.100".into()),
                permissions: vec!["ui".into(), "network".into()],
                hooks: vec!["ui:home_widgets".into()],
                environments: vec![],
                renderers: vec![],
            },
            r#"const PRESETS = [
  { name: "LittleSkin", url: "https://littleskin.cn/api/yggdrasil" },
  { name: "MUA 皮肤站", url: "https://skin.mualliance.ltd/api/yggdrasil" },
  { name: "Ely.by", url: "https://authserver.ely.by/api/authlib-injector" }
];
export function activate(ctx) {
  window.__QUARTZ_SKIN_PRESETS__ = PRESETS;
  ctx.ui.registerHomeWidget({
    id: "skin-presets-card",
    title: "外置皮肤站预设",
    badge: PRESETS.length + " 站点",
    html: "已加载 LittleSkin / MUA / Ely.by 认证预设，可在「账号」页快速配置外置登录。"
  });
}
"#,
            "",
            None,
        ),
        "quartz-sunrise-optimizer" => write_builtin_plugin(
            PluginManifest {
                id: "quartz-sunrise-optimizer".into(),
                name: "Sunrise 移动端防卡顿助手".into(),
                version: "1.0.0".into(),
                author: "Quartz Team".into(),
                description: "一键下发 Sunrise 视距、模拟距离与省电渲染选项，缓解移动端创建世界卡顿与内存峰值。".into(),
                entry: Some("index.js".into()),
                style: Some("style.css".into()),
                wasm: None,
                min_quartz_version: Some("0.2.100".into()),
                permissions: vec!["hooks".into(), "ui".into(), "backend".into(), "storage".into()],
                hooks: vec!["backend:sunrise_options".into(), "backend:crash_rules".into(), "ui:home_widgets".into(), "ui:page".into()],
                environments: Vec::new(),
                renderers: Vec::new(),
            },
            r##"// Sunrise 移动端防卡顿助手
const PROFILES = {
  mobile_safe: {
    label: "极速防卡死 (6 视距 / 4 模拟 / 省电开)",
    opts: { renderDistance: "6", simulationDistance: "4", batteryMode: "true", entityShadows: "false", clouds: "fast" },
  },
  balanced: {
    label: "均衡流畅 (8 视距 / 6 模拟)",
    opts: { renderDistance: "8", simulationDistance: "6", batteryMode: "false", entityShadows: "true", clouds: "fast" },
  },
  visual: {
    label: "高画质 (12 视距 / 8 模拟)",
    opts: { renderDistance: "12", simulationDistance: "8", batteryMode: "false", entityShadows: "true", clouds: "fancy" },
  },
};

export async function activate(ctx) {
  const saved = (await ctx.storage.get()) || {};
  let profile = PROFILES[saved.profile] ? saved.profile : "mobile_safe";

  async function applyProfile(key) {
    profile = PROFILES[key] ? key : "mobile_safe";
    const p = PROFILES[profile];
    await ctx.storage.set({ profile });
    await ctx.backend.setHooks({
      extraJvmArgs: [],
      removeJvmArgs: [],
      extraEnv: { QUARTZ_SUNRISE_PROFILE: profile },
      urlRewrites: [],
      sunriseOptions: p.opts,
      customCrashRules: [
        {
          id: "sunrise-worldgen-stall",
          title: "Sunrise 移动端世界生成/IO 卡顿",
          pattern: "world_rest_common|chunk.*timeout|OutOfMemory|VK_ERROR_OUT_OF_DEVICE_MEMORY",
          suggestion: "建议在 Sunrise 设置中开启省电模式，并将视距降至 6、模拟距离降至 4，避免首次生成出生点区块时触发安卓 FUSE IO 瓶颈或显存溢出。",
          severity: "warn",
        },
      ],
    });
    ctx.ui.addHomeWidget({
      id: "sunrise-opt-card",
      title: "Sunrise 防卡顿助手",
      badge: p.opts.renderDistance + " 视距",
      html: `<p style="margin:0;font-size:12.5px;opacity:.88">当前方案：<b>${p.label}</b>（同步注入 Sunrise 选项与 OOM 诊断规则）</p>`,
    });
  }

  await applyProfile(profile);

  ctx.ui.registerPage({
    id: "sunrise-opt",
    title: "Sunrise 防卡顿",
    mount(el) {
      el.innerHTML = `
        <div class="sr-opt-box">
          <h3>Sunrise 移动端防卡顿方案</h3>
          <p class="sr-sub">针对安卓 / iOS 首次创建世界区块生成慢、FUSE 存储延迟高的问题，一键切换推荐档位：</p>
          <div class="sr-row">
            ${Object.entries(PROFILES).map(([k, v]) => `<button data-k="${k}" class="sr-btn ${k === profile ? "on" : ""}">${v.label}</button>`).join("")}
          </div>
        </div>`;
      el.querySelectorAll("button[data-k]").forEach((btn) => {
        btn.addEventListener("click", async () => {
          await applyProfile(btn.getAttribute("data-k"));
          el.querySelectorAll("button[data-k]").forEach((b) => b.classList.toggle("on", b.getAttribute("data-k") === profile));
          ctx.toast("Sunrise 优化方案已下发", "ok");
        });
      });
    },
  });
}
"##,
            ".sr-opt-box{padding:14px;border:1px solid rgba(255,255,255,.14);border-radius:12px;background:rgba(16,17,22,.82)}.sr-sub{font-size:12.5px;opacity:.82;margin:6px 0 12px}.sr-row{display:flex;flex-direction:column;gap:8px}.sr-btn{text-align:left;padding:9px 12px;border-radius:10px;border:1px solid rgba(255,255,255,.16);background:transparent;color:inherit;cursor:pointer;font-size:12.5px}.sr-btn.on{border-color:#38bdf8;background:rgba(56,189,248,.16);color:#e0f2fe}\n",
            None,
        ),
        "quartz-mirror-booster" => write_builtin_plugin(
            PluginManifest {
                id: "quartz-mirror-booster".into(),
                name: "国内镜像与下载加速引擎".into(),
                version: "1.0.0".into(),
                author: "Quartz Team".into(),
                description: "自动将 Mojang、Fabric 与 Maven 域名重写至 BMCLAPI 高速镜像，显著提升国内网络下载速度。".into(),
                entry: Some("index.js".into()),
                style: Some("style.css".into()),
                wasm: None,
                min_quartz_version: Some("0.2.100".into()),
                permissions: vec!["hooks".into(), "ui".into(), "backend".into(), "storage".into()],
                hooks: vec!["backend:url_rewrite".into(), "ui:home_widgets".into(), "ui:page".into()],
                environments: Vec::new(),
                renderers: Vec::new(),
            },
            r##"// 国内镜像与下载加速引擎（URL 重写 Hook）
const BMCL_RULES = [
  { from: "https://piston-meta.mojang.com", to: "https://bmclapi2.bangbang93.com" },
  { from: "https://launchermeta.mojang.com", to: "https://bmclapi2.bangbang93.com" },
  { from: "https://piston-data.mojang.com", to: "https://bmclapi2.bangbang93.com" },
  { from: "https://resources.download.minecraft.net", to: "https://bmclapi2.bangbang93.com/assets" },
  { from: "https://libraries.minecraft.net", to: "https://bmclapi2.bangbang93.com/maven" },
  { from: "https://maven.fabricmc.net", to: "https://bmclapi2.bangbang93.com/maven" },
];

export async function activate(ctx) {
  const saved = (await ctx.storage.get()) || {};
  let enabled = saved.enabled !== false;

  async function sync() {
    await ctx.storage.set({ enabled });
    await ctx.backend.setHooks({
      extraJvmArgs: [],
      removeJvmArgs: [],
      extraEnv: {},
      urlRewrites: enabled ? BMCL_RULES : [],
      sunriseOptions: {},
      customCrashRules: [],
    });
    ctx.ui.addHomeWidget({
      id: "mirror-booster-card",
      title: "下载加速引擎",
      badge: enabled ? "BMCLAPI 已启用" : "已暂停",
      html: `<p style="margin:0;font-size:12.5px;opacity:.85">${enabled ? `已挂载 ${BMCL_RULES.length} 条 Mojang/Fabric 镜像重写规则` : "当前直连官方下载源"}</p>`,
    });
  }

  await sync();

  ctx.ui.addTopbarWidget({
    id: "mirror-toggle",
    label: enabled ? "镜像·开" : "镜像·关",
    title: "一键切换 BMCLAPI 下载加速镜像",
    onClick: async () => {
      enabled = !enabled;
      await sync();
      ctx.toast(enabled ? "已开启 BMCLAPI 镜像加速" : "已切回官方直连源", "ok");
    },
  });
}
"##,
            "/* 镜像加速插件无需额外全局样式 */\n",
            None,
        ),
        "quartz-crash-doctor" => write_builtin_plugin(
            PluginManifest {
                id: "quartz-crash-doctor".into(),
                name: "扩展崩溃诊断规则包".into(),
                version: "1.0.0".into(),
                author: "Quartz Team".into(),
                description: "注入 8 条高频 Java / 模组 / 渲染器 / Sunrise 崩溃正则规则，精准定位闪退根因。".into(),
                entry: Some("index.js".into()),
                style: Some("style.css".into()),
                wasm: None,
                min_quartz_version: Some("0.2.100".into()),
                permissions: vec!["hooks".into(), "ui".into(), "backend".into()],
                hooks: vec!["crash:after_analyze".into(), "backend:crash_rules".into(), "ui:home_widgets".into()],
                environments: Vec::new(),
                renderers: Vec::new(),
            },
            r##"// 扩展崩溃诊断规则包（8 条社区高频规则）
const RULES = [
  {
    id: "doc-java-version",
    title: "Java 运行时主版本不匹配",
    pattern: "UnsupportedClassVersionError|compiled by a more recent version of the Java Runtime",
    suggestion: "当前所选 Java 版本过低：1.17 需 Java 16+，1.18–1.20.4 需 Java 17，1.20.5+ 需 Java 21，请在设置中切换对应 JRE。",
    severity: "fatal",
  },
  {
    id: "doc-oom-heap",
    title: "Java 堆内存溢出 (OutOfMemoryError)",
    pattern: "java\\.lang\\.OutOfMemoryError|GC overhead limit exceeded",
    suggestion: "适当提高启动器分配内存（大型整合包建议 3072–4096MB），或减少高分辨率材质包与视距。",
    severity: "fatal",
  },
  {
    id: "doc-mixin-fail",
    title: "模组 Mixin 注入冲突",
    pattern: "MixinApplyError|InvalidMixinException|Critical injection failure",
    suggestion: "存在模组版本与当前 Minecraft / Fabric / NeoForge 版本不兼容，请检查报错日志中指向的模组名称并更新或移除冲突模组。",
    severity: "error",
  },
  {
    id: "doc-missing-dep",
    title: "缺少前置模组依赖",
    pattern: "ModResolutionException|Missing or unsupported mandatory dependencies|Requires version .* of mod",
    suggestion: "请根据日志提示安装缺失的前置库（如 Fabric API、Cloth Config、GeckoLib、Architectury 等）。",
    severity: "error",
  },
  {
    id: "doc-sodium-iris",
    title: "Sodium / Iris 渲染器不兼容",
    pattern: "net\\.caffeinemc\\.mods\\.sodium|net\\.irisshaders\\.iris.*IllegalStateException|GL_INVALID_OPERATION",
    suggestion: "移动端 OpenGL ES 翻译层下部分光影或 Sodium 特性不受支持，建议切换 MobileGL / Zink 渲染器或关闭光影重试。",
    severity: "error",
  },
  {
    id: "doc-vulkan-lost",
    title: "Vulkan / EGL 渲染上下文丢失",
    pattern: "VK_ERROR_DEVICE_LOST|EGL_BAD_SURFACE|EGL_CONTEXT_LOST|GLFW error 65542",
    suggestion: "切换备选渲染器（MobileGL / NGGL4ES / Zink），或在系统后台关闭省电限制避免切屏回收显存。",
    severity: "fatal",
  },
  {
    id: "doc-auth-expired",
    title: "登录会话令牌已过期",
    pattern: "InvalidCredentialsException|Failed to fetch user properties|Invalid session",
    suggestion: "前往「账号」页重新刷新正版或外置登录（Authlib）令牌后再启动游戏。",
    severity: "warn",
  },
  {
    id: "doc-sunrise-shader",
    title: "Sunrise 着色器或管线校验异常",
    pattern: "Error while parsing WGSL|Invalid ShaderModule|Sunrise renderer.*panic",
    suggestion: "当前设备 GPU 驱动对部分 WGSL 特性较严格，建议更新至最新 Sunrise 引擎产物并附上 sunrise-engine.log 反馈。",
    severity: "error",
  },
];

export async function activate(ctx) {
  await ctx.backend.setHooks({
    extraJvmArgs: [],
    removeJvmArgs: [],
    extraEnv: {},
    urlRewrites: [],
    sunriseOptions: {},
    customCrashRules: RULES,
  });

  ctx.hooks.register("crash:after_analyze", (report) => {
    if (report?.headline) {
      ctx.log(`崩溃医生已复核：${report.headline}（命中 ${report.findings?.length ?? 0} 条线索）`);
    }
    return report;
  }, { priority: 60 });

  ctx.ui.addHomeWidget({
    id: "crash-doctor-card",
    title: "崩溃诊断规则包",
    badge: `${RULES.length} 条规则`,
    html: `<p style="margin:0;font-size:12.5px;opacity:.85">已激活 Java 版本、Mixin 冲突、OOM、Vulkan/EGL 与 Sunrise 专项诊断规则。</p>`,
  });
}
"##,
            "/* 崩溃诊断规则包无额外样式 */\n",
            None,
        ),
        "quartz-theme-studio" => write_builtin_plugin(
            PluginManifest {
                id: "quartz-theme-studio".into(),
                name: "极简描边主题工坊".into(),
                version: "1.0.0".into(),
                author: "Quartz Team".into(),
                description: "零刷新 CSS 热重载配色器：5 套暗黑描边色系一键切换并持久化保存。".into(),
                entry: Some("index.js".into()),
                style: Some("style.css".into()),
                wasm: None,
                min_quartz_version: Some("0.2.100".into()),
                permissions: vec!["ui".into(), "storage".into()],
                hooks: vec!["ui:topbar".into(), "ui:page".into()],
                environments: Vec::new(),
                renderers: Vec::new(),
            },
            r##"// 极简描边主题工坊（实时 CSS 变量热重载）
const THEMES = [
  { id: "obsidian", name: "黑曜冰蓝", accent: "#38bdf8", border: "rgba(125,211,252,0.22)" },
  { id: "emerald", name: "暗夜翡翠", accent: "#34d399", border: "rgba(52,211,153,0.24)" },
  { id: "amethyst", name: "极光紫晶", accent: "#a78bfa", border: "rgba(167,139,250,0.26)" },
  { id: "amber", name: "琥珀流金", accent: "#f59e0b", border: "rgba(245,158,11,0.24)" },
  { id: "mono", name: "纯白极简", accent: "#e2e8f0", border: "rgba(255,255,255,0.22)" },
];

export async function activate(ctx) {
  const saved = (await ctx.storage.get()) || {};
  let idx = Math.max(0, THEMES.findIndex((t) => t.id === saved.themeId));

  function applyTheme(i) {
    idx = i % THEMES.length;
    const t = THEMES[idx];
    document.documentElement.style.setProperty("--accent", t.accent);
    document.documentElement.style.setProperty("--line-strong", t.border);
    void ctx.storage.set({ themeId: t.id });
    ctx.log(`已切换极简描边配色：${t.name}`);
  }

  applyTheme(idx);

  ctx.ui.addTopbarWidget({
    id: "theme-cycle",
    label: `配色·${THEMES[idx].name}`,
    title: "点击循环切换极简描边主题色",
    onClick: () => {
      applyTheme(idx + 1);
      ctx.toast(`已切换主题配色：${THEMES[idx].name}`, "ok");
    },
  });

  ctx.ui.registerPage({
    id: "themes",
    title: "主题工坊",
    mount(el) {
      el.innerHTML = `<div class="ts-wrap"><h3>极简描边主题工坊</h3><div class="ts-grid">${
        THEMES.map((t, i) => `<button data-i="${i}" class="ts-card"><span class="ts-dot" style="background:${t.accent}"></span><b>${t.name}</b></button>`).join("")
      }</div></div>`;
      el.querySelectorAll("button[data-i]").forEach((b) => {
        b.addEventListener("click", () => {
          applyTheme(Number(b.getAttribute("data-i")));
          ctx.toast(`已切换主题：${THEMES[idx].name}`, "ok");
        });
      });
    },
  });
}
"##,
            ".ts-wrap{padding:14px;border:1px solid rgba(255,255,255,.14);border-radius:12px;background:rgba(16,17,22,.82)}.ts-grid{display:grid;grid-template-columns:repeat(auto-fill,minmax(130px,1fr));gap:10px;margin-top:10px}.ts-card{display:flex;align-items:center;gap:8px;padding:10px 12px;border-radius:10px;border:1px solid rgba(255,255,255,.16);background:transparent;color:inherit;cursor:pointer}.ts-dot{width:10px;height:10px;border-radius:50%;flex-shrink:0}\n",
            None,
        ),
        "quartz-launch-guard" => write_builtin_plugin(
            PluginManifest {
                id: "quartz-launch-guard".into(),
                name: "启动统计与 IPC 审计器".into(),
                version: "1.0.0".into(),
                author: "Quartz Team".into(),
                description: "实时统计启动次数、最近启动版本与引擎类型，并在主页展示数据概览卡片。".into(),
                entry: Some("index.js".into()),
                style: Some("style.css".into()),
                wasm: None,
                min_quartz_version: Some("0.2.100".into()),
                permissions: vec!["hooks".into(), "ipc".into(), "ui".into(), "storage".into()],
                hooks: vec!["ipc:before".into(), "ui:home_widgets".into()],
                environments: Vec::new(),
                renderers: Vec::new(),
            },
            r##"// 启动统计与 IPC 审计器
export async function activate(ctx) {
  const stats = Object.assign({ launches: 0, lastTarget: "暂无记录", lastAt: "-" }, (await ctx.storage.get()) || {});

  function renderWidget() {
    ctx.ui.addHomeWidget({
      id: "launch-guard-card",
      title: "启动统计",
      badge: `累计 ${stats.launches} 次`,
      html: `<p style="margin:0;font-size:12.5px;opacity:.86">最近启动：<b>${stats.lastTarget}</b> · 时间：${stats.lastAt}</p>`,
    });
  }

  renderWidget();

  ctx.hooks.register("ipc:before", (req) => {
    if (req.cmd === "launch_game" || req.cmd === "sunrise_native_launch" || req.cmd === "sunrise_embed_launch") {
      stats.launches += 1;
      stats.lastTarget = req.cmd === "launch_game" ? (req.args?.versionId || "Java") : "Sunrise 26.3";
      stats.lastAt = new Date().toLocaleTimeString();
      void ctx.storage.set(stats);
      renderWidget();
      ctx.log(`记录启动 #${stats.launches}：${stats.lastTarget}`);
    }
    return req;
  }, { priority: 80 });
}
"##,
            "/* 启动统计插件样式 */\n",
            None,
        ),
        "quartz-junk-cleaner" => write_builtin_plugin(
            PluginManifest {
                id: "quartz-junk-cleaner".into(),
                name: "启动器专业清理助手".into(),
                version: "1.0.0".into(),
                author: "Quartz Team".into(),
                description: "专业分类扫描与一键清理：过期日志、崩溃转储、下载残留、Sunrise 装配临时目录与渲染缓存，严守存档与模组安全红线。".into(),
                entry: Some("index.js".into()),
                style: Some("style.css".into()),
                wasm: None,
                min_quartz_version: Some("0.2.100".into()),
                permissions: vec!["ipc".into(), "ui".into(), "storage".into()],
                hooks: vec!["ui:home_widgets".into(), "ui:page".into()],
                environments: Vec::new(),
                renderers: Vec::new(),
            },
            r##"// 启动器专业清理助手（安全扫描 + 分类清理）
function fmtBytes(n) {
  if (!n || n <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB"];
  let v = n;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i += 1;
  }
  return `${v >= 100 || i === 0 ? v.toFixed(0) : v.toFixed(1)} ${units[i]}`;
}

function escHtml(str) {
  return String(str ?? "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

const ICONS = {
  old_logs: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"/><polyline points="14 2 14 8 20 8"/><line x1="8" y1="13" x2="16" y2="13"/><line x1="8" y1="17" x2="13" y2="17"/></svg>`,
  crash_dumps: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M10.29 3.86 1.82 18a2 2 0 0 0 1.71 3h16.94a2 2 0 0 0 1.71-3L13.71 3.86a2 2 0 0 0-3.42 0z"/><line x1="12" y1="9" x2="12" y2="13"/><line x1="12" y1="17" x2="12.01" y2="17"/></svg>`,
  incomplete_downloads: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" y1="15" x2="12" y2="3"/></svg>`,
  sunrise_staging: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><polygon points="12 2 2 7 12 12 22 7 12 2"/><polyline points="2 17 12 22 22 17"/><polyline points="2 12 12 17 22 12"/></svg>`,
  launcher_caches: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><ellipse cx="12" cy="5" rx="9" ry="3"/><path d="M21 12c0 1.66-4 3-9 3s-9-1.34-9-3"/><path d="M3 5v14c0 1.66 4 3 9 3s9-1.34 9-3V5"/></svg>`,
  crash_history: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><polyline points="12 6 12 12 16 14"/></svg>`,
};

export async function activate(ctx) {
  const hist = Object.assign({ totalFreed: 0, lastFreed: 0, lastAt: "尚未清理" }, (await ctx.storage.get()) || {});
  let lastReport = null;

  function updateWidget() {
    const scanText = lastReport
      ? `可释放 <b>${fmtBytes(lastReport.safeBytes)}</b>（共 ${lastReport.totalFiles} 项）`
      : `累计已释放 <b>${fmtBytes(hist.totalFreed)}</b> · 最近：${escHtml(hist.lastAt)}`;
    ctx.ui.addHomeWidget({
      id: "junk-cleaner-card",
      title: "专业垃圾清理",
      badge: lastReport ? fmtBytes(lastReport.totalBytes) : "就绪",
      html: `<p style="margin:0;font-size:12.5px;opacity:.88">${scanText}</p>`,
    });
  }

  updateWidget();

  ctx.ui.registerPage({
    id: "cleaner",
    title: "垃圾清理",
    mount(el) {
      let report = lastReport;
      let selected = new Set();
      let busy = false;
      let lastBanner = "";

      function syncDefaultSelection(rep) {
        selected = new Set();
        for (const cat of rep?.categories || []) {
          if (cat.defaultSelected && cat.fileCount > 0) {
            selected.add(cat.id);
          }
        }
      }

      function selectedStats() {
        let bytes = 0;
        let files = 0;
        for (const cat of report?.categories || []) {
          if (selected.has(cat.id)) {
            bytes += cat.totalBytes || 0;
            files += cat.fileCount || 0;
          }
        }
        return { bytes, files };
      }

      function render() {
        const sel = selectedStats();
        const cats = report?.categories || [];
        el.innerHTML = `
          <div class="qc-wrap">
            <div class="qc-head">
              <div>
                <h3 class="qc-title">启动器专业清理助手</h3>
                <p class="qc-sub">严格保护游戏存档、模组、资源包与最新活跃日志，仅清理冗余缓存与临时碎片。</p>
              </div>
              <div class="qc-actions">
                <button class="qc-btn" id="qc-scan" ${busy ? "disabled" : ""}>${busy ? "扫描中…" : "重新扫描"}</button>
                <button class="qc-btn primary" id="qc-clean" ${busy || sel.files === 0 ? "disabled" : ""}>一键清理 (${fmtBytes(sel.bytes)})</button>
              </div>
            </div>

            <div class="qc-stats">
              <div class="qc-stat">
                <span class="qc-stat-k">发现可清理空间</span>
                <strong class="qc-stat-v">${report ? fmtBytes(report.totalBytes) : "—"}</strong>
              </div>
              <div class="qc-stat">
                <span class="qc-stat-k">安全推荐释放</span>
                <strong class="qc-stat-v accent">${report ? fmtBytes(report.safeBytes) : "—"}</strong>
              </div>
              <div class="qc-stat">
                <span class="qc-stat-k">累计已释放</span>
                <strong class="qc-stat-v">${fmtBytes(hist.totalFreed)}</strong>
              </div>
            </div>

            ${lastBanner ? `<div class="qc-banner">${escHtml(lastBanner)}</div>` : ""}

            <div class="qc-list">
              ${cats.length === 0 ? `<div class="qc-empty">${busy ? "正在扫描启动器目录…" : "点击「重新扫描」开始深度检测"}</div>` : cats.map((cat) => {
                const checked = selected.has(cat.id);
                const empty = cat.fileCount === 0;
                const icon = ICONS[cat.id] || ICONS.launcher_caches;
                const badge = cat.safety === "safe"
                  ? `<span class="qc-badge safe">安全推荐</span>`
                  : `<span class="qc-badge caution">按需清理</span>`;
                const samples = (cat.samplePaths || []).length > 0
                  ? `<div class="qc-samples">${cat.samplePaths.map((p) => `<code>${escHtml(p)}</code>`).join("")}</div>`
                  : "";
                return `
                  <label class="qc-card ${checked ? "on" : ""} ${empty ? "empty" : ""}">
                    <input type="checkbox" data-cat="${escHtml(cat.id)}" ${checked ? "checked" : ""} ${empty || busy ? "disabled" : ""} />
                    <span class="qc-ico">${icon}</span>
                    <div class="qc-meta">
                      <div class="qc-row">
                        <span class="qc-name">${escHtml(cat.name)}</span>
                        ${badge}
                        <span class="qc-size">${empty ? "已干净" : `${fmtBytes(cat.totalBytes)} · ${cat.fileCount} 项`}</span>
                      </div>
                      <div class="qc-desc">${escHtml(cat.description)}</div>
                      ${samples}
                    </div>
                  </label>`;
              }).join("")}
            </div>
          </div>`;

        el.querySelector("#qc-scan")?.addEventListener("click", () => void doScan());
        el.querySelector("#qc-clean")?.addEventListener("click", () => void doClean());
        el.querySelectorAll("input[data-cat]").forEach((cb) => {
          cb.addEventListener("change", () => {
            const id = cb.getAttribute("data-cat");
            if (!id) return;
            if (cb.checked) selected.add(id);
            else selected.delete(id);
            render();
          });
        });
      }

      async function doScan() {
        busy = true;
        render();
        try {
          report = await ctx.ipc.invoke("cleaner_scan");
          lastReport = report;
          syncDefaultSelection(report);
          updateWidget();
          ctx.log(`扫描完成：共发现 ${report.totalFiles} 项，总计 ${fmtBytes(report.totalBytes)}`);
        } catch (err) {
          ctx.toast(`扫描失败：${err}`, "err");
        } finally {
          busy = false;
          render();
        }
      }

      async function doClean() {
        const categories = Array.from(selected);
        if (categories.length === 0) return;
        busy = true;
        render();
        try {
          const res = await ctx.ipc.invoke("cleaner_clean", { categories });
          hist.totalFreed = (hist.totalFreed || 0) + (res.freedBytes || 0);
          hist.lastFreed = res.freedBytes || 0;
          hist.lastAt = new Date().toLocaleTimeString();
          await ctx.storage.set(hist);
          lastBanner = `清理完成：删除 ${res.removedFiles} 个文件，释放 ${fmtBytes(res.freedBytes)}${res.failedFiles ? `（${res.failedFiles} 项跳过）` : ""}`;
          ctx.toast(lastBanner, "ok");
          ctx.log(lastBanner);
          report = await ctx.ipc.invoke("cleaner_scan");
          lastReport = report;
          syncDefaultSelection(report);
          updateWidget();
        } catch (err) {
          ctx.toast(`清理失败：${err}`, "err");
        } finally {
          busy = false;
          render();
        }
      }

      render();
      void doScan();
    },
  });
}
"##,
            ".qc-wrap{padding:16px;border:1px solid rgba(255,255,255,.14);border-radius:14px;background:rgba(16,17,22,.82);display:flex;flex-direction:column;gap:14px}.qc-head{display:flex;flex-wrap:wrap;justify-content:space-between;align-items:flex-start;gap:12px}.qc-title{margin:0;font-size:15px;font-weight:600}.qc-sub{margin:4px 0 0;font-size:12px;opacity:.75}.qc-actions{display:flex;gap:8px;flex-wrap:wrap}.qc-btn{padding:7px 13px;border-radius:9px;border:1px solid rgba(255,255,255,.18);background:transparent;color:inherit;font-size:12.5px;cursor:pointer}.qc-btn.primary{border-color:#38bdf8;background:rgba(56,189,248,.16);color:#e0f2fe}.qc-btn:disabled{opacity:.45;cursor:not-allowed}.qc-stats{display:grid;grid-template-columns:repeat(auto-fit,minmax(130px,1fr));gap:10px}.qc-stat{padding:10px 12px;border:1px solid rgba(255,255,255,.1);border-radius:10px;background:rgba(255,255,255,.03);display:flex;flex-direction:column;gap:4px}.qc-stat-k{font-size:11.5px;opacity:.72}.qc-stat-v{font-size:16px;font-weight:600}.qc-stat-v.accent{color:#34d399}.qc-banner{padding:9px 12px;border-radius:9px;border:1px solid rgba(52,211,153,.35);background:rgba(52,211,153,.1);font-size:12.5px}.qc-list{display:flex;flex-direction:column;gap:9px}.qc-card{display:flex;align-items:flex-start;gap:10px;padding:11px 12px;border:1px solid rgba(255,255,255,.12);border-radius:11px;background:rgba(255,255,255,.02);cursor:pointer}.qc-card.on{border-color:rgba(56,189,248,.5);background:rgba(56,189,248,.06)}.qc-card.empty{opacity:.6}.qc-card input[type='checkbox']{width:18px;height:18px;min-width:18px;flex:0 0 18px;padding:0;margin:2px 0 0;accent-color:#38bdf8;cursor:pointer}.qc-ico{width:18px;height:18px;flex-shrink:0;margin-top:2px;opacity:.85}.qc-ico svg{width:18px;height:18px;display:block}.qc-meta{flex:1;min-width:0;display:flex;flex-direction:column;gap:4px}.qc-row{display:flex;align-items:center;gap:8px;flex-wrap:wrap}.qc-name{font-size:13px;font-weight:600}.qc-badge{font-size:10.5px;padding:1px 7px;border-radius:999px;border:1px solid currentColor}.qc-badge.safe{color:#34d399}.qc-badge.caution{color:#fbbf24}.qc-size{margin-left:auto;font-size:12px;opacity:.85}.qc-desc{font-size:12px;opacity:.76;line-height:1.45}.qc-samples{display:flex;flex-wrap:wrap;gap:5px;margin-top:4px}.qc-samples code{font-size:11px;padding:2px 6px;border-radius:6px;background:rgba(0,0,0,.32);opacity:.85;max-width:100%;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}.qc-empty{text-align:center;padding:22px;font-size:12.5px;opacity:.7}\n",
            None,
        ),
        _ => Err(format!("内置插件仓库中未找到插件：{id}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn sample_plugin_has_valid_wasm_and_bundle() {
        validate_wasm_bytes(SAMPLE_PLUGIN_WASM).expect("sample wasm must be valid");
        let tmp = std::env::temp_dir().join(format!("quartz_plugins_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        paths::set_runtime_root(tmp.clone());

        let bundle = create_sample_plugin().expect("create sample plugin");
        assert_eq!(bundle.manifest.id, "quartz-demo-powerpack");
        assert!(bundle.js_code.as_deref().unwrap_or("").contains("activate(ctx)"));
        assert!(bundle.wasm_base64.is_some());
        assert_eq!(bundle.wasm_size, SAMPLE_PLUGIN_WASM.len());

        let list = list_plugins();
        assert!(list.iter().any(|p| p.id == "quartz-demo-powerpack" && p.has_wasm && p.enabled));

        // 测试热重载文件保存
        let updated = save_plugin_file("quartz-demo-powerpack", "style.css", ".test { color: red; }")
            .expect("save style.css");
        assert_eq!(updated.css_code.as_deref(), Some(".test { color: red; }"));

        // 测试后端 Hook 合并与 URL 重写
        sync_backend_hooks(BackendHookPatch {
            plugin_id: "quartz-demo-powerpack".into(),
            extra_jvm_args: vec!["-Dquartz.plugin=1".into()],
            url_rewrites: vec![UrlRewriteRule {
                from: "https://example.com".into(),
                to: "https://mirror.example.org".into(),
            }],
            ..Default::default()
        })
        .unwrap();
        let merged = merged_backend_hooks();
        assert!(merged.extra_jvm_args.contains(&"-Dquartz.plugin=1".to_string()));
        assert_eq!(
            rewrite_url("https://example.com/a.jar"),
            "https://mirror.example.org/a.jar"
        );
        clear_backend_hooks("quartz-demo-powerpack");

        // 测试 ZIP 插件导入
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut cursor);
            let opts = zip::write::SimpleFileOptions::default();
            z.start_file("zip-demo/plugin.json", opts).unwrap();
            z.write_all(
                br#"{"id":"zip-demo","name":"Zip Demo","version":"1.0.0","entry":"index.js","wasm":"main.wasm"}"#,
            )
            .unwrap();
            z.start_file("zip-demo/index.js", opts).unwrap();
            z.write_all(b"export function activate(ctx) { ctx.log('zip ok'); }")
                .unwrap();
            z.start_file("zip-demo/main.wasm", opts).unwrap();
            z.write_all(SAMPLE_PLUGIN_WASM).unwrap();
            z.finish().unwrap();
        }
        let imported = import_plugin_zip(cursor.get_ref()).expect("import zip");
        assert_eq!(imported.manifest.id, "zip-demo");
        assert!(imported.wasm_base64.is_some());

        // 测试环境配置与自定义渲染器注册
        register_custom_renderer(CustomPluginRenderer {
            id: "custom-molten-dev".into(),
            name: "Custom MoltenVK Dev".into(),
            platform: "ios".into(),
            lib_name: "libMoltenVK.dylib".into(),
            download_url: "https://example.org/moltenvk.zip".into(),
            env_vars: BTreeMap::from([("MVK_CONFIG_LOG_LEVEL".into(), "2".into())]),
            description: "测试自定义渲染器".into(),
        })
        .expect("register custom renderer");
        let snap = detect_environments();
        assert!(snap.runtimes.iter().any(|r| r.kind == "jre"));
        assert!(snap.runtimes.iter().any(|r| r.kind == "node"));
        assert!(snap.runtimes.iter().any(|r| r.kind == "go"));
        assert!(snap.renderers.iter().any(|r| r.id == "custom-molten-dev" && r.custom));

        // 测试内置插件仓库列表与全量一键安装
        let catalog = list_builtin_plugin_catalog();
        assert!(catalog.len() >= 7);
        for item in &catalog {
            let b = install_builtin_plugin(&item.id).expect("install builtin plugin");
            assert_eq!(b.manifest.id, item.id);
            assert!(b.js_code.as_deref().unwrap_or("").contains("activate"));
            if item.has_wasm {
                assert!(b.wasm_base64.is_some());
            }
        }

        // 测试仓库在线清单解析与合并
        let sample_online = r#"{"schemaVersion":1,"plugins":[{"id":"quartz-junk-cleaner","name":"启动器专业清理助手","version":"1.0.1","author":"Quartz Team","category":"维护","description":"online","tags":["在线"],"hasWasm":false,"hooks":["ui:page"]}]}"#;
        let merged = merge_online_plugin_registry(sample_online).expect("merge online registry");
        assert!(merged.len() >= 7);
        assert_eq!(merged[0].id, "quartz-junk-cleaner");
        assert_eq!(merged[0].source, "online");
        assert_eq!(merged[0].version, "1.0.1");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn min_quartz_version_and_showcase_plugins_work() {
        assert!(check_min_quartz_version(None).is_ok());
        assert!(check_min_quartz_version(Some("0.2.100")).is_ok());
        assert!(check_min_quartz_version(Some("9.9.9")).is_err());
        let cat = list_builtin_plugin_catalog();
        assert!(cat.iter().any(|p| p.id == "quartz-mcmod-zh"));
        assert!(cat.iter().any(|p| p.id == "quartz-screenshot-hub"));
        assert!(cat.iter().any(|p| p.id == "quartz-skin-site-presets"));
    }
}
