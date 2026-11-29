<script lang="ts">
  import { fade } from "svelte/transition";
  import Icon from "../components/Icon.svelte";
  import ProgressCard from "../components/ProgressCard.svelte";
  import FilterCard from "../components/FilterCard.svelte";
  import {
    modrinthState,
    modrinthSearch,
    modrinthOpen,
    modrinthCloseDetail,
    modrinthInstall,
    toggleFavorite,
    isFavorite,
    importModpackFile,
    importState,
    type ModrinthKind,
  } from "../store.svelte";
  import { bytes } from "../format";
  import type { SearchHit, ProjectVersion } from "../types";

  /* 单个 Modrinth 分区面板 = ZL2 搜索屏 1:1（SearchAddonScreen 源码同构）：
     Row[ 结果列表(weight 7) | 筛选面板(weight 3) ]。
     筛选面板 = ZL2 SearchFilter（download/addon/elements/_Search.Filter.kt）：
     搜索名称 / 游戏版本（热门版本建议下拉）→ 搜索平台 → 排序方式 → 分类（多选）→
     加载器（单选，模组/整合包启用，enableModLoader 同款）→ 整合包导入按钮（extraFilter）。
     分类/加载器数据取自 Modrinth 官方 tag API（真实数据静态内嵌）。 */
  let { kind }: { kind: ModrinthKind } = $props();

  const kindMeta: Record<ModrinthKind, { label: string; dir: string }> = {
    mod: { label: "模组", dir: "mods/" },
    resourcepack: { label: "资源包", dir: "resourcepacks/" },
    shaderpack: { label: "光影", dir: "shaderpacks/" },
    modpack: { label: "整合包", dir: "自动创建版本" },
  };

  /* 排序方式：ZL2 PlatformSortField 枚举顺序（相关/下载量/人气/最新发布/最近更新） */
  const sortItems = [
    { id: "relevance", label: "相关度" },
    { id: "downloads", label: "下载量" },
    { id: "follows", label: "人气" },
    { id: "newest", label: "最新发布" },
    { id: "updated", label: "最近更新" },
  ];

  /* 加载器：ZL2 modrinthModLoaderFilters（Fabric/Forge/NeoForge/Quilt） */
  const modloaderItems = [
    { id: "fabric", label: "Fabric" },
    { id: "forge", label: "Forge" },
    { id: "neoforge", label: "NeoForge" },
    { id: "quilt", label: "Quilt" },
  ];

  /* 平台：ZL2 Platform 枚举（CurseForge 需官方密钥，接入排期中——诚实差距项） */
  const platformItems = [
    { id: "modrinth", label: "Modrinth" },
    { id: "curseforge", label: "CurseForge" },
  ];

  /* 分类（Modrinth v2 /tag/category 真实数据 + 中文标签，按分区取用） */
  const categoriesByKind: Record<ModrinthKind, { id: string; label: string }[]> = {
    mod: [
      { id: "adventure", label: "冒险" },
      { id: "cursed", label: "诅咒" },
      { id: "decoration", label: "装饰" },
      { id: "economy", label: "经济" },
      { id: "equipment", label: "装备" },
      { id: "food", label: "食物" },
      { id: "game-mechanics", label: "游戏机制" },
      { id: "library", label: "支持库" },
      { id: "magic", label: "魔法" },
      { id: "management", label: "管理" },
      { id: "minigame", label: "小游戏" },
      { id: "mobs", label: "生物" },
      { id: "optimization", label: "优化" },
      { id: "social", label: "社交" },
      { id: "storage", label: "存储" },
      { id: "technology", label: "科技" },
      { id: "transportation", label: "运输" },
      { id: "utility", label: "实用" },
      { id: "worldgen", label: "世界生成" },
    ],
    modpack: [
      { id: "adventure", label: "冒险" },
      { id: "challenging", label: "挑战" },
      { id: "combat", label: "战斗" },
      { id: "kitchen-sink", label: "大杂烩" },
      { id: "lightweight", label: "轻量" },
      { id: "magic", label: "魔法" },
      { id: "multiplayer", label: "多人" },
      { id: "optimization", label: "优化" },
      { id: "quests", label: "任务" },
      { id: "technology", label: "科技" },
    ],
    resourcepack: [
      { id: "8x-", label: "8x 以下" },
      { id: "16x", label: "16x" },
      { id: "32x", label: "32x" },
      { id: "48x", label: "48x" },
      { id: "64x", label: "64x" },
      { id: "128x", label: "128x" },
      { id: "256x", label: "256x" },
      { id: "512x+", label: "512x 以上" },
      { id: "audio", label: "音效" },
      { id: "blocks", label: "方块" },
      { id: "combat", label: "战斗" },
      { id: "core-shaders", label: "核心着色器" },
      { id: "cursed", label: "诅咒" },
      { id: "decoration", label: "装饰" },
      { id: "entities", label: "实体" },
      { id: "environment", label: "环境" },
      { id: "equipment", label: "装备" },
      { id: "fonts", label: "字体" },
      { id: "gui", label: "界面" },
      { id: "items", label: "物品" },
      { id: "locale", label: "本地化" },
      { id: "modded", label: "模组化" },
      { id: "models", label: "模型" },
      { id: "realistic", label: "写实" },
      { id: "simplistic", label: "简约" },
      { id: "themed", label: "主题" },
      { id: "tweaks", label: "调整" },
      { id: "utility", label: "实用" },
      { id: "vanilla-like", label: "原版风格" },
    ],
    shaderpack: [
      { id: "atmosphere", label: "大气" },
      { id: "bloom", label: "泛光" },
      { id: "cartoon", label: "卡通" },
      { id: "colored-lighting", label: "彩色光照" },
      { id: "cursed", label: "诅咒" },
      { id: "fantasy", label: "奇幻" },
      { id: "foliage", label: "植被" },
      { id: "high", label: "高端" },
      { id: "low", label: "低端" },
      { id: "medium", label: "中端" },
      { id: "path-tracing", label: "路径追踪" },
      { id: "pbr", label: "PBR" },
      { id: "potato", label: "极低配" },
      { id: "realistic", label: "写实" },
      { id: "reflections", label: "反射" },
      { id: "screenshot", label: "截图" },
      { id: "semi-realistic", label: "半写实" },
      { id: "shadows", label: "阴影" },
      { id: "vanilla-like", label: "原版风格" },
    ],
  };

  /* 游戏版本建议：ZL2 popularVersions 同款列表（输入过滤 / 空时全量，取 20 条） */
  const POPULAR_VERSIONS = [
    "26.3", "26.2", "26.1",
    "1.21.11", "1.21.4", "1.21.1",
    "1.20.4", "1.20.1",
    "1.19.4", "1.19.2",
    "1.18.2",
    "1.16.5",
    "1.12.2",
    "1.8.9",
    "1.7.10",
  ];

  let queryInput = $state("");
  let gvFocused = $state(false);
  const gvSuggestions = $derived.by(() => {
    const q = modrinthState.gameVersions.trim().toLowerCase();
    const list = q
      ? POPULAR_VERSIONS.filter((v) => v.toLowerCase().includes(q))
      : POPULAR_VERSIONS;
    return list.slice(0, 20);
  });

  /* 切到本分区时未加载过则自动搜索；分类/加载器为分区级筛选，切分区时清空（ZL2
     换平台时 copy(categories = emptyList(), modloader = null) 同款语义） */
  $effect(() => {
    if (modrinthState.lastKind !== kind) {
      modrinthState.categories = [];
      modrinthState.loader = null;
      void modrinthSearch(kind);
    }
  });

  function submitSearch() {
    modrinthState.query = queryInput;
    void modrinthSearch(kind);
  }
  function setSort(ids: string[]) {
    const id = ids[0];
    if (!id || id === modrinthState.sort) return;
    modrinthState.sort = id;
    void modrinthSearch(kind);
  }
  function setCategories(ids: string[]) {
    modrinthState.categories = ids;
    void modrinthSearch(kind);
  }
  function setLoader(ids: string[]) {
    modrinthState.loader = ids[0] ?? null;
    void modrinthSearch(kind);
  }
  function pickGvSuggestion(v: string) {
    modrinthState.gameVersions = v;
    gvFocused = false;
    void modrinthSearch(kind);
  }

  function fmtDl(n: number): string {
    if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(1)}M`;
    if (n >= 1_000) return `${(n / 1_000).toFixed(0)}K`;
    return String(n);
  }

  function install(v: ProjectVersion) {
    void modrinthInstall(v.id, kind);
  }

  /* 轻量 Markdown → 纯文本（详情完整描述展示；ZL2 详情页展示完整描述） */
  function mdToText(md: string): string {
    return md
      .replace(/!\[[^\]]*\]\([^)]*\)/g, "")
      .replace(/\[([^\]]*)\]\([^)]*\)/g, "$1")
      .replace(/^#{1,6}\s+/gm, "")
      .replace(/[*_]{1,3}([^*_]+)[*_]{1,3}/g, "$1")
      .replace(/`{1,3}([^`]*)`{1,3}/g, "$1")
      .replace(/^>\s?/gm, "")
      .replace(/\n{3,}/g, "\n\n")
      .trim();
  }

  function webLink(hit: SearchHit): string {
    return `https://modrinth.com/${kind}/${hit.slug}`;
  }

  /* ---- 整合包本地导入（ZL2 extraFilter：筛选面板底部「导入整合包」按钮卡） ---- */
  let fileInput = $state<HTMLInputElement | null>(null);
  function pickModpack() {
    fileInput?.click();
  }
  async function onModpackPicked(e: Event) {
    const input = e.target as HTMLInputElement;
    const file = input.files?.[0];
    if (file) await importModpackFile(file);
    input.value = "";
  }
