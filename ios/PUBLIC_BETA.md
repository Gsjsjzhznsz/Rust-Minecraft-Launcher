# Quartz iOS 合并主线前的验证计划

继续在「新架构」开发。Q9A 已完成演示模式真机进世界、触控移动和全部维度保存。Q9C 已在两台真机上通过主页离线启动、进入普通世界与保存全部维度。微软会话、普通存档冷启动重进仍需验证。

## 家法 · 最小化补丁

每次修复先核对[修复与回归审查](PATCH_AUDIT.md)。说明故障证据、可复现条件、现有机制、最小必要改动、成功指标和邻近路径的回归风险。优先修复共同原因，已有机制能覆盖时不重复添加。按独立行为计数，不能把行数或提交数量当成质量标准。需要成组生效的兼容措施要注明依赖。多项同时变更时记录归因限制。

新证据未出现时，优先补观测。不能仅凭一次好转认定每个参数都有用。复核上一轮的收益和副作用，区分原因修复、兼容、资源保护、诊断及未决试验。多余措施先记入清单，验证依赖和影响后单独处理。探针也应有开销上限与退出条件。

## 家法 · 每次构建都要完善探针

每次构建都要复查上轮探针，尽可能详尽地补齐定位所需信息。检查实际运行版本、启动会话分界、渲染后端、帧号、时间基准、采样缺口、指标单位及错误路径。把累计值与实时值分开，缺失数据不能当作零。两个窗口系统都要验证。优先记录可重现和可对照的证据，避免逐帧写盘或记录凭证。每轮写清新增项、验证方法及仍然看不到的部分。

## 家法 · 每次构建前排查所有为个人测试定制的系统

每次构建都要审查代码，包括重跑和仅修 CI 的构建。覆盖整个启动器及其依赖接入，不能只看本次差异。凡为特定测试者、设备组合、游戏版本样本或测试流程定制的行为，全部登记。即使功能正常、没有写死机型、已扩大到第四个版本或暂时仍需保留，也要记录。重点追溯原本只为三个版本设计的探针，包括采样条件、统计口径、输出、导出和缺失数据处理。

每次记录构建号、审查提交、复核的旧条目、新增条目或无新增、未核查范围。合并 main 后逐项通用化或移除，仅在测试范围外的场景也通过回归后关闭。提前修过的条目保留历史及合并后复核任务。

从界面、Rust、C / Objective-C、Java 到资源、JS、工作流及日志逐层核查。搜索测试版本、机型、构建号、固定路径与默认回退，跟踪实际调用链。用未列出的版本、同一 Java 支持多版、同版连续启动和不同输入方式检查假设。每轮在开发记录注明排查范围、发现或无新增、未覆盖项。

发现限制立即更新[限制清单](q12/README.md)，写明位置、证据、范围、影响、处理时机、验收与状态。合并前清掉废弃入口和无用判断。仍在使用的测试限定系统保留登记，合并 main 后全部移除个人测试系统和专用判断并回归，凭证据关闭。若限制阻断下一目标，先处理必要部分。保留有依据的兼容分支、完整性检查和存档隔离。

## 实施顺序与验收

