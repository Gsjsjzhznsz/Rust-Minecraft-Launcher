/* Quartz 插件管理器：前端零刷新热重载（Blob ES Module + CSS 注入 + Disposer 清理）
   + WASM 实例托管 + UI 插槽注册 + 原生后端 Hook 同步 */

import { invoke } from "@tauri-apps/api/core";
import {
  registerHook,
  unregisterPluginHooks,
  runHookFilter,
  emitHookEvent,
  installGlobalIpcHook,
  hookState,
  type HookHandler,
} from "./hook-engine.svelte";
import { instantiatePluginWasm, type PluginWasmRuntime } from "./wasm-runtime";
import { showPage, toast } from "../store.svelte";
import { applyDomTranslations, i18nState, setLang, t } from "../i18n.svelte";

export interface PluginManifest {
  id: string;
  name: string;
  version: string;
  author: string;
  description: string;
  entry?: string | null;
  style?: string | null;
  wasm?: string | null;
  minQuartzVersion?: string | null;
  permissions: string[];
  hooks: string[];
}

export interface BuiltinPluginCatalogItem {
  id: string;
  name: string;
  version: string;
  author: string;
  category: string;
  description: string;
  tags: string[];
  hasWasm: boolean;
  minQuartzVersion?: string | null;
  permissions?: string[];
  hooks: string[];
  downloadUrl?: string | null;
  source?: string;
}

export interface PluginSummary {
  id: string;
  name: string;
  version: string;
  author: string;
  description: string;
  enabled: boolean;
  hasJs: boolean;
  hasCss: boolean;
  hasWasm: boolean;
  wasmSize: number;
  permissions: string[];
  hooks: string[];
  revision: number;
  dir: string;
}

export interface PluginBundle {
  manifest: PluginManifest;
  enabled: boolean;
  revision: number;
  jsCode: string | null;
  cssCode: string | null;
  wasmBase64: string | null;
  wasmSize: number;
  files: string[];
}

export interface EnvRuntimeOverride {
  kind: string;
  customBin: string;
  homeDir: string;
  downloadUrl: string;
  extraArgs: string[];
  envVars: Record<string, string>;
}

export interface CustomPluginRenderer {
  id: string;
  name: string;
  platform: string;
  libName: string;
  downloadUrl: string;
  envVars: Record<string, string>;
  description: string;
}

export interface PluginEnvConfig {
  activeJre: string;
  activeRenderer: string;
  runtimes: Record<string, EnvRuntimeOverride>;
  customRenderers: CustomPluginRenderer[];
  globalEnv: Record<string, string>;
}

export interface DetectedRuntimeInfo {
  kind: string;
  label: string;
  available: boolean;
  source: string;
  path: string;
  version: string;
  configuredBin: string;
  configuredHome: string;
  downloadUrl: string;
}

export interface DetectedRendererInfo {
  id: string;
  name: string;
  platform: string;
  installed: boolean;
  active: boolean;
  custom: boolean;
  downloadUrl: string;
  description: string;
}

export interface EnvironmentSnapshot {
  platform: string;
  arch: string;
  runtimes: DetectedRuntimeInfo[];
  renderers: DetectedRendererInfo[];
  config: PluginEnvConfig;
}

export interface BackendHookPatch {
  pluginId: string;
  extraJvmArgs?: string[];
  removeJvmArgs?: string[];
  extraEnv?: Record<string, string>;
  urlRewrites?: { from: string; to: string }[];
  sunriseOptions?: Record<string, string>;
  customCrashRules?: {
    id: string;
    title: string;
    pattern: string;
    suggestion: string;
    severity?: string;
  }[];
}

export interface PluginHomeWidget {
  pluginId: string;
  id: string;
  title: string;
  badge?: string;
  html: string;
}

export interface PluginTopbarWidget {
  pluginId: string;
  id: string;
  label: string;
  title?: string;
  onClick: () => void;
}

export interface PluginCustomPage {
  pluginId: string;
  id: string;
  title: string;
  icon?: string;
  mount: (container: HTMLElement) => void | (() => void);
}

