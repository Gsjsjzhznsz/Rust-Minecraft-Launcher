/* Quartz 全局状态与动作 —— Svelte 5 runes 版（自旧 main.ts 1:1 移植全部逻辑） */
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  FLOW_STEP_LABELS,
  KIND_ORDER,
  PAGE_SIZE,
  STAGE_LABELS,
  type Account,
  type AccountEntry,
  type UpscaleConfig,
  type AddonInstallPlan,
  type AddonPlatform,
  type AppMeta,
  type AssetsStatus,
  type CfFile,
  type CfProject,
  type CfSearchResp,
  type ContentEntry,
  type MirrorSources,
  type DownloadProgress,
  type EnvInfo,
  type InstanceEntry,
  type LaunchExit,
  type LaunchFlowReport,
  type LaunchLog,
  type LaunchPhaseMsg,
  type LoaderEntry,
  type LogEntry,
  type MigrateMsg,
  type CrashAnalysis,
  type CrashSummary,
  type Diagnostics,
  type ControlLayout,
  type ControlImportReport,
  type RemoteControlItem,
  type RemoteControlDownloadResult,
  type MsPrompt,
  type MsResult,
  type Page,
  type Preflight,
  type ProjectDetail,
  type ProjectVersion,
  type RendererInfo,
  type SearchHit,
  type SearchResp,
  type JvmTunePreview,
  type JvmTuneProfile,
  type SettingsInfo,
  type TaskFlow,
  type VersionInfo,
} from "./types";
import { IS_DEMO } from "./demo";
import { bytes, fmtBytes } from "./format";

/* ============ Toast ============ */
export type Toast = { id: number; msg: string; kind: "ok" | "err" | "info" | "" };
export const toasts = $state<{ list: Toast[] }>({ list: [] });
let toastSeq = 0;
export function dismissToast(id: number) {
  const i = toasts.list.findIndex((t) => t.id === id);
  if (i >= 0) toasts.list.splice(i, 1);
}

export function toast(msg: string, kind: "ok" | "err" | "info" | "" = "") {
  const id = ++toastSeq;
  if (toasts.list.length >= 4) {
    toasts.list.shift();
  }
  toasts.list.push({ id, msg, kind });
  window.setTimeout(() => {
    dismissToast(id);
  }, kind === "err" ? 4200 : 3200);
}

/* ============ 会话 / 导航 ============ */
export const session = $state({
  account: null as Account | null,
  entered: false,
  page: "home" as Page,
  /* 参照实现 顶栏标题「父 - 子」格式的子段（各页上报当前分区/子屏名，
     如「管理版本 - 版本概览」「下载 - 模组」「设置 - 渲染设置」） */
  subTitle: "" as string,
});

/** 各页上报子标题（参照实现 TitledNavKey parent-child 同款语义） */
export function setSubTitle(sub: string) {
  session.subTitle = sub;
}

/* ============ 诊断横幅 ============ */
export const diag = $state({ visible: false, text: "" });

/* ============ 版本 ============ */
export const versionsState = $state({
  list: null as VersionInfo[] | null,
  note: "版本清单加载中…",
  installed: [] as string[],
  kindFilter: "release",
  search: "",
  shown: PAGE_SIZE,
  selected: window.localStorage.getItem("quartz.selectedVersion") ?? "",
  busy: false,
});

export function isSelectedInstalled(): boolean {
  return versionsState.installed.includes(versionsState.selected);
}

async function loadVersions(showLoading = true) {
  if (showLoading) versionsState.note = "版本清单加载中…";
  try {
    const list = await invoke<VersionInfo[]>("list_versions");
    if (list.length === 0) throw new Error("版本清单为空");
    versionsState.list = list;
    // 恢复上次选择；无法恢复时取第一个版本（对齐旧版 restoreSelected 语义）
    const prev = versionsState.selected;
    if (!prev || !(list.some((v) => v.id === prev) || versionsState.installed.includes(prev))) {
      versionsState.selected = list[0]?.id ?? "";
    }
    // 参照实现/FCL 语义：主页「当前版本」应是已安装实例 —— 默认选中优先落到已安装版本
    if (
      versionsState.installed.length > 0 &&
      !versionsState.installed.includes(versionsState.selected)
    ) {
      versionsState.selected = versionsState.installed[0];
    }
    window.localStorage.setItem("quartz.selectedVersion", versionsState.selected);
  } catch (e) {
    versionsState.list = null;
    versionsState.note = `版本清单拉取失败：${String(e)}（点击下方按钮重试）`;
  }
}

async function refreshInstalled() {
  try {
    versionsState.installed = await invoke<string[]>("list_installed_versions");
  } catch {
    versionsState.installed = [];
  }
}

export function retryLoadVersions() {
  void loadVersions(false);
}

/* ============ 下载进度（home 与 download 页共享同一份状态） ============ */
export type ProgressStatus = { kind: "ok" | "err"; text: string } | null;
export const downloadState = $state({
  visible: false,
  percent: 0,
  current: 0,
  total: 0,
  stage: "",
  file: "",
  status: null as ProgressStatus,
});

/* ============ Java 运行时 ============ */
export const rtState = $state({
  visible: false,
  percent: 0,
  current: 0,
  total: 0,
  stage: "",
  file: "",
});
let runtimeDownloading = false;
let pendingLaunchVersion: string | null = null;
/* v0.2.38：运行时自动下载完成后续启时要透传的快速启动地址（服务器卡）。 */
let pendingQuickPlayServer: string | undefined = undefined;

/* ============ 渲染层 / LWJGL（共用进度卡） ============ */
export const rendererState = $state({
  visible: false,
  percent: 0,
  current: 0,
  total: 0,
  stage: "",
  file: "",
  kind: "renderer" as "renderer" | "lwjgl",
});
let rendererDownloading = false;
let lwjglDownloading = false;

/* ============ Modloader ============ */
export const loaderState = $state({
  kind: "fabric",
  mcInput: "",
  versions: [] as LoaderEntry[],
  visible: false,
  percent: 0,
  file: "",
  stage: "",
  status: null as ProgressStatus,
  error: "",
});

/* ============ 启动控制台 ============ */
const CONSOLE_MAX_LINES = 400;
export const launchState = $state({
  lines: [{ source: "dim", line: "[quartz] 启动日志将显示在这里" }] as { source: string; line: string }[],
  badgeText: "空闲",
  badgeCls: "dim" as "dim" | "ok" | "warn" | "err",
  stopVisible: false,
  exitText: null as string | null,
});
export function appendLog(source: string, line: string) {
  const box = launchState.lines;
  if (box.length === 1 && box[0].source === "dim") box.length = 0;
  // v0.2.44：前端兜底截断（Rust qlog_emit 已截 2000，这里防其他来源的超长行
  // 冻结 WebView —— 巨型单行 = 「日志页面打不开」实锤根因之一）。
  const safe = line.length > 2000 ? `${line.slice(0, 2000)}…〔超长行已截断〕` : line;
  box.push({ source, line: safe });
  while (box.length > CONSOLE_MAX_LINES) box.shift();
}

/* v0.2.43：启动阶段进度（launch://progress 事件）—— 此前启动期下载进度
   全部降级为日志文本，主页无任何可见进度（用户实测「调资源的过程中完全
   不知道在什么地方」）。LaunchOverlay.svelte 消费本状态画阶段条。 */
export const launchPhase = $state({
  active: false,
  stage: "",
  label: "",
  percent: 0,
  detail: "",
  failed: false,
});
export function resetLaunchPhase() {
  launchPhase.active = false;
  launchPhase.stage = "";
  launchPhase.label = "";
  launchPhase.percent = 0;
  launchPhase.detail = "";
  launchPhase.failed = false;
}
/* 阶段→总体进度换算（阶段顺序：plan → assets/lwjgl/renderer → launch） */
export function launchOverallPercent(): number {
  const p = launchPhase.percent;
  switch (launchPhase.stage) {
    case "plan":
      return Math.min(15, p * 0.15);
    case "assets":
    case "runtime":
    case "lwjgl":
    case "renderer":
      return 15 + Math.min(60, p * 0.6);
    case "launch":
      return 75 + Math.min(20, p * 0.2);
    case "error":
      return 100;
    default:
      return 0;
  }
}
export function clearConsole() {
  launchState.lines = [{ source: "dim", line: "[quartz] 启动日志将显示在这里" }];
}
function setLaunchBadge(text: string, cls: "dim" | "ok" | "warn" | "err") {
  launchState.badgeText = text;
  launchState.badgeCls = cls;
}

/* ============ 环境 / 权限 / 徽标 ============ */
export const envState = $state({
  gameDir: "读取中…",
  storageMode: "-",
  storageFree: "-",
  layoutOk: true,
  layoutStatus: "-",
  storageBadge: { text: "检测中…", cls: "dim" as string },
  fullAccess: true,
  permState: "-",
  meta: null as AppMeta | null,
  runtimeBadge: { text: "运行时检测中…", cls: "dim" as string },
  runtimeText: "-",
  lwjglState: "-",
  lwjglOk: false,
  lwjglName: "游戏核心运行库",
  lwjglNote: "含 LWJGL3 / SDL3 / OpenAL / FreeType 等核心依赖库",
  lwjglSizeHint: "~19 MB",
  lwjglPath: "",
  renderers: [] as RendererInfo[],
  rendererBadge: { text: "-", cls: "dim" as string },
});

export const permBanners = $state({
  login: false,
  main: false,
  settings: false,
});

function togglePermUI(granted: boolean) {
  permBanners.login = !granted;
  permBanners.main = !granted;
  permBanners.settings = !granted;
  envState.permState = granted ? "已授权（完整文件访问）" : "未授权";
}

export async function requestPermission() {
  try {
    await invoke("request_storage_permission");
    toast("Android 11+ 已打开「所有文件访问」设置页，请开启后返回应用；低版本请在弹窗中允许", "");
  } catch (e) {
    toast(`权限请求失败：${String(e)}`, "err");
  }
  window.setTimeout(refreshPermission, 1200);
  window.setTimeout(refreshPermission, 3000);
}

export async function refreshPermission() {
  let granted = true;
  try {
    granted = (await invoke<EnvInfo>("get_env_info")).fullAccess;
  } catch {
    return; // 桥接不可用时静默
  }
  const changed = granted !== envState.fullAccess;
  envState.fullAccess = granted;
  togglePermUI(granted);
  if (changed && granted) {
    toast("已获得完整文件权限，正在切换标准目录…", "ok");
    try {
      const diag = await invoke<EnvInfo>("reinit_storage");
      envState.gameDir = diag.gameDir;
      appendLog("quartz", `[quartz] 存储已切换到：${diag.gameDir}`);
      await refreshInstalled();
    } catch (e) {
      toast(`存储切换失败：${String(e)}`, "err");
    }
  }
}

/* ============ 环境与元信息 ============ */
export const storageWarn = $state({ visible: false, text: "" });

async function loadEnvAndMeta() {
  try {
    const env = await invoke<EnvInfo>("get_env_info");
    envState.gameDir = env.gameDir;
    const modeText =
      env.storageMode === "public"
        ? "公共标准目录（文件管理器可见，卸载不丢）"
        : env.storageMode === "external"
          ? "外部私有目录（可在文件管理器查看）"
          : env.storageMode === "internal"
            ? "内部私有目录（应用专属）"
            : "桌面环境";
    envState.storageMode = modeText;
    if (typeof env.freeBytes === "number") {
      envState.storageFree = fmtBytes(env.freeBytes) + " 可用";
    }
    envState.fullAccess = env.fullAccess;
    togglePermUI(env.fullAccess);
    envState.storageBadge = env.layoutOk
      ? { text: "可写", cls: "ok" }
      : { text: "不可写", cls: "err" };
    envState.layoutOk = env.layoutOk;
    envState.layoutStatus = env.layoutOk ? "标准 .minecraft 目录已就绪" : `初始化失败：${env.layoutError ?? "未知"}`;
    if (!env.layoutOk) {
      storageWarn.visible = true;
      storageWarn.text = `存储初始化失败：${env.layoutError ?? "未知错误"}。登录与下载功能可能不可用，请反馈完整报错。`;
    } else {
      storageWarn.visible = false;
    }
  } catch (e) {
    envState.gameDir = `获取失败：${String(e)}`;
  }
  try {
    envState.meta = await invoke<AppMeta>("app_meta");
  } catch {
    /* 关于信息获取失败不影响使用 */
  }
}

/* ============ 诊断 ============ */
async function showDiagnostics() {
  try {
    const d = await invoke<{ lastCrash: string | null; lastLaunchTail: string | null; freeBytes: number | null }>(
      "get_diagnostics",
    );
    const parts: string[] = [];
    if (d.lastCrash) parts.push("检测到上次异常退出（闪退证据已落盘）：\n" + d.lastCrash);
    if (typeof d.freeBytes === "number" && d.freeBytes < 500 * 1024 * 1024) {
      parts.push(
        "⚠ 设备存储空间不足（剩余 " +
          fmtBytes(d.freeBytes) +
          "）：下载会失败，应用也可能闪退，建议清理空间后重试",
      );
    }
    if (d.lastLaunchTail) parts.push("最近一次游戏启动日志尾部：\n" + d.lastLaunchTail);
    if (parts.length) {
      diag.text = parts.join("\n\n————\n\n");
      diag.visible = true;
    }
    if (typeof d.freeBytes === "number") {
      envState.storageFree = fmtBytes(d.freeBytes) + " 可用";
    }
  } catch {
    /* 诊断失败不影响启动 */
  }
}

/* v0.2.42：静默版诊断 —— 只刷可用空间徽标，不弹横幅（用户裁定
   「一打开 APP 上面的异常 log 关闭掉」：上次崩溃/日志尾部不再自动弹屏，
   改为日志页「启动诊断」按钮手动查看）。 */
async function refreshStorageOnly() {
  try {
    const d = await invoke<Diagnostics>("get_diagnostics");
    if (typeof d.freeBytes === "number") {
      envState.storageFree = fmtBytes(d.freeBytes) + " 可用";
    }
  } catch {
    /* 静默 */
  }
}

export function openDiagnostics() {
  void showDiagnostics();
}

/* ============ Java 运行时状态 ============ */
async function refreshRuntimeBadge() {
  try {
    const st = await invoke<{ installed: boolean; version: string | null; path: string; specAvailable: boolean }>(
      "get_runtime_status",
      { javaMajor: 17 },
    );
    if (st.installed) {
      envState.runtimeBadge = { text: `Java 运行时就绪（${st.version ?? "17"}）`, cls: "ok" };
      envState.runtimeText = `就绪（${st.version ?? "17"}）`;
    } else if (st.specAvailable) {
      envState.runtimeBadge = { text: "运行时未下载（启动时自动获取）", cls: "warn" };
      envState.runtimeText = "未下载（启动时自动获取）";
    } else {
      envState.runtimeBadge = { text: "暂无下载源", cls: "dim" };
      envState.runtimeText = "暂无下载源";
    }
  } catch {
    envState.runtimeBadge = { text: "运行时检测失败", cls: "dim" };
    envState.runtimeText = "检测失败";
  }
}

function showRtProgress() {
  runtimeDownloading = true;
  rtState.visible = true;
  rtState.percent = 0;
  rtState.stage = "准备中";
  rtState.file = "";
  beginRichTask("runtime-download", "runtime", "Java 运行时下载", "准备中");
}

