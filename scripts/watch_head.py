#!/usr/bin/env python3
"""等待 push 触发的全部 run 完成（按 head_sha 过滤），状态变化才打印。"""
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from gh_auth import OWNER, REPO, _token, runs  # noqa: E402

import json  # noqa: E402
import urllib.request  # noqa: E402


def head_sha() -> str:
    ref = Path("/home/z/my-project/.git/HEAD").read_text().strip()
    if ref.startswith("ref:"):
        ref = Path(f"/home/z/my-project/.git/{ref[5:].strip()}").read_text().strip()
    return ref[:12]


def main() -> None:
    max_min = float(sys.argv[1]) if len(sys.argv) > 1 else 45
    sha = head_sha()
    print(f"watch sha={sha}")
    deadline = time.time() + max_min * 60
    seen = ""
    while time.time() < deadline:
        rs = runs(per_page=20, head_sha=sha)
        rows = []
        done = True
        for r in rs:
            status = r.get("status")
            concl = r.get("conclusion")
            rows.append(f"{r['id']} {r['name']}: {status}/{concl}")
            if status != "completed":
                done = False
        sig = "|".join(rows)
        if sig != seen:
            print("\n".join(rows), flush=True)
            print("(poll %ds)" % int(time.time() % 100000), flush=True)
            seen = sig
        if done and rows:
            print("FINAL: all completed")
            return
        time.sleep(45)
    print("TIMEOUT")


if __name__ == "__main__":
    main()
