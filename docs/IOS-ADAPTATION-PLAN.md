# Quartz iOS 适配方案（v0.2.46 立项）

> 状态：**M-i0 地基已落地（v0.2.46）→ M-i1 可启动已落库（v0.2.49）**。
> 参考项目：**Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher**（Amethyst-iOS-MyRemastered fork，
> Objective-C，同属 Pojav iOS 谱系）+ Prisma-Minecraft-iOS-Launcher2（Fluent UI 测试线）。
> 目标：Quartz（Tauri 2 + Svelte + Rust）跑通 iOS 侧载链路，iPad 优先，iPhone 可用。

---

## 1. 背景与目标

Quartz 定位五端（Android / iOS / ARM macOS / ARM Windows / 鸿蒙 NEXT）。Android 端自
v0.2.38 起全链路可用（进程内 `:game` JVM + quartz-bridge 显示桥 + SDL3 适配 + 3D 皮肤
预览），iOS 是 ROADMAP M1 里程碑最后一个未启动的移动端。

iOS 适配的最终验收口径：

1. **侧载安装可跑**：TrollStore（首选）/ AltStore / SideStore 三渠道安装 `.ipa`/`.tipa`；
2. **启动器完整**：Svelte UI 全功能（账号 / 下载 / 实例 / 模组 / 设置 / 日志）；
3. **游戏可玩**：MC Java 26.x 进程内 JVM 启动，触屏可操作；
4. **CI 可产包**：GitHub Actions macOS runner 产出未签名 `.ipa` + TrollStore `.tipa`。

## 2. 参考项目调研（Prisma / Amethyst 结论）

Prisma 谱系：`PojavLauncherTeam/PojavLauncher_iOS → herbrine8403/Amethyst-iOS-MyRemastered
→ Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher`。仓库结构 `Natives/`（339 个 ObjC 文件）、
`JavaApp/`（Java 侧 stub）、`patches/`、`ThirdParty/`、`entitlements.*.xml` 三件套、
`Makefile`（IPA/构建流水线）。以下结论全部来自实码核对（2026-12-02）：

### 2.1 JVM 进程内启动（核心机制）

- **不是静态链接 JVM**：dlopen `libjli.dylib` → 取 `JLI_Launch` 符号 → 分线程启动 JVM
  （`HACK_IGNORE_START_ON_FIRST_THREAD=1`）。JavaLauncher.h 定义了完整错误码：
  `-1` JIT 未启用/需重启、`-2` JLI_Launch 符号缺失、`-3` 无可用 JRE 运行时、
  `-4` dlopen libjli 失败、`-5` 进程内 JVM 已创建过（必须重启 app）。
- **进程内 JVM 只能创建一次**（二次 JLI_Launch 必崩）——`JVMUsedInProcess()` 全局态。
- iOS **没有独立游戏进程**（fork 被禁）：Android 的 `:game` 进程隔离在 iOS 上不存在，
  游戏 JVM 与启动器同进程，游戏崩溃即 app 崩溃 → 崩溃分析（hs_err 分型）比 Android 更
  重要，Prisma 自带 CrashAnalyzer。
- **headless JVM 复用同一机制**：Forge/NeoForge 直装的 processors 在同进程跑
  `install_profile`，需要 exit 抑制（libjli 的 dummyTimer 线程会 `exit(0)` 带走整个
  app → hook exit 改 `pthread_exit`，`g_ame_suppressJvmExit` 标志位）。
- **JRE 运行时**：预编译 OpenJDK iOS port（libjvm.dylib/libjli.dylib，aarch64），
  tar.xz 包导入（文件 App 选包解压）或镜像中心下载（PLMirrorCenter）。JRE 管理页
  LauncherPrefManageJREViewController 支持多版本并存（8/17/21/25）。

### 2.2 JIT 方案矩阵（iOS 最大平台限制）

| 工具 | 需外部设备 | 自动启用 | 说明 |
| --- | --- | --- | --- |
| TrollStore | 否 | 是 | 永久签名 + 自动 JIT + 内存上限提升，首选 |
| AltStore | 是 | 是 | 需本地 AltServer |
| SideStore | 仅首次 | 否 | 初始设置后独立 |
| StikDebug | 否 | 否 | 内置轨 jit_enabler=builtin/auto 优先（Task294） |
| JitStreamer-EB | Wi-Fi | 否 | 深链 stikjit:// 申请 |
| iOS 26+ | — | — | UniversalJIT26.js 脚本 + TXM 硬件断点（brk #0x69） |

