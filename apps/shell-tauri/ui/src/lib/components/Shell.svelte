<script lang="ts">
  import { fade } from "svelte/transition";
  import Icon from "./Icon.svelte";
  import TaskMenu from "./TaskMenu.svelte";
  import LaunchOverlay from "./LaunchOverlay.svelte";
  import FolderPanel from "./FolderPanel.svelte";
  import { showPage, session, permBanners, requestPermission, envState, toggleTaskMenu, taskState, refreshTasks, toggleFolderPanel } from "../store.svelte";
  import { IS_DEMO } from "../demo";
  import HomePage from "../pages/HomePage.svelte";
  import VersionsPage from "../pages/VersionsPage.svelte";
  import DownloadPage from "../pages/DownloadPage.svelte";
  import AccountsPage from "../pages/AccountsPage.svelte";
  import SettingsPage from "../pages/SettingsPage.svelte";
  import LogsPage from "../pages/LogsPage.svelte";
  import MultiplayerPage from "../pages/MultiplayerPage.svelte";
  /* v0.2.58 新增：Horizon 26.3 Rust 原生 Minecraft 页（无 JVM 引擎，WebGPU 渲染） */
  import RustMcPage from "../pages/RustMcPage.svelte";

  /* 外壳 = 顶栏 + 内容区 + 底栏（2026-11-29 用户裁定恢复底栏）：
     - 底栏 6 项：主页 / 版本 / 下载 / 联机 / 日志 / 设置（导航图标全部下沉底栏，
       顶栏不再堆导航项）；
     - 顶栏 = 参照实现 MainScreen TopBar 同构（40px）：非主页时 [12dp][返回][主页]
       IconButton + 标题「父 - 子」两段拼接 ‖ 任务胶囊 120dp（展开中或任务运行时
       隐藏 = 参照实现 AnimatedVisibility 同款）+ 文件夹 IconButton；
     - 账号走主页操作菜单账号条（参照实现 同款路径）。 */
  const bottomNav = [
    { page: "home", label: "主页", icon: "home" },
    { page: "versions", label: "版本", icon: "grid" },
    { page: "download", label: "下载", icon: "download" },
    { page: "multiplayer", label: "联机", icon: "cube" },
    /* v0.2.58 新增 Rust MC 导航项（Icon.svelte 无 cpu/chip，按裁定复用 grid） */
    { page: "rustmc", label: "Rust MC", icon: "grid" },
    { page: "logs", label: "日志", icon: "file" },
    { page: "settings", label: "设置", icon: "settings" },
  ] as const;

  /* 父标题（参照实现 values-zh-rCN 同款：管理版本/下载/设置/多人联机） */
  const parentTitles: Record<string, string> = {
    home: "Quartz",
    versions: "管理版本",
    download: "下载",
    accounts: "账号列表",
    settings: "设置",
    logs: "日志查看",
    multiplayer: "多人联机",
    rustmc: "Rust MC",
  };

  const titleText = $derived.by(() => {
    if (session.page === "home") return "Quartz";
    const parent = parentTitles[session.page] ?? "Quartz";
    return session.subTitle ? `${parent} - ${session.subTitle}` : parent;
  });

  function goNav(page: string) {
    if (session.page === page) return;
    showPage(page as never);
    if (page === "multiplayer" || page === "logs") void refreshTasks();
  }

  function goHome() {
    showPage("home");
  }

  function goBack() {
    if (session.page !== "home") goHome();
  }

  /* 切页滚动复位：.content 是常驻滚动容器，不随 {#key} 重建 ——
     残留上一页 scrollTop 会把新页标题滚没（参照实现 切屏永远从顶开始） */
  let contentEl = $state<HTMLElement | null>(null);
  $effect(() => {
    void session.page;
    contentEl?.scrollTo({ top: 0 });
  });
</script>

