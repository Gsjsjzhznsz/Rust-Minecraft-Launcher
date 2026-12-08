# Sunrise 26.3 完整集成（v0.2.63）

## 定位

Sunrise（github.com/sunrise-org/sunrise，Horizon 的接棒项目）是 **Minecraft Java
26.3 的完整 Rust 重写**：官方世界生成、原版协议联机、1.8–26.2 存档升级、无 Java
运行时、无 JIT。本版本把它完整引入 Quartz，作为 Rust 原生线（quartz-rustmc 之外）
的「真 26.3 引擎」——这也正面回答了此前的疑问：**接入 Sunrise 后，Rust MC 就是
MC 26.3**（年份版本号，无 "1." 前缀；`research-lock.json` 钉死
`minecraft.version = "26.3"`）。

## 仓库引入方式

- 完整仓库以 **git submodule** 形式 vendor 在 `third_party/sunrise`
  （上游默认分支 HEAD `8d520dc`，含 85 个 crate 与 4 个上游补丁 fork：
  `third_party/{wgpu-hal,naga,winit,libmimalloc-sys}`）。
- 克隆：`git clone --recurse-submodules`；已克隆的老仓库：
  `git submodule update --init --depth 1 third_party/sunrise`。

## 三段管线（quartz-core `crates/quartz-core/src/sunrise.rs`）

与官方 sunrise-launcher 的协议**字节级对齐**（其 `src/preparer.rs` 与
sunrise-prepare 的 usage 文本），UI 入口在 Rust MC 页「Sunrise 26.3」卡片：

1. **自动下载** `sunrise::ensure_store`（tauri 命令 `sunrise_download`）
   - 版本 JSON：`https://piston-meta.mojang.com/v1/packages/<manifest_sha1>/26.3.json`，
     sha1 三级校验（钉住 → accepted_manifest_sha1 → libraries 内容摘要），
     拒绝旧 lwjgl-freetype 安全替换前的 manifest；
   - client/server jar：research-lock `client_sha1/server_sha1` 钉住校验；
   - 资产索引 + 全部对象（含 ~380MB 音效）：
     `resources.download.minecraft.net/<h2>/<sha1>`；
   - libraries：复用 `meta::collect_library_tasks` 规则过滤；
   - 官方 launcher 目录布局落盘 `<game_root>/sunrise/minecraft/`，全程
     SHA-1 校验 + 断点续传 + 并发 8（复用 `download::DownloadTask`）。
2. **自动修补** `sunrise::prepare`（tauri 命令 `sunrise_prepare_run`）
   驱动官方 `sunrise-prepare` 二进制（CI 产物，放 `<game_root>/sunrise/bin/`，
   或 `QUARTZ_SUNRISE_PREPARE` 指定）按官方协议执行：
   `needs --json` → `--prepare --server-jar --minecraft-dir` → `sounds` →
   `missing-extras/--only extras` → `data-file` → `--check`；
   产物 `<game_root>/sunrise/.local/sunrise-client/26.3/`。
   exporter 需要 JDK 25（`java-runtime-epsilon`）：桌面/CI 用
   `sunrise_java_install` 从 Mojang 官方运行时索引自动拉取
   （`launchermeta.mojang.com/v1/products/java-runtime/2ec0cc96…/all.json`，
   路径段为 Mojang 历史资源键而非内容 sha1，索引会原地重签发）；
   移动端无 Mojang 运行时分发 → 明确报错，可在桌面修补后经文件夹导入同步
   `.local/sunrise-client/26.3`。
3. **启动** `sunrise::launch_command`（tauri 命令 `sunrise_launch`）
   官方 Launch API v0.1.1：`--resources <修补产物> --game-dir --home
   --width --height` + `SUNRISE_HOME`，二进制查找顺序
   `QUARTZ_SUNRISE_GAME` → `<game_root>/sunrise/bin/sunrise-game` → PATH。

## CI（沙盒内 `.github/` 受保护，以下改动以补丁交付）

补丁文件：`scripts/sunrise-ci.patch`，包含：

1. **ci.yml 触发分支修复（既有 bug）**：`branches: ain]` → `branches: [main]`
   —— 修复前 push 到 main 不会触发 CI；
2. 新增 job `sunrise-engine`：checkout 带 `submodules: recursive`，
   在 `third_party/sunrise` 工作区构建
   `cargo build --profile fast -p sunrise-game -p sunrise-prepare`
   （上游 fast profile：lto off + codegen-units 16，显著缩短链接时间），
   产物 + `research-lock.json` 以 artifact 上传，供桌面包捆绑
   `<game_root>/sunrise/bin/`。

应用：`git apply scripts/sunrise-ci.patch`。

## 许可证注意（务必知悉）

Sunrise 代码为 **PolyForm Shield + Sunrise Additional Terms**：
允许任意使用/ fork / 移植，但**衍生 fork 必须保持自由且公开**。当前集成以
submodule 引用上游 + 命令行驱动（进程隔离），未复制其代码进本仓库；若后续把
引擎静态链接进 App（阶段二），Quartz 的相应部分需按该条款开源。游戏资源与
prepared 产物全部由用户设备/CI 从 Mojang 官方源在本地生成，不经我们分发
（对齐上游「never commit or share them」）。

