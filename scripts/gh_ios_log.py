"""Fetch job log for the iOS release run that produced v0.2.47 tipa."""
import json
import subprocess
import urllib.request

OWNER, REPO = "Gsjsjzhznsz", "Rust-Minecraft-Launcher"
API = f"https://api.github.com/repos/{OWNER}/{REPO}"
RUN_ID = 46885042996  # iOS IPA CI dispatch 5f024d4 -> v0.2.47 tipa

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


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


jobs = json.loads(raw(f"{API}/actions/runs/{RUN_ID}/jobs?per_page=10"))
for job in jobs["jobs"]:
    print(f"job: {job['name']} -> {job['conclusion']}  id={job['id']}")
    for s in job.get("steps", []):
        print(f"   {s['name'][:46]:46s} {s['conclusion']}")

job = jobs["jobs"][0]
opener = urllib.request.build_opener(NoRedirect)
req = urllib.request.Request(f"{API}/actions/jobs/{job['id']}/logs", headers={
    "User-Agent": "quartz-debug",
    "Authorization": f"Bearer {TOKEN}",
})
try:
    opener.open(req, timeout=60)
    raise RuntimeError("expected redirect")
except urllib.error.HTTPError as e:
    if e.code not in (301, 302, 303, 307):
        raise
    signed = e.headers["Location"]
with urllib.request.urlopen(urllib.request.Request(signed, headers={"User-Agent": "q"}), timeout=120) as r:
    text = r.read().decode("utf-8", "replace").replace("\ufeff", "")
open("/tmp/ios_build.log", "w").write(text)
lines = text.splitlines()
print(f"\ntotal lines: {len(lines)} saved /tmp/ios_build.log")
for i, ln in enumerate(lines):
    if any(k in ln for k in ("ui-cache", "Cache hit", "cache-hit", "npm ci", "vite",
                             "built in", "dist/", "Compiling quartz-shell-tauri",
                             "custom-protocol", "DEP_TAURI", "warning: tauri",
                             "frontendDist", "ui/dist")):
        print(f"{i}: {ln[:200]}")
