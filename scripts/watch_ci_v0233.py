#!/usr/bin/env python3
"""v0.2.33 CI 轮询：workflow_dispatch 运行状态 + 结束后 Release/APK 资产校验。
用法：python3 scripts/watch_ci_v0233.py [--once]
凭据运行时从 git remote 提取（与 ci_trigger.sh 同模式，不落盘）。"""
import json
import subprocess
import sys
import time
import urllib.request

REPO = "Gsjsjzhznsz/Rust-Minecraft-Launcher"


def token() -> str:
    url = subprocess.run(
        ["git", "config", "--get", "remote.origin.url"],
        capture_output=True, text=True, check=True,
    ).stdout.strip()
    return url.removeprefix("https://").split("@")[0]


def api(path: str) -> dict:
    req = urllib.request.Request(
        f"https://api.github.com/repos/{REPO}/{path}",
        headers={"Authorization": f"token {token()}", "Accept": "application/vnd.github+json"},
    )
    with urllib.request.urlopen(req, timeout=30) as r:
        return json.load(r)


def main() -> None:
    once = "--once" in sys.argv
    while True:
        runs = api("actions/workflows/android.yml/runs?per_page=3")
        run = runs["workflow_runs"][0]
        print(f"run {run['id']} [{run['event']}] {run['status']} ({run.get('conclusion')}) "
              f"@ {run['created_at']}", flush=True)
        if run["status"] == "completed":
            if run["conclusion"] == "success":
                rel = api("releases/tags/v0.2.33")
                assets = [(a["name"], round(a["size"] / 1048576, 1)) for a in rel["assets"]]
                print("release v0.2.33 assets:", assets, flush=True)
            else:
                jobs = api(f"actions/runs/{run['id']}/jobs")
                for j in jobs["jobs"]:
                    if j["conclusion"] not in (None, "success"):
                        print(f"FAILED job: {j['name']}", flush=True)
            break
        if once:
            break
        time.sleep(120)


if __name__ == "__main__":
    main()
