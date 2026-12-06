#!/usr/bin/env python3
"""Query CI runs + releases status for v0.2.63 verification (token from git remote, never printed)."""
import json
import re
import subprocess
import sys
import urllib.request

REMOTE = subprocess.run(
    ["git", "remote", "get-url", "origin"],
    cwd="/home/z/my-project", capture_output=True, text=True,
).stdout.strip()

m = re.search(r"https://([^@]+)@github\.com/(.+?)(\.git)?$", REMOTE)
if not m:
    print("NO_TOKEN_IN_REMOTE")
    sys.exit(1)
token, slug = m.group(1), m.group(2)
HEADERS = {
    "Accept": "application/vnd.github+json",
    "User-Agent": "quartz-ci-check",
    "Authorization": f"Bearer {token}",
}


def get(path):
    req = urllib.request.Request(f"https://api.github.com{path}", headers=HEADERS)
    with urllib.request.urlopen(req, timeout=30) as r:
        return json.load(r)


# 1. Latest workflow runs
runs = get(f"/repos/{slug}/actions/runs?per_page=12")
print("== WORKFLOW RUNS (latest 12) ==")
for r in runs.get("workflow_runs", []):
    print(f"  #{r['run_number']} {r['name']} | {r['head_branch']} | {r['status']}/{r['conclusion']} | {r['created_at']} | {r['head_sha'][:7]} | id={r['id']}")

# 2. Releases
rels = get(f"/repos/{slug}/releases?per_page=6")
print("\n== RELEASES (latest 6) ==")
for r in rels:
    assets = [f"{a['name']}({a['size']//1024}KB)" for a in r.get("assets", [])]
    print(f"  {r['tag_name']} | {r.get('published_at')} | prerelease={r.get('prerelease')}")
    for a in assets:
        print(f"      {a}")