function onRuntimeProgress(p: DownloadProgress) {
  if (!runtimeDownloading) return;
  updateRichTaskFromProgress("runtime-download", p, {
    kind: "runtime",
    fallbackLabel: "Java 运行时下载",
    forceUnit: p.stage === "runtime-download" ? "bytes" : undefined,
    doneText: "已就绪",
  });
  if (p.stage === "error") {
    runtimeDownloading = false;
    rtState.visible = false;
    appendLog("quartz", `[quartz] 运行时下载失败：${p.error ?? "未知错误"}`);
    toast("运行时下载失败，可重试", "err");
    pendingLaunchVersion = null;
    pendingQuickPlayServer = undefined;
    return;
  }
  if (p.stage === "done") {
    runtimeDownloading = false;
    rtState.visible = false;
    appendLog("quartz", `[quartz] Java 运行时就绪：${p.file}`);
    toast("Java 运行时就绪", "ok");
    refreshRuntimeBadge();
    const v = pendingLaunchVersion;
    pendingLaunchVersion = null;
    const qs = pendingQuickPlayServer;
    pendingQuickPlayServer = undefined;
    if (v) void doLaunch(v, qs);
    return;
  }
  rtState.stage = p.stage === "runtime-download" ? "下载" : "解包";
  rtState.file = p.file ?? "";
  if (p.total > 0) {
    rtState.percent = Math.min(100, p.percent);
    rtState.current = p.current;
    rtState.total = p.total;
  } else {
    rtState.percent = 100;
    rtState.current = p.current;
    rtState.total = 0;
  }
}

/* ============ 渲染层 ============ */
async function refreshRenderers() {
  let infos: RendererInfo[] = [];
  try {
    infos = await invoke<RendererInfo[]>("list_renderers");
  } catch {
    return;
  }
  envState.renderers = infos;
  const active = infos.find((r) => r.active && r.installed);
  const installedCount = infos.filter((r) => r.installed).length;
  envState.rendererBadge = active
    ? { text: active.name, cls: "ok" }
    : installedCount > 0
      ? { text: "未选择", cls: "warn" }
      : { text: "未下载（请前往资源页）", cls: "warn" };
}

export async function downloadRenderer(id: string) {
  if (rendererDownloading) {
    toast("已有渲染层下载任务", "");
    return;
  }
  rendererDownloading = true;
  rendererState.kind = "renderer";
  rendererState.visible = true;
  rendererState.percent = 0;
  rendererState.stage = "下载";
  beginRichTask(`renderer-${id}`, "renderer", `下载渲染层 ${id}`, "下载");
  try {
    await invoke("download_renderer", { id });
  } catch (e) {
    rendererDownloading = false;
    rendererState.visible = false;
    toast(String(e), "err");
  }
}

export async function switchRenderer(id: string, name: string) {
  try {
    await invoke("set_active_renderer", { id });
    toast(`渲染层已切换为 ${name}`, "ok");
    await refreshRenderers();
  } catch (e) {
    toast(String(e), "err");
  }
}

export async function deleteRenderer(id: string, name: string) {
  try {
    await invoke("delete_renderer", { id });
    toast(`已删除渲染器 ${name}`, "ok");
    await refreshRenderers();
  } catch (e) {
    toast(`删除失败：${String(e)}`, "err");
  }
}

function onRendererProgress(p: DownloadProgress) {
  if (!rendererDownloading) return;
  const rendTask = taskState.list.find((f) => f.kind === "renderer" && !f.done && !f.error);
  updateRichTaskFromProgress(rendTask?.id ?? "renderer-download", p, {
    kind: "renderer",
    fallbackLabel: "下载渲染层",
    forceUnit: "bytes",
    doneText: "已就绪",
  });
  if (p.stage === "error") {
    rendererDownloading = false;
    rendererState.visible = false;
    appendLog("quartz", `[quartz] 渲染层下载失败：${p.error ?? "未知错误"}`);
    toast("渲染层下载失败，可重试", "err");
    return;
  }
  if (p.stage === "done") {
    rendererDownloading = false;
    rendererState.visible = false;
    appendLog("quartz", `[quartz] 渲染层就绪：${p.file}`);
    toast("渲染层就绪", "ok");
    refreshRenderers();
    return;
  }
  rendererState.file = p.file ?? "";
  if (p.total > 0) {
    rendererState.percent = Math.min(100, p.percent);
    rendererState.current = p.current;
    rendererState.total = p.total;
  } else {
    rendererState.percent = 100;
    rendererState.current = p.current;
    rendererState.total = 0;
  }
}

/* ============ 游戏核心运行库（LWJGL / SDL3 / OpenAL） ============ */
async function refreshLwjglState() {
  try {
    const st = await invoke<{
      installed: boolean;
      path: string;
      name?: string;
      note?: string;
      sizeHint?: string;
    }>("get_lwjgl_status");
    envState.lwjglOk = st.installed;
    envState.lwjglPath = st.path ?? "";
    if (st.name) envState.lwjglName = st.name;
    if (st.note) envState.lwjglNote = st.note;
    if (st.sizeHint) envState.lwjglSizeHint = st.sizeHint;
    envState.lwjglState = st.installed ? "已就绪" : "未下载（可在资源页手动下载，启动时也会按需获取）";
  } catch {
    envState.lwjglState = "检测失败";
    envState.lwjglOk = false;
  }
}

export async function downloadLwjgl() {
  if (lwjglDownloading) {
    toast("已有核心运行库下载任务", "");
    return;
  }
  lwjglDownloading = true;
  rendererState.kind = "lwjgl";
  rendererState.visible = true;
  rendererState.percent = 0;
  rendererState.stage = "核心运行库";
  beginRichTask("lwjgl-download", "runtime", `下载 ${envState.lwjglName}`, "准备中");
  try {
    await invoke("download_lwjgl");
  } catch (e) {
    lwjglDownloading = false;
    rendererState.visible = false;
    toast(String(e), "err");
  }
}

export async function deleteLwjgl() {
  try {
    await invoke("delete_lwjgl");
    toast(`已清理 ${envState.lwjglName}`, "ok");
    await refreshLwjglState();
  } catch (e) {
    toast(`清理失败：${String(e)}`, "err");
  }
}

function onLwjglProgress(p: DownloadProgress) {
  updateRichTaskFromProgress("lwjgl-download", p, {
    kind: "runtime",
    fallbackLabel: `下载 ${envState.lwjglName}`,
    forceUnit: "bytes",
    doneText: "已就绪",
  });
  if (p.stage === "error") {
    lwjglDownloading = false;
    rendererState.visible = false;
    toast(`核心运行库下载失败：${p.error ?? ""}`, "err");
    return;
  }
  if (p.stage === "done") {
    lwjglDownloading = false;
    rendererState.visible = false;
    appendLog("quartz", `[quartz] 核心运行库已就绪：${p.file}`);
    toast("核心运行库已就绪", "ok");
    refreshLwjglState();
    return;
  }
  if (!lwjglDownloading) return;
  rendererState.kind = "lwjgl";
  rendererState.visible = true;
  rendererState.stage = "LWJGL";
  rendererState.file = p.file ?? "";
  if (p.total > 0) {
    rendererState.percent = Math.min(100, p.percent);
    rendererState.current = p.current;
    rendererState.total = p.total;
  }
}

/* ============ 游戏下载 ============ */
function onProgress(p: DownloadProgress) {
  updateDownloadTask(p, versionsState.selected);
  if (p.stage === "error") {
    downloadState.status = {
      kind: "err",
      text: `下载失败（可重试，已下载文件会自动跳过）：${p.error ?? "未知错误"}`,
    };
  } else if (p.stage === "done") {
    downloadState.percent = 100;
    downloadState.stage = "完成";
    downloadState.file = "";
    downloadState.status = { kind: "ok", text: "下载完成！游戏文件已写入标准 .minecraft 目录。" };
  } else {
    downloadState.status = null;
    downloadState.percent = Math.max(0, Math.min(100, p.percent || 0));
    downloadState.current = p.current;
    downloadState.total = p.total;
    downloadState.stage = STAGE_LABELS[p.stage] ?? p.stage;
    downloadState.file = p.file ?? "";
  }

  if (p.stage === "done") {
    versionsState.busy = false;
    refreshInstalled();
    toast("下载完成", "ok");
    refreshAssetsStatus();
  } else if (p.stage === "error") {
    versionsState.busy = false;
    toast("下载失败", "err");
  }
}

const BYTE_STAGES = new Set(["modpack-download", "runtime-download", "client"]);
let activeAddonTaskId: string | null = null;
let activeAddonIsModpack = false;
let activeLoaderTaskId: string | null = null;
let activeMrpackTaskId: string | null = null;

function upsertTask(flow: TaskFlow) {
  const i = taskState.list.findIndex((f) => f.id === flow.id);
  if (i >= 0) taskState.list[i] = flow;
  else taskState.list.unshift(flow);
}

function beginRichTask(
  id: string,
  kind: string,
  label: string,
  stage = "准备中",
  detail?: string,
) {
  const now = Date.now();
  upsertTask({
    id,
    kind,
    label,
    stage,
    percent: 0,
    done: false,
    error: null,
    createdMs: now,
    updatedMs: now,
    file: "",
    current: 0,
    total: 0,
    detail,
  });
}

function updateRichTaskFromProgress(
  id: string,
  p: DownloadProgress,
  opts?: {
    kind?: string;
    fallbackLabel?: string;
    forceUnit?: "bytes" | "items";
    doneText?: string;
    keepRunningOnStage?: string;
  },
) {
  const now = Date.now();
  let prev = taskState.list.find((f) => f.id === id);
  if (!prev) {
    if (!opts?.fallbackLabel) return;
    prev = {
      id,
      kind: opts.kind ?? "download",
      label: opts.fallbackLabel,
      stage: "准备中",
      percent: 0,
      done: false,
      error: null,
      createdMs: now,
      updatedMs: now,
    };
  }
  const isErr = p.stage === "error" || !!p.error;
  const isDone = !isErr && (p.stage === "done" || p.done) && p.stage !== opts?.keepRunningOnStage;
  const stageLabel = isErr
    ? "失败"
    : isDone
      ? (opts?.doneText ?? "完成")
      : (STAGE_LABELS[p.stage] ?? p.stage);

  const rawCur = Number(p.current || 0);
  const rawTot = Number(p.total || 0);
  const unit: "bytes" | "items" | undefined =
    opts?.forceUnit ??
    (rawTot >= 16384 || BYTE_STAGES.has(p.stage)
      ? "bytes"
      : rawTot > 0 || rawCur > 0
        ? "items"
        : prev.unit);

  let speedBps = prev.speedBps;
  if (unit === "bytes" && !isDone && !isErr) {
    const dt = (now - prev.updatedMs) / 1000;
    const prevCur = prev.unit === "bytes" ? (prev.current ?? 0) : 0;
    if (dt >= 0.08 && rawCur > prevCur) {
      const inst = (rawCur - prevCur) / dt;
      speedBps = speedBps && speedBps > 0 ? speedBps * 0.65 + inst * 0.35 : inst;
    } else if (rawCur < prevCur) {
      speedBps = undefined;
    }
  } else if (isDone || isErr || unit !== "bytes") {
    speedBps = undefined;
  }

  const pct = isDone
    ? 100
    : isErr
      ? prev.percent
      : rawTot > 0 && p.percent <= 0
        ? Math.min(100, (rawCur / rawTot) * 100)
        : Math.max(0, Math.min(100, p.percent || 0));

  upsertTask({
    ...prev,
    stage: stageLabel,
    percent: pct,
    done: isDone || isErr,
    error: isErr ? (p.error ?? "任务失败") : null,
    updatedMs: now,
    file: p.file ? p.file : isDone ? "" : prev.file,
    current: rawCur > 0 || rawTot > 0 ? rawCur : prev.current,
    total: rawTot > 0 ? rawTot : rawCur > 0 ? 0 : prev.total,
    unit,
    speedBps,
  });
}

function beginDownloadTask(versionId: string) {
  beginRichTask(`download-${versionId}`, "download", `下载 Minecraft ${versionId}`, "准备中");
}

function updateDownloadTask(p: DownloadProgress, versionId: string) {
  updateRichTaskFromProgress(`download-${versionId}`, p, {
    kind: "download",
    fallbackLabel: `下载 Minecraft ${versionId}`,
    doneText: "安装完成",
  });
}

export async function startDownload(versionId: string) {
  if (!versionId) {
    toast("请先选择版本", "err");
    return;
  }
  if (versionsState.busy) {
    toast("已有下载任务进行中", "err");
    return;
  }
  versionsState.busy = true;
  versionsState.selected = versionId;
  beginDownloadTask(versionId);
  window.localStorage.setItem("quartz.selectedVersion", versionId);
  downloadState.status = null;
  downloadState.percent = 0;
  downloadState.stage = "准备中";
  downloadState.file = "";
  downloadState.current = 0;
  downloadState.total = 0;
  downloadState.visible = true;
  try {
    await invoke("download_game", { versionId });
  } catch (e) {
    versionsState.busy = false;
    downloadState.status = { kind: "err", text: `下载启动失败：${String(e)}` };
    toast("下载启动失败", "err");
  }
}

/* ============ 账户 ============ */
export const accountsState = $state({ list: [] as AccountEntry[], error: "" });

export async function loadAccounts() {
  try {
    accountsState.list = await invoke<AccountEntry[]>("list_accounts");
    const selected = accountsState.list.find((a) => a.selected);
    if (selected) session.account = selected;
  } catch (e) {
    toast(`账号列表加载失败：${String(e)}`, "err");
  }
}

export async function switchAccount(uuid: string, username: string) {
  try {
    await invoke("select_account", { uuid });
    toast(`已切换到 ${username}`, "ok");
    await loadAccounts();
  } catch (e) {
    toast(`切换失败：${String(e)}`, "err");
  }
}

export async function removeAccount(uuid: string, username: string) {
  try {
    await invoke("remove_account", { uuid });
    toast(`已删除 ${username}`, "ok");
    await loadAccounts();
  } catch (e) {
    toast(`删除失败：${String(e)}`, "err");
  }
}

export async function addAccount(name: string): Promise<boolean> {
  accountsState.error = "";
  if (!name) {
    accountsState.error = "请输入用户名";
    return false;
  }
  try {
    const acc = await invoke<Account>("offline_login", { name });
    /* v0.2.71：登录事件落盘（launcher-YYYYMMDD.log 可回放账号变化轨迹） */
    void invoke("log_event", { cat: "AUTH", msg: `离线登录成功：${acc.username}` }).catch(() => {});
    toast(`已添加账号 ${acc.username}`, "ok");
    await loadAccounts();
    return true;
  } catch (e) {
    accountsState.error = String(e);
    void invoke("log_event", { cat: "AUTH", msg: `离线登录失败：${String(e)}` }).catch(() => {});
    return false;
  }
}

/* ============ 登录 ============ */
export const loginState = $state({ error: "", pending: false });

export async function doLogin(name: string): Promise<boolean> {
  loginState.error = "";
  if (!name) {
    loginState.error = "请输入用户名";
    return false;
  }
  loginState.pending = true;
  try {
    session.account = await invoke<Account>("offline_login", { name });
    enterApp();
    return true;
  } catch (e) {
    loginState.error = String(e);
    return false;
  } finally {
    loginState.pending = false;
  }
}

/* ============ 设置 / 内存 / 资产 / 日志 ============ */
/* ============ v0.2.41 崩溃分析 ============ */
export const crashState = $state({
  /** 本次会话最近一份分析（crash://report 推送）。 */
  latest: null as CrashAnalysis | null,
  /** 收到过分析报告（控制空态文案）。 */
  seen: false,
  /** 历史（list_crash_reports，倒序）。 */
  history: [] as CrashSummary[],
  /** 展开中的历史报告 id（点列表查看详情）。 */
  openId: null as string | null,
  /** 全局崩溃诊断弹窗状态（上次闪退自动恢复或实时致命崩溃触发）。 */
  modalOpen: false,
  modalReport: null as CrashAnalysis | null,
  analyzing: false,
});

