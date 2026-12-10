#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Publish v0.2.68 release: APK + IPA (+ splits + JRE presigned + notes)
from green CI runs of 6fdcc97."""
import json
import os
import re
import subprocess
import sys
import urllib.parse
import urllib.request
import urllib.error

REPO = "Gsjsjzhznsz/Rust-Minecraft-Launcher"
TAG = "v0.2.68"
TARGET = "6fdcc97"

BODY = """Quartz v0.2.68 · 单按钮一键启动 + 安卓 Rust 原生引擎 + iOS 构建提速

构建提交 6fdcc97（main，三腿全绿：CI / Android APK / iOS IPA）。

变更：
- 单按钮一键启动：主界面只留「启动 Rust 26.3」一个按钮，点击即自动完成全部配置并启动（对齐 PojavLauncher 单 Play 按钮实证；缺了就补 / 已就绪跳过 / 中断续传）
- 安卓 Rust 原生引擎：libsunrise_native.so（NativeActivity 全屏：触屏指针 / 右半屏视角 / 双指滚轮 / 左下虚拟摇杆，生命周期管理与状态落盘）
- iOS 构建提速：引擎编译缓存 + JRE stage 缓存 + 三级并行 + tipa 免整包重压
- CI 修复：安卓壳层 Kotlin import 补齐、release 上传并发竞态重试

安装：
- APK（arm64）：直接安装；升级请先卸载旧版本（签名变更会导致安装失败）。包名 com.quartz.launcher
- IPA（arm64）：AltStore / SideStore 导入（导入时自动重签）。下载慢可用 .zip.001/.002 分卷合并（cat 或 copy /b，见说明文件）
- TrollStore 渠道（tipa）本轮未产出，如需请等后续构建
- Java 运行时：一般无需手动下载（启动器内一键获取）；TrollStore 渠道可选手动导入 jre*-ios-arm64-presigned.tar.xz

渲染层包 / JRE / 修补产物统一经启动器内一键获取（runtime-assets 预发行版）。"""

ASSETS = [
    ("/tmp/mobile/apk/Quartz.apk", "Quartz-v0.2.68.apk"),
    ("/tmp/mobile/ipa/Quartz-0.2.68-ios-arm64.ipa", "Quartz-0.2.68-ios-arm64.ipa"),
    ("/tmp/mobile/ipa/Quartz-0.2.68-ios-arm64.ipa.zip.001", "Quartz-0.2.68-ios-arm64.ipa.zip.001"),
    ("/tmp/mobile/ipa/Quartz-0.2.68-ios-arm64.ipa.zip.002", "Quartz-0.2.68-ios-arm64.ipa.zip.002"),
    ("/tmp/mobile/ipa/jre17-ios-arm64-presigned.tar.xz", "jre17-ios-arm64-presigned.tar.xz"),
    ("/tmp/mobile/ipa/jre21-ios-arm64-presigned.tar.xz", "jre21-ios-arm64-presigned.tar.xz"),
    ("/tmp/mobile/ipa/jre25-ios-arm64-presigned.tar.xz", "jre25-ios-arm64-presigned.tar.xz"),
    ("/tmp/mobile/ipa/jre8-ios-arm64-presigned.tar.xz", "jre8-ios-arm64-presigned.tar.xz"),
    ("/tmp/mobile/ipa/iOS-下载合并说明.txt", "iOS-下载合并说明.txt"),
]


def get_token():
    url = subprocess.check_output(["git", "config", "--get", "remote.origin.url"],
                                  text=True, cwd="/home/z/my-project").strip()
    m = re.search(r"https://([^@]+)@github\.com/", url)
    return m.group(1) if m else ""


TOKEN = get_token()


def api(method, path, payload=None, headers=None):
    data = json.dumps(payload).encode() if payload is not None else None
    req = urllib.request.Request("https://api.github.com" + path, data=data, method=method, headers={
        "Authorization": f"Bearer {TOKEN}",
        "Accept": "application/vnd.github+json",
        "Content-Type": "application/json",
        "User-Agent": "release-pub",
        **(headers or {}),
    })
    with urllib.request.urlopen(req, timeout=60) as r:
        return json.loads(r.read().decode("utf-8"))


# 1. ensure release exists
rel = None
try:
    rel = api("GET", f"/repos/{REPO}/releases/tags/{TAG}")
except urllib.error.HTTPError as e:
    if e.code != 404:
        raise
    print(f"no release for tag {TAG} yet, creating")
if rel and rel.get("id"):
    print(f"release exists: id={rel['id']} tag={rel['tag_name']}")
    # 确保标题/说明为正式内容（修复 probe 占位或旧文案）
    rel = api("PATCH", f"/repos/{REPO}/releases/{rel['id']}", {
        "name": "Quartz v0.2.68",
        "body": BODY,
    })
    print("release title/body ensured")

RELID = rel["id"]

# 2. upload assets (skip names already present)
existing = {a["name"]: a["size"] for a in rel.get("assets", [])}
for path, name in ASSETS:
    size = os.path.getsize(path)
    if name in existing and existing[name] == size:
        print(f"skip (already present, size match): {name}")
        continue
    qname = urllib.parse.quote(name)
    upurl = f"https://uploads.github.com/repos/{REPO}/releases/{RELID}/assets?name={qname}"
    with open(path, "rb") as f:
        data = f.read()
    req = urllib.request.Request(upurl, data=data, method="POST", headers={
        "Authorization": f"Bearer {TOKEN}",
        "Content-Type": "application/octet-stream",
        "User-Agent": "release-pub",
    })
    for attempt in (1, 2, 3):
        try:
            with urllib.request.urlopen(req, timeout=600) as r:
                a = json.loads(r.read().decode("utf-8"))
            print(f"uploaded: {a['name']} | {a['size']} bytes (source {size}) | state={a['state']}")
            if a["size"] != size:
                print("  !! SIZE MISMATCH", file=sys.stderr)
            break
        except urllib.error.HTTPError as e:
            print(f"  attempt {attempt} HTTP {e.code} for {name}")
            if attempt == 3:
                raise

# 3. final verify
final = api("GET", f"/repos/{REPO}/releases/tags/{TAG}")
print("\n=== FINAL release assets ===")
for a in final["assets"]:
    print(f"  {a['name']} | {a['size']} bytes | state={a['state']}")
print(f"\nurl: {final['html_url']}")