</script>

<div class="mr-layout rise" style="--i:1">
  <!-- 结果列表（ZL2 ResultListLayout，weight 7） -->
  <div class="mr-results">
    <div class="kv">
      <span class="kv-key">安装作用域</span>
      <span class="kv-val">{kindMeta[kind].dir}</span>
    </div>
    <div class="version-list">
      {#if modrinthState.loading}
        <div class="list-note">搜索中…</div>
      {:else if modrinthState.error}
        <div class="list-note">搜索失败：{modrinthState.error}</div>
      {:else if (modrinthState.hits ?? []).length === 0}
        <div class="list-note">没有匹配的 {kindMeta[kind].label}</div>
      {:else}
        {#each (modrinthState.hits ?? []).slice(0, modrinthState.shown) as h (h.project_id)}
          <div class="v-row" style="align-items:flex-start">
            {#if h.icon_url}
              <img class="mr-icon" src={h.icon_url} alt={h.title} loading="lazy" />
            {:else}
              <span class="avatar avatar-sm">{h.title.slice(0, 1).toUpperCase()}</span>
            {/if}
            <div style="flex:1;min-width:0">
              <div class="v-name" style="min-width:auto">{h.title}</div>
              <div class="hint" style="margin-top:2px">{h.description}</div>
            </div>
            <span class="v-badges">
              <span class="badge badge-dim">↓ {fmtDl(h.downloads)}</span>
              {#if h.display_categories[0]}
                <span class="badge badge-dim">{h.display_categories[0]}</span>
              {/if}
            </span>
            <span class="v-actions">
              <button class="btn btn-sm btn-primary" onclick={() => modrinthOpen(h, kind)}>版本列表</button>
            </span>
          </div>
        {/each}
        {#if modrinthState.shown < (modrinthState.hits ?? []).length}
          <div class="load-more-row">
            <button class="btn btn-ghost" onclick={() => (modrinthState.shown += 20)}>
              加载更多（{Math.min(modrinthState.shown, modrinthState.hits?.length ?? 0)} / {modrinthState.hits?.length ?? 0}）
            </button>
          </div>
        {/if}
      {/if}
    </div>
  </div>

  <!-- 筛选面板（ZL2 SearchFilter，weight 3） -->
  <aside class="mr-filter" aria-label="搜索筛选">
    <div class="mr-field">
      <input
        placeholder={`搜索 ${kindMeta[kind].label}名称，如 sodium`}
        autocomplete="off"
        bind:value={queryInput}
        onkeydown={(e) => e.key === "Enter" && submitSearch()}
      />
      <button class="btn btn-sm btn-primary" aria-label="搜索" onclick={submitSearch}>
        <Icon name="search" />
      </button>
    </div>

    <!-- 游戏版本（SuggestionsText 同款：聚焦弹热门版本建议） -->
    <div class="mr-field mr-gv">
      <input
        placeholder="游戏版本，如 1.20.4"
        autocomplete="off"
        bind:value={modrinthState.gameVersions}
        onfocus={() => (gvFocused = true)}
        onblur={() => setTimeout(() => (gvFocused = false), 150)}
        onkeydown={(e) => e.key === "Enter" && submitSearch()}
      />
      {#if gvFocused && gvSuggestions.length > 0}
        <div class="mr-suggest">
          {#each gvSuggestions as v (v)}
            <button
              class="mr-suggest-item"
              onmousedown={(e) => e.preventDefault()}
              onclick={() => pickGvSuggestion(v)}
            >
              {v}
            </button>
          {/each}
        </div>
      {/if}
    </div>

    <!-- 搜索平台（ZL2 PlatformListLayout：单选卡；CurseForge 需密钥暂不可用） -->
    <FilterCard
      title="搜索平台"
      items={platformItems}
      mode="single"
      clearable={false}
      selected={["modrinth"]}
      onSelection={() => {}}
      disabledIds={["curseforge"]}
      disabledNote="需 API 密钥，接入排期中"
    />

    <!-- 排序方式（ZL2 PlatformSortField：单选，不可清除） -->
    <FilterCard
      title="排序方式"
      items={sortItems}
      mode="single"
      clearable={false}
      selected={[modrinthState.sort]}
      onSelection={setSort}
    />

    <!-- 分类（ZL2 FilterListLayout 多选卡：选后立即重搜） -->
    <FilterCard
      title="分类"
      items={categoriesByKind[kind]}
      mode="multiple"
      clearable={true}
      selected={modrinthState.categories}
      onSelection={setCategories}
    />

    <!-- 加载器（ZL2 enableModLoader：模组/整合包分区启用，单选） -->
    {#if kind === "mod" || kind === "modpack"}
      <FilterCard
        title="加载器"
        items={modloaderItems}
        mode="single"
        clearable={true}
        selected={modrinthState.loader ? [modrinthState.loader] : []}
        onSelection={setLoader}
      />
    {/if}

    <!-- 整合包导入（ZL2 extraFilter 同款：筛选面板底部按钮卡） -->
    {#if kind === "modpack"}
      <input
        bind:this={fileInput}
        type="file"
        accept=".mrpack,.zip,application/zip,application/octet-stream"
        style="display:none"
        onchange={onModpackPicked}
      />
      <button class="mr-import" disabled={importState.busy} onclick={pickModpack}>
        {importState.busy ? `导入中（${importState.fileName}）…` : "导入整合包"}
      </button>
    {/if}
  </aside>
</div>

{#if modrinthState.detail}
  <div class="card panel" in:fade={{ duration: 160 }}>
    <div class="card-title-row">
      <Icon name="cube" />
      <h3>{modrinthState.detail.hit.title} · 版本列表</h3>
      <span class="title-spacer"></span>
      <button
        class="btn btn-sm {isFavorite(modrinthState.detail.hit.project_id) ? 'btn-primary' : 'btn-ghost'}"
        onclick={() => toggleFavorite(modrinthState.detail.hit, kind)}
      >
        {isFavorite(modrinthState.detail.hit.project_id) ? "已收藏" : "收藏"}
      </button>
      <button class="btn btn-sm btn-ghost" onclick={modrinthCloseDetail}>关闭</button>
    </div>
    {#if modrinthState.detail.project}
      <div class="mr-detail-head">
        {#if modrinthState.detail.project.icon_url}
          <img class="mr-icon mr-icon-lg" src={modrinthState.detail.project.icon_url} alt={modrinthState.detail.project.title} />
        {:else}
          <span class="avatar">{modrinthState.detail.hit.title.slice(0, 1).toUpperCase()}</span>
        {/if}
        <div style="flex:1;min-width:0">
          <div class="v-name" style="min-width:auto">{modrinthState.detail.project.title}</div>
          <div class="hint" style="margin-top:2px">{modrinthState.detail.project.description}</div>
          <div class="mr-links">
            <span class="badge badge-dim">↓ {fmtDl(modrinthState.detail.project.downloads)}</span>
            <span class="badge badge-dim">@{modrinthState.detail.hit.author}</span>
            <a class="mr-link" href={webLink(modrinthState.detail.hit)} target="_blank" rel="noreferrer">原站主页 ↗</a>
          </div>
        </div>
      </div>
      {#if modrinthState.detail.project.gallery.length}
        <div class="mr-gallery">
          {#each modrinthState.detail.project.gallery.slice(0, 6) as g (g.url)}
            <img src={g.url} alt={g.title ?? "截图"} loading="lazy" title={g.description ?? g.title ?? ""} />
          {/each}
        </div>
      {/if}
      {#if modrinthState.detail.project.body}
        <div class="mr-body">{mdToText(modrinthState.detail.project.body)}</div>
      {/if}
    {/if}
    {#if modrinthState.detailLoading}
      <div class="list-note">版本加载中…</div>
    {:else}
      {#each modrinthState.detail.versions as v (v.id)}
        <div class="v-row">
          <span class="v-name" style="min-width:auto">{v.version_number}</span>
          <span class="v-badges">
            {#if v.featured}<span class="badge badge-ok">推荐</span>{/if}
            <span class="badge badge-dim">{v.game_versions.slice(0, 2).join(" / ")}</span>
            <span class="badge badge-dim">{v.loaders.join(" / ")}</span>
            {#if v.dependencies.some((d) => d.dependency_type === "required")}
              <span class="badge badge-warn">{v.dependencies.filter((d) => d.dependency_type === "required").length} 个依赖</span>
            {/if}
            <span class="badge badge-dim">{bytes(v.files[0]?.size ?? 0)}</span>
          </span>
          <span class="v-actions">
            <button class="btn btn-sm btn-primary" onclick={() => install(v)}>
              一键安装
            </button>
          </span>
        </div>
      {:else}
        <div class="list-note">没有匹配当前筛选的版本</div>
      {/each}
    {/if}
    <p class="hint">一键安装：自动解析并下载全部必需依赖，文件名已存在则跳过（不覆盖你的文件）</p>
  </div>
{/if}

<ProgressCard
  title={`Modrinth ${kindMeta[kind].label}`}
  stage={modrinthState.progress.stage}
  percent={modrinthState.progress.percent}
  current={0}
  total={0}
  file={modrinthState.progress.file}
  visible={modrinthState.progress.visible}
  status={modrinthState.progress.status}
/>

<style>
  /* ZL2 搜索屏 Row[结果 7 | 筛选 3] 布局 */
  .mr-layout {
    display: flex;
    gap: 14px;
    align-items: stretch;
  }
  .mr-results {
    flex: 7;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .mr-filter {
    flex: 3;
    min-width: 0;
    max-width: 300px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  /* SuggestionsText 同款：输入框 + 尾部搜索按钮 */
  .mr-field {
    display: flex;
    gap: 6px;
    position: relative;
  }
  .mr-field input {
    flex: 1;
    min-width: 0;
  }
  .mr-gv {
    display: block;
  }
  .mr-gv input {
    width: 100%;
  }
  .mr-suggest {
    position: absolute;
    top: calc(100% + 4px);
    left: 0;
    right: 0;
    z-index: 20;
    background: var(--bg-panel);
    border: var(--border-w) solid var(--border);
    border-radius: var(--r-md, 12px);
    box-shadow: var(--shadow-pop);
    max-height: 240px;
    overflow-y: auto;
    padding: 4px;
  }
  .mr-suggest-item {
    display: block;
    width: 100%;
    padding: 7px 10px;
    border: none;
    border-radius: var(--r-sm, 8px);
    background: transparent;
    color: var(--text);
    text-align: left;
    font-size: 13px;
    cursor: pointer;
  }
  .mr-suggest-item:hover {
    background: var(--bg-hover);
  }
  /* 整合包导入按钮卡（ZL2 extraFilter：BaseFilterLayout onClick 同款） */
  .mr-import {
    padding: 13px 16px;
    border: var(--border-w) solid var(--border-dim);
    border-radius: var(--r-md, 14px);
    background: var(--bg-panel);
    color: var(--text);
    font-weight: 700;
    font-size: 13.5px;
    cursor: pointer;
  }
  .mr-import:hover:not(:disabled) {
    border-color: var(--accent);
    color: var(--accent);
  }
  .mr-import:disabled {
    opacity: 0.6;
    cursor: default;
  }
  /* 窄屏：筛选面板移到结果上方（保持完整筛选能力，ZL2 手机端同内容） */
  @media (max-width: 880px) {
    .mr-layout {
      flex-direction: column-reverse;
    }
    .mr-filter {
      max-width: none;
    }
  }
</style>
