# Quartz Q6e · iOS 输入回调测试

路线：Q1–4 两机图形通过。Q5–Q6c 低版本测试设备 完成 JVM、JNI、LWJGL 和 150 帧。Q6d 高版本测试设备 有无 JIT 均被连接检查拦截。Q6e 分开显示两种状态，未解决 高版本测试设备 JVM 兼容性。低版本测试设备 通过 PojavClassLoader 加载 Amethyst f98c413 的 lwjgl-glfw.jar，在 Java 渲染线程按主指按下和松开的顺序调用 GLFWMouseButtonCallbackI。这一轮使用测试窗口标识，尚未接完整 GLFW 原生窗口或 Minecraft。后续为 GLFW 事件与上下文、1.20.1 主菜单、存档测试和回归。

只需 低版本测试设备 覆盖安装 Quartz-Q6e-IPA，保留框架和 JRE 17 重签，开启 JIT，点开始测试。三角形出现后按住约一秒再松开，观察背景深蓝→绿色→深蓝。约 150 帧后应用可能退出。

发 quartz-probe.log 最新 SESSION Q6e 和 quartz-q6e-jvm.log。检查 transitions 0→1→2、回调 action=1 和 0、DRAW OK、SWAP 150/150、JLI rc=0。若退出异常再附本轮 .ips 或 hs-err。高版本测试设备 无需重测。仅新架构工作流，无 Sunrise、TIPA 或完整 JDK。
