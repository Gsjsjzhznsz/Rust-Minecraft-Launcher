<script lang="ts">
  import { fade } from "svelte/transition";
  import Icon from "../components/Icon.svelte";
  import {
    contentState,
    deleteContent,
    duplicateInstance,
    instanceAction,
    instancesState,
    navigateToDownload,
    refreshContent,
    refreshInstances,
    renameInstance,
    setInstanceMemory,
    setInstanceRenderer,
    toggleContent,
    showPage,
    envState,
  } from "../store.svelte";
  import { bytes } from "../format";

  /* 版本管理页 = ZL2 VersionsManageScreen 1:1（源码对照）：
     Row[ LeftMenu 游戏目录侧栏 (weight 2.5) | 版本列表 (weight 7.5) ]。
     LeftMenu：游戏目录列表（选中/切换/删除/重命名）+「添加游戏路径」+「清理游戏文件」
       （多游戏目录为原生层差距，演示态为默认目录单项 + 说明）。
     悬浮操作栏：Surface[刷新 | 安装新版本]（安装 = navigateToDownload，ZL2 同款——
       ZL2 没有「新建实例」表单，版本只能通过下载游戏分区安装）+
       分类 Surface[全部 n / 原版 n / 带加载器 n]。
     版本项：点按 = 设为当前版本；操作 = 设置 / 重命名 / 复制 / 导出 / 删除 / 置顶。
     「设置」展开版本设置面板 = ZL2 VersionSettings 嵌套屏同构
       （概览 / 模组 / 资源包 / 光影 / 存档 / 截图 / 日志）。 */

  /* ZL2 同款分类：全部 / 原版 / 带加载器（带计数） */
  type Cat = "all" | "vanilla" | "modded";
  let cat = $state<Cat>("all");
  let search = $state("");
  const pinned = $state<string[]>(
    JSON.parse(window.localStorage.getItem("quartz.pinnedInstances") ?? "[]") as string[],
  );
  function savePin() {
    window.localStorage.setItem("quartz.pinnedInstances", JSON.stringify(pinned));
  }
  function togglePin(id: string) {
    const i = pinned.indexOf(id);
    if (i >= 0) pinned.splice(i, 1);
    else pinned.push(id);
    savePin();
    void refreshInstances();
  }

  const isVanilla = (desc: string): boolean => desc.includes("原版");

  const filteredInstances = $derived.by(() => {
    let list = [...(instancesState.list ?? [])];
    if (cat === "vanilla") list = list.filter((i) => isVanilla(i.loaderDesc));
    if (cat === "modded") list = list.filter((i) => !isVanilla(i.loaderDesc));
    if (search.trim()) {
      const q = search.trim().toLowerCase();
      list = list.filter(
        (i) => i.name.toLowerCase().includes(q) || i.mcVersion.toLowerCase().includes(q),
      );
    }
    list.sort((a, b) => {
      const pa = pinned.includes(a.id) ? 0 : 1;
      const pb = pinned.includes(b.id) ? 0 : 1;
      return pa - pb;
    });
    return list;
  });
  const counts = $derived.by(() => {
    const all = instancesState.list ?? [];
    return {
      all: all.length,
      vanilla: all.filter((i) => isVanilla(i.loaderDesc)).length,
      modded: all.filter((i) => !isVanilla(i.loaderDesc)).length,
    };
  });

  /* 展开的版本设置面板（ZL2 VersionSettings 嵌套屏同构） */
  type VTab = "overview" | "mods" | "resourcepacks" | "shaderpacks" | "saves" | "screenshots";
  let expandedId = $state<string | null>(null);
  let vTab = $state<VTab>("overview");
  let memDraft = $state<Record<string, number>>({});
  let renamingId = $state<string | null>(null);
  let renameDraft = $state("");

  function toggleExpand(inst: { id: string; memoryMb: number }) {
    if (expandedId === inst.id) {
      expandedId = null;
    } else {
      expandedId = inst.id;
      vTab = "overview";
      memDraft[inst.id] = inst.memoryMb;
    }
  }
  function switchVTab(t: VTab) {
    vTab = t;
    if (t !== "overview") {
      contentState.kind = t;
      void refreshContent();
    }
  }

  function armRename(inst: { id: string; name: string }) {
    renamingId = renamingId === inst.id ? null : inst.id;
    renameDraft = inst.name;
  }
  function submitRename(inst: { id: string }) {
    void renameInstance(inst.id, renameDraft);
    renamingId = null;
  }

  async function selectVersion(inst: { id: string; selected: boolean }) {
    if (inst.selected) return;
    await instanceAction("select", inst.id);
    void refreshInstances();
  }
  async function deleteVersion(inst: { id: string }) {
    await instanceAction("delete", inst.id);
    void refreshInstances();
  }
