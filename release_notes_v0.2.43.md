# v0.2.43 实机反馈修复（2026-12-01 用户实测 v0.2.42 九项反馈）

## 修复清单（用户原话 → 根因 → 修复）

### 1.「摇杆太大了」
- **根因（实锤，两层）**：① 经典模式 `JoystickView` 无 `onMeasure` 且 `WRAP_CONTENT`
  —— `View.getDefaultSize` 对 `AT_MOST` 返回 specSize，摇杆直接铺满整个内容区
  （1080p 横屏上环直径 ≈0.86×屏高，占屏 86%）；② JSON 布局默认 160 / FCL 预设
  180 / ZL2 预设 200 画布单位偏大，编辑器新建默认也是 160。
- **修复**：`JoystickView.onMeasure`（EXACTLY 用外部值 / AT_MOST 用 128dp 兜底）；
  经典模式显式 `LayoutParams(128dp)`；默认布局 160→128；FCL 预设 180→150、
  ZL2 预设 200→160；编辑器新建默认 160→128；roundtrip 测试同步 128。

### 2.「其他几个默认控件（Pojav/FCL/ZL2 预设）完全乱的」
- **根因（实锤）**：预设数据本身合法无重叠（Rust 校验全过），乱在 Android 渲染
  模型：`scale=min(contentW/1280, contentH/720)` 且统一左上角锚定 —— 20:9 横屏
  上 1280 画布按屏高缩放后只占屏宽 80%，右下动作簇/顶部右侧 Esc 整体飘离屏幕
  右缘；画布单位按物理像素换算（无密度），46 单位按钮在 1080p 上仅 69px
  （≈23dp），又小又难点。
- **修复**：`GameControls.kt` 渲染改三区锚定 —— 元素中心 <25% 画布宽贴左缘、
  >75% 贴右缘、中间区随画布水平居中；底部元素（y+h ≥85% 画布高）贴底缘、
  其余贴顶缘。尺寸缩放不变（保比例），最小尺寸改为 dp 兜底（26dp）。
  任意纵横比下边缘元素永远贴边，热栏/动作簇不再悬空。

### 3.「启动游戏之后调资源的过程中用户完全不知道在什么地方了」
- **根因**：启动期资产补全/LWJGL/渲染层下载进度全部降级为 `launch://log` 文本
  行（只有日志页可见）；主页无任何进度 UI；任务运行时顶栏任务胶囊反而隐藏。
- **修复**：Rust 新增 `launch://progress` 结构化阶段事件（stage/label/percent/
  detail），在 launch_game 全链路（准备启动→装配计划→补全资产→检查 LWJGL→
  检查渲染层/Turnip→启动游戏进程）与 ensure_assets_ready/ensure_lwjgl_pack/
  ensure_renderer 的下载转发器中发射；前端新增 `LaunchOverlay.svelte`
  （任何页面可见的底部悬浮卡：阶段名+总体进度条+字节明细，失败态常驻）；
  顶栏任务胶囊在启动阶段进行中保持可点。

### 4.「外置登录不能自己获取账号列表供用户选择吗，还有我完全使用不了」
- **根因（实锤，多层叠加）**：① store 写 `err.text` 而页面绑 `authlibForm.error`
  —— 一切登录失败完全静默（点登录无任何反应的直接原因）；② 多角色账号只会
  报错列名字，UI 无处可选；③ 必须手填完整 API 根（填根域名 404 且静默）；
  ④ http_client 只有连接超时，弱网登录可无限挂起；⑤ 无 busy 态、成功不关弹窗。
- **修复**：错误改写 `err.error`（一处改名让所有失败可见）；新增两步式登录 ——
  `authlib_profiles` 命令返回 `availableProfiles`，UI 出角色选择 chips 后带
  profile 登录；新增 `authlib_detect_server` 命令（GET / 元数据 +
  /api/yggdrasil 候选探测，根域名也能用，命中返回规范化 API 根 + 站点名）；
  authlib 专用客户端总超时 30s；登录按钮 busy 态 + 成功关弹窗 + 内置
  LittleSkin/MUA 皮肤站预设。

