# Quartz iOS · Q5b 单一运行库验证

路线与进度：保留 Quartz 共享 Rust 核心、WebView、Android。仅替换 iOS 游戏运行后端。Q1–4 双机图形路径通过，GLFW 符号 9/10。Q5 双机均在加载外部 libjli.dylib 时被系统拒绝签名，rc=-4，未调用 JVM。Q5b 验证包内运行库及 Java → JNI。之后 Q6 游戏类加载器和 LWJGL/GLFW，Q7 原版 1.20.1 主菜单，Q8 进世界保存读档，Q9 清理和回归。

只运行新架构工作流。Cargo 生成 iOS libapp.a，包含共享逻辑、Tauri 和仍在使用的 iOS 接口。Xcode 链接 C/Objective-C。只打包 [Quartz 发布的 iOS ARM64 JRE 17.0.20](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/tag/runtime-assets)，哈希见 bundle17.sh。无完整 JDK、其他 Java 版本、Sunrise 引擎、TIPA。探针只走包内 jres/jre17，不读取或删除旧下载目录。安装时需由签名工具一并重签嵌套动态库。CI 预签不保证真机接受。

## 一次测试

两台设备各覆盖安装 Quartz-Q5b-IPA，重签包含 jres/jre17、Frameworks 及应用根目录的动态库。开启 JIT，前台点击开始测试。无需下载或清数据。记录结果弹窗或退出时间。如应用退出，再打开选跳过。若已开 JIT 且 30 秒无反应，先取日志，若仍在提示等待 JIT，最长等 90 秒。

回传各自文件 App → Quartz 下 quartz-probe.log 的 SESSION Q5b 段和本轮 quartz-q5-jvm.log（若有，脱敏），附重签工具、JIT 方式、提示截图。旧 Q5 的 JVM 日志含异常二进制数据，不要再分享。Q5b 修正长日志写入长度，保留 Q5 Java 类及日志文件名。查看 runtime source=bundle、JLI LOAD_OK、JAVA_MAIN、JAVA_THREAD_OK、JAVA_ZIP_OK、JNI_OK、JAVA_DONE。返回码或退出本身不能证明成功。
