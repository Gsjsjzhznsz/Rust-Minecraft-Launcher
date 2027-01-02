/* 演示态模拟后端：无 Tauri 环境（浏览器 dev / GitHub Pages demo 构建）时注入
   __TAURI_INTERNALS__，并内置事件总线 + 全流程模拟器（下载进度 / 启动日志 /
   微软设备码登录等），让整个 UI 在纯网页里可完整"演示"。
   内容生态与版本清单走真 API 直连（Modrinth v2 + Mojang piston-meta 均开放
   CORS，与 参照实现 同款数据源：真搜索/真图标/真完整描述与截图）；离线或接口
   不可达时回退内置演示目录，保证演示站离线也不白屏。
   APK 生产构建中 DEV === false 且 VITE_DEMO 未设，调用点被 dead-code 消除，
   本模块不会进入 APK。 */

type Cmd = (args: Record<string, unknown> | undefined) => unknown;

/* 真实构建版本（vite.config define 注入，与 tauri.conf.json 同源）：
   演示页版本角标随构建同步，iPad/网页预览可分辨新旧构建 */
declare const __APP_VERSION__: string | undefined;

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
const now = Date.now();

/* ============ 真 API 直连（Modrinth v2 / Mojang piston-meta，均开放 CORS） ============ */
const MR_API = "https://api.modrinth.com/v2";
const MR_TIMEOUT = 9000;

async function netFetch(url: string): Promise<Response> {
  const ctrl = new AbortController();
  const t = setTimeout(() => ctrl.abort(), MR_TIMEOUT);
  try {
    return await fetch(url, { signal: ctrl.signal });
  } finally {
    clearTimeout(t);
  }
}

/** 真数据优先：在线/未超时返回真结果，任何异常返回 null（调用方回退内置目录） */
async function tryReal<T>(fn: () => Promise<T>): Promise<T | null> {
  try {
    return await fn();
  } catch {
    return null;
  }
}

/** Modrinth 搜索（facets 语义与核心 modrinth::build_facets 完全一致） */
async function mrSearch(a: Record<string, unknown> | undefined): Promise<unknown> {
  const kind = String(a?.projectType ?? "mod");
  const loaders = (a?.loaders as string[] | undefined) ?? [];
  const gvs = (a?.gameVersions as string[] | undefined) ?? [];
  const cats = (a?.categories as string[] | undefined) ?? [];
  const facets: string[][] = [[`project_type:${kind}`]];
  if (loaders.length) facets.push(loaders.map((l) => `loaders:${l}`));
  if (gvs.length) facets.push(gvs.map((v) => `game_versions:${v}`));
  if (cats.length) facets.push(cats.map((c) => `categories:${c}`));
  const params = new URLSearchParams({
    query: String(a?.query ?? ""),
    limit: String(Number(a?.limit ?? 50)),
    index: String(a?.index ?? "relevance"),
  });
  params.set("facets", JSON.stringify(facets));
  const r = await netFetch(`${MR_API}/search?${params.toString()}`);
  if (!r.ok) throw new Error(`modrinth ${r.status}`);
  return await r.json();
}

/** Modrinth 项目版本列表（客户端过滤，语义与核心 modrinth::versions 一致） */
async function mrVersions(pid: string, loaders: string[], gvs: string[]): Promise<unknown[]> {
  const r = await netFetch(`${MR_API}/project/${encodeURIComponent(pid)}/version`);
  if (!r.ok) throw new Error(`modrinth ${r.status}`);
  let list = (await r.json()) as Array<Record<string, unknown>>;
  if (loaders.length) list = list.filter((v) => ((v.loaders as string[]) ?? []).some((l) => loaders.includes(l)));
  if (gvs.length) list = list.filter((v) => ((v.game_versions as string[]) ?? []).some((g) => gvs.includes(g)));
  return list;
}

/** Modrinth 项目完整详情（完整描述 body + 截图 gallery，参照实现 详情页同款） */
async function mrProject(pid: string): Promise<unknown> {
  const r = await netFetch(`${MR_API}/project/${encodeURIComponent(pid)}`);
  if (!r.ok) throw new Error(`modrinth ${r.status}`);
  const j = (await r.json()) as Record<string, unknown>;
  const gallery = ((j.gallery as Array<Record<string, unknown>>) ?? []).map((g) => ({
    url: String(g.url ?? ""),
    title: (g.title as string | null) ?? null,
    description: (g.description as string | null) ?? null,
  }));
  return {
    project_id: j.project_id,
    slug: j.slug,
    title: j.title,
    description: j.description ?? "",
    body: j.body ?? "",
    icon_url: j.icon_url ?? null,
    gallery,
    downloads: j.downloads ?? 0,
  };
}

/* ============ 可变演示状态（让操作"记住"结果） ============ */

let accounts: { kind: string; username: string; uuid: string; selected: boolean }[] = [
  { kind: "offline", username: "Steve", uuid: "5c1c1e9a4b0f9d2e8a7b6c5d4e3f1111", selected: true },
  { kind: "offline", username: "Alex", uuid: "a41d2f3b8c9e7d6a5b4c3d2e1f0a2222", selected: false },
];

const installed: string[] = ["1.20.4", "1.16.5"];

interface DemoInstance {
  id: string;
  name: string;
  mcVersion: string;
  loaderDesc: string;
  javaMajor: number;
  memoryMb: number;
  renderer: string;
  createdAt: string;
  selected: boolean;
}

let instances: DemoInstance[] = [
  {
    id: "survival-pack",
    name: "生存服整合",
    mcVersion: "1.20.4",
    loaderDesc: "Fabric 0.15.11",
    javaMajor: 17,
    memoryMb: 2048,
    renderer: "zink",
    createdAt: "2025-11-01",
    selected: true,
  },
  {
    id: "vanilla-112",
    name: "原版怀旧 1.12.2",
    mcVersion: "1.12.2",
    loaderDesc: "原版",
    javaMajor: 8,
    memoryMb: 1024,
    renderer: "zink",
    createdAt: "2025-11-10",
    selected: false,
  },
];

const demoVersionIsolation: Record<string, "global" | "on" | "off"> = {};
const settings = {
  extraJvmArgs: ["-XX:+UseG1GC"] as string[],
  azureClientId: null as string | null,
  selectedInstance: "survival-pack" as string | null,
  versionIsolation: false,
};
let memoryMb = 2048;
let autoMemory = true;

interface DemoRenderer {
  id: string;
  name: string;
  note: string;
  eglLib: string;
  glLib: string;
  sizeHint: string;
  specAvailable: boolean;
  installed: boolean;
  active: boolean;
}

let renderers: DemoRenderer[] = [
  { id: "zink", name: "Zink (Vulkan)", note: "GL4.6→Vulkan，1.17+/Sodium/光影推荐档", eglLib: "", glLib: "", sizeHint: "约 45MB", specAvailable: true, installed: true, active: true },
  { id: "angle-vk", name: "ANGLE (Vulkan)", note: "GL ES→Vulkan，兼容档", eglLib: "", glLib: "", sizeHint: "约 30MB", specAvailable: true, installed: false, active: false },
  { id: "softgl", name: "软渲染", note: "无 GPU 兜底，性能低", eglLib: "", glLib: "", sizeHint: "约 12MB", specAvailable: false, installed: false, active: false },
];

let authlibInstalled = false;
let gameRunning = false;
/* 联机内核模拟态（demo 走查用） */
let mpRunning = false;
let mpSession: Record<string, unknown> | null = null;
let mockGameSource = "auto";
let mockAddonSource = "auto";

/* ============ Modrinth 演示数据集 ============ */

interface DemoHit {
  project_id: string;
  slug: string;
  title: string;
  description: string;
  categories: string[];
  display_categories: string[];
  icon_url: string | null;
  downloads: number;
  author: string;
  date_modified: string;
}

const modrinthCatalog: Record<string, DemoHit[]> = {
  mod: [
    { project_id: "AABBCCDD", slug: "sodium", title: "Sodium", description: "现代化渲染优化，大幅提升帧率", categories: ["optimization", "performance"], display_categories: ["optimization"], icon_url: null, downloads: 4_800_000, author: "jaskarth", date_modified: "2025-11-20" },
    { project_id: "DDEEFF00", slug: "lithium", title: "Lithium", description: "游戏逻辑与通用优化", categories: ["optimization"], display_categories: ["optimization"], icon_url: null, downloads: 2_100_000, author: "jellysquid3", date_modified: "2025-10-12" },
    { project_id: "11223344", slug: "jei", title: "JEI", description: "物品管理器：合成表 / 用途查询", categories: ["utility"], display_categories: ["utility"], icon_url: null, downloads: 3_200_000, author: "mezz", date_modified: "2025-11-01" },
    { project_id: "55667788", slug: "fabric-api", title: "Fabric API", description: "Fabric 模组前置库（多数模组依赖）", categories: ["library"], display_categories: ["library"], icon_url: null, downloads: 9_900_000, author: "FabricMC", date_modified: "2025-11-25" },
  ],
  resourcepack: [
    { project_id: "RP000001", slug: "faithful-32x", title: "Faithful 32x", description: "经典高清材质包", categories: ["vanilla-like"], display_categories: ["vanilla-like"], icon_url: null, downloads: 1_400_000, author: "FaithfulTeam", date_modified: "2025-09-30" },
  ],
  shaderpack: [
    { project_id: "SP000001", slug: "complementary", title: "Complementary Shaders", description: "高质量光照与天空（需 Zink/ANGLE）", categories: ["semi-realistic"], display_categories: ["semi-realistic"], icon_url: null, downloads: 3_800_000, author: "EminGT", date_modified: "2025-11-15" },
  ],
  modpack: [
    { project_id: "MP000001", slug: "prominence", title: "Prominence II RPG", description: "RPG 探索整合包（Fabric）", categories: ["adventure", "rpg"], display_categories: ["adventure"], icon_url: null, downloads: 890_000, author: "prominence", date_modified: "2025-11-18" },
    { project_id: "MP000002", slug: "simply-optimized", title: "Simply Optimized", description: "纯优化向轻量整合（性能拉满零冗余）", categories: ["optimization"], display_categories: ["optimization"], icon_url: null, downloads: 1_100_000, author: "RaptorClaws", date_modified: "2025-10-28" },
  ],
};

