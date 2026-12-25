# Q7D · Quartz iOS 代码与链接边界

工作流使用 aarch64-apple-ios、Release、custom-protocol 和 --no-default-features。新架构只替换 iOS JVM 游戏后端。原默认构建仍启用 ios-rustmc，Android 保留自身依赖。常规 iOS 构建与新架构工作流的功能集合不同。

| 部分 | 归属与状态 |
|---|---|
| WebView | 展示前端。Tauri 的 Rust 宿主嵌入 UI 资源，注册命令并管理共享状态。 |
| quartz-core | 版本解析、账号、下载、实例和启动计划等通用业务。ios_install.rs 复用安装器和下载锁。 |
| quartz-rustmc | 独立引擎。新架构工作流关闭此依赖并从临时 Xcode 工程排除 QuartzRustMcUi.m。该构建不提供 RustMC 启动和引擎测速。 |
| Sunrise | 链接禁用接口，不构建引擎。 |
| quartz-bridge | 旧启动入口依赖其内存、JIT 诊断和显示桥。ios_bridge.rs 的 anchor 仍保留旧符号，不能把符号可见性视为新 C 接口的运行结果。 |
| QuartzJVM.c | 负责 JLI 参数所有权、classpath 拼装、一次启动和 Apple 重入。QuartzIosBridge.m 负责系统路径、UIKit、环境和 libjli 装载。 |
| QuartzRender.c / QuartzWindow.h | EGL、图形上下文、窗口状态和输入转换。当前复用已绑定的单个视图。 |
| QuartzGameInventory.m / QuartzFiles.h | Foundation 解析 JSON，C 校验路径与文件大小。文件大小检查不代表 SHA-1 校验通过。 |
| ios/q5/probe.c / ios/q6j | C JNI 读写本线程渲染状态，Java 提供游戏实际引用的 LWJGL 方法签名与回调对象。 |

后续将原有 launch_in_process 的计划接到 C 接口，替换旧内存和显示桥调用，移除 anchor 后再删除 quartz-bridge 依赖。当前用独立类加载器核验 Minecraft 入口，尚未执行游戏主方法。
