#!/usr/bin/env python3
"""生成 quartz-rustmc 内嵌中英文字图集（v0.2.59 Rust MC 原生引擎 v1）。

产出（供 crates/quartz-rustmc/src/fontmap.rs include_bytes! 内嵌）：
- crates/quartz-rustmc/assets/font.png   RGBA 位图字页（白色字形 + 透明背景）
- crates/quartz-rustmc/assets/font.json  字形清单 {"cell","cols","glyphs":[...]}

规则：
- 第 i 个字形落在 col=i%cols, row=i//cols 的 cell×cell 格子里，居中绘制；
- 字形白色（渲染端乘色调制），alpha 即抗锯齿边缘；
- 引擎 HUD 文案（见 CJK_STRINGS）+ ASCII 可打印字符全量收录；
- 重跑幂等：字形清单不变则输出字节稳定（本脚本无随机源）。
"""

import json
import math
import os

from PIL import Image, ImageDraw, ImageFont

FONT_PATH = "/usr/share/fonts/truetype/chinese/NotoSansSC-Regular.ttf"
OUT_DIR = "/home/z/my-project/crates/quartz-rustmc/assets"
CELL = 24
COLS = 16
FONT_SIZE = 18

ASCII_GLYPHS = [chr(c) for c in range(32, 127)]

# 引擎 HUD / 状态标签会用到的全部中文文案（按需扩充，缺字会渲染为空格）。
CJK_STRINGS = [
    "已停止",
    "初始化中",
    "运行中",
    "错误",
    "单机",
    "联机",
    "区块",
    "坐标",
    "种子",
    "昵称",
    "玩家",
    "已暂停",
    "已加载",
    "待加载",
    "世界生成中",
    "按住左下区域移动",
    "右侧滑动转视角",
    "右下按钮跳跃",
    "右下跳跃",
    "右上角退出",
    "石英原生引擎",
    "帧率",
    "·，",
]

def main() -> None:
    cjk = []
    for s in CJK_STRINGS:
        for ch in s:
            if ord(ch) > 127 and ch not in cjk:
                cjk.append(ch)
    glyphs = list(dict.fromkeys(ASCII_GLYPHS + cjk))

    rows = math.ceil(len(glyphs) / COLS)
    img = Image.new("RGBA", (CELL * COLS, CELL * rows), (0, 0, 0, 0))
    draw = ImageDraw.Draw(img)
    font = ImageFont.truetype(FONT_PATH, FONT_SIZE)

    for i, g in enumerate(glyphs):
        col, row = i % COLS, i // COLS
        x0, y0, x1, y1 = draw.textbbox((0, 0), g, font=font)
        w, h = x1 - x0, y1 - y0
        px = col * CELL + (CELL - w) / 2 - x0
        py = row * CELL + (CELL - h) / 2 - y0
        draw.text((px, py), g, font=font, fill=(255, 255, 255, 255))

    os.makedirs(OUT_DIR, exist_ok=True)
    png_path = os.path.join(OUT_DIR, "font.png")
    json_path = os.path.join(OUT_DIR, "font.json")
    img.save(png_path)
    with open(json_path, "w", encoding="utf-8") as f:
        json.dump(
            {"cell": CELL, "cols": COLS, "glyphs": glyphs},
            f,
            ensure_ascii=False,
            separators=(",", ":"),
        )
    print(f"glyphs={len(glyphs)} rows={rows} size={img.size[0]}x{img.size[1]}")
    print(f"wrote {png_path} ({os.path.getsize(png_path)} B)")
    print(f"wrote {json_path} ({os.path.getsize(json_path)} B)")


if __name__ == "__main__":
    main()
