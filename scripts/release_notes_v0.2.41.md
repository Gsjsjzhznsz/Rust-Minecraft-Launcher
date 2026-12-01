# v0.2.41

virgl 修复 + 回退机制移除 + 高级崩溃分析 + 控件系统升级 + 下载收敛预发行版 + GitHub 加速（2026-12-01 用户六项裁定：「virgl无法使用。还有能不能删除回退机制，直接报错。还有能不能添加崩溃分析系统，要复杂高级的。还有能不能参考fcl和zl2升级控件系统，现在的系统太单一，太低级了，功能也少。还有启动器各种资源的下载链接能不能就指引到仓库的预发行版，不依赖外部不稳定的链接。涉及github的链接添加类似于https://github.akams.cn/的系统」）：

## ① VirGL 渲染层修复（「virgl无法使用」）

- 根因：OSM/VirGL 族（panfrost/freedreno/virgl）的 `egl_lib` 字段语义是「仅为复用完整性检查」指向 OSMesa 本体，而 OSMesa 只导 `OSMesa*`/`gl*` 不带 EGL——EGL 由桥内部经系统 libEGL 初始化（参照实现 egl_bridge.c gallium 分支同语义）。v0.2.38 的 SYSTEM_EGL_LIB 只豁免了 `egl_lib=="libEGL.so"` 字面值，virgl（egl_lib=libOSMesa_2121.so）落在缝隙里：预检 dlsym(eglGetDisplay) 必败 → `QUARTZ_RENDERER_EGL_FAIL`（实机 launch-1796118711 复现，libvirgl_test_server.so 根本没机会跑）。
- 修复：`renderers::is_osm_family()` 判据（EGL 预检与启动路径 POJAVEXEC_EGL 跳过共用，防双源漂移）；预检对本族只验证库可装载，跳过 EGL 符号检查。桥接侧 virgl_init（vtest 服务线程）本就完整实现，本次只是放行。

## ② 回退机制删除（「能不能删除回退机制，直接报错」）

- 删除 v0.2.7 自动回退（EGL 失败自动切 MobileGlues）+ v0.2.9 即时重试（LastLaunch/RENDER_RETRY_USED/ensure_renderer_installed_for_retry/maybe_fallback_renderer_after_exit 全链路）。
- 替代：`report_renderer_failure_if_any()` 只写明失败原因与操作指引（设置→环境→渲染层 更换），退出码原样上报；前端 toast 直接报错并指向渲染层设置。选什么渲染层是用户的决定，启动器只负责把失败讲清楚。

## ③ 高级崩溃分析系统（「要复杂高级的」）

- `quartz-core/crash.rs` 新模块：**规则库 20 条**（渲染层/内存/Java 环境/模组/网络/存储/已知良性噪声，标题+依据+可操作建议+置信度），**退出码语义集中枚举**（0/134/137/139/143/251/252/253/254/255/128+N），**Java 栈摘要**（主异常+Caused by 链+业务帧过滤），**启动时间线**（14 阶段到达表，失败停在哪个阶段一目了然）。
- 退出即分析（finish_game_exit 收口点）：游戏全文（截 2MB）+ 启动器尾部 + logcat crash/hs_err 证据 → 落盘 `game_root/crash-reports/analysis-<ts>.json` + `crash://report` 事件；headline/severity 随 `launch://exit` 直达退出卡与 toast。
- UI：日志页「崩溃分析」卡（严重度徽标/结论/发现列表/栈摘要折叠/时间线/复制分析）+ 历史报告列表（最多 50 条，可回看/删除）。开关在设置（默认开）。
- 回归钉死：用实机日志片段（virgl 预检失败/oshi NPE/flite/401/Realms/音效缺失/OOM/模组类缺失/官方崩溃报告）7 组测试。

## ④ 控件系统升级（「参考fcl和zl2升级控件系统」）

- **布局 JSON 化**：`quartz-core/controls.rs` 布局库唯一权威（game_root/controls/*.json + active.json 指针），校验硬失败（kind/键码域/坐标/可见性/按钮 id 唯一）；schema 对齐 ZL2 LayerController 精神：key（GLFW 键码+双击疾跑）/ mouse（0/1/2+按住锁定）/ scroll（±1）/ special（ime/sensitivity/sprint/pick）四类按钮 + visibility（menu/game/both）+ 透明度。
- **Android 端**：GameControls 双模式——经典流式布局（内置兜底，永不白屏）与 JSON 绝对布局（1280x720 逻辑画布等比缩放，跨机型所见即所得）按 active.json 自动切换；json/controls 由 ControlLayoutStore 经 quartz-root.txt（Rust init_storage 落盘）解析同一 game_root。
- **可视化编辑器**（设置→控制管理）：布局列表（经典布局+自定义）/从默认新建/编辑/复制/删除/导入导出 JSON/启用；画布拖拽定位 + 属性面板（键码预设 27 项+手输/鼠标键/滚轮方向/可见性/宽高/透明度/双击疾跑/按住锁定）。
- **灵敏度持久化**：视角 + 滚动双灵敏度（quartz-settings.json），游戏内面板与设置页共用同一文件，重启不再回 1.0；滚动灵敏度作用于菜单模式双指滚轮速度。

## ⑤ 下载收敛到仓库预发行版（「不依赖外部不稳定的链接」）

- MobileGlues 主源切 `runtime-assets/renderer-mobileglues-aarch64.apk`（预发行版已在线），官方 APK 保留兜底。
- authlib-injector：主源 = 预发行版 `authlib-injector.jar` 版本快照（assets_release.py 从官方 latest 抓取随包上传），404 自动回退 GitHub latest 实时链。
- EasyTier 联机内核：主源 = 预发行版 `easytier-linux-<arch>-2.6.4.zip`，官方 GitHub 直链兜底（两段各自再走镜像候选链）。
- assets_release.py 增 authlib/EasyTier 收编段（digest 一致跳过）；本轮快照未上传期间客户端自动落官方源，行为无损。

## ⑥ GitHub 加速（「类似于 https://github.akams.cn/ 的系统」）

- `mirror.rs` GH 代理候选 3→4：`github.akams.cn`（用户点名）置队首 + ghfast.top / gh-proxy.com / ghproxy.net；github.com 与 raw.githubusercontent.com 全部 URL 自动获得代理候选（jre/渲染器/LWJGL/联机内核/authlib/整合包等一切 GitHub 下载），官方直连兜底。

## 版本

- 0.2.40 → 0.2.41（tauri.conf + Cargo 同步）。
- 验收：quartz-core 113 测试全绿（新增 crash 7 组 + controls 3 组实机日志回归）+ cargo fmt --check 全绿（v0.2.39 格式账一次还清）+ svelte-check 零新增 + build:demo 绿 + ui_parity_check 走查 38 屏全绿零页面错误。
