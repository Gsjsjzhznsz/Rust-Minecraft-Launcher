## Quartz iOS · Q11E

- iOS 26+ TXM 的外部 Java 现在会启用 Amethyst 的 mirrored dyld 绕过：先由 JIT26 脚本处理 `JIT26PrepareRegionForPatching`（command 4），再 `vm_remap` dyld 页并写入跳转。iOS 18 的 direct 路径保留。
- 新脚本 `Quartz-JRE17-Q11E.js` 同时支持 JRE 17 的旧 0x69 映射、`commands[3]` 和 `commands[4]`，默认不自动 detach，适合外部 JRE 启动前和后续 libjvm 映射。脚本自带 Q11E 命令日志。
- 仍不含 JRE；`Quartz-JRE17-Q10F-r2.js` 不再随本轮打包。iOS 26 非 TXM 的硬件断点路径尚未实现。
- IPA 仍由 `new-architecture.yml` 构建，旧的 `Q11D` 产物保留用于回退。

覆盖安装后，用 StikDebug 选择 `Quartz-JRE17-Q11E.js`，确保 JIT 会话保持连接，再启动外部 Java 17 的原版 1.20.1。测试后提供 quartz-probe.log、quartz-q11e-jvm.log、quartz-latest.log 和 StikDebug 的脚本日志。

Q11E 只增加 iOS 26 mirrored 单元测试对应的脚本命令和路径；M3 / iOS 18.3.2 仍用 direct，不应改变此前行为。若外部 JRE 仍报 code signature / Team ID，查看 quartz-probe.log 的 Q11E JIT flags、bypass 结果和系统日志中的 Q11E bypass 行。A20 / iOS 27.0.1 作为第二台验证，成功前不要把 Q11E 标为跨系统通过。
