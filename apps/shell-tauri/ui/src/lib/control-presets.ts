/* v0.2.42 控件预设库（用户裁定「把 Pojav 默认 FCL 默认 ZL2 默认控件也添加到
   下载的控件页面」）：三大主流启动器的默认布局模板（1280x720 画布等价重排，
   非逐字节拷贝——Quartz schema 与各启动器 schema 不同，取其排布/键位语义）。
   点「添加」即写入本地布局库，可再编辑后启用。 */
import type { ControlButton, ControlLayout } from "./types";

type Btn = Partial<ControlButton> & { id: string; label: string; x: number; y: number };

function mk(preset: string, list: Btn[]): ControlLayout {
  return {
    id: `preset-${preset}`,
    name: "",
    canvas: [1280, 720],
    buttons: list.map(
      (b): ControlButton => ({
        id: b.id,
        kind: b.kind ?? "key",
        key: b.key ?? null,
        mouseButton: b.mouseButton ?? null,
        hold: b.hold ?? null,
        scrollDelta: b.scrollDelta ?? null,
        action: b.action ?? null,
        label: b.label,
        x: b.x,
        y: b.y,
        w: b.w ?? 56,
        h: b.h ?? 50,
        visibility: b.visibility ?? "game",
        opacity: b.opacity ?? 1,
        doubleTapSprint: b.doubleTapSprint ?? null,
      }),
    ),
  };
}

/* 顶部功能键三套共用：Esc/背包/聊天/键盘/灵敏度（常显）。 */
function topRow(): Btn[] {
  return [
    { id: "esc", key: 256, label: "Esc", x: 1226, y: 10, w: 46, h: 40, visibility: "both" },
    { id: "bag", key: 69, label: "背包", x: 1172, y: 10, w: 46, h: 40, visibility: "both" },
    { id: "chat", key: 84, label: "聊天", x: 1118, y: 10, w: 46, h: 40, visibility: "both" },
    { id: "ime", kind: "special", action: "ime", label: "键盘", x: 1064, y: 10, w: 46, h: 40, visibility: "both" },
    { id: "sens", kind: "special", action: "sensitivity", label: "灵敏度", x: 1010, y: 10, w: 46, h: 40, visibility: "both" },
  ];
}

/* 1-9 热键横排（底部中央，游戏内显隐）。 */
function hotbar(): Btn[] {
  const out: Btn[] = [];
  out.push({ id: "whu", kind: "scroll", scrollDelta: 1, label: "▲", x: 369, y: 660, w: 46, h: 40 });
  for (let i = 1; i <= 9; i++) {
    out.push({ id: `h${i}`, key: 48 + i, label: String(i), x: 369 + i * 50, y: 660, w: 46, h: 40 });
  }
  out.push({ id: "whd", kind: "scroll", scrollDelta: -1, label: "▼", x: 869, y: 660, w: 46, h: 40 });
  return out;
}

/* Pojav 经典：WASD 十字（W 双击疾跑）+ 右下跳跃/潜行 + 左上系统键。 */
const pojav = mk("pojav", [
  ...topRow(),
  { id: "sprint", kind: "special", action: "sprint", label: "疾跑", x: 8, y: 10, w: 46, h: 40, visibility: "both" },
  { id: "debug", key: 290, label: "调试", x: 8, y: 56, w: 46, h: 40, visibility: "both" },
  { id: "persp", key: 293, label: "视角", x: 8, y: 102, w: 46, h: 40, visibility: "both" },
  { id: "pick", kind: "special", action: "pick", label: "取方", x: 8, y: 148, w: 46, h: 40, visibility: "both" },
  { id: "w", key: 87, label: "W", x: 70, y: 560, w: 56, h: 50, doubleTapSprint: true },
  { id: "a", key: 65, label: "A", x: 8, y: 618, w: 56, h: 50 },
  { id: "s", key: 83, label: "S", x: 70, y: 618, w: 56, h: 50 },
  { id: "d", key: 68, label: "D", x: 132, y: 618, w: 56, h: 50 },
  { id: "jump", key: 32, label: "跳跃", x: 1096, y: 516, w: 96, h: 50 },
  { id: "sneak", key: 340, label: "潜行", x: 1096, y: 572, w: 96, h: 50 },
  { id: "drop", key: 81, label: "丢弃", x: 1096, y: 628, w: 46, h: 40 },
  { id: "offh", key: 70, label: "副手", x: 1150, y: 628, w: 46, h: 40 },
  { id: "atk", kind: "mouse", mouseButton: 0, hold: true, label: "攻击开", x: 1096, y: 672, w: 96, h: 40 },
  ...hotbar(),
]);

