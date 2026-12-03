"""Verify Release v0.2.48: assets present; tipa binary has embedded asset keys;
no debug-dylib artifacts; app structure sane."""
import io
import json
import re
import subprocess
import urllib.request
import zipfile

OWNER, REPO = "Gsjsjzhznsz", "Rust-Minecraft-Launcher"
TAG = "v0.2.48"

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


rel = raw(f"https://api.github.com/repos/{OWNER}/{REPO}/releases/tags/{TAG}")
print(f"== Release {TAG}  published={rel['published_at']}")
for a in rel["assets"]:
    print(f"  {a['name']:38s} {a['size']:>12,} B  sha256={a.get('digest','?')[:20]}")

tipa = next(a for a in rel["assets"] if a["name"].endswith(".tipa"))
blob = raw(tipa["browser_download_url"], binary=True)
zf = zipfile.ZipFile(io.BytesIO(blob))
names = zf.namelist()
print("\n== tipa entries:")
for n in names:
    print("  ", n)

debug_dylibs = [n for n in names if "preview.dylib" in n or n.endswith(".debug.dylib")]
print("\n== debug dylibs present:", bool(debug_dylibs), debug_dylibs)

markers = [b"localhost:5173", b"tauri://localhost", b"index.html"]
targets = [n for n in names if not n.endswith("/") and ".app/" in n]
for n in targets:
    data = zf.read(n)
    hashed = sorted(set(re.findall(rb"assets/index-[A-Za-z0-9_-]{8}\.(?:js|css)", data)))
    hits = {m.decode(): data.count(m) for m in markers if data.count(m)}
    if hashed or hits:
        print(f"== {n} ({len(data):,} B)")
        if hits:
            print(f"   markers: {hits}")
        if hashed:
            print(f"   EMBEDDED ASSET KEYS: {[h.decode() for h in hashed]}")
