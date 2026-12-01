# 其他启动器源码扫描：功能差距与可移植清单（v0.2.43）

> 用户裁定：「文件级的扫描其他启动器的源码，给我们启动器添加其他启动器的全部
> 功能或者寻找 bug。」本文是对 PojavLauncher / Fold Craft Launcher (FCL) /
> ZalithLauncher2 (ZL2) 三仓库 HEAD 快照的文件级扫描结论（2026-12-01），
> 作为 Quartz 功能对标的路线图。扫描方法：codeload 拉取三仓库 HEAD 源码后
> 只读检索；全部路径来自 GitHub 官方源码。

## A. 游戏内悬浮菜单/悬浮球（v0.2.43 已落地 ✅）

| 启动器 | 关键文件 | 机制 |
| --- | --- | --- |
| Pojav | `app_pojavlauncher/.../customcontrols/ControlLayout.java` | 无独立悬浮菜单；控件层即同 Activity overlay（addContentView），「退出/键盘」是 JSON 布局特殊键 |
| FCL | `FCL/.../control/view/MenuView.kt` + `control/GameMenu.java` + `RightMenuAdapter.kt` | 40dp 可拖动悬浮球，轻点弹左右抽屉；右抽屉枚举：联机入口 OPEN_MULTIPLAYER、强制退出、快速输入、发送按键、鼠标/手柄/陀螺仪、窗口缩放 |
| ZL2 | `ZalithLauncher/.../ui/screens/game/elements/GameBall.kt` + `GameMenuSubscreen.kt` + `components/Draggabble.kt` | Compose 悬浮球（FPS 折线图+内存条），点击展开 Tab 弹层：强制关闭/日志开关/Terracotta 联机/透明度/分辨率缩放/控件概览/发送按键 |

Quartz 实现：同 Activity overlay 层（GameControls 兄弟子视图），无需
SYSTEM_ALERT_WINDOW 权限；球 + 菜单（返回启动器/键盘/截图/灵敏度/联机/收起）。
后续可移植：ZL2 的 FPS/内存实时图表（GameBall 内嵌）、FCL 的快速输入（发送
任意文本）、屏幕亮度/FOV 快捷调节。

## B. 摇杆实现与尺寸（v0.2.43 已对齐 ✅）

- FCL：`control/view/ControlDirection.java`（1095 行）；直径来自布局 JSON
  `baseInfo`，默认 `sizeType:PERCENTAGE, reference:SCREEN_HEIGHT, size:450`
  （≈45% 屏高，可切 ABSOLUTE dp）；编辑模式捏合缩放（最小 5dp）+ 独立
  DirectionStyle 样式表 + sneak 绑定。
- Quartz v0.2.43：经典模式显式 128dp + onMeasure 兜底；JSON 画布单位默认 128
  （编辑器可调 24-400）；三区锚定渲染。
- 后续可移植：百分比屏高尺寸类型、捏合缩放、摇杆样式表（描边/圆角/配色）。

## C. 内存分配 UI（v0.2.43 已修复 ✅）

- Pojav：`prefs/LauncherPreferences.java` `PREF_RAM_ALLOCATION`（MB）+
  `findBestRAMAllocation()`（按设备 RAM 自动推荐，下限 2048）。
- FCL：`setting/VersionSetting.kt` 每实例 `maxMemory/minMemory/isAutoMemory`
  三字段；UI `ui/manage/VersionSettingAdapter.kt` 滑条。
- ZL2：`game/launch/Launcher.kt:346` 拼 `-Xmx${ramAllocation}M`；设置页滑条带
  `MemoryPreview` 实时显示 已用/总 MB。
- Quartz v0.2.43：全局 512-8192MB 滑条 + 实例级 memory_mb 优先 + 回填修复。
- 后续可移植：自动推荐值（按 ActivityManager.memoryClass）、实时占用预览。

## D. 外置登录 authlib-injector（v0.2.43 已对齐 ✅）

- ZL2：`game/account/auth_server/AuthServerApi.kt`（formatUrl 规范化 +
  authenticate/refresh/validate）、`models/AuthResult.kt` availableProfiles、
  `AuthServerHelper.kt:172` selectRole 多角色弹窗、服务器存 Room。
