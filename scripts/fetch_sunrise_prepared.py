#!/usr/bin/env python3
"""下载最近一次 CI 的 sunrise-prepared-26.3 artifact 并解包到 /tmp/sunrise-prepared。

镜像运行测试（Sunrise 引擎桌面复现）需要真实修补产物（vanilla 资源）。
资源来源：ci.yml sunrise-prepared 腿（官方 sunrise-prepare，Mojang JDK 25 exporter）。
"""
import json
import subprocess
import re
import urllib.request
import urllib.parse
import sys
import os
import tarfile

REPO = "Gsjsjzhznsz/Rust-Minecraft-Launcher"
ART_NAME = "sunrise-prepared-26.3"
DEST = "/tmp/sunrise-prepared"


def get_token():
    url = subprocess.check_output(["git", "config", "--get", "remote.origin.url"],
                                  text=True, cwd="/home/z/my-project").strip()
    m = re.search(r"https://([^@]+)@github\.com/", url)
    return m.group(1) if m else ""


TOKEN = get_token()


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None  # 302 到 Azure 必须去掉 Authorization 头再流式下载


def api(path):
    req = urllib.request.Request("https://api.github.com" + path, headers={
        "Authorization": f"Bearer {TOKEN}",
        "Accept": "application/vnd.github+json",
        "User-Agent": "mirror-test",
    })
    with urllib.request.urlopen(req, timeout=60) as r:
        return json.loads(r.read().decode())


def download_artifact(art_id, dest_zip):
    """302 → Azure（无 Auth 头）→ 4MB 分块流式下载。"""
    opener = urllib.request.build_opener(NoRedirect)
    req = urllib.request.Request(
        f"https://api.github.com/repos/{REPO}/actions/artifacts/{art_id}/zip",
        headers={"Authorization": f"Bearer {TOKEN}", "User-Agent": "mirror-test"},
    )
    try:
        with opener.open(req, timeout=60) as r:
            loc = r.geturl()
    except urllib.error.HTTPError as e:
        if e.code != 302:
            raise
        loc = e.headers["Location"]
    assert loc and loc.startswith("http"), f"无 302 Location：{loc}"
    req2 = urllib.request.Request(loc, headers={"User-Agent": "mirror-test"})
    total = 0
    with opener.open(req2, timeout=300) as r, open(dest_zip, "wb") as f:
        while True:
            chunk = r.read(4 * 1024 * 1024)
            if not chunk:
                break
            f.write(chunk)
            total += len(chunk)
            if total % (64 * 1024 * 1024) < 4 * 1024 * 1024:
                print(f"  downloaded {total/1e6:.0f} MB", flush=True)
    return total


def main():
    # 找最新的未过期 artifact（按 created_at 降序，API 默认 newest first）
    data = api(f"/repos/{REPO}/actions/artifacts?name={ART_NAME}&per_page=20")
    arts = [a for a in data.get("artifacts", []) if not a["expired"]]
    if not arts:
        print("没有可用的 sunrise-prepared-26.3 artifact")
        sys.exit(1)
    art = arts[0]
    print(f"artifact: id={art['id']} "
          f"size={art.get('size_in_bytes', 0)/1e6:.0f}MB "
          f"created={art.get('created_at')} fields={sorted(art.keys())[:8]}", flush=True)
    os.makedirs(DEST, exist_ok=True)
    zip_path = os.path.join(DEST, "prepared.zip")
    if os.path.exists(zip_path) and abs(os.path.getsize(zip_path) - art["size_in_bytes"]) < 1024:
        print("zip 已存在且大小匹配，跳过下载")
    else:
        total = download_artifact(art["id"], zip_path)
        print(f"下载完成：{total/1e6:.0f} MB")
    # 解包（artifact zip 内是 tar.xz；tar 内根是 .local/sunrise-client/...）
    inner = os.path.join(DEST, "prepared.tar.xz")
    with open(zip_path, "rb") as f:  # artifact zip 通常 store 无压缩，直接找 tar.xz 头
        head = f.read(4)
    if head[:2] == b"PK":
        import zipfile
        with zipfile.ZipFile(zip_path) as zf:
            names = zf.namelist()
            print(f"artifact zip 内容：{names}")
            with zf.open(names[0]) as src, open(inner, "wb") as out:
                while True:
                    chunk = src.read(4 * 1024 * 1024)
                    if not chunk:
                        break
                    out.write(chunk)
    else:
        os.replace(zip_path, inner)
    # 解 tar.xz
    os.makedirs(os.path.join(DEST, "root"), exist_ok=True)
    with tarfile.open(inner) as tf:
        tf.extractall(os.path.join(DEST, "root"))
    manifest = None
    for base, _, files in os.walk(DEST):
        if "sunrise-resources.json" in files:
            manifest = os.path.join(base, "sunrise-resources.json")
            break
    assert manifest, "解包后找不到 sunrise-resources.json"
    print(f"RESOURCES_DIR={os.path.dirname(manifest)}")


if __name__ == "__main__":
    main()
