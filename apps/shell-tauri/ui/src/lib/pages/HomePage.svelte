<script lang="ts">
  import { fade } from "svelte/transition";
  import Icon from "../components/Icon.svelte";
  import ProgressCard from "../components/ProgressCard.svelte";
  import {
    copyExitDetail,
    downloadState,
    launch,
    launchState,
    clearConsole,
    rtState,
    stopGame,
    versionsState,
    envState,
    instancesState,
    session,
    showPage,
    isSelectedInstalled,
    refreshAssetsStatus,
  } from "../store.svelte";
  import { avatarLetter, avatarStyle } from "../format";

  /* 主页 = ZL2 LauncherScreen 1:1 操作架构：
     「操作菜单」浮层（账号条 → 当前版本区 → 悬浮启动按钮）+ 可切换停泊侧
     （左右拖拽等价物 = 停泊切换钮，localStorage 持久化）；
     版本区点按进版本管理，长按弹出 ZL2 同款「版本快切列表」。 */

  const selected = $derived(versionsState.selected);
  /* ZL2 主屏 = 当前实例卡：选中实例时展示实例名 + 版本·加载器徽标 */
  const curInst = $derived(
    (instancesState.list ?? []).find((i) => i.id === instancesState.selectedId) ?? null,
  );
  const installedBadge = $derived(
    !selected
      ? { text: "未选择版本", cls: "dim" }
      : isSelectedInstalled()
        ? { text: "已安装", cls: "ok" }
        : { text: "未安装，可在下载页获取", cls: "warn" },
  );

  /* 停泊侧（ZL2 ActionMenuSide Start/End 同款语义，持久化） */
  type Side = "left" | "right";
  let side = $state<Side>(
    (window.localStorage.getItem("quartz.actionSide") as Side) || "left",
  );
  function flipSide() {
    const next: Side = side === "left" ? "right" : "left";
    side = next;
    window.localStorage.setItem("quartz.actionSide", next);
  }

  /* 长按版本区 → 版本快切列表（ZL2 长按弹出版本列表 1:1） */
  let quickSwitch = $state(false);
  let pressTimer: number | undefined;
  function pressStart() {
    pressTimer = window.setTimeout(() => {
      quickSwitch = true;
    }, 480);
  }
  function pressEnd() {
    window.clearTimeout(pressTimer);
  }

  function onVersionChange(e: Event) {
    versionsState.selected = (e.target as HTMLSelectElement).value;
    window.localStorage.setItem("quartz.selectedVersion", versionsState.selected);
    refreshAssetsStatus();
  }

  const consoleBox: { box: HTMLDivElement | null } = { box: null };
  $effect(() => {
    if (consoleBox.box) consoleBox.box.scrollTop = consoleBox.box.scrollHeight;
  });
</script>

