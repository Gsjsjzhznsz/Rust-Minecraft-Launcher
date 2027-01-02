/* Quartz UI —— 与 Rust 后端契约一致的类型定义 */

export type Account = {
  kind: string;
  username: string;
  uuid: string;
  /* authlib 外置登录账号：Yggdrasil 认证服务器 API 根（Rust Account
     serde(flatten) + camelCase 透传；前端拉 profile 纹理用）。 */
  authlibServer?: string | null;
};
export type AccountEntry = Account & { selected: boolean };
export type VersionInfo = { id: string; type: string; url: string };
export type DownloadProgress = {
  stage: string;
  current: number;
  total: number;
  percent: number;
  file: string;
  done: boolean;
  error?: string;
};
export type EnvInfo = {
  gameDir: string;
  storageMode: string;
  layoutOk: boolean;
  layoutError: string | null;
  fullAccess: boolean;
  freeBytes?: number | null;
};
export type AppMeta = { name: string; version: string; os: string; arch: string };
export type Preflight = {
  versionInstalled: boolean;
  versionJsonOk: boolean;
  javaMajor: number;
  accountOk: boolean;
  runtimeInstalled: boolean;
  runtimeSpecAvailable: boolean;
  runtimeVersion: string | null;
  runtimeDir: string;
};
export type LaunchLog = { source: string; line: string };
/* v0.2.43：启动阶段结构化进度事件（launch://progress，LaunchOverlay 消费） */
export type LaunchPhaseMsg = { stage: string; label: string; percent: number; detail?: string | null };
export type LaunchExit = {
  code: number;
  version: string;
  logTail?: string | null;
  /* v0.2.41 崩溃分析结论（Rust LaunchExit 同名字段，此前缺失导致 svelte-check 报错） */
  analysisHeadline?: string | null;
  analysisSeverity?: string | null;
  analysisId?: string | null;
  logFile?: string | null;
};
export type MigrateMsg = { percent: number; done: boolean; error: string | null };

export type RuntimeStatus = { installed: boolean; version: string | null; path: string; specAvailable: boolean };
export type RendererInfo = {
  id: string;
  name: string;
  note: string;
  eglLib: string;
  glLib: string;
  sizeHint: string;
  specAvailable: boolean;
  installed: boolean;
  active: boolean;
};
export type LoaderEntry = { version: string; stable: boolean };
export type InstanceEntry = {
  id: string;
  name: string;
  mcVersion: string;
  loaderDesc: string;
  loaderVersionId?: string | null;
  javaMajor: number;
  memoryMb: number;
  renderer: string | null;
  createdAt: string;
  selected: boolean;
  isolationMode?: "global" | "on" | "off";
  isolationEffective?: boolean;
};
export type ContentEntry = { name: string; kind: string; sizeBytes: number; isDir: boolean; modifiedAt: number; disabled: boolean };
export type UpscaleBackend = "off" | "auto" | "metalFx" | "fsr31";
export type UpscaleQuality = "native" | "ultraQuality" | "quality" | "balanced" | "performance";
export type MetalFxColorMode = "perceptual" | "linear" | "hdr";
export type UpscaleConfig = {
  backend: UpscaleBackend;
  quality: UpscaleQuality;
  sharpness: number;
  frameGen: boolean;
  frameGenMinFps: number;
  showOverlay: boolean;
  customRenderScale?: number | null;
  metalfxColorMode?: MetalFxColorMode;
  fsrRcasDenoise?: boolean;
  fgAntiJelly?: number;
  fgFlowSmoothness?: number;
  fgDisoccThreshold?: number;
  fgHudProtection?: number;
  fgMaxMotionPx?: number;
};

export type JvmTuneProfile = "auto" | "low_mem" | "balanced" | "high_fps";
export type JvmTunePreview = {
  enabled: boolean;
  profile: JvmTuneProfile;
  resolvedProfile: string;
  resolvedLabel: string;
  reason: string;
  totalRamMb: number;
  cpuCores: number;
  platform: string;
  memoryMb: number;
  recommendedMemoryMb: number;
  javaMajor: number;
  args: string[];
};

