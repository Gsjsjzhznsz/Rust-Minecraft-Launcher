<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import Icon from "./Icon.svelte";
  import StrokeDecor from "./StrokeDecor.svelte";
  import {
    pluginState,
    refreshPluginList,
    loadOrHotReloadPlugin,
    togglePlugin,
    removePlugin,
    installSamplePlugin,
    listPluginRepo,
    installRepoPlugin,
    type BuiltinPluginCatalogItem,
    createBlankPlugin,
    openPluginPage,
    clearPluginLogs,
    type PluginBundle,
    type EnvironmentSnapshot,
    type PluginEnvConfig,
    type EnvRuntimeOverride,
  } from "../plugins/plugin-manager.svelte";
  import { hookState, clearHookTrace, runHookFilter } from "../plugins/hook-engine.svelte";
  import { toast } from "../store.svelte";

  let { mode = "full" }: { mode?: "full" | "download" } = $props();

  type Tab = "list" | "repo" | "env" | "editor" | "wasm" | "hooks";
  let repoItems = $state<BuiltinPluginCatalogItem[]>([]);
  let repoCategory = $state<string>("全部");
  let repoSearch = $state<string>("");
  let repoLoading = $state<boolean>(false);
  let installingRepoId = $state<string | null>(null);
  let tab = $state<Tab>(mode === "download" ? "repo" : "list");

  // 新建空白插件
  let showCreate = $state(false);
  let newId = $state("");
  let newName = $state("");

  // 在线热重载编辑器
  let editId = $state<string | null>(null);
  let editFile = $state<"index.js" | "style.css" | "plugin.json">("index.js");
  let editBundle = $state<PluginBundle | null>(null);
  let editContent = $state("");
  let saving = $state(false);

  // WASM 调试器
  let wasmPluginId = $state<string>("");
  let wasmFn = $state<string>("");
  let wasmArgsText = $state<string>("19, 23");
  let wasmResult = $state<string>("");

  // 原生后端 Hook 快照
  let backendHooks = $state<{
    extraJvmArgs: string[];
    removeJvmArgs: string[];
    extraEnv: Record<string, string>;
    urlRewrites: { from: string; to: string }[];
    customCrashRules: { id: string; title: string; pattern: string }[];
  } | null>(null);

  // 运行环境与渲染器状态
  let envSnapshot = $state<EnvironmentSnapshot | null>(null);
  let envLoading = $state(false);
  let envSaving = $state(false);
  let downloadingKind = $state<string | null>(null);
  let runtimeEdits = $state<
    Record<string, { customBin: string; homeDir: string; downloadUrl: string }>
  >({});
  let globalEnvText = $state("");

  // 添加自定义渲染器表单
  let showAddRenderer = $state(false);
  let newRendId = $state("");
  let newRendName = $state("");
  let newRendPlatform = $state("all");
  let newRendLib = $state("");
  let newRendUrl = $state("");
  let newRendDesc = $state("");
  let newRendEnvText = $state("");

  let zipInput = $state<HTMLInputElement | null>(null);
  let wasmInput = $state<HTMLInputElement | null>(null);

  $effect(() => {
    void refreshPluginList();
    void loadBackendHooks();
    void loadRepoCatalog();
  });

  async function loadRepoCatalog() {
    repoLoading = true;
    try {
      repoItems = await listPluginRepo();
    } finally {
      repoLoading = false;
    }
  }

  const repoCategories = $derived([
    "全部",
    ...Array.from(new Set(repoItems.map((i) => i.category))),
  ]);

  const isOnlineRepo = $derived(repoItems.some((i) => i.source === "online"));

  const filteredRepoItems = $derived.by(() => {
    const q = repoSearch.trim().toLowerCase();
    return repoItems.filter((i) => {
      if (repoCategory !== "全部" && i.category !== repoCategory) return false;
      if (!q) return true;
      return (
        i.name.toLowerCase().includes(q) ||
        i.id.toLowerCase().includes(q) ||
        i.description.toLowerCase().includes(q) ||
        i.tags.some((t) => t.toLowerCase().includes(q))
      );
    });
  });

  const installedIds = $derived(new Set(pluginState.list.map((p) => p.id)));

  let pendingInstall = $state<BuiltinPluginCatalogItem | null>(null);
  const PERM_LABELS: Record<string, string> = {
    ui: "界面扩展（注入首页小组件、自定义页面或样式）",
    storage: "本地存储（读写插件独立配置与缓存）",
    network: "网络与请求（改写下载源或发起外部请求）",
    wasm: "WebAssembly 沙盒计算模块",
    env: "运行环境与渲染器配置",
  };

  function requestInstallRepo(item: BuiltinPluginCatalogItem) {
    pendingInstall = item;
  }

  async function confirmInstallRepo() {
    if (!pendingInstall) return;
    const item = pendingInstall;
    pendingInstall = null;
    installingRepoId = item.id;
    try {
      await installRepoPlugin(item.id, item.downloadUrl);
      await loadBackendHooks();
      toast(`已授权并安装插件：${item.name}`, "ok");
    } catch (e) {
      toast(`安装失败：${String(e)}`, "err");
    } finally {
      installingRepoId = null;
    }
  }

  function hasNewerCatalogVersion(installedId: string, installedVer: string): BuiltinPluginCatalogItem | null {
    const cat = repoItems.find((r) => r.id === installedId);
    if (!cat || cat.version === installedVer) return null;
    return cat;
  }

  async function checkPluginUpdates() {
    await loadRepoCatalog();
    let count = 0;
    for (const p of pluginState.list) {
      if (hasNewerCatalogVersion(p.id, p.version)) count += 1;
    }
    if (count > 0) toast(`发现 ${count} 个已安装插件有新版本可升级`, "ok");
    else toast("全部已安装插件均为最新版本", "ok");
  }

  async function loadBackendHooks() {
    try {
      backendHooks = await invoke("plugin_get_backend_hooks");
    } catch {
      backendHooks = null;
    }
  }

  function runtimeIcon(kind: string): string {
    if (kind === "jre") return "coffee";
    if (kind === "rust" || kind === "go") return "cpu";
    if (kind === "python") return "code";
    return "terminal";
  }

  function parseKvLines(text: string): Record<string, string> {
    const out: Record<string, string> = {};
    for (const raw of text.split(/\r?\n/)) {
      const line = raw.trim();
      if (!line || line.startsWith("#")) continue;
      const idx = line.indexOf("=");
      if (idx > 0) {
        const k = line.slice(0, idx).trim();
        const v = line.slice(idx + 1).trim();
        if (k) out[k] = v;
      }
    }
    return out;
  }

  function formatKvLines(map: Record<string, string> | undefined): string {
    if (!map) return "";
    return Object.entries(map)
      .map(([k, v]) => `${k}=${v}`)
      .join("\n");
  }

  async function loadEnvironments() {
    envLoading = true;
    try {
      const snap = await invoke<EnvironmentSnapshot>("plugin_detect_environments");
      envSnapshot = snap;
      const edits: Record<string, { customBin: string; homeDir: string; downloadUrl: string }> = {};
      for (const rt of snap.runtimes) {
        edits[rt.kind] = {
          customBin: rt.configuredBin ?? "",
          homeDir: rt.configuredHome ?? "",
          downloadUrl: rt.downloadUrl ?? "",
        };
      }
      runtimeEdits = edits;
      globalEnvText = formatKvLines(snap.config.globalEnv);
    } catch (e) {
      toast(`探测运行环境失败：${String(e)}`, "err");
    } finally {
      envLoading = false;
    }
  }

  async function saveEnvConfig() {
    if (!envSnapshot) return;
    envSaving = true;
    try {
      const nextRuntimes: Record<string, EnvRuntimeOverride> = {
        ...(envSnapshot.config.runtimes ?? {}),
      };
      for (const [kind, ed] of Object.entries(runtimeEdits)) {
        const prev = nextRuntimes[kind];
        nextRuntimes[kind] = {
          kind,
          customBin: ed.customBin.trim(),
          homeDir: ed.homeDir.trim(),
          downloadUrl: ed.downloadUrl.trim(),
          extraArgs: prev?.extraArgs ?? [],
          envVars: prev?.envVars ?? {},
        };
      }
      const nextCfg: PluginEnvConfig = {
        ...envSnapshot.config,
        runtimes: nextRuntimes,
        globalEnv: parseKvLines(globalEnvText),
      };
      await invoke("plugin_save_env_config", { config: nextCfg });
      await loadEnvironments();
      await loadBackendHooks();
      toast("运行环境与全局环境变量已保存并同步到后端 Hook", "ok");
    } catch (e) {
      toast(`保存环境配置失败：${String(e)}`, "err");
    } finally {
      envSaving = false;
    }
  }

  async function downloadPortableRuntime(kind: string) {
    const url = runtimeEdits[kind]?.downloadUrl?.trim() ?? "";
    if (!url) {
      toast("请先填写该运行环境的便携包 (.zip) 下载地址", "err");
      return;
    }
    downloadingKind = kind;
    try {
      const info = await invoke<{ label: string; path: string }>("plugin_download_runtime", {
        kind,
        url,
      });
      await loadEnvironments();
      toast(`${info.label} 便携包已安装：${info.path}`, "ok");
    } catch (e) {
      toast(`下载安装失败：${String(e)}`, "err");
    } finally {
      downloadingKind = null;
    }
  }

  async function switchRendererItem(id: string, isCustom: boolean) {
    try {
      if (!isCustom) {
        await invoke("set_active_renderer", { id });
      }
      if (envSnapshot) {
        const nextCfg: PluginEnvConfig = {
          ...envSnapshot.config,
          activeRenderer: id,
        };
        await invoke("plugin_save_env_config", { config: nextCfg });
      }
      await loadEnvironments();
      await loadBackendHooks();
      toast(`已切换渲染器为 ${id}`, "ok");
    } catch (e) {
      toast(`切换渲染器失败：${String(e)}`, "err");
    }
  }

  async function handleAddCustomRenderer() {
    const id = newRendId.trim();
    const name = newRendName.trim() || id;
    if (!id) {
      toast("请填写渲染器 ID（如 custom-zink）", "err");
      return;
    }
    try {
      await invoke("plugin_register_custom_renderer", {
        renderer: {
          id,
          name,
          platform: newRendPlatform.trim() || "all",
          libName: newRendLib.trim(),
          downloadUrl: newRendUrl.trim(),
          envVars: parseKvLines(newRendEnvText),
          description: newRendDesc.trim(),
        },
      });
      showAddRenderer = false;
      newRendId = "";
      newRendName = "";
      newRendLib = "";
      newRendUrl = "";
      newRendDesc = "";
      newRendEnvText = "";
      await loadEnvironments();
      await loadBackendHooks();
      toast(`自定义渲染器「${name}」已注册`, "ok");
    } catch (e) {
      toast(`注册渲染器失败：${String(e)}`, "err");
    }
  }

  async function handleRemoveCustomRenderer(id: string) {
    try {
      await invoke("plugin_remove_custom_renderer", { id });
      await loadEnvironments();
      await loadBackendHooks();
      toast(`已移除自定义渲染器 ${id}`, "ok");
    } catch (e) {
      toast(`移除失败：${String(e)}`, "err");
    }
  }

  async function openEditor(id: string) {
    try {
      const b = await invoke<PluginBundle>("plugin_load_bundle", { id });
      editId = id;
      editBundle = b;
      editFile = "index.js";
      editContent = b.jsCode ?? "";
      tab = "editor";
    } catch (e) {
      toast(String(e), "err");
    }
  }

  function switchEditFile(f: "index.js" | "style.css" | "plugin.json") {
    editFile = f;
    if (!editBundle) return;
    if (f === "index.js") editContent = editBundle.jsCode ?? "";
    else if (f === "style.css") editContent = editBundle.cssCode ?? "";
    else editContent = JSON.stringify(editBundle.manifest, null, 2);
  }

  async function saveAndHotReload() {
    if (!editId) return;
    saving = true;
    try {
      const updated = await invoke<PluginBundle>("plugin_save_file", {
        id: editId,
        relPath: editFile,
        content: editContent,
      });
      editBundle = updated;
      await refreshPluginList();
      await loadOrHotReloadPlugin(editId, false);
      await loadBackendHooks();
    } catch (e) {
      toast(`保存失败：${String(e)}`, "err");
    } finally {
      saving = false;
    }
  }

  async function handleZipImport(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    if (!file) return;
    try {
      const buf = new Uint8Array(await file.arrayBuffer());
      let bin = "";
      for (let i = 0; i < buf.length; i++) bin += String.fromCharCode(buf[i]);
      const zipBase64 = btoa(bin);
      const bundle = await invoke<PluginBundle>("plugin_import_zip_base64", { zipBase64 });
      await refreshPluginList();
      await loadOrHotReloadPlugin(bundle.manifest.id, false);
      await loadBackendHooks();
    } catch (err) {
      toast(`导入插件失败：${String(err)}`, "err");
    } finally {
      input.value = "";
    }
  }

  async function handleWasmUpload(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    if (!file || !editId) return;
    try {
      const buf = new Uint8Array(await file.arrayBuffer());
      let bin = "";
      for (let i = 0; i < buf.length; i++) bin += String.fromCharCode(buf[i]);
      const wasmBase64 = btoa(bin);
      editBundle = await invoke<PluginBundle>("plugin_save_wasm_base64", {
        id: editId,
        wasmBase64,
      });
      await refreshPluginList();
      await loadOrHotReloadPlugin(editId, false);
      toast(`WASM 模块已更新并热重载 (${buf.length}B)`, "ok");
    } catch (err) {
      toast(`上传 WASM 失败：${String(err)}`, "err");
    } finally {
      input.value = "";
    }
  }

  async function handleCreateBlank() {
    const id = newId.trim();
    if (!id) {
      toast("请填写插件 ID（仅限字母/数字/连字符）", "err");
      return;
    }
    try {
      await createBlankPlugin(id, newName.trim() || id);
      showCreate = false;
      newId = "";
      newName = "";
      await openEditor(id);
    } catch (e) {
      toast(String(e), "err");
    }
  }

  async function handleCreateSample() {
    try {
      await installSamplePlugin();
      await loadBackendHooks();
    } catch (e) {
      toast(String(e), "err");
    }
  }

  async function reloadAllActive() {
    for (const p of pluginState.list) {
      if (p.enabled) {
        await loadOrHotReloadPlugin(p.id, true);
      }
    }
    await loadBackendHooks();
    toast("已热重载全部启用插件", "ok");
  }

  const wasmRuntimes = $derived(
    Object.values(pluginState.runtimes).filter((rt) => rt.status === "active" && rt.wasm),
  );

  function runWasmTest() {
    const rt = wasmRuntimes.find((r) => r.id === wasmPluginId) ?? wasmRuntimes[0];
    if (!rt?.wasm) {
      wasmResult = "当前无运行中的 WASM 插件";
      return;
    }
    const fnName = wasmFn || rt.wasm.exportNames[0];
    if (!fnName) {
      wasmResult = "该 WASM 无导出函数";
      return;
    }
    try {
      const args = wasmArgsText
        .split(",")
        .map((s) => s.trim())
        .filter(Boolean)
        .map((s) => Number(s));
      const res = rt.wasm.call(fnName, ...args);
      wasmResult = `${rt.id}.${fnName}(${args.join(", ")}) => ${JSON.stringify(res)}`;
    } catch (e) {
      wasmResult = `调用失败：${String(e)}`;
    }
  }

  async function fireTestHook() {
    const res = await runHookFilter("ipc:before", { cmd: "plugin_probe", args: { ping: true } }, "手动测试 Hook");
    toast(
      res.cancelled
        ? `测试 Hook 被拦截，返回值：${JSON.stringify(res.cancelValue)}`
        : `测试 Hook 执行完成（当前注册 ${hookState.registrations.length} 个 Hook）`,
      "ok",
    );
  }
