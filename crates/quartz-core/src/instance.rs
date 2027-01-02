//! 实例体系：隔离的游戏目录 + 共享的全局仓库（assets / libraries / runtimes）。
//!
//! 目录布局（全局根 root/）：
//! ```text
//! root/
//! ├── instances/<id>/{saves,mods,resourcepacks,shaderpacks,config,logs,crash-reports}
//! ├── assets/{indexes,objects}
//! ├── libraries/
//! ├── versions/<id>/
//! ├── runtimes/<os>/<arch>/<jvm-major>/
//! └── renderpacks/
//! ```
//! 游戏以 `--gameDir instances/<id>` 运行；类路径与资产目录指向全局仓库，
//! 避免多实例重复占盘。instances.json 与 root 元数据由本模块读写。

use crate::error::Result;
use crate::rules::RuntimeCtx;
use serde::{Deserialize, Serialize};
use sha1::Digest as _;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LoaderSpec {
    Fabric { loader_version: String },
    Quilt { loader_version: String },
    NeoForge { version: String },
    Forge { version: String },
    OptiFine { version: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Instance {
    pub id: String,
    pub name: String,
    pub mc_version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loader: Option<LoaderSpec>,
    pub java_major: u32,
    /// 为空表示按全局 runtimes 目录解析。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub java_path: Option<PathBuf>,
    pub memory_mb: u32,
    /// 渲染器 pack id（见 renderbus），空表示自动选择。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub renderer: Option<String>,
    pub created_at: String,
}

/// 新建实例的输入。
#[derive(Debug, Clone)]
pub struct CreateInstance {
    pub id: String,
    pub name: String,
    pub mc_version: String,
    pub loader: Option<LoaderSpec>,
    pub java_major: u32,
    pub memory_mb: u32,
}

pub struct InstanceStore {
    /// 启动器全局根目录。
    root: PathBuf,
}

impl InstanceStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 行业标准 Version = Instance：实例目录即 `<mc_dir>/versions/`。
    pub fn instances_dir(&self) -> PathBuf {
        self.versions_root()
    }

    /// 实例元数据索引文件：`<mc_dir>/quartz-instances.json`（不污染 `versions/` 且消除 `instances/instances/` 嵌套）。
    pub fn index_file(&self) -> PathBuf {
        self.root.join("quartz-instances.json")
    }

    /// 单个实例目录：`<mc_dir>/versions/<id>/`（与 FCL / ZL2 / PCL2 / HMCL 完全一致）。
    pub fn instance_dir(&self, id: &str) -> PathBuf {
        self.versions_root().join(id)
    }

    pub fn assets_root(&self) -> PathBuf {
        self.root.join("assets")
    }

    pub fn libraries_root(&self) -> PathBuf {
        self.root.join("libraries")
    }

    pub fn versions_root(&self) -> PathBuf {
        self.root.join("versions")
    }

    pub fn runtimes_root(&self) -> PathBuf {
        self.root.join("runtimes")
    }

    pub fn renderpacks_root(&self) -> PathBuf {
        self.root.join("renderpacks")
    }

    /// 读取实例列表；新索引不存在时自动回退读取旧路径 `instances/instances.json` 与双层嵌套路径。
    pub fn load(&self) -> Result<Vec<Instance>> {
        let path = self.index_file();
        let read_path = if path.is_file() {
            path
        } else {
            let legacy_single = self.root.join("instances").join("instances.json");
            let legacy_double = self
                .root
                .join("instances")
                .join("instances")
                .join("instances.json");
            if legacy_double.is_file() {
                legacy_double
            } else if legacy_single.is_file() {
                legacy_single
            } else {
                return Ok(Vec::new());
            }
        };
        let text = std::fs::read_to_string(&read_path)?;
        Ok(serde_json::from_str(&text)?)
    }

    fn save(&self, instances: &[Instance]) -> Result<()> {
        if let Some(parent) = self.index_file().parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(instances)?;
        let tmp = self.index_file().with_extension("json.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, self.index_file())?;
        Ok(())
    }

    /// 创建实例目录并登记。目录不存在则创建；id 重复报错。
    pub fn create(&self, input: CreateInstance) -> Result<Instance> {
        let mut instances = self.load()?;
        if instances.iter().any(|i| i.id == input.id) {
            return Err(crate::error::Error::Other(format!(
                "instance id already exists: {}",
                input.id
            )));
        }
        // 按需建目录（与 FCL / ZL2 / PCL2 / 官方启动器保持一致）：
        // 仅确保 versions/<id>/ 根目录存在，不在未隔离时预建 7 个空文件夹污染版本目录。
        let dir = self.instance_dir(&input.id);
        std::fs::create_dir_all(&dir)?;
        let inst = Instance {
            id: input.id,
            name: input.name,
            mc_version: input.mc_version,
            loader: input.loader,
            java_major: input.java_major,
            java_path: None,
            memory_mb: input.memory_mb,
            renderer: None,
            created_at: iso_now(),
        };
        instances.push(inst.clone());
        self.save(&instances)?;
        Ok(inst)
    }

    /// 仅删除 `quartz-instances.json` 中的实例登记记录，不触碰磁盘版本目录。
    /// 供带 `inheritsFrom` 基版本保护的删除流程先删记录、再按引用计数决定是否物理清理目录。
    pub fn delete_record_only(&self, id: &str) -> Result<bool> {
        let mut instances = self.load()?;
        let before = instances.len();
        instances.retain(|i| i.id != id);
        if instances.len() == before {
            return Ok(false);
        }
        self.save(&instances)?;
        Ok(true)
    }

    /// 删除实例目录与登记。
    pub fn delete(&self, id: &str) -> Result<bool> {
        if !self.delete_record_only(id)? {
            return Ok(false);
        }
        let dir = self.instance_dir(id);
        if dir.exists() {
            std::fs::remove_dir_all(dir)?;
        }
        Ok(true)
    }

    /// 修改实例字段（渲染器 / 内存 / loader 等），原子写回索引。
    pub fn update(&self, id: &str, patch: impl FnOnce(&mut Instance)) -> Result<Instance> {
        let mut instances = self.load()?;
        let inst = instances
            .iter_mut()
            .find(|i| i.id == id)
            .ok_or_else(|| crate::error::Error::Other(format!("实例不存在：{id}")))?;
        patch(inst);
        let updated = inst.clone();
        self.save(&instances)?;
        Ok(updated)
    }

    /// 按 id 查找实例（不存在返回 None）。
    pub fn get(&self, id: &str) -> Result<Option<Instance>> {
        Ok(self.load()?.into_iter().find(|i| i.id == id))
    }

    /// 复制实例（FCL「复制实例」/ 参照实现「复制版本」同款）：克隆登记并递归复制实例目录。
    /// 返回新实例。id 冲突 / 原实例不存在报错。
    pub fn duplicate(&self, id: &str, new_id: &str, new_name: &str) -> Result<Instance> {
        let src = self
            .get(id)?
            .ok_or_else(|| crate::error::Error::Other(format!("实例不存在：{id}")))?;
        let inst = self.create(CreateInstance {
            id: new_id.to_string(),
            name: new_name.to_string(),
            mc_version: src.mc_version.clone(),
            loader: src.loader.clone(),
            java_major: src.java_major,
            memory_mb: src.memory_mb,
        })?;
        self.update(new_id, |i| {
            i.renderer = src.renderer.clone();
        })?;
        let src_dir = self.instance_dir(id);
        let dst_dir = self.instance_dir(new_id);
        if src_dir.exists() {
            copy_dir_recursive(&src_dir, &dst_dir)?;
            if new_id != id {
                // FCL / HMCL / PCL2 / ZL2 规范：副本目录内的 <id>.jar / <id>.json / <id>-natives
                // 必须同步重命名为 <new_id>.*，并把版本 JSON 顶层 "id" 改写为 new_id，避免撞 ID。
                let old_jar = dst_dir.join(format!("{id}.jar"));
                let new_jar = dst_dir.join(format!("{new_id}.jar"));
                if old_jar.is_file() && !new_jar.exists() {
                    std::fs::rename(&old_jar, &new_jar)?;
                }
                let old_natives = dst_dir.join(format!("{id}-natives"));
                let new_natives = dst_dir.join(format!("{new_id}-natives"));
                if old_natives.is_dir() && !new_natives.exists() {
                    std::fs::rename(&old_natives, &new_natives)?;
                }
                let old_json = dst_dir.join(format!("{id}.json"));
                let new_json = dst_dir.join(format!("{new_id}.json"));
                if old_json.is_file() {
                    if let Ok(raw) = std::fs::read_to_string(&old_json) {
                        if let Ok(mut v) = serde_json::from_str::<serde_json::Value>(&raw) {
                            if let Some(obj) = v.as_object_mut() {
                                obj.insert(
                                    "id".to_string(),
                                    serde_json::Value::String(new_id.to_string()),
                                );
                            }
                            if let Ok(out) = serde_json::to_string_pretty(&v) {
                                std::fs::write(&new_json, out)?;
                                let _ = std::fs::remove_file(&old_json);
                            }
                        } else if !new_json.exists() {
                            std::fs::rename(&old_json, &new_json)?;
                        }
                    }
                }
            }
        }
        Ok(inst)
    }
}

/// 目录递归复制（复制实例用；符号链接按普通文件拷贝，避免逃逸）。
fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<()> {
    std::fs::create_dir_all(dst)?;
    for e in std::fs::read_dir(src)? {
        let e = e?;
        let from = e.path();
        let to = dst.join(e.file_name());
        if from.is_dir() {
            copy_dir_recursive(&from, &to)?;
        } else {
            std::fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

/// 返回 ISO8601/UTC 风格时间戳（秒精度）。
/// 不引入时间库：UNIX epoch + 手工格式化（YYYY-MM-DDTHH:MM:SSZ）。
pub fn iso_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    // civil_from_days（Howard Hinnant 算法）
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if mo <= 2 { y + 1 } else { y };
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{m:02}:{s:02}Z")
}

// ---------------------------------------------------------------------------
// 标准目录布局安装（蓝图第三节下载链路：与官方 .minecraft 互通）
//
// 链路：① version_manifest_v2 -> ② 版本 JSON（SHA-1 校验并落盘）
//      -> ③ client jar -> ④ libraries（rules 过滤 os=linux + natives 分类器）
//      -> ⑤ assetIndex + objects（resources.download.minecraft.net）
// 全部经 download::execute：8 并发、每文件 SHA-1 校验、失败重试 3 次、
// 已存在且校验通过自动跳过（可安全重试）。
// ---------------------------------------------------------------------------

/// 下载进度事件（壳层直接转发到 WebView `download://progress`）。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadProgress {
    /// manifest | version-json | client | libraries | asset-index | assets | done | error
    pub stage: String,
    /// 已完成字节（含跳过）。
    pub current: u64,
    /// 计划总字节。
    pub total: u64,
    pub percent: f64,
    /// 当前文件（任务标签）。
    pub file: String,
    pub done: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// 下载并发数（v0.2.42 起为自动/设置档兜底值：实际并发 =
/// settings::effective_download_concurrency()，设置未配置时按 CPU 核数自动）。
pub const DOWNLOAD_CONCURRENCY: usize = 8;

/// 生效并发（设置线程数 / 自动档），两处 execute 调用共用。
fn effective_concurrency() -> usize {
    crate::settings::effective_download_concurrency()
}

/// 标准布局安装的规则上下文：Android/桌面按 linux 处理（Mojang 清单没有
/// android 条目），arch 沿用 host（arm64 / x86_64）。
///
/// iOS 必须按 **osx** 规则评估：Mojang 的 `ca.weblite:java-objc-bridge`
/// 只挂在 osx 条目下；若继续用 linux，MacosUtil 会在 setWindowColorSpace
/// 时 ClassNotFound（launch-1797008412 实锤）。arch 固定 arm64。
pub fn standard_rules_ctx() -> RuntimeCtx {
    #[cfg(target_os = "ios")]
    {
        RuntimeCtx::new("osx", "arm64")
    }
    #[cfg(not(target_os = "ios"))]
    {
        RuntimeCtx::new("linux", crate::host_arch())
    }
}

fn download_progress(
    stage: &str,
    file: &str,
    current: u64,
    total: u64,
    done: bool,
    error: Option<String>,
) -> DownloadProgress {
    let percent = if total > 0 && !done {
        ((current as f64 / total as f64) * 100.0).clamp(0.0, 100.0)
    } else if done {
        100.0
    } else {
        0.0
    };
    DownloadProgress {
        stage: stage.to_string(),
        current,
        total,
        percent,
        file: file.to_string(),
        done,
        error,
    }
}

fn label_stage(label: &str) -> &'static str {
    if label.starts_with("client:") {
        "client"
    } else if label.starts_with("lib:") || label.starts_with("native:") {
        "libraries"
    } else if label.starts_with("asset-index:") {
        "asset-index"
    } else if label.starts_with("asset:") {
        "assets"
    } else {
        "prepare"
    }
}

async fn send_progress(tx: &tokio::sync::mpsc::Sender<DownloadProgress>, ev: DownloadProgress) {
    let _ = tx.send(ev).await;
}

/// 拉取文本并做可选 SHA-1 校验（镜像回退由 mirror 模块负责）。
async fn fetch_text_verified(
    client: &reqwest::Client,
    url: &str,
    sha1: Option<&str>,
) -> Result<String> {
    let bytes = crate::mirror::get_bytes(client, url).await?;
    if let Some(expect) = sha1 {
        let spec = crate::download::HashSpec::sha1(expect);
        if !spec.matches(&bytes) {
            let got = hex::encode(sha1::Sha1::digest(&bytes));
            return Err(crate::error::Error::ShaMismatch(
                url.to_string(),
                expect.to_string(),
                got,
            ));
        }
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// 按标准目录布局完整安装一个版本。进度经 mpsc 通道上报。
///
/// 幂等：重复调用会跳过已存在且哈希正确的文件，可直接用于失败重试。
pub async fn install_standard(
    client: &reqwest::Client,
    version_id: &str,
    progress: tokio::sync::mpsc::Sender<DownloadProgress>,
) -> Result<()> {
    // v0.2.66：安装是启动器一级事件，开始/成败全量入事件日志。
    crate::eventlog::event("INST", &format!("开始安装原版版本：{version_id}"));
    match install_standard_inner(client, version_id, &progress).await {
        Ok(()) => {
            crate::eventlog::event("INST", &format!("原版版本安装完成：{version_id}"));
            Ok(())
        }
        Err(e) => {
            crate::eventlog::error("INST", &format!("原版版本安装失败：{version_id} —— {e}"));
            Err(e)
        }
    }
}

async fn install_standard_inner(
    client: &reqwest::Client,
    version_id: &str,
    progress: &tokio::sync::mpsc::Sender<DownloadProgress>,
) -> Result<()> {
    crate::paths::ensure_layout()?;

    // ① 版本清单
    send_progress(
        progress,
        download_progress("manifest", "version_manifest_v2.json", 0, 0, false, None),
    )
    .await;
    let manifest = crate::meta::fetch_version_manifest(client).await?;
    let entry = manifest
        .find(version_id)
        .cloned()
        .ok_or_else(|| crate::error::Error::Other(format!("版本清单中未找到版本：{version_id}")))?;

    // ② 版本 JSON（SHA-1 校验） -> versions/<v>/<v>.json
    send_progress(
        progress,
        download_progress(
            "version-json",
            &format!("{version_id}.json"),
            0,
            0,
            false,
            None,
        ),
    )
    .await;
    let vj_path = crate::paths::version_json(version_id);
    let json_text = match tokio::fs::read_to_string(&vj_path).await {
        Ok(local) if crate::download::HashSpec::sha1(&entry.sha1).matches(local.as_bytes()) => {
            local
        }
        _ => {
            let fetched = fetch_text_verified(client, &entry.url, Some(&entry.sha1)).await?;
            let vdir = crate::paths::version_dir(version_id);
            tokio::fs::create_dir_all(&vdir).await?;
            tokio::fs::write(&vj_path, &fetched).await?;
            fetched
        }
    };
    let version: crate::model::VersionJson = serde_json::from_str(&json_text)?;

    // ③④ 任务收集：client jar / libraries / natives（os=linux 规则过滤）
    let ctx = standard_rules_ctx();
    let libs_root = crate::paths::libraries_dir();
    let mut tasks: Vec<crate::download::DownloadTask> = Vec::new();
    let mut seen_dest = std::collections::BTreeSet::new();

    let client_task = crate::meta::client_jar_task(&version, &crate::paths::versions_dir())
        .ok_or_else(|| {
            crate::error::Error::Other(format!("版本 {version_id} 缺少 client 下载信息"))
        })?;
    seen_dest.insert(client_task.dest.clone());
    tasks.push(client_task);

    for task in crate::meta::collect_library_tasks(&version, &ctx, &libs_root)
        .into_iter()
        .chain(crate::meta::collect_native_tasks(
            &version, &ctx, &libs_root,
        ))
    {
        if seen_dest.insert(task.dest.clone()) {
            tasks.push(task);
        }
    }

    // ⑤ 资源索引 + 对象（先取索引内容再展开，保证进度百分比的总字节一次性已知）
    if let Some(idx) = &version.asset_index {
        send_progress(
            progress,
            download_progress(
                "asset-index",
                &format!("{}.json", idx.id),
                0,
                0,
                false,
                None,
            ),
        )
        .await;
        let idx_path = crate::paths::asset_index_file(&idx.id);
        let index_text = match tokio::fs::read_to_string(&idx_path).await {
            Ok(local)
                if match &idx.sha1 {
                    Some(exp) => crate::download::HashSpec::sha1(exp).matches(local.as_bytes()),
                    None => !local.is_empty(),
                } =>
            {
                local
            }
            _ => {
                let fetched = fetch_text_verified(client, &idx.url, idx.sha1.as_deref()).await?;
                tokio::fs::create_dir_all(crate::paths::asset_indexes_dir()).await?;
                tokio::fs::write(&idx_path, &fetched).await?;
                fetched
            }
        };
        // v0.2.43 修复：资产对象必须落 assets_dir()（.minecraft/assets/objects）。
        // 此前误传 minecraft_dir()，对象全下到 .minecraft/objects，与校验/运行参数
        // 指向的 .minecraft/assets/objects 不一致 → 首次启动时 count_missing_assets
        // 全量判缺失、把整个 assets 再下载一遍（用户实测「下载完成还要再下一遍」）。
        for task in crate::meta::expand_asset_index(&index_text, &crate::paths::assets_dir())? {
            if seen_dest.insert(task.dest.clone()) {
                tasks.push(task);
            }
        }
    }

    // 存储空间前置检查：只统计真正缺失的任务（重试时已存在文件不计入需求），
    // 外加 64MB 对齐/临时副本余量。空间不足在此给出可行动报错，
    // 而不是下到一半 ENOSPC（os error 28）。
    let pending: u64 = tasks
        .iter()
        .filter(|t| !t.dest.exists())
        .filter_map(|t| t.size)
        .sum();
    if pending > 0 {
        let need = pending + 64 * 1024 * 1024;
        crate::space::ensure_free(
            &crate::paths::minecraft_dir(),
            need,
            &format!(
                "下载 {version_id}（约 {}）",
                crate::space::human_bytes(pending)
            ),
        )
        .map_err(crate::error::Error::Other)?;
    }

    // ⑥ 并行下载（共享执行器，进度换算与失败聚合一致）
    execute_download_plan(tasks, progress).await?;
    if let Some(idx) = &version.asset_index {
        let total_assets = crate::paths::asset_index_file(&idx.id);
        if let Ok(text) = std::fs::read_to_string(&total_assets) {
            if let Ok(list) = crate::meta::expand_asset_index(&text, &crate::paths::assets_dir()) {
                write_asset_verified_stamp(&idx.id, list.len() as u64);
            }
        }
    }
    Ok(())
}

/// 共享下载执行器：settings 生效并发（v0.2.66 自动数百量级）、SHA-1 校验、
/// 断点跳过、失败聚合与进度上报。
/// install_standard 与 install_loader 共用，保证两类安装的进度语义一致。
pub async fn execute_download_plan(
    tasks: Vec<crate::download::DownloadTask>,
    progress: &tokio::sync::mpsc::Sender<DownloadProgress>,
) -> Result<()> {
    // 任务元数据：label -> (stage, size, dest)（供进度换算与跳过补算）
    let mut meta_by_label = std::collections::BTreeMap::new();
    for t in &tasks {
        meta_by_label.insert(
            t.label.clone(),
            (label_stage(&t.label), t.size.unwrap_or(0), t.dest.clone()),
        );
    }

    // ⑥ 并行下载：settings 生效并发（v0.2.66 自动数百量级）、单文件 3 次重试、
    //    SHA-1 校验、.qz-part 原子改名；事件通道 1024（高并发下不背压丢进度）。
    let (tx, mut rx) = tokio::sync::mpsc::channel::<crate::download::ProgressEvent>(1024);
    let plan = crate::download::DownloadPlan::new(tasks);
    let exec_client = crate::meta::http_client();
    let exec = tokio::spawn(async move {
        crate::download::execute(&plan, &exec_client, effective_concurrency(), tx).await
    });

    let total: u64 = {
        // plan 已被 move，从元数据聚合总字节
        meta_by_label.values().map(|(_, sz, _)| *sz).sum::<u64>()
    };

    let mut done_bytes: u64 = 0;
    let mut last_emit = std::time::Instant::now() - std::time::Duration::from_secs(1);
    let mut stage = "prepare".to_string();
    let mut file = String::new();
    let mut failure: Option<String> = None;

    async fn push_progress(
        tx: &tokio::sync::mpsc::Sender<DownloadProgress>,
        force: bool,
        stage: &str,
        file: &str,
        done_bytes: u64,
        total: u64,
        last_emit: &mut std::time::Instant,
    ) {
        let now = std::time::Instant::now();
        if !force && now.duration_since(*last_emit) < std::time::Duration::from_millis(150) {
            return;
        }
        *last_emit = now;
        send_progress(
            tx,
            download_progress(stage, file, done_bytes, total, false, None),
        )
        .await;
    }

    while let Some(ev) = rx.recv().await {
        match ev {
            crate::download::ProgressEvent::TaskStart { label } => {
                let mut stage_changed = false;
                if let Some((s, _, _)) = meta_by_label.get(&label) {
                    if stage != *s {
                        stage = s.to_string();
                        stage_changed = true;
                    }
                }
                file = label;
                push_progress(
                    progress,
                    stage_changed,
                    &stage,
                    &file,
                    done_bytes,
                    total,
                    &mut last_emit,
                )
                .await;
            }
            crate::download::ProgressEvent::TaskDone { bytes, .. } => {
                done_bytes += bytes;
                push_progress(
                    progress,
                    false,
                    &stage,
                    &file,
                    done_bytes,
                    total,
                    &mut last_emit,
                )
                .await;
            }
            crate::download::ProgressEvent::TaskSkipped { label } => {
                let size = match meta_by_label.get(&label) {
                    Some((_, sz, dest)) if *sz > 0 => *sz,
                    Some((_, _, dest)) => std::fs::metadata(dest).map(|m| m.len()).unwrap_or(0),
                    None => 0,
                };
                done_bytes += size;
                push_progress(
                    progress,
                    false,
                    &stage,
                    &file,
                    done_bytes,
                    total,
                    &mut last_emit,
                )
                .await;
            }
            crate::download::ProgressEvent::TaskFailed { label, error } => {
                failure = Some(format!("{label}: {error}"));
            }
        }
    }

    let summary = exec
        .await
        .map_err(|e| crate::error::Error::Other(format!("下载执行器崩溃：{e}")))??;
    if summary.failed > 0 || failure.is_some() {
        let detail = failure.unwrap_or_default();
        return Err(crate::error::Error::Other(format!(
            "部分文件下载失败（已自动重试 3 次）：{detail}"
        )));
    }

    send_progress(
        progress,
        download_progress("done", "", total, total, true, None),
    )
    .await;
    Ok(())
}

// ---------------------------------------------------------------------------
// Modloader 安装（Fabric / Quilt / Forge / NeoForge / OptiFine）
//
// 对标 FCL / 参照实现 的安装器编排：
// - Fabric / Quilt：官方 meta profile JSON（自带 inheritsFrom）直接落位为
//   版本 JSON，再下载其 libraries —— 纯 Rust，不需要跑 JVM 安装器；
// - Forge / NeoForge：下载官方 installer，用已装运行时 java 以
//   `--installClient` 无头模式安装（官方支持，写 versions/<id>/ 与 libraries）；
// - OptiFine：BMCLAPI 直装包 + 自生成 tweaker 版本 JSON（1.12- 完整支持；
//   1.13+ OptiFine 官方安装器需 GUI patch，暂不承诺）。
//
// 基版本缺失时自动先安装原版（install_standard 串联，进度同一通道）。
// ---------------------------------------------------------------------------

/// 从 profile JSON 提取版本 id（fabric meta 的 id 形如 fabric-loader-0.15.11-1.20.4）。
fn profile_version_id(text: &str) -> Result<String> {
    let v: serde_json::Value = serde_json::from_str(text)?;
    Ok(v.get("id")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_string())
}

/// Forge / NeoForge 安装器执行模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ForgeInstallerMode {
    /// 纯 Rust 零 JVM / 免 JIT 注入管线（默认，全世代字节精确支持）。
    #[default]
    Rust,
    /// 官方 JVM 安装器（直接调用官方 installer.jar + 本地 Java 运行时）。
    OfficialJvm,
}

/// loader 版本安装的统一入口（默认使用纯 Rust 安装器处理 Forge/NeoForge）。返回安装后的版本 id。
pub async fn install_loader(
    client: &reqwest::Client,
    mc_version: &str,
    spec: &LoaderSpec,
    progress: tokio::sync::mpsc::Sender<DownloadProgress>,
) -> Result<String> {
    install_loader_with_mode(client, mc_version, spec, ForgeInstallerMode::Rust, progress).await
}

/// loader 版本安装入口（允许显式指定 Forge/NeoForge 使用 Rust 安装器或官方 JVM 安装器）。
pub async fn install_loader_with_mode(
    client: &reqwest::Client,
    mc_version: &str,
    spec: &LoaderSpec,
    forge_mode: ForgeInstallerMode,
    progress: tokio::sync::mpsc::Sender<DownloadProgress>,
) -> Result<String> {
    // v0.2.66：加载器安装（Fabric/Quilt/Forge/NeoForge/OptiFine）入事件日志。
    crate::eventlog::event(
        "INST",
        &format!("开始安装加载器：{spec:?} @ {mc_version}（mode={forge_mode:?}）"),
    );
    match install_loader_inner(client, mc_version, spec, forge_mode, progress).await {
        Ok(id) => {
            crate::eventlog::event(
                "INST",
                &format!("加载器安装完成：{id}（基于 {mc_version}）"),
            );
            Ok(id)
        }
        Err(e) => {
            crate::eventlog::error(
                "INST",
                &format!("加载器安装失败：{spec:?} @ {mc_version} —— {e}"),
            );
            Err(e)
        }
    }
}

async fn install_loader_inner(
    client: &reqwest::Client,
    mc_version: &str,
    spec: &LoaderSpec,
    forge_mode: ForgeInstallerMode,
    progress: tokio::sync::mpsc::Sender<DownloadProgress>,
) -> Result<String> {
    crate::paths::ensure_layout()?;

    match spec {
        LoaderSpec::Fabric { loader_version } | LoaderSpec::Quilt { loader_version } => {
            install_meta_loader(client, mc_version, spec, loader_version, progress).await
        }
        LoaderSpec::Forge { version } => {
            install_forge_like(
                client,
                mc_version,
                &crate::modkit::loaders::forge_installer_url(mc_version, version),
                forge_mode,
                progress,
            )
            .await
        }
        LoaderSpec::NeoForge { version } => {
            install_forge_like(
                client,
                mc_version,
                &crate::modkit::loaders::neoforge_installer_url(version),
                forge_mode,
                progress,
            )
            .await
        }
        LoaderSpec::OptiFine { version } => {
            install_optifine(client, mc_version, version, progress).await
        }
    }
}

/// Fabric / Quilt：profile JSON 落位 + 库下载。
async fn install_meta_loader(
    client: &reqwest::Client,
    mc_version: &str,
    spec: &LoaderSpec,
    loader_version: &str,
    progress: tokio::sync::mpsc::Sender<DownloadProgress>,
) -> Result<String> {
    // ① 基版本必须就绪（缺则串联安装原版，进度同一通道）
    if !crate::paths::version_json(mc_version).exists() {
        send_progress(
            &progress,
            download_progress(
                "prepare",
                &format!("基版本 {mc_version} 未安装，自动先安装"),
                0,
                0,
                false,
                None,
            ),
        )
        .await;
        install_standard(client, mc_version, progress.clone()).await?;
    }

    // ② profile JSON
    let text = match spec {
        LoaderSpec::Fabric { .. } => {
            crate::modkit::loaders::fabric_profile_json(mc_version, loader_version).await?
        }
        LoaderSpec::Quilt { .. } => {
            crate::modkit::loaders::quilt_profile_json(mc_version, loader_version).await?
        }
        _ => unreachable!("install_meta_loader 只处理 Fabric/Quilt"),
    };
    let vid = profile_version_id(&text)?;
    if vid.is_empty() {
        return Err(crate::error::Error::Other(
            "loader profile 缺少 id，无法确定版本目录".into(),
        ));
    }
    send_progress(
        &progress,
        download_progress("loader-json", &format!("{vid}.json"), 0, 0, false, None),
    )
    .await;
    let profile: crate::model::VersionJson = serde_json::from_str(&text)?;
    let vdir = crate::paths::version_dir(&vid);
    tokio::fs::create_dir_all(&vdir).await?;
    tokio::fs::write(crate::paths::version_json(&vid), &text).await?;

    // ③ 库任务（继承版本只装自身库；client jar / assets 由基版本提供）
    let ctx = standard_rules_ctx();
    let libs_root = crate::paths::libraries_dir();
    let tasks = meta_tasks(&profile, &ctx, &libs_root);
    // 空任务集也要走执行器（保持 done 事件一致性）
    execute_download_plan(tasks, &progress).await?;
    Ok(vid)
}

/// 汇集一个版本定义的库 + natives 下载任务（去重）。
fn meta_tasks(
    version: &crate::model::VersionJson,
    ctx: &crate::rules::RuntimeCtx,
    libs_root: &std::path::Path,
) -> Vec<crate::download::DownloadTask> {
    let mut tasks: Vec<crate::download::DownloadTask> = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for task in crate::meta::collect_library_tasks(version, ctx, libs_root)
        .into_iter()
        .chain(crate::meta::collect_native_tasks(version, ctx, libs_root))
    {
        if seen.insert(task.dest.clone()) {
            tasks.push(task);
        }
    }
    tasks
}

/// Forge / NeoForge：支持「纯 Rust 免 JIT 安装器」与「官方 JVM 安装器」双模式。
/// 安装完成后写入 versions/<id>/ 与 libraries/（与标准布局一致）。
async fn install_forge_like(
    client: &reqwest::Client,
    mc_version: &str,
    installer_url: &str,
    mode: ForgeInstallerMode,
    progress: tokio::sync::mpsc::Sender<DownloadProgress>,
) -> Result<String> {
    // ① 基版本必须就绪
    if !crate::paths::version_json(mc_version).exists() {
        send_progress(
            &progress,
            download_progress(
                "prepare",
                &format!("基版本 {mc_version} 未安装，自动先安装"),
                0,
                0,
                false,
                None,
            ),
        )
        .await;
        install_standard(client, mc_version, progress.clone()).await?;
    }

    // ② 计算基版本所需的 Java 主版本号；仅官方 JVM 模式强制前置校验 JRE
    let base = crate::meta::load_version(mc_version)?;
    let major = crate::runtime::normalize_java_major(
        base.java_version
            .as_ref()
            .map(|j| j.major_version)
            .unwrap_or(8),
    );
    let has_jre = crate::runtime::is_installed(major);
    if mode == ForgeInstallerMode::OfficialJvm && !has_jre {
        return Err(crate::error::Error::MissingConfig(format!(
            "使用官方 JVM 安装器需要运行时 JRE {major}，请先在「设置 → 运行时」下载，或改用 Rust 安装器（免 JVM）"
        )));
    }

    // ③ 下载 installer jar
    send_progress(
        &progress,
        download_progress("loader-installer", "installer.jar", 0, 0, false, None),
    )
    .await;
    let mut resp = crate::mirror::get_stream(client, installer_url).await?;
    let mut data: Vec<u8> = Vec::new();
    while let Some(chunk) = crate::mirror::next_chunk(&mut resp).await? {
        data.extend_from_slice(&chunk);
    }
    if data.is_empty() {
        return Err(crate::error::Error::Other(format!(
            "installer 下载为空：{installer_url}"
        )));
    }
    let mc_dir = crate::paths::minecraft_dir();

    // ④ Rust 安装器模式：100% 纯 Rust 零 JVM / 免 JIT 注入管线（全世代字节精确兼容）
    if mode == ForgeInstallerMode::Rust {
        send_progress(
            &progress,
            download_progress("loader-inject", "纯 Rust 免 JIT 安装器执行中", 0, 0, false, None),
        )
        .await;
        match crate::modkit::forge_native::run_forge_installer_with_strategy(
            client,
            &data,
            &mc_dir,
            crate::modkit::forge_native::RenameStrategy::PureRust,
            true,
        )
        .await
        {
            Ok(report) => {
                let vid = report.version_id;
                // 补齐 version.json 声明的运行期依赖库（走 Quartz 并发镜像下载器）
                if let Ok(vjson_text) = std::fs::read_to_string(crate::paths::version_json(&vid)) {
                    if let Ok(profile) =
                        serde_json::from_str::<crate::model::VersionJson>(&vjson_text)
                    {
                        let ctx = standard_rules_ctx();
                        let libs_root = crate::paths::libraries_dir();
                        let tasks = meta_tasks(&profile, &ctx, &libs_root);
                        execute_download_plan(tasks, &progress).await?;
                    }
                }
                send_progress(&progress, download_progress("done", &vid, 1, 1, true, None)).await;
                return Ok(vid);
            }
            Err(pure_err) => {
                if !has_jre {
                    return Err(pure_err);
                }
                crate::eventlog::event(
                    "INST",
                    &format!("纯 Rust 安装器遇到未支持格式，自动回退到官方 JVM 安装器：{pure_err}"),
                );
            }
        }
    }

    // ⑤ 官方 JVM 安装器模式（或 Rust 遇未知格式时的自动兜底）
    let tmp = std::env::temp_dir().join(format!("qz-loader-installer-{}.jar", std::process::id()));
    std::fs::write(&tmp, &data)?;
    let java = crate::runtime::java_bin(major);
    send_progress(
        &progress,
        download_progress("loader-inject", "官方 JVM 安装器执行中", 0, 0, false, None),
    )
    .await;
    let versions_before = list_dir_names(&crate::paths::versions_dir());
    let tmp2 = tmp.clone();
    let output = tokio::task::spawn_blocking(move || {
        let mut cmd = std::process::Command::new(java);
        #[cfg(any(target_os = "android", target_os = "ios"))]
        cmd.arg("-Xint");
        cmd.arg("-jar")
            .arg(&tmp2)
            .arg("--installClient")
            .arg(&mc_dir)
            .output()
    })
    .await
    .map_err(|e| crate::error::Error::Other(format!("installer 任务失败：{e}")))??;

    let _ = std::fs::remove_file(&tmp);
    if !output.status.success() {
        let tail: String = String::from_utf8_lossy(&output.stderr)
            .lines()
            .rev()
            .take(12)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n");
        return Err(crate::error::Error::Other(format!(
            "installer 退出码 {}：{}",
            output.status.code().unwrap_or(-1),
            tail
        )));
    }

    // ⑥ diff 得到新版本 id（installer 命名规则随版本变化，以实盘结果为准）
    let versions_after = list_dir_names(&crate::paths::versions_dir());
    let added: Vec<String> = versions_after
        .iter()
        .filter(|v| !versions_before.contains(v))
        .cloned()
        .collect();
    let vid = match added.len() {
        1 => added[0].clone(),
        _ => {
            return Err(crate::error::Error::Other(
                "installer 未写入新版本目录（退出成功但无新增版本），可能是不兼容的 Forge/NeoForge 组合".to_string(),
            ))
        }
    };
    send_progress(&progress, download_progress("done", &vid, 1, 1, true, None)).await;
    Ok(vid)
}

/// OptiFine：BMCLAPI 直装 jar 落到本地库 + 生成 tweaker 版本 JSON。
/// 1.8-1.12.2 走 LaunchWrapper tweaker（minecraftArguments 追加 --tweakClass）；
/// 1.13+ OptiFine 官方改为 installer patch 模型，本路径不承诺，报可行动错误。
async fn install_optifine(
    client: &reqwest::Client,
    mc_version: &str,
    of_version: &str,
    progress: tokio::sync::mpsc::Sender<DownloadProgress>,
) -> Result<String> {
    // 解析 of_version 形如 "HD U I6"（3 段）或 "HD I6"（2 段）。
    // BMCLAPI 条目 type / patch 由 list_optifine_versions 提供。

    // 基版本必须就绪
    if !crate::paths::version_json(mc_version).exists() {
        install_standard(client, mc_version, progress.clone()).await?;
    }
    // 1.13+ OptiFine 官方安装器需要 GUI patch 流程（修改 client jar 本体），
    // 无法在无头环境完成 —— 提前给出可行动错误，不浪费下载。
    let major = {
        let base = crate::meta::load_version(mc_version)?;
        base.java_version
            .as_ref()
            .map(|j| j.major_version)
            .unwrap_or(8)
    };
    if major > 12 {
        return Err(crate::error::Error::Other(
            "OptiFine 1.13+ 官方安装器需要 GUI patch 流程，暂不支持；1.8-1.12.2 完整可用".into(),
        ));
    }

    // 版本号约定："HD U I6"（3 段）或 "HD I6"（2 段）；下载 URL 只需 type + patch。
    let parts: Vec<&str> = of_version.split_whitespace().collect();
    if parts.len() < 2 || parts.len() > 3 {
        return Err(crate::error::Error::Other(format!(
            "OptiFine 版本格式需为 \"<type> [kind] <patch>\"（如 \"HD U I6\"），收到：{of_version}"
        )));
    }
    let of_type = parts[0];
    let of_patch = parts[parts.len() - 1];

    let url = crate::modkit::loaders::optifine_download_url(mc_version, of_type, of_patch);
    send_progress(
        &progress,
        download_progress("loader-libs", "OptiFine.jar", 0, 0, false, None),
    )
    .await;
    let mut resp = crate::mirror::get_stream(client, &url).await?;
    let mut data: Vec<u8> = Vec::new();
    while let Some(chunk) = crate::mirror::next_chunk(&mut resp).await? {
        data.extend_from_slice(&chunk);
    }
    if data.is_empty() {
        return Err(crate::error::Error::Other(format!(
            "OptiFine 下载为空：{url}"
        )));
    }

    // jar 落位：本地 maven 布局 optifine:OptiFine:{ver}，供 classpath 引用
    let coord_ver = format!("{mc_version}_{of_type}_{of_patch}");
    let rel = format!("optifine/OptiFine/{coord_ver}/OptiFine-{coord_ver}.jar");
    let dest = crate::paths::libraries_dir().join(&rel);
    tokio::fs::create_dir_all(dest.parent().unwrap()).await?;
    tokio::fs::write(&dest, &data).await?;

    // 版本 JSON：继承基版本 + OptiFine 本地库 + tweaker（1.8-1.12.2 LaunchWrapper 模型）。
    // url 为空字符串 = 本地安装库（无下载任务，见 meta::library_jar_url 约定）。
    let vid = format!("{mc_version}-OptiFine_{of_type}_{of_patch}");
    let json = serde_json::json!({
        "id": vid,
        "inheritsFrom": mc_version,
        "releaseTime": iso_now(),
        "time": iso_now(),
        "type": "release",
        "mainClass": "net.minecraft.launchwrapper.Launch",
        "minecraftArguments": "--tweakClass optifine.OptiFineTweaker",
        "libraries": [
            { "name": format!("optifine:OptiFine:{coord_ver}"), "url": "" }
        ]
    });
    let vdir = crate::paths::version_dir(&vid);
    tokio::fs::create_dir_all(&vdir).await?;
    tokio::fs::write(
        crate::paths::version_json(&vid),
        serde_json::to_string_pretty(&json)?,
    )
    .await?;
    send_progress(&progress, download_progress("done", &vid, 1, 1, true, None)).await;
    Ok(vid)
}

fn list_dir_names(dir: &std::path::Path) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            if e.path().is_dir() {
                out.push(e.file_name().to_string_lossy().into_owned());
            }
        }
    }
    out.sort();
    out
}

// ---------------------------------------------------------------------------
// 资产完整性检查与修复（v9「资源自动化」）
//
// 实机反馈：游戏内满屏 NoSuchFileException（assets/objects/**）—— 用户从旧
// 版本升级后 assets 只剩索引、对象文件从未落全；且下载中断可重试，但没有
// 主动触发入口。此模块提供：
// 1. count_missing_assets：stat-only 扫描（不读文件内容、不校验哈希），
//    一次扫描 <1s，供启动前自动检查与设置页展示；
// 2. repair_assets：只下载缺失对象（幂等，可反复调用），进度经 mpsc 上报。
// ---------------------------------------------------------------------------

/// 资产完整性状态（UI 展示）。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetStatus {
    pub index_id: String,
    pub total: u64,
    pub missing: u64,
    pub missing_bytes: u64,
}

