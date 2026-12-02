#!/usr/bin/env python3
"""v0.2.47 双端发布 dispatch：android.yml / ios.yml workflow_dispatch。

release_notes 取 release_notes_v0.2.47.md 全文；token 与 patch_jre_cxx.py
同源（git remote origin url 内嵌凭据，不回显）。
"""
import json
import subprocess
import sys
import urllib.request

ROOT = "/home/z/my-project"
REPO = "Gsjsjzhznsz/Rust-Minecraft-Launcher"
TAG = "v0.2.47"
NOTES_PATH = f"{ROOT}/release_notes_v0.2.47.md"

NOTES = open(NOTES_PATH, encoding="utf-8").read()
print(f"[notes] {NOTES_PATH} {len(NOTES)} 字符")

url = subprocess.run(["git", "config", "--get", "remote.origin.url"],
                     capture_output=True, text=True, cwd=ROOT).stdout.strip()
token = url.removeprefix("https://").split("@")[0].removeprefix("x-access-token:")
if not token:
    sys.exit("拿不到 git token")
hdr = {"Authorization": f"token {token}", "Accept": "application/vnd.github+json"}

for wf in ("android.yml", "ios.yml"):
    payload = json.dumps({
        "ref": "main",
        "inputs": {"release_tag": TAG, "release_notes": NOTES},
    }).encode()
    req = urllib.request.Request(
        f"https://api.github.com/repos/{REPO}/actions/workflows/{wf}/dispatches",
        data=payload,
        headers={**hdr, "Content-Type": "application/json"},
        method="POST")
    try:
        urllib.request.urlopen(req)
        print(f"[dispatch] {wf} OK（release_tag={TAG}）")
    except Exception as e:
        sys.exit(f"[dispatch] {wf} 失败: {e}")

print("[done] 双端已触发")
