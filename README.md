<div align="center">

# Quartz Launcher

**Rust 核心 · Tauri 2 + Svelte 5 跨端 Minecraft: Java Edition 启动器**

[![License](https://img.shields.io/badge/License-Apache_2.0-3ddc97.svg)](./LICENSE)
[![Platform](https://img.shields.io/badge/Platform-iOS%20%7C%20Android%20%7C%20Desktop-blue.svg)](https://gsjsjzhznsz.github.io/Rust-Minecraft-Launcher/)
[![Docs](https://img.shields.io/badge/Docs-在线文档与演示-0ea5e9.svg)](https://gsjsjzhznsz.github.io/Rust-Minecraft-Launcher/)

[官方网站与文档](https://gsjsjzhznsz.github.io/Rust-Minecraft-Launcher/) · [网页演示版](https://gsjsjzhznsz.github.io/Rust-Minecraft-Launcher/demo/) · [GitHub Actions 构建](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/actions) · [QQ 交流群：1126547426](#社区与联系方式) · [捐赠支持](#捐赠支持)

</div>

---

## 项目简介

**Quartz Launcher** 是一款以 **Rust** 编写核心引擎（版本解析、并发下载、账号认证、实例管理、JVM 自动调优、崩溃诊断、整合包导入导出），并通过 **Tauri 2 + Svelte 5** 构建统一界面的开源 Minecraft: Java Edition 启动器，重点面向 **iOS（iPad / iPhone）** 与 **Android** 移动设备，同时支持桌面端开发与调试。

自 **v0.2.109** 起，Quartz Launcher 全面采用 **「核心极简内置 + 游戏运行库与渲染器全外置按需下载」** 的分发架构，并将主仓库许可证切换为 **Apache License 2.0**。

---

## 核心特性

- **全外置瘦身架构**：所有图形渲染器（MoltenVK、MobileGL、MobileGlues、Zink/OSMesa、Metallum、Mithril、ANGLE、NG-GL4ES、Turnip 等）以及游戏运行期依赖库（LWJGL3、SDL3、OpenAL、FreeType、Shaderc、SPIRV-Cross、JRE 等）均托管于外部发行版按需下载，不随默认安装包臃肿捆绑；仅保留无需 JIT 且体积轻量的辅助组件（如 Android 联机模块、轻量化胶水层）。
- **尊重用户选择的渲染器策略**：
  - 不默认预设 `MobileGL` 或其他渲染器，不静默自动下载。
  - 新用户首次启动前若未下载并选择渲染器，启动器将明确提示前往 **设置 → 渲染层** 自行下载与选择。
  - **SDL3 / MC 26.x+ 版本绝不强制切回 Vulkan 或篡改用户 `options.txt`**——完全信任用户手动选择的渲染器，若不兼容则由游戏自然报错。
- **硬件级超分与帧生成**：
  - iOS 端内置 **Apple MetalFX** 空间/时域超分与光流帧生成（支持防果冻、HUD 保护与单编码器低开销管线）。
  - Android 端内置全渲染器通用 **AMD FSR 3.1 (RCAS + 光流插帧)** 呈现代理层。
- **完整外设与局内触控编辑**：
  - iOS 端原生接入 `GCController`（MFi / Xbox / DualSense 手柄）、`GCMouse`（物理鼠标指针锁定、滚轮与侧键）、`GCKeyboard`（物理键盘直通）。
  - 内置局内触控按键拖拽编辑器与多套布局导入/导出。
- **智能内存调优与优雅生命周期**：
  - 自动探测设备物理内存与平台余量，支持全局自动内存与单版本独立内存覆盖。
  - 完整的 `AVAudioSession` 音频管理、前后台 GPU 安全挂起（防 `VK_ERROR_DEVICE_LOST` 闪退）及优雅退出通道。
- **全能资源与整合包生态**：
  - 支持微软正版登录、外置登录（`authlib-injector`）与离线账号，内置 3D 皮肤/披风预览。
  - 内置 Modrinth / CurseForge (MCIM) 搜索安装、Forge / NeoForge / Fabric / Quilt 自动安装、以及标准 `.mrpack` 整合包导入与导出。
  - 内置 **Sunrise / Horizon** 纯 Rust Minecraft 原生实验引擎双核切换。

---

## iOS 安装与 JIT 指南

### 侧载准备

优先选择支持「永久签名 + 自动 JIT」的工具：

1. **TrollStore** *(推荐)* —— 永久签名、自动启用 JIT、提升内存上限。兼容部分 iOS 版本。[从官方仓库下载](https://github.com/opa334/TrollStore)
2. **AltStore / SideStore** *(替代方案)* —— 需定期重签；首次设置需要电脑和 Wi-Fi。仅兼容**开发证书**（必须含 `com.apple.security.get-task-allow` 权限才能启用 JIT）。不支持分发证书签名服务。

> **注意**：仅从官方或可信来源下载侧载工具和 IPA 文件。越狱设备支持永久签名，但不建议在日常设备上越狱。

### 启用 JIT

JIT（即时编译）是流畅运行 Java 版 Minecraft 的前提（也是我们采用外部下载运行库与渲染器的原因）。请根据自身环境选择方案：

| 工具 | 需外部设备 | 需 Wi-Fi | 自动启用 | 备注 |
|------|:---:|:---:|:---:|-------|
| **TrollStore** | 否 | 否 | 是 | 首选方案，无需额外操作 |
| **StikDebug** | 仅首次 | 仅首次 | 是 | 初始设置后无需电脑/网络 |
| **SideStore** | 仅首次 | 仅首次 | 否 | 初始设置后无需电脑/网络 |
| **AltStore** | 是 | 是 | 是 | 需本地网络运行 AltServer |
| **Jitterbug** | 是（无 VPN 时） | 是 | 否 | 需手动触发 |
| **已越狱设备** | 否 | 否 | 是 | 系统级自动支持 |

### 首次启动步骤

1. 安装 IPA / TIPA 后打开 Quartz Launcher。
2. 前往 **设置 → 渲染层**，根据你的 Minecraft 版本**手动下载并选择一个渲染器**（如 MC 26.x+ 可选 MoltenVK / MobileGL，1.17–1.21 可选 MobileGL / MobileGlues / Zink，1.16.5 及以下可选 NG-GL4ES / ANGLE）。
3. 前往 **下载** 页面安装所需的 Minecraft 版本及 Mod 加载器，首次启动时启动器会自动拉取对应版本的 JRE 与轻量游戏核心运行库（LWJGL / SDL3 / OpenAL）。

---

## Android 安装说明

- 前往 [GitHub Actions](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/actions) 或 [Releases](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases) 下载 `arm64-v8a` APK 安装包。
- 首次启动前同样请先在 **设置 → 渲染层** 手动下载并选择渲染器（如 MobileGL、MobileGlues、Zink、NG-GL4ES、ANGLE 等）。
- Android 端内置轻量级 EasyTier 联机模块（无需额外环境即可组网联机；iOS 端受系统沙盒限制暂不支持虚拟网卡联机）。

---

## 引用的外部资源与对应许可证

Quartz Launcher 主体代码采用 **Apache License 2.0** 开源。以下游戏运行库、图形渲染器与原生引擎均通过**外部发行版（`runtime-assets`）或上游仓库按需动态下载**，不直接合入主仓库源码，各自严格保留并遵循其原始开源许可证：

| 外部组件 | 类别与用途 | 许可证 | 上游来源 |
|------|------|------|------|
| **LWJGL 3** | Java 游戏开发与 OpenGL/Vulkan/SDL 绑定 | BSD-3-Clause | [LWJGL/lwjgl3](https://github.com/LWJGL/lwjgl3) / [PojavLauncherTeam/lwjgl3](https://github.com/PojavLauncherTeam/lwjgl3) |
| **SDL3** | MC 26.3+ 窗口与输入后端 | zlib | [libsdl-org/SDL](https://github.com/libsdl-org/SDL) |
| **OpenAL Soft** | 跨平台 3D 音频引擎 | LGPL-2.0-or-later | [kcat/openal-soft](https://github.com/kcat/openal-soft) |
| **MoltenVK** | Vulkan 到 Apple Metal 转译层 | Apache-2.0 | [KhronosGroup/MoltenVK](https://github.com/KhronosGroup/MoltenVK) |
| **MobileGL** | 桌面 OpenGL 到 Vulkan / GLES 转译渲染器 | LGPL-2.1 / Apache-2.0 | [MobileGL-Dev/MobileGL](https://github.com/MobileGL-Dev) |
| **MobileGlues** | GLSL→SPIR-V→Metal/GLES 第三方渲染器 | LGPL-2.1 | [MobileGL-Dev/MobileGlues](https://github.com/MobileGL-Dev/MobileGlues) |
| **Mesa 3D (Zink / OSMesa / Turnip)** | OpenGL-over-Vulkan 与开源 Adreno Vulkan 驱动 | MIT | [freedesktop/mesa](https://gitlab.freedesktop.org/mesa/mesa) |
| **MetalANGLE / TinyGL4ANGLE** | OpenGL ES 到 Apple Metal 转译层 | BSD-2-Clause / MIT | [khanhduytran0/MetalANGLE](https://github.com/khanhduytran0/MetalANGLE) |
| **GL4ES / NG-GL4ES** | OpenGL 1.x/2.x 到 GLES 转译（老版本兼容） | MIT | [ptitSeb/gl4es](https://github.com/ptitSeb/gl4es) |
| **Metallum / Mithril** | Apple Metal 实验性 OpenGL 渲染器 | 见各自上游声明 | [Prisma-Minecraft-iOS-Launcher2](https://github.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2) |
| **FreeType** | 字体光栅化库 | FTL / GPL-2.0 | [freetype/freetype](https://gitlab.freedesktop.org/freetype/freetype) |
| **shaderc / SPIRV-Cross** | 着色器编译与跨语言转译 | Apache-2.0 | [google/shaderc](https://github.com/google/shaderc) · [KhronosGroup/SPIRV-Cross](https://github.com/KhronosGroup/SPIRV-Cross) |
| **OpenJDK Mobile / Azul Zulu JDK** | Java 运行时环境（JRE 8 / 17 / 21 / 25） | GPL-2.0 with Classpath Exception | [OpenJDK](https://openjdk.org/) · [Azul Zulu](https://www.azul.com/downloads/?package=jdk) |
| **Caciocavallo** | Java 8 AWT 运行时兼容框架 | GPL-2.0 with Classpath Exception | [PojavLauncherTeam/caciocavallo](https://github.com/PojavLauncherTeam/caciocavallo) |
| **JNA (`libjnidispatch`)** | Java 原生库调用桥 | Apache-2.0 / LGPL-2.1 | [java-native-access/jna](https://github.com/java-native-access/jna) |
| **authlib-injector** | 外置登录（Yggdrasil）认证注入器 | AGPL-3.0 | [yushijinhun/authlib-injector](https://github.com/yushijinhun/authlib-injector) |
| **EasyTier** | Android 端去中心化 P2P 虚拟局域网联机核心 | Apache-2.0 | [EasyTier/EasyTier](https://github.com/EasyTier/EasyTier) |
| **Sunrise / Horizon** | 纯 Rust Minecraft 26.3 实验性原生引擎 | 见上游子模块许可 | [sunrise-org/sunrise](https://github.com/sunrise-org/sunrise) |

额外感谢 [Modrinth](https://modrinth.com)、[BMCLAPI](https://bmclapidoc.bangbang93.com)、[MCIM](https://www.mcimirror.top/) 与 [MCHeads](https://mc-heads.net) 提供的社区镜像与内容服务，以及 [PojavLauncher](https://github.com/PojavLauncherTeam/PojavLauncher_iOS)、[Amethyst-iOS](https://github.com/AngelAuraMC/Amethyst-iOS)、[FoldCraftLauncher](https://github.com/FCL-Team/FoldCraftLauncher) 与 [ZalithLauncher2](https://github.com/ZalithLauncher/ZalithLauncher2) 生态的先驱探索。

---

## 许可证

本项目主体源代码依据 **Apache License 2.0** 授权发布，完整条款见仓库根目录 [`LICENSE`](./LICENSE) 文件；第三方组件声明见 [`THIRD_PARTY_NOTICES.md`](./THIRD_PARTY_NOTICES.md)。

> **Minecraft EULA 合规声明**：Quartz Launcher 是独立的非官方第三方启动器，与 Mojang Studios 或 Microsoft Corporation 无任何从属或合作关系。本启动器不分发任何 Minecraft 客户端或游戏资产文件；加入正版服务器需拥有正版 Minecraft: Java Edition 账号。

---

## 社区与联系方式

- **QQ 群：1126547426** -- 用户交流、反馈与构建发布通知（启动器的“关于”页也展示群号，支持一键复制）。
- **官方网站与完整文档**：<https://gsjsjzhznsz.github.io/Rust-Minecraft-Launcher/>
- **问题反馈（Issues）**：<https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/issues>

---

## 捐赠支持

如果您觉得这个项目对您有价值，欢迎通过 **[爱发电](https://afdian.com/a/yiqiu4178)** 或 **[微信赞赏码](./donate.png)** 进行捐赠支持。

<p align="center">
  <img src="./donate.png" alt="微信赞赏码" width="220" />
</p>
