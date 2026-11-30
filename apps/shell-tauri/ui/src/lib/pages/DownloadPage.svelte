<script lang="ts">
  import { fade } from "svelte/transition";
  import ProgressCard from "../components/ProgressCard.svelte";
  import ModrinthPanel from "../components/ModrinthPanel.svelte";
  import Icon from "../components/Icon.svelte";
  import {
    setSubTitle,
    downloadNav,
    downloadState,
    installLoader,
    loadLoaderVersions,
    loaderState,
    retryLoadVersions,
    startDownload,
    versionsState,
    importState,
    favoriteState,
    openById,
    modrinthOpen,
    type ModrinthKind,
  } from "../store.svelte";
  import { KIND_LABELS } from "../types";

  /* 下载页 = ZL2 DownloadScreen 1:1（源码对照）：
     左侧 NavigationRailItem 分区列表（8 项 + 两条分隔线：游戏/整合包 ‖ 模组/资源包/
     存档/光影 ‖ 按ID/收藏），右侧为当前分区内容。
     游戏分区 = ZL2 两步流：SelectGameVersionScreen（版本列表，点行进入）→
     DownloadGameWithAddonScreen（加载器列表：原版/Fabric/Quilt/Forge/NeoForge/OptiFine
     + loader 版本列表 + 开始下载）。
     模组/整合包/资源包/光影/存档 = 双平台搜索屏（Modrinth + CurseForge@MCIM 镜像，
     ZL2 Platform 枚举同款）；存档仅 CurseForge（Modrinth 无存档分类，ZL2 同款）；
     版本行点击 = ZL2 DownloadDialog（目标版本多选 + 依赖勾选）。 */

  type Tab = "game" | Exclude<ModrinthKind, "saves"> | "saves" | "byid" | "favorites";
  let tab = $state<Tab>(downloadNav.tab as Tab);
  const rail: { id: Tab; label: string; icon: string; division?: boolean }[] = [
    { id: "game", label: "游戏", icon: "play" },
    { id: "modpack", label: "整合包", icon: "folder", division: true },
    { id: "mod", label: "模组", icon: "grid" },
    { id: "resourcepack", label: "资源包", icon: "note" },
    { id: "saves", label: "存档", icon: "file" },
    { id: "shaderpack", label: "光影包", icon: "layers", division: true },
    { id: "byid", label: "按ID下载", icon: "search" },
    { id: "favorites", label: "收藏", icon: "check" },
  ];

  /* 顶栏标题子段：ZL2「下载 - 模组」同款（当前分区名） */
  $effect(() => {
    setSubTitle(rail.find((r) => r.id === tab)?.label ?? "");
  });

  /* ZL2 navigateToDownload 语义：版本管理「安装新版本」直达游戏分区 */
  $effect(() => {
    void downloadNav.nonce;
    tab = downloadNav.tab as Tab;
  });

  /* ---- 游戏分区两步流 ---- */
  const kinds = [
    { kind: "all", label: "全部" },
    { kind: "release", label: "正式版" },
    { kind: "snapshot", label: "快照" },
    { kind: "old_beta", label: "旧测试版" },
    { kind: "old_alpha", label: "旧经典版" },
  ];
  const gameLoaders = [
    { id: "", label: "原版" },
    { id: "fabric", label: "Fabric" },
    { id: "quilt", label: "Quilt" },
    { id: "forge", label: "Forge" },
    { id: "neoforge", label: "NeoForge" },
    { id: "optifine", label: "OptiFine" },
  ];
  let pickedVersion = $state<string | null>(null);
  let pickedLoader = $state<string>(""); /* "" = 原版 */

  const filtered = $derived(
    (versionsState.list ?? []).filter(
      (v) =>
        (versionsState.kindFilter === "all" || v.type === versionsState.kindFilter) &&
        (!versionsState.search.trim() ||
          v.id.toLowerCase().includes(versionsState.search.trim().toLowerCase())),
    ),
  );
  const shown = $derived(filtered.slice(0, versionsState.shown));

  const typeBadgeCls = (kind: string): string =>
    ({ release: "ok", snapshot: "warn", old_beta: "purple", old_alpha: "dim" })[kind] ?? "dim";

  function onSearch(e: Event) {
    versionsState.search = (e.target as HTMLInputElement).value;
    versionsState.shown = 50;
  }
  function setKindFilter(kind: string) {
    versionsState.kindFilter = kind;
    versionsState.shown = 50;
  }
  /* ZL2 SelectGameVersionScreen：点版本行 → 附加内容（加载器）步进 */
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

  /* 整合包本地导入已移入搜索筛选面板底部（ZL2 extraFilter 同款位置） */

  /* ---- 按ID下载（ZL2 SearchIdScreen 同款） ---- */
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
  <div class="page-head rise" style="--i:0">
    <h2>下载</h2>
    <p class="page-sub">游戏 / 整合包 ‖ 模组 / 资源包 / 存档 / 光影 ‖ 按ID / 收藏（ZalithLauncher2 同款分区）</p>
  </div>

  <div class="dl-layout rise" style="--i:1">
    <!-- ZL2 TabMenu：NavigationRailItem 分区列表（两条分隔线） -->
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
    <!-- 窄屏横向分区条 -->
    <div class="dl-rail-mobile chip-row">
      {#each rail as item (item.id)}
        <button class="chip" class:active={tab === item.id} onclick={() => (tab = item.id)}>
          {item.label}
        </button>
      {/each}
    </div>

    <div class="dl-content">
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

      {#if tab === "game"}
        {#if pickedVersion === null}
          <!-- 步骤 1：SelectGameVersionScreen（版本列表） -->
          <div class="toolbar rise" style="--i:1">
            <div class="search-box">
              <Icon name="search" />
              <input placeholder="搜索版本，如 1.20.4" autocomplete="off" oninput={onSearch} />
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
                <button class="v-row v-row-click" onclick={() => pickGameVersion(v.id)}>
                  <span class="v-name">{v.id}</span>
                  <span class="v-badges">
                    <span class="badge badge-{typeBadgeCls(v.type)}">{KIND_LABELS[v.type] ?? v.type}</span>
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
          <!-- 步骤 2：DownloadGameWithAddonScreen（加载器列表 + 开始下载） -->
          <div class="card panel rise" style="--i:1">
            <div class="card-title-row">
              <button class="btn btn-sm btn-ghost" aria-label="返回版本列表" onclick={backToVersionList}>
                <Icon name="arrow-back" />
              </button>
              <h3>已选版本：{pickedVersion}</h3>
              {#if versionsState.installed.includes(pickedVersion)}
                <span class="badge badge-ok">基版本已安装</span>
              {/if}
            </div>
            <p class="page-sub">选择加载器（原版直接开始；加载器自动先装基版本再装组件，ZL2 附加内容步进同款）</p>
            <div class="chip-row" style="margin-top:10px">
              {#each gameLoaders as l (l.id)}
                <button
                  class="chip"
                  class:active={pickedLoader === l.id}
                  onclick={() => pickLoader(l.id)}
                >
                  {l.label}
                </button>
              {/each}
            </div>
            {#if pickedLoader !== ""}
              {#if loaderState.mcInput === pickedVersion && loaderState.versions.length > 0}
                <div class="version-list" style="margin-top:12px;max-height:240px;overflow-y:auto">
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
                        <button class="btn btn-primary btn-sm" onclick={() => installLoader(v.version)}>安装</button>
                      </span>
                    </div>
                  {/each}
                  {#if loaderState.versions.length > 40}
                    <div class="list-note">仅显示前 40 条（共 {loaderState.versions.length} 条）</div>
                  {/if}
                </div>
              {:else if loaderState.error === ""}
                <div class="list-note" style="margin-top:10px">加载器版本查询中…</div>
              {/if}
              {#if loaderState.error}
                <div class="alert alert-error">{loaderState.error}</div>
              {/if}
              <p class="hint" style="margin-top:10px">安装指定 loader 版本会自动先装基版本（未安装时）再装组件</p>
            {:else}
              <button class="btn btn-primary" style="margin-top:14px" disabled={versionsState.busy} onclick={() => pickedVersion && startDownload(pickedVersion)}>
                开始下载 {pickedVersion}
              </button>
            {/if}
          </div>
        {/if}

        <ProgressCard
          title="Modloader"
          stage={loaderState.stage}
          percent={loaderState.percent}
          current={0}
          total={0}
          file={loaderState.file}
          visible={loaderState.visible}
          status={loaderState.status}
        />
      {:else if tab === "modpack"}
        <!-- 整合包分区：Modrinth 在线搜索 + 筛选面板（含「导入整合包」按钮卡，ZL2 extraFilter） -->
        <ModrinthPanel kind="modpack" />
        <ProgressCard
          title="整合包导入"
          stage={importState.progress.stage}
          percent={importState.progress.percent}
          current={0}
          total={0}
          file={importState.progress.file}
          visible={importState.progress.visible || importState.progress.status !== null}
          status={importState.progress.status}
        />
      {:else if tab === "saves"}
        <!-- 存档分区：ZL2 同款分区位，数据源 CurseForge（Modrinth 无存档分类）。
             CurseForge 走 MCIM 公共镜像（mod.mcimirror.top，ZL2 MCIMMirror 同款
             通道，免密钥）；存档安装 = zip 解压到 saves/（Rust curseforge.rs）。 -->
        <ModrinthPanel kind="saves" />
      {:else if tab === "byid"}
        <!-- 按ID下载（ZL2 SearchIdScreen 同款：直接输入 project ID / Slug） -->
        <div class="card panel rise" style="--i:1">
          <div class="card-title-row">
            <Icon name="search" />
            <h3>按 ID 下载</h3>
          </div>
          <p class="page-sub">输入项目 ID 或 Slug 直查版本列表（如 sodium / AABBCCDD；CurseForge 仅支持数字 ID）</p>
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
        <!-- 收藏（ZL2 FavoritesScreen 同款：跨分区收藏，点击查版本） -->
        <div class="card panel rise" style="--i:1">
          <div class="card-title-row">
            <Icon name="check" />
            <h3>收藏</h3>
            <span class="badge badge-dim">{favoriteState.list.length} 项</span>
          </div>
          {#if favoriteState.list.length === 0}
            <div class="list-note">暂无收藏：在模组/资源包/光影/整合包分区的版本列表里点「收藏」</div>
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
                  <span class="badge badge-dim">{{ mod: "模组", resourcepack: "资源包", shaderpack: "光影", modpack: "整合包", saves: "存档" }[f.kind]}</span>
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

<style>
  /* 0.2.34 横屏适配：全宽贴两缘（上限移除，类名保留作语义锚点） */
  .page-wide { width: 100%; }
  /* ZL2：左侧 NavigationRailItem 分区列表 + 右侧内容 */
  .dl-layout {
    display: flex;
    gap: 14px;
    align-items: flex-start;
  }
  .dl-rail {
    width: 104px;
    flex-shrink: 0;
    display: flex;
    flex-direction: column;
    align-items: stretch;
    gap: 6px;
    padding: 12px 8px;
    position: sticky;
    top: 12px;
  }
  .dl-rail-item {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 4px;
    padding: 9px 6px;
    border: none;
    border-radius: var(--r-md, 12px);
    background: transparent;
    color: var(--text-faint);
    cursor: pointer;
    font-size: 12px;
    font-weight: 700;
  }
  .dl-rail-item:hover { background: var(--bg-hover); color: var(--text); }
  .dl-rail-item.active {
    background: var(--bg-inset);
    color: var(--text);
    border: var(--border-w) solid var(--border);
  }
  .dl-rail-divider {
    width: 40%;
    margin: 8px auto;
    border-top: 1px solid var(--border);
    opacity: 0.4;
  }
  .dl-rail-mobile { display: none; }
  .dl-content {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 16px;
  }
  /* 横屏锁定后视口宽度 ≥ ~600px（用户设备 703）：左侧 Rail 常驻（ZL2 无折叠档），
     仅极窄窗口（网页演示缩窗）才退化为横向 chip 行 */
  @media (max-width: 540px) {
    .dl-layout { flex-direction: column; }
    .dl-rail { display: none; }
    .dl-rail-mobile { display: flex; overflow-x: auto; padding-bottom: 4px; }
    .dl-content { width: 100%; }
  }
  .v-row-click { cursor: pointer; text-align: left; width: 100%; }
</style>
