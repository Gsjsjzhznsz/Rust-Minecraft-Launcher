# Rust MC 原生引擎（quartz-rustmc）架构与上游对齐说明

> v0.2.59 落地文档。对应实现：`crates/quartz-rustmc/`、
> `apps/shell-tauri/src-tauri/src/rustmc_bridge.rs`、
> `gen/apple/Sources/QuartzIosBridge/QuartzRustMcUi.m`、
> `.github/workflows/android.yml`（librustmc.so 打包）。

## 1. 上游事实修正（2026-12 调研结论）

- 上游 **Horizon = `horizon-rust/horizon`**（作者 Ludovic Marie / playhorizon.dev，
  MIT）：**纯 Rust + wgpu 原生重写的 Minecraft Java 26.3 客户端，运行期零 Java
  零 JIT**（不存在 JVM；WASM 只用于模组沙箱）。产品侧此前的「WebView/WASM +
  COOP/COEP」印象来自第三方浏览器 fork（`nobuildersnotools/horizon-web`），
  与本体无关 —— Quartz 的 ④ 方案（内嵌 WebView 跑 horizon 快照）因此被
  用户否决并整体拆除，v0.2.59 起改为本仓自研原生引擎对齐该路线。
- 移动端原生形态已验证存在：Android（Starling fork，wgpu/Vulkan）。
- **红线（法律与上游规则双约束）**：Horizon 与 Quartz 都不得分发 Mojang
  资产 —— 官方从不发布「26.3 asset pack」，制备资源必须由玩家用自己合法
  副本在本地生成。Quartz v1 引擎零外部资产包（程序化地形/材质 + 内嵌字体），
  天然合规；未来若接 Horizon 生态（`.hmod` 模组、exporters 制备链），同样
  只做「本地制备」，不做分发。
- 复用许可：MIT 代码可依赖（如 `horizon-mods` 的 .hmod 读取库）；MS 登录
  必须自注册 Azure 应用；复用代码取最新源（上游曾清除三段污染代码）。

## 2. 冻结契约（三方：壳层桥 / ObjC 胶水 / 引擎 crate）

```text
rustmc_ios_start(view, cfg_json, out_err, len) -> c_int      iOS 壳层直调
rustmc_ios_stop() -> c_int                                   iOS 壳层直调
rustmc_slp_ping(host_json, out_json, len) -> c_int           全平台导出
rustmc_ios_touch(x, y, phase, pointer_id)                    ObjC 触摸入口
android_main(AndroidApp)                                     NativeActivity 入口
```

- 启动配置 `launch.json`（壳层写入，键序无关）：`data_dir/seed/render_distance/
  backend/nickname/sensitivity/server`；引擎侧 `cfg.rs` 与壳层
  `rustmc_bridge::build_launch_cfg` 双侧钳制同规则。
- 运行态唯一事实来源：`<game_root>/rustmc/engine-status.json`（每秒原子
  覆写，键 `state/backend/fps/chunks_loaded/chunks_pending/error/uptime_s`）。

## 3. 引擎分层（crates/quartz-rustmc/src/）

| 模块 | 职责 | 平台无关 |
|---|---|---|
| `world.rs` | 16×128×16 区块、SplitMix64 三倍频 value-noise 高度图（30+n×30，水位 38）、区块内足迹门控确定性树、`evict_chunk` 远端回收 | 纯 std |
| `mesher.rs` | 面剔除网格（缺失区块=Air 语义 + 邻居到位重网格化）、水面仅顶面下沉 1/16、CCW 绕序叉积单测锁定 | 纯 std |
| `atlas.rs` | 程序化材质图集 256×256（11 瓦片，与 Tile 索引逐位一致，字节级确定性） | 纯 std |
| `fontmap.rs` | 内嵌中文字图集（`assets/font.png` + `font.json`，脚本
`scripts/gen_rustmc_font.py` 生成，Noto Sans SC 152 字形） | png |
| `input.rs` | 全局触摸队列 + 虚拟操控状态机（左下摇杆/右侧视角/右下跳跃） | std+Mutex |
| `math.rs` | 手写 Mat4（RH-ZO 透视 / look_at / 像素正交），无 glam 依赖 | 纯 std |
| `render.rs` | wgpu 24：双管线（世界+雾 / HUD+alpha 混合）、iOS CoreAnimationLayer 与 Android ANativeWindow 双 surface 路径 | wgpu |
| `engine.rs` | 主循环：视角→物理（AABB 分轴碰撞，未加载区块视为墙）→区块调度（生成 4/帧、网格 2/帧、驱逐）→绘制→状态落盘；iOS 引擎线程入口 | wgpu |
| `android.rs` | NativeActivity 生命周期（Pause 挂起 / Destroy 退出 / 窗口重建即重建 Gpu） | android-activity |
| `ping.rs` | SLP 直连测速（varint/握手/状态帧，2MiB 上限，键名对齐 UI types.ts snake_case） | std+serde_json |

## 4. 平台接线

- **iOS**：`QuartzRustMcUi.m` 主线程建 CAMetalLayer 画布（tag 0x52555354）
  → 引擎线程 `CoreAnimationLayer` 口径建 Surface；每帧主队列同步轮询像素
  尺寸（旋转/分屏跟随）；触摸经 `rustmc_ios_touch` 投递。引擎 AOT 静态链入
  `libapp.a`，随包签名，无任何运行期可执行内存生成。
- **Android**：Manifest `NativeActivity` + `lib_name=rustmc` 自动装载
  cdylib；壳层只写 `launch.json` 镜像 + Intent 拉起；输入经
  `input_events_iter` 映射为与 iOS 同构的 TouchEv。
- **CI**：`android.yml` 已构建并打包 `librustmc.so`；iOS 侧引擎随
  `libapp.a` 链入（无需额外打包步骤）。

## 5. 验证状态（2026-12-05）

- 宿主：workspace 198 单测全绿（quartz-rustmc 54 + quartz-core 136 + ffi 8），
  `cargo fmt --check` 干净。
- 交叉检查：`cargo check --target aarch64-apple-ios` 与
  `--target aarch64-linux-android` 均 0 error（真机渲染待 CI 产物装机验证）。
- 已知 v1 边界：联机仅测速不进服；水无侧面；树不出区块边缘 2 格；
  渲染距离 4..16。均为刻意取舍，进 v2 再解。
