---
title: 安装与 JIT 指南
description: 在 iOS（TrollStore / AltStore / SideStore / StikDebug）与 Android 设备上安装并配置 Quartz Launcher。
---

## iOS 安装与侧载

### 1. 侧载工具准备

优先选择支持「永久签名 + 自动 JIT」的工具：

1. **TrollStore（推荐）**：永久签名、自动启用 JIT、提升内存上限，兼容对应 iOS 版本。可从 [TrollStore 官方仓库](https://github.com/opa334/TrollStore) 获取。
2. **AltStore / SideStore（替代方案）**：需定期重签，首次设置需要电脑和 Wi-Fi。仅兼容**开发证书**（必须包含 `com.apple.security.get-task-allow` 权限才能启用 JIT），不支持分发证书签名服务。

:::caution
仅从官方或可信来源下载侧载工具和 IPA / TIPA 文件。因使用非官方软件导致的设备问题，作者不承担责任。
:::

### 2. 下载安装包

- **正式版**：前往 [GitHub Releases](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases) 下载对应平台的 `.ipa` / `.tipa`。
- **最新开发构建**：前往 [GitHub Actions](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/actions) 的 `iOS IPA CI` 下载最新 `ios-ipa` 产物。

### 3. 启用 JIT（即时编译）

JIT 是流畅运行 Java 版 Minecraft 的前提（也正是 Quartz 将游戏运行库与渲染器全部外置下载的技术基础）。请根据设备环境选择方案：

| 工具 | 需外部设备 | 需 Wi-Fi | 自动启用 | 备注 |
|---|:---:|:---:|:---:|---|
| **TrollStore** | 否 | 否 | 是 | 首选方案，无需额外操作 |
| **StikDebug** | 仅首次 | 仅首次 | 是 | 初始设置后无需电脑/网络 |
| **SideStore** | 仅首次 | 仅首次 | 否 | 初始设置后无需电脑/网络 |
| **AltStore** | 是 | 是 | 是 | 需本地网络运行 AltServer |
| **Jitterbug** | 是（无 VPN 时） | 是 | 否 | 需手动触发 |
| **已越狱设备** | 否 | 否 | 是 | 系统级自动支持 |

---

## Android 安装

1. 前往 [GitHub Releases](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases) 或 [GitHub Actions](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/actions) 的 `Android APK CI` 下载 `Quartz.apk`（`arm64-v8a`）。
2. 在 Android 设备上直接安装 APK，无需 Root 或额外 JIT 工具。
3. Android 端内置轻量级 **EasyTier** 联机核心，开箱即可进行 P2P 虚拟局域网联机。

---

## 首次启动必做步骤

1. 打开 Quartz Launcher，前往 **设置 → 渲染层**。
2. **手动下载并选择一个渲染器**（启动器不会默认选中 `MobileGL`，也不会静默自动下载）。
3. 前往 **下载** 页面安装 Minecraft 版本与加载器；首次点击启动时，启动器会自动拉取对应版本的 JRE 与轻量游戏核心运行库（LWJGL / SDL3 / OpenAL）。
