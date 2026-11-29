import asyncio, functools, http.server, pathlib, threading
from playwright.async_api import async_playwright

DIST = pathlib.Path("/home/z/my-project/apps/shell-tauri/ui/dist-demo").resolve()
PORT = 8977

def serve():
    h = functools.partial(http.server.SimpleHTTPRequestHandler, directory=str(DIST))
    s = http.server.ThreadingHTTPServer(("127.0.0.1", PORT), h)
    threading.Thread(target=s.serve_forever, daemon=True).start()

async def main():
    serve()
    async with async_playwright() as p:
        b = await p.chromium.launch()
        page = await b.new_page(viewport={"width": 393, "height": 851})
        await page.goto(f"http://127.0.0.1:{PORT}/index.html")
        await page.wait_for_timeout(2000)
        # 去日志页：主页版本区点按 → 版本管理 → 设置展开 → 日志 chip
        await page.locator(".action-version").click()
        await page.wait_for_timeout(800)
        btn = page.locator(".account-actions .btn", has_text="设置").first
        if await btn.count():
            await btn.click()
            await page.wait_for_timeout(400)
            await page.locator(".instance-settings .chip", has_text="日志").first.click()
            await page.wait_for_timeout(700)
        info = await page.evaluate("""() => {
          const el = document.querySelector("button[aria-label='回到主页']");
          if (!el) return {found:false};
          const r = el.getBoundingClientRect();
          const cx = r.left + r.width/2, cy = r.top + r.height/2;
          const stack = document.elementsFromPoint(cx, cy).slice(0,5).map(e =>
            e.tagName + "." + (e.className?.toString?.().slice(0,60) ?? ""));
          const right = document.querySelector(".topbar-right");
          const rr = right.getBoundingClientRect();
          const left = document.querySelector(".topbar-left");
          const lr = left.getBoundingClientRect();
          return {found:true, homeRect:{x:r.x,y:r.y,w:r.width,h:r.height}, stack,
                  rightRect:{x:rr.x,w:rr.width}, leftRect:{x:lr.x,w:lr.width},
                  bodyW: document.body.clientWidth};
        }""")
        print(info)
        await b.close()

asyncio.run(main())