- FCL：`ui/account/AddAuthlibInjectorServerDialog.java`、`ServerListAdapter.java`。
- Quartz v0.2.43：availableProfiles 两步式角色选择（ZL2 同语义）+ 服务器探测
  （根域名可用）+ LittleSkin/MUA 预设 + 30s 总超时 + 错误可见化。
- 后续可移植：token refresh/validate 续期（ZL2 AuthServerApi）、服务器收藏
  列表持久化、Yggdrasil 皮肤/披风拉取（yggdrasil/YggdrasilApi.kt）。

## E. 启动时下载进度 UI（v0.2.43 已落地 ✅）

- Pojav：`progresskeeper/ProgressKeeper.java`（全局任务注册表）+
  `DownloaderProgressWrapper.java`（当前文件/字节/速度）+ `SpeedCalculator.java`
  （滑动平均速度）。
- FCL：`mio/download/DownloadManager.kt` 前台 Service 通知栏聚合百分比。
- Quartz v0.2.43：launch://progress 结构化阶段事件 + LaunchOverlay（阶段名+
  总体百分比+字节明细）。
- 后续可移植：滑动平均速度显示、前台通知聚合。

## F. 联机功能（v0.2.43 部分落地 ✅）

- FCL/ZL2 均集成 Terracotta（EasyTier 内核 + VpnService TUN）。FCL：
  `ui/multiplayer/MultiplayerUI.java`；ZL2：`ui/screens/game/multiplayer/
  MultiplayerDialog.kt`（主机扫描/房间码复制/来宾等待页/TerracottaProfile
  玩家列表）+ 游戏内右菜单 OPEN_MULTIPLAYER 入口。
- Quartz：EasyTier --no-tun + port-forward（免 VPN 权限）已有；v0.2.43 加
  游戏内联机状态面板（悬浮球菜单）+ 启动自动注入直连地址。
- 后续差距：房间码/成员列表状态机（需把 EasyTier peer 信息结构化到状态文件）、
  VpnService TUN 模式（--no-tun 的延迟/性能差距）、主机模式（平板开世界）。

## G. 其它可移植功能清单（按用户感知排序）

1. **Mod 管理器**：一键启用/禁用/更新检查/回滚（FCL `ui/manage/ModListPage`
   + `ModUpdatesPage` + `ModRollbackDialog`；ZL2 `ModsManagerScreen`）。
2. **光影/资源包/数据包/存档/截图管理页**（ZL2 `ShadersManagerScreen` /
   `ResourcePackManageScreen` / `SavesManagerScreen` / `ScreenshotsManagerScreen`）。
3. **控件市场/布局分享**（FCL `ui/controller/ControllerDownloadPage.java`：
   分享/下载布局+截图预览；Quartz 已有导入导出 JSON，差市场与预览图）。
4. **陀螺仪瞄准**（FCL `control/Gyroscope.java`）。
5. **输入放大镜/触摸板**（FCL `InputMagnifierView.kt`、`TouchPad.java`）。
6. **整合包多平台导入**（Pojav `modloaders/modpacks/`；Quartz 已支持
   mrpack/MultiMC/CurseForge overrides，可补 Modrinth 直装链）。
7. **游戏内分辨率/窗口缩放快捷调节**（ZL2 GameMenu 内）。
8. **下载前台通知**（FCL DownloadManager 前台 Service）。
9. **BMCLAPI 式多镜像清单**（Pojav `mirrors/`；Quartz 已有 MCIM/GH 加速链，
   可补 BMCLAPI 元数据镜像候选）。
10. **崩溃内存诊断**（Pojav `memory/MemoryHoleFinder.java`；Quartz 已有
    20 规则崩溃分析引擎，可补内存专项规则）。

## 找 bug 记录（对照三启动器源码复查 Quartz 后确认并修复）

- 资产对象落错根（`.minecraft/objects` vs `.minecraft/assets/objects`）→
  下载完成后全量重复下载（本版修复，见 release_notes_v0.2.43.md #5）。
- 经典摇杆无 onMeasure 铺满全屏（Pojav ControlLayout 自带测量语义，Quartz
  移植时丢失）→ 本版修复。
- JSON 控件布局左上角锚定在非 16:9 屏漂移（Pojav 用百分比坐标天然规避）→
  三区锚定修复。
- 外置登录错误静默（ZL2 登录失败直接弹 errorMessage，Quartz 前端写错字段）→
  本版修复。
