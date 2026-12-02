#!/usr/bin/env python3
"""v0.2.46 iOS CI 监控（run 46830042816，macos-15-arm64 首跑）。"""
import json
import subprocess
import sys
import time
import urllib.request

RUN_ID = 46830042816
REPO = "Gsjsjzhznsz/Rust-Minecraft-Launcher"


def token() -> str:
    url = subprocess.check_output(
        ["git", "config", "--get", "remote.origin.url"], text=True, cwd="/home/z/my-project"
    )
    return url.strip().removeprefix("https://").split("@github.com")[0]


def api(path: str) -> dict:
    req = urllib.request.Request(
        f"https://api.github.com/repos/{REPO}/{path}",
        headers={"Authorization": f"token {token()}", "Accept": "application/vnd.github+json"},
    )
    with urllib.request.urlopen(req, timeout=30) as r:
        return json.load(r)


def once() -> str:
    run = api(f"actions/runs/{RUN_ID}")
    status, conclusion = run["status"], run.get("conclusion")
    print(f"run {RUN_ID}: status={status} conclusion={conclusion} ({run['head_sha'][:7]})")
    if status != "completed":
        return "in_progress"
    jobs = api(f"actions/runs/{RUN_ID}/jobs")
    print("== jobs ==")
    for j in jobs.get("jobs", []):
        print(f"  job {j['name']}: {j['status']}/{j.get('conclusion')}")
        for s in j.get("steps", []):
            mark = {"success": "OK", "failure": "XX", "cancelled": "CA", None: "--"}.get(
                s.get("conclusion"), s.get("conclusion")
            )
            print(f"    [{mark:>2}] {s['name']}")
    if conclusion == "success":
        print("SUCCESS：iOS 未签名 ipa + tipa 产出")
        return "success"
    if conclusion == "failure":
        print("== 失败步骤错误行 ==")
        for j in jobs.get("jobs", []):
            if j.get("conclusion") == "failure":
                try:
                    log = api(f"actions/jobs/{j['id']}/logs")
                except Exception:
                    continue
        return "failed"
    return conclusion or "unknown"


if __name__ == "__main__":
    if "--once" in sys.argv:
        sys.exit(0 if once() in ("success", "in_progress") else 1)
    while True:
        r = once()
        if r in ("success", "failed"):
            sys.exit(0 if r == "success" else 1)
        print("15 分钟后复查…")
        time.sleep(900)
