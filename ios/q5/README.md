# Quartz iOS · Q5 Java 17 和 JNI

## 路线与进度

[原始基线](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/tree/2fc6d0137c05dbc70bce6832bf661862c07ccd8a) 的新架构分支，只换 iOS 游戏后端。保留 Android、WebView、账号实例和共享 Rust 启动计划。详见 [Q4 规划](../Q4.md)。后续每轮总结当前路线、真机证据、未通过项、下一步和测试材料。

1. Q1–Q4 已验证。低版本测试设备、高版本测试设备 的 ES3 青色和桌面 Core 紫红色均可见，各 75/75 次交换，注销后 ready=0。启动时可见 9/10，缺 pojavRewindEvents。上游清零队列与 Quartz 的分阶段事件处理不同，未伪造同名实现。
2. Q5 当前。用 Quartz 的外部 Java 17 安装器、quartz_ios_launch_game、JLI 启动一个独立主类，测试线程、ZIP、加载自编 JNI 库和动态查表。没有运行 MC 类加载器，尚未证明 LWJGL、输入或游戏可用。
3. Q6 接入真实游戏类加载器与 LWJGL，核对 GLFW 事件和上下文交接。Q7 通过原启动按钮进入原版 1.20.1 主菜单。Q8 进世界、操作、保存重开。Q9 撤自动测试并回归两机。
4. 构建只用新架构工作流。更新 ios/q2/build.txt 触发。Java 编译工具仅用于 CI。IPA 不含 JDK、Sunrise 引擎，不打 TIPA。外部 JRE 来自 Quartz runtime-assets 的 iOS 预签包，设备重签环境仍可能拒绝加载。

## 一次测试

两机各覆盖安装 Quartz-Q5-IPA，保留并重签 Frameworks。联网，开启 JIT，冷启动后点「开始测试」。缺 Java 17 时会下载。下载完成后 Quartz 最多等 90 秒检测 JIT，保持前台，不要同时点游戏启动或下载。没有三角形。提示消失后等约 20 秒，应用可能自行结束。再次打开选「跳过」即可。不要为测试清数据。

各发文件 App → Quartz 的 quartz-probe.log 最新 Q5 测试段和 quartz-q5-jvm.log（如有，先脱敏）。附重签工具、JIT 方式、是否下载成功、是否退出及报错截图。安装阶段失败时第二份日志可能不存在。

判读顺序为 Q5 runtime ready → Quartz JIT check（启发式）→ PLAN → JLI LOAD_OK / SYMBOL_OK / BEGIN → JAVA_MAIN 17 → JAVA_THREAD_OK → JAVA_ZIP_OK → JNI_OK → JAVA_DONE。mask=0x1ff 表示前九项可见。JLI 返回或应用退出都不能单独判定成功。JVM 每进程一次。