export interface LoadedPluginRuntime {
  id: string;
  revision: number;
  loadCount: number;
  lastReloadAt: number;
  status: "active" | "error" | "disabled";
  error: string | null;
  wasm: PluginWasmRuntime | null;
  blobUrl: string | null;
  deactivate: (() => void | Promise<void>) | null;
  disposers: (() => void)[];
}

export interface PluginConsoleEntry {
  id: number;
  ts: number;
  pluginId: string;
  level: "info" | "warn" | "err";
  msg: string;
}

let nextConsoleId = 1;
const MAX_LOGS = 120;

export const pluginState = $state<{
  booted: boolean;
  loading: boolean;
  list: PluginSummary[];
  runtimes: Record<string, LoadedPluginRuntime>;
  homeWidgets: PluginHomeWidget[];
  topbarWidgets: PluginTopbarWidget[];
  pages: PluginCustomPage[];
  activePageId: string | null;
  logs: PluginConsoleEntry[];
}>({
  booted: false,
  loading: false,
  list: [],
  runtimes: {},
  homeWidgets: [],
  topbarWidgets: [],
  pages: [],
  activePageId: null,
  logs: [],
});

export function pushPluginLog(pluginId: string, level: "info" | "warn" | "err", ...args: unknown[]) {
  const msg = args
    .map((a) => (typeof a === "string" ? a : JSON.stringify(a)))
    .join(" ");
  pluginState.logs = [
    { id: nextConsoleId++, ts: Date.now(), pluginId, level, msg },
    ...pluginState.logs.slice(0, MAX_LOGS - 1),
  ];
}

export function clearPluginLogs() {
  pluginState.logs = [];
}

function injectPluginStyle(pluginId: string, css: string | null): () => void {
  if (typeof document === "undefined") return () => {};
  const existing = document.querySelector(`style[data-quartz-plugin="${CSS.escape(pluginId)}"]`);
  existing?.remove();
  if (!css || !css.trim()) return () => {};
  const styleEl = document.createElement("style");
  styleEl.setAttribute("data-quartz-plugin", pluginId);
  styleEl.textContent = css;
  document.head.appendChild(styleEl);
  return () => {
    styleEl.remove();
  };
}

export function openPluginPage(fullPageId: string) {
  pluginState.activePageId = fullPageId;
  showPage("plugin_view" as never);
}

export async function unloadPlugin(pluginId: string) {
  const rt = pluginState.runtimes[pluginId];
  if (rt) {
    try {
      await rt.deactivate?.();
    } catch (e) {
      pushPluginLog(pluginId, "warn", "deactivate 异常:", String(e));
    }
    for (const d of rt.disposers) {
      try {
        d();
      } catch {
        /* ignore disposer error */
      }
    }
    if (rt.blobUrl) {
      URL.revokeObjectURL(rt.blobUrl);
    }
  }
  unregisterPluginHooks(pluginId);
  pluginState.homeWidgets = pluginState.homeWidgets.filter((w) => w.pluginId !== pluginId);
  pluginState.topbarWidgets = pluginState.topbarWidgets.filter((w) => w.pluginId !== pluginId);
  pluginState.pages = pluginState.pages.filter((p) => p.pluginId !== pluginId);
  if (typeof document !== "undefined") {
    document.querySelector(`style[data-quartz-plugin="${CSS.escape(pluginId)}"]`)?.remove();
  }
  try {
    await invoke("plugin_clear_backend_hooks", { pluginId });
  } catch {
    /* demo/browser mode */
  }
}

