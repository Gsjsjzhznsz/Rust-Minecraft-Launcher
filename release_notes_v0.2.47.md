# v0.2.47 · JRE 预载顺序根治：-javaagent（authlib-injector）SIGABRT

## 一、实机现象（MC 26.2 · jre25 · :game 进程）

v0.2.46 装机实测：5.6 节 libc++_shared.so 预载成功（252 第三根治生效，
APK quartz-jni 供养命中）、libjvm 装载成功、JNI_CreateJavaVM 启动，但 VM
初始化中止并 SIGABRT：

    Error occurred during initialization of VM
    Could not find agent library instrument on the library path, with error: dlopen failed: library "libinstrument.so" not found
    Module java.instrument may be missing from runtime image.

前置征兆（预载段 8 件全跳过）：libverify/libjava/libzip/libnet/libnio/
libawt/libawt_headless/libfontmanager 全线「library "libjvm.so"/"libjava.so"/
"libawt.so" not found: needed by … in namespace clns-7」。

## 二、根因两层（实包取证 + JDK 源码核对）

- **装载顺序反向（v0.2.45「依赖先行」假设被实机证伪）**：预载清单曾按
  「libjvm 引用 libjava/libverify 符号，RTLD_NOW 即时解析会失败」把
  verify/java/zip 排在 jvm 之前。实测 jre25 的 libjvm.so 零 JRE 侧未解析
  符号（仅 libc++_shared 在场时 RTLD_NOW 直接成功）；而 bionic 对 dlopen
  的 DT_NEEDED 是**强制即时解析**（RTLD_LAZY 只延迟 PLT 符号，不延迟依赖
  库），同命名空间按 soname 命中已装载 soinfo —— 被依赖者（libjvm/
  libjava）排在后面 = 前面的库全部断链，libjava 缺席进一步波及 VM 初始化期。
- **agent 装载链断**：-javaagent（authlib-injector 小皮肤验证）令 JVM 在
  VM 初始化期装载 libinstrument.so（java.instrument 代理库）。JDK 21/25
  jvmtiAgent.cpp `load_agent_from_relative_path` 先按 `$JAVA_HOME/lib`
  全路径 dlopen —— 文件在包内（tar 实证），但 DT_NEEDED
  [libc++_shared, libjava, libjli, libjvm, libz] 缺 libjava → 失败；回落
  裸名 dlopen（clns-7 搜索路径仅 nativeLibraryDir，jre25/lib 不在）→
  「not found」→ vm_exit SIGABRT。实测包内 java.instrument 模块齐备
  （lib/modules 含 Instrumentation 类）—— JRE 包无需重打包。

## 三、修复（game_bridge.rs 第 6 节）

- 预载清单重排「被依赖者先行」：jli → jvm → java → verify →
  instrument（新增）→ zip/net/nio/jimage → awt → awt_headless →
  freetype → fontmanager，逐级满足 DT_NEEDED；libinstrument 预载后 agent
  全路径（同路径句柄复用）/裸名（soname 命中）两路皆通；
- libinstrument 预载成功独立日志行（诊断锚点）；
- RTLD_LAZY 重试、大小/ELF ABI 自检、C++ 运行时缺失自动清理重下等失败
  分类诊断保留，注释同步修正。

## 四、JEP 486：Security Manager 选项裁剪（Java 25 VM init 拒启）

预载链打通后的下一层实机失败（launch-1796217074.log，26.2 + JRE25）:
libc++_shared/libinstrument 预载成功、JVM 动态库装载完成，VM 初始化仍
SIGABRT：

    Error occurred during initialization of VM
    java.lang.Error: A command line option has attempted to allow or enable the Security Manager. Enabling a Security Manager is not supported.
        at java.lang.System.initPhase3(java.base@25.0.5-internal/System.java:1970)

- 根因：game_bridge.rs 无条件追加 -Djava.security.manager=allow（为自研
  退出捕获 hook：QuartzExitManager checkExit 否决 System.exit 拿崩溃码）。
  JDK 24+（JEP 486）SecurityManager 整体移除，该选项在 VM 初始化
  （System.initPhase3）直接 java.lang.Error 拒启。该选项不在 lib.rs 打印
  的 plan.jvm_args 里（:game 侧 CreateJavaVM 前追加），launch 日志不可见。
- 修复：GameSpec 新增 major 字段随 spec 下发；SM 选项仅 Java<24 传入
  （17/21 默认 disallow，退出捕获 hook 仍需 allow），Java≥24 跳过选项并
  跳过 hook 安装（JEP 486 下 setSecurityManager 抛 UnsupportedOperationException，
  无 SM 可装；退出码经 :game 进程退出码 + binder death 路径上报主进程，
  功能不回退）。
- 崩溃分析：crash.rs 新增 jvm-init-security-manager 规则（Category::Java /
  Fatal），实机日志原文做回归用例（10 项 crash 测试全绿）——不再归为
  「未知错误 SIGABRT」。

## 五、iOS 真机 dev 支持（ui/vite.config.ts）

真机 `tauri ios dev --host` 报 `Failed to request http://localhost:5173/`
（localhost 在设备上解析为设备自身）。tauri-cli（mobile/mod.rs
use_network_address_for_dev_url）在 --host 时把 devUrl 的 localhost 换成
网络地址并向子进程注入 TAURI_DEV_HOST，vite 此前固定绑 localhost。按官方
模板补齐：`server.host = TAURI_DEV_HOST || false` + HMR ws 显式 host
（5174）+ watch 忽略 src-tauri。桌面 dev 不受影响。

## 验证

- 实包取证：jre25-arm64.tar.xz（sha256 52cf844d… 与线上 SHA256SUMS 一致）
  —— lib/libinstrument.so、libjli/libjimage/libfreetype 在包；readelf：
  libinstrument NEEDED=[libc++_shared,libjava,libjli,libjvm,libz,libdl,libc]、
  libjava NEEDED=[libc++_shared,libjvm,libdl,libc]、libverify 同构，与
  预载正序逐级吻合；
- JDK 源码核对（openjdk/jdk jdk-21-ga / jdk-25-ga jvmtiAgent.cpp）：agent
  先全路径后裸名，报错文案出处 vm_exit + missing_module_error_msg；
- game_bridge.rs rustfmt 解析通过（Android cfg 隔离，编译验证由
  android.yml 承担）；版本 0.2.46→0.2.47 四处同步（tauri.conf.json /
  src-tauri Cargo.toml / src-tauri Cargo.lock / gen/apple project.yml）；
- quartz-core crash 单元测试 10/10（含 JEP 486 实机日志回归用例）；
- 双 workflow YAML / tauri.conf.json JSON 语法校验通过。

## 下一步

- iOS M-i1：JRE pack 收编 + JLI_Launch 实装联调（IOS-ADAPTATION-PLAN）；
- 崩溃分析规则库补「Could not find agent library」→ java.instrument 家族
  规则（后续接线）。
