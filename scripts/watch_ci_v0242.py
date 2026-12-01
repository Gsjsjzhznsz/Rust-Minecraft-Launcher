#!/usr/bin/env python3
"""v0.2.42 CI 轮询：workflow_dispatch 运行状态 + 结束后 Release/APK 资产校验。
失败时自动拉取失败 job 日志前若干行错误。
用法：python3 scripts/watch_ci_v0241.py [--once]
凭据运行时从 git remote 提取（与 ci_trigger.sh 同模式，不落盘）。"""
import json
import subprocess
import sys
import time
import urllib.error
import urllib.request

REPO = "Gsjsjzhznsz/Rust-Minecraft-Launcher"
TAG = "v0.2.42"


def token() -> str:
    url = subprocess.run(
        ["git", "config", "--get", "remote.origin.url"],
        capture_output=True, text=True, check=True,
    ).stdout.strip()
    return url.removeprefix("https://").split("@")[0]


def api(path: str):
    req = urllib.request.Request(
        f"https://api.github.com/repos/{REPO}/{path}",
        headers={"Authorization": f"token {token()}", "Accept": "application/vnd.github+json"},
    )
    with urllib.request.urlopen(req, timeout=30) as r:
        return json.load(r)


def fail_log_head(job_id: int, lines: int = 12) -> str:
    """失败 job 日志前若干行（GitHub 返回 302 到日志文本）。"""
    req = urllib.request.Request(
        f"https://api.github.com/repos/{REPO}/actions/jobs/{job_id}/logs",
        headers={"Authorization": f"token {token()}"},
    )
    try:
        with urllib.request.urlopen(req, timeout=60) as r:
            text = r.read(200000).decode("utf-8", "replace")
        picked = [ln for ln in text.splitlines() if ("error" in ln.lower() or "failed" in ln.lower() or "##[error]" in ln)]
        return "\n".join(picked[:lines]) or "\n".join(text.splitlines()[-lines:])
    except Exception as e:  # noqa: BLE001
        return f"(日志拉取失败：{e})"


def main() -> None:
    once = "--once" in sys.argv
    while True:
        runs = api("actions/workflows/android.yml/runs?per_page=3")
        run = runs["workflow_runs"][0]
        print(f"run {run['id']} [{run['event']}] {run['status']} ({run.get('conclusion')}) "
              f"@ {run['created_at']}", flush=True)
        if run["status"] == "completed":
            if run["conclusion"] == "success":
                rel = api(f"releases/tags/{TAG}")
                assets = [(a["name"], round(a["size"] / 1048576, 1)) for a in rel["assets"]]
                apk_ok = any(n.endswith(".apk") for n, _ in assets)
                print(f"release {TAG} assets:", assets, flush=True)
                print("APK:", "OK" if apk_ok else "缺失！", flush=True)
            else:
                jobs = api(f"actions/runs/{run['id']}/jobs")
                for j in jobs["jobs"]:
                    if j["conclusion"] not in (None, "success"):
                        print(f"FAILED job: {j['name']} ({j['conclusion']}) id={j['id']}", flush=True)
                        print("--- 日志错误行 ---", flush=True)
                        print(fail_log_head(j["id"]), flush=True)
            break
        if once:
            break
        time.sleep(120)


if __name__ == "__main__":
    main()
