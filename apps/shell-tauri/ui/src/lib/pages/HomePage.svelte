<script lang="ts">
  import { fade } from "svelte/transition";
  import Icon from "../components/Icon.svelte";
  import {
    launch,
    launchInstanceId,
    envState,
    rtState,
    refreshRuntimeBadge,
    versionsState,
    instancesState,
    session,
    showPage,
    navigateToDownload,
  } from "../store.svelte";
  import { avatarLetter, avatarStyle } from "../format";

  /* 主页 = 参照实现 LauncherScreen 1:1（源码对照）：
     Row[ 内容区 HomeGrid 用户卡片网格 (weight 7) | 操作菜单卡 (weight 3，停泊侧可换) ]。
     HomeGrid：版本卡片（图标+名称+MC 版本·加载器信息行+描述+启动按钮，可移除、持久化）
       + 服务器卡片（地址+快速联机，参照实现 ServerCard 同位）。
     操作菜单卡（ActionMenuContent）：皮肤模型区（原生层能力占位）→ 账号条（点击进账号管理）
       → 版本行（版本图标块 → 版本设置；版本名/摘要 点按进版本管理、长按弹 参照实现 同款
       VersionListMenu 锚定快切菜单：每项 = 版本信息 + 直接启动按钮，点击项 = 切换当前版本）
       + 启动图标按钮。无版本时显示「暂无版本」+ 右箭头 → 版本管理安装。 */

  const selected = $derived(versionsState.selected);
  const curInst = $derived(
    (instancesState.list ?? []).find((i) => i.id === launchInstanceId(selected)) ?? null,
  );

  /* ---- HomeGrid：版本卡片（参照实现 VersionCardContent 同构） ---- */
  type GridCard =
    | { kind: "version"; id: string; instId: string | null }
    | { kind: "server"; id: string; address: string; note: string };

  const gridCards = $state<GridCard[]>(
    JSON.parse(
      window.localStorage.getItem("quartz.homeGrid") ?? "null",
    ) as GridCard[] | null ?? [],
  );
  /* 默认卡片：首次进入时为每个实例生成一张版本卡（参照实现 VersionCardManager 默认同款） */
  function ensureDefaultCards() {
    const insts = instancesState.list ?? [];
    for (const inst of insts) {
      const id = `version:${inst.id}`;
      if (!gridCards.some((c) => c.id === id)) {
        gridCards.push({ kind: "version", id, instId: inst.id });
      }
    }
    if (!gridCards.some((c) => c.id === "server:default")) {
      gridCards.push({ kind: "server", id: "server:default", address: "", note: "快速联机卡" });
    }
    persistGrid();
  }
  function persistGrid() {
    window.localStorage.setItem("quartz.homeGrid", JSON.stringify(gridCards));
  }
  function removeCard(id: string) {
    const i = gridCards.findIndex((c) => c.id === id);
    if (i >= 0) gridCards.splice(i, 1);
    persistGrid();
  }
  $effect(() => {
    void instancesState.list;
    ensureDefaultCards();
  });

  $effect(() => {
    if (envState.meta?.nativeControls) void refreshRuntimeBadge();
  });
  function launchInstance(instId: string | null) {
    if (instId) {
      instancesState.selectedId = instId;
      const inst = instancesState.list.find(i => i.id === instId);
      if (envState.meta?.nativeControls && inst) pickVersion(inst.mcVersion);
    }
    void launch();
  }
  /* v0.2.38：服务器卡快速联机 = 真实 --quickPlayServer 启动（MC 1.20+ / 26.x，
     壳层门控；版本过老时后端报错 toast 提示）。不再 alert 占位。 */
  function openServerCardQuickPlay(address: string) {
    void launch(address);
  }

  /* ---- 停泊侧（参照实现 ActionMenuSide START/END 同款语义，持久化） ---- */
  type Side = "left" | "right";
  let side = $state<Side>(
    (window.localStorage.getItem("quartz.actionSide") as Side) || "left",
  );
  function flipSide() {
    const next: Side = side === "left" ? "right" : "left";
    side = next;
    window.localStorage.setItem("quartz.actionSide", next);
  }

  /* ---- 长按版本区 → VersionListMenu（参照实现 锚定下拉：上方弹出，每项带直接启动） ---- */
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
  function pickVersion(id: string) {
    versionsState.selected = id;
    window.localStorage.setItem("quartz.selectedVersion", id);
    quickSwitch = false;
  }
  function launchVersionFrom(id: string) {
    versionsState.selected = id;
    window.localStorage.setItem("quartz.selectedVersion", id);
    quickSwitch = false;
    void launch();
  }
