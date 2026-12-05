#!/usr/bin/env python3
"""v0.2.61 发布盯线：轮询 android.yml / ios.yml 最新 run 状态（release_tag 分组）。"""
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import gh_auth as gh

TAG = "v0.2.61"
WF = {"android.yml": "android", "ios.yml": "ios"}


def runs_for(wf):
    data = gh.get(f"/actions/workflows/{wf}/runs?per_page=10")
    runs = data["workflow_runs"]
    return [r for r in runs if (r.get("display_title") or "").find(TAG) >= 0 or (r.get("head_branch") == "main" and r["event"] == "workflow_dispatch")]


def main():
    deadline = time.time() + 55 * 60
    seen_done = set()
    while time.time() < deadline:
        lines = []
        all_done = True
        for wf, label in WF.items():
            runs = runs_for(wf)
            run = runs[0] if runs else None
            if not run:
                lines.append(f"{label}: (no run yet)")
                all_done = False
                continue
            status, conclusion, rid = run["status"], run["conclusion"], run["id"]
            lines.append(f"{label}: {status}/{conclusion or '-'} id={rid}")
            if status != "completed":
                all_done = False
            elif rid not in seen_done:
                seen_done.add(rid)
        stamp = time.strftime("%H:%M:%S")
        print(f"[{stamp}] " + " | ".join(lines), flush=True)
        if all_done and seen_done:
            print("ALL_DONE", flush=True)
            return 0
        time.sleep(60)
    print("TIMEOUT", flush=True)
    return 1


if __name__ == "__main__":
    sys.exit(main())
