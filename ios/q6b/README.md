# Quartz iOS Q6b · LWJGL 读取当前 OpenGL 上下文

## 路线和实测进度

[Quartz 基线](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/tree/2fc6d0137c05dbc70bce6832bf661862c07ccd8a) 的新架构分支，只换 iOS 游戏后端。保留 Android、WebView、公共 Rust 核心。独立工作流，只含现成 JRE 17，无完整 JDK、Sunrise 引擎、TIPA。

- Q1–4 双机图形通过。Q5b 双机包内 JLI 可加载。Q6 M3 标准模式完成 JNI、Core 75 帧、注销、JAVA_SHUTDOWN、JLI hook returned。A20 解释模式进入 JNI_CreateJavaVM 后在 Java 类初始化阶段 SIGBUS，系统报告 KERN_PROTECTION_FAILURE。旧 signal-crash.log 阶段标签滞后，不能据此归因于加载钩子。
- Q6b 使用 [Amethyst f98c413](https://github.com/AngelAuraMC/Amethyst-iOS/tree/f98c4133c72d39e06ceac42b57cc4477c52105fc) 的 PojavClassLoader、lwjgl.jar、liblwjgl.dylib，路径和 SHA256 见 lwjgl.sh。原生绘制结束且上下文仍绑定时，Java 通过 LWJGL JNI.callP 读取 GL_VERSION。两机去除旧信号处理器，保留 Objective-C 异常记录。iOS 26 起按上游 JavaLauncher.m 启用现成 JVM 的 MirrorMappedCodeCache，增加类初始化日志，不再使用 -Xint。该参数不是已证实的修复，JIT 工具和系统兼容性待真机确认。
- 下一步接真实 GLFW 事件和上下文，核对缺失的 RewindEvents。Q7 原启动按钮进 1.20.1 主菜单，Q8 入世界操作保存读档，Q9 清理回归。本轮仍由原生代码绘制，尚未运行 MC。
- 本地 Linux Java 21、Linux LWJGL 原生库和 Mesa 离屏两帧验证加载器及版本读取；CI 编译目标 Java 17。iOS 结果单独验收。

## 测试条件和用法

iPad Air M3 18.3.2 和 iPhone A20 27.0.1 各覆盖安装 Quartz-Q6b-IPA 一次。沿用原重签工具，保留包内 JRE 和 Frameworks。两台开启 JIT，前台点「开始测试」，无需选模式或下载游戏。观察紫红三角、消失和退出时间。约 20 秒仍无变化可取日志。再次进入可点跳过。

各发文件 App → Quartz 的 quartz-probe.log 最新 SESSION Q6b 和 quartz-q6b-jvm.log，注明 JIT 工具、版本和启动方式。若退出且有本次 .ips 或 q6-hs-err-*.log 再附，先脱敏。无需旧 signal-crash.log，缺文件不用反复重测。

成功证据为 Q6b CLASSLOADER、LWJGL_GL_VERSION、Q6 GRAPHICS_OK、JAVA_SHUTDOWN、JLI hook returned。仅有三角形或 GRAPHICS_OK 不能证明 LWJGL 成功。LWJGL_FAIL 后会保留异常并尝试完成释放。