## 阶段二实施记录（移动端引擎进程内接线，本轮已落地）

1. **上游补丁**（`scripts/sunrise-embed.patch`，1924 行，应用后提交在
   submodule 分支 `quartz/embed-v1`；CI/本地构建从 `third_party/sunrise@HEAD
   8d520dc` 打入）：
   - `entry.rs`：`prepare_with_command`（显式传参替代 `env::args_os`；
     holder 租簿按桌面 OS gate，移动端无 holder 模块）；
   - `sunrise-client-render`：`SurfaceSource::{Window, External{make,size}}`
     贯穿设备搜索与渲染器 —— 宿主以 `MakeExternalSurface` 闭包提供
     `wgpu::Surface`（上游 crate 保持 `forbid(unsafe_code)`，unsafe 留宿主）；
     `backend_order` 补 iOS→Metal、Android→Vulkan,GL；present/HDR/帧生成各
     窗口使用点全部 Option 化；
   - `sunrise-client-gameplay`：`start_client_game` 接 `StartSurface::
     {Desktop, External}`（External 在宿主 surface 上建世界渲染器并解除
     headless 强制的 offscreen）；新增 `runtime/embed.rs` —— `ClientGame::
     embed_*` 合成输入（pointer/mouse/scroll/key/turn/focus/resized/close），
     走 `handle_window_event` + `InputOrigin::Agent` + `WindowId::dummy()`
     （headless 接受 dummy 事件，菜单与玩法映射复用原生路径）；
   - `sunrise-client`：`embed.rs` 钩子 —— `request_embedded` 挂号后，
     `run_with` 的 desktop 分支不再进 `run_event_loop` 而把 `ClientGame`
     停靠给宿主；`EmbeddedLoop` 复刻 67 行 headless 循环的步进/节流，
     `EmbeddedGame::{step, finish, pointer_move, ...}` 为宿主驱动面；
   - `sunrise-client-input`：arboard 剪贴板与 winit 布局/扫描码扩展按
     平台 gate（Android 无后端，游戏内拷贝历史兜底）；
   - `sunrise-game`：`main_embedded(args, builtins)`。
2. **宿主 crate** `crates/sunrise-embed`（独立 workspace：根 workspace 有
   quartz-rustmc 的 wgpu24/naga24，naga fork 30.0.1 的 [patch] 不能跨图共存）：
   引擎线程跑完整启动链（prepare → mod host → entry::start → run_with →
   停靠），冻结 C ABI（`sunrise_embed_{start,touch,scroll,key,turn,resize,
   focus,stop,status}`），触摸路由：主指针→鼠标、第二指→滚轮。
3. **iOS 接线**：`QuartzSunriseUi.m`（CAMetalLayer 画布；左半屏=鼠标、
   右半屏拖动=视角 apply_player_turn、第二指=滚轮）+ `src-tauri/
   sunrise_bridge.rs`（tauri 命令 `sunrise_embed_{launch,state,stop_cmd,key,
   turn,scroll,focus,log_path}`，仅 iOS；`libsunrise_embed.a` 由 ios.yml
   独立 cargo 调用产出，与 libapp.a 并列链接，project.yml 已挂）。
4. **后端**：iOS Metal / Android Vulkan（上游 `backend_order` 补分支）；
   `audio` feature 关闭（`--headless` 走 `Audio::silent`，cpal 不编入）；
   音频后续经平台 sound hook 接 AVAudioEngine/oboe。
