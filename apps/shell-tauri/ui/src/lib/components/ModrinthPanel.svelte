<script lang="ts">
  import { fade } from "svelte/transition";
  import Icon from "../components/Icon.svelte";
  import FilterCard from "../components/FilterCard.svelte";
  import DownloadDialog from "../components/DownloadDialog.svelte";
  import {
    modrinthState,
    modrinthSearch,
    modrinthOpen,
    modrinthCloseDetail,
    addonInstall,
    toggleFavorite,
    isFavorite,
    isAddonInstalled,
    setAddonPlatform,
    platformOf,
    isNativePlatform,
    isAggregatePlatform,
    isRustPlatform,
    resolveHitPlatform,
    pickQuickVersion,
    importModpackFile,
    importState,
    instancesState,
    toast,
    versionsState,
    resolveIcon,
    type ModrinthKind,
    type AddonPlatform,
  } from "../store.svelte";
  import { CF_CATEGORIES, CF_LOADERS, MR_CATEGORIES, MR_FEATURES, MR_LOADERS } from "../cf-data";
  import { bytes } from "../format";
  import type { SearchHit, ProjectVersion, AddonInstallPlan } from "../types";

  /* 单个资源分区面板 = 参照实现 搜索屏 + 详情屏 1:1（源码同构）：
     搜索屏：Row[ 结果列表(weight 7) | 筛选面板(weight 3) ]（SearchAddonScreen +
     _Search.Filter.kt）；筛选面板 = 搜索名 / 游戏版本建议 → 搜索平台 → 排序 →
     分类（多选）→ 加载器（单选，模组/整合包启用）→ 整合包导入（extraFilter）。
     详情屏：Row[ 版本列表(6.5) | 项目信息(3.5) ]（DownloadAddonScreen 同款）：
     版本区 = 只看MC正式版 CheckChip + 搜索MC版本输入（Versions 同构），
     版本按「游戏版本 × 加载器」分组（VersionInfoMap 同构），适配当前版本自动滚动；
     版本行点击 = 参照实现 DownloadDialog（安装目标多选 + 依赖勾选）。
     分类/加载器数据 = 参照实现 枚举逐字提取（cf-data.ts，脚本生成）。 */
  let { kind }: { kind: ModrinthKind } = $props();

  /* portal：详情覆盖层挂 document.body（卡片祖先带 .rise 动画 —— Chromium 在
     fill-mode:both 动画结束后把 to{transform:none} 报告为 identity matrix，
     会把 position:fixed 劫持为相对该祖先定位 —— DownloadDialog 同款处理） */
  function portal(node: HTMLElement) {
    document.body.appendChild(node);
    return {
      destroy() {
        node.remove();
      },
    };
  }

  const kindMeta: Record<ModrinthKind, { label: string; dir: string }> = {
    mod: { label: "模组", dir: "mods/" },
    resourcepack: { label: "资源包", dir: "resourcepacks/" },
    shaderpack: { label: "光影", dir: "shaderpacks/" },
    modpack: { label: "整合包", dir: "自动创建版本" },
    saves: { label: "存档", dir: "saves/" },
  };
  const platform = $derived(modrinthState.platforms[kind] ?? "java_aggregate");
  const platformItems = [
    { id: "java_aggregate", label: "Java 聚合 (MR + CF)" },
    { id: "rust_aggregate", label: "Rust MC 聚合 (Horizon .hmod)" },
    { id: "modrinth", label: "Modrinth (Java)" },
    { id: "curseforge", label: "CurseForge (Java)" },
    { id: "nclr", label: "Horizon WASM (.hmod)" },
    { id: "horizon", label: "Horizon (.hmod)" },
  ];
  const PLATFORM_LABELS: Record<AddonPlatform, string> = {
    java_aggregate: "Java 聚合",
    rust_aggregate: "Rust MC 聚合",
    modrinth: "Modrinth",
    curseforge: "CurseForge",
    sunrise: "Sunrise (.smod)",
    sunrise_aot: "Sunrise AOT (.smod WASM)",
    horizon: "Horizon (.hmod)",
    nclr: "Horizon WASM (.hmod)",
  };
  const SOURCE_SHORT_LABELS: Record<string, { label: string; cls: string }> = {
    modrinth: { label: "Modrinth", cls: "badge-ok" },
    curseforge: { label: "CurseForge", cls: "badge-warn" },
    nclr: { label: "Horizon WASM", cls: "badge-purple" },
    horizon: { label: "Horizon", cls: "badge-dim" },
    sunrise_aot: { label: "Sunrise AOT", cls: "badge-ok" },
    sunrise: { label: "Sunrise", cls: "badge-dim" },
  };
  /* 每分区可用平台：
     - mod：双聚合（Java 聚合 + Rust MC 聚合）与 5 单源全可用
     - resourcepack / shaderpack：Java 聚合 / Modrinth / CurseForge / Horizon
     - modpack：Java 聚合 / Modrinth / CurseForge
     - saves：仅 CurseForge */
  const platformDisabled = $derived.by(() => {
    if (kind === "saves") {
      return ["java_aggregate", "rust_aggregate", "modrinth", "sunrise_aot", "sunrise", "horizon", "nclr"];
    }
    if (kind === "modpack") return ["rust_aggregate", "sunrise_aot", "sunrise", "horizon", "nclr"];
    if (kind === "resourcepack" || kind === "shaderpack") {
      return ["rust_aggregate", "sunrise_aot", "sunrise", "nclr"];
    }
    return [];
  });
  const platformDisabledNote = $derived.by(() => {
    if (kind === "saves") return "仅 CurseForge 有存档分类";
    if (kind === "modpack") return "Rust MC 源暂无整合包";
    if (kind === "resourcepack" || kind === "shaderpack") return "该源仅提供模组（可选 Java 聚合或 Horizon）";
    return "";
  });

  /* 统一 JIT 运行需求标注（Java 模组/整合包需 JIT；WASM/纯内容/资源/光影无需 JIT；原生 Rust 需编译） */
  function jitBadgeOf(
    hit: { jit_requirement?: string; jit_label?: string; jit_note?: string },
    plat: AddonPlatform,
    k: ModrinthKind,
  ): { label: string; cls: string; title: string } {
    if (hit.jit_requirement === "none") {
      return {
        label: hit.jit_label ?? "无需 JIT",
        cls: "badge-ok",
        title: hit.jit_note ?? "无需 JIT，可在 iOS（pulley64 解释器 / 纯数据）直接运行",
      };
    }
    if (hit.jit_requirement === "native_build") {
      return {
        label: hit.jit_label ?? "仅桌面编译",
        cls: "badge-warn",
        title: hit.jit_note ?? "原生 Rust 源码模组（需桌面端或 CI 预编译），在 iOS/Android 移动端不会执行代码",
      };
    }
    if (hit.jit_requirement === "horizon_legacy") {
      return {
        label: hit.jit_label ?? "Horizon v1 兼容桥",
        cls: "badge-ok",
        title: hit.jit_note ?? "基于 Horizon WASM 接口（horizon::host），由 Rust 26.3 引擎在移动端直跑",
      };
    }
    if (hit.jit_requirement === "required") {
      return {
        label: hit.jit_label ?? "需要 JIT",
        cls: "badge-warn",
        title: hit.jit_note ?? "Java 字节码模组，在 iOS 上运行需要 JIT 支持",
      };
    }
    if (plat === "modrinth" || plat === "curseforge") {
      if (k === "mod" || k === "modpack") {
        return {
          label: "需要 JIT",
          cls: "badge-warn",
          title: "Java .jar 模组依赖 JVM，在 iOS 上运行需要 JIT 支持",
        };
      }
      return {
        label: "无需 JIT",
        cls: "badge-ok",
        title: "纯资源/光影/存档文件，无需 JIT",
      };
    }
    return {
      label: "无需 JIT",
      cls: "badge-ok",
      title: "原生/WASM 模组运行无需 JIT",
    };
  }

  /* 分类（参照实现 枚举逐字提取：Modrinth mod 分区含 Features 补充分类） */
  const categories = $derived.by(() => {
    if (platform === "curseforge") return CF_CATEGORIES[kind] ?? [];
    if (kind === "mod") return [...(MR_CATEGORIES.mod ?? []), ...MR_FEATURES];
    return MR_CATEGORIES[kind] ?? [];
  });
  /* 加载器 / 运行类型筛选（原生/WASM 源提供免 JIT 直跑 / 原生 Rust 筛选） */
  const NATIVE_LOADERS: Record<string, { id: string; label: string }[]> = {
    rust_aggregate: [
      { id: "jit_free", label: "仅看免 JIT 直跑 (WASM/内容)" },
      { id: "wasm", label: "WASM 模组 (.hmod)" },
      { id: "native_build", label: "原生 Rust (需编译)" },
    ],
    sunrise: [
      { id: "jit_free", label: "仅看免 JIT 直跑 (.smod 内容)" },
      { id: "native_build", label: "原生 Rust (.smod 需编译)" },
    ],
    horizon: [
      { id: "jit_free", label: "仅看免 JIT 直跑 (WASM/数据)" },
      { id: "wasm", label: "WASM 模组 (.hmod)" },
      { id: "native_build", label: "原生 Rust (.hmod 需编译)" },
    ],
    sunrise_aot: [
      { id: "jit_free", label: "全量 AOT WASM 移动端直跑 (.smod)" },
    ],
    nclr: [
      { id: "jit_free", label: "仅看免 JIT 直跑 (Horizon WASM)" },
    ],
  };
  const loaderItems = $derived(
    isRustPlatform(platform)
      ? NATIVE_LOADERS[platform] ?? []
      : platform === "curseforge"
        ? CF_LOADERS.map((l) => ({ id: l.id, label: l.label }))
        : MR_LOADERS,
  );

  /* 排序方式：参照实现 PlatformSortField 枚举顺序（相关/下载量/人气/最新创建/最近更新） */
  const sortItems = [
    { id: "relevance", label: "相关度" },
    { id: "downloads", label: "下载量" },
    { id: "popularity", label: "人气" },
    { id: "newest", label: "最新发布" },
    { id: "updated", label: "最近更新" },
  ];

  /* 游戏版本建议：参照实现 popularVersions 同款列表（输入过滤 / 空时全量，取 20 条） */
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

  /* 切到本分区时未加载过则自动搜索；分类/加载器为分区级筛选，切分区时清空（参照实现
     换平台时 copy(categories = emptyList(), modloader = null) 同款语义）。
     存档分区固定 CurseForge（参照实现 PlatformClasses.SAVES.modrinth = null：搜索屏
     直接以 CurseForge 打开，SearchSavesScreen 同款）。 */
  $effect(() => {
    if (modrinthState.lastKind !== kind) {
      const curPlat = platformOf(kind);
      if (kind === "saves" && curPlat !== "curseforge") {
        setAddonPlatform(kind, "curseforge");
      } else if (platformDisabled.includes(curPlat)) {
        setAddonPlatform(kind, "java_aggregate");
      }
      modrinthState.categories = [];
      modrinthState.loader = null;
      /* 换分区关闭上一项目的详情（参照实现 详情是分区导航屏的子页：换屏即销毁） */
      if (modrinthState.detail && modrinthState.detail.kind !== kind) {
        modrinthCloseDetail();
      }
      void modrinthSearch(kind);
    }
  });

  function submitSearch() {
    modrinthState.query = queryInput;
    void modrinthSearch(kind);
  }
  function setPlatform(ids: string[]) {
    const id = ids[0];
    if (!id || id === platform || platformDisabled.includes(id)) return;
    setAddonPlatform(kind, id as AddonPlatform);
    modrinthState.categories = [];
    modrinthState.loader = null;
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

  /* ---- 详情页：版本行（参照实现 Versions + VersionInfoMap 同构） ---- */
  const curInst = $derived(
    (instancesState.list ?? []).find((i) => i.id === instancesState.selectedId) ?? null,
  );
  let showOnlyRelease = $state(false);
  let mcSearch = $state("");
  const releaseVersions = $derived(
    new Set((versionsState.list ?? []).filter((v) => v.type === "release").map((v) => v.id)),
  );

  interface VersionRow {
    gv: string;
    loader: string | null;
    version: ProjectVersion;
    adapted: boolean;
  }
  const detailRows = $derived.by(() => {
    const versions = modrinthState.detail?.versions ?? [];
    const rows: VersionRow[] = [];
    const seen = new Set<string>();
    for (const v of versions) {
      const gvs = v.game_versions.filter((g) => !showOnlyRelease || releaseVersions.has(g));
      const gvsFiltered = mcSearch.trim() ? gvs.filter((g) => g.includes(mcSearch.trim())) : gvs;
      const loaders = v.loaders.length > 0 ? v.loaders : [null];
      for (const gv of gvsFiltered) {
        for (const loader of loaders) {
          const key = `${gv}_${loader}`;
          if (seen.has(key)) continue;
          seen.add(key);
          rows.push({
            gv,
            loader,
            version: v,
            adapted: !!curInst && gv === curInst.mcVersion,
          });
        }
      }
    }
    return rows;
  });
  const versionsBox: { box: HTMLDivElement | null } = { box: null };
  $effect(() => {
    /* 自动滚动到适配当前游戏版本的资源版本（参照实现 Versions LaunchedEffect 同款） */
    if (!modrinthState.detail) return;
    const firstAdapted = detailRows.findIndex((r) => r.adapted);
    if (firstAdapted >= 0 && versionsBox.box) {
      const el = versionsBox.box.querySelector<HTMLElement>(`[data-row="${firstAdapted}"]`);
      el?.scrollIntoView({ block: "center" });
    }
  });

  /* ---- 下载对话框（参照实现 DownloadDialog：版本行点击 / 快速下载入口） ---- */
  let dialogOpen = $state(false);
  let dialogVersion = $state<ProjectVersion | null>(null);
  /* 依赖项目元数据懒解析（参照实现 cachedDependencyProject 同款：标题/图标展示；
     CF 依赖同时解析其最新文件 id，供勾选安装） */
  const depMeta = $state<
    Record<string, { title: string; icon: string | null; fileId?: string; versionName?: string; loading?: boolean }>
  >({});
  function resolveDepMeta(v: ProjectVersion) {
    const plat = modrinthState.detail?.platform;
    const gv = v.game_versions[0] || undefined;
    const loader = v.loaders[0] || undefined;
    for (const d of v.dependencies) {
      if (d.dependency_type === "embedded") continue;
      const pid = d.project_id;
      if (!pid) continue;
      const cur = depMeta[pid];
      if (cur && (cur.loading || (cur.title && cur.title !== pid))) continue;
      depMeta[pid] = { title: "", icon: null, loading: true };
      if (plat === "curseforge") {
        void resolveCfDep(pid, gv, loader);
      } else {
        void resolveMrDep(pid);
      }
    }
  }
  async function resolveMrDep(pid: string) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const r = (await invoke("modrinth_project", { project: pid })) as {
        title?: string;
        name?: string;
        slug?: string;
        icon_url?: string | null;
      };
      const title = (r?.title ?? r?.name ?? r?.slug ?? "").trim();
      if (title) {
        depMeta[pid] = { title, icon: r?.icon_url ?? null, loading: false };
      } else {
        delete depMeta[pid];
      }
    } catch {
      /* 解析失败移除占位，下次打开可自动重试 */
      delete depMeta[pid];
    }
  }
  async function resolveCfDep(pid: string, gameVersion?: string, loader?: string) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const numId = Number(pid);
      const [projRes, filesRes] = await Promise.allSettled([
        invoke("curseforge_project", { projectId: numId }) as Promise<{
          name?: string;
          logo?: { thumbnailUrl?: string; url?: string } | null;
        }>,
        invoke("curseforge_versions", {
          projectId: numId,
          gameVersion: gameVersion ?? null,
          loader: loader ?? null,
        }) as Promise<Array<{ displayName?: string; fileName?: string; id?: number | string; releaseType?: number }>>,
      ]);
      let files = filesRes.status === "fulfilled" && Array.isArray(filesRes.value) ? filesRes.value : [];
      if (files.length === 0 && (gameVersion || loader)) {
        try {
          const all = (await invoke("curseforge_versions", { projectId: numId })) as Array<{
            displayName?: string;
            fileName?: string;
            id?: number | string;
            releaseType?: number;
          }>;
          if (Array.isArray(all)) files = all;
        } catch {
          /* ignore */
        }
      }
      const stable = files.find((f) => f.releaseType === 1) ?? files[0];
      const proj = projRes.status === "fulfilled" ? projRes.value : null;
      const title = (proj?.name ?? stable?.displayName ?? stable?.fileName ?? "").trim();
      if (title || stable?.id) {
        depMeta[pid] = {
          title: title || pid,
          icon: proj?.logo?.thumbnailUrl ?? proj?.logo?.url ?? null,
          fileId: stable?.id != null ? String(stable.id) : undefined,
          versionName: stable?.displayName ?? stable?.fileName ?? undefined,
          loading: false,
        };
      } else {
        delete depMeta[pid];
      }
    } catch {
      delete depMeta[pid];
    }
  }
  function openDialog(v: ProjectVersion) {
    dialogVersion = v;
    dialogOpen = true;
    /* 整合包内置模组由 .mrpack/manifest 自行管理，不需要拉取 Modrinth 依赖项目列表 */
    if (kind !== "modpack") resolveDepMeta(v);
  }
  /* 快速下载（参照实现 QuickDownload：结果卡右下角按钮 → 自动选适配版本 → 对话框；
     版本列表未开时先自行拉取，参照实现 同款自解析） */
  async function quickDownload(hit: SearchHit) {
    if (modrinthState.detail?.hit.project_id !== hit.project_id) {
      await modrinthOpen(hit, kind);
    }
    const versions = modrinthState.detail?.versions ?? [];
    const v = pickQuickVersion(versions, curInst?.mcVersion ?? "");
    if (v) openDialog(v);
  }
  async function onConfirm(plan: AddonInstallPlan) {
    dialogOpen = false;
    const ok = await addonInstall(plan);
    if (ok) {
      if (plan.kind === "modpack") {
        const label = plan.instanceName?.trim() || modrinthState.detail?.hit.title || "整合包";
        toast(`整合包「${label}」已加入右上角任务列表`, "ok");
      } else {
        toast(`已加入右上角任务列表（${plan.targets.length} 个目标版本）`, "ok");
      }
    }
  }

  /* 轻量 Markdown → 纯文本（详情完整描述展示；参照实现 详情页展示完整描述） */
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
  /* 参照实现 CurseForgeClassID.slug 同款：mod=mc-mods / modpack=modpacks /
     resourcepack=texture-packs / saves=worlds / shaderpack=shaders */
  const CF_SLUG_PATHS: Record<string, string> = {
    mod: "mc-mods",
    modpack: "modpacks",
    resourcepack: "texture-packs",
    saves: "worlds",
    shaderpack: "shaders",
  };
  function webLink(hit: SearchHit): string {
    if (hit.homepage) return hit.homepage;
    const eff = resolveHitPlatform(hit, platform);
    if (eff === "sunrise_aot") return "https://github.com/Gsjsjzhznsz/sunrise-aot-mods";
    if (eff === "sunrise") return `https://playsunrise.net/mods/${hit.slug}`;
    if (eff === "horizon") return "https://github.com/horizon-rust/horizon-mods";
    if (eff === "nclr") return "https://nclauncher.top";
    if (eff === "curseforge") {
      return `https://www.curseforge.com/minecraft/${CF_SLUG_PATHS[kind] ?? "mc-mods"}/${hit.slug}`;
    }
    return `https://modrinth.com/${kind}/${hit.slug}`;
  }

  /* ---- 整合包本地导入（参照实现 extraFilter：筛选面板底部「导入整合包」按钮卡） ---- */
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
  <!-- 结果列表（参照实现 ResultListLayout，weight 7） -->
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
        <div class="list-note">
          {#if platform === "nclr" && !modrinthState.query.trim()}
            Horizon WASM 模组源已连接（全量 .hmod · 无需 JIT），当前目录暂无已发布模组，上游发布后将自动同步。
          {:else}
            没有匹配的 {kindMeta[kind].label}
          {/if}
        </div>
      {:else}
        {#if modrinthState.cfLoading}
          <div class="list-note" style="text-align:left;padding:8px 12px;margin-bottom:6px">
            Modrinth 结果已就绪，CurseForge 正在后台加载合并…
          </div>
        {/if}
        {#if modrinthState.warnings.length > 0}
          <div class="list-note" style="text-align:left;padding:8px 12px;margin-bottom:6px">
            部分聚合源暂时不可用（已自动降级展示其余源）：{modrinthState.warnings.join("；")}
          </div>
        {/if}
        {#each (modrinthState.hits ?? []).slice(0, modrinthState.shown) as h ((h.source_platform ?? h.source ?? platform) + ":" + h.project_id)}
          {@const effPlatform = resolveHitPlatform(h, platform)}
          {@const jit = jitBadgeOf(h, effPlatform, kind)}
          {@const srcTag = isAggregatePlatform(platform) ? SOURCE_SHORT_LABELS[effPlatform] : null}
          <div class="mr-card" style="align-items:flex-start">
            {#if resolveIcon(h.icon_url)}
              <img class="mr-icon" src={resolveIcon(h.icon_url)} alt={h.title} loading="lazy" />
            {:else}
              <span class="avatar avatar-sm">{h.title.slice(0, 1).toUpperCase()}</span>
            {/if}
            <div class="mr-card-main">
              <div class="mr-card-title">
                <span class="v-name" style="min-width:auto">{h.title}</span>
                {#if srcTag}
                  <span class="badge {srcTag.cls}">{srcTag.label}</span>
                {/if}
                <span class="badge {jit.cls}" title={jit.title}>{jit.label}</span>
                {#if h.package_format}
                  <span class="badge badge-dim">{h.package_format}</span>
                {/if}
                {#if isAddonInstalled(effPlatform, h.project_id)}
                  <span class="badge badge-ok">已安装</span>
                {/if}
              </div>
              <div class="hint" style="margin-top:2px">{h.description}</div>
              <div class="mr-card-tags">
                {#if h.display_categories[0]}
                  <span class="badge badge-dim">{h.display_categories[0]}</span>
                {/if}
                <span class="badge badge-dim">↓ {fmtDl(h.downloads)}</span>
                <span class="badge badge-dim">@{h.author || "匿名"}</span>
              </div>
            </div>
            <span class="mr-card-actions">
              <!-- 参照实现 ResultProjectLayout：快速下载按钮（右下 ScalingIconButton 同位） -->
              <button
                class="btn-quick"
                aria-label={`快速下载 ${h.title}`}
                title="快速下载（自动选适配版本）"
                onclick={() => quickDownload(h)}
              >
                <Icon name="download" />
              </button>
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

  <!-- 筛选面板（参照实现 SearchFilter，weight 3） -->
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

    <!-- 搜索平台（参照实现 PlatformListLayout：单选卡；双平台可用，存档仅 CurseForge） -->
    <FilterCard
      title="搜索平台"
      items={platformItems}
      mode="single"
      clearable={false}
      selected={[platform]}
      onSelection={setPlatform}
      disabledIds={platformDisabled}
      disabledNote={platformDisabledNote}
    />

    <!-- 排序方式（参照实现 PlatformSortField：单选，不可清除） -->
    <FilterCard
      title="排序方式"
      items={sortItems}
      mode="single"
      clearable={false}
      selected={[modrinthState.sort]}
      onSelection={setSort}
    />

    <!-- 分类（参照实现 FilterListLayout 多选卡：选后立即重搜；CF 单选进 API） -->
    <FilterCard
      title="分类"
      items={categories}
      mode={platform === "curseforge" ? "single" : "multiple"}
      clearable={true}
      selected={modrinthState.categories}
      onSelection={setCategories}
    />

    <!-- 加载器（参照实现 enableModLoader：模组/整合包分区启用，单选） -->
    {#if kind === "mod" || kind === "modpack"}
      <FilterCard
        title={isRustPlatform(platform) ? "JIT / 类型" : "加载器"}
        items={loaderItems}
        mode="single"
        clearable={true}
        selected={modrinthState.loader ? [modrinthState.loader] : []}
        onSelection={setLoader}
      />
    {/if}

    <!-- 整合包导入（参照实现 extraFilter 同款：筛选面板底部按钮卡） -->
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
  <!-- 详情屏 = 全屏覆盖层（用户裁定 2026-11-29：点「版本列表」展开覆盖在屏幕上，
       不排在页面最下面）；内部 Row[ 版本列表(6.5) | 项目信息(3.5) ]
       （参照实现 DownloadAddonScreen 同款，独立屏 = 整屏导航语义） -->
  <div class="mr-detail-ov" use:portal>
    <div class="mr-detail rise" style="--i:1">
      <div class="mr-detail-head card panel">
      <div class="card-title-row">
        <Icon name="cube" />
        <h3>{modrinthState.detail.hit.title} · 版本列表</h3>
        <span class="title-spacer"></span>
        <button
          class="btn btn-sm {isFavorite(modrinthState.detail?.hit.project_id ?? '') ? 'btn-primary' : 'btn-ghost'}"
          onclick={() => modrinthState.detail && toggleFavorite(modrinthState.detail.hit, kind)}
        >
          {isFavorite(modrinthState.detail?.hit.project_id ?? '') ? "已收藏" : "收藏"}
        </button>
        <button class="btn btn-sm btn-ghost" onclick={modrinthCloseDetail}>关闭</button>
      </div>
      <div class="mr-detail-grid">
        <!-- 版本列表（weight 6.5） -->
        <div class="mr-versions">
          {#if modrinthState.detailLoading}
            <div class="list-note">版本加载中…</div>
          {:else}
            <!-- 简单过滤（参照实现 Versions：只看MC正式版 CheckChip + 搜索MC版本输入） -->
            <div class="mr-ver-filter">
              <button
                class="chip"
                class:active={showOnlyRelease}
                onclick={() => (showOnlyRelease = !showOnlyRelease)}
              >只看 MC 正式版</button>
              <div class="search-box mr-ver-search">
                <Icon name="search" />
                <input placeholder="搜索 MC 版本" autocomplete="off" bind:value={mcSearch} />
              </div>
            </div>
            <div class="mr-ver-box" bind:this={versionsBox.box}>
              {#if modrinthState.detailError}
                <div class="list-note" style="display:flex;flex-direction:column;gap:8px;align-items:center">
                  <span>版本列表加载失败：{modrinthState.detailError}</span>
                  <button
                    class="btn btn-sm btn-primary"
                    onclick={() => modrinthState.detail && modrinthOpen(modrinthState.detail.hit, kind)}
                  >
                    重试加载版本
                  </button>
                </div>
              {:else if detailRows.length === 0}
                <div class="list-note">没有匹配当前筛选的版本</div>
              {:else}
                {#each detailRows as row, i (row.gv + (row.loader ?? "") + row.version.id)}
                  <button
                    class="v-row v-row-click"
                    class:adapted={row.adapted}
                    data-row={i}
                    onclick={() => openDialog(row.version)}
                  >
                    <span class="v-name" style="min-width:auto">{row.gv}</span>
                    <span class="v-badges">
                      {#if row.loader}<span class="badge badge-dim">{row.loader}</span>{/if}
                      {#if row.adapted}<span class="badge badge-ok">适配当前</span>{/if}
                      <span class="badge badge-dim">{row.version.version_number}</span>
                      {#if row.version.dependencies.some((d) => d.dependency_type === "required")}
                        <span class="badge badge-warn">{row.version.dependencies.filter((d) => d.dependency_type === "required").length} 个依赖</span>
                      {/if}
                      <span class="badge badge-dim">{bytes(row.version.files[0]?.size ?? 0)}</span>
                      {#if isAddonInstalled(modrinthState.detail?.platform ?? "modrinth", modrinthState.detail?.hit.project_id ?? "")}
                        <span class="badge badge-ok">已安装</span>
                      {/if}
                    </span>
                    <span class="v-actions"><Icon name="download" /></span>
                  </button>
                {/each}
              {/if}
            </div>
          {/if}
        </div>

        <!-- 项目信息（weight 3.5；参照实现 ProjectInfo 同构） -->
        <div class="mr-info">
          {#if modrinthState.detail.project}
            {@const detailJit = jitBadgeOf(modrinthState.detail.project, modrinthState.detail.platform, kind)}
            <div class="mr-info-head">
              {#if resolveIcon(modrinthState.detail.project.icon_url)}
                <img class="mr-icon mr-icon-lg" src={resolveIcon(modrinthState.detail.project.icon_url)} alt={modrinthState.detail.project.title} />
              {:else}
                <span class="avatar">{modrinthState.detail.hit.title.slice(0, 1).toUpperCase()}</span>
              {/if}
              <div class="mr-info-meta">
                <div class="v-name" style="min-width:auto">{modrinthState.detail.project.title}</div>
                <div class="hint">{modrinthState.detail.project.description}</div>
                <div class="mr-links">
                  <span class="badge {detailJit.cls}" title={detailJit.title}>{detailJit.label}</span>
                  {#if modrinthState.detail.project.package_format}
                    <span class="badge badge-dim">{modrinthState.detail.project.package_format}</span>
                  {/if}
                  <span class="badge badge-dim">↓ {fmtDl(modrinthState.detail.project.downloads)}</span>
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
          {:else}
            <div class="list-note">项目信息加载中…</div>
          {/if}
        </div>
      </div>
    </div>
  </div>
</div>
{/if}

{#if dialogOpen && dialogVersion && modrinthState.detail}
  <DownloadDialog
    open={dialogOpen}
    kind={kind}
    platform={modrinthState.detail.platform}
    hit={modrinthState.detail.hit}
    version={dialogVersion}
    {depMeta}
    onClose={() => (dialogOpen = false)}
    onConfirm={onConfirm}
  />
{/if}


<style>
  /* 参照实现 搜索屏 Row[结果 7 | 筛选 3] 布局 */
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
  /* 整合包导入按钮卡（参照实现 extraFilter：BaseFilterLayout onClick 同款） */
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
  /* 结果卡（参照实现 ResultProjectLayout：图标 + 标题/标签 + 快速下载按钮同位） */
  .mr-card {
    display: flex;
    align-items: flex-start;
    gap: 12px;
    padding: 13px 18px;
    border-bottom: 1px solid var(--border-dim);
  }
  .mr-card-main {
    flex: 1;
    min-width: 0;
  }
  .mr-card-title {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }
  .mr-card-tags {
    display: flex;
    gap: 6px;
    flex-wrap: wrap;
    margin-top: 6px;
  }
  .mr-card-actions {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 2px;
  }
  .btn-quick {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 34px;
    height: 34px;
    padding: 0;
    border: var(--border-w) solid var(--border-dim);
    border-radius: var(--r-sm, 10px);
    background: var(--bg-inset);
    color: var(--accent);
    cursor: pointer;
  }
  .btn-quick:hover {
    border-color: var(--accent);
    background: var(--accent-dim, var(--bg-hover));
  }
  /* 详情屏（参照实现 DownloadAddonScreen Row[6.5|3.5]）= 全屏覆盖层：
     fixed inset 0 + 实底背景，盖住顶栏/内容/底栏（z 70：低于对话框 90 / Toast 100） */
  .mr-detail-ov {
    position: fixed;
    inset: 0;
    z-index: 70;
    background: var(--bg-app);
    overflow: hidden;
  }
  .mr-detail {
    height: 100%;
    width: 100%;
    /* 0.2.34 横屏适配：去掉 1100px 居中上限，覆盖层内容全宽贴两缘 */
    display: flex;
    flex-direction: column;
    padding: 10px 14px 12px;
    overflow: hidden;
  }
  /* 覆盖 base.css 全局 .mr-detail-head：改为面板容器撑满余高 */
  .mr-detail-head {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    align-items: stretch;
    gap: 10px;
    padding: 12px 14px;
    border-bottom: none;
    overflow: hidden;
  }
  .mr-detail-head :global(.card-title-row) { flex: none; }
  .mr-detail-grid {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: 6.5fr 3.5fr;
    gap: 14px;
    align-items: stretch;
    overflow: hidden;
  }
  @media (max-width: 880px) {
    .mr-detail-grid {
      grid-template-columns: 1fr;
      grid-template-rows: minmax(0, 1.4fr) minmax(0, 1fr);
    }
  }
  .mr-versions {
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .mr-ver-filter {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .mr-ver-search {
    flex: 1;
    min-width: 0;
  }
  .mr-ver-box {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    border: var(--border-w) solid var(--border);
    border-radius: var(--r-lg, 16px);
    background: var(--bg-panel);
  }
  .mr-ver-box .v-row.adapted {
    background: var(--accent-dim, var(--bg-hover));
  }
  .mr-info {
    min-width: 0;
    min-height: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding-right: 4px;
  }
  .mr-info-head {
    display: flex;
    gap: 12px;
    align-items: flex-start;
  }
  .mr-info-meta {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .mr-links {
    display: flex;
    gap: 8px;
    align-items: center;
    flex-wrap: wrap;
    margin-top: 4px;
  }
  .mr-link {
    color: var(--accent);
    font-size: 12.5px;
    text-decoration: none;
  }
  .mr-gallery {
    display: grid;
    grid-template-columns: repeat(2, 1fr);
    gap: 8px;
  }
  .mr-gallery img {
    width: 100%;
    aspect-ratio: 16 / 9;
    object-fit: cover;
    border-radius: var(--r-md, 12px);
    border: var(--border-w) solid var(--border-dim);
  }
  .mr-body {
    font-size: 13px;
    line-height: 1.65;
    color: var(--text-dim);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    max-height: 320px;
    overflow-y: auto;
  }
  /* 窄屏：筛选面板移到结果上方（保持完整筛选能力，参照实现 手机端同内容） */
  @media (max-width: 880px) {
    .mr-layout {
      flex-direction: column-reverse;
    }
    .mr-filter {
      max-width: none;
    }
  }
</style>
