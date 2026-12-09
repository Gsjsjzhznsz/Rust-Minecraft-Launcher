#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Pull failed job logs for HEAD runs: CI 48238920185, Android 48238920066."""
import json
import re
import subprocess
import urllib.request

REPO = "Gsjsjzhznsz/Rust-Minecraft-Launcher"
RUNS = [48238920185, 48238920066]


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
        "User-Agent": "ci-monitor",
    })
    with urllib.request.urlopen(req, timeout=30) as r:
        return json.loads(r.read().decode("utf-8"))


def job_log(job_id, out):
    req = urllib.request.Request(
        f"https://api.github.com/repos/{REPO}/actions/jobs/{job_id}/logs",
        headers={"Authorization": f"Bearer {TOKEN}", "User-Agent": "ci-monitor"})

    class NoRedirect(urllib.request.HTTPRedirectHandler):
        def redirect_request(self, req, fp, code, msg, headers, newurl):
            return None

    opener = urllib.request.build_opener(NoRedirect)
    try:
        resp = opener.open(req, timeout=60)
        data = resp.read()
    except urllib.error.HTTPError as e:
        if e.code in (301, 302, 303, 307):
            newurl = e.headers["Location"]
            r2 = urllib.request.Request(newurl, headers={"User-Agent": "ci-monitor"})
            with urllib.request.urlopen(r2, timeout=180) as r:
                data = r.read()
        else:
            raise
    with open(out, "wb") as f:
        f.write(data)
    return len(data)


for rid in RUNS:
    print("=" * 15, f"run {rid}", "=" * 15)
    jobs = api(f"/repos/{REPO}/actions/runs/{rid}/jobs?per_page=100")["jobs"]
    for j in jobs:
        print(f"  {j['name']} | status={j['status']} | concl={j['conclusion']} | job_id={j['id']}")
        if j["conclusion"] not in ("success", "skipped", None):
            out = f"/tmp/job_{j['id']}.log"
            n = job_log(j["id"], out)
            print(f"    log saved {out} ({n} bytes)")