/// 读版本的资产索引（未安装/无资产索引返回 None）。
/// 走 inheritsFrom 链解析：loader 版本（Fabric/Forge 等）继承基版本的资产索引。
pub fn asset_index_for_version(version_id: &str) -> Option<(String, String)> {
    let resolved = crate::meta::resolve_version_chain(version_id).ok()?;
    let idx = resolved.version.asset_index.as_ref()?;
    let id = idx.id.clone();
    let index_text = std::fs::read_to_string(crate::paths::asset_index_file(&id)).ok()?;
    Some((id, index_text))
}

/// v0.2.43：清除 v0.2.41 资产根 bug 的历史遗留——install_standard 曾把资产对象
/// 误下到 .minecraft/objects/<xx>/<hash>（正式根是 .minecraft/assets/objects）。
/// 两处并存时删除误写目录；正确定位目录尚不存在时不动（可能还在首次修复下载中）。
pub fn cleanup_stale_asset_objects() {
    let stale = crate::paths::minecraft_dir().join("objects");
    let ok = crate::paths::assets_dir().join("objects");
    if ok.is_dir() && stale.is_dir() {
        let _ = std::fs::remove_dir_all(&stale);
    }
}

/// 资产完整性扫描（stat-only；无索引文件 = 尚未安装资产，missing=0 视为「无」，
/// 由调用方用 indexPresent 区分）。损坏的索引 JSON 返回错误（提示重下版本）。
fn asset_verified_stamp_path(index_id: &str) -> PathBuf {
    crate::paths::asset_indexes_dir().join(format!("{index_id}.verified"))
}

