//! 内容生态平台层（参照实现 `game/download/addon/platform/Platform.kt` 1:1 架构位）。
//!
//! 平台矩阵：
//! - Modrinth：全量支持（搜索 / 版本 / 一键安装，见 [`crate::modrinth`]）
//! - CurseForge：架构位预留（需 API key 或 MCIM 镜像，参照实现 走 mod.mcimirror.top）
//! - MCIM 镜像：架构位预留（中国大陆 CDN 替换）
//!
//! 快装规划（参照实现 `quick/QuickDownloadPlanner.kt` 同款语义）：
//! 按项目 ID 自动取第一个匹配当前筛选的版本并安装（含依赖闭包）。

/// Modrinth 平台（当前唯一全量数据源）。
pub mod modrinth {
    pub use crate::modrinth::{
        download_file, download_mrpack, install_version, pick_primary, resolve_required_deps,
        search, version, versions, InstallProgress, InstallReport, ProjectVersion, SearchHit,
        SearchQuery, SearchResp, VersionDependency, VersionFile, MAX_DEPENDENCIES,
    };
}

/// CurseForge 平台架构位（参照实现 Platform.kt 的 curseforge 条目同位）。
///
/// 未接原因：CurseForge API 需要 x-api-key（参照实现/FCL 均内置各自凭据）；
/// 接入路径 = MCIM 公共镜像（mod.mcimirror.top 替换 edge.forgecdn / CF API），
/// 届时与 Modrinth 平台并列挂载，UI 平台切换 Chips 直接可用。
pub mod curseforge {
    pub const AVAILABLE: bool = false;
    pub const NOTE: &str = "CurseForge 数据源接入中（参照实现 同款分区位）；当前请用 Modrinth 源";
}

/// MCIM 镜像架构位（参照实现 `_MCIM.kt` 同位：中国大陆自动启用 CDN 替换）。
pub mod mcim {
    pub const AVAILABLE: bool = false;
    pub const BASE: &str = "https://mod.mcimirror.top";
}

/// 快装规划（参照实现 QuickDownloadPlanner 1:1 语义）：
/// 项目 ID → 版本列表（按 loaders/game_versions 过滤）→ 取第一个 → 安装。
/// 返回安装报告；找不到匹配版本报错。
pub async fn quick_download(
    client: &reqwest::Client,
    project_id: &str,
    loaders: &[String],
    game_versions: &[String],
    dest_dir: &std::path::Path,
    mut on_progress: impl FnMut(modrinth::InstallProgress),
) -> crate::error::Result<modrinth::InstallReport> {
    let list = modrinth::versions(client, project_id, loaders, game_versions).await?;
    let first = list.first().ok_or_else(|| {
        crate::error::Error::Other(format!("项目 {project_id} 没有匹配当前筛选的版本"))
    })?;
    let version = modrinth::version(client, &first.id).await?;
    modrinth::install_version(client, version, dest_dir, &mut on_progress).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_matrix_documented() {
        assert_eq!(modrinth::MAX_DEPENDENCIES, 32);
        assert!(curseforge::NOTE.contains("CurseForge"));
        assert_eq!(mcim::BASE, "https://mod.mcimirror.top");
    }
}
