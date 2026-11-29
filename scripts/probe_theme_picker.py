#!/usr/bin/env python3
"""探针：设置页 → 启动器分区 → ThemePicker 渲染状态与错误捕获。"""
import asyncio
import functools
import http.server
import pathlib
import threading

from playwright.async_api import async_playwright

DIST = pathlib.Path("/home/z/my-project/apps/shell-tauri/ui/dist-demo").resolve()
PORT = 8935


def serve_dist() -> None:
    handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=str(DIST))
    server = http.server.ThreadingHTTPServer(("127.0.0.1", PORT), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()


async def main() -> None:
    serve_dist()
    async with async_playwright() as p:
        browser = await p.chromium.launch()
        page = await browser.new_page(viewport={"width": 393, "height": 851})
        page.on("pageerror", lambda e: print("PAGEERROR:", str(e)[:500]))
        page.on("console", lambda m: print("CONSOLE:", m.type, m.text[:300]) if m.type in ("error", "warning") else None)
        await page.goto(f"http://127.0.0.1:{PORT}/index.html")
        await page.wait_for_timeout(2000)
        await page.locator("#bottom-nav .nav-item", has_text="设置").first.click()
        await page.wait_for_timeout(600)
        chips = await page.locator(".chip").all_inner_texts()
        print("chips:", chips)
        await page.locator(".chip", has_text="启动器").first.click()
        await page.wait_for_timeout(800)
        cards = await page.locator(".tp-card").count()
        print("tp-card count:", cards)
        names = await page.locator(".tp-card .tp-name").all_inner_texts()
        print("names:", names[:10])
        await browser.close()


if __name__ == "__main__":
    asyncio.run(main())