<section class="page">
  <div class="page-head rise" style="--i:0">
    <h2>主页</h2>
    <p class="page-sub">操作菜单 + 一键启动（ZalithLauncher2 主屏同款操作架构）</p>
  </div>

  <!-- 操作菜单浮层（停泊侧可切换） -->
  <div class="action-row rise" style="--i:1" class:side-right={side === "right"}>
    <div class="card panel action-menu">
      <div class="action-dock">
        <button class="btn btn-sm btn-ghost" aria-label="切换停泊侧" onclick={flipSide}>
          {side === "left" ? "停泊：左" : "停泊：右"}
        </button>
      </div>
      <!-- 账号条：点击进账号管理（ZL2 同款） -->
      <button
        class="action-account"
        onclick={() => showPage("accounts")}
      >
        <span
          class="avatar avatar-sm"
          style={session.account ? avatarStyle(session.account.uuid) : ""}
        >
          {session.account ? avatarLetter(session.account.username) : "?"}
        </span>
        <span class="action-account-name">{session.account?.username ?? "未登录"}</span>
        <span class="badge badge-dim">{session.account?.kind ?? "offline"}</span>
        <Icon name="arrow" />
      </button>
      <!-- 当前版本区：点按进版本管理；长按 = 版本快切列表 -->
      <button
        class="action-version"
        onclick={() => showPage("versions")}
        onpointerdown={pressStart}
        onpointerup={pressEnd}
        onpointerleave={pressEnd}
        oncontextmenu={(e) => e.preventDefault()}
      >
        <span class="field-label">{curInst ? "当前实例（长按快切）" : "当前版本（长按快切）"}</span>
        <span class="action-version-name">{curInst ? curInst.name : (selected || "未选择")}</span>
        {#if curInst}
          <span class="badge badge-ok">{curInst.mcVersion} · {curInst.loaderDesc}</span>
        {:else}
          <span class="badge badge-{installedBadge.cls}">{installedBadge.text}</span>
        {/if}
      </button>
      <!-- 悬浮启动按钮（ZL2 同款一键启动） -->
      <button class="btn-launch" onclick={launch}>
        <Icon name="play" size="lg" />
        <span>启动游戏</span>
      </button>
      <div class="hero-meta">
        <span class="badge badge-{envState.runtimeBadge.cls}">{envState.runtimeBadge.text}</span>
        <button class="btn btn-sm btn-ghost" onclick={() => showPage("download")}>
          获取更多版本 / 内容
        </button>
      </div>
      <p class="hint">
        启动编排（ZL2 GameLaunchFlow 同款）：账号校验 → 模组扫描 → 缺失资源自动补齐 → 启动
      </p>
    </div>

    <!-- 版本快切弹层（长按触发） -->
    {#if quickSwitch}
      <button class="quick-scrim" aria-label="关闭快切" onclick={() => (quickSwitch = false)}></button>
      <div class="card panel quick-panel" transition:fade={{ duration: 140 }}>
        <div class="card-title-row">
          <Icon name="grid" />
          <h3>切换版本</h3>
          <span class="title-spacer"></span>
          <button class="btn btn-sm btn-ghost" onclick={() => (quickSwitch = false)}>关闭</button>
        </div>
        {#if (instancesState.list ?? []).length}
          <select
            value={instancesState.selectedId ?? ""}
            onchange={(e) => (instancesState.selectedId = (e.target as HTMLSelectElement).value || null)}
            style="width:100%"
          >
            <option value="">全局 .minecraft（不选实例）</option>
            {#each instancesState.list as inst (inst.id)}
              <option value={inst.id}>{inst.name} · {inst.mcVersion} · {inst.loaderDesc}</option>
            {/each}
          </select>
        {/if}
        <select value={selected} onchange={onVersionChange} style="width:100%">
          {#each versionsState.installed as iv (iv)}
            <option value={iv}>{iv}</option>
          {/each}
          {#if selected && !versionsState.installed.includes(selected)}
            <option value={selected}>{selected}（未安装）</option>
          {/if}
        </select>
        <button class="btn btn-sm btn-primary" style="margin-top:10px" onclick={() => { quickSwitch = false; showPage("versions"); }}>
          前往版本管理
        </button>
      </div>
    {/if}
  </div>

  <!-- 游戏下载进度（home/dl 共享状态） -->
  <ProgressCard
    title="下载任务"
    stage={downloadState.stage}
    percent={downloadState.percent}
    current={downloadState.current}
    total={downloadState.total}
    file={downloadState.file}
    visible={downloadState.visible}
    status={downloadState.status}
  />

  <!-- Bento：控制台 + 游戏目录 -->
  <div class="bento">
    <div class="card panel console-card rise" style="--i:2">
      <div class="card-title-row">
        <Icon name="console" />
        <h3>启动控制台</h3>
        <span class="badge badge-{launchState.badgeCls}">{launchState.badgeText}</span>
        <span class="title-spacer"></span>
        {#if launchState.stopVisible}
          <button class="btn btn-sm btn-danger" onclick={stopGame}>停止游戏</button>
        {/if}
        <button class="btn btn-sm btn-ghost" onclick={clearConsole}>清屏</button>
      </div>
      <div class="console-box" bind:this={consoleBox.box}>
        {#each launchState.lines as l}
          <div class="console-line {l.source === 'stderr' ? 'err' : l.source === 'quartz' ? 'sys' : l.source === 'dim' ? 'dim' : ''}">{l.line}</div>
        {/each}
      </div>
      {#if launchState.exitText !== null}
        <div class="exit-detail" transition:fade>
          <div class="exit-detail-head">
            <span class="exit-detail-title">游戏退出详情（含日志尾部）</span>
            <button class="btn btn-sm btn-ghost" onclick={copyExitDetail}>复制</button>
            <button class="btn btn-sm btn-ghost" onclick={() => (launchState.exitText = null)}>关闭</button>
          </div>
          <pre class="exit-detail-text">{launchState.exitText}</pre>
        </div>
      {/if}
      <ProgressCard
        title="Java 运行时"
        stage={rtState.stage}
        percent={rtState.percent}
        current={rtState.current}
        total={rtState.total}
        file={rtState.file}
        visible={rtState.visible}
        status={null}
      />
    </div>

    <div class="card panel rise" style="--i:3">
      <div class="card-title-row">
        <Icon name="folder" />
        <h3>游戏目录</h3>
        <span class="badge badge-{envState.storageBadge.cls}">{envState.storageBadge.text}</span>
      </div>
      <code class="path-line">{envState.gameDir}</code>
      <p class="hint">标准 .minecraft 布局：versions / libraries / assets / saves / mods / resourcepacks / config / logs</p>
    </div>
  </div>
</section>

<style>
  /* 操作菜单行：停泊侧切换（宽屏左右互换；窄屏自然堆叠） */
  .action-row {
    display: flex;
    align-items: flex-start;
    gap: 14px;
    position: relative;
  }
  .action-row.side-right {
    flex-direction: row-reverse;
  }
  .action-row > .action-menu {
    flex: 1;
    min-width: 0;
  }
  @media (max-width: 720px) {
    .action-row,
    .action-row.side-right {
      flex-direction: column;
    }
  }
  .action-dock {
    display: flex;
    justify-content: flex-end;
    margin-bottom: 4px;
  }
  .action-account {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    padding: 10px 12px;
    border-radius: var(--r-md, 12px);
    border: var(--border-w) solid var(--border);
    background: var(--bg-inset);
    color: var(--text);
    cursor: pointer;
  }
  .action-account-name {
    flex: 1;
    text-align: left;
    font-weight: 700;
  }
  .action-version {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 6px;
    width: 100%;
    padding: 12px;
    margin-top: 10px;
    border-radius: var(--r-md, 12px);
    border: var(--border-w) solid var(--border);
    background: var(--bg-inset);
    color: var(--text);
    cursor: pointer;
    user-select: none;
    -webkit-user-select: none;
    touch-action: manipulation;
  }
  .action-version-name {
    font-size: 22px;
    font-weight: 800;
    letter-spacing: 0.2px;
  }
  /* 版本快切弹层 */
  .quick-scrim {
    position: fixed;
    inset: 0;
    background: rgba(0, 0, 0, 0.32);
    border: 0;
    z-index: 60;
  }
  .quick-panel {
    position: fixed;
    left: 50%;
    top: 38%;
    transform: translateX(-50%);
    width: min(360px, 92vw);
    z-index: 61;
    padding: 16px;
  }
</style>
