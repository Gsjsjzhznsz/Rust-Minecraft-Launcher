#!/usr/bin/env python3
"""触发 ios.yml workflow_dispatch（v0.2.59 ipa/tipa 重发）并回查运行状态。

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
TAG = "v0.2.59"
NOTES = (
    "v0.2.59：①iOS dlopen libjli「code signature invalid」根治——jre17/21 随 ipa 内置"
    "（随包重签连带生效）+ install_dir bundle 优先单源 + 运行期下载早退；"
    "②jres 路径双重容器嵌套根治（iOS root 权威化+嵌套垃圾自愈迁移+防污染注入）；"
    "③Rust MC 原生引擎 v1 实装（quartz-rustmc：wgpu 体素渲染/程序化地形材质/触控摇杆/SLP 测速，"
    "无 JIT/无 JVM/无 WebView，上游对齐 Horizon）+ ObjC 触摸/尺寸/层胶水+旋转跟随；"
    "④MC 26.x 年份版本 renderbus 显式适配。宿主 198 单测全绿+iOS/Android 交叉检查通过"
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
            "Authorization": "Bearer " + tok,
            "Accept": "application/vnd.github+json",
        },
    )
    try:
        r = urllib.request.urlopen(req, timeout=30)
        return r.status, json.loads(r.read() or b"{}")
    except urllib.error.HTTPError as e:
        return e.code, json.loads(e.read() or b"{}")


def main() -> int:
    tok = token()
    code, resp = api(
        f"actions/workflows/{WORKFLOW}/dispatches",
        tok,
        "POST",
        {"ref": "main", "inputs": {"release_tag": TAG, "release_notes": NOTES}},
    )
    if code not in (204, 200):
        print(f"dispatch 失败 HTTP {code}: {resp}")
        return 1
    print(f"dispatch 已受理 HTTP {code}")

    # 等待运行出现
    for _ in range(10):
        time.sleep(5)
        code, resp = api(f"actions/workflows/{WORKFLOW}/runs?per_page=1", tok)
        runs = resp.get("workflow_runs", [])
        if runs:
            run = runs[0]
            print(
                f"最新运行: id={run['id']} status={run['status']} "
                f"event={run['event']} head={run['head_sha'][:8]} url={run['html_url']}"
            )
            return 0
    print("运行尚未出现（可能排队延迟）")
    return 0


if __name__ == "__main__":
    sys.exit(main())