export function openCrashModal(report: CrashAnalysis) {
  crashState.latest = report;
  crashState.seen = true;
  crashState.modalReport = report;
  crashState.modalOpen = true;
}

export function closeCrashModal() {
  crashState.modalOpen = false;
}

let unhandledChecked = false;
export async function checkUnhandledCrash() {
  if (unhandledChecked) return;
  unhandledChecked = true;
  try {
    const a = await invoke<CrashAnalysis | null>("check_unhandled_crash");
    if (a) {
      openCrashModal(a);
      void loadCrashHistory();
    }
  } catch {
    /* 冷启动检测失败不阻塞主界面 */
  }
}

export async function analyzeLatestCrash(engine: "java" | "sunrise" = "java", showModal = true) {
  if (crashState.analyzing) return null;
  crashState.analyzing = true;
  try {
    const a = await invoke<CrashAnalysis>("analyze_latest_crash", { engine });
    crashState.latest = a;
    crashState.seen = true;
    void loadCrashHistory();
    if (showModal) openCrashModal(a);
    return a;
  } catch (e) {
    toast(String(e), "err");
    return null;
  } finally {
    crashState.analyzing = false;
  }
}

export async function loadCrashHistory() {
  try {
    crashState.history = await invoke<CrashSummary[]>("list_crash_reports");
  } catch {
    /* 崩溃历史读取失败不阻塞页面 */
  }
}

export async function openCrashReport(id: string) {
  crashState.openId = id;
  try {
    const a = await invoke<CrashAnalysis | null>("read_crash_report", { id });
    if (a) crashState.latest = a;
  } catch {
    toast("崩溃报告读取失败", "err");
  }
}

export async function deleteCrashReport(id: string) {
  try {
    await invoke("delete_crash_report", { id });
    if (crashState.openId === id) crashState.openId = null;
    await loadCrashHistory();
    toast("已删除报告", "ok");
  } catch (e) {
    toast(String(e), "err");
  }
}

export async function setCrashAnalysisEnabled(enabled: boolean) {
  try {
    await invoke("set_crash_analysis_enabled", { enabled });
    toast(enabled ? "崩溃分析已开启" : "崩溃分析已关闭", "ok");
  } catch (e) {
    toast(String(e), "err");
  }
}

/** 崩溃分析纯文本（复制分享用，与 Rust render_text 同结构）。 */
export function renderCrashText(a: CrashAnalysis): string {
  const sevLabel: Record<string, string> = { fatal: "致命", error: "崩溃", warn: "警告", info: "提示", ok: "正常" };
  const catLabel: Record<string, string> = {
    renderer: "渲染", memory: "内存", java: "Java", mod: "模组",
    network: "网络", storage: "存储", launcher: "启动器", noise: "噪声", unknown: "未知",
  };
  const engLabel = (a.engine ?? "java") === "sunrise" ? "Sunrise" : "Java";
  let s = `Quartz 崩溃分析 [${engLabel}] · ${a.createdAt} · 退出码 ${a.exitCode}（${a.exitKind}）\n结论：[${sevLabel[a.severity] ?? a.severity}] ${a.headline}\n版本：${a.versionId}\n阶段：${a.lastStage}\n`;
  if (a.officialReportFile) s += `官方报告：${a.officialReportFile}\n`;
  if (a.suspectedMods && a.suspectedMods.length) s += `疑似模组/库：${a.suspectedMods.join(", ")}\n`;
  for (const f of a.findings) {
    s += `\n- [${sevLabel[f.severity] ?? f.severity}|${catLabel[f.category] ?? f.category}] ${f.title}（置信 ${f.confidence}）\n  依据：${f.detail}\n  建议：${f.suggestion}`;
  }
  if (a.stack) {
    s += `\n\n主异常：${a.stack.exception}`;
    for (const c of a.stack.causedBy) s += `\nCaused by: ${c}`;
    if (a.stack.frames.length) {
      s += "\n关键帧：";
      for (const f of a.stack.frames) s += `\n  ${f}`;
    }
    if (a.stack.mcCrashReport) s += "\n（检测到 Minecraft 官方崩溃报告段）";
  }
  if (a.timeline.length) {
    s += "\n\n启动时间线：";
    for (const tl of a.timeline) s += `\n  [${tl.stage}] ${tl.line}`;
  }
  return s;
}

/* ============ v0.2.41 控件布局库（quartz_core::controls 命令封装） ============ */
export const controlsState = $state({
  layouts: [] as ControlLayout[],
  activeId: null as string | null,
  /** 编辑器当前布局（null=未进入编辑）。 */
  editing: null as ControlLayout | null,
  /** 编辑器选中按钮下标。 */
  selIdx: -1,
  loading: false,
});

export async function loadControlLayouts() {
  controlsState.loading = true;
  try {
    controlsState.layouts = await invoke<ControlLayout[]>("list_control_layouts");
    controlsState.activeId = await invoke<string | null>("active_control_layout");
  } catch (e) {
    toast(String(e), "err");
  } finally {
    controlsState.loading = false;
  }
}

export function beginEditLayout(l: ControlLayout) {
  controlsState.editing = JSON.parse(JSON.stringify(l)) as ControlLayout;
  controlsState.selIdx = -1;
}

export async function newLayoutFromDefaultAsync() {
  try {
    const def = await invoke<ControlLayout>("default_control_layout");
    def.id = `layout-${Date.now().toString(36)}`;
    def.name = "新建布局";
    controlsState.editing = def;
    controlsState.selIdx = -1;
  } catch (e) {
    toast(String(e), "err");
  }
}

export async function saveControlLayout(l: ControlLayout) {
  try {
    await invoke("write_control_layout", { layout: l });
    toast("布局已保存", "ok");
    await loadControlLayouts();
    if (controlsState.editing && controlsState.editing.id === l.id) {
      controlsState.editing = JSON.parse(JSON.stringify(l)) as ControlLayout;
    }
  } catch (e) {
    toast(String(e), "err");
  }
}

export async function removeControlLayout(id: string) {
  try {
    await invoke("delete_control_layout", { id });
    if (controlsState.editing?.id === id) controlsState.editing = null;
    await loadControlLayouts();
    toast("布局已删除", "ok");
  } catch (e) {
    toast(String(e), "err");
  }
}

export async function importControlLayout(
  payload: string,
  opts?: { id?: string; name?: string; activate?: boolean },
): Promise<ControlImportReport | null> {
  try {
    const rep = await invoke<ControlImportReport>("import_control_layout", {
      payload,
      id: opts?.id ?? null,
      name: opts?.name ?? null,
      activate: opts?.activate ?? false,
    });
    await loadControlLayouts();
    const warnNote = rep.warnings?.length ? `（${rep.warnings.length} 条兼容提示）` : "";
    toast(
      `已导入「${rep.layout.name}」（识别为 ${rep.formatLabel}，${rep.importedButtons} 键 / ${rep.importedLayers} 图层）${warnNote}`,
      "ok",
    );
    return rep;
  } catch (e) {
    toast(`导入控件失败：${e}`, "err");
    return null;
  }
}

export async function listRemoteControlRepos(source?: string): Promise<RemoteControlItem[]> {
  try {
    return await invoke<RemoteControlItem[]>("list_remote_control_repos", {
      source: source && source !== "all" ? source : null,
    });
  } catch (e) {
    toast(`拉取控件仓库失败：${e}`, "err");
    return [];
  }
}

export async function downloadRemoteControl(
  item: RemoteControlItem,
  opts?: { id?: string; name?: string; activate?: boolean },
): Promise<RemoteControlDownloadResult | null> {
  try {
    const res = await invoke<RemoteControlDownloadResult>("download_remote_control", {
      item,
      id: opts?.id ?? null,
      name: opts?.name ?? null,
      activate: opts?.activate ?? false,
    });
    await loadControlLayouts();
    const warnNote = res.report.warnings?.length ? `（${res.report.warnings.length} 条兼容提示）` : "";
    toast(
      `已下载并转换「${res.report.layout.name}」（${res.report.formatLabel} · ${res.report.importedButtons} 键 / ${res.report.importedLayers} 图层）${warnNote}`,
      "ok",
    );
    return res;
  } catch (e) {
    toast(`下载转换控件失败：${e}`, "err");
    return null;
  }
}

export async function activateControlLayout(id: string) {
  try {
    await invoke("set_active_control_layout", { id });
    if (id !== "classic" && typeof window !== "undefined") {
      const dpr = Math.max(1, window.devicePixelRatio || 2);
      const w0 = window.screen?.width || window.innerWidth || 1280;
      const h0 = window.screen?.height || window.innerHeight || 720;
      const sw = Math.max(w0, h0) * dpr;
      const sh = Math.min(w0, h0) * dpr;
      invoke("controls_prepare_active_for_screen", {
        viewport: {
          width: sw,
          height: sh,
          density: dpr,
          safeLeft: 0,
          safeTop: 0,
          safeRight: 0,
          safeBottom: 0,
        },
      }).catch(() => {});
    }
    controlsState.activeId = id === "classic" ? null : id;
    toast(id === "classic" ? "已切回经典布局（下次启动游戏生效）" : `已启用「${id}」（下次启动游戏生效）`, "ok");
    await loadControlLayouts();
  } catch (e) {
    toast(String(e), "err");
  }
}

export const settingsState = $state({
  jvmArgs: "",
  azureId: "",
  azureState: "-",
  autoMemory: true,
  memory: 1024,
  memoryLabel: "1024 MB",
  assetsBadge: { text: "-", cls: "dim" as string },
  assetsIndex: "-",
  assetsObjects: "-",
  logs: [] as LogEntry[],
  logText: null as string | null,
  authlibState: "-",
  msPrompt: null as string | null,
  msPromptData: null as { userCode: string; verificationUri: string } | null,
  msResult: null as { ok: boolean; text: string } | null,
  /* v0.2.42：下载线程数（0 = 自动）/ 版本隔离开关。 */
  downloadThreads: 0 as number,
  versionIsolation: false as boolean,
  verboseLog: false as boolean,
  skipIntegrityCheck: false as boolean,
  upscale: {
    backend: "off",
    quality: "quality",
    sharpness: 0.5,
    frameGen: false,
    frameGenMinFps: 30,
    showOverlay: false,
    customRenderScale: null,
    metalfxColorMode: "perceptual",
    fsrRcasDenoise: true,
    fgAntiJelly: 0.7,
    fgFlowSmoothness: 0.65,
    fgDisoccThreshold: 0.18,
    fgHudProtection: 0.65,
    fgMaxMotionPx: 48,
  } as UpscaleConfig,
  jvmAutoTune: true as boolean,
  jvmTuneProfile: "auto" as JvmTuneProfile,
  jvmTunePreview: null as JvmTunePreview | null,
});

async function loadSettings() {
  try {
    const s = await invoke<SettingsInfo>("get_settings");
    settingsState.jvmArgs = (s.extraJvmArgs ?? []).join("\n");
    settingsState.azureId = s.azureClientId ?? "";
    settingsState.azureState = s.azureClientIdSet ? "已自定义" : "使用内置默认（一键可用）";
    instancesState.selectedId = s.selectedInstance ?? null;
    settingsState.downloadThreads = s.downloadThreads ?? 0;
    settingsState.versionIsolation = s.versionIsolation ?? false;
    settingsState.verboseLog = s.verboseLog ?? false;
    settingsState.skipIntegrityCheck = s.skipIntegrityCheck ?? false;
    if (s.upscale) {
      settingsState.upscale = { ...settingsState.upscale, ...s.upscale };
    }
    settingsState.jvmAutoTune = s.jvmAutoTune ?? true;
    settingsState.jvmTuneProfile = s.jvmTuneProfile ?? "auto";
    void refreshJvmTunePreview();
  } catch (e) {
    toast(String(e), "err");
  }
}

export async function refreshJvmTunePreview(memoryMb?: number) {
  try {
    const p = await invoke<JvmTunePreview>("get_jvm_tune_preview", {
      javaMajor: 17,
      memoryMb: memoryMb ?? null,
    });
    settingsState.jvmTunePreview = p;
    settingsState.jvmAutoTune = p.enabled;
    settingsState.jvmTuneProfile = p.profile;
  } catch {
    /* 静默兜底 */
  }
}

export async function saveJvmAutoTune(enabled: boolean, profile?: JvmTuneProfile) {
  const nextProfile = profile ?? settingsState.jvmTuneProfile;
  try {
    const p = await invoke<JvmTunePreview>("set_jvm_auto_tune", {
      enabled,
      profile: nextProfile,
    });
    settingsState.jvmAutoTune = p.enabled;
    settingsState.jvmTuneProfile = p.profile;
    settingsState.jvmTunePreview = p;
    toast(
      p.enabled
        ? `JVM 自动调优已生效：${p.resolvedLabel}（自动注入 ${p.args.length} 项）`
        : "已关闭 JVM 自动调优",
      "ok",
    );
  } catch (e) {
    toast(String(e), "err");
  }
}

async function refreshMemorySetting() {
  try {
    const [mb, auto] = await Promise.all([
      invoke<number>("get_memory_mb"),
      invoke<boolean>("get_auto_memory").catch(() => false),
    ]);
    settingsState.autoMemory = auto;
    settingsState.memory = mb;
    settingsState.memoryLabel = auto ? `自动 (${mb} MB)` : `${mb} MB`;
  } catch {
    /* 桌面/异常时静默 */
  }
}

export async function saveMemorySetting(mb: number) {
  try {
    await invoke("set_memory_mb", { mb });
    settingsState.autoMemory = false;
    settingsState.memory = mb;
    settingsState.memoryLabel = `${mb} MB`;
    void refreshJvmTunePreview(mb);
    toast(`内存分配已保存为 ${mb} MB（下次启动生效）`, "ok");
  } catch (e) {
    toast(String(e), "err");
  }
}

export async function saveAutoMemory(enabled: boolean) {
  try {
    const mb = await invoke<number>("set_auto_memory", { enabled });
    settingsState.autoMemory = enabled;
    settingsState.memory = mb;
    settingsState.memoryLabel = enabled ? `自动 (${mb} MB)` : `${mb} MB`;
    void refreshJvmTunePreview(mb);
    toast(
      enabled
        ? `已开启内存自动调整：当前设备推荐 ${mb} MB（下次启动生效）`
        : `已切换为手动内存分配：${mb} MB`,
      "ok",
    );
  } catch (e) {
    toast(String(e), "err");
  }
}

/* ---- v0.2.42：多线程下载线程数（0 = 自动）/ 版本隔离开关 ---- */
export async function saveDownloadThreads(threads: number) {
  try {
    await invoke("save_download_threads", { threads });
    settingsState.downloadThreads = threads;
    toast(threads > 0 ? `下载线程数已设为 ${threads}` : "下载线程数已设为自动（按设备 CPU 核数）", "ok");
  } catch (e) {
    toast(String(e), "err");
  }
}

export async function saveVersionIsolation(on: boolean) {
  try {
    await invoke("save_version_isolation", { on });
    settingsState.versionIsolation = on;
    toast(
      on
        ? "版本隔离已开启：每个版本的存档/模组/配置独立（下次启动生效）"
        : "版本隔离已关闭：各版本共用 .minecraft 存档/模组",
      "ok",
    );
  } catch (e) {
    toast(String(e), "err");
  }
}

export async function saveSkipIntegrityCheck(on: boolean) {
  try {
    await invoke("save_skip_integrity_check", { on });
    settingsState.skipIntegrityCheck = on;
    toast(
      on
        ? "已开启跳过完整性校验：启动前不再检查客户端、依赖库与资源文件"
        : "已开启启动前完整性校验：启动前将自动检查并修复缺失或损坏的游戏文件",
      "ok",
    );
  } catch (e) {
    toast(String(e), "err");
  }
}

