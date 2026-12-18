<script lang="ts">
  import { fade } from "svelte/transition";
  import Icon from "../components/Icon.svelte";
  import { invoke } from "@tauri-apps/api/core";
  import {
    contentState,
    setSubTitle,
    session,
    toast,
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

  /* 版本管理页 = 参照实现 VersionsManageScreen 1:1（源码对照）：
     Row[ LeftMenu 游戏目录侧栏 (weight 2.5) | 版本列表 (weight 7.5) ]。
     LeftMenu：游戏目录列表（选中/切换/删除/重命名）+「添加游戏路径」+「清理游戏文件」
       （多游戏目录为原生层差距，演示态为默认目录单项 + 说明）。
     悬浮操作栏：Surface[刷新 | 安装新版本]（安装 = navigateToDownload，参照实现 同款——
       参照实现 没有「新建实例」表单，版本只能通过下载游戏分区安装）+
       分类 Surface[全部 n / 原版 n / 带加载器 n]。
     版本项：点按 = 设为当前版本；操作 = 设置 / 重命名 / 复制 / 导出 / 删除 / 置顶。
     「设置」展开版本设置面板 = 参照实现 VersionSettings 嵌套屏同构
       （概览 / 模组 / 资源包 / 光影 / 存档 / 截图 / 日志）。 */

  /* 参照实现 同款分类：全部 / 原版 / 带加载器（带计数） */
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

  /* 展开的版本设置面板（参照实现 VersionSettings 嵌套屏同构） */
  type VTab =
    | "overview"
    | "mods"
    | "resourcepacks"
    | "shaderpacks"
    | "saves"
    | "screenshots"
    | "servers";
  /* 顶栏子标题：参照实现 zh 同款（「管理版本 - 版本概览」一类，截图实测） */
  const vTabNames: Record<VTab, string> = {
    overview: "版本概览",
    mods: "模组管理",
    resourcepacks: "资源包管理",
    shaderpacks: "光影包管理",
    saves: "存档管理",
    screenshots: "截图管理",
    servers: "服务器列表",
  };
  let expandedId = $state<string | null>(null);
  let vTab = $state<VTab>("overview");
  $effect(() => {
    setSubTitle(expandedId ? vTabNames[vTab] : "");
  });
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
    /* 服务器分区走 servers.dat 管理（不进内容目录扫描） */
    if (t === "mods" || t === "resourcepacks" || t === "shaderpacks" || t === "saves" || t === "screenshots") {
      contentState.kind = t;
      void refreshContent();
    }
  }

  /* 截图查看器（参照实现 ScreenshotsManager 大图预览同位）：全屏浮层展示原图 */
  let shotViewer = $state<{ name: string; url: string } | null>(null);
  let shotLoading = $state(false);

  /* portal：浮层挂 document.body（卡片祖先 .rise 的 transform 动画结束后
     identity matrix 会把 position:fixed 后代劫持为相对定位 —— Chromium
     实机实锤，DownloadDialog 同款处理） */
  function shotPortal(node: HTMLElement) {
    document.body.appendChild(node);
    return {
      destroy() {
        node.remove();
      },
    };
  }

  async function openScreenshot(name: string) {
    if (shotLoading) return;
    shotLoading = true;
    try {
      const url = await invoke<string>("read_screenshot_data", {
        instanceId: instancesState.selectedId,
        name,
      });
      shotViewer = { name, url };
    } catch (e) {
      toast(String(e), "err");
    } finally {
      shotLoading = false;
    }
  }
  function closeScreenshot() {
    shotViewer = null;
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

  /* ---- 服务器列表（参照实现 ServerListScreen 1:1 交互：添加/编辑/删除服务器条目；
     演示态 localStorage 持久化，servers.dat NBT 写回为后端接入项） ---- */
  interface ServerEntryL {
    id: string;
    name: string;
    address: string;
  }
  const serversByInstance = $state<Record<string, ServerEntryL[]>>(loadServers());
  function loadServers(): Record<string, ServerEntryL[]> {
    try {
      return JSON.parse(window.localStorage.getItem("quartz.servers") ?? "{}") as Record<string, ServerEntryL[]>;
    } catch {
      return {};
    }
  }
  function persistServers() {
    window.localStorage.setItem("quartz.servers", JSON.stringify(serversByInstance));
  }
  function serversOf(id: string): ServerEntryL[] {
    return serversByInstance[id] ?? [];
  }
  let serverEdit = $state<{ instanceId: string; editId: string | null; name: string; address: string } | null>(null);
  function armServerAdd(instanceId: string) {
    serverEdit = { instanceId, editId: null, name: "", address: "" };
  }
  function armServerEdit(instanceId: string, entry: ServerEntryL) {
    serverEdit = { instanceId, editId: entry.id, name: entry.name, address: entry.address };
  }
  function submitServer() {
    if (!serverEdit) return;
    const list = serversByInstance[serverEdit.instanceId] ?? [];
    if (serverEdit.editId) {
      const i = list.findIndex((e) => e.id === serverEdit?.editId);
      if (i >= 0) list[i] = { id: list[i].id, name: serverEdit.name.trim(), address: serverEdit.address.trim() };
    } else {
      list.push({ id: `srv-${Date.now()}`, name: serverEdit.name.trim() || "未命名服务器", address: serverEdit.address.trim() });
    }
    serversByInstance[serverEdit.instanceId] = list;
    persistServers();
    serverEdit = null;
  }
  function deleteServer(instanceId: string, entryId: string) {
    const list = (serversByInstance[instanceId] ?? []).filter((e) => e.id !== entryId);
    serversByInstance[instanceId] = list;
    persistServers();
  }

  /* ---- 版本导出三步流（参照实现 VersionExports：SelectType → EditInfo → SelectFiles；
     演示态生成导出清单，zip 打包写盘为后端接入项） ---- */
  type ExportStep = "type" | "info" | "files";
  const EXPORT_FORMATS = [
    { id: "curseforge", label: "CurseForge（manifest.zip）", note: "manifest.json + overrides，CurseForge 客户端可直接导入" },
    { id: "multimc", label: "MultiMC（mmc-pack.zip）", note: "mmc-pack.json + instance.cfg，MultiMC/Prism 可直接导入" },
  ] as const;
  let exportState = $state<{
    instanceId: string | null;
    step: ExportStep;
    format: "curseforge" | "multimc";
    name: string;
    version: string;
    author: string;
    summary: string;
    files: string[];
  } | null>(null);
  function armExport(instanceId: string, name: string) {
    exportState = {
      instanceId,
      step: "type",
      format: "curseforge",
      name: `${name} 整合包`,
      version: "1.0.0",
      author: session.account?.username ?? "",
      summary: "",
      files: [],
    };
  }
  function exportSelectableFiles(): string[] {
    /* 演示态文件树：实例内容目录（真实现由后端遍历版本目录打包） */
    return ["mods/", "resourcepacks/", "shaderpacks/", "saves/", "config/", "options.txt"];
  }
  function toggleExportFile(f: string) {
    if (!exportState) return;
    const i = exportState.files.indexOf(f);
    if (i >= 0) exportState.files.splice(i, 1);
    else exportState.files.push(f);
  }
  function finishExport() {
    if (!exportState || !exportState.instanceId) return;
    toast(
      `导出清单已生成：${exportState.format} · ${exportState.files.length} 类文件（zip 打包写盘为后端接入项）`,
      "ok",
    );
    exportState = null;
  }
</script>

<section class="page page-wide">
  <div class="page-head rise" style="--i:0">
    <h2>版本管理</h2>
    <p class="page-sub">
      版本通过「安装新版本」从下载页获取（参照实现 同款，无新建实例表单）；模组 / 资源包 /
      光影 / 存档 / 截图在各版本的设置面板中管理（参照实现 嵌套屏同构）
    </p>
  </div>

  <div class="vm-layout rise" style="--i:1">
    <!-- LeftMenu：游戏目录侧栏（参照实现 weight 2.5） -->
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
          多游戏目录（添加/切换/删除/重命名，参照实现 GamePathManager 同款）为原生层差距项，
          当前仅内置默认目录。
        </p>
      </div>
      <button
        class="btn btn-ghost vm-left-btn"
        onclick={() => alert("多游戏目录为原生层能力（需存储权限流程），将在后续版本接入。")}
      >添加游戏路径</button>
      <button
        class="btn btn-ghost vm-left-btn"
        onclick={() => alert("清理游戏文件（未引用库/资源去重）将在后续版本接入。")}
      >清理游戏文件</button>
    </aside>

    <!-- 版本列表（参照实现 weight 7.5）：悬浮操作栏 + 分类 + 列表 -->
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
                      {inst.mcVersion} · {inst.loaderDesc} · {envState.meta?.nativeControls ? "实例配置 " : ""}Java {inst.javaMajor} · {inst.memoryMb}MB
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
                <button class="btn btn-sm btn-ghost" onclick={() => armExport(inst.id, inst.name)}>导出</button>
                <button class="btn btn-sm btn-ghost" onclick={() => togglePin(inst.id)}>
                  {pinned.includes(inst.id) ? "取消置顶" : "置顶"}
                </button>
                <button class="btn btn-sm btn-danger" onclick={() => deleteVersion(inst)}>删除</button>
              </div>

              <!-- 版本设置面板（参照实现 VersionSettings 嵌套屏同构） -->
              {#if expandedId === inst.id}
                <div class="instance-settings" in:fade={{ duration: 140 }}>
                  <div class="chip-row">
                    {#each [{ id: "overview", label: "概览" }, { id: "mods", label: "模组" }, { id: "resourcepacks", label: "资源包" }, { id: "shaderpacks", label: "光影" }, { id: "saves", label: "存档" }, { id: "screenshots", label: "截图" }, { id: "servers", label: "服务器" }] as t (t.id)}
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
                      max={inst.memoryLimitMb ?? 4096}
                      step={envState.meta?.nativeControls ? 128 : 256}
                      value={memDraft[inst.id] ?? inst.memoryMb}
                      oninput={(e) => {
                        const mb = Number(e.currentTarget.value);
                        const limit = inst.memoryLimitMb ?? 4096;
                        memDraft[inst.id] = envState.meta?.nativeControls && mb + 128 > limit ? limit : mb;
                      }}
                    />
                    <button
                      class="btn btn-sm btn-primary"
                      style="margin-top:8px"
                      onclick={() => setInstanceMemory(inst.id, memDraft[inst.id] ?? inst.memoryMb)}
                    >
                      保存内存
                    </button>
                    {#if envState.meta?.nativeControls && inst.memoryLimitMb}
                      <button class="btn btn-sm" onclick={() => {
                        memDraft[inst.id] = Math.floor((inst.memoryLimitMb ?? 4096) / 2);
                      }}>恢复一半</button>
                      <div>设备 {inst.memoryLimitMb} MB · 默认 {Math.floor(inst.memoryLimitMb / 2)} MB · 实际堆大小受系统可用内存限制</div>
                    {/if}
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
                    <p class="hint">版本设置优先于全局设置；渲染层需已安装才可选用</p>
                  {:else if vTab === "servers"}
                    <!-- 服务器列表（参照实现 ServerListScreen 1:1：添加/编辑/删除条目） -->
                    <div class="kv kv-row">
                      <span class="kv-key">多人联机服务器（servers.dat）</span>
                      <span class="kv-val">{serversOf(inst.id).length} 个条目</span>
                      <button class="btn btn-sm btn-primary" onclick={() => armServerAdd(inst.id)}>添加服务器</button>
                    </div>
                    <p class="hint">
                      参照实现 ServerListScreen 同款条目管理（名称 + 地址 + 延迟状态列）；
                      servers.dat NBT 写回为后端接入项，当前演示态存储于本地。
                    </p>
                    {#if serverEdit && serverEdit.instanceId === inst.id}
                      <div class="add-row">
                        <input placeholder="服务器名称" bind:value={serverEdit.name} />
                        <input placeholder="地址（host:port）" bind:value={serverEdit.address} />
                        <button class="btn btn-sm btn-primary" onclick={submitServer}>保存</button>
                        <button class="btn btn-sm btn-ghost" onclick={() => (serverEdit = null)}>取消</button>
                      </div>
                    {/if}
                    <div class="version-list">
                      {#if serversOf(inst.id).length === 0}
                        <div class="list-note">暂无服务器条目 —— 点「添加服务器」创建</div>
                      {:else}
                        {#each serversOf(inst.id) as entry (entry.id)}
                          <div class="v-row">
                            <span class="avatar avatar-sm">{entry.name.slice(0, 1).toUpperCase()}</span>
                            <div style="flex:1;min-width:0">
                              <div class="v-name" style="min-width:auto">{entry.name}</div>
                              <div class="hint">{entry.address}</div>
                            </div>
                            <span class="v-badges"><span class="badge badge-dim">状态列待后端 ping</span></span>
                            <span class="v-actions">
                              <button class="btn btn-sm btn-ghost" onclick={() => armServerEdit(inst.id, entry)}>编辑</button>
                              <button class="btn btn-sm btn-danger" onclick={() => deleteServer(inst.id, entry.id)}>删除</button>
                            </span>
                          </div>
                        {/each}
                      {/if}
                    </div>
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
                              {#if vTab === "screenshots" && !item.isDir}
                                <button class="btn btn-sm" onclick={() => openScreenshot(item.name)}>查看</button>
                              {/if}
                              <button class="btn btn-sm btn-danger" onclick={() => deleteContent(item.name)}>删除</button>
                            </span>
                          </div>
                        {/each}
                      {/if}
                    </div>
                    {#if vTab === "mods"}
                      <p class="hint">
                        禁用 = 文件改名加 .disabled 后缀（参照实现/FCL 同款语义），文件保留、随时可启用。
                      </p>
                    {/if}
                  {/if}
                </div>
              {/if}

              <!-- 版本导出三步流（参照实现 VersionExports：SelectType → EditInfo → SelectFiles） -->
              {#if exportState && exportState.instanceId === inst.id}
                <div class="instance-settings export-flow" in:fade={{ duration: 140 }}>
                  <div class="card-title-row">
                    <Icon name="download" />
                    <h3>导出版本整合包</h3>
                    <span class="title-spacer"></span>
                    <button class="btn btn-sm btn-ghost" onclick={() => (exportState = null)}>关闭</button>
                  </div>
                  {#if exportState.step === "type"}
                    <div class="export-steps"><span class="badge badge-ok">① 选格式</span><span class="badge badge-dim">② 编辑信息</span><span class="badge badge-dim">③ 选文件</span></div>
                    {#each EXPORT_FORMATS as f (f.id)}
                      <button class="dlg-item" class:checked={exportState.format === f.id} onclick={() => (exportState ? (exportState.format = f.id) : null)}>
                        <span class="dlg-item-main">
                          <span class="dlg-item-name">{f.label}</span>
                          <span class="dlg-item-sub">{f.note}</span>
                        </span>
                      </button>
                    {/each}
                    <button class="btn btn-primary" style="align-self:flex-start" onclick={() => exportState && (exportState.step = "info")}>下一步</button>
                  {:else if exportState.step === "info"}
                    <div class="export-steps"><span class="badge badge-dim">① 选格式</span><span class="badge badge-ok">② 编辑信息</span><span class="badge badge-dim">③ 选文件</span></div>
                    <div class="add-row"><input placeholder="整合包名称" bind:value={exportState.name} /></div>
                    <div class="add-row"><input placeholder="版本号" bind:value={exportState.version} /><input placeholder="作者" bind:value={exportState.author} /></div>
                    <textarea class="tree" rows="2" placeholder="简介（显示在平台主页）" bind:value={exportState.summary}></textarea>
                    <div class="kv"><span class="kv-key">格式</span><span class="kv-val">{EXPORT_FORMATS.find((f) => f.id === exportState?.format)?.label}</span></div>
                    <div style="display:flex;gap:8px">
                      <button class="btn btn-ghost" onclick={() => exportState && (exportState.step = "type")}>上一步</button>
                      <button class="btn btn-primary" onclick={() => exportState && (exportState.step = "files")}>下一步</button>
                    </div>
                  {:else}
                    <div class="export-steps"><span class="badge badge-dim">① 选格式</span><span class="badge badge-dim">② 编辑信息</span><span class="badge badge-ok">③ 选文件</span></div>
                    <div class="chip-row">
                      {#each exportSelectableFiles() as f (f)}
                        <button class="chip" class:active={exportState.files.includes(f)} onclick={() => toggleExportFile(f)}>
                          {f}
                        </button>
                      {/each}
                    </div>
                    <p class="hint">已选 {exportState.files.length} 类文件；打包格式：{exportState.format === "curseforge" ? "manifest.json + overrides/" : "mmc-pack.json + instance.cfg"}。zip 打包写盘为后端接入项（演示态生成导出清单）。</p>
                    <div style="display:flex;gap:8px">
                      <button class="btn btn-ghost" onclick={() => exportState && (exportState.step = "info")}>上一步</button>
                      <button class="btn btn-primary" disabled={exportState.files.length === 0} onclick={finishExport}>生成导出清单</button>
                    </div>
                  {/if}
                </div>
              {/if}
            </div>
          {/each}
        </div>
      {/if}
    </div>
  </div>

  {#if shotViewer}
    <div class="shot-root" use:shotPortal transition:fade={{ duration: 140 }}>
      <button class="shot-backdrop" aria-label="关闭截图" onclick={closeScreenshot}></button>
      <img class="shot-img" src={shotViewer.url} alt={shotViewer.name} />
      <div class="shot-bar">
        <span class="shot-name">{shotViewer.name}</span>
        <button class="btn btn-sm btn-ghost" onclick={closeScreenshot}>关闭</button>
      </div>
    </div>
  {/if}
</section>

<style>
  /* 截图查看器：portal 挂 body 的全屏浮层（.rise 祖先把 fixed 劫持为相对定位，
     参照实现 ScreenshotsManager 大图预览同位；z 70 = 盖外壳低于对话框 90） */
  .shot-root {
    position: fixed;
    inset: 0;
    z-index: 70;
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .shot-backdrop {
    position: absolute;
    inset: 0;
    border: none;
    background: rgba(0, 0, 0, 0.82);
    cursor: zoom-out;
  }
  .shot-img {
    position: relative;
    max-width: 92vw;
    max-height: 86vh;
    object-fit: contain;
    border-radius: var(--r-md, 12px);
    box-shadow: 0 12px 40px rgba(0, 0, 0, 0.5);
    background: #000;
  }
  .shot-bar {
    position: absolute;
    top: 10px;
    right: 12px;
    display: flex;
    align-items: center;
    gap: 10px;
    color: #fff;
    font-size: 12.5px;
  }
  .shot-name {
    max-width: 40vw;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    opacity: 0.85;
  }

  /* 0.2.34 横屏适配：全宽贴两缘（上限移除，类名保留作语义锚点） */
  .page-wide { width: 100%; }
  /* 参照实现：Row[ LeftMenu 2.5 | 版本列表 7.5 ]（横屏锁定后常驻，仅极窄窗折叠） */
  .vm-layout {
    display: flex;
    gap: 14px;
    align-items: stretch;
  }
  @media (max-width: 540px) {
    .vm-layout { flex-direction: column; }
  }
  .vm-left {
    flex: 0 0 25%;
    min-width: 150px;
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
  /* 悬浮操作栏：Surface[刷新|安装新版本] + 分类 Surface（参照实现 同款两块 Surface） */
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
  .export-flow {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .export-steps {
    display: flex;
    gap: 8px;
  }
  .dlg-item {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 10px 12px;
    border: var(--border-w) solid var(--border-dim);
    border-radius: var(--r-md, 12px);
    background: var(--bg-inset);
    cursor: pointer;
    text-align: left;
    width: 100%;
  }
  .dlg-item.checked { border-color: var(--accent); background: var(--accent-dim, var(--bg-hover)); }
  .dlg-item-main { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 1px; }
  .dlg-item-name { font-weight: 700; font-size: 13.5px; }
  .dlg-item-sub { font-size: 11.5px; color: var(--text-faint); }
  .kv-row { flex-direction: row; align-items: center; gap: 12px; }
  .kv-row .kv-val { flex: 1; }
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
