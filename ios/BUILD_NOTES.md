## Quartz iOS · Q10B-02

- 修正三指长按手势的 UIKit 属性，排除摇杆及按钮触点。三指长按空白画面可切换布局，移动、跳跃与转向同时操作时不应弹出菜单。
- 移植 Amethyst 自定义触控组件、抽屉、摇杆、布局编辑器、撤销与 JSON 文件列表。首次启动在 controlmap 生成 default.json 和 classic-2.2.json。保留用户已有的同名文件。
- 摇杆按单独触点处理，C 计算八方向和按键变化，松手、取消、失焦及菜单切换释放按键。诊断日志限量记录方向与移动键事件。
- 复用共享宿主缓存，Rust 工具链准备与原生及 Java 测试并行，Xcode 构建失败时提取错误行。

从主页横屏启动原版 1.20.1，进入世界。沿正上方推摇杆、转斜向、回中，再边走边转视角和跳跃。Runtime Menu 或三指长按打开布局菜单。切换 classic-2.2.json 测试方向键，三指长按切回。Edit controls 中长按空白处可加载、另存或退出。保留 quartz-probe.log、quartz-q10b-jvm.log、quartz-latest.log 和截图。
