<script lang="ts">
  import { fade } from "svelte/transition";
  import Icon from "./Icon.svelte";
  import ThemeDots from "./ThemeDots.svelte";
  import TaskMenu from "./TaskMenu.svelte";
  import { showPage, session, permBanners, requestPermission, envState, toggleTaskMenu, taskState, refreshTasks } from "../store.svelte";
  import { IS_DEMO } from "../demo";
  import HomePage from "../pages/HomePage.svelte";
  import VersionsPage from "../pages/VersionsPage.svelte";
  import DownloadPage from "../pages/DownloadPage.svelte";
  import AccountsPage from "../pages/AccountsPage.svelte";
  import SettingsPage from "../pages/SettingsPage.svelte";
  import LogsPage from "../pages/LogsPage.svelte";
  import MultiplayerPage from "../pages/MultiplayerPage.svelte";

  /* 外壳 = ZalithLauncher2 MainScreen 顶栏 1:1 同构：
     左（非主页时）返回 + 主页 图标 → 标题（主页时为启动器名）；
     右：任务菜单胶囊（进度条 + 图标）→ 文件管理 → 多人联机 → 下载 → 设置（TopBarRailItem：
     未选中仅图标、选中图标+文字）。ZL2 无侧栏/底部导航：宽屏侧栏是顶栏 rail 的等价
     摆放，导航项与 ZL2 可达路径一致（版本管理/账号管理在 ZL2 从主页操作菜单进入）。 */
  const railNav = [
    { page: "multiplayer", label: "多人联机", icon: "cube" },
    { page: "download", label: "下载", icon: "download" },
    { page: "settings", label: "设置", icon: "settings" },
  ] as const;

  const sideNav = [
    { page: "home", label: "主页", icon: "home" },
    ...railNav,
  ] as const;

  const sideSubNav = [
    { page: "versions", label: "版本管理", icon: "grid" },
    { page: "accounts", label: "账号管理", icon: "user" },
  ] as const;

  const titles: Record<string, string> = {
    home: "Quartz",
    versions: "版本管理",
    download: "下载",
    accounts: "账号管理",
    settings: "设置",
    logs: "日志查看",
    multiplayer: "多人联机",
  };

  function goRail(page: string) {
    showPage(page as never);
    if (page === "multiplayer") void refreshTasks();
  }

  function goHome() {
    showPage("home");
  }
</script>

