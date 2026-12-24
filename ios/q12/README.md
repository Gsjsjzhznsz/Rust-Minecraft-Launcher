# Q12E · SDL3 与输入

[Amethyst f98c413](https://github.com/AngelAuraMC/Amethyst-iOS/blob/f98c413/Natives/SurfaceViewController.m) 使用双指直接触控手势，并在游戏抓取鼠标时停用菜单滚动。Quartz 保留位移累计，修正方向。QuartzContact.h 识别点按、拖动与取消，UIKit 负责触点和手势生命周期。

[Prisma2 151f522](https://github.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/tree/151f522214d29173514179d1ff1075bec935e6e3) 提供修改过的 iOS SDL 3.4.0 动态库。来源及哈希见 ../q6b/lwjgl.sh，授权见 ../q2/SDL3-LICENSE.txt。核对其 patches/sdl3-amethyst.patch、Natives/sdl3_hook.m 和 LWJGL 版本。QuartzSDL.h 在主线程验证事件子系统，仅取回自己的事件。游戏启动日志预期 uikit=1 和 event_roundtrip=1。当前 GLFW 游戏仍独占画面。

- [26.2 元数据](https://piston-meta.mojang.com/v1/packages/fee09fdb5a5345b3299abdf8c3bf3510ecbb145a/26.2.json) 指定 Java 25 和 LWJGL GLFW 3.4.1。
- [26.3 元数据](https://piston-meta.mojang.com/v1/packages/8a56e718e635b6285e362744be29149f3402cc6c/26.3.json) 指定 Java 25 和 LWJGL SDL 3.4.3。sdl-26.3.txt 来自官方客户端 e877b6a07acd633fb3bb475002175cec036e7b87 的 class 常量池，提取 org/lwjgl/sdl 下 SDL_ 前缀方法引用，去重得到 83 个。CI 检查导出名称，仍需验证 ABI 和行为。
- 后续按版本隔离 LWJGL 核心、JNI 和绑定。不要混用 Prisma2 的 3.4.1 快照和 3.4.3。验证隐藏工具窗口和主窗口复用、UIKit 事件桥、GL 上下文、Vulkan 加载器、文本输入与生命周期，再开放 26.3。当前未移植整套窗口钩子。

## Q12F · 26.2

- QuartzTarget.h 管理三套游戏和资源索引，JNI 入口传递 Java 主版本。当前一个主版本仅对应一个游戏版本，增加 26.3 之前须改为显式游戏标识。
- 官方 26.2 客户端 SHA-1 为 2dc72797acbc1b63fc16a11c4ac393605f453754，资产索引 32。Java 管理沿用 Quartz runtime-assets 的外置 Java 25。预检和下载入口均在 Quartz 内。
- ios/q6b/lwjgl.sh 固定 Mojang 的 3.4.1 Java 模块及 Prisma2 151f522 的 iOS JNI 核心、STB，独立目录 Frameworks/lwjgl341 优先搜索。FreeType、OpenAL、OpenGL 等复用已验证的库。3.4.1 与旧版分别编译，类路径只进一套。
- glfw341.py 在构建期合成独立 GLFW 适配器。GLFWVulkan 如实报告当前 ANGLE 窗口不提供 Vulkan。Callbacks 释放 Java 引用。UIKit 处理输入法候选，游戏仅接收提交文本。
- 本地桌面使用 Linux JRE 25 和 Mesa 3.3，模拟窗口到 TitleScreen 后退出，未测试世界或真实声音。查日志按 TARGET、RUNTIME、LWJGL_LINK、GLFW_AUDIT、MC_MAIN_BEGIN、C_WINDOW、GAME_SWAP 的先后顺序。排查原生路径时区分 liblwjgl、STB 与 OpenGL。
- 26.3 先核对 3.4.3 JNI 再接入 SDL3。26.4 暂不开放，Air 的 SPVC 修复需核实具体提交、调用栈和实际图形后端。

## Q12J · 26.2 恢复与性能对照

- Q12I 的两次恢复都已继续提交，第二次恢复到最后一条 PACE 相隔 15.655 秒。最后一次 WATCH 仍未检测到连续缺帧。后台前已有 4.6 FPS 窗口，须分别验证低吞吐和整机进程停顿。显示回调频率、Metal HUD、游戏提交次数属于不同测量点。
- 上游审查：[Prisma2](https://github.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/tree/151f522/Natives) 和 [Air](https://github.com/Gsjsjzhznsz/Air-Minecraft-iOS-Launcher/tree/037a26e/Natives) 的 JavaLauncher.m、SceneDelegate.m、ctxbridges/gl_bridge.m。两者都有同源的暂停机制，不能视为两次独立验证。两组实测 JVM 均请求 240 MiB，未套用上游旧环境代码缓存总量。已记录的最长单次 GC 暂停约 35 ms，热路径需要排查安全点及原生等待。
- 26.2 链接检查 231 类通过，但 GL32/33 能力布尔值均为 false。与 1.21.11 共有 LWJGL 版本警告，26.2 另有 Vulkan 加载失败，实际已进入 OpenGL。比较三份 libGLESv2 的 SHA256 完全相同。按 LWJGL 3.4.1 GLCapabilities.java 的 GL32 和 GL33 核心条件检查 Mach-O 原始导出，各缺 4、13 个，包括 glProvokingVertex 和 glQueryCounter。导出差异不能直接断定实际调用或性能后果，不伪造支持标志。
- GPU_CALL 的 upload、blit、sync、map、clear 对应 glBufferSubData、glBlitFramebuffer、glClientWaitSync、glMapBufferRange、glClear。只拦截真实地址匹配的调用，不改变参数或返回值。每组直方图为 ≤10、(10,17]、(17,34]、(34,50]、>50 ms 的帧数。仅覆盖这些入口，不能将剩余时间都算作 Java。WATCH 全部停止时还需要系统终止、内存压力或调试器状态等证据。

### Q12J 内置依赖报告

启动进入 iOS 原生检查时重写文稿根目录 quartz-dependencies.log，后续阶段追加。每次启动前保存上一份。若未通过启动器下载、账号或 Java 预检，可能没有本轮报告。检查第一行版本。

1. CLIENT、INVENTORY、SIZE_OK、REQUIRED_MISMATCH 为客户端和便携依赖的预检。declared_sha1 来自版本清单；只有 CLIENT_SHA1 verified 证明实际校验客户端。资源对象检查大小与存在性，异常样例最多 128 个。PLATFORM_REPLACED 是单独处理的桌面 LWJGL 条目，RULE_FILTERED 是规则筛除，均不表示实际替换已成功。
2. CLASSPATH 是计划加入统一加载器的顺序与 JAR 条目统计，DUPLICATE 标出客户端引用的同名类。RESOLVED_REF 是加载器资源可见性，PROVIDER 是来源汇总。扫描限原版客户端常量池 Class 条目，最多 65536 种，单类不超过 2 MiB，总计 128 MiB。未覆盖全部反射、动态下载、描述符和模组依赖。UNRESOLVED_REF 对照异常栈确认。GLFW_OK / GLFW_MISSING 对比静态方法签名。
3. CAP 与 GL_AVAILABLE / GL_UNAVAILABLE 是本上下文能力与函数地址是否存在，不列地址。GL_SUMMARY 计入可选扩展。BUNDLED 为包内文件，LOADED_IMAGE 为第 1、120 帧的应用或 Java 运行时镜像快照，不能据此推断所有接口实际执行或后续库缺失。
4. 避免输出令牌、完整参数与私人路径。诊断不自动下载或替换库，沿用原有完整性与启动判定。

### Q12K · Metal 上传对照

Q12J 记录 1427 次交换，保存退出，未记录应用切换。依赖报告的 131 项清单和 5059 个资源对象未见便携库或资源大小异常。客户端静态扫描中的三个桌面 Objective-C 类引用尚未解析，但本轮已进世界。退出后 JVM 输出的无当前上下文警告应与运行期间的性能分开分析。

核对固定二进制的符号、特性名与 ANGLE [BufferMtl.mm](https://github.com/google/angle/blob/6024e9c05548/src/libANGLE/renderer/metal/BufferMtl.mm)、[DisplayMtl.mm](https://github.com/google/angle/blob/6024e9c05548/src/libANGLE/renderer/metal/DisplayMtl.mm)、[renderer_utils.cpp](https://github.com/google/angle/blob/6024e9c05548/src/libANGLE/renderer/renderer_utils.cpp)。默认路径可能为部分更新创建新的 Metal 缓冲并保留未覆盖数据，或等待 GPU。alwaysUseStagedBufferUpdates 请求通过内部暂存区复制对齐写入，不在启动器维护第二套缓存。CPU 优先和 shadow copy 分支仍可能优先；未对齐写入由驱动自行处理。日志里的调用耗时包含驱动等待，不能单凭时长确定驱动内部执行了哪个分支。

检查 UPLOAD 的 policy 和 driver_feature。requested=1 仅代表配置成功，必须结合驱动状态和跑图实测。unknown/unreported 视为未验证。先匹配同一世界和路线，再比较 PACE、GPU_CALL 中上传毫秒/帧、KiB、慢帧分布及 UPLOAD 峰值。关注空洞、闪烁、内存压力和恢复后的状态，禁止用跳过写入制造帧率提升。

### Q12L · 统一性能基线

在同一设备上使用相同视距、模拟距离、画质、电源模式和散热条件。每版用测试世界，不跨版本降级读档。进入世界后等待 20 秒，再依次静止 30 秒、沿熟悉路线移动 45 秒、探索新区域 45 秒。记下各阶段大致时间，最后保存退出。不要将菜单、出生加载和正常游戏混算。

每版最近一轮写入文稿根目录 quartz-perf-版本号.log，重开同版会覆盖。WINDOW 约三秒一次，elapsed_ms 从渲染上下文初始化后计时，暂停前后不跨段计算帧间隔。FRAMES 为相邻成功交换的间隔，P50/P95/P99 向上取至 0.25 ms，1024 ms 桶含更长帧，worst_ms 单独保存。over_budget 以屏幕标称上限作参考，包含节拍抖动，不代表系统实际丢帧。

TOTAL_free、TOTAL_captured、TOTAL_moving 为滚动累计，各看最后一行。free 表示未锁定指针，captured 为锁定且没有 WASD，moving 为锁定且收到 WASD 按住。不能判定玩家坐标、实际位移、新旧区块、自动行走或菜单内容。CPU 单核为 100%，进程可超过 100%。footprint_MiB 为进程物理占用，thermal 0/1/2/3 为正常、略高、严重、危急，-1 表示不可用。Java 堆用 quartz-probe.log 的 HEAP 按帧号对齐，暂停用 JVM 日志核实。

GL_CPU_PER_FRAME 为八种实际入口的平均每帧调用墙钟和次数。draws 统计六类基础绘制入口，vertices_or_indices 按实例数加权，不等于可见三角形。poll_ms 仅计原生事件轮询段。previous_report_ms 仅为上次汇总及日志开销，未含逐调用计时，测极限性能时另做关闭探针的对照。不要把未覆盖时间直接归给某一层。

## Q12L 真机基线

六组常规测试均出现 Stopping!。取最后一条 TOTAL_moving，按锁定光标且按下方向键估计移动。帧间隔来自应用侧，无法直接换算成屏幕实际呈现次数。视距、模拟距离、路线和时长不同，仅供后续复测。

|设备类别|游戏|视距 / 模拟|秒|平均 FPS|P99 毫秒|超过 50 毫秒帧数|
|---|---|---|---:|---:|---:|---:|
|高刷手机|1.20.1|16 / 12|52.6|71.42|39.75|15|
|高刷手机|1.21.11|12 / 12|54.3|74.96|42.75|21|
|高刷手机|26.2|16 / 12|46.0|100.51|29.25|7|
|60 Hz 平板|1.20.1|12 / 12|48.6|54.95|36.25|3|
|60 Hz 平板|1.21.11|12 / 12|38.7|53.56|73.00|47|
|60 Hz 平板|26.2|16 / 5|38.4|56.02|48.25|16|

Q13 优先复测平板 1.21.11 的长帧，固定世界副本、路线、画质和预热条件。单次样本不足以归因。

**单独观察，暂不修复**。另一次手机 1.21.11 前台正常游玩时画面定住，声音失真约一秒后静音，应用仍在。未见 Stopping!，最后 WATCH 为 frames=4005、in_swap=0。日志末尾的 UBO 扩容不能证明原因。其他启动器有类似现象为测试者反馈。与 Q12I 的 26.2 后台恢复定屏分开登记，尚无共同根因证据。

## 测试专用逻辑限制清单

Q12L 首次登记，以下均开放。执行[每轮排查规则](../PUBLIC_BETA.md)。除下一版本必需的选择修正外，合并 main 后逐项通用化。

|编号|位置与当前限制|后续验收|
|---|---|---|
|L1|store.svelte.ts、ios_bridge.rs、lib.rs、QuartzTarget.h 分散限定三版，原生按 Java 17 / 21 / 25 反推目标。|Q12M 先验证 26.2 与 26.3 不串版。合并后统一元数据来源，未知版本明确提示。|
|L2|QuartzProbe.java 固定客户端校验与启动参数，glfw341.py、lwjgl.sh 和工作流按旧版与 3.4.1 分流。|按依赖选择兼容策略，保留校验，未知组合不得静默套旧配置。|
|L3|QuartzRender.c 动态生成版本报告，但仅接受数字与点，同版覆盖。QuartzIosBridge.m 带构建号，QuartzLog.c 共用轮转文件，QuartzGameInventory.m 与 QuartzProbe.java 共享依赖报告。|安全处理快照及自定义 ID，按会话关联并限量保留。连续启动两次可分别导出，不能串日志。|
|L4|QuartzPerf.h 用光标与 WASD 估计移动，QuartzGLTiming.h 只覆盖 GL。手柄或其他后端可能漏计。|记录输入源与图形后端，未采到标为不可用，验证手柄与 SDL 路径。|
|L5|ios_data.rs 仅两旧版共享，26.2 隔离。QuartzUploads.h 仅 26.2 开暂存，QuartzSettings.h 有历史配置判断。|分别核对数据安全、上传能力和设置迁移。兼容条件有证据才扩展，禁止自动混用不兼容存档。|

## Q12M · 26.3 首轮（待真机，覆盖前文旧计划）

参考 [Air 037a26e](https://github.com/Gsjsjzhznsz/Air-Minecraft-iOS-Launcher/blob/037a26e/Natives/sdl3_hook.m) 和 [Prisma2 151f522](https://github.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/blob/151f522/Natives/sdl3_hook.m) 的窗口、GL 及事件边界。两者 Makefile 均打包 333 和 341 两套主类路径，Amethyst f98c413 的 JavaApp/libs/lwjgl 为 3.3.3-snapshot。模块数与核心版本数分开计算。

- L1 已改为显式传递版本，四套 JNI 参数测试通过。仍有前端、Rust、C 与 Java 白名单，后续按计划统一。
- L2 试验性沿用 3.4.1 核心和 iOS JNI，仅 26.3 加官方 3.4.3 SDL 绑定，文件后缀 341 指宿主组合。SDL.java 替换库提供器，只委托当前绑定。SDLWindow.h 复用 Quartz 的 C 输入分发器、EGL 上下文和 GL 函数解析。SDL dummy 驱动管理逻辑窗口，真实出图由已有 EGL surface 完成。未接 Vulkan。构建仅提取 SDL 官方开发包的通用头文件。
- L3、L4 仍开放。WINDOW_AUDIT 统计方法签名，SDL 的 84 个重载签名对应 83 个唯一名称。桌面 Java 25 检查 26.3 的 271 个 LWJGL 类引用，26.2 的 231 个，均无缺失。Linux SDL 模拟帧测试通过 W 键和 glGetError 地址比对。未证明 iOS 呈现及游戏可用。
- L5 保留 26.2 上传策略。新增 L6，SDL 单窗口、单渲染线程和固定 EGL 路径仅供该组合验证。后续按窗口所有权与后端能力拆分，验收隐藏窗口切换、手柄、输入法、分辨率变化与生命周期。JS 本轮不变，工作流新增缓存前缀恢复，沿用逐文件哈希校验。

## Q12M 回传补录 · d3bd008

本次为规则修订及局部复查，未构建。沿用 L1–L6，三版本性能探针涉及 L3、L4，增加版本覆盖不等于解除采样限制。本次核查 Java 诊断、JNI 输入和回传日志，未重新全量检查其他模块。

|编号|证据与影响|合并 main 后验收|
|---|---|---|
|L7 开放|ios/q5/QuartzProbe.java 的 observeWorld 按固定停帧次数抓栈，仅输出特定线程名称。线程改名可能漏报。|改为可配置诊断，验证不同线程名和非本地世界，限制抓栈开销。|
|L8 开放|ios/q5/probe.c 的 drainWindow 仅跟踪 WASD 前 64 次事件，不能代表其他按键或整局输入。|删除专项跟踪或改为按需聚合。验证重映射、手柄、长局和关闭诊断后不采集。|

L2 补证：26.3 初始化出现 Callback$Descriptor 构造方法 NoSuchMethodError。窗口方法签名通过不能证明绑定与 LWJGL 核心内部兼容。下轮核对回调 ABI 并验证实际回调创建。

## Q12N · 回调和类加载器

Q12M 的 SDL_LogOutputFunctionI 使用三参数 Descriptor，3.4.1 核心仅有两参数构造器。Java 25 本地复现。对照 Prisma2 151f522 的 341 组合，使用 Maven Central 正式版 3.4.1 SDL 模块。84 个 SDL 方法签名、271 个类引用、真实回调创建及释放、Linux 模拟帧与键盘测试通过。未验证 iOS libffi。另修复 SDL.resolve 归属，JNI 声明随 NativeWindow 留在宿主，游戏加载器只调用它。JNA 和 Vulkan 告警保留观察。

构建前复核 bfcbc00 及本轮差异。扫描设备判断及版本限定，复查 L1–L8，涉及版本映射、依赖、输出、采样、上传、窗口、线程和输入。L2 的回调问题待真机，其余保留，未发现新增个人测试系统。CI 专用桌面测试库独立于 IPA。保留现有 JS 与缓存，不改 Android。未覆盖真机和全部第三方二进制内部逻辑。

## Q12O · RenderPearl 原生依赖

Q12N 真机通过 SDL_LINK、SDL_INIT、SDL_WINDOW 和 GL 3.3 上下文，初始化崩溃栈为 GlslCompiler → Shaderc → libshaderc.dylib 缺失。JNA 系统信息及 Vulkan 警告另记。OpenGL 后端仍需 GLSL → SPIR-V → GLSL 的两个编译阶段。

来源为 [Prisma2 v1.0.0](https://github.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/releases/tag/v1.0.0) 发布 IPA，见 [上游源码](https://github.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/tree/v1.0.0/Natives)、Prisma2-LICENSE.txt、shaders.sh 与 shaders.sha256。对照 Air 037a26e 和 Prisma2 的 dep_shader_shims，保留配套 C 包装层及实现，跳过重复别名。Quartz 无上游子进程入口，使用库自带进程内编译路径。未开启 tinygl4angle 的 ES 源码改写。实际 iOS 重签、并发编译及着色器输出待验证。

构建前复核 1f7e9dc 和本轮差异。设备规则扫描、版本路由与 L1–L8 复核，新增 L9（开放）：shaders-26.3.txt 从 26.3 客户端常量提取，限定 16 个 shaderc 和 23 个 spvc 名称，当前与 SDL 目标一起启用。合并 main 后按客户端依赖和渲染后端生成清单，验收新旧版本、缺库和不同后端。C 复用现有包装，Java 负责核查 LWJGL 实际句柄，JS 无变化。未逐行复查第三方库。桌面 Java 25 及 Linux 原生库通过 39 项查找，iOS 二进制静态导出齐全。

## Q12P · ANGLE 片元输出与缓冲纹理

Q12O 上 39 个接口与 SDL 首帧通过。最长帧 12531 ms，27 次动态片元输出索引编译失败，另有 6 条云层管线链接失败。Metal 日志显示 ANGLE_texelFetch 未定义，实际采样器名已被重写。对照 Prisma2 151f522 与 Air 037a26e 的 spvc_shim.c 中输出数组和缓冲纹理处理，保留 Quartz 的 1024 宽单层数组和既有 GLSL 方言。仅在提交着色器源码时处理，无逐帧扫描。未禁用 OIT 或云层。

桌面 Mesa 使用 GLSL 330、ES 300 示例验证链接、两路输出位置和旧云层上传回读。原生测试补入常量索引、注释、名称边界及超限用例。尚未验证 iOS Metal。真机关注 FRAGMENT_ARRAY、CLOUD shader、CLOUD upload、BUFFER_SHADER unmatched、GL_COMPILE_FAIL 和实际世界画面。

构建前复核 6a092c7 与本轮差异，检查版本分支、设备规则、日志、JS 及工作流。L1–L9 继续登记，JS 与依赖缓存保持，未新增依赖。L10 开放，QuartzShader.h 与 QuartzCloud.h 的兼容范围为单个动态 vec4 输出数组（最多八项）与单个有符号缓冲采样器，原上传路径仅支持 R8I。合并 main 后按能力及实际格式选择，验证多数组、不同纹理格式与原生支持路径。未审阅所有第三方二进制内部逻辑。

## Q12Q · 26.1 与通用上传策略

Q12P 的 26.3 水与云正常，已保存退出。移动样本 610 帧 / 62.292 秒，9.79 FPS，P95 282.50 ms。驱动报告 disabled，部分窗口上传调用墙钟超过 100 ms/帧。该证据不能确认 Minecraft 改动上传算法的起始版本。

[官方 26.1 元数据](https://piston-meta.mojang.com/v1/packages/4607379d733dc2fdf463c113091332f5549dde54/26.1.json) 对应 Java 25、索引 30、GLFW。已校验客户端 SHA-1，桌面检查 71 个 LWJGL 类与 57 个窗口签名。26.2、26.3 回归及五版 JNI 参数测试通过。真机待验证。

QuartzUploads.h 按数字主版本路由，独立于启动白名单。QuartzUploadLegacy.h 保留旧版驱动决策，QuartzUploadStaged.h 在 EGL 初始化前合并 ANGLE 特性列表，只改变 alwaysUseStagedBufferUpdates。底层复制与同步仍由 ANGLE 实现。核对 policy=staged-requested 和 ANGLE stage_status=enabled，分别记录上传耗时、帧时间、内存与热状态。后续版本仍需校验自身启动依赖。

构建前复核 dc6893e 与本轮改动。设备扫描、版本限制、采样与输出、JS 和 CI 缓存复查，L1–L10 保留登记。L5 的上传精确匹配已移除，待合并后复核。L1/L2 仍有受支持客户端清单。未新增个人测试入口、第三方库或 JS 改动。原有并行原生测试覆盖新版路由及环境变量合并，未逐行审计外部二进制。

## Q12R · 26.x 原版入口与 26.4 对照

Q12Q 两组正常停止，ANGLE stage_status=enabled。移动样本为 26.2 的 53.23 FPS（12.229 秒）和 26.3 的 55.53 FPS（25.119 秒），场景不同，不能视为严格对照。26.1 初始化 NPE 位于 SOFTSystemEvents.alcEventIsSupportedSOFT → CallbackDeviceTracker，转 Q13 调查 OpenAL 能力查询。本轮未修复，不要求复测。

**来源更正**。原 Air-Minecraft-iOS-Launcher 链接现指向 Prisma 一代，早期 037a26e 的观察不能作为 Air 最新修复依据。实际 Air 上游为 [herbrine8403/Amethyst-iOS-MyRemastered](https://github.com/herbrine8403/Amethyst-iOS-MyRemastered)。[b09c989](https://github.com/herbrine8403/Amethyst-iOS-MyRemastered/commit/b09c9890ba) 补 55 个 SPIRV-Tools 入口，[4694629](https://github.com/herbrine8403/Amethyst-iOS-MyRemastered/commit/46946297bb) 处理 spvContextCreate 把整数误作输出指针导致的崩溃。其兼容层多个校验入口直接返回成功，不能据此认定完成完整校验。这与 SPIRV-Cross 转译层不同。未独立确认 26.4.1 发布说明。

Quartz 的 libshaderc_impl.dylib 静态导出覆盖当前 SPV$Functions 55 个名称，不能证明重导出、调用约定或真机运行正确。保持 Q12Q 原生依赖、校验行为与参数，不移植垫片。若崩溃，区分 requiredFunctionMissing、spvContextCreate、PipelineValidator、spvc_compiler_compile 与非图形故障，按首个异常和原生栈归因。

基于 [Mojang manifest](https://piston-meta.mojang.com/mc/game/version_manifest_v2.json) 核对 26.4 和 26.4.1 官方客户端，Java 25、资源索引 36。两者各 303 个 LWJGL 类、90 个 SDL 方法签名通过桌面检查，七版 JNI 参数回归通过。26.x 数字正式版仍检查原版入口、版本 ID、Java、资源和客户端摘要。后续若 Java 或窗口依赖变化需重新评估。未覆盖快照、预发布、模组及其他年份。

构建前复核 3376172 及本轮变化，复查设备规则、入口、资源、Java、探针与 L1–L10。L1 移除逐版入口限制，L2 仍有旧版本校验与兼容组，L9 仅覆盖原 39 项。未新增个人专用判断，JS 与缓存策略沿用，未完整审计第三方二进制。真机待测。

## Q12S · JNA 启动依赖

Q12R 的 26.4 在 NativeLibrariesBootstrap.loadJNA → Native.getLastError 抛出 UnsatisfiedLinkError。先前 39 个着色器符号和 SDL 预检通过，尚未验证实际 SPIR-V 校验。不修改 SPVC。

参考 [Air b977e62](https://github.com/herbrine8403/Amethyst-iOS-MyRemastered/commit/b977e62b5cbecbe324296bc7db842fa30be8d1a3) 的 iOS arm64 libjnidispatch 与构建脚本。使用 [JNA 5.13.0](https://github.com/java-native-access/jna/tree/5.13.0) 和 jna-platform 5.13.0，保留包内许可，移除桌面二进制。哈希见 ios/q6b/lwjgl.sh。原 5.19.1-mojang 要求 native 7.0.4，不能直接配 native 6.1.6。QuartzFiles.h 按 Maven 路径选择整套兼容包。仅在选中时搜索 Frameworks/jna613，保持其他依赖组合的原始行为。

桌面 Java 25 以独立 Linux 分发库及精简 JAR 调用官方 26.4 和 26.4.1 的 loadJNA 成功。已检查 iOS 库平台、arm64 与导出，实际签名、装载、后续调用待真机。JNA_READY 应显示 jna-5.13.0.jar 与 pointer_bytes=8。

复核 9eda4b8 与本轮改动，设备规则、启动依赖、探针、JS 和 CI 缓存复查。L1–L10 延续，L2 增记 JNA 版本组合限制，后续用兼容包清单验证其他 ABI 和新模块组合。未新增个人机型判断。未逐行审计第三方实现。
## Quartz iOS · Q12T

- 26.4 已通过 JNA。地形顶点程序的四次缓冲纹理读取在 Metal 编译时缺少 ANGLE_texelFetch 定义，导致必需的管线链接失败。
- 在游戏设备类上处理同步与异步源码编译，仅对匹配的 ANGLE 环境补充 texture_buffer 读取重载。沿用原始索引和 GPU 缓冲区，不复制区块数据。增加 C 回归检查和 METAL_FETCH 日志。
- 先测原版 26.4 与 Java 25，检查进入世界、移动加载新区块、地形贴图、光照、云水及保存。通过后再测 26.4.1。导出 quartz-probe.log、quartz-q12t-jvm.log、quartz-latest.log、quartz-dependencies.log、quartz-perf-版本号.log 和崩溃报告。

诊断顺序为 JNA_READY、METAL_FETCH device、METAL_FETCH inserted、地形程序链接结果。设备类替换持续到进程退出，同类其他设备亦经过源码筛选。后续 ANGLE 提供对应重载时应移除兼容层。JNA 需要 iOS 原生库，暂随包提供。未增加设备或游戏版本白名单。
## Quartz iOS · Q12U

- 修复区块批处理使用零容量暂存区的问题。C 层将缓冲纹理容量与可用数组纹理存储对应，分开处理云层和地形格式。复用 GPU 镜像，追踪写入范围并在删除缓冲时释放。
- 检查 TEXEL_LIMIT、TEXEL_SHADER、TEXEL_UPLOAD 和 TEXEL_INVALID。Mesa 回归覆盖着色器、跨行读取、缓存及局部更新。
- 沿用 26.4、Java 25 和原存档。检查地形和光照，跑图后保存重进，通过后再测 26.4.1。导出 quartz-probe.log、quartz-q12u-jvm.log、quartz-latest.log、quartz-dependencies.log、quartz-perf-版本号.log 与崩溃报告。

26.4 GlHeuristics 从 GL_MAX_TEXTURE_BUFFER_SIZE 读取元素数，SectionRenderDispatcher 将元素数乘 RGBA32_UINT 的 16 字节，再以 64 MiB 封顶，同时用于 staging 和 vertex heap。Q12T 实测 31520 字节分配失败，容量为零。Q12U 每个地形镜像最多 16 MiB，非全局显存上限。

### Q13A 限制复核

原有版本探针沿用。新增 QuartzZink.h 的红色像素自检、首三帧和每 300 帧的耗时输出。当前仅 Zink 启用，不限机型与具体版本。合并后将诊断策略归入通用探针配置，检查关闭详细日志时仍能发现错误驱动与无效画面。测试入口不改变 ANGLE 默认值。

### Q13B 限制复核

Q12Q 的两个上传头文件已合并至 QuartzUploads.h，保留 ANGLE 分版本策略。TEXTURE_WINDOW 在共用 GL 计时器聚合，不按机型、游戏版本或个人测试名单启用。既有诊断清理仍按 Beta 清单执行。

### Q13C 限制复核

QuartzAtlas.h 只接管 Zink 路径由空数据分配的常规二维 RGBA8 纹理，最大 2048 边长、128 个层级记录、12 MiB 镜像。其他格式及 PBO 上传直接提交。面向原版绑定式更新，未覆盖模组全部 GPU 写入和间接绘制入口。合并前验证不同资源包与渲染路径，合并后复核内存预算及诊断选项。无新增设备或 MC 版本白名单。

### Q13D 限制复核

镜像改为按更新热度准入，32 次和 2 帧回收阈值是实验性参数，非设备或版本判断。后续按实际命中率、读回代价与显存占用复查。保持诊断清理登记。

### Q13E 限制复核

无新增按测试者、机型或固定版本筛选的路径。ZINK_PBO 首次和每 120 帧的分段采样仅用于当前对照实验，合入 main 后移除实验性采样与对应测试判断。保留通用故障报告以及必要的能力检查。

### Q13F 限制复核

QuartzMemory.h 中 Zink 堆预算上限、预留额和 Java 并行度为实验参数。无机型判断。合并 main 后移除实验性固定参数和专用采样，按各后端实际资源预算和通用内存监控回归。保留更低的手动设置。

### Q13G 限制复核

延续 Q13F 预算试验。以系统报告的可用额度为输入，未针对机型或单一系统版本分支。合并 main 后移除实验预算参数与本轮专用采样，保留通用压力响应并检查回归。

### Q13H 限制复核

未增加设备或单一存档判断。沿用测试版日志标签、分版本性能文件和 Zink 实验预算。合并 main 后清理测试标记与临时探针，复核预算。GLFW 的独立加载器约束属于窗口能力限制，未来提供原生 Vulkan 窗口时随能力检测一起调整。

### Q13I 限制复核

延续 Q13H 登记项。GAME_GRAPHICS 对所有实例记录加载器配置，不增加机型或版本白名单。合并 main 后随诊断日志统一去除测试编号。

### Q13J 限制复核

GL 提交线程关闭是阶段性对照，覆盖所有 Zink 实例，未按机型或测试版本分流。根据复测决定默认值。合并 main 后清理实验请求标记、构建编号，按诊断模式收敛高频统计。

### Q13K 限制复核

没有机型特判。Zink + LWJGL 3.4.1 的扩展过滤是实验开关，需根据闪线与性能对照决定是否保留。合并 main 后清理实验配置、构建编号和临时的高频对象统计。

### Q13L 限制复核

无设备判断。登记原版单类指纹、Java 17 内部 ASM 导出与 libinstrument 依赖、计时扩展过滤及临时映射策略。主线合并后清理试验性分支和高频日志，保留确有收益的兼容策略前须验证 JRE 能力、其他版本及模组。未知类不可套用当前布局。

### Q13M 限制复核

基于 5d7526a 复核旧版类指纹、计时过滤、映射策略、分版本日志和设备判断扫描。新增旧版命令池对照、新版间接绘制过滤、缓冲账本上限与几何突降阈值。均在 iOS Zink 范围内，无机型白名单。合并 main 后移除无收益实验、测试编号及常开诊断，保留跨后端帧号修复。尚未验证所有外置运行时、第三方模组与其他驱动。

Q13M 构建复核 16d3265。首次任务未分配到托管执行器，未进入任何步骤。复用相同源码与探针，仅更新触发标记，无新增设备或测试限制。

### Q13N 限制复核

复核 f64d00d。新增 Zink 呈现观测，不按机型、存档或测试版本选择，阈值只用于统计。沿用上轮实验标记，详见 ../PATCH_AUDIT.md。合并 main 后将逐帧回调归入可关闭的诊断，复核设备负载和日志丢失。Linux 仅验证统计逻辑，未覆盖 iOS 回调和真机开销。
