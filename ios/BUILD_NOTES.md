## Quartz iOS · Q15A

- 主线整合，保留共享界面与 Android 构建入口，iOS 使用原生游戏后端。主线 IPA 仅手动构建。
- 覆盖安装后核对账号、实例、外置 Java、渲染器与键位。用已有 1.20.1 和 26.4.1 测试存档验证进出世界。
- 导出 quartz-probe.log、quartz-q15a-jvm.log、quartz-latest.log、quartz-perf-对应版本.log 和 quartz-dependencies.log。

## Quartz iOS · Q14H

- MobileGlues 按地形缓冲区复用纹理视图，写入时保存并恢复解包状态。MG_HEAPS 分开报告重建、复用和各类回退。
- 26.4.1、外置 Java 25、MobileGlues、16 区块。沿用相同画质和内存，静止 10 秒，连续跑向新地形 60 秒，再静止 10 秒。转身、破坏方块，检查地形刷新和内存，保存退出。
- 导出 quartz-probe.log、quartz-q14h-jvm.log、quartz-latest.log、quartz-perf-26.4.1.log、quartz-dependencies.log。对照 MG_HEAPS、MG_DELTA、TOTAL_moving 和 footprint_MiB。

## Quartz iOS · Q14G

- MobileGlues 对已识别的 RGBA32UI 地形纹理按变化范围更新。保留首次整图创建、云层映射与未知状态回退。新增 MG_DELTA。
- 26.4.1、Java 25、MobileGlues、16 区块，保持相同画质与内存。进入测试存档，静止 10 秒、连续跑图一分钟、原地转身并保存退出。观察新地形、破坏方块后的刷新、云和水面。
- 导出 quartz-probe.log、quartz-q14g-jvm.log、quartz-latest.log、quartz-perf-26.4.1.log 和 quartz-dependencies.log。对比 TOTAL_moving、MG_DELTA 与 GL_CPU_PER_FRAME。

## Quartz iOS · Q14F

- 修正 MobileGlues 在纹理缓冲区上限不可用时的地形暂存容量。保留有效原值，记录 MG_TEXEL_LIMIT、MG_VIEW 与 MG_MAP。
- 原版 26.4.1、外置 Java 25、MobileGlues、16 区块、云开启。进入测试存档，观察云层与新地形，移动一分钟，保存退出后重进。若崩溃，先导出日志。
- 导出 quartz-probe.log、quartz-q14f-jvm.log、quartz-latest.log、quartz-perf-26.4.1.log、quartz-dependencies.log 及崩溃报告（若有）。

## Quartz iOS · Q14E

- MobileGlues 纹理缓冲区分配与映射临时使用 COPY_WRITE，完成后恢复绑定。保留云层与原画面复制路径。
- 原版 26.4.1、Java 25、MobileGlues，开启云，沿用 16 区块。进测试存档观察天空和地形，移动一分钟，保存退出后重进。若崩溃先导出日志。
- 保留 quartz-probe.log、quartz-q14e-jvm.log、quartz-latest.log、quartz-perf-26.4.1.log、quartz-dependencies.log 和崩溃报告（如有）。检查 MG_TBO、MG_MAP、MG_UNMAP 及 GAME_SWAP。

## Quartz iOS · Q14D

- MobileGlues 在 LWJGL 层过滤可选 ARB DSA 扩展，让客户端选择绑定帧缓冲的复制路径。新增 MG_BLIT，保留阻塞等待修复。
- 原版 1.21.11、Java 21、MobileGlues、16 区块。先确认 Mojang、菜单和按钮可见，再进测试存档检查地形和背包，保存退出。持续黑屏时等待 20 秒后导出日志，不盲点存档。
- 导出 quartz-probe.log、quartz-q14d-jvm.log、quartz-latest.log、quartz-perf-1.21.11.log、quartz-dependencies.log。核对 GL_CAPS dsa、MG_BLIT 与 GAME_SWAP。

## Quartz iOS · Q14C

- MobileGlues 在阻塞等待 GPU 栅栏时先提交待处理命令，分段等待真实完成。保留轮询、有限等待和错误返回。新增 MG_FENCE 统计。
- 冷启动 1.21.11、Java 21、MobileGlues，沿用 16 区块。确认加载画面、主菜单按钮和文字，进入测试存档跑图一分钟，保存退出。若黑屏持续 20 秒，保留本轮日志。
- 导出 quartz-probe.log、quartz-q14c-jvm.log、quartz-perf-1.21.11.log、quartz-latest.log、quartz-dependencies.log，若有 MG/latest.log 一并保留。

## Quartz iOS · Q14B