fn read_asset_verified_stamp(index_id: &str) -> Option<u64> {
    if !crate::paths::assets_dir().join("objects").is_dir() {
        return None;
    }
    let text = std::fs::read_to_string(asset_verified_stamp_path(index_id)).ok()?;
    text.trim().parse::<u64>().ok().filter(|&n| n > 0)
}

fn write_asset_verified_stamp(index_id: &str, total: u64) {
    if total > 0 {
        let _ = std::fs::write(asset_verified_stamp_path(index_id), format!("{total}\n"));
    }
}

/// 校验单个下载目标是否完整有效：
/// - 必须存在且为普通文件；
/// - 若元数据含 `size`，文件长度必须完全一致（零读取拦截 0 字节/截断/损坏文件）；
/// - 若 `verify_hash == true` 且含预期哈希（SHA-1/SHA-256），则执行完整内容哈希校验。
pub fn is_download_task_valid(task: &crate::download::DownloadTask, verify_hash: bool) -> bool {
    let Ok(meta) = std::fs::metadata(&task.dest) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    if let Some(expected_size) = task.size {
        if meta.len() != expected_size {
            return false;
        }
    }
    if verify_hash && task.hash.is_some() {
        return crate::download::verify_file(&task.dest, task.hash.as_ref()).is_ok();
    }
    true
}

