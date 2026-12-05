# Quartz v0.2.62 —— Rust MC 停止失效根修 + iOS Java 版签名闪退根修

## 一、Rust MC「无法停止、无法再启动」根修（真机复盘）

真机现象：Rust MC 状态卡冻结在「运行中 / metal / 0 FPS / 区块 0」，连点
「停止」九次全部只弹「已请求停止」，启动按钮根本不出现 —— 既停不掉，
也重启不了。四个叠加根因，本版逐一根修：

### 1. engine-status.json 陈旧态永不自愈（直接根因）

`engine-status.json` 是 UI 轮询的唯一事实源，但引擎线程卡死或进程被杀后
文件永远停在 `"running"`：

- UI 永远显示「运行中」→ 启动按钮不渲染（渲染的是停止按钮）→ **无法再启动**；
- 每次点「停止」：引擎槽位为空（新进程）→ 停止命令空转返回成功 →
  toast 弹了无数遍，状态纹丝不动 → **无法停止**。

修复（rustmc_bridge.rs）：读状态时做陈旧检测 —— `running/initing` 但
文件 mtime 超过 6 秒未被续写（引擎心跳节拍 ≤1s）即判定引擎已死/被杀/
卡死，直接按 `stopped` 上报。崩溃、强杀、卡死三类场景全部自动恢复。

### 2. 停止链路无界 join + 主线程自死锁（结构性根因）

- `rustmc_ios_stop()` 对引擎线程无界 `join()`：引擎一旦卡在不可中断的
  系统调用里（见第 3 条），调用方被永久拖死；
- `rustmc_stop` 原是同步 Tauri 命令 —— Tauri v2 同步命令在 iOS 主线程
  内联执行（WKScriptMessageHandler 回调线程，源码实证），而摘画布又要
  `dispatch_sync` 主队列：主线程等引擎线程、引擎线程等主队列 = 自死锁。

修复：① `rustmc_ios_stop()` 改有界等待（轮询 alive 3 秒，超时返回 rc=2
并孤儿化卡死线程）；② `rustmc_stop` 改 async + spawn_blocking，彻底移出
主线程；③ 孤儿化场景由壳层兜底：强制把 engine-status.json 复位为
`stopped` + 照常摘画布 —— UI 立即解锁，可再启动；孤儿线程日后若从卡点
返回，看到 stop 标记自行退出，无害。

### 3. 锁屏/后台 drawable 饥饿（引擎卡死根因）

锁屏或切后台时 CAMetalLayer 停止回收 drawable，`get_current_texture` 的
nextDrawable 请求永久阻塞 —— 引擎线程就此冻结，状态卡定格在「运行中 /
metal / 0 FPS / 区块 0」（首帧状态写入后无任何后续落盘），与真机截图
完全吻合。

修复（engine.rs + QuartzRustMcUi.m）：

- 新增 ObjC 导出 `quartz_rustmc_ui_active()`（applicationState 主线程内联
  读取）；引擎主循环不活跃时暂停绘制轮询（不再请求 drawable），每秒续写
  running 心跳，解锁自动恢复；
- 画布失联护栏：`ui_size` 读不到画布（被摘/窗口重建）即跳出主循环正常
  停机，不再对已摘除的 layer 取帧；
- 慢启动心跳：initing 等待环每 500ms 续写一次状态，陈旧检测不会把慢启动
  误判为停止。

### 4. 启动链路自愈

`ios_launch` 遇「引擎已在运行」（rc=1，僵尸句柄/陈旧态漏网）自动补一次
有界停止 + 状态复位 + 重建画布后重试启动 —— 用户不需要「先停止再启动」
两步走。

## 二、iOS Java 版启动直接闪退根修（AMFI 签名）

### 1. JRE dylib 从未签名（tipa 渠道全裸奔）

v0.2.59 虽把 jre17/21 内置进 ipa/tipa 的 `<bundle>/jres/`，但 CI 从未对
jres 内任何 Mach-O 跑过签名 —— tipa 渠道只 ldid 伪签主二进制，libjli /
libjvm 等全部裸奔，`dlopen` 即被 AMFI 拒绝（`code signature invalid`），
Java 版启动直接闪退。

修复（ios.yml）：解包 JRE 后按 Mach-O magic（不按扩展名，bin 下还有无
后缀可执行）逐个 `ldid -S` 伪签，签名数量 < 40 直接判构建失败；伪签可被
侧载重签（AltStore/SideStore/LiveContainer）覆盖，TrollStore 渠道伪签即
合法。

### 2. jre8/25 内置补齐（MC 26.x 直接受益）

此前仅 jre17/21 内置，jre8/25 走运行期下载 —— 但运行期下载的 dylib 落在
沙盒 Documents，任何渠道都不会重签 .app 外的文件 → **下载完成 = 装上必
崩**。MC 26.x 需要 Java 25，iOS 上选中即闪退，正是本次报障的直接路径。

修复：jre8 / jre25 一并随包内置（四版本全收录，ipа/tipa 同步）；同时
runtime.rs iOS 下载链封死 —— bundle 未命中的版本明确报错「请更新 App」，
不再静默产出一个必崩的运行时。

### 3. 版本号漂移修复

project.yml / src-tauri Cargo.toml 硬编码 0.2.59，与 tauri.conf.json 漂移
—— Info.plist 版本不跟随。本版三处统一 0.2.62。

## 三、Android Java 版闪退：Mali 驱动崩溃规则入库

实机日志（MC 26.2 + Java 25 + MobileGL Direct-Vulkan）：SIGSEGV in
`mali-mem-purge`（Mali-G610 @ driver 32.1.0 内存回收线程）+ FORTIFY
「对已销毁互斥量加锁」。定性为 ARM Mali Vulkan 驱动已知缺陷，与游戏
本体/JVM 无关。

崩溃分析规则库新增 `renderer-mali-driver-crash`：命中后给出明确处置
（设置→环境→渲染层 换 gl4es 绕开 Vulkan 驱动路径，或 MobileGlues 关闭
Direct 后端）。

## 四、验证

- `cargo fmt --check` / `cargo clippy --workspace --all-targets -- -D warnings` / 全仓单测（8 + 136 + 56 全绿）；
- `cargo check -p quartz-rustmc --target aarch64-apple-ios / aarch64-linux-android` 通过；
- iOS Java 全链路（内置 8/17/21/25 → jres 全量伪签 → tipa 主二进制
  entitlements 注入）在 CI 打包步内逐步断言（锚点文件 + 伪签数量双重
  校验，缺一即 fail）。
