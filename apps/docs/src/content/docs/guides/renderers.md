---
title: 渲染器与外置运行库
description: 了解 Quartz Launcher 全外置按需下载架构、严格尊重用户选择的渲染器策略，以及 iOS / Android 各渲染器选型指南。
---

## 核心分发原则（v0.2.109+）

自 **v0.2.109** 起，Quartz Launcher 遵循四条透明、克制的资源策略：

1. **所有图形渲染器默认不内置**：安装包不再预装 MobileGL、Zink、NG-GL4ES、MoltenVK 等大体积渲染器，全部托管于 GitHub Release `runtime-assets` 或插件源按需下载。
2. **所有游戏运行库外部按需下载**：LWJGL3、SDL3、OpenAL Soft、FreeType、Shaderc、SPIRV-Cross 与各版本 JRE 均在首次启动前按需下载到应用可写目录，大幅缩减安装包与代码仓库体积。
3. **不预设默认渲染器、不静默自动下载**：新用户未下载或未选择渲染器时，点击启动会直接提示前往 **设置 → 渲染层** 下载并选择，绝不在后台偷偷下载或强塞 MobileGL。
4. **完全信任用户选择，SDL 不强切 Vulkan**：启动器不再篡改用户的 `options.txt`（不再强写 `preferredGraphicsBackend:"vulkan"`），也不会在后台偷偷把你选的渲染器替换成别的渲染器——选择什么就跑什么，若与游戏版本不兼容则交由游戏自然报错。

---

## iOS 渲染器选型参考

| 渲染器 ID | 名称 | 适用 MC 版本 | 特点与说明 |
|---|---|---|---|
| `ios-moltenvk` | **MoltenVK** | MC 26.2 / 26.3 / 26.4+ | 原生 Vulkan 1.4.3 直通 Apple Metal，零 OpenGL 转译开销 |
| `ios-mobilegl-moltenvk` | **MobileGL** | MC 1.17 – 26.4 | 桌面 OpenGL → MoltenVK 直连，高版本通用主力 |
| `ios-mobileglues` | **MobileGlues** | MC 1.17 – 26.x | GLSL → SPIR-V → Metal，适合光影与大量 Mod 场景 |
| `ios-zink26` / `ios-zink` | **Zink (Mesa 26 / 25)** | MC 1.17 – 26.x | 完整 Mesa OpenGL 4.x 实现，Sodium / Iris 光影兼容性好 |
| `ios-metallum` | **Metallum** | MC 1.17+ | OpenGL 直转 Apple Metal 实验后端 |
| `ios-mithril` | **Mithril** | MC 1.17+ | 轻量级 Metal 桌面 GL 实验性能档 |
| `ios-angle` | **ANGLE (Metal GLES)** | MC 1.12 – 1.21 | TinyGL4ANGLE + MetalANGLE，中旧版本兼容稳健 |
| `ios-nggl4es` | **NG-GL4ES** | MC 1.5.2 – 1.16.5 | 固定管线 OpenGL 1.x/2.x 老版本首选，轻量省电 |

---

## Android 渲染器选型参考

| 渲染器 ID | 名称 | 适用 MC 版本 | 特点与说明 |
|---|---|---|---|
| `mobilegl` | **MobileGL** | MC 1.17 – 26.x | DirectVulkan / DirectGLES 双后端，现代版本高性能 |
| `mobileglues` | **MobileGlues** | MC 1.17 – 26.x | 高版本光影与 Mod 兼容表现优秀 |
| `zink` | **Zink (Mesa)** | MC 1.17 – 26.x | 完整桌面 OpenGL 特性；骁龙 Adreno 设备可配合 Turnip 开源驱动 |
| `nggl4es` | **NG-GL4ES** | MC 1.12 – 26.x | 新一代 GLES3 转译，兼顾广泛兼容与轻量化 |
| `gl4es` | **GL4ES** | MC 1.5.2 – 1.21.4 | 经典 GLES2 转译，老版本稳定省电 |
| `angle` | **ANGLE** | MC 1.12 – 1.21 | Vulkan/GLES 转译兜底方案 |

:::tip
你可以在 **版本管理 → 单版本设置** 中为单个实例指定专属渲染器覆盖，也可以选择「跟随全局」统一使用设置页中选定的渲染器。
:::