/// 客户端主 JAR 完整性状态。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientJarStatus {
    pub version_id: String,
    pub valid: bool,
    pub missing_bytes: u64,
}

fn resolve_client_jar_task(
    version_id: &str,
) -> Result<(String, PathBuf, Option<crate::download::DownloadTask>)> {
    let resolved = crate::meta::resolve_version_chain(version_id)?;
    let jar_version = resolved.jar_version.clone();
    let jar_path = crate::paths::versions_dir()
        .join(&jar_version)
        .join(format!("{jar_version}.jar"));
    let task = resolved
        .version
        .downloads
        .get("client")
        .map(|client| crate::download::DownloadTask {
            source: crate::download::Source::Url(client.url.clone()),
            dest: jar_path.clone(),
            hash: client.sha1.clone().map(crate::download::HashSpec::sha1),
            size: client.size,
            label: format!("client:{jar_version}"),
        });
    Ok((jar_version, jar_path, task))
}

/// 校验客户端主 JAR 完整性（存在性 + 字节数 + SHA-1）。
pub fn check_client_jar(version_id: &str) -> Result<ClientJarStatus> {
    let (jar_version, jar_path, task) = resolve_client_jar_task(version_id)?;
    match task {
        Some(t) => {
            let valid = is_download_task_valid(&t, true);
            Ok(ClientJarStatus {
                version_id: jar_version,
                valid,
                missing_bytes: if valid { 0 } else { t.size.unwrap_or(0) },
            })
        }
        None => Ok(ClientJarStatus {
            version_id: jar_version,
            valid: jar_path.is_file(),
            missing_bytes: 0,
        }),
    }
}

