# THIRD_PARTY_NOTICES（第三方组件与许可声明）

本仓库及其发布物（APK / IPA / 桌面包）包含下列第三方代码与产物。按各许可的
通知义务，本文件须随发布物一并传送（本仓库随 Release 同源公开，满足
「分发时附带许可文本或其链接」的要求）。来源与许可以各上游仓库的当期文本为准。

## 1. Sunrise（third_party/sunrise 子模块 → libsunrise_native.so / libsunrise_embed.a）

- 来源：https://github.com/sunrise-org/sunrise —— Minecraft: Java Edition 的
  **非官方** Rust 重写实现。本仓库（Quartz）将其移植到 Android/iOS。
- 许可：PolyForm Shield License 1.0.0 + Sunrise Additional Terms 1.0（文本随
  子模块分发，亦见 https://github.com/sunrise-org/sunrise 的 LICENSE）；其中
  来自 Horizon 的历史代码（commit de8b4e2526df9d7f611515b78123a26a3914176f
  及之前）保持其原 MIT 许可（LICENSES/MIT-Horizon.txt）。
- Required Notice: Copyright The Sunrise contributors
  (https://github.com/sunrise-org/sunrise)
- 署名（Sunrise Additional Terms §3e）：**Quartz 的原生引擎基于 Sunrise 构建。**
- 本项目不使用 Sunrise 的登录、更新、遥测或签名服务，不使用其 client ID，
  不使用其 logo/图标；对上游四个依赖 fork（wgpu-hal / naga / winit /
  libmimalloc-sys）的补丁公开于子模块内。
- NOTICE：本应用非 Sunrise 官方产品，与 Sunrise 项目方无关联。

## 2. Horizon

- 来源：https://github.com/horizon-rust/horizon（MIT）—— Sunrise 的上游，
  quartz-rustmc 原生引擎与之对齐「纯 Rust + wgpu、运行期零 Java」路线
  （本仓实现自研，非代码拷贝）。
- `crates/quartz-core/src/horizon.rs` 当前引用的资产包
  `Gsjsjzhznsz/horizon-26-3-web` 内容合规性核查中（见
  docs/EULA_COMPLIANCE.md §4.1 R1），整改完成前该通道的产物不得视为已授权分发。

## 2b. hzr-export / hzr-device（third_party/hzr-export，设备端无 JIT 导出器）

- 来源：https://github.com/NativeCraftLauncherRust/NCLR（`port/hzr-bytecode`、`port/hzr-fetch`、`port/hzr-pack`、`port/hzr-device`、`port/hzr-export` 及 `port/hzr-export-*` 共 19 个独立 MIT Crate）。
- 许可：MIT License（各 crate `Cargo.toml` 声明 `license = "MIT"`）。
- 用途：在 iOS 等无 JIT 平台上，直接从玩家本机自 Mojang 官方端点下载的 `client.jar` 与 `assets/` 在进程内生成 Sunrise 26.3 运行所需的 28 张原版派生表，不分发任何 Mojang 游戏文件。

## 3. ZalithLauncher 2 参考件（reference/zl2，仅参考，不参与编译）

- 来源：https://github.com/ZalithLauncher/ZalithLauncher2
  （GPL-3.0，Copyright (C) 2025-2026 MovTery and contributors）。
- `KopperZinkRenderer.kt` 保留原 GPL 许可头；其余 .c/.h 文件为对照语义的
  参考拷贝，经查未被任何构建目标编译或链接（apps 内引用均为「参照实现」
  注释）。如需转为实际使用，必须先补齐各文件出处与许可头。

## 4. OpenJDK（Android/iOS JRE 打包产物）

- 许可：GPL-2.0-only with Classpath Exception（OpenJDK 官方许可，允许再分发，
  须附带许可声明）。来源：Termux openjdk 构建与本项目 iOS 预签 CI 产物，
  各发布资产页附来源说明。

## 5. 其他运行时组件（runtime-assets Release 分发）

- authlib-injector：https://github.com/yushijinhun/authlib-injector（GPL-3.0）。
- EasyTier：https://github.com/EasyTier/EasyTier（以其仓库许可为准）。
- LWJGL / 各渲染器 pack（renderer-*.zip / *.apk，gl4es、zink、turnip、
  freedreno、panfrost、virgl、ANGLE、MobileGL、mobileglues 等）：来自各自
  上游开源项目，许可以其上游仓库文本为准。
- 上述组件均为「转发上游原件」性质；Minecraft 游戏本体文件不在此列，本仓库
  不分发任何 Mojang 游戏文件或其派生产物（现存两处派生产物分发通道正在按
  docs/EULA_COMPLIANCE.md §6 路线图整改）。

---

Minecraft is a trademark of Mojang Synergies AB. 本项目为非官方第三方项目：
NOT AN OFFICIAL MINECRAFT PRODUCT. NOT APPROVED BY OR ASSOCIATED WITH MOJANG
OR MICROSOFT.
