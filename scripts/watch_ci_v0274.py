#!/usr/bin/env python3
"""监控指定 commit 的 CI 四腿 + 镜像腿直到全部完成；输出每腿结论。

用法：python3 scripts/watch_ci_v0274.py <head_sha_prefix> [超时分钟=150]
"""
import json, re, subprocess, sys, time, urllib.request

REPO = "Gsjsjzhznsz/Rust-Minecraft-Launcher"


def get_token():
    url = subprocess.check_output(
        ["git", "config", "--get", "remote.origin.url"], text=True,
        cwd="/home/z/my-project").strip()
    m = re.search(r"https://([^@]+)@github\.com/", url)
    return m.group(1) if m else ""


TOKEN = get_token()


def api(path):
    req = urllib.request.Request("https://api.github.com" + path, headers={
        "Authorization": f"Bearer {TOKEN}",
        "Accept": "application/vnd.github+json",
        "User-Agent": "ci-watch",
    })
    with urllib.request.urlopen(req, timeout=60) as r:
        return json.loads(r.read().decode())


def wait_runs(sha_prefix, timeout_min):
    deadline = time.time() + timeout_min * 60
    seen = {}
    while time.time() < deadline:
        data = api(f"/repos/{REPO}/actions/runs?per_page=40")
        runs = [r for r in data.get("workflow_runs", [])
                if r["head_sha"].startswith(sha_prefix)]
        key = {r["name"]: (r["status"], r["conclusion"], r["id"]) for r in runs}
        # 新出现的腿打印一行
        for name, (st, cc, rid) in key.items():
            if name not in seen:
                print(f"[发现] {name} run#{rid} {st}", flush=True)
        seen = key
        if key and all(st == "completed" for st, _, _ in key.values()):
            print("全部腿完成：", flush=True)
            for name, (st, cc, rid) in sorted(key.items()):
                print(f"  {name:<28} {cc or st} (run {rid})", flush=True)
            return key
        time.sleep(60)
    print("超时", flush=True)
    return seen


if __name__ == "__main__":
    sha = sys.argv[1]
    mins = int(sys.argv[2]) if len(sys.argv) > 2 else 150
    wait_runs(sha, mins)
