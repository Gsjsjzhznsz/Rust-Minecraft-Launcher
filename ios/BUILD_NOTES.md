## Quartz iOS · Q10F

- 游戏画面顶部预览系统输入法的组合文本，选定候选后再将已提交字符批量交给 C 输入队列。Keyboard 映射再次触发时收起键盘，无需发送 Esc，不依赖按钮名称或位置。
- 长按「保存」输入键位名称，默认 default，写入成功后自动应用并关闭。旧版正在使用的经典键位迁移至 controlmap/default.json，遇到不同的同名旧布局会先备份。另存名称不会覆盖其他已有文件。
- XcodeGen 和 ldid 下载校验与原生、Java 测试并行。保留 iOS 宿主缓存、JRE 17 和独立脚本 ZIP。

覆盖安装后确认原键位位置。分别从设置和游戏内保存，重开核对名称和位置。在聊天框输入 dan，依次测试改拼音、选字、取消、连续输入和 Keyboard 开关。记录问题时提供 quartz-probe.log、quartz-q10f-jvm.log、quartz-latest.log，输入截图请使用测试文字。