5. **修补产物移动端方案**（v0.2.66 更新，2026-12-07 用户裁定 termux 方案）：
   **Android 设备端直接修补全链路已打通** —— ① APK jniLibs 内置
   `libsunrise_prepare.so`（CI 从 submodule 交叉编译，落位 nativeLibraryDir）+
   修补材料包 `libsunrise_kit.tar.xz`（research-lock + parity 源，首修前解包
   到 sunrise/）；② JDK 25 运行时下载 Termux openjdk-25 deb（bionic aarch64
   含 javac，targetSdk 28 放行 exec，与 Termux 同款方案）；③ quartz-core
   `termux_jdk.rs` 负责 deb 下载（sha256 钉住 + TUNA 镜像回退）与解包安装。
   iOS 沙盒禁 exec 未签名二进制，仍走桌面/CI 修补后把
   `<game_root>/sunrise/.local/sunrise-client/` 同步到设备 `sunrise/import/`
   （文件 App / adb），tauri 命令 `sunrise_import_prepared` 校验清单后递归
   并入正式目录（已有文件跳过，重传只补缺口）。

   v0.2.66 追加（2026-12-08）：① 壳层「⚡ 一键完成」编排
   （ensure_store → 已修补即完成 → CI 预构建产物下载导入 → 回退设备端
   修补并自动补装 JDK），Android 主走预构建产物、JDK 为备用；CI 修补产物
   `sunrise-prepared-26.3.tar.xz` 发布于 release `runtime-assets`（ghfast
   镜像可达）。② 修补材料落位根治：上游 sunrise-prepare 一切入库
   （needs/prepare）都要求 `--root` 下有 research-lock.json 与 parity
   exporter 源 —— 此前只有 Android kit 解包分支放位，CI 腿 needs 退出
   码 1；现 `ensure_prepare_kit` 非 Android 分支按
   `QUARTZ_SUNRISE_KIT_SRC` → `<game_root>/../third_party/sunrise` →
   编译期 dev 树顺序幂等落位（lock sha1 变化即重落），CLI/壳层/一键全链
   复用；查询类子命令失败时 stderr 尾部进错误信息，不再吞输出。

   v0.2.67 追加（2026-12-08）：① CI run 48012557980 实锤根修 —— quartz
   `prepare()` 拼参时 `--prepare` 旗标自首版起从未传给上游（日志文案却
   声称传了），上游 Options.import=false 跳过 import 直接 verify()，必报
   「manifest.json is missing: prepare with --prepare first」；现补上，
   sunrise-prepared 腿的 store(5217) → Mojang JDK(8 秒) → needs → prepare
   全链有望首绿。② iOS「在线下载 JRE」重新开放：崩溃根因是「下载的
   Mach-O 无签名」而非下载本身 —— ios.yml 把 ldid 伪签后的 jres 打包上传
   release（`jre<major>-ios-arm64-presigned.tar.xz`，与上游原始包同布局），
   runtime.rs 新 `spec_for_ios_presigned` 下载链 + 解包后逐 Mach-O 验
   LC_CODE_SIGNATURE（thin/FAT 双封装，FAT 全 slice 必须带签），缺签即
   回滚报错；TrollStore 渠道 ad-hoc 伪签即可 dlopen，AltStore/SideStore
   仍走随包内置（运行期无重签，团队签名校验过不去）。③ 本地导入 JRE
   （Pojav 式）：`import_local_pack` 支持 tar.xz/zip，release 元文件
   JAVA_VERSION 优先、文件名 jre<major> 兜底自动识别版本，同签名校验；
   tauri 命令 `runtime_import_pack` 缺省扫 `<game_root>/jre-import/`
   取最新包，UI「设置 → Java 管理 → 导入」。④ iOS 构建分卷 zip：
   ipa/tipa 同时拆两卷 `.zip.001/.002`（split 纯切割，cat/copy /b 合并
   逐字节还原），单文件版保留；附带《iOS-下载合并说明.txt》。⑤ ios.yml
   JRE 下载补 直连→ghfast→gh-proxy×3 重试（run 48012557960 runner DNS
   瞬断一击即死的实锤）。
6. **CI**：ci.yml 含 sunrise-prepared 腿（官方 sunrise-prepare 全量修补
   → release `runtime-assets`，移动端一键获取）与壳层 host check 腿
   （linux cargo check 壳层，编译回归不再漏到三端构建腿）；ios.yml
   （submodules: recursive + 引擎宿主 aarch64-apple-ios 构建
   → Externals）；android.yml（submodules + 移动端修补三件套）。
7. **验证**：`cargo check` 通过 —— 宿主 crate host + aarch64-linux-android
   全链（含 winit/android-native-activity、psm/stacker 交叉编译）；上游
   desktop（client 与 no-client 两配置）回归干净；iOS 目标因沙盒无 Apple
   SDK 由 CI macos runner 验证。
8. **许可证**：PolyForm Shield 要求衍生 fork 保持自由公开 —— 补丁文件
   公开在本仓库（GPL-3.0 主仓）与 submodule 分支；静态链接后 Quartz 相应
   部分继续遵守该条款（本文件即公开说明）。

遗留（下一轮）：音频桥接（AVAudioEngine/oboe）、Android NativeActivity/
Surface 运行时接线、多指手势增强、引擎日志 UI 展示（sunrise/home/logs）。

## 阶段二路线（原始规划，已按上面实施）

1. 给上游打两个小补丁（fork 保持开放，符合许可证）：
   `entry.rs` 增加 `prepare_with_command`（显式传参替代 `env::args_os`）；
   `renderer_construction.rs`/`surface_lifecycle.rs` 接受外部
   `wgpu::SurfaceTarget`（iOS CAMetalLayer / Android Surface）。
2. 事件循环：复刻上游 67 行 headless 循环 —— 实现引擎的 `EventLoopCtl`
   trait，逐帧 `idle()`；触屏合成 winit 事件（`CursorMoved/MouseInput/
   MouseWheel`，`DeviceId::dummy()` + `InputOrigin::Agent`；按键走
   `dispatch_screen_key`）。
3. 后端 feature：Android 开 Vulkan、iOS 开 Metal；`audio` feature 关闭
   （cpal 无移动端 host），音频后续经平台 sound hook 接 oboe/AVAudioEngine。
4. CI：android.yml/ios.yml 增加引擎腿（aarch64 交叉构建 + 二进制随包）。
