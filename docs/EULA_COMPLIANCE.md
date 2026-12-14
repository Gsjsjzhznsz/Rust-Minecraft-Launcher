# Quartz 启动器 Minecraft EULA 合规审计（v0.2.71 · 修订 2：Rust 生态对标版）

> 修订说明：修订 1 的对标对象（PojavLauncher / Zalith Launcher 2 / HMCL / Prism /
> ATLauncher）全部为 Java 启动器，按项目方要求本次全表换成 **Rust 启动器与 Rust
> Minecraft 生态项目**（2026-12-11 逐仓核实）。更重要的是，本次核查实锤了
> **两条「再分发游戏文件」红线**——比声明层问题严重得多，见 §4。
>
> 结论先行：**启动器层**（账号、下载源、声明、免费开源）达到 Rust 第三方启动器
> 标准合规水位（Modrinth App / Axolotl / PandoraLauncher 同级）；**但游戏内容
> 分发层存在两条红线**，属于 Usage Guidelines「Do NOT redistribute our games
> or any alterations of our games or game files」的明确禁止范围，必须整改
> （路线图见 §6）。

## 1. 依据：官方条款要点

来源：Minecraft EULA（minecraft.net/eula）与 Minecraft Usage Guidelines
（minecraft.net/usage-guidelines），关键原文逐句核对（2026-12-11）。

| 条款 | 官方原文（节选） | 对启动器的含义 |
| --- | --- | --- |
| 禁止再分发 | "Do NOT redistribute our games or any alterations of our games or game files"；资产定义含 "the code, software, graphics, textures, images, models, sounds and other audio" | 启动器 APK 与自建分发渠道（Release/仓库）不得承载任何从游戏本体提取或派生的文件（jar/资源/材质/音效/数据 JSON 均在其列）；从 vanilla 提取的「重排/预处理产物」也是 alteration |
| 授权来源 | 「所有游戏下载与更新必须来自我们授权的来源」 | 版本清单/库/资源必须取自 Mojang 官方端点；第三方镜像只允许作为「转发官方原件」的传输通道 |
| 非官方外观 | "Prominently include the disclaimer similar to: NOT AN OFFICIAL MINECRAFT PRODUCT. NOT APPROVED BY OR ASSOCIATED WITH MOJANG OR MICROSOFT"，须出现在产品/商店页/官网等全部相关材料 | UI、仓库 README、Release 页均需声明；不得使用官方 logo/字体/材质 |
| 商标 | Minecraft 名称可用于"如实描述用途"的次要位置，不得作为主名称/主导元素 | 仓库名 Rust-Minecraft-Launcher 为描述性使用；产品品牌必须是 Quartz（自有） |
| 账号 | 访问须授予「拥有正版付费 Minecraft 的用户」 | 正版链路必须走微软登录；离线模式不能被解读为绕过购买 |
| Mod/工具 | 分发 "the mod ONLY and not a modded version of Minecraft"；mod 不得含 "a substantial part of our copyrightable code or content" | 启动器/引擎代码可以自研重写，但不能携带游戏本体代码或内容 |

## 2. 对标：Rust 启动器生态的合规做法（本次修订重点）

以下项目全部为 Rust 实现，逐仓核实其 README/LICENSE/许可文件（2026-12-11）：