- 修正 MobileGlues 上下文交接。只在引导阶段请求 ES3，游戏阶段通过 MG 请求桌面 OpenGL Core。记录实际授予版本、上下文绑定及窗口校验结果。
- 选择 MobileGlues，冷启动原版 1.20.1、外置 Java 17、16 区块。先确认 Mojang 和主菜单正常，再进入测试存档跑图一分钟，观察水面、地形、字体与背包，保存返回菜单。
- 保留 quartz-probe.log、quartz-q14b-jvm.log、quartz-perf-1.20.1.log、quartz-latest.log、quartz-dependencies.log 和 MG/latest.log（若生成）。关键记录为 MG_CONTEXT、C_WINDOW、GAME_SWAP。

## Quartz iOS · Q14A

- 接入 MobileGlues GLES，复用现有 ANGLE 框架，隔离三条渲染路径。增加 MG 初始化、GL 身份与帧提交记录。构建摘要按当前 Q 阶段汇总。
- 设置 → 渲染器 → MobileGlues。冷启动原版 1.20.1，外置 Java 17，16 区块。主菜单检查字体与控件，进入已有测试世界，静止 15 秒，跑图一分钟，检查地形、水面、云和物品栏，保存返回菜单。
- 导出 quartz-probe.log、quartz-q14a-jvm.log、quartz-latest.log、quartz-perf-1.20.1.log、quartz-dependencies.log 及 MG/latest.log（若生成）。注明最后看见的画面。

## Quartz iOS · Q13O

- 收尾审查见 ios/PATCH_AUDIT.md。Zink 现代纹理直接提交，旧版保留热点合并。清除未证实生效的 Mesa 线程设置，合并帧计数和 IPA 内容检查。保留现有堆预算、地形策略与 Metal 呈现探针。
- 使用 Zink、16 区块、原有存档。1.20.1 配 Java 17，跑图一分钟并检查水、岩浆、内存与保存。26.4.1 配 Java 25，跑图三分钟，检查贴图、闪线、方块缺失和短暂停顿。两次之间完全退出，分别导出日志。
- 保留 quartz-probe.log、quartz-q13o-jvm.log、quartz-latest.log、quartz-dependencies.log、quartz-perf-对应版本.log。核对 texture_path=atlas 或 direct 及 ZINK_PBO 的 end_frame。

## Quartz iOS · Q13N

- 保留 Q13M 的 Zink、内存及 JIT 策略。新增 SUBMIT_PEAK 和 METAL_DISPLAY，对照提交前耗时、交换耗时与实际上屏间隔。首次修复与回归统计见 ios/PATCH_AUDIT.md。
- 重点测试 26.4.1、Java 25、Zink。设备冷却后使用原来的世界和 16 区块，静止 15 秒，沿相同路线连续移动 3 分钟。记录首次闪线与停顿的大致时间，注明是否同时发生。无需更改配置或重复创建世界。
- 导出 quartz-probe.log、quartz-q13n-jvm.log、quartz-latest.log、quartz-dependencies.log、quartz-perf-26.4.1.log。若只测试一轮，先保留未录屏的数据。

## Quartz iOS · Q13M

- Zink 旧版对照关闭 MoltenVK 命令池复用。新路径让游戏选择逐组绘制地形。保留延迟分配与有序写映射。实验设置可能提高 CPU 开销。
- 原版 1.20.1、Java 17，用相同存档对比 16 与 12 区块，每次冷启动只改视距，模拟距离固定 12。观察出生区准备是否停顿，移动约一分钟，保存后在菜单停留 15 秒。
- 原版 26.4.1、Java 25、16 区块，移动三分钟。记下首次闪线或方块消失的大致时间、是否在转向或加载新区块。按版本和视距分别保留 quartz-probe.log、quartz-q13m-jvm.log、quartz-latest.log、quartz-dependencies.log、quartz-perf-对应版本.log。
- SDL3 与 GLFW 共用呈现帧号。新增 ZINK_LIVE 和 GEOMETRY，区分缓冲请求存量和累计流量，追踪单帧几何提交量下降。GEOMETRY 不判定屏幕内容。

## Quartz iOS · Q13L

- Zink 旧版路径试验按需分配顶点缓冲。Java 17 运行时包含 libinstrument 时才加载随包代理，仅匹配已审查的原版类内容，不改磁盘上的客户端。关闭该路径的异常 GPU 计时查询，游戏内 GPU 时间统计可能不可用。
- Zink 可变缓冲的非持久只写映射交由驱动同步。保留只读、持久映射和 ANGLE 的行为。关注 ZINK_BUFFERS ordered_maps 和帧时间。
- 1.20.1 使用 Java 17 和上轮独立世界，26.4.1 使用 Java 25 和对应世界。保持 16 区块、相同路线，移动一分钟后保存，返回主菜单等待 15 秒。记录闪线与明显卡顿。
- 每轮导出 quartz-probe.log、quartz-q13l-jvm.log、quartz-latest.log、quartz-dependencies.log 和 quartz-perf-对应版本.log。若启动中断，提供本次生成的文件即可。

## Quartz iOS · Q13K

