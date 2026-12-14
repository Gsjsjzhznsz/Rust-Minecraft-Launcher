# 新架构 Q2 · Quartz 窗口测试

Q1b 全新安装，两机各两次离屏红色读回成功，启动时 GLFW 0/10。没有 Java 启动记录。此轮不补假符号。

从 Quartz 基线 2fc6d01 的新架构分支继续。仅修改 ios/q2/build.txt 中的构建编号并随代码推送即可触发一次。独立工作流 new-architecture.yml，固定关闭 Sunrise 引擎、TIPA 和内置 Java。产物 Quartz-Q2-IPA。

## 真机清单

1. iPad Air M3 18.3.2 和 iPhone 18 Pro Max 27.0.1 各安装同一 IPA 一次，保留 Frameworks 并重签。无需清数据、登录、Java、JIT 或游戏。
2. 冷启动后前台停留 12 秒，不切后台。约两秒后观察中央深蓝方块内青色三角形是否旋转，数秒后是否消失，Quartz 能否操作。
3. 各取文件 App → Quartz → quartz-probe.log 最新 SESSION Q2，标注设备、安装工具和上述现象。若卡住或闪退附截图或时间。无需重复安装。

## 判读与来源

[Amethyst f98c413](https://github.com/AngelAuraMC/Amethyst-iOS/tree/f98c4133c72d39e06ceac42b57cc4477c52105fc/Natives) 的 resources/Frameworks 下 libEGL、libGLESv2 按 angle.sha256 校验。参照 ctxbridges/gl_bridge.m 的窗口配置，直接加载两库，使用独立 CAMetalLayer 和 ES 3 上下文。主线程挂载，工作线程建面、绘制、交换、释放。日志保留 Q1b 检查。

ANGLE loaded 后看 EGL、GL 版本与尺寸。DRAW 0 和 89 核对中心及角落，SWAP 90/90 表示调用成功，实际可见性以观察为准。ANGLE end 表示清理完成。若缺阶段看最后一行和错误码。未经过 tinygl4angle、桌面 GL 3.2、GLFW、LWJGL 或 JVM，不能推断 MC 可启动。
