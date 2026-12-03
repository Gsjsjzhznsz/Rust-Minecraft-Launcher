#!/usr/bin/env python3
"""Verify Release v0.2.49: assets, tipa asset keys, iOS pack routing strings."""
import io
import re
import sys
import zipfile

sys.path.insert(0, "/home/z/my-project/scripts")
import gh_auth as gh  # noqa: E402
from fetch_release_assets import get_bin  # noqa: E402  (reuse downloader)

rel = gh.get("/releases/tags/v0.2.49")
print(f"== Release {rel['tag_name']} published={rel['published_at']}")
for a in rel["assets"]:
    print(f"  {a['name']:44s} {a['size']:>12,} B  {a.get('digest', '')[:22]}")

tipa = next(a for a in rel["assets"] if a["name"].endswith(".tipa"))
blob = get_bin(tipa["browser_download_url"])
zf = zipfile.ZipFile(io.BytesIO(blob))
bin_name = [n for n in zf.namelist() if n.endswith(".app/Quartz Launcher")][0]
data = zf.read(bin_name)

hashed = sorted(set(re.findall(rb"assets/index-[A-Za-z0-9_-]{8}\.(?:js|css)", data)))
print(f"\n== UI 嵌入资产键: {len(hashed)} 个 {[h.decode() for h in hashed]}")
markers = {m.decode(): data.count(m) for m in [b"localhost:5173", b"tauri://localhost"] if data.count(m)}
print(f"== URL 标记: {markers}")

ios_markers = [
    b"jre17-ios-arm64-20260708-release.tar.xz",
    b"jre21-ios-arm64-20260708-release.tar.xz",
    b"jre25-ios-arm64-20260710-release.tar.xz",
    b"jre8-ios-arm64-20260712-release.tar.xz",
    b"libjli.dylib",
    b"lib/server/libjvm.dylib",
    b"RUNTIME_MISSING:",
    b"quartz_ios_launch_game",
    b"JetsamEvent",
]
print("== M-i1 编入标记（iOS pack 路由 / 桥 / 崩溃规则）:")
for m in ios_markers:
    print(f"  {m.decode():45s} count={data.count(m)}")