- JIT 判定用 csops 检查签名 entitlement（get-task-allow）；
- iOS 26+ 无活跃调试器时自动重附 JIT 脚本（游戏/Forge 安装两条路径都要）；
- Prisma v6+ 已把「JIT 工具选择」做成七选一设置项，各工具分发正确的 URL scheme。

### 2.3 渲染链路

- **Surface**：GameSurfaceView（CALayer + IOSurface / CAMetalLayer），SurfaceViewController
  全屏承载，iPadOS 26 多窗口可用（UIRequiresFullScreen 已移除）；
- **EGL 桥**（egl_bridge.m / gl_bridge.m）：拦截 MC 的 EGL/GL 调用转发到渲染器 dylib；
- **渲染器矩阵**：MobileGL（Vulkan 直连 = MoltenVK 呈现、GLES、OpenGL 4.0 Mithril）、
  zink（Mesa 25.0.7，GL→Vulkan→Metal）、gl4es、ANGLE Metal、tinygl4angle；
- **每实例渲染器单选**（设置页全局退役），1.17+ 自动解析 MobileGL Vulkan 直连；
- **FSR 1.0 超分**：Metal 呈现层拦截方案（私有低分辨率交换层 + EASU/RCAS 移植
  Metal），MobileGL/zink 全后端支持；
- **分辨率链路**：EGL 查询常量对调、1x 渲染钉扎、SDL3 点/像素尺寸分裂三类根因已由
  Prisma 定案（原生 2x retina 1:1 渲染）；**输入桥像素/点语义错配**同理已定案；
- **帧率解锁三层**：Java 层（enableVsync=false + maxFps=260）→ EGL 层
  （eglSwapInterval(0) → zink IMMEDIATE present mode）→ native 层拦截
  glfwSwapInterval(1)；
- MoltenVK 1.4.3 + MVK_CONFIG_LOG_LEVEL=2 抑制日志刷屏。

### 2.4 MC 26.3 SDL3 通路

- 26.2 走 LWJGL/GLFW，26.3+ 走 SDL3（与 Quartz Android v0.2.45 的 SDL 适配同构）；
- Prisma 把 ZL2 Android 的 `sdl_hook.c` 移植为 `Natives/sdl3_hook.m`（ES profile
  强制、主窗口复用、Vulkan 加载器句柄共享、EGL 兼容重试）；
- 随包发布打补丁的 `libSDL3.dylib`（`patches/sdl3-amethyst.patch`：uikit 触摸穿透、
  文本框重挂安全、宿主视图嵌入）；
- controlify/JNA SIGBUS（libffi 闭包页 iOS 不可执行）四层拦截：dlsym no-op 守卫 +
  libSDL3 二进制入口机器码守卫 + JVM dlopen/dlsym 重绑定 + dyld 镜像扫描看门狗。

### 2.5 输入

- UIKit 触摸 → 游戏：双通道（native 单例桥 + TouchController 模组 UDP 回落，
  `::1:12450`，IPv6 loopback，非阻塞 socket，SO_SNDBUF 256KB）；
- TouchController 双 ABI 兼容（旧句柄制 / 26.2 单例制同符号判别分发）；
- MFi/手柄：GameController.framework（ControllerInput）；
- 陀螺仪：GyroInput；键盘：KeyboardInput + TrackedTextField（IME）；
- 虚拟控件：customcontrols 布局 JSON + 编辑器（保存闪退已修：导航栈包裹问题）。

### 2.6 签名与分发（entitlements 三件套，实码取自 Prisma）

| entitlement | TrollStore | Sideload | 作用 |
| --- | :-: | :-: | --- |
| get-task-allow | ✔ | ✔ | JIT 前提（调试器挂入） |
| extended-virtual-addressing | ✔ | — | 大地址空间 |
| increased-memory-limit | ✔ | — | 内存上限提升（普通侧载不生效，勿写避免内存状态误报） |
| com.apple.private.memorystatus | ✔ | ✔ | 自改 Jetsam 限值 |
| com.apple.private.security.no-sandbox | ✔ | — | 免沙盒自启 JIT（TrollStore） |
| com.apple.private.security.storage.* | ✔ | — | 免沙盒后文件访问 |
| IOKit AGX* user-client | ✔ | — | IOSurface/AGX GPU 访问 |
| platform-application | ✔ | — | 系统级应用 |
| jb.pmap_cs.custom_trust | — | ✔ | TrollStore 安装但仍沙盒的自识别标记 |

