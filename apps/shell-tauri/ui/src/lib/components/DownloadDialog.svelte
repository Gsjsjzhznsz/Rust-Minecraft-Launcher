<script lang="ts">
  import { fade } from "svelte/transition";
  import Icon from "./Icon.svelte";
  import { instancesState, isAddonInstalled, isRustPlatform, type AddonPlatform } from "../store.svelte";
  import { bytes } from "../format";
  import type { AddonInstallPlan, AddonKind, ProjectVersion, SearchHit } from "../types";

  /* 参照实现 下载确认对话框 1:1（_Download.Single.kt DownloadDialog 源码同构）：
     左列 = ChoseGameVersionLayout：安装目标版本多选（已装实例列表，
       默认勾选当前版本 —— 参照实现 selectedVersions 默认 = VersionsManager.currentVersion）；
     右列 = dependencyLayout：必选依赖（默认勾选、本地已装的默认不勾，
       参照实现 isModInstalled 同款默认状态）+ 可选依赖（手动勾选）；
     底部 = 取消 / 确认安装（依赖勾选由 UI 决定后传入安装计划）。 */
  let {
    open,
    kind,
    platform,
    hit,
    version,
    depMeta = {},
    onClose,
    onConfirm,
  }: {
    open: boolean;
    kind: AddonKind;
    platform: AddonPlatform;
    hit: SearchHit;
    version: ProjectVersion;
    depMeta?: Record<string, { title: string; icon: string | null; fileId?: string }>;
    onClose: () => void;
    onConfirm: (plan: AddonInstallPlan) => void;
  } = $props();

  const isCf = $derived(platform === "curseforge");
  const isModpack = $derived(kind === "modpack");
  /* 整合包内置模组由 .mrpack/manifest 自行管理，不在对话框展示 Modrinth 原始依赖 ID 列表 */
  const hasDeps = $derived(!isModpack && version.dependencies.length > 0);
  const PLATFORM_NAMES: Record<AddonPlatform, string> = {
    java_aggregate: "Java 聚合",
    rust_aggregate: "Rust MC 聚合",
    modrinth: "Modrinth",
    curseforge: "CurseForge",
    sunrise: "Sunrise (.smod)",
    horizon: "Horizon (.hmod)",
    nclr: "NCLR (.hmod WASM)",
  };
  const jitBadge = $derived.by(() => {
    if (hit.jit_requirement === "none") {
      return { label: hit.jit_label ?? "无需 JIT", cls: "badge-ok" };
    }
    if (hit.jit_requirement === "native_build") {
      return { label: hit.jit_label ?? "仅桌面编译", cls: "badge-warn" };
    }
    if (hit.jit_requirement === "horizon_legacy") {
      return { label: hit.jit_label ?? "Horizon 旧版 ABI", cls: "badge-err" };
    }
    if (hit.jit_requirement === "required") {
      return { label: hit.jit_label ?? "需要 JIT", cls: "badge-warn" };
    }
    if ((platform === "modrinth" || platform === "curseforge") && (kind === "mod" || kind === "modpack")) {
      return { label: "需要 JIT", cls: "badge-warn" };
    }
    return { label: "无需 JIT", cls: "badge-ok" };
  });

  /* portal：对话框挂 document.body（卡片祖先是 backdrop-filter/transform 容器，
     会把 position:fixed 劫持为相对定位 —— 参照实现 AppDialog 同样是窗口级浮层） */
  function portal(node: HTMLElement) {
    document.body.appendChild(node);
    return {
      destroy() {
        node.remove();
      },
    };
  }

  const SUNRISE_TARGET_ID = "__sunrise__";
  const allowSunriseTarget = $derived(kind !== "modpack");
  const isRustSource = $derived(isRustPlatform(platform));

  /* 整合包新建独立版本名称（类似 HMCL / PCL / Prism：默认「整合包名 版本号」，可自定义） */
  let modpackName = $state("");
  const modpackSeeded = $state({ v: "" });
  $effect(() => {
    const key = `${open}:${hit.project_id}:${version.id}:${kind}`;
    if (modpackSeeded.v !== key) {
      modpackSeeded.v = key;
      if (open && isModpack) {
        const ver = version.version_number?.trim() ?? "";
        modpackName = ver && !hit.title.includes(ver) ? `${hit.title} ${ver}` : hit.title;
      }
    }
  });

  /* 安装目标版本多选（Rust 源默认勾选 Sunrise；Java 源默认勾选当前 Java 实例） */
  const targets = $state<string[]>([]);
  const targetsSeeded = $state({ v: "" });
  $effect(() => {
    const cur = instancesState.selectedId;
    const key = `${open}:${cur}:${platform}:${kind}`;
    if (targetsSeeded.v !== key) {
      targetsSeeded.v = key;
      targets.length = 0;
      if (open) {
        if (isRustSource && allowSunriseTarget) {
          targets.push(SUNRISE_TARGET_ID);
        } else if (cur) {
          targets.push(cur);
        } else if (allowSunriseTarget) {
          targets.push(SUNRISE_TARGET_ID);
        }
      }
    }
  });
  function toggleTarget(id: string) {
    const i = targets.indexOf(id);
    if (i >= 0) targets.splice(i, 1);
    else targets.push(id);
  }

  /* 依赖勾选状态：required 默认勾选（已装默认不勾）、optional 默认不勾 */
  const depChecked = $state<Record<string, boolean>>({});
  const depsSeeded = $state({ v: "" });
  $effect(() => {
    const key = `${open}:${version.id}`;
    if (depsSeeded.v !== key) {
      depsSeeded.v = key;
      for (const k of Object.keys(depChecked)) delete depChecked[k];
      for (const d of version.dependencies) {
        const pid = d.project_id ?? "";
        const installed = pid ? isAddonInstalled(platform, pid) : false;
        depChecked[d.version_id ?? `p:${pid}`] =
          d.dependency_type === "required" && !installed;
      }
    }
  });

  const requiredDeps = $derived(version.dependencies.filter((d) => d.dependency_type === "required"));
  const optionalDeps = $derived(version.dependencies.filter((d) => d.dependency_type !== "required"));
  const checkedDepCount = $derived(Object.values(depChecked).filter(Boolean).length);

  function submit() {
    if (isModpack) {
      onConfirm({
        platform,
        kind,
        projectId: hit.project_id,
        versionId: version.id,
        depVersionIds: [],
        depFiles: [],
        targets: [],
        instanceName: modpackName.trim() || hit.title,
      });
      return;
    }
    /* MR：勾选依赖的 version_id 列表；CF：勾选依赖的 {projectId,fileId} 列表 */
    const depVersionIds: string[] = [];
    const depFiles: { projectId: string; fileId: string }[] = [];
    if (isCf) {
      for (const d of version.dependencies) {
        const key = d.version_id ?? `p:${d.project_id}`;
        if (depChecked[key] && d.project_id) {
          /* CF 依赖 = 其项目下解析到的最新文件（ModrinthPanel resolveDepMeta
             懒解析；参照实现 downloadDependenciesForVersions 同语义），未解析到则跳过 */
          const fileId = depMeta[d.project_id]?.fileId;
          if (fileId) depFiles.push({ projectId: d.project_id, fileId });
        }
      }
    } else {
      for (const d of version.dependencies) {
        const key = d.version_id ?? `p:${d.project_id}`;
        if (depChecked[key] && d.version_id) depVersionIds.push(d.version_id);
      }
    }
    onConfirm({
      platform,
      kind,
      projectId: hit.project_id,
      versionId: version.id,
      depVersionIds,
      depFiles,
      targets: [...targets],
    });
  }

  function depTitle(pid: string | null): string {
    if (!pid) return "未知依赖";
    return depMeta[pid]?.title ?? pid;
  }
  function depInstalled(pid: string | null): boolean {
    return !!pid && isAddonInstalled(platform, pid);
  }
  const kindDir: Record<string, string> = {
    mod: "mods/",
    resourcepack: "resourcepacks/",
    shaderpack: "shaderpacks/",
    saves: "saves/",
    modpack: "自动创建版本",
  };
