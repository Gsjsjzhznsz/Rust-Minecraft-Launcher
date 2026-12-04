#!/usr/bin/env python3
"""runtime-assets 预发行版单资产替换上传（clobber，轻量通道）。

背景（v0.2.54）：r1 LWJGL pack 漏带 `natives/libjnidispatch.so`（构建脚本
漏写，设备端提取全量报「包内缺少条目」），r2 重打后需替换线上同名资产。
assets_release.py 是全量维护脚本（重拉全部上游），单文件替换用它太重 ——
本脚本只做：定位 release → 比对 sha256 → 删旧资产 → 上传新资产 → 复核。

token 从 git remote origin URL 运行时解析（与 assets_release.py / gh_auth.py
同通道），绝不写入任何文件。

用法：python3 scripts/upload_lwjgl_pack.py <本地文件> <资产名> [--tag runtime-assets]
"""
import argparse
import hashlib
import json
import subprocess
import sys
import urllib.request
from pathlib import Path

REPO = "Gsjsjzhznsz/Rust-Minecraft-Launcher"
DEFAULT_TAG = "runtime-assets"


def token_from_git() -> str:
    url = subprocess.run(
        ["git", "config", "--get", "remote.origin.url"],
        capture_output=True, text=True,
        cwd=str(Path(__file__).resolve().parent.parent),
    ).stdout.strip()
    # 形如 https://<token>@github.com/owner/repo.git
    tok = url.removeprefix("https://").split("@")[0]
    if not tok or "@" in tok or "/" in tok:
        sys.exit("拿不到 git token（remote.origin.url 格式异常）")
    return tok


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("file", help="本地文件路径")
    ap.add_argument("asset", help="release 资产名（线上同名替换）")
    ap.add_argument("--tag", default=DEFAULT_TAG)
    args = ap.parse_args()

    local = Path(args.file)
    if not local.exists() or local.stat().st_size == 0:
        sys.exit(f"本地文件不存在或为空：{local}")
    data = local.read_bytes()
    sha = hashlib.sha256(data).hexdigest()

    token = token_from_git()
    api = f"https://api.github.com/repos/{REPO}"
    hdr = {"Authorization": f"token {token}", "Accept": "application/vnd.github+json"}

    rel = json.load(urllib.request.urlopen(urllib.request.Request(
        f"{api}/releases/tags/{args.tag}", headers=hdr), timeout=60))
    print(f"[release] {args.tag} id={rel['id']}")
    assets = {a["name"]: a for a in rel.get("assets", [])}
    remote = assets.get(args.asset)
    if remote and remote.get("digest") == f"sha256:{sha}":
        print(f"[skip] {args.asset}（远端一致 sha256:{sha[:16]}…）")
        return
    if remote:
        urllib.request.urlopen(urllib.request.Request(
            f"{api}/releases/assets/{remote['id']}", headers=hdr, method="DELETE"),
            timeout=60)
        print(f"[re-upload] 旧资产已删（旧 digest={remote.get('digest', '?')}）")

    upload_url = rel["upload_url"].split("{")[0] + f"?name={args.asset}"
    resp = urllib.request.urlopen(urllib.request.Request(
        upload_url, data=data,
        headers={"Authorization": f"token {token}",
                 "Content-Type": "application/octet-stream"},
        method="POST"), timeout=600)
    up = json.load(resp)
    print(f"[upload] {args.asset} {len(data)//1024} KB（digest={up.get('digest')}）")

    # 复核：公开直链回读（不等 CDN 全网生效，源站即刻可见）
    dl = urllib.request.urlopen(urllib.request.Request(
        f"https://github.com/{REPO}/releases/download/{args.tag}/{args.asset}",
        headers={"User-Agent": "quartz-upload-verify"}), timeout=120)
    got = dl.read()
    ok = hashlib.sha256(got).hexdigest() == sha and len(got) == len(data)
    print(f"[verify] 直链回读 {len(got)//1024} KB sha256 一致={ok}")
    if not ok:
        sys.exit("直链回读与本地不一致（CDN 污染？稍后重查）")
    print(f"[done] {args.asset} 已替换（sha256:{sha[:16]}…，直链已生效）")


if __name__ == "__main__":
    main()
