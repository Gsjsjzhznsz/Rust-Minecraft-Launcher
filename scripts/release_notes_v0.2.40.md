# v0.2.40

主启动键 IPC 参数崩溃修复（2026-12-01 用户实机报错「invalid args `quickPlayServer` for command `launch_game`: invalid type: map, expected a string」）：

## ① 主版本卡启动键全挂修复

- 根因：主页版本行启动按钮写成了 `onclick={launch}` 直传——Svelte 会把 **MouseEvent 事件对象**作为第一个实参塞进 `launch(quickPlayServer?: string)`，事件对象经 IPC 序列化成 map 传到 Rust 侧 `quick_play_server: Option<String>`，Tauri 参数校验直接拒绝：`invalid args quickPlayServer for command launch_game: invalid type: map, expected a string`。**点主启动键必炸**（服务器卡快速联机走的是箭头包装不受影响）。
- 修复：按钮改 `onclick={() => launch()}`；同批补防御——`launch()` / `doLaunch()` 入口统一过 `sanitizeQuickPlayServer()`（非字符串/空串一律视为未传），今后任何直传类回归只会退化为「不带快速联机参数启动」，不再阻塞启动本身。
- 顺带收益：消掉 1 个既有 svelte-check 类型错误（handler 签名不匹配），错误数 60 → 59，零新增。

## 版本

- 0.2.39 → 0.2.40（tauri.conf + Cargo 同步）。
- 验收：svelte-check 零新增（59 错 = 基线减 1）+ build:demo 绿 + dist-demo 快照同步（index-Bo14Tr-v.js）。
