# Quartz Launcher 架构设计（v0.2.109）

> 以 **Rust 核心**统一跨端逻辑（版本解析、并发下载、账号认证、实例与整合包管理、JVM 自动调优、崩溃诊断），以 **Tauri 2 + Svelte 5** 构建单仓统一前端壳层，并以 **全外置按需下载** 模式分发游戏运行库与图形渲染器。

## 1. 工作区结构

```text
Rust-Minecraft-Launcher/
├── crates/
│   ├── quartz-core/      # 启动器大脑：版本清单、下载器、账号、渲染器目录、LWJGL/JRE 外置下载、整合包、JVM 调优、崩溃分析
│   ├── quartz-app/       # 应用服务层与 iOS/Android 统一配置编排
│   ├── quartz-cli/       # 命令行工具与无头回归测试入口
│   ├── quartz-ffi/       # 通用 C ABI 绑定层
│   ├── quartz-bridge/    # Android 侧显示桥（libpojavexec.so）与 GLES 3.0 FSR 3.1 呈现代理
│   ├── quartz-ios-host/  # iOS 侧 Rust 宿主核心（pojav 契约、EGL/Metal 上下文桥接）
│   └── quartz-upscale/   # 跨平台超分与帧生成策略核心（MetalFX / FSR 3.1 Pacer & Shaders）
├── apps/
│   ├── shell-tauri/      # 唯一正式前端与移动端壳层（Tauri 2 + Svelte 5 + iOS ObjC 桥 + Android Gradle 工程）
│   └── docs/             # 官方文档与交互演示站点（Astro + Starlight MD3 → GitHub Pages）
└── scripts/              # Android/iOS 构建辅助脚本与轻量兼容胶水源码
```

> 注：历史上的 `apps/shell-uikit` 与 `crates/quartz-uikit-ffi` 实验壳已于 v0.2.109 彻底移除，全端统一收敛至 `apps/shell-tauri`。

## 2. 外置运行库与渲染器分发模型

为保持仓库整洁、减小安装包体积并保持主项目 **Apache-2.0** 许可证清晰：

1. **所有图形渲染器外置**：`BUNDLED_RENDERER_IDS_IOS` 与 `BUNDLED_RENDERER_IDS_ANDROID` 均为空集合；安装包不预装任何渲染器。
2. **所有游戏运行期大体积原生库外置**：iOS 的 `lwjgl-ios.jar`、`libSDL3.dylib`、`libopenal_impl.dylib`、`libfreetype.dylib`、`libshaderc_impl.dylib`、`libspirv-cross*.dylib` 等统一打包为 `quartz-ios-runtime-core-arm64.zip` 托管于 `runtime-assets` 发行版，首次启动时按需下载至沙盒可写目录；Android 端同样走 `quartz-lwjgl3-android-arm64.zip` 按需下载。
3. **仅保留极轻量无 JIT 资产**：如 Android 端 EasyTier 联机模块、iOS 端 `<500 KB` 的 `libquartzjlihook.dylib`、JNA 胶水与 Caciocavallo 兼容桩。
4. **严格尊重用户渲染器选择**：
   - 默认激活渲染器 ID 为空（不预设 `MobileGL`）。
   - 启动前若未选择或未下载渲染器，直接阻止启动并提示用户前往「设置 → 渲染层」下载选择（不静默自动下载）。
   - `resolve_effective_renderer()` 始终原样透传用户选择的渲染器；iOS 端不再强制改写 `options.txt` 的 `preferredGraphicsBackend:"vulkan"`。

## 3. 平台宿主层

- **iOS (`apps/shell-tauri/src-tauri/gen/apple/Sources/QuartzIosBridge/`)**：
  - 同进程 `JLI_Launch` 宿主，配合 `libquartzjlihook.dylib` 解决 dyld4 `_main` 导出问题。
  - `QuartzGameController` 统一接入 `GCController`、`GCMouse`（指针锁定 + 滚轮 + 侧键）与 `GCKeyboard`。
  - `QuartzLifecycle` 负责 `AVAudioSession` 音频管理与前后台 GPU 挂起保护，避免切后台触发 `VK_ERROR_DEVICE_LOST`。
  - `QuartzMetalFXUpscaler` 提供单编码器 MetalFX 超分与光流帧生成。
  - `quartz_ios_stop_game()` 向 SDL3 推送 `SDL_EVENT_QUIT` 并释放指针捕获，实现优雅退出。
- **Android (`apps/shell-tauri/src-tauri/src/game_bridge.rs` + `crates/quartz-bridge/`)**：
  - 独立 `:game` 子进程运行 JVM，与启动器 UI 进程隔离，支持安全停止与重拉。
  - 集成 `quartz-bridge` Rust 显示桥与全渲染器通用 GLES 3.0 FSR 3.1 代理。
  - 支持内置 EasyTier 虚拟局域网联机。

## 4. CI 质量门禁

- `.github/workflows/ci-test.yml` 在每次 PR 与 `main` 推送时并行执行三道门禁：
  1. `cargo test --workspace --lib`（全工作区 Rust 单元测试）
  2. `svelte-check` + `vite build`（前端全量类型检查与生产构建）
  3. `xcrun clang -fsyntax-only`（macOS runner 上对所有 iOS Objective-C 源码做编译检查）
