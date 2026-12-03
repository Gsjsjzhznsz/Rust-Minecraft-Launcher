#!/usr/bin/env python3
"""Recent runs + jobs snapshot for the Quartz repo (authenticated)."""
import sys
sys.path.insert(0, "/home/z/my-project/scripts")
import gh_auth as gh  # noqa: E402

sha = sys.argv[1] if len(sys.argv) > 1 else None
runs = gh.runs(30, head_sha=sha)
print(f"token: {bool(gh.TOKEN)}  runs fetched: {len(runs)}")
print(f"{'run_id':>12}  {'name':<16} {'event':<18} {'status':<11} {'concl':<10} {'sha':<8} started")
for r in runs:
    nm = r["name"].replace(" CI", "").replace(" APK", "-apk").replace(" IPA", "-ipa")
    print(f"{r['id']:>12}  {nm:<16} {r['event']:<18} {r['status']:<11} {str(r['conclusion']):<10} {r['head_sha'][:8]} {r['run_started_at']}")
