## Quartz iOS · Q10E

- 虚拟鼠标拖动只移动箭头。单指轻点抬起时才点击，超过 6 点或 300 毫秒、取消和多指操作不点击。显式按住 PRI 可拖动物品。相邻移动事件在 C 队列内合并。
- 游戏独立使用左右横屏，竖屏窗口下将画面和触控层一起旋转。设置页仍跟随启动器方向。游戏截图继续保留箭头并隐藏键位，三指轻点可检查编辑器。
- 启动时后台检查 Documents/java_runtimes 一级子目录的 release、libjli、libjvm 和 modules，只记录结构，仍使用内置 JRE 17。ANGLE 依赖核验与 IPA 压缩并行，两项均成功才允许上传。

竖持启动原版 1.20.1，先在菜单用 Mouse 拖过按钮，再轻点选中。进世界后旋转设备、转视角、测试背包 PRI 拖动与三指编辑。导出 quartz-probe.log、quartz-q10e-jvm.log、quartz-latest.log 及方向异常时的截图。
