# Quartz v0.2.42

实机 v0.2.41 反馈 15 项修复/功能（virgl、CF 排序、启动横幅、控制入口、摇杆、预设库、版本识别、版本隔离、胶囊导航、下载收敛、模组页三问题、kw 竖屏、多线程下载、皮肤）。

## 修复

1. **VirGL 无法使用**（launch-1796129407 实机日志）：`Failed to setup socket.: No such file or directory` → vtest 服务端 bind 失败 → Mesa virpipe 客户端 `lost connection to rendering server` → SIGABRT。根因两层：① `VTEST_SOCKET_NAME` 落 `game_root/cache/`，目录从未创建（ENOENT）；② `/storage/emulated/0`（FUSE）不支持 unix socket。修复：socket 迁到应用私有内部存储 `runtime_dir/virgl/.virgl_test`（内部目录可 bind，与联机内核 mp_dir 同址语义），launch_env 应用处 + 桥内 virgl_init 双重 `create_dir_all` 兜底；init 后轮询 socket 就绪（最多 2s），未就绪直接报明确启动错误（无回退策略，不再让游戏随后 native 崩溃）。
2. **CF 源排序模式异常**：CurseForge 搜索缺 `sortOrder=1`（降序）——镜像/官方缺省按升序返回，「最新发布/最近更新/下载量」全部变成最旧优先（MCIM 实证 sortField=3 无 sortOrder 返回 2019 年条目）。补显式降序。
3. **一打开 APP 上面的异常 log**：`boot()` 自动弹 DiagBanner（上次崩溃+日志尾+存储告警）改为静默只刷可用空间；诊断内容改日志页「启动诊断」按钮手动查看（用户裁定）。
4. **设置有 2 个控制**：删除「控制」占位卡（纯说明文案），控制唯一入口 =「控制管理」。
5. **控制修改竖屏挤压**：控制编辑器窄窗（≤720px）改纵向堆叠（画布全宽、属性面板在下），横屏不变。
6. **kw 渲染器竖屏一行一字**：渲染器行原单行 flex（名称 110px + 说明 + 徽标 + 按钮）窄屏挤爆逐字换行；改两行式卡（名称+徽标行 / 说明行 / 操作行），任意宽度不逐字换行。
7. **模组页图片异常**：WebView 直连 forgecdn/Cloudflare 不稳。新增 `proxy_icon` 后端代理命令（宿主白名单 + 8s 超时 + data URL），UI `resolveIcon` 渲染期零写入（Svelte 5 `state_unsafe_mutation` 修复——渲染路径只读缓存，代理请求经 setTimeout(0) 挪出渲染期），代理尽力而为、失败保留直连 URL。
8. **模组详情「信息加载不了」**：`curseforge_project` 失败被静默吞掉 → 详情卡永远停在「项目信息加载中…」。失败降级用搜索命中摘要展示。
9. **退出与其他资源界面串页**：全局 modrinthState 无竞态守卫，切分区时旧搜索晚到覆盖新结果。加代次序号守卫（seq 不匹配丢弃），详情失败降级。
10. **EasyTier 官方源 404**：官方资产名带 `v` 前缀（`easytier-linux-aarch64-v2.6.4.zip`），预发行版收编名不变（无 v）；官方兜底 URL 与 assets_release.py 同步修正。

## 功能

11. **默认控件 WASD → 摇杆**（用户裁定）：新增 `JoystickView`（FCL 同款：底盘圆环 + 可拖拽拇指 + 方向标记，拖拽方向合成 W/A/S/D 键按下/抬起，越阈触发回阈释放，对角双键，回中弹簧）；经典模式默认摇杆；JSON 布局新增 `joystick` kind（Rust 校验 ≥96 + Kotlin 渲染 + 编辑器「+摇杆」调色板）；默认布局 JSON 改摇杆版。
12. **Pojav/FCL/ZL2 默认控件入库**：控制管理新增「预设库」——Pojav 经典（WASD 十字+双击疾跑）/ FCL 默认（摇杆+跳跃潜行攻击使用）/ ZL2 默认（大摇杆+全动作键簇），点「添加」写入本地布局库可再编辑。
13. **版本自动识别**（FCL/ZL2/Pojav 同款「自动识别游戏目录」）：`import_existing_versions` 扫描 `versions/*`（json+jar 齐备即导入），从版本 JSON 解析 mcVersion/javaMajor/loader（fabric/forge/quilt/neoforge library 特征），幂等注册为实例；`refreshInstances` 自动触发 + 启动诊断入口。修复「1.20.4 已下载但版本管理显示 0」（原实现只有整合包导入会建实例）。
14. **版本隔离**（FCL/HMCL 同款语义）：设置→游戏→「下载与隔离」新增开关；开启且未选实例时 gameDir 落 `versions/<v>/`（saves/mods/config 按版本独立，assets/libraries 仍全局共享），实例选择优先于开关。
15. **多线程下载 + 线程数设置**：`settings.download_threads`（0=自动：CPU 核数 4–16），游戏/资源/渲染层统一管线（download::execute 并发窗口）生效；设置页线程数 chips（自动/4/8/16/24/32）。
16. **账号皮肤功能补全**：本地 Yggdrasil 皮肤服务（quartz-core/skin.rs，127.0.0.1 随机端口）：`GET /`（API 元数据）+ `/sessionserver/session/minecraft/profile/<uuid>`（textures 属性 base64，SKIN url 指回本机）+ `/skin.png`；账号页皮肤管理弹窗（上传 PNG + 经典/纤细模型 + 清除 + 预览）；启动时 `-javaagent:authlib-injector.jar=http://127.0.0.1:<port>` 注入（离线/微软账号，agent 未装自动补装）；皮肤文件落 `<game_root>/skins/<uuid>.png`。

## 下载收敛（完成）

- runtime-assets 预发行版补齐 `authlib-injector.jar`（1.2.8）+ `easytier-linux-{aarch64,x86_64}-2.6.4.zip` —— authlib/EasyTier 主源预发行版直链全部在线，不再依赖外部不稳定链接（GitHub 官方仅兜底）。

## 验证

- quartz-core 117 测试全绿（含 controls 摇杆校验/默认布局、skin base64/PNG/路径、CF sortOrder）；workspace check 绿（core/bridge/cli/ffi）+ 壳层 android target check 绿（本地 NDK r27c）；cargo fmt --check 全绿 + clippy 无新增。
- svelte-check 零新增（6 既有 = 基线）+ build:demo 绿 + ui_parity_check 38 屏全绿零页面错误（断言同步胶囊导航/7 分区新形态）。

版本 0.2.41→0.2.42（tauri.conf + Cargo + Cargo.lock 三处同步），dist-demo 快照同步。
