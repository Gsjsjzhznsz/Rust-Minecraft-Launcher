# Quartz Launcher

[![CI](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/actions/workflows/ci.yml/badge.svg)](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/actions/workflows/ci.yml)
[![Pages](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/actions/workflows/pages.yml/badge.svg)](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/actions/workflows/pages.yml)

**业界第一个 Rust 核心 + 五端同构的 Minecraft: Java Edition 启动器（立项代号 Quartz）。**

方案 A 架构：Tauri 2 / 系统 WebView UI（ui-pack 可实时热更）+ Rust 启动器核心
+ 各端原生游戏表面。目标平台：Android / iOS / macOS (ARM) / Windows (ARM) / 鸿蒙 NEXT。

设计依据来自五家竞品的调研：PojavLauncher（已归档→Amethyst）、FCL、ZalithLauncher2、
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
  支持 28 种设计语言实时切换（六组：**ZL2 移植** / 玻璃与光 / 产品语言 / 极简理性 /
  质感趣味 / 极客霓虹）。默认 = **ZL2 釉烬**：与 ZalithLauncher2 七套预设主题
  （釉烬/绒玫/雾澜/冰川/原野暮光/钛影/静林之晨）一一对应且色板逐值取自其源码；
  其余语言配色取材 [Style Atlas](https://weepwood.github.io/style-atlas/)
  各风格实测值，Token 契约见 [docs/UI-THEMES.md](docs/UI-THEMES.md)

## 当前状态（M0 基础已就位）

- `crates/quartz-core` —— 启动器大脑：元数据/规则引擎/下载编排/实例/JVM 装配/
  认证/整合包/渲染路由/输入协议/uipack/HAL，**37 项单测全绿，clippy 零告警**
- `crates/quartz-cli` —— 离线可跑的 CLI（`qz`）
- `crates/quartz-ffi` —— C-ABI 稳定边界样例（生产绑定走 UniFFI / NAPI-RS）
- `apps/shell-tauri` —— Tauri 2 壳 + Web UI（桌面可 dev；浏览器预览走桩数据）
- `docs/` —— 架构 / 路线图 / ui-pack 热更协议

## UI 设计语言 1:1 迁移 ZalithLauncher2

视觉层以 ZL2 源码为唯一蓝本逐值迁移（唯一改动：默认设计语言从玻璃拟态切为
ZL2 釉烬，玻璃拟态保留在图鉴中可一键切回）：

- **七套预设主题** ← ZL2 `ui/theme/Color.kt` 七套 MD3 色板（Embermire/Velvet Rose/
  Mistwave/Glacier/Verdant Field/Urban Ash/Verdant Dawn）× 明暗两版逐值抄录，
  中文名抄录 `values-zh-rCN`（釉烬/绒玫/雾澜/冰川/原野暮光/钛影/静林之晨）；
  生成器 `scripts/gen_zl2_css.py` → `ui/src/styles/zl2.css`（40+ 语义 Token × 14 块）
- **语义映射** ← ZL2 `Palette.kt`：应用背景 = surfaceContainer、正文 = onSurfaceVariant、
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
- **明暗双模式**：跟随系统 / 浅色 / 深色三态（ZL2 设置页「深色模式」同款），
  状态栏 theme-color 随模式切换；仅 ZL2 族响应模式，其余语言保持原样
- **28 种设计语言全量保留**：ZL2 七套 + 自有 21 套（玻璃拟态/瑞士/粗野/终端等）都在
  图鉴与快捷色点里实时可切，任何一套不可切即走查回归；默认 = ZL2 釉烬
- 验收：22 屏走查（含 28 套全循环 / 釉烬浅色 / 冰川深色 / 任务侧板实色 / 宽屏胶囊导航 /
  模式三态断言 / Modrinth 真图标与截图加载断言）零页面错误

## 功能层 1:1 对标 ZL2 / FCL

UI 操作架构与视觉设计均对标 ZalithLauncher2（main b827540 穷尽清单 + `ui/theme` 源码）
与 Fold Craft Launcher（v1.3.4.9 全源码级清单），
Rust 核心按 ZL2 `game/` 包结构重构：

**Rust 核心架构同构（ZL2 包位 1:1）**
- `game/launch_flow.rs` ← ZL2 `GameLaunchFlow.kt`：账号凭据校验 → 模组扫描
  （lwjgl3ify/TouchController/FPE/sodium 检测）→ VERIFY_AND_REPAIR 完整性修复 → 启动，
  每步任务流上报；`launch_flow` 命令 + UI 步骤报告进启动控制台
- `game/task.rs` ← ZL2 `TaskSystem.kt`：全局任务流注册表（begin/update/finish/fail +
  notifier），`task://update` 事件 → UI 任务菜单侧板（ZL2 MainScreen 顶栏任务菜单 1:1）
- `game/modpack.rs` ← ZL2 `ModpackImporter.kt`：**四格式识别**（Modrinth/.mrpack、
  CurseForge/manifest.json、MultiMC/instance.cfg+mmc-pack.json、MCBBS/mcbbs.packmeta）+
  安装计划分派（Modrinth 全量 / MultiMC+MCBBS overrides 即装 / CF 缺口显式报错）
- `game/addon.rs` ← ZL2 `Platform.kt` + `QuickDownloadPlanner.kt`：平台矩阵
  （Modrinth 全量 / CurseForge+MCIM 架构位）+ 快装规划（按项目取首个匹配版本直装）

**操作架构同构（ZL2 NormalNavKey 屏幕树 1:1）**
- 一级页：主页 / 版本管理 / 下载 / 账号管理 / 设置 + 顶栏 Rail：任务菜单 / 日志查看 /
  多人联机（ZL2 MainScreen 同构；窄屏顶栏 Rail 按钮，宽屏侧栏直达）
- 主页 = ZL2 LauncherScreen 操作菜单解剖：停泊侧可切换（左右，持久化）+ 账号条
  （点击进账号管理）+ 当前版本区（**长按弹出版本快切列表**）+ 悬浮启动按钮
- 版本管理 = ZL2 VersionsManageScreen：分类（全部/原版/带加载器）+ 搜索 +
  卡片操作（设为当前/置顶 Pin/设置/重命名/复制/删除）+ 内容分区（模组/资源包/
  光影/存档/截图 = ZL2 版本详情嵌套页同构）
- 下载页 = ZL2 DownloadScreen 8 分区：游戏 / 整合包 / 模组 / 资源包 / 存档 / 光影 /
  按ID下载 / 收藏（收藏 = ZL2 FavoritesScreen 同款 localStorage 持久化；
  按ID = SearchIdScreen 同款直查；存档为 CurseForge 源占位）
- 设置 = ZL2 SettingsScreen 八分区：渲染器 / 游戏 / 控制 / 手柄 / 启动器 /
  Java 管理 / 控制管理 / 关于（控制/手柄/控制管理为原生层架构位）
- 日志查看 = ZL2 LogViewScreen（列表/查看/复制/上传 mclo.gs 分享）
- 多人联机 = ZL2 MultiplayerScreen 同位架构页（EasyTier/Terracotta 底层接入排期中）

**功能交付（上轮起累计）**：Modrinth 全链（搜索/筛选/排序/版本列表/**项目详情 =
完整描述 + 截图画廊 + 原站主页跳转**（ZL2 详情页同款）/一键安装含
REQUIRED 依赖闭包解析/SHA-1 校验/同名跳过）、**主页当前实例卡**（实例名 + 版本·加载器
徽标 + 长按实例/版本双快切，ZL2 LauncherScreen 同款）、整合包双通道导入（应用内文件选择 +
**系统文件关联** MainActivity ACTION_VIEW）、实例重命名/复制/置顶/按实例覆盖内存与
渲染层、Mod 启用禁用（.disabled）、启动前自动编排、Java 8/17/21/25 管理、
微软设备码自动复制、日志上传分享、BMCLAPI 镜像自适应。

**已删除（对标无此功能）**：设置页 Azure client_id 暴露卡（ZL2/FCL 内置凭据；
本项目改为账号管理页首次使用微软登录时按需一次性配置）

**诚实差距清单（需原生层/新数据源，按 roadmap 交付）**：CurseForge/MCIM 文件解析、
皮肤衣柜与本地 Yggdrasil、控件编辑器与样式收藏柜、手柄映射 UI、整合包导出向导、
多游戏目录、Terracotta 联机后端、节日彩蛋/桌宠/视频背景（ZL2 有而未迁移的架构位）。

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
