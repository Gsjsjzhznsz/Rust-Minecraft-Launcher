## Quartz iOS · Q11B

- Java 管理恢复 Quartz 原有下载列表和进度显示，支持下载项目发布的 iOS Java 17、21、25 运行时。默认 Java 17，手动选择保留到下次更改。
- 下载时校验 SHA-256，解压后检查版本、关键文件和签名结构，再将目录替换至 java_runtimes/jre<版本>。启动时只检查所选目录，保留 JLI 与 JVM 加载诊断。
- IPA 不含 Java 运行时。构建阶段不再下载、解压和签入 JRE。脚本沿用 Q10F-r2。设备签名策略仍可能拒绝下载的动态库。

覆盖安装后在设置 → Java 管理下载 Java 17，确认列表刷新，启动原版 1.20.1。测试后提供 quartz-probe.log、quartz-q11b-jvm.log 和本次 quartz-latest.log。下载失败时提供启动器日志和错误提示。
