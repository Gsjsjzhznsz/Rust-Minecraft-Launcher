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

        let _ = fs::remove_dir_all(&tmp);
    }
}
