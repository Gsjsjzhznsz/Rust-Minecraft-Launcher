"""Download the released tipa, extract the app binary, scan for embedded-asset
markers vs devUrl markers."""
import json
import re
import subprocess
import urllib.request
import zipfile
import io

OWNER, REPO = "Gsjsjzhznsz", "Rust-Minecraft-Launcher"

remote_url = subprocess.run(
    ["git", "-C", "/home/z/my-project", "config", "--get", "remote.origin.url"],
    capture_output=True, text=True, check=True,
).stdout.strip()
TOKEN = remote_url.split("https://")[1].split("@")[0] if "@" in remote_url else None


def raw(url, binary=False):
    req = urllib.request.Request(url, headers={
        "User-Agent": "quartz-debug",
        **({"Authorization": f"Bearer {TOKEN}"} if TOKEN else {}),
    })
    with urllib.request.urlopen(req, timeout=180) as r:
        data = r.read()
    return data if binary else json.loads(data)


rel = raw(f"https://api.github.com/repos/{OWNER}/{REPO}/releases/tags/v0.2.47")
tipa = next(a for a in rel["assets"] if a["name"].endswith(".tipa"))
print("tipa:", tipa["name"], tipa["size"])
blob = raw(tipa["browser_download_url"], binary=True)
open("/tmp/quartz.tipa", "wb").write(blob)

zf = zipfile.ZipFile(io.BytesIO(blob))
names = zf.namelist()
print("entries:", names)
# scan every non-directory file inside the .app, report per-file marker hits
targets = [n for n in names if not n.endswith("/") and ".app/" in n]
print(f"scanning {len(targets)} files")

markers = [
    b"localhost:5173", b"tauri://localhost", b"ipc://localhost",
    b"index-CQDI5hOw",  # vite hashed js from CI log (same content -> same hash)
    b"assets/index", b"__APP_VERSION__", b"index.html",
    b"http://tauri.localhost",
]
for n in targets:
    data = zf.read(n)
    hits = {m.decode(): data.count(m) for m in markers if data.count(m)}
    if hits:
        print(f"{n}  ({len(data):,} B): {hits}")
    hashed = sorted(set(re.findall(rb"assets/index-[A-Za-z0-9_-]{8}\.(?:js|css)", data)))
    if hashed:
        print(f"{n}: hashed assets {[h.decode() for h in hashed][:10]}")
print("scan done")

