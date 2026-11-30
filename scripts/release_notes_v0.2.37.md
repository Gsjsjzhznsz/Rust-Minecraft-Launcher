# v0.2.37

iPad 横屏侧栏 + JRE 全量补齐（8/17/21/25）+ 清脆音效与振动 + 渲染器家族全量 + 线上资源预发行版（2026-11-30 用户三项新裁定 + 上轮六项需求一并发布）：

## ① 横屏一律左侧 Rail（用户裁定「横屏必须侧栏」）

- v0.2.36 的 Rail 只在矮横屏（max-height:420px）生效，iPad 横屏（1024x768 / 1366x1024 等高视口）仍是底栏 —— 用户实测否决。
- Shell 断点改为 `orientation: landscape`：手机横屏（矮视口）与平板/桌面横窗（高视口）全部转左侧 Rail（M3 NavigationRail 同构：56px 窄列 + 图标叠小标签），纵向空间全数还给内容；竖屏仍为底部导航，DOM 不动纯布局切换。
- 走查同步：宽横屏三档（1280/1366/1600）断言从底栏形态改 Rail 形态（x=0 / 宽≤80 / 占满内容区高 / 末项不溢出视口）+ iPad 横屏（1366x1024）Rail 显式断言 + 竖屏兜底（309x703 底栏全宽贴底防 Rail 劫持）+ 主页/版本页容器起点改 56+16=72（Rail 右缘）。

## ② JRE 全量补齐（与参照实现 Jre 枚举 8/17/21/25 对齐）

- 此前只有 JRE17：MC 1.20.5+（1.21.x，需 Java 21）与 MC ≤1.12（需 Java 8）无法运行，preflight 报「运行时下载源暂未收录」。
- 来源 = 参照实现 2.8.2 APK assets/runtimes 内置包（Pojav 运行时拆分格式：universal.tar.xz 跨架构类库 + bin-arm64.tar.xz 本体），合并成与 jre17 官方单包一致的顶层 bin/java 布局：jre8（1.8.0_442，JDK8 老布局 libjvm 在 lib/aarch64/server/，is_installed/verify_install 双路径兼容）/ jre21（21.0.1）/ jre25（25.0.5）；JRE17 保持 Pojav 官方三架构。
- runtime.rs spec_for 扩展四主版本 + 精确字节数预校验（进度条确定性）；UI 侧 Java 管理（8/17/21/25 四档列表 + specAvailable + 手动下载）上轮已就位，本版后端补齐后全链走通。

## ③ 清脆音效 + 振动反馈（用户新增需求）

- 音效 = WebAudio 现场合成（零音频资产）：2.1kHz 三角波主音 + 3.2kHz 谐波，40ms 指数衰减 = 清脆短音；AudioContext 惰性创建于首次手势内（自动播放策略合规）。
- 振动 = navigator.vibrate 轻振 8ms，Manifest 补 VIBRATE 权限；iOS / 桌面无 vibrate API 自动降级为仅音效。
- 全局 pointerdown 捕获：命中可点元素（button / a / role=button）才发声，输入框打字不响；设置页「动画与显示」分区新增 清脆音效 / 振动反馈 两开关（即时生效 + localStorage 持久化，默认均开，开启瞬间给一声/一振确认）。

## ④ 渲染器家族全量 + 线上资源统一预发行版（上轮六项需求收尾）

- 渲染器目录 6→9：NG-GL4ES 占位接入真包（libng_gl4es + libshaderconv + libc++_shared）+ 新增 Freedreno（Adreno 开源驱动）/ Panfrost（Mali 开源驱动）/ VirGL（主机端渲染回传），三者经 OSM/VirGL 桥（osm_bridge.rs：libOSMesa 离屏渲染 + ANativeWindow 呈现，语义对齐参照实现 egl_bridge.c gallium 分支；VirGL 另有 vtest 服务线程）。
- 线上资源统一收进本仓预发行版 `runtime-assets`（fixed tag、prerelease=true，独立于版本发布）：渲染器 pack ×10 / JRE ×4 主版本 / LWJGL 源 APK / SHA256SUMS.txt，全部经 `releases/download/runtime-assets/<file>` 固定直链消费（旧 releases/latest 链路废弃）。
- 替换维护 = 改上游后重跑 `scripts/assets_release.py --upload`（digest 一致自动跳过，只传变更文件）。

## ⑤ 上轮六项需求（v0.2.37 一并发布）

- 去除代码与界面的参照实现字样：主题组「ZL2 移植」→「经典预设」、zl2-*.css → presets.css、ui_zl2_parity_check → ui_parity_check、debrand_cleanup 全量清洗（上游 URL/文件名等外部事实除外）。
- 默认主题 = 玻璃拟态（Atlas 主打款，首次使用默认应用；经典预设组支持明暗双模式跟随系统）。
- 资源补全与文案走查同步落地（页面副标题/提示语与界面实际形态一致）。

## 校验

- quartz-core 101 测试全绿（新增 spec_coverage_and_urls 四主版本收录 + jre8_layout_compat JDK8 老布局兼容）+ quartz-bridge host-sim check 绿
- 走查 38 屏全绿零页面错误（新增 iPad 横屏 Rail / 竖屏兜底 / 容器 72 断言；Modrinth 详情版本区改条件等待 18s 防真接口慢时假失败）
- svelte-check 27 = 历史基线零新增；demo + 正式双构建绿
- runtime-assets 预发行版 18 资产核验在位（prerelease=true）