- Zink 与 LWJGL 3.4.1 组合下暂时过滤 ARB_buffer_storage，让支持回退的客户端采用可变缓冲。保留直接状态访问、间接绘制、堆预算和 Q13J 提交策略。补齐 OSMesa 动态函数探测。
- 原版 26.4.1、Java 25、Zink，静止 15 秒后沿相同路线跑图一分钟，观察闪线。1.20.1 用 Java 17 和独立新世界测内存，保持 16 区块。请勿降级打开新版存档。
- 每轮导出 quartz-probe.log、quartz-q13k-jvm.log、quartz-latest.log、quartz-dependencies.log 和 quartz-perf-对应版本.log。记录是否闪线、移动或静止时出现、有无明显帧率下降。

## Quartz iOS · Q13J

- Zink 对照测试，默认关闭 Mesa GL 提交线程。保留双 PBO、图集合并、Java 堆预算和呈现方式。ZINK_BUFFERS 新增命名缓冲区流量与同步结果，分配请求总量不代表实时占用。
- 原版 26.4.1、Java 25、Zink，保持原画质和视距。静止 15 秒，沿相同路线移动一分钟，观察是否闪现细线。再用 1.20.1、Java 17、独立测试世界对照内存，出现警告或持续快速增长时提前保存退出。
- 分版本导出 quartz-probe.log、quartz-q13j-jvm.log、quartz-latest.log、quartz-dependencies.log 和 quartz-perf-对应版本.log。记录闪线大致时间和是否随转向移动。

## Quartz iOS · Q13I

- 将游戏 Vulkan 探测与 Mesa 内部 MoltenVK 的隔离扩展到 SDL3。保留 SDL3 的 shaderc 和 SPVC 绑定，依赖报告新增 GAME_GRAPHICS，记录 JVM 实际收到的加载器设置。
- 原版 Java 25、Zink，先 26.3 再 26.4.1。观察菜单、文字、水面和云，移动约一分钟，保存并退出。若加载失败保留本次日志后再换版本。
- 按版本导出 quartz-probe.log、quartz-q13i-jvm.log、quartz-latest.log、quartz-dependencies.log 和 quartz-perf-对应版本.log。

## Quartz iOS · Q13H

- 隔离 GLFW 3.4.1 的 Vulkan 探测与 Mesa 内部 MoltenVK。保留 SDL、OpenGL 呈现、堆预算与 JIT 脚本。监控中断时记录进程 CPU 时间和剩余额度，记录内存回收耗时。
- 优先测试原版 26.2、Java 25、Zink，进入世界后走动并保存退出。确认 GLFW_VULKAN dedicated_loader=0 和实际 GL 渲染器。可选回归 1.20.1、Java 17 的保存退出。
- 导出 quartz-probe.log、quartz-q13h-jvm.log、quartz-latest.log、quartz-dependencies.log 和 quartz-perf-对应版本.log。若停顿，记录起止时间及能否自行恢复。

## Quartz iOS · Q13G

- Zink 根据启动时的可用额度保留更多原生内存空间。收到内存警告或额度偏低时，在后台请求系统分配器释放闲置页，限制请求频率。记录分配器使用量、释放量和监控间隔。保留 Q13F 呈现及脚本。
- 原版 1.20.1、Java 17、Zink。原视距和同一测试世界，先静止 15 秒，再移动约一分钟。若定屏，记录时间与声音表现，若能恢复请保存退出。
- 导出 quartz-probe.log、quartz-q13g-jvm.log、quartz-latest.log、quartz-dependencies.log、quartz-perf-1.20.1.log。如有同时间系统终止报告或调试器日志可一并提供。

## Quartz iOS · Q13F

- Zink 启动时根据进程剩余内存为图形和原生分配留出空间。Java 堆上限暂定 2304 MiB，不提高较小的用户设置，不修改实例配置。限制年轻代扩张，提前启动并发回收，限制并行工作量。保留双 PBO。
- 新增 MEMORY、MEMORY_WARNING、ZINK_MEMORY 和 HEAP direct_MiB。系统进程占用、Metal 分配及堆外直接缓冲存在重叠，不要相加。预热 Xcode 资源工具。
- 原版 1.20.1、Java 17、Zink，保持原设置和同一路线，用备份世界先测 30 秒。若内存持续快速增长或系统警告，提前保存退出。稳定后再延长。导出 quartz-probe.log、quartz-q13f-jvm.log、quartz-latest.log、quartz-dependencies.log、quartz-perf-1.20.1.log 和同时间的系统终止报告（如有）。

## Quartz iOS · Q13E

- Zink 使用两个像素回读缓冲区，提交当前帧后映射上一帧，增加一帧延迟。初始化像素检查或映射失败时回退同步路径。保留 ANGLE 对照。
- 用原版 1.20.1、Java 17、Zink 和同一存档测试。保持视距、分辨率及画面设置一致。静止 15 秒，跑图一分钟，转向并观察画面方向、颜色、延迟、动画和退出行为。
- 导出 quartz-probe.log、quartz-q13e-jvm.log、quartz-latest.log、quartz-dependencies.log 和 quartz-perf-1.20.1.log。对照 ANGLE 前先保存上一组文件。