export async function saveUpscaleSettings(patch: Partial<UpscaleConfig>) {
  const next: UpscaleConfig = { ...settingsState.upscale, ...patch };
  try {
    const saved = await invoke<UpscaleConfig>("save_upscale_settings", { upscale: next });
    settingsState.upscale = saved ?? next;
    const label =
      settingsState.upscale.backend === "off"
        ? "已关闭超分与帧生成（原生直出）"
        : `超分已设为 ${settingsState.upscale.backend === "metalFx" ? "MetalFX" : settingsState.upscale.backend === "fsr31" ? "FSR 3.1" : "自动"}` +
          (settingsState.upscale.frameGen ? " + 2x 实验性帧生成" : "");
    toast(label, "ok");
  } catch (e) {
    toast(String(e), "err");
  }
}

/// 详细启动日志：记录完整 argv/classpath/host 阶段；失败关键错误始终记录。
export async function saveVerboseLog(on: boolean) {
  try {
    await invoke("set_verbose_logging", { enabled: on });
    settingsState.verboseLog = on;
    toast(on ? "详细启动日志已开启（下次启动生效）" : "详细启动日志已关闭", "ok");
  } catch (e) {
    toast(String(e), "err");
  }
}

export async function refreshAssetsStatus() {
  const vid = versionsState.selected;
  if (!vid) {
    settingsState.assetsBadge = { text: "未选版本", cls: "dim" };
    settingsState.assetsIndex = "-";
    settingsState.assetsObjects = "-";
    return;
  }
  try {
    const s = await invoke<AssetsStatus>("assets_status", { versionId: vid });
    if (!s.indexPresent) {
      settingsState.assetsBadge = { text: "无索引", cls: "warn" };
      settingsState.assetsIndex = "未安装（重新下载该版本可修复）";
      settingsState.assetsObjects = "-";
      return;
    }
    settingsState.assetsIndex = `${s.indexId}（${s.total} 个对象）`;
    if (s.missing === 0) {
      settingsState.assetsBadge = { text: "完整", cls: "ok" };
      settingsState.assetsObjects = "全部就绪";
    } else {
      settingsState.assetsBadge = { text: `缺 ${s.missing}`, cls: "err" };
      settingsState.assetsObjects = `缺失 ${s.missing} 个（约 ${bytes(s.missingBytes)}）`;
    }
  } catch (e) {
    settingsState.assetsBadge = { text: "检测失败", cls: "dim" };
    settingsState.assetsIndex = String(e);
  }
}

export async function repairAssets() {
  const vid = versionsState.selected;
  if (!vid) {
    toast("请先在主页选择版本", "err");
    return;
  }
  downloadState.visible = true;
  try {
    await invoke("repair_assets", { versionId: vid });
    toast("资产修复已开始，进度见主页/下载页", "");
  } catch (e) {
    toast(String(e), "err");
  }
}

export async function refreshLogList() {
  try {
    const all = await invoke<LogEntry[]>("list_logs");
    // 「日志页打不开」根因：Rust list_logs 会推两条同名 "quartz-crash.log" ——
    // 一条来自 Android 内部私有目录 crash/，一条来自公共 game_root/logs/
    //（panic hook 授权后同步公共副本），而 LogsPage 的 keyed each 以 name 作
    // key，Svelte 5 遇重复 key 直接抛 "Keyed each block has duplicate key"
    //（生产版同样 throw）→ 整页渲染失败 = 用户看到的「日志又打不开了」。
    // 前端按 name 去重保序（list_logs 已按修改时间倒序，保首条 = 最新；
    // read_log_tail 本就按名读内部崩溃日志，语义不受影响）。
    settingsState.logs = all.filter(
      (l, i) => all.findIndex((x) => x.name === l.name) === i,
    );
  } catch {
    settingsState.logs = [];
  }
}

export async function viewLogTail(name: string) {
  if (!name) {
    toast("暂无日志", "err");
    return;
  }
  try {
    settingsState.logText = (await invoke<string>("read_log_tail", { name })) || "（空）";
  } catch (e) {
    toast(String(e), "err");
  }
}

export async function copyLogTail(name: string) {
  if (!name) {
    toast("暂无日志", "err");
    return;
  }
  try {
    const text = await invoke<string>("read_log_tail", { name });
    await navigator.clipboard.writeText(text);
    toast("已复制日志尾部", "ok");
  } catch (_) {
    toast("复制失败，请长按选择文本", "err");
  }
}

export async function saveJvmArgs(text: string) {
  const args = text
    .split(/\r?\n/)
    .map((l) => l.trim())
    .filter((l) => l.length > 0);
  try {
    await invoke("set_jvm_args_cmd", { args });
    void refreshJvmTunePreview();
    toast("JVM 参数已保存", "ok");
  } catch (e) {
    toast(String(e), "err");
  }
}

export async function saveAzureClientId(v: string) {
  try {
    await invoke("set_azure_client_id", { id: v || null });
    settingsState.azureState = v ? "已自定义" : "使用内置默认（一键可用）";
    toast("已保存 client_id", "ok");
  } catch (e) {
    toast(String(e), "err");
  }
}

/* ============ 启动游戏 ============ */
/* v0.2.40：quickPlayServer 只接受字符串。onclick 直传类事故（HomePage
   action-version-launch 曾把 MouseEvent 当首参透传）会在 launch_game 的
   IPC 参数校验炸出「invalid type: map, expected a string」，主启动键全挂。
   这里按类型兜底吞掉，宁可不带快速联机参数也不能阻塞启动。 */
function sanitizeQuickPlayServer(v: unknown): string | undefined {
  return typeof v === "string" && v.trim() ? v.trim() : undefined;
}

async function doLaunch(versionId: string, quickPlayServer?: string) {
  quickPlayServer = sanitizeQuickPlayServer(quickPlayServer);
  try {
    setLaunchBadge("启动中…", "warn");
    if (instancesState.selectedId) {
      appendLog("quartz", `[quartz] 实例隔离模式：${instancesState.selectedId}`);
    }
    if (quickPlayServer) {
      appendLog("quartz", `[quartz] 服务器快速启动：${quickPlayServer}`);
    }
    appendLog("quartz", `[quartz] 启动 Minecraft ${versionId}…`);
    await invoke("launch_game", {
      versionId,
      instanceId: instancesState.selectedId || null,
      quickPlayServer: quickPlayServer ?? null,
    });
    setLaunchBadge("运行中", "ok");
    launchState.stopVisible = true;
  } catch (e) {
    const msg = String(e);
    if (msg.startsWith("RUNTIME_MISSING:")) {
      const major = Number(msg.split(":")[1] || 17);
      appendLog("quartz", `[quartz] 需要 Java ${major} 运行时，开始自动下载…`);
      showRtProgress();
      try {
        await invoke("download_runtime", { javaMajor: major });
      } catch (e2) {
        runtimeDownloading = false;
        rtState.visible = false;
        toast(String(e2), "err");
        setLaunchBadge("启动失败", "err");
      }
      return;
    }
    setLaunchBadge("启动失败", "err");
    launchState.stopVisible = false;
    resetLaunchPhase();
    appendLog("quartz", `[quartz] 启动失败：${msg}`);
    toast(msg, "err");
  }
}

export async function launch(quickPlayServer?: string) {
  quickPlayServer = sanitizeQuickPlayServer(quickPlayServer);
  const versionId = versionsState.selected;
  if (!versionId) {
    toast("请先选择版本", "err");
    return;
  }
  if (!versionsState.installed.includes(versionId)) {
    toast("该版本尚未下载，请先在「下载游戏」页获取", "err");
    return;
  }
  try {
    const pf = await invoke<Preflight>("launch_preflight", { versionId });
    if (!pf.accountOk) {
      toast("请先在「账户」页登录", "err");
      session.page = "accounts";
      return;
    }
    if (!pf.versionInstalled) {
      toast("版本文件缺失，请重新下载", "err");
      return;
    }
    if (!pf.runtimeInstalled) {
      if (!pf.runtimeSpecAvailable) {
        toast(`该版本需要 Java ${pf.javaMajor}，运行时下载源暂未收录`, "err");
        return;
      }
      appendLog("quartz", `[quartz] 需要 Java ${pf.javaMajor} 运行时，开始自动下载…`);
      pendingLaunchVersion = versionId;
      showRtProgress();
      await invoke("download_runtime", { javaMajor: pf.javaMajor });
      return; // 完成事件回调里继续 doLaunch
    }
    // v0.2.38：快速启动地址透传（服务器卡 → doLaunch → launch_game）
    pendingQuickPlayServer = quickPlayServer;
    // v0.2.43：联机组网运行中且未指定服务器 → 自动注入游戏内直连地址
    //（房客零配置：开启联机后点启动直接进房主世界，对标 FCL/ZL2 联机菜单）
    const mpPort = mpState.status?.session?.localPort ?? mpState.cfg.localPort;
    if (!quickPlayServer && mpState.status?.running && mpPort > 0 && mpState.status?.session?.role !== "host") {
      quickPlayServer = `127.0.0.1:${mpPort}`;
      appendLog("quartz", `[quartz] 联机组网中：自动连接 127.0.0.1:${mpPort}`);
    }
    // 参照实现 GameLaunchFlow 1:1 编排（后端驱动）：账号凭据校验→模组扫描→完整性修复
    // 每步经 task://update 上报任务菜单；步骤报告打进启动控制台
    try {
      setLaunchBadge("启动编排中…", "warn");
      const report = await invoke<LaunchFlowReport>("launch_flow", {
        versionId,
        instanceId: instancesState.selectedId,
      });
      for (const s of report.steps) {
        appendLog("quartz", `[quartz] 启动编排 · ${FLOW_STEP_LABELS[s.step] ?? s.step}：${s.detail}`);
        for (const f of s.flags) {
          appendLog("quartz", `[quartz] 模组扫描检测到：${f}`);
        }
      }
    } catch (e) {
      setLaunchBadge("启动失败", "err");
      toast(String(e), "err");
      return;
    }
    await doLaunch(versionId, quickPlayServer);
  } catch (e) {
    toast(String(e), "err");
  }
}

export async function stopGame() {
  try {
    const stopped = await invoke<boolean>("stop_game");
    if (stopped) {
      toast("已发送终止信号", "ok");
      appendLog("quartz", "[quartz] 已发送终止信号 (SIGKILL)");
    } else {
      toast("当前没有运行中的游戏", "");
    }
  } catch (e) {
    toast(String(e), "err");
  }
}

/* ============ 实例 ============ */
export const instancesState = $state({
  list: [] as InstanceEntry[],
  selectedId: null as string | null,
  formError: "",
});

export async function refreshInstances() {
  try {
    // v0.2.42：自动识别游戏目录（FCL/ZL2 同款语义）——先扫描 versions/
    // 把已装但未登记的版本自动注册为实例（幂等），再返回合并列表。
    // 后端未更新时回退 list_instances（演示站/旧后端兼容）。
    try {
      instancesState.list = await invoke<InstanceEntry[]>("import_versions_cmd");
    } catch {
      instancesState.list = await invoke<InstanceEntry[]>("list_instances");
    }
  } catch (e) {
    instancesState.list = [];
  }
}

export async function createInstance(
  name: string,
  mc: string,
  loader: string,
  loaderVer: string,
): Promise<boolean> {
  instancesState.formError = "";
  if (!name || !mc) {
    instancesState.formError = "实例名称与 MC 版本均为必填";
    return false;
  }
  try {
    let lv = loaderVer;
    if (loader && !lv) {
      const list = await invoke<LoaderEntry[]>("list_loader_versions", { loader, mc });
      const stable = list.find((v) => v.stable) ?? list[0];
      if (!stable) throw new Error(`没有可用的 ${loader} 版本`);
      lv = stable.version;
    }
    await invoke("create_instance_cmd", {
      name,
      mcVersion: mc,
      loader: loader || null,
      loaderVersion: lv || null,
    });
    toast("实例已创建", "ok");
    await refreshInstances();
    await loadSettings();
    return true;
  } catch (e) {
    instancesState.formError = String(e);
    return false;
  }
}

export async function instanceAction(act: string, id: string) {
  try {
    if (act === "select") {
      await invoke("select_instance", { id });
      toast("已切换实例", "ok");
    } else if (act === "unselect") {
      await invoke("select_instance", { id: null });
      toast("已回到全局 .minecraft", "ok");
    } else if (act === "delete") {
      await invoke("delete_instance_cmd", { id });
      if (versionsState.selected === id) {
        versionsState.selected = "";
      }
      toast("实例已删除", "ok");
    }
    await refreshInstalled();
    await refreshInstances();
    await loadSettings();
  } catch (e) {
    toast(String(e), "err");
  }
}

/* ============ 内容管理 ============ */
export const contentState = $state({
  kind: "mods",
  list: null as ContentEntry[] | null,
  scope: "全局 .minecraft",
  error: "",
});

export async function refreshContent() {
  contentState.scope = instancesState.selectedId
    ? `实例 ${instancesState.selectedId}`
    : "全局 .minecraft";
  try {
    contentState.list = await invoke<ContentEntry[]>("list_content_cmd", {
      kind: contentState.kind,
      instanceId: instancesState.selectedId,
    });
    contentState.error = "";
  } catch (e) {
    contentState.list = [];
    contentState.error = String(e);
  }
}

export async function deleteContent(name: string) {
  try {
    await invoke("delete_content_cmd", {
      kind: contentState.kind,
      name,
      instanceId: instancesState.selectedId,
    });
    toast("已删除", "ok");
    await refreshContent();
  } catch (e) {
    toast(String(e), "err");
  }
}

/* ============ Modloader ============ */
export async function loadLoaderVersions() {
  const mc = loaderState.mcInput.trim();
  loaderState.error = "";
  if (!mc) {
    loaderState.error = "请先输入 MC 版本";
    return;
  }
  try {
    loaderState.versions = await invoke<LoaderEntry[]>("list_loader_versions", {
      loader: loaderState.kind,
      mc,
    });
  } catch (e) {
    loaderState.versions = [];
    loaderState.error = String(e);
  }
}

export type ForgeInstallerMode = "rust" | "jvm";

export async function installLoader(version: string, installerMode?: ForgeInstallerMode) {
  const mc = loaderState.mcInput.trim();
  if (!mc) {
    toast("请先输入 MC 版本", "err");
    return;
  }
  loaderState.visible = true;
  loaderState.stage = loaderState.kind;
  loaderState.percent = 0;
  loaderState.status = null;
  activeLoaderTaskId = `loader-${loaderState.kind}-${mc}-${version}`;
  beginRichTask(
    activeLoaderTaskId,
    "download",
    `安装 ${loaderState.kind.toUpperCase()} ${version}（MC ${mc}）`,
    "准备中",
  );
  try {
    await invoke("install_loader_cmd", {
      mc,
      loader: loaderState.kind,
      loaderVersion: version,
      installerMode: installerMode ?? null,
    });
    const modeHint =
      installerMode === "jvm"
        ? "（官方 JVM 安装器）"
        : installerMode === "rust"
          ? "（Rust 免 JIT 安装器）"
          : "";
    toast(`安装任务已开始${modeHint}，进度实时更新`, "ok");
  } catch (e) {
    loaderState.visible = false;
    if (activeLoaderTaskId) {
      updateRichTaskFromProgress(activeLoaderTaskId, {
        stage: "error",
        current: 0,
        total: 0,
        percent: 0,
        file: "",
        done: false,
        error: String(e),
      });
      activeLoaderTaskId = null;
    }
    toast(String(e), "err");
  }
}

