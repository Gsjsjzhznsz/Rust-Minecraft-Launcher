#!/usr/bin/env python3
"""v0.2.46 发布 run 监控（dispatch with release_tag，APK+IPA/TIPA 入 Release）。

用法：python3 scripts/watch_release_v0246.py --once
"""
import json
import re
import subprocess
import sys
import urllib.request

REPO = "Gsjsjzhznsz/Rust-Minecraft-Launcher"
RUNS = {
    "Android 发布 run": 46863802868,
    "iOS 发布 run": 46863808320,
}


def token() -> str:
    url = subprocess.check_output(
        ["git", "config", "--get", "remote.origin.url"], text=True, cwd="/home/z/my-project"
    )
    return url.strip().removeprefix("https://").split("@github.com")[0]


def api(path: str, raw: bool = False):
    req = urllib.request.Request(
        f"https://api.github.com/repos/{REPO}/{path}",
        headers={
            "Authorization": f"token {token()}",
            "Accept": "application/vnd.github.raw+json" if raw else "application/vnd.github+json",
        },
    )
    with urllib.request.urlopen(req, timeout=30) as r:
        return r.read() if raw else json.load(r)


def check_once() -> bool:
    all_ok = True
    for name, run_id in RUNS.items():
        run = api(f"actions/runs/{run_id}")
        status, concl = run["status"], run.get("conclusion")
        print(f"== {name}: run {run_id} [{run['head_sha'][:7]}] {status}/{concl}")
        if status != "completed":
            all_ok = False
        elif concl != "success":
            all_ok = False
            jobs = api(f"actions/runs/{run_id}/jobs?per_page=20")["jobs"]
            for j in jobs:
                if j["conclusion"] not in ("success", "skipped", None):
                    print(f"  ✗ job {j['name']} -> {j['conclusion']}")
                    for step in j.get("steps", []):
                        if step["conclusion"] not in ("success", "skipped", None):
                            print(f"    ✗ step: {step['name']}")
                    try:
                        log = api(f"actions/jobs/{j['id']}/logs", raw=True).decode(
                            "utf-8", "replace")
                        pats = re.compile(r"error(\[|:| )|FAILED|failed to|panic|denied", re.I)
                        shown = 0
                        for line in log.splitlines():
                            if pats.search(line) and shown < 30:
                                print("  | " + line[:200])
                                shown += 1
                    except Exception as e:
                        print(f"  (日志拉取失败: {e})")
    if all_ok:
        rel = api("releases/tags/v0.2.46")
        print(f"== Release v0.2.46: {rel.get('html_url')}")
        for a in rel.get("assets", []):
            print(f"   asset: {a['name']}  {a['size']//1024//1024}MB")
    return all_ok


if __name__ == "__main__":
    ok = check_once()
    print("RESULT:", "ALL_SUCCESS" if ok else "PENDING_OR_FAILED")
    sys.exit(0)
