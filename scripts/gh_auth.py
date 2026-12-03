#!/usr/bin/env python3
"""Authenticated GitHub API helper for the Quartz repo.

Token source: git remote origin URL (embedded credentials, same source as
previous session's dispatch_v0248.py). NEVER printed or echoed.
"""
import json
import subprocess
import urllib.request

OWNER, REPO = "Gsjsjzhznsz", "Rust-Minecraft-Launcher"
API = f"https://api.github.com/repos/{OWNER}/{REPO}"


def _token():
    url = subprocess.run(
        ["git", "-C", "/home/z/my-project", "config", "--get", "remote.origin.url"],
        capture_output=True, text=True, check=True,
    ).stdout.strip()
    if "@" not in url:
        return None
    tok = url.split("https://")[1].split("@")[0]
    tok = tok.removeprefix("x-access-token:").removeprefix("oauth:")
    return tok or None


TOKEN = _token()


def _hdr(extra=None):
    h = {"User-Agent": "quartz-ci", "Accept": "application/vnd.github+json"}
    if TOKEN:
        h["Authorization"] = f"Bearer {TOKEN}"
    if extra:
        h.update(extra)
    return h


def get(path_or_url, binary=False, timeout=120):
    url = path_or_url if path_or_url.startswith("http") else f"{API}{path_or_url}"
    req = urllib.request.Request(url, headers=_hdr())
    with urllib.request.urlopen(req, timeout=timeout) as r:
        data = r.read()
    return data if binary else json.loads(data)


def post(path, payload=None):
    req = urllib.request.Request(
        f"{API}{path}",
        data=json.dumps(payload or {}).encode(),
        headers=_hdr({"Content-Type": "application/json"}),
        method="POST",
    )
    with urllib.request.urlopen(req, timeout=60) as r:
        return r.status, (r.read().decode() if r.length else "")


def raw_request(url, data=b"", headers=None, method="GET"):
    """任意 URL 的带认证请求（uploads.github.com 资产上传 / 原始下载用）。"""
    req = urllib.request.Request(url, data=data, headers=headers or _hdr(), method=method)
    with urllib.request.urlopen(req, timeout=600) as r:
        return json.loads(r.read().decode())


def raw_delete(path):
    req = urllib.request.Request(f"{API}{path}", headers=_hdr(), method="DELETE")
    with urllib.request.urlopen(req, timeout=60) as r:
        return r.status


def runs(per_page=25, head_sha=None):
    q = f"/actions/runs?per_page={per_page}"
    if head_sha:
        q += f"&head_sha={head_sha}"
    return get(q)["workflow_runs"]


def jobs(run_id):
    return get(f"/actions/runs/{run_id}/jobs")["jobs"]


def job_log(job_id):
    # returns raw log text (redirected URL followed automatically)
    return get(f"/actions/jobs/{job_id}/logs", binary=True).decode("utf-8", "replace")


if __name__ == "__main__":
    print(f"token present: {bool(TOKEN)} (len={len(TOKEN) if TOKEN else 0})")