export async function loadOrHotReloadPlugin(pluginId: string, silent = false): Promise<LoadedPluginRuntime | null> {
  const prevCount = pluginState.runtimes[pluginId]?.loadCount ?? 0;
  await unloadPlugin(pluginId);

  let bundle: PluginBundle;
  try {
    bundle = await invoke<PluginBundle>("plugin_load_bundle", { id: pluginId });
  } catch (e) {
    pushPluginLog(pluginId, "err", "加载插件包失败:", String(e));
    return null;
  }

  if (!bundle.enabled) {
    const disabledRt: LoadedPluginRuntime = {
      id: pluginId,
      revision: bundle.revision,
      loadCount: prevCount,
      lastReloadAt: Date.now(),
      status: "disabled",
      error: null,
      wasm: null,
      blobUrl: null,
      deactivate: null,
      disposers: [],
    };
    pluginState.runtimes = { ...pluginState.runtimes, [pluginId]: disabledRt };
    return disabledRt;
  }

  const disposers: (() => void)[] = [];
  let wasmRuntime: PluginWasmRuntime | null = null;
  let blobUrl: string | null = null;
  let deactivateFn: (() => void | Promise<void>) | null = null;

  try {
    // 1. 热重载注入 CSS
    disposers.push(injectPluginStyle(pluginId, bundle.cssCode));

    // 2. 实例化 WebAssembly 模块（零 JIT）
    if (bundle.wasmBase64) {
      wasmRuntime = await instantiatePluginWasm(pluginId, bundle.wasmBase64, {
        onLog: (m) => pushPluginLog(pluginId, "info", `[wasm] ${m}`),
        onToast: (m, kind) => toast(m, kind ?? "info"),
        onEmitHook: (name, json) => {
          let parsed: unknown = json;
          try {
            parsed = JSON.parse(json);
          } catch {
            /* raw string */
          }
          void emitHookEvent(name, parsed, `wasm:${pluginId} -> ${name}`);
        },
      });
      pushPluginLog(
        pluginId,
        "info",
        `WASM 模块已加载 (${wasmRuntime.byteLength}B, exports: ${wasmRuntime.exportNames.join(", ")})`,
      );
    }

    // 3. 构造全权限 PluginContext
    const ctx = {
      id: pluginId,
      manifest: bundle.manifest,
      wasm: wasmRuntime,
      log: (...args: unknown[]) => pushPluginLog(pluginId, "info", ...args),
      warn: (...args: unknown[]) => pushPluginLog(pluginId, "warn", ...args),
      error: (...args: unknown[]) => pushPluginLog(pluginId, "err", ...args),
      toast: (msg: string, kind: "ok" | "err" | "info" = "info") => toast(msg, kind),
      navigate: (page: string) => showPage(page as never),
      onCleanup: (fn: () => void) => {
        disposers.push(fn);
      },
      hooks: {
        register<T = any>(hookName: string, handler: HookHandler<T>, opts?: { priority?: number }) {
          const dispose = registerHook(hookName, handler, {
            pluginId,
            priority: opts?.priority ?? 0,
          });
          disposers.push(dispose);
          return dispose;
        },
        runFilter: runHookFilter,
        emit: emitHookEvent,
      },
      ipc: {
        invoke: <T = any>(cmd: string, args?: Record<string, unknown>) => invoke<T>(cmd, args),
      },
      backend: {
        setHooks: async (patch: Omit<BackendHookPatch, "pluginId">) =>
          invoke("plugin_sync_backend_hooks", {
            patch: { ...patch, pluginId },
          }),
        clearHooks: async () => invoke("plugin_clear_backend_hooks", { pluginId }),
      },
      env: {
        detect: async () => invoke<EnvironmentSnapshot>("plugin_detect_environments"),
        getConfig: async () => invoke<PluginEnvConfig>("plugin_get_env_config"),
        saveConfig: async (config: PluginEnvConfig) =>
          invoke<PluginEnvConfig>("plugin_save_env_config", { config }),
        registerRenderer: async (renderer: CustomPluginRenderer) =>
          invoke<PluginEnvConfig>("plugin_register_custom_renderer", { renderer }),
        removeRenderer: async (id: string) =>
          invoke<PluginEnvConfig>("plugin_remove_custom_renderer", { id }),
        downloadRuntime: async (kind: string, url: string) =>
          invoke<DetectedRuntimeInfo>("plugin_download_runtime", { kind, url }),
        switchRenderer: async (id: string, isCustom = false) => {
          if (!isCustom) {
            await invoke("set_active_renderer", { id });
          }
          const cfg = await invoke<PluginEnvConfig>("plugin_get_env_config");
          cfg.activeRenderer = id;
          await invoke("plugin_save_env_config", { config: cfg });
        },
      },
      storage: {
        get: async () => invoke<Record<string, unknown>>("plugin_get_storage", { id: pluginId }),
        set: async (data: Record<string, unknown>) =>
          invoke("plugin_set_storage", { id: pluginId, data }),
      },
      css: {
        setVar(name: string, value: string) {
          const prev = document.documentElement.style.getPropertyValue(name);
          document.documentElement.style.setProperty(name, value);
          disposers.push(() => {
            if (prev) document.documentElement.style.setProperty(name, prev);
            else document.documentElement.style.removeProperty(name);
          });
        },
        inject(cssText: string) {
          const el = document.createElement("style");
          el.setAttribute("data-quartz-plugin-extra", pluginId);
          el.textContent = cssText;
          document.head.appendChild(el);
          disposers.push(() => el.remove());
        },
      },
      i18n: {
        t,
        get lang() {
          return i18nState.lang;
        },
        setLang,
        refreshDom: applyDomTranslations,
      },
      ui: {
        addHomeWidget(widget: Omit<PluginHomeWidget, "pluginId">) {
          const full: PluginHomeWidget = { ...widget, pluginId };
          pluginState.homeWidgets = [
            ...pluginState.homeWidgets.filter((w) => !(w.pluginId === pluginId && w.id === widget.id)),
            full,
          ];
          disposers.push(() => {
            pluginState.homeWidgets = pluginState.homeWidgets.filter(
              (w) => !(w.pluginId === pluginId && w.id === widget.id),
            );
          });
        },
        addTopbarWidget(widget: Omit<PluginTopbarWidget, "pluginId">) {
          const full: PluginTopbarWidget = { ...widget, pluginId };
          pluginState.topbarWidgets = [
            ...pluginState.topbarWidgets.filter((w) => !(w.pluginId === pluginId && w.id === widget.id)),
            full,
          ];
          disposers.push(() => {
            pluginState.topbarWidgets = pluginState.topbarWidgets.filter(
              (w) => !(w.pluginId === pluginId && w.id === widget.id),
            );
          });
        },
        registerPage(page: Omit<PluginCustomPage, "pluginId">) {
          const fullId = `${pluginId}:${page.id}`;
          const full: PluginCustomPage = { ...page, id: fullId, pluginId };
          pluginState.pages = [...pluginState.pages.filter((p) => p.id !== fullId), full];
          disposers.push(() => {
            pluginState.pages = pluginState.pages.filter((p) => p.id !== fullId);
            if (pluginState.activePageId === fullId) {
              pluginState.activePageId = null;
            }
          });
        },
        addPage(page: Omit<PluginCustomPage, "pluginId">) {
          this.registerPage(page);
        },
      },
    };

    // 4. 通过 Blob ES Module 动态加载 JS（彻底绕过模块缓存实现毫秒级热重载）
    if (bundle.jsCode && bundle.jsCode.trim()) {
      const taggedCode = `${bundle.jsCode}\n//# sourceURL=quartz-plugin://${pluginId}/index.js?rev=${Date.now()}`;
      const blob = new Blob([taggedCode], { type: "text/javascript" });
      blobUrl = URL.createObjectURL(blob);
      const mod = await import(/* @vite-ignore */ blobUrl);
      if (typeof mod.deactivate === "function") {
        deactivateFn = mod.deactivate;
      }
      if (typeof mod.activate === "function") {
        await mod.activate(ctx);
      } else if (typeof mod.default === "function") {
        await mod.default(ctx);
      }
    }

    const rt: LoadedPluginRuntime = {
      id: pluginId,
      revision: bundle.revision,
      loadCount: prevCount + 1,
      lastReloadAt: Date.now(),
      status: "active",
      error: null,
      wasm: wasmRuntime,
      blobUrl,
      deactivate: deactivateFn,
      disposers,
    };
    pluginState.runtimes = { ...pluginState.runtimes, [pluginId]: rt };
    if (!silent) {
      toast(`插件「${bundle.manifest.name}」已热重载 (#${rt.loadCount})`, "ok");
    }
    return rt;
  } catch (err) {
    for (const d of disposers) {
      try {
        d();
      } catch {}
    }
    if (blobUrl) URL.revokeObjectURL(blobUrl);
    const errMsg = String(err);
    pushPluginLog(pluginId, "err", "激活失败:", errMsg);
    const errRt: LoadedPluginRuntime = {
      id: pluginId,
      revision: bundle.revision,
      loadCount: prevCount,
      lastReloadAt: Date.now(),
      status: "error",
      error: errMsg,
      wasm: wasmRuntime,
      blobUrl: null,
      deactivate: null,
      disposers: [],
    };
    pluginState.runtimes = { ...pluginState.runtimes, [pluginId]: errRt };
    if (!silent) {
      toast(`插件 ${pluginId} 加载失败：${errMsg}`, "err");
    }
    return errRt;
  }
}

