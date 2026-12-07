# v0.2.66 — 启动器全事件日志 + 自动清理 + 数百并发下载引擎

## 背景（用户反馈原话）

- 「日志不应该只记录游戏日志。应该是启动器每一个事件都要记录，还有记得
  添加自动清理。」
- 「各种资源下载太慢了，包括 rustmc，其他启动器都是几百并发的，不信你
  看看。」

两条都实锤：旧并发口径（CPU 核数 4–16、手动上限 64）远低于 HMCL/PCL/FCL
主流启动器的数百并发量级；旧日志只在游戏启动流程写一个 launch 文件，
安装/登录/设置/下载全程无迹可寻，且 game-*.log 无限累积从不清理。

## 核心 1：启动器全事件日志（quartz-core::eventlog，新模块）

- **每一个事件都记录**，与游戏日志（game-\*.log）彻底分离，统一落
  `<游戏根>/logs/launcher-YYYYMMDD.log`：
  - `APP`：启动器启动（版本/OS/架构）、事件日志系统就绪、自动清理结果；
  - `AUTH`：离线/微软/authlib 登录开始-成功-失败、账号删除（密码不落盘）；
  - `SET`：每一次设置保存（字段级摘要，敏感值只报存在性）；
  - `INST`：原版版本/加载器（Fabric/Quilt/Forge/NeoForge/OptiFine）安装
    开始-完成-失败；
  - `DL`：下载计划开始（任务数/总字节/并发档）、**每个任务**完成/跳过/
    失败、大文件分片进度、镜像回退（候选源失败 WARN / 命中候选）；
  - `LAUNCH`：游戏启动流程全事件（qlog_emit 桥接，stdout 游戏输出不重复
    记录——已有独立 game-\*.log 全量落盘）。
- 行格式 `[YYYY-MM-DD HH:MM:SS] [LEVEL] [CAT] 消息`；unix 用
  localtime_r 本地时区，其余平台 UTC 手算 civil-from-days。
- 绝不 panic、绝不阻塞：写失败静默、全局 Mutex、惰性初始化（早期命令/
  测试也能落盘）。

## 核心 2：日志自动清理（用户点名）

- 触发时机：启动时后台线程 + 每次跨天写入。
- 三重策略：
  1. 按天数：launcher-\*/game-\*/launch-\* 三类日志超过保留天数即删
     （新增设置 `log_retention_days`，默认 14 天，夹在 3..=90）；
  2. 按总量：日志目录总量超 200MB 从旧到新删（防海量 game-\*.log 塞满
     分区——此前正是「塞满分区→闪退」循环的帮凶之一）；
  3. 活跃文件永不删除；清理动作本身也入事件日志（删了几个/释放多少）。
- 单文件超 10MB 自动切序号（launcher-YYYYMMDD.N.log）。

## 核心 3：数百并发下载引擎（用户点名「几百并发」）

- **并发档位重定义**（settings::effective_download_concurrency）：
  - 自动：核数 × 16，夹在 **64..=256**（8 核机 → 128，16 核+ → 256）；
  - 手动：上限 64 → **1024**，UI 档位改为 64/128/256/512/1024 线程
    （与主流启动器 assets 下载数百并发同量级）。
- **大文件 Range 分片并发**（download.rs）：>8MB 且 size 已知的任务先走
  0-0 探针探测 206 支持 → 预分配 → 2–8MB/片、至多 64 片、片间 32 并发、
  每片独立重试 3 次 → 整体流式 SHA 校验后原子改名；分片不可用自动回退
  候选链整流（client.jar / JRE 包 / rustmc JDK 包全部受益）。
- **全链路流式落盘**：旧实现整文件读进内存（高并发 × 25MB = OOM 风险），
  新实现下载/校验/复制全程分块流式（内存 O(1)），数百并发内存安全。
- 连接池调优（meta::http_client）：pool_max_idle_per_host(256)、
  TCP_NODELAY、keepalive 60s——高并发小文件（assets）复用连接。
- 生效范围：原版安装（assets/libraries/client）、Java 运行时、LWJGL、
  渲染层、**rustmc（Sunrise 26.3 官方管线 ensure_store + JDK manifest，
  原先钉死 8 并发）**、事件通道 64 → 1024（高并发不背压）。
- 事件日志同步埋点：下载计划开始/结束汇总、每任务完成/跳过/失败、分片
  进度、镜像回退——慢在哪、败在哪，日志里逐条可查。

## 其他

- 设置页下载线程 UI：chips [0/4/8/16/24/32] → [0/64/128/256/512/1024]，
  文案更新（自动档最高 256 并发）。
- 版本号 0.2.64 → 0.2.66（tauri.conf.json + shell Cargo.toml）。

## 验证

- `cargo test -p quartz-core`：146 通过（新增 eventlog 3 项：civil 锚点 /
  写入往返 / 清理只删过期不删活跃文件；download 既有断点/哈希测试全过）。
- `cargo clippy -p quartz-core --all-targets -- -D warnings` 干净；
  `cargo fmt --all` 干净。
