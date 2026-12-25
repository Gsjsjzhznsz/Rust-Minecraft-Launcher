# Quartz iOS · Q14 MobileGlues

目标是让 Quartz 既有游戏入口使用 MobileGlues，先验证原版 1.20.1，再推进至 26.4.1。没有新增版本白名单。保留 ANGLE 默认值，已有 Zink 选择继续生效。游戏启动前锁定一次设置，JNI、SDL 和 GLFW 共用同一张函数表。

## Q14A · GLES 接入

- [Amethyst f98c413](https://github.com/AngelAuraMC/Amethyst-iOS/tree/f98c413/Natives) 的 utils.h 和 egl_bridge.m 将 MobileGlues 指向 libmobileglues.dylib。这里选同一 GLES 路径，不选择同名近似的 libMobileGL.dylib 或 DirectVulkan。
- 对照 [Prisma2](https://github.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/tree/151f522/Natives) 和 [Air](https://github.com/Gsjsjzhznsz/Air-Minecraft-iOS-Launcher/tree/037a26e/Natives) 的 ctxbridges/gl_bridge.m，两个仓库的 MobileGlues-cpp/main.cpp 内容相同。先在原生 EGL 的临时 ES3 上下文完成 mg_init_gles，再交由 MG 创建、绑定、交换和销毁游戏上下文。保留 Quartz 的窗口、输入和日志。
- 两个 iOS arm64 文件取自 [Prisma2 v1.0.0](https://github.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/releases/tag/v1.0.0)。[对应源码](https://github.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/tree/v1.0.0/Natives/external/MobileGlues)、构建入口 Makefile、MobileGlues-LICENSE.txt 与 Prisma2-LICENSE.txt。assets.sh 校验上游归档，mg.sha256 校验签名前原件。只缓存所需动态库。
- MG 内部打开 @rpath/libtinygl4angle.dylib 取得 EGL 后端，另从 libGLESv2.framework 取 GLES 表。复用 Quartz 的 EGL 和 GLES，核对两个动态库直接导入的 EGL/GL 名称。跳过 Quartz ANGLE 专用着色器和 Metal fetch 改写、Zink 的扩展过滤和堆干预。使用 Documents/MG 隔离 MG 配置、缓存和日志。
- 初始化失败时记录阶段并停止。用 MG_CONTEXT、GL_CAPS 和 LWJGL_GL_VERSION 交叉确认。底层驱动名包含 ANGLE 属正常情况。SUBMIT_PEAK 现在覆盖三个路径，METAL_DISPLAY 仍只针对 Quartz 自己提交 drawable 的 Zink。
- 本地使用 Linux EGL、模拟 MG 前端和离屏表面核对初始化顺序、绑定、交换与清理，不能证明 iOS 二进制和游戏兼容。真机优先检查菜单、字体、地形、水面、云、保存。

## Q14B · 区分 ES 引导与桌面上下文

Q14A 加载了 MobileGlues 2.0.22，GL_VERSION 报告 4.0，LWJGL 报告 GL32 和 GL33 均可用。创建窗口时 C_WINDOW request=3.2 actual=3.0 mask=1，GLFW 65544。游戏入口返回后交换帧数为零，宿主返回 -26。没有据此判定为系统终止。

[MG egl.cpp](https://github.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/blob/v1.0.0/Natives/external/MobileGlues/MobileGlues-cpp/egl/egl.cpp) 根据前端绑定的 API 区分桌面上下文和 ES 上下文。[getter.cpp](https://github.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/blob/v1.0.0/Natives/external/MobileGlues/MobileGlues-cpp/gl/getter.cpp) 在前者报告获授的桌面版本，在后者查询驱动的 ES 整数版本。Q14A 沿用了上游 ES 绑定，但 Quartz 要检查桌面版本，二者不匹配。

Q14B 只在引导时用原始 ES3。接管 EGL 后经 MG 绑定桌面 API，提交 Core Profile 属性，由 MG 按配置决定版本并在内部建立 ES 后端。0x3098 既表示 ES 客户端版本也表示桌面主版本，不能复用引导属性。保留 GLFW 的真实能力检查，SDL 读取同一上下文。比较 MG_CONTEXT 的 granted、C_WINDOW 的 actual 与 accepted、首个 GAME_SWAP。即使通过窗口检查，仍需真机验证游戏着色器和世界。

## Q14C · 三帧后阻塞

Q14B 的 1.20.1 已确认实际 GL 4.0、进入世界并保存全部维度。1.21.11 申请 3.3 Core、实际 4.0，前三帧成功交换。第三帧后约 26 秒才切后台，主线程仍响应，WATCH 持续处于 sync。两次 JVM 栈都停在 GL32C.nglClientWaitSync → fxf.awaitCompletion → hol.b。

核对客户端字节码，hol 的三个缓冲槽轮换使用，复用前等待 Long.MAX_VALUE，fxf 传入 flags=0。超时会返回 false，但调用方未使用该返回值就关闭栅栏。Prisma2 的 MobileGlues-cpp/gl/gl_native.cpp 将该调用直接转发到 GLES。日志定位了等待位置，无法单独判定是未提交还是驱动长超时处理。

C 侧对 MG 的该种阻塞等待置首次 GL_SYNC_FLUSH_COMMANDS_BIT，按 50 ms 分段。仅在 GL_TIMEOUT_EXPIRED 时重试，保留原始成功和失败值。不使用 glFinish，不跳过栅栏。若 GPU 一直没有进展，仍会等待。看 MG_FENCE 的 pending、result 与窗口统计，结合 GAME_SWAP 和线程栈判断。零超时和常规有限等待不改动。

## Q14D · 验证画面复制路径

Q14C 在 1.21.11 上完成至少 1801 次交换。十个完整窗口累计 11683 次阻塞等待，零超时、零失败，已进入世界。声音和点击正常，屏幕持续黑色。客户端报告启用 GL_ARB_direct_state_access，常规 blit_calls 每帧均值显示为 0.0。该计数不含命名帧缓冲调用，无法据此判断实际像素。

核查 1.21.11 的 fxb.presentTexture 和 fwz，最终颜色复制目标为 0，启用 ARB DSA 时走 glBlitNamedFramebuffer。MG 的 gl/ExtWrappers/DSAWrapper.cpp 通过临时绑定模拟该接口。Prisma2 和 Air 的 JavaLauncher.m 在配置层默认关掉 MG 的 DSA。上游 version.h Task166–169 记录相似症状，涉及 FSR 的环境与本次不同。Quartz 只在 MG 的 LWJGL 能力表过滤这一项，避免改写磁盘配置。MG 自身仍可报告 enableExtDirectStateAccess=true，核对客户端 GL_CAPS dsa=false 及实际启用扩展。

MG_BLIT 每个报告窗口统计常规颜色复制次数，抽样首个源、目标 FBO 和目标尺寸。first_draw=0 表示该次目标为默认帧缓冲，无法证明像素有效。若路径切换后仍黑屏，核对源和目标内容再决定是否保留本项。

## Q14E · 纹理缓冲区写入

Q14D 的 1.21.11、26.2、26.3 均有进世界和移动记录。26.4.1 加入世界同秒，CloudRenderer.prepare 调用 GlBuffer.Direct.map 抛出 Failed to map buffer。RenderPearl 的 DirectStateAccess.Emulated 使用 GlUtil.selectBufferBindTarget，Cloud UTB 的 usage 258 对应 GL_TEXTURE_BUFFER。崩溃栈不含实参，目标仍需探针确认。

Prisma2 的 MobileGlues-cpp/gl/buffer.cpp 中，borrowed_target_t 模拟纹理缓冲时通过 find_bound_buffer_by_target 取名字，但 binding_target_to_index 缺少 GL_TEXTURE_BUFFER，会返回空绑定。对照源码与发布二进制不保证完全一致。仅对 MG 跟踪该目标，在分配、局部更新、映射和解除映射时临时绑定至 GL_COPY_WRITE_BUFFER，通过 MG 获取并恢复原应用侧名字。原 glTexBuffer 视图、着色器、同步与其他后端不变。MG_MAP 记录窗口首个借用映射和失败，actual=0x8f37 且 ok=1 表示映射成功。若仍失败，检查实际 target 与栈，若映射成功但天空缺失，核查纹理视图刷新。

## Q14F · 地形暂存容量

Q14E 的 MG_MAP 显示 181818 字节映射成功。新异常为 Batching sections，StagingBuffer.tryAppend 向容量 0 的暂存区分配 3072 字节失败。26.4.1 的 GlHeuristics 查询 GL_MAX_TEXTURE_BUFFER_SIZE，SectionRenderDispatcher 用元素数乘以 RGBA32_UINT 的 16 字节，最大 64 MiB，同时决定地形暂存区和顶点堆大小。实际 GL 查询原值仍需真机确认。

MobileGlues-cpp/gl/buffer.cpp 使用宽度至多 8192 的二维纹理模拟纹理缓冲区，支持 R8I 和 RGBA32UI。MG 查询有效时原样返回，缺失或非正时，仅在 glTexBuffer 存在且最大纹理边长至少 8192 时采用与 ANGLE 路径相同的 1048576 元素预算，对应 8192 × 128 个纹素。只报告容量，不预分配内存。MG_TEXEL_LIMIT 记录原值与结果，MG_VIEW 每线程记录各类首次非空视图请求，不能据此推断画面正确。

下一步核对进世界、跑图、保存重进。若容量正常但地形缺失，优先核对复制写入后的视图刷新。通过后补测 26.4 和旧版回归，收尾时清点兼容改动及探针。

## Q14G · 地形增量上传

Q14F 已显示正常。MG_TEXEL_LIMIT 返回原值 0、模拟容量 1048576。移动 543 帧耗时 33.820 秒，平均 16.06 FPS，P95 为 139.5 ms，97 帧超过 100 ms。单窗口平均每帧最多 91.8 次局部上传，耗时 12.736 ms。CPU 计时不含全部异步 GPU 成本。JVM 最大堆 5456 MiB，年轻代回收后曾记录 501 MiB，低比例不能单独判断性能瓶颈。

MG 2.0.22 参考实现 gl/buffer.cpp 的 glBufferSubData 经 mg_tbo_refresh_if_backing 调用 mg_tbo_emulated_upload，已挂接的纹理可能每次小写入都重新分配、逐行上传整图。Q14G 保留视图创建，记录第 15 号纹理单元上的 RGBA32UI 视图。对完整行布局且对齐的修改，向 GLES 写原缓冲和对应纹素，拆成首行、中段和末行，恢复绑定。非默认解包布局、未识别视图等交还 MG。MG_DELTA 的 full_equiv_MiB 为按全图重传推算的等效量，并非硬件实测。检查 partial 命中与画面正确性后再判断收益。

## Q14H · 复用地形视图

Q14G 在 48.406 秒移动窗口内平均 16.05 FPS，P95 158.50 ms，134/777 帧超过 100 ms。全程 MG_DELTA 增量 0，回退 26291。入口已加载，旧计数无法区分回退原因。约 45 秒窗口仅 5.96 FPS、每帧 118 次上传，约 72 秒窗口恢复到 46.57 FPS、每帧 3.9 次上传。Java 当时曾提交 1312/5456 MiB，低占用本身不足以判定堆限制。

26.4.1 的 GlCommandEncoder 从 uniform 取 texture，从当前 slice 取 buffer，分别调用 glBindTexture 和 glTexBuffer。相同纹理名能对应多个缓冲区，旧表会清除前一个关联。MG 的 glTexBuffer 又会做整图快照。Q14H 放弃依赖外部纹理名，在首次视图请求时查询实际存储大小并为符合布局的缓冲区建立独立视图。局部更新暂存并恢复解包参数，COPY_WRITE 复制后下次使用重建，缓冲区删除时释放。上限 16 个视图，超限沿用 MG。观察 MG_HEAPS 的 reuse、rebuild、no_view、unsupported_size、capacity、invalid_range、unpack_restored。结合 MG_DELTA 与进程占用评估是否保留。
