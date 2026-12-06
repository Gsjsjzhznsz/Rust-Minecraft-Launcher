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
   （`launchermeta.mojang.com/v1/products/java-runtime/<java_index_sha1>/all.json`）；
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

## 阶段二路线（移动端引擎进程内接线）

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