<section class="screen app-shell">
  <!-- 宽屏侧栏：ZL2 顶栏 rail 项的等价摆放（联机/下载/设置）+ 主页级页 -->
  <aside class="sidebar">
    <div class="brand">
      <div class="logo logo-sm">Q</div>
      <div class="brand-name">Quartz</div>
    </div>
    <nav class="nav" id="nav">
      {#each sideNav as item (item.page)}
        <button
          class="nav-item rail-item"
          class:active={session.page === item.page}
          onclick={() => goRail(item.page)}
        >
          <Icon name={item.icon} />
          <span>{item.label}</span>
        </button>
      {/each}
      <div class="nav-divider"></div>
      {#each sideSubNav as item (item.page)}
        <button
          class="nav-item"
          class:active={session.page === item.page}
          onclick={() => showPage(item.page)}
        >
          <Icon name={item.icon} />
          <span>{item.label}</span>
        </button>
      {/each}
      <button class="nav-item" onclick={toggleTaskMenu}>
        <Icon name="download" />
        <span>任务菜单</span>
        {#if taskState.list.some((f) => !f.done)}
          <span class="badge badge-warn">进行中</span>
        {/if}
      </button>
    </nav>
    <div class="sidebar-foot">
      <ThemeDots />
      <div class="version-tag">v{envState.meta?.version ?? "-"}</div>
      {#if IS_DEMO}
        <div class="demo-tag" title="网页演示：数据为模拟，完整功能请下载 APK">演示模式</div>
      {/if}
    </div>
  </aside>

  <!-- 顶栏（窄屏）：ZL2 MainScreen 顶栏同构 -->
  <header class="topbar">
    <div class="topbar-left">
      {#if session.page !== "home"}
        <button class="topbar-rail-btn" aria-label="返回" onclick={() => window.history.length > 1 ? window.history.back() : goHome()}>
          <Icon name="arrow-back" />
        </button>
        <button class="topbar-rail-btn" aria-label="回到主页" onclick={goHome}>
          <Icon name="home" />
        </button>
      {/if}
      <span class="topbar-title">{titles[session.page] ?? "Quartz"}</span>
    </div>
    <div class="topbar-right">
      <button
        class="topbar-task-pill"
        aria-label="任务菜单"
        onclick={toggleTaskMenu}
      >
        <span class="topbar-task-line"></span>
        <Icon name="download" />
        {#if taskState.list.some((f) => !f.done)}<span class="task-dot"></span>{/if}
      </button>
      {#each railNav as item (item.page)}
        <button
          class="topbar-rail-btn"
          class:topbar-rail-selected={session.page === item.page}
          aria-label={item.label}
          onclick={() => goRail(item.page)}
        >
          <Icon name={item.icon} />
          {#if session.page === item.page}<span>{item.label}</span>{/if}
        </button>
      {/each}
      <ThemeDots />
    </div>
  </header>

  <main class="content">
    {#if permBanners.main}
      <div class="perm-banner" transition:fade>
        <span class="perm-banner-text">
          未授予完整文件权限：游戏文件保存在应用私有目录，卸载应用会丢失。建议授权后使用标准目录（可浏览、卸载不丢）。
        </span>
        <button class="btn btn-sm btn-primary" onclick={requestPermission}>立即授权</button>
      </div>
    {/if}

    {#key session.page}
      <div class="page-wrap" in:fade={{ duration: 200 }}>
        {#if session.page === "home"}
          <HomePage />
        {:else if session.page === "versions"}
          <VersionsPage />
        {:else if session.page === "download"}
          <DownloadPage />
        {:else if session.page === "accounts"}
          <AccountsPage />
        {:else if session.page === "settings"}
          <SettingsPage />
        {:else if session.page === "logs"}
          <LogsPage />
        {:else if session.page === "multiplayer"}
          <MultiplayerPage />
        {/if}
      </div>
    {/key}
  </main>

  <TaskMenu />
</section>

<style>
  /* ZL2 MainScreen 顶栏同构（窄屏） */
  .topbar-left {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    flex-shrink: 1;
  }
  .topbar-title {
    font-weight: 800;
    font-size: 15px;
    letter-spacing: 0.2px;
    margin-left: 4px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    min-width: 0;
  }
  .topbar-right {
    display: flex;
    align-items: center;
    gap: 4px;
    min-width: 0;
    flex-shrink: 1;
    justify-content: flex-end;
  }
  /* 顶栏色点限宽：超出部分内部滚动（base.css 主题快捷点为 28 个） */
  .topbar-right :global(.theme-dots) {
    max-width: 110px;
    margin-left: 0;
    padding: 0;
  }
  /* 任务菜单胶囊（ZL2：进度条 + assignment 图标，等宽 pill） */
  .topbar-task-pill {
    position: relative;
    display: flex;
    align-items: center;
    gap: 8px;
    width: 120px;
    padding: 8px 10px;
    border-radius: var(--r-lg, 16px);
    border: var(--border-w) solid var(--border);
    background: var(--bg-inset);
    color: var(--text);
    cursor: pointer;
  }
  .topbar-task-line {
    flex: 1;
    height: 6px;
    border-radius: 999px;
    background: var(--bg-hover);
    position: relative;
    overflow: hidden;
  }
  .topbar-task-line::after {
    content: "";
    position: absolute;
    inset: 0;
    width: 40%;
    border-radius: 999px;
    background: var(--primary);
    animation: taskline 1.6s ease-in-out infinite;
  }
  @keyframes taskline {
    0% { transform: translateX(-100%); }
    100% { transform: translateX(260%); }
  }
  /* TopBarRailItem：未选中仅图标，选中图标 + 文字 */
  .topbar-rail-btn {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 8px;
    border-radius: var(--r-md, 12px);
    border: var(--border-w) solid transparent;
    background: transparent;
    color: var(--text-faint);
    cursor: pointer;
    font-size: 13px;
    font-weight: 700;
  }
  .topbar-rail-btn:hover {
    color: var(--text);
    background: var(--bg-hover);
  }
  .topbar-rail-selected {
    color: var(--text);
    background: var(--bg-inset);
    border-color: var(--border);
    padding: 8px 12px;
  }
  /* 宽屏侧栏 rail 项 = ZL2 TopBarRailItem 语义 */
  .rail-item.active {
    border-color: var(--primary);
  }
  /* 窄屏收纳：任务胶囊退化为图标、标题收缩，避免顶栏溢出遮挡 rail 按钮 */
  @media (max-width: 560px) {
    .topbar-task-pill {
      width: auto;
      padding: 8px;
    }
    .topbar-task-line {
      display: none;
    }
    .topbar-right {
      gap: 2px;
    }
    .topbar-title {
      max-width: 110px;
    }
    /* 选中态窄屏只留图标（ZL2 未选中同款），给标题留空间且不换行 */
    .topbar-rail-selected span {
      display: none;
    }
    .topbar-rail-selected {
      padding: 8px;
    }
  }
  .topbar-rail-btn {
    white-space: nowrap;
  }
</style>
