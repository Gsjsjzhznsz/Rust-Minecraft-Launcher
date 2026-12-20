## Quartz iOS · Q13A

- 设置 → 渲染器可选 Zink 或 ANGLE。默认 ANGLE，选择对所有实例生效。Zink 经 OSMesa、MoltenVK 和 Metal 呈现，独立解析 GL 函数，复用游戏输入和窗口生命周期。
- 先选 Zink，用 1.20.1 和 Java 17 验证主菜单、地形和保存。通过后测试 1.21.11 与 Java 21，再测试 26.2、26.3、26.4 与 Java 25。每次完全退出并重新开启 JIT。用独立测试世界，避免存档降级。
- 每次启动前备份上一轮的 quartz-probe.log、quartz-q13a-jvm.log、quartz-latest.log、quartz-dependencies.log、quartz-perf-版本号.log 和崩溃报告。关注 ZINK_GL、ZINK_BGRA 和 ZINK_PRESENT。

### 依赖、实现与验证边界

- [Amethyst f98c413](https://github.com/AngelAuraMC/Amethyst-iOS/tree/f98c4133c72d39e06ceac42b57cc4477c52105fc/Natives) 的 resources/Frameworks 为 OSMesa、glapi 和 MoltenVK 来源，摘要见 zink.sha256。参考 ctxbridges/osm_bridge.m 的上下文和 glFinish 流程。参考 [Prisma2](https://github.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/blob/main/Natives/ZinkConfig.m) 的版本策略。4.1 和 4.5 为请求值，不能证明所有能力可用。
- QuartzZink.h 负责上下文、解析和像素自检。QuartzAngle.m 在 iOS 上选择路径并用两个共享 Metal 缓冲交替呈现。独立的 Zink 解析不经过 ANGLE 着色器、GUI 与缓冲纹理兼容代码。初版包含回读和拷贝，尚未验证稳定帧率。ZINK_PRESENT 的 copy_ms 包括等待缓冲和 drawable，不代表 GPU 执行时间。
- Linux 测试用 cc -I桥目录 ios/tests/zink.c 桥目录/QuartzRender.c -ldl -lpthread -lm 编译，传入包含 llvmpipe 的 libOSMesa.so.8。仅检验 OSMesa 上下文、颜色和帧回调，不等同真机 Vulkan 或 Metal。
- 后端不匹配时中止，保留日志。回退方式为设置中选择 ANGLE，再重新启动游戏。没有按机型限制的入口。启动器全局选择与实例级选择未来需统一。
