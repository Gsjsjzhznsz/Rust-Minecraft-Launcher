# Quartz iOS Q6d · 启动连接检查

仅替换 Quartz iOS 游戏后端，保留共享 Rust 核心、Android 和 WebView。独立工作流，只打包 iOS JRE 17，关闭 Sunrise 和 TIPA。

## 路线与证据

- Q1–4 原生图形双机通过。Q5–6c 低版本测试设备 已完成 Java、JNI、PojavClassLoader、LWJGL 150 帧和点按变色，JLI rc=0。
- 高版本测试设备 Q6 的 PID 1484 报告重复。Q6b PID 2173 的系统报告是 HotSpot 报错后 abort，对应同 PID 的 hs-err 首发 SIGBUS。Q6c PID 2314 在 BreakGetJITMapping 出现 SIGTRAP，尚未进入 Java。
- Q6d 曾按单一机型要求实时调试连接。该限制已废弃，当前按系统大版本选择启动模式。保留原 JIT 检查，分别记录是否需要连接、JIT 检查和附加状态。连接缺失或查询失败时允许重试。连接存在不等于运行时兼容，必须看到 JAVA_MAIN 才算越过 JVM 初始化。仍未验证 高版本测试设备 已修复。
- 后续继续 GLFW 事件和上下文，Q7 原启动按钮进入 1.20.1，Q8 操作与存档，Q9 清理回归。

## 本轮只需先测 高版本测试设备

安装 Quartz-Q6d-IPA，沿用原签名和 StikDebug 3.2.0、LocalDevVPN 1.3.0。保持调试会话连接，点开始测试。若提示未连接，连接后点重新检测一次。若出现三角形，点一次观察背景转绿。没进入 Java 时无需反复尝试。低版本测试设备 可跳过。

回传 Quartz 文稿下 quartz-probe.log 最新 SESSION Q6d 段及 quartz-q6d-jvm.log。未进入 JLI 时后者可能只有标题。若有本次 .ips 或 q6d-hs-err-*.log 一并提供。未出图时附提示截图。日志 gate 的 attached=-1 表示未检查或未知，0 未连接，1 已连接。结果分别看 JAVA_MAIN、GRAPHICS_OK、JLI hook returned rc=0。
