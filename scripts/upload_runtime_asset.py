#!/usr/bin/env python3
"""上传单个文件到本仓 runtime-assets 预发行版（clobber 覆盖同名资产）。

用法：python3 scripts/upload_runtime_asset.py <本地文件> [远程资产名]
同时重写 SHA256SUMS.txt（保留其它资产条目，仅更新/追加本资产）。
"""
import hashlib
import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).parent))
import gh_auth  # noqa: E402


def upload(local: pathlib.Path, name: str) -> None:
    rel = gh_auth.get("/releases/tags/runtime-assets")
    upload_url = rel["upload_url"].split("{")[0] + f"?name={name}"
    data = local.read_bytes()
    # clobber：先删旧资产
    for a in rel["assets"]:
        if a["name"] == name:
            gh_auth.raw_delete(f"/releases/assets/{a['id']}")
            print(f"[clobber] 旧资产已删：{name}")
    req = gh_auth.raw_request(
        upload_url, data=data,
        headers={**gh_auth._hdr({"Content-Type": "application/octet-stream"}),
                 "Content-Length": str(len(data))},
        method="POST",
    )
    print(f"[uploaded] {name} -> {req['browser_download_url']} ({len(data)} 字节)")

    # SHA256SUMS.txt 同步（仅本资产条目）
    sha = hashlib.sha256(data).hexdigest()
    sums_name = "SHA256SUMS.txt"
    old_sums = ""
    for a in rel["assets"]:
        if a["name"] == sums_name:
            import urllib.request
            req2 = urllib.request.Request(a["url"],
                                          headers=gh_auth._hdr({"Accept": "application/octet-stream"}))
            class NoRedirect(urllib.request.HTTPRedirectHandler):
                def redirect_request(self, *a, **k):
                    return None
            op = urllib.request.build_opener(NoRedirect)
            try:
                op.open(req2, timeout=60)
                return
            except urllib.error.HTTPError as e:
                req3 = urllib.request.Request(e.headers["Location"],
                                              headers={"User-Agent": "quartz-ci"})
                old_sums = urllib.request.urlopen(req3, timeout=60).read().decode()
            gh_auth.raw_delete(f"/releases/assets/{a['id']}")
            break
    lines = [l for l in old_sums.splitlines()
             if l.strip() and not l.endswith(name)]
    lines.append(f"{sha}  {name}")
    gh_auth.raw_request(
        rel["upload_url"].split("{")[0] + f"?name={sums_name}",
        data="\n".join(lines).encode() + b"\n",
        headers={**gh_auth._hdr({"Content-Type": "text/plain"}),
                 "Content-Length": str(len(lines) + 1)},
        method="POST",
    )
    print(f"[uploaded] {sums_name}（已同步 {name} 条目）")


if __name__ == "__main__":
    f = pathlib.Path(sys.argv[1])
    name = sys.argv[2] if len(sys.argv) > 2 else f.name
    upload(f, name)
