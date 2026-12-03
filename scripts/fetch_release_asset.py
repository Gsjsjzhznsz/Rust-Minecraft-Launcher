#!/usr/bin/env python3
"""下载指定 release 的 APK/ipa 资产到 download/pkg-inspect/（认证通道，重定向剥头）。"""
import sys
import urllib.request
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from gh_auth import OWNER, REPO, _token  # noqa: E402

OUT = Path("/home/z/my-project/download/pkg-inspect")


class _NoAuthRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        new = super().redirect_request(req, fp, code, msg, headers, newurl)
        if new is not None:
            new.headers.pop("Authorization", None)
        return new


def fetch(url: str, dst: Path) -> None:
    req = urllib.request.Request(url)
    tok = _token()
    if tok and urllib.parse.urlparse(url).hostname in ("api.github.com", "github.com"):
        req.add_header("Authorization", f"Bearer {tok}")
    # release 资产 API 默认回 JSON 元数据，必须显式要二进制流
    req.add_header("Accept", "application/octet-stream")
    req.add_header("User-Agent", "quartz-inspect")
    op = urllib.request.build_opener(_NoAuthRedirect)
    with op.open(req, timeout=600) as r, open(dst, "wb") as f:
        while True:
            chunk = r.read(1 << 20)
            if not chunk:
                break
            f.write(chunk)


def main() -> None:
    tag = sys.argv[1] if len(sys.argv) > 1 else "v0.2.48"
    import json
    import urllib.parse

    OUT.mkdir(parents=True, exist_ok=True)
    data = json.load(urllib.request.urlopen(
        urllib.request.Request(
            f"https://api.github.com/repos/{OWNER}/{REPO}/releases/tags/{tag}",
            headers={"Authorization": f"Bearer {_token()}", "User-Agent": "quartz-inspect"},
        ), timeout=60))
    print(f"release: {data['name']} assets={len(data['assets'])}")
    want = sys.argv[2:] or ["app-universal-release.apk"]
    for a in data["assets"]:
        if any(w in a["name"] for w in want):
            dst = OUT / a["name"]
            if dst.exists() and dst.stat().st_size == a["size"]:
                print(f"cached: {dst.name} ({a['size']} bytes)")
                continue
            print(f"downloading {a['name']} ({a['size']} bytes)...")
            fetch(a["url"], dst)
            print(f"saved -> {dst}")


if __name__ == "__main__":
    main()
