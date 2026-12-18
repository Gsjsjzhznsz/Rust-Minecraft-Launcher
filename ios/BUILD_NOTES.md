## Quartz iOS · Q11A

- 设置 → Java 管理 → 扫描并选择 Java。默认内置 Java 17，可为下一次启动选择已解压的 iOS arm64 Java 17、21 或 25。仅使用可信来源。尚未验证全部运行时。
- C 检查目录、版本、动态库平台和签名结构。启动时重新检查目录，记录 JLI 加载结果和实际 Java 版本、路径匹配情况。外部 JLI 加载失败时单独诊断 JVM，保留系统签名检查。
- 撤销输入法拼音预览，保留候选上屏、Keyboard 开关、布局保存及 Q10F-r2 脚本。游戏和渲染配置不变。

在「文件」中将运行时解压为 Quartz 启动器目录下的 java_runtimes/名称/release 和 java_runtimes/名称/lib。先试同源 Java 17。选择后从首页正常启动原版 1.20.1，记录是否进入世界。失败后重启验证内置 Java 17。回传 quartz-probe.log、quartz-q11a-jvm.log、同次 quartz-latest.log 和可用的系统崩溃报告。