</script>

<div class="ps-root">
  {#if mode === "full"}
    <div class="card panel">
      <div class="card-title-row">
        <span class="icon-chip"><Icon name="spark" size="sm" /></span>
        <h3>插件系统</h3>
        <span class="badge" class:ok={hookState.ipcHookInstalled}>
          {hookState.ipcHookInstalled ? "IPC Hook 就绪" : "演示模式"}
        </span>
        <span class="title-spacer"></span>
        <button class="btn btn-sm btn-ghost" onclick={() => void reloadAllActive()}><Icon name="bolt" size="sm" /><span>全部热重载</span></button>
      </div>

      <div class="ps-tabs">
        <button class="chip ps-tab-chip" class:active={tab === "list"} onclick={() => (tab = "list")}>
          <Icon name="puzzle" size="xs" /><span>已安装 ({pluginState.list.length})</span>
        </button>
        <button
          class="chip ps-tab-chip"
          class:active={tab === "repo"}
          onclick={() => {
            tab = "repo";
            if (repoItems.length === 0) void loadRepoCatalog();
          }}
        >
          <Icon name="download" size="xs" /><span>在线仓库 ({repoItems.length})</span>
        </button>
        <button
          class="chip ps-tab-chip"
          class:active={tab === "env"}
          onclick={() => {
            tab = "env";
            if (!envSnapshot) void loadEnvironments();
          }}
        >
          <Icon name="terminal" size="xs" /><span>环境与渲染器</span>
        </button>
        <button class="chip ps-tab-chip" class:active={tab === "editor"} onclick={() => (tab = "editor")}>
          <Icon name="code" size="xs" /><span>编辑器</span>
        </button>
        <button class="chip ps-tab-chip" class:active={tab === "wasm"} onclick={() => (tab = "wasm")}>
          <Icon name="package" size="xs" /><span>WASM ({wasmRuntimes.length})</span>
        </button>
        <button
          class="chip ps-tab-chip"
          class:active={tab === "hooks"}
          onclick={() => {
            tab = "hooks";
            void loadBackendHooks();
          }}
        >
          <Icon name="link" size="xs" /><span>Hook ({hookState.registrations.length})</span>
        </button>
      </div>
    </div>
  {:else}
    <div class="ps-dl-bar">
      <div class="chip-row">
        <button class="chip ps-tab-chip" class:active={tab === "repo"} onclick={() => (tab = "repo")}>
          <Icon name="download" size="xs" /><span>在线仓库 ({repoItems.length})</span>
        </button>
        <button class="chip ps-tab-chip" class:active={tab === "list"} onclick={() => (tab = "list")}>
          <Icon name="puzzle" size="xs" /><span>已安装 ({pluginState.list.length})</span>
        </button>
      </div>
      <span class="title-spacer"></span>
      <span class="badge" class:ok={isOnlineRepo}>{isOnlineRepo ? "仓库在线" : "离线内置"}</span>
      <button class="btn btn-sm btn-ghost" disabled={repoLoading} onclick={() => void loadRepoCatalog()}>
        <Icon name="refresh" size="xs" /><span>{repoLoading ? "刷新中…" : "刷新"}</span>
      </button>
    </div>
  {/if}

  {#if tab === "list"}
    <div class="card panel">
      <div class="ps-toolbar">
        <button class="btn btn-sm btn-primary" onclick={() => void handleCreateSample()}>
          + 一键安装示例插件 (WASM + Hook)
        </button>
        <button class="btn btn-sm btn-ghost" onclick={() => (showCreate = !showCreate)}>
          + 新建空白插件
        </button>
        <button class="btn btn-sm btn-ghost" onclick={() => zipInput?.click()}>
          导入 .qplugin / .zip
        </button>
        <input
          bind:this={zipInput}
          type="file"
          accept=".zip,.qplugin"
          style="display:none"
          onchange={handleZipImport}
        />
      </div>

      {#if showCreate}
        <div class="ps-create-box">
          <input class="input" placeholder="插件 ID（如 my-hook-plugin）" bind:value={newId} />
          <input class="input" placeholder="显示名称（如 我的增强插件）" bind:value={newName} />
          <button class="btn btn-sm btn-primary" onclick={() => void handleCreateBlank()}>创建并编辑</button>
        </div>
      {/if}

      {#if pluginState.pages.length > 0}
        <div class="ps-pages-bar">
          <span class="ps-label">插件自定义页面：</span>
          {#each pluginState.pages as pg (pg.id)}
            <button class="btn btn-sm btn-ghost" onclick={() => openPluginPage(pg.id)}>
              {pg.title}
            </button>
          {/each}
        </div>
      {/if}

      {#if pluginState.list.length === 0}
        <p class="ps-empty">
          尚未安装任何插件。点击上方「一键安装示例插件」即可立即体验前端热重载、真实 WASM 计算与全链路 Hook 拦截。
        </p>
      {:else}
        <div class="ps-list">
          {#each pluginState.list as p (p.id)}
            {@const rt = pluginState.runtimes[p.id]}
            <div class="ps-item">
              <div class="ps-item-head">
                <div>
                  <b class="ps-name" data-no-i18n>{p.name}</b>
                  <span class="ps-ver" data-no-i18n>v{p.version} · {p.id}</span>
                </div>
                <div class="ps-pills">
                  {#if p.hasJs}<span class="pill">JS</span>{/if}
                  {#if p.hasCss}<span class="pill">CSS</span>{/if}
                  {#if p.hasWasm}<span class="pill wasm">WASM {p.wasmSize}B</span>{/if}
                  {#if rt?.status === "active"}
                    <span class="pill active">运行中 #{rt.loadCount}</span>
                  {:else if rt?.status === "error"}
                    <span class="pill err">异常</span>
                  {:else}
                    <span class="pill">已禁用</span>
                  {/if}
                </div>
              </div>
              {#if p.description}
                <div class="ps-desc">{p.description}</div>
              {/if}
              {#if rt?.error}
                <div class="ps-err" data-no-i18n>{rt.error}</div>
              {/if}
              <div class="ps-actions">
                <button
                  class="btn btn-sm {p.enabled ? 'btn-ghost' : 'btn-primary'}"
                  onclick={() => void togglePlugin(p.id, !p.enabled)}
                >
                  {p.enabled ? "禁用" : "启用"}
                </button>
                <button
                  class="btn btn-sm btn-ghost"
                  disabled={!p.enabled}
                  onclick={() => void loadOrHotReloadPlugin(p.id, false)}
                >
                  <Icon name="bolt" size="xs" /><span>热重载</span>
                </button>
                <button class="btn btn-sm btn-ghost" onclick={() => void openEditor(p.id)}>
                  编辑代码
                </button>
                <button class="btn btn-sm btn-ghost danger" onclick={() => void removePlugin(p.id)}>
                  卸载
                </button>
              </div>
            </div>
          {/each}
        </div>
      {/if}
    </div>
  {:else if tab === "repo"}
    <div class="card panel">
      <div class="ps-repo-toolbar">
        <div class="search-box" style="flex:1;min-width:180px">
          <Icon name="search" />
          <input placeholder="搜索插件名称或功能…" autocomplete="off" bind:value={repoSearch} />
        </div>
        <div class="chip-row">
          {#each repoCategories as cat (cat)}
            <button
              class="chip ps-tab-chip"
              class:active={repoCategory === cat}
              onclick={() => (repoCategory = cat)}
            >
              {cat}
            </button>
          {/each}
        </div>
      </div>

      {#if repoLoading && repoItems.length === 0}
        <p class="ps-empty">正在从官方仓库同步在线插件列表…</p>
      {:else if filteredRepoItems.length === 0}
        <p class="ps-empty">没有匹配的插件</p>
      {:else}
        <div class="ps-list">
          {#each filteredRepoItems as item (item.id)}
            {@const installed = installedIds.has(item.id)}
            {@const page = pluginState.pages.find((pg) => pg.pluginId === item.id)}
            <div class="ps-item">
              <div class="ps-item-head">
                <div class="ps-item-title-row">
                  <b class="ps-name" data-no-i18n>{item.name}</b>
                  <span class="badge">{item.category}</span>
                  {#if item.hasWasm}<span class="badge ok">WASM</span>{/if}
                  {#if installed}<span class="badge ok">已安装</span>{/if}
                </div>
                <div class="ps-item-btns">
                  {#if page}
                    <button class="btn btn-sm btn-ghost" onclick={() => openPluginPage(page.id)}>打开</button>
                  {/if}
                  <button
                    class="btn btn-sm {installed ? 'btn-ghost' : 'btn-primary'}"
                    disabled={installingRepoId === item.id}
                    onclick={() => requestInstallRepo(item)}
                  >
                    {installingRepoId === item.id ? "安装中…" : installed ? "更新" : "安装"}
                  </button>
                </div>
              </div>
              <p class="ps-desc">{item.description}</p>
              <div class="ps-meta">
                <span>v{item.version} · {item.author}</span>
                {#each item.tags as tg (tg)}
                  <span class="badge">{tg}</span>
                {/each}
              </div>
            </div>
          {/each}
        </div>
      {/if}
    </div>
  {:else if tab === "env"}
    <div class="card panel">
      <div class="ps-toolbar">
        <b>运行环境管理（JRE / Node / Go / Python / Rust / Deno / Bun）</b>
        {#if envSnapshot}
          <span class="pill" data-no-i18n>{envSnapshot.platform} / {envSnapshot.arch}</span>
        {/if}
        <span class="title-spacer"></span>
        <button class="btn btn-sm btn-ghost" disabled={envLoading} onclick={() => void loadEnvironments()}>
          {envLoading ? "探测中…" : "重新探测"}
        </button>
        <button class="btn btn-sm btn-primary" disabled={envSaving || !envSnapshot} onclick={() => void saveEnvConfig()}>
          {envSaving ? "保存中…" : "保存环境配置"}
        </button>
      </div>

      {#if !envSnapshot}
        <p class="ps-empty">{envLoading ? "正在探测本机与便携运行环境…" : "点击「重新探测」加载运行环境。"}</p>
      {:else}
        <div class="ps-list">
          {#each envSnapshot.runtimes as rt (rt.kind)}
            {@const ed = runtimeEdits[rt.kind]}
            <div class="ps-item">
              <div class="ps-item-head">
                <div class="ps-icon-title">
                  <span class="icon-chip"><Icon name={runtimeIcon(rt.kind)} size="sm" /></span>
                  <b class="ps-name" data-no-i18n>{rt.label}</b>
                  <span class="ps-ver" data-no-i18n>{rt.kind}</span>
                </div>
                <div class="ps-pills">
                  {#if rt.available}
                    <span class="pill active">已就绪 · {rt.source}</span>
                  {:else}
                    <span class="pill err">未检测到</span>
                  {/if}
                  {#if rt.version}
                    <span class="pill" data-no-i18n>{rt.version}</span>
                  {/if}
                </div>
              </div>
              {#if rt.path}
                <div class="ps-desc" data-no-i18n>路径：{rt.path}</div>
              {/if}
              {#if ed}
                <div class="ps-env-grid">
                  <input
                    class="input"
                    placeholder="自定义可执行文件路径（留空则自动探测）"
                    bind:value={ed.customBin}
                  />
                  <input
                    class="input"
                    placeholder="HOME 目录（如 JAVA_HOME / GOROOT）"
                    bind:value={ed.homeDir}
                  />
                  <div class="ps-env-dl-row">
                    <input
                      class="input"
                      placeholder="便携包 (.zip) 下载地址（用于一键安装到插件环境目录）"
                      bind:value={ed.downloadUrl}
                    />
                    <button
                      class="btn btn-sm btn-ghost"
                      disabled={downloadingKind === rt.kind}
                      onclick={() => void downloadPortableRuntime(rt.kind)}
                    >
                      {downloadingKind === rt.kind ? "下载安装中…" : "下载并安装便携包"}
                    </button>
                  </div>
                </div>
              {/if}
            </div>
          {/each}
        </div>

        <div class="ps-sub-block">
          <b>全局环境变量</b>
          <p class="ps-desc">每行一个 KEY=VALUE，保存后自动注入启动器原生后端 Hook 环境变量表。</p>
          <textarea
            class="ps-code ps-env-ta"
            spellcheck="false"
            placeholder={"NODE_OPTIONS=--max-old-space-size=4096\nGOPROXY=https://goproxy.cn,direct"}
            bind:value={globalEnvText}
          ></textarea>
        </div>
      {/if}
    </div>

    <div class="card panel">
      <div class="ps-toolbar">
        <b>渲染器管理与插件扩展</b>
        <span class="title-spacer"></span>
        <button class="btn btn-sm btn-primary" onclick={() => (showAddRenderer = !showAddRenderer)}>
          + 添加自定义渲染器
        </button>
      </div>

      {#if showAddRenderer}
        <div class="ps-item" style="margin-bottom:10px">
          <div class="ps-env-grid">
            <input class="input" placeholder="渲染器 ID（如 custom-zink-2）" bind:value={newRendId} />
            <input class="input" placeholder="显示名称（如 Custom Zink / MobileGL 扩展）" bind:value={newRendName} />
            <input class="input" placeholder="适用平台（all / android / ios / linux / macos / windows）" bind:value={newRendPlatform} />
            <input class="input" placeholder="动态库名（如 libmobileglues.so / libGL.dylib）" bind:value={newRendLib} />
            <input class="input" placeholder="下载地址（可选 .zip / .so / .dylib）" bind:value={newRendUrl} />
            <input class="input" placeholder="说明（可选）" bind:value={newRendDesc} />
          </div>
          <textarea
            class="ps-code ps-env-ta"
            spellcheck="false"
            placeholder={"渲染器注入环境变量（每行 KEY=VALUE，例如：\nMESA_GL_VERSION_OVERRIDE=4.6\nLIBGL_ES=3"}
            bind:value={newRendEnvText}
          ></textarea>
          <div class="ps-actions">
            <button class="btn btn-sm btn-primary" onclick={() => void handleAddCustomRenderer()}>
              保存并注册渲染器
            </button>
            <button class="btn btn-sm btn-ghost" onclick={() => (showAddRenderer = false)}>取消</button>
          </div>
        </div>
      {/if}

      {#if envSnapshot}
        <div class="ps-list">
          {#each envSnapshot.renderers as rd (rd.id)}
            <div class="ps-item">
              <div class="ps-item-head">
                <div class="ps-icon-title">
                  <span class="icon-chip"><Icon name="gpu" size="sm" /></span>
                  <b class="ps-name" data-no-i18n>{rd.name}</b>
                  <span class="ps-ver" data-no-i18n>{rd.id} · {rd.platform}</span>
                </div>
                <div class="ps-pills">
                  {#if rd.active}
                    <span class="pill active">当前使用</span>
                  {/if}
                  <span class="pill {rd.custom ? 'wasm' : ''}">
                    {rd.custom ? "自定义渲染器" : "内置渲染器"}
                  </span>
                  {#if rd.installed}
                    <span class="pill active">已安装</span>
                  {/if}
                </div>
              </div>
              {#if rd.description}
                <div class="ps-desc">{rd.description}</div>
              {/if}
              <div class="ps-actions">
                <button
                  class="btn btn-sm {rd.active ? 'btn-ghost' : 'btn-primary'}"
                  disabled={rd.active}
                  onclick={() => void switchRendererItem(rd.id, rd.custom)}
                >
                  {rd.active ? "当前使用" : "切换渲染器"}
                </button>
                {#if rd.custom}
                  <button
                    class="btn btn-sm btn-ghost danger"
                    onclick={() => void handleRemoveCustomRenderer(rd.id)}
                  >
                    移除
                  </button>
                {/if}
              </div>
            </div>
          {/each}
        </div>
      {/if}
    </div>
  {:else if tab === "editor"}
    <div class="card panel">
      {#if !editId}
        <p class="ps-empty">请先在「已安装」页点击任意插件的「编辑代码」。</p>
      {:else}
        <div class="ps-toolbar">
          <b data-no-i18n>{editId}</b>
          <div class="chip-row" data-no-i18n>
            <button class="chip" class:active={editFile === "index.js"} onclick={() => switchEditFile("index.js")}>
              index.js
            </button>
            <button class="chip" class:active={editFile === "style.css"} onclick={() => switchEditFile("style.css")}>
              style.css
            </button>
            <button class="chip" class:active={editFile === "plugin.json"} onclick={() => switchEditFile("plugin.json")}>
              plugin.json
            </button>
          </div>
          <span class="title-spacer"></span>
          <button class="btn btn-sm btn-ghost" onclick={() => wasmInput?.click()}>
            上传 main.wasm
          </button>
          <input
            bind:this={wasmInput}
            type="file"
            accept=".wasm"
            style="display:none"
            onchange={handleWasmUpload}
          />
          <button class="btn btn-sm btn-primary" disabled={saving} onclick={() => void saveAndHotReload()}>
            <Icon name="bolt" size="xs" /><span>{saving ? "热重载中…" : "保存并热重载"}</span>
          </button>
        </div>
        <textarea class="ps-code" spellcheck="false" bind:value={editContent}></textarea>
      {/if}
    </div>
  {:else if tab === "wasm"}
    <div class="card panel">
      {#if wasmRuntimes.length === 0}
        <p class="ps-empty">当前没有运行中的 WASM 插件。安装示例插件或为插件上传 .wasm 模块即可在线调试。</p>
      {:else}
        <div class="ps-list">
          {#each wasmRuntimes as rt (rt.id)}
            <div class="ps-item">
              <div class="ps-item-head">
                <b data-no-i18n>{rt.id}</b>
                <span class="pill wasm">{rt.wasm?.byteLength ?? 0} bytes</span>
              </div>
              <div class="ps-desc" data-no-i18n>
                Exports: {rt.wasm?.exportNames.join(", ") || "(none)"}
              </div>
            </div>
          {/each}
        </div>
        <div class="ps-wasm-runner">
          <select class="input" bind:value={wasmPluginId}>
            {#each wasmRuntimes as rt (rt.id)}
              <option value={rt.id}>{rt.id}</option>
            {/each}
          </select>
          <input class="input" placeholder="导出函数名（如 add）" bind:value={wasmFn} />
          <input class="input" placeholder="数字参数（逗号分隔，如 19, 23）" bind:value={wasmArgsText} />
          <button class="btn btn-sm btn-primary" onclick={runWasmTest}>执行 WASM</button>
        </div>
        {#if wasmResult}
          <pre class="ps-pre" data-no-i18n>{wasmResult}</pre>
        {/if}
      {/if}
    </div>
  {:else if tab === "hooks"}
    <div class="card panel">
      <div class="ps-toolbar">
        <b>已注册前端 Hook ({hookState.registrations.length})</b>
        <span class="title-spacer"></span>
        <button class="btn btn-sm btn-primary" onclick={() => void fireTestHook()}>触发测试 Hook</button>
        <button class="btn btn-sm btn-ghost" onclick={clearHookTrace}>清空追踪</button>
      </div>
      {#if hookState.registrations.length === 0}
        <p class="ps-empty">暂无插件注册 Hook。</p>
      {:else}
        <div class="ps-list">
          {#each hookState.registrations as r (r.id)}
            <div class="ps-hook-row" data-no-i18n>
              <span class="pill active">{r.hookName}</span>
              <span>plugin: <b>{r.pluginId}</b></span>
              <span class="ps-ver">priority: {r.priority}</span>
            </div>
          {/each}
        </div>
      {/if}

      {#if backendHooks}
        <div class="ps-sub-block">
          <b>Rust 原生后端 Hook 补丁</b>
          <pre class="ps-pre" data-no-i18n>{JSON.stringify(backendHooks, null, 2)}</pre>
        </div>
      {/if}

      <div class="ps-sub-block">
        <div class="ps-toolbar">
          <b>实时 Hook 调用追踪 ({hookState.trace.length})</b>
        </div>
        <div class="ps-trace">
          {#each hookState.trace.slice(0, 25) as tr (tr.id)}
            <div class="ps-trace-row" data-no-i18n>
              <span class="pill">{tr.hookName}</span>
              <span>{tr.pluginId}</span>
              <span class="ps-ver">{tr.durationMs}ms</span>
              <span>{tr.summary}</span>
            </div>
          {/each}
        </div>
      </div>

      <div class="ps-sub-block">
        <div class="ps-toolbar">
          <b>插件控制台 ({pluginState.logs.length})</b>
          <span class="title-spacer"></span>
          <button class="btn btn-sm btn-ghost" onclick={clearPluginLogs}>清空</button>
        </div>
        <div class="ps-trace">
          {#each pluginState.logs.slice(0, 30) as l (l.id)}
            <div class="ps-trace-row lv-{l.level}" data-no-i18n>
              <span class="pill">{l.pluginId}</span>
              <span>{l.msg}</span>
            </div>
          {/each}
        </div>
      </div>
    </div>
  {/if}
</div>


{#if pendingInstall}
  <button
    type="button"
    class="ps-perm-scrim"
    aria-label="关闭插件授权弹窗"
    onclick={() => (pendingInstall = null)}
  ></button>
  <div class="ps-perm-dlg card panel" role="dialog" aria-modal="true" tabindex="-1">
    <div class="card-title-row">
      <Icon name="shield" />
      <h3>安装插件权限确认 · {pendingInstall.name}</h3>
    </div>
    <p class="page-sub">
      版本 v{pendingInstall.version} · 作者 {pendingInstall.author}
      {#if pendingInstall.minQuartzVersion}
        · 要求 Quartz ≥ v{pendingInstall.minQuartzVersion}
      {/if}
    </p>
    <p class="hint">{pendingInstall.description}</p>
    <div class="ps-perm-list">
      <div class="ps-perm-title">该插件申请以下权限：</div>
      {#each (pendingInstall.permissions?.length ? pendingInstall.permissions : (pendingInstall.hasWasm ? ["ui", "wasm"] : ["ui", "storage"])) as perm (perm)}
        <div class="ps-perm-row">
          <span class="badge">{perm}</span>
          <span>{PERM_LABELS[perm] ?? "扩展能力权限"}</span>
        </div>
      {/each}
      {#if pendingInstall.hasWasm}
        <div class="ps-perm-row">
          <span class="badge badge-warn">wasm</span>
          <span>包含 WebAssembly 二进制模块（将在沙盒内运行）</span>
        </div>
      {/if}
    </div>
    <div class="ps-perm-actions">
      <button class="btn btn-sm btn-ghost" onclick={() => (pendingInstall = null)}>取消</button>
      <button class="btn btn-sm btn-primary" onclick={() => void confirmInstallRepo()}>
        确认授权并安装
      </button>
    </div>
  </div>
{/if}

<style>
  .ps-dl-bar {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
  }
  .ps-repo-toolbar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
    margin-bottom: 12px;
  }
  .ps-item-title-row,
  .ps-item-btns {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
  }
  .ps-root { display: flex; flex-direction: column; gap: 12px; }
  .ps-tabs { display: flex; flex-wrap: wrap; gap: 6px; margin-top: 8px; }
  .ps-tab-chip { display: inline-flex; align-items: center; gap: 5px; }
  .ps-icon-title { display: inline-flex; align-items: center; gap: 8px; }
  .ps-toolbar { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; margin-bottom: 10px; }
  .ps-create-box { display: flex; flex-wrap: wrap; gap: 8px; margin-bottom: 12px; }
  .ps-create-box .input { flex: 1 1 180px; }
  .ps-pages-bar { display: flex; flex-wrap: wrap; align-items: center; gap: 6px; margin-bottom: 10px; padding: 8px 10px; border-radius: 10px; background: rgba(99, 102, 241, 0.08); }
  .ps-label { font-size: 12px; font-weight: 600; color: var(--text-dim); }
  .ps-list { display: flex; flex-direction: column; gap: 8px; }
  .ps-item { padding: 11px 12px; border-radius: 12px; border: 1px solid var(--border-dim, rgba(255,255,255,0.08)); background: var(--bg-inset, rgba(255,255,255,0.02)); display: flex; flex-direction: column; gap: 6px; }
  .ps-item-head { display: flex; align-items: center; justify-content: space-between; gap: 8px; flex-wrap: wrap; }
  .ps-name { font-size: 14px; }
  .ps-ver { font-size: 11px; color: var(--text-dim); margin-left: 6px; }
  .ps-pills { display: flex; flex-wrap: wrap; gap: 4px; }
  .pill { font-size: 10px; padding: 2px 7px; border-radius: 999px; background: rgba(255,255,255,0.08); color: var(--text-dim); }
  .pill.wasm { background: rgba(139, 92, 246, 0.2); color: #c4b5fd; }
  .pill.active { background: rgba(34, 197, 94, 0.2); color: #86efac; }
  .pill.err { background: rgba(239, 68, 68, 0.2); color: #fca5a5; }
  .ps-desc { font-size: 12px; color: var(--text-dim); line-height: 1.45; }
  .ps-err { font-size: 11px; color: #fca5a5; font-family: ui-monospace, monospace; }
  .ps-actions { display: flex; flex-wrap: wrap; gap: 6px; margin-top: 2px; }
  .ps-empty { font-size: 13px; color: var(--text-dim); margin: 4px 0; }
  .ps-code { width: 100%; min-height: 320px; font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: 12px; line-height: 1.5; padding: 10px; border-radius: 10px; border: 1px solid var(--border-dim); background: rgba(0,0,0,0.3); color: var(--text); resize: vertical; box-sizing: border-box; }
  .ps-env-ta { min-height: 86px; }
  .ps-env-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(220px, 1fr)); gap: 6px; margin-top: 4px; }
  .ps-env-dl-row { grid-column: 1 / -1; display: flex; gap: 6px; flex-wrap: wrap; }
  .ps-env-dl-row .input { flex: 1 1 220px; }
  .ps-wasm-runner { display: flex; flex-wrap: wrap; gap: 8px; margin-top: 10px; }
  .ps-wasm-runner .input { flex: 1 1 140px; }
  .ps-pre { margin: 8px 0 0; padding: 10px; border-radius: 8px; background: rgba(0,0,0,0.32); font-size: 11px; overflow-x: auto; max-height: 220px; }
  .ps-hook-row { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; font-size: 12px; padding: 6px 8px; border-radius: 8px; background: rgba(255,255,255,0.03); }
  .ps-sub-block { margin-top: 14px; display: flex; flex-direction: column; gap: 6px; }
  .ps-trace { display: flex; flex-direction: column; gap: 4px; max-height: 200px; overflow-y: auto; }
  .ps-trace-row { display: flex; align-items: center; gap: 6px; font-size: 11px; padding: 4px 6px; border-radius: 6px; background: rgba(0,0,0,0.2); }
  .ps-trace-row.lv-err { color: #fca5a5; }
  .ps-trace-row.lv-warn { color: #fde68a; }
  .badge.ok { background: rgba(34, 197, 94, 0.2); color: #86efac; }
  .danger { color: #fca5a5; }
  .ps-perm-scrim {
    position: fixed;
    inset: 0;
    background: rgba(0, 0, 0, 0.55);
    border: 0;
    z-index: 90;
  }
  .ps-perm-dlg {
    position: fixed;
    top: 50%;
    left: 50%;
    transform: translate(-50%, -50%);
    width: min(460px, calc(100vw - 32px));
    z-index: 91;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .ps-perm-list {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 10px;
    border-radius: 10px;
    border: 1px solid var(--border);
    background: color-mix(in srgb, var(--surface-2) 75%, transparent);
    font-size: 12.5px;
  }
  .ps-perm-title {
    font-weight: 600;
  }
  .ps-perm-row {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .ps-perm-actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 4px;
  }
</style>