/// 修复缺失或损坏的客户端主 JAR（存在性/大小/SHA-1 不一致时重下，幂等）。
/// 返回 `Ok(true)` 表示本次重新下载并修复了客户端 JAR；`Ok(false)` 表示原本已完整。
pub async fn repair_client_jar(
    client: &reqwest::Client,
    version_id: &str,
    progress: tokio::sync::mpsc::Sender<DownloadProgress>,
) -> Result<bool> {
    let (jar_version, jar_path, task) = resolve_client_jar_task(version_id)?;
    let Some(task) = task else {
        if jar_path.is_file() {
            send_progress(&progress, download_progress("done", "", 1, 1, true, None)).await;
            return Ok(false);
        }
        return Err(crate::error::Error::Other(format!(
            "版本 {jar_version} 的 client jar 缺失，且版本清单未提供下载地址，请重新下载该版本"
        )));
    };
    if is_download_task_valid(&task, true) {
        send_progress(&progress, download_progress("done", "", 1, 1, true, None)).await;
        return Ok(false);
    }
    let total = task.size.unwrap_or(0);
    crate::space::ensure_free(
        &crate::paths::versions_dir(),
        total + 32 * 1024 * 1024,
        &format!("修复客户端主程序（{jar_version}.jar）"),
    )
    .map_err(crate::error::Error::Other)?;
    // 清理损坏的旧文件，确保下载器重新落盘
    let _ = std::fs::remove_file(&task.dest);
    let (tx, mut rx) = tokio::sync::mpsc::channel::<crate::download::ProgressEvent>(32);
    let plan = crate::download::DownloadPlan::new(vec![task]);
    let exec_client = client.clone();
    let exec = tokio::spawn(async move {
        crate::download::execute(&plan, &exec_client, 1, tx).await
    });
    let mut done_bytes: u64 = 0;
    while let Some(ev) = rx.recv().await {
        match ev {
            crate::download::ProgressEvent::TaskDone { bytes, .. } => done_bytes += bytes,
            crate::download::ProgressEvent::TaskFailed { error, .. } => {
                return Err(crate::error::Error::Other(format!(
                    "客户端主程序修复失败：{error}"
                )));
            }
            crate::download::ProgressEvent::TaskStart { .. }
            | crate::download::ProgressEvent::TaskSkipped { .. } => {}
        }
        send_progress(
            &progress,
            download_progress("client", &jar_version, done_bytes, total.max(1), false, None),
        )
        .await;
    }
    let summary = exec
        .await
        .map_err(|e| crate::error::Error::Other(format!("下载执行器崩溃：{e}")))??;
    if summary.failed > 0 {
        return Err(crate::error::Error::Other(format!(
            "客户端主程序 {jar_version}.jar 修复失败（已自动重试 3 次）"
        )));
    }
    send_progress(&progress, download_progress("done", "", 1, 1, true, None)).await;
    Ok(true)
}

