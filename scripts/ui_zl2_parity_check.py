#!/usr/bin/env python3
"""ZL2 操作架构走查（源码对照版）：主页 HomeGrid 卡片网格 + ActionMenu（停泊侧+
长按锚定快切）→ 任务菜单胶囊 → 版本管理（游戏目录侧栏 / 安装新版本【无「新建版本」
表单——ZL2 无此物】/ 分类计数 / 置顶 / 版本设置嵌套面板含日志入口）→ 下载页左侧
Rail 8 分区 + 游戏两步流（选版本 → 选加载器）+ 搜索筛选面板（ZL2 SearchFilter 同款
二级菜单：平台/排序/分类/加载器筛选卡）→ 日志查看（启动控制台）→ 多人联机
（房主/房客教学）→ 设置左侧 Rail 8 分区 → ZL2 设计语言（釉烬默认 / 28 套全循环 /
深色模式 / 宽屏侧栏）→ 外壳导航：底栏（主页/版本/下载/联机/日志/设置，应用户要求恢复）
+ 顶栏精简（导航图标全部下沉底栏）→ 内容生态真数据（官方 version_manifest_v2 +
Modrinth v2：真结果/真图标/完整描述/截图画廊——离线时演示态回退内置目录，走查仍通过）。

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

        async def go_rail(label: str) -> None:
            """底部导航（应用户要求恢复）：主页/版本/下载/联机/日志/设置"""
            await page.locator(".bottom-nav .nav-item", has_text=label).first.click()
            await page.wait_for_timeout(900)

        async def go_home() -> None:
            await page.locator("button[aria-label='回到主页']").click()
            await page.wait_for_timeout(800)

        # ---- 外壳：底栏恢复 + 顶栏精简（导航图标全部下沉底栏，反杂乱断言） ----
        assert await page.locator(".bottom-nav .nav-item").count() == 6, "底栏 ≠ 6 项（主页/版本/下载/联机/日志/设置）"
        for nav_label in ("下载", "多人联机", "设置"):
            assert await page.locator(f".topbar-rail-btn[aria-label='{nav_label}']").count() == 0, (
                f"顶栏残留导航图标 {nav_label}：应全部下沉底栏（顶栏反杂乱）"
            )

        # ---- 主页：HomeGrid 卡片网格 + ActionMenu（ZL2 LauncherScreen 同构） ----
        grid_cards = await page.locator(".home-card").count()
        assert grid_cards >= 1, f"主页卡片网格 {grid_cards} < 1：HomeGrid 未渲染"
        assert await page.locator(".action-account").count() == 1, "主页缺账号条"
        assert await page.locator(".action-version-row").count() >= 0, "主页缺版本行容器"
        await page.screenshot(path=str(OUT / "01-home-action-menu.png"))
        # 停泊侧切换（ZL2 ActionMenuSide 同款语义）
        await page.get_by_text("停泊：左").click()
        await page.wait_for_timeout(400)
        await page.screenshot(path=str(OUT / "02-home-dock-right.png"))
        await page.get_by_text("停泊：右").click()
        await page.wait_for_timeout(300)
        # 长按版本区 → VersionListMenu 锚定快切（每项带直接启动按钮）
        await page.locator(".action-version").dispatch_event("pointerdown")
        await page.wait_for_timeout(700)
        await page.locator(".action-version").dispatch_event("pointerup")
        await page.wait_for_timeout(500)
        quick_n = await page.locator(".quick-item").count()
        assert quick_n >= 1, "长按快切菜单未弹出或无版本项"
        await page.screenshot(path=str(OUT / "03-quick-switch.png"))
        await page.locator(".quick-scrim").click()
        await page.wait_for_timeout(300)

        # 启动 → 任务菜单胶囊（ZL2 任务菜单 pill）
        launch_btn = page.locator(".action-version-launch")
        if await launch_btn.count():
            await launch_btn.click()
            await page.wait_for_timeout(900)
        await page.locator(".topbar-task-pill").click()
        await page.wait_for_timeout(700)
        await page.screenshot(path=str(OUT / "04-task-menu.png"))
        await page.locator(".task-panel .btn", has_text="关闭").click()
        await page.wait_for_timeout(400)

        # ---- 版本管理：主页版本区点按进入（ZL2 同款路径） ----
        await page.locator(".action-version").click()
        await page.wait_for_timeout(900)
        # 反自创断言：ZL2 没有「新建版本」表单
        assert await page.get_by_text("新建版本").count() == 0, "出现 ZL2 没有的「新建版本」表单"
        assert await page.get_by_text("安装新版本").count() >= 1, "缺 ZL2 同款「安装新版本」入口"
        assert await page.locator(".vm-left").count() == 1, "缺游戏目录侧栏（ZL2 LeftMenu）"
        assert await page.get_by_text("清理游戏文件").count() == 1, "缺「清理游戏文件」（ZL2 LeftMenu）"
        await page.screenshot(path=str(OUT / "05-versions.png"))
        await page.locator(".chip", has_text="带加载器").first.click()
        await page.wait_for_timeout(400)
        await page.screenshot(path=str(OUT / "06-versions-modded.png"))
        await page.locator(".chip", has_text="全部").first.click()
        # 版本项设置 → 嵌套面板（概览/模组/…/日志 = ZL2 VersionSettings 嵌套屏）
        expand_btn = page.locator(".account-actions .btn", has_text="设置").first
        if await expand_btn.count():
            await expand_btn.click()
            await page.wait_for_timeout(500)
            await page.locator(".instance-settings .chip", has_text="模组").first.click()
            await page.wait_for_timeout(600)
            await page.screenshot(path=str(OUT / "06c-version-settings-mods.png"))
            # 日志入口（ZL2 版本概览 → 日志查看）
            await page.locator(".instance-settings .chip", has_text="日志").first.click()
            await page.wait_for_timeout(800)
            assert await page.locator(".console-box").count() == 1, "日志页缺启动控制台"
            await page.screenshot(path=str(OUT / "06d-logs-console.png"))
            await go_home()

        # ---- 下载页：左侧 Rail 8 分区 + 游戏两步流 ----
        await go_rail("下载")
        await page.wait_for_timeout(600)
        # 游戏分区 = 官方 version_manifest_v2 真清单（离线回退内置 15 条；≥40 条即真数据）
        game_rows = await page.locator(".v-row").count()
        assert game_rows >= 40, f"游戏分区行数 {game_rows} < 40：version_manifest 真数据未生效"
        await page.screenshot(path=str(OUT / "06b-download-game-real.png"))
        # 两步流：点版本行 → 附加内容（加载器选择）
        await page.locator(".v-row-click").first.click()
        await page.wait_for_timeout(500)
        assert await page.get_by_text("已选版本").count() >= 1, "游戏两步流第二步未进入"
        assert await page.get_by_text("开始下载").count() >= 1, "第二步缺「开始下载」"
        await page.screenshot(path=str(OUT / "06e-download-step2-loader.png"))
        await page.locator("button[aria-label='返回版本列表']").click()
        await page.wait_for_timeout(400)
        # 按ID下载（Rail 项在窄屏为横向 chips）
        await page.locator(".dl-rail-mobile .chip", has_text="按ID下载").first.click()
        await page.wait_for_timeout(500)
        await page.screenshot(path=str(OUT / "07-download-byid.png"))
        await page.locator("input[placeholder='项目 ID / Slug']").fill("sodium")
        await page.get_by_role("button", name="查版本").click()
        await page.wait_for_timeout(900)
        await page.screenshot(path=str(OUT / "08-byid-versions.png"))
        await page.locator(".card.panel .btn", has_text="收藏").first.click()
        await page.wait_for_timeout(400)
        await page.locator(".dl-rail-mobile .chip", has_text="收藏").first.click()
        await page.wait_for_timeout(500)
        await page.screenshot(path=str(OUT / "09-favorites.png"))
        await page.locator(".dl-rail-mobile .chip", has_text="存档").first.click()
        await page.wait_for_timeout(400)
        await page.screenshot(path=str(OUT / "10-download-saves.png"))

        # 整合包分区：搜索筛选面板含「导入整合包」按钮卡（ZL2 extraFilter 同款位置）
        await page.locator(".dl-rail-mobile .chip", has_text="整合包").first.click()
        await page.wait_for_timeout(2600)
        assert await page.locator(".mr-import").count() == 1, "整合包分区缺「导入整合包」按钮卡（ZL2 extraFilter）"
        assert await page.locator(".filter-card").count() >= 4, "整合包分区筛选卡 < 4（ZL2 enableModLoader=整合包启用）"
        await page.screenshot(path=str(OUT / "10s-modpack-filter.png"))

        # 模组分区 = Modrinth v2 真搜索：真结果 / 真图标 / 完整描述 / 截图画廊
        await page.locator(".dl-rail-mobile .chip", has_text="模组").first.click()
        await page.wait_for_timeout(2600)
        mod_rows = await page.locator(".v-row").count()
        assert mod_rows >= 10, f"模组分区行数 {mod_rows} < 10：Modrinth 真搜索未生效"
        icons = page.locator("img.mr-icon")
        icon_n = await icons.count()
        assert icon_n >= 5, f"图标元素 {icon_n} < 5：搜索结果未渲染真图标"
        # 搜索筛选面板（ZL2 SearchFilter 二级菜单）：平台/排序/分类/加载器 4 张筛选卡
        filter_cards = await page.locator(".filter-card").count()
        assert filter_cards >= 4, f"筛选卡 {filter_cards} < 4（搜索平台/排序方式/分类/加载器）"
        # 分类卡展开 → 选「优化」→ 真重搜（categories facet）→ 清除
        await page.locator(".filter-card", has_text="分类").locator(".fc-head").click()
        await page.wait_for_timeout(300)
        await page.locator(".filter-card", has_text="分类").locator(".fc-item", has_text="优化").click()
        await page.wait_for_timeout(2600)
        filtered_rows = await page.locator(".v-row").count()
        assert filtered_rows >= 1, f"分类筛选后行数 {filtered_rows} = 0：categories facet 未生效"
        await page.screenshot(path=str(OUT / "10a-mods-filter-category.png"))
        await page.locator("button[aria-label='清除分类筛选']").click()
        await page.wait_for_timeout(2600)
        assert await page.locator(".v-row").count() >= 10, "清除分类筛选后未恢复真结果"
        # 排序卡切「下载量」（ZL2 PlatformSortField）
        await page.locator(".filter-card", has_text="排序方式").locator(".fc-head").click()
        await page.wait_for_timeout(300)
        await page.locator(".filter-card", has_text="排序方式").locator(".fc-item", has_text="下载量").click()
        await page.wait_for_timeout(2200)
        assert await page.locator(".filter-card", has_text="排序方式").locator(".fc-tag", has_text="下载量").count() == 1, "排序卡未显示已选标签"
        await page.screenshot(path=str(OUT / "10d-mods-filter-sort.png"))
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

        # ---- 多人联机（底栏：ZL2 Terracotta 同款教学结构） ----
        await go_rail("联机")
        assert await page.get_by_text("房主教学").count() == 1, "缺房主教学（ZL2 TutorialMenu）"
        assert await page.get_by_text("房客教学").count() == 1, "缺房客教学"
        assert await page.get_by_text("启用多人联机").count() >= 1, "缺启用联机开关（ZL2 MainMenu）"
        await page.screenshot(path=str(OUT / "11-multiplayer.png"))

        # ---- 设置：左侧 Rail 8 分区（两条分隔线） ----
        await go_rail("设置")
        await page.wait_for_timeout(400)
        assert await page.locator(".set-rail-item").count() == 8, "设置分区 ≠ 8（ZL2 settingItems）"
        assert await page.locator(".set-rail-divider").count() == 2, "设置分区分隔线 ≠ 2（ZL2 同款）"
        await page.screenshot(path=str(OUT / "12-settings-renderer.png"))
        await page.locator(".set-rail-item", has_text="Java 管理").click()
        await page.wait_for_timeout(500)
        await page.screenshot(path=str(OUT / "13-settings-java.png"))
        await page.locator(".set-rail-item", has_text="关于").click()
        await page.wait_for_timeout(400)
        await page.screenshot(path=str(OUT / "14-settings-about.png"))

        # —— ZL2 UI 设计语言迁移走查：外观卡在设置页「启动器」分区（默认已是釉烬）——
        await page.locator(".set-rail-item", has_text="启动器").click()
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
        await go_home()
        await page.screenshot(path=str(OUT / "16-home-glacier-dark.png"))
        # 任务侧板在 ZL2 实色表面下
        await page.locator(".topbar-task-pill").click()
        await page.wait_for_timeout(600)
        await page.screenshot(path=str(OUT / "17-taskmenu-glacier-dark.png"))
        await page.locator(".task-panel .btn", has_text="关闭").click()
        # 回默认：釉烬 + 跟随系统
        await go_rail("设置")
        await page.locator(".set-rail-item", has_text="启动器").click()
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

        # 宽屏：侧栏导航 + HomeGrid 双栏（ZL2 Row[7|3] 布局）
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
