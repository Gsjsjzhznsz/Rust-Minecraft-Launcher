#!/usr/bin/env python3
"""用户设备真实视口走查：703x309 横屏（2460x1080 / 3.5 density，ZL2 同款 sensorLandscape）。
导航 = ZL2 顶栏 Rail（多人联机/下载/设置）+ 主页链接（版本/账号）。
"""
import asyncio, functools, http.server, pathlib, sys, threading
from playwright.async_api import async_playwright

DIST = pathlib.Path("/home/z/my-project/apps/shell-tauri/ui/dist-demo").resolve()
OUT = pathlib.Path("/tmp/uv")
OUT.mkdir(parents=True, exist_ok=True)
PORT = 8939


def serve_dist() -> None:
    handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=str(DIST))
    server = http.server.ThreadingHTTPServer(("127.0.0.1", PORT), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()


async def run(browser, w: int, h: int, tag: str) -> None:
    page = await browser.new_page(viewport={"width": w, "height": h}, device_scale_factor=2)
    errors: list[str] = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    await page.goto(f"http://127.0.0.1:{PORT}/index.html")
    await page.wait_for_timeout(2000)
    await page.screenshot(path=str(OUT / f"{tag}-login.png"))
    # 演示登录屏：填用户名进入
    try:
        await page.locator("#username").fill("yiqiu4178")
        await page.locator("#login-btn").click(timeout=3000)
        await page.wait_for_timeout(1500)
    except Exception:
        pass
    await page.screenshot(path=str(OUT / f"{tag}-home.png"))

    # 顶栏 Rail（ZL2：多人联机/下载/设置）
    for aria, name in [("多人联机", "mp"), ("下载", "dl"), ("设置", "set")]:
        try:
            await page.locator(f".topbar-rail[aria-label='{aria}']").first.click(timeout=2500)
            await page.wait_for_timeout(800)
            await page.screenshot(path=str(OUT / f"{tag}-{name}.png"))
        except Exception as e:
            print(f"[{tag}] rail {aria} failed: {e}")

    # 主页 → 版本管理（版本行点击）/ 账号（账号条点击）
    try:
        await page.locator(".topbar-rail-btn[aria-label='回到主页']").first.click(timeout=2500)
        await page.wait_for_timeout(700)
        await page.screenshot(path=str(OUT / f"{tag}-home2.png"))
        await page.locator(".action-version").first.click(timeout=2500)
        await page.wait_for_timeout(800)
        await page.screenshot(path=str(OUT / f"{tag}-ver.png"))
        await page.locator(".topbar-rail-btn[aria-label='回到主页']").first.click(timeout=2500)
        await page.wait_for_timeout(600)
        await page.locator(".action-account").first.click(timeout=2500)
        await page.wait_for_timeout(800)
        await page.screenshot(path=str(OUT / f"{tag}-acc.png"))
    except Exception as e:
        print(f"[{tag}] home nav failed: {e}")

    # 横向溢出检测（ZL2 外壳：任何页面都不应有横向滚动）
    for f in sorted(OUT.glob(f"{tag}-*.png")):
        pass
    overflow = await page.evaluate("() => document.documentElement.scrollWidth - document.documentElement.clientWidth")
    print(f"[{tag}] final overflow px: {overflow}; pageerrors: {len(errors)}")
    for e in errors[:3]:
        print("  pageerror:", e[:200])
    await page.close()


async def main() -> None:
    serve_dist()
    async with async_playwright() as p:
        browser = await p.chromium.launch()
        await run(browser, 703, 309, "L")   # 用户设备横屏（ZL2 同视口）
        await run(browser, 309, 703, "P")    # 极窄兜底（网页演示缩窗一类）
        await browser.close()
    print("done:", OUT)


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
