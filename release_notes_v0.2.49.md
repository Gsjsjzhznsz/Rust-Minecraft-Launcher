# v0.2.49 · iOS M-i1「可启动」：iOS JRE pack 收编 + 启动链补全

回答上一版疑问：**ipa 4.8MB 不是包坏了** —— 它是 M-i0 地基口径：16MB 主二进制
（完整 quartz-core 启动器逻辑 + 内嵌全套 UI）压缩后的正常体积。真正缺的是
「游戏启动链」（对照 Android APK 34MB 打包了整套游戏桥/JNI 库）。本版按
docs/IOS-ADAPTATION-PLAN.md §5 M-i1 里程碑补全启动链。

## 一、iOS JRE pack 收编（runtime-assets 统一入口）

- 新增收编 4 个 iOS aarch64 OpenJDK 包（PojavLauncherTeam
  android-openjdk-build-multiarch 同源构建，与 Amethyst/Prisma
  assets.angelauramc.dev 分发字节一致）：
  - `jre8-ios-arm64-20260712-release.tar.xz`（27,531,764 B）
  - `jre17-ios-arm64-20260708-release.tar.xz`（21,921,500 B）
  - `jre21-ios-arm64-20260708-release.tar.xz`（24,063,052 B）
  - `jre25-ios-arm64-20260710-release.tar.xz`（24,420,952 B）
  - SHA256SUMS.txt 同步 6 行（4 新增 + 原 2 行）。
- 布局与 Android 同约定（tar 顶层 `./` 无包装目录）；差异在校验目标：
  iOS 沙盒 W^X 禁 exec，**不查 bin/java，查 libjli/libjvm dylib**
  （JDK9+ lib/libjli.dylib，JDK8 老布局 lib/jli/，libjvm 统一 lib/server/）。

## 二、启动链补全（quartz-core + 壳层 + ObjC 桥三方对齐）

1. **runtime 平台路由**（quartz-core/runtime.rs）：`spec_for_ios` 四版本收录 +
   `spec_available` 统一入口；`is_installed`/`verify_install`/`download_and_install`
   按平台分流（iOS = dylib 三要素，Android/桌面保持原 bin/java + libjvm.so）；
   此前 iOS 上 RUNTIME_MISSING 会错拿 Android 包且校验永不通过的断链已闭合。
2. **jres 根统一**：ios_bridge `jre_root_for` 回落分支改读
   `paths::runtime_dir()`（与 init_storage 注入的 `QUARTZ_JRES_ROOT` 双写同源）。
3. **ObjC 桥 dylib 候选路径**（QuartzIosBridge.m）：probe/launch 接受
   lib/ 与 lib/jli/ 两代 libjli 布局 + lib/server/（平铺兜底）libjvm ——
   jre8 老布局此前必报 -3「无可用 JRE」；`LD_LIBRARY_PATH` 补 lib/jli +
   lib/server 三级。
4. **stdout/stderr 重定向**：launch plan 新增 `log_file`，桥内 dup2 追加到
   `logs/launch-*.log`（UI 可读、app 陪葬后仍可取证 —— 同进程无崩溃隔离
   的 M-i1 取代项）；JVM 全量输出（含 hs_err 前置打印）落同一文件。
5. **preflight 注入桥探测**：`launch_preflight` 在 iOS 追加
   jit_state（0 无 JIT / 1 entitlement / 2 TrollStore）、jre_ready、
   device_model、os_version —— 启动页可直接引导。
6. **RUNTIME_MISSING 自动下载流打通**：iOS 启动缺运行时 → UI 触发
   `download_runtime` → 平台路由下载 iOS pack → 再启动（与 Android 同体验）。
7. **崩溃引擎 iOS 规则**：dyld 装载失败（Library not loaded / Symbol not
   found）+ Jetsam 内存终止（EXC_RESOURCE / JIT memory limit）两条 Fatal 规则。

## 三、边界（诚实声明）

- M-i1 验收 = **JVM 可装载启动 + 日志取证链**；游戏画面/输入（显示桥、
  渲染器、UIKit 触摸、SDL3 通路）按计划属 M-i2「可玩」，本版启动 MC 预期
  在 LWJGL natives/显示桥处停下（日志可定位），26.3+ SDL3 版本仍显式门控。
- 普通侧载无 increased-memory-limit entitlement，JVM 内存超限会被 Jetsam
  杀（崩溃规则已收录）；**TrollStore 渠道（tipa）自动提升内存上限**，验证
  请优先用 tipa。

## 四、验证

- quartz-core 125 单测全绿（新增 iOS pack 收录断言：文件名/字节大小/URL
  与 runtime-assets 上传件逐位对齐；ios_jli_paths/ios_jvm_paths 候选表）；
- cargo fmt + clippy 干净；
- CI：android.yml（tbL 作用域回归面）+ ios.yml（ios_bridge.rs/QuartzIosBridge.m
  aarch64-apple-ios 编译）双端流水线；UI/模拟器预览（ios-preview.yml）随同运行。

版本 0.2.48→0.2.49 四处同步（tauri.conf.json / src-tauri Cargo.toml+lock / project.yml）。
