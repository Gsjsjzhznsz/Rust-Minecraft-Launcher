---
title: 外部资源与开源许可证
description: Quartz Launcher 主体采用 Apache License 2.0 开源；所有外部动态下载的运行库、渲染器与引擎保留各自原始开源许可证。
---

## 主项目许可证：Apache License 2.0

Quartz Launcher 主体源代码（Rust 核心、Tauri 壳层、Svelte 5 前端及文档站点）依据 **[Apache License 2.0](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/blob/main/LICENSE)** 开源发布。

自 **v0.2.109** 起，所有第三方图形渲染器与游戏运行期原生库均已从主仓库与默认安装包中剥离，改为通过外部发行版（`runtime-assets`）或上游仓库**按需动态下载**。

---

## 外部运行库、渲染器与组件许可证总表

| 组件名称 | 用途说明 | 开源许可证 | 上游项目 |
|---|---|---|---|
| **LWJGL 3** | Java 游戏开发与 OpenGL/Vulkan/SDL3 绑定 | BSD-3-Clause | [LWJGL/lwjgl3](https://github.com/LWJGL/lwjgl3) |
| **SDL3** | MC 26.3+ 窗口与输入后端 | zlib | [libsdl-org/SDL](https://github.com/libsdl-org/SDL) |
| **OpenAL Soft** | 跨平台 3D 音频库 | LGPL-2.0-or-later | [kcat/openal-soft](https://github.com/kcat/openal-soft) |
| **MoltenVK** | Vulkan 到 Apple Metal 转译层 | Apache-2.0 | [KhronosGroup/MoltenVK](https://github.com/KhronosGroup/MoltenVK) |
| **MobileGL** | 桌面 OpenGL 到 Vulkan / GLES 渲染器 | LGPL-2.1 / Apache-2.0 | [MobileGL-Dev](https://github.com/MobileGL-Dev) |
| **MobileGlues** | GLSL → SPIR-V → Metal / GLES 渲染器 | LGPL-2.1 | [MobileGL-Dev/MobileGlues](https://github.com/MobileGL-Dev/MobileGlues) |
| **Mesa 3D (Zink / OSMesa / Turnip)** | OpenGL-over-Vulkan 与 Adreno Turnip 驱动 | MIT | [freedesktop/mesa](https://gitlab.freedesktop.org/mesa/mesa) |
| **MetalANGLE / TinyGL4ANGLE** | OpenGL ES 到 Apple Metal 转译 | BSD-2-Clause / MIT | [khanhduytran0/MetalANGLE](https://github.com/khanhduytran0/MetalANGLE) |
| **GL4ES / NG-GL4ES** | OpenGL 1.x/2.x 到 GLES 转译 | MIT | [ptitSeb/gl4es](https://github.com/ptitSeb/gl4es) |
| **FreeType** | 字体光栅化引擎 | FTL / GPL-2.0 | [freetype/freetype](https://gitlab.freedesktop.org/freetype/freetype) |
| **shaderc / SPIRV-Cross** | 着色器编译与跨语言转译 | Apache-2.0 | [google/shaderc](https://github.com/google/shaderc) · [SPIRV-Cross](https://github.com/KhronosGroup/SPIRV-Cross) |
| **OpenJDK / Azul Zulu JDK** | Java 运行时（JRE 8 / 17 / 21 / 25） | GPL-2.0 with Classpath Exception | [OpenJDK](https://openjdk.org/) · [Azul Zulu](https://www.azul.com/downloads/?package=jdk) |
| **Caciocavallo** | Java 8 AWT 运行时兼容框架 | GPL-2.0 with Classpath Exception | [PojavLauncherTeam/caciocavallo](https://github.com/PojavLauncherTeam/caciocavallo) |
| **JNA (`libjnidispatch`)** | Java 原生库调用桥 | Apache-2.0 / LGPL-2.1 | [java-native-access/jna](https://github.com/java-native-access/jna) |
| **authlib-injector** | 外置登录（Yggdrasil）认证注入器 | AGPL-3.0 | [yushijinhun/authlib-injector](https://github.com/yushijinhun/authlib-injector) |
| **EasyTier** | Android 端去中心化 P2P 虚拟局域网联机核心 | Apache-2.0 | [EasyTier/EasyTier](https://github.com/EasyTier/EasyTier) |
| **Tauri 2** | 跨平台系统 WebView 应用壳 | Apache-2.0 / MIT | [tauri-apps/tauri](https://github.com/tauri-apps/tauri) |
| **Svelte 5** | 响应式前端 UI 框架 | MIT | [sveltejs/svelte](https://github.com/sveltejs/svelte) |
| **skinview3d** | 3D Minecraft 皮肤与披风预览器 | MIT | [bs-community/skinview3d](https://github.com/bs-community/skinview3d) |

---

## Minecraft EULA 合规声明

Quartz Launcher 是独立的非官方第三方启动器，与 Mojang Studios、Microsoft Corporation、Xbox Game Studios 无任何从属、授权或合作关系。本启动器不分发任何 Minecraft 客户端或游戏资产文件；加入正版服务器需使用已购买正版 Minecraft: Java Edition 的 Microsoft 账号。
