#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Publish v0.2.71 release: APK + IPA (+ splits + JRE presigned + notes)
from green CI runs of ffb54de (v0.2.71 main HEAD)."""
import json
import os
import re
import subprocess
import sys
import urllib.parse
import urllib.request
import urllib.error

REPO = "Gsjsjzhznsz/Rust-Minecraft-Launcher"
TAG = "v0.2.71"

BODY = """Quartz v0.2.71 · 启动器日志双根因根治 + Minecraft EULA 合规落地

构建提交 ffb54de（main，四腿全绿：CI / Android APK / iOS IPA / iOS UI Preview）。

【启动器日志双根因根治】（针对真机反馈「依旧失败不产生日志，就算启动器启动什么都不干都应该要有 log」）：
- eventlog 句柄缓存旧根（真根因）：run() 最先 eventlog::init() 时 paths 根还是 Android 回退路径，init_storage 把根切到公共/外部/内部目录后句柄仍指向旧根文件，当天全部事件写 UI 永远扫不到的路径——新增 eventlog::reinit()（重开当前日文件到新 logs_dir），setup 与 reinit_storage 两处根注入后同步调用；跨天滚动改为实时取 paths::logs_dir()
- 启动首条 launcher_log 后移到根注入之后并合并存储诊断（版本/os/root/mode/layout_ok 一行）——启动即落盘，什么都不干也有日志
- 页面切换 / 离线登录成败 / 微软设备码登录成败 / 任务流全链（下载/导入/修复/运行时/启动编排）事件全部落盘；日志页空列表文案与排障指引更新

【Minecraft EULA 合规】：
- docs/EULA_COMPLIANCE.md 完整审计：逐条对照官方 EULA 四红线（禁止分发/授权来源/非官方外观/非商业化）+ 代码证据（piston-meta / libraries.minecraft.net / resources.download.minecraft.net 官方源）+ 逐项状态表 + 剩余风险
- 对标全表换成 Rust 启动器生态（修订 2）：Modrinth App（theseus 后端，GPL-3.0，COPYING.md 强制 fork 去品牌）、Axolotl（fork 署名+SPDX 头范本）、PandoraLauncher（MIT，keyring+日志 token 脱敏）、OneLauncher / portablemc / GDLauncher-Carbon（官方端点+正版登录路线）、Sunrise 上游 owner gate + 零资产合规、WUHUICL（中文免责声明范本）；反例 Horizon-Offline-Launcher 不学
- 实锤两条「再分发游戏文件」红线并记录 P0 整改路线图：horizon.rs BUNDLE_URL 整仓下载（21493/21531 条目为 vanilla 资产）与 ci.yml sunrise-prepared 包 clobber 上传 401MB——整改方向：停发 prepared 包、设备端修补、字体改开源 Unifont 来源、owner gate 移植
- THIRD_PARTY_NOTICES.md 落实 PolyForm Shield fork 署名（「Quartz 原生引擎基于 Sunrise 构建」进 README 与通知文件，不使用其 logo/登录/更新/遥测/签名服务与 client ID）
- 设置页新增「Minecraft EULA 合规声明」卡（非官方声明/商标归属/文件来源/授权要求/条款链接）+ 离线登录弹窗正版授权警示（仅限已购玩家单机/局域网）+ README 顶部非官方声明

APK 内置双引擎已验证：libquartz_shell_lib.so（壳层）+ libsunrise_native.so（Sunrise 26.3）+ librustmc.so 全部在位。

安装：
- APK（arm64）：直接安装；升级请先卸载旧版本（签名变更会导致安装失败）。包名 com.quartz.launcher
- IPA（arm64）：AltStore / SideStore 导入（导入时自动重签）。下载慢可用 .zip.001/.002 分卷合并（cat 或 copy /b，见说明文件）
- Java 运行时：一般无需手动下载（启动器内一键获取）；TrollStore 渠道可选手动导入 jre*-ios-arm64-presigned.tar.xz

渲染层包 / JRE / 修补产物统一经启动器内一键获取（runtime-assets 预发行版）。"""

ASSETS = [
    ("/tmp/apk71/Quartz.apk", "Quartz-v0.2.71.apk"),
    ("/tmp/ipa71/Quartz-0.2.71-ios-arm64.ipa", "Quartz-0.2.71-ios-arm64.ipa"),
    ("/tmp/ipa71/Quartz-0.2.71-ios-arm64.ipa.zip.001", "Quartz-0.2.71-ios-arm64.ipa.zip.001"),
    ("/tmp/ipa71/Quartz-0.2.71-ios-arm64.ipa.zip.002", "Quartz-0.2.71-ios-arm64.ipa.zip.002"),
    ("/tmp/ipa71/jre17-ios-arm64-presigned.tar.xz", "jre17-ios-arm64-presigned.tar.xz"),
    ("/tmp/ipa71/jre21-ios-arm64-presigned.tar.xz", "jre21-ios-arm64-presigned.tar.xz"),
    ("/tmp/ipa71/jre25-ios-arm64-presigned.tar.xz", "jre25-ios-arm64-presigned.tar.xz"),
    ("/tmp/ipa71/jre8-ios-arm64-presigned.tar.xz", "jre8-ios-arm64-presigned.tar.xz"),
    ("/tmp/ipa71/iOS-download-merge-notes.txt", "iOS-download-merge-notes.txt"),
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
    "name": "Quartz v0.2.71",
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
