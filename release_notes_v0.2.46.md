# v0.2.46 · iOS 适配立项（M-i0 地基）

参考项目：**Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher**（Amethyst-iOS-MyRemastered fork，
Pojav iOS 谱系）。本版完成 iOS 侧载链路的全部地基：参考调研、壳工程、启动桥契约、
Rust 平台分支、CI 产包。完整方案见 **docs/IOS-ADAPTATION-PLAN.md**。

## 一、iOS 适配方案文档（docs/IOS-ADAPTATION-PLAN.md）

基于 Prisma 实码调研（Natives 339 个 ObjC 文件 + JavaApp + entitlements 三件套）逐项定案：

- **JVM 机制**：iOS 无独立进程（fork 禁止），同进程 `dlopen libjli.dylib → JLI_Launch`
  分线程启动（`HACK_IGNORE_START_ON_FIRST_THREAD=1`）；错误码对齐 Prisma
  （-1 JIT / -2 JLI 符号缺失 / -3 无 JRE / -4 dlopen 失败 / -5 JVM 已创建）；
  进程内 JVM 只能创建一次，Forge headless 直装需 exit 抑制（libjli dummyTimer
  线程会 exit(0) 带走 app）。
- **JIT 矩阵**：TrollStore（自动）/ AltStore / SideStore / StikDebug（内置轨）/
  JitStreamer-EB / iOS 26+ UniversalJIT26 脚本 + TXM 硬件断点，120s 有界等待。
- **渲染链**：MobileGL-MoltenVK（Vulkan 直连主推）/ zink / gl4es + FSR1 Metal
  呈现层拦截；Prisma 已定案三类画面根因（EGL 常量对调、1x 钉扎、SDL3 点/像素
  分裂）与输入像素/点语义错配——M-i2 直落结论不踩坑。
- **MC 26.3 SDL3**：Prisma `sdl3_hook.m` 模式 + 打补丁 libSDL3.dylib
  （uikit 触摸穿透 / 文本框重挂 / 宿主视图嵌入），与 v0.2.45 Android SDL 适配同源。
- **分发**：`.tipa`（TrollStore 直装）/ 未签名 `.ipa`（AltStore/SideStore 重签）；
  entitlements 三件套（TrollStore 全量含 no-sandbox/memorystatus/AGX IOKit；
  侧载版按 Prisma Task91 教训不预写 increased-memory-limit 防内存状态误报）。
- **里程碑**：M-i0 地基（本版）→ M-i1 可启动（iOS JRE pack + JLI 实装 + JIT 轨）
  → M-i2 可玩（EGL 桥 + 渲染器 + 输入 + SDL3）→ M-i3 全功能。

## 二、gen/apple 壳工程（XcodeGen，提交进仓库）

- `project.yml`：target `quartz-shell-tauri_iOS`，iOS 14.0+，arm64；
  渲染值按 tauri-cli 2.x 口径逐项核对（app.name=Cargo 包名 / libapp.a 输出名 /
  Externals/{arch}/{config} 落位 / frontendDist 由 tauri-build 编译期嵌入——
  与 Android 同机制）；Info.plist 含 UIFileSharingEnabled（文件 App 导入整合包/
  JRE）、NSLocalNetworkUsageDescription（联机）、iPad 全向支持；
  pre-build script 双模式：CI 预构建跳过 / 本地 `tauri ios dev` 自行 cargo
  （官方模板渲染 cargo-tauri 绝对路径换机失效的偏差，有注释认证）。
- `Sources/quartz-shell-tauri/main.mm + bindings`：Tauri mobile_entry 入口
  （`ffi::start_app` 由既有 `#[tauri::mobile_entry_point]` 导出）。
- **entitlements 三件套**：quartz-trollstore / quartz-sideload / quartz-debug
  （get-task-allow=JIT 前提全渠道必备；TrollStore 渠道 no-sandbox 自启 JIT +
  AGX/IOSurface IOKit 白名单为 M-i2 渲染链预埋）。