### 5.「为什么在下载完成之后资源缺失系统还要再下载一遍」
- **根因（实锤，一行代码）**：`instance.rs` 安装时把 `.minecraft` 当 assets 根
  （应为 `.minecraft/assets`）—— 资产对象全部下到 `.minecraft/objects/`，而
  校验/运行参数指向 `.minecraft/assets/objects/`，首次启动
  `count_missing_assets` 全量判缺失、把整个 assets 再下载一遍，误写目录成为
  永久垃圾。
- **修复**：安装路径改传 `assets_dir()`；新增 `cleanup_stale_asset_objects()`
  （assets/objects 与 .minecraft/objects 并存时清后者），挂在 count_missing_assets
  入口幂等执行。

### 6.「全局设置的内存设置无法正常使用」
- **根因（实锤，三层）**：① 设置页滑杆回填被 `jvmArgs !== ""` 门控 —— 没填过
  自定义 JVM 参数的用户（绝大多数）滑杆永远停在 1024，保存值不回显；②
  `build_plan_for` 里 `let _ = found;` 把实例记录丢弃 —— 实例级 memory_mb 恒
  被全局值覆盖；③ UI 滑杆上限 4096 与后端 8192 不一致，>4096 旧值显示溢出。
- **修复**：回填条件改 `settingsState.memory > 0` 即回填；build_plan_for 实例
  内存优先（`instance_memory.unwrap_or_else(get_memory_mb_inner)`）；滑杆上限
  8192 与后端对齐。

### 7.「mod 源的资源无法正常加载」
- **根因**：① CSP `img-src 'self' data:` 未含 `https:` —— WebView 内一切远程
  图片（画廊/图标兜底直连）被 CSP 拦截；② `proxy_icon` 白名单仅 5 个 CDN 域，
  其它图源一律 None，且返回 data URL 固定 `image/png` mime（jpg/webp 花图）；
  ③ http_client 无总超时，MCIM 镜像慢挂时搜索长时间转圈。
- **修复**：CSP 放开 `img-src https: blob:`；proxy_icon 放宽为任意 https 图源
  （仍限 2MB）+ Content-Type 透传；authlib/资源 API 走带总超时的专用客户端
  （弱网失败可见化）。

### 8.「联机系统不能像其他启动器一样在游戏里面有个菜单吗」+「游戏过程中悬浮球」
- **实现（对标 FCL MenuView / ZL2 GameBall）**：`GameControls` 内新增可拖拽
  悬浮球（42dp，右缘居中默认位，clamp 防越界）+ 弹出菜单：返回启动器 /
  键盘 / 截图（F2）/ 灵敏度 / 联机 / 收起。联机面板读
  `game_root/multiplayer-status.json`（Rust 在 status 查询/start/stop/5s 心跳
  刷新：running/peers/forwarded/localPort/error）展示组网状态与
  `127.0.0.1:<port>` 直连地址（一键复制）。同 Activity overlay 层实现，
  无需 SYSTEM_ALERT_WINDOW 权限。
- **配套（房客零配置）**：联机组网运行中且未指定服务器时启动自动注入
  `--quickPlayServer 127.0.0.1:<localPort>` —— 开启联机后点启动直接进房主世界
  （此前房客必须在游戏里手动「直接连接」）。

### 9.「扫描其他启动器的源码，给我们启动器添加其他启动器的全部功能或者寻找 bug」
- 已对 PojavLauncher / FCL / ZL2 三仓库做文件级扫描（codeload HEAD 快照），
  产出《其他启动器源码扫描：功能差距与可移植清单》（docs/OTHER-LAUNCHERS-SCAN.md），
  本版落地其 Top3：游戏内悬浮球+菜单、联机游戏内直达、内存/外置登录对齐
  （availableProfiles 角色选择 = ZL2 AuthServerHelper 同款语义）。

## 验证
- quartz-core 117 测试全绿（controls roundtrip 断言同步 128）
- 壳层 android target（aarch64，NDK r27c）check 绿；clippy 警告与基线持平
  （全部位于既有 game_bridge 等模块，新增代码零警告）
- cargo fmt --check 全绿
- svelte-check 0 错误（基线 6 → 0，净减 6；10 条既有 warn 不变）
- build:demo 绿（dist-demo 快照同步）

## 版本
0.2.42 → 0.2.43（tauri.conf.json + Cargo.toml + Cargo.lock 三处同步）