1. Q9D 日志及冷启动读档。区分 JVM 输出、原生探针、游戏日志。检查实例路径、日志页、导出、重启轮转和强退保留。用同一个账号和实例确认背包、位置和世界修改仍在。
2. 触控及画面。先审查 [Amethyst customcontrols](https://github.com/AngelAuraMC/Amethyst-iOS/tree/f98c4133c72d39e06ceac42b57cc4477c52105fc/Natives/customcontrols) 的布局格式、许可、摇杆和按键语义。C 管理按键状态和多点触摸，UIKit 处理显示和编辑。验证边走边转向、长按挖掘、放置、物品栏、失焦松键、旋转后坐标一致。同期复核音频及后台恢复。
3. 运行时管理。先分离只读内置路径、可写导入路径和实际启动选择。检查导入临时目录和签名，验证成功再替换，失败保留原运行时。先用同版本 iOS arm64 Java 17 对照，再验证 Java 21。保留内置 17 作为已知可用选项。
4. 以 Java 21 的 1.21.x 原版为下一目标。先解开 1.20.1 固定摘要、主类平台标志、资产索引和依赖表，改为按所选版本校验。保持现有 ANGLE 对照，验证主菜单、创建新世界和冷启动读档。不要用高版本直接覆盖唯一的旧存档。
5. 按窗口请求创建上下文，拆分窗口与渲染后端。保留 ANGLE 对照，优先验证 Zink，之后再评估 MobileGlues。比较相同世界的正确性、帧时间、内存与功耗。若实际版本遇到图形硬阻塞，提前处理对应后端。
6. 需要 SDL 的新版本另做窗口、输入、生命周期和原生库适配。FSR 作为可选画质功能，在有分辨率基准后再做。两项均不作为 Java 21 初次验收前提。

## 外部运行时的证据与边界

- [Amethyst JavaLauncher.m](https://github.com/AngelAuraMC/Amethyst-iOS/blob/f98c4133c72d39e06ceac42b57cc4477c52105fc/Natives/JavaLauncher.m#L138-L151) 明确将外部运行时与其他原生库放在同一加载兼容流程。[运行时选择和 JLI](https://github.com/AngelAuraMC/Amethyst-iOS/blob/f98c4133c72d39e06ceac42b57cc4477c52105fc/Natives/JavaLauncher.m#L280-L285) 使用选定的 Java Home。另见 [Prisma2 JavaLauncher.m](https://github.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/blob/151f522214d29173514179d1ff1075bec935e6e3/Natives/JavaLauncher.m#L6877-L6912)。这些源码不能证明所有设备都可加载外部包。
- Quartz 的 crates/quartz-core/src/runtime.rs 中，import_local_pack 使用优先查找内置包的 install_dir 作为覆盖目标。应先解决同主版本路径冲突。Q9D 的原生启动仍固定使用包内 JRE 17。此前外部 libjli 有 code signature invalid 记录。
- 导入验收必须区分解包、Mach-O 平台及架构、系统签名许可、依赖解析、JLI 和 JVM 启动。验证 release、lib/modules、java.home 和实际加载路径，避免混用多个运行时。普通桌面 JDK 不在可直接执行范围内。只复用适配好的运行时，不自行构建 HotSpot。

## 建议的公测条件

- 从 Quartz 正常启动入口选择实例，分别使用离线账号和微软账号，验证登录失效、取消与重试，移除自动测试弹窗和诊断专用入口。
- 原版 1.20.1 和至少一个要求 Java 21 的较新正式版本完成资源校验、主菜单、创建世界、保存、冷启动重进。运行时从可信上游复用，按版本选择，单独验证签名与 JIT。
- 在低版本和高版本 iOS 各验证一次完整链路。覆盖触控、旋转、音频、图形、内存和后台恢复。保留可复现的日志与已知限制。
- 对照届时最新 main，在临时集成分支解决冲突，保留共享业务和 Android 变动。确认既有实例和存档安全，比较 iOS 和 Android 构建结果，准备可回退提交，再通过 PR 合入。

## Q10A 交接

- Q9D 双端日志均记录加入世界和保存，第 120 帧三份游戏日志大小一致。冷启动持久性仍需人工确认。Q10A 以固定布局先验收多指输入。
- 对照 [Amethyst 运行时管理](https://github.com/AngelAuraMC/Amethyst-iOS/blob/f98c4133c72d39e06ceac42b57cc4477c52105fc/Natives/LauncherPrefManageJREViewController.m#L72-L73)，扫描应用包和用户目录下的 java_runtimes。后续单独记录目录识别、选择生效、libjli 和 libjvm 实际路径、加载错误、Java 版本、启动游戏六项结果。不能从目录可选推断 JDK 兼容性。
- 合并主线前逐项清除测试入口、实验条件分支、固定测试参数、测试资源与过期构建步骤。复核生产调用链再删除仍在承载正式启动的探针实现，保留必要诊断和独立回归测试。清理后重新验收再开合并请求。

## Q10B 控件来源与验收

- [Amethyst f98c413](https://github.com/AngelAuraMC/Amethyst-iOS/tree/f98c4133c72d39e06ceac42b57cc4477c52105fc/Natives) 的 customcontrols、CustomControlsViewController、撤销管理、FileListViewController、键码、布局安全区及中英文文本已适配到 QuartzIosBridge/Amethyst。另保留 [v2.2 原版方向键生成定义](https://github.com/AngelAuraMC/Amethyst-iOS/blob/d9877bc423a4a66124f79e7403779652685ace2c/Natives/customcontrols/CustomControlsUtils.m)。许可见 Amethyst-COPYING，IPA 包含 Amethyst-LICENSE.txt。
- 删除 Q10A 固定坐标表和三键后继实现。上游两个布局的生成数据保持原样。输入改接 Quartz C 队列，数学表达式只处理基础四则、括号、变量和 px/dp，不注入系统私有表达式函数。使用 UISlider 替代外部数字滑杆。运行菜单仅包含布局选择和编辑器。当前移植范围不含外接手柄映射或上游启动器设置页。
- 比较默认摇杆和经典方向键。方向位 W=1、A=2、S=4、D=8，检查原生日志 STICK 和 JVM 日志 INPUT glfw 的按下与松开是否成对。验收前须检查新版默认、旧版切换、编辑另存、重启恢复与多指并发。公测前清理限量输入追踪。

## Q10C 当前键位入口

取代 Q10B 双预设方案。仅保留 v2.2 经典布局，从 Quartz 设置进入编辑器。未启动 JVM 时应能编辑、保存、放弃和恢复。游戏加载同一份 classic-2.2.json。旧版文件和选择不再参与布局决策。保留摇杆、抽屉等作为可添加的控件，不提供第二套预设。验收覆盖安装和冷启动后的一致性。

## Q10D 截图与编辑

- 游戏内三指单击与设置入口共用编辑器。保留长按保存、退出，移除常驻完成按钮。确认游戏后台切换、编辑中打开按键属性、取消与保存后输入恢复。
- [MousePointer 图像](https://github.com/AngelAuraMC/Amethyst-iOS/tree/f98c4133c72d39e06ceac42b57cc4477c52105fc/Natives/Assets.xcassets/MousePointer.imageset) 和 [ControlLayout 截图策略](https://github.com/AngelAuraMC/Amethyst-iOS/blob/f98c4133c72d39e06ceac42b57cc4477c52105fc/Natives/customcontrols/ControlLayout.m) 来自同一上游版本，许可见 Amethyst-COPYING。disableUpdateMask 是非公开属性，发布前复核分发渠道限制与系统兼容性。日志仅说明掩码写入状态，截图效果以真机为准。

## Q10E 输入、横屏和运行时预检

虚拟鼠标的移动与轻点走独立队列，按键和相机仍沿用 Q10D 接口。横屏只约束游戏控制器。重点验证竖持冷启动、左右翻转、三指编辑返回和游戏退出恢复。核对 LANDSCAPE、native surface 与 GAME_SWAP 尺寸。

Q11 前置扫描仅检查 java_runtimes 下最多 64 个非隐藏直接子目录，接受 lib/libjli.dylib 或 lib/jli/libjli.dylib、lib/server/libjvm.dylib 和 lib/modules。跳过符号链接，适用于已解压的模块化运行时。RUNTIME complete 不证明架构、签名、动态加载或 JVM 兼容，未启用外部运行时。

## Q10F 输入法与布局命名

默认文件改为 controlmap/default.json，经典布局仍为唯一内置预设。已有安装首次进入编辑器或启动游戏时迁移，保留旧文件。选用自定义名称后，编辑器与游戏均读取 QuartzActiveControlFile。保存失败应保留原选择与当前编辑内容。预编辑通过 C 队列传递到 GLFW，渲染线程临时替换聚焦的 1.20.1 EditBox 选区，提交前撤回，再走字符回调。映射不匹配时降级为仅提交候选。验收两种编辑入口、取消和连续开关键盘。

Q10F-02 使用 Amethyst f98c413 默认的单次会话策略，适用随包的 Java 17。替换手动绑定的旧脚本，核对 StikDebug 的 Q10F-r2 和 detach=OK。进入游戏后无需重复启用。此回执仅说明调试器断开，不能证明性能提升。对照测试保持同存档副本、视距、资源包和安装方式一致，分开记录冷启动与再次加载。前台停帧时等待 20 秒，导出三份游戏日志和脚本回执。STALL 表示连续轮询未见新帧，后台挂起也可能触发。整个进程暂停时 JVM 自身无法采样。

## Q11A 外部 Java 单次启动

替代 Q10F 的预编辑实验。仅提交选定字符，保留键位和脚本。首次测试使用 [项目 iOS Java 17](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/download/runtime-assets/jre17-ios-arm64-20260708-release.tar.xz)，原始压缩包摘要见 ios/q6b/assets.sh。

- 入口位于 Quartz 设置的 Java 管理。解压到 Documents/java_runtimes/<目录名>/，直接包含 release 和 lib。最多扫描 64 个非隐藏直接子目录。只保存选择的目录名，在交给 JLI 前消耗一次选择。启动前发现选择无效时明确报错并清除选择，避免误将内置运行结果计为外部成功。
- C 检查 lib/modules、lib/libjli.dylib（或 lib/jli/libjli.dylib）、lib/server/libjvm.dylib。status 0 仅代表薄 Mach-O 结构初检通过，1 缺文件，2 版本不支持或缺少 release，3 架构或平台不符，4 缺少签名结构。只识别 17、21、25，版本可选不保证能运行。选择外部 Java 等同授权该目录内原生代码在应用进程执行。
- 参考 [Amethyst JavaLauncher](https://github.com/AngelAuraMC/Amethyst-iOS/blob/f98c413/Natives/JavaLauncher.m) 的 JLI 路径和 [Prisma2](https://github.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2) 的原生依赖检查。启动 JVM 之前无法调用 Java 的 System.load。外部 JLI 失败后通过本地 dlopen 检查 VM 和 JNI_CreateJavaVM，结果不代表已启动虚拟机。禁止在同一进程混用两套 JVM。
- 验收依次查 RUNTIME launch=external、JLI LOAD_OK、JLI SYMBOL_OK、RUNTIME feature 与 home_matches=true、GAME_SWAP 和同次世界日志。脚本沿用 Q10F-r2。每次比较保持 Minecraft 版本、存档副本、内存和视距一致。

## Q11B 在线 Java 管理

本版取消 Q11A 的包内回退和单次选择。重用 Quartz 的 download_runtime、runtime://progress 和 [runtime-assets](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/tag/runtime-assets)。使用 jre17、jre21、jre25 对应的 ios-arm64-presigned.tar.xz，摘要固定在 quartz-core 的 runtime.rs。升级下载包时需同步更新摘要和真包测试。构建机 JDK 只用于编译和验证 Java 组件。

默认启动选择 Documents/java_runtimes/jre17，缺失时从首页走下载预检，再次检查后进入游戏。也可先在设置手动下载。其他目录通过扫描选择，持久化目录名。图形库与游戏内容保留原位置。下载至临时文件后在同目录暂存，校验通过再替换。下载中断后重新下载，不支持断点续传。避免在下载或替换时直接编辑目录。

验收按同一游戏版本先测 17。下载完成后核对 SESSION bundled_jres=0、RUNTIME launch=external、JLI LOAD_OK、RUNTIME feature=17 home_matches=true。若出现 signature_invalid 或 vm_probe=signature，保留 JVM 日志中的 dyld 原因；平台签名校验与归档摘要校验是两个独立阶段。若无法加载，重开应用可重新选择，但本包没有内置运行时可回退。已安装不代表新版 MC 兼容。

## Q12A 双版本验收

按 [Mojang 版本清单](https://piston-meta.mojang.com/mc/game/version_manifest_v2.json) 中各版本元数据选择运行时。1.20.1 使用 Java 17 与资源索引 5，1.21.11 使用 Java 21 与索引 29。26.x 的 Java 25 路径尚未启用。两档系统须分别完成冷启动、文字音频、前后台、进世界、保存重进和切换版本回归。桌面模拟到菜单仅证明部分接口兼容。

## Q12 与 Q13 阶段范围

Q12 先完成 1.21.11 的 GUI 与世界回归，再将目标推进到 26.2 和 Java 25，分开记录每个已验证版本。Q13 集中处理多渲染器与性能，在相同世界、画质、视距和分辨率下记录加载耗时、帧时间、内存峰值及稳定性。

## Q12F 兼容性验收

26.2 使用 Java 25、GLFW 3.4.1 与 OpenGL。真机需验证启动、界面、声音、输入、云层、存档重进和旧版切换。26.3 的 SDL3 事件检查已通过，尚待窗口与渲染集成。26.4 的 SPVC 兼容性待核实。
## Quartz iOS · Q12G

- 26.2 首帧回收同步对象时，LWJGL 3.4.1 调用 GL32C.glDeleteSync(long)，旧 iOS 库只有 nglDeleteSync。仅在 26.2 注册对应 JNI 方法，经当前上下文调用真实 GL 删除接口。
- 预检与启动按原版版本匹配实例。1.20.1 和 1.21.11 共用 .minecraft，旧存档等首次复制，同名项目使用 import-N- 前缀，旧目录保留。已有全局设置优先，否则首份生效。26.2 仍隔离。请预留复制空间，备份世界，避免降级打开。
- 新实例内存默认物理内存一半，滑条按 128 MB 调整至设备总量，旧配置保留，实际堆受系统限制。编辑器实时显示描边、圆角和透明度。

真机验证时交替启动两个旧版本，检查存档可见性及各自内存，拖动编辑器滑条。用外置 Java 25 启动 26.2，检查标题页、新世界及保存退出。回传 quartz-probe.log、quartz-q12g-jvm.log、quartz-latest.log，异常附崩溃报告。
## Quartz iOS · Q12H

- 26.2 真机已可进入世界。跑图时曾出现 300 帧耗时 29.47 秒。仅对 Java 25 的目标按在线核心数限制原版后台线程池，保留视距、模拟距离和画质。可能延长新地形生成时间，待对照。
- 参考 Amethyst 的 SurfaceViewController、Info.plist 和 Prisma2 的 JavaLauncher。高刷屏游戏期间请求最高 120 Hz。每次启动将 enableVsync 写为 false、maxFps 写为 260（原版无限制），EGL 初始间隔请求 0。游戏内仍可调整，退出后设置文件保留变更。系统和 ANGLE 仍可能限制实际显示频率。
- C 侧每约三秒汇总 PACE，swap_ms 只计 EGL 交换，other_ms 包含其余全部耗时。DISPLAY 为屏幕回调频率，不能当作可见游戏帧率。日志增加 GC 暂停记录，不修改同步对象或跳过绘制。

同一存档、16 区块、相同模拟距离，依次静止、沿已生成路线移动、向新区域探索，各 30 秒。对比 F3 与 Metal HUD，回传 quartz-probe.log、quartz-q12h-jvm.log 和 quartz-latest.log。用 1.21.11 对照。桌面 Java 25 已到标题页，iOS 性能待测。
## Quartz iOS · Q12I

- 保留高刷请求。撤销强制解锁，EGL 初始交换间隔回到 1。已有 options.txt 同时包含 maxFps:260 和 enableVsync:false 时恢复到 120 和 true；无法区分手动设置的相同组合。没有配置文件时由游戏生成。移除未明显获益的 26.2 后台线程限制。
- 参考 Prisma2 和 Air 的 SceneDelegate、ctxbridges/gl_bridge 与 SurfaceViewController。应用失活时在轮询或提交边界等待，回前台、重新激活或销毁时唤醒。不能撤回已经提交的 GPU 工作。前台定屏的根因尚未证实。
- 移除正常游戏期间的周期性 Java 全线程抓栈。原生 WATCH 每两秒检查一次主队列响应和提交计数，连续异常、恢复或每十秒汇总。in_swap 代表采样时正在交换，parked 表示生命周期暂停。保留停帧抓栈、PACE 和 GC 日志。

覆盖安装，先纯前台跑图，再单独测控制中心与前后台切换。若停帧，保持前台约 20 秒，记录声音、触控和发生时间，导出 quartz-probe.log、quartz-q12i-jvm.log、quartz-latest.log。避免在重要世界中强退。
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

## Quartz iOS · Q12K

- 26.2 跑图有一段 4.9 FPS，平均帧时约 203 ms，其中 glBufferSubData 占 164.51 ms，EGL 交换仅 0.04 ms。仅该版本请求 ANGLE 暂存上传，其他版本保留默认策略，尊重外部配置。保留视距、同步呈现与 Java 参数。
- UPLOAD 记录驱动状态、对齐情况、慢调用数、最长写入的目标及偏移。暂存可能增加瞬时内存、复制或其他阶段等待。以整体帧时和画面正确性为准。后台恢复定屏尚未验证。
- 合并依赖清单与类路径的文件扫描。脚本内容不变，离线校验和归档与 Java 编译并行，保留失败检查。

外置 Java 25，原版 26.2，视距 16、模拟距离 5，沿相同路线分别经过已生成区块和新区块。再单独验证后台恢复。导出 quartz-probe.log、quartz-q12k-jvm.log、quartz-dependencies.log、quartz-latest.log。

## Quartz iOS · Q12L

- 为 1.20.1、1.21.11 与 26.2 增加分版本性能报告，区分移动输入、视角锁定与自由指针。保留原渲染与 Java 设置。
- 统计帧时分位、慢帧、绘制量、八类 GL 入口、输入轮询、CPU、进程内存和热状态。每约三秒刷新累计值，后台时间剔除。Java 堆随帧号写入 quartz-probe.log。
- 新架构 Actions 摘要仅列近期五次运行。完整历史与测试要求保留在仓库，技术明细保留在各步骤日志。

同机同画质、视距及模拟距离，按版本分别测试静止、已生成路线与新区域。收集 quartz-perf-版本号.log、quartz-probe.log、quartz-q12l-jvm.log、quartz-dependencies.log、quartz-latest.log，详见 ios/q12/README.md。

## Beta 启动阶段 · SDL3 与 GLFW 兼容包管理

进入 Beta 即开始，优先级早于其他外置兼容包。沿用 Java 管理的下载、安装、选择和删除体验，在 iOS 设置中展示已安装版本、来源、兼容范围和当前实例的实际选择。支持自动匹配和手动选取可用版本。按游戏实际窗口 API 分组，避免将 SDL3 游戏直接切到 GLFW。

SDL3 包含绑定与对应原生依赖，GLFW 包须兼容 Quartz 的 Java 适配器和 C 桥。先验证下载校验、ABI、iOS 签名与装载，再验证断网复用、失败回滚、删除后刷新、跨实例选择和进世界。原生外置能力验证前保留随包可用版本。验收包含 GLFW 与 SDL3 两类实例冷启动和保存重进。

## Beta 后候选功能

- 内存偏好提供自动、节省内存、优先加载速度。先测同一世界冷启动、重进、峰值物理内存、GC 和长帧。按可用内存与压力调整缓存、预读及并发预算，低内存时主动回收。增大 Java 堆不保证提速。
- 将 Beta 的窗口兼容包管理扩展至其他依赖。区分 LWJGL Java 模块、配套 JNI、SDL3 和图形后端，按 ABI 去重并校验版本、来源、哈希、加载能力。先支持外置 Java 资源，再独立验证 iOS 原生库签名和装载。支持原子安装、离线复用、回滚和引用计数清理。保留可用的随包原生后端，避免升级破坏旧实例。

## Beta · 统一游戏目录

对照 Amethyst，统一 Quartz 的版本管理、启动参数 --gameDir、Java 工作目录和文件管理入口。默认共享 saves、screenshots、resourcepacks、servers.dat 和兼容的游戏设置。版本依赖、Java 选择和模组隔离单独管理。先盘点旧实例实际路径和重复存档，迁移前备份，重名不覆盖，允许回退。验证跨版本可见、保存退出后冷启动仍一致，禁止自动用旧版本打开高版本存档。Q12U 仅登记，不移动现有数据。

Q12U 兼容限制登记：当前缓冲纹理支持有符号 R8I 和无符号 RGBA32UI，容量按 1024² 个元素报告。合并后按渲染器能力和格式泛化，评估镜像显存、映射写入及测试探针保留范围。

## Q14 起的阶段报告

每次构建在 ios/BUILD_NOTES.md 追加版本说明。Actions 摘要列出当前 Q 阶段本分支可查的全部构建，按运行 ID 去重，保留不同运行的重试与失败。查询不可用时列出该阶段的全部版本说明。每个阶段单独维护 ios/q编号/README.md。补丁依据、适用边界、回归风险和清理项记入 ios/PATCH_AUDIT.md。构建前复查 C 与平台桥边界、探针成本、JS、上次 Actions 耗时、依赖来源和测试特例。
