## Quartz iOS · Q10A

- 根据 [Amethyst 默认布局 v8](https://github.com/AngelAuraMC/Amethyst-iOS/blob/f98c4133c72d39e06ceac42b57cc4477c52105fc/Natives/customcontrols/CustomControlsUtils.m#L226-L370) 适配固定触控层，移除临时三键。摇杆支持八向移动，Shift 和 Sprint 点按切换。Hide GUI 仅隐藏触控层，Show GUI 恢复。
- 世界内默认拖动只转视角。Left / Right / Middle Click 分别对应攻击、使用和选取。More 提供视角、调试、触屏攻击开关、聊天、软键盘与玩家列表。Runtime 暂作 1–9、丢弃和交换副手快捷栏。未引入上游编辑器或自定义 JSON 导入。
- C 管理方向判定、按键映射、鼠标状态及字符事件。窗口失焦释放按键，菜单保留直接点击和双指滚动。并行编译宿主测试库与 Java 入口。

从主页横屏启动原版 1.20.1，进入已有世界。边走边转向及跳跃，尝试挖掘、放置、切换物品、背包和暂停。切到后台再返回，检查松手后无持续移动。保存退出后冷启动检查世界变化。再次启动前导出 quartz-probe.log、quartz-q10a-jvm.log 和 quartz-latest.log。
