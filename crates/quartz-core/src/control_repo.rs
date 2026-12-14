//! 全网主流启动器控件仓库聚合与一键下载转换（纯 Rust）。
//!
//! 支持直接浏览、下载并自动无损转换为 Quartz 控件布局的远端仓库：
//! 1. **FCL 官方控件仓库**（`FCL-Team/FCL-Controllers`）：`index.json` + `repo_json/{id}/version.json` + `versions/{versionCode}.json`
//! 2. **Prisma iOS 控件仓库**（`Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2`）：`controls/index.json` + 内置 `custom.json` / `custom_layout.json`
//! 3. **PojavLauncher 官方默认控件**（`PojavLauncherTeam/PojavLauncher` `default.json`）
//! 4. **Zalith Launcher 2 官方默认控件**（`ZalithLauncher/ZalithLauncher2` `default_layout.json`）
//!
//! 所有 GitHub Raw 请求自动走 `crate::mirror::get_text`（国内加速镜像优先 + 官方直连兜底）。

use crate::control_import::{import_any_layout, ImportReport};
use crate::controls::{set_active_layout, write_layout};
use crate::mirror;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::time::Duration;

const FCL_INDEX_URL: &str =
    "https://raw.githubusercontent.com/FCL-Team/FCL-Controllers/main/index.json";
const FCL_REPO_BASE: &str =
    "https://raw.githubusercontent.com/FCL-Team/FCL-Controllers/main/repo_json";
const FCL_DEFAULT_URL: &str =
    "https://raw.githubusercontent.com/FCL-Team/FoldCraftLauncher/main/FCL/src/main/assets/controllers/00000000.json";

const PRISMA_CONTROLS_BASE: &str =
    "https://raw.githubusercontent.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/main/controls";
const PRISMA_INDEX_URL: &str =
    "https://raw.githubusercontent.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/main/controls/index.json";
const PRISMA_BUILTIN_CUSTOM_URL: &str =
    "https://raw.githubusercontent.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/main/Natives/resources/controlmap/custom.json";
const PRISMA_BUILTIN_COMPACT_URL: &str =
    "https://raw.githubusercontent.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/main/Natives/resources/custom_layout.json";

const POJAV_DEFAULT_URL: &str =
    "https://raw.githubusercontent.com/PojavLauncherTeam/PojavLauncher/v3_openjdk/app_pojavlauncher/src/main/assets/default.json";
const ZL2_DEFAULT_URL: &str =
    "https://raw.githubusercontent.com/ZalithLauncher/ZalithLauncher2/main/ZalithLauncher/src/main/assets/default_layout.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteControlItem {
    /// 仓库内唯一 ID（如 `fcl-a90a5e03` / `prisma-classic` / `pojav-default`）
    pub id: String,
    /// 来源分类：`fcl` | `prisma` | `pojav` | `zl2`
    pub source: String,
    pub source_label: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    pub description: String,
    pub tags: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version_json_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repo_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteControlDownloadResult {
    pub item: RemoteControlItem,
    pub report: ImportReport,
    pub raw_bytes: usize,
}

fn build_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(18))
        .user_agent("QuartzLauncher/1.0 (ControlRepo)")
        .build()
        .map_err(|e| format!("初始化 HTTP 客户端失败：{e}"))
}

