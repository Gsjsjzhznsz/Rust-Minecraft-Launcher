# Quartz iOS 开发交接｜Q13G

## 1. 从这里继续

只改 [Quartz 的新架构分支](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/tree/新架构) 内的 iOS 后端，沿用原启动按钮。先检查远端 HEAD、[新架构 Actions](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/actions/workflows/new-architecture.yml) 和最新真机反馈。禁止对 main 强推，暂不合并，不改 Android。

|阶段|证据与任务|
|---|---|
|Q11 已收口|Q11D 日志确认外置 Java 17，测试者确认 Q11F 在 iOS 27 可用。保留运行时加载机制。|
|Q12A 真机|1.21.11 + 外置 Java 21 已出图。ANGLE Metal 缺失 ANGLE_texelFetch 导致 clouds、flat_clouds 链接失败，资源加载终止。|
|Q12B 真机|1.21.11 外置 Java 21 已进世界，云层数据上传并保存各维度。菜单背景文字可见，控件可点但图像缺失。|
|Q12C 真机|按钮恢复，文字丢失。仅改 24 字节布局并临时改写游戏 VAO 的方案已删除。|
|Q12D 真机|1.21.11 控件和文字均显示，日志确认两种属性布局及存档保存。保留 QuartzIndexed.h。|
|Q12E 真机|手势通过，SDL3 3.4.0 的 uikit=1、event_roundtrip=1 两次，旧版存档保存成功。|
|Q12F 真机|26.2 首帧 GL32C.glDeleteSync 链接失败。|
|Q12G 真机已进世界|C 注册实际 GL 删除接口，桌面 Java 25 已到标题页。旧版共享数据，分版本选实例及内存，编辑器补数值。详见 ios/BUILD_NOTES.md。|
|Q12H 已验证|高刷可用，跑图提升不明显。|
|Q12I 真机|26.2 后台恢复后跑图定屏，1.21.11 对照可用。|
|Q12J 真机|26.2 已保存退出，确认上传占主要帧时。未验证后台恢复。|
|Q12K 真机|26.2 暂存上传状态 enabled，高刷设备连续三秒窗口超过 100 FPS。后台定屏仍需复测。|
|Q12L 真机|两台设备各三版常规跑图均正常停止。另有一次 1.21.11 前台定屏，仅记录。见[样本与限制清单](ios/q12/README.md)。|
|Q12M 真机|26.3 初始化时 SDL 回调 ABI 不兼容，另有 JNI 符号解析失败。|
|Q12N 真机|SDL 窗口和 OpenGL 上下文已建立。RenderPearl 初始化缺少原生 Shaderc。|
|Q12O 真机|SDL 首帧与着色器库通过，资源重载因透明管线编译和云层链接失败退出。|
|Q12P 真机|26.3 水和云正常，移动 9.79 FPS，ANGLE 暂存未启用。|
|Q12Q 真机|26.2 与 26.3 正常退出。26.1 初始化 OpenAL 异常登记 Q13，暂不修。|
|Q12R 真机|26.4 在加载 JNA 时缺少原生分发库。|
|Q12S|26.4 真机已通过 JNA，地形着色器缺少 ANGLE_texelFetch。|
|Q12T|26.4 已通过着色器，进入世界前暂存区大小为零。|
|Q12U 真机|26.3、26.4 和 26.4.1 回传均正常退出。Beta 统一游戏目录。|
|Q13A 真机|1.20.1 进入世界，纹理更新耗时高。|
|Q13B 真机|1.20.1 跑图 8.78 FPS，大量小纹理更新。|
|Q13C 真机|跑图 3.12 FPS，纹理缓存过早用满，退出卡住。|
|Q13D 真机|纹理合并生效，重点转向等待画面完成。|
|Q13E 真机|双缓冲可用，长时间跑图内存压力大，出现中途退出。|
|Q13F 真机|内存降低，仍有内存警告与一次定屏，因果未定。|
|Q13G 待真机|只检查内存压力与稳定性，暂不提高性能目标。|
|Beta 开始时|按 [公测计划](ios/PUBLIC_BETA.md) 实施 SDL3、GLFW 外置下载及按实例选择。|

### 家法与代码规范

每轮构建及重试都执行下列检查，结论写进对应版本记录。

