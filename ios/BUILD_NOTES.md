## Quartz iOS · Q8E

- 移除按拴绳颜色声明改写的逻辑。参考 Amethyst 的版本转换，在游戏上下文编译并链接含插值、数组构造、动态索引、光照坐标运算及纹理访问的程序。优先选择 GLSL 330，仅在实测通过时回退至 150。输出驱动声明、选择结果及转换计数。
- 原版 1.20.1 的 LWJGL 类加载与 GLFW 签名审查失败时停止启动。构建时增加动态符号核验和 Xcode 耗时摘要。
- 增加 Linux Mesa 离线回归。仓库根目录运行 `python3 ios/tests/shader_matrix.py /path/to/1.20.1.jar`，从本地原版客户端展开内置导入，检查 89 组顶点及片元程序的编译与链接。此测试不验证 iOS 驱动、画面或资源包。

保留原版演示目录。请观察加载、菜单和世界渲染，保留 `quartz-probe.log`、`quartz-q8e-jvm.log`、游戏目录下的 `logs/latest.log` 与新增崩溃报告。