/// 内置直链官方/经典控件条目（无需额外索引即可直接下载转换）。
pub fn builtin_direct_items() -> Vec<RemoteControlItem> {
    vec![
        RemoteControlItem {
            id: "prisma-builtin-custom".into(),
            source: "prisma".into(),
            source_label: "Prisma iOS".into(),
            name: "Prisma iOS 内置完整控件（摇杆 + 5 抽屉）".into(),
            author: Some("Prisma Team".into()),
            description: "Prisma iOS 启动器内置完整触控布局（110 键、5 组折叠抽屉、虚拟摇杆与毛玻璃无边框风格）。".into(),
            tags: vec!["iOS".into(), "官方内置".into(), "摇杆".into(), "抽屉".into()],
            download_url: Some(PRISMA_BUILTIN_CUSTOM_URL.into()),
            version_json_url: None,
            repo_id: None,
        },
        RemoteControlItem {
            id: "prisma-builtin-compact".into(),
            source: "prisma".into(),
            source_label: "Prisma iOS".into(),
            name: "Prisma iOS 极简内置控件".into(),
            author: Some("Prisma Team".into()),
            description: "Prisma iOS 轻量内置布局，保留核心高频操作与单抽屉面板。".into(),
            tags: vec!["iOS".into(), "极简".into()],
            download_url: Some(PRISMA_BUILTIN_COMPACT_URL.into()),
            version_json_url: None,
            repo_id: None,
        },
        RemoteControlItem {
            id: "pojav-android-default".into(),
            source: "pojav".into(),
            source_label: "PojavLauncher".into(),
            name: "PojavLauncher Android 官方默认控件".into(),
            author: Some("PojavLauncherTeam".into()),
            description: "PojavLauncher 官方原版经典双排功能键 + WASD 布局，含鼠标、背包、菜单与虚拟鼠标开关。".into(),
            tags: vec!["Android".into(), "官方默认".into(), "经典".into()],
            download_url: Some(POJAV_DEFAULT_URL.into()),
            version_json_url: None,
            repo_id: None,
        },
        RemoteControlItem {
            id: "zl2-official-default".into(),
            source: "zl2".into(),
            source_label: "Zalith Launcher 2".into(),
            name: "Zalith Launcher 2 官方默认控件".into(),
            author: Some("ZalithLauncher".into()),
            description: "ZL2 Compose 风格官方默认布局，含完整菜单/游戏分层、摇杆与独立圆角描边样式。".into(),
            tags: vec!["Android".into(), "官方默认".into(), "分层".into()],
            download_url: Some(ZL2_DEFAULT_URL.into()),
            version_json_url: None,
            repo_id: None,
        },
        RemoteControlItem {
            id: "fcl-00000000".into(),
            source: "fcl".into(),
            source_label: "FCL 官方仓库".into(),
            name: "FCL 官方默认控件（Default）".into(),
            author: Some("FCL Team".into()),
            description: "Fold Craft Launcher 官方内置默认控制器，含基础菜单与游戏内移动、攻击、快捷栏操作。".into(),
            tags: vec!["官方默认".into(), "通用".into()],
            download_url: Some(FCL_DEFAULT_URL.into()),
            version_json_url: None,
            repo_id: Some("00000000".into()),
        },
    ]
}

fn map_fcl_device_tag(code: i64) -> &'static str {
    match code {
        0 => "手机",
        1 => "平板",
        2 => "4:3 屏",
        _ => "通用设备",
    }
}

fn map_fcl_category_tag(code: i64) -> Option<&'static str> {
    match code {
        1 => Some("原版/通用"),
        2 => Some("PvP"),
        3 => Some("类基岩/触控"),
        4 => Some("整合包"),
        5 => Some("复刻预设"),
        _ => None,
    }
}

/// 解析 FCL-Controllers `index.json`。
pub fn parse_fcl_index(raw_json: &str) -> Result<Vec<RemoteControlItem>, String> {
    let arr: Vec<Value> =
        serde_json::from_str(raw_json).map_err(|e| format!("FCL 仓库索引解析失败：{e}"))?;
    let mut items = Vec::with_capacity(arr.len());
    for entry in arr {
        let Some(id_raw) = entry.get("id").and_then(Value::as_str) else {
            continue;
        };
        let id_clean = id_raw.trim();
        if id_clean.is_empty() {
            continue;
        }
        let name = entry
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(id_clean)
            .trim()
            .to_string();
        let intro = entry
            .get("introduction")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let mut tags = Vec::new();
        if let Some(lang) = entry.get("lang").and_then(Value::as_str) {
            if lang == "zh-CN" || lang == "zh_CN" {
                tags.push("中文".into());
            } else if lang == "all" {
                tags.push("多语言".into());
            }
        }
        if let Some(devs) = entry.get("device").and_then(Value::as_array) {
            for d in devs.iter().filter_map(Value::as_i64).take(2) {
                tags.push(map_fcl_device_tag(d).into());
            }
        }
        if let Some(cats) = entry.get("categories").and_then(Value::as_array) {
            for c in cats.iter().filter_map(Value::as_i64) {
                if let Some(lbl) = map_fcl_category_tag(c) {
                    if !tags.iter().any(|t| t == lbl) {
                        tags.push(lbl.into());
                    }
                }
            }
        }
        items.push(RemoteControlItem {
            id: format!("fcl-{id_clean}"),
            source: "fcl".into(),
            source_label: "FCL 官方仓库".into(),
            name,
            author: None,
            description: intro,
            tags,
            download_url: if id_clean == "00000000" {
                Some(FCL_DEFAULT_URL.into())
            } else {
                None
            },
            version_json_url: Some(format!("{FCL_REPO_BASE}/{id_clean}/version.json")),
            repo_id: Some(id_clean.to_string()),
        });
    }
    Ok(items)
}

