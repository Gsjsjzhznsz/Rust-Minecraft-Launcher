#!/usr/bin/env python3
"""d6bb8d5（Android 252 第三根治 · libc++_shared.so 供养链）三流水线统一监控。

2026-12-02 push main 后 ci.yml + android.yml + ios.yml 三线同刻触发，
本脚本固定追踪三个 run，全部 success 即 252 修复闭环验证完成；任一
failed 自动拉对应 job 日志错误行定位根因。

用法：
    python3 scripts/watch_ci_d6bb8d5.py --once   # 查一次并打印结论
    python3 scripts/watch_ci_d6bb8d5.py          # 循环，15 分钟复查
"""
import argparse
import json
import re
import subprocess
import sys
import time
import urllib.request

REPO = "Gsjsjzhznsz/Rust-Minecraft-Launcher"
RUNS = {
    "CI（fmt+clippy+test）": 46857946728,
    "Android APK CI": 46857946564,
    "iOS IPA CI": 46857946688,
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


def print_error_lines(job_id: int) -> None:
    try:
        log = api(f"actions/jobs/{job_id}/logs", raw=True).decode("utf-8", "replace")
    except Exception as e:
        print(f"  (日志拉取失败: {e})")
        return
    pats = re.compile(
        r"error(\[|:| )|FAILED|failed to|panic|abort|No such file|undefined|Duplicate|libc\+\+",
        re.I,
    )
    shown = 0
    for line in log.splitlines():
        if pats.search(line) and shown < 40:
            print("  | " + line[:220])
            shown += 1


def check_once() -> bool:
    """返回 True = 三线全部终态 success。"""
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
                    print_error_lines(j["id"])
        else:
            jobs = api(f"actions/runs/{run_id}/jobs?per_page=20")["jobs"]
            marks = " ".join(
                f"{j['name']}={'OK' if j['conclusion'] == 'success' else j['conclusion']}"
                for j in jobs
            )
            print(f"  jobs: {marks}")
    return all_ok


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--once", action="store_true")
    args = ap.parse_args()
    if args.once:
        ok = check_once()
        print("RESULT:", "ALL_SUCCESS" if ok else "PENDING_OR_FAILED")
        sys.exit(0)
    while True:
        if check_once():
            print("RESULT: ALL_SUCCESS")
            return
        print("-- 15 分钟后复查 --")
        time.sleep(900)


if __name__ == "__main__":
    main()
