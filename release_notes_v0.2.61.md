# Quartz v0.2.61 —— Rust MC iOS 触摸崩溃热修 + 游戏内退出入口

## 一、iOS 触摸必崩根修（真机复盘：`-[UITouch copyWithZone:]`）

用户真机（LiveContainer 侧载）崩溃栈：`QuartzRustMcView pushTouch:phase:`
抛 `-[UITouch copyWithZone:]: unrecognized selector`，一触摸即炸。定性：

- 指针登记原用 `NSMutableDictionary<UITouch *, NSNumber *>`，以 `UITouch`
  为 key —— 字典插入时对 key 调 `copyWithZone:`，而 `UITouch` 不实现
  `NSCopying` → Began 事件一到即抛异常；
- 画布全屏盖在 keyWindow 顶层（WebView 之上），崩溃后触摸必炸、启动器
  UI 不可达 →「用不了而且无法停止」（被困）。

修复（QuartzRustMcUi.m）：登记容器改 **`NSMapTable` strong/strong**
（object personality = hash/isEqual 身份语义，永不 copy key；`UITouch`
同一触摸会话内 UIKit 保证同一实例，身份键天然成立）。`objectForKey: /
setObject:forKey: / removeObjectForKey:` 三处同步换 API。

## 二、游戏内退出入口（根治「无法停止」，双端同款）

iOS 画布全屏盖住 WebView，启动器页的「停止」按钮在游戏运行期不可达，
且引擎 HUD 无退出按钮 —— 即使不崩，用户也会被困在游戏里。本版补齐：

- **引擎**（quartz-rustmc input.rs）：`InputState` 增右上角退出触区
  （180×110 px，相对屏幕右上角；分区抢占顺序：退出 > 摇杆 > 跳跃 >
  视角；screen 未初始化时不判定防首帧误退；`take_quit_requested()`
  单次触发单次消费）；
- **iOS**（engine.rs）：主循环 drain 后检查退出意图 → 跳出主循环 →
  状态写 `stopped` → **引擎线程退出时无论成败都摘除画布视图**
  （`quartz_rustmc_ui_stop` 兜底，异常退出不再残留被困黑屏）；
- **Android**（android.rs）：同款触区 → `android_main` 返回 =
  NativeActivity 结束（系统返回键之外的显式退出通道）；
- **HUD**：右上角绘制「退出」文字按钮（与触区口径对齐，首行诊断信息
  按宽截断避让）；操作提示更新为「左下区域移动 · 右侧滑动转视角 ·
  右下跳跃 · 右上角退出」；
- **字体图集**：补「退 / 出 / 上」三字形（gen_rustmc_font.py 重生成，
  155 字形，幂等输出）；
- **UI**（RustMcPage）：运行中提示改为「游戏内点右上角『退出』按钮可
  随时回到本页」。

## 三、验证

- `cargo fmt --check` / `cargo clippy --workspace --all-targets -D
  warnings`：零告警；
- `cargo test --workspace`：200 passed（quartz-rustmc 56，含新增
  `quit_button_requests_exit`（未初始化防误退 / 触发与复位 / Moved 不
  触发 / 不吞其他分区指针）与 `quit_zone_covered_small_screens`
  （小屏 720px / 平板 2732px 触区全覆盖）2 个新测试）；
- `cargo check -p quartz-rustmc --target aarch64-apple-ios`：通过；
- `cargo check -p rustmc-native --target aarch64-linux-android`：通过；
- 字体图集重生成后 HUD 全部文案字符逐一断言收录。

## 产物

- iOS：`Quartz-0.2.61-ios-arm64.ipa`（侧载重签）+ `.tipa`（TrollStore）
- Android：`Quartz-v0.2.61.apk`（Rust MC 同款退出入口）
