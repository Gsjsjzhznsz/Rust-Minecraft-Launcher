<script lang="ts">
  import { fade, fly } from "svelte/transition";
  import { cubicOut } from "svelte/easing";
  import { motionMs } from "../motion";
  import Icon from "./Icon.svelte";
  import TaskMenu from "./TaskMenu.svelte";
  import LaunchOverlay from "./LaunchOverlay.svelte";
  import FolderPanel from "./FolderPanel.svelte";
  import CrashModal from "./CrashModal.svelte";
  import ConfirmModal from "./ConfirmModal.svelte";
  import PluginPageHost from "./PluginPageHost.svelte";
  import { pluginState } from "../plugins/plugin-manager.svelte";
  import {
    showPage,
    goBack,
    canGoBack,
    session,
    permBanners,
    requestPermission,
    envState,
    toggleTaskMenu,
    closeTaskMenu,
    taskState,
    refreshTasks,
    toggleFolderPanel,
    closeFolderPanel,
    folderState,
    checkUnhandledCrash,
    crashState,
    closeCrashModal,
    confirmState,
    resolveConfirm,
  } from "../store.svelte";
  import { avatarLetter, avatarStyle } from "../format";
  import { IS_DEMO } from "../demo";
  import HomePage from "../pages/HomePage.svelte";
  import VersionsPage from "../pages/VersionsPage.svelte";
  import DownloadPage from "../pages/DownloadPage.svelte";
  import AccountsPage from "../pages/AccountsPage.svelte";
  import SettingsPage from "../pages/SettingsPage.svelte";
  import LogsPage from "../pages/LogsPage.svelte";
  import MultiplayerPage from "../pages/MultiplayerPage.svelte";
  import RustMcPage from "../pages/RustMcPage.svelte";

  const bottomNav = [
    { page: "home", label: "主页", icon: "home" },
    { page: "versions", label: "版本", icon: "box" },
    { page: "download", label: "下载", icon: "download" },
    { page: "multiplayer", label: "联机", icon: "globe" },
    { page: "rustmc", label: "Rust MC", icon: "flame" },
    { page: "logs", label: "日志", icon: "activity" },
    { page: "settings", label: "设置", icon: "settings" },
  ] as const;

  const pageIcons: Record<string, string> = {
    home: "quartz",
    versions: "box",
    download: "download",
    accounts: "user",
    settings: "settings",
    logs: "activity",
    multiplayer: "globe",
    rustmc: "flame",
    plugin_view: "puzzle",
  };

  const parentTitles: Record<string, string> = {
    home: "Quartz",
    versions: "管理版本",
    download: "下载",
    accounts: "账号列表",
    settings: "设置",
    logs: "日志查看",
    multiplayer: "多人联机",
    rustmc: "Rust MC",
    plugin_view: "插件",
  };

  const titleText = $derived.by(() => {
    if (session.page === "home") return "Quartz";
    const parent = parentTitles[session.page] ?? "Quartz";
    return session.subTitle ? `${parent} - ${session.subTitle}` : parent;
  });

  const runningTasks = $derived(taskState.list.filter((t) => !t.done && !t.error));
  const runningCount = $derived(runningTasks.length);
  const topTaskPercent = $derived(runningTasks[0] ? Math.round(runningTasks[0].percent) : 0);

  const navOrder = ["home", "versions", "download", "multiplayer", "rustmc", "logs", "settings", "accounts"];
  let navDir = $state(1);
  let lastPage = $state<string>("home");

  $effect(() => {
    const cur = session.page;
    if (cur !== lastPage) {
      const prevIdx = navOrder.indexOf(lastPage);
      const nextIdx = navOrder.indexOf(cur);
      navDir = prevIdx >= 0 && nextIdx >= 0 ? (nextIdx >= prevIdx ? 1 : -1) : 1;
      lastPage = cur;
    }
  });

  function goNav(page: string) {
    if (session.page === page) return;
    showPage(page as never);
    if (page === "multiplayer" || page === "logs") void refreshTasks();
  }

  function handleBack() {
    goBack();
  }

  function onGlobalKeydown(e: KeyboardEvent) {
    if (e.key !== "Escape") return;
    if (confirmState.open) {
      resolveConfirm(false);
      return;
    }
    if (crashState.modalOpen) {
      closeCrashModal();
      return;
    }
    if (folderState.open) {
      closeFolderPanel();
      return;
    }
    if (taskState.open) {
      closeTaskMenu();
      return;
    }
    const tag = (e.target as HTMLElement | null)?.tagName;
    if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") return;
    if (session.page !== "home") {
      goBack();
    }
  }

  $effect(() => {
    void checkUnhandledCrash();
  });

  let contentEl = $state<HTMLElement | null>(null);
  $effect(() => {
    void session.page;
    contentEl?.scrollTo({ top: 0 });
  });
