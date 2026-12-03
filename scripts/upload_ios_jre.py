#!/usr/bin/env python3
"""Upload iOS JRE packs to the runtime-assets release + update SHA256SUMS.txt."""
import hashlib
import io
import sys
import urllib.request

sys.path.insert(0, "/home/z/my-project/scripts")
import gh_auth as gh  # noqa: E402

UP = "https://uploads.github.com/repos/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases"
FILES = [
    "jre8-ios-arm64-20260712-release.tar.xz",
    "jre17-ios-arm64-20260708-release.tar.xz",
    "jre21-ios-arm64-20260708-release.tar.xz",
    "jre25-ios-arm64-20260710-release.tar.xz",
]
SRC = "/home/z/my-project/download/ios-jre/x{v}/{f}"
NAME_BY_FILE = {
    "jre8-ios-arm64-20260712-release.tar.xz": ("8", "x8"),
    "jre17-ios-arm64-20260708-release.tar.xz": ("17", "x17"),
    "jre21-ios-arm64-20260708-release.tar.xz": ("21", "x21"),
    "jre25-ios-arm64-20260710-release.tar.xz": ("25", "x25"),
}


def upload(rel_id, name, data):
    req = urllib.request.Request(
        f"{UP}/{rel_id}/assets?name={name}",
        data=data,
        headers={
            "Authorization": f"Bearer {gh.TOKEN}",
            "Content-Type": "application/octet-stream",
            "User-Agent": "quartz-ci",
        },
        method="POST",
    )
    with urllib.request.urlopen(req, timeout=900) as r:
        return r.status


def delete_asset(rel_id, asset_id):
    req = urllib.request.Request(
        f"https://api.github.com/repos/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/assets/{asset_id}",
        headers={"Authorization": f"Bearer {gh.TOKEN}", "User-Agent": "quartz-ci"},
        method="DELETE",
    )
    urllib.request.urlopen(req, timeout=60)


rel = gh.get("/releases/tags/runtime-assets")
rid = rel["id"]
existing = {a["name"]: a["id"] for a in rel["assets"]}
print(f"release id={rid} existing assets={len(existing)}")

# ① 上传缺失的 iOS pack
for f in FILES:
    if f in existing:
        print(f"  skip (already uploaded): {f}")
        continue
    v, xdir = NAME_BY_FILE[f]
    path = f"{SRC.format(v=v, f=f)}"
    with open(path, "rb") as fh:
        blob = fh.read()
    st = upload(rid, f, blob)
    print(f"  uploaded {f} ({len(blob):,} B) -> {st}")

# ② SHA256SUMS.txt 增量更新
lines = []
if "SHA256SUMS.txt" in existing:
    cur = gh.get(f"/releases/assets/{existing['SHA256SUMS.txt']}", binary=False) if False else None
    req = urllib.request.Request(
        f"https://api.github.com/repos/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/assets/{existing['SHA256SUMS.txt']}",
        headers={
            "Authorization": f"Bearer {gh.TOKEN}",
            "Accept": "application/octet-stream",
            "User-Agent": "quartz-ci",
        },
    )
    import urllib.request as _u

    opener = _u.build_opener(_u.HTTPRedirectHandler())
    with opener.open(req, timeout=120) as r:
        lines = r.read().decode().splitlines()
    print(f"  SHA256SUMS.txt current lines: {len(lines)}")

have = {l.split()[1] for l in lines if l.strip()}
new_lines = list(lines)
for f in FILES:
    v, xdir = NAME_BY_FILE[f]
    path = f"{SRC.format(v=v, f=f)}"
    h = hashlib.sha256(open(path, "rb").read()).hexdigest()
    if f not in have:
        new_lines.append(f"{h}  {f}")
        print(f"  + {h[:16]}  {f}")

if "SHA256SUMS.txt" in existing and len(new_lines) > len(lines):
    delete_asset(rid, existing["SHA256SUMS.txt"])
    st = upload(rid, "SHA256SUMS.txt", ("\n".join(new_lines) + "\n").encode())
    print(f"  SHA256SUMS.txt updated ({len(new_lines)} lines) -> {st}")

print("done")