</script>

<div class="classic-home">
  <!-- 内容区：HomeGrid 用户卡片网格 -->
  <div class="home-grid-area">
    <div class="home-grid">
      {#each gridCards as card (card.id)}
        {#if card.kind === "version"}
          {@const inst = (instancesState.list ?? []).find((i) => i.id === card.instId)}
            {#if inst}
              <div class="card panel home-card">
                <button class="home-card-close" aria-label="移除卡片" onclick={() => removeCard(card.id)}>×</button>
                <div class="home-card-head">
                  <span class="home-card-icon">{inst.name.slice(0, 1).toUpperCase()}</span>
                  <div class="home-card-title">
                    <span class="home-card-name">{inst.name}</span>
                    <span class="home-card-info">{inst.mcVersion} · {inst.loaderDesc}</span>
                  </div>
                </div>
                {#if inst.javaMajor || inst.memoryMb}
                  <p class="home-card-desc">{envState.meta?.nativeControls ? "实例配置 " : ""}Java {inst.javaMajor} · 内存 {inst.memoryMb}MB{inst.renderer ? ` · 渲染层 ${inst.renderer}` : ""}</p>
                {:else}
                  <p class="home-card-desc">版本隔离实例</p>
                {/if}
                <div class="home-card-actions">
                  <button class="btn btn-sm btn-ghost" onclick={() => showPage("versions")}>设置</button>
                  <button class="btn-launch-icon" aria-label="启动游戏" onclick={() => launchInstance(inst.id)}>
                    <Icon name="play" />
                  </button>
                </div>
              </div>
            {/if}
        {:else}
          <div class="card panel home-card">
            <button class="home-card-close" aria-label="移除卡片" onclick={() => removeCard(card.id)}>×</button>
            <div class="home-card-head">
              <span class="home-card-icon server"><Icon name="cube" /></span>
              <div class="home-card-title">
                <span class="home-card-name">{card.address || "服务器卡片"}</span>
                <span class="home-card-info">{card.note}</span>
              </div>
            </div>
            <p class="home-card-desc">
              {card.address
                ? "已保存；点启动直接进服（1.20+）"
                : "填入服务器地址后可快速联机"}
            </p>
            <div class="home-card-actions">
              <!-- v0.2.38：地址改为行内输入（Android WebView 不支持 window.prompt，
                   旧版「编辑」按钮静默无效） -->
              <input
                class="server-addr-input"
                placeholder="host:port"
                aria-label="服务器地址"
                value={card.address}
                onchange={(e) => {
                  card.address = (e.currentTarget as HTMLInputElement).value.trim();
                  persistGrid();
                }}
              />
              {#if card.address}
                <button
                  class="btn-launch-icon"
                  aria-label="快速联机"
                  onclick={() => openServerCardQuickPlay(card.address)}
                >
                  <Icon name="play" />
                </button>
              {/if}
            </div>
          </div>
        {/if}
      {/each}
    </div>
  </div>

    <!-- 操作菜单卡（停泊侧可换；v0.2.38 停泊切换收进卡内右上角小钮，
         独立占位行撤除 —— 主页信息密度修复） -->
  <div class="action-col" class:side-right={side === "right"}>
    <div class="card panel action-menu">
      <!-- 皮肤模型区（参照实现 PetModelContent：原生 3D 皮肤渲染；演示态用头像块占位）
           v0.2.38 压缩为一行（头像 + 账号类型徽标 + 停泊切换小钮），去掉
           「原生层能力」占位文案与 96px 居中留白。 -->
      <div class="skin-model">
        {#if session.account}
          <span class="avatar skin-avatar" style={avatarStyle(session.account.uuid)}>
            {avatarLetter(session.account.username)}
          </span>
          <span class="badge badge-dim">{
            session.account.kind === "offline"
              ? "离线账号"
              : session.account.kind === "microsoft"
                ? "微软账号"
                : "外置登录"
          }</span>
        {:else}
          <span class="avatar skin-avatar skin-empty">?</span>
          <span class="badge badge-dim">暂无账号</span>
        {/if}
        <button
          class="side-toggle"
          aria-label="切换停泊侧"
          title="切换停泊侧"
          onclick={flipSide}
        >{side === "left" ? "停泊：左" : "停泊：右"}</button>
      </div>

      <!-- 账号条：点击进账号管理（参照实现 AccountAvatarRow 同款） -->
      <button class="action-account" onclick={() => showPage("accounts")}>
        <span
          class="avatar avatar-sm"
          style={session.account ? avatarStyle(session.account.uuid) : ""}
        >
          {session.account ? avatarLetter(session.account.username) : "+"}
        </span>
        <span class="action-account-name">{session.account?.username ?? "添加新账号"}</span>
        <Icon name="arrow" />
      </button>

      <!-- 版本行：图标块（→版本设置） + 版本名/摘要（点按进版本管理 / 长按快切） + 启动按钮 -->
      {#if curInst || selected}
        <div class="action-version-row">
          <button class="action-version-icon" aria-label="版本设置" onclick={() => showPage("versions")}>
            <span class="avatar avatar-sm">{(curInst?.name ?? selected ?? "?").slice(0, 1).toUpperCase()}</span>
            <span class="action-version-icon-gear"><Icon name="settings" /></span>
          </button>
          <button
            class="action-version"
            onclick={() => showPage("versions")}
            onpointerdown={pressStart}
            onpointerup={pressEnd}
            onpointerleave={pressEnd}
            oncontextmenu={(e) => e.preventDefault()}
          >
            <span class="action-version-name">{curInst ? curInst.name : selected}</span>
            <span class="action-version-summary">
              {#if envState.meta?.nativeControls && rtState.visible}
                Java {rtState.stage} {Math.round(rtState.percent)}%
              {:else if envState.meta?.nativeControls}
                {curInst?.mcVersion ?? selected} · {envState.runtimeText}
              {:else}
                {curInst ? `${curInst.mcVersion} · ${curInst.loaderDesc}` : "未安装，可在下载页获取"}
              {/if}
            </span>
          </button>
          <!-- v0.2.40：不得 onclick={launch} 直传——Svelte 会把 MouseEvent 塞进
               launch 首参 quickPlayServer，IPC 到 Rust Option<String> 报
               「invalid type: map, expected a string」，主启动键全挂 -->
          <button class="btn-launch-icon action-version-launch" aria-label="启动游戏" onclick={() => launch()}>
            <Icon name="play" size="lg" />
          </button>
        </div>
      {:else}
        <button class="action-version-empty" onclick={() => navigateToDownload("game")}>
          <span>暂无版本</span>
          <Icon name="arrow" />
        </button>
      {/if}
    </div>
  </div>

  <!-- VersionListMenu（参照实现 锚定下拉快切：每项 = 版本信息 + 直接启动按钮；点击项 = 切换当前版本） -->
  {#if quickSwitch}
    <button class="quick-scrim" aria-label="关闭快切" onclick={() => (quickSwitch = false)}></button>
    <div class="card panel quick-panel" transition:fade={{ duration: 140 }}>
      {#if versionsState.installed.length === 0}
        <div class="list-note">暂无版本：先在下载页安装</div>
      {:else}
        {#each versionsState.installed as iv (iv)}
          <div class="quick-item" class:quick-item-current={iv === selected}>
            <button class="quick-item-select" onclick={() => pickVersion(iv)}>
              <span class="quick-item-info">
                <span class="quick-item-name">{iv}</span>
                {#if curInst && instancesState.selectedId}
                  <span class="quick-item-sub">{instancesState.list?.find((i) => i.id === instancesState.selectedId)?.loaderDesc ?? ""}</span>
                {/if}
              </span>
            </button>
            <button class="quick-item-play" aria-label="启动 {iv}" onclick={() => launchVersionFrom(iv)}>
              <Icon name="play" />
            </button>
          </div>
        {/each}
      {/if}
    </div>
  {/if}
</div>

<style>
  /* 参照实现 LauncherScreen：Row[ HomeGrid 7 | ActionMenu 3 ]
     （0.2.34 横屏适配：去掉 1100px 居中上限，全宽贴两缘） */
  .classic-home {
    display: flex;
    gap: 14px;
    align-items: stretch;
    width: 100%;
  }
  .home-grid-area {
    flex: 7;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .action-col {
    flex: 0 0 32%;
    min-width: 208px;
    /* 极宽视口（≥1200px）下 32% 会胖到 400px+，占位卡居中后大片留白；
       上限 380px 后余宽全部让给卡片网格（参照实现 权重语义不变，仅防肥壮） */
    max-width: 380px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    order: -1;
    /* 参照实现 语义：ActionMenu 全高常驻、HomeGrid 滚动 —— sticky 让长网格滚动时菜单不离开视口 */
    position: sticky;
    top: 0;
    align-self: flex-start;
  }
  .action-col.side-right {
    order: 2;
  }
  /* 横屏锁定后 Row[7|3] 常驻（参照实现 LauncherScreen 无折叠档）；仅极窄窗退化为单列 */
  @media (max-width: 540px) {
    .classic-home {
      flex-direction: column;
    }
    .action-col {
      min-width: 0;
      order: 1 !important;
    }
    .home-grid-area {
      order: 0 !important;
    }
  }

  /* HomeGrid 卡片（参照实现 CardGrid：12 列网格，默认版本卡大跨度） */
  .home-grid {
    display: grid;
    grid-template-columns: repeat(6, 1fr);
    gap: 10px;
  }
  @media (max-width: 540px) {
    .home-grid {
      grid-template-columns: repeat(2, 1fr);
    }
  }
  .home-card {
    position: relative;
    /* span 3/6 = 两列并排（2026-11-30 用户实机截图：span 4 在 6 列网格里放不下
       两张 → 一行一张 + 右侧空列，宽屏大片留白 = 拉伸不是适配）；
       参照实现 CardGrid 手机档同款两列跨度 */
    grid-column: span 3;
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 14px;
    min-height: 148px;
  }
  @media (max-width: 540px) {
    .home-card {
      grid-column: span 2;
    }
  }
  .home-card-close {
    position: absolute;
    top: 8px;
    right: 8px;
    width: 22px;
    height: 22px;
    border-radius: 999px;
    border: none;
    background: var(--bg-inset);
    color: var(--text-faint);
    font-size: 14px;
    line-height: 1;
    cursor: pointer;
  }
  .home-card-close:hover { color: var(--text); }
  .home-card-head {
    display: flex;
    align-items: center;
    gap: 10px;
    padding-right: 20px;
  }
  .home-card-icon {
    display: grid;
    place-items: center;
    width: 42px;
    height: 42px;
    border-radius: 28%;
    background: var(--primary-soft, var(--bg-inset));
    color: var(--text);
    font-weight: 800;
    flex-shrink: 0;
  }
  .home-card-icon.server { color: var(--primary); }
  .home-card-title {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .home-card-name {
    font-weight: 800;
    font-size: 15px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .home-card-info {
    font-size: 12px;
    color: var(--text-faint);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .home-card-desc {
    flex: 1;
    font-size: 12.5px;
    color: var(--text-faint);
    margin: 0;
    overflow: hidden;
  }
  .home-card-actions {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 8px;
  }
  /* v0.2.38：服务器卡地址行内输入（Android WebView 无 window.prompt） */
  .server-addr-input {
    flex: 1;
    min-width: 0;
    height: 32px;
    padding: 0 10px;
    border-radius: var(--r-md, 12px);
    border: var(--border-w) solid var(--border);
    background: var(--bg);
    color: var(--text);
    font-family: inherit;
    font-size: 12.5px;
  }
  .server-addr-input:focus {
    outline: none;
    border-color: var(--primary);
  }
  .btn-launch-icon {
    display: grid;
    place-items: center;
    width: 38px;
    height: 38px;
    border-radius: 999px;
    border: var(--border-w) solid var(--border);
    background: var(--bg-inset);
    color: var(--primary);
    cursor: pointer;
  }
  .btn-launch-icon:hover {
    border-color: var(--primary);
    transform: var(--btn-hover-t, none);
  }
  .btn-launch-icon:active { transform: var(--btn-active-t, scale(0.97)); }

  /* 操作菜单卡 */
  .action-menu {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 14px;
  }
  /* 皮肤模型区：v0.2.38 压缩为一行（头像 + 账号类型徽标 + 停泊切换小钮）
     —— 原 96px 居中留白与「原生层能力」占位文案是主页信息杂乱的主因之一 */
  .skin-model {
    display: flex;
    flex-wrap: nowrap;
    align-items: center;
    gap: 10px;
    padding: 6px 8px;
    min-height: 0;
    border-radius: var(--r-md, 12px);
    background: var(--bg-inset);
    overflow: hidden;
  }
  .skin-avatar {
    width: 34px;
    height: 34px;
    font-size: 15px;
    flex-shrink: 0;
  }
  .skin-empty { color: var(--text-faint); }
  /* 徽标可收缩（窄卡下省略号让位给停泊钮） */
  .skin-model :global(.badge) {
    min-width: 0;
    flex-shrink: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  /* 停泊切换小钮：右对齐收在皮肤行内（原独立占位行撤除） */
  .side-toggle {
    margin-left: auto;
    flex: none;
    padding: 3px 10px;
    border-radius: 999px;
    border: var(--border-w) solid transparent;
    background: transparent;
    color: var(--text-faint);
    font-family: inherit;
    font-size: 12px;
    cursor: pointer;
    white-space: nowrap;
  }
  .side-toggle:hover { color: var(--text); background: var(--bg-hover); }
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
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .action-version-row {
    display: flex;
    align-items: stretch;
    gap: 8px;
  }
  .action-version-icon {
    position: relative;
    display: grid;
    place-items: center;
    width: 52px;
    border-radius: var(--r-md, 12px);
    border: var(--border-w) solid var(--border);
    background: var(--bg-inset);
    color: var(--text);
    cursor: pointer;
    flex-shrink: 0;
  }
  .action-version-icon-gear {
    position: absolute;
    right: 2px;
    bottom: 2px;
    color: var(--text-faint);
    display: flex;
  }
  .action-version-icon-gear :global(.icon) { width: 13px; height: 13px; }
  .action-version {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    justify-content: center;
    gap: 4px;
    padding: 10px 12px;
    border-radius: var(--r-md, 12px);
    border: var(--border-w) solid var(--border);
    background: var(--bg-inset);
    color: var(--text);
    cursor: pointer;
    user-select: none;
    -webkit-user-select: none;
    touch-action: manipulation;
    min-width: 0;
  }
  .action-version-name {
    font-weight: 800;
    font-size: 16px;
    max-width: 100%;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .action-version-summary {
    font-size: 12px;
    color: var(--text-faint);
    max-width: 100%;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .action-version-launch {
    align-self: center;
    width: 46px;
    height: 46px;
    flex-shrink: 0;
  }
  .action-version-empty {
    display: flex;
    align-items: center;
    justify-content: space-between;
    width: 100%;
    padding: 16px 12px;
    border-radius: var(--r-md, 12px);
    border: var(--border-w) solid var(--border);
    background: var(--bg-inset);
    color: var(--text-faint);
    cursor: pointer;
    font-weight: 700;
  }

  /* VersionListMenu（参照实现：锚点上方弹出，260dp 宽，extraLarge 圆角） */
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
    bottom: 18%;
    transform: translateX(-50%);
    width: min(280px, 92vw);
    z-index: 61;
    padding: 8px;
    display: flex;
    flex-direction: column;
    gap: 2px;
    max-height: 60vh;
    overflow-y: auto;
  }
  .quick-item {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    padding: 2px;
    border: none;
    border-radius: var(--r-md, 12px);
    background: transparent;
    color: var(--text);
  }
  .quick-item:hover { background: var(--bg-hover); }
  .quick-item-current { background: var(--bg-inset); }
  .quick-item-select {
    flex: 1;
    display: flex;
    min-width: 0;
    padding: 8px;
    border: none;
    border-radius: inherit;
    background: transparent;
    color: inherit;
    cursor: pointer;
    text-align: left;
  }
  .quick-item-info {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .quick-item-name {
    font-weight: 700;
    font-size: 13.5px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .quick-item-sub {
    font-size: 11.5px;
    color: var(--text-faint);
  }
  .quick-item-play {
    display: grid;
    place-items: center;
    width: 30px;
    height: 30px;
    border-radius: 999px;
    color: var(--primary);
  }
  .quick-item-play:hover { background: var(--bg-hover); }

  /* 矮横屏紧凑档（2026-11-30 用户实机截图裁定「你管这叫横屏适配吗」）：
     703-800x300 视口下按桌面密度渲染 = 一屏一张巨卡 + 皮肤区 96px 居中留白 +
     账号行被底栏切断。本档对齐 参照实现 手机横屏密度：
     - 版本/服务器卡 span 3/6 → 两列并排（参照实现 CardGrid 手机档同款跨度）；
     - 皮肤区/动作菜单卡已默认紧凑（v0.2.38），仅再收紧内距与字号。
     平板/桌面（视口高 > 420px）不受影响。 */
  @media (max-height: 420px) {
    .classic-home { gap: 10px; }
    .home-grid-area { gap: 6px; }
    .home-grid { gap: 8px; }
    .home-card { min-height: 0; padding: 10px 12px; gap: 5px; }
    .home-card-head { gap: 8px; }
    .home-card-icon { width: 32px; height: 32px; }
    .home-card-name { font-size: 13.5px; }
    .home-card-info { font-size: 11px; }
    .home-card-desc { font-size: 11.5px; }
    .btn-launch-icon { width: 32px; height: 32px; }
    .action-col { gap: 4px; min-width: 190px; max-width: none; }
    .action-menu { padding: 10px; gap: 7px; }
    .skin-model { padding: 4px 6px; gap: 8px; }
    .skin-avatar { width: 28px; height: 28px; font-size: 12px; }
    .skin-model :global(.badge) { font-size: 10.5px; }
    .side-toggle { padding: 2px 8px; font-size: 11px; }
    .action-account { padding: 5px 10px; gap: 8px; }
    .action-version-row { gap: 6px; }
    .action-version-icon { width: 42px; }
    .action-version { padding: 6px 10px; gap: 2px; }
    .action-version-name { font-size: 13.5px; }
    .action-version-summary { font-size: 11px; }
    .action-version-launch { width: 36px; height: 36px; }
    .action-version-empty { padding: 8px 10px; }
  }
</style>