export async function refreshPluginList(): Promise<PluginSummary[]> {
  try {
    const list = await invoke<PluginSummary[]>("plugin_list");
    pluginState.list = list;
    return list;
  } catch {
    return pluginState.list;
  }
}

export async function bootPlugins() {
  installGlobalIpcHook();
  // 暴露全局 window.Quartz SDK 供高级插件与调试使用
  if (typeof window !== "undefined") {
    (window as unknown as { Quartz?: unknown }).Quartz = {
      version: "1.0.0",
      hooks: {
        register: registerHook,
        runFilter: runHookFilter,
        emit: emitHookEvent,
        state: hookState,
      },
      plugins: {
        state: pluginState,
        reload: loadOrHotReloadPlugin,
        refresh: refreshPluginList,
        openPage: openPluginPage,
      },
      i18n: { t, setLang, state: i18nState },
      navigate: (page: string) => showPage(page as never),
      toast,
    };
  }
  if (pluginState.booted) return;
  pluginState.booted = true;
  pluginState.loading = true;
  try {
    const list = await refreshPluginList();
    for (const p of list) {
      if (p.enabled) {
        await loadOrHotReloadPlugin(p.id, true);
      }
    }
  } finally {
    pluginState.loading = false;
  }
}

export async function togglePlugin(id: string, enabled: boolean) {
  await invoke("plugin_set_enabled", { id, enabled });
  await refreshPluginList();
  if (enabled) {
    await loadOrHotReloadPlugin(id, false);
  } else {
    await unloadPlugin(id);
    const prev = pluginState.runtimes[id];
    pluginState.runtimes = {
      ...pluginState.runtimes,
      [id]: {
        id,
        revision: prev?.revision ?? 0,
        loadCount: prev?.loadCount ?? 0,
        lastReloadAt: Date.now(),
        status: "disabled",
        error: null,
        wasm: null,
        blobUrl: null,
        deactivate: null,
        disposers: [],
      },
    };
    toast(`已禁用插件 ${id}`, "info");
  }
}

