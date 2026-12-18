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
