<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { fade, fly } from "svelte/transition";
  import { cubicOut } from "svelte/easing";
  import { motionMs } from "../motion";
  import Icon from "../components/Icon.svelte";
  import StrokeDecor from "../components/StrokeDecor.svelte";
  import { pluginState, openPluginPage } from "../plugins/plugin-manager.svelte";
  import {
    launch,
    launchPhase,
    versionsState,
    instancesState,
    instanceAction,
    session,
    settingsState,
    showPage,
    navigateToDownload,
    toggleFolderPanel,
  } from "../store.svelte";
  import { avatarLetter, avatarStyle } from "../format";

  const selected = $derived(versionsState.selected);
  const instances = $derived(instancesState.list ?? []);
  const curInst = $derived(
    instances.find((i) => i.id === instancesState.selectedId) ??
      instances.find((i) => i.selected) ??
      instances.find((i) => i.id === selected || i.mcVersion === selected) ??
      null,
  );
  const hasLaunchTarget = $derived(Boolean(curInst || (selected && versionsState.installed.includes(selected))));
  const launchLabel = $derived(
    curInst ? curInst.name : selected || "选择版本",
  );
  const launchSub = $derived(
    curInst
      ? `${curInst.mcVersion} · ${curInst.loaderDesc}`
      : selected && versionsState.installed.includes(selected)
        ? "已安装版本"
        : "尚未安装游戏版本",
  );

  /* ---- 主页实例卡片网格 ---- */
  type GridCard =
    | { kind: "version"; id: string; instId: string | null }
    | { kind: "server"; id: string; address: string; note: string };

  const gridCards = $state<GridCard[]>(
    (JSON.parse(
      window.localStorage.getItem("quartz.homeGrid") ?? "null",
    ) as GridCard[] | null) ?? [],
  );

  function persistGrid() {
    window.localStorage.setItem("quartz.homeGrid", JSON.stringify(gridCards));
  }

  function ensureDefaultCards(forceRestore = false) {
    let changed = false;
    for (const inst of instances) {
      const id = `version:${inst.id}`;
      if (!gridCards.some((c) => c.id === id)) {
        if (forceRestore || !removedCardIds.includes(id)) {
          gridCards.push({ kind: "version", id, instId: inst.id });
          changed = true;
        }
      }
    }
    if (!gridCards.some((c) => c.id === "server:default")) {
      if (forceRestore || !removedCardIds.includes("server:default")) {
        gridCards.push({ kind: "server", id: "server:default", address: "", note: "快速直连服务器" });
        changed = true;
      }
    }
    if (changed) persistGrid();
  }

  const removedCardIds = $state<string[]>(
    (JSON.parse(
      window.localStorage.getItem("quartz.homeGridRemoved") ?? "[]",
    ) as string[] | null) ?? [],
  );
  function persistRemoved() {
    window.localStorage.setItem("quartz.homeGridRemoved", JSON.stringify(removedCardIds));
  }

  function removeCard(id: string) {
    const i = gridCards.findIndex((c) => c.id === id);
    if (i >= 0) gridCards.splice(i, 1);
    if (!removedCardIds.includes(id)) removedCardIds.push(id);
    persistGrid();
    persistRemoved();
  }

  function restoreDefaultCards() {
    removedCardIds.length = 0;
    persistRemoved();
    ensureDefaultCards(true);
  }

  $effect(() => {
    void instancesState.list;
    ensureDefaultCards(false);
  });

  const visibleVersionCards = $derived(
    gridCards.filter(
      (c) => c.kind === "version" && instances.some((i) => i.id === c.instId),
    ),
  );
  const hasHiddenCards = $derived(
    removedCardIds.length > 0 &&
      (instances.some((i) => removedCardIds.includes(`version:${i.id}`)) ||
        removedCardIds.includes("server:default")),
  );

  async function selectInstanceCard(instId: string) {
    const inst = instances.find((i) => i.id === instId);
    if (!inst) return;
    if (instancesState.selectedId !== inst.id) {
      await instanceAction("select", inst.id);
    }
    if (inst.loaderVersionId && versionsState.installed.includes(inst.loaderVersionId)) {
      versionsState.selected = inst.loaderVersionId;
    } else if (versionsState.installed.includes(inst.id)) {
      versionsState.selected = inst.id;
    } else if (versionsState.installed.includes(inst.mcVersion)) {
      versionsState.selected = inst.mcVersion;
    }
    window.localStorage.setItem("quartz.selectedVersion", versionsState.selected);
  }

  async function openInstanceSettings(instId: string) {
    await selectInstanceCard(instId);
    showPage("versions");
  }

  async function selectAndLaunchInstance(instId: string) {
    await selectInstanceCard(instId);
    void launch();
  }

  function openServerCardQuickPlay(address: string) {
    void launch(address);
  }

  /* ---- 停泊侧切换 ---- */
  type Side = "left" | "right";
  let side = $state<Side>(
    (window.localStorage.getItem("quartz.actionSide") as Side) || "left",
  );
  function flipSide() {
    const next: Side = side === "left" ? "right" : "left";
    side = next;
    window.localStorage.setItem("quartz.actionSide", next);
  }

  /* ---- 一键版本快切面板（主流启动器交互：点击即展开，无需隐蔽长按） ---- */
  let quickSwitch = $state(false);
  let quickSearch = $state("");

  type QuickOption = {
    key: string;
    instId: string | null;
    versionId: string;
    name: string;
    sub: string;
    active: boolean;
  };

  const quickOptions = $derived.by<QuickOption[]>(() => {
    const seen = new Set<string>();
    const opts: QuickOption[] = [];
    for (const inst of instances) {
      const versionId =
        inst.loaderVersionId && versionsState.installed.includes(inst.loaderVersionId)
          ? inst.loaderVersionId
          : versionsState.installed.includes(inst.id)
            ? inst.id
            : versionsState.installed.includes(inst.mcVersion)
              ? inst.mcVersion
              : inst.loaderVersionId || inst.id;
      seen.add(inst.id);
      seen.add(versionId);
      opts.push({
        key: `inst:${inst.id}`,
        instId: inst.id,
        versionId,
        name: inst.name,
        sub: `${inst.mcVersion} · ${inst.loaderDesc}`,
        active: curInst ? curInst.id === inst.id : versionId === selected,
      });
    }
    for (const iv of versionsState.installed) {
      if (seen.has(iv)) continue;
      opts.push({
        key: `ver:${iv}`,
        instId: null,
        versionId: iv,
        name: iv,
        sub: "已安装版本",
        active: !curInst && iv === selected,
      });
    }
    const q = quickSearch.trim().toLowerCase();
    if (!q) return opts;
    return opts.filter(
      (o) => o.name.toLowerCase().includes(q) || o.sub.toLowerCase().includes(q),
    );
  });

  async function pickOption(opt: QuickOption, autoLaunch = false) {
    if (opt.instId && instancesState.selectedId !== opt.instId) {
      await instanceAction("select", opt.instId);
    }
    versionsState.selected = opt.versionId;
    window.localStorage.setItem("quartz.selectedVersion", opt.versionId);
    quickSwitch = false;
    quickSearch = "";
    if (autoLaunch) void launch();
  }

  type PlaytimeRecord = {
    totalSecs: number;
    sessions: number;
    lastPlayedSecs: number;
  };
  type ServerEntry = {
    name: string;
    ip: string;
    acceptTextures?: boolean | null;
    icon?: string | null;
  };
  type ServerPingResult = {
    ip: string;
    online: boolean;
    latencyMs: number | null;
    motd: string;
    onlinePlayers: number | null;
    maxPlayers: number | null;
    versionName: string | null;
    favicon: string | null;
    error: string | null;
  };

  let playtimeMap = $state<Record<string, PlaytimeRecord>>({});
  let savedServers = $state<ServerEntry[]>([]);
  let serverPings = $state<Record<string, ServerPingResult>>({});
  let serverAddOpen = $state(false);
  let newServerName = $state("");
  let newServerIp = $state("");
  let serverBusy = $state(false);

  function formatPlaytime(secs: number | undefined): string {
    if (!secs || secs < 60) return "";
    if (secs < 3600) return `已玩 ${Math.round(secs / 60)} 分钟`;
    return `已玩 ${(secs / 3600).toFixed(1)} 小时`;
  }

  async function loadPlaytimeAndServers() {
    try {
      playtimeMap = await invoke<Record<string, PlaytimeRecord>>("get_playtime_map_cmd");
    } catch {
      playtimeMap = {};
    }
    try {
      const list = await invoke<ServerEntry[]>("list_servers_cmd", {
        instanceId: curInst?.id ?? null,
        versionId: selected || null,
      });
      savedServers = list;
      for (const s of list.slice(0, 6)) {
        void pingOneServer(s.ip);
      }
    } catch {
      savedServers = [];
    }
  }

  async function pingOneServer(ip: string) {
    try {
      const res = await invoke<ServerPingResult>("ping_server_cmd", { ip });
      serverPings = { ...serverPings, [ip]: res };
    } catch {
      /* ignore */
    }
  }

  async function handleAddServer() {
    if (!newServerIp.trim() || serverBusy) return;
    serverBusy = true;
    try {
      savedServers = await invoke<ServerEntry[]>("add_server_cmd", {
        instanceId: curInst?.id ?? null,
        versionId: selected || null,
        name: newServerName.trim() || newServerIp.trim(),
        ip: newServerIp.trim(),
      });
      const addedIp = newServerIp.trim();
      newServerName = "";
      newServerIp = "";
      serverAddOpen = false;
      void pingOneServer(addedIp);
    } finally {
      serverBusy = false;
    }
  }

  async function handleRemoveServer(ip: string) {
    serverBusy = true;
    try {
      savedServers = await invoke<ServerEntry[]>("remove_server_cmd", {
        instanceId: curInst?.id ?? null,
        versionId: selected || null,
        ip,
      });
    } finally {
      serverBusy = false;
    }
  }

  $effect(() => {
    const _k = curInst?.id ?? selected;
    void _k;
    void loadPlaytimeAndServers();
  });

  function accountKindText(kind: string): string {
    return kind === "offline" ? "离线账号" : kind === "microsoft" ? "微软正版" : "外置登录";
  }
