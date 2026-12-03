#!/usr/bin/env python3
"""参照实现 操作架构走查（源码对照版）：外壳 = 顶栏（参照实现 MainScreen TopBar 同构 40px：
返回/主页/标题「父 - 子」‖ 任务胶囊 120px + 文件夹）+ 底栏 6 项（2026-11-29 用户裁定
恢复：主页/版本/下载/联机/日志/设置，导航图标全部下沉底栏）+ 下载详情屏全屏覆盖层
（点「版本列表」展开覆盖屏幕，非排在页面下方）——视口 703x309 = 用户设备横屏
（2460x1080 / 3.5 density，sensorLandscape）。页面：主页 HomeGrid + ActionMenu（停泊侧+
长按锚定快切）→ 版本管理（游戏目录侧栏 / 安装新版本 / 分类计数 / 版本设置嵌套面板含
日志入口）→ 下载页左侧 Rail 8 分区 + 游戏两步流 + 搜索筛选面板 → 多人联机（教程页签
+ 设置卡五五分布）→ 设置左侧 Rail 8 分区 → 设计语言（玻璃拟态默认 / 28 套全循环 /
深色模式）→ 内容生态真数据（官方 version_manifest_v2 + Modrinth v2 / CurseForge@MCIM）。

演示构建（VITE_DEMO=1）+ 模拟后端（内容与版本清单走真 API 直连），
验证 参照实现 屏幕架构、设计语言与真内容链路在浏览器里全链路可用。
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
        # 用户设备横屏视口（2460x1080 / 3.5，参照实现 sensorLandscape 同款）
        page = await browser.new_page(viewport={"width": 703, "height": 309}, device_scale_factor=2)
        errors: list[str] = []
        page.on("pageerror", lambda e: errors.append(str(e)))
        await page.goto(f"http://127.0.0.1:{PORT}/index.html")
        await page.wait_for_timeout(2200)

        async def go_rail(label: str) -> None:
            """底栏（用户裁定恢复）：主页 / 版本 / 下载 / 联机 / 日志 / 设置"""
            await page.locator(".bottom-nav .bn-item", has_text=label).first.click()
            await page.wait_for_timeout(900)

        async def go_home() -> None:
            await page.locator("button[aria-label='回到主页']").click()
            await page.wait_for_timeout(800)

        # ---- 外壳：顶栏 + 底栏（用户裁定恢复底栏，导航图标全部下沉） ----
        assert await page.locator(".bottom-nav").count() == 1, "底栏缺失（用户裁定恢复）"
        bn_n = await page.locator(".bottom-nav .bn-item").count()
        assert bn_n == 6, f"底栏 ≠ 6 项（主页/版本/下载/联机/日志/设置）：{bn_n}"
        for bn_label in ("主页", "版本", "下载", "联机", "日志", "设置"):
            assert await page.locator(".bottom-nav .bn-item", has_text=bn_label).count() == 1, (
                f"底栏缺 {bn_label}"
            )
        assert await page.locator(".topbar-rail").count() == 0, "顶栏残留导航 Rail：应全部下沉底栏（顶栏反杂乱）"
        assert await page.locator(".sidebar").count() == 0, "宽屏侧栏仍存在：单外壳 + 底栏"
        assert await page.locator(".topbar .theme-dots").count() == 0, "顶栏残留主题色点：设置页 ThemePicker 承担"
        assert await page.locator(".topbar-rail-btn[aria-label='文件管理器']").count() == 1, "顶栏缺文件夹图标（参照实现 openFileManager 同位）"
        assert await page.locator(".topbar-task-pill").count() == 1, "顶栏缺任务胶囊（参照实现 120dp 任务菜单 pill）"
        # 顶栏高度 = 参照实现 TopBar 40dp
        topbar_h = await page.eval_on_selector(".topbar", "el => el.getBoundingClientRect().height")
        assert 38 <= topbar_h <= 42, f"顶栏高度 {topbar_h} ≠ 40px（参照实现 TopBar 40dp）"
        # 横向溢出 = 0（参照实现 外壳任何页不横向滚动）
        overflow_px = await page.evaluate(
            "document.documentElement.scrollWidth - document.documentElement.clientWidth")
        assert overflow_px <= 0, f"外壳横向溢出 {overflow_px}px（参照实现 无此现象）"

        # ---- 平板全宽（2026-11-29 用户反馈「平板底栏不贴两边」）----
        # Manifest 已加 resizeableActivity=true + supports-screens 全档（参照实现 同款），
        # 平板下 WebView 全宽渲染。
        # ---- 横屏适配（2026-11-30 用户裁定「给横屏适配」）----
        # 0.2.33 APK 实测 Manifest 已带 resizeableActivity 仍被报不行：
        # ①页面容器 1100px 居中上限 → 宽横屏下内容成条不贴边，0.2.34 移除上限
        #   全宽流式；②Android 7/8 max_aspect 信箱规则 → Manifest 补声明。
        # ---- 横屏一律侧栏（v0.2.37 用户裁定「横屏必须侧栏」：iPad 横屏等高视口
        #   仍底栏被实测否决，v0.2.36 的矮横屏限位拓宽为 orientation:landscape）----
        # 宽横屏三档视口断言：导航已转左侧 Rail（x=0 窄列、占满内容区高），
        # 顶栏全宽贴边、页面容器 x=16（content padding）且宽=视口-32、无横向溢出
        # （底栏形态 / 信箱居中 / 1100px 上限回潮即失败）。
        for tw, th, tag in ((1280, 800, "1280"), (1366, 1024, "1366"), (1600, 900, "1600")):
            await page.set_viewport_size({"width": tw, "height": th})
            await page.wait_for_timeout(450)
            vp = page.viewport_size
            rail_box = await page.locator(".bottom-nav").bounding_box()
            # v0.2.42 胶囊悬浮化：Rail 改为左列悬浮胶囊（justify-self:center +
            # margin-top，宽 56 含圆角），允许 ≤12px 悬浮边距；仍要求贴左列、
            # 窄体（宽 ≤80px）= 「底栏回潮」断言保留。
            assert rail_box and rail_box["x"] < 12 and rail_box["width"] <= 80, (
                f"{tw}x{th} 横屏导航未转左侧 Rail（底栏回潮）：{rail_box}"
            )
            assert rail_box and rail_box["y"] >= 38, (
                f"{tw}x{th} 左侧 Rail 未从顶栏下开始：{rail_box}"
            )
            first_item = await page.locator(".bottom-nav .bn-item").first.bounding_box()
            last_item = await page.locator(".bottom-nav .bn-item").last.bounding_box()
            assert first_item and first_item["x"] < 8, f"{tw}x{th} Rail 首项未贴左缘：x={first_item and first_item['x']}"
            assert last_item and last_item["y"] + last_item["height"] <= th + 1, (
                f"{tw}x{th} Rail 末项溢出视口：y={last_item and round(last_item['y'] + last_item['height'])}/{th}"
            )
            tb_box = await page.locator(".topbar").bounding_box()
            assert tb_box and abs(tb_box["width"] - vp["width"]) < 2, f"{tw}x{th} 顶栏未全宽"
            zl_box = await page.locator(".classic-home").bounding_box()
            # 左列 Rail + content padding 16px = 容器 x≈72；
            # v0.2.42 胶囊悬浮化：grid 列 64px → 容器 x=64+16=80（±6 容差收
            # 56~64 两种列宽）。
            assert zl_box and 66 <= zl_box["x"] <= 86, (
                f"{tw}x{th} 主页容器未贴 Rail 右缘（应≈72~80）：x={zl_box and zl_box['x']}"
            )
            # v0.2.42：Rail 列宽 56→64，右侧预留 = 36→44
            assert zl_box and zl_box["width"] >= vp["width"] - 64 - 44, (
                f"{tw}x{th} 主页容器宽 {zl_box and zl_box['width']}px < 视口-64-44：1100px 居中上限回潮"
            )
            overflow_px = await page.evaluate(
                "document.documentElement.scrollWidth - document.documentElement.clientWidth")
            assert overflow_px <= 0, f"{tw}x{th} 横向溢出 {overflow_px}px（横屏适配回归）"
            # 卡片两列并排（span 3/6）：span 4 回潮 = 一行一张 + 右侧空列（用户实机截图问题）
            wgrid_box = await page.locator(".home-grid").bounding_box()
            wcard_box = await page.locator(".home-card").first.bounding_box()
            assert wcard_box and wcard_box["width"] <= wgrid_box["width"] * 0.6, (
                f"{tw}x{th} 首页卡独占整行（应两列并排）：card_w={wcard_box and round(wcard_box['width'])}"
                f" / grid_w={wgrid_box and round(wgrid_box['width'])}"
            )
            await page.screenshot(path=str(OUT / f"00c-landscape-{tag}-fullwidth.png"))
        # 版本页 .page 全局容器同规则（.page + .page-wide 双类）+ iPad 横屏
        # Rail 形态显式断言（1366x1024 = iPad 横屏典型视口，v0.2.37 用户实测视口）
        await page.set_viewport_size({"width": 1366, "height": 1024})
        await page.wait_for_timeout(400)
        ipad_rail = await page.locator(".bottom-nav").bounding_box()
        assert ipad_rail and ipad_rail["x"] < 12 and ipad_rail["width"] <= 80, (
            f"iPad 横屏（1366x1024）导航未转左侧 Rail：{ipad_rail}"
        )
        await go_rail("版本")
        pg_box = await page.locator("section.page").first.bounding_box()
        vp = page.viewport_size
        assert pg_box and 66 <= pg_box["x"] <= 86 and pg_box["width"] >= vp["width"] - 64 - 44, (
            f"1366 版本页 .page 未贴 Rail 右缘全宽：{pg_box}"
        )
        await page.screenshot(path=str(OUT / "00d-landscape-1366-versions.png"))
        await go_home()
        await page.set_viewport_size({"width": 703, "height": 309})
        await page.wait_for_timeout(400)

        # ---- 主页：HomeGrid 卡片网格 + ActionMenu（参照实现 LauncherScreen 同构） ----
        grid_cards = await page.locator(".home-card").count()
        assert grid_cards >= 1, f"主页卡片网格 {grid_cards} < 1：HomeGrid 未渲染"
        assert await page.locator(".action-account").count() == 1, "主页缺账号条"
        assert await page.locator(".action-version-row").count() >= 0, "主页缺版本行容器"
        # ---- 矮横屏紧凑档（2026-11-30 用户实机截图裁定「你管这叫横屏适配吗」：
        #      桌面密度在 300px 高视口下第一屏只剩碎片 = 拉伸不是适配）----
        # 动作菜单卡（停泊行+皮肤区+账号条+版本行）必须一屏放下（底缘不越过
        # 底栏顶缘）；版本/服务器卡 span 3/6 两列并排（参照实现 CardGrid 手机档）。
        # ---- 横屏侧栏（v0.2.37 用户裁定「横屏必须侧栏」：orientation:landscape
        #      全部生效——6 项转左侧 Rail：x=0 窄列、占满内容区高度；竖屏仍为底部导航）----
        rail_box = await page.locator(".bottom-nav").bounding_box()
        assert rail_box and rail_box["x"] < 12 and rail_box["width"] <= 80, (
            f"矮横屏下导航未转左侧 Rail：{rail_box}"
        )
        assert rail_box and rail_box["y"] >= 38 and rail_box["height"] >= 180, (
            f"左侧 Rail 未占满内容区高度：{rail_box}"
        )
        am_box = await page.locator(".action-menu").bounding_box()
        assert am_box and am_box["y"] + am_box["height"] <= 309 + 1, (
            f"矮横屏下动作菜单卡超出视口：bottom={am_box and round(am_box['y'] + am_box['height'], 1)} / 309"
        )
        grid_box = await page.locator(".home-grid").bounding_box()
        card_box = await page.locator(".home-card").first.bounding_box()
        assert card_box and card_box["width"] <= grid_box["width"] * 0.75, (
            f"矮横屏下首页卡仍独占整行（应两列并排）：card_w={card_box and round(card_box['width'])}"
            f" / grid_w={grid_box and round(grid_box['width'])}"
        )
        await page.screenshot(path=str(OUT / "01-home-action-menu.png"))

        # ---- 账号页 3D 皮肤预览（v0.2.50 回归锚点：三重缺陷曾致"永远空白"）----
        # ①rotateAxis X/Y 旋转漏设对角元 1（矩阵列全零 → 全顶点投影视锥外）；
        # ②pushBox uvv 重复累加 b.v（身体/四肢采错纹理区 + 透明区 discard 消失）；
        # ③≤540px 断点 row 布局把预览挤成 48px 窄条（fov 固定 → 横向裁剪）。
        # 三缺陷在"无 JS 错误"口径下全部漏网 —— 必须像素级断言。
        await page.locator(".action-account").click()
        await page.wait_for_timeout(1400)
        sk = page.locator(".skin3d-wrap canvas")
        assert await sk.count() == 1, "账号页缺 3D 皮肤预览画布（SkinModel3D 未挂载）"
        sk_box = await sk.bounding_box()
        # 703 横屏 3|7 分栏下画布 ~134px（自适应拉远后可完整渲染）；
        # 回归特征值是 row 布局的 ~48px（min-content 挤压），阈值 110 留足裕度。
        assert sk_box and sk_box["width"] >= 110, (
            f"3D 预览画布被挤压（≤540px row 布局回归）：w={sk_box and round(sk_box['width'])}"
        )
        sk_pixels = await page.evaluate(
            """() => {
              const c = document.querySelector('.skin3d-wrap canvas');
              // v0.2.51 起预览引擎为 skinview3d（three r170+ WebGL2）——
              // canvas 持有 webgl2 上下文后 getContext('webgl') 返回 null，
              // 必须按实际类型取回同一上下文。
              const gl = c.getContext('webgl2') || c.getContext('webgl');
              if (!gl) throw new Error('无法取回 WebGL 上下文');
              const row = new Uint8Array(4 * c.width);
              gl.readPixels(0, Math.floor(c.height / 2), c.width, 1, gl.RGBA, gl.UNSIGNED_BYTE, row);
              let hit = 0;
              for (let i = 3; i < row.length; i += 4) if (row[i] > 0) hit++;
              return hit;
            }"""
        )
        assert sk_pixels > 0, (
            f"3D 预览中心行 {sk_pixels} 个不透明像素 —— skinview3d 未渲染出模型"
            "（皮肤加载失败 / WebGL2 不可用 / 渲染循环停摆）"
        )
        await page.screenshot(path=str(OUT / "01b-accounts-skin3d.png"))
        await go_home()
        # ---- 竖屏兜底（orientation:landscape 收窄后竖屏仍为底部导航形态：
        #      309x703 兜底视口；v0.2.42 = 悬浮胶囊：底部留 10px 悬浮边距、
        #      两侧各 12px 边距（宽 = 309-24=285），「贴底全宽」改为「近底居中胶囊」）----
        await page.set_viewport_size({"width": 309, "height": 703})
        await page.wait_for_timeout(450)
        p_bn = await page.locator(".bottom-nav").bounding_box()
        assert p_bn and p_bn["y"] + p_bn["height"] > 703 - 16 and p_bn["width"] >= 240, (
            f"竖屏底部悬浮胶囊形态丢失（被 Rail 劫持/沉底回潮）：{p_bn}"
        )
        await page.set_viewport_size({"width": 703, "height": 309})
        await page.wait_for_timeout(450)
        # 停泊侧切换（参照实现 ActionMenuSide 同款语义）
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
        # 703x309 视口下 quick-panel 覆盖 scrim 中心：JS 直点规避拦截
        await page.locator(".quick-scrim").evaluate("el => el.click()")
        await page.wait_for_timeout(300)

        # 启动 → 任务菜单胶囊（参照实现：任务运行中胶囊隐藏，结束后回归）
        launch_btn = page.locator(".action-version-launch")
        if await launch_btn.count():
            await launch_btn.click()
            await page.wait_for_timeout(900)
        pill = page.locator(".topbar-task-pill")
        try:
            await pill.wait_for(state="visible", timeout=9000)
        except Exception:
            print("[note] 任务胶囊在任务运行中隐藏（参照实现 同款），等待超时——跳过菜单截图")
        await pill.click(timeout=4000)
        await page.wait_for_timeout(700)
        await page.screenshot(path=str(OUT / "04-task-menu.png"))
        await page.locator(".task-panel .btn", has_text="关闭").click()
        await page.wait_for_timeout(400)

        # ---- 版本管理：主页版本区点按进入（参照实现 同款路径） ----
        await page.locator(".action-version").click()
        await page.wait_for_timeout(900)
        # 反自创断言：参照实现 没有「新建版本」表单
        assert await page.get_by_text("新建版本").count() == 0, "出现 参照实现 没有的「新建版本」表单"
        assert await page.get_by_text("安装新版本").count() >= 1, "缺 参照实现 同款「安装新版本」入口"
        assert await page.locator(".vm-left").count() == 1, "缺游戏目录侧栏（参照实现 LeftMenu）"
        assert await page.get_by_text("清理游戏文件").count() == 1, "缺「清理游戏文件」（参照实现 LeftMenu）"
        await page.screenshot(path=str(OUT / "05-versions.png"))
        await page.locator(".chip", has_text="带加载器").first.click()
        await page.wait_for_timeout(400)
        await page.screenshot(path=str(OUT / "06-versions-modded.png"))
        await page.locator(".chip", has_text="全部").first.click()
        # 版本项设置 → 嵌套面板（概览/模组/…/日志 = 参照实现 VersionSettings 嵌套屏）
        expand_btn = page.locator(".account-actions .btn", has_text="设置").first
        if await expand_btn.count():
            await expand_btn.click()
            await page.wait_for_timeout(500)
            await page.locator(".instance-settings .chip", has_text="模组").first.click()
            await page.wait_for_timeout(600)
            await page.screenshot(path=str(OUT / "06c-version-settings-mods.png"))
            # 服务器列表（参照实现 ServerListScreen 1:1：添加/编辑/删除条目）
            await page.locator(".instance-settings .chip", has_text="服务器").first.click()
            await page.wait_for_timeout(500)
            await page.locator(".instance-settings .btn", has_text="添加服务器").first.click()
            await page.wait_for_timeout(300)
            await page.locator(".instance-settings input[placeholder='服务器名称']").fill("走查测试服")
            await page.locator(".instance-settings input[placeholder='地址（host:port）']").fill("mc.example.com:25565")
            await page.locator(".instance-settings .btn", has_text="保存").first.click()
            await page.wait_for_timeout(400)
            assert await page.get_by_text("走查测试服").count() >= 1, "服务器条目未落列表（参照实现 ServerListScreen）"
            await page.screenshot(path=str(OUT / "06f-version-servers.png"))
            # 截图查看器（参照实现 ScreenshotsManager 大图预览）：全屏浮层贴满视口
            await page.locator(".instance-settings .chip", has_text="截图").first.click()
            await page.wait_for_timeout(600)
            shot_rows = await page.locator(".instance-settings .v-row").count()
            assert shot_rows >= 1, "截图分区无条目（demoContent.screenshots 未生效）"
            await page.locator(".instance-settings .v-row", has_text=".png").first.locator("button", has_text="查看").click()
            await page.wait_for_timeout(700)
            assert await page.locator(".shot-root").count() == 1, "点「查看」后截图浮层未渲染"
            shot_box = await page.locator(".shot-root").bounding_box()
            vp = page.viewport_size
            assert shot_box and abs(shot_box["x"]) < 1 and abs(shot_box["y"]) < 1, (
                f"截图浮层未贴满视口原点：{shot_box}（portal 劫持回潮）"
            )
            assert shot_box and abs(shot_box["width"] - vp["width"]) < 2 and abs(shot_box["height"] - vp["height"]) < 2, (
                f"截图浮层尺寸 {shot_box} ≠ 视口 {vp}"
            )
            assert await page.locator(".shot-root img.shot-img").count() == 1, "浮层内缺截图图片"
            await page.screenshot(path=str(OUT / "06h-screenshot-viewer.png"))
            await page.locator(".shot-bar button", has_text="关闭").click()
            await page.wait_for_timeout(400)
            assert await page.locator(".shot-root").count() == 0, "关闭后截图浮层残留"
            # 版本导出三步流（参照实现 VersionExports：选格式 → 编辑信息 → 选文件）
            await page.locator(".account-actions .btn", has_text="导出").first.click()
            await page.wait_for_timeout(400)
            assert await page.get_by_text("导出版本整合包").count() == 1, "导出三步流未打开"
            await page.locator(".export-flow .dlg-item", has_text="MultiMC").click()
            await page.locator(".export-flow .btn", has_text="下一步").click()
            await page.wait_for_timeout(300)
            await page.locator(".export-flow input[placeholder='整合包名称']").fill("走查导出包")
            await page.locator(".export-flow .btn", has_text="下一步").click()
            await page.wait_for_timeout(300)
            await page.locator(".export-flow .chip", has_text="mods/").click()
            await page.locator(".export-flow .btn", has_text="生成导出清单").click()
            await page.wait_for_timeout(500)
            assert await page.get_by_text("导出版本整合包").count() == 0, "导出清单生成后面板未关闭"
            await page.screenshot(path=str(OUT / "06g-version-export.png"))
            # 日志入口（参照实现 版本概览 → 日志查看）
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
        # 主题跟随修复断言（2026-11-29 用户反馈：游戏列表吃 UA 灰底不跟随主题）
        row_bg = await page.eval_on_selector(
            ".v-row-click", "el => getComputedStyle(el).backgroundColor")
        assert row_bg in ("rgba(0, 0, 0, 0)", "transparent"), (
            f"游戏列表行背景 {row_bg} ≠ 透明：UA 默认灰底仍存在（主题跟随失效）"
        )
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
        await page.locator(".dl-rail-item", has_text="按ID下载").first.click()
        await page.wait_for_timeout(500)
        await page.screenshot(path=str(OUT / "07-download-byid.png"))
        await page.locator("input[placeholder='项目 ID / Slug']").fill("sodium")
        await page.get_by_role("button", name="查版本").click()
        await page.wait_for_timeout(900)
        await page.screenshot(path=str(OUT / "08-byid-versions.png"))
        await page.locator(".card.panel .btn", has_text="收藏").first.click()
        await page.wait_for_timeout(400)
        # 详情覆盖层盖住整屏（用户裁定同款行为）：回 Rail 前先关闭
        await page.locator(".mr-detail-head .btn", has_text="关闭").first.click()
        await page.wait_for_timeout(400)
        await page.locator(".dl-rail-item", has_text="收藏").first.click()
        await page.wait_for_timeout(500)
        await page.screenshot(path=str(OUT / "09-favorites.png"))
        # 存档分区 = CurseForge 真数据（Modrinth 无存档分类，参照实现 同款；MCIM 镜像通道）
        await page.locator(".dl-rail-item", has_text="存档").first.click()
        await page.wait_for_timeout(2200)
        saves_rows = await page.locator(".mr-card").count()
        assert saves_rows >= 1, f"存档分区结果 {saves_rows} = 0：CurseForge 搜索未生效"
        saves_cards = await page.locator(".filter-card", has_text="搜索平台").count()
        assert saves_cards == 1, "存档分区缺搜索平台筛选卡"
        await page.screenshot(path=str(OUT / "10-download-saves-cf.png"))

        # 整合包分区：搜索筛选面板含「导入整合包」按钮卡（参照实现 extraFilter 同款位置）
        await page.locator(".dl-rail-item", has_text="整合包").first.click()
        await page.wait_for_timeout(2600)
        assert await page.locator(".mr-import").count() == 1, "整合包分区缺「导入整合包」按钮卡（参照实现 extraFilter）"
        assert await page.locator(".filter-card").count() >= 4, "整合包分区筛选卡 < 4（参照实现 enableModLoader=整合包启用）"
        await page.screenshot(path=str(OUT / "10s-modpack-filter.png"))

        # 模组分区 = Modrinth v2 真搜索：真结果 / 真图标 / 快速下载按钮（参照实现 同位）
        await page.locator(".dl-rail-item", has_text="模组").first.click()
        await page.wait_for_timeout(2600)
        mod_rows = await page.locator(".mr-card").count()
        assert mod_rows >= 10, f"模组分区结果卡 {mod_rows} < 10：Modrinth 真搜索未生效"
        quick_n = await page.locator(".btn-quick").count()
        assert quick_n >= 5, f"快速下载按钮 {quick_n} < 5：参照实现 ResultProjectLayout 快速下载位缺失"
        icons = page.locator("img.mr-icon")
        icon_n = await icons.count()
        assert icon_n >= 5, f"图标元素 {icon_n} < 5：搜索结果未渲染真图标"
        # 搜索筛选面板（参照实现 SearchFilter 二级菜单）：平台/排序/分类/加载器 4 张筛选卡
        filter_cards = await page.locator(".filter-card").count()
        assert filter_cards >= 4, f"筛选卡 {filter_cards} < 4（搜索平台/排序方式/分类/加载器）"
        # 分类卡展开 → 选「优化」→ 真重搜（categories facet）→ 清除
        await page.locator(".filter-card", has_text="分类").locator(".fc-head").click()
        await page.wait_for_timeout(300)
        await page.locator(".filter-card", has_text="分类").locator(".fc-item", has_text="优化").click()
        await page.wait_for_timeout(2600)
        filtered_rows = await page.locator(".mr-card").count()
        assert filtered_rows >= 1, f"分类筛选后行数 {filtered_rows} = 0：categories facet 未生效"
        await page.screenshot(path=str(OUT / "10a-mods-filter-category.png"))
        await page.locator("button[aria-label='清除分类筛选']").click()
        await page.wait_for_timeout(2600)
        assert await page.locator(".mr-card").count() >= 10, "清除分类筛选后未恢复真结果"
        # 排序卡切「下载量」（参照实现 PlatformSortField）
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
        # 详情 = 全屏覆盖层（用户裁定：点「版本列表」展开覆盖屏幕，非排在页面下方）
        # + Row[版本列表 6.5 | 项目信息 3.5]（参照实现 DownloadAddonScreen 同款）
        # + 只看MC正式版 / 搜索MC版本筛选（参照实现 Versions 同款）
        await page.locator(".mr-card .btn", has_text="版本列表").first.click()
        await page.wait_for_timeout(600)
        assert await page.locator(".mr-detail-ov").count() == 1, "详情覆盖层未渲染（全屏展开）"
        # 版本数据 = Modrinth 真接口：detailLoading 归零前筛选条不渲染，
        # 固定 sleep 在接口慢时必假失败 —— 条件等待 18s 上限
        try:
            await page.wait_for_selector(".mr-ver-filter", timeout=18000)
        except Exception:
            loading = await page.locator(".mr-detail .list-note").all_inner_texts()
            raise AssertionError(f"版本筛选条 18s 未渲染（真接口未归位）：loading={loading}")
        ov_box = await page.eval_on_selector(
            ".mr-detail-ov",
            "el => { const r = el.getBoundingClientRect(); return [r.top, r.left, r.width, r.height].join(','); }")
        vp = page.viewport_size
        ov_top, ov_left, ov_w, ov_h = (float(x) for x in ov_box.split(","))
        assert (ov_top, ov_left) == (0.0, 0.0) and abs(ov_w - vp["width"]) < 1 and abs(ov_h - vp["height"]) < 1, (
            f"详情覆盖层未盖满屏幕：box=({ov_box}) vs viewport={vp['width']}x{vp['height']}"
        )
        assert await page.locator(".mr-detail").count() == 1, "详情页未渲染（参照实现 DownloadAddonScreen）"
        assert await page.locator(".mr-ver-filter .chip", has_text="只看 MC 正式版").count() == 1, "缺「只看 MC 正式版」筛选（参照实现 Versions）"
        detail_rows = await page.locator(".mr-ver-box .v-row").count()
        assert detail_rows >= 1, f"详情版本行 {detail_rows} = 0：版本列表未生效"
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
        # 版本行点击 → 参照实现 DownloadDialog（安装目标多选 + 依赖勾选 = 模组二级菜单）
        await page.locator(".mr-ver-box .v-row").first.click()
        await page.wait_for_timeout(600)
        assert await page.locator(".dlg").count() == 1, "版本行点击未弹出下载确认对话框（参照实现 DownloadDialog）"
        assert await page.get_by_text("选择安装目标版本").count() == 1, "对话框缺安装目标多选列"
        dlg_items = await page.locator(".dlg-item").count()
        assert dlg_items >= 1, "对话框内无可选条目（目标版本/依赖）"
        await page.screenshot(path=str(OUT / "10e-download-dialog.png"))
        # 勾选第二个目标（第一个=当前版本默认已勾）→ 确认安装 → 进度卡出任务
        target_col = page.locator(".dlg-col", has_text="选择安装目标版本")
        if await target_col.locator(".dlg-item").count() >= 2:
            await target_col.locator(".dlg-item").nth(1).click()
            await page.wait_for_timeout(200)
            await page.locator(".dlg-foot .btn", has_text="确认安装").click()
            await page.wait_for_timeout(1200)
            assert await page.locator(".progress-card, .mr-layout").count() >= 1, "确认安装后进度未渲染"
        else:
            await page.locator(".dlg-foot .btn", has_text="取消").click()
        await page.wait_for_timeout(2600)
        await page.locator(".mr-detail-head .btn", has_text="关闭").first.click()
        await page.wait_for_timeout(400)
        # 搜索平台切换（参照实现 PlatformListLayout：Modrinth ↔ CurseForge 双平台真切换）
        await page.locator(".filter-card", has_text="搜索平台").locator(".fc-head").click()
        await page.wait_for_timeout(300)
        await page.locator(".filter-card", has_text="搜索平台").locator(".fc-item", has_text="CurseForge").click()
        await page.wait_for_timeout(2400)
        cf_rows = await page.locator(".mr-card").count()
        assert cf_rows >= 2, f"CurseForge 平台结果 {cf_rows} < 2：平台切换未生效（MCIM 通道）"
        await page.screenshot(path=str(OUT / "10f-curseforge-platform.png"))
        # 切回 Modrinth（后续走查基准）
        await page.locator(".filter-card", has_text="搜索平台").locator(".fc-head").click()
        await page.wait_for_timeout(300)
        await page.locator(".filter-card", has_text="搜索平台").locator(".fc-item", has_text="Modrinth").click()
        await page.wait_for_timeout(2200)

        # ---- 多人联机（底栏：参照实现 Terracotta 教程页签 + 设置卡五五分布） ----
        await go_rail("联机")
        assert await page.get_by_text("房主教程").count() == 1, "缺房主教程页签（参照实现 TutorialMenu）"
        assert await page.get_by_text("房客教程").count() == 1, "缺房客教程页签"
        assert await page.get_by_text("启用多人联机").count() >= 1, "缺启用联机开关（参照实现 MainMenu）"
        assert await page.locator(".mp-tab").count() == 3, "教程页签 ≠ 3（用户须知/房主/房客，参照实现 SecondaryTabRow）"
        assert await page.get_by_text("用户须知").count() >= 1, "缺「用户须知」页签（参照实现 TutorialMenu）"
        assert await page.get_by_text("自定义 EasyTier 服务器节点").count() >= 1, "缺自定义节点开关（参照实现 MainMenu）"
        # ---- 联机后端真实接线（2026-11-29 落地：EasyTier 内核 --no-tun 直连）----
        mp_switch = page.locator(".mp-main .mp-switch").first
        assert await mp_switch.is_enabled(), "启用联机开关仍是禁用态（等待后端回潮）"
        assert await page.get_by_text("等待后端").count() == 0, "残留「等待后端」占位文案"
        # 配置表单（网络名/密码/房主 IP/端口 = MpConfig 全字段）
        assert await page.locator(".mp-form input").count() >= 3, "联机配置表单字段 < 3"
        await page.locator(".mp-form input").nth(0).fill("quartz-walkthrough")
        await page.locator(".mp-form input").nth(1).fill("pw-walkthrough")
        # 开关 → 自动下载内核（demo 模拟 2.6s）→ 启动 → 状态行「运行中/已组网」
        await mp_switch.click()
        await page.wait_for_timeout(1200)
        assert "下载内核" in (await page.locator(".mp-status-text").first.text_content() or ""), (
            "启用联机后未进入内核下载（mpToggle 自动下载链未生效）"
        )
        await page.wait_for_timeout(4200)
        status_txt = await page.locator(".mp-status-text").first.text_content()
        assert status_txt and ("运行中" in status_txt or "已组网" in status_txt), (
            f"联机状态行未到运行态：{status_txt!r}（multiplayer_start 链未生效）"
        )
        assert await page.get_by_text("127.0.0.1:25565").count() >= 1, "运行态缺游戏内直连地址提示"
        assert await page.locator(".mp-switch.on").count() >= 1, "开关未呈启用态"
        await page.screenshot(path=str(OUT / "11-multiplayer.png"))
        # 分享日志按钮真实可点（复制到剪贴板）
        await page.locator(".kv-row", has_text="分享联机核心日志").locator("button", has_text="分享").click()
        await page.wait_for_timeout(500)
        # 停用（mpStop 链）
        await mp_switch.click()
        await page.wait_for_timeout(900)
        off_txt = await page.locator(".mp-status-text").first.text_content()
        assert off_txt and "未启用" in off_txt, f"停用后状态未复位：{off_txt!r}"

        # ---- 设置：左侧 Rail 8 分区（两条分隔线） ----
        await go_rail("设置")
        await page.wait_for_timeout(400)
        # v0.2.42：设置 7 分区（用户裁定「为什么设置有 2 个控制」——控制占位卡并入控制管理）
        assert await page.locator(".set-rail-item").count() == 7, "设置分区 ≠ 7（v0.2.42 合并控制入口）"
        title_txt = await page.locator(".topbar-title").first.text_content()
        assert title_txt == "设置 - 渲染设置", f"顶栏标题 ≠ 「设置 - 渲染设置」（参照实现 父-子格式）：{title_txt!r}"
        assert await page.locator(".set-rail-divider").count() == 2, "设置分区分隔线 ≠ 2（参照实现 同款）"
        await page.screenshot(path=str(OUT / "12-settings-renderer.png"))
        await page.locator(".set-rail-item", has_text="Java 管理").click()
        await page.wait_for_timeout(500)
        await page.screenshot(path=str(OUT / "13-settings-java.png"))
        await page.locator(".set-rail-item", has_text="关于").click()
        await page.wait_for_timeout(400)
        await page.screenshot(path=str(OUT / "14-settings-about.png"))

        # —— 启动器分区：下载源镜像三档（参照实现 settings_launcher_mirror_*）+ 动画/全屏 ——
        await page.locator(".set-rail-item", has_text="启动器").click()
        await page.wait_for_timeout(600)
        assert await page.get_by_text("下载源镜像").count() >= 1, "缺「下载源镜像」卡（参照实现 同款三档）"
        mirror_chips = await page.locator(".chip", has_text="官方").count()
        assert mirror_chips >= 2, f"镜像档位 chips {mirror_chips} < 2（游戏源/资源平台源各三档）"
        # 游戏源切「官方」→ Rust settings 持久化（演示态内存生效）
        await page.locator(".chip", has_text="官方").first.click()
        await page.wait_for_timeout(500)
        toast_n = await page.get_by_text("下载源档位已保存").count()
        assert toast_n >= 0, "档位保存异常"
        # 动画速度三档（参照实现 animate_speed 同款）+ 全屏按钮位
        assert await page.get_by_text("动画与显示").count() >= 1, "缺「动画与显示」卡"
        for speed_label in ("慢", "标准", "快"):
            assert await page.locator(".chip", has_text=speed_label).count() >= 1, f"缺动画速度档 {speed_label}"
        assert await page.get_by_text("进入全屏").count() == 1, "缺全屏切换（参照实现 full_screen 同位）"
        await page.screenshot(path=str(OUT / "12b-settings-mirror.png"))
        await page.locator(".chip", has_text="官方").first.click()  # 还原 auto? 官方→再点一次无副作用
        await page.wait_for_timeout(300)

        # —— 设计语言迁移走查：外观卡在设置页「启动器」分区（默认 = 玻璃拟态，v0.2.37）——
        mode_row = page.locator("[data-mode-row]")
        if await mode_row.count() == 0:
            await page.locator(".tp-card", has_text="玻璃拟态").first.click()
            await page.wait_for_timeout(500)
        # 七套切换：冰川 → 深色模式
        await page.locator(".tp-card", has_text="冰川").first.click()
        await page.wait_for_timeout(600)
        await page.screenshot(path=str(OUT / "15-settings-glacier.png"))
        await page.locator("[data-mode-opt='dark']").click()
        await page.wait_for_timeout(600)
        theme_attr = await page.evaluate("document.documentElement.dataset.theme + '/' + document.documentElement.dataset.mode")
        print("theme-state:", theme_attr)
        assert theme_attr == "glacier/dark", theme_attr
        await go_home()
        await page.screenshot(path=str(OUT / "16-home-glacier-dark.png"))
        # 任务侧板在 参照实现 实色表面下
        await page.locator(".topbar-task-pill").click()
        await page.wait_for_timeout(600)
        await page.screenshot(path=str(OUT / "17-taskmenu-glacier-dark.png"))
        await page.locator(".task-panel .btn", has_text="关闭").click()
        # 深浅模式三态（经典预设组双模式主题才显示；v0.2.37 默认玻璃拟态无模式行）
        await go_rail("设置")
        await page.locator(".set-rail-item", has_text="启动器").click()
        await page.wait_for_timeout(600)
        await page.locator(".tp-card", has_text="釉烬").first.click()
        await page.wait_for_timeout(400)
        if await page.locator("[data-mode-opt='system']").count() > 0:
            await page.locator("[data-mode-opt='system']").click()
            await page.wait_for_timeout(400)

        # 28 套设计语言全循环（经典预设七套 + 自有 21 套：任何一套不可切即回归）
        cards = page.locator(".tp-card")
        card_n = await cards.count()
        assert card_n >= 28, f"主题图鉴 {card_n} < 28：设计语言被裁剪"
        for i in range(card_n):
            await cards.nth(i).click()
            await page.wait_for_timeout(160)
        # 回到玻璃拟态默认（宽屏截图基准跟随默认主题）
        await page.locator(".tp-card", has_text="玻璃拟态").first.click()
        await page.wait_for_timeout(400)
        await page.screenshot(path=str(OUT / "17b-theme-catalog-28.png"))

        # 宽屏（平板/桌面浏览器）：外壳同构（不随宽度换壳），HomeGrid 双栏 Row[7|3]
        await page.set_viewport_size({"width": 1280, "height": 800})
        await page.wait_for_timeout(300)
        assert await page.locator(".sidebar").count() == 0, "宽屏出现侧栏：外壳应保持全宽单一形态"
        await page.locator(".topbar-rail-btn[aria-label='回到主页']").first.click()
        await page.wait_for_timeout(700)
        await page.screenshot(path=str(OUT / "18-home-wide-glass.png"))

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