<section class="screen app-shell">
  <!-- TopBar：参照实现 MainScreen.kt 同构（40px 高，全宽；导航项已下沉底栏） -->
  <header class="topbar">
    <div class="topbar-left">
      {#if session.page !== "home"}
        <span class="topbar-pad"></span>
        <button class="topbar-rail-btn" aria-label="返回" onclick={goBack}>
          <Icon name="arrow-back" />
        </button>
        <button class="topbar-rail-btn" aria-label="回到主页" onclick={goHome}>
          <Icon name="home" />
        </button>
      {/if}
      <span class="topbar-title">{titleText}</span>
    </div>
    <div class="topbar-right">
      <!-- 任务胶囊：菜单展开时隐藏；无任务时灰置，有任务时始终可点。
           旧条件把 taskRunning 也隐藏了，用户下载 MC 时反而看不到任务入口。 -->
      {#if !taskState.open}
        <button
          class="topbar-task-pill"
          class:is-empty={taskState.list.length === 0}
          aria-label="任务菜单"
          aria-disabled={taskState.list.length === 0}
          onclick={toggleTaskMenu}
        >
          <span class="topbar-task-line"></span>
          <Icon name="assignment" />
        </button>
      {/if}
      <button class="topbar-rail-btn" aria-label="文件管理器" onclick={toggleFolderPanel}>
        <Icon name="folder" />
      </button>
    </div>
  </header>

  <!-- Box(weight 1)：内容 + 任务侧板 / 文件夹面板（均为覆盖层） -->
  <main class="content" bind:this={contentEl}>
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
        {:else if session.page === "rustmc"}
          <RustMcPage />
        {/if}
      </div>
    {/key}

    <FolderPanel />
    <TaskMenu />
    <LaunchOverlay />
  </main>

  <!-- 主导航 6 项（横屏=左侧 Rail，竖屏=底部导航）：主页/版本/下载/联机/日志/设置 -->
  <nav class="bottom-nav" aria-label="导航栏">
    {#each bottomNav as item (item.page)}
      <button
        class="bn-item"
        class:active={session.page === item.page}
        aria-label={item.label}
        onclick={() => goNav(item.page)}
      >
        <Icon name={item.icon} />
        <span>{item.label}</span>
      </button>
    {/each}
  </nav>

  {#if IS_DEMO}
    <div class="demo-tag-shell" title="网页演示：数据为模拟，完整功能请下载 APK">演示模式</div>
  {/if}
  <div class="version-tag-shell">v{envState.meta?.version ?? "-"}</div>
</section>

<style>
  .topbar-left {
    display: flex;
    align-items: center;
    gap: 0;
    min-width: 0;
    flex-shrink: 1;
  }
  .topbar-pad { width: 12px; flex: none; }
  .topbar-title {
    font-weight: 500;
    font-size: 16px;
    letter-spacing: 0.1px;
    margin-left: 16px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    min-width: 0;
  }
  .topbar-right {
    display: flex;
    align-items: center;
    gap: 8px;
    flex: none;
    justify-content: flex-end;
    padding-right: 12px;
  }
  /* 任务胶囊（参照实现：120dp 宽，进度条 + assignment 22dp 图标） */
  .topbar-task-pill {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 120px;
    flex: none;
    padding: 8px 10px;
    border-radius: var(--r-lg, 16px);
    border: var(--border-w) solid transparent;
    background: transparent;
    color: var(--text-dim);
    cursor: pointer;
  }
  .topbar-task-pill:hover { background: var(--bg-hover); color: var(--text); }
  .topbar-task-pill.is-empty {
    opacity: 0.35;
    cursor: default;
    pointer-events: none;
  }
  .topbar-task-line {
    flex: 1;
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
    width: 40%;
    border-radius: 999px;
    background: currentColor;
    opacity: 0.55;
    animation: taskline 1.6s ease-in-out infinite;
  }
  @keyframes taskline {
    0% { transform: translateX(-100%); }
    100% { transform: translateX(260%); }
  }
  .topbar-task-pill :global(.icon) { width: 22px; height: 22px; }
  /* 返回/主页/文件夹 = 参照实现 IconButton（40x40 命中区、24dp 图标） */
  .topbar-rail-btn {
    display: flex;
    align-items: center;
    justify-content: center;
    flex: none;
    width: 40px;
    height: 40px;
    padding: 0;
    border-radius: var(--r-md, 12px);
    border: var(--border-w) solid transparent;
    background: transparent;
    color: var(--text-dim);
    cursor: pointer;
  }
  .topbar-rail-btn:hover { color: var(--text); background: var(--bg-hover); }
  .topbar-rail-btn :global(.icon) { width: 24px; height: 24px; }

  /* 底部导航 v0.2.42 胶囊悬浮化（用户裁定「底栏和侧栏改成胶囊悬浮」）：
     竖屏 = 底部居中悬浮胶囊（fixed + 全圆角 + 毛玻璃 + 投影，手势条外推）；
     横屏 = 左侧悬浮胶囊列（grid 列内 margin + 全圆角）。内容区让位：竖屏下
     .content 底部预留胶囊高度，横屏恢复常规 padding。 */
  .bottom-nav {
    position: fixed;
    left: 50%;
    transform: translateX(-50%);
    bottom: calc(var(--qz-safe-bottom, env(safe-area-inset-bottom, 0px)) + 10px);
    z-index: 40;
    display: flex;
    align-items: stretch;
    width: min(520px, calc(100% - 24px));
    height: 56px;
    border-radius: 999px;
    border: var(--border-w) solid var(--border-dim);
    background: var(--bg-nav);
    box-shadow: 0 8px 28px rgba(0, 0, 0, 0.4);
    backdrop-filter: blur(16px);
    -webkit-backdrop-filter: blur(16px);
    overflow: hidden;
    padding-bottom: 0;
  }
  /* 内容区让位（竖屏胶囊悬浮后不遮内容尾） */
  .content {
    padding-bottom: calc(76px + var(--qz-safe-bottom, env(safe-area-inset-bottom, 0px)));
  }
  .bn-item {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 3px;
    min-width: 0;
    padding: 4px 2px;
    border: none;
    background: transparent;
    color: var(--text-faint);
    font-family: inherit;
    font-size: 10.5px;
    font-weight: 600;
    cursor: pointer;
  }
  .bn-item :global(.icon) { width: 20px; height: 20px; flex: none; }
  .bn-item:hover { color: var(--text); }
  .bn-item.active { color: var(--accent); font-weight: 700; }
  .bn-item.active :global(.icon) { transform: translateY(-1px) scale(1.08); }
  /* 矮竖屏：胶囊收紧 */
  @media (max-height: 480px) and (orientation: portrait) {
    .bottom-nav { height: 50px; }
    .bn-item { gap: 2px; font-size: 10px; }
    .bn-item :global(.icon) { width: 18px; height: 18px; }
  }
  /* 极窄兜底（网页演示缩窗；APK 横屏锁定不至此）：任务胶囊让位、标题收缩 */
  @media (max-width: 560px) {
    /* 手机竖屏必须保留任务入口：旧版直接 display:none，用户下载 MC 时
       看不到任何任务菜单按钮（本次「任务菜单空」投诉的直接原因之一）。 */
    .topbar-task-pill { width: 84px; padding: 6px 8px; gap: 6px; }
    .topbar-task-pill :global(.icon) { width: 18px; height: 18px; }
    .topbar-right { gap: 4px; padding-right: 8px; }
    .topbar-title { margin-left: 10px; min-width: 0; flex: 0 1 auto; }
    .topbar-pad { width: 8px; }
    .topbar-rail-btn { width: 34px; height: 34px; }
    .topbar-rail-btn :global(.icon) { width: 20px; height: 20px; }
  }
  /* 横屏一律左侧 Rail（v0.2.37 用户裁定「横屏必须侧栏」：v0.2.36 只在矮横屏
     ≤420px 高生效，iPad 横屏（1024x768/1366x1024 等高视口）仍底栏被用户实测
     否决）：外壳转 grid，6 个导航项原地变左侧 Rail（M3 NavigationRail 同构：
     窄列 + 图标叠小标签），纵向空间全数还给内容；orientation:landscape 覆盖
     手机横屏（矮视口）与平板/桌面横窗（高视口）全部形态；竖屏仍是底部导航。
     DOM 不动、纯布局切换。v0.2.42：Rail 悬浮胶囊列（全圆角 + 毛玻璃 + 投影）。 */
  @media (orientation: landscape) {
    .app-shell {
      display: grid;
      /* 第一列 = 安全区（挖孔在侧缘时不压 Rail 图标；桌面/无缺口 = 0） */
      grid-template-columns: var(--qz-safe-left, 0px) 64px minmax(0, 1fr);
      grid-template-rows: auto minmax(0, 1fr);
    }
    .topbar { grid-column: 1 / -1; grid-row: 1; }
    .content {
      grid-column: 3; grid-row: 2;
      min-width: 0;
      padding-bottom: 16px;
    }
    .bottom-nav {
      position: static;
      transform: none;
      grid-column: 2; grid-row: 2;
      align-self: start;
      justify-self: center;
      margin-top: 10px;
      width: 56px;
      height: auto;
      flex-direction: column;
      align-items: stretch;
      padding: 6px 0;
      border-radius: 999px;
      overflow-y: auto;
    }
    .bn-item { padding: 6px 2px; gap: 2px; font-size: 9.5px; }
    .bn-item :global(.icon) { width: 18px; height: 18px; }
  }

  /* 演示 / 版本角标（低调放角落） */
  .demo-tag-shell,
  .version-tag-shell {
    position: fixed;
    right: 10px;
    top: 44px;
    font-size: 10px;
    font-family: var(--font-body);
    color: var(--text-faint);
    opacity: 0.6;
    pointer-events: none;
    z-index: 5;
    line-height: 1.2;
  }
</style>
