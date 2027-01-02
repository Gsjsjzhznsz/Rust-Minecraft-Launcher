<script lang="ts">
  import ModrinthPanel from "../components/ModrinthPanel.svelte";
  import ControlManage from "../components/ControlManage.svelte";
  import PluginStudio from "../components/PluginStudio.svelte";
  import Icon from "../components/Icon.svelte";
  import StrokeDecor from "../components/StrokeDecor.svelte";
  import {
    setSubTitle,
    downloadNav,
    installLoader,
    type ForgeInstallerMode,
    loadLoaderVersions,
    loaderState,
    retryLoadVersions,
    startDownload,
    versionsState,
    instancesState,
    favoriteState,
    openById,
    modrinthOpen,
    type ModrinthKind,
  } from "../store.svelte";
  import { KIND_LABELS } from "../types";

  type Tab =
    | "game"
    | Exclude<ModrinthKind, "saves">
    | "saves"
    | "controls"
    | "plugins"
    | "byid"
    | "favorites";
  let tab = $state<Tab>(downloadNav.tab as Tab);
  const rail: { id: Tab; label: string; icon: string; division?: boolean }[] = [
    { id: "game", label: "游戏", icon: "play" },
    { id: "modpack", label: "整合包", icon: "box", division: true },
    { id: "mod", label: "模组", icon: "puzzle" },
    { id: "resourcepack", label: "资源包", icon: "palette" },
    { id: "saves", label: "存档", icon: "globe" },
    { id: "shaderpack", label: "光影包", icon: "sun", division: true },
    { id: "controls", label: "控件", icon: "gamepad" },
    { id: "plugins", label: "插件", icon: "spark", division: true },
    { id: "byid", label: "按ID下载", icon: "compass" },
    { id: "favorites", label: "收藏", icon: "star" },
  ];

  $effect(() => {
    setSubTitle(rail.find((r) => r.id === tab)?.label ?? "");
  });

  $effect(() => {
    void downloadNav.nonce;
    tab = downloadNav.tab as Tab;
  });

  /* ---- 游戏分区两步流 ---- */
  const kinds = [
    { kind: "release", label: "正式版" },
    { kind: "snapshot", label: "快照" },
    { kind: "april_fools", label: "愚人节" },
    { kind: "all", label: "全部" },
    { kind: "old_beta", label: "旧测试版" },
    { kind: "old_alpha", label: "旧经典版" },
  ];
  /* Mojang 官方愚人节版本清单（在 version_manifest_v2.json 中标记为 snapshot，单独归类便于查找） */
  const APRIL_FOOLS_NOTES: Record<string, string> = {
    "26w14a": "2026 愚人节特别版",
    "25w14craftmine": "2025 愚人节 · Craftmine",
    "24w14potato": "2024 愚人节 · 毒马铃薯更新",
    "23w13a_or_b": "2023 愚人节 · 投票更新",
    "22w13oneblockatatime": "2022 愚人节 · 一次一个方块",
    "20w14infinite": "2020 愚人节 · 无限维度",
    "3D Shareware v1.34": "2019 愚人节 · Minecraft 3D",
    "1.RV-Pre1": "2016 愚人节 · 潮流更新",
    "15w14a": "2015 愚人节 · 爱与拥抱更新",
  };
  function isAprilFoolsVersion(id: string): boolean {
    if (id in APRIL_FOOLS_NOTES) return true;
    const low = id.toLowerCase();
    return (
      low.includes("craftmine") ||
      low.includes("potato") ||
      low.includes("infinite") ||
      low.includes("shareware") ||
      low.includes("oneblock") ||
      low.includes("a_or_b") ||
      low.includes("1.rv")
    );
  }
  function effectiveVersionKind(v: { id: string; type: string }): string {
    return isAprilFoolsVersion(v.id) ? "april_fools" : v.type;
  }
  const gameLoaders = [
    { id: "", label: "原版", desc: "纯净官方客户端" },
    { id: "fabric", label: "Fabric", desc: "轻量现代模组加载器" },
    { id: "neoforge", label: "NeoForge", desc: "1.20+ 主流重型加载器" },
    { id: "forge", label: "Forge", desc: "经典模组加载器" },
    { id: "quilt", label: "Quilt", desc: "Fabric 生态分支" },
    { id: "optifine", label: "OptiFine", desc: "经典优化与光影支持" },
  ];
  let pickedVersion = $state<string | null>(null);
  let pickedLoader = $state<string>("");

  const latestRelease = $derived(
    (versionsState.list ?? []).find((v) => v.type === "release") ?? null,
  );
  const latestSnapshot = $derived(
    (versionsState.list ?? []).find((v) => v.type === "snapshot") ?? null,
  );

  const filtered = $derived(
    (versionsState.list ?? []).filter((v) => {
      const af = isAprilFoolsVersion(v.id);
      const kindMatch =
        versionsState.kindFilter === "all" ||
        (versionsState.kindFilter === "april_fools" ? af : v.type === versionsState.kindFilter);
      if (!kindMatch) return false;
      const q = versionsState.search.trim().toLowerCase();
      if (!q) return true;
      const note = (APRIL_FOOLS_NOTES[v.id] ?? "").toLowerCase();
      return v.id.toLowerCase().includes(q) || (af && (note.includes(q) || "愚人节".includes(q) || "april".includes(q)));
    }),
  );
  const shown = $derived(filtered.slice(0, versionsState.shown));

  const typeBadgeCls = (kind: string): string =>
    ({ release: "ok", snapshot: "warn", april_fools: "purple", old_beta: "purple", old_alpha: "dim" })[kind] ?? "dim";

  function onSearch(e: Event) {
    versionsState.search = (e.target as HTMLInputElement).value;
    versionsState.shown = 50;
  }
  function setKindFilter(kind: string) {
    versionsState.kindFilter = kind;
    versionsState.shown = 50;
  }
  function pickGameVersion(id: string) {
    pickedVersion = id;
    pickedLoader = "";
    loaderState.mcInput = id;
    loaderState.versions = [];
    loaderState.error = "";
  }
  function backToVersionList() {
    pickedVersion = null;
  }
  function pickLoader(id: string) {
    pickedLoader = id;
    loaderState.kind = id || "fabric";
    loaderState.versions = [];
    loaderState.error = "";
    if (id) {
      loaderState.mcInput = pickedVersion ?? "";
      void loadLoaderVersions();
    }
  }

  /* ---- 重名检测与重命名弹窗（原版游戏 & 加载器通用） ---- */
  type PendingRenameInstall =
    | { kind: "vanilla"; mc: string; baseName: string }
    | { kind: "loader"; mc: string; loader: string; version: string; baseName: string };
  let pendingRenameInstall = $state<PendingRenameInstall | null>(null);
  let renameInput = $state("");

  function hasDuplicateGameName(name: string): boolean {
    const n = name.trim().toLowerCase();
    if (!n) return false;
    return (
      (instancesState.list ?? []).some(
        (i) => i.name.trim().toLowerCase() === n || i.id.trim().toLowerCase() === n,
      ) || versionsState.installed.some((v) => v.trim().toLowerCase() === n)
    );
  }
  function suggestUniqueGameName(base: string): string {
    const clean = base.trim();
    if (!hasDuplicateGameName(clean)) return clean;
    let idx = 2;
    while (hasDuplicateGameName(`${clean} (${idx})`)) idx++;
    return `${clean} (${idx})`;
  }
  const renameConflict = $derived(
    pendingRenameInstall !== null && hasDuplicateGameName(renameInput),
  );

  function onClickStartVanillaDownload(mc: string) {
    if (hasDuplicateGameName(mc)) {
      pendingRenameInstall = { kind: "vanilla", mc, baseName: mc };
      renameInput = suggestUniqueGameName(mc);
      return;
    }
    void startDownload(mc);
  }

  /* ---- Forge / NeoForge 安装前方式选择弹窗 ---- */
  let pendingForgeInstall = $state<{
    loader: "forge" | "neoforge";
    version: string;
    mc: string;
    instanceName?: string;
  } | null>(null);

  function proceedLoaderInstall(version: string, mc: string, instanceName?: string) {
    if (loaderState.kind === "forge" || loaderState.kind === "neoforge") {
      pendingForgeInstall = {
        loader: loaderState.kind,
        version,
        mc,
        instanceName,
      };
      return;
    }
    void installLoader(version, undefined, instanceName);
  }

  function onClickInstallLoader(version: string) {
    const mc = loaderState.mcInput.trim() || pickedVersion || "";
    const loaderTitle =
      gameLoaders.find((l) => l.id === loaderState.kind)?.label ?? loaderState.kind;
    const defaultName = `${mc} · ${loaderTitle} ${version}`;
    const hasSameLoaderInst =
      hasDuplicateGameName(defaultName) ||
      (instancesState.list ?? []).some(
        (i) =>
          i.mcVersion === mc &&
          i.loaderDesc.toLowerCase().includes(loaderState.kind.toLowerCase()) &&
          i.loaderDesc.includes(version),
      );
    if (hasSameLoaderInst) {
      pendingRenameInstall = {
        kind: "loader",
        mc,
        loader: loaderState.kind,
        version,
        baseName: defaultName,
      };
      renameInput = suggestUniqueGameName(defaultName);
      return;
    }
    proceedLoaderInstall(version, mc);
  }

  function confirmRenameInstall(overwrite: boolean) {
    const req = pendingRenameInstall;
    if (!req) return;
    const chosen = renameInput.trim();
    if (!overwrite && (!chosen || hasDuplicateGameName(chosen))) return;
    pendingRenameInstall = null;
    if (req.kind === "vanilla") {
      void startDownload(req.mc, overwrite ? undefined : chosen);
    } else {
      proceedLoaderInstall(req.version, req.mc, overwrite ? undefined : chosen);
    }
  }

  function cancelRenameInstall() {
    pendingRenameInstall = null;
  }

  function confirmForgeInstall(mode: ForgeInstallerMode) {
    const req = pendingForgeInstall;
    pendingForgeInstall = null;
    if (!req) return;
    void installLoader(req.version, mode, req.instanceName);
  }

  function cancelForgeInstall() {
    pendingForgeInstall = null;
  }

  function onModalKeydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      if (pendingRenameInstall) cancelRenameInstall();
      else if (pendingForgeInstall) cancelForgeInstall();
    }
  }

  /* ---- 按ID下载 ---- */
  let byIdInput = $state("");
  let byIdKind = $state<ModrinthKind>("mod");
  function submitById() {
    void openById(byIdInput, byIdKind);
  }

  function openFavorite(i: number) {
    const f = favoriteState.list[i];
    void modrinthOpen(
      {
        project_id: f.project_id,
        slug: f.slug,
        title: f.title,
        description: f.description,
        categories: [],
        display_categories: [],
        icon_url: null,
        downloads: 0,
        author: "",
        date_modified: "",
      },
      f.kind,
    );
  }