| 项目（Rust） | 栈与许可 | 关键合规做法 |
| --- | --- | --- |
| **Modrinth App**（modrinth/code，`packages/app-lib` 后端 theseus，2.6k★） | Rust 后端 + GPL-3.0（COPYING.md 逐包声明） | ① 微软正版登录（自有 Azure 应用，过 Mojang 审批）；② 游戏文件全部运行时从 Mojang 官方端点下载并校验，仓库零游戏资产；③ COPYING.md 明文强制 fork 移除 Modrinth 品牌资产（logo/封面图），本案即「fork 必须自有身份」的范本 |
| **Axolotl 美西螈启动器**（Axolotl-Launcher/Axolotl，960★） | Tauri 2 + Vue，GPL-3.0-only，Modrinth App 分支 | ① README 首段声明「本项目基于 Modrinth App 构建」（fork 署名范本）；② 移除上游商业化模块而非留开关；③ 全仓 SPDX 许可头（`SPDX-License-Identifier: GPL-3.0-only`）；④ 正版微软登录 + Yggdrasil 第三方验证；⑤ 品牌/图标/官网完全自有 |
| **PandoraLauncher**（Moulberry/PandoraLauncher，964★） | 纯 Rust（无 Electron/Tauri），MIT | ① 凭据走平台 keyring，日志自动脱敏 access token；② 无第三方元数据服务器（直连 Mojang 官方）；③ README 明确不商业化立场（不接受无回馈的变现） |
| **sunrise-org/sunrise**（本项目引擎上游，169★） | Rust 重写 Minecraft Java 26.3，PolyForm Shield 1.0 + Sunrise Additional Terms 1.0 | **全生态最完整的合规设计**，五件套：① **owner gate** —— 启动前逐账号向 `api.minecraftservices.com/entitlements/mcstore` 校验 `game_minecraft`/`product_minecraft`，无 owner 不放行（离线可玩但启动器不主动提供）；② **不含任何 Minecraft 代码/资产** —— 资源由 `sunrise-prepare` 从用户自有 MC 副本生成，`.local/` 产物 gitignore 且「never commit or share them」；唯一例外是 owner 登录后从 Mojang 官方直下；③ **自有 Azure 应用注册 + Mojang App ID 审核**（aka.ms/mce-reviewappid），并明文规定 fork 不得冒用其 client ID；④ PolyForm Shield + Additional Terms §3 给「fork/移植」五项义务（见 §3）；⑤ 页脚完整声明 "NOT AN OFFICIAL MINECRAFT PRODUCT. NOT APPROVED BY OR ASSOCIATED WITH MOJANG OR MICROSOFT. Minecraft is a trademark of Mojang Synergies AB…" |
| **horizon-rust/horizon**（sunrise 的上游，MIT） | Rust | MIT 许可 + 同样「prepare 自用户副本、不分发游戏文件」的路线 |
| **OneLauncher**（Polyfrost，393★）/ **portablemc**（theorzr，570★）/ **GDLauncher-Carbon**（gorilla-devs，248★） | Rust / Tauri | 同一主流路线：官方端点直下 + 正版登录 + 开源免费 |
| **WUHUICL**（AUGUHDAR/WUHUICL，中文 Rust 启动器） | Tauri + Vue | 简介即完整免责声明范本：「未获 Mojang 或 Microsoft 认可，与二者无关联」 |
| **反例：Horizon-Offline-Launcher**（gerdaroot，373★，"without License"） | Rust | 免登录/无授权启动同一套 Horizon 代码 —— 社区公认的违规形态（同 Java 生态的 TLauncher）。**合规与违规的分界不在代码，而在「账号门 + 内容来源」** |

> Java 启动器（PojavLauncher/HMCL/Prism）的做法与上述 Rust 生态一致（官方端点、
> 正版登录、免责声明、不分发资产），本次按项目方要求仅作旁证，不再展开。

## 3. 对本项目的特殊性：Quartz 不仅是启动器，还是 Sunrise 的移动端口（fork）

`third_party/sunrise` 子模块（钉在 8d520dc）按 Additional Terms §3 属于
"a port to another platform"（移植到 Android/iOS），因此**除启动器通用义务外，
还叠加 Sunrise fork 五项法定义务**（PolyForm Shield Noncompete 的豁免条款）：