export type SettingsInfo = {
  extraJvmArgs: string[];
  azureClientIdSet: boolean;
  azureClientId: string | null;
  selectedInstance: string | null;
  /* v0.2.42：下载线程数（0 = 自动）/ 版本隔离开关。 */
  downloadThreads?: number;
  versionIsolation?: boolean;
  verboseLog?: boolean;
  skipIntegrityCheck?: boolean;
  upscale?: UpscaleConfig;
  jvmAutoTune?: boolean;
  jvmTuneProfile?: JvmTuneProfile;
  gameLangSync?: "launcher" | "system" | "off";
  telemetryEnabled?: boolean;
};
export type AssetsStatus = {
  indexPresent: boolean;
  indexId: string;
  total: number;
  missing: number;
  missingBytes: number;
};
export type LogEntry = { name: string; size: number; modifiedMs: number };
export type Diagnostics = { lastCrash: string | null; lastLaunchTail: string | null; freeBytes: number | null };
export type LwjglStatus = { installed: boolean; path: string };
/* ============ v0.2.41 崩溃分析 / 控件布局（与 Rust serde camelCase 契约） ============ */
export type CrashSeverity = "ok" | "info" | "warn" | "error" | "fatal";
export type CrashFinding = {
  ruleId: string;
  title: string;
  category: string;
  severity: CrashSeverity;
  detail: string;
  suggestion: string;
  confidence: number;
};
export type StackSummary = {
  exception: string;
  causedBy: string[];
  frames: string[];
  mcCrashReport: boolean;
};
export type TimelineEntry = { stage: string; line: string };
export type CrashAnalysis = {
  schema: number;
  createdAt: number;
  exitCode: number;
  exitKind: string;
  severity: CrashSeverity;
  category: string;
  headline: string;
  versionId: string;
  findings: CrashFinding[];
  stack: StackSummary | null;
  timeline: TimelineEntry[];
  lastStage: string;
  evidenceFiles: string[];
  gameLogFile: string | null;
  engine?: string;
  recoveredFromPrevious?: boolean;
  suspectedMods?: string[];
  officialReportFile?: string | null;
};
export type CrashSummary = {
  id: string;
  createdAt: number;
  exitCode: number;
  severity: CrashSeverity;
  category: string;
  headline: string;
};
export type ControlButtonKind = "key" | "mouse" | "scroll" | "special" | "joystick" | "drawer" | "label";
export type ControlLayer = {
  id: string;
  name: string;
  defaultVisible: boolean;
  visibility: "menu" | "game" | "both";
};
export type ControlButton = {
  id: string;
  kind: ControlButtonKind;
  key?: number | null;
  keys?: number[] | null;
  mouseButton?: number | null;
  hold?: boolean | null;
  scrollDelta?: number | null;
  action?: string | null;
  label: string;
  x: number;
  y: number;
  w: number;
  h: number;
  visibility: "menu" | "game" | "both";
  opacity?: number | null;
  doubleTapSprint?: boolean | null;
  toggle?: boolean | null;
  passThrough?: boolean | null;
  swipeable?: boolean | null;
  layer?: string | null;
  targetLayer?: string | null;
  targetLayers?: string[] | null;
  text?: string | null;
  sendEnter?: boolean | null;
  forwardLock?: boolean | null;
  bgColor?: string | null;
  strokeColor?: string | null;
  textColor?: string | null;
  pressedBgColor?: string | null;
  pressedStrokeColor?: string | null;
  pressedTextColor?: string | null;
  cornerRadius?: number | null;
  cornerRadii?: [number, number, number, number] | null;
  strokeWidth?: number | null;
  textSize?: number | null;
};
export type ControlLayout = {
  id: string;
  name: string;
  canvas: [number, number];
  layers?: ControlLayer[];
  sourceFormat?: string | null;
  buttons: ControlButton[];
};
export type ControlImportReport = {
  format: string;
  formatLabel: string;
  layout: ControlLayout;
  importedButtons: number;
  importedLayers: number;
  warnings: string[];
};
export type RemoteControlItem = {
  id: string;
  source: string;
  sourceLabel: string;
  name: string;
  author?: string | null;
  description: string;
  tags: string[];
  downloadUrl?: string | null;
  versionJsonUrl?: string | null;
  repoId?: string | null;
};
export type RemoteControlDownloadResult = {
  item: RemoteControlItem;
  report: ControlImportReport;
  rawBytes: number;
};

export type MsPrompt = { userCode?: string; verificationUri?: string; user_code?: string; verification_uri?: string; message?: string | null };
export type MsResult = { ok: boolean; error?: string | null; account?: Account | null };

