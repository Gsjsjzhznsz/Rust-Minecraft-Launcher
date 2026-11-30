# v0.2.39

安全区密度修复 + 渲染器安装回归修复 + Modrinth/联机下载镜像化（2026-12-01 用户裁定「还是没有修好各种资源依旧不行。屏幕安全区位置过大」）：

## ① 安全区过大修复（「屏幕安全区位置过大」）

- 根因：v0.2.38 的 WindowInsets → WebView 注入把**物理像素**直接当 CSS px 用，而 WebView 的 CSS px 是**密度无关像素（dp）**——注入值被放大 density 倍（2.75x 机型挖孔 ~100px 变 ~100dp，顶栏被顶出天际）。
- 修复：`injectSafeArea()` 统一除以 `displayMetrics.density` 后再注入（`%.2f` 格式，Locale.US 防小数点本地化），挖孔/刘海避让恢复真实 dp 值。

## ② 渲染器安装回归修复（「各种资源依旧不行」根因）

- 根因：v0.2.38 把 gl4es / NG-GL4ES 的 `egl_lib` 改成系统特殊值 `"libEGL.so"`（按裸名 dlopen，**故意不落渲染层目录**），但 `is_installed` 与安装后校验仍按 `dir.join(egl_lib).exists()` 判完整性 → **永假**——两个渲染器永远显示「未安装」、安装必报「渲染层安装不完整（缺 libEGL.so）」、启动 ensure 走同一死循环。启动预检 `probe_renderer_egl` 修了，磁盘校验两处漏了。
- 修复：新增 `SYSTEM_EGL_LIB` 常量 + `egl_lib_on_disk()` 辅助（系统特殊值返回 None 跳过磁盘校验），`is_installed` 与安装校验统一接入；回归测试钉死（gl4es 只落 gl_lib 即判已装 / nggl4es gl_lib+preload 两件 / mobileglues 缺文件仍判未装 / zink 缺 preload 仍判未装）。

## ③ Modrinth 文件下载接入 MCIM 镜像（「各种资源不行」补强）

- `mirror.rs` 候选链新增 Modrinth CDN 分支：`cdn.modrinth.com` → MCIM（mod.mcimirror.top，MCIM 官方域名替换规则）→ 官方直连兜底；此前模组文件只直连 Cloudflare（国内慢/抖动）。与 curseforge.rs 既有 MCIM 候选同语义（镜像优先、直连兜底）；MCIM 常量归一到 `mirror::MCIM_CDN`（curseforge 改 re-export，防双源漂移）。
- 说明：MCIM 只缓存 Mod（≤20MB），整合包/资源包/大文件未缓存时自动落直连，无害。

## ④ 联机内核下载接入镜像候选链（「各种资源不行」补强）

- `multiplayer.rs download_core` 原为**裸 `client.get` 直连 GitHub**（完全绕过镜像——渲染器/JRE 下载早已走候选链，联机是唯一漏网）：国内网络直连 GitHub Releases 极易握手超时/中途重置，内核经常「下载不了」。
- 修复：改走 `mirror::get_stream`（3 个 GitHub 加速代理 + 官方直连兜底）+ `mirror::next_chunk`（30s 流停滞检测）。

## 版本

- 0.2.38 → 0.2.39（tauri.conf + Cargo 同步）。
- 验收：quartz-core 103 测试全绿（101 + 新增 system_egl_special_value_skipped_in_completeness / modrinth_cdn_mcim_first_direct_fallback）+ 服务端资源全量核验（runtime-assets 18 资产直链 200、JRE 六项字节预校验与线上一致、SHA256SUMS 齐全）。
