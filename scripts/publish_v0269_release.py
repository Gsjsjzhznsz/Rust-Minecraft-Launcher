#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Publish v0.2.69 release: APK + IPA (+ splits + JRE presigned + notes)
from green CI runs of ad867a1 (four legs all success)."""
import json
import os
import re
import subprocess
import sys
import urllib.parse
import urllib.request
import urllib.error

REPO = "Gsjsjzhznsz/Rust-Minecraft-Launcher"
TAG = "v0.2.69"

BODY = """Quartz v0.2.69 · 安卓两引擎 JNI 链根修 + 错误全链透传 + 日志页引擎状态卡

构建提交 ad867a1（main，四腿全绿：CI / Android APK / iOS IPA / iOS UI Preview）。

变更（针对真机反馈「启动 SunriseNativeActivity 失败：JNI 链路异常……rust mc 依旧启动不了」「日志页面还是显示游戏的」三问题齐修）：
- 安卓两引擎 JNI 链根修：FindClass 对应用自有类（com.quartz.launcher.SunriseNativeActivity）在 spawn_blocking 新线程上必抛 ClassNotFoundException——改经 context.getClassLoader().loadClass(...) 装载（PathClassLoader 委托链任何线程正确，Pojav 同语义）；rustmc 链同款统一
- 错误全链透传：JNI 每步（getFilesDir / loadClass / Intent 构造 / addFlags / startActivity）map_err 带操作标签，Java 异常类名+消息直接透出——UI 状态行直接可见根因，不再只有笼统「JNI 链路异常」
- 日志页新增「Rust 26.3 原生引擎状态」卡：双路引擎状态与错误全文，启动器自身错误不再与游戏 JVM 日志混居不可见
- iOS CI 容错：macos-15-intel Homebrew 停 bottle 后 ldid 依赖升级 openssl@3 与预装 openssl@1.1 的 link 冲突 → brew install 容错 + 工具显式验证

APK 内置双引擎已验证：libquartz_shell_lib.so（壳层）+ libsunrise_native.so（Sunrise 26.3）+ librustmc.so 全部在位。

安装：
- APK（arm64）：直接安装；升级请先卸载旧版本（签名变更会导致安装失败）。包名 com.quartz.launcher
- IPA（arm64）：AltStore / SideStore 导入（导入时自动重签）。下载慢可用 .zip.001/.002 分卷合并（cat 或 copy /b，见说明文件）
- TrollStore 渠道（tipa）本轮未产出，如需请等后续构建
- Java 运行时：一般无需手动下载（启动器内一键获取）；TrollStore 渠道可选手动导入 jre*-ios-arm64-presigned.tar.xz

渲染层包 / JRE / 修补产物统一经启动器内一键获取（runtime-assets 预发行版）。"""

ASSETS = [
    ("/tmp/apk69/Quartz.apk", "Quartz-v0.2.69.apk"),
    ("/tmp/ipa69/Quartz-0.2.69-ios-arm64.ipa", "Quartz-0.2.69-ios-arm64.ipa"),
    ("/tmp/ipa69/Quartz-0.2.69-ios-arm64.ipa.zip.001", "Quartz-0.2.69-ios-arm64.ipa.zip.001"),
    ("/tmp/ipa69/Quartz-0.2.69-ios-arm64.ipa.zip.002", "Quartz-0.2.69-ios-arm64.ipa.zip.002"),
    ("/tmp/ipa69/jre17-ios-arm64-presigned.tar.xz", "jre17-ios-arm64-presigned.tar.xz"),
    ("/tmp/ipa69/jre21-ios-arm64-presigned.tar.xz", "jre21-ios-arm64-presigned.tar.xz"),
    ("/tmp/ipa69/jre25-ios-arm64-presigned.tar.xz", "jre25-ios-arm64-presigned.tar.xz"),
    ("/tmp/ipa69/jre8-ios-arm64-presigned.tar.xz", "jre8-ios-arm64-presigned.tar.xz"),
    ("/tmp/ipa69/iOS-download-merge-notes.txt", "iOS-download-merge-notes.txt"),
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


# 1. release must exist (created beforehand with full-SHA curl)
rel = api("GET", f"/repos/{REPO}/releases/tags/{TAG}")
print(f"release exists: id={rel['id']} tag={rel['tag_name']}")
rel = api("PATCH", f"/repos/{REPO}/releases/{rel['id']}", {
    "name": "Quartz v0.2.69",
    "body": BODY,
})
print("release title/body set")

RELID = rel["id"]

# 2. upload assets (skip names already present with matching size)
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