分发：`.tipa`（TrollStore 直接打开安装）/ `.ipa`（AltStore/SideStore 导入），CI 产出
未签名包 + TrollStore 渠道加 `TROLLSTORE_JIT_ENT=1` 走完整 entitlement 重签。

### 2.7 Prisma 独有坑位清单（Quartz 必须带走）

1. **Yggdrasil profile UUID 无连字符**（带连字符在 Blessing Skin 系直接 404）——
   Quartz authlib 已按标准构造，iOS 上校验一遍皮肤 URL；
2. **第三方登录组件随包内置**（不依赖在线下载，令牌过期仍可启动游戏并提示重登）；
3. **公告/更新检测走仓库静态文件**（raw.githubusercontent 主源 + jsDelivr 镜像 +
   离线兜底，零第三方接口）；
4. **头像本地渲染**（Yggdrasil 签名皮肤纹理会话内下载 → 本地渲脸+帽层 → file://
   缓存，首页磁贴秒显）；
5. **语音模组麦克风**：AVAudioEngine tap 必须按设备原生格式装，回调内重采样，
   否则进世界闪退；麦克风不可用优雅降级；
6. **OpenAL 26.3 NPE**：`alcEventIsSupportedSOFT` 绝对路径 pin，阻断 classpath
   natives 劫持；
7. **后台稳定性**：切后台回前台呈现面自愈（pause 判据放宽），对全部渲染器生效；
8. **JIT 等待有界**：120s 超时 + 重试弹窗（不再无限卡「正在开启 JIT」）。

## 3. Android vs iOS 平台差异（Quartz 语境）

| 维度 | Android（现状） | iOS（目标） |
| --- | --- | --- |
| 进程模型 | `:game` 独立进程，崩溃隔离 | 同进程 JLI_Launch，无隔离，崩溃分析兜底 |
| JVM 装载 | dlopen libjvm.so → JNI_CreateJavaVM | dlopen libjli.dylib → JLI_Launch |
| 显示桥 | libpojavexec.so（Rust 重构 quartz-bridge） | iOS 版桥（egl_bridge 模式，ObjC/Rust 混编） |
| 渲染层 | MobileGL / MobileGlues / zink / turnip（EGL on ANativeWindow） | MobileGL-MoltenVK / zink / gl4es（EGL on IOSurface→CAMetalLayer） |
| Surface | SurfaceView + ANativeWindow 跨进程共享 | CAMetalLayer + IOSurface 同进程 |
| 输入 | SurfaceView 触摸 → Messenger IPC → 桥 | UIKit 手势 → 桥（同进程直调） |
| 存储 | MANAGE_EXTERNAL_STORAGE 全盘 | 沙盒 Documents（UIFileSharingEnabled 暴露给文件 App） |
| WebView | Android System WebView | WKWebView（Tauri 2 wry iOS） |
| 壳工程 | gen/android（Gradle，已提交） | gen/apple（XcodeGen，本版提交） |
| 分发 | APK | 未签名 ipa / TrollStore tipa |
| CI | ubuntu-latest | macos-15-arm64（Apple Silicon） |
| JIT | 无限制 | 工具矩阵（§2.2） |

## 4. Quartz iOS 架构设计

```
┌─────────────────────────────────────────────────────────────┐
│ gen/apple（XcodeGen 工程，本版提交）                          │
│  quartz-shell-tauri.xcodeproj                                │
│  ├─ main.mm → ffi::start_app()（Rust staticlib mobile_entry）│
│  ├─ Sources/QuartzIosBridge/（ObjC 启动桥，契约见 §5.3）      │
│  ├─ entitlements 三件套（TrollStore/Sideload/Debug）          │
│  └─ Assets.xcassets + LaunchScreen + Info.plist               │
├─────────────────────────────────────────────────────────────┤
│ quartz-shell-tauri（Rust staticlib，aarch64-apple-ios）      │
│  ├─ lib.rs run()：mobile_entry_point（已有）                  │
│  ├─ iOS cfg 分支：存储/权限/启动分流（本版加）                │
│  └─ tauri-build 嵌入 ui/dist（与 Android 同机制）             │
├─────────────────────────────────────────────────────────────┤
│ quartz-core（纯 Rust，跨平台不变）                            │
│  ├─ paths.rs：iOS 沙盒根 = HOME/Documents/quartz-game（本版） │
│  ├─ LaunchPlan / 版本清单 / 下载 / 账号 / 实例 全复用         │
│  └─ MobileHal.spawn = Unsupported（壳层接手，契约已定）        │
├─────────────────────────────────────────────────────────────┤
│ M-i1 起接入（本版只落契约）：                                  │
│  dlopen libjli.dylib → JLI_Launch（QuartzIosBridge.m）        │
│  iOS JRE pack（runtime-assets 增 ios/aarch64 布局）           │
│  egl_bridge iOS 版 + MobileGL-MoltenVK / zink / gl4es dylib   │
│  UIKit 触摸 → quartz-bridge C ABI（send_cursor/key/char 复用）│
└─────────────────────────────────────────────────────────────┘
```