/// 解析 FCL 单个控件的 `version.json`，返回 `(latest_version_code, author, description)`。
pub fn parse_fcl_version_latest(
    raw_json: &str,
) -> Result<(i64, Option<String>, Option<String>), String> {
    let v: Value =
        serde_json::from_str(raw_json).map_err(|e| format!("FCL version.json 解析失败：{e}"))?;
    let code = v
        .pointer("/latest/versionCode")
        .and_then(Value::as_i64)
        .ok_or_else(|| "FCL version.json 缺少 latest.versionCode".to_string())?;
    let author = v
        .get("author")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let desc = v
        .get("description")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    Ok((code, author, desc))
}

/// 解析 Prisma iOS `controls/index.json`（自动过滤手柄映射条目，仅保留触控布局）。
pub fn parse_prisma_index(raw_json: &str) -> Result<Vec<RemoteControlItem>, String> {
    let root: Value =
        serde_json::from_str(raw_json).map_err(|e| format!("Prisma 控件索引解析失败：{e}"))?;
    let arr = root
        .get("layouts")
        .and_then(Value::as_array)
        .ok_or_else(|| "Prisma 控件索引缺少 layouts 数组".to_string())?;
    let mut items = Vec::new();
    for entry in arr {
        let cat = entry
            .get("category")
            .and_then(Value::as_str)
            .unwrap_or("official");
        if cat == "gamepad" {
            continue;
        }
        let Some(file) = entry.get("file").and_then(Value::as_str) else {
            continue;
        };
        let raw_id = entry
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or(file)
            .trim();
        let name = entry
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(raw_id)
            .trim()
            .to_string();
        let author = entry
            .get("author")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let desc = entry
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let mut tags = vec!["iOS".into(), "Prisma 仓库".into()];
        if let Some(ver) = entry.get("version").and_then(Value::as_str) {
            tags.push(format!("v{ver}"));
        }
        let file_clean = file.trim_start_matches('/');
        items.push(RemoteControlItem {
            id: format!("prisma-{raw_id}"),
            source: "prisma".into(),
            source_label: "Prisma iOS".into(),
            name,
            author,
            description: desc,
            tags,
            download_url: Some(format!("{PRISMA_CONTROLS_BASE}/{file_clean}")),
            version_json_url: None,
            repo_id: None,
        });
    }
    Ok(items)
}

/// 获取全网启动器控件仓库目录（支持按 `source_filter`: `all` / `fcl` / `prisma` / `pojav` / `zl2` 过滤）。
pub async fn fetch_repo_catalog(
    source_filter: Option<&str>,
) -> Result<Vec<RemoteControlItem>, String> {
    let filter = source_filter
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "all")
        .map(str::to_ascii_lowercase);

    let want = |src: &str| filter.as_deref().map_or(true, |f| f == src);

    let client = build_client()?;
    let mut out: Vec<RemoteControlItem> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut push_unique = |item: RemoteControlItem| {
        if seen.insert(item.id.clone()) {
            out.push(item);
        }
    };

    // 先放入内置直链精品控件（Prisma / Pojav / ZL2 / FCL Default）
    for item in builtin_direct_items() {
        if want(&item.source) {
            push_unique(item);
        }
    }

    let mut errors = Vec::new();

    if want("prisma") {
        match mirror::get_text(&client, PRISMA_INDEX_URL).await {
            Ok(txt) => match parse_prisma_index(&txt) {
                Ok(items) => {
                    for it in items {
                        push_unique(it);
                    }
                }
                Err(e) => errors.push(e),
            },
            Err(e) => errors.push(format!("Prisma 仓库拉取失败：{e}")),
        }
    }

    if want("fcl") {
        match mirror::get_text(&client, FCL_INDEX_URL).await {
            Ok(txt) => match parse_fcl_index(&txt) {
                Ok(items) => {
                    for it in items {
                        push_unique(it);
                    }
                }
                Err(e) => errors.push(e),
            },
            Err(e) => errors.push(format!("FCL 仓库拉取失败：{e}")),
        }
    }

    if out.is_empty() && !errors.is_empty() {
        return Err(errors.join("；"));
    }

    Ok(out)
}

