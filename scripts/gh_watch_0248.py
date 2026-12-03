"""Poll workflow runs for head sha dd88692 (v0.2.48 fixes)."""
import json
import subprocess
import sys
import urllib.request

OWNER, REPO = "Gsjsjzhznsz", "Rust-Minecraft-Launcher"
API = f"https://api.github.com/repos/{OWNER}/{REPO}"
SHA = "dd88692"

remote_url = subprocess.run(
    ["git", "-C", "/home/z/my-project", "config", "--get", "remote.origin.url"],
    capture_output=True, text=True, check=True,
).stdout.strip()
TOKEN = remote_url.split("https://")[1].split("@")[0] if "@" in remote_url else None


def get(url):
    req = urllib.request.Request(url, headers={
        "User-Agent": "quartz-debug",
        "Authorization": f"Bearer {TOKEN}",
        "Accept": "application/vnd.github+json",
    })
    with urllib.request.urlopen(req, timeout=60) as r:
        return json.load(r)


runs = get(f"{API}/actions/runs?head_sha={SHA}&per_page=20")["workflow_runs"]
if not runs:
    print("no runs yet for", SHA)
for r in runs:
    tag = ""
    if r["event"] == "workflow_dispatch":
        # extract release tag from display title if present
        tag = "(dispatch)"
    print(f"#{r['id']} {r['name'][:18]:18s} ev={r['event']:18s} {r['status']:10s} "
          f"{str(r['conclusion']):8s} started={r['run_started_at']}")
