#!/usr/bin/env python3
"""Tiny GitHub public-API reader: python3 gh_api.py <api-path> [max_chars]"""
import json, sys, urllib.request

def get(path):
    url = f"https://api.github.com{path}"
    req = urllib.request.Request(url, headers={
        "Accept": "application/vnd.github+json",
        "User-Agent": "quartz-ci-check",
    })
    with urllib.request.urlopen(req, timeout=30) as r:
        return json.load(r)

if __name__ == "__main__":
    path = sys.argv[1]
    limit = int(sys.argv[2]) if len(sys.argv) > 2 else 60000
    data = get(path)
    out = json.dumps(data, ensure_ascii=False, indent=2)
    print(out[:limit])
    if len(out) > limit:
        print(f"...[truncated {len(out)-limit} chars]")