| 义务（Additional Terms §3） | 要求原文（摘要） | 本项目现状 | 判定 |
| --- | --- | --- | --- |
| §3a 开源 | 每个 Release 当天起，完整源码公开、免费、无注册门槛 | GitHub 全仓公开，Release 与源码同源；子模块补丁（wgpu-hal/naga/winit/libmimalloc-sys）公开 | ✅ |
| §3b 免费 | 构建物、更新、功能零收费；无广告/赞助位/商店/付费化妆品/付费墙/抢先体验；不出售用户数据 | 全免费无广告 | ✅ |
| §3c 捐赠 | 仅限不弹窗、不设门槛的纯链接（如有） | 无捐赠入口 | ✅ |
| §3d 整体产品 | 随 fork 一起发布的启动器/安装器同样适用 §3b/§3c | Quartz 即本仓启动器，同样免费无广告 | ✅ |
| §3e 自有身份 | **声明「基于 Sunrise 构建」并链接 upstream 仓库**；不用其 logo/图标；不使用其登录/更新/遥测/签名服务 | **此前缺失，v0.2.71 起在 README 与设置→关于补齐**；client ID 自备（未冒用 Sunrise/官方 ID） | ✅（本轮补齐） |
| 许可传导 | Shield §4：收到软件者仍按 Shield + Additional Terms 获得授权，不得换成其他条款传导 Sunrise 衍生部分；**Required Notice 随分发物传送**（"Copyright The Sunrise contributors (https://github.com/sunrise-org/sunrise)"） | **此前缺失，v0.2.71 新增 THIRD_PARTY_NOTICES.md**，后续需随发布物/仓库长期维护 | ✅（本轮补齐） |

另据上游 docs/forking.md：**Microsoft 登录的 Azure 应用注册与 Mojang 审批不随
代码许可传递**——fork 必须自建 Azure 应用并走 aka.ms/mce-reviewappid 审核后才能
内置 client ID（Modrinth/Pojav/sunrise-launcher 均为这一模式）；当前「使用者自备
client_id」模式不冒用他人凭据、方向合规，但注意新注册应用未过审会被
`login_with_xbox` 403 拒绝（上游文档实锤），所以长期解只有自有应用 + 提审。

## 4. 本项目逐项审计（v0.2.71 时点，代码/发布物实证）

### 4.1 红线（必须整改）

| # | 红线 | 实证 | 违反条款 |
| --- | --- | --- | --- |
| R1（✅ 已整改） | **horizon 资产包分发 vanilla 游戏文件**（已移除 `horizon.rs` `BUNDLE_URL` 与 `horizon_download` 命令）：启动器运行时整仓下载 `Gsjsjzhznsz/horizon-26-3-web`（codeload tarball）并解包到 `<game_root>/horizon/` | `crates/quartz-core/src/horizon.rs` BUNDLE_URL（L26-27）。实测该仓 `fs/boot.tar.gz`（15.25MB）共 **21,531 个条目，其中 21,493 个（99.85%）为 `assets/minecraft`、`data/minecraft` 路径**（blockstates/atlases 等游戏数据与资产清单）；同目录另有 `worldgen.tar.gz`（3.95MB）、`biome-parameters.tar.gz` | Usage Guidelines「Do NOT redistribute … game files」——第三方仓库承载 vanilla 提取物即再分发（无论引擎只消费其中字体） |
| R2（✅ 已整改） | **CI 自动发布 sunrise 修补产物（派生资源）401MB**（已从 `runtime-assets` 删除 `sunrise-prepared-26.3.tar.xz`，并移除 `PREPARED_BUNDLE_URL` 与 `sunrise_fetch_prepared`）：每次推送后 `ci.yml` `sunrise-prepared` 腿（L92-147）自动跑 sunrise-prepare，把 `.local/sunrise-client/26.3` 打包并以 --clobber 覆盖上传到 runtime-assets Release | `sunrise-prepared-26.3.tar.xz` **401,328,396 字节**，github-actions[bot] 上传（2026-12-11 00:50 UTC 实查）；launcher 端 `crates/quartz-core/src/sunrise.rs` `PREPARED_BUNDLE_URL`（L241）运行时下载解包 | 同上——sunrise-prepare 产物是 vanilla jar 的 alteration（上游明文 "never commit or share them"）；自建渠道分发同样在禁止之列 |

### 4.2 合规项

