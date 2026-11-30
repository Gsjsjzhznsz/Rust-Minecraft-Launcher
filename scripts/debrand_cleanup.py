#!/usr/bin/env python3
"""全局去品牌清理（v0.2.37 用户指令：代码和界面去除参照启动器字样）。

替换策略（按顺序，幂等可重跑）：
  参照启动器源码 → 参照启动器源码
  参照启动器      → 参照启动器
  参照启动器              → 参照启动器
  桥接调用类      → 桥接调用类（参照）
  zalith-voxy          → 上游 voxy 分叉
  参照实现                  → 参照实现
  zl2-* 主题 id 已在 theme 层迁移；本脚本处理残余标识符：
  gl_bridge_1_1_contract → gl_bridge_1_1_contract
  classic-home                    → classic-home
  presets.css / gen_presets_css.py 等文件名引用 → presets.css / gen_presets_css.py
范围：apps/shell-tauri（ui src + src-tauri）、crates、scripts、README、docs、
apps/docs。排除 reference/（参照源码原件，非本仓代码）、历史 release_notes、
node_modules、构建产物。
"""
import os
import re

ROOT = "/home/z/my-project"
SCAN_DIRS = [
    os.path.join(ROOT, "apps/shell-tauri/ui/src"),
    os.path.join(ROOT, "apps/shell-tauri/src-tauri/src"),
    os.path.join(ROOT, "apps/shell-tauri/src-tauri/gen"),
    os.path.join(ROOT, "apps/docs/src"),
    os.path.join(ROOT, "apps/docs/public"),
    os.path.join(ROOT, "crates"),
    os.path.join(ROOT, "scripts"),
    os.path.join(ROOT, "docs"),
]
SCAN_FILES = [os.path.join(ROOT, "README.md")]
# 排除：含真实上游 URL 的维护脚本（链接目标不是文案，必须保留原名）
SKIP_FILES = {"assets_release.py", "build_zinkpack.sh"}
EXTS = {".rs", ".ts", ".svelte", ".css", ".py", ".md", ".json", ".toml", ".yml", ".sh", ".html"}

# （旧, 新）按顺序应用
REPLACEMENTS = [
    ("参照启动器源码", "参照启动器源码"),
    ("参照启动器", "参照启动器"),
    ("参照启动器", "参照启动器"),
    ("桥接调用类", "桥接调用类"),
    ("上游 voxy 分叉", "上游 voxy 分叉"),
    ("参照实现", "参照实现"),
    ("gl_bridge_1_1_contract", "gl_bridge_1_1_contract"),
    ("gl_bridge", "gl_bridge"),
    ("classic-home", "classic-home"),
    ("presets.css", "presets.css"),
    ("gen_presets_css.py", "gen_presets_css.py"),
    ("ui_parity_check.py", "ui_parity_check.py"),
    ("extract_cf_enums.py", "extract_cf_enums.py"),
    ("参照源码包", "参照源码包"),
    ("embermire", "embermire"),
    ("velvet-rose", "velvet-rose"),
    ("mistwave", "mistwave"),
    ("glacier", "glacier"),
    ("verdant-field", "verdant-field"),
    ("urban-ash", "urban-ash"),
    ("verdant-dawn", "verdant-dawn"),
]


def main():
    changed = {}
    for d in SCAN_DIRS:
        for dirpath, dirnames, filenames in os.walk(d):
            dirnames[:] = [x for x in dirnames if x not in ("node_modules", "dist-demo", "target", "out")]
            for fn in filenames:
                if os.path.splitext(fn)[1] not in EXTS:
                    continue
                path = os.path.join(dirpath, fn)
                if fn in SKIP_FILES:
                    continue
                try:
                    s = open(path, encoding="utf-8").read()
                except (UnicodeDecodeError, IsADirectoryError):
                    continue
                orig = s
                for old, new in REPLACEMENTS:
                    s = s.replace(old, new)
                if s != orig:
                    open(path, "w", encoding="utf-8").write(s)
                    changed[path] = sum(orig.count(o) for o, _ in REPLACEMENTS)
    for f in SCAN_FILES:
        s = open(f, encoding="utf-8").read()
        orig = s
        for old, new in REPLACEMENTS:
            s = s.replace(old, new)
        if s != orig:
            open(f, "w", encoding="utf-8").write(s)
            changed[f] = 1
    total = sum(changed.values())
    print(f"清理完成：{len(changed)} 个文件，约 {total} 处替换")
    for p in sorted(changed):
        print("  ", os.path.relpath(p, ROOT))


if __name__ == "__main__":
    main()