## Quartz iOS · Q13D

- Zink 的纹理缓存改为按跨帧更新频率分配，首次接管时读取原始像素。仍限制 12 MiB，空间不足时回收近期未更新的纹理。新增 ATLAS_CACHE、ATLAS_ACTIVE 与窗口及上下文退出日志。
- 使用 1.20.1、Java 17、Zink 和相同的视距、分辨率，静止 15 秒后跑图约一分钟，检查动画和贴图。先保存回主菜单，再退出游戏，观察哪一步停止响应。
- 导出 quartz-probe.log、quartz-q13d-jvm.log、quartz-latest.log、quartz-dependencies.log、quartz-perf-1.20.1.log 及同时间的系统报告（如有）。

## Quartz iOS · Q13C

- Zink 合并连续的 RGBA8 纹理更新。按纹理层级记录变化范围，绘制前提交，限制镜像像素总量为 12 MiB。增加 ATLAS_TOTAL 统计。保留 ANGLE 路径。
- 用 1.20.1、Java 17、Zink 复测。保持存档、视距和分辨率一致，静止 15 秒，移动至少 45 秒。检查水、岩浆、火焰、物品栏和文字，观察后半段帧率并保存退出。
- 导出 quartz-probe.log、quartz-q13c-jvm.log、quartz-latest.log、quartz-dependencies.log 和 quartz-perf-1.20.1.log。

## Quartz iOS · Q13B

- Zink 使用 Mesa 25.0.7 及其配套 MoltenVK，移除旧版独立 glapi，向 Mesa 请求多线程提交。增加纹理更新尺寸、层级及耗时统计。
- ANGLE 上传配置归并到 QuartzUploads.h，旧版本保留默认行为，26.x 及以上请求暂存更新。Zink 独立配置。
- 首测 1.20.1、Java 17、Zink，同存档同视距静止 15 秒，再移动 30 秒。核对水、岩浆等动画和光照，保存退出。导出 quartz-probe.log、quartz-q13b-jvm.log、quartz-latest.log、quartz-dependencies.log 和 quartz-perf-1.20.1.log。

## Quartz iOS · Q13A

- 打包时先创建 Frameworks，再复制和检查所有原生库。
- 设置 → 渲染器可选 Zink 或 ANGLE。默认 ANGLE，选择对所有实例生效。Zink 经 OSMesa、MoltenVK 和 Metal 呈现，独立解析 GL 函数，复用游戏输入和窗口生命周期。
- 先选 Zink，用 1.20.1 和 Java 17 验证主菜单、地形和保存。通过后测试 1.21.11 与 Java 21，再测试 26.2、26.3、26.4 与 Java 25。每次完全退出并重新开启 JIT。用独立测试世界，避免存档降级。
- 每次启动前备份上一轮的 quartz-probe.log、quartz-q13a-jvm.log、quartz-latest.log、quartz-dependencies.log、quartz-perf-版本号.log 和崩溃报告。关注 ZINK_GL、ZINK_BGRA 和 ZINK_PRESENT。

## Quartz iOS · Q12U

- 修复区块批处理使用零容量暂存区的问题。C 层将缓冲纹理容量与可用数组纹理存储对应，分开处理云层和地形格式。复用 GPU 镜像，追踪写入范围并在删除缓冲时释放。
- 检查 TEXEL_LIMIT、TEXEL_SHADER、TEXEL_UPLOAD 和 TEXEL_INVALID。Mesa 回归覆盖着色器、跨行读取、缓存及局部更新。
- 沿用 26.4、Java 25 和原存档。检查地形和光照，跑图后保存重进，通过后再测 26.4.1。导出 quartz-probe.log、quartz-q12u-jvm.log、quartz-latest.log、quartz-dependencies.log、quartz-perf-版本号.log 与崩溃报告。

## Quartz iOS · Q12T

- 26.4 已通过 JNA。地形顶点程序的四次缓冲纹理读取在 Metal 编译时缺少 ANGLE_texelFetch 定义，导致必需的管线链接失败。
- 在游戏设备类上处理同步与异步源码编译，仅对匹配的 ANGLE 环境补充 texture_buffer 读取重载。沿用原始索引和 GPU 缓冲区，不复制区块数据。增加 C 回归检查和 METAL_FETCH 日志。
- 先测原版 26.4 与 Java 25，检查进入世界、移动加载新区块、地形贴图、光照、云水及保存。通过后再测 26.4.1。导出 quartz-probe.log、quartz-q12t-jvm.log、quartz-latest.log、quartz-dependencies.log、quartz-perf-版本号.log 和崩溃报告。

## Quartz iOS · Q12S

