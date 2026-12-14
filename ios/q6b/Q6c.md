# Quartz iOS Q6c · LWJGL 绘制和点按回传

[Quartz 原始基线](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/tree/2fc6d0137c05dbc70bce6832bf661862c07ccd8a) 上的「新架构」分支。仅替换 iOS 游戏运行后端，保留共享 Rust 核心、WebView、Android。独立构建，保留 JRE 17.0.20，不带完整 JDK、Sunrise 引擎或 TIPA。

## 路线与进度

- Q1–4 两机 GLES、Core 图形均通过。Q5b 两机 JLI 可加载。
- Q6b M3 从 PojavClassLoader 加载 LWJGL，读到 ANGLE 3.3，75 次交换，JAVA_SHUTDOWN、JLI hook returned 均出现。上次未记录返回码，本轮补记。
- A20 在 java.lang.String 初始化阶段 SIGBUS，HotSpot 报告 StubRoutines::call_stub，发生于 Java 主类之前。JRE 提示缺 DeviceHasTXM，转读 XNU_HAS_TXM。参考 [Amethyst f98c413](https://github.com/AngelAuraMC/Amethyst-iOS/tree/f98c4133c72d39e06ceac42b57cc4477c52105fc/Natives) 的 utils.m 和 JavaLauncher.m，本轮只对报告中的 iPhone19,7 在 iOS 26+ 且环境未设置时提供 JRE 设备配置。机型判断是本轮假设，未证明是根因；不改变 JIT 工具或脚本。
- Q6c 原生端创建上下文、设置着色器和顶点缓冲、交换并读回；Java 在渲染线程经 LWJGL 的 JNI.callV 发出 glClearColor、glClear、glDrawArrays。测试视图的点按计数传给 Java 改变背景。这是独立的输入验证，未接 GLFW 事件。Linux Java 21 和 Mesa 两帧离屏模拟点按已验证，iOS 实测待回传。
- 下一步接 GLFW 事件和上下文交接、核对缺失的 RewindEvents。Q7 现有启动按钮进入原版 1.20.1 主菜单，Q8 入世界操作保存读档，Q9 清理回归。

## 两机各一次

1. iPad Air M3 18.3.2、A20 27.0.1 均覆盖安装 Quartz-Q6c-IPA，保留和重签嵌套库。无需清数据或手动下载 Java。
2. 沿用 StikDebug 3.2.0 和 LocalDevVPN 1.3.0，开启 JIT 后点「开始测试」。保持前台。出现紫红色旋转三角形时点画面一次，观察深蓝色背景是否转绿。约 150 帧后测试结束，应用可能退出。未出图也无需重装。
3. 各发文件 App → Quartz 的 quartz-probe.log 最新 SESSION Q6c 段、quartz-q6c-jvm.log。若有本次 q6c-hs-err-*.log 或 .ips，附脱敏文件。写明是否出图、点按变色和退出时间，A20 附 StikDebug 中实际选用的脚本名称（未指定也可）。再次打开选跳过。

判读看 LWJGL_GL_VERSION、taps、DRAW、SWAP 150/150、GRAPHICS_OK、JAVA_SHUTDOWN、JLI hook returned rc。GRAPHICS_OK 只确认首尾读回和交换，点按通过需另见 taps 增加和绿色背景。A20 未进 Java 时关注 Q6c mirror、JVM 最后阶段及错误帧。

## Q6c-02 构建修订

Q6c-01 在打包返回 6，未产出可测 IPA。此次将 JRE 和 ANGLE 获取、重试、缓存、哈希校验提前，打包只用本地文件。应用源码和两机测试方法保持不变。