</script>

<section class="page page-wide">
  <div class="page-head rise" style="--i:0">
    <h2>版本管理</h2>
    <p class="page-sub">
      版本通过「安装新版本」从下载页获取（ZL2 同款，无新建实例表单）；模组 / 资源包 /
      光影 / 存档 / 截图在各版本的设置面板中管理（ZL2 嵌套屏同构）
    </p>
  </div>

  <div class="vm-layout rise" style="--i:1">
    <!-- LeftMenu：游戏目录侧栏（ZL2 weight 2.5） -->
    <aside class="vm-left card panel">
      <div class="vm-left-title">
        <Icon name="folder" />
        <span>游戏目录</span>
      </div>
      <div class="game-path-list">
        <div class="game-path-item selected">
          <span class="game-path-name">默认目录</span>
          <code class="game-path">{envState.gameDir}</code>
        </div>
        <p class="hint">
          多游戏目录（添加/切换/删除/重命名，ZL2 GamePathManager 同款）为原生层差距项，
          当前仅内置默认目录。
        </p>
      </div>
      <button
        class="btn btn-ghost vm-left-btn"
        onclick={() => alert("多游戏目录为原生层差距项（需存储权限流程），后端接入后此处交付 ZL2 同款文件选择器。")}
      >添加游戏路径</button>
      <button
        class="btn btn-ghost vm-left-btn"
        onclick={() => alert("清理游戏文件（未引用库/资源去重）为后端接入项；ZL2 CleanupOperation 同款交互。")}
      >清理游戏文件</button>
    </aside>

    <!-- 版本列表（ZL2 weight 7.5）：悬浮操作栏 + 分类 + 列表 -->
    <div class="vm-main">
      <div class="vm-toolbar">
        <div class="vm-toolbar-actions card panel">
          <button class="btn btn-sm btn-ghost vm-tool-btn" onclick={() => void refreshInstances()}>
            <Icon name="refresh" />
            <span>刷新</span>
          </button>
          <button class="btn btn-sm btn-ghost vm-tool-btn" onclick={() => navigateToDownload("game")}>
            <Icon name="download" />
            <span>安装新版本</span>
          </button>
        </div>
        <div class="vm-toolbar-cats card panel">
          {#each [{ id: "all", label: "全部", n: counts.all }, { id: "vanilla", label: "原版", n: counts.vanilla }, { id: "modded", label: "带加载器", n: counts.modded }] as c (c.id)}
            <button class="chip" class:active={cat === c.id} onclick={() => (cat = c.id as Cat)}>
              {c.label}（{c.n}）
            </button>
          {/each}
        </div>
        <div class="search-box vm-search">
          <Icon name="search" />
          <input placeholder="搜索版本名 / MC 版本" autocomplete="off" bind:value={search} />
        </div>
      </div>

      {#if instancesState.list === null}
        <div class="list-note panel">加载中…</div>
      {:else if filteredInstances.length === 0}
        <div class="vm-empty panel">
          {instancesState.list.length === 0
            ? "暂无版本 —— 点上方「安装新版本」从下载页获取"
            : "没有匹配当前筛选的版本"}
        </div>
      {:else}
        <div class="account-list">
          {#each filteredInstances as inst (inst.id)}
            <div class="card panel account-card" class:selected={inst.selected}>
              <button class="vm-item-main" onclick={() => selectVersion(inst)} aria-label="设为当前版本">
                <span class="avatar">{inst.name.slice(0, 1).toUpperCase()}</span>
                <div class="account-info">
                  {#if renamingId === inst.id}
                    <div class="add-row" style="margin-top:0">
                      <input bind:value={renameDraft} onkeydown={(e) => e.key === "Enter" && submitRename(inst)} />
                      <button class="btn btn-sm btn-primary" onclick={() => submitRename(inst)}>保存</button>
                      <button class="btn btn-sm btn-ghost" onclick={() => (renamingId = null)}>取消</button>
                    </div>
                  {:else}
                    <div class="account-name">
                      {#if pinned.includes(inst.id)}<span class="badge badge-warn">置顶</span>{/if}
                      {inst.name}
                      {#if inst.selected}<span class="badge badge-ok">当前</span>{/if}
                      {#if inst.renderer}<span class="badge badge-dim">渲染层覆盖：{inst.renderer}</span>{/if}
                    </div>
                    <div class="account-sub">
                      {inst.mcVersion} · {inst.loaderDesc} · Java {inst.javaMajor} · {inst.memoryMb}MB
                    </div>
                  {/if}
                </div>
              </button>
              <div class="account-actions">
                <button class="btn btn-sm btn-ghost" onclick={() => toggleExpand(inst)}>
                  {expandedId === inst.id ? "收起设置" : "设置"}
                </button>
                <button class="btn btn-sm btn-ghost" onclick={() => armRename(inst)}>重命名</button>
                <button class="btn btn-sm btn-ghost" onclick={() => duplicateInstance(inst.id)}>复制</button>
                <button
                  class="btn btn-sm btn-ghost"
                  onclick={() => alert("整合包导出为后端接入项（ZL2 VersionExports：选格式 → 编辑信息 → 选文件）。")}
                >导出</button>
                <button class="btn btn-sm btn-ghost" onclick={() => togglePin(inst.id)}>
                  {pinned.includes(inst.id) ? "取消置顶" : "置顶"}
                </button>
                <button class="btn btn-sm btn-danger" onclick={() => deleteVersion(inst)}>删除</button>
              </div>

              <!-- 版本设置面板（ZL2 VersionSettings 嵌套屏同构） -->
              {#if expandedId === inst.id}
                <div class="instance-settings" in:fade={{ duration: 140 }}>
                  <div class="chip-row">
                    {#each [{ id: "overview", label: "概览" }, { id: "mods", label: "模组" }, { id: "resourcepacks", label: "资源包" }, { id: "shaderpacks", label: "光影" }, { id: "saves", label: "存档" }, { id: "screenshots", label: "截图" }] as t (t.id)}
                      <button class="chip" class:active={vTab === t.id} onclick={() => switchVTab(t.id as VTab)}>
                        {t.label}
                      </button>
                    {/each}
                    <button class="chip" onclick={() => showPage("logs")}>日志</button>
                  </div>

                  {#if vTab === "overview"}
                    <div class="kv">
                      <span class="kv-key">内存分配</span>
                      <span class="kv-val">{memDraft[inst.id] ?? inst.memoryMb} MB</span>
                    </div>
                    <input
                      type="range"
                      min="512"
                      max="4096"
                      step="256"
                      value={memDraft[inst.id] ?? inst.memoryMb}
                      oninput={(e) => (memDraft[inst.id] = Number((e.target as HTMLInputElement).value))}
                    />
                    <button
                      class="btn btn-sm btn-primary"
                      style="margin-top:8px"
                      onclick={() => setInstanceMemory(inst.id, memDraft[inst.id] ?? inst.memoryMb)}
                    >
                      保存内存
                    </button>
                    <div class="kv" style="margin-top:10px">
                      <span class="kv-key">渲染层（按版本覆盖）</span>
                      <select
                        style="flex:1"
                        value={inst.renderer ?? ""}
                        onchange={(e) =>
                          setInstanceRenderer(inst.id, (e.target as HTMLSelectElement).value || null)}
                      >
                        <option value="">跟随全局</option>
                        {#each envState.renderers.filter((r) => r.installed) as r (r.id)}
                          <option value={r.id}>{r.name}</option>
                        {/each}
                      </select>
                    </div>
                    <p class="hint">版本设置优先于全局设置（ZL2 VersionConfig 同款语义）；渲染层需已安装才可选用</p>
                  {:else}
                    <div class="kv">
                      <span class="kv-key">作用域</span>
                      <span class="kv-val">
                        {instancesState.selectedId === inst.id ? `版本 ${inst.name}` : "切到该版本后生效（点版本项选中）"}
                      </span>
                    </div>
                    <div class="version-list">
                      {#if contentState.error}
                        <div class="list-note">加载失败：{contentState.error}</div>
                      {:else if contentState.list === null}
                        <div class="list-note">加载中…</div>
                      {:else if contentState.list.length === 0}
                        <div class="list-note">暂无内容 —— 可在「下载」页获取</div>
                      {:else}
                        {#each contentState.list as item (item.name)}
                          <div class="v-row">
                            <span class="v-name" style="min-width:auto" class:disabled-item={item.disabled}>{item.name}</span>
                            <span class="v-badges">
                              {bytes(item.sizeBytes)}
                              {#if item.modifiedAt}
                                · {new Date(item.modifiedAt * 1000).toLocaleDateString()}
                              {/if}
                              {#if item.disabled}
                                <span class="badge badge-warn">已禁用</span>
                              {/if}
                            </span>
                            <span class="v-actions">
                              {#if vTab === "mods" && !item.isDir}
                                <button class="btn btn-sm" onclick={() => toggleContent(item.name)}>
                                  {item.disabled ? "启用" : "禁用"}
                                </button>
                              {/if}
                              <button class="btn btn-sm btn-danger" onclick={() => deleteContent(item.name)}>删除</button>
                            </span>
                          </div>
                        {/each}
                      {/if}
                    </div>
                    {#if vTab === "mods"}
                      <p class="hint">
                        禁用 = 文件改名加 .disabled 后缀（ZL2/FCL 同款语义），文件保留、随时可启用。
                      </p>
                    {/if}
                  {/if}
                </div>
              {/if}
            </div>
          {/each}
        </div>
      {/if}
    </div>
  </div>
</section>

<style>
  .page-wide { max-width: 1100px; }
  /* ZL2：Row[ LeftMenu 2.5 | 版本列表 7.5 ] */
  .vm-layout {
    display: flex;
    gap: 14px;
    align-items: stretch;
  }
  @media (max-width: 860px) {
    .vm-layout { flex-direction: column; }
  }
  .vm-left {
    flex: 2.5;
    min-width: 200px;
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 14px;
  }
  .vm-left-title {
    display: flex;
    align-items: center;
    gap: 8px;
    font-weight: 800;
  }
  .game-path-list {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .game-path-item {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 10px 12px;
    border-radius: var(--r-md, 12px);
    border: var(--border-w) solid var(--border);
    background: var(--bg-inset);
  }
  .game-path-item.selected {
    border-color: var(--primary);
  }
  .game-path-name {
    font-weight: 700;
    font-size: 13.5px;
  }
  .game-path {
    font-size: 11px;
    color: var(--text-faint);
    overflow-wrap: anywhere;
  }
  .vm-left-btn { width: 100%; }
  .vm-main {
    flex: 7.5;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  /* 悬浮操作栏：Surface[刷新|安装新版本] + 分类 Surface（ZL2 同款两块 Surface） */
  .vm-toolbar {
    display: flex;
    gap: 10px;
    flex-wrap: wrap;
    align-items: stretch;
  }
  .vm-toolbar-actions {
    display: flex;
    gap: 8px;
    padding: 8px;
  }
  .vm-tool-btn {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .vm-toolbar-cats {
    display: flex;
    gap: 8px;
    padding: 8px;
    overflow-x: auto;
  }
  .vm-search {
    flex: 1;
    min-width: 160px;
  }
  .vm-empty {
    padding: 48px 12px;
    text-align: center;
    color: var(--text-faint);
  }
  .vm-item-main {
    flex: 1;
    display: flex;
    align-items: center;
    gap: 12px;
    min-width: 0;
    padding: 0;
    border: none;
    background: transparent;
    color: inherit;
    cursor: pointer;
    text-align: left;
  }
  .instance-settings {
    flex-basis: 100%;
    border-top: 1px dashed var(--border-dim);
    padding-top: 12px;
    margin-top: 12px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
</style>
