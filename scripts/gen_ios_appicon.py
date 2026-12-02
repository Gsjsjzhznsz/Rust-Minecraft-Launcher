#!/usr/bin/env python3
"""生成 iOS AppIcon：从 apps/shell-tauri/app-icon.png 出 1024x1024 单尺寸图标。"""
from PIL import Image

SRC = "/home/z/my-project/apps/shell-tauri/app-icon.png"
DST = "/home/z/my-project/apps/shell-tauri/src-tauri/gen/apple/Assets.xcassets/AppIcon.appiconset/AppIcon-1024.png"

img = Image.open(SRC)
print(f"源图标: {img.size} {img.mode}")
if img.mode != "RGBA":
    img = img.convert("RGBA")
# App Store 图标要求无透明通道（透明会被拒/渲染黑块），铺到不透明底上
if img.size != (1024, 1024):
    img = img.resize((1024, 1024), Image.LANCZOS)
flat = Image.new("RGB", (1024, 1024), (16, 18, 24))
flat.paste(img, (0, 0), img)
flat.save(DST, "PNG")
out = Image.open(DST)
print(f"产出: {out.size} {out.mode} -> {DST}")
