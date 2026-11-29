#!/usr/bin/env python3
"""平板视口探针：截图外壳（顶栏/底栏）在宽屏（平板）下的实际表现。
用法：python3 scripts/probe_tablet_shell.py [宽 高]（默认 1280x800 平板横屏）"""
import asyncio
import functools
import http.server
import pathlib
import sys
import threading

from playwright.async_api import async_playwright

DIST = pathlib.Path("/home/z/my-project/apps/shell-tauri/ui/dist-demo").resolve()
OUT = pathlib.Path("/tmp/probe-tablet")
if not OUT.exists():
    OUT.mkdir(parents=True)
PORT = 8977


def serve_dist() -> None:
    handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=str(DIST))
    server = http.server.ThreadingHTTPServer(("127.0.0.1", PORT), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()


async def main() -> None:
    w = int(sys.argv[1]) if len(sys.argv) > 1 else 1280
    h = int(sys.argv[2]) if len(sys.argv) > 2 else 800
    serve_dist()
    async with async_playwright() as p:
        browser = await p.chromium.launch()
        page = await browser.new_page(viewport={"width": w, "height": h}, device_scale_factor=1)
        errors: list[str] = []
        page.on("pageerror", lambda e: errors.append(str(e)))
        await page.goto(f"http://127.0.0.1:{PORT}/index.html")
        await page.wait_for_timeout(2200)

        bn = page.locator(".bottom-nav")
        box = await bn.bounding_box()
        print(f"viewport {w}x{h}")
        print(f"bottom-nav box = {box}")
        items = await page.locator(".bottom-nav .bn-item").all()
        print(f"bn-item count = {len(items)}")
        for it in items:
            print("  item box:", await it.bounding_box(), await it.inner_text())
        tb = await page.locator(".topbar").bounding_box()
        print(f"topbar box = {tb}")
        await page.screenshot(path=str(OUT / f"tablet-{w}x{h}-home.png"))
        # 竖屏
        if len(sys.argv) <= 1:
            await page.set_viewport_size({"width": 800, "height": 1280})
            await page.wait_for_timeout(600)
            box2 = await bn.bounding_box()
            print(f"portrait 800x1280 bottom-nav box = {box2}")
            await page.screenshot(path=str(OUT / f"tablet-800x1280-home.png"))
        print("pageerrors:", errors)
        await browser.close()


if __name__ == "__main__":
    asyncio.run(main())
