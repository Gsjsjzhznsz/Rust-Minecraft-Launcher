"""Recover an exact host build from this branch when Actions evicts its cache."""
import hashlib
import io
import json
import os
from pathlib import Path
import subprocess
import zipfile

LIB = Path("apps/shell-tauri/src-tauri/gen/apple/Externals/arm64/Release/libapp.a")


def api(path, binary=False):
    raw = subprocess.check_output(
        ["gh", "api", f"repos/{os.environ['GITHUB_REPOSITORY']}/actions/{path}"],
        timeout=40 if binary else 10)
    return raw if binary else json.loads(raw)


def recover(name, cached):
    repo = os.environ["GITHUB_REPOSITORY"]
    branch = os.environ["GITHUB_REF_NAME"]
    if branch != "新架构":
        return "cache" if cached else "build", False
    for item in api(f"artifacts?name={name}&per_page=10")["artifacts"]:
        if item["expired"] or item["name"] != name or not item.get("digest"):
            continue
        run = api("runs/" + str(item["workflow_run"]["id"]))
        if (run["head_branch"] != branch or run["head_repository"]["full_name"] != repo
                or run["path"] != ".github/workflows/new-architecture.yml"
                or run["event"] not in ("push", "workflow_dispatch")
                or run["conclusion"] != "success"):
            continue
        if cached:
            return "cache", False
        raw = api(f'artifacts/{item["id"]}/zip', binary=True)
        if "sha256:" + hashlib.sha256(raw).hexdigest() != item["digest"]:
            continue
        with zipfile.ZipFile(io.BytesIO(raw)) as archive:
            data = archive.read("libapp.a")
        if not data.startswith(b"!<arch>\n"):
            continue
        LIB.parent.mkdir(parents=True, exist_ok=True)
        tmp = LIB.with_suffix(".partial")
        tmp.write_bytes(data)
        subprocess.run(["xcrun", "lipo", str(tmp), "-verify_arch", "arm64"], check=True)
        tmp.replace(LIB)
        return "backup", False
    return "cache" if cached else "build", True


if __name__ == "__main__":
    cached = os.environ.get("HOST_HIT") == "true"
    try:
        source, save = recover(os.environ["BACKUP_NAME"], cached)
    except (OSError, ValueError, KeyError, TypeError, subprocess.SubprocessError, zipfile.BadZipFile) as exc:
        print(f"::warning::Host backup unavailable ({type(exc).__name__})")
        source, save = ("cache" if cached else "build"), False
    print("Host source:", source)
    with open(os.environ["GITHUB_OUTPUT"], "a") as out:
        print(f"source={source}", file=out)
        print(f"save={str(save).lower()}", file=out)
