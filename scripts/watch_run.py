#!/usr/bin/env python3
"""Watch one workflow run: poll jobs/steps until done. Usage: watch_run.py <run_id>"""
import sys
import time

sys.path.insert(0, "/home/z/my-project/scripts")
import gh_auth as gh  # noqa: E402

RUN = int(sys.argv[1])
MAX_MIN = float(sys.argv[2]) if len(sys.argv) > 2 else 9.0
DEADLINE = time.time() + MAX_MIN * 60
last_sig = None

while time.time() < DEADLINE:
    try:
        run = gh.get(f"/actions/runs/{RUN}")
        jobs = gh.jobs(RUN)
    except Exception as e:  # transient API hiccup
        print(f"[poll error] {e}", flush=True)
        time.sleep(30)
        continue
    sig_lines = [f"run={run['status']}/{run['conclusion']}"]
    for j in jobs:
        sig_lines.append(f"  job {j['name'][:30]:30s} {j['status']}/{j['conclusion']}")
        for s in j["steps"]:
            mark = {"queued": "…", "in_progress": "▶", "completed": s["conclusion"] or "•"}.get(s["status"], "?")
            if s["status"] != "completed" or (s["conclusion"] not in ("success", "skipped", "neutral")):
                sig_lines.append(f"    {mark} {s['name'][:60]} [{s['status']}/{s['conclusion']}]")
    sig = "\n".join(sig_lines)
    if sig != last_sig:
        print(sig, flush=True)
        print(f"--- {time.strftime('%H:%M:%S')} ---", flush=True)
        last_sig = sig
    if run["status"] == "completed":
        print(f"FINAL: {run['conclusion']}  url={run['html_url']}", flush=True)
        break
    time.sleep(45)
