#!/usr/bin/env python3
"""触发 ios.yml workflow_dispatch（v0.2.64 ipa/tipa 发布）并回查运行状态。

凭据取自 git remote origin URL 内嵌 token，全程不回显。
"""

import json
import subprocess
import sys
import time
import urllib.error
import urllib.request

REPO = "Gsjsjzhznsz/Rust-Minecraft-Launcher"
WORKFLOW = "ios.yml"
TAG = "v0.2.64"
NOTES = (
    "v0.2.64：iOS Java 版启动闪退真根修（v0.2.63 重入分支的符号缺失盲区）——"
    "libjli apple_main 线程 dlsym(RTLD_DEFAULT,\"main\") 在 iOS 默认导出 trie 为空下"
    "永远失败 exit(1)「error locating main entrypoint」，v0.2.63 的 main.mm 重入分支"
    "因此永远执行不到；本版把 _main 加进主二进制导出集"
    "（-Wl,-exported_symbol,_main，Prisma/Amethyst 谱系同款），CI 加 dyld_info -exports"
    " 硬断言杜绝回归。Java 版启动后不再闪退。另：日志页排障指引补闪退取证两路"
    "（App 内日志页 / 文件 App quartz-game→logs）。Rust MC 部分无改动（黑屏根修沿用 v0.2.63）。"
)


def token() -> str:
    url = subprocess.run(
        ["git", "-C", "/home/z/my-project", "remote", "get-url", "origin"],
        capture_output=True, text=True, check=True,
    ).stdout.strip()
    return url.split("//")[1].split("@")[0]


def api(path: str, tok: str, method: str = "GET", body: dict | None = None):
    req = urllib.request.Request(
        f"https://api.github.com/repos/{REPO}/{path}",
        data=json.dumps(body).encode() if body else None,
        method=method,
        headers={
            "Accept": "application/vnd.github+json",
            "User-Agent": "quartz-ci-dispatch",
            "Authorization": f"Bearer {tok}",
        },
    )
    with urllib.request.urlopen(req, timeout=30) as r:
        data = r.read().decode()
        return json.loads(data) if data else {}


def main():
    tok = token()
    head = api("commits/main", tok)
    sha = head["sha"]
    print(f"main HEAD = {sha[:7]}")

    api(
        f"actions/workflows/{WORKFLOW}/dispatches",
        tok,
        method="POST",
        body={
            "ref": "main",
            "inputs": {"release_tag": TAG, "release_notes": NOTES},
        },
    )
    print(f"dispatched {WORKFLOW} release_tag={TAG}")

    # 回查：等 run 出现
    for i in range(12):
        time.sleep(5)
        runs = api(f"actions/workflows/{WORKFLOW}/runs?per_page=3", tok)
        for r in runs.get("workflow_runs", []):
            if r["head_sha"] == sha and r["event"] == "workflow_dispatch":
                print(f"run started: id={r['id']} #{r['run_number']} url={r['html_url']}")
                return 0
        print(f"  waiting for run... ({i + 1})")
    print("run 未在 60s 内出现，请手动查 Actions 页")
    return 1


if __name__ == "__main__":
    sys.exit(main())
