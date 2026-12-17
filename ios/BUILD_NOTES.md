## Quartz iOS · Q8B

- 修复原版 1.20.1 在设置窗口图标时误用 macOS AppKit 的问题。校验客户端摘要和类来源后，仅在初始化平台标志时将 JVM 的 os.name 设为 iOS，随后恢复并记录验证结果。
- 限制 JNA 从 JAR 解包桌面动态库。C 层统一计算画面尺寸，在首次及后续关键换帧记录耗时、分辨率和输入计数，EGL 提交失败时记录错误码。
- 并行执行原生单元测试和设备策略检查。Actions 摘要区分宿主库直接复用、Cargo 缓存命中情况及实际编译步骤数量。

本轮继续测试原版演示模式。系统硬件信息采集仍可能产生 JNA 警告。请保留 `quartz-probe.log`、`quartz-q8b-jvm.log` 以及 `quartz-game/quartz-demo` 下的 `logs/latest.log` 和新增崩溃报告。
