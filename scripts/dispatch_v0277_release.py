#!/usr/bin/env python3
"""v0.2.77 Release dispatch：手动触发 android.yml 构建并发布 APK。

背景：6f4805a 关闭了 main push 自动 APK 构建（省资源），按需 dispatch 补位。
凭据取自 git remote origin URL 内嵌 token，全程不回显。
"""

import json
import subprocess
import sys
import time
import urllib.error
import urllib.request

REPO = "Gsjsjzhznsz/Rust-Minecraft-Launcher"
WORKFLOW = "android.yml"
TAG = "v0.2.77"
NOTES = """## Quartz v0.2.77 —— 日志零新增缺口补齐

针对「12/5 后日志页零新增」三缺口：

1. **Rust 26.3 页事件全落盘**：一键配置开始/失败、引擎启动/停止/失败等前端事件同步写入 launcher-YYYYMMDD.log——此前只进内存控制台，重启即丢，用户所有 Rust 尝试在日志页无据可查。
2. **Java 启动链入口落盘**：启动请求（版本/快速连服参数）与被拒（已有游戏进程）两条落盘——此前只有 :game 进程 spawn 成功后的 launch-*.log，预检/下载/门控失败无痕。
3. **已有链路核对完整**：启动器启动行（含存储根/布局诊断）、任务流事件、自诊断卡、日志页三目录同扫——未受 iOS 合并影响。

排障指引：若本版仍零新增，打开 日志→自诊断卡，把「主目录/兜底目录/实际写入目录/失败计数」内容发给我们即可一击定位。

本应用为非官方第三方启动器，非 Minecraft 官方产品，与 Mojang / Microsoft 无隶属关系；不随应用分发任何游戏文件，运行时取自官方端点，使用需持有正版授权（仅限已购玩家单机 / 局域网）。"""


def token() -> str:
    url = subprocess.run(
        ["git", "-C", "/home/z/my-project", "remote", "get-url", "origin"],
        capture_output=True, text=True, check=True,
    ).stdout.strip()
    return url.split("//")[1].split("@")[0]


def api(path: str, tok: str, method: str = "GET", body: dict | None = None):
    req = urllib.request.Request(
        f"https://api.github.com/repos/{REPO}/{path}",
        data=json.dumps(body).encode() if body is not None else None,
        method=method,
        headers={
            "Authorization": "Bearer " + tok,
            "Accept": "application/vnd.github+json",
        },
    )
    try:
        r = urllib.request.urlopen(req, timeout=30)
        return r.status, (json.loads(r.read() or b"{}") if method != "POST" or r.status != 204 else {})
    except urllib.error.HTTPError as e:
        return e.code, json.loads(e.read() or b"{}")


def main() -> int:
    tok = token()
    code, resp = api(
        f"actions/workflows/{WORKFLOW}/dispatches",
        tok, "POST",
        {"ref": "main", "inputs": {"release_tag": TAG, "release_notes": NOTES}},
    )
    print(f"dispatch android.yml release_tag={TAG}: HTTP {code}")
    if code not in (204, 200):
        print(json.dumps(resp, ensure_ascii=False)[:500])
        return 1
    time.sleep(6)
    code, runs = api(
        f"actions/workflows/{WORKFLOW}/runs?event=workflow_dispatch&per_page=2", tok
    )
    for r in runs.get("workflow_runs", [])[:2]:
        print(f"run id={r['id']} head={r['head_sha'][:7]} {r['status']}/{r['conclusion']} {r['created_at']}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
