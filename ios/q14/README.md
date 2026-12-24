# Quartz iOS · Q14 MobileGlues

目标是让 Quartz 既有游戏入口使用 MobileGlues，先验证原版 1.20.1，再推进至 26.4.1。没有新增版本白名单。保留 ANGLE 默认值，已有 Zink 选择继续生效。游戏启动前锁定一次设置，JNI、SDL 和 GLFW 共用同一张函数表。

## Q14A · GLES 接入

- [Amethyst f98c413](https://github.com/AngelAuraMC/Amethyst-iOS/tree/f98c413/Natives) 的 utils.h 和 egl_bridge.m 将 MobileGlues 指向 libmobileglues.dylib。这里选同一 GLES 路径，不选择同名近似的 libMobileGL.dylib 或 DirectVulkan。
- 对照 [Prisma2](https://github.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/tree/151f522/Natives) 和 [Air](https://github.com/Gsjsjzhznsz/Air-Minecraft-iOS-Launcher/tree/037a26e/Natives) 的 ctxbridges/gl_bridge.m，两个仓库的 MobileGlues-cpp/main.cpp 内容相同。先在原生 EGL 的临时 ES3 上下文完成 mg_init_gles，再交由 MG 创建、绑定、交换和销毁游戏上下文。保留 Quartz 的窗口、输入和日志。
- 两个 iOS arm64 文件取自 [Prisma2 v1.0.0](https://github.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/releases/tag/v1.0.0)。[对应源码](https://github.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/tree/v1.0.0/Natives/external/MobileGlues)、构建入口 Makefile、MobileGlues-LICENSE.txt 与 Prisma2-LICENSE.txt。assets.sh 校验上游归档，mg.sha256 校验签名前原件。只缓存所需动态库。
- MG 内部打开 @rpath/libtinygl4angle.dylib 取得 EGL 后端，另从 libGLESv2.framework 取 GLES 表。复用 Quartz 的 EGL 和 GLES，核对两个动态库直接导入的 EGL/GL 名称。跳过 Quartz ANGLE 专用着色器和 Metal fetch 改写、Zink 的扩展过滤和堆干预。使用 Documents/MG 隔离 MG 配置、缓存和日志。
- 初始化失败时记录阶段并停止。用 MG_CONTEXT、GL_CAPS 和 LWJGL_GL_VERSION 交叉确认。底层驱动名包含 ANGLE 属正常情况。SUBMIT_PEAK 现在覆盖三个路径，METAL_DISPLAY 仍只针对 Quartz 自己提交 drawable 的 Zink。
- 本地使用 Linux EGL、模拟 MG 前端和离屏表面核对初始化顺序、绑定、交换与清理，不能证明 iOS 二进制和游戏兼容。真机优先检查菜单、字体、地形、水面、云、保存。
