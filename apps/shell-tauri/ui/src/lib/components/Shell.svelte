<script lang="ts">
  import { fade } from "svelte/transition";
  import Icon from "./Icon.svelte";
  import ThemeDots from "./ThemeDots.svelte";
  import TaskMenu from "./TaskMenu.svelte";
  import { showPage, session, permBanners, requestPermission, envState, toggleTaskMenu, taskState, refreshTasks } from "../store.svelte";
  import { avatarLetter, avatarStyle } from "../format";
  import { IS_DEMO } from "../demo";
  import HomePage from "../pages/HomePage.svelte";
  import VersionsPage from "../pages/VersionsPage.svelte";
  import DownloadPage from "../pages/DownloadPage.svelte";
  import AccountsPage from "../pages/AccountsPage.svelte";
  import SettingsPage from "../pages/SettingsPage.svelte";
  import LogsPage from "../pages/LogsPage.svelte";
  import MultiplayerPage from "../pages/MultiplayerPage.svelte";

  /* 操作架构 1:1 对齐 ZalithLauncher2 NormalNavKey 屏幕树：
     主页 / 账号管理 / 版本管理 / 下载 / 设置 / 多人联机 / 日志查看。
     （联机与日志在 ZL2 位于顶栏 Rail；宽屏侧栏直达、窄屏收进顶栏入口） */
  const nav = [
    { page: "home", label: "主页", icon: "home" },
    { page: "versions", label: "版本管理", icon: "grid" },
    { page: "download", label: "下载", icon: "download" },
    { page: "accounts", label: "账号管理", icon: "user" },
    { page: "settings", label: "设置", icon: "settings" },
  ] as const;

  const railNav = [
    { page: "logs", label: "日志查看", icon: "file" },
    { page: "multiplayer", label: "多人联机", icon: "cube" },
  ] as const;

  const bottomNav = [
    { page: "home", label: "主页", icon: "home" },
    { page: "versions", label: "版本", icon: "grid" },
    { page: "download", label: "下载", icon: "download" },
    { page: "accounts", label: "账号", icon: "user" },
    { page: "settings", label: "设置", icon: "settings" },
  ] as const;

  function avatarBg(): string {
    return session.account ? avatarStyle(session.account.uuid) : "";
  }

  function goRail(page: "logs" | "multiplayer") {
    showPage(page);
    void refreshTasks();
  }
</script>

<section class="screen app-shell">
  <!-- 侧栏（宽屏）：主页级页 + ZL2 顶栏 Rail 项（日志/联机/任务菜单） -->
  <aside class="sidebar">
    <div class="brand">
      <div class="logo logo-sm">Q</div>
      <div class="brand-name">Quartz</div>
    </div>
    <nav class="nav" id="nav">
      {#each nav as item (item.page)}
        <button
          class="nav-item"
          class:active={session.page === item.page}
          onclick={() => showPage(item.page)}
        >
          <Icon name={item.icon} />
          <span>{item.label}</span>
        </button>
      {/each}
      <div class="nav-divider"></div>
      {#each railNav as item (item.page)}
        <button
          class="nav-item"
          class:active={session.page === item.page}
          onclick={() => goRail(item.page)}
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
      <div class="mini-account">
        <span class="avatar avatar-sm" style={avatarBg()}>
          {session.account ? avatarLetter(session.account.username) : "?"}
        </span>
        <span class="mini-name">{session.account?.username ?? "未登录"}</span>
      </div>
      <div class="version-tag">v{envState.meta?.version ?? "-"}</div>
      {#if IS_DEMO}
        <div class="demo-tag" title="网页演示：数据为模拟，完整功能请下载 APK">演示模式</div>
      {/if}
    </div>
  </aside>

  <!-- 顶栏（窄屏）：ZL2 MainScreen 顶栏同构 —— 任务菜单 / 日志 / 联机入口 -->
  <header class="topbar">
    <div class="brand small">
      <div class="logo logo-sm">Q</div>
      <div class="brand-name">Quartz</div>
    </div>
    <button
      id="topbar-account"
      class="mini-account topbar-account-btn"
      onclick={() => showPage("accounts")}
    >
      <span class="avatar avatar-sm" style={avatarBg()}>
        {session.account ? avatarLetter(session.account.username) : "?"}
      </span>
      <span class="mini-name">{session.account?.username ?? "未登录"}</span>
    </button>
    <button class="topbar-rail-btn" aria-label="任务菜单" onclick={toggleTaskMenu}>
      <Icon name="download" />
      {#if taskState.list.some((f) => !f.done)}<span class="task-dot"></span>{/if}
    </button>
    <button class="topbar-rail-btn" aria-label="日志查看" onclick={() => goRail("logs")}>
      <Icon name="file" />
    </button>
    <ThemeDots />
    {#if IS_DEMO}
      <span class="demo-tag" title="网页演示：数据为模拟，完整功能请下载 APK">演示</span>
    {/if}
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

  <!-- 底部导航（窄屏玻璃条）：ZL2 一级页同构 -->
  <nav class="bottom-nav" id="bottom-nav">
    {#each bottomNav as item (item.page)}
      <button
        class="nav-item"
        class:active={session.page === item.page}
        onclick={() => showPage(item.page)}
      >
        <Icon name={item.icon} />
        <span>{item.label}</span>
      </button>
    {/each}
  </nav>

  <TaskMenu />
</section>
