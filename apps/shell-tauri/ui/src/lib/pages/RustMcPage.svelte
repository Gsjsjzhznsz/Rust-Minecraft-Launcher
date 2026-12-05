<script lang="ts">
  /* v0.2.59 重做：Rust MC 页 —— 本地原生 Rust 引擎（quartz-rustmc）。
     背景变更：上一版经内嵌 WebView（horizon:// 协议 + COOP/COEP）跑
     WebAssembly 引擎，用户否决「无 JIT、无网页」—— 现为 AOT 静态链接的
     原生引擎：Android 经 NativeActivity 装载 librustmc.so，iOS 由 ObjC
     UI 胶水（QuartzRustMcUi.m）递 CAMetalLayer 后 rustmc_ios_start 直跑。
     本页职责：
     - 引擎状态轮询（engine-status.json 每秒落盘，rustmc_status 读取）；
     - Horizon 26.3 资产包下载（命令 horizon_download，事件 "horizon://progress"
       与旧页同构）；原生引擎与 WebView 版共用同一资产包；
     - 启动 / 停止（rustmc_launch / rustmc_stop；error 态自动重启最多 2 次，
       间隔 3s —— Horizon 崩溃自救同款，页内计数）；
     - 设置（视距 / 后端 / 昵称 / 灵敏度 / 种子，localStorage 持久化）；
     - SLP 直连测速（rustmc_ping，v1 仅测速，完整进服协议下版）；
     - 模组：本地清单 + mods-inbox 扫描安装（rustmc_scan_mods）+
       模组市场浏览（rustmc_mod_registry，v1 仅列表）。 */

  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import Icon from "../components/Icon.svelte";
  import { setSubTitle, toast } from "../store.svelte";
  import type {
    RustMcStatus,
    RustMcPingResult,
    RustMcScanResult,
    RustMcMarketEntry,
  } from "../types";

  /* horizon://progress 事件 payload（与旧页同构：下载/解包进度，done 收尾） */
  type HorizonProgress = {
    stage: string;
    current: number;
    total: number;
    file: string;
    done: boolean;
    error: string | null;
  };

  /* 设置持久化：quartz.* 前缀对齐代码库惯例，单 JSON 键对齐 quartz.mp.v1 风格 */
  const CFG_KEY = "quartz.rustmc.v1";
  type RustMcCfg = {
    renderDistance: number;
    backend: string;
    nickname: string;
    sensitivity: number;
    seed: string;
  };
  const DEFAULT_CFG: RustMcCfg = {
    renderDistance: 8,
    backend: "auto",
    nickname: "Steve",
    sensitivity: 1.0,
    seed: "",
  };
  const BACKENDS = ["auto", "vulkan", "gles", "metal"] as const;
  const BACKEND_LABELS: Record<string, string> = {
    auto: "自动（引擎选择）",
    vulkan: "Vulkan",
    gles: "GLES",
    metal: "Metal（iOS）",
  };

  function loadCfg(): RustMcCfg {
    try {
      const raw = window.localStorage.getItem(CFG_KEY);
      return raw
        ? { ...DEFAULT_CFG, ...(JSON.parse(raw) as Partial<RustMcCfg>) }
        : { ...DEFAULT_CFG };
    } catch {
      return { ...DEFAULT_CFG };
    }
  }
  let cfg = $state<RustMcCfg>(loadCfg());
  function saveCfg() {
    try {
      window.localStorage.setItem(CFG_KEY, JSON.stringify(cfg));
    } catch {
      /* 隐私模式静默 */
    }
  }

  /* ---- 状态轮询（2.5s 静默刷新；错误只在手动路径 toast，轮询不打扰） ---- */
  let status = $state<RustMcStatus | null>(null);
  let loading = $state(true);
  let launching = $state(false);
  let stopping = $state(false);

  async function refreshStatus(silent = false) {
    try {
      status = await invoke<RustMcStatus>("rustmc_status");
    } catch (e) {
      if (!silent) toast(String(e), "err");
    } finally {
      loading = false;
    }
  }

  /* ---- 引擎状态派生（engine-status.json 字段防御式读取） ---- */
  const numField = (v: unknown): number | null =>
    typeof v === "number" && Number.isFinite(v) ? v : null;
  const engine = $derived(status?.engine ?? null);
  const engineState = $derived.by(() => {
    const s = engine?.state;
    return typeof s === "string" && ["initing", "running", "stopped", "error"].includes(s)
      ? s
      : "stopped";
  });
  const ENGINE_STATE_LABELS: Record<string, string> = {
    initing: "初始化中",
    running: "运行中",
    stopped: "已停止",
    error: "错误",
  };
  const stateBadge = $derived.by(() => {
    switch (engineState) {
      case "running":
        return "badge-ok";
      case "initing":
        return "badge-warn";
      case "error":
        return "badge-err";
      default:
        return "badge-dim";
    }
  });
  const engineFps = $derived(numField(engine?.fps));
  const engineBackend = $derived(
    typeof engine?.backend === "string" && engine.backend ? engine.backend : null,
  );
  const chunksLoaded = $derived(numField(engine?.chunks_loaded));
  const chunksPending = $derived(numField(engine?.chunks_pending));
  const engineError = $derived(
    typeof engine?.error === "string" && engine.error ? engine.error : null,
  );

  /* ---- Horizon 资产包（与引擎 assets_dir 共用，未装则无法启动） ---- */
  const horizon = $derived(status?.horizon ?? null);
  const horizonInstalled = $derived(horizon?.installed ?? false);

  /* 资产包下载：命令立即返回，进度经 horizon://progress 推送（旧页同款） */
  let downloading = $state(false);
  let progress = $state<HorizonProgress | null>(null);
  const percent = $derived(
    progress && progress.total > 0
      ? Math.min(100, Math.round((progress.current / progress.total) * 100))
      : null,
  );
  /* 字节转 MB（保留 1 位小数）；total=0 时上层显示「不定大小」 */
  const mb = (n: number) => (n / 1048576).toFixed(1);

  async function downloadAssets() {
    if (downloading) return;
    downloading = true;
    progress = null;
    try {
      await invoke("horizon_download");
    } catch (e) {
      downloading = false;
      toast(String(e), "err");
    }
  }

  function onProgress(p: HorizonProgress) {
    if (p.error) {
      downloading = false;
      progress = null;
      void refreshStatus();
      toast(`Horizon 资产包下载失败：${p.error}`, "err");
      return;
    }
    progress = p;
    if (p.done) {
      downloading = false;
      progress = null;
      toast("Horizon 26.3 资产包已就绪", "ok");
      void refreshStatus();
    }
  }

  /* ---- 启动 / 停止 / 错误自动重启 ---- */
  const MAX_AUTO_RESTART = 2;
  let autoRestarts = $state(0);
  let restartTimer: ReturnType<typeof setTimeout> | null = null;
  let lastLaunchCfg = $state<Record<string, unknown> | null>(null);

  /* 启动载荷：设置区 + 联机区地址（非空才带 server，留空 = 单机）；
     seed 留空不传 —— 壳层 rustmc_launch 默认随机种子。 */
  function launchPayload(): Record<string, unknown> {
    const payload: Record<string, unknown> = {
      render_distance: cfg.renderDistance,
      backend: cfg.backend,
      nickname: cfg.nickname.trim() || "Steve",
      sensitivity: cfg.sensitivity,
      server: serverInput.trim() || null,
    };
    const seed = cfg.seed.trim();
    if (seed !== "") {
      const n = Number(seed);
      payload.seed = Number.isFinite(n) && n >= 0 ? Math.floor(n) : seed;
    }
    return payload;
  }

  async function launch() {
    if (launching || engineState === "running" || engineState === "initing") return;
    launching = true;
    autoRestarts = 0;
    lastLaunchCfg = launchPayload();
    try {
      await invoke("rustmc_launch", { cfg: lastLaunchCfg });
      toast("Rust MC 正在启动（引擎状态见顶部卡片）", "ok");
      void refreshStatus();
    } catch (e) {
      toast(String(e), "err");
    } finally {
      launching = false;
    }
  }

  async function stop() {
    if (stopping) return;
    stopping = true;
    if (restartTimer) {
      clearTimeout(restartTimer);
      restartTimer = null;
    }
    try {
      await invoke("rustmc_stop");
      toast("已请求停止 Rust MC", "ok");
      void refreshStatus();
    } catch (e) {
      toast(String(e), "err");
    } finally {
      stopping = false;
    }
  }

  /* 错误自动重启（Horizon 崩溃自救同款）：error 态页内计数最多 2 次、
     间隔 3s；进入 running 即清零计数；手动启动同样重置额度。 */
  $effect(() => {
    const st = engineState;
    if (st === "running") {
      autoRestarts = 0;
      return;
    }
    if (st !== "error") return;
    if (autoRestarts >= MAX_AUTO_RESTART || !lastLaunchCfg || restartTimer) return;
    const attempts = autoRestarts + 1;
    restartTimer = setTimeout(async () => {
      restartTimer = null;
      autoRestarts = attempts;
      try {
        await invoke("rustmc_launch", { cfg: lastLaunchCfg });
        toast(`引擎异常已自动重启（第 ${attempts}/${MAX_AUTO_RESTART} 次）`, "ok");
        void refreshStatus();
      } catch (e) {
        toast(`自动重启失败：${String(e)}`, "err");
      }
    }, 3000);
    return () => {
      if (restartTimer) {
        clearTimeout(restartTimer);
        restartTimer = null;
      }
    };
  });

  /* ---- 联机测速（v1 直连测速，完整进服协议下版） ---- */
  let serverInput = $state("");
  let pinging = $state(false);
  let pingResult = $state<RustMcPingResult | null>(null);

  async function ping() {
    if (pinging) return;
    if (!serverInput.trim()) {
      toast("请先填写服务器地址（host:port）", "err");
      return;
    }
    pinging = true;
    pingResult = null;
    try {
      pingResult = await invoke<RustMcPingResult>("rustmc_ping", {
        server: serverInput.trim(),
      });
    } catch (e) {
      toast(String(e), "err");
    } finally {
      pinging = false;
    }
  }

  /* SLP 返回字段形态未冻结：归一成中文卡四项（版本/延迟/人数/MOTD） */
  const pingView = $derived.by(() => {
    const p = pingResult;
    if (!p) return null;
    const rec = p as Record<string, unknown>;
    const num = (v: unknown): number | null =>
      typeof v === "number" && Number.isFinite(v) ? v : null;
    const str = (v: unknown): string | null =>
      typeof v === "string" && v.length > 0 ? v : null;
    const version = typeof p.version === "number" ? String(p.version) : str(p.version);
    return {
      version: version ?? str(p.protocol) ?? "-",
      latency: num(p.latency_ms) ?? num(rec.latency) ?? num(rec.ping_ms),
      online: num(p.players_online) ?? num(p.players?.online),
      max: num(p.players_max) ?? num(p.players?.max),
      motd: str(p.motd) ?? str(p.description),
    };
  });

  /* ---- 模组（本地清单 / 扫描安装 / 市场浏览） ---- */
  const modsList = $derived(status?.mods ?? []);
  let scanning = $state(false);
  let market = $state<RustMcMarketEntry[] | null>(null);
  let marketLoading = $state(false);

  async function scanMods() {
    if (scanning) return;
    scanning = true;
    try {
      const r = await invoke<RustMcScanResult>("rustmc_scan_mods");
      const ok = r.installed.length;
      const skip = r.skipped.length;
      toast(
        ok > 0 ? `已安装 ${ok} 个模组${skip > 0 ? `，跳过 ${skip} 项` : ""}` : "mods-inbox 内没有可安装的 .hmod/.smod",
        ok > 0 ? "ok" : "",
      );
      void refreshStatus();
    } catch (e) {
      toast(String(e), "err");
    } finally {
      scanning = false;
    }
  }

  /* 模组市场：rustmc_mod_registry 原样透传 Sunrise v2 索引（形态未冻结，
     防御式归一 name/version）。v1 仅浏览 —— 安装路径是「手动下载放入
     mods-inbox」，应用内一键下载在后续版本。 */
  async function loadMarket() {
    if (marketLoading) return;
    marketLoading = true;
    try {
      const raw = await invoke<unknown>("rustmc_mod_registry");
      const rec = (raw ?? {}) as Record<string, unknown>;
      const arr: unknown[] = Array.isArray(raw)
        ? raw
        : Array.isArray(rec.mods)
          ? rec.mods
          : Array.isArray(rec.items)
            ? rec.items
            : [];
      market = arr.map((e) => {
        const it = (e ?? {}) as Record<string, unknown>;
        const name =
          typeof it.name === "string"
            ? it.name
            : typeof it.title === "string"
              ? it.title
              : typeof it.id === "string"
                ? it.id
                : "未命名模组";
        const version =
          typeof it.version === "string"
            ? it.version
            : typeof it.latest_version === "string"
              ? it.latest_version
              : "";
        return { name, version };
      });
    } catch (e) {
      toast(String(e), "err");
      market = [];
    } finally {
      marketLoading = false;
    }
  }

  /* ---- 功能对齐清单（Horizon 启动器逐项对齐，v1 状态） ---- */
  const feats = [
    { name: "触屏操控", state: "已实现", badge: "badge-ok" },
    { name: "中文默认", state: "已实现", badge: "badge-ok" },
    { name: "存档", state: "已实现", badge: "badge-ok" },
    { name: ".hmod 本地安装", state: "已实现", badge: "badge-ok" },
    { name: "模组市场", state: "浏览列表", badge: "badge-info" },
    { name: "联机", state: "直连测速", badge: "badge-info" },
    { name: "完整协议进服", state: "规划中", badge: "badge-dim" },
    { name: "资源包", state: "规划中", badge: "badge-dim" },
  ];

  /* 滑条填充进度（复用全局 range 样式的 --mem-p 渐变变量） */
  const rdPercent = $derived(((cfg.renderDistance - 4) / 12) * 100);
  const sensPercent = $derived(((cfg.sensitivity - 0.2) / 2.8) * 100);

  $effect(() => {
    setSubTitle("");
    void refreshStatus();
    /* 轮询 engine-status.json（引擎每秒落盘，2.5s 静默刷新足够实时） */
    const poll = setInterval(() => void refreshStatus(true), 2500);
    /* 组件卸载时 unlisten + 清定时器，防止切页后残留监听重复 toast
       （与旧页 horizon://progress 同款写法） */
    let un: (() => void) | undefined;
    void listen<HorizonProgress>("horizon://progress", (ev) => onProgress(ev.payload)).then(
      (fn) => (un = fn),
    );
    return () => {
      clearInterval(poll);
      un?.();
      if (restartTimer) {
        clearTimeout(restartTimer);
        restartTimer = null;
      }
    };
  });