- 修复 26.4 启动时缺少 JNA 原生分发库。按依赖坐标成对替换运行类路径，保留下载目录原件。隔离 iOS arm64 库，启动前检查 getLastError 并输出 JNA_BEGIN 与 JNA_READY。
- CI 并行测试宿主 JNA，检查 iOS 库架构、JNI 导出与 IPA 文件。保持原有 Java 25、SDL3、ANGLE、Shaderc 和 SPIRV-Cross 配置。

先重试原版 26.4，沿用现有实例、JIT 和 Java 25。检查加载、菜单、进世界、云水及保存退出，成功后再测 26.4.1。每次分别导出 quartz-probe.log、quartz-q12s-jvm.log、quartz-latest.log、quartz-dependencies.log、quartz-perf-版本号.log 和本次崩溃报告（如有）。

## Quartz iOS · Q12R

- 放开原版 26.x 数字正式版入口，按版本元数据读取资源索引和客户端校验值。26.1–26.2 使用 GLFW，26.3 起使用 SDL3。未实测的版本仅开放尝试。
- 26.4 与 26.4.1 使用外置 Java 25 和索引 36，保留当前 Shaderc、SPIRV-Tools、SPIRV-Cross、ANGLE 与上传策略作为对照。ROUTE 记录实际启动选择。

先试 26.4 再试 26.4.1。分别新建原版实例，沿用 JIT 脚本与画质。观察加载、菜单、云水、移动与保存。每次切换前导出 quartz-probe.log、quartz-q12r-jvm.log、quartz-latest.log、quartz-dependencies.log、quartz-perf-版本号.log，异常另附 crash-reports、hs_err 和 .ips（若有）。

## Quartz iOS · Q12Q

- 开放原版 26.1，外置 Java 25、资源索引 30、LWJGL 3.4.1 与 GLFW。与 26.2、26.3 使用独立实例。
- ANGLE 暂存上传从仅 26.2 改为按游戏主版本选择，26 及以后默认启用。旧版沿用驱动策略。性能报告分开记录请求与实际状态。

先复测 26.3 的原路线，再冷启动 26.1 新实例。两版保持相同视距、模拟距离与画质，分别跑图约一分钟。不要用旧版本打开新版存档。每次切换前导出 quartz-perf-版本号.log、quartz-probe.log、quartz-q12q-jvm.log、quartz-latest.log 和 quartz-dependencies.log。

## Quartz iOS · Q12P

- 针对 26.3 资源加载时的两类 ANGLE 错误，用 C 将片元输出数组的动态写入转到临时数组，再按固定位置提交。保留原输出名、透明效果及提前返回行为。
- 云层缓冲纹理按声明类型和采样调用识别，兼容 RenderPearl 生成的变量名。复用已有像素上传路径。新增 FRAGMENT_ARRAY、CLOUD 与 BUFFER_SHADER 诊断。

原版 26.3、外置 Java 25、沿用原 JIT 脚本，无需重装游戏。观察 Mojang 加载、标题菜单、世界中的云、水和玻璃，验证移动与保存退出。导出 quartz-probe.log、quartz-q12p-jvm.log、quartz-latest.log、quartz-dependencies.log、quartz-perf-26.3.log 和本次 crash-reports（如有）。

## Quartz iOS · Q12O

- 补齐 26.3 RenderPearl 使用的 Shaderc 和 SPIRV-Cross 原生库，沿用 SDL3、ANGLE 与外置 Java 25。
- CI 校验发布包、四个库、arm64 架构、导出和 IPA 文件。启动时检查实际加载的 39 个接口，记录 SHADER_LOAD 与 SHADER_READY。首次提取和其他依赖并行，缓存仅保留所需库。

原版 26.3，沿用原 JIT 脚本和默认画质。检查加载、菜单文字、触控、进世界与保存退出。回传 quartz-probe.log、quartz-q12o-jvm.log、quartz-dependencies.log、quartz-latest.log、quartz-perf-26.3.log 和本次 crash-reports（如有）。

## Quartz iOS · Q12N

- 26.3 的 SDL 绑定与核心统一为 LWJGL 3.4.1，修复 SdlDebug 初始化时的 Callback.Descriptor 构造器不匹配。SDL 原生库版本不变。
- 将 SDL 符号解析入口移到加载原生桥的宿主类，避免游戏类加载器查找 JNI 失败。增加 SDL_LINK 预检与 CI 回调分配、释放测试，桌面测试库不进 IPA。

原版 26.3、外置 Java 25、沿用原 JIT 脚本。检查菜单、声音、键鼠、进世界、保存重进。回传 quartz-probe.log、quartz-q12n-jvm.log、quartz-dependencies.log、quartz-latest.log、quartz-perf-26.3.log 和本次 crash-reports（如有）。

## Quartz iOS · Q12M

