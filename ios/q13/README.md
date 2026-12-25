## Quartz iOS · Q13A

- 设置 → 渲染器可选 Zink 或 ANGLE。默认 ANGLE，选择对所有实例生效。Zink 经 OSMesa、MoltenVK 和 Metal 呈现，独立解析 GL 函数，复用游戏输入和窗口生命周期。
- 先选 Zink，用 1.20.1 和 Java 17 验证主菜单、地形和保存。通过后测试 1.21.11 与 Java 21，再测试 26.2、26.3、26.4 与 Java 25。每次完全退出并重新开启 JIT。用独立测试世界，避免存档降级。
- 每次启动前备份上一轮的 quartz-probe.log、quartz-q13a-jvm.log、quartz-latest.log、quartz-dependencies.log、quartz-perf-版本号.log 和崩溃报告。关注 ZINK_GL、ZINK_BGRA 和 ZINK_PRESENT。

### 依赖、实现与验证边界

- [Amethyst f98c413](https://github.com/AngelAuraMC/Amethyst-iOS/tree/f98c4133c72d39e06ceac42b57cc4477c52105fc/Natives) 的 resources/Frameworks 为 OSMesa、glapi 和 MoltenVK 来源，摘要见 zink.sha256。参考 ctxbridges/osm_bridge.m 的上下文和 glFinish 流程。参考 [Prisma2](https://github.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/blob/main/Natives/ZinkConfig.m) 的版本策略。4.1 和 4.5 为请求值，不能证明所有能力可用。
- QuartzZink.h 负责上下文、解析和像素自检。QuartzAngle.m 在 iOS 上选择路径并用两个共享 Metal 缓冲交替呈现。独立的 Zink 解析不经过 ANGLE 着色器、GUI 与缓冲纹理兼容代码。初版包含回读和拷贝，尚未验证稳定帧率。ZINK_PRESENT 的 copy_ms 包括等待缓冲和 drawable，不代表 GPU 执行时间。
- Linux 测试用 cc -I桥目录 ios/tests/zink.c 桥目录/QuartzRender.c -ldl -lpthread -lm 编译，传入包含 llvmpipe 的 libOSMesa.so.8。仅检验 OSMesa 上下文、颜色和帧回调，不等同真机 Vulkan 或 Metal。
- 后端不匹配时中止，保留日志。回退方式为设置中选择 ANGLE，再重新启动游戏。没有按机型限制的入口。启动器全局选择与实例级选择未来需统一。
## Quartz iOS · Q13B

- Zink 使用 Mesa 25.0.7 及其配套 MoltenVK，移除旧版独立 glapi，向 Mesa 请求多线程提交。增加纹理更新尺寸、层级及耗时统计。
- ANGLE 上传配置归并到 QuartzUploads.h，旧版本保留默认行为，26.x 及以上请求暂存更新。Zink 独立配置。
- 首测 1.20.1、Java 17、Zink，同存档同视距静止 15 秒，再移动 30 秒。核对水、岩浆等动画和光照，保存退出。导出 quartz-probe.log、quartz-q13b-jvm.log、quartz-latest.log、quartz-dependencies.log 和 quartz-perf-1.20.1.log。

本节取代 Q13A 的依赖说明。来源为 [Prisma2 151f522](https://github.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/tree/151f522214d29173514179d1ff1075bec935e6e3/Natives/resources/Frameworks)，按 SHA256 固定。原有 Q13A 在 1.20.1 真机录得移动 6.68 FPS，最慢窗口每帧约 2043 次 glTexSubImage2D，CPU 侧约 482 ms。关注 TEXTURE_WINDOW 和 PACE，驱动队列可能将阻塞从上传移到 glFinish。另查 glGetQueryObjectiv 的错误是否仍出现。多项变化一起验证，不据此归因单一优化。
## Quartz iOS · Q13C

- Zink 合并连续的 RGBA8 纹理更新。按纹理层级记录变化范围，绘制前提交，限制镜像像素总量为 12 MiB。增加 ATLAS_TOTAL 统计。保留 ANGLE 路径。
- 用 1.20.1、Java 17、Zink 复测。保持存档、视距和分辨率一致，静止 15 秒，移动至少 45 秒。检查水、岩浆、火焰、物品栏和文字，观察后半段帧率并保存退出。
- 导出 quartz-probe.log、quartz-q13c-jvm.log、quartz-latest.log、quartz-dependencies.log 和 quartz-perf-1.20.1.log。


Q13B 移动阶段 8.78 FPS，p95 598.25 ms。部分窗口每帧约两千次纹理更新，调用耗时超过 500 ms。Q13C 在 Zink 函数解析路径合并可追踪的客户端写入，保留上传顺序与像素解包参数。ATLAS_TOTAL 是累计值，比较相邻窗口增量。queued 表示合并前的调用，submitted 表示合并后的实际调用，direct 为直接上传。submitted_bytes 用于识别矩形合并扩大传输的问题。TEXTURE_WINDOW 记录提交给驱动的调用。
## Quartz iOS · Q13D

- Zink 的纹理缓存改为按跨帧更新频率分配，首次接管时读取原始像素。仍限制 12 MiB，空间不足时回收近期未更新的纹理。新增 ATLAS_CACHE、ATLAS_ACTIVE 与窗口及上下文退出日志。
- 使用 1.20.1、Java 17、Zink 和相同的视距、分辨率，静止 15 秒后跑图约一分钟，检查动画和贴图。先保存回主菜单，再退出游戏，观察哪一步停止响应。
- 导出 quartz-probe.log、quartz-q13d-jvm.log、quartz-latest.log、quartz-dependencies.log、quartz-perf-1.20.1.log 及同时间的系统报告（如有）。


Q13C 移动 3.12 FPS，第一次采样已占用 12564100 字节，最后累计 333230 次直传。Q13D 将缓存准入推迟到同一纹理在不同帧累计至少 32 次更新；接管时仅对普通 RGBA8 且未绑定 pack/unpack PBO 的路径读取一次当前层，避免清空空隙。关注首次读取的延迟、命中率、传输字节与逐窗帧时间。Q13C 最后确认世界全部维度保存，停止日志之后未见本轮 Java 关闭记录。区分 GLFW 窗口销毁、Java 关闭钩子和游戏正常返回后的 OSMesa 清理，System.exit 不一定走完原生返回路径。
## Quartz iOS · Q13E

- Zink 使用两个像素回读缓冲区，提交当前帧后映射上一帧，增加一帧延迟。初始化像素检查或映射失败时回退同步路径。保留 ANGLE 对照。
- 用原版 1.20.1、Java 17、Zink 和同一存档测试。保持视距、分辨率及画面设置一致。静止 15 秒，跑图一分钟，转向并观察画面方向、颜色、延迟、动画和退出行为。
- 导出 quartz-probe.log、quartz-q13e-jvm.log、quartz-latest.log、quartz-dependencies.log 和 quartz-perf-1.20.1.log。对照 ANGLE 前先保存上一组文件。


Q13D 的纹理合并已大幅降低调用数量。多个跑图窗口里，等待画面完成占主要耗时。QuartzReadback.h 使用 GL_PIXEL_PACK_BUFFER，并在读取后恢复读帧缓冲、打包缓冲和像素布局。ZINK_PBO 的 enqueue_ms、map_ms、present_ms 记录提交、等待前一帧和交付 Metal 的调用时间，均为 CPU 观察值。比较相同场景下的 TOTAL_moving、p95 和 over50，不能仅凭均值宣布追平 ANGLE。主动测试突然转向、退后台和保存退出。
## Quartz iOS · Q13F

- Zink 启动时根据进程剩余内存为图形和原生分配留出空间。Java 堆上限暂定 2304 MiB，不提高较小的用户设置，不修改实例配置。限制年轻代扩张，提前启动并发回收，限制并行工作量。保留双 PBO。
- 新增 MEMORY、MEMORY_WARNING、ZINK_MEMORY 和 HEAP direct_MiB。系统进程占用、Metal 分配及堆外直接缓冲存在重叠，不要相加。预热 Xcode 资源工具。
- 原版 1.20.1、Java 17、Zink，保持原设置和同一路线，用备份世界先测 30 秒。若内存持续快速增长或系统警告，提前保存退出。稳定后再延长。导出 quartz-probe.log、quartz-q13f-jvm.log、quartz-latest.log、quartz-dependencies.log、quartz-perf-1.20.1.log 和同时间的系统终止报告（如有）。


Q13E 回读队列约 6–9 MiB，图集镜像约 3 MiB。观察到 G1 在存活量约 1.75 GiB 时一次扩堆近 1 GiB。缩紧空闲比例，设置初始 IHOP 为 25%，最大年轻代 384 MiB，Java 可见处理器数为 4。关注连续回收、Full GC、最大停顿与剩余额度。如果堆外持续上升，应单独核查 Metal 资源释放和驱动缓存。没有 JetsamEvent 不能确认系统杀进程。
## Quartz iOS · Q13G

- Zink 根据启动时的可用额度保留更多原生内存空间。收到内存警告或额度偏低时，在后台请求系统分配器释放闲置页，限制请求频率。记录分配器使用量、释放量和监控间隔。保留 Q13F 呈现及脚本。
- 原版 1.20.1、Java 17、Zink。原视距和同一测试世界，先静止 15 秒，再移动约一分钟。若定屏，记录时间与声音表现，若能恢复请保存退出。
- 导出 quartz-probe.log、quartz-q13g-jvm.log、quartz-latest.log、quartz-dependencies.log、quartz-perf-1.20.1.log。如有同时间系统终止报告或调试器日志可一并提供。


Q13F 一次运行出现 MEMORY_WARNING，约 22 秒后日志中断，最后一次采样仍有约 1 GiB 可用，尚无系统终止证据。Q13G 的 MEMORY_TRIM 只请求释放未使用的分配器缓存，不释放游戏正在使用的资源。malloc、Metal、物理占用与 JVM 指标可能相互重叠。WATCH_GAP 用于发现恢复后的采样缺口，单凭缺口无法证明为调试器暂停。

依赖核验：Quartz 的 Mesa 25.0.7 与 Prisma2 151f522、Air 037a26e 的 libOSMesa.8.dylib 完整 SHA256 一致。MoltenVK 与 Prisma2 一致，与 Air 不同。Quartz 使用独立 C 图集缓存和双 PBO 回读。Amethyst f98c413 的 Mesa 21.0.0 与 glFinish 呈现为早期对照。上述范围仅指核验的源码快照。

## Q13H · 区分图形库的使用者

Q13G 两份 26.2 报告分别止于 loadVma 和 loadSpvc。对照 26.2 客户端 NativeLibrariesBootstrap，VK.create 成功后才加入 shaderc、spvc 和 vma，随后 Collections.shuffle 使最先报错的库不固定。LWJGL 3.4.1 的 VK.create 在 macOS 平台上会优先寻找 MoltenVK。Quartz 的 GLFW 窗口只提供 OpenGL，Mesa 内部加载的 MoltenVK 无法证明游戏有可用的原生 Vulkan 窗口。

GLFW 3.4.1 只允许游戏探测 Frameworks/libvulkan.1.dylib。当前不随包分发该独立加载器，预期游戏捕获探测失败并继续 OpenGL。检查实际主菜单、存档和 GL_RENDERER，单看加载警告无法判定失败。SDL 的 shaderc/SPVC 及 Mesa 绝对路径不变。

保存停顿样本在保存开始至区块落盘之间发生 56 秒监控空窗，前后有内存警告。WATCH_GAP 的 process_cpu_s 为所有线程累计 CPU 秒数之差，可超过时长，负值表示采样失败。接近零说明进程几乎没有执行，无法单凭该值区分调试器暂停、调度或全线程等待。另查 MEMORY_TRIM duration_ms 与 GC 日志，不把内存警告直接等同于进程被杀。

## Q13I · SDL3 与 GLFW 共用加载器策略

Q13H 的两轮 26.2 均确认 Zink 并保存退出。两轮 26.3 都在加载 VMA 时终止。原先只在 GLFW 下配置独立加载器，遗漏了 SDL3。现在加载器选项与 lwjgl-vulkan 模块使用同一条件，窗口选择独立。核对 NativeLibrariesBootstrap，26.3 在 Vulkan 可用时才额外检查三库，26.4 和 26.4.1 无条件加载 shaderc 与 SPVC，仅 VMA 随 Vulkan 可用性变化。保留原有 SDL 着色器路径。

核验依赖报告 GAME_GRAPHICS 的 vulkan_loader=libvulkan.1.dylib、dedicated_present=false 和 SDL3 下的两项 override=true，再对照 ZINK_GL、SHADER_READY、存档完成及退出记录。加载器配置不代表最终渲染成功。

## Q13J · 提交队列对照与内存审查

Q13I 四份 26.3 / 26.4.1 记录中，进程峰值 3010–3389 MiB，未收到内存警告。一次 17 秒采样间隔与后台时间重叠。细线没有帧级标记，不能与内存、GC 或特定区块建立时间关联。

- QuartzUploads 的 staged buffer 设置面向 ANGLE。Zink 使用独立 GL 分派。四轮 ATLAS_TOTAL queued 和 mirror_bytes 均为零。双 PBO 总计约 5.75–8.68 MiB，不包含 Mesa、Metal 内部副本和在途资源。
- Q13G 的 1.20.1 对比 1.21.11，两组进程峰值均相差数 GiB，堆 used 峰值仅相差 256 / 348 MiB。默认 malloc zone 统计范围有限，不能代替整个进程，Metal、堆和 footprint 不可相加。保留堆上限、G1、内存警告处理和脚本，避免引入更多变量。
- 对照 Prisma2 ZinkConfig.m 的 GL 线程开关。Q13J 将 mesa_glthread 默认值改为 false，保留外部覆盖，日志只代表请求值。与 Q13I 同场景比较。若细线仍在，优先核对区块缓冲复用、同步结果和录屏中的几何形状。若仅帧率回退且两项目标均无改善，恢复 Q13I 的提交设置。
- ZINK_BUFFERS 仅统计经过解析器的命名缓冲调用及客户端等待结果。每窗口累计请求字节数不能用作常驻内存估算。零超时轮询返回 TIMEOUT 可以正常，WAIT_FAILED 和空映射单独检查。探针不改写数据和同步参数。Linux OSMesa 测试覆盖命名缓冲写入、跨偏移复制、映射读取与像素回读，不验证 iOS 驱动。

## Q13K · 缓冲区生命周期

Q13J 的两个 probe 文件有重叠，按启动边界分开后 26.4.1 峰值 2904.1 MiB，1.20.1 峰值 5406.4 MiB 并收到一次警告。两种现象可能彼此独立。关闭 Mesa GL 提交线程后两者仍在。保留上轮线程设置以免同时改变多个变量。

检查实际 iOS OSMesa 符号，部分直接状态访问函数不在动态导出表内。Q13J 只对 dlsym 命中的地址计数，零值不能证明没有映射。Q13K 使用与实际 GL 路径相同的 OSMesaGetProcAddress 回退，检查 ZINK_DISPATCH、GL_CAPS 和 ZINK_BUFFERS。LWJGL 3.4.1 的 extensionFilter 仅过滤 GL_ARB_buffer_storage。26.4.1 RenderPearl BufferStorage.create 有 Mutable 分支，此时 GlBuffer.Direct 不启用持久映射。若闪线无改善或性能明显回退需撤销此选项。超时轮询和 GL_WAIT_FAILED 分开分析。

1.20.1 的区块渲染对象按渲染层预建顶点缓冲，每个对象生成两个缓冲名称与一个 VAO。ZINK_OBJECTS 统计每窗口 Gen/Delete 请求数和可变缓冲请求字节，不等于存活对象或常驻内存。结合 WINDOW 与 MEMORY 比较进入世界、移动和退出阶段。旧版存档如出现 trial_chambers 引用被丢弃，改用隔离的新世界，原存档从升级前备份恢复。

## Q13L · 区块分配与写入同步

Q13K 旧版进入世界的采样窗口生成 130682 个 VAO 和 261364 个缓冲名称。退出窗口删除 130680 和 261360 个，符合 (2×16+1)²×24 个区段、每区段 5 个渲染层、每层一组 VAO/VBO/EBO。名称数不等于驱动实际占用。初始化后仍有明显的堆外增长，不能据此判定泄漏或承诺降幅。

原版 1.20.1 客户端 SHA1 0c3ec587af28e5a785c0b4a7b8a30f9a8f78f838 的 fmp$c 构造渲染层表，fmp 上传前先调用 eim.a() 绑定。LazyVertex 使用 Java Instrumentation 和 Java 17 内置 ASM，仅转换已核对 SHA256 的 eim。构造保留渲染线程断言，首次绑定才调用原 GL 方法。0 表示尚未绑定，-1 表示已关闭，未使用的对象关闭时直接设置 -1。未知内容跳过。此优化不写回客户端。检查 LEGACY_GL、LAZY_VERTEX ready、LAZY_VERTEX deferred 和 ZINK_OBJECTS。若 JVM 在 premain 前失败，先核对外置运行时 libinstrument 及模块可用性。回退时移除启动参数及代理入口。

eic 和 eic$a 经 GL_ARB_timer_query 检测后轮询计时结果，旧版日志出现 6385 次无效查询，首次发生时内存已经上涨。Java 17 Zink 隐藏该可选扩展，关注 timer_query=false 和实际错误计数。

26.4.1 使用 RenderPearl GlBuffer.Direct。Q13K 已确认 persistent_maps=0，但仍有 61036 次非同步映射。C 侧只对 Zink 的非持久、非 coherent、只写命名映射去除 GL_MAP_UNSYNCHRONIZED_BIT，其他标志原样传递。比较 ordered_maps、map_ms、p95、闪线和 GPU 等待。若仍然闪线，回退无效实验，优先区分间接绘制与最终呈现。Amethyst 与 Prisma2 的 OSMesa 使用 glFinish，Quartz 双 PBO 读取前一帧，本轮不混入呈现改动。旧基线 2fc6d01 的 JLI 和 Rust EGL 桥不负责当前 Zink 的 GL 对象分配。

## Q13M · 视距、命令池和间接绘制

Q13L 四次测试。按最后一次 SESSION 分段。1.20.1 两轮均出现 LAZY_VERTEX deferred，VAO 总生成量 10219 / 4554，计时查询错误消失。视距分别为 16 / 12，模拟距离均为 12。水平网格为 1089 / 625，地形和路线也不同，不能把两台设备的差值归给系统。16 区块进入世界时，约三秒内进程从 1948 MiB 升到 3973 MiB，同时可变缓冲请求约 44 MiB，检查分配器和驱动的留存。独立探针 54.978 秒空窗先于进世界，进程 CPU 增量 4.684 秒，恢复时剩余额度 5091 MiB。安全点、进程暂停和应用生命周期需分别核对，恢复后的栈不代表停顿中的栈。

旧版试验在加载 MoltenVK 前请求 MVK_CONFIG_USE_COMMAND_POOLING=0。参考 [MoltenVK 配置](https://github.com/KhronosGroup/MoltenVK/blob/main/Docs/MoltenVK_Configuration_Parameters.md) 的命令复用策略，日志是环境请求，不证明库接受。对照前一版同视距同路线，若峰值无改善且 CPU 或帧时间恶化则撤回。ZINK_LIVE 跟踪 GL 可变和命名存储的最后请求大小，重分配替换、删除扣减。上限 65536 个编号，未知绑定、超限和漏记请求单列。不代表物理占用。Darwin malloc_zone_statistics(NULL) 为所有区合计，与默认区和进程占用重叠，不可相加。

26.4.1 的 RenderSystem.isMultidrawIndirectAvailable 判断最大间接绘制数量是否大于零，GlHeuristics 在仅保留单条间接绘制时仍返回 1。参考 Prisma2 Natives/ZinkConfig.m 的成对过滤策略，在 LWJGL 层过滤两项，LevelRenderer 选择 prepareChunkRenders / DrawSeparate。确认 GL_CAPS indirect=false multi_indirect=false。GEOMETRY 仅统计已拦截调用，记录前帧至少一万个元素且中间帧比相邻两帧均低超过四分之一的情况。转向、界面切换也可能触发，局部消失可能低于阈值。无事件不能排除 GPU 端错误。不要把普通等待超时当成同步失败。

统一 SDL3 和 GLFW 的原生成功呈现计数，修复 SDL3 的 Java HEAP 长期 frame=0。HEAP 时间和窗口输出可与 WATCH_GAP 对照。后台恢复时清空跨帧基线。无额外 GPU 读回。

## Q13N · 实际呈现与提交时间

[补丁审查及 Q13M 数据](../PATCH_AUDIT.md)。Q13N 没有改变渲染路径或内存策略。SUBMIT_PEAK 为每个窗口最慢一次提交，before_swap_ms 含游戏执行、调度、上轮报告等，swap_ms 含回读和呈现提交。METAL_DISPLAY 通过 Metal drawable 的 presentedTime 统计交给屏幕的时间间隔，不用回调到达时间估算。两种时间对齐至 CLOCK_MONOTONIC。异步回调、双 PBO 和在途画面可跨统计窗口，用时间而非行号关联。回调只更新定长计数，日志合并到原有报告。无回调、零或乱序时间、取不到 drawable 分别核对 shown、invalid_or_late、no_drawable。前后台转换可能产生长间隔，需排除。显示时间不能证明连续帧内容不同。

## Q13O · Zink 收尾

逐项取舍与五版量化见 [补丁审查](../PATCH_AUDIT.md)。运行 ios/tests/zink.c 时在库路径后加 direct 可验证现代纹理直传。两条路径均校验像素、解包状态、两段 120 帧统计与一次首帧采样。下一阶段为 Q14 MobileGlues。
