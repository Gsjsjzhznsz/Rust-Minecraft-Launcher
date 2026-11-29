#!/usr/bin/env python3
"""联机开关链路探针：点击启用联机 → 逐步打印状态行/按钮态/状态对象。"""
import asyncio
import functools
import http.server
import pathlib
import threading

from playwright.async_api import async_playwright

DIST = pathlib.Path("/home/z/my-project/apps/shell-tauri/ui/dist-demo").resolve()
OUT = pathlib.Path("/tmp/probe-mp")
OUT.mkdir(exist_ok=True)
PORT = 8978


def serve_dist() -> None:
    handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=str(DIST))
    server = http.server.ThreadingHTTPServer(("127.0.0.1", PORT), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()


async def main() -> None:
    serve_dist()
    async with async_playwright() as p:
        browser = await p.chromium.launch()
        page = await browser.new_page(viewport={"width": 703, "height": 309})
        errors: list[str] = []
        page.on("pageerror", lambda e: errors.append(str(e)))
        page.on("console", lambda m: m.type == "error" and errors.append("console:" + m.text))
        await page.goto(f"http://127.0.0.1:{PORT}/index.html")
        await page.wait_for_timeout(2200)
        await page.locator(".bottom-nav .bn-item", has_text="联机").first.click()
        await page.wait_for_timeout(1200)

        print("switch enabled:", await page.locator(".mp-main .mp-switch").first.is_enabled())
        print("status text:", await page.locator(".mp-status-text").first.text_content())
        print("inputs:", await page.locator(".mp-form input").count())

        await page.locator(".mp-form input").nth(0).fill("quartz-walkthrough")
        await page.locator(".mp-form input").nth(1).fill("pw-walkthrough")
        await page.locator(".mp-main .mp-switch").first.click()
        for t in (300, 700, 1200, 2000, 3200, 4500):
            await page.wait_for_timeout(t if t == 300 else t - (0 if t == 300 else 0))
            txt = await page.locator(".mp-status-text").first.text_content()
            on_n = await page.locator(".mp-switch.on").count()
            print(f"t={t}ms status={txt!r} on_switches={on_n}")
        await page.screenshot(path=str(OUT / "mp-after-toggle.png"))
        # 保存的配置（localStorage）
        cfg = await page.evaluate("localStorage.getItem('quartz.mp.v1')")
        print("cfg:", cfg)
        print("pageerrors:", errors[:6])
        await browser.close()


if __name__ == "__main__":
    asyncio.run(main())