function modrinthVersionsFor(projectId: string): Record<string, unknown>[] {
  const hit = Object.values(modrinthCatalog).flat().find((h) => h.project_id === projectId);
  const num = hit?.downloads ?? 0;
  return [
    {
      id: `${projectId}-v2`,
      name: hit?.title ?? projectId,
      version_number: "2.1.0",
      changelog: "性能优化与兼容性修复",
      game_versions: ["1.20.4", "1.20.1"],
      loaders: ["fabric"],
      date_published: "2025-11-20",
      featured: true,
      downloads: num,
      files: [{ url: "", filename: `${hit?.slug ?? "mod"}-2.1.0.jar`, primary: true, size: 1_024_000, hashes: {} }],
      dependencies: [{ version_id: "55667788-v2", project_id: "55667788", file_name: null, dependency_type: projectId === "AABBCCDD" ? "required" : "optional" }],
    },
    {
      id: `${projectId}-v1`,
      name: hit?.title ?? projectId,
      version_number: "2.0.2",
      changelog: "稳定版",
      game_versions: ["1.20.4"],
      loaders: ["fabric"],
      date_published: "2025-10-01",
      featured: false,
      downloads: Math.floor(num / 3),
      files: [{ url: "", filename: `${hit?.slug ?? "mod"}-2.0.2.jar`, primary: true, size: 986_000, hashes: {} }],
      dependencies: [],
    },
  ];
}

/* ============ CurseForge 演示数据集（参照实现 双平台同款：MCIM 通道语义） ============ */

interface CfDemoProject {
  id: number;
  name: string;
  summary: string;
  slug: string;
  logo: { url: string } | null;
  downloadCount: number;
  authors: { name: string }[];
  categories: { id: number; name: string }[];
  classId: number;
}

const cfCatalog: Record<string, CfDemoProject[]> = {
  mod: [
    { id: 238222, name: "Just Enough Items (JEI)", summary: "物品与合成表查看器（CurseForge 版）", slug: "just-enough-items-jei", logo: null, downloadCount: 320_000_000, authors: [{ name: "mezz" }], categories: [{ id: 423, name: "Information" }, { id: 435, name: "Social" }], classId: 6 },
    { id: 306612, name: "Flywheel", summary: "实例渲染引擎优化（Create 前置）", slug: "flywheel", logo: null, downloadCount: 96_000_000, authors: [{ name: "Jojo" }], categories: [{ id: 412, name: "Technology" }], classId: 6 },
    { id: 348521, name: "Create", summary: "机械动力：旋转动能自动化", slug: "create", logo: null, downloadCount: 78_000_000, authors: [{ name: "simibubi" }], categories: [{ id: 412, name: "Technology" }, { id: 415, name: "Item/Fluid/Energy/Transport" }], classId: 6 },
    { id: 361579, name: "JourneyMap", summary: "实时地图与路径点", slug: "journeymap", logo: null, downloadCount: 210_000_000, authors: [{ name: "techbrew" }], categories: [{ id: 423, name: "Information" }], classId: 6 },
  ],
  modpack: [
    { id: 484919, name: "All the Mods 9", summary: "大杂烩整合包 ATM9（Forge）", slug: "all-the-mods-9", logo: null, downloadCount: 12_000_000, authors: [{ name: "ATM Team" }], categories: [{ id: 4479, name: "Kitchen Sink" }], classId: 4471 },
    { id: 404176, name: "Prominence II RPG", summary: "RPG 探索整合包（Fabric，CurseForge 镜像）", slug: "prominence-2-rpg", logo: null, downloadCount: 3_400_000, authors: [{ name: "prominence" }], categories: [{ id: 4483, name: "Adventure" }], classId: 4471 },
  ],
  resourcepack: [
    { id: 663870, name: "Stay True", summary: "原版风格材质包（保留原版味道的补全）", slug: "stay-true", logo: null, downloadCount: 28_000_000, authors: [{ name: "MoonWorks" }], categories: [{ id: 65742, name: "Vanilla-like" }], classId: 12 },
  ],
  shaderpack: [
    { id: 640903, name: "BSL Shaders", summary: "经典画质光影（Optifine/Iris 双支持）", slug: "bsl-shaders", logo: null, downloadCount: 42_000_000, authors: [{ name: " Capt Tatsu" }], categories: [{ id: 6554, name: "Fantasy" }], classId: 6552 },
  ],
  saves: [
    { id: 512345, name: "SkyBlock 岛屿生存", summary: "经典空岛生存地图（CurseForge worlds）", slug: "skyblock-island", logo: null, downloadCount: 8_900_000, authors: [{ name: "NoobCraft" }], categories: [{ id: 248, name: "Survival" }], classId: 17 },
    { id: 516782, name: "Parkour Spiral 2", summary: "螺旋跑酷地图", slug: "parkour-spiral-2", logo: null, downloadCount: 5_600_000, authors: [{ name: "H-team" }], categories: [{ id: 251, name: "Parkour" }], classId: 17 },
    { id: 523901, name: "上古地牢探险", summary: "解密向冒险地图（含剧情）", slug: "ancient-dungeon", logo: null, downloadCount: 2_100_000, authors: [{ name: "DungeonCrafter" }], categories: [{ id: 253, name: "Adventure" }], classId: 17 },
  ],
};

function cfVersionsFor(project: CfDemoProject): Record<string, unknown>[] {
  return [
    {
      id: project.id * 10 + 1,
      displayName: `${project.name} 1.20.1-r1`,
      fileName: `${project.slug}-1.20.1-r1.zip`.replace(/\.zip$/, project.classId === 6 ? ".jar" : ".zip"),
      fileDate: "2025-11-20T10:00:00Z",
      fileLength: 1_824_000,
      downloadUrl: "",
      releaseType: 1,
      gameVersions: ["1.20.1", "Fabric", project.classId === 6552 ? "Iris" : "Forge"].slice(0, project.classId === 4471 ? 2 : 3),
      dependencies: project.classId === 6 && project.id === 348521 ? [{ modId: 306612, relationType: 3 }] : [],
      isAlternate: false,
    },
    {
      id: project.id * 10 + 2,
      displayName: `${project.name} 1.20.4-r1`,
      fileName: `${project.slug}-1.20.4-r1.${project.classId === 6 ? "jar" : "zip"}`,
      fileDate: "2025-10-08T10:00:00Z",
      fileLength: 1_512_000,
      downloadUrl: "",
      releaseType: 1,
      gameVersions: ["1.20.4", "Fabric"],
      dependencies: [],
      isAlternate: false,
    },
  ];
}

/* 演示内容库（安装/导入后追加，联动内容管理页） */
const demoContent: Record<string, { name: string; kind: string; sizeBytes: number; isDir: boolean; modifiedAt: number; disabled: boolean }[]> = {
  mods: [{ name: "sodium-0.6.0.jar", kind: "mods", sizeBytes: 1_024_000, isDir: false, modifiedAt: Math.floor(now / 1000) - 86400, disabled: false }],
  resourcepacks: [{ name: "faithful-32x.zip", kind: "resourcepacks", sizeBytes: 21_000_000, isDir: false, modifiedAt: Math.floor(now / 1000) - 172800, disabled: false }],
  shaderpacks: [{ name: "complementary-v5.zip", kind: "shaderpacks", sizeBytes: 4_600_000, isDir: false, modifiedAt: Math.floor(now / 1000) - 7200, disabled: false }],
  saves: [{ name: "新世界", kind: "saves", sizeBytes: 88_000_000, isDir: true, modifiedAt: Math.floor(now / 1000) - 3600, disabled: false }],
  screenshots: [{ name: "2025-11-24_12.00.png", kind: "screenshots", sizeBytes: 2_400_000, isDir: false, modifiedAt: Math.floor(now / 1000) - 600, disabled: false }],
};

/* ============ 事件总线（模拟 Rust 侧 emit） ============ */

const callbacks = new Map<number, (ev: { event: string; id: number; payload: unknown }) => void>();
const listeners = new Map<number, { event: string; cbId: number }>();
let cbSeq = 0;
let listenerSeq = 0;
let eventSeq = 0;