fn count_missing_assets_inner(version_id: &str, use_stamp: bool) -> Result<AssetStatus> {
    cleanup_stale_asset_objects();
    let resolved = match crate::meta::resolve_version_chain(version_id) {
        Ok(r) => r,
        Err(_) => {
            return Ok(AssetStatus {
                index_id: String::new(),
                total: 0,
                missing: 0,
                missing_bytes: 0,
            });
        }
    };
    let Some(idx_task) =
        crate::meta::asset_index_task(&resolved.version, &crate::paths::assets_dir())
    else {
        return Ok(AssetStatus {
            index_id: String::new(),
            total: 0,
            missing: 0,
            missing_bytes: 0,
        });
    };
    let id = resolved
        .version
        .asset_index
        .as_ref()
        .map(|a| a.id.clone())
        .unwrap_or_default();
    // 若资产索引文件本身缺失或 SHA-1 损坏，标记 missing >= 1 以便 repair_assets 自动重下索引与对象。
    if !is_download_task_valid(&idx_task, !use_stamp) {
        return Ok(AssetStatus {
            index_id: id,
            total: 0,
            missing: 1,
            missing_bytes: idx_task.size.unwrap_or(0),
        });
    }
    let Ok(index_text) = std::fs::read_to_string(&idx_task.dest) else {
        return Ok(AssetStatus {
            index_id: id,
            total: 0,
            missing: 1,
            missing_bytes: idx_task.size.unwrap_or(0),
        });
    };
    // 快路径：仅 UI 轻量展示允许命中 .verified 标记；启动前严格完整性校验绕过标记直扫 stat+size。
    if use_stamp {
        if let Some(total) = read_asset_verified_stamp(&id) {
            return Ok(AssetStatus {
                index_id: id,
                total,
                missing: 0,
                missing_bytes: 0,
            });
        }
    }
    let tasks = match crate::meta::expand_asset_index(&index_text, &crate::paths::assets_dir()) {
        Ok(t) => t,
        Err(_) if !use_stamp => {
            // 索引 JSON 损坏时视为需要修复索引
            return Ok(AssetStatus {
                index_id: id,
                total: 0,
                missing: 1,
                missing_bytes: idx_task.size.unwrap_or(0),
            });
        }
        Err(e) => return Err(e),
    };
    let mut missing: u64 = 0;
    let mut missing_bytes: u64 = 0;
    for t in &tasks {
        if !is_download_task_valid(t, false) {
            missing += 1;
            missing_bytes += t.size.unwrap_or(0);
        }
    }
    let total = tasks.len() as u64;
    if missing == 0 {
        write_asset_verified_stamp(&id, total);
    } else {
        let _ = std::fs::remove_file(asset_verified_stamp_path(&id));
    }
    Ok(AssetStatus {
        index_id: id,
        total,
        missing,
        missing_bytes,
    })
}

