---
title: 架构设计
description: Quartz Launcher v0.2.109 Rust 核心、Tauri 2 + Svelte 5 统一壳层与全外置运行库架构说明。
---

## 核心理念

Quartz Launcher 将启动器的核心业务（版本解析、并发下载、账号认证、实例管理、JVM 自动调优、崩溃诊断、整合包导入导出）统一沉淀在纯 Rust 工作区中，UI 与跨平台壳层统一收敛至 **Tauri 2 + Svelte 5**（历史上的实验性 UIKit 壳已于 v0.2.109 彻底移除），并通过 **全外置按需下载** 模式分发游戏运行库与图形渲染器。

## 仓库分层

- `crates/quartz-core`：核心引擎（版本清单、并发下载与镜像回退、账号认证、渲染器目录与外置下载、LWJGL/JRE 外置下载、`.mrpack` 整合包、JVM 调优、崩溃分析）。
- `crates/quartz-app`：应用编排层与跨平台配置管理。
- `crates/quartz-bridge`：Android 侧 Rust 显示桥（`libpojavexec.so`）与全渲染器通用 GLES 3.0 FSR 3.1 呈现代理。
- `crates/quartz-ios-host`：iOS 侧 Rust 宿主核心与 `pojav` 契约层。
- `crates/quartz-upscale`：跨平台超分与帧生成 Pacer / 着色器核心。
- `apps/shell-tauri`：唯一正式前端与移动端壳层（Svelte 5 UI + Tauri 2 Rust 后端 + iOS ObjC 桥接 + Android Gradle 工程）。
- `apps/docs`：Astro + Starlight MD3 官方文档与在线演示站点。

## 外置按需分发与 CI 门禁

- **瘦身分发**：所有图形渲染器与大型游戏运行库（LWJGL3、SDL3、OpenAL、FreeType、Shaderc、SPIRV-Cross、JRE）均托管于 `runtime-assets` 发行版按需下载；主安装包仅保留轻量无 JIT 资产。
- **三路 CI 质量门禁**：每次 PR 与 `main` 提交自动并行运行 `cargo test --workspace --lib`、前端 `svelte-check + vite build`、以及 macOS runner 上的 iOS Objective-C 编译检查。