function emitEvent(event: string, payload: unknown) {
  for (const l of listeners.values()) {
    if (l.event !== event) continue;
    const cb = callbacks.get(l.cbId);
    if (cb) cb({ event, id: ++eventSeq, payload });
  }
}

/* ============ 进度模拟器 ============ */

interface SimStage {
  stage: string;
  weight: number;
  file?: string;
}

async function simProgress(channel: string, stages: SimStage[], totalMs: number, onDone?: () => void) {
  const totalWeight = stages.reduce((s, x) => s + x.weight, 0);
  let acc = 0;
  const stepMs = Math.max(70, Math.floor(totalMs / (stages.length * 8)));
  for (const st of stages) {
    for (let i = 1; i <= 8; i++) {
      await sleep(stepMs);
      acc += st.weight / 8;
      const percent = Math.min(99, Math.round((acc / totalWeight) * 100));
      emitEvent(channel, { stage: st.stage, current: percent, total: 100, percent, file: st.file ?? "", done: false });
    }
  }
  onDone?.();
  emitEvent(channel, { stage: "done", current: 100, total: 100, percent: 100, file: "", done: true });
}

/* ============ 启动模拟 ============ */

async function simulateLaunch(versionId: string, playerName: string) {
  gameRunning = true;
  const lines: [string, string][] = [
    ["quartz", `[quartz] LaunchPlan 装配完成（Java 17 / Zink (Vulkan) / ${memoryMb}MB）`],
    ["main", "[12:00:01] [main/INFO]: Environment: Environment[name=client, session=...]"],
    ["main", `[12:00:01] [main/INFO]: Setting user: ${playerName}`],
    ["Render thread", "[12:00:02] [Render thread/INFO]: Backend library: LWJGL version 3.3.3-snapshot"],
    ["Render thread", "[12:00:03] [Render thread/INFO]: Reloading ResourceManager: vanilla"],
    ["Render thread", "[12:00:04] [Render thread/INFO]: Opened resource pack: vanilla"],
    ["Render thread", "[12:00:05] [Render thread/INFO]: Sound engine started"],
    ["Render thread", "[12:00:06] [Render thread/INFO]: Created: 1024x512x4 minecraft:textures/atlas/blocks.png-atlas"],
  ];
  for (const [source, line] of lines) {
    emitEvent("launch://log", { source, line });
    await sleep(650);
  }
  await sleep(3000);
  gameRunning = false;
  emitEvent("launch://exit", { code: 0, version: versionId, logTail: null });
}

/* ============ 版本清单（静态演示数据） ============ */

function makeVersions(): { id: string; type: string; url: string }[] {
  const out: { id: string; type: string; url: string }[] = [];
  for (let i = 0; i < 4; i++) out.push({ id: `1.21.${4 - i}`, type: "release", url: "" });
  out.push({ id: "24w14a", type: "snapshot", url: "" });
  out.push({ id: "24w13b", type: "snapshot", url: "" });
  for (const v of ["1.20.4", "1.20.1", "1.19.4", "1.18.2", "1.16.5", "1.12.2", "1.8.9"]) {
    out.push({ id: v, type: "release", url: "" });
  }
  out.push({ id: "b1.7.3", type: "old_beta", url: "" });
  out.push({ id: "a1.2.6", type: "old_alpha", url: "" });
  return out;
}

/* ============ 命令表 ============ */

