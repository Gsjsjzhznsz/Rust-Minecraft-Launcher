#!/usr/bin/env python3
"""触发 ios.yml workflow_dispatch（v0.2.63 ipa/tipa 重发）并回查运行状态。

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
TAG = "v0.2.63"
NOTES = (
    "v0.2.63：①Rust MC 启动黑屏根修——真机 quartz-crash.log 两案实锤 hud-pipeline"
    "与 world-pipeline 同在 main pass（Depth24Plus 深度附件）绘制而 HUD 管线"
    "depth_stencil=None，wgpu 校验报『Incompatible depth-stencil attachment format』"
    "panic 杀引擎线程首帧黑屏；修复=HUD 声明 Depth24Plus 深度状态（Always 不写深度，"
    "顶层覆盖语义不变）。②iOS Java 版启动闪退根修——launch 日志实锤 libjli"
    "（macOS/iOS 移植版）apple_main 线程 dlsym(RTLD_DEFAULT, main) 失败"
    "『error locating main entrypoint』exit(1)；修复=QuartzIosBridge 导出"
    "quartz_jvm_reentry_active/main 重入契约 + main.mm 最顶端转交启动器语义"
    "（Prisma/Amethyst 谱系同款契约；出厂 libjli ParkEventLoop 二进制验证在位）。"
    "宿主 200 单测三绿 + iOS/Android target check 通过"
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
