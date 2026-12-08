#!/usr/bin/env python3
"""打印一次 Actions run 各 job/step 耗时（用 git remote 里的 token，不回显）。
用法: python3 scripts/run_timing.py <run_id>"""
import json, os, sys, datetime, urllib.request

TOKEN_URL = os.popen("git -C /home/z/my-project config --get remote.origin.url").read().strip()
TOKEN = TOKEN_URL.replace("https://", "").split("@")[0]
REPO = "Gsjsjzhznsz/Rust-Minecraft-Launcher"
H = {"Authorization": f"token {TOKEN}", "Accept": "application/vnd.github+json"}

def get(url):
    req = urllib.request.Request(url, headers=H)
    return json.load(urllib.request.urlopen(req))

def iso(t):
    return datetime.datetime.fromisoformat(t.replace("Z", "+00:00")) if t else None

run_id = sys.argv[1]
d = get(f"https://api.github.com/repos/{REPO}/actions/runs/{run_id}/jobs?per_page=20")
total_lo = None
total_hi = None
for j in d.get("jobs", []):
    st, en = j.get("started_at"), j.get("completed_at")
    if not st:
        print(f"== JOB {j['name']}  concl={j.get('conclusion')}  （未开始/排队中）")
        continue
    dur = ((iso(en) if en else datetime.datetime.now(datetime.timezone.utc)) - iso(st)).total_seconds() / 60
    print(f"== JOB {j['name']}  concl={j.get('conclusion')}  dur={dur:.1f}m")
    for s in j.get("steps", []):
        if s.get("started_at") and s.get("completed_at"):
            secs = (iso(s["completed_at"]) - iso(s["started_at"])).total_seconds()
            lo, hi = iso(s["started_at"]), iso(s["completed_at"])
            if total_lo is None or lo < total_lo: total_lo = lo
            if total_hi is None or hi > total_hi: total_hi = hi
            if secs >= 15:
                print(f"   {int(secs)//60:>3}m{int(secs)%60:02d}s  {s['name']}")
if total_lo and total_hi:
    print(f"== 墙钟跨度: {(total_hi-total_lo).total_seconds()/60:.1f}m")
