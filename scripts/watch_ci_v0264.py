#!/usr/bin/env python3
"""盯 v0.2.64 iOS run：轮询状态直到完成，报告 job/step 与 Release 资产。"""
import json
import subprocess
import sys
import time
import urllib.request

REPO = "Gsjsjzhznsz/Rust-Minecraft-Launcher"
RUN_ID = int(sys.argv[1]) if len(sys.argv) > 1 else 47636105018
TAG = sys.argv[2] if len(sys.argv) > 2 else "v0.2.64"


def token() -> str:
    url = subprocess.run(
        ["git", "-C", "/home/z/my-project", "remote", "get-url", "origin"],
        capture_output=True, text=True, check=True,
    ).stdout.strip()
    return url.split("//")[1].split("@")[0]


def api(path: str, tok: str):
    req = urllib.request.Request(
        f"https://api.github.com/repos/{REPO}/{path}",
        headers={
            "Accept": "application/vnd.github+json",
            "User-Agent": "quartz-ci-watch",
            "Authorization": f"Bearer {tok}",
        },
    )
    with urllib.request.urlopen(req, timeout=30) as r:
        return json.load(r)


def main():
    tok = token()
    deadline = time.time() + 40 * 60
    while time.time() < deadline:
        run = api(f"actions/runs/{RUN_ID}", tok)
        status, concl = run["status"], run["conclusion"]
        print(f"[{time.strftime('%H:%M:%S')}] status={status} conclusion={concl}", flush=True)
        if status == "completed":
            if concl == "success":
                rel = api(f"releases/tags/{TAG}", tok)
                assets = [(a["name"], a["size"] // 1024) for a in rel.get("assets", [])]
                print(f"RELEASE {TAG}: {assets}", flush=True)
                return 0
            # 失败：拉失败 job 的 step 列表
            jobs = api(f"actions/runs/{RUN_ID}/jobs", tok)
            for j in jobs.get("jobs", []):
                if j["conclusion"] != "success":
                    print(f"FAILED JOB: {j['name']} ({j['conclusion']})", flush=True)
                    for s in j.get("steps", []):
                        if s["conclusion"] not in ("success", "skipped", None):
                            print(f"  step: {s['name']} -> {s['conclusion']}", flush=True)
            return 1
        time.sleep(45)
    print("TIMEOUT 40min")
    return 2


if __name__ == "__main__":
    sys.exit(main())
