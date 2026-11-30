#!/usr/bin/env python3
"""ui_parity_check.py 升级到 参照实现 MainScreen 外壳（v0.2.31）：
   视口 703x309（用户设备横屏，sensorLandscape 1:1）+ 顶栏 Rail 导航 + 左侧 Rail 常驻。"""
import sys

P = "/home/z/my-project/scripts/ui_parity_check.py"
s = open(P, encoding="utf-8").read()

def rep(old, new):
    global s
    if old not in s:
        print(f"[MISS] {old[:70]!r}")
        sys.exit(1)
    s = s.replace(old, new, 1)

# 0) 文件头注释更新（DOTALL 正则替换整个 docstring）
import re as _re
new_doc = '''"""参照实现 操作架构走查（源码对照版）：外壳 = 参照实现 MainScreen 1:1（40px 顶栏：
返回/主页/标题「父 - 子」‖ 任务胶囊(120px)+文件夹+多人联机/下载/设置 Rail（选中项
展开文字标签）；无底栏、无宽屏侧栏、无顶栏主题点）——视口 703x309 = 用户设备横屏
（2460x1080 / 3.5 density，sensorLandscape）。页面：主页 HomeGrid + ActionMenu（停泊侧+
长按锚定快切）→ 版本管理（游戏目录侧栏 / 安装新版本 / 分类计数 / 版本设置嵌套面板含
日志入口）→ 下载页左侧 Rail 8 分区 + 游戏两步流 + 搜索筛选面板 → 多人联机（教程页签
+ 设置卡五五分布）→ 设置左侧 Rail 8 分区 → 参照实现 设计语言（釉烬默认 / 28 套全循环 /
深色模式）→ 内容生态真数据（官方 version_manifest_v2 + Modrinth v2 / CurseForge@MCIM）。

演示构建（VITE_DEMO=1）+ 模拟后端（内容与版本清单走真 API 直连），
验证 参照实现 屏幕架构、设计语言与真内容链路在浏览器里全链路可用。
"""'''
s2 = _re.sub(r'"""参照实现 操作架构走查（源码对照版）：.*?"""', new_doc.replace("\\", "\\\\"), s, count=1, flags=_re.DOTALL)
assert s2 != s, "docstring 未匹配"
s = s2

# 1) 视口：用户设备横屏
rep('''        page = await browser.new_page(viewport={"width": 393, "height": 851}, device_scale_factor=2)''',
    '''        # 用户设备横屏视口（2460x1080 / 3.5，参照实现 sensorLandscape 同款）
        page = await browser.new_page(viewport={"width": 703, "height": 309}, device_scale_factor=2)''')

# 2) 导航：底栏 → 顶栏 Rail
rep('''        async def go_rail(label: str) -> None:
            """底部导航（应用户要求恢复）：主页/版本/下载/联机/日志/设置"""
            await page.locator(".bottom-nav .nav-item", has_text=label).first.click()
            await page.wait_for_timeout(900)''',
    '''        async def go_rail(label: str) -> None:
            """顶栏 Rail（参照实现 TopBarRailItem）：多人联机 / 下载 / 设置"""
            await page.locator(f".topbar-rail[aria-label='{label}']").first.click()
            await page.wait_for_timeout(900)''')

# 3) 外壳断言重写
rep('''        # ---- 外壳：底栏恢复 + 顶栏精简（导航图标全部下沉底栏，反杂乱断言） ----
        assert await page.locator(".bottom-nav .nav-item").count() == 6, "底栏 ≠ 6 项（主页/版本/下载/联机/日志/设置）"
        for nav_label in ("下载", "多人联机", "设置"):
            assert await page.locator(f".topbar-rail-btn[aria-label='{nav_label}']").count() == 0, (
                f"顶栏残留导航图标 {nav_label}：应全部下沉底栏（顶栏反杂乱）"
            )''',
    '''        # ---- 外壳：参照实现 MainScreen 1:1（无底栏 / 无宽屏侧栏 / 无顶栏主题点） ----
        assert await page.locator(".bottom-nav").count() == 0, "底栏仍存在：参照实现 无底栏"
        assert await page.locator(".sidebar").count() == 0, "宽屏侧栏仍存在：参照实现 无宽屏侧栏"
        assert await page.locator(".topbar .theme-dots").count() == 0, "顶栏残留主题色点：参照实现 无此物"
        rail_n = await page.locator(".topbar-rail").count()
        assert rail_n == 3, f"顶栏 Rail ≠ 3（多人联机/下载/设置）：{rail_n}"
        for rail_label in ("多人联机", "下载", "设置"):
            assert await page.locator(f".topbar-rail[aria-label='{rail_label}']").count() == 1, (
                f"顶栏缺 Rail 项 {rail_label}（参照实现 TopBarRailItem）"
            )
        assert await page.locator(".topbar-rail-btn[aria-label='文件管理器']").count() == 1, "顶栏缺文件夹图标（参照实现 openFileManager 同位）"
        assert await page.locator(".topbar-task-pill").count() == 1, "顶栏缺任务胶囊（参照实现 120dp 任务菜单 pill）"
        # 顶栏高度 = 参照实现 TopBar 40dp
        topbar_h = await page.eval_on_selector(".topbar", "el => el.getBoundingClientRect().height")
        assert 38 <= topbar_h <= 42, f"顶栏高度 {topbar_h} ≠ 40px（参照实现 TopBar 40dp）"
        # 横向溢出 = 0（参照实现 外壳任何页不横向滚动）
        overflow_px = await page.evaluate(
            "document.documentElement.scrollWidth - document.documentElement.clientWidth")
        assert overflow_px <= 0, f"外壳横向溢出 {overflow_px}px（参照实现 无此现象）"''')

