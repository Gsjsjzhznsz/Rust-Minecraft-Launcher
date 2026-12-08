# UIKit iOS 前端（apps/shell-uikit）

面向 Quartz 的原生 UIKit iOS/iPadOS 壳。目标是替换 WebView 壳，而不是把 WebView
包一层；本轮只新增 UI/FFI/构建链，不改 quartz-core 的下载、认证、启动语义。

## 1. 目录与分层

```
apps/shell-uikit/
  project.yml                  XcodeGen 工程（target QuartzUIKit）
  Sources/main.m               JIT 自旋 + libjli apple_main 重入入口 + UIApplicationMain
  Sources/App/                 AppDelegate / RootTabBarController
  Sources/Core/                C ABI 封装（CoreClient）、模型、AppEnvironment
  Sources/Design/             系统原生外观（导航栏、分组表、空态）
  Sources/Features/            Login / Home / Versions / Install / Accounts / Logs / Settings / Launch
crates/quartz-uikit-ffi/
  src/lib.rs                   quartz-core + QuartzIosBridge 的 C ABI；不依赖 Tauri
```

分层边界：

- **UI 层**：UIKit 标准控件（`UITabBarController`、`UINavigationController`、
  `UITableView(style:.insetGrouped)`、`UISearchController`、`UIRefreshControl`、
  `UIAlertController`、`UISwitch`、`UIProgressView`、`UIActivityIndicatorView`、
  `UIStackView`、`UIActivityViewController`、`UIContextualAction`）。没有自绘
  WebView 风格卡片，也没有在 UIKit 里再嵌 WKWebView。
- **CoreClient**：唯一 C ABI 入口；Swift 不直接碰 Rust 类型，只收发 UTF-8 JSON。
- **quartz-uikit-ffi**：只包装 core 的查询/安装/启动，调用 `QuartzIosBridge.m`
  的 JLI/Surface C ABI；提供 `qz_uikit_*` 与进度回调。
- **QuartzIosBridge**：直接复用 `gen/apple/Sources/QuartzIosBridge`（JLI、Surface、
  输入、JIT、崩溃钩子），不为 UIKit 重写一套。
- **Tauri/WebView**：UIKit 静态库不链接 `libapp.a`，二进制无 `WKWebView`/WebKit
  load command；Android 仍由 `apps/shell-tauri/ui` 构建。

## 2. WebView 页面 → UIKit 映射

| WebView 页面/能力 | UIKit 实现 | 状态 |
|---|---|---|
| 启动/登录 | `LoginViewController`（离线账户） | 已有；微软/authlib 待接 |
| 主页/实例 | `HomeViewController`（实例列表、创建、启动入口） | 已有 |
| 版本 | `VersionsViewController`（清单、搜索、安装确认） | 已有 |
| 下载/进度 | `InstallProgressViewController`（阶段/字节/百分比） | 已有 |
| 账户 | `AccountsViewController`（列表、选中、离线添加） | 已有；微软/authlib 待接 |
| 设置 | `SettingsViewController`（内存/线程/隔离/JVM 参数/环境） | 已有；云同步等未迁 |
| 日志 | `LogsViewController` + `LogDetailViewController`（尾部 500 行、分享） | 已有 |
| 启动遮罩 | `LaunchViewController`（JIT/内存检查、Surface 准备、JLI 调用） | 已有入口 |
| 多人游戏 | 未单独建页 | 未迁 |
| RustMC | 未建页；UIKit 静态库不链 `quartz-rustmc`/sunrise | 有意裁剪 |
| 整合包/资源浏览 | 未建页 | 未迁 |

## 3. C ABI（本轮新增）

```c
char *qz_uikit_init(void);
char *qz_uikit_versions(void);
char *qz_uikit_accounts(void);
char *qz_uikit_offline_login(const char *name);
char *qz_uikit_select_account(const char *uuid);
char *qz_uikit_instances(void);
char *qz_uikit_create_instance(const char *name, const char *mc_version);
char *qz_uikit_settings(void);
char *qz_uikit_update_settings(const char *json);
char *qz_uikit_logs(void);
char *qz_uikit_read_log(const char *name);
int32_t qz_uikit_install(const char *version, qz_progress_cb cb, void *ctx);
int32_t qz_uikit_prepare_surface(int32_t width, int32_t height);
char *qz_uikit_launch(const char *version, const char *instance);
```

约定：所有 JSON 响应形如 `{"ok":true,"data":...}` 或
`{"ok":false,"error":"..."}`；调用方用 `qz_uikit_free` 释放字符串。安装是
“立即返回 + 回调”，避免 Swift 主线程阻塞。

## 4. 构建/发布工作流

- `.github/workflows/ios.yml`：UIKit IPA 主工作流（`apps/shell-uikit`）。
  不构建 `apps/shell-tauri/ui`，不链 Tauri，不拉 Sunrise submodule。
- `.github/workflows/uikit-ios.yml`：同一 UIKit 工作流的手动别名（仅
  `workflow_dispatch`），用于在分支/合并前单独触发；合并后不产生 push 双跑。