pub fn count_missing_assets(version_id: &str) -> Result<AssetStatus> {
    count_missing_assets_inner(version_id, true)
}

/// 启动前严格资产完整性校验：绕过 .verified 缓存标记，校验资产索引 SHA-1 及每个资源对象的存在性与字节数。
pub fn count_missing_assets_strict(version_id: &str) -> Result<AssetStatus> {
    count_missing_assets_inner(version_id, false)
}

/// 修复资产：校验并按需重下资产索引 JSON，再只下载缺失或大小异常的对象（SHA-1 校验，幂等）。
/// 返回本次实际下载的文件数。进度经 mpsc 上报（stage=assets，与 install_standard 同构）。
pub async fn repair_assets(
    client: &reqwest::Client,
    version_id: &str,
    progress: tokio::sync::mpsc::Sender<DownloadProgress>,
) -> Result<usize> {
    let resolved = crate::meta::resolve_version_chain(version_id)?;
    let Some(idx_task) =
        crate::meta::asset_index_task(&resolved.version, &crate::paths::assets_dir())
    else {
        return Err(crate::error::Error::Other(format!(
            "版本 {version_id} 清单中未声明资产索引（assetIndex），请先重新下载该版本"
        )));
    };
    let id = resolved
        .version
        .asset_index
        .as_ref()
        .map(|a| a.id.clone())
        .unwrap_or_default();
    let _ = std::fs::remove_file(asset_verified_stamp_path(&id));

    // 若资产索引文件缺失、SHA-1 不一致或 JSON 无法解析，先自动重下资产索引。
    let mut index_repaired = false;
    let index_readable = is_download_task_valid(&idx_task, true)
        && std::fs::read_to_string(&idx_task.dest)
            .ok()
            .and_then(|txt| {
                crate::meta::expand_asset_index(&txt, &crate::paths::assets_dir()).ok()
            })
            .is_some();
    if !index_readable {
        let _ = std::fs::remove_file(&idx_task.dest);
        let (tx, mut rx) = tokio::sync::mpsc::channel::<crate::download::ProgressEvent>(16);
        let plan = crate::download::DownloadPlan::new(vec![idx_task.clone()]);
        let exec_client = client.clone();
        let exec = tokio::spawn(async move {
            crate::download::execute(&plan, &exec_client, 1, tx).await
        });
        while let Some(ev) = rx.recv().await {
            if let crate::download::ProgressEvent::TaskFailed { error, .. } = ev {
                return Err(crate::error::Error::Other(format!(
                    "资产索引 {id}.json 修复失败：{error}"
                )));
            }
        }
        let summary = exec
            .await
            .map_err(|e| crate::error::Error::Other(format!("下载执行器崩溃：{e}")))??;
        if summary.failed > 0 {
            return Err(crate::error::Error::Other(format!(
                "资产索引 {id}.json 修复失败（已自动重试 3 次）"
            )));
        }
        index_repaired = true;
    }

    let index_text = std::fs::read_to_string(&idx_task.dest).map_err(|e| {
        crate::error::Error::Other(format!("读取资产索引 {id}.json 失败：{e}"))
    })?;
    let all = crate::meta::expand_asset_index(&index_text, &crate::paths::assets_dir())?;
    let all_total = all.len() as u64;
    let tasks: Vec<crate::download::DownloadTask> = all
        .into_iter()
        .filter(|t| !is_download_task_valid(t, false))
        .collect();
    if tasks.is_empty() && index_repaired {
        write_asset_verified_stamp(&id, all_total);
        send_progress(&progress, download_progress("done", "", 1, 1, true, None)).await;
        return Ok(1);
    }
    let missing = tasks.len();
    if missing == 0 {
        write_asset_verified_stamp(&id, all_total);
        send_progress(&progress, download_progress("done", "", 1, 1, true, None)).await;
        return Ok(0);
    }
    let total: u64 = tasks.iter().filter_map(|t| t.size).sum();
    crate::space::ensure_free(
        &crate::paths::assets_dir(),
        total + 32 * 1024 * 1024,
        &format!("修复资产（{} 个文件）", missing),
    )
    .map_err(crate::error::Error::Other)?;

    let (tx, mut rx) = tokio::sync::mpsc::channel::<crate::download::ProgressEvent>(64);
    let plan = crate::download::DownloadPlan::new(tasks);
    let exec_client = client.clone();
    let exec = tokio::spawn(async move {
        crate::download::execute(&plan, &exec_client, effective_concurrency(), tx).await
    });
    let mut done_bytes: u64 = 0;
    while let Some(ev) = rx.recv().await {
        match ev {
            crate::download::ProgressEvent::TaskDone { bytes, .. } => done_bytes += bytes,
            crate::download::ProgressEvent::TaskSkipped { .. } => done_bytes += 0,
            crate::download::ProgressEvent::TaskFailed { label, error } => {
                let _ = label;
                return Err(crate::error::Error::Other(format!(
                    "资产修复失败（已自动重试 3 次）：{error}"
                )));
            }
            crate::download::ProgressEvent::TaskStart { .. } => {}
        }
        send_progress(
            &progress,
            download_progress("assets", "", done_bytes, total, false, None),
        )
        .await;
    }
    let summary = exec
        .await
        .map_err(|e| crate::error::Error::Other(format!("下载执行器崩溃：{e}")))??;
    if summary.failed > 0 {
        return Err(crate::error::Error::Other(
            "部分资产修复失败（已自动重试 3 次），可再次执行".into(),
        ));
    }
    write_asset_verified_stamp(&id, all_total);
    send_progress(&progress, download_progress("done", "", 1, 1, true, None)).await;
    Ok(missing)
}

/// 依赖库完整性快照：用于启动前自动补齐缺失的 Maven 库（如 Sunrise 共享仓库只下载了
/// 26.3.jar 与 assets 而未下载 Java libraries，或安装中断导致 classpath 缺 jar）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct LibraryStatus {
    pub total: u64,
    pub missing: u64,
    pub missing_bytes: u64,
}

fn collect_required_library_tasks(
    version_id: &str,
    skip_lwjgl: bool,
) -> Result<Vec<crate::download::DownloadTask>> {
    let resolved = crate::meta::resolve_version_chain(version_id)?;
    let ctx = standard_rules_ctx();
    let libs_root = crate::paths::libraries_dir();
    let mut seen = std::collections::BTreeSet::new();
    let mut tasks = Vec::new();
    for task in crate::meta::collect_library_tasks(&resolved.version, &ctx, &libs_root) {
        if skip_lwjgl && task.label.starts_with("lib:org.lwjgl") {
            continue;
        }
        if seen.insert(task.dest.clone()) {
            tasks.push(task);
        }
    }
    Ok(tasks)
}

/// 扫描版本运行所需的全部依赖库（支持 inheritsFrom 继承链），校验存在性、字节数与 SHA-1。
pub fn count_missing_libraries(version_id: &str, skip_lwjgl: bool) -> Result<LibraryStatus> {
    let tasks = collect_required_library_tasks(version_id, skip_lwjgl)?;
    let total = tasks.len() as u64;
    let mut missing: u64 = 0;
    let mut missing_bytes: u64 = 0;
    for t in &tasks {
        if !is_download_task_valid(t, true) {
            missing += 1;
            missing_bytes += t.size.unwrap_or(0);
        }
    }
    Ok(LibraryStatus {
        total,
        missing,
        missing_bytes,
    })
}

