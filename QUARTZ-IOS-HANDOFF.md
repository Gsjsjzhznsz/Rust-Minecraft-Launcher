# Quartz iOS 开发交接｜Q11F 之后

**给下一位开发者**　这是原 Quartz 启动器 iOS 后端的改造记录。读取本文件即可了解目标、证据、代码入口和测试约定。快照对应 [Q11D 源码](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/tree/新架构)。交接文档本身不占用构建编号。

## 1. 从这里继续

- 仓库为 [Gsjsjzhznsz/Rust-Minecraft-Launcher](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher)，工作分支为 [新架构](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/tree/新架构)。从该分支最新提交继续。不要再从 main、旧实验分支或历史基线另起工程。
- 当前轮为 **Q11F**：Q11E 在 A20 / iOS 27.0.1 上误走 direct，两个 `vm_protect RX` 都返回 `kr=2`（日志中 `Q11E JIT flags computed=5 os=27 txm=1`），导致 dyld bypass 失败、启动停在 2%。Q11F 改为 iOS 26+ 且 TXM 一律走 mirrored，并修正 RX 探测；iOS 18 direct 保留。
- **当前阻塞**　Q11B 两台设备均找到外部 Java 17，iOS 拒绝原生库签名，JLI 返回 -4，尚未创建 JVM。Q11D 构建成功（`50269489936`）；Q11E 构建成功（`50276230984`）但 A20 走 direct 失败；Q11F 构建成功（`50282252032`），等待 A20 复测。仍必须使用 `Quartz-JRE17-Q11E.js` 持久 JIT26 脚本。Q11F 只支持 TXM mirrored；非 TXM 硬件断点路径仍未实现。Q11C 只是下载状态改进，不能当作真机通过。
- **重要正对照**　测试者把 Quartz 的 jre17 复制进 Amethyst 的 java_runtimes 后，在同一台 iPad 上成功启动了 1.20.1。该结果支持继续研究外部运行时。它没有证明 Quartz 目前可用，也没有证明另一台设备可复现。
- 上一个有明确游玩反馈的参考版本是 [Q10F 50df030](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/commit/50df030)。当时使用随 IPA 安装的 Java 17，不能把这个条件偷偷带回 Q11。若要恢复这个基准做对照，单独说明用途并先确认是否改变打包要求。
- Android、main、已有存档、账户和自定义键位都要保留。不要把凭据、用户标识、容器 UUID、完整原始日志或私人测试对话写入仓库。交接不授予其他人账号权限。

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

## 5. 当前最重要的证据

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

选择器也识别 lib/jli/libjli.dylib 布局。默认 jre17，用户选择持久保存。外部 Java 17、21、25 的项目包已在开发环境通过真实归档解压、版本和结构检查。没有证明它们都能在真机加载。当前 iOS 游戏入口固定原版 1.20.1，下载 Java 21 或 25 不会自动解锁新版游戏。用户通常称“JDK”，项目实际下载的是运行时。

## 7. 如何构建、检查、回报

1. 确认工作树与分支，检查远端有无后续提交。只在新架构上工作。保留可回溯的源码提交，不强推、不重写历史。不要擅自删分支、合并 main 或操作其他人的提交。
2. 每次实际尝试都用新号。Q11C 之后是 Q11D，再后为 Q11E。失败重建也递进，不复用、不加 -02 或 -03。历史 Q10F 的重复编号和脚本文件名不构成新规则。
3. 提交和 Actions 标题格式为 `⚠️[PrivateTest]⚠️Q11D：Short English summary`。仓库公开可见，不写私人指令、私人机型定向修复或聊天内容。构建说明沿用 ios/BUILD_NOTES.md 的简洁格式，详细依据和验收记入长期文档。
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

## 8. 下一次真机测试清单

- 两台环境按测试者报告记录。低版本为 iPad Air M3，iPadOS 18.3.2。高版本为 iPhone 18 Pro Max（对话简称 A20），iOS 27.0.1。两台可配置 JIT 和内存权限。历史使用 StikDebug 3.2.0 与 LocalDevVPN 1.3.0。以实际日志为准，不按机型写判断。
- 先在已有成功对照的 iPad 上验证。可先只测一台。记录安装工具、签名来源、是否覆盖安装、是否从干净数据启动、JIT 工具和脚本版本。不要默认要求卸载，也不要动唯一的世界。测试升级和删除前先备份数据。
- 从设置 → Java 管理下载 Java 17，确认进度、文件结构与选中项，冷启动后再次检查。使用 Quartz 首页正常启动。无需单独下载聊天附件。若复测删除问题，先备份并只移走测试运行时目录，观察前台刷新、下载任务和重复点击，记录时间。
- 依次验收外部路径、JLI LOAD_OK、JLI SYMBOL_OK、Java 主入口、RUNTIME feature=17 home_matches=true、GAME_SWAP、主菜单、进入测试世界、走跳、保存、完全结束后重进。每步记录最远到达点。确认 17 后才扩展 21、25 及另一系统。
- 若出现停帧，保持前台等待约 20 秒，记录最后画面、能否操作、发生时刻和结束方式。收集脚本输出及 STALL 和 WORLD 采样。若整个进程暂停，JVM 可能无法打印采样。比较加载速度时区分冷启动、再次加载与出生区准备时间，统一存档副本、视距和资源包。
- 回传同一次 quartz-probe.log、quartz-当前小写版本-jvm.log、quartz-latest.log 或实例 logs/latest.log。若有 crash-reports、hs_err、.ips 或 StikDebug 日志也一并提供。早期失败可能没有游戏日志。优先检查时间、SESSION 和进程标识，避免拿上一轮残留日志判断本次结果。脱敏后再共享。

## 9. 后续路线与合并条件

1. Q11F 先在 A20 / iOS 27.0.1 复测外部 Java 17，再回归 M3 / iPadOS 18.3.2。脚本必须使用 `Quartz-JRE17-Q11E.js`（Q11F 未更换脚本），并保持 JIT 连接；不要把重复下载当作通用签名修复。
2. 保持 1.20.1 + Java 17 + ANGLE 为回归组合。下一目标可用 Java 21 的原版 1.21.x，按实际版本元数据处理 Java 要求、主类、依赖、资产、启动参数和图形请求。固定版本检查必须按版本替换，不能直接删掉所有校验。
3. 评估 MobileGlues、Zink 等实际可用的 iOS 图形路径。现有 WebView 中显示的跨平台渲染器列表不证明已接通 iOS。建立同世界的画面正确性、帧时间、内存和功耗对照。若新游戏版本遇到图形硬阻塞，可提前做对应后端。
4. 按目标版本需要研究 SDL 的窗口、输入及生命周期。FSR 作为可选画质功能独立评估。继续跟踪长时运行、JIT 稳定性和键位回归。
5. 达到可公测水平后才安排合并 main。至少应有跨系统的实际游戏、较新版本、存档保存重进、安装升级、错误恢复和 Android 回归证据。清理旧探针弹窗、实验入口、遗留判断、冗余构建及过量诊断，保留真正使用的桥和必要日志。核对第三方许可、凭据和工作流，再评审合并。当前尚未到合并阶段。

## 10. 交接文件本身

此文件位于新架构分支根目录，供下载后移除。删除本文件不会删除历史提交，也不应触发新架构 IPA 构建。请勿将访问令牌写入文档、提交信息或日志。
