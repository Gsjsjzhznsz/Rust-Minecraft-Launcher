## Quartz iOS · Q10F

- 原版 1.20.1 聚焦的 EditBox 内直接预览拼音，选字或取消时恢复原选区，候选文字只提交一次。其他输入控件保留选字上屏。Keyboard 映射再次触发时收起键盘，无需发送 Esc，不依赖按钮名称或位置。
- 长按「保存」输入键位名称，默认 default，写入成功后自动应用并关闭。旧版正在使用的经典键位迁移至 controlmap/default.json，遇到不同的同名旧布局会先备份。另存名称不会覆盖其他已有文件。
- iOS 26+ 使用 Quartz-JRE17-Q10F-r2.js，沿用 Amethyst 的首次映射后断开策略。记录映射耗时与断开回执。持续停帧时额外采样游戏线程。

覆盖安装后确认原键位位置。分别从设置和游戏内保存，重开核对名称和位置。在聊天框输入 dan，依次测试改拼音、选字、取消、连续输入和 Keyboard 开关。记录问题时提供 quartz-probe.log、quartz-q10f-jvm.log、quartz-latest.log，输入截图请使用测试文字。