- AppIcon：app-icon.png → 1024 单尺寸（PIL 去透明通道铺深色底）。
- Podfile / LaunchScreen.storyboard / ExportOptions.plist 按模板落位。

## 三、iOS 启动桥契约（QuartzIosBridge ObjC + ios_bridge.rs Rust 对端）

- **ObjC 侧**（gen/apple/Sources/QuartzIosBridge/QuartzIosBridge.m）：
  `quartz_ios_probe_environment`（JIT 状态 csops 探测 + TrollStore 特征 + JRE
  就绪检查 + 设备信息，JSON 回传）、`quartz_ios_launch_game`（env 装配
  JAVA_HOME/LD_LIBRARY_PATH 依赖先行、dlopen libjli RTLD_GLOBAL、argv 装配、
  JLI_Launch 分线程）、`quartz_ios_last_error`（dlerror 原文回传——Android
  v0.2.44「252 只有数字」教训 iOS 版不重演）；
  进程内 JVM 单次创建守卫（-5）。
- **Rust 侧**（apps/shell-tauri/src-tauri/src/ios_bridge.rs，`#[cfg(target_os="ios")]`）：
  extern C 绑定 + `launch_in_process`（LaunchPlan → plan_json、日志文件头、
  `launch://log` / `launch://exit` 事件契约与 Android 完全一致）+
  `preflight_info`（launch_preflight 的 iOS 数据源）+
  `jre_root_for`（QUARTZ_JRES_ROOT 统一注入，对齐 Android quartz-root.txt 防漂移惯例）。

## 四、Rust 平台分支（iOS 首批接入）

- `crates/quartz-core/src/paths.rs`：`game_root()` iOS 分支 =
  `$HOME/Documents/quartz-game`（沙盒容器，UIFileSharingEnabled 暴露给文件 App；
  壳层 init_storage 会经 set_runtime_root 注入精确值，此处为早期调用回退）。
- `shell lib.rs`：
  - `init_storage` iOS 分支：mode=`ios-sandbox`（无权限分级），jres 根注入
    `QUARTZ_JRES_ROOT`；**顺手修复既有编译隐患**——quartz-root.txt 段落
    `resolve_android_internal()` 调用补 `#[cfg(target_os="android")]` 门控
    （Android-only 函数被无门控调用，iOS/桌面 target 首编必炸）；
  - `launch_game` 三分流：android → game_bridge / **ios → ios_bridge** / 桌面 → spawn_game；
  - `stop_game` iOS 分支：同进程 JVM 无法 SIGKILL（会带走启动器），M-i0 返回
    未终止（M-i1 接优雅退出）。
- `tauri.conf.json`：`bundle.ios.minimumSystemVersion = 14.0`；版本 0.2.45→0.2.46。

## 五、CI（.github/workflows/ios.yml）

- `macos-15-arm64`（Apple Silicon）：rustup aarch64-apple-ios → UI 构建 →
  cargo build staticlib → libapp.a 落位 Externals → xcodegen → xcodebuild
  （CODE_SIGNING_ALLOWED=NO）→ 未签名 `.ipa` + `.tipa`；
- 手动触发可指定 release_tag 直接发 Release（与 android.yml 同款输入）；
- iOS target 编译验证由本流水线承担（沙盒无 Apple SDK，macOS runner 天然具备）。

## 验证

quartz-core 123 测试全绿 + fmt 全绿 + clippy 与基线持平（无新增）+
svelte-check 0 错误 + ios.yml/project.yml YAML 与 entitlements plist/JSON
语法校验全过 + AppIcon 1024 产出核验。版本 0.2.45→0.2.46 三处同步
（tauri.conf.json / src-tauri Cargo.toml / src-tauri Cargo.lock）。

## 下一步（M-i1 预告）

iOS JRE pack 收编（runtime-assets ios/aarch64，完整性校验复用 v0.2.45 同款
libjvm 大小阈值 + ELF ABI 抽检）→ JLI_Launch 实装联调（TrollStore 实机）→
JIT 引导轨 → stdout/stderr 重定向与 exit 抑制。
