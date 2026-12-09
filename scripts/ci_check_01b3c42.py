#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""cron 566000: check CI of 01b3c42 (v0.2.66) four legs + sunrise-prepared
artifact + latest main HEAD runs."""
import json
import re
import subprocess
import urllib.request
import urllib.error

REPO = "Gsjsjzhznsz/Rust-Minecraft-Launcher"
TARGET_RUNS = [47816200253, 47816200220, 47816200322, 47816200275]
TARGET_SHA = "01b3c42"


def get_token():
    try:
        url = subprocess.check_output(
            ["git", "config", "--get", "remote.origin.url"],
            text=True, cwd="/home/z/my-project").strip()
    except Exception:
        return ""
    m = re.search(r"https://([^@]+)@github\.com/", url)
    return m.group(1) if m else ""


TOKEN = get_token()


def api(path):
    req = urllib.request.Request(
        "https://api.github.com" + path,
        headers={
            "Authorization": f"Bearer {TOKEN}",
            "Accept": "application/vnd.github+json",
            "User-Agent": "ci-monitor",
        })
    with urllib.request.urlopen(req, timeout=30) as r:
        return json.loads(r.read().decode("utf-8"))


def short(run):
    return (f"{run['id']} | {run['name']} | sha={run['head_sha'][:7]} | "
            f"status={run['status']} | concl={run['conclusion']} | "
            f"attempt={run['run_attempt']} | {run['created_at']}")


def dump_jobs(rid, label):
    failed = []
    try:
        jobs = api(f"/repos/{REPO}/actions/runs/{rid}/jobs?per_page=100")["jobs"]
    except Exception as e:
        print(f"    (jobs fetch failed: {e})")
        return failed
    for j in jobs:
        concl = j["conclusion"]
        mark = "OK  " if concl == "success" else ("SKIP" if concl == "skipped" else "!!  ")
        print(f"    {mark} {j['name']} | status={j['status']} | concl={concl} | job_id={j['id']}")
        if concl not in ("success", "skipped", None) and j["status"] == "completed":
            failed.append((j["id"], j["name"]))
        if j["status"] != "completed":
            print(f"         ^ RUNNING/QUEUED")
    return failed


print("=" * 20, f"TARGET RUNS (sha {TARGET_SHA} v0.2.66)", "=" * 20)
all_failed = []
in_progress = []
for rid in TARGET_RUNS:
    try:
        d = api(f"/repos/{REPO}/actions/runs/{rid}")
    except urllib.error.HTTPError as e:
        print(f"{rid} HTTP {e.code}")
        continue
    print(short(d))
    if d["status"] != "completed":
        in_progress.append(rid)
    f = dump_jobs(d["id"], d["name"])
    all_failed.extend([(rid, jid, name) for jid, name in f])
    print()

print("=" * 20, "RELEASES: sunrise-prepared artifact", "=" * 20)
for repo in [REPO, "Gsjsjzhznsz/runtime-assets"]:
    try:
        rels = api(f"/repos/{repo}/releases?per_page=30")
    except Exception as e:
        print(f"{repo}: no releases accessible ({e})")
        continue
    for rel in rels:
        names = [a["name"] for a in rel.get("assets", [])]
        tag = rel.get("tag_name") or ""
        nm = rel.get("name") or ""
        if any("sunrise-prepared" in n for n in names) or "runtime" in tag.lower() or "runtime" in nm.lower():
            print(f"{repo} | tag='{tag}' name='{nm}' | assets={names}")
            for a in rel.get("assets", []):
                if "sunrise-prepared" in a["name"]:
                    print(f"    -> HIT {a['name']} size={a['size']} updated={a['updated_at']}")

print()
print("=" * 20, "LATEST main HEAD runs (one per workflow)", "=" * 20)
try:
    c = api(f"/repos/{REPO}/commits/main")
    head = c["sha"]
    print(f"HEAD {head[:7]} | {c['commit']['message'].splitlines()[0][:80]}")
    runs = api(f"/repos/{REPO}/actions/runs?per_page=50")["workflow_runs"]
    seen = set()
    head_failed = []
    for r in runs:
        if r["head_sha"] != head or r["name"] in seen:
            continue
        seen.add(r["name"])
        print(short(r))
        if r["status"] != "completed":
            in_progress.append(r["id"])
except Exception as e:
    print("HEAD runs ERROR:", e)

print()
print("SUMMARY: in_progress=", in_progress, " failed_jobs=", all_failed)
