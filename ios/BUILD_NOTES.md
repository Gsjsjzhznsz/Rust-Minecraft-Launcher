## Quartz iOS · Q8C

- 为原版 1.20.1 的索引缓冲区接入 C 适配层。按已分配的字节数和访问模式调用 ANGLE 的 glMapBufferRange，记录前六次映射、解除映射和后续失败。
- 按当前上下文的最大纹理尺寸处理零级代理纹理宽高查询。将桌面深度参数转换为 GLES 浮点调用，其余函数保留原始地址。
- 增加缓冲区和纹理探测单元测试，打包时核验 JNI 入口及 ANGLE 所需导出。关闭 CI 的 Xcode 索引存储，保留构建耗时摘要。

本轮继续测试原版演示模式。观察加载画面及主菜单是否出现，记录黑屏时长。请保留 `quartz-probe.log`、`quartz-q8c-jvm.log` 以及 `quartz-game/quartz-demo` 下的 `logs/latest.log` 和新增崩溃报告。
