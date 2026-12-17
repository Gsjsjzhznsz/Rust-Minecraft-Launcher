## Quartz iOS · Q9D

- 明确指定游戏日志配置及当前实例的 `logs/latest.log` 绝对路径。按日期及启动轮转，保留原有控制台输出。
- 同步写入「文件」App 中 Quartz 根目录的 `quartz-latest.log` 和启动器日志页可识别的 `quartz-game/logs/game-latest.log`。这两个文件只保留最近一次游戏，重新启动游戏前请先导出。
- C 层记录相对路径及第 1、120 帧的三处文件大小。构建检查配置资源确实进入运行时 JAR，使用 ZIP 目录检查减少 Java 工具启动次数。

从主页启动原版 1.20.1，加载既有世界，保存退出。查看 Quartz 日志页和「文件」App，保留 `quartz-probe.log`、`quartz-q9d-jvm.log` 与 `quartz-latest.log`。如第三份缺失，前两份仍可诊断。
