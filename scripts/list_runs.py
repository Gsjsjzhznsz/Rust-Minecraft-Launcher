#!/usr/bin/env python3
"""Compact workflow-runs table for the Quartz repo."""
import json, urllib.request

REPO = "Gsjsjzhznsz/Rust-Minecraft-Launcher"

def get(path):
    req = urllib.request.Request(
        f"https://api.github.com{path}",
        headers={"Accept": "application/vnd.github+json", "User-Agent": "quartz-ci-check"},
    )
    with urllib.request.urlopen(req, timeout=30) as r:
        return json.load(r)

data = get(f"/repos/{REPO}/actions/runs?per_page=20")
print(f"total runs (recent window): {data['total_count']}")
print(f"{'id':>12}  {'wf':<10} {'event':<18} {'status':<10} {'conclusion':<10} {'br':<6} {'sha':<8} created_at")
for r in data["workflow_runs"]:
    name = r["name"].replace(" CI", "").replace(" APK", "/apk").replace(" IPA", "/ipa")
    print(f"{r['id']:>12}  {name:<10} {r['event']:<18} {r['status']:<10} {str(r['conclusion']):<10} {r['head_branch']:<6} {r['head_sha'][:8]} {r['created_at']}  run#{r['run_number']}")
