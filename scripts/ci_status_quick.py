#!/usr/bin/env python3
"""查询仓库最近 CI 状态（一次给全四腿 + 镜像腿摘要）。"""
import json, subprocess, re, urllib.request

REPO = "Gsjsjzhznsz/Rust-Minecraft-Launcher"


def get_token():
    url = subprocess.check_output(["git", "config", "--get", "remote.origin.url"],
                                  text=True, cwd="/home/z/my-project").strip()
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


data = api(f"/repos/{REPO}/actions/runs?branch=main&per_page=12")
runs = data.get("workflow_runs", [])
seen = {}
for r in runs:
    name = r["name"]
    if name in seen:
        continue
    seen[name] = r
    print(f"{name:<28} #{r['run_number']:<4} {r['status']:<10}/{r['conclusion']:<9} "
          f"head={r['head_sha'][:7]} id={r['id']} {r['created_at']}")
