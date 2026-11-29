#!/usr/bin/env python3
"""探针：定位 .mr-detail-ov 的 containing block 来源（fixed 未贴满视口根因）。"""
import asyncio
import functools
import http.server
import pathlib
import threading

from playwright.async_api import async_playwright

DIST = pathlib.Path("/home/z/my-project/apps/shell-tauri/ui/dist-demo").resolve()
PORT = 8935


def serve() -> None:
    handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=str(DIST))
    server = http.server.ThreadingHTTPServer(("127.0.0.1", PORT), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()


JS = """
() => {
  const el = document.querySelector('.mr-detail-ov');
  if (!el) return 'NO ELEMENT';
  const cs = getComputedStyle(el);
  const out = { position: cs.position, inset: cs.top + '/' + cs.left, zIndex: cs.zIndex };
  // 沿祖先找会产生 containing block 的属性
  out.chain = [];
  let p = el.parentElement;
  while (p && p !== document.documentElement) {
    const s = getComputedStyle(p);
    const bad = {};
    if (s.transform !== 'none') bad.transform = s.transform;
    if (s.filter !== 'none') bad.filter = s.filter;
    if (s.backdropFilter && s.backdropFilter !== 'none') bad.backdropFilter = s.backdropFilter;
    if (s.willChange && s.willChange !== 'auto') bad.willChange = s.willChange;
    if (s.contain && s.contain !== 'none') bad.contain = s.contain;
    out.chain.push({ cls: p.className && String(p.className).slice(0, 60), bad });
    p = p.parentElement;
  }
  return JSON.stringify(out, null, 1);
}
"""


async def main() -> None:
    serve()
    async with async_playwright() as p:
        browser = await p.chromium.launch()
        page = await browser.new_page(viewport={"width": 703, "height": 309})
        await page.goto(f"http://127.0.0.1:{PORT}/index.html")
        await page.wait_for_timeout(2000)
        # 直接进下载页 → 模组 → 打开详情
        await page.locator(".bottom-nav .bn-item", has_text="下载").first.click()
        await page.wait_for_timeout(1200)
        await page.locator(".dl-rail-item", has_text="模组").first.click()
        await page.wait_for_timeout(2500)
        btn = page.locator(".mr-card .btn", has_text="版本列表")
        if await btn.count():
            await btn.first.click()
            await page.wait_for_timeout(2500)
        print(await page.evaluate(JS))
        await browser.close()


if __name__ == "__main__":
    asyncio.run(main())
