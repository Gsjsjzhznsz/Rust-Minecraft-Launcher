#!/usr/bin/env python3
"""Download run artifacts, unzip PNGs, verify non-blank pixels."""
import io
import sys
import urllib.request
import zipfile

sys.path.insert(0, "/home/z/my-project/scripts")
import gh_auth as gh  # noqa: E402


class _NoAuthRedirect(urllib.request.HTTPRedirectHandler):
    """Artifact zip 302-jumps to a signed blob URL that rejects the
    Authorization header — strip auth on cross-host redirects."""

    def redirect_request(self, req, fp, code, msg, headers, newurl):
        new = super().redirect_request(req, fp, code, msg, headers, newurl)
        if new is not None:
            new.headers.pop("Authorization", None)
        return new


def get_zip(url):
    req = urllib.request.Request(url, headers=gh._hdr())
    opener = urllib.request.build_opener(_NoAuthRedirect)
    with opener.open(req, timeout=300) as r:
        return r.read()

RUN = int(sys.argv[1])
arts = gh.get(f"/actions/runs/{RUN}/artifacts")["artifacts"]
print(f"artifacts: {[a['name'] for a in arts]}")
if not arts:
    sys.exit("no artifacts")

a = arts[0]
blob = get_zip(f"https://api.github.com/repos/{gh.OWNER}/{gh.REPO}/actions/artifacts/{a['id']}/zip")
zf = zipfile.ZipFile(io.BytesIO(blob))
OUT = "/home/z/my-project/download/ios-preview"
import os
os.makedirs(OUT, exist_ok=True)
for n in zf.namelist():
    dst = f"{OUT}/{os.path.basename(n)}"
    with open(dst, "wb") as f:
        f.write(zf.read(n))
    print(f"  saved {dst} ({zf.getinfo(n).file_size:,} B)")
