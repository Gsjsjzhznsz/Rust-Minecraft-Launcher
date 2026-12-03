#!/usr/bin/env python3
"""v0.2.49 双端发布 dispatch：android.yml / ios.yml workflow_dispatch。

release_notes 取 release_notes_v0.2.49.md 全文；token 经 gh_auth（remote url
内嵌凭据，不回显）。
"""
import json
import sys

sys.path.insert(0, "/home/z/my-project/scripts")
import gh_auth as gh  # noqa: E402

TAG = "v0.2.49"
NOTES = open("/home/z/my-project/release_notes_v0.2.49.md", encoding="utf-8").read()
print(f"[notes] {len(NOTES)} chars")

for wf in ("android.yml", "ios.yml"):
    status, body = gh.post(
        f"/actions/workflows/{wf}/dispatches",
        {"ref": "main", "inputs": {"release_tag": TAG, "release_notes": NOTES}},
    )
    print(f"[dispatch] {wf} -> HTTP {status}")
print("dispatched both; release runs use concurrency group rel-v0.2.49")