</script>

<svelte:window onkeydown={(e) => { if (e.key === "Escape" && quickSwitch) { quickSwitch = false; quickSearch = ""; } }} />

<div class="classic-home">
  <!-- 右侧/主内容区：实例与快速联机卡片网格 -->
  <div class="home-grid-area">
    <div class="home-section-head">
      <div class="home-section-title">
        <span class="icon-chip"><Icon name="box" size="sm" /></span>
        <span>我的实例</span>
        <span class="badge badge-dim">{instances.length}</span>
      </div>
      <div class="home-section-actions">
        {#if hasHiddenCards}
          <button class="btn btn-sm btn-ghost" onclick={restoreDefaultCards}><Icon name="refresh" size="sm" /><span>恢复卡片</span></button>
        {/if}
        <button class="btn btn-sm btn-ghost" onclick={() => navigateToDownload("game")}>
          <Icon name="plus" />
          <span>安装新版本</span>
        </button>
      </div>
    </div>

    {#if instances.length === 0 && visibleVersionCards.length === 0}
      <div class="card panel home-empty card-decorated">
        <div class="home-empty-icon"><Icon name="download" size="lg" /></div>
        <div class="home-empty-title">还没有安装任何 Minecraft 版本</div>
        <p class="home-empty-sub">选择正式版或搭配 Fabric / Forge / NeoForge 加载器，一键完成下载与配置。</p>
        <div class="home-empty-actions">
          <button class="btn btn-primary" onclick={() => navigateToDownload("game")}>下载 Minecraft</button>
          <button class="btn" onclick={() => navigateToDownload("modpack")}>浏览整合包</button>
        </div>
      </div>
    {/if}

    <div class="home-grid">
      {#each pluginState.homeWidgets as pw (pw.pluginId + ":" + pw.id)}
        {@const pg = pluginState.pages.find((p) => p.pluginId === pw.pluginId)}
        <div
          class="card panel home-card"
          class:home-card-selectable={Boolean(pg)}
          data-plugin-widget={pw.pluginId}
          role={pg ? "button" : undefined}
          tabindex={pg ? 0 : undefined}
          onclick={() => pg && openPluginPage(pg.id)}
          onkeydown={(e) => { if (pg && (e.key === "Enter" || e.key === " ")) { e.preventDefault(); openPluginPage(pg.id); } }}
        >
          <div class="home-card-head">
            <span class="home-card-icon"><Icon name="spark" /></span>
            <div class="home-card-title">
              <div class="home-card-name-row">
                <span class="home-card-name" data-no-i18n>{pw.title}</span>
                {#if pw.badge}<span class="badge" data-no-i18n>{pw.badge}</span>{/if}
              </div>
            </div>
          </div>
          <div class="home-card-desc">{@html pw.html}</div>
        </div>
      {/each}
      <div class="card panel home-card card-decorated">
        <div class="home-card-head">
          <span class="home-card-icon"><Icon name="flame" /></span>
          <div class="home-card-title">
            <div class="home-card-name-row">
              <span class="home-card-name">Rust 26.3</span>
              <span class="badge badge-purple">Sunrise</span>
            </div>
            <span class="home-card-info">原生 Rust 引擎 · 无 JVM · 无 JIT</span>
          </div>
        </div>
        <p class="home-card-desc">原生引擎 · 画质调优与模组管理</p>
        <div class="home-card-actions">
          <button class="btn btn-sm btn-ghost" onclick={() => showPage("versions")}><Icon name="layers" size="sm" /><span>资源</span></button>
          <button class="btn btn-sm btn-primary home-card-play" onclick={() => showPage("rustmc")}>
            <Icon name="play" />
            <span>启动</span>
          </button>
        </div>
      </div>
      {#each gridCards as card (card.id)}
        {#if card.kind === "version"}
          {@const inst = instances.find((i) => i.id === card.instId)}
          {#if inst}
            {@const isCurrent = curInst?.id === inst.id}
            <div
              class="card panel home-card home-card-selectable card-decorated"
              class:is-current={isCurrent}
              role="button"
              tabindex="0"
              aria-pressed={isCurrent}
              onclick={() => void selectInstanceCard(inst.id)}
              onkeydown={(e) => {
                if (e.key === "Enter" || e.key === " ") {
                  e.preventDefault();
                  void selectInstanceCard(inst.id);
                }
              }}
            >
              <button class="home-card-close" aria-label="从主页隐藏卡片" title="从主页隐藏（不删除游戏）" onclick={(e) => { e.stopPropagation(); removeCard(card.id); }}>×</button>
              <div class="home-card-head">
                <span class="home-card-icon">{inst.name.slice(0, 1).toUpperCase()}</span>
                <div class="home-card-title">
                  <div class="home-card-name-row">
                    <span class="home-card-name">{inst.name}</span>
                    {#if isCurrent}<span class="badge badge-ok">当前</span>{/if}
                  </div>
                  <span class="home-card-info">{inst.mcVersion} · {inst.loaderDesc}</span>
                </div>
              </div>
              <p class="home-card-desc">
                {#if inst.javaMajor || inst.memoryMb || settingsState.memory > 0}
                  {@const effectiveMemLabel = inst.memoryMb > 0 ? `${inst.memoryMb} MB` : (settingsState.memoryLabel || (settingsState.memory > 0 ? `${settingsState.memory} MB` : ""))}
                  {inst.javaMajor ? `Java ${inst.javaMajor}` : ""}{inst.javaMajor && effectiveMemLabel ? " · " : ""}{effectiveMemLabel}{inst.renderer ? ` · ${inst.renderer}` : ""}
                {:else}
                  版本隔离实例
                {/if}
                {#if formatPlaytime(playtimeMap[inst.id]?.totalSecs)}
                  · {formatPlaytime(playtimeMap[inst.id]?.totalSecs)}
                {/if}
              </p>
              <div class="home-card-actions">
                <button class="btn btn-sm btn-ghost" onclick={(e) => { e.stopPropagation(); void openInstanceSettings(inst.id); }}><Icon name="sliders" size="sm" /><span>设置</span></button>
                <button
                  class="btn btn-sm btn-primary home-card-play"
                  onclick={(e) => { e.stopPropagation(); void selectAndLaunchInstance(inst.id); }}
                >
                  <Icon name="play" />
                  <span>启动</span>
                </button>
              </div>
            </div>
          {/if}
        {:else}
          <div class="card panel home-card card-decorated">
            <button class="home-card-close" aria-label="从主页隐藏卡片" title="从主页隐藏" onclick={() => removeCard(card.id)}>×</button>
            <div class="home-card-head">
              <span class="home-card-icon server"><Icon name="server" /></span>
              <div class="home-card-title">
                <span class="home-card-name">{card.address || "快速联机"}</span>
                <span class="home-card-info">{card.note}</span>
              </div>
            </div>
            <p class="home-card-desc">
              {card.address
                ? "点击启动直接进入该服务器（支持 1.20+）"
                : "输入服务器地址，保存后即可一键直连"}
            </p>
            <div class="home-card-actions">
              <input
                class="server-addr-input"
                placeholder="例如 mc.hypixel.net"
                aria-label="服务器地址"
                value={card.address}
                oninput={(e) => {
                  card.address = (e.currentTarget as HTMLInputElement).value.trim();
                  persistGrid();
                }}
                onkeydown={(e) => {
                  if (e.key === "Enter" && card.address.trim()) {
                    e.preventDefault();
                    openServerCardQuickPlay(card.address.trim());
                  }
                }}
              />
              {#if card.address}
                <button
                  class="btn btn-sm btn-primary home-card-play"
                  aria-label="快速联机"
                  onclick={() => openServerCardQuickPlay(card.address)}
                >
                  <Icon name="play" />
                  <span>进服</span>
                </button>
              {/if}
            </div>
          </div>
        {/if}
      {/each}
    </div>

    <!-- Wave 3：servers.dat 快捷服务器直连卡片（实时 MOTD / 人数 / 延迟） -->
    <div class="home-section-head" style="margin-top:14px">
      <div class="home-section-title">
        <span class="icon-chip"><Icon name="server" size="sm" /></span>
        <span>快捷服务器直连</span>
        <span class="badge badge-dim">{savedServers.length}</span>
      </div>
      <div class="home-section-actions">
        <button class="btn btn-sm btn-ghost" onclick={() => void loadPlaytimeAndServers()}>
          <Icon name="refresh" size="sm" /><span>刷新状态</span>
        </button>
        <button class="btn btn-sm btn-ghost" onclick={() => (serverAddOpen = !serverAddOpen)}>
          <Icon name="plus" /><span>添加服务器</span>
        </button>
      </div>
    </div>

    {#if serverAddOpen}
      <div class="card panel srv-add-bar">
        <input placeholder="服务器名称（可选）" bind:value={newServerName} />
        <input placeholder="服务器地址（如 mc.hypixel.net）" bind:value={newServerIp} />
        <button class="btn btn-sm btn-primary" disabled={serverBusy || !newServerIp.trim()} onclick={handleAddServer}>
          保存至 servers.dat
        </button>
      </div>
    {/if}

    {#if savedServers.length > 0}
      <div class="home-grid srv-grid">
        {#each savedServers as srv (srv.ip)}
          {@const ping = serverPings[srv.ip]}
          <div class="card panel home-card card-decorated">
            <button
              class="home-card-close"
              aria-label="移除服务器"
              title="从 servers.dat 移除"
              onclick={() => void handleRemoveServer(srv.ip)}
            >×</button>
            <div class="home-card-head">
              <span class="home-card-icon server"><Icon name="server" /></span>
              <div class="home-card-title">
                <div class="home-card-name-row">
                  <span class="home-card-name">{srv.name}</span>
                  {#if ping}
                    <span class="badge {ping.online ? 'badge-ok' : 'badge-dim'}">
                      {ping.online
                        ? `${ping.onlinePlayers ?? 0}/${ping.maxPlayers ?? "?"} · ${ping.latencyMs ?? "-"}ms`
                        : "离线"}
                    </span>
                  {:else}
                    <span class="badge badge-dim">探测中…</span>
                  {/if}
                </div>
                <span class="home-card-info">{srv.ip}</span>
              </div>
            </div>
            <p class="home-card-desc">
              {ping?.online && ping.motd
                ? ping.motd
                : ping?.error
                  ? ping.error
                  : "读取自当前实例 servers.dat，支持 1.20+ 一键直连"}
            </p>
            <div class="home-card-actions">
              <button class="btn btn-sm btn-ghost" onclick={() => void pingOneServer(srv.ip)}>
                刷新 Ping
              </button>
              <button
                class="btn btn-sm btn-primary home-card-play"
                onclick={() => openServerCardQuickPlay(srv.ip)}
              >
                <Icon name="play" /><span>直连进入</span>
              </button>
            </div>
          </div>
        {/each}
      </div>
    {/if}
  </div>

  <!-- 核心启动操作栏（主流启动器布局：账号卡 → 版本选择器 → 主启动大按钮 → 快捷入口） -->
  <div class="action-col" class:side-right={side === "right"}>
    <div class="card panel action-menu">
      <!-- 账号卡：头像 + 用户名 + 类型徽标 + 停泊切换 -->
      <div class="action-account-wrap">
        <button class="action-account" onclick={() => showPage("accounts")}>
          <span
            class="avatar action-avatar"
            style={session.account ? avatarStyle(session.account.uuid) : ""}
          >
            {session.account ? avatarLetter(session.account.username) : "+"}
          </span>
          <div class="action-account-meta">
            <span class="action-account-name">{session.account?.username ?? "点击登录账号"}</span>
            <span class="action-account-sub">
              {session.account ? accountKindText(session.account.kind) : "支持微软正版 / 外置 / 离线"}
            </span>
          </div>
          <Icon name="arrow" />
        </button>
        <button
          class="side-toggle"
          aria-label="切换操作栏停泊侧"
          title={side === "left" ? "切到右侧" : "切到左侧"}
          onclick={flipSide}
        >
          <Icon name="swap" />
        </button>
      </div>

      <!-- 版本选择器：单击直接弹出快切列表 + 独立版本设置按钮 -->
      <div class="action-version-row">
        <button
          class="action-version"
          aria-label="切换游戏版本"
          aria-expanded={quickSwitch}
          onclick={() => (quickSwitch = !quickSwitch)}
        >
          <span class="action-version-badge">
            {(curInst?.name ?? selected ?? "M").slice(0, 1).toUpperCase()}
          </span>
          <span class="action-version-text">
            <span class="action-version-name">{launchLabel}</span>
            <span class="action-version-summary">{launchSub}</span>
          </span>
          <span class="action-version-chevron" class:open={quickSwitch}>
            <Icon name="chevron-down" />
          </span>
        </button>
        <button
          class="action-version-gear"
          aria-label="版本设置"
          title="管理版本与模组"
          onclick={() => showPage("versions")}
        >
          <Icon name="settings" />
        </button>
      </div>

      <!-- 主启动 CTA 大按钮（PCL2 / HMCL / Modrinth 同款主操作） -->
      {#if hasLaunchTarget}
        <button
          class="btn-launch home-primary-launch"
          disabled={launchPhase.active}
          onclick={() => void launch()}
        >
          <Icon name="play" size="lg" />
          <span class="home-launch-copy">
            <span class="home-launch-title">{launchPhase.active ? "正在启动…" : "启动游戏"}</span>
            <span class="home-launch-sub">{launchLabel}</span>
          </span>
        </button>
      {:else}
        <button
          class="btn-launch home-primary-launch"
          onclick={() => navigateToDownload("game")}
        >
          <Icon name="download" size="lg" />
          <span class="home-launch-copy">
            <span class="home-launch-title">安装游戏版本</span>
            <span class="home-launch-sub">前往下载 Minecraft</span>
          </span>
        </button>
      {/if}

      <!-- 快捷操作条 -->
      <div class="action-shortcuts">
        <button class="shortcut-btn" onclick={() => navigateToDownload("game")}>
          <Icon name="download" />
          <span>下载游戏</span>
        </button>
        <button class="shortcut-btn" onclick={() => showPage("versions")}>
          <Icon name="grid" />
          <span>版本管理</span>
        </button>
        <button class="shortcut-btn" onclick={toggleFolderPanel}>
          <Icon name="folder" />
          <span>游戏目录</span>
        </button>
      </div>
    </div>
  </div>

  <!-- 版本快切弹窗（单击版本选择器立即展开） -->
  {#if quickSwitch}
    <button
      class="quick-scrim"
      aria-label="关闭版本列表"
      transition:fade={{ duration: motionMs(150) }}
      onclick={() => {
        quickSwitch = false;
        quickSearch = "";
      }}
    ></button>
    <div
      class="card panel quick-panel"
      transition:fly={{ y: 12, duration: motionMs(200), easing: cubicOut }}
    >
      <div class="quick-head">
        <span class="quick-title">切换游戏版本</span>
        <span class="badge badge-dim">{quickOptions.length}</span>
        <button
          class="btn btn-sm btn-ghost quick-close"
          aria-label="关闭"
          onclick={() => {
            quickSwitch = false;
            quickSearch = "";
          }}
        >
          <Icon name="x" />
        </button>
      </div>

      {#if instances.length + versionsState.installed.length > 5}
        <div class="search-box quick-search">
          <Icon name="search" />
          <input placeholder="筛选版本名称…" bind:value={quickSearch} autocomplete="off" />
        </div>
      {/if}

      <div class="quick-list">
        {#if quickOptions.length === 0}
          <div class="list-note">
            {quickSearch.trim() ? "没有匹配的版本" : "暂无已安装版本"}
          </div>
        {:else}
          {#each quickOptions as opt (opt.key)}
            <div class="quick-item" class:quick-item-current={opt.active}>
              <button class="quick-item-select" onclick={() => void pickOption(opt, false)}>
                <span class="quick-item-avatar">{opt.name.slice(0, 1).toUpperCase()}</span>
                <span class="quick-item-info">
                  <span class="quick-item-name">
                    {opt.name}
                    {#if opt.active}<span class="badge badge-ok">当前</span>{/if}
                  </span>
                  <span class="quick-item-sub">{opt.sub}</span>
                </span>
              </button>
              <button
                class="quick-item-play"
                aria-label="启动 {opt.name}"
                title="直接启动"
                onclick={() => void pickOption(opt, true)}
              >
                <Icon name="play" />
              </button>
            </div>
          {/each}
        {/if}
      </div>

      <div class="quick-foot">
        <button
          class="btn btn-sm btn-ghost quick-foot-btn"
          onclick={() => {
            quickSwitch = false;
            navigateToDownload("game");
          }}
        >
          <Icon name="plus" />
          <span>安装新版本</span>
        </button>
        <button
          class="btn btn-sm btn-ghost quick-foot-btn"
          onclick={() => {
            quickSwitch = false;
            showPage("versions");
          }}
        >
          <Icon name="settings" />
          <span>管理全部</span>
        </button>
      </div>
    </div>
  {/if}
</div>

<style>
  .classic-home {
    display: flex;
    gap: 16px;
    align-items: flex-start;
    width: 100%;
  }
  .home-grid-area {
    flex: 7;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .home-section-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    flex-wrap: wrap;
  }
  .home-section-title {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 16px;
    font-weight: 800;
    font-family: var(--font-display);
  }
  .home-section-actions {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .home-empty {
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
    gap: 10px;
    padding: 28px 20px;
  }
  .home-empty-icon {
    width: 48px;
    height: 48px;
    border-radius: 16px;
    display: grid;
    place-items: center;
    background: var(--accent-dim);
    color: var(--accent);
  }
  .home-empty-title {
    font-size: 16px;
    font-weight: 800;
  }
  .home-empty-sub {
    font-size: 13px;
    color: var(--text-dim);
    max-width: 420px;
    line-height: 1.55;
  }
  .home-empty-actions {
    display: flex;
    gap: 10px;
    flex-wrap: wrap;
    justify-content: center;
    margin-top: 4px;
  }

  .action-col {
    flex: 0 0 32%;
    min-width: 248px;
    max-width: 360px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    order: -1;
    position: sticky;
    top: 0;
    align-self: flex-start;
  }
  .action-col.side-right {
    order: 2;
  }

  @media (max-width: 640px) {
    .classic-home {
      flex-direction: column;
    }
    .action-col {
      width: 100%;
      flex: none;
      min-width: 0;
      max-width: none;
      position: static;
      order: -1 !important;
    }
    .home-grid-area {
      width: 100%;
      order: 1 !important;
    }
  }

  .home-grid {
    display: grid;
    grid-template-columns: repeat(6, 1fr);
    gap: 12px;
  }
  @media (max-width: 640px) {
    .home-grid {
      grid-template-columns: repeat(2, 1fr);
    }
  }
  .home-card {
    position: relative;
    grid-column: span 3;
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 15px;
    min-height: 146px;
    transition:
      border-color var(--motion-fast) var(--ease-out),
      background-color var(--motion-fast) var(--ease-out),
      box-shadow var(--motion-fast) var(--ease-out),
      transform var(--motion-fast) var(--ease-out);
  }
  .home-card-selectable {
    cursor: pointer;
  }
  .home-card:hover {
    border-color: var(--border-strong);
    transform: translateY(-2px);
  }
  .home-card-selectable:active {
    transform: scale(0.985);
  }
  .home-card.is-current {
    border-color: var(--accent);
    background: var(--bg-panel-2);
    box-shadow: 0 0 0 1px var(--accent-dim), var(--shadow-card);
  }
  @media (max-width: 640px) {
    .home-card {
      grid-column: span 2;
    }
  }
  .home-card-close {
    position: absolute;
    top: 10px;
    right: 10px;
    width: 22px;
    height: 22px;
    border-radius: 999px;
    border: none;
    background: var(--bg-inset);
    color: var(--text-faint);
    font-size: 14px;
    line-height: 1;
    cursor: pointer;
    opacity: 0.7;
  }
  .home-card-close:hover {
    opacity: 1;
    color: var(--text);
  }
  .home-card-head {
    display: flex;
    align-items: center;
    gap: 10px;
    padding-right: 22px;
  }
  .home-card-icon {
    display: grid;
    place-items: center;
    width: 42px;
    height: 42px;
    border-radius: 14px;
    background: var(--accent-dim);
    color: var(--accent);
    font-weight: 800;
    font-size: 16px;
    flex-shrink: 0;
  }
  .home-card-icon.server {
    background: var(--info-dim);
    color: var(--info);
  }
  .home-card-title {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
    flex: 1;
  }
  .home-card-name-row {
    display: flex;
    align-items: center;
    gap: 6px;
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
    color: var(--text-dim);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .home-card-desc {
    flex: 1;
    font-size: 12px;
    color: var(--text-faint);
    margin: 0;
    line-height: 1.45;
  }
  .home-card-actions {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 8px;
  }
  .home-card-play {
    padding: 6px 12px;
    gap: 5px;
  }
  .home-card-play :global(.icon) {
    width: 15px;
    height: 15px;
  }

  .server-addr-input {
    flex: 1;
    min-width: 0;
    height: 34px;
    padding: 0 10px;
    border-radius: var(--r-sm, 12px);
    border: var(--border-w) solid var(--border);
    background: var(--bg-inset);
    color: var(--text);
    font-family: inherit;
    font-size: 12.5px;
  }
  .server-addr-input:focus {
    outline: none;
    border-color: var(--accent);
  }

  /* 核心启动操作卡 */
  .action-menu {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 16px;
  }
  .action-account-wrap {
    display: flex;
    align-items: stretch;
    gap: 6px;
  }
  .action-account {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 10px 12px;
    border-radius: var(--r-md, 14px);
    border: var(--border-w) solid var(--border-dim);
    background: var(--bg-inset);
    color: var(--text);
    cursor: pointer;
    text-align: left;
    transition:
      border-color var(--motion-fast) var(--ease-out),
      background-color var(--motion-fast) var(--ease-out);
  }
  .action-account:hover {
    border-color: var(--accent);
    background: var(--bg-panel-2);
  }
  .action-avatar {
    width: 36px;
    height: 36px;
    font-size: 15px;
  }
  .action-account-meta {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .action-account-name {
    font-weight: 800;
    font-size: 14.5px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .action-account-sub {
    font-size: 11.5px;
    color: var(--text-faint);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .side-toggle {
    display: grid;
    place-items: center;
    width: 36px;
    flex: none;
    border-radius: var(--r-md, 14px);
    border: var(--border-w) solid var(--border-dim);
    background: var(--bg-inset);
    color: var(--text-faint);
    cursor: pointer;
  }
  .side-toggle:hover {
    color: var(--text);
    border-color: var(--border);
    background: var(--bg-hover);
  }
  .side-toggle :global(.icon) { width: 16px; height: 16px; }

  .action-version-row {
    display: flex;
    align-items: stretch;
    gap: 6px;
  }
  .action-version {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 10px 12px;
    border-radius: var(--r-md, 14px);
    border: var(--border-w) solid var(--border-dim);
    background: var(--bg-inset);
    color: var(--text);
    cursor: pointer;
    text-align: left;
    transition:
      border-color var(--motion-fast) var(--ease-out),
      background-color var(--motion-fast) var(--ease-out);
  }
  .action-version:hover {
    border-color: var(--accent);
    background: var(--bg-panel-2);
  }
  .action-version-badge {
    width: 34px;
    height: 34px;
    border-radius: 10px;
    display: grid;
    place-items: center;
    background: var(--accent-dim);
    color: var(--accent);
    font-weight: 800;
    font-size: 14px;
    flex-shrink: 0;
  }
  .action-version-text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .action-version-name {
    font-weight: 800;
    font-size: 14.5px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .action-version-summary {
    font-size: 11.5px;
    color: var(--text-faint);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .action-version-chevron {
    display: flex;
    color: var(--text-faint);
    transition: transform var(--motion-fast) var(--ease-out);
  }
  .action-version-chevron.open {
    transform: rotate(180deg);
    color: var(--accent);
  }
  .action-version-gear {
    display: grid;
    place-items: center;
    width: 44px;
    flex: none;
    border-radius: var(--r-md, 14px);
    border: var(--border-w) solid var(--border-dim);
    background: var(--bg-inset);
    color: var(--text-dim);
    cursor: pointer;
  }
  .action-version-gear:hover {
    color: var(--accent);
    border-color: var(--accent);
  }

  /* 主启动大按钮 */
  .home-primary-launch {
    width: 100%;
    min-width: 0;
    padding: 14px 18px;
    justify-content: center;
    gap: 12px;
    border-radius: var(--r-md, 16px);
  }
  .home-launch-copy {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    min-width: 0;
    line-height: 1.2;
  }
  .home-launch-title {
    font-size: 16px;
    font-weight: 800;
  }
  .home-launch-sub {
    font-size: 11.5px;
    font-weight: 600;
    opacity: 0.86;
    max-width: 180px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    margin-top: 2px;
  }

  .action-shortcuts {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 6px;
    padding-top: 2px;
  }
  .shortcut-btn {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 4px;
    padding: 8px 4px;
    border-radius: var(--r-sm, 12px);
    border: var(--border-w) solid transparent;
    background: var(--bg-inset);
    color: var(--text-dim);
    font-family: inherit;
    font-size: 11px;
    font-weight: 600;
    cursor: pointer;
    transition:
      background-color var(--motion-fast) var(--ease-out),
      color var(--motion-fast) var(--ease-out),
      border-color var(--motion-fast) var(--ease-out);
  }
  .shortcut-btn:hover {
    color: var(--accent);
    border-color: var(--border);
    background: var(--bg-hover);
  }
  .shortcut-btn :global(.icon) { width: 17px; height: 17px; }

  /* 版本快切弹窗 */
  .quick-scrim {
    position: fixed;
    inset: 0;
    background: rgba(0, 0, 0, 0.36);
    border: 0;
    z-index: 60;
  }
  .quick-panel {
    position: fixed;
    left: 50%;
    top: 50%;
    transform: translate(-50%, -50%);
    width: min(380px, 92vw);
    z-index: 61;
    padding: 14px;
    display: flex;
    flex-direction: column;
    gap: 10px;
    max-height: 76vh;
  }
  .quick-head {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .quick-title {
    font-weight: 800;
    font-size: 15px;
  }
  .quick-close {
    margin-left: auto;
    padding: 4px 6px;
  }
  .quick-search input {
    padding: 8px 0;
    font-size: 13.5px;
  }
  .quick-list {
    display: flex;
    flex-direction: column;
    gap: 4px;
    overflow-y: auto;
    max-height: 46vh;
  }
  .quick-item {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 4px;
    border-radius: var(--r-sm, 12px);
    border: var(--border-w) solid transparent;
    background: transparent;
  }
  .quick-item:hover { background: var(--bg-hover); }
  .quick-item-current {
    background: var(--accent-dim);
    border-color: var(--accent-border);
  }
  .quick-item-select {
    flex: 1;
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
    padding: 6px 8px;
    border: none;
    border-radius: inherit;
    background: transparent;
    color: inherit;
    cursor: pointer;
    text-align: left;
    font-family: inherit;
  }
  .quick-item-avatar {
    width: 30px;
    height: 30px;
    border-radius: 9px;
    display: grid;
    place-items: center;
    background: var(--bg-inset);
    color: var(--accent);
    font-weight: 800;
    font-size: 13px;
    flex-shrink: 0;
  }
  .quick-item-info {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .quick-item-name {
    display: flex;
    align-items: center;
    gap: 6px;
    font-weight: 700;
    font-size: 13.5px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .quick-item-sub {
    font-size: 11.5px;
    color: var(--text-faint);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .quick-item-play {
    display: grid;
    place-items: center;
    width: 34px;
    height: 34px;
    border-radius: 999px;
    border: none;
    background: var(--bg-inset);
    color: var(--accent);
    cursor: pointer;
    flex-shrink: 0;
  }
  .quick-item-play:hover {
    background: var(--accent);
    color: var(--text-on-accent);
  }
  .quick-foot {
    display: flex;
    gap: 8px;
    padding-top: 8px;
    border-top: 1px solid var(--border-dim);
  }
  .quick-foot-btn {
    flex: 1;
  }

  /* 矮横屏紧凑档（手机横屏） */
  @media (max-height: 420px) {
    .classic-home { gap: 10px; }
    .home-grid-area { gap: 8px; }
    .home-grid { gap: 8px; }
    .home-card { min-height: 0; padding: 10px 12px; gap: 6px; }
    .home-card-icon { width: 32px; height: 32px; font-size: 13px; border-radius: 10px; }
    .home-card-name { font-size: 13.5px; }
    .home-card-info { font-size: 11px; }
    .home-card-desc { font-size: 11px; }
    .action-col { min-width: 210px; max-width: 280px; }
    .action-menu { padding: 10px; gap: 8px; }
    .action-account { padding: 6px 8px; gap: 8px; }
    .action-avatar { width: 28px; height: 28px; font-size: 12px; }
    .action-account-name { font-size: 13px; }
    .action-account-sub { font-size: 10.5px; }
    .action-version { padding: 6px 8px; gap: 8px; }
    .action-version-badge { width: 28px; height: 28px; font-size: 12px; }
    .action-version-name { font-size: 13px; }
    .action-version-summary { font-size: 10.5px; }
    .action-version-gear { width: 36px; }
    .home-primary-launch { padding: 10px 14px; }
    .home-launch-title { font-size: 14px; }
    .home-launch-sub { font-size: 10.5px; }
    .shortcut-btn { padding: 5px 2px; font-size: 10px; }
    .shortcut-btn :global(.icon) { width: 15px; height: 15px; }
  }
  .srv-add-bar {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
    align-items: center;
    margin-bottom: 10px;
  }
  .srv-add-bar input {
    flex: 1;
    min-width: 140px;
  }
</style>
