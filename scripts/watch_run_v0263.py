#!/usr/bin/env python3
"""盯 v0.2.63 发布 run 到终态（成功/失败），输出结论与产物清单。"""
import sys
import time

sys.path.insert(0, "/home/z/my-project/scripts")
import gh_auth as gh

RUN_ID = int(sys.argv[1]) if len(sys.argv) > 1 else 47547228137
DEADLINE = time.time() + 55 * 60  # 单次调用 55 分钟上限，超时由外层重调


def main() -> int:
    while time.time() < DEADLINE:
        run = gh.get(f"/actions/runs/{RUN_ID}")
        status, conclusion = run["status"], run.get("conclusion")
        jobs = gh.jobs(RUN_ID)
        lines = [f"[{time.strftime('%H:%M:%S')}] status={status} conclusion={conclusion}"]
        for j in jobs:
            lines.append(f"  job={j['name']} status={j['status']} conclusion={j.get('conclusion')}")
        print("\n".join(lines), flush=True)
        if status == "completed":
            if conclusion == "success":
                rel_tag = "v0.2.63"
                try:
                    rel = gh.get(f"/releases/tags/{rel_tag}")
                    print(f"release {rel_tag}: assets={[a['name'] for a in rel['assets']]}")
                except Exception as e:  # noqa: BLE001
                    print(f"release 查询失败: {e}")
                return 0
            print(f"RUN FAILED: {run['html_url']}")
            return 1
        time.sleep(60)
    print("watcher 超时（CI 仍在跑），需重调")
    return 2


if __name__ == "__main__":
    sys.exit(main())