const commands: Record<string, Cmd> = {
  /* --- 账户 --- */
  get_account: () => accounts.find((a) => a.selected) ?? null,
  list_accounts: () => accounts,
  offline_login: (a) => {
    const name = String(a?.name ?? "Player");
    accounts = [{ kind: "offline", username: name, uuid: "11112222333344445555666677778888", selected: true }];
    return accounts[0];
  },
  select_account: (a) => {
    const name = a?.username;
    for (const acc of accounts) acc.selected = acc.username === name;
    return null;
  },
  remove_account: (a) => {
    accounts = accounts.filter((x) => x.username !== a?.username);
    if (accounts.length && !accounts.some((x) => x.selected)) accounts[0].selected = true;
    return null;
  },
  open_external_url: () => null,
  ms_login: () => {
    void (async () => {
      await sleep(500);
      emitEvent("ms://prompt", {
        userCode: "QUARTZ-DEMO",
        verificationUri: "https://www.microsoft.com/link",
        message: "演示模式：不会真实登录 Microsoft 账号，稍后自动完成",
      });
      await sleep(2600);
      const acc = { kind: "microsoft", username: "DemoPlayer", uuid: "d3m0d3m0d3m0d3m0d3m0d3m0d3m0d3m0", selected: true };
      accounts = [{ ...acc }, ...accounts.map((x) => ({ ...x, selected: false }))];
      emitEvent("ms://result", { ok: true, account: acc });
    })();
    return null;
  },
  authlib_login: (a) => {
    const acc = { kind: "authlib", username: String(a?.username ?? "Player"), uuid: "a7b1c2d3e4f5a6b7c8d9e0f1a2b3c4d5", selected: true };
    accounts = [{ ...acc }, ...accounts.map((x) => ({ ...x, selected: false }))];
    return acc;
  },
  download_authlib: () => {
    void (async () => {
      await sleep(1300);
      authlibInstalled = true;
      emitEvent("authlib://progress", { done: true, version: "3.2.38-demo" });
    })();
    return null;
  },
  authlib_status: () => ({ installed: authlibInstalled, version: authlibInstalled ? "3.2.38-demo" : null }),

  /* --- 版本与下载 --- */
  /* 官方 version_manifest_v2（release/snapshot/old_beta/old_alpha 与 UI 过滤一致），离线回退内置清单 */
  list_versions: async () => {
    const real = await tryReal(async () => {
      const r = await netFetch("https://piston-meta.mojang.com/mc/game/version_manifest_v2.json");
      if (!r.ok) throw new Error(`piston-meta ${r.status}`);
      const j = (await r.json()) as { versions: { id: string; type: string; url: string }[] };
      return j.versions.map((v) => ({ id: v.id, type: v.type, url: v.url }));
    });
    return real ?? makeVersions();
  },
  list_installed_versions: () => [...installed],
  download_game: (a) => {
    const versionId = String(a?.versionId ?? "1.21.4");
    void simProgress(
      "download://progress",
      [
        { stage: "manifest", weight: 6, file: "version_manifest_v2.json" },
        { stage: "version-json", weight: 6, file: `${versionId}.json` },
        { stage: "client", weight: 34, file: `${versionId}.jar` },
        { stage: "libraries", weight: 22, file: "libraries（共 61 个）" },
        { stage: "asset-index", weight: 4, file: "indexes/5.json" },
        { stage: "assets", weight: 28, file: "objects（共 3932 个）" },
      ],
      6500,
      () => {
        if (!installed.includes(versionId)) installed.push(versionId);
      },
    );
    return null;
  },
  repair_assets: (a) => {
    const versionId = String(a?.versionId ?? "");
    void simProgress(
      "download://progress",
      [
        { stage: "asset-index", weight: 20, file: "indexes/5.json" },
        { stage: "assets", weight: 80, file: "objects（校验缺漏 12 个）" },
      ],
      3200,
    );
    void versionId;
    return null;
  },
  assets_status: () => ({ indexPresent: true, indexId: "5", total: 3932, missing: 0, missingBytes: 0 }),

  /* --- 实例 --- */
  list_instances: () => instances,
  select_instance: (a) => {
    const id = a?.id ?? null;
    settings.selectedInstance = id as string | null;
    for (const inst of instances) inst.selected = inst.id === id;
    return null;
  },
  create_instance_cmd: (a) => {
    const id = String(a?.id ?? `inst-${Math.floor(Math.random() * 1e6)}`);
    instances.push({
      id,
      name: String(a?.name ?? "新实例"),
      mcVersion: String(a?.mcVersion ?? "1.20.4"),
      loaderDesc: a?.loaderDesc ? String(a.loaderDesc) : "原版",
      javaMajor: Number(a?.javaMajor ?? 17),
      memoryMb: Number(a?.memoryMb ?? memoryMb),
      renderer: "zink",
      createdAt: new Date().toISOString().slice(0, 10),
      selected: false,
    });
    return null;
  },
  delete_instance_cmd: (a) => {
    instances = instances.filter((x) => x.id !== a?.id);
    if (settings.selectedInstance === a?.id) settings.selectedInstance = instances[0]?.id ?? null;
    return null;
  },
  install_loader_cmd: (a) => {
    const mc = String(a?.mc ?? "");
    const loader = String(a?.loader ?? "fabric");
    const loaderVersion = String(a?.loaderVersion ?? "");
    const installerMode = a?.installerMode === "jvm" ? "官方 JVM 安装器" : "纯 Rust 免 JIT 安装器";
    const artifact = `${mc}-${loader}-${loaderVersion}`;
    void simProgress(
      "loader://progress",
      [
        { stage: "loader-inject", weight: 30, file: `${loader} · ${installerMode}` },
        { stage: "libraries", weight: 50, file: `${loader}-libraries（共 24 个）` },
        { stage: "profile", weight: 20, file: artifact },
      ],
      4200,
      () => {
        if (!installed.includes(artifact)) installed.push(artifact);
        for (const inst of instances) if (inst.mcVersion === mc) inst.loaderDesc = `${loader} ${loaderVersion}`;
      },
    );
    return null;
  },
  list_loader_versions: () => [
    { version: "0.15.11", stable: true },
    { version: "0.15.10", stable: true },
    { version: "0.16.0-beta.1", stable: false },
  ],

  /* --- 实例扩展操作（对标 参照实现/FCL） --- */
  get_version_isolation_cmd: (a) => {
    const versionId = String(a?.versionId ?? "");
    const mode = (demoVersionIsolation[versionId] ?? "global") as "global" | "on" | "off";
    const effective = mode === "on" ? true : mode === "off" ? false : Boolean(settings.versionIsolation);
    return {
      versionId,
      mode,
      effective,
      detectedExternal: null,
      gameDir: effective ? `.minecraft/versions/${versionId}` : ".minecraft",
    };
  },
  set_version_isolation_cmd: (a) => {
    const versionId = String(a?.versionId ?? "");
    const mode = String(a?.mode ?? "global") as "global" | "on" | "off";
    demoVersionIsolation[versionId] = mode;
    const effective = mode === "on" ? true : mode === "off" ? false : Boolean(settings.versionIsolation);
    return {
      versionId,
      mode,
      effective,
      detectedExternal: null,
      gameDir: effective ? `.minecraft/versions/${versionId}` : ".minecraft",
    };
  },
  rename_instance_cmd: (a) => {
    const inst = instances.find((x) => x.id === a?.id);
    if (inst) inst.name = String(a?.name ?? inst.name);
    return null;
  },
  duplicate_instance_cmd: (a) => {
    const src = instances.find((x) => x.id === a?.id);
    if (!src) throw new Error("mock: 实例不存在");
    const newId = `${src.id}-copy-${Math.floor(Math.random() * 1e6)}`;
    instances.push({ ...src, id: newId, name: `${src.name} 副本`, selected: false, createdAt: new Date().toISOString().slice(0, 10) });
    return newId;
  },
  set_instance_memory: (a) => {
    const inst = instances.find((x) => x.id === a?.id);
    if (inst) inst.memoryMb = Number(a?.memoryMb ?? inst.memoryMb);
    return null;
  },
  set_instance_renderer: (a) => {
    const inst = instances.find((x) => x.id === a?.id);
    if (inst) inst.renderer = (a?.renderer as string | null) ?? "zink";
    return null;
  },

  /* --- Modrinth 内容生态（真 API 直连，离线回退内置目录） --- */
  modrinth_search: async (a) => {
    const real = await tryReal(() => mrSearch(a));
    if (real) return real;
    const kind = String(a?.projectType ?? "mod");
    const query = String(a?.query ?? "").toLowerCase();
    let hits = modrinthCatalog[kind] ?? [];
    if (query) hits = hits.filter((h) => h.title.toLowerCase().includes(query) || h.description.toLowerCase().includes(query));
    const loaders = (a?.loaders as string[] | undefined) ?? [];
    if (kind === "mod" && loaders.length && !loaders.includes("fabric")) hits = [];
    const cats = (a?.categories as string[] | undefined) ?? [];
    if (cats.length) hits = hits.filter((h) => cats.some((c) => (h.display_categories ?? []).includes(c)));
    return { hits, total_hits: hits.length };
  },
  modrinth_versions: async (a) => {
    const pid = String(a?.projectId ?? "");
    const loaders = (a?.loaders as string[] | undefined) ?? [];
    const gvs = (a?.gameVersions as string[] | undefined) ?? [];
    const real = await tryReal(() => mrVersions(pid, loaders, gvs));
    if (real) return real;
    // 按 ID/Slug 直查：slug 命中目录时映射到 project_id（Modrinth API 两者皆收）
    const hit = Object.values(modrinthCatalog).flat().find((h) => h.slug === pid || h.project_id === pid);
    return modrinthVersionsFor(hit?.project_id ?? pid);
  },
  modrinth_project: async (a) => {
    const pid = String(a?.project ?? "");
    const real = await tryReal(() => mrProject(pid));
    if (real) return real;
    const hit = Object.values(modrinthCatalog).flat().find((h) => h.slug === pid || h.project_id === pid);
    if (!hit) throw new Error("mock: 项目不存在");
    return { project_id: hit.project_id, slug: hit.slug, title: hit.title, description: hit.description, body: hit.description, icon_url: null, gallery: [], downloads: hit.downloads };
  },
  modrinth_install: async (a) => {
    const versionId = String(a?.versionId ?? "");
    const kind = String(a?.kind ?? "mod");
    const projectId = versionId.replace(/-v[12]$/, "");
    const hit = Object.values(modrinthCatalog).flat().find((h) => h.project_id === projectId);
    const dirKind = kind === "modpack" ? null : kind === "resourcepack" ? "resourcepacks" : kind === "shaderpack" ? "shaderpacks" : "mods";
    /* 真版本主文件元数据（文件名/大小进进度卡；离线回退目录值） */
    const realFile = await tryReal(async () => {
      const r = await netFetch(`${MR_API}/version/${encodeURIComponent(versionId)}`);
      if (!r.ok) throw new Error(`modrinth ${r.status}`);
      const j = (await r.json()) as Record<string, unknown>;
      const files = (j.files as Array<Record<string, unknown>>) ?? [];
      const f = files.find((x) => x.primary) ?? files[0];
      return f ? { filename: String(f.filename ?? "file"), size: Number(f.size ?? 0) } : null;
    });
    const fileName = realFile?.filename ?? `${hit?.slug ?? "mod"}-2.1.0.jar`;
    const fileSize = realFile?.size ?? 1_024_000;
    if (kind === "modpack") {
      void (async () => {
        await simProgress(
          "modrinth://progress",
          [
            { stage: "resolve", weight: 10, file: versionId },
            { stage: "modpack-download", weight: 40, file: fileName },
          ],
          2800,
        );
        await simProgress(
          "mrpack://progress",
          [
            { stage: "libraries", weight: 40, file: `${hit?.title ?? "整合包"} 基版本+加载器` },
            { stage: "modpack", weight: 60, file: "overrides 文件（共 214 个）" },
          ],
          4200,
        );
        const id = `mrpack-${Math.floor(Math.random() * 1e6)}`;
        instances.push({ id, name: hit?.title ?? "演示整合包", mcVersion: "1.20.4", loaderDesc: "Fabric 0.15.11", javaMajor: 17, memoryMb, renderer: "zink", createdAt: new Date().toISOString().slice(0, 10), selected: false });
      })();
    } else {
      const depCount = projectId === "AABBCCDD" ? 1 : 0;
      const stages: SimStage[] = [
        { stage: "resolve", weight: 15, file: hit?.title ?? versionId },
      ];
      if (depCount) stages.push({ stage: "download", weight: 25, file: "fabric-api-0.100.0.jar（依赖）" });
      stages.push({ stage: "download", weight: 60, file: fileName });
      void simProgress("modrinth://progress", stages, 2600, () => {
        if (dirKind) {
          const list = demoContent[dirKind];
          list?.unshift({ name: fileName, kind: dirKind, sizeBytes: fileSize, isDir: false, modifiedAt: Math.floor(Date.now() / 1000), disabled: false });
        }
      });
    }
    return null;
  },

  /* --- Sunrise (.smod) / Horizon (.hmod) / NCLR (.hmod WASM) 演示数据 --- */
  native_mods_search: async (a) => {
    const source = String(a?.source ?? "sunrise");
    const q = String(a?.query ?? "").toLowerCase();
    const loader = String(a?.loader ?? "");
    const demo: Record<string, Record<string, unknown>[]> = {
      sunrise: [
        {
          project_id: "cqXLbgxI", slug: "macaws-trapdoors", title: "Macaw's Trapdoors",
          description: "224 种活板门纯内容模组（.smod，无代码、无需 JIT）",
          categories: ["decoration"], display_categories: ["decoration"], icon_url: null,
          downloads: 711, author: "arismoko", date_modified: "2026-11-23",
          source: "sunrise", raw_kind: "mod", launcher_kind: "mod",
          package_format: ".smod (内容)", jit_requirement: "none",
          jit_label: "无需 JIT", jit_note: "纯内容 .smod，无需 JIT 可在 iOS 直跑",
          homepage: "https://playsunrise.net/mods/macaws-trapdoors",
        },
        {
          project_id: "0NGqlII7", slug: "villagefolk", title: "Villagefolk",
          description: "给每位村民起名（原生 Rust .smod，运行无需 JIT，需桌面/CI 编译）",
          categories: ["social"], display_categories: ["social"], icon_url: null,
          downloads: 513, author: "EAnathos", date_modified: "2026-11-26",
          source: "sunrise", raw_kind: "native-mod", launcher_kind: "mod",
          package_format: ".smod (原生 Rust)", jit_requirement: "native_build",
          jit_label: "无需 JIT · 需编译", jit_note: "运行时无需 JIT，需桌面或 CI 编译",
          homepage: "https://playsunrise.net/mods/villagefolk",
        },
      ],
      horizon: [
        {
          project_id: "additional_lights", slug: "additional_lights", title: "Additional Lights",
          description: "80 种装饰灯具与火把（WASM .hmod，iOS pulley64 无需 JIT 直跑）",
          categories: ["decoration"], display_categories: ["decoration"], icon_url: null,
          downloads: 18498, author: "AdLf0208", date_modified: "2026-11-09",
          source: "horizon", raw_kind: "mod", launcher_kind: "mod",
          package_format: ".hmod (WASM)", jit_requirement: "none",
          jit_label: "无需 JIT", jit_note: "WASM .hmod，无需 JIT 可在 iOS 直跑",
          homepage: "https://github.com/AdLf0208/additional_lights",
        },
      ],
      sunrise_aot: [],
      nclr: [],
    };
    let hits = demo[source] ?? [];
    if (q) hits = hits.filter((h) => String(h.title).toLowerCase().includes(q) || String(h.description).toLowerCase().includes(q));
    if (loader === "jit_free") hits = hits.filter((h) => h.jit_requirement === "none");
    if (loader === "native_build") hits = hits.filter((h) => h.jit_requirement === "native_build");
    return { hits, total_hits: hits.length };
  },
  native_mods_project: async (a) => {
    const source = String(a?.source ?? "sunrise");
    const pid = String(a?.project ?? "");
    return {
      project_id: pid, slug: pid, title: pid, description: "原生/WASM 模组演示详情",
      body: "演示模式下的原生/WASM 模组详情。", icon_url: null, gallery: [], downloads: 100,
      source, raw_kind: "mod", package_format: source === "sunrise" ? ".smod" : ".hmod (WASM)",
      jit_requirement: "none", jit_label: "无需 JIT", jit_note: "无需 JIT",
      homepage: null,
    };
  },
  native_mods_versions: async (a) => {
    const source = String(a?.source ?? "sunrise");
    const pid = String(a?.projectId ?? "mod");
    const ext = source === "sunrise" ? "smod" : "hmod";
    return [{
      id: `${pid}:1.0.0`, name: `${pid} 1.0.0`, version_number: "1.0.0", changelog: "",
      game_versions: ["26.3"], loaders: [source], date_published: "2026-12-01",
      featured: true, downloads: 100,
      files: [{ url: "", filename: `${pid}-1.0.0.${ext}`, primary: true, size: 128000, hashes: {} }],
      dependencies: [],
    }];
  },
  native_mods_install: async (a) => {
    const vid = String(a?.versionId ?? "mod");
    void simProgress("modrinth://progress", [
      { stage: "resolve", weight: 20, file: vid },
      { stage: "download", weight: 80, file: vid },
    ], 1500);
    return null;
  },

  /* v0.2.42 图标代理：演示环境无后端，返回 null = 保留原 URL 直连。 */
  proxy_icon: async () => null,
  /* --- CurseForge（MCIM 镜像语义：免 key 演示） --- */
  curseforge_search: async (a) => {
    const kind = String(a?.kind ?? "mod");
    const query = String(a?.query ?? "").toLowerCase();
    let data = cfCatalog[kind] ?? [];
    if (query) data = data.filter((p) => p.name.toLowerCase().includes(query) || p.summary.toLowerCase().includes(query));
    const cat = String((a?.categories as string[] | undefined)?.[0] ?? "");
    if (cat) data = data.filter((p) => p.categories.some((c) => String(c.id) === cat));
    const loader = String(a?.loader ?? "");
    const gv = String(a?.gameVersion ?? "");
    if (gv) {
      /* 演示目录只造了 1.20.1/1.20.4 文件；用版本列表过滤语义近似 */
      data = data.filter((p) => cfVersionsFor(p).some((f) => (f.gameVersions as string[]).includes(gv)) || kind !== "mod");
    }
    void loader;
    return { data, pagination: { index: 0, pageSize: 50, totalCount: data.length } };
  },
  curseforge_project: async (a) => {
    const pid = Number(a?.projectId ?? 0);
    const hit = Object.values(cfCatalog).flat().find((p) => p.id === pid || Math.floor(pid / 10) === p.id);
    if (!hit) throw new Error("mock: 项目不存在");
    return {
      id: hit.id, name: hit.name, summary: hit.summary, logo: hit.logo,
      downloadCount: hit.downloadCount, dateCreated: "2024-01-01", dateModified: "2025-11-20",
      authors: hit.authors, categories: hit.categories,
      links: { websiteUrl: null }, classId: hit.classId, slug: hit.slug,
    };
  },
  curseforge_versions: async (a) => {
    const pid = Number(a?.projectId ?? 0);
    const hit = Object.values(cfCatalog).flat().find((p) => p.id === pid);
    const versions = hit ? cfVersionsFor(hit) : [];
    const gv = String(a?.gameVersion ?? "");
    const loader = String(a?.loader ?? "");
    let out = versions;
    if (gv) out = out.filter((f) => (f.gameVersions as string[]).includes(gv));
    if (loader) {
      const filtered = out.filter((f) => (f.gameVersions as string[]).some((g) => g.toLowerCase() === loader));
      if (filtered.length) out = filtered;
    }
    return out;
  },
  curseforge_install: async (a) => {
    const kind = String(a?.kind ?? "mod");
    const fileId = Number(a?.fileId ?? 0);
    const hit = Object.values(cfCatalog).flat().find((p) => Math.floor(fileId / 10) === p.id);
    const fileName = hit ? (fileId % 10 === 1 ? `${hit.slug}-1.20.1-r1.zip` : `${hit.slug}-1.20.4-r1.zip`) : "cf-file.zip";
    const depCount = Array.isArray(a?.depFiles) ? (a.depFiles as unknown[]).length : 0;
    const stages: SimStage[] = [{ stage: "resolve", weight: 15, file: hit?.name ?? String(fileId) }];
    if (depCount) stages.push({ stage: "deps", weight: 25, file: `依赖 × ${depCount}` });
    stages.push({ stage: "download", weight: 60, file: fileName });
    const dirKind = kind === "saves" ? "saves" : kind === "resourcepack" ? "resourcepacks" : kind === "shaderpack" ? "shaderpacks" : "mods";
    void simProgress("curseforge://progress", stages, 2400, () => {
      const list = demoContent[dirKind];
      if (list) {
        if (kind === "saves") {
          list.unshift({ name: fileName.replace(/\.zip$/, ""), kind: dirKind, sizeBytes: 88_000_000, isDir: true, modifiedAt: Math.floor(Date.now() / 1000), disabled: false });
        } else {
          list.unshift({ name: fileName, kind: dirKind, sizeBytes: 1_824_000, isDir: false, modifiedAt: Math.floor(Date.now() / 1000), disabled: false });
        }
      }
    });
    return null;
  },

  /* --- 镜像源档位（演示态：内存生效） --- */
  get_mirror_sources: () => ({ gameSource: mockGameSource, addonSource: mockAddonSource }),
  set_mirror_sources: (a) => {
    if (a?.game) mockGameSource = String(a.game);
    if (a?.addon) mockAddonSource = String(a.addon);
    return null;
  },

  /* --- 整合包导入 --- */
  import_modpack_bytes: () => {
    void simProgress(
      "mrpack://progress",
      [
        { stage: "libraries", weight: 40, file: "演示整合包 基版本+加载器" },
        { stage: "modpack", weight: 60, file: "overrides 文件（共 214 个）" },
      ],
      4200,
      () => {
        const id = `mrpack-${Math.floor(Math.random() * 1e6)}`;
        instances.push({ id, name: "导入的演示整合包", mcVersion: "1.20.1", loaderDesc: "Fabric 0.15.11", javaMajor: 17, memoryMb, renderer: "zink", createdAt: new Date().toISOString().slice(0, 10), selected: false });
      },
    );
    return null;
  },
  import_mrpack: () => {
    void simProgress(
      "mrpack://progress",
      [
        { stage: "libraries", weight: 40, file: "导入整合包 基版本+加载器" },
        { stage: "modpack", weight: 60, file: "overrides 文件" },
      ],
      3600,
      () => {
        const id = `mrpack-${Math.floor(Math.random() * 1e6)}`;
        instances.push({ id, name: "外部导入整合包", mcVersion: "1.20.1", loaderDesc: "Fabric 0.15.11", javaMajor: 17, memoryMb, renderer: "zink", createdAt: new Date().toISOString().slice(0, 10), selected: false });
      },
    );
    return null;
  },
  take_pending_import: () => null,
  consume_pending_import: () => true,

  /* --- 内容 --- */
  list_content_cmd: (a) => {
    const kind = String(a?.kind ?? "mods");
    const list = demoContent[kind];
    return list ? list.map((x) => ({ ...x })) : [];
  },
  delete_content_cmd: (a) => {
    const kind = String(a?.kind ?? "mods");
    const name = String(a?.name ?? "");
    const list = demoContent[kind];
    if (list) {
      const idx = list.findIndex((x) => x.name === name);
      if (idx >= 0) list.splice(idx, 1);
    }
    return true;
  },
  toggle_content_cmd: (a) => {
    const kind = String(a?.kind ?? "mods");
    const name = String(a?.name ?? "");
    const list = demoContent[kind];
    if (!list) throw new Error("mock: 内容不存在");
    const item = list.find((x) => x.name === name);
    if (!item) throw new Error("mock: 内容不存在");
    item.disabled = !item.disabled;
    item.name = item.disabled ? name.replace(/\.disabled$/, "") + ".disabled" : name.replace(/\.disabled$/, "");
    return item.name;
  },
  /* 截图原图（demo：1x1 PNG 占位；真实 APK 返回 base64 data URL） */
  read_screenshot_data: () =>
    "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==",

  /* --- 多人联机（进程内纯 Rust EasyTier 用户态核心模拟） --- */
  multiplayer_status: () => ({
    coreInstalled: true,
    coreVersion: "2.6.4 (Rust 用户态内置)",
    corePath: "builtin://easytier-rust-userspace",
    running: mpRunning,
    pid: mpRunning ? 4321 : null,
    peers: mpRunning ? 1 : 0,
    forwarded: mpRunning,
    session: mpRunning ? (mpSession as Record<string, unknown> | null) : null,
    error: null,
    logTail: mpRunning
      ? [
          "[quartz] 启动内置 EasyTier Rust 用户态核心 (2.6.4)",
          "[quartz] EasyTier 用户态核心已就绪（no-tun + smoltcp）",
        ]
      : [],
  }),
  multiplayer_start_auto_scan: () => ({
    coreInstalled: true,
    coreVersion: "2.6.4 (Rust 用户态内置 · KCP+Zstd)",
    corePath: "builtin://easytier-rust-userspace",
    running: false,
    scanning: true,
    lanBroadcasting: false,
    mcHealth: "idle",
    relayCount: 4,
    pid: null,
    peers: 0,
    forwarded: false,
    session: null,
    error: null,
    logTail: ["[quartz] 已开启自动等待开房：正在监听局域网组播 224.0.2.60:4445 与游戏日志…"],
  }),
  multiplayer_cancel_auto_scan: () => ({
    coreInstalled: true,
    coreVersion: "2.6.4 (Rust 用户态内置 · KCP+Zstd)",
    corePath: "builtin://easytier-rust-userspace",
    running: false,
    scanning: false,
    lanBroadcasting: false,
    mcHealth: "idle",
    relayCount: 0,
    pid: null,
    peers: 0,
    forwarded: false,
    session: null,
    error: null,
    logTail: [],
  }),
  multiplayer_detect_lan_port: () => ({
    detected: true,
    port: 54321,
    logPath: "logs/latest.log",
    hint: "已自动检测到局域网端口 54321",
  }),
  multiplayer_create_room: (args?: Record<string, unknown>) => {
    const port = Number(args?.port ?? 54321) || 25565;
    const relay = String(args?.relayPeer ?? "tcp://public.easytier.top:11010");
    const session = {
      role: "host",
      inviteCode: "QZ-HEZ3-QFRS",
      hostPort: port,
      localPort: port,
      joinAddress: `127.0.0.1:${port}`,
      relayPeer: relay,
      networkName: "quartz-lan-7b3e1",
    };
    mpSession = session;
    mpRunning = true;
    return {
      session,
      status: {
        coreInstalled: true,
        coreVersion: "2.6.4 (Rust 用户态内置)",
        corePath: "builtin://easytier-rust-userspace",
        running: true,
        pid: 4321,
        peers: 1,
        forwarded: true,
        session,
        error: null,
        logTail: ["[quartz] 房主模式 EasyTier 用户态核心已就绪"],
      },
    };
  },
  multiplayer_join_room: (args?: Record<string, unknown>) => {
    const code = String(args?.inviteCode ?? "").trim().toUpperCase();
    if (!code || code.length < 8) throw new Error("联机码格式错误，应为 QZ-XXXX-XXXX");
    const localPort = Number(args?.localPort ?? 25565) || 25565;
    const relay = String(args?.relayPeer ?? "tcp://public.easytier.top:11010");
    const session = {
      role: "guest",
      inviteCode: code.startsWith("QZ-") ? code : `QZ-${code.slice(0, 4)}-${code.slice(4, 8)}`,
      hostPort: 54321,
      localPort,
      joinAddress: `127.0.0.1:${localPort}`,
      relayPeer: relay,
      networkName: "quartz-lan-7b3e1",
    };
    mpSession = session;
    mpRunning = true;
    return {
      session,
      status: {
        coreInstalled: true,
        coreVersion: "2.6.4 (Rust 用户态内置)",
        corePath: "builtin://easytier-rust-userspace",
        running: true,
        pid: 4321,
        peers: 1,
        forwarded: true,
        session,
        error: null,
        logTail: ["[quartz] 访客模式 EasyTier 用户态核心已就绪"],
      },
    };
  },
  multiplayer_leave_room: () => {
    mpSession = null;
    mpRunning = false;
    return {
      coreInstalled: true,
      coreVersion: "2.6.4 (Rust 用户态内置)",
      corePath: "builtin://easytier-rust-userspace",
      running: false,
      pid: null,
      peers: 0,
      forwarded: false,
      session: null,
      error: null,
      logTail: [],
    };
  },
  multiplayer_start: () => {
    mpSession = null;
    mpRunning = true;
    return {
      coreInstalled: true,
      coreVersion: "2.6.4 (Rust 用户态内置)",
      corePath: "builtin://easytier-rust-userspace",
      running: true,
      pid: 4321,
      peers: 1,
      forwarded: true,
      session: null,
      error: null,
      logTail: [],
    };
  },
  multiplayer_stop: () => {
    mpSession = null;
    mpRunning = false;
    return null;
  },
  multiplayer_log_tail: () => [
    "[quartz] 启动内置 EasyTier Rust 用户态核心 (2.6.4)",
    "[quartz] EasyTier 用户态核心已就绪（no-tun + smoltcp）",
  ],

  /* --- 启动 --- */
  launch_preflight: () => ({
    versionInstalled: true,
    versionJsonOk: true,
    javaMajor: 17,
    accountOk: accounts.some((x) => x.selected),
    runtimeInstalled: true,
    runtimeSpecAvailable: true,
    runtimeVersion: "17",
    runtimeDir: "/jres/17",
  }),
  /* 参照实现 GameLaunchFlow 1:1 编排（演示模式同步任务流事件） */
  launch_flow: (a) => {
    const versionId = String(a?.versionId ?? "");
    void (async () => {
      const id = `launch-${Math.floor(Math.random() * 1e6)}`;
      const sys = [
        { stage: "账号凭据校验", detail: `${accounts.find((x) => x.selected)?.username ?? "Steve"}（offline）`, pct: 30 },
        { stage: "模组扫描", detail: "扫描 2 个模组", pct: 60 },
        { stage: "完整性校验与修复", detail: "资产完整（索引 5，3932 个对象）", pct: 100 },
      ];
      emitEvent("task://update", { id, kind: "launch", label: `启动 Minecraft ${versionId}`, stage: "准备中", percent: 0, done: false, error: null });
      for (const s of sys) {
        await sleep(700);
        emitEvent("task://update", { id, kind: "launch", label: `启动 Minecraft ${versionId}`, stage: s.stage, percent: s.pct, done: false, error: null });
      }
      emitEvent("task://update", { id, kind: "launch", label: `启动 Minecraft ${versionId}`, stage: "启动前编排完成", percent: 100, done: true, error: null });
    })();
    return {
      version: versionId,
      ok: true,
      steps: [
        { step: "verify_account", ok: true, detail: `${accounts.find((x) => x.selected)?.username ?? "Steve"}（offline）`, count: 1, flags: [] },
        { step: "scan_mods", ok: true, detail: "扫描 2 个模组", count: 2, flags: ["sodium-like"] },
        { step: "verify_and_repair", ok: true, detail: "资产完整（索引 5，3932 个对象）", count: 0, flags: [] },
      ],
    };
  },
  task_list: () => [
    { id: "demo-launch", kind: "launch", label: "启动 Minecraft 1.20.4", stage: "启动前编排完成", percent: 100, done: true, error: null },
  ],
  launch_game: (a) => {
    const versionId = String(a?.versionId ?? "");
    const player = accounts.find((x) => x.selected)?.username ?? "Steve";
    void simulateLaunch(versionId, player);
    return null;
  },
  stop_game: () => {
    if (!gameRunning) return false;
    gameRunning = false;
    void (async () => {
      await sleep(800);
      emitEvent("launch://exit", { code: 0, version: null, logTail: null });
    })();
    return true;
  },

  /* --- 运行时 / 渲染层 / LWJGL --- */
  get_runtime_status: (a) => {
    const major = Number(a?.javaMajor ?? 17);
    const installed = major === 8 || major === 17;
    return { installed, version: installed ? String(major) : null, path: `/jres/${major}`, specAvailable: major !== 25 };
  },
  download_runtime: (a) => {
    const major = Number(a?.javaMajor ?? 17);
    void simProgress(
      "runtime://progress",
      [
        { stage: "runtime-download", weight: 70, file: `openjdk-${major}-aarch64.tar.gz` },
        { stage: "unpack", weight: 30, file: `/jres/${major}` },
      ],
      5200,
    );
    return null;
  },
  list_renderers: () => renderers,
  download_renderer: (a) => {
    const id = String(a?.id ?? "");
    void simProgress(
      "renderer://progress",
      [
        { stage: "download", weight: 70, file: `${id}-pack.zip` },
        { stage: "unpack", weight: 30, file: `${id}` },
      ],
      3800,
      () => {
        for (const r of renderers) r.installed = r.installed || r.id === id;
      },
    );
    return null;
  },
  set_active_renderer: (a) => {
    const id = String(a?.id ?? "");
    for (const r of renderers) r.active = r.id === id && r.installed;
    return null;
  },
  delete_renderer: (a) => {
    const id = String(a?.id ?? "");
    for (const r of renderers) {
      if (r.id === id) {
        r.installed = false;
        r.active = false;
      }
    }
    return null;
  },
  get_lwjgl_status: () => ({
    installed: true,
    path: "/runtime/lwjgl3",
    name: "游戏核心运行库（LWJGL3 / SDL3 / OpenAL）",
    note: "含 LWJGL3、SDL3、OpenAL、FreeType、Shaderc、SPIRV-Cross 等外部核心库",
    sizeHint: "~19 MB",
  }),
  delete_lwjgl: () => null,
  download_lwjgl: () => {
    void simProgress(
      "lwjgl://progress",
      [
        { stage: "download", weight: 70, file: "lwjgl3.3.3-pack.zip" },
        { stage: "unpack", weight: 30, file: "/lwjgl" },
      ],
      3000,
    );
    return null;
  },

  /* --- 环境 / 设置 --- */
  get_env_info: () => ({
    gameDir: "/storage/emulated/0/Android/data/com.quartz.launcher/files/.minecraft",
    storageMode: "public",
    layoutOk: true,
    layoutError: null,
    fullAccess: true,
    freeBytes: 21_000_000_000,
  }),
  reinit_storage: () => ({
    gameDir: "/storage/emulated/0/.minecraft",
    storageMode: "public",
    layoutOk: true,
    layoutError: null,
    fullAccess: true,
    freeBytes: 21_000_000_000,
  }),
  request_storage_permission: () => true,
  get_memory_mb: () => memoryMb,
  set_memory_mb: (a) => {
    memoryMb = Number(a?.mb ?? memoryMb);
    autoMemory = false;
    return null;
  },
  get_auto_memory: () => autoMemory,
  set_auto_memory: (a) => {
    autoMemory = Boolean(a?.enabled ?? true);
    if (autoMemory) memoryMb = 2048;
    return memoryMb;
  },
  get_settings: () => ({
    extraJvmArgs: settings.extraJvmArgs,
    azureClientIdSet: settings.azureClientId !== null,
    azureClientId: settings.azureClientId,
    selectedInstance: settings.selectedInstance,
    jvmAutoTune: (settings as Record<string, unknown>).jvmAutoTune ?? true,
    jvmTuneProfile: (settings as Record<string, unknown>).jvmTuneProfile ?? "auto",
  }),
  set_jvm_args_cmd: (a) => {
    settings.extraJvmArgs = Array.isArray(a?.args) ? (a.args as string[]) : [];
    return null;
  },
  get_jvm_tune_preview: (a) => {
    const enabled = ((settings as Record<string, unknown>).jvmAutoTune as boolean | undefined) ?? true;
    const profile = ((settings as Record<string, unknown>).jvmTuneProfile as string | undefined) ?? "auto";
    const mem = Number(a?.memoryMb ?? memoryMb);
    return {
      enabled,
      profile,
      resolvedProfile: profile === "auto" ? "balanced" : profile,
      resolvedLabel: profile === "auto" ? "均衡低卡顿（自动）" : profile,
      reason: `演示环境（8192 MB / 8 核，分配 ${mem} MB），自动启用均衡 G1GC`,
      totalRamMb: 8192,
      cpuCores: 8,
      platform: "android",
      memoryMb: mem,
      recommendedMemoryMb: 2560,
      javaMajor: Number(a?.javaMajor ?? 17),
      args: enabled
        ? [
            "-XX:+UnlockExperimentalVMOptions",
            "-XX:+UseG1GC",
            "-XX:MaxGCPauseMillis=40",
            "-XX:G1NewSizePercent=25",
            "-XX:G1ReservePercent=20",
            "-XX:G1HeapRegionSize=16M",
            "-XX:+ParallelRefProcEnabled",
            "-XX:+UseStringDeduplication",
          ]
        : [],
    };
  },
  set_jvm_auto_tune: (a) => {
    const enabled = Boolean(a?.enabled ?? true);
    const profile = a?.profile ? String(a.profile) : (((settings as Record<string, unknown>).jvmTuneProfile as string | undefined) ?? "auto");
    (settings as Record<string, unknown>).jvmAutoTune = enabled;
    (settings as Record<string, unknown>).jvmTuneProfile = profile;
    return {
      enabled,
      profile,
      resolvedProfile: profile === "auto" ? "balanced" : profile,
      resolvedLabel: profile === "auto" ? "均衡低卡顿（自动）" : profile,
      reason: `演示环境（8192 MB / 8 核，分配 ${memoryMb} MB），自动启用均衡 G1GC`,
      totalRamMb: 8192,
      cpuCores: 8,
      platform: "android",
      memoryMb,
      recommendedMemoryMb: 2560,
      javaMajor: 17,
      args: enabled
        ? [
            "-XX:+UnlockExperimentalVMOptions",
            "-XX:+UseG1GC",
            "-XX:MaxGCPauseMillis=40",
            "-XX:G1NewSizePercent=25",
            "-XX:G1ReservePercent=20",
            "-XX:G1HeapRegionSize=16M",
            "-XX:+ParallelRefProcEnabled",
            "-XX:+UseStringDeduplication",
          ]
        : [],
    };
  },
  set_azure_client_id: (a) => {
    settings.azureClientId = (a?.id as string | null) ?? null;
    return null;
  },
  app_meta: () => ({
    name: "Quartz Launcher",
    version: (typeof __APP_VERSION__ !== "undefined" && __APP_VERSION__) || "dev",
    os: "android",
    arch: "arm64",
  }),
  get_diagnostics: () => ({ lastCrash: null, lastLaunchTail: null, freeBytes: 21_000_000_000 }),
  get_window_label: () => "main",
  list_control_layouts: () => {
    const g = window as unknown as { __qzCtlLayouts?: Array<Record<string, unknown>> };
    return g.__qzCtlLayouts ?? [];
  },
  active_control_layout: () => {
    const g = window as unknown as { __qzCtlActive?: string | null };
    return g.__qzCtlActive ?? null;
  },
  default_control_layout: () => ({
    id: "default-demo",
    name: "新建默认布局",
    canvas: [1280, 720],
    layers: [],
    buttons: [
      { id: "joy", kind: "joystick", label: "摇杆", x: 56, y: 420, w: 200, h: 200, visibility: "game", forwardLock: true },
      { id: "jump", kind: "key", key: 32, label: "跳", x: 1100, y: 500, w: 110, h: 100, visibility: "game" },
      { id: "esc", kind: "key", key: 256, label: "Esc", x: 1160, y: 20, w: 96, h: 52, visibility: "both" },
    ],
  }),
  write_control_layout: (a) => {
    const g = window as unknown as { __qzCtlLayouts?: Array<Record<string, unknown>> };
    if (!g.__qzCtlLayouts) g.__qzCtlLayouts = [];
    const layout = a?.layout as Record<string, unknown> | undefined;
    if (layout?.id) {
      const idx = g.__qzCtlLayouts.findIndex((x) => x.id === layout.id);
      if (idx >= 0) g.__qzCtlLayouts[idx] = layout;
      else g.__qzCtlLayouts.push(layout);
    }
    return null;
  },
  delete_control_layout: (a) => {
    const g = window as unknown as { __qzCtlLayouts?: Array<Record<string, unknown>>; __qzCtlActive?: string | null };
    const id = String(a?.id ?? "");
    g.__qzCtlLayouts = (g.__qzCtlLayouts ?? []).filter((x) => x.id !== id);
    if (g.__qzCtlActive === id) g.__qzCtlActive = null;
    return null;
  },
  controls_prepare_active_for_screen: () => null,
  controls_resolve_for_screen: () => null,
  controls_export_raw: () => "{}",
  set_active_control_layout: (a) => {
    const g = window as unknown as { __qzCtlActive?: string | null };
    const id = String(a?.id ?? "classic");
    g.__qzCtlActive = id === "classic" ? null : id;
    return null;
  },
  import_control_layout: (a) => {
    const g = window as unknown as { __qzCtlLayouts?: Array<Record<string, unknown>>; __qzCtlActive?: string | null };
    if (!g.__qzCtlLayouts) g.__qzCtlLayouts = [];
    const layout = {
      id: String(a?.id ?? `import-${Date.now().toString(36)}`),
      name: String(a?.name ?? "导入布局（演示）"),
      canvas: [1280, 720],
      layers: [],
      sourceFormat: "pojav",
      buttons: [
        { id: "joy", kind: "joystick", label: "摇杆", x: 60, y: 430, w: 190, h: 190, visibility: "game" },
        { id: "jump", kind: "key", key: 32, label: "跳", x: 1110, y: 500, w: 110, h: 100, visibility: "game" },
      ],
    };
    g.__qzCtlLayouts.push(layout);
    if (a?.activate) g.__qzCtlActive = layout.id;
    return { format: "pojav", formatLabel: "Pojav / Prisma iOS", layout, importedButtons: 2, importedLayers: 0, warnings: [] };
  },
  list_remote_control_repos: (a) => {
    const src = String(a?.source ?? "all").toLowerCase();
    const all = [
      { id: "prisma-builtin-custom", source: "prisma", sourceLabel: "Prisma iOS", name: "Prisma iOS 内置完整控件（摇杆 + 5 抽屉）", author: "Prisma Team", description: "110 键完整布局，含毛玻璃无边框样式与 5 组折叠抽屉。", tags: ["iOS", "官方内置", "摇杆", "抽屉"] },
      { id: "prisma-classic", source: "prisma", sourceLabel: "Prisma iOS", name: "经典布局 / Classic", author: "Prisma Team", description: "Prisma 仓库官方经典控件：左摇杆 + 16 核心按钮 + 右侧抽屉。", tags: ["iOS", "Prisma 仓库"] },
      { id: "prisma-minimal-fps", source: "prisma", sourceLabel: "Prisma iOS", name: "极简 FPS / Minimal FPS", author: "Prisma Team", description: "去掉抽屉、按钮半透明，视野最大化。", tags: ["iOS", "Prisma 仓库"] },
      { id: "fcl-a90a5e03", source: "fcl", sourceLabel: "FCL 官方仓库", name: "MBE键位（基岩版触控）", author: "不想取名的阿peng", description: "仿照 MCBE UI 制作的键位，还原基岩版触控体验和外观。", tags: ["中文", "手机", "类基岩/触控"] },
      { id: "fcl-353f2ee2", source: "fcl", sourceLabel: "FCL 官方仓库", name: "MBE-UM控件", author: "FCL 社区", description: "MBE 衍生触控方案，含自定义 HUD 面板与多组按钮样式。", tags: ["中文", "手机", "类基岩/触控"] },
      { id: "fcl-00000000", source: "fcl", sourceLabel: "FCL 官方仓库", name: "FCL 官方默认控件（Default）", author: "FCL Team", description: "Fold Craft Launcher 官方内置默认控制器。", tags: ["官方默认", "通用"] },
      { id: "pojav-android-default", source: "pojav", sourceLabel: "PojavLauncher", name: "PojavLauncher Android 官方默认控件", author: "PojavLauncherTeam", description: "官方经典双排功能键 + WASD 布局。", tags: ["Android", "官方默认"] },
      { id: "zl2-official-default", source: "zl2", sourceLabel: "Zalith Launcher 2", name: "Zalith Launcher 2 官方默认控件", author: "ZalithLauncher", description: "ZL2 Compose 风格默认布局，含分层与独立圆角描边。", tags: ["Android", "官方默认", "分层"] },
    ];
    return !src || src === "all" ? all : all.filter((x) => x.source === src);
  },
  download_remote_control: (a) => {
    const g = window as unknown as { __qzCtlLayouts?: Array<Record<string, unknown>>; __qzCtlActive?: string | null };
    if (!g.__qzCtlLayouts) g.__qzCtlLayouts = [];
    const item = (a?.item as Record<string, unknown>) ?? {};
    const id = String(a?.id ?? item.id ?? `remote-${Date.now().toString(36)}`);
    const name = String(a?.name ?? item.name ?? "远端控件");
    const source = String(item.source ?? "fcl");
    const layout = {
      id,
      name,
      canvas: [1280, 720],
      layers: [],
      sourceFormat: source,
      buttons: [
        { id: "joy", kind: "joystick", label: "摇杆", x: 56, y: 420, w: 200, h: 200, visibility: "game" },
        { id: "jump", kind: "key", key: 32, label: "跳", x: 1100, y: 500, w: 110, h: 100, visibility: "game" },
      ],
    };
    const idx = g.__qzCtlLayouts.findIndex((x) => x.id === id);
    if (idx >= 0) g.__qzCtlLayouts[idx] = layout;
    else g.__qzCtlLayouts.push(layout);
    if (a?.activate) g.__qzCtlActive = id;
    return {
      item,
      rawBytes: 12480,
      report: { format: source, formatLabel: String(item.sourceLabel ?? source), layout, importedButtons: 2, importedLayers: 0, warnings: [] },
    };
  },
  list_logs: () => [
    { name: "latest.log", size: 128_000, modifiedMs: now - 3600_000 },
    { name: "debug.log", size: 512_000, modifiedMs: now - 7200_000 },
  ],
  read_log_tail: () =>
    "[12:00:01] [main/INFO]: Setting user: Steve\n[12:00:02] [Render thread/INFO]: Backend library: LWJGL",
  quartz_dispatch: (a) => {
    const cmd = String(a?.cmd ?? "");
    const args = (a?.args as Record<string, unknown> | undefined) ?? {};
    const store = (window as unknown as { __qzMock?: Record<string, unknown> });
    if (!store.__qzMock) {
      store.__qzMock = {
        gfx: {
          resolutionScale: 1.0,
          mobileglBackend: "vulkan",
          mc26GraphicsBackend: "auto",
          vsync: true,
          maxFps: 0,
          nativeRetina: true,
        },
        theme: {
          presetStyle: "frosted_glass",
          shape: "rounded",
          cornerRadiusDp: 16,
          opacity: 0.78,
          bgColor: "#B8121824",
          activeBgColor: "#CC0284C7",
          borderColor: "#52FFFFFF",
          textColor: "#F8FAFC",
          borderWidthDp: 1.2,
          pressScale: 0.93,
          hapticFeedback: true,
          showIcons: true,
        },
        input: {
          keyboardMouseEnabled: true,
          autoHideTouchControls: true,
          pointerCapture: true,
          mouseSensitivity: 1.0,
          scrollSpeed: 1.0,
          invertScroll: false,
          swapCmdCtrl: false,
          enableSideButtons: true,
          gamepadEnabled: true,
          sdlDirectInput: false,
        },
        mpSession: null,
      };
    }
    const m = store.__qzMock as Record<string, Record<string, unknown> | null>;
    if (cmd === "graphics.settings_get") return { ...(m.gfx as Record<string, unknown>) };
    if (cmd === "graphics.settings_update") {
      const next = { ...(m.gfx as Record<string, unknown>), ...args };
      const scaleMap: Record<string, number> = {
        off: 1.0,
        ultra_quality: 0.77,
        quality: 0.67,
        balanced: 0.59,
        performance: 0.5,
      };
      m.gfx = next;
      return { ...next };
    }
    if (cmd === "controls.theme_get") return { ...(m.theme as Record<string, unknown>) };
    if (cmd === "controls.theme_update") {
      m.theme = { ...(m.theme as Record<string, unknown>), ...args };
      return { ...(m.theme as Record<string, unknown>) };
    }
    if (cmd === "controls.presets") {
      return {
        presets: [
          { id: "modern_pro", name: "全能触控（推荐）", description: "左侧丝滑摇杆 + 快捷疾跑/潜行/背包/丢弃/视角/F3/聊天 + 右侧大触控动作区", recommendedStyle: "frosted_glass" },
          { id: "pvp_claw", name: "四指 PvP", description: "左上连击/右上格挡四指操控 + 双击 W 疾跑 + 副手切换 + 防误触布局", recommendedStyle: "neon_edge" },
          { id: "minimal_pad", name: "极简纯净", description: "低遮挡高透明摇杆与核心移动/跳跃/潜行键，视野最大化", recommendedStyle: "minimal_outline" },
        ],
      };
    }
    if (cmd === "controls.apply_preset") {
      return { applied: true, id: String(args.name ?? args.presetId ?? "modern_pro"), presetId: String(args.presetId ?? "modern_pro") };
    }
    if (cmd === "input.settings_get") return { ...(m.input as Record<string, unknown>) };
    if (cmd === "input.settings_update") {
      m.input = { ...(m.input as Record<string, unknown>), ...args };
      return { ...(m.input as Record<string, unknown>) };
    }
    return {};
  },
};