function onLoaderProgress(p: DownloadProgress) {
  loaderState.visible = true;
  loaderState.stage = p.stage;
  loaderState.percent = p.percent;
  loaderState.file = p.file || "";
  const tid = activeLoaderTaskId ?? `loader-${loaderState.kind}`;
  updateRichTaskFromProgress(tid, p, {
    kind: "download",
    fallbackLabel: `安装 ${loaderState.kind.toUpperCase()}`,
    doneText: "安装完成",
  });
  if (p.error) {
    loaderState.status = { kind: "err", text: p.error };
    activeLoaderTaskId = null;
  } else if (p.done) {
    loaderState.status = { kind: "ok", text: "安装完成，可在主页版本选择中找到新版本" };
    versionsState.installed.push(String(p.file || ""));
    void refreshInstalled();
    activeLoaderTaskId = null;
  }
}

/* ============ 微软 / authlib ============ */
export async function startMsLogin() {
  /* v0.2.71：微软登录启动事件落盘 */
  void invoke("log_event", { cat: "AUTH", msg: "微软设备码登录开始" }).catch(() => {});
  try {
    await invoke("ms_login");
  } catch (e) {
    toast(String(e), "err");
  }
}

export async function openExternalUrl(url: string) {
  try {
    await invoke("open_external_url", { url });
  } catch {
    try {
      window.open(url, "_blank", "noopener,noreferrer");
    } catch {
      /* ignore */
    }
  }
}

function onMsPrompt(dc: MsPrompt) {
  const uri = dc.verificationUri ?? dc.verification_uri ?? "https://www.microsoft.com/link";
  const code = dc.userCode ?? dc.user_code ?? "";
  settingsState.msPromptData = code ? { userCode: code, verificationUri: uri } : null;
  settingsState.msPrompt = `请在浏览器打开 ${uri} 并输入代码 ${code}，等待授权完成…`;
  settingsState.msResult = null;
  // 参考 ZL2 一键微软登录：拿到设备码后自动复制代码并直接拉起系统浏览器打开验证页
  if (code) {
    void navigator.clipboard?.writeText(code).then(
      () => toast(`验证代码 ${code} 已复制，正在打开浏览器…`, "ok"),
      () => toast(`验证代码：${code}，正在打开浏览器…`, "ok"),
    );
  }
  if (uri) {
    void openExternalUrl(uri);
  }
}

function onMsResult(r: MsResult) {
  if (r.ok && r.account) {
    settingsState.msResult = { ok: true, text: `微软登录成功：${r.account.username}` };
    void invoke("log_event", { cat: "AUTH", msg: `微软登录成功：${r.account.username}` }).catch(() => {});
    void loadAccounts();
  } else {
    settingsState.msResult = { ok: false, text: `微软登录失败：${r.error ?? "未知错误"}` };
    void invoke("log_event", { cat: "AUTH", msg: `微软登录失败：${r.error ?? "未知错误"}` }).catch(() => {});
  }
}

export async function refreshAuthlib() {
  try {
    const s = await invoke<{ installed: boolean; version: string | null }>("authlib_status");
    settingsState.authlibState = s.installed ? `已安装 ${s.version ?? ""}` : "未安装";
  } catch {
    settingsState.authlibState = "-";
  }
}

export async function downloadAuthlibAgent() {
  try {
    await invoke("download_authlib");
    toast("agent 下载任务已开始", "ok");
  } catch (e) {
    toast(String(e), "err");
  }
}

export async function authlibLogin(
  server: string,
  user: string,
  pass: string,
  profile?: string,
): Promise<boolean> {
  const err = el_authlibError;
  // v0.2.43 修复：此前写 err.text，而页面绑定的是 authlibForm.error ——
  // 一切登录失败（服务器不通/密码错/多角色）在 UI 上完全静默（用户实测
  // 「外置登录完全使用不了」的直接原因）。
  err.error = "";
  if (!server || !user || !pass) {
    err.error = "服务器地址、账号、密码均为必填";
    return false;
  }
  try {
    // v0.2.43：两步式登录 —— 先 authenticate 拿 availableProfiles 出角色
    // 选择器，不再让多角色账号报错列名字而无处可选。
    let chosen = profile?.trim() || authlibProfiles.selected || "";
    if (!chosen) {
      authlibProfiles.loading = true;
      const list = await invoke<{ id: string; name: string }[]>("authlib_profiles", {
        server,
        username: user,
        password: pass,
      });
      authlibProfiles.list = list;
      if (list.length === 1) {
        chosen = list[0].name;
      } else if (list.length > 1) {
        err.error = "该账号有多个角色，请在下方选择后点击登录";
        return false;
      }
    }
    // v0.2.38：多角色账号 —— profile 为可选角色名，服务器返回多角色时按名选。
    const acc = await invoke<Account>("authlib_login", {
      server,
      username: user,
      password: pass,
      profile: chosen || null,
    });
    toast(`外置登录成功：${acc.username}`, "ok");
    authlibProfiles.list = [];
    authlibProfiles.selected = "";
    await loadAccounts();
    return true;
  } catch (e) {
    err.error = String(e);
    return false;
  } finally {
    authlibProfiles.loading = false;
  }
}
/* authlib 表单错误状态（页面可绑定） */
export const authlibForm = $state({ error: "" });
const el_authlibError = authlibForm;

/* v0.2.43：外置登录角色选择 + 服务器探测状态（AccountsPage 绑定） */
export const authlibProfiles = $state({
  list: [] as { id: string; name: string }[],
  selected: "",
  loading: false,
});

/** v0.2.43：服务器地址探测 —— 用户只填根域名（如 littleskin.cn）也能
 *  自动发现 API 根（GET / 元数据 + /api/yggdrasil 候选）。 */
export async function authlibDetect(input: string): Promise<string | null> {
  authlibForm.error = "";
  try {
    const r = await invoke<{ server: string; name: string }>("authlib_detect_server", {
      input,
    });
    return r.server;
  } catch (e) {
    authlibForm.error = String(e);
    return null;
  }
}

/* ============ 退出详情复制 ============ */
export async function copyExitDetail() {
  try {
    await navigator.clipboard.writeText(launchState.exitText ?? "");
    toast("已复制退出详情", "ok");
  } catch (_) {
    toast("复制失败，请长按选择文本", "err");
  }
}

/* ============ 页面切换（懒加载） ============ */
export const navHistory = $state<{ stack: Page[] }>({ stack: [] });

export function canGoBack(): boolean {
  return navHistory.stack.length > 0;
}

export function goBack() {
  while (navHistory.stack.length > 0) {
    const prev = navHistory.stack.pop()!;
    if (prev !== session.page) {
      showPage(prev, { pushHistory: false });
      return;
    }
  }
  if (session.page !== "home") {
    showPage("home", { pushHistory: false });
  }
}

export function showPage(page: Page, opts?: { pushHistory?: boolean }) {
  const shouldPush = opts?.pushHistory ?? true;
  if (shouldPush && session.page !== page) {
    if (navHistory.stack[navHistory.stack.length - 1] !== session.page) {
      navHistory.stack.push(session.page);
      if (navHistory.stack.length > 24) navHistory.stack.shift();
    }
  }
  if (page === "home") {
    navHistory.stack.length = 0;
  }
  session.page = page;
  session.subTitle = "";
  /* v0.2.71：页面切换事件落盘（用户裁定「就算启动器启动什么都不干
     都必须要有日志」—— 用户可见事件逐条进 launcher-YYYYMMDD.log，
     重启后日志页可直接回放本次会话的操作轨迹）。静默失败不干扰 UI。 */
  void invoke("log_event", { cat: "UI", msg: `切换页面：${page}` }).catch(() => {});
  if (page === "versions") void refreshInstances();
  if (page === "settings") void loadSettings();
  if (page === "accounts") void refreshAuthlib();
  if (page === "logs") void refreshLogList();
  if (page === "multiplayer") void refreshTasks();
}

/* 下载页分区焦点（参照实现 navigateToDownload 语义：版本管理「安装新版本」直达游戏分区） */
export const downloadNav = $state({ tab: "game" as string, nonce: 0 });
export function navigateToDownload(tab: string = "game") {
  downloadNav.tab = tab;
  downloadNav.nonce++;
  showPage("download");
}

/* ============ 全局任务菜单（参照实现 TaskSystem UI 同款侧板） ============ */
export const taskState = $state({ open: false, list: [] as TaskFlow[] });

export async function refreshTasks() {
  try {
    const remote = await invoke<TaskFlow[]>("task_list");
    const merged = new Map<string, TaskFlow>();
    for (const f of taskState.list) merged.set(f.id, f);
    for (const f of remote) {
      const local = merged.get(f.id);
      merged.set(f.id, local ? { ...local, ...f } : f);
    }
    taskState.list = [...merged.values()].sort((a, b) => b.updatedMs - a.updatedMs);
  } catch {
    /* 保留前端本地任务，避免后端不可用时任务菜单被清空 */
  }
}

export function toggleTaskMenu() {
  taskState.open = !taskState.open;
  if (taskState.open) void refreshTasks();
}

/* ============ 文件夹快捷面板（顶栏文件夹图标，参照实现 快捷操作同款目录列表） ============ */
export const folderState = $state({ open: false });
export function toggleFolderPanel() {
  folderState.open = !folderState.open;
}
export function closeFolderPanel() {
  folderState.open = false;
}

export function closeTaskMenu() {
  taskState.open = false;
}

/* ============ 进入主界面 ============ */
export function enterApp() {
  session.entered = true;
  loadEnvAndMeta();
  loadAccounts();
  loadVersions();
  refreshInstalled();
  refreshRuntimeBadge();
  refreshPermission();
  refreshRenderers();
  refreshLwjglState();
  refreshMemorySetting();
  refreshAssetsStatus();
  refreshLogList();
  loadSettings();
  refreshInstances();
  refreshAuthlib();
  refreshJavaRuntimes();
  void takePendingImport();
}

/** 前台回来时再检查一次外部投递的整合包（onNewIntent 无事件通道，轮询兑底） */
if (typeof document !== "undefined") {
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "visible" && session.entered) {
      void takePendingImport();
    }
  });
}

/* ============ 事件通道（一次性注册） ============ */
let eventsBound = false;
export async function initEvents() {
  if (eventsBound) return;
  eventsBound = true;
  await listen<DownloadProgress>("download://progress", (ev) => onProgress(ev.payload));
  await listen<DownloadProgress>("runtime://progress", (ev) => onRuntimeProgress(ev.payload));
  await listen<DownloadProgress>("renderer://progress", (ev) => onRendererProgress(ev.payload));
  await listen<DownloadProgress>("lwjgl://progress", (ev) => onLwjglProgress(ev.payload));
  await listen<LaunchLog>("launch://log", (ev) => appendLog(ev.payload.source, ev.payload.line));
  /* v0.2.43：启动阶段结构化进度（主页 LaunchOverlay 可视化） */
  await listen<LaunchPhaseMsg>("launch://progress", (ev) => {
    const p = ev.payload;
    launchPhase.active = true;
    launchPhase.stage = p.stage;
    launchPhase.label = p.label;
    launchPhase.percent = p.percent;
    launchPhase.detail = p.detail ?? "";
    launchPhase.failed = p.stage === "error";
  });
  await listen<LaunchExit>("launch://exit", (ev) => {
    launchState.stopVisible = false;
    resetLaunchPhase();
    const code = ev.payload.code;
    if (code === 0) {
      setLaunchBadge("已退出（0）", "dim");
      toast("游戏已正常退出", "ok");
      launchState.exitText = null;
    } else {
      setLaunchBadge(`已退出（${code}）`, "err");
      // v0.2.41：渲染层失败不再自动回退（用户裁定直接报错）—— headline 来自
      // 崩溃分析引擎，直接给结论与操作指引；普通退出沿用原提示。
      const hl = ev.payload.analysisHeadline;
      if (hl && /渲染层/.test(hl)) {
        toast(`启动失败：${hl}（请在 设置→环境→渲染层 更换渲染层）`, "err");
      } else {
        toast(`游戏已退出（代码 ${code}）${hl ? `：${hl}` : ""}，详情见控制台`, "err");
      }
      launchState.exitText = ev.payload.logTail || "（无日志输出 —— 进程未产出任何内容）";
    }
    appendLog("quartz", `[quartz] 进程退出，代码 ${code}`);
    if (ev.payload.logTail) {
      for (const line of ev.payload.logTail.split("\n").slice(-40)) {
        appendLog("stderr", line);
      }
    }
    // v0.2.41 崩溃分析：非 0 退出拉历史（latest 经 crash://report 已推）
    if (code !== 0) void loadCrashHistory();
  });
  // v0.2.41 崩溃分析事件：退出即分析，报告直达日志页「崩溃分析」卡。
  // v0.2.44：致命/崩溃级报告自动切到日志页 —— 此前只有一条 toast，用户不知道
  // 详情在哪（「252 是什么？日志在哪看？」实机反馈），现在失败即直达。
  await listen<CrashAnalysis>("crash://report", (ev) => {
    crashState.latest = ev.payload;
    crashState.seen = true;
    if (ev.payload.severity === "fatal" || ev.payload.severity === "error") {
      openCrashModal(ev.payload);
      void loadCrashHistory();
      toast(`崩溃分析：${ev.payload.headline}`, "err");
    }
  });
  await listen<MigrateMsg>("quartz://migrate", (ev) => {
    const p = ev.payload;
    if (p.error) {
      toast(`存储迁移失败：${p.error}`, "err");
      appendLog("quartz", `[quartz] 存储迁移失败：${p.error}`);
      return;
    }
    if (p.done) {
      toast("旧游戏数据已迁移到标准目录", "ok");
      appendLog("quartz", "[quartz] 存储迁移完成");
      refreshInstalled();
      loadEnvAndMeta();
    }
  });
  await listen<DownloadProgress>("loader://progress", (ev) => onLoaderProgress(ev.payload));
  await listen<TaskFlow>("task://update", (ev) => {
    const i = taskState.list.findIndex((f) => f.id === ev.payload.id);
    if (i >= 0) taskState.list[i] = ev.payload;
    else taskState.list.unshift(ev.payload);
  });
  await listen<DownloadProgress>("modrinth://progress", (ev) => onModrinthProgress(ev.payload));
  /* CurseForge 安装进度复用同一进度卡（事件源不同、UI 相同，参照实现 双平台同款） */
  await listen<DownloadProgress>("curseforge://progress", (ev) => onModrinthProgress(ev.payload));
  await listen<MsPrompt>("ms://prompt", (ev) => onMsPrompt(ev.payload));
  await listen<MsResult>("ms://result", (ev) => onMsResult(ev.payload));
  await listen<{ done: boolean; version?: string | null; error?: string | null }>(
    "authlib://progress",
    (ev) => {
      if (ev.payload.error) {
        toast(`agent 下载失败：${ev.payload.error}`, "err");
      } else {
        toast(`agent 已安装：${ev.payload.version ?? ""}`, "ok");
      }
      void refreshAuthlib();
    },
  );
  await listen<DownloadProgress>("mrpack://progress", (ev) => {
    const p = ev.payload;
    const pr = importState.progress;
    const tid = activeMrpackTaskId ?? (activeAddonIsModpack ? activeAddonTaskId : null) ?? "mrpack-import";
    updateRichTaskFromProgress(tid, p, {
      kind: "import",
      fallbackLabel: importState.fileName ? `整合包 · ${importState.fileName}` : "整合包安装",
      doneText: "安装完成",
    });
    if (p.error) {
      toast(`整合包安装失败：${p.error}`, "err");
      appendLog("quartz", `[quartz] 整合包导入失败：${p.error}`);
      pr.status = { kind: "err", text: p.error ?? "未知错误" };
      activeMrpackTaskId = null;
      if (activeAddonIsModpack) {
        activeAddonTaskId = null;
        activeAddonIsModpack = false;
      }
      modrinthState.progress.visible = false;
    } else if (p.done) {
      toast("整合包安装完成", "ok");
      appendLog("quartz", "[quartz] 整合包导入完成");
      pr.percent = 100;
      pr.stage = "完成";
      pr.status = { kind: "ok", text: "导入完成！新实例已就绪，可在「版本」页查看。" };
      pr.file = p.file || "";
      activeMrpackTaskId = null;
      if (activeAddonIsModpack) {
        activeAddonTaskId = null;
        activeAddonIsModpack = false;
      }
      modrinthState.progress.visible = false;
      void refreshInstances();
    } else {
      pr.visible = true;
      pr.percent = Math.max(0, Math.min(100, p.percent || 0));
      pr.stage = STAGE_LABELS[p.stage] ?? p.stage;
      pr.file = p.file || p.stage;
      pr.status = null;
      appendLog("quartz", `[quartz] 整合包导入 ${Math.round(p.percent)}%：${p.file || p.stage}`);
    }
  });
}

