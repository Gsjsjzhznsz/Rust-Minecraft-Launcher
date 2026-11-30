# v0.2.38

竖屏恢复 + 沉浸安全区 + 渲染器切换修复 + 外置登录补全 + 联机修复 + 主页瘦身 + CI 提速（2026-11-30 用户十项裁定）：

## ① 竖屏恢复（「怎么用不了竖屏了」）

- 根因：Manifest 锁 `sensorLandscape`，实机永远无法竖持；v0.2.37 的竖屏布局本已可用，是方向锁把它挡死了。
- 修复：`sensorLandscape` → `fullSensor`，方向跟随物理旋转；游戏会话内仍 `ensureGameLandscape` / `setGameOrientationStatic` 锁横屏（游戏本身横屏设计），`hideGameSurfaceStatic` 退出游戏时回 `fullSensor`。

## ② 启动器沉浸：状态栏/导航栏隐藏（「为什么没有隐藏状态栏呀」）

- `applyImmersive` 常驻：onCreate、onWindowFocusChanged 自愈、游戏退出后三处兜底（HyperOS 手动亮栏后自动再隐藏）；游戏层沿用 v0.2.9 机制合并共用。下拉可正常唤出系统面板。

## ③ 挖孔/刘海安全区（「挖孔屏没有安全区」）

- 根因：Android WebView 里 `env(safe-area-inset-*)` 恒为 0，CSS 通道天然失效。
- 修复：decorView 挂 WindowInsetsListener，取 `systemBars ∪ displayCutout` 各边最大值，`evaluateJavascript` 注入 `--qz-safe-top/right/bottom/left`（WebView 就绪补发 + 1.5s/4s 双兜底）；UI 顶栏/底栏/Toast/横屏 Rail 第一列全部改 `var(--qz-safe-*, env())` 双通道——挖孔不再压住内容。

## ④ 渲染器切换修复（「怎么切换不了渲染器」）

- 实机日志 launch-1796045020：`QUARTZ_RENDERER_EGL_FAIL:eglGetDisplay 符号缺失` → 永远回退 MobileGlues。readelf 实证 libng_gl4es.so / libgl4es_114.so 均无 EGL 导出（ZL2 上游 NGGL4ESRenderer/GL4ESRenderer 同样不设 POJAVEXEC_EGL）。
- 修复：`egl_lib` 改系统 libEGL 特殊值（预检按裸名 dlopen 免存在性检查、启动路径不设 POJAVEXEC_EGL 走桥 load_api 空值兜底），POJAV_RENDERER 对齐 gl4es=opengles2 / nggl4es=opengles3。设置页选 gl4es / NG-GL4ES 不再被静默回退。

## ⑤ 外置登录补全（「外置登录用不了」）

- `login` 增 `prefer_profile` 按名选角色：多角色账号不再无解，UI 表单加角色名可选项。
- `launch_game` 启动前自动补装 authlib-injector agent：原流程依赖手动点「下载 agent」，漏点则 `-javaagent` 指向缺失 jar，JVM 直接起不来——现在填服务器 + 账号 + 密码即可登录并直接启动。

## ⑥ 联机修复（「怎么联机不行」）

- 根因：EasyTier 内核落在 `game_root=/storage/emulated/0`（FUSE 挂载 noexec），spawn 必 PermissionDenied。
- 修复：内核/日志迁 `runtime_dir()/multiplayer/`（data 目录可 exec，与 JVM pack 同通道）。联机页内核可下载且能启动。

## ⑦ Modrinth 详情提速（「模组等加载速度慢」）

- 详情页版本列表与项目描述改并行请求（原串行等待翻倍慢），配合 v0.2.37 条件等待 + MCIM 镜像，打开显著加快。

## ⑧ 主页瘦身（「主页信息杂乱空间没有应用好」）

- 皮肤区 96px 居中留白 +「原生层能力」占位文案压成一行（头像 + 账号类型徽标 + 停泊切换小钮，徽标可收缩省略号）；独立停泊占位行撤除；网格 hint 行撤除。
- 服务器卡 `window.prompt`（Android WebView 不弹 → 编辑静默失效）改行内输入；播放键走真实 `--quickPlayServer` 快速联机（launch 全链路透传，1.20+/26.x 门控，版本过老明确报错）。

## ⑨ CI 提速 + 无用构建剥离（「能不能加速ci。去除掉没有用的构建，把它分离出来」）

- android.yml 剥离 turnip/zink 渲染器构建与上传（运行时统一走 runtime-assets 预发行版，版本 Release 的 renderer zip 自 v0.2.37 起已无消费者）→ 新 renderers.yml 独立流水线（dispatch + 脚本变更触发，仅验证 + Artifact，不阻塞不写 Release）。
- 三级缓存（工具链 ~2GB / cargo target / gradle，key 绑定脚本与 lockfile）+ setup-node npm 缓存 + concurrency 按 ref 分组可取消。
- 本版修复首跑缓存 key 的 hashFiles 路径错误（run 46437780370：`src-tauri/tauri` 是普通文件非目录，字面路径不存在导致模板求值失败）。

## 版本

- 0.2.37 → 0.2.38（tauri.conf + Cargo 同步）。
- 验收：quartz-core 101 测试全绿 + core/bridge/ffi/cli check 绿 + build:demo 绿 + 走查 38 屏全绿零页面错误 + 竖屏 309x703 实拍（底栏贴底/卡片满宽/紧凑菜单）+ 主页横屏实拍（停泊钮/行内地址输入）。
