# Quartz iOS 运行时边界

目标是在原有 Quartz 内替换 iOS 游戏后端，保留共享业务、WebView 和 Android。基线为 [2fc6d01](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/commit/2fc6d0137c05dbc70bce6832bf661862c07ccd8a)。

- C 源码位于 apps/shell-tauri/src-tauri/gen/apple/Sources/QuartzIosBridge。QuartzRender.c 管理 EGL、GL 和验证绘制。QuartzWindow.h 管理单窗口状态、窗口参数校验与输入解码。QuartzInputBatch.h 管理线程间交接。ios/q5/probe.c 为 JNI 入口，持有当前渲染线程的会话。
- Objective-C 负责主线程视图、CAMetalLayer、系统连接检查、提示框、路径和 JLI 启动编排。Q11E 的 JIT26 mirrored 绕过、fd 与映射 hook 位于 QuartzDyldBypass.c。
- Java 保留 PojavClassLoader、LWJGL 调用方、GLFW 方法签名与回调对象。QuartzProbe 和 GLCheck 是可替换的验证程序。当前窗口只接管已创建的 EGL 上下文，尚未由游戏创建。
- 旧的 Rust 显示桥仍用于原启动路径。验证路径不再向它注册或清理 Surface。下一步需把 Quartz 原有实例启动计划接到 C 层，再移除旧入口和符号保留逻辑，避免破坏共享宿主。

## 镜像模式

[上游脚本](https://github.com/AngelAuraMC/Amethyst-iOS/tree/f98c4133c72d39e06ceac42b57cc4477c52105fc/Natives/resources) 和扩展由 ios/q6b/lwjgl.sh 下载并校验。Q11E 的 prepare.py 打包扩展的 JIT26 command 3/4，默认持续连接；许可证随构建产物提供。仅供在自己的测试设备上调试 Quartz 使用。持续连接标志不能验证调试器脚本版本，需以 JVM 进入 Java 主函数为准。

## 验收

检查 quartz-probe.log 中的 native surface、JAVA_LOOP_END、GRAPHICS_OK 和 JAVA_SHUTDOWN。检查 quartz-q6k-jvm.log 中的 C_WINDOW、WINDOW_BOUND、GL11 路径和 JLI 返回码。未进入 JVM 时保留 gate 日志及调试工具输出。测试尚不覆盖游戏资源和存档。