- `.github/workflows/ios-webview.yml`：旧 Tauri iOS WebView 流水线，保留为
  手动归档，不再 push 自动跑。
- `.github/workflows/android.yml`：未改；仍用 `apps/shell-tauri/ui` 构建
  WebView APK，artifact 名 `Quartz-debug-apk`（例如 run 48061962853 的
  `Quartz-debug-apk`，19.6MB）。本轮没有把 APK 塞进 iOS release，避免
  iOS artifact 变成双端混合包；Android 腿独立上传。

CI 产物：`Quartz-UIKit-<version>-ios-arm64.ipa`（未签名，AltStore/SideStore
重签）与 `.tipa`（TrollStore，ldid + `quartz-trollstore.entitlements`）。JRE
8/17/21/25 随包内置，所有 Mach-O 过 `ldid -S`；jlihook dylib 单独构建并注入
`_main` 导出。

## 5. 本轮构建验证

- Run：https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/actions/runs/48114959010
- Release：https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/tag/v0.3.0-uikit
- Commit：`67d608c`
- 总耗时：7m36s（cargo 2m58s / Xcode 1m42s / 打包 1m23s / 上传 33s）
- IPA：`Quartz-UIKit-0.3.0-ios-arm64.ipa`，162,580,296 bytes，
  sha256 `b49d71c478bdbe26ae035ddcdb6e08e98e61c464988da04e29f30847ffe25a73`
- 校验：`Payload/Quartz.app/Info.plist` bundle id `com.quartz.launcher.uikit`，
  executable `Quartz`，MinimumOS 15.0；1121 个条目，含 jre8/17/21/25 与
  `libquartzjlihook.dylib`；Mach-O load commands 无 WebKit/WKWebView。
- 未做：真机安装/启动 smoke（本环境无 iOS 设备）；游戏内渲染仍受现有
  `QuartzIosBridge` M-i2 渲染链限制，与 Tauri iOS 壳同源，不是 UIKit 化引入的
  新回归。

## 6. 还能精简什么（按收益/风险排序）

| 优化 | 预估收益 | 风险/备注 |
|---|---|---|
| **按 JRE 拆 IPA 变体** | 每个 IPA 从 156MB 降到约 30-50MB；下载/安装快数倍 | 需用户选 Java 版本；CI 仍下载 4 包，但可并行打包同一 app |
| **只发 17/21 常用 JRE，8/25 可选包** | 单包再省 ~100MB | MC 26.x 需 25；旧版需 8；建议按变体而非砍支持 |
| **缓存 JRE tar.xz/已解包目录** | 每次 CI 省 ~1-3 分钟 | cache 约 150MB；key 按 JRE 文件名 |
| **默认只传 IPA，TIPA 仅 release 时构建** | artifact 317MB → 约 160MB，上传/下载减半 | TrollStore 用户需要 tipa；可在 release 输入打开 |
| **`zip -1`/`ditto` 打包** | 打包/上传省十几秒到分钟级 | IPA 内已是压缩 JRE，压缩率提升有限；兼容性需验证 |
| **移除未用系统框架** | 链接命令更短/启动加载略少 | GameController/CoreMotion/AVFoundation 目前只链接未用；先做二进制验证 |
| **feature-gate core 的非 iOS 模块** | cargo 编译时间/静态库体积下降 | 会碰 core 的 feature 设计；属于后端改动，需单独立项 |
| **缓存 XcodeGen/ldid** | 省 ~10s | 收益小，Homebrew 安装本身很快 |
| **按目标版本裁剪 JRE `legal/` 等非运行文件** | 每 JRE 省 ~1MB | 需确认许可证/运行期不读；收益远小于 JRE 主体 |

**结论**：最大冗余不是 UIKit，而是 4 个 JRE（解包后 446MB，占 app 475MB 的
94%）。在不改变“iOS 不能运行期下载未签名 dylib”的前提下，最有效的精简是
**按 Java 版本拆 IPA 变体**；其次才是 CI 缓存/TIPA/压缩。继续砍 UIKit 代码
对包体几乎无感。

## 7. 后续 parity 清单

1. 微软设备码登录 / authlib 外置登录（C ABI 增加 auth 流程，UI 用
   `ASWebAuthenticationSession` 或系统浏览器）。
2. 整合包/Modrinth/CurseForge 浏览与安装（原生列表/详情/任务队列）。
3. 多人游戏页（局域网扫描、服务器列表、快速加入）。
4. 控制布局编辑器（原生手势/摇杆视图，需和 bridge 输入 C ABI 对齐）。
5. 崩溃报告页/分享、下载任务中心、实例导入导出。
6. RustMC/Sunrise 是否进入 UIKit 版：本轮有意不链，避免把 Tauri 时代的
   重依赖带回 iOS 静态库；若需要，单独评估 feature/独立 target。

以上 2-6 均建议在独立 PR 做，避免把已验证的 UIKit 壳再次拖入长时间构建。
