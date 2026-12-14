# 新架构 Q1 · Quartz 原位探针

基于 2fc6d0137c05dbc70bce6832bf661862c07ccd8a，保留 Quartz 的 WebView、游戏启动逻辑和应用身份。安装前备份同标识应用中的数据。构建只手动运行 ios.yml，build_sunrise、build_tipa、bundle_jres 均选 false。禁用引擎时只链接返回不可用的接口适配文件。不要在本轮测试 Sunrise。

1. 打开 Quartz 并保持前台几秒，无须安装 Java。文件 App 内打开 Quartz 文稿中的 quartz-probe.log，按 SESSION 区分启动。日志超过 512 KiB 时下次启动轮转一次。
2. METAL OK rgba=255,0,0,255 表示离屏渲染目标清屏和 GPU 读回成功。不会覆盖界面，也不代表 EGL、LWJGL 或游戏画面可用。
3. 若已有可用的外部 Java 运行时，可从原入口尝试启动 Java 版，记录界面现象及原启动日志。LAUNCH REQUEST 表示已进入原生桥，SURFACE 仅在原逻辑注册游戏图层时出现，JLI LOAD、SYMBOL、BEGIN 分别是加载、解析和调用。没有 LAUNCH REQUEST 时先查前置资源或启动器校验。无内置 JRE 可能无法启动游戏。
4. APP_MAIN_REENTRY 只覆盖应用主入口，独立 jlihook 可能直接重入。JLI 不返回不能单独判定失败。仅分享本轮日志，原应用日志另行脱敏。

本轮只验证 Quartz 基线，未验证独立 JVM 测试或 Minecraft 存档。后续按实测决定下一次提交。

## Q1b 两台设备一次收集

- iPad Air M3 / 18.3.2 为主测，iPhone 18 Pro Max / 27.0.1 做相同快速测试。先备份现有数据，使用同一份 IPA，记录各自的安装方式和实际 JIT、内存权限状态。
- 每台冷启动 Quartz 一次，前台停留 10 秒。无需 JIT 或 Java 即可测试离屏 GPU 读回和 10 个 GLFW 桥接名称的进程可见性。不会显示三角形。GLFW missing 列表可能非空，不用为此重装。
- 如果 iPad 已有外部 Java 和游戏资源，再按平时方式开启 JIT，从 Quartz 启动一次原版 Java 游戏。没有资源直接跳过。PLAN 仅统计 JLI/JVM 文件可读性、主类、classpath 清单与输入参数，CWD 为切换目录结果。HOOK_READY 不代表已经重入。
- 请分别回传 iPad、iPhone 的 quartz-probe.log（最新 SESSION Q1b），并标明是否正常进入 Quartz。尝试游戏时附版本、Java 版本、最后画面及脱敏的 launch-*.log。没有日志则发错误截图或闪退时间。切勿上传账号或访问令牌。
