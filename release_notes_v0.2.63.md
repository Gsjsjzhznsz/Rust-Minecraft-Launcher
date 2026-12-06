# v0.2.63 — Sunrise 26.3 完整集成（自动下载游戏 + 自动修补）

## 核心：完整引入 Sunrise 引擎仓库

- 完整仓库以 git submodule vendor 至 `third_party/sunrise`（上游默认分支
  `8d520dc`，85 crate + 4 个上游补丁 fork）。Sunrise 是 Minecraft Java
  **26.3** 的完整 Rust 重写（Horizon 接棒项目）——接入后 Rust 原生线即为
  真 26.3：官方世界生成、原版协议联机、1.8–26.2 存档升级、无 JVM、无 JIT。
- 新增 `quartz-core::sunrise` 模块，与官方 sunrise-launcher 管线字节级对齐：
  1. **自动下载**：research-lock 钉住的 26.3 版本 JSON（piston-meta，sha1
     三级校验，拒绝安全修复前的旧 manifest）→ client/server jar（sha1
     钉住）→ 资产索引 + 全部对象（含 ~380MB 音效）→ libraries；
     官方 launcher 目录布局落盘，SHA-1 全程校验 + 断点续传 + 并发 8。
  2. **自动修补**：驱动官方 `sunrise-prepare`（needs → prepare → sounds →
     extras → data-file → check），产物 `.local/sunrise-client/26.3/`；
     exporter 所需 JDK 25（java-runtime-epsilon）可从 Mojang 官方运行时
     索引自动拉取（桌面/CI）；移动端明确报错并支持桌面修补后文件夹导入。
  3. **启动**：官方 Launch API v0.1.1 装配（--resources/--game-dir/--home/
     --width/--height + SUNRISE_HOME）。

## UI

- Rust MC 页新增「Sunrise 26.3 · 完整引擎」卡片：下载/修补/补装 JDK/启动
  四步按钮，实时状态徽章（资产 x/y、jar 就绪、修补 stamp 版本）、修补日志
  尾随（`sunrise://log`）与进度事件（`sunrise://progress`）。

## CI

- `scripts/sunrise-ci.patch`：修复 ci.yml 触发分支既有 bug（`ain]` →
  `[main]`，此前 push main 不触发 CI）+ 新增 `sunrise-engine` job
  （submodule 构建 sunrise-game / sunrise-prepare，artifact 随包）。
  应用：`git apply scripts/sunrise-ci.patch`（沙盒内 `.github/` 受保护）。

## 文档

- `docs/SUNRISE.md`：集成架构、许可证注意（PolyForm Shield：衍生 fork 须
  保持自由公开）、移动端引擎进程内接线的阶段二路线。
