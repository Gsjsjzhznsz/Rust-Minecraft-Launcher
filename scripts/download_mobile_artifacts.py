#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Download latest mobile artifacts (APK + IPA) from green CI runs of 6fdcc97."""
import hashlib
import json
import os
import re
import subprocess
import sys
import urllib.request
import urllib.error
import zipfile

REPO = "Gsjsjzhznsz/Rust-Minecraft-Launcher"
ARTIFACTS = [
    (16286857027, "apk"),
    (16290520294, "ipa"),
]
OUTDIR = "/tmp/mobile"


def get_token():
    url = subprocess.check_output(["git", "config", "--get", "remote.origin.url"],
                                  text=True, cwd="/home/z/my-project").strip()
    m = re.search(r"https://([^@]+)@github\.com/", url)
    return m.group(1) if m else ""


TOKEN = get_token()


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


opener = urllib.request.build_opener(NoRedirect)

os.makedirs(OUTDIR, exist_ok=True)

for aid, label in ARTIFACTS:
    print(f"== artifact {aid} ({label}) ==")
    req = urllib.request.Request(
        f"https://api.github.com/repos/{REPO}/actions/artifacts/{aid}/zip",
        headers={"Authorization": f"Bearer {TOKEN}", "User-Agent": "release-pub"})
    try:
        resp = opener.open(req, timeout=60)
        loc = resp.headers.get("Location")
        if resp.status != 200:
            print("unexpected direct status", resp.status)
            sys.exit(1)
    except urllib.error.HTTPError as e:
        if e.code in (301, 302, 303, 307):
            loc = e.headers["Location"]
        else:
            print("artifact zip HTTP", e.code)
            sys.exit(1)
    zpath = os.path.join(OUTDIR, f"{label}.zip")
    r2 = urllib.request.Request(loc, headers={"User-Agent": "release-pub"})
    with urllib.request.urlopen(r2, timeout=600) as r, open(zpath, "wb") as f:
        total = 0
        while True:
            chunk = r.read(1 << 20)
            if not chunk:
                break
            f.write(chunk)
            total += len(chunk)
    print(f"  zip downloaded: {total} bytes")

    exdir = os.path.join(OUTDIR, label)
    os.makedirs(exdir, exist_ok=True)
    with zipfile.ZipFile(zpath) as z:
        z.extractall(exdir)
        for n in z.namelist():
            p = os.path.join(exdir, n)
            if os.path.isfile(p):
                h = hashlib.sha256()
                with open(p, "rb") as fp:
                    for chunk in iter(lambda: fp.read(1 << 20), b""):
                        h.update(chunk)
                print(f"  extracted: {n} | {os.path.getsize(p)} bytes | sha256={h.hexdigest()[:16]}")
print("DONE")