- 按实例 ID 和 Java 主版本共同校验目标。26.2 与 26.3 共用外置 Java 25，资源索引分别为 32 和 34，保持独立游戏目录。
- 26.3 首轮接入 SDL3。SDL 管理逻辑窗口和事件，Quartz 继续管理 UIKit、EGL 和呈现。WINDOW_AUDIT 区分 SDL 与 GLFW，增加 SDL_INIT、SDL_WINDOW、SDL_CONTEXT、SDL_GL 和 SDL_SWAP 日志。
- CI 增加双版本 Java 25 参数测试，复用已校验的依赖缓存。保留原 JIT 脚本。只构建 iOS IPA 与脚本 ZIP。

原版 26.3 新实例，Java 25，开启 JIT。验证首帧、菜单、文字、触控、新世界移动和保存重进。完全退出后再选 26.2 验证目录和版本。每次导出 quartz-probe.log、quartz-q12m-jvm.log、quartz-dependencies.log、quartz-latest.log、quartz-perf-版本号.log，异常附崩溃报告（如有）。

## Quartz iOS · Q12L

- 为 1.20.1、1.21.11 与 26.2 增加分版本性能报告，区分移动输入、视角锁定与自由指针。保留原渲染与 Java 设置。
- 统计帧时分位、慢帧、绘制量、八类 GL 入口、输入轮询、CPU、进程内存和热状态。每约三秒刷新累计值，后台时间剔除。Java 堆随帧号写入 quartz-probe.log。
- 新架构 Actions 摘要仅列近期五次运行。完整历史与测试要求保留在仓库，技术明细保留在各步骤日志。

同机同画质、视距及模拟距离，按版本分别测试静止、已生成路线与新区域。收集 quartz-perf-版本号.log、quartz-probe.log、quartz-q12l-jvm.log、quartz-dependencies.log、quartz-latest.log，详见 ios/q12/README.md。

## Quartz iOS · Q12K

- 26.2 跑图有一段 4.9 FPS，平均帧时约 203 ms，其中 glBufferSubData 占 164.51 ms，EGL 交换仅 0.04 ms。仅该版本请求 ANGLE 暂存上传，其他版本保留默认策略，尊重外部配置。保留视距、同步呈现与 Java 参数。
- UPLOAD 记录驱动状态、对齐情况、慢调用数、最长写入的目标及偏移。暂存可能增加瞬时内存、复制或其他阶段等待。以整体帧时和画面正确性为准。后台恢复定屏尚未验证。
- 合并依赖清单与类路径的文件扫描。脚本内容不变，离线校验和归档与 Java 编译并行，保留失败检查。

外置 Java 25，原版 26.2，视距 16、模拟距离 5，沿相同路线分别经过已生成区块和新区块。再单独验证后台恢复。导出 quartz-probe.log、quartz-q12k-jvm.log、quartz-dependencies.log、quartz-latest.log。

## Quartz iOS · Q12J

- 修复打包阶段重复下载 XcodeGen 与 ldid 的竞争。每轮仅在独立临时目录准备一次，校验后只读，打包复用。保留 Java 25 与恢复时序实验。
- 内置依赖检查，随原版启动写入文稿根目录 quartz-dependencies.log。清单、资源、类引用、GLFW、GL 能力及原生加载分阶段记录。复用已有类文件扫描，附加文件索引可能增加启动时间。
- 桌面 Java 25 运行 26.2 至标题页，扫描出 1441 个外部类引用，三个 ca.weblite.objc 引用未解析。静态引用不代表必需；真机库映射和启动耗时待验证。

每版启动后单独保留 quartz-dependencies.log，连同 quartz-probe.log、quartz-q12j-jvm.log、quartz-latest.log 回传。详细读法见 ios/q12/README.md。

### Java 25 与恢复时序

- 26.2 第二次恢复后仍有约 16 秒的提交，末段 7.2 FPS、平均交换 1.46 ms，随后日志中断。日志没有证明某一条 GL 调用、JVM 或主线程已挂起。对照组视距 12，故障组 16，不能直接按版本归因。
- 仅 Java 25 试验初始代码缓存 48 MiB、扩容 8 MiB、编译线程 2、GC 暂停目标 50 ms，保留最大代码缓存。恢复渲染推迟至应用激活与视图布局完成。保留高刷、同步呈现及视距。可能增加冷启动内存或延长编译预热。
- 记录 JVM 安全点、WATCH 阶段及 GPU_CALL 中五种 GL 调用的 CPU 耗时和帧间隔分布。GL 调用时间可能包含前序 GPU 等待。不是 GPU 时间戳。详见 ios/q12/README.md。

用外置 Java 25 在 26.2 测纯前台、两次后台返回和相同路线。视距与模拟距离均先设 12；稳定后视距升至 16。定屏保持前台 20 秒，重启前取 quartz-probe.log、quartz-q12j-jvm.log、quartz-latest.log，记录时间、声音及系统响应。

## Quartz iOS · Q12I

