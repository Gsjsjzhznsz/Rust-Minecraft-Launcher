#!/usr/bin/env python3
"""v0.2.46 iOS CI 监控（ios.yml @ main，macos-15-intel x86_64 线）。

默认自动追踪 ios.yml 在 main 分支的最新 run（2026-12-02 起 push main
与 Android APK CI 同步触发）；可用 --run <id> 固定追踪指定 run。

用法：
    python3 scripts/watch_ci_v0246_ios.py --once          # 查一次并打印结论
    python3 scripts/watch_ci_v0246_ios.py --run 12345 --once
    python3 scripts/watch_ci_v0246_ios.py                 # 循环，15 分钟复查
"""
import json
import re
import subprocess
import sys
import time
import urllib.request

REPO = "Gsjsjzhznsz/Rust-Minecraft-Launcher"
PINNED_RUN: int | None = None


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


def latest_run_id() -> int:
    d = api("actions/workflows/ios.yml/runs?branch=main&per_page=1")
    runs = d.get("workflow_runs", [])
    if not runs:
        raise SystemExit("ios.yml 在 main 上没有 run")
    return runs[0]["id"]


def print_error_lines(job_id: int) -> None:
    try:
        log = api(f"actions/jobs/{job_id}/logs", raw=True).decode("utf-8", "replace")
    except Exception as e:
        print(f"  (日志拉取失败: {e})")
        return
    pats = re.compile(r"error(\[|:| )|FAILED|failed to|panic|abort|No such file|undefined", re.I)
    shown = 0
    for line in log.splitlines():
        if pats.search(line) and shown < 40:
            print("  | " + line[:220])
            shown += 1


def once() -> str:
    run_id = PINNED_RUN or latest_run_id()
    run = api(f"actions/runs/{run_id}")
    status, conclusion = run["status"], run.get("conclusion")
    print(
        f"run {run_id}: status={status} conclusion={conclusion} ({run['head_sha'][:7]},"
        f" {run['event']}, runner={run.get('runner', {}).get('name') if isinstance(run.get('runner'), dict) else 'n/a'})"
    )
    if status != "completed":
        return "in_progress"
    jobs = api(f"actions/runs/{run_id}/jobs")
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
                print(f" job {j['name']} ({j['id']}):")
                print_error_lines(j["id"])
        return "failed"
    return conclusion or "unknown"


if __name__ == "__main__":
    args = sys.argv[1:]
    if "--run" in args:
        PINNED_RUN = int(args[args.index("--run") + 1])
    if "--once" in args:
        sys.exit(0 if once() in ("success", "in_progress") else 1)
    while True:
        r = once()
        if r in ("success", "failed"):
            sys.exit(0 if r == "success" else 1)
        print("15 分钟后复查…")
        time.sleep(900)
