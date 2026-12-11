# Quartz 启动器 Minecraft EULA 合规审计（v0.2.71）

> 结论先行：**当前架构处于第三方启动器的标准合规区间**（与 PojavLauncher /
> Prism Launcher / HMCL 同级），核心红线（不分发 Mojang 内容、不冒充官方、
> 不商业化、下载走授权来源）均满足；离线模式为社区普遍保留的灰色功能，
> 已按 HMCL 同款口径加显式警示。本轮（v0.2.71）落实了声明层缺失项。

## 1. 依据：官方条款要点

来源：Minecraft EULA（minecraft.net/eula）与 Minecraft Usage Guidelines
（minecraft.net/usage-guidelines）。

| 条款 | 官方要求 | 对启动器的含义 |
| --- | --- | --- |
| 禁止分发 | 不得「把我们的游戏副本提供给其他任何人」，改版客户端/服务器软件尤其禁止 | 启动器 APK 内不得捆绑任何 Minecraft jar/资源/材质/音效 |
| 授权来源 | 「所有游戏下载与更新必须来自我们授权的来源」 | 版本清单/库/资源必须取自 Mojang 官方端点（镜像只允许作为传输通道转发官方原件） |
| 非官方外观 | 第三方工具/服务不得「看起来像官方或经我们认可」（如使用官方 logo） | UI/仓库/发布页必须带非官方声明，不得使用 Mojang/微软 logo |
| 商业化 | 不得把 Mojang 作品用于商业用途、不得变相牟利 | 启动器免费开源（GPL-3.0），不卖游戏内容、不内购 |
| Mod | 已购玩家可开发/使用 Mod；Mod 本身可分发 | 本项目仅启动器 + 用户侧 Mod 管理，不涉及分发改版游戏 |

## 2. 对标：其他启动器的规避方式

| 启动器 | 关键合规做法 |
| --- | --- |
| **PojavLauncher** | 官网 LEGAL DISCLAIMER 独立成页：①非官方声明（NOT affiliated with Mojang Studios / Microsoft / Xbox Game Studios）②商标归属（"Minecraft" 及形象为各自所有者注册商标）③直连官方 Microsoft OAuth 验证授权，凭据不过自建服务器 ④不分发游戏文件 |
| **Zalith Launcher 2**（Pojav 核心） | 中文社区同款口径："Minecraft"及"我的世界"是 Microsoft Corporation 和 Mojang Synergies AB 的注册商标。ZalithLauncher 与 Microsoft、Mojang 或网易公司无任何从属或合作关系。 |
| **HMCL** | 离线登录入口带警示（未购买请购买正版）；镜像用 BMCLAPI（转发官方文件）；开源免费 |
| **Prism Launcher / MultiMC** | 强制 Microsoft 登录为主；离线账号仅限已购用户单机/局域网场景 |
| **ATLauncher** | 无离线模式，强制正版登录（最保守） |
| **TLauncher（反例）** | 主推免登录游玩、捆绑可疑行为 —— 社区普遍认定违反 EULA，本项目不采用其做法 |

## 3. 本项目逐项审计（v0.2.71 时点）

| 审计项 | 状态 | 证据（代码/发布物） |
| --- | --- | --- |
| 分发 Mojang 内容 | ✅ 合规 | APK 仅含启动器 so + OpenJDK（GPL+CE 自带许可）；无任何 .jar/.minecraft 资产捆绑 |
| 版本清单 | ✅ 官方 | `piston-meta.mojang.com/mc/game/version_manifest_v2.json`（meta.rs，镜像档回退通道） |
| 库文件 | ✅ 官方 | `libraries.minecraft.net`（meta.rs LIBRARIES_BASE） |
| 资源文件 | ✅ 官方 | `resources.download.minecraft.net`（meta.rs/mirror.rs），sha1 校验和为官方清单原值 |
| 客户端 jar | ✅ 官方 | 版本 JSON 内官方 URL 下载（含 sha1 校验） |
| 正版登录 | ✅ 官方链路 | 微软设备码 OAuth（login.microsoftonline.com → XBL → XSTS → api.minecraftservices.com），凭据不落自建服务器；Azure client_id 由使用者自备（不冒用他人凭据） |
| 离线模式 | ⚠️ 灰色 → 已警示 | 不校验购买状态；v0.2.71 起登录入口带 EULA 警示（HMCL 同款），仅定位「已购玩家单机/局域网」 |
| 商标/外观 | ✅ 合规 | 名称描述性使用（Rust Minecraft Launcher）；无官方 logo；v0.2.71 起设置页「关于」带完整非官方声明 |
| 商业化 | ✅ 合规 | GPL-3.0 开源、免费、无广告无内购 |
| Sunrise 原生引擎 | ✅ 独立实现 | third_party/sunrise 为 Rust 协议独立实现（GPL 开源社区同类项目普遍存在），不包含 Mojang 代码/资源；资源仍由官方清单下载 |

## 4. v0.2.71 落实的措施

1. **设置 → 关于 → 「Minecraft EULA 合规声明」卡**：非官方声明 + 商标归属 +
   文件来源说明 + 授权要求 + EULA/Usage Guidelines 链接（Pojav/ZL2 四要素）。
2. **离线登录警示**（账号页登录弹窗）：明示仅限已购玩家单机/局域网，
   引导正版用户走微软登录。
3. **日志页文案**：补充 launcher-*.log 事件日志说明（合规排障双用途）。
4. **本审计文档**：作为后续版本的合规基线，发版前逐行复核第 3 节表格。

## 5. 剩余风险与后续建议

1. **Azure client_id 自备模式**对普通用户有门槛（需自己注册 Azure Public
   Client）；后续可注册项目自有 client_id（Pojav/FCL 均为内置自有凭据，
   属合规做法）后内置，降低正版登录摩擦 —— 这是提升合规水位（正版占比）
   的正向动作。
2. **iOS JRE 预签包**（release 资产 jre*-ios-arm64-presigned.tar.xz）为
   OpenJDK GPL+CE 产物，自带许可允许再分发；保持随 release 附带来源说明。
3. **第三方服务器/外置登录（authlib）**面向社区认证服务，EULA 义务由服务
   运营方承担；启动器侧保留现警示口径即可。
4. 每次 Release 文案避免出现「免费玩 Minecraft」「无需正版」类表述
   （Google Play 对非官方 Minecraft 应用亦有同款声明要求）。