- 保留高刷请求。撤销强制解锁，EGL 初始交换间隔回到 1。已有 options.txt 同时包含 maxFps:260 和 enableVsync:false 时恢复到 120 和 true；无法区分手动设置的相同组合。没有配置文件时由游戏生成。移除未明显获益的 26.2 后台线程限制。
- 参考 Prisma2 和 Air 的 SceneDelegate、ctxbridges/gl_bridge 与 SurfaceViewController。应用失活时在轮询或提交边界等待，回前台、重新激活或销毁时唤醒。不能撤回已经提交的 GPU 工作。前台定屏的根因尚未证实。
- 移除正常游戏期间的周期性 Java 全线程抓栈。原生 WATCH 每两秒检查一次主队列响应和提交计数，连续异常、恢复或每十秒汇总。in_swap 代表采样时正在交换，parked 表示生命周期暂停。保留停帧抓栈、PACE 和 GC 日志。

覆盖安装，先纯前台跑图，再单独测控制中心与前后台切换。若停帧，保持前台约 20 秒，记录声音、触控和发生时间，导出 quartz-probe.log、quartz-q12i-jvm.log、quartz-latest.log。避免在重要世界中强退。

## Quartz iOS · Q12H

- 26.2 真机已可进入世界。跑图时曾出现 300 帧耗时 29.47 秒。仅对 Java 25 的目标按在线核心数限制原版后台线程池，保留视距、模拟距离和画质。可能延长新地形生成时间，待对照。
- 参考 Amethyst 的 SurfaceViewController、Info.plist 和 Prisma2 的 JavaLauncher。高刷屏游戏期间请求最高 120 Hz。每次启动将 enableVsync 写为 false、maxFps 写为 260（原版无限制），EGL 初始间隔请求 0。游戏内仍可调整，退出后设置文件保留变更。系统和 ANGLE 仍可能限制实际显示频率。
- C 侧每约三秒汇总 PACE，swap_ms 只计 EGL 交换，other_ms 包含其余全部耗时。DISPLAY 为屏幕回调频率，不能当作可见游戏帧率。日志增加 GC 暂停记录，不修改同步对象或跳过绘制。

同一存档、16 区块、相同模拟距离，依次静止、沿已生成路线移动、向新区域探索，各 30 秒。对比 F3 与 Metal HUD，回传 quartz-probe.log、quartz-q12h-jvm.log 和 quartz-latest.log。用 1.21.11 对照。桌面 Java 25 已到标题页，iOS 性能待测。

## Quartz iOS · Q12G

- 26.2 首帧回收同步对象时，LWJGL 3.4.1 调用 GL32C.glDeleteSync(long)，旧 iOS 库只有 nglDeleteSync。仅在 26.2 注册对应 JNI 方法，经当前上下文调用真实 GL 删除接口。
- 预检与启动按原版版本匹配实例。1.20.1 和 1.21.11 共用 .minecraft，旧存档等首次复制，同名项目使用 import-N- 前缀，旧目录保留。已有全局设置优先，否则首份生效。26.2 仍隔离。请预留复制空间，备份世界，避免降级打开。
- 新实例内存默认物理内存一半，滑条按 128 MB 调整至设备总量，旧配置保留，实际堆受系统限制。编辑器实时显示描边、圆角和透明度。

真机验证时交替启动两个旧版本，检查存档可见性及各自内存，拖动编辑器滑条。用外置 Java 25 启动 26.2，检查标题页、新世界及保存退出。回传 quartz-probe.log、quartz-q12g-jvm.log、quartz-latest.log，异常附崩溃报告。

## Quartz iOS · Q12F

- 新增原版 26.2 和外置 Java 25，使用资源索引 32、独立默认游戏目录及 OpenGL 路径。保留 1.20.1 和 1.21.11。
- 按版本隔离 LWJGL 3.4.1 模块、JNI 核心、STB 和 GLFW 适配器。补齐启动期平台与输入接口，修复退出时访问桌面回调表的问题。
- 桌面 Java 25 下检查 59 个 GLFW 方法、231 个 LWJGL 类，到达标题页并正常退出。iOS 原生加载、Metal 图形、音频和存档待验证。仅传递已确认字符。

新建 26.2 实例，选择 Java 25 并冷启动。检查标题页、输入、云层、创建世界、保存和重进。异常时保留探针、JVM、游戏及系统崩溃日志。

## Quartz iOS · Q12E

- 双指菜单滚动跟随手指方向。直接点按在抬手时确认，双指接管后取消待处理的点按，释放已有拖动。保留世界视角与显式滚轮键方向。
- 接入 Prisma2 iOS SDL3 原生库，校验 arm64、导出和装包。原有 GLFW 游戏继续使用当前窗口。启动时检查 SDL3 事件子系统，不创建额外窗口。
- 本地输入测试与 Linux SDL3 事件回读通过。26.3 的 Java 25、LWJGL 3.4.3、窗口、输入和图形路径尚未整体验收。