</script>

<section class="page">
  <div class="rustmc-layout rise" style="--i:0">
    <!-- 卡1：引擎状态 + Horizon 资产包状态（engine-status.json 轮询 + rustmc_status） -->
    <div class="card panel rustmc-main">
      <div class="card-title-row">
        <Icon name="console" />
        <h3>Rust MC · 本地原生引擎状态</h3>
      </div>

      <p class="rustmc-desc">
        Rust MC 由本地原生 Rust 引擎驱动：无 JVM、无 JIT、无网页。Android 经
        NativeActivity 装载独立引擎 librustmc.so；iOS 由 Metal 层直渲染。引擎状态每秒落盘
        engine-status.json，本卡片轮询读取。
      </p>

      <!-- 引擎状态徽章行（真实状态来自 rustmc_status） -->
      <div class="rustmc-badges">
        {#if loading || !status}
          <span class="badge badge-dim">检测中…</span>
        {:else}
          <span class="badge {stateBadge}">{ENGINE_STATE_LABELS[engineState] ?? engineState}</span>
          {#if engineState === "running" || engineState === "initing"}
            {#if engineBackend}
              <span class="badge badge-dim">后端 {engineBackend}</span>
            {/if}
            {#if engineFps !== null}
              <span class="badge badge-dim">{Math.round(engineFps)} FPS</span>
            {/if}
            {#if chunksLoaded !== null}
              <span class="badge badge-dim">
                区块 {chunksLoaded}{chunksPending !== null && chunksPending > 0
                  ? `（待载 ${chunksPending}）`
                  : ""}
              </span>
            {/if}
          {/if}
          <!-- Horizon 资产包状态（installed / bootReady，assets_dir 与引擎共用） -->
          {#if horizon}
            <span class="badge {horizon.installed ? 'badge-ok' : 'badge-dim'}">
              资产包{horizon.installed ? (horizon.version ? ` · v${horizon.version}` : " 已安装") : " 未安装"}
            </span>
            <span class="badge {horizon.bootReady ? 'badge-ok' : 'badge-dim'}">
              boot 资源 {horizon.bootReady ? "就绪" : "未就绪"}
            </span>
          {/if}
        {/if}
      </div>
    </div>

    <!-- 卡2：资产包区（未装 → 下载按钮 + 进度；已装 → 版本 + 重装） -->
    <div class="card panel rustmc-card">
      <div class="card-title-row">
        <Icon name="download" />
        <h3>Horizon 26.3 资产包</h3>
      </div>
      <p class="rustmc-desc">
        原生引擎与 WebView 版共用同一资产包（游戏资源 boot.tar.gz 等），落位
        游戏根目录 horizon/ 下。
      </p>

      <!-- 下载进度条：监听 horizon://progress，stage + current/total（MB，1 位小数） -->
      {#if downloading && progress}
        <div class="rustmc-progress-wrap">
          <div class="rustmc-progress-line">
            <span class="rustmc-stage">{progress.stage || "下载中"}</span>
            <span class="rustmc-size">
              {mb(progress.current)} MB{progress.total > 0
                ? ` / ${mb(progress.total)} MB`
                : " · 不定大小"}
            </span>
          </div>
          <div
            class="rustmc-progress"
            class:indeterminate={percent === null}
            role="progressbar"
            aria-label="Horizon 资产包下载进度"
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={percent ?? undefined}
          >
            <div
              class="rustmc-progress-fill"
              style={percent !== null ? `width:${percent}%` : ""}
            ></div>
          </div>
          {#if progress.file}
            <p class="rustmc-file">{progress.file}</p>
          {/if}
        </div>
      {/if}

      <div class="rustmc-actions">
        <button
          class="btn {horizonInstalled ? 'btn-ghost' : 'btn-primary'}"
          disabled={downloading}
          onclick={downloadAssets}
        >{downloading ? "下载中…" : horizonInstalled ? "重新下载资产包" : "下载 Horizon 26.3 资产包"}</button>
      </div>
      {#if horizonInstalled}
        <p class="hint">
          已安装{horizon?.version ? ` · v${horizon.version}` : ""}{horizon?.bootReady
            ? " · boot 资源就绪，可以启动"
            : " · boot 资源未就绪"}
        </p>
      {:else}
        <p class="hint">未安装资产包时无法启动 Rust MC（引擎需要 boot 游戏资源）。</p>
      {/if}
    </div>

    <!-- 卡3：启动区（运行中 → 停止；error → 展示错误 + 自动重启计数） -->
    <div class="card panel rustmc-card">
      <div class="card-title-row">
        <Icon name="play" />
        <h3>启动</h3>
        <span class="badge badge-dim">原生（无网页）</span>
      </div>

      {#if engineState === "error" && engineError}
        <p class="rustmc-err">{engineError}</p>
        {#if !lastLaunchCfg}
          <p class="hint">本次启动非本页发起（或页面刚刷新），无法自动重启，请手动启动。</p>
        {:else if autoRestarts < MAX_AUTO_RESTART}
          <p class="hint">
            正在自动重启（{autoRestarts}/{MAX_AUTO_RESTART}，间隔 3 秒）—— 引擎崩溃自救同款。
          </p>
        {:else}
          <p class="hint">自动重启额度已用尽，排查后可手动重启（额度随手动启动重置）。</p>
        {/if}
      {/if}

      <div class="rustmc-actions">
        {#if engineState === "running" || engineState === "initing"}
          <button class="btn btn-primary rustmc-open" disabled={stopping} onclick={stop}>
            {stopping ? "停止中…" : "停止"}
          </button>
          <p class="hint">引擎运行中。Android 可直接在游戏页按返回键退出（引擎随 Activity 自毁）。</p>
        {:else}
          <button
            class="btn btn-primary rustmc-open"
            disabled={launching || !horizonInstalled}
            onclick={launch}
          >{launching ? "启动中…" : "启动 Rust MC（原生）"}</button>
          {#if !horizonInstalled}
            <p class="hint">启动前置：先在「资产包」区完成下载安装。</p>
          {/if}
        {/if}
      </div>
    </div>

    <!-- 卡4：设置区（localStorage 持久化，改动即存；启动时随 rustmc_launch 传入） -->
    <div class="card panel rustmc-card">
      <div class="card-title-row">
        <Icon name="settings" />
        <h3>设置</h3>
      </div>

      <div class="kv"><span class="kv-key">视距</span><span class="kv-val">{cfg.renderDistance} 区块</span></div>
      <input
        type="range"
        min="4"
        max="16"
        step="1"
        value={cfg.renderDistance}
        style="--mem-p: {rdPercent}%"
        aria-label="视距（区块数）"
        oninput={(e) => {
          cfg.renderDistance = Number((e.currentTarget as HTMLInputElement).value);
          saveCfg();
        }}
      />

      <label class="rustmc-field">
        <span>渲染后端</span>
        <select
          bind:value={cfg.backend}
          onchange={saveCfg}
          aria-label="渲染后端"
        >
          {#each BACKENDS as b (b)}
            <option value={b}>{BACKEND_LABELS[b] ?? b}</option>
          {/each}
        </select>
      </label>

      <label class="rustmc-field">
        <span>昵称（单人存档显示名）</span>
        <input
          bind:value={cfg.nickname}
          oninput={saveCfg}
          autocomplete="off"
          spellcheck="false"
          maxlength="16"
          placeholder="Steve"
        />
      </label>

      <div class="kv"><span class="kv-key">灵敏度</span><span class="kv-val">{cfg.sensitivity.toFixed(2)}</span></div>
      <input
        type="range"
        min="0.2"
        max="3.0"
        step="0.05"
        value={cfg.sensitivity}
        style="--mem-p: {sensPercent}%"
        aria-label="视角灵敏度"
        oninput={(e) => {
          cfg.sensitivity = Number((e.currentTarget as HTMLInputElement).value);
          saveCfg();
        }}
      />

      <label class="rustmc-field">
        <span>种子（留空 = 每次启动随机世界）</span>
        <input
          bind:value={cfg.seed}
          oninput={saveCfg}
          autocomplete="off"
          spellcheck="false"
          placeholder="例如 12345"
        />
      </label>
      <p class="hint">设置保存在本机（localStorage），下次进入自动恢复。</p>
    </div>

    <!-- 卡5：联机区（v1 直连测速，完整进服协议下版） -->
    <div class="card panel rustmc-card">
      <div class="card-title-row">
        <Icon name="cube" />
        <h3>联机</h3>
        <span class="badge badge-info">v1 直连测速</span>
      </div>
      <p class="hint">v1 为直连测速，完整进服协议下版。地址留空启动 = 单机。</p>

      <label class="rustmc-field">
        <span>服务器地址（host:port，端口缺省 25565）</span>
        <input
          bind:value={serverInput}
          placeholder="mc.example.com:25565"
          autocomplete="off"
          spellcheck="false"
        />
      </label>
      <div class="rustmc-actions">
        <button class="btn btn-primary" disabled={pinging} onclick={ping}>
          {pinging ? "测连中…" : "测连"}
        </button>
      </div>

      {#if pingView}
        <div class="kv-list rustmc-ping">
          <div class="kv"><span class="kv-key">版本</span><span class="kv-val">{pingView.version}</span></div>
          <div class="kv">
            <span class="kv-key">延迟</span>
            <span class="kv-val">{pingView.latency !== null ? `${pingView.latency} ms` : "-"}</span>
          </div>
          <div class="kv">
            <span class="kv-key">人数</span>
            <span class="kv-val">
              {pingView.online !== null
                ? `${pingView.online}${pingView.max !== null ? ` / ${pingView.max}` : ""}`
                : "-"}
            </span>
          </div>
          <div class="kv"><span class="kv-key">MOTD</span><span class="kv-val">{pingView.motd ?? "-"}</span></div>
        </div>
      {/if}
    </div>

    <!-- 卡6：模组区（本地清单 + mods-inbox 扫描 + 市场浏览） -->
    <div class="card panel rustmc-card">
      <div class="card-title-row">
        <Icon name="layers" />
        <h3>模组</h3>
        {#if modsList.length > 0}
          <span class="badge badge-ok">{modsList.length} 个</span>
        {/if}
      </div>
      <p class="hint">
        把 .hmod / .smod 放进 文件 App → Quartz → quartz-game/rustmc/mods-inbox
        后回到本页点「扫描安装」（iOS 文件共享目录语义；目录不存在时本页扫描
        会自动创建）。
      </p>

      {#if modsList.length === 0}
        <p class="rustmc-mod-empty">尚未安装模组（mods 目录为空）。</p>
      {:else}
        <ul class="rustmc-mod-list">
          {#each modsList as m (m)}
            <li><Icon name="cube" /><span>{m}</span></li>
          {/each}
        </ul>
      {/if}

      <div class="rustmc-actions">
        <button class="btn btn-primary" disabled={scanning} onclick={scanMods}>
          {scanning ? "扫描中…" : "扫描安装"}
        </button>
        <button class="btn btn-ghost" disabled={marketLoading} onclick={loadMarket}>
          {marketLoading ? "拉取中…" : "刷新模组市场"}
        </button>
      </div>

      {#if market !== null}
        <div class="rustmc-market" role="list" aria-label="模组市场列表">
          {#if market.length === 0}
            <p class="hint">市场列表为空或索引暂不可用。</p>
          {:else}
            {#each market as it, i (`${it.name}-${i}`)}
              <div class="rustmc-market-item" role="listitem">
                <div class="rustmc-market-line">
                  <span class="rustmc-market-name">{it.name}</span>
                  {#if it.version}
                    <span class="badge badge-dim">{it.version}</span>
                  {/if}
                </div>
                <span class="rustmc-market-note">手动下载放入 mods-inbox（v1 仅浏览列表）</span>
              </div>
            {/each}
          {/if}
        </div>
      {/if}
    </div>

    <!-- 卡7：与 Horizon 启动器功能对齐清单 -->
    <div class="card panel rustmc-card">
      <div class="card-title-row">
        <Icon name="check" />
        <h3>与 Horizon 启动器功能对齐</h3>
      </div>
      <div class="rustmc-feats">
        {#each feats as f (f.name)}
          <div class="rustmc-feat-row">
            <span class="rustmc-feat-name">{f.name}</span>
            <span class="badge {f.badge}">{f.state}</span>
          </div>
        {/each}
      </div>
      <p class="hint">原生引擎 AOT 静态链接，无 JIT、无 WebView —— 与 Java 版启动链路完全独立。</p>
    </div>
  </div>
</section>

<style>
  /* 参照旧页 / MultiplayerPage 卡片布局：宽屏两卡并排（状态卡占双列），
     窄屏纵向堆叠 */
  .rustmc-layout {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 14px;
    align-items: stretch;
  }
  .rustmc-main { grid-column: 1 / -1; }
  .rustmc-main,
  .rustmc-card {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  @media (max-width: 540px) {
    .rustmc-layout { grid-template-columns: minmax(0, 1fr); }
    .rustmc-main { grid-column: auto; }
  }

  .rustmc-desc {
    color: var(--text-dim);
    font-size: 13px;
    line-height: 1.7;
    margin: 0 0 12px;
  }

  /* 状态徽章行 */
  .rustmc-badges {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-bottom: 12px;
  }

  /* 启动错误文本（引擎 error 透传） */
  .rustmc-err {
    margin: 0 0 8px;
    font-size: 12px;
    color: var(--err);
    word-break: break-all;
    line-height: 1.5;
  }

  /* 下载进度条（与旧页同构：total=0 走不定大小动画） */
  .rustmc-progress-wrap { margin-bottom: 12px; }
  .rustmc-progress-line {
    display: flex;
    justify-content: space-between;
    gap: 10px;
    margin-bottom: 6px;
  }
  .rustmc-stage {
    color: var(--text-dim);
    font-size: 12px;
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .rustmc-size {
    color: var(--text-faint);
    font-size: 12px;
    flex: none;
    font-variant-numeric: tabular-nums;
  }
  .rustmc-progress {
    height: 6px;
    border-radius: 999px;
    background: var(--bg-inset, var(--bg-hover));
    overflow: hidden;
  }
  .rustmc-progress-fill {
    height: 100%;
    border-radius: 999px;
    background: var(--accent);
    transition: width 0.25s ease;
  }
  .rustmc-progress.indeterminate .rustmc-progress-fill {
    width: 40%;
    animation: rustmc-indet 1.6s ease-in-out infinite;
  }
  @keyframes rustmc-indet {
    0% { transform: translateX(-100%); }
    100% { transform: translateX(260%); }
  }
  .rustmc-file {
    color: var(--text-faint);
    font-size: 11px;
    margin: 6px 0 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  /* 操作区（启动/停止/下载/扫描按钮行） */
  .rustmc-actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
    margin: 10px 0 0;
  }
  .rustmc-actions .hint { margin: 0; flex-basis: 100%; }
  .rustmc-open { min-width: 160px; }

  /* 设置区 / 联机区表单（对齐 MultiplayerPage mp-form 视觉） */
  .rustmc-field {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 11.5px;
    color: var(--text-dim);
    font-weight: 600;
    margin: 8px 0 4px;
  }
  .rustmc-field input,
  .rustmc-field select {
    padding: 8px 10px;
    font-size: 13px;
    width: 100%;
  }
  input[type="range"] { margin: 4px 0 8px; }

  /* 测连结果卡 */
  .rustmc-ping { margin: 10px 0 0; }
  .rustmc-ping .kv-val { word-break: break-all; }

  /* 模组清单 */
  .rustmc-mod-list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
    max-height: 200px;
    overflow-y: auto;
  }
  .rustmc-mod-list li {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 12.5px;
    color: var(--text);
    padding: 7px 10px;
    border-radius: var(--r-md, 12px);
    background: var(--bg-inset);
    min-width: 0;
  }
  .rustmc-mod-list li :global(.icon) {
    width: 14px;
    height: 14px;
    flex: none;
    color: var(--accent);
  }
  .rustmc-mod-list li span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .rustmc-mod-empty {
    margin: 0;
    font-size: 12.5px;
    color: var(--text-faint);
  }

  /* 模组市场列表（可滚动；v1 仅浏览，标注手动安装路径） */
  .rustmc-market {
    margin: 10px 0 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
    max-height: 260px;
    overflow-y: auto;
  }
  .rustmc-market-item {
    padding: 8px 10px;
    border-radius: var(--r-md, 12px);
    background: var(--bg-inset);
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
  }
  .rustmc-market-line {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }
  .rustmc-market-name {
    font-size: 12.5px;
    font-weight: 600;
    color: var(--text);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    flex: 1;
    min-width: 0;
  }
  .rustmc-market-note {
    font-size: 11px;
    color: var(--text-faint);
  }

  /* 功能对齐清单：名称 + 状态徽章的行式表格 */
  .rustmc-feats {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin-bottom: 10px;
  }
  .rustmc-feat-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 7px 10px;
    border-radius: var(--r-md, 12px);
    background: var(--bg-inset);
    min-width: 0;
  }
  .rustmc-feat-name {
    font-size: 12.5px;
    color: var(--text);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .rustmc-feat-row .badge { flex: none; }
</style>
