# Quartz v0.2.45 —— 252 根治 + MC 26.3 SDL3 全量适配 + 账号 3D 皮肤模型预览

实机反馈（2026-12-02 用户实测 v0.2.44，两组 252 崩溃分析报告）落地修复与功能。

## ① 退出码 252 根治（libjvm.so dlopen 失败）

v0.2.44 的诊断链已把原因顶进 headline（「libjvm.so dlopen 失败：…/jre25/lib/server/libjvm.so」），本版根治加载侧三类根因：

- **依赖先行**：bionic `dlopen(RTLD_NOW)` 即时解析全部符号 —— libjvm.so 若引用 libjava/libverify/libzip 的符号而它们尚未加载则必败。加载顺序改为 libjli → libverify/libjava/libzip → **libjvm** → 其余；NOW 失败再以 **RTLD_LAZY 重试**（未引用符号延迟解析），两类失败全部覆盖。
- **包完整性自检**：libjvm.so 小于 1MB（正常十余 MB）= 半截解包/下载截断 → 点名 + **自动删除损坏 JRE 目录**，下次启动自动重下（JRE 可再生）。
- **ABI 自检**：读 ELF 头点名 class（64 位）与 machine（0xB7/aarch64）—— 非 aarch64 构建误装当场报「JRE 包与设备 ABI 不符」并自动清理。
- **诊断透出**：所有失败消息带 **dlerror 原文**（v0.2.44 及以前只给路径，用户只能猜）。崩溃引擎新增 `jvm-lib-corrupt` 规则（置信 97）：headline =「Java 运行时包异常（已自动清理，重启自动重下）」。

## ② MC 26.3 SDL3 全量适配（v0.2.44 阶段 1 门控 → 解除）

MC 26.3 snapshot 4 起 GLFW→SDL3（Mojira MC-311954）。本版按 ZL2 2.9（feat:SDL3，移植自 AAMC Amethyst）验证过的组合完成全量迁移，26.3/27.x/26w 周快照可直接启动：

- **运行时**：官方 LWJGL 3.4.1 合并 jar（org.lwjgl.sdl ≥500 类）+ ZL2 bionic natives + 官方 SDL3 3.4.22（libSDL3.so + org.libsdl.app Java 层），来自 runtime-assets/lwjgl34-sdl-aarch64.zip（v0.2.44 已收编核验）。启动时幂等下载校验（zip 三关键件 + sdl 类数契约 + libSDL3.so ELF/ABI 抽检），阶段事件「检查 SDL3 运行时」。
- **窗口**：新增 `GameSdlActivity`（:game 进程，透明全屏）承载官方 `SDLActivity` 生命周期 —— SDLSurface 的 surface 供 `SDL_CreateWindow`；SurfaceView z-order under → GameControls overlay 画在游戏画面之上；就绪后写标记文件，:game 侧稳定窗口检测放行（对齐 GLFW 管线语义）。
- **同进程双 runtime 互通**：libSDL3.so 由 GameSdlActivity（ART，System.load + SDL.setupJNI）与 quartz-bridge（JVM 侧 dlopen RTLD_GLOBAL）同路径加载 → bionic 同 soinfo，SDL 全局状态一份；LWJGL org.lwjgl.sdl 直调 C ABI 与 SDL Java 层 JNI 互通。`main()` 覆盖为阻塞空转（游戏 main 由 :game JVM 跑，防官方 SDLMain 返回触发 nativeQuit）。
- **渲染层接管**：`SDL_SetHintWithPriority(OVERRIDE)` 落位 SDL_VIDEO_EGL_DRIVER / SDL_VIDEO_GL_DRIVER 指向当前渲染层库（MobileGL/MobileGlues/zink/virgl 均按 spec 自动映射；系统 EGL 特殊值按名回落）+ ZL2 实机坑位 hint（SDL_OPENGL_FORCE_SRGB_FRAMEBUFFER=0、SDL_RETURN_KEY_HIDES_IME=1），另有同名环境变量双保险（SDL_GetHint env 兜底）。POJAVEXEC_EGL/GLFW 显示桥管线在 SDL 模式不参与。
- **classpath/library.path 切换**：SDL 模式 LWJGL 3.4.1 合并 jar 置 classpath 最前并剔除 Mojang org.lwjgl:*（复用 lwjgl_classes_jar 机制）；java.library.path 与 LD_LIBRARY_PATH 前插 3.4.1 natives + SDL3 目录（同名 liblwjgl.so 必须命中 3.4.1）。
- **输入**：GameControls 全复用零改动 —— 出口经 `GameIpc.sdlDirect` 分支（:game 进程）直调 SDL native：键（GLFW 键码反查 Android KeyCode → onNativeKeyDown/Up）、鼠标（onNativeMouse，光标坐标随行）、滚轮（ACTION_SCROLL 语义 onNativeMouse(0,8,…,false)）、字符（nativeGenerateScancodeForUnichar，官方 IME 通道同款）；SDLSurface 手指触摸走 SDL 官方触摸链。悬浮球菜单全量可用（返回启动器=GameIpc.stopGame 进程自杀语义、键盘、截图 F2、灵敏度面板（SDL 模式经 ControlLayoutStore 直读直写）、联机状态）。
- **停止**：返回键/返回启动器 = :game 进程自杀（binder death 回主进程恢复 UI，与 GLFW 模式一致）。

## ③ 账号 3D 皮肤模型预览（参照皮肤站 skinview3d）

- 账号页 ActionsLayout 与皮肤管理弹窗升级为 **WebGL 3D 玩家模型**：MC 官方几何（头/身/双臂/双腿 + 帽/外套/袖/裤全部覆盖层）、64x64 标准 UV、面光照按 MC 语义（顶 1.0/底 0.5/前后 0.8/左右 0.6）、NEAREST + alpha 镂空、slim（Alex）臂宽 3 与 classic（Steve）臂宽 4 自适应、64x32 老皮肤 left 镜像兼容。
- 未配置皮肤时渲染**程序化默认 Steve 皮肤**（canvas 生成），预览不空白。
- 交互：拖拽旋转 / 滚轮与双指捏合缩放 / idle 自转；零外部依赖（原生 WebGL1 单 program），WebView 直跑。

## 验证

- quartz-core **123 测试全绿**（基线 120 → +3：SDL 版本判定矩阵/路径布局/坏包校验拒绝）。
- workspace check 绿（quartz-core/cli/ffi/bridge）；壳层与 Kotlin/gradle 由 CI（build-android.sh）全链编译验证。
- cargo fmt 全绿、clippy 与基线持平（quartz-core 2 个既有 warning 不变）。
- svelte-check **0 错误**（12 warning 为既有）；build:demo 绿；dist-demo 同步；ui_parity_check 38 屏全绿零页面错误。
- 版本 0.2.44→0.2.45 三处同步（tauri.conf.json / Cargo.toml / Cargo.lock），dist-demo 同步。

## 已知边界（下版候选）

- MobileGL 渲染器（MobileGL-Dev/MobileGL，非 MobileGlues）已随 v0.2.44 收编，SDL 上下文对其的接管依赖 SDL_VIDEO_*_DRIVER hint —— 实机验证 SDL 模式下 MobileGL/MobileGlues 画面与帧率。
- SDL 模式联机面板（Svelte 层）暂不可达（GameControls 菜单内联机状态卡可用）。
- 走路摆动动画待补（当前 idle 自转 + 拖拽）。