以 1.21.11 测试设置列表、滑块、虚拟鼠标、三指编辑和世界多指操作。回传探针、游戏、JVM 日志，检查 Q12E SDL3 行。

## Quartz iOS · Q12D

- 修正关闭日志时整数属性掩码仅用于诊断而导致的 Clang 编译错误。绘制和诊断共用同一掩码，保留严格警告检查。
- Q12C 控件贴图恢复但文字缺失。删除固定顶点格式判断和临时改写应用顶点数组的路径。
- 在 C 层统一处理正基顶点的非实例化索引绘制。复用独立顶点数组，按实际格式保留整数、归一化属性和不同缓冲布局。零偏移和实例化绘制沿用原生路径。
- 新增交替布局像素与绑定回归，桌面通过。Metal 根因待真机确认，关注世界帧时间及含顶点编号的特殊着色器。

检查首页文字和按钮能否同时显示，切换设置、存档列表、聊天和背包，回到菜单。提供截图与探针、游戏、JVM 日志。

## Quartz iOS · Q12C

- 原版 1.21.11 已能进入世界并保存。部分菜单控件可点击但贴图不可见，日志确认 GUI 图集已创建，根因待实机验证。
- 对带基顶点偏移的 POSITION_TEX_COLOR 批次改用顶点缓冲偏移，兼容合并和分离布局，绘制后恢复绑定。限制图集诊断次数，保留文字和云层路径。
- 桌面菜单已命中 1024×1024 图集。合并布局像素对照、状态恢复、云层回读及旧版 89 组双模式着色器测试通过。

对照首页按钮、悬停、设置滑块、对话框与背包。保存重进，异常时提供截图、探针、游戏和 JVM 日志。

## Quartz iOS · Q12B

- 原版 1.21.11 的 clouds 和 flat_clouds 共用缓冲纹理读取逻辑。ANGLE Metal 生成的 ANGLE_texelFetch 未定义，必需管线链接失败并终止资源加载。
- 在 C 层将原版 CloudFaces 有符号字节映射至单层数组纹理，按行上传并还原像素解包状态。保留原版几何、颜色和云层选项。共享宿主缓存排除根目录交接文档。
- Mesa 验证主菜单和四种长度的上传回读。旧版 89 组着色器在 GLSL 150、330 下均通过。Metal 实机和进世界仍待验收。

进入原版 1.21.11 的主世界，在白天切换快速和高品质云层，移动并保存重进。提交探针、JVM、游戏日志和异常截图。观察 CLOUD shader、CLOUD upload 与首条 Metal 错误。

## Quartz iOS · Q12A

- 新增原版 1.21.11 与外置 Java 21 的启动路径，保留 1.20.1 与 Java 17。按目标版本检查运行时和实例，分开默认游戏目录。
- 分别校验客户端、资源索引和 Java 主版本。补齐新版 GLFW 接口和窗口状态通知，加入 FreeType 依赖与构建检查。
- 桌面模拟到达新版主菜单。指针形状暂统一使用系统桥的箭头，iOS 图形、音频和存档待验证。

新建独立的 1.21.11 实例，下载 Java 21 后启动，检查菜单文字、切后台、创建世界、保存及重进。冷启动回归 1.20.1。异常请附探针、JVM 和游戏日志。

## Quartz iOS · Q11F

- A20 / iOS 27.0.1 的 Q11E 日志显示 `Q11E JIT flags computed=5 os=27 txm=1`，随后走入 direct，`vm_protect RX` 返回 `kr=2`，两个 dyld hook 都失败。Q11E 用 RX 探测决定是否 mirrored；A20 的探测结果为真，但 TXM 仍不允许直接改 dyld 页，因此这轮改为：iOS 26+ 且 TXM 的进程一律走 mirrored，不再依赖 RX 探测。
- `DeviceCanCreateRXMap` 的探测补上 Amethyst 原版写的页面首字；Q11F 同时保留 direct / mirrored 选择日志和 RX 探测值。
- JIT 脚本保持不变，仍是已发布并验证过命令结构的 `Quartz-JRE17-Q11E.js`（command 3/4、旧 0x69 映射、默认常驻）。Q11F IPA 打包同一个脚本；无需换脚本。
- iOS 18 direct 路径不变；iOS 26 非 TXM 的 hardware breakpoint 路径仍未实现，会明确报错。

用 Q11F IPA 覆盖安装，StikDebug 继续选 `Quartz-JRE17-Q11E.js`，保持连接后启动外部 Java 17 的原版 1.20.1。先看 `quartz-probe.log` 的 `Q11F selection`、`Q11F bypass using mirrored`、两个 `mirror hook` 和 `bypass=1`。

A20 之前缺少的不是 JS 命令，而是 mirrored 选择条件；Q11F 修正的是 C 侧选择。若仍停在 2%，提供 quartz-probe.log、quartz-q11f-jvm.log 和 StikDebug 的脚本日志。
