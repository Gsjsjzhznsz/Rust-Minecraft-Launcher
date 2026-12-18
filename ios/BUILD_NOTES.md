## Quartz iOS · Q11D

- 外部 Java 运行时（Documents/java_runtimes/jre17 等）在启动 JLI 前安装 Amethyst 的 dyld library-validation 绕过：挂接 dyld_fcntl（F_CHECK_LV / F_ADDFILESIGS_RETURN）与 dyld_mmap，并在 dyld 页上写入跳转。JRE 仍由用户下载，IPA 不含 JRE。
- 本版启用 Amethyst 的 iOS 18 direct 页改写路径；iOS 26+ mirrored / 硬件断点路径需要额外的 JIT 脚本命令和常驻调试会话，本版不启用，遇到 mirror 模式会明确报错。两条路径都要求 StikDebug/JIT 调试会话，公开 App Store 签名环境不支持。
- 启动日志新增 Q11D dyld validation bypass 行、JIT flags 和尝试结果；失败时仍保留 JLI 签名错误诊断。脚本沿用 Quartz-JRE17-Q10F-r2.js。

覆盖安装后在设置 → Java 管理安装/选择 Java 17，启动原版 1.20.1。测试后提供 quartz-probe.log、quartz-q11d-jvm.log 和本次 quartz-latest.log。先在 iPad Air M3 / iPadOS 18.3.2 验证；iOS 26+ 的外部 JRE 留待 Q11E。

Q11D 不改变渲染器、游戏版本、Java 选择或打包内容；仅修改 JLI 前的外部库加载路径。若仍报 code signature / Team ID，查看 quartz-probe.log 中 Q11D JIT flags 与 dyld bypass 结果，以及系统日志中的 DyldLVBypass 行。