1. 审查 JS 的运行开销、可避免的重复工作、打包与回归。没有收益证据时保留已验证的运行逻辑。
2. 查上一轮 Actions 各步骤真实耗时和缓存命中，优先减少关键路径上的等待，保留校验并在下一轮核实收益。
3. 补齐能区分故障阶段的日志和探针，记录开销、失败和回退，避免逐帧刷屏。
4. 通用运行逻辑尽量写 C，桥只承担必要的系统调用和数据传递。迁移后删掉旧实现。
5. 从根因追查共用路径和相邻版本，补回归测试。复查全部个人定制测试系统，登记并在合入 main 后全部移除。
6. 借鉴 Amethyst、Air、Prisma2 前先审查源码、依赖、ABI、架构、导出、线程、状态和适用范围。动态库核对来源、哈希、授权及签名。只引入与 Quartz 实际接口相符的部分。

- 每次构建前执行[个人测试定制系统全量排查](ios/PUBLIC_BETA.md)，包括重跑。逐项更新[限制清单](ios/q12/README.md)，覆盖三版本探针等所有个人测试特例。即便正常运行也要记录，合并 main 后全部移除个人测试系统和专用判断并回归。


- 每轮先复核探针。给出证据、可证伪的假设、对照条件和成功指标。缺失观测时先补探针，检查采样盲区、计时开销和隐私。覆盖相邻版本及共用路径，区分进程、渲染、呈现和屏幕刷新，不能把 GL 调用墙钟时间等同于 GPU 耗时。
- 每轮检查 JS、工作流、缓存、日志和依赖。保持原版基准，避免同时改多个无关变量。验证后清理重复或高开销的临时诊断，保留可复用探针。

- 每轮复审 C 迁移、桥接次数、内存分配、启动耗时和 CI 缓存。集中处理关联问题。迁完删除旧实现与重复判断，保留必要的头文件。禁止按个人机型硬编码。优先能力检测，确有系统差异再区分 iOS 26+ 与 18 及以下。
- C 管参数、事件和状态，Objective-C 管 UIKit 与系统对象，Rust 保留共享业务和薄 FFI，Java 对接 JVM 与 LWJGL。改签名同步头文件、调用端和测试。不得吞错或用空符号冒充支持。新增依赖核实来源、哈希、架构、导出及实际装包。
- 记录阶段、版本、线程、耗时和首个错误，禁止记录令牌、账户凭据。区分本地模拟、CI、真机和用户口述。

### Markdown 及交付格式

Actions 摘要只列新架构最近五次实际运行（含当次），每次一条简述、状态和链接。每轮在 ios/BUILD_NOTES.md 顶部按以下结构新增，历史记录保留。长期验收更新 ios/PUBLIC_BETA.md，实测构建耗时写入 ios/BUILD_TIMING.md。公开说明用通用兼容性描述，不包含私人对话和设备昵称。

```md
## Quartz iOS · Q12M

- 现象与已确认原因
- 改动范围与保留行为
- 限制及未验证项

验证步骤、成功标准、需导出的日志。
```

构建规则见第 7 节。回报包含提交、Run 链接、路线位置、已证实与待验证项、产物、安装条件、操作、预期、异常取证和下轮判断。确认入队即回报。

## 2. 项目定位及来源

用户要在现有跨平台 Quartz 中换掉 iOS 游戏启动与运行部分。沿用原 WebView、下载页、实例、登录、设置、日志和首页启动按钮。优先目标依次为启动、进世界、操作、保存、重进、稳定运行。没有另做一款独立启动器的计划。