| 审计项 | 状态 | 证据（代码/发布物） |
| --- | --- | --- |
| Java 链路版本清单 | ✅ 官方 | `piston-meta.mojang.com/mc/game/version_manifest_v2.json`（meta.rs；镜像档仅转发官方原件） |
| Java 链路库文件 | ✅ 官方 | `libraries.minecraft.net`（meta.rs LIBRARIES_BASE） |
| Java 链路资源文件 | ✅ 官方 | `resources.download.minecraft.net`（meta.rs/mirror.rs），sha1 为官方清单原值 |
| Java 链路客户端 jar | ✅ 官方 | 版本 JSON 内官方 URL 下载（含 sha1 校验） |
| Sunrise 链路下载源 | ✅ 官方（上游对齐） | `quartz-core/src/sunrise.rs` 与 sunrise-launcher 管线字节级对齐：piston-meta 官方源 + sha1 钉住；**设备端修补已支持**（2026-12-07 起 Termux openjdk-25 + APK 内置 sunrise-prepare，`ensure_prepare_kit`），R2 的预修补包只是备选通道 → 整改后不影响功能闭环 |
| 正版登录 | ✅ 官方链路 | 微软设备码 OAuth（login.microsoftonline.com → XBL → XSTS → api.minecraftservices.com，auth/microsoft.rs），凭据不落自建服务器；client_id 使用者自备，未冒用他人凭据（升级路线见 §6-4） |
| 离线模式 | ⚠️ 灰色 → 已警示 | 不校验购买状态；v0.2.71 起登录入口带 EULA 警示（HMCL/常见启动器同款口径），仅定位「已购玩家单机/局域网」 |
| rustmc 原生引擎 | ✅ 自研无外部资产 | `quartz-rustmc` v1 世界与渲染为本仓自研（程序化地形 + 程序化材质 + 内嵌字图集），无需任何外部资产包（crate 文档原句） |
| 商标/外观 | ✅ 合规 | 产品品牌 Quartz 自有；"Minecraft" 仅描述性使用；无官方 logo；v0.2.71 起设置→关于带四要素合规声明 |
| 商业化 | ✅ 合规 | 开源免费、无广告无内购（Axolotl 因 GPL 无此约束，但 Sunrise fork 义务同样要求免费，见 §3） |
| APK 内置物 | ✅ 无游戏内容 | 仅启动器 so + 引擎 so（代码）+ OpenJDK（GPL-2.0+Classpath 自带许可允许再分发）；无 .jar/.minecraft 资产捆绑 |

### 4.3 许可元数据（低优先级但需统一）

- 根 `LICENSE` = **AGPL-3.0**；而 workspace `Cargo.toml`（L24）与
  `sunrise-native`/`sunrise-embed`/`shell-tauri` 各 crate 的 `license` 字段为
  **GPL-3.0-or-later** —— 两处口径不一致，需项目方定夺后统一（注意：无论选哪个，
  Sunrise 衍生部分仍受 Shield + Additional Terms 约束，§4 的传导条款不可被仓库
  自身许可覆盖）。
- `reference/zl2/` 为 **ZalithLauncher2（GPL-3.0，MovTery）参考件**：仅
  `KopperZinkRenderer.kt` 保留原 GPL 头；经查 `egl_bridge.c`/`gl_bridge.c` 等
  **未被任何构建目标编译/链接**（apps 内引用均为「参照实现」注释），属于仓库内
  参考拷贝 —— 已在 THIRD_PARTY_NOTICES.md 注明来源与许可，建议后续移出主分发
  路径或补齐各文件出处头。
- `keystore/quartz-debug.keystore` 入库为 debug 签名（可复现构建），不含 release
  密钥，无泄露风险。

## 5. v0.2.71 落实的措施

1. **设置 → 关于 → 「Minecraft EULA 合规声明」卡**：非官方声明 + 商标归属 +
   文件来源说明 + 授权要求 + EULA/Usage Guidelines 链接（Rust 启动器生态
   通行四要素，sunrise/WUHUICL 同款模板）。