/* ============ Modrinth 内容生态（参照实现/FCL 下载页同款分区） ============ */
export type ModrinthKind = "mod" | "resourcepack" | "shaderpack" | "modpack" | "saves";
export type { AddonPlatform };

/* 已安装资源记录（参照实现 DownloadModViewModel.scan 同款语义的演示态等价：
   `${platform}:${projectId}` -> 安装过的实例 id 列表，localStorage 持久化） */
const INSTALLED_KEY = "quartz.addonInstalls";
function loadInstalledRecords(): Record<string, string[]> {
  try {
    return JSON.parse(window.localStorage.getItem(INSTALLED_KEY) ?? "{}") as Record<string, string[]>;
  } catch {
    return {};
  }
}
export const installedRecords = $state<Record<string, string[]>>(loadInstalledRecords());
export function markInstalled(platform: AddonPlatform, projectId: string, targets: string[]) {
  const key = `${platform}:${projectId}`;
  const cur = installedRecords[key] ?? [];
  for (const t of targets) if (!cur.includes(t)) cur.push(t);
  installedRecords[key] = cur;
  window.localStorage.setItem(INSTALLED_KEY, JSON.stringify(installedRecords));
}
export function isAddonInstalled(platform: AddonPlatform, projectId: string): boolean {
  return (installedRecords[`${platform}:${projectId}`] ?? []).length > 0;
}

/* 每分区搜索平台（参照实现 每个搜索屏各有持久化平台设置：searchModPlatform 等同款；
   存档分区固定 CurseForge——Modrinth 无存档分类） */
const PLATFORMS_KEY = "quartz.addonPlatforms";
const DEFAULT_PLATFORMS: Record<ModrinthKind, AddonPlatform> = {
  mod: "java_aggregate",
  modpack: "java_aggregate",
  resourcepack: "java_aggregate",
  shaderpack: "java_aggregate",
  saves: "curseforge",
};
function loadPlatforms(): Record<ModrinthKind, AddonPlatform> {
  try {
    return { ...DEFAULT_PLATFORMS, ...(JSON.parse(window.localStorage.getItem(PLATFORMS_KEY) ?? "{}") as Partial<Record<ModrinthKind, AddonPlatform>>) };
  } catch {
    return { ...DEFAULT_PLATFORMS };
  }
}

/* v0.2.42 搜索代次（modrinthSearch / modrinthOpen 竞态守卫：串页修复的机制基础）。 */
let modrinthSearchSeq = 0;
let modrinthDetailSeq = 0;

/* v0.2.42 图标代理缓存（模组列表「图片异常」修复）：WebView 直连
   forgecdn/Cloudflare 不稳，经后端 proxy_icon 拉字节回 data URL。
   注意：resolveIcon 在模板表达式里被调用 —— Svelte 5 渲染期写 $state 会抛
   state_unsafe_mutation（实机走查复现），因此渲染路径只读缓存；未命中的
   URL 经 pending 集合 + setTimeout(0) 把代理请求挪出渲染期，结果落回
   $state 触发重渲染（失败也记，避免整列表反复重试）。 */
const iconCache = $state<Record<string, string>>({});
const iconPending = new Set<string>();
function fetchIconViaProxy(url: string) {
  void (async () => {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const data = await invoke<string | null>("proxy_icon", { url });
      // 代理尽力而为：拿到字节 → data URL；不可用/无结果 → 保留原直连 URL
      //（WebView 直连仍可能成功，不降级到字母头像）。
      iconCache[url] = data ?? url;
    } catch {
      iconCache[url] = url;
    }
  })();
}
/* 渲染入口（渲染期零写入）：命中返回 data URL；未命中先给原 URL 直连，
   并把代理请求排到微任务外；失败标记转 null（UI 落字母头像兜底）。 */
export function resolveIcon(url: string | null | undefined): string | null {
  if (!url) return null;
  const hit = iconCache[url];
  if (hit !== undefined) return hit.startsWith("__fail__") ? null : hit;
  if (!iconPending.has(url)) {
    iconPending.add(url);
    setTimeout(() => fetchIconViaProxy(url), 0);
  }
  return url;
}

export const modrinthState = $state({
  query: "",
  /* 搜索平台（参照实现 Platform 枚举同款：Modrinth / CurseForge，按分区记忆持久化） */
  platforms: loadPlatforms(),
  /* 参照实现 搜索筛选（SearchFilter 同款语义）：加载器单选 / 分类多选 / 排序 / 游戏版本 */
  loader: null as string | null,
  categories: [] as string[],
  gameVersions: "",
  sort: "relevance",
  hits: null as SearchHit[] | null,
  totalHits: 0,
  loading: false,
  error: "",
  warnings: [] as string[],
  shown: 20,
  /* 当前生效的分区（切 Tab 时触发重搜） */
  lastKind: null as ModrinthKind | null,
  /* 项目详情（版本列表 + 完整描述与截图，参照实现 详情页同款） */
  detail: null as {
    hit: SearchHit;
    versions: ProjectVersion[];
    project: ProjectDetail | null;
    platform: AddonPlatform;
    kind: ModrinthKind;
  } | null,
  detailLoading: false,
  detailError: "",

  /* 安装进度 */
  progress: { visible: false, stage: "", percent: 0, file: "", status: null as ProgressStatus },
});

export function setAddonPlatform(kind: ModrinthKind, platform: AddonPlatform) {
  modrinthState.platforms = { ...modrinthState.platforms, [kind]: platform };
  window.localStorage.setItem(PLATFORMS_KEY, JSON.stringify(modrinthState.platforms));
}
export function platformOf(kind: ModrinthKind): AddonPlatform {
  return modrinthState.platforms[kind] ?? "java_aggregate";
}
export function isNativePlatform(p: AddonPlatform): p is "sunrise" | "sunrise_aot" | "horizon" | "nclr" {
  return p === "sunrise" || p === "sunrise_aot" || p === "horizon" || p === "nclr";
}
export function isAggregatePlatform(p: AddonPlatform): p is "java_aggregate" | "rust_aggregate" {
  return p === "java_aggregate" || p === "rust_aggregate";
}
export function isRustPlatform(p: AddonPlatform): boolean {
  return p === "rust_aggregate" || isNativePlatform(p);
}
export function resolveHitPlatform(
  hit: Pick<SearchHit, "source_platform" | "source">,
  fallback: AddonPlatform,
): AddonPlatform {
  if (hit.source_platform) return hit.source_platform;
  if (hit.source) return hit.source;
  if (fallback === "java_aggregate") return "modrinth";
  if (fallback === "rust_aggregate") return "nclr";
  return fallback;
}

/* ---- CurseForge → 统一模型映射（CF REST v1 camelCase → snake_case 契约） ---- */
const CF_LOADER_NAMES = ["Fabric", "Forge", "NeoForge", "Quilt", "LiteLoader", "Cauldron"];
function cfHitToSearchHit(proj: CfProject): SearchHit {
  return {
    project_id: String(proj.id),
    slug: proj.slug,
    title: proj.name,
    description: proj.summary,
    categories: proj.categories.map((c) => c.name),
    display_categories: proj.categories.map((c) => c.name),
    icon_url: proj.logo?.url ?? null,
    downloads: proj.downloadCount,
    author: proj.authors[0]?.name ?? "",
    date_modified: proj.dateModified,
  };
}
function cfFileToVersion(f: CfFile): ProjectVersion {
  const loaders = f.gameVersions.filter((g) => CF_LOADER_NAMES.includes(g)).map((g) => g.toLowerCase());
  const gameVersions = f.gameVersions.filter((g) => !CF_LOADER_NAMES.includes(g));
  return {
    id: String(f.id),
    name: f.displayName,
    version_number: f.displayName || f.fileName,
    changelog: "",
    game_versions: gameVersions,
    loaders,
    date_published: f.fileDate,
    featured: f.releaseType === 1,
    downloads: 0,
    files: [
      { url: f.downloadUrl, filename: f.fileName, primary: true, size: f.fileLength, hashes: {} },
    ],
    dependencies: f.dependencies
      .filter((d) => d.relationType === 2 || d.relationType === 3)
      .map((d) => ({
        version_id: null,
        project_id: String(d.modId),
        file_name: d.relationType === 3 ? "required" : "optional",
        dependency_type: d.relationType === 3 ? "required" : "optional",
      })),
  };
}

export function modrinthFiltersFor(kind: ModrinthKind): {
  loaders: string[];
  gameVersions: string[];
  categories: string[];
} {
  const gv = modrinthState.gameVersions.trim();
  return {
    /* 加载器筛选：参照实现 enableModLoader 语义（模组/整合包分区启用） */
    loaders: (kind === "mod" || kind === "modpack") && modrinthState.loader ? [modrinthState.loader] : [],
    gameVersions: gv ? [gv] : [],
    categories: modrinthState.categories,
  };
}

export async function modrinthSearch(kind: ModrinthKind, reset = true) {
  // v0.2.42 竞态守卫（用户实测「退出还会与其他资源界面串页」）：切分区/连续
  // 搜索时旧请求可能晚于新请求返回并覆盖结果 —— 每次搜索递增序号，返回后
  // 序号不匹配即丢弃（不覆写 hits/error/loading）。
  const seq = ++modrinthSearchSeq;
  if (reset) {
    modrinthState.shown = 20;
    modrinthState.error = "";
    modrinthState.warnings = [];
  }
  modrinthState.lastKind = kind;
  modrinthState.loading = true;
  const platform = platformOf(kind);
  try {
    const f = modrinthFiltersFor(kind);
    if (platform === "java_aggregate") {
      if (kind === "saves") {
        if (seq !== modrinthSearchSeq) return;
        modrinthState.hits = [];
        modrinthState.totalHits = 0;
        modrinthState.warnings = [];
        modrinthState.error = "存档分区仅 CurseForge 提供，请切换到 CurseForge";
      } else {
        const resp = await invoke<SearchResp>("aggregate_java_search", {
          query: modrinthState.query,
          kind,
          categories: f.categories,
          loader: modrinthState.loader,
          gameVersion: f.gameVersions[0] ?? null,
          index: modrinthState.sort,
          offset: 0,
          limit: 50,
        });
        if (seq !== modrinthSearchSeq) return;
        modrinthState.hits = resp.hits;
        modrinthState.totalHits = resp.total_hits;
        modrinthState.warnings = resp.warnings ?? [];
      }
    } else if (platform === "rust_aggregate") {
      const resp = await invoke<SearchResp>("aggregate_rust_search", {
        query: modrinthState.query,
        kind,
        categories: f.categories,
        loader: modrinthState.loader,
        gameVersion: f.gameVersions[0] ?? null,
        index: modrinthState.sort,
        offset: 0,
        limit: 300,
      });
      if (seq !== modrinthSearchSeq) return;
      modrinthState.hits = resp.hits;
      modrinthState.totalHits = resp.total_hits;
      modrinthState.warnings = resp.warnings ?? [];
    } else if (isNativePlatform(platform)) {
      const resp = await invoke<SearchResp>("native_mods_search", {
        source: platform,
        query: modrinthState.query,
        kind,
        categories: f.categories,
        loader: modrinthState.loader,
        gameVersion: f.gameVersions[0] ?? null,
        index: modrinthState.sort,
        offset: 0,
        limit: 300,
      });
      if (seq !== modrinthSearchSeq) return;
      modrinthState.hits = resp.hits;
      modrinthState.totalHits = resp.total_hits;
      modrinthState.warnings = [];
    } else if (platform === "curseforge") {
      /* CurseForge（MCIM 镜像优先，参照实现 同款数据通道）：
         单选 categoryId / gameVersion / modLoaderType（CF API 语义） */
      const resp = await invoke<CfSearchResp>("curseforge_search", {
        query: modrinthState.query,
        kind,
        categories: f.categories.slice(0, 1),
        loader: modrinthState.loader,
        gameVersion: f.gameVersions[0] ?? null,
        index: modrinthState.sort,
        offset: 0,
        limit: 50,
      });
      if (seq !== modrinthSearchSeq) return;
      modrinthState.hits = resp.data.map(cfHitToSearchHit);
      modrinthState.totalHits = resp.pagination?.totalCount ?? resp.data.length;
    } else {
      if (kind === "saves") {
        /* Modrinth 无存档分类（参照实现 同款：存档走 CurseForge） */
        if (seq !== modrinthSearchSeq) return;
        modrinthState.hits = [];
        modrinthState.totalHits = 0;
        modrinthState.error = "Modrinth 没有存档分类（数据源为 CurseForge）—— 请把搜索平台切到 CurseForge";
      } else {
        const resp = await invoke<SearchResp>("modrinth_search", {
          query: modrinthState.query,
          projectType: kind,
          loaders: f.loaders,
          categories: f.categories,
          gameVersions: f.gameVersions,
          index: modrinthState.sort,
          offset: 0,
          limit: 50,
        });
        if (seq !== modrinthSearchSeq) return;
        modrinthState.hits = resp.hits;
        modrinthState.totalHits = resp.total_hits;
      }
    }
  } catch (e) {
    if (seq !== modrinthSearchSeq) return;
    modrinthState.hits = [];
    modrinthState.error = String(e);
  } finally {
    if (seq === modrinthSearchSeq) modrinthState.loading = false;
  }
}