/* ============ 安装入口 ============ */

export function installMock() {
  const w = window as unknown as Record<string, unknown>;
  if (w.__TAURI_INTERNALS__) return;

  w.__TAURI_INTERNALS__ = {
    invoke: async (cmd: string, args?: Record<string, unknown>) => {
      await new Promise((r) => setTimeout(r, 90));
      // 事件插件通道：listen 把 handler（经 transformCallback 得到的 id）按事件名登记
      if (cmd === "plugin:event|listen") {
        listeners.set(++listenerSeq, { event: String(args?.event ?? ""), cbId: Number(args?.handler ?? -1) });
        return listenerSeq;
      }
      if (cmd === "plugin:event|unlisten") return null;
      const fn = commands[cmd];
      if (!fn) throw new Error(`mock: 未收录命令 ${cmd}`);
      return fn(args);
    },
    transformCallback: (cb?: (ev: { event: string; id: number; payload: unknown }) => void) => {
      const id = ++cbSeq;
      if (cb) callbacks.set(id, cb);
      return id;
    },
    convertCallback: (cb?: unknown) => {
      void cb;
      return ++cbSeq;
    },
    metadata: {
      currentWindow: { label: "main" },
      currentWebview: { windowLabel: "main", label: "main" },
    },
    plugins: {},
  };
  console.info("[quartz-mock] 演示后端已注入（模拟数据，仅供网页预览）");
}
