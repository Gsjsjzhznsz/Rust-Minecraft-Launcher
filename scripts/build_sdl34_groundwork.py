#!/usr/bin/env python3
"""v0.2.44 SDL/LWJGL3.4 迁移地基包（v0.2.45 消费）。

从两个官方/参照来源收编 MC 26.3+ SDL3 支持所需的全部运行时材料：
  1. ZL2（参照实现）2.9 release APK：app_runtime/lwjgl/3.4.1 组件
     （官方 LWJGL 3.4.1 全 jar + bionic natives —— LWJGL 3.4.x 起 SDL
     绑定并入 liblwjgl.so 核心，无需独立 liblwjgl_sdl.so）。
  2. libsdl-org/SDL 官方 release 3.4.22 android devel 包：SDL3-3.4.22.aar
     （org.libsdl.app Java 层 + 各 ABI libSDL3.so，zlib 许可）。

产物 download/renderer-staging/lwjgl34-sdl-aarch64.zip：
  lwjgl/3.4.1/**          官方 LWJGL 3.4.1 jar + ZL2 构建 bionic natives
  sdl3/libSDL3.so         官方 AAR arm64-v8a 提取
  sdl3/SDL3-3.4.22.aar    官方 AAR 原样（gradle 可直接依赖）
  SHA256SUMS.txt

用法：python3 scripts/build_sdl34_groundwork.py --upload
"""
import argparse
import hashlib
import io
import json
import os
import subprocess
import sys
import urllib.request
import zipfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT_DIR = os.path.join(ROOT, "download", "renderer-staging")
CACHE = os.path.join(ROOT, ".ref-cache")
REPO = "Gsjsjzhznsz/Rust-Minecraft-Launcher"
TAG = "runtime-assets"
ASSET_NAME = "lwjgl34-sdl-aarch64.zip"

ZL2_APK_URL = "https://github.com/ZalithLauncher/ZalithLauncher2/releases/download/2.9/ZalithLauncher-2.9-arm64-v8a.apk"
SDL_DEVEL_URL = "https://github.com/libsdl-org/SDL/releases/download/release-3.4.22/SDL3-devel-3.4.22-android.zip"

os.makedirs(OUT_DIR, exist_ok=True)
os.makedirs(CACHE, exist_ok=True)


def sha256(path: str) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def cached(name: str, url: str) -> str:
    dest = os.path.join(CACHE, name)
    if os.path.exists(dest) and os.path.getsize(dest) > 0:
        print(f"[cache] {name} ({os.path.getsize(dest)//1048576} MB)")
        return dest
    print(f"[dl] {name} …")
    subprocess.run(["curl", "-sL", "-o", dest, url], check=True)
    return dest


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--upload", action="store_true")
    args = ap.parse_args()

    zl2 = cached("ZalithLauncher-2.9-arm64-v8a.apk", ZL2_APK_URL)
    sdl_dev = cached("SDL3-devel-3.4.22-android.zip", SDL_DEVEL_URL)

    out_zip = os.path.join(OUT_DIR, ASSET_NAME)
    zl = zipfile.ZipFile(zl2)
    members = [n for n in zl.namelist() if n.startswith("assets/app_runtime/lwjgl/3.4.1/")]
    assert members, "ZL2 2.9 内未找到 3.4.1 组件（上游结构变更？）"
    assert any(n.endswith("liblwjgl.so") for n in members), "3.4.1 natives 缺 liblwjgl.so"

    with zipfile.ZipFile(sdl_dev) as sd:
        aar_bytes = sd.read("SDL3-3.4.22.aar")
    aar = zipfile.ZipFile(io.BytesIO(aar_bytes))
    sdl3_arm64 = aar.read("prefab/modules/SDL3-shared/libs/android.arm64-v8a/libSDL3.so")

    with zipfile.ZipFile(out_zip, "w", zipfile.ZIP_DEFLATED) as out:
        for n in members:
            rel = n.removeprefix("assets/app_runtime/")
            out.writestr(rel, zl.read(n))
        out.writestr("sdl3/libSDL3.so", sdl3_arm64)
        out.writestr("sdl3/SDL3-3.4.22.aar", aar_bytes)

    # 契约自检：解包回读，关键件逐一定位
    with zipfile.ZipFile(out_zip) as v:
        names = v.namelist()
        for needle in [
            "lwjgl/3.4.1/lwjgl-3.4.1-merged-modules.jar",
            "lwjgl/3.4.1/natives/arm64-v8a/liblwjgl.so",
            "sdl3/libSDL3.so",
        ]:
            assert needle in names, f"关键件缺失：{needle}"
        inner = zipfile.ZipFile(io.BytesIO(v.read("lwjgl/3.4.1/lwjgl-3.4.1-merged-modules.jar")))
        sdl_classes = [n for n in inner.namelist() if n.startswith("org/lwjgl/sdl/")]
        assert len(sdl_classes) >= 500, f"org.lwjgl.sdl 类数异常：{len(sdl_classes)}"

    sums = os.path.join(OUT_DIR, "SHA256SUMS.txt")
    with open(sums, "w") as f:
        f.write(f"{sha256(out_zip)}  {ASSET_NAME}\n")
    print(f"[done] {out_zip} ({os.path.getsize(out_zip)//1048576} MB)")

    if not args.upload:
        print("[done] 仅打包（--upload 上传到 runtime-assets）")
        return

    token = subprocess.run(
        ["git", "config", "--get", "remote.origin.url"], capture_output=True, text=True, cwd=ROOT
    ).stdout.strip()
    token = token.removeprefix("https://").removesuffix("@*")
    token = token.split("@")[0]
    api = f"https://api.github.com/repos/{REPO}"
    hdr = {"Authorization": f"token {token}", "Accept": "application/vnd.github+json"}
    rel = json.load(urllib.request.urlopen(urllib.request.Request(f"{api}/releases/tags/{TAG}", headers=hdr)))
    upload_url = rel["upload_url"].split("{")[0] + "?name={name}"
    assets_by_name = {a["name"]: a for a in rel.get("assets", [])}
    for path in (out_zip, sums):
        f = os.path.basename(path)
        remote = assets_by_name.get(f)
        if remote:
            urllib.request.urlopen(urllib.request.Request(
                f"{api}/releases/assets/{remote['id']}", headers=hdr, method="DELETE"))
            print(f"[re-upload] {f}（旧资产已删）")
        data = open(path, "rb").read()
        req = urllib.request.Request(upload_url.format(name=f), data=data,
                                     headers={"Authorization": f"token {token}",
                                              "Content-Type": "application/octet-stream"},
                                     method="POST")
        urllib.request.urlopen(req)
        print(f"[upload] {f} ({len(data)//1048576} MB)")
    print("[done] runtime-assets 已同步")


if __name__ == "__main__":
    main()