export async function modrinthOpen(hit: SearchHit, kind: ModrinthKind) {
  const seq = ++modrinthDetailSeq;
  const platform = resolveHitPlatform(hit, platformOf(kind));
  modrinthState.detail = { hit, versions: [], project: null, platform, kind };
  modrinthState.detailLoading = true;
  modrinthState.detailError = "";
  /* 版本列表与详情描述并行请求，且版本列表加载完立即解除 detailLoading，
     不再被较慢的项目详情请求阻塞；若带筛选条件返回空则自动回退全量重拉一次。 */
  const f = modrinthFiltersFor(kind);
  const versionsTask = (async () => {
    try {
      let versions: ProjectVersion[] = [];
      if (isNativePlatform(platform)) {
        versions = await invoke<ProjectVersion[]>("native_mods_versions", {
          source: platform,
          projectId: hit.project_id,
        });
      } else if (platform === "curseforge") {
        let list = await invoke<CfFile[]>("curseforge_versions", {
          projectId: Number(hit.project_id),
          gameVersion: f.gameVersions[0] ?? null,
          loader: modrinthState.loader,
        });
        if (list.length === 0 && (f.gameVersions.length > 0 || modrinthState.loader)) {
          list = await invoke<CfFile[]>("curseforge_versions", {
            projectId: Number(hit.project_id),
            gameVersion: null,
            loader: null,
          });
        }
        versions = list.map(cfFileToVersion);
      } else {
        let list = await invoke<ProjectVersion[]>("modrinth_versions", {
          projectId: hit.project_id,
          loaders: f.loaders,
          gameVersions: f.gameVersions,
        });
        if (list.length === 0 && (f.loaders.length > 0 || f.gameVersions.length > 0)) {
          list = await invoke<ProjectVersion[]>("modrinth_versions", {
            projectId: hit.project_id,
            loaders: [],
            gameVersions: [],
          });
        }
        versions = list;
      }
      if (seq === modrinthDetailSeq && modrinthState.detail?.hit.project_id === hit.project_id) {
        modrinthState.detail.versions = versions;
      }
    } catch (e) {
      const msg = String(e);
      if (seq === modrinthDetailSeq && modrinthState.detail?.hit.project_id === hit.project_id) {
        modrinthState.detailError = msg;
      }
      toast(`版本列表加载失败：${msg}`, "err");
    } finally {
      if (seq === modrinthDetailSeq && modrinthState.detail?.hit.project_id === hit.project_id) {
        modrinthState.detailLoading = false;
      }
    }
  })();
  const projectTask = (async () => {
    try {
      if (isNativePlatform(platform)) {
        const proj = await invoke<ProjectDetail>("native_mods_project", {
          source: platform,
          project: hit.project_id,
        });
        if (seq === modrinthDetailSeq && modrinthState.detail?.hit.project_id === hit.project_id) {
          modrinthState.detail.project = proj;
        }
      } else if (platform === "curseforge") {
        const proj = await invoke<CfProject>("curseforge_project", { projectId: Number(hit.project_id) });
        if (seq === modrinthDetailSeq && modrinthState.detail?.hit.project_id === hit.project_id) {
          modrinthState.detail.project = {
            project_id: String(proj.id),
            slug: proj.slug,
            title: proj.name,
            description: proj.summary,
            body: proj.summary,
            icon_url: proj.logo?.url ?? null,
            gallery: [],
            downloads: proj.downloadCount,
          };
        }
      } else {
        const proj = await invoke<ProjectDetail>("modrinth_project", { project: hit.project_id });
        if (seq === modrinthDetailSeq && modrinthState.detail?.hit.project_id === hit.project_id) {
          modrinthState.detail.project = proj;
        }
      }
    } catch {
      /* 详情失败用搜索命中摘要降级展示，不卡「项目信息加载中…」 */
      if (seq === modrinthDetailSeq && modrinthState.detail?.hit.project_id === hit.project_id) {
        modrinthState.detail.project = {
          project_id: hit.project_id,
          slug: hit.slug,
          title: hit.title,
          description: hit.description,
          body: hit.description,
          icon_url: hit.icon_url,
          gallery: [],
          downloads: hit.downloads,
        };
      }
    }
  })();
  await Promise.all([versionsTask, projectTask]);
}

export function modrinthCloseDetail() {
  modrinthState.detail = null;
}

/* ---- 收藏系统（参照实现 FavoritesScreen 同款：跨分区收藏 + localStorage 持久化） ---- */
export type FavoriteEntry = {
  project_id: string;
  slug: string;
  title: string;
  description: string;
  kind: ModrinthKind;
  /* 真图标（旧收藏数据可能缺省 → 渲染层首字母头像兜底） */
  icon_url?: string | null;
};

function loadFavorites(): FavoriteEntry[] {
  try {
    return JSON.parse(window.localStorage.getItem("quartz.favorites") ?? "[]") as FavoriteEntry[];
  } catch {
    return [];
  }
}

export const favoriteState = $state<{ list: FavoriteEntry[] }>({ list: loadFavorites() });

function saveFavorites() {
  window.localStorage.setItem("quartz.favorites", JSON.stringify(favoriteState.list));
}

export function isFavorite(projectId: string): boolean {
  return favoriteState.list.some((f) => f.project_id === projectId);
}

export function toggleFavorite(hit: SearchHit, kind: ModrinthKind) {
  const i = favoriteState.list.findIndex((f) => f.project_id === hit.project_id);
  if (i >= 0) {
    favoriteState.list.splice(i, 1);
    toast("已取消收藏", "ok");
  } else {
    favoriteState.list.push({
      project_id: hit.project_id,
      slug: hit.slug,
      title: hit.title,
      description: hit.description,
      kind,
      icon_url: hit.icon_url,
    });
    toast("已收藏（下载页「收藏」分区查看）", "ok");
  }
  saveFavorites();
}

/** 按 ID/Slug 直查项目版本（参照实现 按ID下载分区 1:1；Modrinth API 两者皆收）。 */
export async function openById(idOrSlug: string, kind: ModrinthKind) {
  const q = idOrSlug.trim();
  if (!q) {
    toast("请输入项目 ID 或 Slug", "err");
    return;
  }
  if (platformOf(kind) === "curseforge" && !/^\d+$/.test(q)) {
    toast("CurseForge 项目仅支持数字 ID（Slug 直查为 Modrinth 能力）", "err");
    return;
  }
  modrinthState.detail = {
    hit: {
      project_id: q,
      slug: q,
      title: q,
      description: "按 ID / Slug 直查（Modrinth）",
      categories: [],
      display_categories: [],
      icon_url: null,
      downloads: 0,
      author: "",
      date_modified: "",
    },
    versions: [],
    project: null,
    platform: platformOf(kind),
    kind,
  };
  const opened = modrinthState.detail;
  if (opened) await modrinthOpen(opened.hit, kind);
}

function onModrinthProgress(p: DownloadProgress) {
  const pr = modrinthState.progress;
  const tid = activeAddonTaskId ?? "addon-install";
  updateRichTaskFromProgress(tid, p, {
    kind: activeAddonIsModpack ? "import" : "download",
    fallbackLabel: activeAddonIsModpack ? "整合包下载" : "内容下载",
    forceUnit: p.stage === "modpack-download" ? "bytes" : undefined,
    doneText: "安装完成",
    keepRunningOnStage: "modpack-unpack",
  });
  if (p.error) {
    pr.status = { kind: "err", text: p.error };
    pr.visible = false;
    toast(`下载失败：${p.error}`, "err");
    activeAddonTaskId = null;
    activeAddonIsModpack = false;
  } else if (p.stage === "modpack-unpack") {
    /* .mrpack 下载完毕，已交接给 mrpack://progress 管线，沿用同一张任务卡 */
    activeMrpackTaskId = tid;
    pr.visible = false;
  } else if (p.done) {
    pr.percent = 100;
    pr.stage = "完成";
    pr.file = p.file ?? "";
    pr.status = { kind: "ok", text: "安装完成！内容已写入当前作用域目录。" };
    pr.visible = false;
    activeAddonTaskId = null;
    activeAddonIsModpack = false;
  } else {
    pr.status = null;
    pr.percent = Math.max(0, Math.min(100, p.percent || 0));
    pr.stage = STAGE_LABELS[p.stage] ?? p.stage;
    pr.file = p.file ?? "";
  }
  if (p.done || p.error) {
    if (instancesState.selectedId || contentState.list !== null) {
      void refreshContent();
    }
    if (p.done) void refreshInstances();
  }
}

/* 参照实现 DownloadDialog 同款安装计划：目标实例多选 + 勾选依赖，逐目标串行执行 */
export async function addonInstall(plan: AddonInstallPlan): Promise<boolean> {
  const isModpack = plan.kind === "modpack";
  if (!isModpack && plan.targets.length === 0) {
    toast("请至少选择一个安装目标版本", "err");
    return false;
  }
  if (modrinthState.progress.visible) {
    toast("已有内容安装任务，可在右上角任务列表查看", "");
    return false;
  }
  const kindText: Record<string, string> = {
    mod: "模组",
    modpack: "整合包",
    resourcepack: "资源包",
    shaderpack: "光影",
    saves: "存档",
  };
  const displayName =
    (isModpack ? plan.instanceName?.trim() : "") ||
    plan.title?.trim() ||
    modrinthState.detail?.hit.title ||
    plan.projectId;
  const verSuffix = plan.versionName ? ` (${plan.versionName})` : "";
  const taskId = `addon-${plan.kind}-${plan.projectId}-${Date.now()}`;
  activeAddonTaskId = taskId;
  activeAddonIsModpack = isModpack;
  if (isModpack) activeMrpackTaskId = taskId;
  beginRichTask(
    taskId,
    isModpack ? "import" : "download",
    `${kindText[plan.kind] ?? "内容"} · ${displayName}${isModpack ? "" : verSuffix}`,
    "准备中",
  );
  modrinthState.progress = {
    visible: true,
    stage: "准备中",
    percent: 0,
    file: "",
    status: null,
  };
  if (isModpack) {
    try {
      if (plan.platform === "curseforge") {
        await invoke("curseforge_install", {
          projectId: Number(plan.projectId),
          fileId: Number(plan.versionId),
          depFiles: [],
          kind: plan.kind,
          instanceId: null,
        });
      } else {
        await invoke("modrinth_install", {
          versionId: plan.versionId,
          kind: plan.kind,
          instanceId: null,
          depVersionIds: null,
          instanceName: plan.instanceName?.trim() || null,
        });
      }
      return true;
    } catch (e) {
      modrinthState.progress.visible = false;
      toast(String(e), "err");
      return false;
    }
  }
  let ok = true;
  for (const target of plan.targets) {
    try {
      if (isNativePlatform(plan.platform)) {
        await invoke("native_mods_install", {
          source: plan.platform,
          projectId: plan.projectId,
          versionId: plan.versionId,
          kind: plan.kind,
          instanceId: target,
        });
      } else if (plan.platform === "curseforge") {
        await invoke("curseforge_install", {
          projectId: Number(plan.projectId),
          fileId: Number(plan.versionId),
          depFiles: plan.depFiles.map((d) => ({
            projectId: Number(d.projectId),
            fileId: Number(d.fileId),
          })),
          kind: plan.kind,
          instanceId: target,
        });
      } else {
        await invoke("modrinth_install", {
          versionId: plan.versionId,
          kind: plan.kind,
          instanceId: target,
          depVersionIds: plan.depVersionIds.length > 0 ? plan.depVersionIds : null,
          instanceName: null,
        });
      }
      markInstalled(plan.platform, plan.projectId, [target]);
    } catch (e) {
      ok = false;
      modrinthState.progress.visible = false;
      toast(String(e), "err");
      break;
    }
  }
  return ok;
}

/* 快速下载选版（参照实现 QuickDownload 同语义：优先当前游戏版本适配的发布版） */
export function pickQuickVersion(
  versions: ProjectVersion[],
  mcVersion: string,
): ProjectVersion | null {
  if (versions.length === 0) return null;
  const adapted = versions.filter((v) => v.game_versions.includes(mcVersion));
  const pool = adapted.length > 0 ? adapted : versions;
  return pool.find((v) => v.featured) ?? pool[0];
}

/* ---- 镜像源档位（参照实现 settings_launcher_mirror_* 三档：auto/official/mirror） ---- */
export const mirrorState = $state<MirrorSources>({ gameSource: "auto", addonSource: "auto" });
export let mirrorStateLoaded = false;

export async function refreshMirrorSources() {
  try {
    const m = await invoke<MirrorSources>("get_mirror_sources");
    mirrorState.gameSource = m.gameSource ?? "auto";
    mirrorState.addonSource = m.addonSource ?? "auto";
    mirrorStateLoaded = true;
  } catch {
    /* 演示态保持默认 auto */
    mirrorStateLoaded = true;
  }
}

export async function setMirrorSources(game: MirrorSources["gameSource"], addon: MirrorSources["addonSource"]) {
  mirrorState.gameSource = game;
  mirrorState.addonSource = addon;
  try {
    await invoke("set_mirror_sources", { game, addon });
    toast("下载源档位已保存", "ok");
  } catch (e) {
    /* 演示态：仅前端内存生效 */
  }
}

/* ============ 本地整合包导入（.mrpack / .zip） ============ */
export const importState = $state({
  busy: false,
  fileName: "",
  /* 导入管线进度（mrpack://progress 驱动；Modrinth 整合包下载完成后转入本管线） */
  progress: { visible: false, stage: "", percent: 0, file: "", status: null as ProgressStatus },
});

export async function importModpackFile(file: File): Promise<boolean> {
  if (importState.busy) {
    toast("已有导入任务进行中", "err");
    return false;
  }
  importState.busy = true;
  importState.fileName = file.name;
  activeMrpackTaskId = `mrpack-${Date.now()}`;
  beginRichTask(activeMrpackTaskId, "import", `整合包导入 · ${file.name}`, "读取文件");
  try {
    const buf = await file.arrayBuffer();
    // Tauri v2 raw IPC：字节流直传后端（WebView 原生文件选择器 + 系统文件关联双通道）
    await invoke("import_modpack_bytes", new Uint8Array(buf));
    toast(`整合包「${file.name}」已加入右上角任务列表`, "ok");
    return true;
  } catch (e) {
    if (activeMrpackTaskId) {
      updateRichTaskFromProgress(activeMrpackTaskId, {
        stage: "error",
        current: 0,
        total: 0,
        percent: 0,
        file: "",
        done: false,
        error: String(e),
      });
      activeMrpackTaskId = null;
    }
    toast(`整合包导入失败：${String(e)}`, "err");
    return false;
  } finally {
    importState.busy = false;
  }
}

/** 外部「打开方式」投递的整合包自动导入（参照实现/FCL 文件关联同款自动化）。 */
export async function takePendingImport() {
  try {
    const path = await invoke<string | null>("take_pending_import");
    if (!path) return;
    toast("检测到外部整合包，自动导入…", "ok");
    appendLog("quartz", `[quartz] 文件关联导入：${path}`);
    await invoke("import_mrpack", { path });
    await invoke("consume_pending_import", { path });
  } catch {
    /* 桌面端/演示模式无此能力 */
  }
}

/* ============ Java 运行时管理（参照实现 JavaManage / FCL JavaManageDialog 同款） ============ */
export const JAVA_MAJORS = [8, 17, 21, 25] as const;

export const javaState = $state({
  list: null as { major: number; installed: boolean; version: string | null; specAvailable: boolean }[] | null,
});

export async function refreshJavaRuntimes() {
  const out: { major: number; installed: boolean; version: string | null; specAvailable: boolean }[] = [];
  for (const major of JAVA_MAJORS) {
    try {
      const st = await invoke<{ installed: boolean; version: string | null; specAvailable: boolean }>(
        "get_runtime_status",
        { javaMajor: major },
      );
      out.push({ major, ...st });
    } catch {
      out.push({ major, installed: false, version: null, specAvailable: false });
    }
  }
  javaState.list = out;
}

export async function downloadJavaRuntime(major: number) {
  if (runtimeDownloading) {
    toast("已有运行时下载任务", "");
    return;
  }
  appendLog("quartz", `[quartz] 手动下载 Java ${major} 运行时…`);
  showRtProgress();
  try {
    await invoke("download_runtime", { javaMajor: major });
  } catch (e) {
    runtimeDownloading = false;
    rtState.visible = false;
    toast(String(e), "err");
  }
}

/* 本地导入 JRE 包（Pojav 式，v0.2.67）：把 .tar.xz / .zip 放进
   quartz-game/jre-import/（文件 App / adb），按钮扫目录取最新的包；
   也可传入具体路径。iOS 仅 TrollStore 渠道可导入伪签包 —— 缺签报错。 */