构建链（自包含，不依赖 cargo-tauri 路径）：

```
npm ci → npm run build (ui/dist)
cargo build -p quartz-shell-tauri --target aarch64-apple-ios --lib
  （build.rs tauri-build 把 ui/dist 嵌入二进制，Android 同机制）
cp target/aarch64-apple-ios/release/libquartz_shell_lib.a
   → gen/apple/Externals/arm64/release/libapp.a
xcodegen（gen/apple/project.yml → xcodeproj）
xcodebuild -scheme quartz-shell-tauri_iOS -sdk iphoneos CODE_SIGNING_ALLOWED=NO
  （pre-build script 检测 libapp.a 已在位则跳过 cargo，避免 Xcode env 污染重编）
→ 未签名 .ipa；TrollStore 渠道重签完整 entitlement → .tipa
```

## 5. 分阶段实施路线

### M-i0 地基（v0.2.46，本版）

| # | 任务 | 状态 |
| --- | --- | --- |
| 1 | 本方案文档落库 | ✔ |
| 2 | gen/apple 工程地基（project.yml/main.mm/bindings/Assets/LaunchScreen/entitlements 三件套/Info.plist） | ✔ |
| 3 | ObjC 启动桥契约（QuartzIosBridge：JIT 探测 + JRE 预检 + JLI 装载骨架 + 错误码对齐 Prisma） | ✔ |
| 4 | Rust 侧 iOS 分支：paths.rs 沙盒根 + shell 存储权限/启动分流 + tauri.conf.json iOS 配置 | ✔ |
| 5 | CI ios.yml：macos-15-arm64 未签名 ipa + tipa 产出（manual/tag 触发） | ✔ |
| 6 | app-icon.png → iOS AppIcon 单尺寸 1024 | ✔ |

### M-i1 可启动（v0.2.49 落地）

1. **iOS JRE pack**：✔ v0.2.49 —— runtime-assets 收编 Pojav 同源
   ios-aarch64 构建（jre8/17/21/25 四包，SHA256SUMS 增量 6 行）；
   quartz-core runtime.rs 平台路由 `spec_for_ios`（校验目标 = dylib：
   JDK9+ lib/libjli.dylib、JDK8 lib/jli/、libjvm lib/server/），
   `download_and_install` iOS 自动下载与 Android 同体验；
2. **QuartzIosBridge 启动实装**：✔ 基座在 v0.2.46（dlopen libjli →
   JLI_Launch 全参数装配 + Prisma 错误码族），v0.2.49 补 dylib 候选路径
   （jre8 老布局 lib/jli/）+ LD_LIBRARY_PATH 三级 + stdout/stderr dup2
   重定向（logs/launch-*.log，app 陪葬后取证）；exit 抑制（headless 装
   Forge 用）仍留 M-i3；
3. **JIT 轨**：✔ 探测实装（TrollStore 特征 + csops get-task-allow），v0.2.49
   起 preflight 暴露 jit_state/jre_ready 供 UI 引导；深链引导（StikDebug/
   SideStore）与 iOS 26+ UniversalJIT26 轨道仍待接；
4. **崩溃基线**：✔ v0.2.49 —— crash 引擎新增 iOS 规则（dyld 装载失败 /
   Jetsam 内存终止）；hs_err iOS 关键词细分（dyld 符号缺失/jetsam/签名
   entitlement）随实机日志继续补。

### M-i2 可玩（v0.2.52 能力层落地，实机对齐收尾中）