/// 下载并无损转换一个远端控件条目，自动落盘到 Quartz 控件库（可选立即设为启用）。
pub async fn download_and_import_remote_control(
    item: &RemoteControlItem,
    id_override: Option<&str>,
    name_override: Option<&str>,
    activate: bool,
) -> Result<RemoteControlDownloadResult, String> {
    let client = build_client()?;
    let mut resolved_item = item.clone();

    let download_url = if let Some(url) = item
        .download_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        url.to_string()
    } else if let (Some(vurl), Some(rid)) = (
        item.version_json_url.as_deref(),
        item.repo_id.as_deref().map(str::trim).filter(|s| !s.is_empty()),
    ) {
        let vtext = mirror::get_text(&client, vurl)
            .await
            .map_err(|e| format!("获取控件版本信息失败：{e}"))?;
        let (code, author, desc) = parse_fcl_version_latest(&vtext)?;
        if resolved_item.author.is_none() {
            resolved_item.author = author;
        }
        if resolved_item.description.is_empty() {
            if let Some(d) = desc {
                resolved_item.description = d;
            }
        }
        let u = format!("{FCL_REPO_BASE}/{rid}/versions/{code}.json");
        resolved_item.download_url = Some(u.clone());
        u
    } else {
        return Err(format!("控件「{}」缺少可用下载地址", item.name));
    };

    let raw_json = mirror::get_text(&client, &download_url)
        .await
        .map_err(|e| format!("下载控件 JSON 失败：{e}"))?;
    let raw_bytes = raw_json.len();

    let target_id = id_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&resolved_item.id);
    let target_name = name_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&resolved_item.name);

    let report = import_any_layout(&raw_json, Some(target_id), Some(target_name))?;
    write_layout(&report.layout)?;
    if activate {
        set_active_layout(&report.layout.id)?;
    }

    Ok(RemoteControlDownloadResult {
        item: resolved_item,
        report,
        raw_bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fcl_index_and_version_json() {
        let index_sample = r#"[
          {"id":"00000000","lang":"all","name":"Default","introduction":"Default controller","device":[0,1,2],"categories":[1]},
          {"id":"a90a5e03","lang":"zh_CN","name":"MBE键位（基岩版触控）","introduction":"仿MCBE UI","device":[0],"categories":[1,3]}
        ]"#;
        let items = parse_fcl_index(index_sample).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].id, "fcl-00000000");
        assert!(items[0].download_url.is_some());
        assert_eq!(items[1].id, "fcl-a90a5e03");
        assert!(items[1].download_url.is_none());
        assert_eq!(
            items[1].version_json_url.as_deref(),
            Some("https://raw.githubusercontent.com/FCL-Team/FCL-Controllers/main/repo_json/a90a5e03/version.json")
        );
        assert!(items[1].tags.contains(&"中文".to_string()));
        assert!(items[1].tags.contains(&"类基岩/触控".to_string()));

        let ver_sample = r#"{"author":"阿peng","description":"MCBE触控","latest":{"versionCode":24,"versionName":"1.9.6"}}"#;
        let (code, author, desc) = parse_fcl_version_latest(ver_sample).unwrap();
        assert_eq!(code, 24);
        assert_eq!(author.as_deref(), Some("阿peng"));
        assert_eq!(desc.as_deref(), Some("MCBE触控"));
    }

    #[test]
    fn parses_prisma_index_skips_gamepads() {
        let sample = r#"{
          "version": 1,
          "layouts": [
            {"id":"classic","name":"经典布局","author":"Prisma Team","description":"完整布局","file":"layouts/classic.json","version":"7","category":"official"},
            {"name":"默认手柄","author":"Prisma Team","description":"Xbox","file":"gamepads/gamepad_default.json","category":"gamepad"}
          ]
        }"#;
        let items = parse_prisma_index(sample).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "prisma-classic");
        assert_eq!(
            items[0].download_url.as_deref(),
            Some("https://raw.githubusercontent.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/main/controls/layouts/classic.json")
        );
    }
}