/* FCL 默认：左下摇杆 + 右下跳跃/潜行大键 + 攻击/使用鼠标键簇。 */
const fcl = mk("fcl", [
  ...topRow(),
  { id: "sprint", kind: "special", action: "sprint", label: "疾跑", x: 8, y: 10, w: 46, h: 40, visibility: "both" },
  { id: "debug", key: 290, label: "调试", x: 8, y: 56, w: 46, h: 40, visibility: "both" },
  { id: "persp", key: 293, label: "视角", x: 8, y: 102, w: 46, h: 40, visibility: "both" },
  { id: "pick", kind: "special", action: "pick", label: "取方", x: 8, y: 148, w: 46, h: 40, visibility: "both" },
  { id: "stick", kind: "joystick", label: "摇杆", x: 16, y: 508, w: 180, h: 180 },
  { id: "jump", key: 32, label: "跳跃", x: 1050, y: 500, w: 120, h: 60 },
  { id: "sneak", key: 340, label: "潜行", x: 1050, y: 568, w: 120, h: 60 },
  { id: "atk", kind: "mouse", mouseButton: 0, label: "攻击", x: 1050, y: 636, w: 58, h: 52 },
  { id: "use", kind: "mouse", mouseButton: 1, label: "使用", x: 1112, y: 636, w: 58, h: 52 },
  { id: "drop", key: 81, label: "丢弃", x: 1174, y: 636, w: 46, h: 40 },
  { id: "offh", key: 70, label: "副手", x: 1174, y: 500, w: 46, h: 40 },
  ...hotbar(),
]);

/* ZL2 默认：摇杆 + 更全的动作键位（副手/疾跑键/分离攻击使用）+ 热键列右移。 */
const zl2 = mk("zl2", [
  ...topRow(),
  { id: "sprint", kind: "special", action: "sprint", label: "疾跑", x: 8, y: 10, w: 46, h: 40, visibility: "both" },
  { id: "debug", key: 290, label: "调试", x: 8, y: 56, w: 46, h: 40, visibility: "both" },
  { id: "persp", key: 293, label: "视角", x: 8, y: 102, w: 46, h: 40, visibility: "both" },
  { id: "pick", kind: "special", action: "pick", label: "取方", x: 8, y: 148, w: 46, h: 40, visibility: "both" },
  { id: "stick", kind: "joystick", label: "摇杆", x: 16, y: 490, w: 200, h: 200 },
  { id: "jump", key: 32, label: "跳跃", x: 1000, y: 470, w: 130, h: 60 },
  { id: "sneak", key: 340, label: "潜行", x: 1000, y: 538, w: 130, h: 60 },
  { id: "atk", kind: "mouse", mouseButton: 0, hold: true, label: "攻击开", x: 1000, y: 606, w: 130, h: 48 },
  { id: "use", kind: "mouse", mouseButton: 1, label: "使用", x: 1000, y: 662, w: 62, h: 48 },
  { id: "drop", key: 81, label: "丢", x: 1068, y: 662, w: 44, h: 48 },
  { id: "offh", key: 70, label: "副", x: 1116, y: 662, w: 44, h: 48 },
  { id: "chat2", key: 84, label: "聊天", x: 1164, y: 662, w: 44, h: 48 },
  { id: "bag2", key: 69, label: "包", x: 1164, y: 470, w: 44, h: 48 },
  ...hotbar(),
]);

export type ControlPreset = {
  id: string;
  name: string;
  desc: string;
  layout: ControlLayout;
};

export const CONTROL_PRESETS: ControlPreset[] = [
  {
    id: "pojav",
    name: "Pojav 经典",
    desc: "WASD 十字 + 右下跳跃潜行（PojavLauncher 默认排布）",
    layout: pojav,
  },
  {
    id: "fcl",
    name: "FCL 默认",
    desc: "左下摇杆 + 跳跃/潜行/攻击/使用（Fold Craft Launcher 默认排布）",
    layout: fcl,
  },
  {
    id: "zl2",
    name: "ZL2 默认",
    desc: "大摇杆 + 全动作键簇（ZalithLauncher2 默认排布）",
    layout: zl2,
  },
];
