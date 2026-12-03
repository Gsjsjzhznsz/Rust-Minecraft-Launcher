"""List recent workflow runs + failed-run job steps for the Quartz repo."""
import json
import subprocess
import urllib.request

OWNER, REPO = "Gsjsjzhznsz", "Rust-Minecraft-Launcher"
API = f"https://api.github.com/repos/{OWNER}/{REPO}"

# Pull the credential already embedded in the git remote config (never printed).
remote_url = subprocess.run(
    ["git", "-C", "/home/z/my-project", "config", "--get", "remote.origin.url"],
    capture_output=True, text=True, check=True,
).stdout.strip()
TOKEN = remote_url.split("https://")[1].split("@")[0] if "@" in remote_url else None


def get(url):
    req = urllib.request.Request(url, headers={
        "User-Agent": "quartz-debug",
        "Accept": "application/vnd.github+json",
    })
    if TOKEN:
        req.add_header("Authorization", f"Bearer {TOKEN}")
    with urllib.request.urlopen(req, timeout=30) as r:
        return json.load(r)


runs = get(f"{API}/actions/runs?per_page=25")["workflow_runs"]
print(f"== recent runs ({len(runs)}) ==")
for r in runs:
    print(f"#{r['id']} {r['name'][:20]:20s} ev={r['event']:16s} "
          f"{r['status']:11s} {str(r['conclusion']):9s} {r['head_sha'][:7]} "
          f"{r['created_at']}  {r['html_url']}")

failed = [r for r in runs if r["conclusion"] == "failure"][:3]
for r in failed:
    print(f"\n== failed run #{r['id']} {r['name']} ({r['event']}, {r['head_sha'][:7]}) ==")
    jobs = get(f"{API}/actions/runs/{r['id']}/jobs?per_page=20")["jobs"]
    for j in jobs:
        print(f"  job: {j['name']} -> {j['conclusion']}")
        for s in j.get("steps", []):
            mark = "*" if s["conclusion"] not in ("success", "skipped", None) else " "
            print(f"    {mark} {s['name'][:60]:60s} {s['status']}/{s['conclusion']}")
