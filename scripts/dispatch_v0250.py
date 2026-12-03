#!/usr/bin/env python3
"""v0.2.50 双端发布 dispatch：android.yml / ios.yml workflow_dispatch。"""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import gh_auth as gh  # noqa: E402

TAG = "v0.2.50"
notes_path = Path("/home/z/my-project/release_notes_v0.2.50.md")
NOTES = notes_path.read_text(encoding="utf-8")
print(f"[notes] {len(NOTES)} chars from {notes_path.name}")

for wf in ("android.yml", "ios.yml"):
    status, body = gh.post(
        f"/actions/workflows/{wf}/dispatches",
        {"ref": "main", "inputs": {"release_tag": TAG, "release_notes": NOTES}},
    )
    print(f"[dispatch] {wf} -> HTTP {status}")
