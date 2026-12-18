# Q12E · SDL3 与输入

[Amethyst f98c413](https://github.com/AngelAuraMC/Amethyst-iOS/blob/f98c413/Natives/SurfaceViewController.m) 使用双指直接触控手势，并在游戏抓取鼠标时停用菜单滚动。Quartz 保留位移累计，修正方向。QuartzContact.h 识别点按、拖动与取消，UIKit 负责触点和手势生命周期。

[Prisma2 151f522](https://github.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/tree/151f522214d29173514179d1ff1075bec935e6e3) 提供修改过的 iOS SDL 3.4.0 动态库。来源及哈希见 ../q6b/lwjgl.sh，授权见 ../q2/SDL3-LICENSE.txt。核对其 patches/sdl3-amethyst.patch、Natives/sdl3_hook.m 和 LWJGL 版本。QuartzSDL.h 在主线程验证事件子系统，仅取回自己的事件。游戏启动日志预期 uikit=1 和 event_roundtrip=1。当前 GLFW 游戏仍独占画面。

- [26.2 元数据](https://piston-meta.mojang.com/v1/packages/fee09fdb5a5345b3299abdf8c3bf3510ecbb145a/26.2.json) 指定 Java 25 和 LWJGL GLFW 3.4.1。
- [26.3 元数据](https://piston-meta.mojang.com/v1/packages/8a56e718e635b6285e362744be29149f3402cc6c/26.3.json) 指定 Java 25 和 LWJGL SDL 3.4.3。sdl-26.3.txt 来自官方客户端 e877b6a07acd633fb3bb475002175cec036e7b87 的 class 常量池，提取 org/lwjgl/sdl 下 SDL_ 前缀方法引用，去重得到 83 个。CI 检查导出名称，仍需验证 ABI 和行为。
- 后续按版本隔离 LWJGL 核心、JNI 和绑定。不要混用 Prisma2 的 3.4.1 快照和 3.4.3。验证隐藏工具窗口和主窗口复用、UIKit 事件桥、GL 上下文、Vulkan 加载器、文本输入与生命周期，再开放 26.3。当前未移植整套窗口钩子。