/// 修复缺失或损坏的依赖库：重新下载本地不存在、大小异常或 SHA-1 不匹配的 jar（幂等）。
/// 返回本次实际下载的库数量；进度经 mpsc 上报（stage=libraries）。
pub async fn repair_libraries(
    client: &reqwest::Client,
    version_id: &str,
    skip_lwjgl: bool,
    progress: tokio::sync::mpsc::Sender<DownloadProgress>,
) -> Result<usize> {
    let all = collect_required_library_tasks(version_id, skip_lwjgl)?;
    let tasks: Vec<crate::download::DownloadTask> = all
        .into_iter()
        .filter(|t| !is_download_task_valid(t, true))
        .collect();
    let missing = tasks.len();
    if missing == 0 {
        send_progress(&progress, download_progress("done", "", 1, 1, true, None)).await;
        return Ok(0);
    }
    let total: u64 = tasks.iter().filter_map(|t| t.size).sum();
    crate::space::ensure_free(
        &crate::paths::libraries_dir(),
        total + 32 * 1024 * 1024,
        &format!("补全依赖库（{} 个文件）", missing),
    )
    .map_err(crate::error::Error::Other)?;

    let (tx, mut rx) = tokio::sync::mpsc::channel::<crate::download::ProgressEvent>(64);
    let plan = crate::download::DownloadPlan::new(tasks);
    let exec_client = client.clone();
    let exec = tokio::spawn(async move {
        crate::download::execute(&plan, &exec_client, effective_concurrency(), tx).await
    });
    let mut done_bytes: u64 = 0;
    let mut done_count: u64 = 0;
    while let Some(ev) = rx.recv().await {
        match ev {
            crate::download::ProgressEvent::TaskDone { bytes, .. } => {
                done_bytes += bytes;
                done_count += 1;
            }
            crate::download::ProgressEvent::TaskSkipped { .. } => {
                done_count += 1;
            }
            crate::download::ProgressEvent::TaskFailed { label, error } => {
                return Err(crate::error::Error::Other(format!(
                    "依赖库补全失败（{label}）：{error}"
                )));
            }
            crate::download::ProgressEvent::TaskStart { .. } => {}
        }
        let (cur, tot) = if total > 0 {
            (done_bytes, total)
        } else {
            (done_count, missing as u64)
        };
        send_progress(
            &progress,
            download_progress("libraries", "", cur, tot, false, None),
        )
        .await;
    }
    let summary = exec
        .await
        .map_err(|e| crate::error::Error::Other(format!("下载执行器崩溃：{e}")))??;
    if summary.failed > 0 {
        return Err(crate::error::Error::Other(
            "部分依赖库补全失败（已自动重试 3 次），可再次点击启动重试".into(),
        ));
    }
    send_progress(&progress, download_progress("done", "", 1, 1, true, None)).await;
    Ok(missing)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_load_delete_roundtrip() {
        let root = test_root("instance-roundtrip");
        let store = InstanceStore::new(&root);
        assert!(store.load().unwrap().is_empty());

        let inst = store
            .create(CreateInstance {
                id: "dev-1".into(),
                name: "开发服整合".into(),
                mc_version: "1.20.4".into(),
                loader: Some(LoaderSpec::Fabric {
                    loader_version: "0.15.11".into(),
                }),
                java_major: 17,
                memory_mb: 2048,
            })
            .unwrap();

        assert!(store.instance_dir("dev-1").is_dir());
        // 关闭隔离时保持 versions/<id>/ 干净，不预建 7 个空文件夹
        assert!(!store.instance_dir("dev-1").join("mods").exists());
        assert!(!store.instance_dir("dev-1").join("saves").exists());

        let loaded = store.load().unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].mc_version, "1.20.4");

        // 重复 id 报错
        assert!(store
            .create(CreateInstance {
                id: "dev-1".into(),
                name: "dup".into(),
                mc_version: "1.20.4".into(),
                loader: None,
                java_major: 17,
                memory_mb: 2048,
            })
            .is_err());

        // delete_record_only 必须仅移除索引记录、保留磁盘版本目录（保护被 inheritsFrom 引用的基版本）
        let base_jar = store.instance_dir("dev-1").join("dev-1.jar");
        std::fs::write(&base_jar, b"fake-jar").unwrap();
        assert!(store.delete_record_only("dev-1").unwrap());
        assert!(store.load().unwrap().is_empty());
        assert!(base_jar.is_file());

        // 重新登记后调用 delete 应一并删除目录
        store
            .create(CreateInstance {
                id: "dev-1".into(),
                name: "dev-1".into(),
                mc_version: "1.20.4".into(),
                loader: None,
                java_major: 17,
                memory_mb: 2048,
            })
            .unwrap();
        assert!(store.delete("dev-1").unwrap());
        assert!(!store.instance_dir("dev-1").exists());
        assert!(store.load().unwrap().is_empty());
        assert_eq!(inst.java_major, 17);
    }

    #[test]
    fn duplicate_renames_version_files_and_rewrites_json_id() {
        let root = test_root("dup-rename");
        let store = InstanceStore::new(root);
        store
            .create(CreateInstance {
                id: "1.20.4".into(),
                name: "1.20.4".into(),
                mc_version: "1.20.4".into(),
                loader: None,
                java_major: 17,
                memory_mb: 2048,
            })
            .unwrap();
        let src_dir = store.instance_dir("1.20.4");
        std::fs::write(
            src_dir.join("1.20.4.json"),
            r#"{"id":"1.20.4","type":"release","mainClass":"net.minecraft.client.main.Main"}"#,
        )
        .unwrap();
        std::fs::write(src_dir.join("1.20.4.jar"), b"fake-client-jar").unwrap();
        std::fs::create_dir_all(src_dir.join("1.20.4-natives")).unwrap();
        std::fs::write(src_dir.join("1.20.4-natives/libfoo.so"), b"so").unwrap();

        store
            .duplicate("1.20.4", "1.20.4-copy", "1.20.4 副本")
            .unwrap();
        let dst_dir = store.instance_dir("1.20.4-copy");
        assert!(!dst_dir.join("1.20.4.json").exists());
        assert!(!dst_dir.join("1.20.4.jar").exists());
        assert!(!dst_dir.join("1.20.4-natives").exists());
        assert!(dst_dir.join("1.20.4-copy.jar").is_file());
        assert!(dst_dir.join("1.20.4-copy-natives/libfoo.so").is_file());
        let raw = std::fs::read_to_string(dst_dir.join("1.20.4-copy.json")).unwrap();
        let v: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(v.get("id").and_then(|x| x.as_str()), Some("1.20.4-copy"));
        assert_eq!(v.get("type").and_then(|x| x.as_str()), Some("release"));
    }

    #[test]
    fn iso_now_shape() {
        let t = iso_now();
        assert_eq!(t.len(), 20);
        assert!(t.ends_with('Z'));
        assert_eq!(&t[4..5], "-");
    }

    #[test]
    fn is_download_task_valid_checks_existence_size_and_sha1() {
        let root = test_root("integrity-task");
        let file = root.join("sample.jar");
        let payload = b"hello minecraft integrity";
        std::fs::write(&file, payload).unwrap();
        use sha2::Digest;
        let expected_sha1 = hex::encode(sha1::Sha1::digest(payload));

        let valid_task = crate::download::DownloadTask {
            source: crate::download::Source::Url("https://example.invalid/sample.jar".into()),
            dest: file.clone(),
            hash: Some(crate::download::HashSpec::sha1(expected_sha1.clone())),
            size: Some(payload.len() as u64),
            label: "test:sample".into(),
        };
        assert!(is_download_task_valid(&valid_task, true));
        assert!(is_download_task_valid(&valid_task, false));

        // 大小不匹配（截断/损坏）
        let wrong_size = crate::download::DownloadTask {
            size: Some(payload.len() as u64 + 10),
            ..valid_task.clone()
        };
        assert!(!is_download_task_valid(&wrong_size, false));
        assert!(!is_download_task_valid(&wrong_size, true));

        // 同大小但内容被篡改（SHA-1 不匹配）
        let wrong_hash = crate::download::DownloadTask {
            hash: Some(crate::download::HashSpec::sha1(
                "0000000000000000000000000000000000000000",
            )),
            ..valid_task.clone()
        };
        assert!(is_download_task_valid(&wrong_hash, false));
        assert!(!is_download_task_valid(&wrong_hash, true));

        // 文件缺失
        let _ = std::fs::remove_file(&file);
        assert!(!is_download_task_valid(&valid_task, false));
        let _ = std::fs::remove_dir_all(&root);
    }

    fn test_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("qz-inst-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}