</script>

<svelte:window onkeydown={onGlobalKeydown} />

<section class="screen app-shell">
  <header class="topbar">
    <div class="topbar-left">
      {#if session.page !== "home"}
        <span class="topbar-pad"></span>
        <button
          class="topbar-rail-btn"
          aria-label={canGoBack() ? "返回上一页" : "返回主页"}
          title={canGoBack() ? "返回上一页 (Esc)" : "返回主页 (Esc)"}
          onclick={handleBack}
        >
          <Icon name="arrow-back" />
        </button>
      {/if}
      <span class="topbar-brand-icon" aria-hidden="true">
        <Icon name={pageIcons[session.page] ?? "quartz"} size="sm" />
      </span>
      <span class="topbar-title">{titleText}</span>
    </div>

    <div class="topbar-right">
      {#each pluginState.topbarWidgets as tw (tw.pluginId + ":" + tw.id)}
        <button class="btn btn-sm btn-ghost" title={tw.title ?? tw.label} onclick={tw.onClick} data-no-i18n>
          {tw.label}
        </button>
      {/each}
      <!-- 账号快捷胶囊：任意页面可见当前登录身份，点击直达账号管理 -->
      <button
        class="topbar-account-pill"
        class:active={session.page === "accounts"}
        aria-label="账号管理"
        title={session.account ? `当前账号：${session.account.username}` : "点击登录账号"}
        onclick={() => goNav("accounts")}
      >
        <span
          class="avatar topbar-avatar"
          style={session.account ? avatarStyle(session.account.uuid) : ""}
        >
          {session.account ? avatarLetter(session.account.username) : "+"}
        </span>
        <span class="topbar-account-name">{session.account?.username ?? "未登录"}</span>
      </button>

      <!-- 任务胶囊：有运行中任务时显示动态进度与计数徽标 -->
      {#if !taskState.open}
        <button
          class="topbar-task-pill"
          class:is-empty={taskState.list.length === 0}
          class:is-running={runningCount > 0}
          aria-label="任务菜单"
          title={runningCount > 0 ? `${runningCount} 个任务进行中` : "任务列表"}
          aria-disabled={taskState.list.length === 0}
          onclick={toggleTaskMenu}
        >
          {#if runningCount > 0}
            <span class="topbar-task-line"></span>
            <span class="topbar-task-count">
              {topTaskPercent > 0 ? `${runningCount} · ${topTaskPercent}%` : runningCount}
            </span>
          {/if}
          <Icon name="assignment" />
        </button>
      {/if}

      <button class="topbar-rail-btn" aria-label="文件管理器" title="游戏目录" onclick={toggleFolderPanel}>
        <Icon name="folder" />
      </button>
    </div>
  </header>

  <main class="content" bind:this={contentEl}>
    {#if permBanners.main}
      <div class="perm-banner" transition:fade>
        <span class="perm-banner-text">
          未授文件权限：数据暂存私有目录，卸载会丢失。建议授权以防丢失。
        </span>
        <button class="btn btn-sm btn-primary" onclick={requestPermission}>立即授权</button>
      </div>
    {/if}

    {#key session.page}
      <div class="page-wrap" in:fly={{ x: navDir * 12, y: 4, duration: motionMs(210), easing: cubicOut }}>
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
        {:else if session.page === "rustmc"}
          <RustMcPage />
        {:else if session.page === "plugin_view"}
          <PluginPageHost />
        {/if}
      </div>
    {/key}

    <FolderPanel />
    <TaskMenu />
    <LaunchOverlay />
    <CrashModal />
    <ConfirmModal />
  </main>

  <nav class="bottom-nav" aria-label="导航栏">
    {#each bottomNav as item (item.page)}
      <button
        class="bn-item"
        class:active={session.page === item.page}
        aria-label={item.label}
        aria-current={session.page === item.page ? "page" : undefined}
        onclick={() => goNav(item.page)}
      >
        <span class="bn-indicator">
          <Icon name={item.icon} />
        </span>
        <span class="bn-label">{item.label}</span>
      </button>
    {/each}
  </nav>

  {#if IS_DEMO}
    <div class="demo-tag-shell" title="网页演示：数据为模拟，完整功能请下载客户端">演示模式</div>
  {/if}
  <div class="version-tag-shell">v{envState.meta?.version ?? "-"}</div>
</section>

<style>
  .topbar-left {
    display: flex;
    align-items: center;
    gap: 2px;
    min-width: 0;
    flex-shrink: 1;
  }
  .topbar-pad { width: 8px; flex: none; }
  .topbar-brand-icon {
    width: 26px;
    height: 26px;
    margin-left: 12px;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--bg-inset);
    color: var(--accent);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
  }
  .topbar-title {
    font-weight: 700;
    font-size: 15.5px;
    letter-spacing: 0.1px;
    margin-left: 8px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    min-width: 0;
  }
  .topbar-right {
    display: flex;
    align-items: center;
    gap: 6px;
    flex: none;
    justify-content: flex-end;
    padding-right: 10px;
  }

  /* 顶栏账号胶囊 */
  .topbar-account-pill {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    max-width: 156px;
    height: 30px;
    padding: 0 10px 0 4px;
    border-radius: 999px;
    border: var(--border-w) solid var(--border-dim);
    background: var(--bg-inset);
    color: var(--text);
    font-family: inherit;
    font-size: 12px;
    font-weight: 600;
    cursor: pointer;
    transition:
      background-color var(--motion-fast) var(--ease-out),
      border-color var(--motion-fast) var(--ease-out);
  }
  .topbar-account-pill:hover {
    background: var(--bg-hover);
    border-color: var(--border);
  }
  .topbar-account-pill.active {
    border-color: var(--accent);
    background: var(--accent-dim);
    color: var(--accent);
  }
  .topbar-avatar {
    width: 22px;
    height: 22px;
    font-size: 11px;
    border-width: 1px;
  }
  .topbar-account-name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  /* 任务胶囊 */
  .topbar-task-pill {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 32px;
    padding: 0 10px;
    border-radius: 999px;
    border: var(--border-w) solid transparent;
    background: transparent;
    color: var(--text-dim);
    cursor: pointer;
    transition:
      background-color var(--motion-fast) var(--ease-out),
      border-color var(--motion-fast) var(--ease-out),
      color var(--motion-fast) var(--ease-out);
  }
  .topbar-task-pill.is-running {
    min-width: 96px;
    border-color: var(--accent-border);
    background: var(--accent-dim);
    color: var(--accent);
  }
  .topbar-task-pill:hover { background: var(--bg-hover); color: var(--text); }
  .topbar-task-pill.is-empty {
    opacity: 0.35;
    cursor: default;
    pointer-events: none;
  }
  .topbar-task-line {
    flex: 1;
    min-width: 34px;
    height: 4px;
    border-radius: 999px;
    background: var(--bg-inset, var(--bg-hover));
    position: relative;
    overflow: hidden;
  }
  .topbar-task-line::after {
    content: "";
    position: absolute;
    inset: 0;
    width: 45%;
    border-radius: 999px;
    background: currentColor;
    animation: taskline 1.4s ease-in-out infinite;
  }
  .topbar-task-count {
    font-size: 11px;
    font-weight: 800;
    font-variant-numeric: tabular-nums;
  }
  @keyframes taskline {
    0% { transform: translateX(-100%); }
    100% { transform: translateX(250%); }
  }
  .topbar-task-pill :global(.icon) { width: 20px; height: 20px; }

  .topbar-rail-btn {
    display: flex;
    align-items: center;
    justify-content: center;
    flex: none;
    width: 36px;
    height: 36px;
    padding: 0;
    border-radius: var(--r-sm, 12px);
    border: var(--border-w) solid transparent;
    background: transparent;
    color: var(--text-dim);
    cursor: pointer;
    transition:
      background-color var(--motion-fast) var(--ease-out),
      color var(--motion-fast) var(--ease-out);
  }
  .topbar-rail-btn:hover { color: var(--text); background: var(--bg-hover); }
  .topbar-rail-btn :global(.icon) { width: 21px; height: 21px; }

  /* 底部悬浮胶囊导航（竖屏） */
  .bottom-nav {
    position: fixed;
    left: 50%;
    transform: translateX(-50%);
    bottom: calc(var(--qz-safe-bottom, env(safe-area-inset-bottom, 0px)) + 10px);
    z-index: 40;
    display: flex;
    align-items: stretch;
    width: min(560px, calc(100% - 20px));
    height: 60px;
    padding: 4px 6px;
    border-radius: 999px;
    border: var(--border-w) solid var(--border-dim);
    background: var(--bg-nav);
    box-shadow: 0 8px 28px rgba(0, 0, 0, 0.34);
    backdrop-filter: blur(18px);
    -webkit-backdrop-filter: blur(18px);
    overflow: hidden;
  }
  .content {
    padding-bottom: calc(96px + var(--qz-safe-bottom, env(safe-area-inset-bottom, 0px)));
  }
  .bn-item {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 2px;
    min-width: 0;
    padding: 2px;
    border: none;
    border-radius: 999px;
    background: transparent;
    color: var(--text-faint);
    font-family: inherit;
    font-size: 10.5px;
    font-weight: 600;
    cursor: pointer;
    transition: color var(--motion-nav) var(--ease-standard);
  }
  .bn-indicator {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 38px;
    height: 26px;
    border-radius: 999px;
    transition:
      background-color var(--motion-nav) var(--ease-standard),
      transform var(--motion-fast) var(--ease-out);
  }
  .bn-item :global(.icon) { width: 19px; height: 19px; flex: none; }
  .bn-label {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    max-width: 100%;
    line-height: 1.15;
  }
  .bn-item:hover { color: var(--text); }
  .bn-item:hover .bn-indicator { background: var(--bg-hover); }
  .bn-item.active { color: var(--accent); font-weight: 700; }
  .bn-item:active .bn-indicator {
    transform: scale(0.9);
  }
  .bn-item.active .bn-indicator {
    background: var(--accent-dim);
    transform: translateY(-1px) scale(1.04);
    transition:
      background-color var(--motion-nav) var(--ease-standard),
      transform var(--motion-nav) var(--ease-emphasized);
  }
  .topbar-rail-btn:active,
  .topbar-account-pill:active,
  .topbar-task-pill:active {
    transform: scale(0.94);
  }

  @media (max-height: 620px) and (orientation: portrait) {
    .bottom-nav {
      height: 54px;
      bottom: calc(var(--qz-safe-bottom, env(safe-area-inset-bottom, 0px)) + 6px);
    }
    .bn-indicator { width: 34px; height: 22px; }
    .bn-item { font-size: 9.5px; }
    .bn-item :global(.icon) { width: 17px; height: 17px; }
  }

  @media (max-width: 560px) {
    .topbar-account-name { display: none; }
    .topbar-account-pill { padding: 3px; width: 30px; justify-content: center; }
    .topbar-task-pill.is-running { min-width: 68px; padding: 0 8px; }
    .topbar-task-pill :global(.icon) { width: 18px; height: 18px; }
    .topbar-right { gap: 4px; padding-right: 8px; }
    .topbar-title { margin-left: 10px; min-width: 0; flex: 0 1 auto; }
    .topbar-pad { width: 4px; }
    .topbar-rail-btn { width: 32px; height: 32px; }
    .topbar-rail-btn :global(.icon) { width: 19px; height: 19px; }
  }

  /* 横屏左侧悬浮胶囊 Rail */
  @media (orientation: landscape) {
    .app-shell {
      display: grid;
      grid-template-columns: var(--qz-safe-left, 0px) 72px minmax(0, 1fr);
      grid-template-rows: auto minmax(0, 1fr);
    }
    .topbar { grid-column: 1 / -1; grid-row: 1; }
    .content {
      grid-column: 3;
      grid-row: 2;
      min-width: 0;
      padding-bottom: 16px;
    }
    .bottom-nav {
      position: static;
      transform: none;
      grid-column: 2;
      grid-row: 2;
      align-self: start;
      justify-self: center;
      margin-top: 10px;
      width: 60px;
      height: auto;
      max-height: calc(100% - 20px);
      flex-direction: column;
      align-items: stretch;
      gap: 2px;
      padding: 8px 4px;
      border-radius: 28px;
      overflow-y: auto;
    }
    .bn-item {
      flex: none;
      padding: 4px 2px;
      gap: 2px;
      font-size: 9.5px;
      border-radius: 16px;
    }
    .bn-indicator { width: 42px; height: 26px; }
    .bn-item :global(.icon) { width: 18px; height: 18px; }
  }

  .demo-tag-shell,
  .version-tag-shell {
    position: fixed;
    right: 10px;
    top: calc(48px + var(--qz-safe-top, env(safe-area-inset-top, 0px)));
    font-size: 10px;
    font-family: var(--font-body);
    color: var(--text-faint);
    opacity: 0.6;
    pointer-events: none;
    z-index: 5;
    line-height: 1.2;
  }
</style>
