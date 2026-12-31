# Quartz Launcher

[![Rust Unit Tests](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/actions/workflows/ci-test.yml/badge.svg)](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/actions/workflows/ci-test.yml)
[![iOS IPA CI](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/actions/workflows/ios.yml/badge.svg)](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/actions/workflows/ios.yml)
[![Android APK CI](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/actions/workflows/android.yml/badge.svg)](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/actions/workflows/android.yml)
[![Pages](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/actions/workflows/pages.yml/badge.svg)](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/actions/workflows/pages.yml)

**业界首个 Android Rust核心 + iOS C核心 的Minecraft Java Edition 启动器，立项代号：Quartz**

> **非官方声明（Minecraft EULA 合规）**：Quartz 是独立的非官方第三方启动器，
> 与 Mojang Studios / Microsoft / Xbox Game Studios 无任何从属或合作关系。
> Java 链路的版本清单/库/资源全部运行时取自 Mojang 官方服务器并校验；
> 加入正版服务器需已购买 Minecraft: Java Edition 并登录 Microsoft 账号，
> 离线模式仅供已购玩家单机/局域网使用。本应用的原生引擎基于
> [Sunrise](https://github.com/sunrise-org/sunrise)（非官方 Rust 重写实现，
> PolyForm Shield + Sunrise Additional Terms 许可）构建。合规审计与整改
> 见 [docs/EULA_COMPLIANCE.md](docs/EULA_COMPLIANCE.md)，
> 第三方许可见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。

全新重构的Quartz架构，致力于：轻量、高效、兼容
部分依赖、库参考Amethyst-iOS、Air、Prisma2启动器
目标平台：Android / iOS / macOS (ARM) / Windows (ARM) / 鸿蒙 NEXT。
目前使用：前端 Webview + Rust，Android后端Rust架构 iOS后端C架构

设计依据来自五家竞品的调研：PojavLauncher（已归档→Amethyst）、FCL、参照启动器、
Prism Launcher、Amethyst-iOS（Pojav_iOS 继任），以及 Rust 侧先例 Modrinth App（Theseus）
与鸿蒙侧 AMCL/HomoLauncher 的可行性验证。详见 [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)。

## 在线站点（GitHub Pages，每日自动跟随 main 重建）

- **文档站**：<https://gsjsjzhznsz.github.io/Rust-Minecraft-Launcher/>
  （Astro + Starlight + starlight-theme-md3，源码在 `apps/docs/`）
- **UI 网页演示**：<https://gsjsjzhznsz.github.io/Rust-Minecraft-Launcher/demo/>
  （Svelte 5 UI + 演示后端，源码在 `apps/shell-tauri/ui/`，由 `VITE_DEMO=1` 构建开关注入 mock）
  **内容生态是真数据**：版本清单直连 Mojang `version_manifest_v2`、模组/整合包/资源包/
  光影直连 Modrinth v2（真搜索/真图标/真下载量/详情页完整描述与截图画廊，离线自动回退
  内置演示目录）；仅「写文件」动作（安装/启动/登录）在网页里为模拟动画，真实功能请用 APK
  支持 28 种设计语言实时切换（六组：**参照实现 移植** / 玻璃与光 / 产品语言 / 极简理性 /
  质感趣味 / 极客霓虹）。默认 = **参照实现 釉烬**：与 参照启动器 七套预设主题
  （釉烬/绒玫/雾澜/冰川/原野暮光/钛影/静林之晨）一一对应且色板逐值取自其源码；
  其余语言配色取材 [Style Atlas](https://weepwood.github.io/style-atlas/)
  各风格实测值，Token 契约见 [docs/UI-THEMES.md](docs/UI-THEMES.md)

## 当前状态（v0.2.90）

- `crates/quartz-core` —— 启动器核心引擎：元数据解析/规则评估/多源镜像下载编排/实例管理/JVM 装配（Java 8–25，含 1.12.2 Forge 到 26.x）/微软与外置登录/整合包/渲染路由/输入协议/原生 Rust 26.3 双引擎调度，**233+ 项单元测试接入 CI 自动门禁**
- **Rust 26.3 双引擎支持** —— 同时支持 **NCLR Horizon 26.3**（默认，MIT/Apache）与 **Sunrise Classic 26.3**，均通过 `runtime-assets` 运行时按需下载与动态加载，内置游戏内 Mods 界面、引擎设置与 Play with Friends
- **iOS 原生能力（`apps/shell-tauri/src-tauri/gen/apple`）** —— 同进程 JLI 启动 + TXM/StikDebug JIT 引导、全渲染器 **MetalFX 超分 + 2x 帧生成**、`AVAudioSession` 与前后台 GPU 挂起保护、**MFi/Xbox/DualSense 手柄（`GCController`）+ 物理鼠标（`GCMouse`）**、局内触控布局拖拽编辑与底部快捷栏 1–9 直点
- **Android 原生能力** —— 独立 `:game` 进程 JVM + GL4ES / ANGLE / Zink / MobileGL / Turnip 渲染器包 + 原生触控覆盖层与 EasyTier 异地联机
- `crates/quartz-cli` / `crates/quartz-ffi` / `apps/shell-tauri` —— Tauri 2 + Svelte 5 跨平台外壳，Apple Silicon `macos-15` + `sccache` 流水线 ~3–8 分钟出包

## UI 设计语言 1:1 迁移 参照启动器

视觉层以 参照实现 源码为唯一蓝本逐值迁移（唯一改动：默认设计语言从玻璃拟态切为
参照实现 釉烬，玻璃拟态保留在图鉴中可一键切回）：

- **七套预设主题** ← 参照实现 `ui/theme/Color.kt` 七套 MD3 色板（Embermire/Velvet Rose/
  Mistwave/Glacier/Verdant Field/Urban Ash/Verdant Dawn）× 明暗两版逐值抄录，
  中文名抄录 `values-zh-rCN`（釉烬/绒玫/雾澜/冰川/原野暮光/钛影/静林之晨）；
  生成器 `scripts/gen_presets_css.py` → `ui/src/styles/presets.css`（40+ 语义 Token × 14 块）
- **语义映射** ← 参照实现 `Palette.kt`：应用背景 = surfaceContainer、正文 = onSurfaceVariant、
  卡片 = surfaceBright、卡上文字 = onSurface、卡内条目 = itemColor（暗 surfaceVariant /
  亮 surface@2dp）、卡片标题条 = surface@50%
- **组件语言** ← `BackgroundCard.kt` 平面卡（elevation 0、无边框、12dp）、
  `_SimpleRail.kt` TextRailItem（选中胶囊 = secondaryContainer，28dp 圆角、无左侧指示条）、
  `Buttons.kt` ScalingActionButton（按压缩放 0.95、MD3 pill 按钮）、
  启动按钮 = MD3 FAB（primaryContainer + 16dp）、Toast = MD3 snackbar
  （inverseSurface）、进度条 4dp、`MainScreen.kt` 40dp 无底色顶栏；
  内容图标 8dp 实底、截图画廊 12dp 圆角（MD3 形态）
- **字阶与动效** ← `Theme.kt` MaterialExpressiveTheme + `Typography()`（MD3 原生字阶：
  展示字重 400、卡题 500）+ MD3 曲线（standard 200,0,0,1 / emphasized decelerate）
- **明暗双模式**：跟随系统 / 浅色 / 深色三态（参照实现 设置页「深色模式」同款），
  状态栏 theme-color 随模式切换；仅 参照实现 族响应模式，其余语言保持原样
- **28 种设计语言全量保留**：参照实现 七套 + 自有 21 套（玻璃拟态/瑞士/粗野/终端等）都在
  图鉴与快捷色点里实时可切，任何一套不可切即走查回归；默认 = 参照实现 釉烬
- 验收：22 屏走查（含 28 套全循环 / 釉烬浅色 / 冰川深色 / 任务侧板实色 / 宽屏胶囊导航 /
  模式三态断言 / Modrinth 真图标与截图加载断言）零页面错误

## 功能层 1:1 对标 参照实现 / FCL

UI 操作架构与视觉设计均对标 参照启动器（main b827540 穷尽清单 + `ui/theme` 源码）
与 Fold Craft Launcher（v1.3.4.9 全源码级清单），
Rust 核心按 参照实现 `game/` 包结构重构：

**Rust 核心架构同构（参照实现 包位 1:1）**
- `game/launch_flow.rs` ← 参照实现 `GameLaunchFlow.kt`：账号凭据校验 → 模组扫描
  （lwjgl3ify/TouchController/FPE/sodium 检测）→ VERIFY_AND_REPAIR 完整性修复 → 启动，
  每步任务流上报；`launch_flow` 命令 + UI 步骤报告进启动控制台
- `game/task.rs` ← 参照实现 `TaskSystem.kt`：全局任务流注册表（begin/update/finish/fail +
  notifier），`task://update` 事件 → UI 任务菜单侧板（参照实现 MainScreen 顶栏任务菜单 1:1）
- `game/modpack.rs` ← 参照实现 `ModpackImporter.kt`：**四格式识别**（Modrinth/.mrpack、
  CurseForge/manifest.json、MultiMC/instance.cfg+mmc-pack.json、MCBBS/mcbbs.packmeta）+
  安装计划分派（Modrinth 全量 / MultiMC+MCBBS overrides 即装 / CF 缺口显式报错）
- `game/addon.rs` ← 参照实现 `Platform.kt` + `QuickDownloadPlanner.kt`：平台矩阵
  （Modrinth 全量 / CurseForge+MCIM 架构位）+ 快装规划（按项目取首个匹配版本直装）

**操作架构同构（参照实现 源码逐屏对照，2026-11 全量重校）**
- 外壳 = 参照实现 `MainScreen` 1:1（v0.2.31，源码 b827540 逐行对照）：**sensorLandscape
  横屏锁定（参照实现 全部 Activity 同款）**+ 单一外壳 `Column[TopBar(40dp) | Box(内容)]`
  ——顶栏 = 返回/主页（非主页时）+ 标题「父 - 子」（管理版本 - 版本概览 同款）‖
  任务胶囊(120dp，任务运行中隐藏——参照实现 同款) + 文件夹 + 多人联机/下载/设置三个
  TopBarRailItem（选中项展开文字标签）；**无底栏、无宽屏侧栏、无顶栏主题点
  （参照实现 三者皆无）**；任务侧板 = 左侧 30% 宽覆盖层（参照实现 fillMaxWidth(0.3) 同款）
- 主页 = 参照实现 LauncherScreen 1:1：Row[HomeGrid 用户卡片网格 (7) | 操作菜单卡 (3)]——
  版本卡片（图标+名称+MC 版本·加载器信息行+描述+启动按钮，可移除、持久化）+
  服务器卡片（快速联机同位）；操作菜单 = 皮肤模型区（原生层能力占位）+ 账号条 +
  版本行（版本图标块→版本设置；**长按弹 VersionListMenu 锚定快切：每项带直接启动
  按钮，点击项 = 切换当前版本**）+ 启动图标按钮；无版本时「暂无版本」→版本管理
- 版本管理 = 参照实现 VersionsManageScreen 1:1：Row[游戏目录侧栏 (2.5)：目录列表 +
  添加游戏路径 + 清理游戏文件 | 版本列表 (7.5)：悬浮操作栏（刷新 | 安装新版本）+
  分类（全部/原版/带加载器，**带计数**）+ 版本项（点按=设为当前；设置/重命名/复制/
  导出/删除/置顶）]；**无「新建实例」表单（参照实现 无此物）——版本只能通过「安装新版本」
  从下载页游戏分区获取**；模组/资源包/光影/存档/截图/**服务器（参照实现 ServerListScreen
  1:1：添加/编辑/删除条目，servers.dat 写回为后端接入项）**/日志在「设置」展开的版本
  设置嵌套面板（参照实现 VersionSettings 嵌套屏同构）；**导出 = 参照实现 VersionExports 三步流**
  （选格式 CurseForge/MultiMC → 编辑信息 → 选文件，演示态生成导出清单）
- 下载页 = 参照实现 DownloadScreen：左侧 NavigationRailItem 分区列表（8 项 + 两条分隔线：
  游戏 / 整合包 ‖ 模组 / 资源包 / 存档 / 光影 ‖ 按ID / 收藏）+ 游戏分区**两步流**
  （SelectGameVersionScreen 选版本 → DownloadGameWithAddon 加载器列表：原版/Fabric/
  Quilt/Forge/NeoForge/OptiFine + loader 版本 + 开始下载）；内容分区 = **双平台**
  搜索屏（**Modrinth + CurseForge@MCIM 公共镜像**，每分区各自记忆平台——存档固定
  CurseForge，参照实现 PlatformClasses.SAVES 同款；参照实现 分类/加载器枚举逐字提取：
  cf-data.ts 由 scripts/extract_cf_enums.py 生成）= **Row[结果列表 (7) | 筛选面板
  (3)]**：搜索名称 / 游戏版本（热门版本建议下拉，popularVersions 同款）/ 搜索平台 /
  排序方式 / 分类（MR 多选 facets / CF 单选 categoryId）/ 加载器（单选，模组+整合包
  启用）全部为 **参照实现 FilterListLayout 同款可展开筛选卡**；结果卡带 **快速下载按钮**
  （参照实现 ResultProjectLayout 同位，自动选适配版本）；结果点击 = **详情屏
  Row[版本列表 (6.5) | 项目信息 (3.5)]**（参照实现 DownloadAddonScreen 同款：只看 MC
  正式版 CheckChip + 搜索 MC 版本输入 + 版本按「游戏版本 × 加载器」分组 +
  适配当前版本自动滚动 + 已装标注）；版本行点击 = **参照实现 DownloadDialog 1:1**
  （左列安装目标版本多选[默认勾当前版本] + 右列必选/可选依赖勾选[已装默认跳过] +
  确认安装——模组二级菜单）；存档安装 = zip 解压 saves/；整合包分区筛选面板底部 =
  「导入整合包」按钮卡（参照实现 extraFilter 同款位置）
- 设置 = 参照实现 SettingsScreen 八分区左侧 Rail（渲染器 / 游戏 / 控制 / 手柄 / 启动器 ‖
  Java 管理 / 控制管理 ‖ 关于，**两条分隔线同款**；控制/手柄/控制管理为原生层架构位）；
  启动器分区 = 设计语言图鉴 + **下载源镜像三档**（参照实现 settings_launcher_mirror_*
  同款：游戏源 Mojang↔BMCLAPI、资源平台源 Modrinth/CurseForge↔MCIM，自动/官方/镜像，
  Rust settings 持久化 + mirror.rs/modrinth.rs/curseforge.rs 全链生效）+
  动画速度三档（参照实现 animate_speed 同款）+ 全屏切换（参照实现 full_screen 同位）
- 日志查看 = 参照实现 LogViewScreen（启动控制台[游戏内日志的演示态等价] + 日志列表/查看/
  复制/上传 mclo.gs 分享；参照实现 中日志入口在版本概览）
- 多人联机 = 参照实现 MultiplayerScreen 1:1：Row[教程卡 (.5)：SecondaryTabRow（用户须知/
  房主教程/房客教程）+ 分页内容 | 设置卡 (.5)：启用多人联机/自定义 EasyTier 服务器
  节点/分享联机核心日志/关于 EasyTier]（v0.2.31 对齐源码 b827540 结构；后端接入排期中）

**功能交付（上轮起累计）**：**CurseForge 双平台全链**（crate 新增
`quartz-core/src/curseforge.rs` ← 参照实现 CurseForgeAPI/Searcher：MCIM 镜像优先免密钥 +
官方 x-api-key 兜底；搜索[classId/categoryId/sortField/modLoaderType 全按 参照实现 枚举]/
项目/版本文件/安装[存档 zip 解压 saves/，forgecdn→MCIM CDN 宿主替换同款]）、
Modrinth 全链（搜索/筛选/排序/版本列表/**项目详情 =
完整描述 + 截图画廊 + 原站主页跳转**（参照实现 详情页同款）/一键安装含
REQUIRED 依赖闭包解析/SHA-1 校验/同名跳过/**显式依赖勾选**[参照实现 DownloadDialog
勾选即安装语义]）、**主页当前实例卡**（实例名 + 版本·加载器
徽标 + 长按实例/版本双快切，参照实现 LauncherScreen 同款）、整合包双通道导入（应用内文件选择 +
**系统文件关联** MainActivity ACTION_VIEW）、实例重命名/复制/置顶/按实例覆盖内存与
渲染层、Mod 启用禁用（.disabled）、启动前自动编排、Java 8/17/21/25 管理、
微软设备码自动复制、日志上传分享、BMCLAPI 镜像自适应。

**已删除（对标无此功能）**：设置页 Azure client_id 暴露卡（参照实现/FCL 内置凭据；
本项目改为账号管理页首次使用微软登录时按需一次性配置）

**诚实差距清单（需原生层/新数据源，按 roadmap 交付）**：皮肤衣柜与本地 Yggdrasil、
控件编辑器与样式收藏柜、手柄映射 UI、servers.dat NBT 写回（条目管理 UI 已交付）、
导出 zip 打包写盘（三步流 UI 已交付）、多游戏目录、Terracotta 联机后端、
节日彩蛋/桌宠/视频背景（参照实现 有而未迁移的架构位）。

## 快速开始

```bash
# 1) 跑测试
cargo test

# 2) 生成一份 1.20.4 启动计划（渲染路由 + JVM/游戏参数，全部离线）
cargo run -p quartz-cli -- plan 1.20.4 --player Steve --memory-mb 2048

# 3) 渲染路由演示（把调研结论里的矩阵跑给你看）
cargo run -p quartz-cli -- renderers --mc 1.20.4 --os android --vulkan
cargo run -p quartz-cli -- renderers --mc 1.20.4 --os windows      # → dozen (WoA)
cargo run -p quartz-cli -- renderers --mc 1.16.5 --os android      # → gl4es

# 4) 实例管理（./.quartz-root 下）
cargo run -p quartz-cli -- instances add --id dev --name "开发整合" --mc 1.20.4
cargo run -p quartz-cli -- instances list

# 5) 离线 UUID（与 Java nameUUIDFromBytes("OfflinePlayer:<name>") 一致）
cargo run -p quartz-cli -- uuid Steve

# 6) ui-pack 热更协议演示：manifest 校验 + 灰度判定 + staging 任务计划（内置示例，离线）
cargo run -p quartz-cli -- uipack-check --install-id install-0001

# 7) 桌面壳（需要各平台系统依赖，见 apps/shell-tauri/README.md）
cd apps/shell-tauri/ui && npm install && npm run dev   # 纯 UI 预览
cargo install tauri-cli --version "^2"
cd ../src-tauri && cargo tauri dev                     # 桌面调试窗口
```

## 仓库结构

```
quartz-launcher/
├── crates/quartz-core/        # 核心（模块地图见 src/lib.rs 文档）
│   └── fixtures/              # 合成样例数据（结构真实、哈希占位）
├── crates/quartz-cli/         # qz 命令行
├── crates/quartz-ffi/         # C-ABI 边界
├── apps/shell-tauri/          # Tauri 2 壳 + Web UI + ui-pack 契约
├── docs/                      # ARCHITECTURE / ROADMAP / UI-PACK
├── LICENSE                    # GPL-3.0-or-later
└── .github/workflows/ci.yml   # fmt + clippy + test + UI typecheck
```

## 下一步（按 ROADMAP）

1. **POC-A**：Tauri 2 Android 壳 + core 在线下载链路跑通
2. **POC-B**：鸿蒙 ArkWeb 薄壳加载同一份 ui-pack（方案 A 最后一块不确定拼图）
3. **WoA**：OpenJDK windows-aarch64 自构建验证

## 许可

GPL-3.0-or-later（当前选择：若复用 Pojav 系核心代码则传染 GPL；
若仅复用其构建产物可再评估，见 docs/ARCHITECTURE.md 第 5 节）。
