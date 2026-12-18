## Quartz iOS · Q11F

- A20 / iOS 27.0.1 的 Q11E 日志显示 `Q11E JIT flags computed=5 os=27 txm=1`，随后走入 direct，`vm_protect RX` 返回 `kr=2`，两个 dyld hook 都失败。Q11E 用 RX 探测决定是否 mirrored；A20 的探测结果为真，但 TXM 仍不允许直接改 dyld 页，因此这轮改为：iOS 26+ 且 TXM 的进程一律走 mirrored，不再依赖 RX 探测。
- `DeviceCanCreateRXMap` 的探测补上 Amethyst 原版写的页面首字；Q11F 同时保留 direct / mirrored 选择日志和 RX 探测值。
- JIT 脚本保持不变，仍是已发布并验证过命令结构的 `Quartz-JRE17-Q11E.js`（command 3/4、旧 0x69 映射、默认常驻）。Q11F IPA 打包同一个脚本；无需换脚本。
- iOS 18 direct 路径不变；iOS 26 非 TXM 的 hardware breakpoint 路径仍未实现，会明确报错。

用 Q11F IPA 覆盖安装，StikDebug 继续选 `Quartz-JRE17-Q11E.js`，保持连接后启动外部 Java 17 的原版 1.20.1。先看 `quartz-probe.log` 的 `Q11F selection`、`Q11F bypass using mirrored`、两个 `mirror hook` 和 `bypass=1`。

A20 之前缺少的不是 JS 命令，而是 mirrored 选择条件；Q11F 修正的是 C 侧选择。若仍停在 2%，提供 quartz-probe.log、quartz-q11f-jvm.log 和 StikDebug 的脚本日志。
