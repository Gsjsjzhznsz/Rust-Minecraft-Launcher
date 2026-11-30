#!/usr/bin/env python3
"""base.css 骨架重写：参照实现 MainScreen 1:1（删侧栏/底栏样式，顶栏常驻 40px）+ 矮屏紧凑 token。"""
import sys

P = "/home/z/my-project/apps/shell-tauri/ui/src/styles/base.css"
s = open(P, encoding="utf-8").read()

def rep(old, new):
    global s
    if old not in s:
        print(f"[MISS] {old[:60]!r}")
        sys.exit(1)
    s = s.replace(old, new, 1)

# 1) 顶栏常驻 40px（参照实现 TopBar 40dp）
rep(""".topbar {
  display: none;
  align-items: center; justify-content: space-between;
  gap: 10px;
  padding: 12px 16px;
  background: var(--bg-nav);
  border-bottom: var(--border-w) solid var(--border-dim);
  position: sticky; top: 0; z-index: 10;""",
    """/* 顶栏（参照实现 TopBar 40dp 常驻，全部宽度下唯一外壳） */
.topbar {
  display: flex;
  align-items: center; justify-content: space-between;
  gap: 10px;
  height: 40px;
  flex: none;
  padding: 0;
  background: var(--bg-nav);
  border-bottom: var(--border-w) solid var(--border-dim);
  position: relative; z-index: 10;""")

# 2) 内容区：相对定位（任务侧板/文件夹面板覆盖层锚点）
rep(""".content {
  flex: 1;
  min-width: 0;
  padding: 24px;
  padding-bottom: calc(96px + env(safe-area-inset-bottom, 0px));
  overflow-y: auto;
}""",
    """.content {
  flex: 1;
  min-width: 0;
  position: relative;
  padding: 16px;
  overflow-y: auto;
}""")

# 3) 删宽屏侧栏样式（参照实现 无宽屏侧栏）：.sidebar / .brand / .brand-name /
#    .sidebar-foot / .mini-account / .mini-name（.nav/.nav-item 保留为页内可复用件）
rep(""".sidebar {
  display: flex; flex-direction: column;
  width: var(--sidebar-w);
  flex-shrink: 0;
  background: var(--bg-nav);
  border-right: var(--border-w) solid var(--border-dim);
  padding: 20px 14px;
  gap: 20px;
  position: sticky; top: 0;
  height: 100vh;
  -webkit-backdrop-filter: var(--panel-blur, none);
  backdrop-filter: var(--panel-blur, none);
}
.brand { display: flex; align-items: center; gap: 11px; padding: 0 6px; }
.brand-name {
  font-weight: 700; font-size: 16px;
  font-family: var(--font-display);
  letter-spacing: var(--ls-display, 0);
  text-transform: var(--tt-display, none);
}
.nav { display: flex; flex-direction: column; gap: 4px; flex: 1; }""",
    """/* 参照实现 无宽屏侧栏（2026-11-29 用户裁定与 参照实现 一模一样，外壳 = TopBar + 内容区） */
.nav { display: flex; flex-direction: column; gap: 4px; flex: 1; }""")

rep("""@keyframes pop { 0% { transform: scale(1); } 45% { transform: scale(1.18); } 100% { transform: scale(1); } }
.sidebar-foot {
  border-top: var(--border-w) solid var(--border-dim);
  padding-top: 14px;
  display: flex; flex-direction: column; gap: 8px;
}
.mini-account { display: flex; align-items: center; gap: 8px; padding: 0 4px; min-width: 0; }
.mini-name { font-size: 13px; color: var(--text-dim); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.version-tag { font-size: 11px; color: var(--text-faint); padding: 0 4px; font-family: var(--font-mono); }""",
    """@keyframes pop { 0% { transform: scale(1); } 45% { transform: scale(1.18); } 100% { transform: scale(1); } }""")

# 4) 删底栏 + 响应式段，换成矮屏紧凑段
rep("""/* ============ 底部导航（窄屏） ============ */
.bottom-nav {
  display: none;
  position: fixed;
  left: 12px; right: 12px;
  bottom: calc(8px + env(safe-area-inset-bottom, 0px));
  background: var(--bg-nav);
  border: var(--border-w) solid var(--border);
  border-radius: var(--r-lg);
  padding: 6px 8px;
  box-shadow: var(--shadow-pop);
  z-index: 50;
  -webkit-backdrop-filter: var(--panel-blur, none);
  backdrop-filter: var(--panel-blur, none);
}
.bottom-nav .nav-item { flex-direction: column; gap: 3px; padding: 8px 0; font-size: 11px; }
.bottom-nav .nav-item.active::before { display: none; }
.bottom-nav .nav-item .icon { width: 22px; height: 22px; }

/* ============ 响应式 ============ */
@media (max-width: 879px) {
  .sidebar { display: none; }
  .topbar { display: flex; }
  .bottom-nav { display: flex; }
  .content { padding: 16px 14px; padding-bottom: calc(104px + env(safe-area-inset-bottom, 0px)); }
  .btn-launch { width: 100%; }
  .topbar .td-dot { width: 14px; height: 14px; }
  .topbar .theme-dots { gap: 4px; }
}
@media (min-width: 880px) {
  .app-shell { flex-direction: row; }
  .content { padding-bottom: 24px; }
}""",
    """/* ============ 矮屏紧凑（横屏锁定的手机：703x309 一类视口） ============
   参照实现 在该档以 40dp 顶栏 + 紧凑列表工作；这里只收紧间距/留白，不动结构。 */
@media (max-height: 480px) {
  .content { padding: 10px 12px; }
  .page { gap: 10px; }
  .hero-card { padding: 14px; }
  .console-box { height: 150px; }
}
@media (max-height: 360px) {
  .content { padding: 8px 10px; }
  .page { gap: 8px; }
  .console-box { height: 120px; }
}""")

# 5) toast 底部不再为底栏让位
rep(""".toast-wrap {
  position: fixed;
  left: 50%;
  bottom: calc(88px + env(safe-area-inset-bottom, 0px));""",
    """.toast-wrap {
  position: fixed;
  left: 50%;
  bottom: calc(10px + env(safe-area-inset-bottom, 0px));""")

open(P, "w", encoding="utf-8").write(s)
print("base.css rewritten OK")
