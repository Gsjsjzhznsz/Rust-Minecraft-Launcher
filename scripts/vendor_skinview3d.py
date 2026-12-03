#!/usr/bin/env python3
"""skinview3d UMD bundle → ESM vendor 转换（可重复执行）。

来源：npm pack skinview3d@3.4.2 → package/bundles/skinview3d.bundle.js
UMD 头剥掉、工厂体保留，封装为 const skinview3d = {} IIFE + 具名导出。
用法：python3 scripts/vendor_skinview3d.py [--bundle /path/to/skinview3d.bundle.js]
"""
import argparse
import pathlib
import subprocess
import tempfile

HEADER = ('!function(e,t){"object"==typeof exports&&"undefined"!=typeof module'
          '?t(exports):"function"==typeof define&&define.amd?define(["exports"],t)'
          ':t((e="undefined"!=typeof globalThis?globalThis:e||self).skinview3d={})'
          '}(this,function(e){')
TAIL = '});//# sourceMappingURL=skinview3d.bundle.js.map'
EXPORTS = ["SkinViewer", "PlayerObject", "IdleAnimation", "WalkingAnimation",
           "RunningAnimation", "FlyingAnimation", "SwimAnimation",
           "CrouchAnimation", "WaveAnimation"]
OUT = pathlib.Path("/home/z/my-project/apps/shell-tauri/ui/src/lib/vendor/skinview3d.esm.js")
LICENSE_OUT = pathlib.Path("/home/z/my-project/apps/shell-tauri/ui/src/lib/vendor/LICENSE.skinview3d")

BANNER = (
    "/* skinview3d 3.4.2（ESM 化自官方 UMD bundle）—— MIT License\n"
    " * Copyright (c) 2018-2026 bs-community (https://github.com/bs-community/skinview3d)\n"
    " * 三方依赖 three.js（MIT）已随 bundle 内联。\n"
    " * 转换脚本：scripts/vendor_skinview3d.py —— 请勿手改本文件。\n"
    " */\n"
)


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--bundle", default=None)
    args = ap.parse_args()
    if args.bundle:
        src = pathlib.Path(args.bundle).read_text(encoding="utf-8")
    else:
        with tempfile.TemporaryDirectory() as td:
            subprocess.run(["npm", "pack", "skinview3d@3.4.2"], cwd=td, check=True,
                           capture_output=True)
            import tarfile
            tgz = next(pathlib.Path(td).glob("*.tgz"))
            with tarfile.open(tgz) as tf:
                member = tf.extractfile("package/bundles/skinview3d.bundle.js")
                src = member.read().decode("utf-8")

    assert HEADER in src, "UMD 头不匹配（skinview3d 版本变了？核对 HEADER）"
    body = src[len(HEADER):]
    i = body.find(TAIL)
    assert i != -1, "UMD 尾不匹配"
    # 尾部 = 工厂体 ...e.Xxx=class{...}} + 工厂函数闭 } + IIFE 调 ) + 语句 ;
    esm_body = body[:i] + "})"
    out = (BANNER + "const skinview3d = {};\n(function(e){" + esm_body + "(skinview3d);\n\n"
           + "".join(f"export const {n} = skinview3d.{n};\n" for n in EXPORTS)
           + "export default skinview3d;\n")
    OUT.write_text(out, encoding="utf-8")
    if not LICENSE_OUT.exists():
        import tarfile, tempfile as tfd
        with tfd.TemporaryDirectory() as td:
            subprocess.run(["npm", "pack", "skinview3d@3.4.2"], cwd=td, check=True,
                           capture_output=True)
            tgz = next(pathlib.Path(td).glob("*.tgz"))
            with tarfile.open(tgz) as tf:
                LICENSE_OUT.write_bytes(tf.extractfile("package/LICENSE").read())
    print(f"OK {OUT} ({OUT.stat().st_size} 字节)")


if __name__ == "__main__":
    main()
