#!/usr/bin/env python3
"""拉取 iOS run 失败 job 的日志（打包步骤段落）。"""
import json
import subprocess
import sys
import urllib.request

REPO = "Gsjsjzhznsz/Rust-Minecraft-Launcher"
RUN_ID = int(sys.argv[1]) if len(sys.argv) > 1 else 47636105018


class RedirectNoAuth(urllib.request.HTTPRedirectHandler):
    """302 到 blob host 时丢掉 Authorization 头。"""

    def redirect_request(self, req, fp, code, msg, headers, newurl):
        new = urllib.request.Request(
            newurl,
            headers={k: v for k, v in req.headers.items() if k.lower() != "authorization"},
        )
        return new


def token() -> str:
    url = subprocess.run(
        ["git", "-C", "/home/z/my-project", "remote", "get-url", "origin"],
        capture_output=True, text=True, check=True,
    ).stdout.strip()
    return url.split("//")[1].split("@")[0]


def api(path: str, tok: str, raw: bool = False):
    req = urllib.request.Request(
        f"https://api.github.com/repos/{REPO}/{path}",
        headers={
            "Accept": "application/vnd.github+json",
            "User-Agent": "quartz-ci-log",
            "Authorization": f"Bearer {tok}",
        },
    )
    with urllib.request.urlopen(req, timeout=30) as r:
        data = r.read()
        return data if raw else json.loads(data)


def main():
    tok = token()
    jobs = api(f"actions/runs/{RUN_ID}/jobs", tok)
    job_id = None
    for j in jobs.get("jobs", []):
        print(f"job: {j['name']} -> {j['conclusion']} id={j['id']}")
        if j["conclusion"] == "failure":
            job_id = j["id"]
    if not job_id:
        print("no failed job")
        return 1
    # raw log —— 日志经 302 跳 signed blob URL，重定向必须剥离鉴权头（urllib
    # 默认把 Authorization 原样转发到新 host → blob 端 401）。手工跟一跳。
    import urllib.parse

    req = urllib.request.Request(
        f"https://api.github.com/repos/{REPO}/actions/jobs/{job_id}/logs",
        headers={
            "User-Agent": "quartz-ci-log",
            "Authorization": f"Bearer {tok}",
        },
    )
    opener = urllib.request.build_opener(RedirectNoAuth())
    with opener.open(req, timeout=120) as r:
        log = r.read().decode("utf-8", "replace")
    open("/tmp/ios_run.log", "w").write(log)
    # 打印打包步骤附近
    lines = log.splitlines()
    for i, ln in enumerate(lines):
        if "main" in ln and ("export" in ln or "_main" in ln or "dyld_info" in ln):
            print(f"L{i}: {ln}")
    # 尾部 60 行
    print("==== TAIL ====")
    for ln in lines[-60:]:
        print(ln)


if __name__ == "__main__":
    main()
