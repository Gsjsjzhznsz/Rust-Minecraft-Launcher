## Quartz iOS · Q6K

- 将 EGL 渲染、窗口状态、OpenGL 版本与 Core Profile 校验、输入事件解码移入 C，验证路径直接使用 UIKit 提供的 Metal 图层。
- 按系统版本与调试会话状态检查镜像代码缓存启动条件，增加连接重试与诊断信息。
- 提供与包内 JRE 17 配套的 StikDebug 脚本，基于 Amethyst-iOS f98c413 的 Universal JIT 和旧版映射回调生成。

当前为 iOS 运行时验证构建，包含 JRE 17 和 ANGLE。iOS 26 及以上需在 StikDebug 中为 Quartz 指定随附脚本并保持连接。完整游戏启动仍在开发中。
