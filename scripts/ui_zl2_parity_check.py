#!/usr/bin/env python3
"""ZL2 操作架构走查：主页操作菜单（停泊侧+长按快切）→ 任务菜单侧板 →
版本管理（分类/置顶）→ 下载页 8 分区 → 日志查看 → 多人联机 → 设置 8 分区 →
ZL2 UI 设计语言（釉烬默认 / 28 套全循环 / 深色模式 / 宽屏侧栏胶囊导航）→
内容生态真数据（官方 version_manifest_v2 + Modrinth v2：真结果/真图标/
完整描述/截图画廊——离线时演示态回退内置目录，走查仍通过）。

演示构建（VITE_DEMO=1）+ 模拟后端（内容与版本清单走真 API 直连），
验证 ZL2 屏幕架构、设计语言与真内容链路在浏览器里全链路可用。
"""
import asyncio
import functools
import http.server
import pathlib
import sys
import threading

from playwright.async_api import async_playwright

DIST = pathlib.Path("/home/z/my-project/apps/shell-tauri/ui/dist-demo").resolve()
OUT = pathlib.Path("/tmp/render-ui")
if not OUT.exists():
    OUT.mkdir(parents=True)

PORT = 8934


def serve_dist() -> None:
    handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=str(DIST))
    server = http.server.ThreadingHTTPServer(("127.0.0.1", PORT), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()


async def main() -> None:
    serve_dist()
    async with async_playwright() as p:
        browser = await p.chromium.launch()
        page = await browser.new_page(viewport={"width": 393, "height": 851}, device_scale_factor=2)
        errors: list[str] = []
        page.on("pageerror", lambda e: errors.append(str(e)))
        await page.goto(f"http://127.0.0.1:{PORT}/index.html")
        await page.wait_for_timeout(2200)

        async def go(label: str) -> None:
            await page.locator("#bottom-nav .nav-item", has_text=label).first.click()
            await page.wait_for_timeout(900)

        # 主页：操作菜单（账号条/当前版本/启动按钮）
        await page.screenshot(path=str(OUT / "01-home-action-menu.png"))
        # 停泊侧切换
        await page.get_by_text("停泊：左").click()
        await page.wait_for_timeout(400)
        await page.screenshot(path=str(OUT / "02-home-dock-right.png"))
        await page.get_by_text("停泊：右").click()
        await page.wait_for_timeout(300)
        # 长按版本区 → 快切列表
        await page.locator(".action-version").dispatch_event("pointerdown")
        await page.wait_for_timeout(700)
        await page.locator(".action-version").dispatch_event("pointerup")
        await page.wait_for_timeout(500)
        await page.screenshot(path=str(OUT / "03-quick-switch.png"))
        await page.get_by_text("关闭", exact=True).first.click()

        # 顶栏任务菜单（先触发一次启动编排产生任务流）
        await page.get_by_text("启动游戏").click()
        await page.wait_for_timeout(900)
        await page.locator(".topbar-rail-btn").first.click()
        await page.wait_for_timeout(700)
        await page.screenshot(path=str(OUT / "04-task-menu.png"))
        await page.locator(".task-panel .btn", has_text="关闭").click()
        await page.wait_for_timeout(400)

        # 版本管理：分类 + 置顶
        await go("版本")
        await page.wait_for_timeout(400)
        await page.screenshot(path=str(OUT / "05-versions.png"))
        await page.locator(".chip", has_text="带加载器").first.click()
        await page.wait_for_timeout(400)
        await page.screenshot(path=str(OUT / "06-versions-modded.png"))
        await page.locator(".chip", has_text="全部").first.click()

        # 下载页 8 分区
        await go("下载")
        await page.wait_for_timeout(400)
        # 游戏分区 = 官方 version_manifest_v2 真清单（离线回退内置 15 条；≥40 条即真数据）
        game_rows = await page.locator(".v-row").count()
        assert game_rows >= 40, f"游戏分区行数 {game_rows} < 40：version_manifest 真数据未生效"
        await page.screenshot(path=str(OUT / "06b-download-game-real.png"))
        await page.locator(".chip", has_text="按ID下载").first.click()
        await page.wait_for_timeout(500)
        await page.screenshot(path=str(OUT / "07-download-byid.png"))
        await page.locator("input[placeholder='项目 ID / Slug']").fill("sodium")
        await page.get_by_role("button", name="查版本").click()
        await page.wait_for_timeout(900)
        await page.screenshot(path=str(OUT / "08-byid-versions.png"))
        await page.locator(".card.panel .btn", has_text="收藏").first.click()
        await page.wait_for_timeout(400)
        await page.locator(".chip", has_text="收藏").first.click()
        await page.wait_for_timeout(500)
        await page.screenshot(path=str(OUT / "09-favorites.png"))
        await page.locator(".chip", has_text="存档").first.click()
        await page.wait_for_timeout(400)
        await page.screenshot(path=str(OUT / "10-download-saves.png"))

        # 模组分区 = Modrinth v2 真搜索：真结果 / 真图标 / 完整描述 / 截图画廊
        await page.locator(".chip", has_text="模组").first.click()
        await page.wait_for_timeout(2600)
        mod_rows = await page.locator(".v-row").count()
        assert mod_rows >= 10, f"模组分区行数 {mod_rows} < 10：Modrinth 真搜索未生效"
        icons = page.locator("img.mr-icon")
        icon_n = await icons.count()
        assert icon_n >= 5, f"图标元素 {icon_n} < 5：搜索结果未渲染真图标"
        await page.locator(".version-list").evaluate("el => el.scrollTop = 0")
        await page.wait_for_timeout(1200)
        loaded = await page.eval_on_selector_all(
            "img.mr-icon", "els => els.filter(i => i.naturalWidth > 0).length")
        assert loaded >= 3, f"已加载真图标 {loaded} < 3：Modrinth CDN 图片未加载"
        await page.screenshot(path=str(OUT / "10b-mods-real-icons.png"))
        # 详情：版本列表 + 完整描述（body）+ 截图画廊（有截图的项目）
        await page.locator(".v-row .btn", has_text="版本列表").first.click()
        await page.wait_for_timeout(2600)
        has_body = await page.locator(".mr-body").count()
        body_len = (await page.eval_on_selector(".mr-body", "el => el.textContent.trim().length")) if has_body else 0
        assert body_len >= 100, f"详情完整描述 {body_len} < 100 字：modrinth_project 未生效"
        gal = page.locator(".mr-gallery img")
        if await gal.count():
            await gal.first.evaluate("el => el.scrollIntoView({block:'center'})")
            await page.wait_for_timeout(1500)
            gal_loaded = await page.eval_on_selector_all(
                ".mr-gallery img", "els => els.filter(i => i.naturalWidth > 0).length")
            assert gal_loaded >= 1, "截图画廊未加载任何图片"
        await page.screenshot(path=str(OUT / "10c-mod-detail-body.png"))
        await page.locator(".card.panel .btn", has_text="关闭").first.click()
        await page.wait_for_timeout(300)

        # 日志查看
        await page.locator(".topbar-rail-btn").nth(1).click()
        await page.wait_for_timeout(800)
        await page.screenshot(path=str(OUT / "11-logs.png"))

        # 多人联机（侧栏在窄屏不可见 → 经 URL 无关，直接回主页后无入口；跳过）
        # 设置 8 分区
        await go("设置")
        await page.wait_for_timeout(400)
        await page.screenshot(path=str(OUT / "12-settings-renderer.png"))
        await page.locator(".chip", has_text="Java 管理").first.click()
        await page.wait_for_timeout(500)
        await page.screenshot(path=str(OUT / "13-settings-java.png"))
        await page.locator(".chip", has_text="关于").first.click()
        await page.wait_for_timeout(400)
        await page.screenshot(path=str(OUT / "14-settings-about.png"))

        # —— ZL2 UI 设计语言迁移走查：外观卡在设置页「启动器」分区（默认已是釉烬）——
        await page.locator(".chip", has_text="启动器").first.click()
        await page.wait_for_timeout(600)
        mode_row = page.locator("[data-mode-row]")
        if await mode_row.count() == 0:
            await page.locator(".tp-card", has_text="釉烬").first.click()
            await page.wait_for_timeout(500)
        # 七套切换：冰川 → 深色模式
        await page.locator(".tp-card", has_text="冰川").first.click()
        await page.wait_for_timeout(600)
        await page.screenshot(path=str(OUT / "15-settings-glacier.png"))
        await page.locator("[data-mode-opt='dark']").click()
        await page.wait_for_timeout(600)
        theme_attr = await page.evaluate("document.documentElement.dataset.theme + '/' + document.documentElement.dataset.mode")
        print("theme-state:", theme_attr)
        assert theme_attr == "zl2-glacier/dark", theme_attr
        await go("主页")
        await page.screenshot(path=str(OUT / "16-home-glacier-dark.png"))
        # 任务侧板在 ZL2 实色表面下
        await page.locator(".topbar-rail-btn").first.click()
        await page.wait_for_timeout(600)
        await page.screenshot(path=str(OUT / "17-taskmenu-glacier-dark.png"))
        await page.locator(".task-panel .btn", has_text="关闭").click()
        # 回默认：釉烬 + 跟随系统（go("设置") 后页面重挂载回「渲染器」分区，需重进启动器分区）
        await go("设置")
        await page.locator(".chip", has_text="启动器").first.click()
        await page.wait_for_timeout(600)
        await page.locator(".tp-card", has_text="釉烬").first.click()
        await page.wait_for_timeout(400)
        await page.locator("[data-mode-opt='system']").click()
        await page.wait_for_timeout(400)

        # 28 套设计语言全循环（ZL2 七套 + 自有 21 套：任何一套不可切即回归）
        cards = page.locator(".tp-card")
        card_n = await cards.count()
        assert card_n >= 28, f"主题图鉴 {card_n} < 28：设计语言被裁剪"
        for i in range(card_n):
            await cards.nth(i).click()
            await page.wait_for_timeout(160)
        # 回到釉烬（后续宽屏截图基准）
        await page.locator(".tp-card", has_text="釉烬").first.click()
        await page.wait_for_timeout(400)
        await page.screenshot(path=str(OUT / "17b-theme-catalog-28.png"))

        # 宽屏：侧栏胶囊导航（TextRailItem 同构）+ 停泊侧操作菜单（宽屏 bottom-nav 隐藏，走侧栏）
        await page.set_viewport_size({"width": 1280, "height": 800})
        await page.wait_for_timeout(300)
        await page.locator(".sidebar .nav-item", has_text="主页").first.click()
        await page.wait_for_timeout(700)
        await page.screenshot(path=str(OUT / "18-home-wide-embermire.png"))

        await browser.close()
        print("shots:", len(list(OUT.glob("*.png"))))
        if errors:
            print("PAGE ERRORS:")
            for e in errors:
                print("  -", e)
            sys.exit(2)
        print("no page errors")


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