export async function removePlugin(id: string) {
  await unloadPlugin(id);
  await invoke("plugin_delete", { id });
  const next = { ...pluginState.runtimes };
  delete next[id];
  pluginState.runtimes = next;
  await refreshPluginList();
  toast(`已卸载插件 ${id}`, "ok");
}

export async function listPluginRepo(): Promise<BuiltinPluginCatalogItem[]> {
  try {
    return await invoke<BuiltinPluginCatalogItem[]>("plugin_list_repo");
  } catch {
    return [];
  }
}

export async function installRepoPlugin(id: string, downloadUrl?: string | null) {
  const bundle = await invoke<PluginBundle>("plugin_install_repo", { id, downloadUrl: downloadUrl ?? null });
  await refreshPluginList();
  await loadOrHotReloadPlugin(bundle.manifest.id, false);
  return bundle;
}

export async function installSamplePlugin() {
  const bundle = await invoke<PluginBundle>("plugin_create_sample");
  await refreshPluginList();
  await loadOrHotReloadPlugin(bundle.manifest.id, false);
  return bundle;
}

export async function createBlankPlugin(id: string, name: string) {
  const bundle = await invoke<PluginBundle>("plugin_create_blank", { id, name });
  await refreshPluginList();
  await loadOrHotReloadPlugin(bundle.manifest.id, false);
  return bundle;
}
