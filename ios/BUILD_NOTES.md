## Quartz iOS · Q9B

- 从 Quartz 读取已选微软账号，通过 Minecraft 官方服务验证 Java 版档案及 UUID，成功后启动原版 1.20.1。验证失败时返回账号页或重试，不再进入演示模式。当前入口需要联网，登录过期需要重新登录。
- C 层一次性交接档案，移除演示参数与占位账号。JVM 工作目录、用户目录和游戏目录统一使用 `quartz-game/quartz-vanilla`。不迁移或删除已有演示存档。
- 增加会话交接、清除和无效输入测试。并行执行 IPA 完整性校验与摘要计算，两项均须通过。

请验证普通单人世界创建、移动、跳跃、暂停、保存退出和重启后读档。保留 `quartz-probe.log`、`quartz-q9b-jvm.log` 与 `quartz-game/quartz-vanilla/logs/latest.log`。请勿上传账号文件或令牌。