export async function importJavaRuntimePack(source?: string) {
  if (runtimeDownloading) {
    toast("已有运行时下载/导入任务", "");
    return;
  }
  appendLog("quartz", `[quartz] 本地导入 JRE 包…`);
  showRtProgress();
  rtState.stage = "解包";
  try {
    const r = await invoke<{ installed: string }>("runtime_import_pack", {
      source: source ?? null,
    });
    appendLog("quartz", `[quartz] JRE 导入完成：${r.installed}`);
  } catch (e) {
    runtimeDownloading = false;
    rtState.visible = false;
    toast(String(e), "err");
  }
}

/* ============ 多人联机（进程内纯 Rust EasyTier 用户态核心） ============
   全平台（iOS / Android / 桌面）统一内置 EasyTier v2.6.4 用户态核心，
   采用 no-tun + smoltcp + proxy_network / port_forward，免下载外部二进制、免 VPN 权限。 */
export type RoomSession = {
  role: "host" | "guest";
  inviteCode: string;
  hostPort: number;
  localPort: number;
  joinAddress: string;
  relayPeer: string;
  relayPeers?: string[];
  networkName: string;
};

export type LanPortProbe = {
  detected: boolean;
  port: number | null;
  source?: "udp-multicast" | "latest.log" | "none";
  motd?: string | null;
  logPath: string | null;
  hint: string;
};

export type MpStatus = {
  coreInstalled: boolean;
  coreVersion: string | null;
  corePath: string;
  running: boolean;
  scanning?: boolean;
  lanBroadcasting?: boolean;
  mcHealth?: "idle" | "waiting" | "healthy" | "lost";
  relayCount?: number;
  pid: number | null;
  peers: number;
  forwarded: boolean;
  session: RoomSession | null;
  error: string | null;
  logTail: string[];
};

export type MpConfig = {
  peer: string;
  networkName: string;
  networkSecret: string;
  hostVip: string;
  gamePort: number;
  localPort: number;
  enableUdp: boolean;
};

/* 联机配置持久化（quartz.mp.v1）：节点/网络名/密码/房主 IP/端口 */
const MP_CFG_KEY = "quartz.mp.v1";
export function loadMpConfig(): MpConfig {
  try {
    const raw = localStorage.getItem(MP_CFG_KEY);
    if (raw) {
      const p = JSON.parse(raw) as Partial<MpConfig>;
      return {
        peer: String(p.peer ?? "tcp://public.easytier.top:11010"),
        networkName: String(p.networkName ?? ""),
        networkSecret: String(p.networkSecret ?? ""),
        hostVip: String(p.hostVip ?? "10.144.144.1"),
        gamePort: Number(p.gamePort ?? 25565) || 25565,
        localPort: Number(p.localPort ?? 25565) || 25565,
        enableUdp: Boolean(p.enableUdp ?? false),
      };
    }
  } catch {
    /* 损坏即回默认 */
  }
  return {
    peer: "tcp://public.easytier.top:11010",
    networkName: "",
    networkSecret: "",
    hostVip: "10.144.144.1",
    gamePort: 25565,
    localPort: 25565,
    enableUdp: false,
  };
}

function saveMpConfig(cfg: MpConfig) {
  try {
    localStorage.setItem(MP_CFG_KEY, JSON.stringify(cfg));
  } catch {
    /* 隐身模式等场景忽略 */
  }
}

export const mpState = $state({
  status: null as MpStatus | null,
  cfg: loadMpConfig(),
  enabled: false,
  busy: false,
  lanProbe: null as LanPortProbe | null,
});

export async function refreshMultiplayer() {
  try {
    mpState.status = await invoke<MpStatus>("multiplayer_status");
    mpState.enabled = mpState.status.running;
  } catch {
    /* 演示外环境缺失时静默 */
  }
}

export async function mpDetectLanPort(): Promise<LanPortProbe | null> {
  mpState.busy = true;
  try {
    const probe = await invoke<LanPortProbe>("multiplayer_detect_lan_port", {
      instanceId: instancesState.selectedId ?? null,
    });
    mpState.lanProbe = probe;
    if (probe.detected && probe.port) {
      toast(`已自动检测到局域网端口 ${probe.port}`, "ok");
    } else {
      toast(probe.hint, "");
    }
    return probe;
  } catch (e) {
    toast(`端口检测失败：${e}`, "err");
    return null;
  } finally {
    mpState.busy = false;
  }
}

export async function mpCreateRoom(port?: number): Promise<RoomSession | null> {
  if (mpState.busy) return null;
  mpState.busy = true;
  try {
    const res = await invoke<{ session: RoomSession; status: MpStatus }>("multiplayer_create_room", {
      port: port ?? mpState.lanProbe?.port ?? null,
      relayPeer: mpState.cfg.peer?.trim() || null,
      instanceId: instancesState.selectedId ?? null,
    });
    mpState.status = res.status;
    mpState.enabled = res.status.running;
    toast(`房间已创建，联机码：${res.session.inviteCode}`, "ok");
    return res.session;
  } catch (e) {
    toast(`创建房间失败：${e}`, "err");
    return null;
  } finally {
    mpState.busy = false;
  }
}

export async function mpStartAutoScan(): Promise<void> {
  if (mpState.busy) return;
  mpState.busy = true;
  try {
    mpState.status = await invoke<MpStatus>("multiplayer_start_auto_scan", {
      relayPeer: mpState.cfg.peer?.trim() || null,
      instanceId: instancesState.selectedId ?? null,
    });
    toast("已开启自动等待开房：请进游戏点击「对局域网开放」，检测到后将自动建房", "ok");
  } catch (e) {
    toast(`开启自动等待失败：${e}`, "err");
  } finally {
    mpState.busy = false;
  }
}

export async function mpCancelAutoScan(): Promise<void> {
  try {
    mpState.status = await invoke<MpStatus>("multiplayer_cancel_auto_scan");
    toast("已取消自动等待开房", "");
  } catch (e) {
    toast(String(e), "err");
  }
}

export async function mpJoinRoom(inviteCode: string, localPort?: number): Promise<RoomSession | null> {
  const code = inviteCode.trim();
  if (!code) {
    toast("请先输入好友分享的联机码（如 QZ-XXXX-XXXX）", "err");
    return null;
  }
  if (mpState.busy) return null;
  mpState.busy = true;
  try {
    const res = await invoke<{ session: RoomSession; status: MpStatus }>("multiplayer_join_room", {
      inviteCode: code,
      localPort: localPort ?? null,
      relayPeer: mpState.cfg.peer?.trim() || null,
    });
    mpState.status = res.status;
    mpState.enabled = res.status.running;
    toast(`已加入房间：打开游戏「多人游戏」列表双击进入，或直连 ${res.session.joinAddress}`, "ok");
    return res.session;
  } catch (e) {
    toast(`加入房间失败：${e}`, "err");
    return null;
  } finally {
    mpState.busy = false;
  }
}

export async function mpLeaveRoom(): Promise<void> {
  if (mpState.busy) return;
  mpState.busy = true;
  try {
    mpState.status = await invoke<MpStatus>("multiplayer_leave_room");
    mpState.enabled = false;
    toast("已退出当前联机房间", "ok");
  } catch (e) {
    toast(String(e), "err");
  } finally {
    mpState.busy = false;
  }
}

export async function mpStart(): Promise<boolean> {
  const cfg = mpState.cfg;
  if (mpState.busy) return false;
  if (!cfg.networkName.trim()) {
    toast("请先填写网络名称（同一网络必一致）", "err");
    return false;
  }
  mpState.busy = true;
  try {
    saveMpConfig(cfg);
    mpState.status = await invoke<MpStatus>("multiplayer_start", { cfg });
    mpState.enabled = mpState.status.running;
    toast(
      mpState.status.running
        ? `联机已启用：游戏内直连 127.0.0.1:${cfg.localPort}`
        : "联机内核启动失败（见状态行）",
      mpState.status.running ? "ok" : "err",
    );
    return mpState.status.running;
  } catch (e) {
    toast(String(e), "err");
    return false;
  } finally {
    mpState.busy = false;
  }
}

export async function mpStop() {
  mpState.enabled = false;
  try {
    await invoke("multiplayer_stop");
    toast("联机已停用", "");
  } catch (e) {
    toast(String(e), "err");
  } finally {
    void refreshMultiplayer();
  }
}

export async function mpToggle(): Promise<void> {
  if (mpState.enabled) {
    await mpStop();
    return;
  }
  await mpStart();
}

/* 联机内核日志尾部（分享排查） */
export async function mpShareLogs() {
  try {
    const lines = await invoke<string[]>("multiplayer_log_tail", { max: 60 });
    const text = lines.join("\n");
    if (!text.trim()) {
      toast("暂无联机日志", "err");
      return;
    }
    await navigator.clipboard?.writeText(text).catch(() => {});
    toast(`联机日志已复制（${lines.length} 行），可粘贴分享排查`, "ok");
  } catch (e) {
    toast(String(e), "err");
  }
}

/* ============ 日志上传分享（参照实现 mclo.gs / FCL logshare 同款） ============ */
export const logUpload = $state({ busy: false, url: null as string | null, error: "" });

/** 一键复制完整排障包（环境 + 最新启动/启动器/引擎/崩溃日志 + 实时控制台）。 */
export async function copyDiagnosticBundle() {
  try {
    const consoleTail = launchState.lines
      .slice(-80)
      .map((l) => l.line)
      .join("\n");
    const text = await invoke<string>("export_diagnostic_bundle", { consoleTail });
    await navigator.clipboard?.writeText(text);
    toast("已复制完整排障日志（直接粘贴发给开发者即可）", "ok");
  } catch (e) {
    toast(`导出排障日志失败：${String(e)}`, "err");
  }
}

/** 一键上传完整排障包到 mclo.gs，并自动复制短链接。 */
export async function uploadDiagnosticBundle() {
  if (IS_DEMO) {
    logUpload.url = "https://api.mclo.gs/1/demo";
    toast("演示模式：真实应用会上传完整排障包到 mclo.gs", "");
    return;
  }
  logUpload.busy = true;
  logUpload.error = "";
  logUpload.url = null;
  try {
    const consoleTail = launchState.lines
      .slice(-80)
      .map((l) => l.line)
      .join("\n");
    const text = await invoke<string>("export_diagnostic_bundle", { consoleTail });
    const body = new URLSearchParams({ content: text });
    const resp = await fetch("https://api.mclo.gs/1/log", {
      method: "POST",
      headers: { "Content-Type": "application/x-www-form-urlencoded" },
      body: body.toString(),
    });
    const data = (await resp.json()) as { success: boolean; url?: string; error?: string };
    if (data.success && data.url) {
      logUpload.url = data.url;
      await navigator.clipboard?.writeText(data.url).catch(() => {});
      toast("排障日志已上传，短链接已复制到剪贴板", "ok");
    } else {
      throw new Error(data.error ?? "上传失败");
    }
  } catch (e) {
    logUpload.error = String(e);
    toast(`上传失败：${String(e)}`, "err");
  } finally {
    logUpload.busy = false;
  }
}

export async function uploadLogTail(name: string) {
  if (!name) {
    toast("暂无日志", "err");
    return;
  }
  if (IS_DEMO) {
    logUpload.url = "https://api.mclo.gs/1/demo";
    toast("演示模式：真实 APK 中会把日志上传 mclo.gs 生成分享链接", "");
    return;
  }
  logUpload.busy = true;
  logUpload.error = "";
  logUpload.url = null;
  try {
    const text = await invoke<string>("read_log_tail", { name });
    const body = new URLSearchParams({ content: text });
    const resp = await fetch("https://api.mclo.gs/1/log", {
      method: "POST",
      headers: { "Content-Type": "application/x-www-form-urlencoded" },
      body: body.toString(),
    });
    const data = (await resp.json()) as { success: boolean; url?: string; error?: string };
    if (data.success && data.url) {
      logUpload.url = data.url;
      await navigator.clipboard?.writeText(data.url).catch(() => {});
      toast("已上传 mclo.gs，链接已复制", "ok");
    } else {
      throw new Error(data.error ?? "上传失败");
    }
  } catch (e) {
    logUpload.error = String(e);
    toast(`日志上传失败：${String(e)}`, "err");
  } finally {
    logUpload.busy = false;
  }
}

/* ============ 实例扩展操作（重命名 / 复制） ============ */
export async function renameInstance(id: string, name: string) {
  if (!name.trim()) {
    toast("名称不能为空", "err");
    return;
  }
  try {
    await invoke("rename_instance_cmd", { id, name: name.trim() });
    toast("实例已重命名", "ok");
    await refreshInstances();
  } catch (e) {
    toast(String(e), "err");
  }
}

export async function duplicateInstance(id: string) {
  try {
    const newId = await invoke<string>("duplicate_instance_cmd", { id });
    toast(`实例已复制为 ${newId}`, "ok");
    await refreshInstances();
  } catch (e) {
    toast(String(e), "err");
  }
}

export async function toggleContent(name: string) {
  try {
    const newName = await invoke<string>("toggle_content_cmd", {
      kind: contentState.kind,
      name,
      instanceId: instancesState.selectedId,
    });
    toast(newName.endsWith(".disabled") ? "已禁用（文件保留）" : "已启用", "ok");
    await refreshContent();
  } catch (e) {
    toast(String(e), "err");
  }
}

/* ============ 实例内存/渲染器按实例覆盖（FCL VersionSetting 同款） ============ */
export async function setInstanceMemory(id: string, mb: number) {
  try {
    await invoke("set_instance_memory", { id, memoryMb: mb });
    toast(mb === 0 ? "已恢复跟随全局内存" : `实例内存已单独指定为 ${mb} MB`, "ok");
    await refreshInstances();
  } catch (e) {
    toast(String(e), "err");
  }
}

export async function setInstanceRenderer(id: string, renderer: string | null) {
  try {
    await invoke("set_instance_renderer", { id, renderer });
    toast(renderer ? "实例渲染层已覆盖" : "已恢复跟随全局", "ok");
    await refreshInstances();
  } catch (e) {
    toast(String(e), "err");
  }
}


/* ============ 全局二次确认弹窗 ============ */
export interface ConfirmOptions {
  title: string;
  message: string;
  detail?: string;
  confirmLabel?: string;
  cancelLabel?: string;
  danger?: boolean;
}

export const confirmState = $state<{
  open: boolean;
  title: string;
  message: string;
  detail: string;
  confirmLabel: string;
  cancelLabel: string;
  danger: boolean;
}>({
  open: false,
  title: "",
  message: "",
  detail: "",
  confirmLabel: "确认删除",
  cancelLabel: "取消",
  danger: true,
});

let confirmResolver: ((ok: boolean) => void) | null = null;

export function confirmAction(opts: ConfirmOptions): Promise<boolean> {
  if (confirmResolver) {
    confirmResolver(false);
    confirmResolver = null;
  }
  confirmState.title = opts.title;
  confirmState.message = opts.message;
  confirmState.detail = opts.detail ?? "";
  confirmState.confirmLabel = opts.confirmLabel ?? (opts.danger === false ? "确定" : "确认删除");
  confirmState.cancelLabel = opts.cancelLabel ?? "取消";
  confirmState.danger = opts.danger ?? true;
  confirmState.open = true;
  return new Promise<boolean>((resolve) => {
    confirmResolver = resolve;
  });
}

export function resolveConfirm(ok: boolean) {
  confirmState.open = false;
  const r = confirmResolver;
  confirmResolver = null;
  if (r) r(ok);
}

/* ============ Boot ============ */
export async function boot() {
  void refreshMirrorSources();
  await initEvents();
  void refreshStorageOnly();
  await refreshPermission();
  try {
    const acc = await invoke<Account | null>("get_account");
    if (acc && acc.username) {
      session.account = acc;
    }
  } catch {
    /* 未登录也直接进启动器；账户页可随时添加离线/微软账号 */
  }
  enterApp();
}