/* v0.2.59 新增 "rustmc"：Rust 原生 Minecraft 页（本地原生引擎，无 JVM / 无 JIT / 无网页） */
export type Page = "home" | "versions" | "download" | "accounts" | "settings" | "logs" | "multiplayer" | "rustmc" | "plugin_view";

export const KIND_LABELS: Record<string, string> = {
  release: "正式版",
  snapshot: "快照",
  old_beta: "Beta",
  old_alpha: "Alpha",
};
export const KIND_ORDER = ["release", "snapshot", "old_beta", "old_alpha"] as const;
export const PAGE_SIZE = 50;

export const STAGE_LABELS: Record<string, string> = {
  manifest: "版本清单",
  "version-json": "版本 JSON",
  client: "客户端 jar",
  libraries: "依赖库",
  "asset-index": "资源索引",
  assets: "资源文件",
  resolve: "解析依赖",
  download: "下载",
  deps: "依赖",
  "modpack-download": "整合包下载",
  "modpack-unpack": "解包整合包",
  "runtime-download": "运行时下载",
  "unpack-runtime": "解包",
  done: "完成",
  error: "出错",
};

/* ---- Modrinth 内容生态（与 Rust modrinth.rs 契约一致，snake_case） ---- */
/* ---- 参照实现 game/ 模块族契约 ---- */
export type TaskFlow = {
  id: string;
  kind: string;
  label: string;
  stage: string;
  percent: number;
  done: boolean;
  error: string | null;
  createdMs: number;
  updatedMs: number;
  /** 以下为前端扩展详细进度字段（后端 task://update 缺省时自动兼容） */
  file?: string;
  current?: number;
  total?: number;
  unit?: "bytes" | "items";
  speedBps?: number;
  detail?: string;
};
export type FlowStep = {
  step: "verify_account" | "scan_mods" | "verify_and_repair" | "launch";
  ok: boolean;
  detail: string;
  count: number;
  flags: string[];
};
export type LaunchFlowReport = { version: string; ok: boolean; steps: FlowStep[] };
export const FLOW_STEP_LABELS: Record<string, string> = {
  verify_account: "账号凭据校验",
  scan_mods: "模组扫描",
  verify_and_repair: "完整性校验与修复",
  launch: "启动",
};
export type PackMetaInfo = {
  format: "modrinth" | "curseforge" | "multi_mc" | "mcbbs";
  name: string;
  mcVersion: string;
  loader: [string, string] | null;
  remoteFiles: number;
};

/* ---- Modrinth 内容生态（与 Rust modrinth.rs 契约一致，snake_case） ---- */
export type JitRequirement = "none" | "native_build" | "horizon_legacy" | "required";

export type SearchHit = {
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
  source?: "sunrise" | "sunrise_aot" | "horizon" | "nclr";
  source_platform?: "modrinth" | "curseforge" | "sunrise" | "sunrise_aot" | "horizon" | "nclr";
  raw_kind?: string;
  launcher_kind?: string;
  package_format?: string;
  jit_requirement?: JitRequirement;
  jit_label?: string;
  jit_note?: string;
  homepage?: string | null;
};
export type SearchResp = {
  hits: SearchHit[];
  total_hits: number;
  warnings?: string[];
  per_source_totals?: Record<string, number>;
};
export type VersionFile = {
  url: string;
  filename: string;
  primary: boolean;
  size: number;
  hashes: Record<string, string>;
};
export type VersionDependency = {
  version_id: string | null;
  project_id: string | null;
  file_name: string | null;
  dependency_type: string;
};
export type ProjectVersion = {
  id: string;
  name: string;
  version_number: string;
  changelog: string;
  game_versions: string[];
  loaders: string[];
  date_published: string;
  featured: boolean;
  downloads: number;
  files: VersionFile[];
  dependencies: VersionDependency[];
};