| 来源 | 如何使用 |
|---|---|
| [原始基线 2fc6d01](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/commit/2fc6d0137c05dbc70bce6832bf661862c07ccd8a) | 用户指定的早期未改动版本，已核实是当前分支祖先。历史 iOS 空壳和早期大量修补不作为需要整体保留的实现。回顾早期移植时用户只要求看 TYXH2024 的提交，排除其他作者及 WebView 改 UIKit 的支线。 |
| [Amethyst-iOS](https://github.com/AngelAuraMC/Amethyst-iOS) · [f98c413](https://github.com/AngelAuraMC/Amethyst-iOS/tree/f98c4133c72d39e06ceac42b57cc4477c52105fc) | 主要上游。优先参考已验证的 JVM、LWJGL、窗口、图形、输入和键位实现。核实 API、二进制依赖、初始化顺序、许可证及源码版本。 |
| [Amethyst c1f3aea](https://github.com/AngelAuraMC/Amethyst-iOS/tree/c1f3aeade717cee43309cb58d176246cad69fa32) | 此次 iPad 实测使用的 staging 版本，与早期固定上游不同。 |
| [Prisma2](https://github.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2) | 特定功能的补充参考。用户提供的演进关系为 Pojav → Amethyst → Air → Prisma → Prisma2。不要把整个分支或旧补丁堆直接搬过来。 |
| [项目 runtime-assets](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/tag/runtime-assets) | Quartz 下载 Java 的项目发布源。沿用已构建的 iOS arm64 运行时，不自行重写或编译 HotSpot。注意 JRE 运行时与带 javac 的完整 JDK 有区别。 |

早期讨论过 Rust 优先移植、完全改写和独立探针。最终采用在 Quartz 内逐段验证的路线。没有证据表明网图里的语言性能差异能解释此前的黑屏。重点检查类加载器、JNI、符号导出、线程、上下文、窗口、输入和生命周期。旧模型的建议只作线索，优先级低于当前源码和同次真机证据。

早期 P0 计划包含原版 Amethyst、只读探针和 Quartz 对照。另一个历史分支曾报告 [P0 Run 49140246059](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/actions/runs/49140246059)，不作为当前分支或真机通过的证据。此后决定直接在 Quartz 里推进。不要为了补齐旧计划的文书或流程阻断现有进展。

## 3. 代码边界

| 层 | 当前职责与约定 |
|---|---|
| WebView / Svelte | 启动、下载、状态及设置。只在 iOS 需要时修改，不重做整套前端。 |
| Rust / Tauri | 共享应用宿主、账户与实例、网络下载、解压和命令分发。构建 Rust 宿主是正常现象，不能据此判断 Sunrise 被构建。避免为 iOS 重写一套共享业务。 |
| C | 优先承载可移植的 iOS 运行逻辑，包括参数、状态、输入、内存、日志、文件扫描和图形桥。每轮审视能从 Objective-C 和 Rust 下移的部分，迁移后删除无用旧实现，避免双轨。 |
| Objective-C | UIKit、系统对象、窗口、手势和必要的系统 API 适配。保留有实际职责的 .m/.h。文件后缀不能证明存在重复实现。 |
| Java / JNI | Pojav 类加载、Java 入口、LWJGL/GLFW 回调及需要 Java 语义的逻辑。Java 尚未启动时不能依靠 Java 模组加载器启动 JVM。 |
| 第三方库 | 优先使用可追溯的现成版本。轻量自有桥可以自行编译。保留来源、哈希和许可。仓库已有 ios/Amethyst-COPYING。 |

只允许根据系统版本、能力、权限和真实运行状态判断。禁止针对某台设备型号、芯片或精确小版本写例外。测试分类沿用 iOS/iPadOS 18 及以下、26 及以上。JVM 按每进程一次启动设计，退出游戏后不承诺同进程重建 JVM。先保证保存和再次冷启动。登录与授权沿用项目现有机制，区分离线和 Microsoft 账户，不把历史 Demo 实验当作现行启动流程。

## 4. 开发历程和真机结果

| 阶段 | 做过什么 | 结论或限制 |
|---|---|---|
| Q1–Q4 | 移植构建开关，拆出新架构工作流。验证离屏读回、ANGLE、可见窗口、着色器、VBO、交换和回收。 | 看到紫色和青色三角形。只证明早期图形链。 |
| Q5 / Q5b | 早期外部 Java 17 首次遭遇签名拒绝。暂时获准只随包携带 JRE 17 以继续隔离问题。 | 确定外部库与随安装包签名是不同条件。 |
| Q6–Q6M | JLI、JNI、PojavClassLoader、LWJGL、Java 驱动帧循环、输入批处理、退出、JIT 检测与脚本。移除针对特定设备的分支。 | 低版本先打通。高版本运行对应脚本后能正常绘制。系统显示有 JIT 不一定意味着当前进程已具备所需启动条件。 |
| Q7A–H | 修正画面比例，接入 Quartz 下载与原版资产，处理下载末段停滞，核查 GLFW 调用，迁移 C 输入、堆策略和 JLI 参数，补充 OpenAL、STB、TinyFD 等。 | 逐步从三角形过渡到实际客户端。早期游戏下载停在 90%–99% 与后来的 Java 下载忙状态要分开查。 |
| Q8A–E | 真正启动 1.20.1。解决窗口路由、桌面 GL 缓冲映射和纹理查询、着色器编译及版本适配。 | 从黑屏闪退推进到 Mojang 加载界面、首次无障碍页面、主菜单。早期 Demo 世界曾停在 100%，用户手动结束，不能仅凭 15 秒等待断言死锁。 |
| Q9A–D | 修复线程间 GLFW 时钟，切换至正常游戏启动路径，接入 Quartz 首页和账户，移除测试启动弹窗，导出实时游戏日志。 | 双设备有进入存档、跑跳、保存退出反馈。保存后用户手动结束应用，应和崩溃区分。 |
| Q10A–C | 参考 Amethyst 的完整触控系统和旧版 2.2 布局，修复摇杆、相机与鼠标冲突、切换和编辑问题。 | 保留一套默认预设，显示与文件名使用 default，保存到 controlmap/default.json。 |
| Q10D–E | 游戏内三指轻点编辑、设置入口、长按菜单、箭头光标、游戏横屏、区分按下和拖动。 | 普通截屏隐去触控键，保留正在显示的鼠标，编辑状态截屏保留按键。Q10E 反馈来自高版本设备。横屏只约束游戏。 |
| Q10F | Keyboard 映射再次触发收起键盘，保存时输入名称、成功后关闭编辑器。JIT 脚本更新并增加停帧诊断。 | 高版本设备反馈加载明显变快，接近 iPad。日志一次出生区准备为 8387 ms，不能当作完整加载耗时或因果证明。偶发长时间停帧未完全排除。 |
| Q11A | 开始选择外部 Java，仍有内置 17，一次性选择。删除拼音预编辑实验。 | 附件无法下载，未获得该版外部启动验收。 |
| Q11B | 恢复 Quartz Java 下载列表，取消 IPA 内置 Java，持久化选择，直接从 java_runtimes 启动。 | 两机均在加载阶段返回 -4。 |
| Q11C | 区分实例配置和文件状态，回前台刷新，下载防重、进度与错误提示，增加 JAVA_DOWNLOAD。 | CI 成功，用户没有测试。没有改变系统拒签这一事实。 |
| Q11D | 外部 Java 启动前安装 Amethyst dyld 库签名绕过；JIT 门禁后改写 dyld_fcntl/dyld_mmap；失败返回 -102 并记录 Q11D 日志。 | CI 成功（`50269489936`），等待 M3 真机。只启用 iOS 18 direct 路径。 |
| Q11E | iOS 26+ TXM 启用 mirrored dyld path；JIT26 脚本加入 command 3/4 并保持连接；iOS 18 direct 保留。 | A20 上误走 direct，`vm_protect` kr=2，启动停在 2%。 |
| Q11F | iOS 26+ TXM 一律走 mirrored；修正 RX 探测；保留 Q11E 持久脚本和 iOS 18 direct。 | CI 成功（`50282252032`），等待 A20 复测。 |

**输入细节**　不要恢复浮层拼音或临时改写 Minecraft EditBox 的实现。用户试过背包搜索后决定只提交选中的字符。不要为圆角遮住聊天框单独改布局。不要新增常驻“完成”按钮。保存与退出遵循长按菜单。控制方案以后优先回归，避免再把大量构建花在已接受的细节上。

## 5. 历史对照证据（Q11B，已由 Q11D 至 Q11F 推进）

原始附件是私有测试资料，未附到公共仓库。以下为去除账户、令牌、容器标识和个人路径后的可复查摘要。

### Quartz Q11B

两份设备压缩包里有 quartz-probe.log 和 quartz-q11b-jvm.log。两台设备共同出现的顺序如下。

```text
SESSION Q11B ... bundled_jres=0
RUNTIME launch=external java=17
Q11B PLAY ... status=0
JLI LOAD_BEGIN
JLI LOAD_FAIL signature_invalid
RUNTIME vm_probe=begin
RUNTIME vm_probe=signature
Q11B JLI returned=-4
```

- 实际入口为 Documents/java_runtimes/jre17/lib/libjli.dylib。独立检查 lib/server/libjvm.dylib 也收到签名拒绝。PLAY status=0 仅指异步任务已提交。没有进入 Java 主函数，未产生新的 Minecraft 日志是合理现象。
- 两机 JIT 检查均已通过，分别运行 default 与 mirror 模式。该失败发生在创建 JVM 前，不应先改堆大小、渲染器、LWJGL 或游戏文件。
- 对照用 [iOS Java 17 发布包](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/download/runtime-assets/jre17-ios-arm64-presigned.tar.xz) 的 SHA-256 为 `1e8e1442a54c28dfa8bce5bdd624c45aa2807704641de86bb0e9823ac5fb52f4`。核对过其原生库构建标识与 iPad 拒签记录。文件完整、存在签名结构、安装环境认可签名是三个不同判断。
- 用户另行删除 Java 后，界面仍显示 1.20.1 使用 Java 17，点击启动提示运行时任务已存在。**那次没有发日志**。实例配置中的 Java 主版本不等于已安装版本。Q11C 处理了可见的状态竞态，不能据此断言已定位当次下载问题。

### Amethyst 真机对照

设备为 iPad Air M3，iPadOS 18.3.2。用户把同一份 Quartz jre17 复制到 Amethyst，实际使用 staging 提交 c1f3aea。日志名为 M3-latestlog.txt 和 M3-latest.log。

| 证据 | 支持的结论 |
|---|---|
| latestlog.txt 第 1–9 行 | 实际版本、系统以及启动环境。 |
| 第 67–72 行 | 两个宿主的原生库验证环境存在重要差异。不能假设正常下载后在任意安装环境中都可加载。 |
| 第 76 行 | JAVA_HOME 指向 Documents/java_runtimes/jre17。 |
| 第 80–87 行 | 找到 JLI，调用 JLI_Launch，Java 代理运行，输出 Launching Minecraft 1.20.1。 |
| 第 114、174–175 行及 latest.log 末尾 | LWJGL 已启动，音频和纹理图集已初始化。此次日志没有完整进世界和保存证据。 |

测试者的复制操作和日志共同支持外部目录方案。Amethyst 日志未直接记录两份已加载库的文件哈希，且它可能补充 AWT 组件。不能表述为逐字节完全一致的严格实验，也不可将 iPad 结论直接推广到高版本系统。原生模组依赖和 JVM 引导处在不同阶段，不能因为一种模组可用就断言所有外部动态库都能加载。

**下一步验证方向**　比较合法安装渠道、应用签名和运行时的签名兼容性，优先获取设备可接受的同一构建运行时做对照。保持系统签名验证。记录运行时来源、版本、摘要、JLI 和 JVM 各自结果。根因未变化时，不要只改错误文案再要求用户重复安装。若需要改变“不内置 Java”这一前提，先与用户明确讨论。

## 6. 当前代码入口速查

所有路径相对仓库根。历史 q 编号目录中仍有运行时必需代码，清理前按编译和调用关系判断。

| 文件或目录 | 用途 |
|---|---|
| [.github/workflows/new-architecture.yml](.github/workflows/new-architecture.yml) | 唯一目标工作流，构建、缓存、导出审计、打包和产物。 |
| [ios/BUILD_NOTES.md](ios/BUILD_NOTES.md) · [ios/BUILD_TIMING.md](ios/BUILD_TIMING.md) · [ios/PUBLIC_BETA.md](ios/PUBLIC_BETA.md) | 本轮摘要、耗时分析、历史路线。旧文档里内置 Java 和临时选择等要求已被 Q11B 替代。 |
| [QuartzIosBridge](apps/shell-tauri/src-tauri/gen/apple/Sources/QuartzIosBridge) | iOS 桥根目录。QuartzIosBridge.m 负责系统探测、Java 选择、游戏启动、UIKit 与生命周期。关键入口为 quartz_ios_probe_environment、quartzSelectedJava、quartzStartSelected、quartz_launch_with_jli。 |
| QuartzRuntimeInventory.c/.h | 扫描 java_runtimes，检查 release、modules、JLI、JVM、iOS arm64 文件结构。菜单扫描最多 64 个非隐藏直接子目录。启动时只检查所选目录。状态 0 为结构通过，1 文件不全，2 版本问题，3 平台或架构问题，4 缺签名结构。 |
| QuartzJVM.c、QuartzLaunchGate.h、QuartzMemory.h、QuartzLog.c | JVM 参数、启动条件、内存策略和日志。 |
| QuartzRender.c、QuartzGLCompat.h、QuartzWindow.h、QuartzAngle.m、QuartzInput.c、Amethyst/ | 画面、OpenGL 兼容、窗口、输入队列和触控系统。 |
| [ios/q5](ios/q5) · [ios/q6j](ios/q6j) · [ios/q6b](ios/q6b) | QuartzProbe.java、probe.c、GLFW.java、NativeWindow.java、GLCheck.java 和原生依赖。不得仅按 Probe、Check 名称判断可删除。 |
| [ios/q6k/prepare.py](ios/q6k/prepare.py) · [ios/tests](ios/tests) | 脚本构建和离线测试。稳定脚本沿用 Quartz-JRE17-Q10F-r2.js，作为 ZIP 提供，方便 Safari 下载。 |
| [crates/quartz-core/src/runtime.rs](crates/quartz-core/src/runtime.rs) | 共享下载源、Java 专用目录、SHA-256、解压、签名结构校验和替换。勿把渲染器目录一起迁移。 |
| [lib.rs](apps/shell-tauri/src-tauri/src/lib.rs) · [ios_bridge.rs](apps/shell-tauri/src-tauri/src/ios_bridge.rs) | get_runtime_status、download_runtime、launch_preflight、launch_game 和 iOS 调用及返回值。 |
| [前端 store](apps/shell-tauri/ui/src/lib/store.svelte.ts) · [页面目录](apps/shell-tauri/ui/src/lib/pages) | HomePage、SettingsPage、VersionsPage、LogsPage。检查自动下载、进度、回到前台以及选中实例状态。 |

### Java 文件约定

```text
Documents/
├── java_runtimes/
│   └── jre17/
│       ├── release
│       └── lib/
│           ├── modules
│           ├── libjli.dylib
│           └── server/libjvm.dylib
├── quartz-game/.minecraft/
├── controlmap/default.json
├── quartz-probe.log
├── quartz-q11c-jvm.log
└── quartz-latest.log
```

选择器也识别 lib/jli/libjli.dylib。上图以 17 为例，21 同级放在 jre21。所选目录主版本不匹配则按游戏要求自动查找。

## 7. 如何构建、检查、回报

1. 确认工作树与分支，检查远端有无后续提交。只在新架构上工作。保留可回溯的源码提交，不强推、不重写历史。不要擅自删分支、合并 main 或操作其他人的提交。
2. 每次尝试递进新号，包括失败重建。Q12L 后接 Q12M，不复用、不加 -02 或 -03。
3. 提交和 Actions 标题格式为 `⚠️[PrivateTest]⚠️Q12L：Short English summary`。仓库公开可见，不写私人指令、私人机型定向修复或聊天内容。构建说明沿用 ios/BUILD_NOTES.md 的简洁格式，详细依据和验收记入长期文档。
4. 同步工作流标题、IPA 文件名、日志版本、Java 测试断言和构建标记。脚本未改就保留旧脚本文件名。新架构工作流监听该分支的 ios/q2/build.txt 变动，也支持手动触发。一次提交只触发一次，不要在推送命中后再手动重复派发。单独更新文档不改标记。
5. 交付一个 IPA 和一个供 Safari 下载的 JS ZIP。不打 TIPA，不构建 Sunrise 或 RustMC 引擎，不随包携带 Java。Actions 中的构建机 JDK 用于编译 Java 辅助组件和测试。区分下载产物与工作流内部缓存。
6. 每轮检查 C 迁移、重复桥、内存与启动时序、日志、工作流耗时。看 Host input digest、主机静态库缓存、Cargo、前端缓存、Xcode、下载和排队耗时。历史反馈有 4 分 32 秒与 36 分钟的差别，不能根据修改行数判断快慢。不要把 Homebrew、Node 或工具安装目录直接塞进仓库。
7. 检查可用的本地测试。开发环境曾做过桌面 Java 21、Mesa、原版 1.20.1 至 120 帧的模拟，不能代替 iOS 签名、真实 JIT、触控和设备验收。临时模拟脚本不属于仓库的稳定依赖。
8. 用户希望提交后确认 Actions 已入队就回复，不必盯到全绿。提供提交、Run 链接、改动、当前证据、剩余风险、下一步、安装方式、测试顺序及回传文件。没有核实 CI 成功时不要声称 IPA 已产出。没有真机反馈时不要声称问题已解决。相邻问题尽量在一次有明确假设的构建里一起覆盖。

常用检查在仓库根运行，取决于环境是否已安装相应依赖。

```bash
git status -sb
git diff --check
CC=gcc bash ios/tests/native.sh
cargo test -p quartz-core --lib runtime::tests
(cd apps/shell-tauri/ui && npm run build)
```

真实下载包测试默认为忽略。测试目录放置已核对的三个项目原包并分别命名为 17.tar.xz、21.tar.xz、25.tar.xz 后，可设置 QUARTZ_IOS_FIXTURES 指向该目录，再运行 `cargo test -p quartz-core --lib runtime::tests -- --include-ignored`。脚本模拟使用 `node ios/tests/session.cjs <生成的脚本路径>`。macOS 和 iOS 构建检查以当前工作流为准。

### 已核实的版本锚点

| 版本 | 提交与 Actions | 证据 |
|---|---|---|
| Q10F | [50df030](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/commit/50df030) · [50242292201](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/actions/runs/50242292201) | 构建成功，随包 Java 下有游玩反馈。 |
| Q11A | [ea597ab](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/commit/ea597ab) · [50245292428](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/actions/runs/50245292428) | 构建成功，外部包未实测。 |
| Q11B | [2f70efa](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/commit/2f70efa) · [50251563009](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/actions/runs/50251563009) | 构建成功，两台真机拒签。 |
| Q11C | [2c2a507](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/commit/2c2a507) · [50254808414](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/actions/runs/50254808414) | 构建成功，用户未测。 |
| Q11D | [e3ec2bb](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/commit/e3ec2bbea9f17ef0d51e19357f69af0d7f4b65c5) · [50269489936](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/actions/runs/50269489936) | 构建成功；等待 M3 外部 Java 验证。 |
| Q11E | [a89ac18](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/commit/a89ac1827bbd91018721b83ff24ced3bbcbd2915) · [50276230984](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/actions/runs/50276230984) | 构建成功；A20 走 direct 失败，停在 2%。 |
| Q11F | [fba212a](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/commit/fba212ae0af376ca84aa39a946a53ac00ba26a96) · [50282252032](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/actions/runs/50282252032) | 构建成功；等待 A20 外部 Java 复测。 |

历史 Actions 产物可能过期，保留源码和 Run 链接用于核对。

## 8. Q12L 基线测试方法（已回传，供复测）

1. 使用 Q12L IPA，沿用原脚本环境与外置 Java 25，按 ios/BUILD_NOTES.md 测试 26.2 跑图。
2. 核对预检和 JVM 实际版本、Java 目录、游戏目录、客户端 SHA1、资源索引 32。若未到 JLI 先查下载和选择。进 JVM 后优先找首个异常、缺失类、FreeType、GLFW 或着色器错误。
3. 首次辅助功能页继续到菜单，检查文字、声音、键鼠、切后台恢复。创建新世界，移动、保存退出，重启重进。勿用新版打开旧存档。结束进程后用 1.20.1、Java 17 和索引 5 回归。
4. 收集 quartz-perf-版本号.log、quartz-dependencies.log、quartz-probe.log、quartz-q12l-jvm.log、quartz-latest.log，异常时附 crash-reports、hs_err 或 .ips（若有），注明卡点及等待时间。分享前去除账号凭据。

## 9. 后续路线与合并条件

1. Q12 主线从 1.20.1 到 26.4，按代表版本验证。A–D 处理 1.21.11 的云层与 GUI，E 验证输入和 SDL 事件，F–G 打通 26.2。H–K 处理影响可玩性的帧率和上传开销，L 留下基线。其余专项优化转 Q13。
2. Q12M 核对 26.3 官方元数据，按所选实例传递准确版本 ID，检查与 26.2 共用 Java 25 时客户端、资源和依赖不串版。验证 SDL3 窗口、图形、输入、生命周期、进世界与保存重进，再回归三个基准版。之后核对 26.4 依赖，Air 的 SPVC 修复仅作线索。未验证的中间版本不标为支持。
3. 当前仅开展 Zink。MG 等 Zink 的工作量明确后再定阶段。
4. 按目标版本需要研究 SDL 的窗口、输入及生命周期。FSR 作为可选画质功能独立评估。继续跟踪长时运行、JIT 稳定性和键位回归。
5. 达到可公测水平后才安排合并 main。至少应有跨系统的实际游戏、较新版本、存档保存重进、安装升级、错误恢复和 Android 回归证据。清理旧探针弹窗、实验入口、遗留判断、冗余构建及过量诊断，保留真正使用的桥和必要日志。核对第三方许可、凭据和工作流，再评审合并。当前尚未到合并阶段。

## 10. 交接文件本身

此文件位于新架构分支根目录，供下载后移除。删除本文件不会删除历史提交，也不应触发新架构 IPA 构建。请勿将访问令牌写入文档、提交信息或日志。
