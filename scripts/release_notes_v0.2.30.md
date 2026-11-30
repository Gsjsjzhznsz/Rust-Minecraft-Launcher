# v0.2.30 —— 双平台下载 + 模组二级菜单 + 参照实现 全量功能对齐

## 三件用户反馈全解决

1. **模组的二级菜单（参照实现 DownloadDialog 1:1）**：详情页版本行点击 → 下载确认对话框
   ——左列**安装目标版本多选**（默认勾当前版本，参照实现 ChoseGameVersionLayout 同构）+
   右列**必选/可选依赖勾选**（必选默认勾选、本地已装的默认跳过，参照实现 dependencyLayout
   同构）+ 确认安装逐目标执行；结果卡右下角**快速下载按钮**（参照实现 ResultProjectLayout
   同位，自动选适配版本）。对话框 portal 挂 body，规避玻璃卡片 backdrop-filter 的
   fixed 劫持。
2. **游戏列表不跟随主题（根因修复）**：游戏版本行是 `<button class="v-row">`，
   吃到 UA 默认灰底/系统字体/立体边框盖住主题 token——`button.v-row` 主题重置
   修复，走查加透明背景断言防回归。
3. **参照实现 全量细读补功能**：本轮新增 = CurseForge 双平台全链 + 每分区平台记忆 +
   详情屏 Row[6.5|3.5] + 服务器列表 + 导出三步流 + 镜像三档 + 动画/全屏。

## 双平台下载（参照实现 CurseForge 全链真实现）

- 新 crate 模块 `quartz-core/src/curseforge.rs` ← 参照实现 CurseForgeAPI/Searcher：
  **MCIM 公共镜像优先（mod.mcimirror.top，免密钥）+ 官方 x-api-key 兜底**；
  classId（6/4471/12/17/6552）/sortField（1/6/2/11/3）/modLoaderType（Forge=1
  Fabric=4 Quilt=5 NeoForge=6）全部逐字对齐 参照实现 枚举；forgecdn→MCIM CDN 宿主替换
  （参照实现 REPLACE_MIRROR_HOLDERS 同款）；**存档安装 = zip 解压 saves/**（CF worlds）；
  分类 25/16/13/7/3 条（模组/整合包/资源包/光影/存档）由 参照实现 源码逐字提取
  （scripts/extract_cf_enums.py → cf-data.ts，中文标签抄录 values-zh-rCN）
- Modrinth 同步镜像档位化（MCIM modrinth/v2 候选 + 官方兜底）
- 每分区搜索平台各自记忆（参照实现 MiscSettings.searchModPlatform 按屏持久化同款；
  存档固定 CurseForge——Modrinth 无存档分类，参照实现 同款）
- Modrinth 安装支持**显式依赖勾选**（参照实现 DownloadDialog 勾选即安装语义）；
  CurseForge 依赖懒解析其项目最新文件

## 详情屏 1:1（参照实现 DownloadAddonScreen）

Row[版本列表 (6.5) | 项目信息 (3.5)]：只看 MC 正式版 CheckChip + 搜索 MC 版本输入 +
版本按「游戏版本 × 加载器」分组（参照实现 VersionInfoMap 同构）+ 适配当前版本自动滚动 +
已装标注 + 收藏/关闭；切分区自动销毁详情（参照实现 导航屏语义）。

## 版本管理补齐

- **服务器列表**（参照实现 ServerListScreen 1:1：添加/编辑/删除条目 + 名称/地址/
  状态列位；servers.dat NBT 写回为后端接入项，条目管理 UI 已交付）
- **导出三步流**（参照实现 VersionExports：选格式 CurseForge/MultiMC → 编辑信息 →
  选文件；演示态生成导出清单，zip 打包写盘为后端接入项）

## 设置补齐（参照实现 LauncherSettingsScreen）

- **下载源镜像三档**（参照实现 settings_launcher_mirror_*：游戏源 Mojang↔BMCLAPI、
  资源平台源 Modrinth/CurseForge↔MCIM；自动/官方/镜像三档，Rust settings 持久化，
  mirror.rs/modrinth.rs/curseforge.rs 下载全链生效）
- 动画速度三档（参照实现 animate_speed 同款，html[data-motion] 时长档）
- 全屏切换（参照实现 settings_launcher_full_screen 同位）

## 验收

- core **100 测试**全绿（+4 CF：classId/排序/加载器码表、MCIM 宿主替换）、
  clippy/fmt 干净；svelte-check 26 历史基线零新增；demo+正式双构建绿
- 走查 **33 屏全绿零页面错误**（新增：存档 CF 真数据、CurseForge 平台切换、
  下载对话框目标勾选安装、服务器条目 CRUD、导出三步流、镜像三档保存、
  游戏列表主题跟随断言）
