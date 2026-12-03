"""Download (in-memory) the failed Android run logs and grep the failing step."""
import io
import json
import subprocess
import urllib.request
import zipfile

OWNER, REPO = "Gsjsjzhznsz", "Rust-Minecraft-Launcher"
API = f"https://api.github.com/repos/{OWNER}/{REPO}"
RUN_ID = 46893895250  # Android APK CI, dispatch, 854f7a0, failure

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
    with urllib.request.urlopen(req, timeout=120) as r:
        return r.read()


# jobs -> find the build job id, then fetch its logs directly
jobs = json.loads(raw(f"{API}/actions/runs/{RUN_ID}/jobs?per_page=10"))
job = jobs["jobs"][0]
print(f"job: {job['name']} ({job['conclusion']})  id={job['id']}")

# Job logs redirect to a signed Azure URL that must NOT receive the Bearer header,
# so redo the request manually: first capture the Location, then fetch it bare.
class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None

opener = urllib.request.build_opener(NoRedirect)
req = urllib.request.Request(f"{API}/actions/jobs/{job['id']}/logs", headers={
    "User-Agent": "quartz-debug",
    "Authorization": f"Bearer {TOKEN}",
})
try:
    opener.open(req, timeout=60)
    raise RuntimeError("expected a redirect")
except urllib.error.HTTPError as e:
    if e.code not in (301, 302, 303, 307):
        raise
    signed = e.headers["Location"]
req2 = urllib.request.Request(signed, headers={"User-Agent": "quartz-debug"})
with urllib.request.urlopen(req2, timeout=120) as r:
    blob = r.read()

text = blob.decode("utf-8", "replace").replace("\ufeff", "")
open("/tmp/android_build.log", "w").write(text)
lines = text.splitlines()
print(f"total lines: {len(lines)} — saved to /tmp/android_build.log")
# show lines around the failure markers
for i, ln in enumerate(lines):
    if ("##[error]" in ln or "error:" in ln.lower() or "FAILED" in ln
            or "Exception" in ln or "Quartz UI" in ln or "QUARTZ_UI" in ln):
        print(f"{i}: {ln[:240]}")
