#!/usr/bin/env python3
"""带 token 的 GitHub API 查询：仓库可见性 / 最近 runs / 指定 workflow 文件内容核对。
token 从 git remote URL 提取，绝不打印。"""
import json
import subprocess
import sys
import urllib.request

REPO = "Gsjsjzhznsz/Rust-Minecraft-Launcher"


def token():
    url = subprocess.check_output(
        ["git", "remote", "get-url", "origin"], text=True, cwd="/home/z/my-project"
    ).strip()
    # https://<token>@github.com/...
    if "@" in url:
        return url.split("//")[1].split("@")[0]
    return ""


def api(path):
    req = urllib.request.Request(
        f"https://api.github.com{path}",
        headers={
            "Authorization": f"Bearer {token()}",
            "Accept": "application/vnd.github+json",
            "User-Agent": "quartz-ci-check",
        },
    )
    with urllib.request.urlopen(req) as r:
        return json.load(r)


def main():
    mode = sys.argv[1] if len(sys.argv) > 1 else "all"

    if mode == "jobs":
        run_id = sys.argv[2]
        d = api(f"/repos/{REPO}/actions/runs/{run_id}/jobs?per_page=30")
        for j in d.get("jobs", []):
            print(f"job {j['id']}  {j['name'][:40].ljust(40)} {j['status']}/{j['conclusion']}")
            for s in j.get("steps", []):
                if s["conclusion"] not in ("success", "skipped", None):
                    print(f"    step: {s['name'][:50]} -> {s['conclusion']}")
        return

    if mode == "joblog":
        job_id = sys.argv[2]

        class NoRedirect(urllib.request.HTTPRedirectHandler):
            def redirect_request(self, req, fp, code, msg, headers, newurl):
                return None

        opener = urllib.request.build_opener(NoRedirect)
        req = urllib.request.Request(
            f"https://api.github.com/repos/{REPO}/actions/jobs/{job_id}/logs",
            headers={
                "Authorization": f"Bearer {token()}",
                "User-Agent": "quartz-ci-check",
            },
        )
        try:
            opener.open(req)
            url, hdrs = req.full_url, None
        except urllib.error.HTTPError as e:
            if e.code not in (301, 302, 303, 307):
                raise
            url = e.headers["Location"]
        # Azure 签名 URL：绝不带 Authorization 头
        req2 = urllib.request.Request(url, headers={"User-Agent": "quartz-ci-check"})
        with urllib.request.urlopen(req2) as r:
            data = r.read().decode("utf-8", "replace")
        tail = int(sys.argv[3]) if len(sys.argv) > 3 else 80
        lines = data.splitlines()
        print(f"(log {len(lines)} lines, tail {tail})")
        for ln in lines[-tail:]:
            print(ln)
        return

    if mode in ("all", "repo"):
        d = api(f"/repos/{REPO}")
        print(f"visibility: {d.get('visibility')} private: {d.get('private')}")
        print(f"default_branch: {d.get('default_branch')} pushed_at: {d.get('pushed_at')}")

    if mode in ("all", "runs"):
        d = api(f"/repos/{REPO}/actions/runs?per_page=15")
        print(f"total runs: {d.get('total_count')}")
        for r in d.get("workflow_runs", []):
            print(
                f"{r['created_at']} {r['name'][:26].ljust(26)} {r['head_sha'][:7]} "
                f"{r['event'][:12].ljust(12)} {r['status']}/{r['conclusion']}  id={r['id']}"
            )

    if mode in ("all", "files"):
        for f in (".github/workflows/pages.yml", ".github/workflows/renderers.yml"):
            d = api(f"/repos/{REPO}/contents/{f}")
            import base64

            content = base64.b64decode(d["content"]).decode()
            for line in content.splitlines():
                if "branches" in line or "paths" in line or "tags" in line:
                    print(f"{f}: {line!r}")


if __name__ == "__main__":
    main()
