"""Check timing of the v0.2.47 android dispatch run (suspicious 2.5-min build)."""
import json
import subprocess
import urllib.request

OWNER, REPO = "Gsjsjzhznsz", "Rust-Minecraft-Launcher"
API = f"https://api.github.com/repos/{OWNER}/{REPO}"

remote_url = subprocess.run(
    ["git", "-C", "/home/z/my-project", "config", "--get", "remote.origin.url"],
    capture_output=True, text=True, check=True,
).stdout.strip()
TOKEN = remote_url.split("https://")[1].split("@")[0] if "@" in remote_url else None


def raw(url):
    req = urllib.request.Request(url, headers={
        "User-Agent": "quartz-debug",
        "Authorization": f"Bearer {TOKEN}",
    })
    with urllib.request.urlopen(req, timeout=60) as r:
        return r.read()


run = json.loads(raw(f"{API}/actions/runs/46885037772"))
print(f"run: {run['name']} id={run['id']}")
print(f"  event={run['event']} head_sha={run['head_sha'][:7]}")
print(f"  created_at={run['created_at']} run_started_at={run['run_started_at']} updated_at={run['updated_at']}")

jobs = json.loads(raw(f"{API}/actions/runs/46885037772/jobs?per_page=10"))
for j in jobs["jobs"]:
    print(f"  job {j['name']}: started={j['started_at']} completed={j['completed_at']}")
    for s in j.get("steps", []):
        print(f"    {s['name'][:40]:40s} #{s['number']:2d} {s['conclusion']}")