/* ---- CurseForge（与 Rust curseforge.rs 契约一致，保留 API 原名 camelCase） ---- */
export type CfProject = {
  id: number;
  name: string;
  summary: string;
  logo: { url: string } | null;
  downloadCount: number;
  dateCreated: string;
  dateModified: string;
  authors: { name: string }[];
  categories: { id: number; name: string }[];
  links: { websiteUrl?: string | null };
  classId: number | null;
  slug: string;
};
export type CfFile = {
  id: number;
  displayName: string;
  fileName: string;
  fileDate: string;
  fileLength: number;
  downloadUrl: string;
  releaseType: number;
  gameVersions: string[];
  dependencies: { modId: number; relationType: number }[];
  isAlternate: boolean;
};
export type CfSearchResp = {
  data: CfProject[];
  pagination: { index: number; pageSize: number; totalCount: number };
};

/* ---- 双平台下载（参照实现 Platform 枚举同款 + 下载计划契约） ---- */
export type AddonPlatform =
  | "java_aggregate"
  | "rust_aggregate"
  | "modrinth"
  | "curseforge"
  | "sunrise"
  | "horizon"
  | "sunrise_aot"
  | "nclr";
export type AddonKind = "mod" | "modpack" | "resourcepack" | "shaderpack" | "saves";
export type AddonInstallPlan = {
  platform: AddonPlatform;
  kind: AddonKind;
  projectId: string;
  /** MR：版本 id；CF：文件 id（十进制字符串） */
  versionId: string;
  /** MR 勾选依赖版本（参照实现 DownloadDialog 勾选即安装语义） */
  depVersionIds: string[];
  /** CF 勾选依赖文件（依赖文件属于其自身项目） */
  depFiles: { projectId: string; fileId: string }[];
  /** 安装目标实例 id 列表（参照实现 DownloadDialog 目标版本多选；整合包模式为空） */
  targets: string[];
  /** 整合包新建独立版本的自定义名称（仅 kind === "modpack" 时使用） */
  instanceName?: string;
  /** 可读项目标题与版本号（用于右上角任务列表显示） */
  title?: string;
  versionName?: string;
};
export type MirrorSources = {
  gameSource: "auto" | "official" | "mirror";
  addonSource: "auto" | "official" | "mirror";
};
export type ServerEntry = { id: string; name: string; address: string };
export type ExportFormat = "curseforge" | "multimc";

/* 项目完整详情（参照实现 详情页同款：完整描述 body + 截图 gallery） */
export type GalleryItem = {
  url: string;
  title: string | null;
  description: string | null;
};
export type ProjectDetail = {
  project_id: string;
  slug: string;
  title: string;
  description: string;
  body: string;
  icon_url: string | null;
  gallery: GalleryItem[];
  downloads: number;
  source?: "sunrise" | "sunrise_aot" | "horizon" | "nclr";
  raw_kind?: string;
  package_format?: string;
  jit_requirement?: JitRequirement;
  jit_label?: string;
  jit_note?: string;
  homepage?: string | null;
};

/* ---- v0.2.59 Rust MC 原生引擎（rustmc_bridge.rs 契约，无 JIT / 无网页） ---- */
/* 引擎每秒原子覆写 <game_root>/rustmc/engine-status.json，壳层 rustmc_status
   原样透传进 engine 字段（state 必有，其余字段引擎异常时可能缺省）。 */
export type RustMcEngineStatus = {
  state: string;
  backend?: string | null;
  fps?: number | null;
  chunks_loaded?: number | null;
  chunks_pending?: number | null;
  error?: string | null;
  uptime_s?: number | null;
  [key: string]: unknown;
};
export type RustMcStatus = {
  engine: RustMcEngineStatus;
  /* mods/ 目录普通文件名清单（已安装 .hmod/.smod） */
  mods: string[];
};
/* rustmc_scan_mods 返回：installed = 移入 mods/ 的文件名；skipped = 非模组
   扩展名（原位保留）与移动失败条目（附原因）。 */
export type RustMcScanResult = { installed: string[]; skipped: string[] };
/* rustmc_ping 返回（引擎 SLP 输出，字段形态未冻结 —— 前端防御式读取）。 */
export type RustMcPingResult = {
  version?: string | number | null;
  protocol?: string | number | null;
  latency_ms?: number | null;
  latency?: number | null;
  ping_ms?: number | null;
  players_online?: number | null;
  players_max?: number | null;
  players?: { online?: number | null; max?: number | null } | null;
  motd?: string | null;
  description?: string | null;
  [key: string]: unknown;
};
/* rustmc_mod_registry 透传 Sunrise v2 索引（形态未冻结），前端归一后的条目。 */
export type RustMcMarketEntry = { name: string; version: string };
