#!/usr/bin/env python3
"""Download release assets (ipa/apk/tipa), unzip ipa, inspect payloads."""
import io
import os
import sys
import urllib.request
import zipfile

sys.path.insert(0, "/home/z/my-project/scripts")
import gh_auth as gh  # noqa: E402


class _NoAuthRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        new = super().redirect_request(req, fp, code, msg, headers, newurl)
        if new is not None:
            new.headers.pop("Authorization", None)
        return new


def get_bin(url):
    req = urllib.request.Request(url, headers=gh._hdr())
    opener = urllib.request.build_opener(_NoAuthRedirect)
    with opener.open(req, timeout=600) as r:
        return r.read()


rel = gh.get("/releases/tags/v0.2.48")
OUT = "/home/z/my-project/download/inspect-v0248"
os.makedirs(OUT, exist_ok=True)

for a in rel["assets"]:
    dst = f"{OUT}/{a['name']}"
    if not os.path.exists(dst) or os.path.getsize(dst) != a["size"]:
        print(f"downloading {a['name']} ({a['size']:,} B)...")
        with open(dst, "wb") as f:
            f.write(get_bin(a["browser_download_url"]))
    print(f"  {dst}")

# unzip ipa
ipa = f"{OUT}/Quartz-0.2.48-ios-arm64.ipa"
zf = zipfile.ZipFile(ipa)
print("\n== ipa entries:")
for i in zf.infolist():
    print(f"  {i.file_size:>12,}  {i.filename}")