# 4) 任务胶囊点击：任务运行中 参照实现 会隐藏胶囊 → 等它回来（任务结束）
rep('''        # 启动 → 任务菜单胶囊（参照实现 任务菜单 pill）
        launch_btn = page.locator(".action-version-launch")
        if await launch_btn.count():
            await launch_btn.click()
            await page.wait_for_timeout(900)
        await page.locator(".topbar-task-pill").click()''',
    '''        # 启动 → 任务菜单胶囊（参照实现：任务运行中胶囊隐藏，结束后回归）
        launch_btn = page.locator(".action-version-launch")
        if await launch_btn.count():
            await launch_btn.click()
            await page.wait_for_timeout(900)
        pill = page.locator(".topbar-task-pill")
        try:
            await pill.wait_for(state="visible", timeout=9000)
        except Exception:
            print("[note] 任务胶囊在任务运行中隐藏（参照实现 同款），等待超时——跳过菜单截图")
        await pill.click(timeout=4000)''')

# 5) 下载页内部分区导航：横屏常驻左 Rail（.dl-rail-item），不再是横向 chips
#    原文是 page.locator(".dl-rail-mobile .chip", has_text="X").first.click()
s = s.replace('page.locator(".dl-rail-mobile .chip", has_text="', 'page.locator(".dl-rail-item", has_text="')

# 6) 多人联机导航标签
rep('''        # ---- 多人联机（底栏：参照实现 Terracotta 同款教学结构） ----
        await go_rail("联机")''',
    '''        # ---- 多人联机（顶栏 Rail：参照实现 Terracotta 教程页签 + 设置卡五五分布） ----
        await go_rail("多人联机")''')

# 7) 多人联机断言补教程页签结构（参照实现 SecondaryTabRow）
rep('''        assert await page.get_by_text("启用多人联机").count() >= 1, "缺启用联机开关（参照实现 MainMenu）"''',
    '''        assert await page.get_by_text("启用多人联机").count() >= 1, "缺启用联机开关（参照实现 MainMenu）"
        assert await page.locator(".mp-tab").count() == 3, "教程页签 ≠ 3（用户须知/房主/房客，参照实现 SecondaryTabRow）"
        assert await page.get_by_text("用户须知").count() >= 1, "缺「用户须知」页签（参照实现 TutorialMenu）"
        assert await page.get_by_text("自定义 EasyTier 服务器节点").count() >= 1, "缺自定义节点开关（参照实现 MainMenu）"''')

# 8) 顶栏标题「父 - 子」断言（设置分区切换后标题联动）
rep('''        assert await page.locator(".set-rail-item").count() == 8, "设置分区 ≠ 8（参照实现 settingItems）"''',
    '''        assert await page.locator(".set-rail-item").count() == 8, "设置分区 ≠ 8（参照实现 settingItems）"
        title_txt = await page.locator(".topbar-title").first.text_content()
        assert title_txt == "设置 - 渲染设置", f"顶栏标题 ≠ 「设置 - 渲染设置」（参照实现 父-子格式）：{title_txt!r}"''')

# 9) 宽屏走查：同外壳（无侧栏），通过顶栏主页按钮回主页
rep('''        # 宽屏：侧栏导航 + HomeGrid 双栏（参照实现 Row[7|3] 布局）
        await page.set_viewport_size({"width": 1280, "height": 800})
        await page.wait_for_timeout(300)
        await page.locator(".sidebar .nav-item", has_text="主页").first.click()
        await page.wait_for_timeout(700)
        await page.screenshot(path=str(OUT / "18-home-wide-embermire.png"))''',
    '''        # 宽屏（平板/桌面浏览器）：外壳同构（参照实现 不随宽度换壳），HomeGrid 双栏 Row[7|3]
        await page.set_viewport_size({"width": 1280, "height": 800})
        await page.wait_for_timeout(300)
        assert await page.locator(".sidebar").count() == 0, "宽屏出现侧栏：参照实现 全宽度单一外壳"
        await page.locator(".topbar-rail-btn[aria-label='回到主页']").first.click()
        await page.wait_for_timeout(700)
        await page.screenshot(path=str(OUT / "18-home-wide-embermire.png"))''')

open(P, "w", encoding="utf-8").write(s)
print("parity check updated")