2. **离线登录警示**（账号页登录弹窗）：明示仅限已购玩家单机/局域网，
   引导正版用户走微软登录。
3. **日志「启动即落盘」根因闭环**（用户报告「就算启动器启动什么都不干都应该
   要有 log」）：真机根因是 `run()` 最先 `eventlog::init()` 时存储根还是回退
   路径，`init_storage` 切根后句柄仍写旧根文件（日志页只扫当前根 → 永远不可见）。
   新增 `eventlog::reinit()` 在切根后重定向句柄；启动器启动/存储诊断事件在根
   注入后落盘；新增 `log_event` 命令把 UI 事件（页面切换/登录动作）与任务流
   全链（下载/导入/引擎启停，按阶段去重）逐条写入 `launcher-YYYYMMDD.log`。
4. **README 非官方声明块**：四要素 + 基于 Sunrise 署名（§3e）。
5. **THIRD_PARTY_NOTICES.md**：Sunrise（Shield + Additional Terms + Required
   Notice + 署名与链接）、Horizon（MIT）、ZalithLauncher2 参考件（GPL-3.0）、
   OpenJDK 等，满足 Shield §4 的通知传导义务。
6. **本审计文档（Rust 生态对标修订版）**：作为后续版本的合规基线，发版前逐行
   复核 §4 表格与 §7 清单。

## 6. 红线整改路线图（P0，建议 v0.2.72 落地）

1. **停发 sunrise-prepared（R2）**：
   - `ci.yml` 删除/停用 `sunrise-prepared` 腿的 Release 上传步（保留 artifact
     级内部验证也可以，但不再对外发布）；
   - runtime-assets Release 撤下 `sunrise-prepared-26.3.tar.xz` 与其 `.sha1`；
   - launcher 端「一键获取修补产物」改为三选一（均已具备/部分具备）：
     ① 设备端修补（Termux openjdk-25 + 内置 sunrise-prepare，官方源下载 + 本地
     prepare，对齐上游「玩家机器上、owner 账号」例外条款）；② 桌面修补 +
     `import_prepared` 本地导入（iOS 沙盒备选）；③ 删除在线下载入口。
2. **撤下 horizon 资产包（R1）**：rustmc 原生链只消费字体 —— 将字形来源改为
   内嵌（现有内嵌中文字图集）或直接取自开源 Unifont 上游，`horizon.rs` 停用
   `BUNDLE_URL` 整仓下载；`horizon-26-3-web` 仓清理 vanilla 提取物。
3. **owner gate 移植**：Sunrise 原生链路启动前对微软账号做
   `entitlements/mcstore` 校验（对齐 sunrise-launcher 设计，上游
   docs/microsoft-account.md），离线可玩但启动器不主动提供入口。
4. **自有 Azure 应用 + Mojang App ID 审核**：注册 Quartz 自有 Azure 应用
   （Personal accounts only + public client flows），提交
   aka.ms/mce-reviewappid，过审后内置自有 client_id（Modrinth/Pojav/
   sunrise-launcher 同级做法，消除「使用者自备」门槛）。
5. **许可元数据统一**：根 LICENSE 与 workspace license 字段二选一对齐；
   THIRD_PARTY_NOTICES 随每次发布复核。
6. **Release 文案禁句复核**：避免「免费玩 Minecraft」「无需正版」类表述
   （各商店对非官方 Minecraft 应用亦有同款声明要求）。

## 7. 发版前复核清单

- [ ] 子模块指针 = 8d520dc（`git ls-tree origin/main third_party/sunrise`）
- [ ] §4.1 两红线状态更新（R1/R2 整改后改为「已整改」并记录日期）
- [ ] 设置→关于 EULA 卡四要素在位（真机截图核验）
- [ ] 离线登录警示在位
- [ ] Release 文案无违禁表述；资产名 ASCII
- [ ] THIRD_PARTY_NOTICES.md 与当版发布物一致
