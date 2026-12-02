#!/usr/bin/env python3
"""v0.2.47 双端发布 run 监控：轮询 workflow_dispatch 最新 run 状态。

用法：python3 scripts/watch_release_v0247.py [最长等待分钟数，默认 8]
匹配条件：event=workflow_dispatch 且 head_sha=当前 main HEAD（5f024d4）。
"""
import json
import subprocess
import sys
import time
import urllib.request

REPO = "Gsjsjzhznsz/Rust-Minecraft-Launcher"
CWD = "/home/z/my-project"

SHA = subprocess.run(["git", "rev-parse", "HEAD"], capture_output=True,
                     text=True, cwd=CWD).stdout.strip()[:10]
url = subprocess.run(["git", "config", "--get", "remote.origin.url"],
                     capture_output=True, text=True, cwd=CWD).stdout.strip()
token = url.removeprefix("https://").split("@")[0].removeprefix("x-access-token:")
hdr = {"Authorization": f"token {token}", "Accept": "application/vnd.github+json"}


def latest_dispatch_run(wf):
    req = urllib.request.Request(
        f"https://api.github.com/repos/{REPO}/actions/workflows/{wf}/runs?per_page=10",
        headers=hdr)
    for r in json.load(urllib.request.urlopen(req)).get("workflow_runs", []):
        if r["event"] == "workflow_dispatch" and r["head_sha"].startswith(SHA):
            return r
    return None


budget_min = float(sys.argv[1]) if len(sys.argv) > 1 else 8.0
deadline = time.time() + budget_min * 60
while True:
    status = {}
    for wf, name in (("android.yml", "android"), ("ios.yml", "ios")):
        r = latest_dispatch_run(wf)
        if r:
            status[name] = (r["id"], r["status"], r.get("conclusion"))
        else:
            status[name] = ("-", "pending", None)
    line = " | ".join(f"{k} run={v[0]} {v[1]}/{v[2]}" for k, v in status.items())
    print(time.strftime("%H:%M:%S"), line, flush=True)
    if all(v[1] == "completed" for v in status.values()):
        ok = all(v[2] == "success" for v in status.values())
        print("RESULT:", "ALL GREEN" if ok else "FAILURE", flush=True)
        sys.exit(0 if ok else 1)
    if time.time() > deadline:
        print("BUDGET OUT（本轮退出，稍后继续轮询）", flush=True)
        sys.exit(2)
    time.sleep(60)
