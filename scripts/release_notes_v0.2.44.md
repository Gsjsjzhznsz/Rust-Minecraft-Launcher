# v0.2.44 实机反馈修复（2026-12-02 用户实测 v0.2.43 反馈）

## 修复清单（用户原话 → 根因 → 修复）

### 1.「启动游戏出现 252 错误」（诊断链根治）
252 = :game 进程启动失败通道（spec/EGL 预检/显示桥/Surface/JVM 装载任一失败），
真实原因只写日志文件 —— 用户看不到（叠加 #2 日志页打不开），只能对着数字猜。
- **crash.rs 新增 3 规则 + headline 原文改写**：`launch-fail-verbatim` 把
  「[quartz] 游戏启动失败：<原因>」原文行直接顶进 finding/headline（置信 96，
  具体规则命中时不覆盖）；`surface-timeout`（显示桥未收到稳定 Surface，Fatal）
  与 `jvm-create-fail` 补 libjvm dlopen 失败族 needles。
- **toast 直读原因**：launch://exit 的 headline 携带真实错误原文（如
  「启动失败：libjvm.so 未加载」），不必进日志页猜。
- **252 盲盒回归测试 2 组钉死**（verbatim 原文进 headline；具体规则优先）。

### 2.「日志页面打不开」（巨型单行冻结 WebView 实锤）
- **根因**：tail 线程把 :game 日志行原样转发 launch://log（**无单行上限**），
  模组/崩溃打印数 MB 巨型单行 → Svelte 每行一个 div 无上限渲染 → WebView
  布局冻结 = 整个 UI 点不动（演示站数据小无法复现，实机特有）。
- **修复**：Rust `qlog_emit` UI 转发截断 2000 字符/行（日志文件仍写全文，
  尾缀标注省略量）；前端 `appendLog` 兜底截断同上限。

### 3.「第三方登录 获取角色列表失败：agent.name: name must be equal to Minecraft」
- **根因（实锤，一行）**：authlib 两处请求体 agent.name 写成
  `"MinecraftClient"`（微软分支习惯值），Yggdrasil 协议严格校验
  `agent.name == "Minecraft"`（authlib-injector 服务器验证器同名约束）——
  LittleSkin/MUA 等严格服务器一律 400，两步式登录第一步就断。
- **修复**：login / available_profiles 两处改 `"Minecraft"`。

### 4.「给 MobileGL（非 glues，两个渲染器不一样）渲染器加进来」
- **确证**：MobileGL = MobileGL-Dev/MobileGL，桌面 OpenGL 3.2 Core 实现
  （DirectVulkan 默认后端 + DirectGLES 自动回退，MOBILEGL_BACKEND_TYPE 可
  显式指定），与 MobileGlues（GL→GLES 转译）是两个独立项目。
- **集成**：官方 v26.11-alpha.2 plugin APK 收编 runtime-assets
  （renderer-mobilegl-aarch64.apk，已上传在线）；`ApkExtract` 白名单提取
  libMobileGL.so + libMobileGLServer.so（trace_replay 回放器 8.8MB 不进安装
  目录）；readelf 实测单库同时导出 EGL + 桌面 GL 全套，NEEDED 仅系统库 ——
  与 MobileGlues 同构（POJAVEXEC_EGL 指本库），无预载依赖；官方源 404 兜底。
- **契约测试**：mobilegl_spec_contract（egl==gl、白名单钉死、与 mobileglues
  并存）。

### 5.「给 MC 26.3 添加 SDL 支持」（阶段 1：门控 + 地基，v0.2.45 全量）
- **实证**：MC 26.3 snapshot 4 起 GLFW→SDL3（窗口/输入/系统集成全迁移；
  Mojira MC-311954、Free Cursor 1.3.1+mc26.3、Controlify#920 多源一致），
  26.2 及以前仍 GLFW。SDL3 需要 org.lwjgl.sdl 绑定（LWJGL 3.4.1，512 类）
  + libSDL3.so + 启动器 SDL JNI 集成 —— 当前 LWJGL pack（gladiolus 3.3.x）
  无 sdl 模块，盲启动必 NoClassDefFoundError 神秘崩溃。
- **本版落地**：① launch_game 增 `requires_sdl_runtime` 门控（26.3+/27.x/
  26w 周快照提前拦截，报错给明确指引与时间点，替代神秘崩溃）；② crash 引擎
  增 `sdl-runtime-missing` 规则兜底；③ **迁移材料收编 runtime-assets/
  lwjgl34-sdl-aarch64.zip**（ZL2 2.9 的 lwjgl/3.4.1 双运行时组件 = 官方
  jar + bionic natives + 官方 SDL3-3.4.22 AAR 含 org.libsdl.app Java 层与
  libSDL3.so arm64；scripts/build_sdl34_groundwork.py，契约自检内嵌）；
  ④ docs/OTHER-LAUNCHERS-SCAN.md 增补完整迁移计划（对照 ZL2 commit
  95cdcd1「feat: SDL3」/ AAMC：双运行时选择、SDLInit Java 通知通道替代
  bytehook、输入双路转发、MobileGlues SRGB hint 例外等 6 步）。

### 6. 移植清单落地盘点（用户按感知排序的 Top10）
- **已在库**（此前版本已实现，本次核实）：Mod 一键启用/禁用（.disabled
  改名语义）、光影/资源包/存档/截图/服务器管理页、控件导入导出、
  mrpack/MultiMC/CurseForge 整合包导入、BMCLAPI 元数据/资产四类镜像。
- **本版新增**：崩溃内存专项规则 2 条（对标 Pojav MemoryHoleFinder）：
  `oom-vm-alloc`（hs_err 原生分配失败族）+ `oom-lmk-kill`（logcat 低内存
  杀手指纹，137 伴随语义）。
- **后续路线**（v0.2.45+）：Mod 更新检查/回滚（需 Modrinth 版本元数据
  追踪）、控件市场/布局分享预览图、陀螺仪瞄准、输入放大镜/触摸板、
  下载前台通知、游戏内分辨率快捷调节（悬浮球菜单扩展）。

## 验证
- quartz-core 120 测试全绿（117 → 120：252 盲盒 verbatim/surface 两回归 +
  MobileGL 契约）
- cargo fmt --check 全绿；clippy 与基线持平（8 条既有，零新增）
- svelte-check 0 错误（既有 10 warn 不变）
- build:demo 绿（dist-demo 同步）
- runtime-assets 在线核验：renderer-mobilegl-aarch64.apk（8.5MB，302→200）、
  lwjgl34-sdl-aarch64.zip（35MB）
- 崩溃引擎规则库 20 → 26 条

## 版本
0.2.43 → 0.2.44（tauri.conf.json + Cargo.toml + Cargo.lock 三处同步）