1. **显示桥 iOS 版**：✔ v0.2.52 能力层 —— `crates/quartz-bridge/src/ios_bridge.rs`
   （pojav 契约 iOS 版：pojavInit/CreateContext/MakeCurrent/SwapBuffers/
   PumpEvents/输入注入 C ABI 与 Android 同签名；渲染器 dylib dlopen 候选表
   + LOAD_DIAG 逐候选诊断，v0.2.50 同款）+ `QuartzIosBridge.m` 渲染段
   （GameSurfaceView = CAMetalLayer + asynchronous、CADisplayLink 呈现循环
   随前后台 pause/resume）。`Java_*` JNI 导出族待 iOS jar natives 实机对齐
   （gladiolus 直调 / Prisma javastub 蹦床两候选已注释判别法）；Surface
   创建/注销/换绑已闭环（quartz_ios_surface_create/dispose/resize）；
2. **渲染器**：✔ 规格先行 —— renderers.rs `catalog_ios()` 三条
   （ios-mobilegl-moltenvk / ios-zink / ios-gl4es，与 Android 同构
   RendererSpec）；**二进制待收编**（source=None = 待收编语义，绝不伪造
   SHA/URL；收编后翻转 `ios_renderer_available` 即自动接入下载校验链）；
3. **输入**：✔ v0.2.52 —— UIKit touches 四回调 → 点×scale=像素（Prisma
   错位坑一次到位）→ send_cursor_pos/send_mouse_button（主指 identity 区分
   按下/抬起，Cancelled 同语义防悬挂）；send_key/send_char/send_scroll C ABI
   已实装待虚拟控件接线（GameControls Svelte 布局复用，后续版本）；
4. **SDL3 通路**（26.3+）：✘ 显式门控维持（M-i3 前置），本版不实现。

### M-i3 全功能（后续）

- 悬浮球/游戏内菜单/联机（局域网自动直连 + TouchController UDP 双 ABI）；
- FSR 1.0 Metal 呈现层拦截（可选画质档）；
- 帧率解锁三层（Java 选项 / eglSwapInterval(0) / glfwSwapInterval 拦截）；
- Forge/NeoForge headless 直装（exit 抑制）；
- IPA 签名渠道化（AltStore/SideStore 指南 + TrollStore tipa 自动重签）；
- App Store 侧不做（JIT/模拟器语义不可过审），与 Prisma 口径一致。

## 6. 风险与依赖

| 风险 | 影响 | 对策 |
| --- | --- | --- |
| iOS JRE 二进制来源 | 无 JVM 则一切免谈 | M-i1 首任务；Pojav iOS/Prisma 同源包，收编进 runtime-assets 并做 ABI/完整性双校验 |
| 同进程无崩溃隔离 | 游戏崩溃陪葬启动器 | hs_err/崩溃日志落盘 + 重启自愈 + crash 引擎 iOS 规则（M-i1） |
| WKWebView 与 Android WebView 行为差异 | UI 小差异（download/输入法/滚动） | Svelte UI 已移动优先；iOS 实测后单独修 |
| 未签名 ipa 无法验证启动 | CI 产物不可实机回归 | 用户侧 TrollStore 实测闭环（与 Android 惯例一致） |
| XcodeGen 渲染值与 tauri-cli 有出入 | xcodegen/xcodebuild 失败 | gen/apple 存在时 tauri-cli 不重生成；CI 首跑即暴露，project.yml 顶注标明对照来源 |
| Prisma 渲染坑位（EGL 常量/像素点语义/SDL 分裂） | M-i2 画面错乱 | 已在 §2.3/§2.7 逐条记录，实现时按结论直落 |

## 7. v0.2.46 落地清单（文件索引）

- `docs/IOS-ADAPTATION-PLAN.md`（本文件）
- `apps/shell-tauri/src-tauri/gen/apple/**`：XcodeGen 工程（project.yml 值来自
  tauri-cli 2.x 模板渲染口径：app.name=quartz-shell-tauri / lib=quartz_shell_lib /
  identifier=com.quartz.launcher / LIB_OUTPUT=libapp.a / Externals 约定 /
  frontendDist 由 tauri-build 嵌入二进制）
- `apps/shell-tauri/src-tauri/gen/apple/Sources/QuartzIosBridge/`：启动桥契约
- `crates/quartz-core/src/paths.rs`：iOS 沙盒根分支
- `apps/shell-tauri/src-tauri/src/lib.rs`：iOS 存储权限/启动分流
- `apps/shell-tauri/src-tauri/tauri.conf.json`：bundle.ios.minimumSystemVersion=14.0
- `.github/workflows/ios.yml`：macos-15-arm64 构建（未签名 ipa + tipa）