</script>

<section class="page page-wide">
  <div class="dl-layout rise" style="--i:1">
    <nav class="dl-rail card panel" aria-label="下载分区">
      {#each rail as item (item.id)}
        {#if item.division}
          <div class="dl-rail-divider"></div>
        {/if}
        <button class="dl-rail-item" class:active={tab === item.id} onclick={() => (tab = item.id)}>
          <Icon name={item.icon} />
          <span>{item.label}</span>
        </button>
      {/each}
    </nav>

    <div class="dl-rail-mobile chip-row">
      {#each rail as item (item.id)}
        <button class="chip" class:active={tab === item.id} onclick={() => (tab = item.id)}>
          {item.label}
        </button>
      {/each}
    </div>

    <div class="dl-content">
      {#if tab === "game"}
        {#if pickedVersion === null}
          <!-- 最新版本快捷推荐卡（PCL2 / HMCL 同款一键直达） -->
          {#if (latestRelease || latestSnapshot) && !versionsState.search.trim()}
            <div class="dl-featured-grid">
              {#if latestRelease}
                <button class="card panel dl-featured-card" onclick={() => pickGameVersion(latestRelease.id)}>
                  <span class="dl-featured-tag badge badge-ok">最新正式版</span>
                  <span class="dl-featured-ver">{latestRelease.id}</span>
                  <span class="dl-featured-sub">
                    {versionsState.installed.includes(latestRelease.id)
                      ? "已安装 · 点击可叠加加载器"
                      : "稳定推荐 · 点击选择加载器并安装"}
                  </span>
                </button>
              {/if}
              {#if latestSnapshot}
                <button class="card panel dl-featured-card" onclick={() => pickGameVersion(latestSnapshot.id)}>
                  <span class="dl-featured-tag badge badge-warn">最新快照</span>
                  <span class="dl-featured-ver">{latestSnapshot.id}</span>
                  <span class="dl-featured-sub">
                    {versionsState.installed.includes(latestSnapshot.id)
                      ? "已安装 · 点击可叠加加载器"
                      : "抢先体验新特性"}
                  </span>
                </button>
              {/if}
            </div>
          {/if}

          <div class="toolbar rise" style="--i:1">
            <div class="search-box">
              <Icon name="search" />
              <input placeholder="搜索版本，如 1.21.4 或 1.20.1" autocomplete="off" oninput={onSearch} />
            </div>
            <div class="chip-row">
              {#each kinds as k (k.kind)}
                <button
                  class="chip"
                  class:active={versionsState.kindFilter === k.kind}
                  onclick={() => setKindFilter(k.kind)}
                >
                  {k.label}
                </button>
              {/each}
            </div>
          </div>

          <div class="version-list rise" style="--i:2">
            {#if !versionsState.list}
              <div class="list-note">
                {versionsState.note}
                <div style="margin-top:12px">
                  <button class="btn btn-sm btn-primary" onclick={retryLoadVersions}>重试拉取</button>
                </div>
              </div>
            {:else if filtered.length === 0}
              <div class="list-note">没有匹配的版本</div>
            {:else}
              {#each shown as v (v.id)}
                {@const effKind = effectiveVersionKind(v)}
                {@const afNote = APRIL_FOOLS_NOTES[v.id]}
                <button class="v-row v-row-click" onclick={() => pickGameVersion(v.id)}>
                  <span class="v-name">
                    {v.id}
                    {#if afNote}
                      <span style="margin-left:8px;font-size:12px;font-weight:400;opacity:0.72">{afNote}</span>
                    {/if}
                  </span>
                  <span class="v-badges">
                    <span class="badge badge-{typeBadgeCls(effKind)}">{KIND_LABELS[effKind] ?? effKind}</span>
                    {#if versionsState.installed.includes(v.id)}
                      <span class="badge badge-ok">已安装</span>
                    {/if}
                  </span>
                  <span class="v-actions"><Icon name="arrow" /></span>
                </button>
              {/each}
            {/if}
          </div>

          {#if versionsState.list && versionsState.shown < filtered.length}
            <div class="load-more-row">
              <button
                class="btn btn-ghost"
                onclick={() => (versionsState.shown += 50)}
              >
                加载更多（{versionsState.shown} / {filtered.length}）
              </button>
            </div>
          {/if}
        {:else}
          <!-- 步骤 2：选择加载器并安装 -->
          <div class="card panel rise" style="--i:1">
            <div class="dl-steps-bar">
              <button class="dl-step-link" onclick={backToVersionList}>1. 选择版本（{pickedVersion}）</button>
              <span class="dl-step-sep">→</span>
              <span class="dl-step-cur">2. 选择加载器与安装</span>
            </div>

            <div class="card-title-row" style="margin-top:10px">
              <button class="btn btn-sm btn-ghost" aria-label="返回版本列表" onclick={backToVersionList}>
                <Icon name="arrow-back" />
              </button>
              <h3>Minecraft {pickedVersion}</h3>
              {#if versionsState.installed.includes(pickedVersion)}
                <span class="badge badge-ok">基版本已安装</span>
              {/if}
            </div>
            <p class="page-sub">原版直接安装，选加载器会自动补齐依赖。</p>

            <div class="loader-grid">
              {#each gameLoaders as l (l.id)}
                <button
                  class="loader-card"
                  class:active={pickedLoader === l.id}
                  onclick={() => pickLoader(l.id)}
                >
                  <span class="loader-card-name">{l.label}</span>
                  <span class="loader-card-desc">{l.desc}</span>
                </button>
              {/each}
            </div>

            {#if pickedLoader !== ""}
              {#if loaderState.mcInput === pickedVersion && loaderState.versions.length > 0}
                <div class="version-list" style="margin-top:14px;max-height:260px;overflow-y:auto">
                  {#each loaderState.versions.slice(0, 40) as v (v.version)}
                    <div class="v-row">
                      <span class="v-name">{v.version}</span>
                      <span class="v-badges">
                        {#if v.stable}
                          <span class="badge badge-ok">稳定版</span>
                        {:else}
                          <span class="badge badge-warn">测试版</span>
                        {/if}
                      </span>
                      <span class="v-actions">
                        <button class="btn btn-primary btn-sm" onclick={() => onClickInstallLoader(v.version)}>安装</button>
                      </span>
                    </div>
                  {/each}
                  {#if loaderState.versions.length > 40}
                    <div class="list-note">仅显示前 40 条（共 {loaderState.versions.length} 条）</div>
                  {/if}
                </div>
              {:else if loaderState.error === ""}
                <div class="list-note" style="margin-top:10px">正在获取加载器版本…</div>
              {/if}
              {#if loaderState.error}
                <div class="alert alert-error">{loaderState.error}</div>
              {/if}
            {:else}
              <div style="margin-top:16px">
                <button
                  class="btn btn-primary"
                  disabled={versionsState.busy}
                  onclick={() => pickedVersion && onClickStartVanillaDownload(pickedVersion)}
                >
                  <Icon name="download" />
                  <span>开始下载原版 {pickedVersion}</span>
                </button>
              </div>
            {/if}
          </div>
        {/if}

      {:else if tab === "modpack"}
        <ModrinthPanel kind="modpack" />

      {:else if tab === "saves"}
        <ModrinthPanel kind="saves" />
      {:else if tab === "controls"}
        <ControlManage />
      {:else if tab === "plugins"}
        <PluginStudio mode="download" />
      {:else if tab === "byid"}
        <div class="card panel rise" style="--i:1">
          <div class="card-title-row">
            <span class="icon-chip"><Icon name="compass" size="sm" /></span>
            <h3>按 ID 下载</h3>
          </div>
          <p class="page-sub">输入项目 ID 或 Slug 直接查询版本列表（如 sodium；CurseForge 支持数字 ID）。</p>
          <div class="chip-row" style="margin-top:10px">
            {#each ["mod", "resourcepack", "shaderpack", "modpack", "saves"] as k (k)}
              <button class="chip" class:active={byIdKind === k} onclick={() => (byIdKind = k as ModrinthKind)}>
                {{ mod: "模组", resourcepack: "资源包", shaderpack: "光影", modpack: "整合包", saves: "存档" }[k]}
              </button>
            {/each}
          </div>
          <div class="add-row" style="margin-top:10px">
            <input
              placeholder="项目 ID / Slug"
              autocomplete="off"
              bind:value={byIdInput}
              onkeydown={(e) => e.key === "Enter" && submitById()}
            />
            <button class="btn btn-primary" onclick={submitById}>查版本</button>
          </div>
        </div>
        <ModrinthPanel kind={byIdKind} />
      {:else if tab === "favorites"}
        <div class="card panel rise" style="--i:1">
          <div class="card-title-row">
            <span class="icon-chip"><Icon name="star" size="sm" /></span>
            <h3>我的收藏</h3>
            <span class="badge badge-dim">{favoriteState.list.length} 项</span>
          </div>
          {#if favoriteState.list.length === 0}
            <div class="list-note">暂无收藏，可在资源详情页点击「收藏」保存。</div>
          {:else}
            {#each favoriteState.list as f, i (f.project_id + f.kind)}
              <div class="v-row">
                {#if f.icon_url}
                  <img class="mr-icon" src={f.icon_url} alt={f.title} loading="lazy" />
                {:else}
                  <span class="avatar avatar-sm">{f.title.slice(0, 1).toUpperCase()}</span>
                {/if}
                <div style="flex:1;min-width:0">
                  <div class="v-name" style="min-width:auto">{f.title}</div>
                  <div class="hint">{f.description}</div>
                </div>
                <span class="v-badges">
                  <span class="badge badge-dim">
                    {{ mod: "模组", resourcepack: "资源包", shaderpack: "光影", modpack: "整合包", saves: "存档" }[f.kind]}
                  </span>
                </span>
                <span class="v-actions">
                  <button class="btn btn-sm btn-primary" onclick={() => openFavorite(i)}>查版本</button>
                </span>
              </div>
            {/each}
          {/if}
        </div>
      {:else}
        <ModrinthPanel kind={tab} />
      {/if}
    </div>
  </div>
</section>

<svelte:window onkeydown={onModalKeydown} />

{#if pendingRenameInstall}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="forge-modal-backdrop" onclick={cancelRenameInstall}>
    <div
      class="forge-modal"
      role="dialog"
      aria-modal="true"
      tabindex="-1"
      aria-labelledby="rename-modal-title"
      onclick={(e) => e.stopPropagation()}
    >
      <div class="forge-modal-head">
        <div>
          <h3 id="rename-modal-title" class="forge-modal-title">版本名称已存在</h3>
          <div class="forge-modal-sub">
            已存在同名版本「{pendingRenameInstall.baseName}」，可输入新名称另建独立版本，或直接覆盖修复原版本。
          </div>
        </div>
        <button class="forge-modal-close" aria-label="关闭" onclick={cancelRenameInstall}>✕</button>
      </div>

      <div style="display:flex;flex-direction:column;gap:8px;margin-top:4px">
        <label for="dup-version-name" style="font-size:12.5px;font-weight:600;opacity:0.86">新版本名称</label>
        <input
          id="dup-version-name"
          type="text"
          bind:value={renameInput}
          placeholder="输入不重复的版本名称"
          style="width:100%;padding:9px 12px;border-radius:10px;border:1px solid var(--border);background:var(--bg-soft, rgba(255,255,255,0.04));color:inherit;font-size:13.5px"
        />
        {#if renameConflict}
          <div class="alert alert-warn" style="font-size:12px;margin:0">
            该名称仍与已有版本重复，请换一个名称。
          </div>
        {/if}
      </div>

      <div class="forge-modal-foot" style="gap:8px;justify-content:flex-end">
        <button class="btn btn-ghost btn-sm" onclick={cancelRenameInstall}>取消</button>
        <button class="btn btn-ghost btn-sm" onclick={() => confirmRenameInstall(true)}>直接覆盖修复</button>
        <button
          class="btn btn-primary btn-sm"
          disabled={!renameInput.trim() || renameConflict}
          onclick={() => confirmRenameInstall(false)}
        >
          使用新名称安装
        </button>
      </div>
    </div>
  </div>
{/if}

{#if pendingForgeInstall}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="forge-modal-backdrop" onclick={cancelForgeInstall}>
    <div
      class="forge-modal"
      role="dialog"
      aria-modal="true"
      tabindex="-1"
      aria-labelledby="forge-modal-title"
      onclick={(e) => e.stopPropagation()}
    >
      <div class="forge-modal-head">
        <div>
          <h3 id="forge-modal-title" class="forge-modal-title">
            选择 {pendingForgeInstall.loader === "neoforge" ? "NeoForge" : "Forge"} 安装方式
          </h3>
          <div class="forge-modal-sub">
            MC {pendingForgeInstall.mc} · {pendingForgeInstall.version}
          </div>
        </div>
        <button class="forge-modal-close" aria-label="关闭" onclick={cancelForgeInstall}>✕</button>
      </div>

      <div class="forge-modal-options">
        <button class="forge-option forge-option-rust" onclick={() => confirmForgeInstall("rust")}>
          <div class="forge-option-top">
            <span class="forge-option-name">使用 Rust 安装器安装</span>
            <span class="badge badge-ok">推荐 · 免 JIT</span>
          </div>
          <p class="forge-option-desc">
            纯 Rust 零 JVM 注入管线，无需本地 Java，全世代字节精确兼容，安装速度提升 4–10×。
          </p>
        </button>

        <button class="forge-option" onclick={() => confirmForgeInstall("jvm")}>
          <div class="forge-option-top">
            <span class="forge-option-name">使用官方 JVM 安装器安装</span>
            <span class="badge badge-dim">官方标准</span>
          </div>
          <p class="forge-option-desc">
            调用官方 installer.jar 并使用本地 Java 运行时执行标准安装流程（需先安装对应 JRE）。
          </p>
        </button>
      </div>

      <div class="forge-modal-foot">
        <button class="btn btn-sm" onclick={cancelForgeInstall}>取消</button>
      </div>
    </div>
  </div>
{/if}

<style>
  .page-wide { width: 100%; }
  .dl-layout {
    display: flex;
    gap: 12px;
    align-items: flex-start;
  }
  .dl-rail {
    width: 86px;
    flex-shrink: 0;
    display: flex;
    flex-direction: column;
    align-items: stretch;
    gap: 4px;
    padding: 8px 6px;
    position: sticky;
    top: 12px;
  }
  .dl-rail-item {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 4px;
    padding: 7px 4px;
    border: var(--border-w) solid transparent;
    border-radius: var(--r-md, 12px);
    background: transparent;
    color: var(--text-faint);
    cursor: pointer;
    font-family: inherit;
    font-size: 12px;
    font-weight: 700;
    transition:
      background-color var(--motion-fast) var(--ease-out),
      color var(--motion-fast) var(--ease-out),
      border-color var(--motion-fast) var(--ease-out);
  }
  .dl-rail-item:hover { background: var(--bg-hover); color: var(--text); }
  .dl-rail-item.active {
    background: var(--accent-dim);
    color: var(--accent);
    border-color: var(--accent-border);
  }
  .dl-rail-divider {
    width: 40%;
    margin: 6px auto;
    border-top: 1px solid var(--border);
    opacity: 0.4;
  }
  .dl-rail-mobile { display: none; }
  .dl-content {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  /* 最新版本快捷推荐卡 */
  .dl-featured-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(210px, 1fr));
    gap: 12px;
  }
  .dl-featured-card {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 6px;
    padding: 14px 16px;
    text-align: left;
    cursor: pointer;
    font-family: inherit;
    color: var(--text);
    transition:
      border-color var(--motion-fast) var(--ease-out),
      transform var(--motion-fast) var(--ease-out);
  }
  .dl-featured-card:hover {
    border-color: var(--accent);
    transform: var(--btn-hover-t, none);
  }
  .dl-featured-ver {
    font-size: 20px;
    font-weight: 800;
    font-family: var(--font-display);
    font-variant-numeric: tabular-nums;
  }
  .dl-featured-sub {
    font-size: 12px;
    color: var(--text-faint);
  }

  /* 步骤条与加载器卡片网格 */
  .dl-steps-bar {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 12px;
    color: var(--text-faint);
    flex-wrap: wrap;
  }
  .dl-step-link {
    border: none;
    background: transparent;
    color: var(--accent);
    font-family: inherit;
    font-size: 12px;
    font-weight: 700;
    cursor: pointer;
    padding: 0;
  }
  .dl-step-link:hover { text-decoration: underline; }
  .dl-step-cur {
    font-weight: 700;
    color: var(--text);
  }
  .loader-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(150px, 1fr));
    gap: 8px;
    margin-top: 12px;
  }
  .loader-card {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 3px;
    padding: 10px 12px;
    border-radius: var(--r-sm, 12px);
    border: var(--border-w) solid var(--border-dim);
    background: var(--bg-inset);
    color: var(--text);
    cursor: pointer;
    text-align: left;
    font-family: inherit;
    transition:
      border-color var(--motion-fast) var(--ease-out),
      background-color var(--motion-fast) var(--ease-out);
  }
  .loader-card:hover {
    border-color: var(--border-strong);
    background: var(--bg-hover);
  }
  .loader-card.active {
    border-color: var(--accent);
    background: var(--accent-dim);
  }
  .loader-card-name {
    font-size: 13.5px;
    font-weight: 800;
  }
  .loader-card.active .loader-card-name {
    color: var(--accent);
  }
  .loader-card-desc {
    font-size: 11px;
    color: var(--text-faint);
  }

  @media (max-width: 540px) {
    .dl-layout { flex-direction: column; }
    .dl-rail { display: none; }
    .dl-rail-mobile { display: flex; overflow-x: auto; padding-bottom: 4px; }
    .dl-content { width: 100%; }
  }
  .v-row-click { cursor: pointer; text-align: left; width: 100%; }

  /* Forge / NeoForge 安装方式选择弹窗 */
  .forge-modal-backdrop {
    position: fixed;
    inset: 0;
    z-index: 1200;
    background: rgba(0, 0, 0, 0.52);
    backdrop-filter: blur(4px);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 16px;
  }
  .forge-modal {
    width: min(460px, 100%);
    background: var(--bg-panel, var(--bg));
    border: var(--border-w, 1px) solid var(--border-strong);
    border-radius: var(--r-md, 16px);
    padding: 18px 20px;
    box-shadow: 0 20px 48px rgba(0, 0, 0, 0.38);
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .forge-modal-head {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 12px;
  }
  .forge-modal-title {
    margin: 0;
    font-size: 16px;
    font-weight: 800;
    color: var(--text);
  }
  .forge-modal-sub {
    margin-top: 3px;
    font-size: 12px;
    color: var(--text-faint);
    font-variant-numeric: tabular-nums;
  }
  .forge-modal-close {
    border: none;
    background: transparent;
    color: var(--text-faint);
    font-size: 15px;
    cursor: pointer;
    padding: 2px 6px;
    border-radius: 6px;
  }
  .forge-modal-close:hover {
    background: var(--bg-hover);
    color: var(--text);
  }
  .forge-modal-options {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .forge-option {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 6px;
    width: 100%;
    padding: 12px 14px;
    border-radius: var(--r-sm, 12px);
    border: var(--border-w, 1px) solid var(--border-dim);
    background: var(--bg-inset);
    color: var(--text);
    text-align: left;
    font-family: inherit;
    cursor: pointer;
    transition:
      border-color var(--motion-fast) var(--ease-out),
      background-color var(--motion-fast) var(--ease-out),
      transform var(--motion-fast) var(--ease-out);
  }
  .forge-option:hover {
    border-color: var(--accent);
    background: var(--bg-hover);
    transform: translateY(-1px);
  }
  .forge-option-rust {
    border-color: var(--accent);
    background: var(--accent-dim);
  }
  .forge-option-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    width: 100%;
  }
  .forge-option-name {
    font-size: 14px;
    font-weight: 800;
    color: var(--text);
  }
  .forge-option-rust .forge-option-name {
    color: var(--accent);
  }
  .forge-option-desc {
    margin: 0;
    font-size: 12px;
    line-height: 1.5;
    color: var(--text-faint);
  }
  .forge-modal-foot {
    display: flex;
    justify-content: flex-end;
    padding-top: 2px;
  }
</style>