</script>

{#if open}
  <div class="dlg-root" use:portal>
  <button class="dlg-scrim" aria-label="关闭下载确认" onclick={onClose}></button>
  <div
    class="dlg card panel"
    class:has-deps={hasDeps}
    role="dialog"
    aria-modal="true"
    aria-label="下载确认"
    transition:fade={{ duration: 140 }}
  >
    <div class="dlg-head">
      <Icon name="download" />
      <div class="dlg-title">
        <span class="dlg-name">{hit.title}</span>
        <span class="dlg-sub">{version.version_number} · 安装到 {kindDir[kind] ?? kind}</span>
      </div>
      <span class="badge {jitBadge.cls}">{jitBadge.label}</span>
      <span class="badge badge-dim">{PLATFORM_NAMES[platform] ?? platform}</span>
      <button class="btn btn-sm btn-ghost" aria-label="取消" onclick={onClose}>
        <Icon name="x" />
      </button>
    </div>

    {#if hit.jit_requirement === "native_build" || hit.jit_requirement === "horizon_legacy"}
      <div class="alert alert-warn" style="margin:0 16px 8px;font-size:12.5px">
        {#if hit.jit_requirement === "native_build"}
          ⚠️ 此模组为原生 Rust 源码包（需桌面端/CI 预编译），安装到 iOS / Android 移动端 Sunrise 26.3 不会执行代码（无物品与界面）。移动端请选标有「移动端直跑」的纯内容 .smod 或 Sunrise SDK WASM 模组。
        {:else}
          ⚠️ 此 .hmod 基于 Horizon v0.2 旧版 WASM 接口（horizon::host），与 Sunrise 26.3 哈希接口不兼容，Sunrise 启动时会拒绝加载。
        {/if}
      </div>
    {/if}

    <div class="dlg-body">
      {#if isModpack}
        <!-- 整合包安装模式：自动新建独立版本（HMCL / PCL / Prism 同款语义） -->
        <div class="dlg-col">
          <label class="dlg-col-title" for="modpack-instance-name">新建版本名称</label>
          <input
            id="modpack-instance-name"
            class="dlg-input"
            type="text"
            bind:value={modpackName}
            placeholder="输入新版本名称"
          />
          <div class="dlg-mp-meta">
            <div class="dlg-mp-row">
              <span class="dlg-mp-k">游戏版本</span>
              <span class="dlg-mp-v">{version.game_versions.slice(0, 4).join(" / ") || "由整合包指定"}</span>
            </div>
            <div class="dlg-mp-row">
              <span class="dlg-mp-k">模组加载器</span>
              <span class="dlg-mp-v">{version.loaders.join(" / ") || "自动识别"}</span>
            </div>
            {#if version.files[0]}
              <div class="dlg-mp-row">
                <span class="dlg-mp-k">整合包索引</span>
                <span class="dlg-mp-v">{bytes(version.files[0].size)}</span>
              </div>
            {/if}
          </div>
          <div class="dlg-mp-hint">
            将自动创建独立游戏版本，并下载整合包内的模组、资源与覆盖配置，不会修改现有版本。
          </div>
        </div>
      {:else}
      <!-- 左列：安装目标版本多选（参照实现 ChoseGameVersionLayout） -->
      <div class="dlg-col">
        <div class="dlg-col-title">选择安装目标版本（可多选）</div>
        {#if !allowSunriseTarget && (instancesState.list ?? []).length === 0}
          <div class="list-note">暂无已安装版本，请先下载一个游戏版本。</div>
        {:else}
          <div class="dlg-list">
            {#if allowSunriseTarget}
              <button
                class="dlg-item"
                class:checked={targets.includes(SUNRISE_TARGET_ID)}
                onclick={() => toggleTarget(SUNRISE_TARGET_ID)}
              >
                <span class="dlg-check" aria-hidden="true">{targets.includes(SUNRISE_TARGET_ID) ? "✓" : ""}</span>
                <span class="dlg-item-main">
                  <span class="dlg-item-name">Rust 26.3（Sunrise 原生引擎）</span>
                  <span class="dlg-item-sub">26.3 · 原生 Rust · 无需 JIT</span>
                </span>
                <span class="badge badge-purple">Sunrise</span>
              </button>
            {/if}
            {#each instancesState.list ?? [] as inst (inst.id)}
              <button
                class="dlg-item"
                class:checked={targets.includes(inst.id)}
                onclick={() => toggleTarget(inst.id)}
              >
                <span class="dlg-check" aria-hidden="true">{targets.includes(inst.id) ? "✓" : ""}</span>
                <span class="dlg-item-main">
                  <span class="dlg-item-name">{inst.name}</span>
                  <span class="dlg-item-sub">{inst.mcVersion} · {inst.loaderDesc}</span>
                </span>
                {#if inst.selected}<span class="badge badge-ok">当前</span>{/if}
              </button>
            {/each}
          </div>
        {/if}
      </div>

      <!-- 右列：依赖（参照实现 dependencyLayout：required / optional 两组） -->
      {#if hasDeps}
        <div class="dlg-col">
          <div class="dlg-col-title">依赖项</div>
          <div class="dlg-list">
            {#if requiredDeps.length > 0}
              <div class="dlg-group">必选依赖（默认勾选；本地已装的默认跳过）</div>
              {#each requiredDeps as d (d.version_id ?? d.project_id)}
                {@const key = d.version_id ?? `p:${d.project_id}`}
                <button
                  class="dlg-item"
                  class:checked={depChecked[key]}
                  onclick={() => (depChecked[key] = !depChecked[key])}
                >
                  <span class="dlg-check" aria-hidden="true">{depChecked[key] ? "✓" : ""}</span>
                  <span class="dlg-item-main">
                    <span class="dlg-item-name">{depTitle(d.project_id)}</span>
                    <span class="dlg-item-sub">必选 · {d.version_id ? `版本 ${d.version_id}` : "由平台解析"}</span>
                  </span>
                  {#if depInstalled(d.project_id)}<span class="badge badge-ok">已安装</span>{/if}
                </button>
              {/each}
            {/if}
            {#if optionalDeps.length > 0}
              <div class="dlg-group">可选依赖（手动勾选）</div>
              {#each optionalDeps as d (d.version_id ?? d.project_id)}
                {@const key = d.version_id ?? `p:${d.project_id}`}
                <button
                  class="dlg-item"
                  class:checked={depChecked[key]}
                  onclick={() => (depChecked[key] = !depChecked[key])}
                >
                  <span class="dlg-check" aria-hidden="true">{depChecked[key] ? "✓" : ""}</span>
                  <span class="dlg-item-main">
                    <span class="dlg-item-name">{depTitle(d.project_id)}</span>
                    <span class="dlg-item-sub">可选</span>
                  </span>
                  {#if depInstalled(d.project_id)}<span class="badge badge-ok">已安装</span>{/if}
                </button>
              {/each}
            {/if}
          </div>
        </div>
      {/if}
      {/if}
    </div>

    <div class="dlg-foot">
      <span class="dlg-foot-note">
        {#if isModpack}
          将新建独立版本{#if version.files[0]} · {bytes(version.files[0].size)}{/if}
        {:else}
          {targets.length} 个目标版本{checkedDepCount > 0 ? ` · ${checkedDepCount} 个依赖` : ""}
          {#if version.files[0]} · {bytes(version.files[0].size)}{/if}
        {/if}
      </span>
      <span class="title-spacer"></span>
      <button class="btn btn-ghost" onclick={onClose}>取消</button>
      <button
        class="btn btn-primary"
        disabled={isModpack ? modpackName.trim().length === 0 : targets.length === 0}
        onclick={submit}
      >
        {isModpack ? "安装整合包" : "确认安装"}
      </button>
    </div>
  </div>
  </div>
{/if}

<style>
  .dlg-root {
    position: static;
  }
  .dlg-scrim {
    position: fixed;
    inset: 0;
    background: rgba(0, 0, 0, 0.42);
    border: none;
    padding: 0;
    cursor: default;
    z-index: 90;
  }
  .dlg {
    position: fixed;
    z-index: 91;
    left: 50%;
    top: 50%;
    transform: translate(-50%, -50%);
    width: min(460px, calc(100vw - 32px));
    max-height: min(560px, calc(100vh - 48px));
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 16px;
    overflow: hidden;
  }
  /* 参照实现：有依赖时对话框加宽（0.8f），无依赖 0.5f */
  .dlg.has-deps {
    width: min(720px, calc(100vw - 32px));
  }
  .dlg-head {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .dlg-title {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .dlg-name {
    font-weight: 800;
    font-size: 15px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .dlg-sub {
    font-size: 12px;
    color: var(--text-faint);
  }
  .dlg-body {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: 1fr;
    gap: 12px;
    overflow: hidden;
  }
  .dlg.has-deps .dlg-body {
    grid-template-columns: 1fr 1fr;
  }
  @media (max-width: 680px) {
    .dlg.has-deps .dlg-body {
      grid-template-columns: 1fr;
      overflow-y: auto;
    }
  }
  .dlg-col {
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .dlg-col-title {
    font-weight: 800;
    font-size: 13px;
    color: var(--text-dim);
  }
  .dlg-group {
    font-size: 11.5px;
    color: var(--text-faint);
    margin-top: 2px;
  }
  .dlg-list {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding-right: 2px;
  }
  .dlg-item {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 9px 11px;
    border: var(--border-w) solid var(--border-dim);
    border-radius: var(--r-md, 12px);
    background: var(--bg-inset);
    cursor: pointer;
    text-align: left;
    width: 100%;
  }
  .dlg-item:hover { border-color: var(--border); }
  .dlg-item.checked {
    border-color: var(--accent);
    background: var(--accent-dim, var(--bg-hover));
  }
  .dlg-check {
    width: 18px;
    height: 18px;
    flex-shrink: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    border: var(--border-w) solid var(--border-strong);
    border-radius: 5px;
    font-size: 12px;
    font-weight: 900;
    color: var(--accent);
  }
  .dlg-item.checked .dlg-check {
    background: var(--accent);
    color: var(--text-on-accent);
    border-color: var(--accent);
  }
  .dlg-item-main {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 1px;
  }
  .dlg-item-name {
    font-weight: 700;
    font-size: 13.5px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .dlg-item-sub {
    font-size: 11.5px;
    color: var(--text-faint);
  }
  .dlg-foot {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .dlg-foot-note {
    font-size: 12px;
    color: var(--text-faint);
  }
  .dlg-input {
    width: 100%;
    padding: 9px 12px;
    border: var(--border-w) solid var(--border);
    border-radius: var(--r-md, 12px);
    background: var(--bg-inset);
    color: var(--text);
    font-size: 13.5px;
    outline: none;
  }
  .dlg-input:focus {
    border-color: var(--accent);
  }
  .dlg-mp-meta {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 10px 12px;
    border: var(--border-w) solid var(--border-dim);
    border-radius: var(--r-md, 12px);
    background: var(--bg-inset);
  }
  .dlg-mp-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    font-size: 12.5px;
  }
  .dlg-mp-k {
    color: var(--text-faint);
    flex-shrink: 0;
  }
  .dlg-mp-v {
    color: var(--text);
    font-weight: 600;
    text-align: right;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .dlg-mp-hint {
    font-size: 12px;
    line-height: 1.5;
    color: var(--text-faint);
  }
</style>
