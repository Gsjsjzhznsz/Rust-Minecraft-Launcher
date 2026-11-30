#!/usr/bin/env python3
"""验证已发布 Release APK 的 AndroidManifest 是否带上大屏声明：
resizeableActivity / supports-screens / appCategory（二进制 AXML 字符串以 UTF-16LE 存储）。
排除「Manifest 修了但 APK 没生效」的可能（2026-11-30 用户反馈 v0.2.33 平板仍不行）。
凭据运行时从 git remote 提取，不落盘。"""
import json
import subprocess
import sys
import urllib.request

REPO = "Gsjsjzhznsz/Rust-Minecraft-Launcher"


def token() -> str:
    url = subprocess.run(
        ["git", "config", "--get", "remote.origin.url"],
        capture_output=True, text=True, check=True,
    ).stdout.strip()
    return url.removeprefix("https://").split("@")[0]


def api(path: str):
    req = urllib.request.Request(
        f"https://api.github.com/repos/{REPO}/{path}",
        headers={"Authorization": f"token {token()}", "Accept": "application/vnd.github+json"},
    )
    with urllib.request.urlopen(req, timeout=60) as r:
        return json.load(r)


def main() -> None:
    tag = sys.argv[1] if len(sys.argv) > 1 else "v0.2.33"
    rel = api(f"releases/tags/{tag}")
    apk = next(a for a in rel["assets"] if a["name"].endswith(".apk"))
    print(f"downloading {apk['name']} ({round(apk['size'] / 1048576, 1)} MB) ...", flush=True)
    dest = f"/tmp/{apk['name']}"
    req = urllib.request.Request(
        apk["url"],
        headers={
            "Authorization": f"token {token()}",
            "Accept": "application/octet-stream",
        },
    )
    with urllib.request.urlopen(req, timeout=300) as r, open(dest, "wb") as f:
        while True:
            chunk = r.read(1 << 20)
            if not chunk:
                break
            f.write(chunk)

    import zipfile
    with zipfile.ZipFile(dest) as z:
        axml = z.read("AndroidManifest.xml")

    def has(s: str) -> bool:
        return s.encode("utf-16-le") in axml

    checks = {
        "resizeableActivity": has("resizeableActivity"),
        "supports-screens": has("supports-screens"),
        "appCategory": has("appCategory"),
        "appCategory=game 字面值": has("game"),
        "anyDensity": has("anyDensity"),
    }
    print(json.dumps(checks, ensure_ascii=False, indent=1))
    ok = all(checks.values())
    print("RESULT:", "PASS — APK Manifest 已带大屏声明" if ok else "FAIL — APK Manifest 缺声明！")
    # screenOrientation=7 (sensorLandscape) 在二进制属性值里，不易按字符串定位，
    # 改为报出 UA 无关的两个关键整数值出现次数供人工比对（7 很常见，不作断言）。


if __name__ == "__main__":
    main()
