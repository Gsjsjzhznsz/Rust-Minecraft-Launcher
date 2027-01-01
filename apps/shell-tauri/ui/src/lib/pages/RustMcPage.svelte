<script lang="ts">
  /* Rust 26.3 一键启动页 + 可折叠高级选项 + 可折叠资源管理面板。
     保持顶部单按钮一键启动体验清爽，同时通过两个折叠面板暴露 Sunrise
     真实生效的引擎配置（options.txt / sunrise-graphics.txt / sunrise-extras.txt）
     与原生资源管理（mods / resourcepacks / shaderpacks / saves / screenshots）。 */

  import { invoke } from "@tauri-apps/api/core";
  import {
    accountsState,
    envState,
    setSubTitle,
    toast,
    appendLog,
    analyzeLatestCrash,
    navigateToDownload,
    setAddonPlatform,
    confirmAction,
  } from "../store.svelte";

  type EngineStateT = { state: string; secs: number; error: string | null };

  type SunriseOptions = {
    renderDistance: number;
    simulationDistance: number;
    maxFps: number;
    vsync: boolean;
    fov: number;
    guiScale: number;
    graphicsPreset: string;
    clouds: string;
    particles: number;
    smoothLighting: boolean;
    entityShadows: boolean;
    mipmapLevels: number;
    gamma: number;
    lang: string;

    preset: string;
    lodDistance: number;
    farDetail: string;
    resolutionScale: number;
    dynamicResolution: boolean;
    targetFps: number;
    caveCulling: boolean;
    gpuCulling: string;
    entityCulling: string;
    particleCulling: string;
    leafCulling: string;
    workers: number;
    parallelTick: string;
    fxaa: boolean;
    taa: boolean;
    upscaling: string;
    frameGeneration: string;
    hdr: string;
    batteryMode: boolean;
    batchTranslucent: boolean;
    shadowCache: boolean;
    sky: boolean;
    fog: boolean;
    weather: boolean;
    animatedTextures: boolean;
    pickedShaderPack: string;

    fullbright: boolean;
    dynamicLights: boolean;
    hideBlockParticles: boolean;
    sort: boolean;
    mouseTweaks: boolean;
    pregen: boolean;

    availableShaderPacks: string[];
  };

  type ContentEntry = {
    name: string;
    sizeBytes: number;
    isDir: boolean;
    modifiedAt: number;
    disabled: boolean;
    compatBadge?: string;
    compatLevel?: string;
    compatNote?: string;
  };

  type ResTab = "mods" | "resourcepacks" | "shaderpacks" | "saves" | "screenshots";

  function bytes(n: number): string {
    if (n < 1024) return `${n} B`;
    if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
    if (n < 1024 * 1024 * 1024) return `${(n / (1024 * 1024)).toFixed(1)} MB`;
    return `${(n / (1024 * 1024 * 1024)).toFixed(2)} GB`;
  }

  function rustLog(source: string, line: string) {
    appendLog(source, `[Rust 26.3] ${line}`);
    void invoke("log_event", { cat: "RUST", msg: `[Rust 26.3] ${line}` }).catch(() => {});
  }

  /* ---- 平台判定 ---- */
  const uaPlatform = typeof navigator !== "undefined" ? navigator.userAgent : "";
  const isIpadDesktopUa =
    typeof navigator !== "undefined" &&
    navigator.platform === "MacIntel" &&
    (navigator.maxTouchPoints ?? 0) > 1;
  const isAndroid = $derived(
    envState.meta?.os === "android" || /android/i.test(uaPlatform),
  );
  const isIos = $derived(
    envState.meta?.os === "ios" ||
      /iphone|ipad|ipod|ios/i.test(uaPlatform) ||
      isIpadDesktopUa,
  );
  const isMobile = $derived(isAndroid || isIos);

  /* ---- 当前活动账号 ---- */
  const activeAccount = $derived(
    accountsState.list.find((a) => a.selected) ?? accountsState.list[0] ?? null,
  );

  /* ---- 双引擎核心选择（Horizon 26.3 / Sunrise 26.3） ---- */
  let rustEngine = $state<"horizon" | "sunrise">("horizon");
  let engineSwitching = $state(false);

  async function selectRustEngine(next: "horizon" | "sunrise") {
    if (next === rustEngine || phase !== "idle" || engineSwitching) return;
    engineSwitching = true;
    try {
      const saved = await invoke<string>("sunrise_set_engine", { engine: next });
      rustEngine = saved === "sunrise" ? "sunrise" : "horizon";
      toast(
        rustEngine === "horizon"
          ? "已切换至 Horizon 26.3 引擎"
          : "已切换至 Sunrise 26.3 经典引擎",
        "ok",
      );
    } catch (e) {
      toast(`切换引擎失败：${String(e)}`, "err");
    } finally {
      engineSwitching = false;
    }
  }

  /* ---- 启动状态机 ---- */
  let phase = $state<"idle" | "configuring" | "starting" | "running" | "stopping">("idle");
  let stage = $state("");
  let stageFile = $state("");
  let stageErr = $state("");
  let progCur = $state(0);
  let progTotal = $state(0);
  let engine = $state<EngineStateT | null>(null);
  let enginePoll: ReturnType<typeof setInterval> | null = null;
  let unlistenProgress: (() => void) | null = null;
  let oneClickWaiter: {
    resolve: () => void;
    reject: (err: Error) => void;
  } | null = null;

  /* ---- 高级选项面板 ---- */
  let optionsOpen = $state(false);
  let optTab = $state<"video" | "perf" | "effects" | "extras">("video");
  let opts = $state<SunriseOptions | null>(null);
  let optLoading = $state(false);
  let optSaving = $state(false);
  let optDirty = $state(false);

  async function loadOptions() {
    optLoading = true;
    try {
      opts = await invoke<SunriseOptions>("sunrise_get_options");
      optDirty = false;
    } catch (e) {
      toast(`读取 Rust 26.3 选项失败：${String(e)}`, "err");
    } finally {
      optLoading = false;
    }
  }

  async function toggleOptionsPanel() {
    optionsOpen = !optionsOpen;
    if (optionsOpen && !opts) {
      await loadOptions();
    }
  }

  async function saveOptions() {
    if (!opts) return;
    optSaving = true;
    try {
      opts = await invoke<SunriseOptions>("sunrise_save_options", { options: opts });
      optDirty = false;
      toast("Rust 26.3 高级选项已保存（下次启动生效）", "ok");
    } catch (e) {
      toast(`保存失败：${String(e)}`, "err");
    } finally {
      optSaving = false;
    }
  }

  function applyQuickPreset(mode: "mobile_smooth" | "balanced" | "quality") {
    if (!opts) return;
    if (mode === "mobile_smooth") {
      opts.preset = "performance";
      opts.renderDistance = 8;
      opts.simulationDistance = 6;
      opts.resolutionScale = 75;
      opts.dynamicResolution = true;
      opts.targetFps = 60;
      opts.maxFps = 60;
      opts.graphicsPreset = "fast";
      opts.clouds = "false";
      opts.particles = 1;
      opts.entityShadows = false;
      opts.caveCulling = true;
      opts.gpuCulling = "auto";
      opts.entityCulling = "async";
      opts.particleCulling = "async";
      opts.leafCulling = "solid";
      opts.batteryMode = true;
    } else if (mode === "balanced") {
      opts.preset = "balanced";
      opts.renderDistance = 12;
      opts.simulationDistance = 8;
      opts.resolutionScale = 100;
      opts.dynamicResolution = false;
      opts.targetFps = 60;
      opts.maxFps = 120;
      opts.graphicsPreset = "fancy";
      opts.clouds = "fast";
      opts.particles = 0;
      opts.entityShadows = true;
      opts.caveCulling = true;
      opts.gpuCulling = "auto";
      opts.entityCulling = "async";
      opts.particleCulling = "async";
      opts.leafCulling = "hidden";
      opts.batteryMode = false;
    } else {
      opts.preset = "quality";
      opts.renderDistance = 16;
      opts.simulationDistance = 12;
      opts.resolutionScale = 100;
      opts.dynamicResolution = false;
      opts.targetFps = 60;
      opts.maxFps = 260;
      opts.graphicsPreset = "fabulous";
      opts.clouds = "true";
      opts.particles = 0;
      opts.smoothLighting = true;
      opts.entityShadows = true;
      opts.fxaa = true;
      opts.batteryMode = false;
    }
    optDirty = true;
  }

  /* ---- 资源管理面板（__sunrise__ 作用域） ---- */
  let resourcesOpen = $state(false);
  let resTab = $state<ResTab>("mods");
  let resList = $state<ContentEntry[]>([]);
  let resLoading = $state(false);
  let resImporting = $state(false);
  let fileInputEl = $state<HTMLInputElement | null>(null);
  let shotPreview = $state<{ name: string; url: string } | null>(null);

  async function viewSunriseShot(name: string) {
    try {
      const url = await invoke<string>("read_screenshot_data", {
        instanceId: "__sunrise__",
        name,
      });
      shotPreview = { name, url };
    } catch (e) {
      toast(`读取截图失败：${String(e)}`, "err");
    }
  }

  const RES_TABS: { id: ResTab; label: string; accept: string }[] = [
    { id: "mods", label: "模组", accept: ".hmod,.zip" },
    { id: "resourcepacks", label: "资源包", accept: ".zip" },
    { id: "shaderpacks", label: "光影", accept: ".zip" },
    { id: "saves", label: "存档", accept: ".zip" },
    { id: "screenshots", label: "截图", accept: ".png,.jpg,.jpeg,.webp" },
  ];

  function openRustModDownload() {
    setAddonPlatform("mod", "rust_aggregate");
    navigateToDownload("mod");
  }

  async function loadResources(kind: ResTab = resTab) {
    resLoading = true;
    try {
      resList = await invoke<ContentEntry[]>("list_content_cmd", {
        kind,
        instanceId: "__sunrise__",
      });
    } catch (e) {
      toast(`读取资源列表失败：${String(e)}`, "err");
      resList = [];
    } finally {
      resLoading = false;
    }
  }

  async function toggleResourcesPanel() {
    resourcesOpen = !resourcesOpen;
    if (resourcesOpen) {
      await loadResources(resTab);
    }
  }

  async function switchResTab(tab: ResTab) {
    resTab = tab;
    await loadResources(tab);
  }

  async function toggleResItem(name: string) {
    try {
      await invoke("toggle_content_cmd", {
        kind: resTab,
        name,
        instanceId: "__sunrise__",
      });
      await loadResources(resTab);
    } catch (e) {
      toast(`切换失败：${String(e)}`, "err");
    }
  }

  async function deleteResItem(name: string) {
    const ok = await confirmAction({
      title: "删除资源文件",
      message: "确定要永久删除此文件吗？此操作无法撤销。",
      detail: name,
    });
    if (!ok) return;
    try {
      await invoke("delete_content_cmd", {
        kind: resTab,
        name,
        instanceId: "__sunrise__",
      });
      toast(`已删除 ${name}`, "ok");
      await loadResources(resTab);
      if (resTab === "shaderpacks" && opts) {
        await loadOptions();
      }
    } catch (e) {
      toast(`删除失败：${String(e)}`, "err");
    }
  }

  async function onImportFiles(e: Event) {
    const input = e.target as HTMLInputElement;
    const files = input.files;
    if (!files || files.length === 0) return;
    resImporting = true;
    let okCount = 0;
    try {
      for (const file of Array.from(files)) {
        const buf = await file.arrayBuffer();
        await invoke("import_content_bytes_cmd", {
          kind: resTab,
          filename: file.name,
          bytes: Array.from(new Uint8Array(buf)),
          instanceId: "__sunrise__",
        });
        okCount += 1;
      }
      if (okCount > 0) {
        toast(`已导入 ${okCount} 个文件到 Sunrise/${resTab}`, "ok");
        await loadResources(resTab);
        if (resTab === "shaderpacks" && opts) {
          await loadOptions();
        }
      }
    } catch (err) {
      toast(`导入失败：${String(err)}`, "err");
    } finally {
      resImporting = false;
      input.value = "";
    }
  }

  const ENGINE_LABELS: Record<string, string> = {
    starting: "引擎启动中",
    running: "引擎运行中",
    exited: "引擎已退出",
    failed: "引擎失败",
    orphaned: "引擎孤儿化",
    stopped: "未运行",
    unknown: "状态未知",
  };

  const btnLabel = $derived(
    phase === "configuring"
      ? "配置中…"
      : phase === "starting"
        ? "启动中…"
        : phase === "running"
          ? "■ 停止 Rust 26.3"
          : phase === "stopping"
            ? "停止中…"
            : "▶ 启动 Rust 26.3",
  );

  const btnDisabled = $derived(
    phase === "configuring" || phase === "starting" || phase === "stopping",
  );

  const progPercent = $derived(
    progTotal > 0 ? Math.min(100, Math.round((progCur / progTotal) * 100)) : null,
  );

  async function startRust() {
    if (opts && optDirty) {
      await saveOptions();
    }
    phase = "configuring";
    stageErr = "";
    stage = "一键配置：下载游戏与修补产物（已有部分自动跳过）";
    stageFile = "";
    progCur = 0;
    progTotal = 0;
    rustLog("quartz", "一键配置开始（下载游戏与修补产物，已有部分自动跳过）");
    try {
      const waitDone = new Promise<void>((resolve, reject) => {
        oneClickWaiter = { resolve, reject };
      });
      await invoke("sunrise_one_click", {});
      await waitDone;
    } catch (e) {
      oneClickWaiter = null;
      stageErr = String(e);
      rustLog("err", `一键配置失败：${String(e)}`);
      phase = "idle";
      stage = "";
      return;
    }
    phase = "starting";
    stage = "启动 Rust 26.3 引擎…";
    rustLog(
      "quartz",
      `一键配置完成，启动引擎（${isIos ? "iOS 进程内" : isAndroid ? "安卓 NativeActivity" : "桌面独立进程"}）…`,
    );
    try {
      if (isIos) {
        await invoke("sunrise_embed_launch", {});
      } else if (isAndroid) {
        await invoke("sunrise_native_launch", {});
      } else {
        await invoke("sunrise_launch", { width: 1280, height: 720 });
      }
      phase = "running";
      stage = "引擎启动中（首次进世界需要数秒）";
      rustLog("quartz", "launch 命令返回成功，轮询引擎状态…");
      toast("Rust 26.3 已启动", "ok");
      startEnginePolling();
    } catch (e) {
      stageErr = String(e);
      rustLog("err", `引擎启动失败：${String(e)}`);
      phase = "idle";
      stage = "";
    }
  }

  async function stopRust() {
    phase = "stopping";
    try {
      if (isIos) {
        await invoke("sunrise_embed_stop_cmd", {});
      } else if (isAndroid) {
        await invoke("sunrise_native_stop", {});
      }
      rustLog("quartz", "已请求停止引擎");
    } catch (e) {
      stageErr = String(e);
      rustLog("err", `停止引擎失败：${String(e)}`);
    }
    stopEnginePolling();
    engine = null;
    phase = "idle";
    stage = "";
  }

  async function onButton() {
    if (phase === "running") {
      await stopRust();
      return;
    }
    if (phase !== "idle") return;
    await startRust();
  }

  function startEnginePolling() {
    if (enginePoll) return;
    enginePoll = setInterval(async () => {
      if (!isMobile) return;
      try {
        engine = (await invoke(
          isIos ? "sunrise_embed_state" : "sunrise_native_state",
        )) as EngineStateT;
        if (engine.state === "running") {
          phase = "running";
          stage = "引擎运行中";
        } else if (["exited", "failed", "orphaned"].includes(engine.state)) {
          stopEnginePolling();
          if (isIos) {
            invoke("sunrise_embed_stop_cmd").catch(() => {});
          }
          phase = "idle";
          stage = ENGINE_LABELS[engine.state] ?? "引擎已退出";
          if (engine.state === "failed" || engine.state === "orphaned" || engine.error) {
            void analyzeLatestCrash("sunrise", true);
          }
          if (engine.error) {
            stageErr = engine.error;
            rustLog("err", `引擎异常退出（${engine.state}）：${engine.error}`);
          } else {
            rustLog("err", `引擎异常退出（${engine.state}）`);
          }
        }
      } catch {
        /* 命令缺失等场景静默 */
      }
    }, 1500);
  }

  function stopEnginePolling() {
    if (enginePoll) {
      clearInterval(enginePoll);
      enginePoll = null;
    }
  }

  function handleProgress(p: Record<string, unknown>) {
    if (typeof p.stage === "string" && p.stage) stage = p.stage;
    stageFile = typeof p.file === "string" ? p.file : "";
    if (typeof p.current === "number") progCur = p.current;
    if (typeof p.total === "number") progTotal = p.total;
    const errText = typeof p.error === "string" && p.error ? p.error : "";
    if (errText) stageErr = errText;
    if (p.done === true && oneClickWaiter) {
      const waiter = oneClickWaiter;
      oneClickWaiter = null;
      if (errText) {
        waiter.reject(new Error(errText));
      } else {
        waiter.resolve();
      }
    }
  }

  $effect(() => {
    setSubTitle("Rust 26.3 · 一键启动");
    void invoke<string>("sunrise_get_engine")
      .then((v) => {
        rustEngine = v === "sunrise" ? "sunrise" : "horizon";
      })
      .catch(() => {});
    let disposed = false;
    const listen = async () => {
      try {
        const { listen } = await import("@tauri-apps/api/event");
        const u1 = await listen<Record<string, unknown>>("sunrise://progress", (ev) => {
          handleProgress(ev.payload ?? {});
        });
        if (disposed) {
          u1();
          return;
        }
        unlistenProgress = u1;
      } catch {
        /* 非 Tauri 环境忽略 */
      }
    };
    void listen();
    return () => {
      disposed = true;
      if (oneClickWaiter) {
        oneClickWaiter.reject(new Error("页面已离开，一键配置等待取消"));
        oneClickWaiter = null;
      }
      stopEnginePolling();
      if (unlistenProgress) {
        unlistenProgress();
        unlistenProgress = null;
      }
    };
  });
</script>

<section class="page rust-page">
  <div class="rust-hero card panel">
    <h2 class="rust-title">Rust 26.3</h2>
    <p class="rust-sub">原生 Rust 26.3 双引擎 · 无 JVM · 无 JIT · 一键自动配置</p>

    <div class="engine-switch" role="radiogroup" aria-label="Rust 26.3 引擎核心">
      <button
        type="button"
        class="engine-opt"
        class:active={rustEngine === "horizon"}
        disabled={phase !== "idle" || engineSwitching}
        onclick={() => selectRustEngine("horizon")}
      >
        <span class="engine-name">Horizon 26.3</span>
        <span class="engine-desc">深度整合 · 多版本 WASM 模组</span>
      </button>
      <button
        type="button"
        class="engine-opt"
        class:active={rustEngine === "sunrise"}
        disabled={phase !== "idle" || engineSwitching}
        onclick={() => selectRustEngine("sunrise")}
      >
        <span class="engine-name">Sunrise 26.3</span>
        <span class="engine-desc">原版上游 · 经典引擎</span>
      </button>
    </div>

    {#if activeAccount}
      <div class="acct-pill">
        <span class="acct-name">玩家：{activeAccount.username}</span>
        <span class="badge">
          {activeAccount.kind === "authlib"
            ? "外置登录"
            : activeAccount.kind === "microsoft"
              ? "微软正版"
              : "离线账号"}
        </span>
      </div>
      {#if activeAccount.kind === "authlib"}
        <p class="acct-note">
          启动时会自动同步角色名到 Rust 26.3；外置皮肤与外置正版验证仅 Java 版生效（原生引擎暂不支持 authlib-injector）。
        </p>
      {/if}
    {/if}

    <button
      class="btn btn-primary rust-launch"
      class:rust-running={phase === "running"}
      disabled={btnDisabled}
      onclick={onButton}
    >
      {btnLabel}
    </button>

    {#if progPercent !== null && (phase === "configuring" || phase === "starting")}
      <div
        class="rust-progress"
        role="progressbar"
        aria-valuenow={progPercent}
        aria-valuemin="0"
        aria-valuemax="100"
      >
        <div class="rust-progress-bar" style={`width: ${progPercent}%`}></div>
      </div>
    {:else if phase === "configuring" || phase === "starting"}
      <div class="rust-progress rust-progress-indet">
        <div class="rust-progress-bar"></div>
      </div>
    {/if}

    {#if stage || engine}
      <p class="rust-stage">
        {engine && phase === "running"
          ? `● ${ENGINE_LABELS[engine.state] ?? engine.state}${engine.secs > 0 ? ` · ${Math.round(engine.secs)}s` : ""}`
          : stage}
        {#if stageFile}
          <span class="rust-file">{stageFile}</span>
        {/if}
      </p>
    {/if}

    {#if stageErr}
      <p class="rust-err">{stageErr}</p>
    {/if}

    <p class="rust-hint">
      {isIos
        ? "支持虚拟鼠标与触控操作，可随时切回启动器。"
        : isAndroid
          ? "支持摇杆、虚拟鼠标与触控操作。"
          : "桌面端以独立窗口启动 Rust 26.3。"}
      首次启动需下载引擎与资源，支持断点续传。
    </p>
  </div>

  <!-- 折叠面板 1：Sunrise 引擎高级选项 -->
  <div class="rust-drawer card panel">
    <button class="drawer-head" onclick={toggleOptionsPanel}>
      <span class="drawer-title">⚙ Sunrise 引擎高级选项</span>
      <span class="drawer-sub">画质 · 分辨率缩放 · 剔除优化 · 光影 · 扩展</span>
      <span class="drawer-arrow">{optionsOpen ? "收起 ▲" : "展开 ▼"}</span>
    </button>

    {#if optionsOpen}
      <div class="drawer-body">
        {#if optLoading || !opts}
          <p class="list-note">读取配置中…</p>
        {:else}
          <div class="preset-row">
            <span class="preset-label">一键预设：</span>
            <button class="btn btn-sm" onclick={() => applyQuickPreset("mobile_smooth")}>
              移动端流畅
            </button>
            <button class="btn btn-sm" onclick={() => applyQuickPreset("balanced")}>
              均衡画质
            </button>
            <button class="btn btn-sm" onclick={() => applyQuickPreset("quality")}>
              高画质
            </button>
          </div>

          <div class="chip-row">
            <button
              class="chip"
              class:active={optTab === "video"}
              onclick={() => (optTab = "video")}
            >
              画质与视距
            </button>
            <button
              class="chip"
              class:active={optTab === "perf"}
              onclick={() => (optTab = "perf")}
            >
              性能与剔除
            </button>
            <button
              class="chip"
              class:active={optTab === "effects"}
              onclick={() => (optTab = "effects")}
            >
              超分与光影
            </button>
            <button
              class="chip"
              class:active={optTab === "extras"}
              onclick={() => (optTab = "extras")}
            >
              便捷扩展
            </button>
          </div>

          {#if optTab === "video"}
            <div class="opt-grid">
              <label class="opt-item">
                <span>渲染距离（视距）：<b>{opts.renderDistance} 区块</b></span>
                <input
                  type="range"
                  min="2"
                  max="64"
                  step="1"
                  bind:value={opts.renderDistance}
                  oninput={() => (optDirty = true)}
                />
              </label>

              <label class="opt-item">
                <span>模拟距离：<b>{opts.simulationDistance} 区块</b></span>
                <input
                  type="range"
                  min="5"
                  max="32"
                  step="1"
                  bind:value={opts.simulationDistance}
                  oninput={() => (optDirty = true)}
                />
              </label>

              <label class="opt-item">
                <span>分辨率缩放：<b>{opts.resolutionScale}%</b></span>
                <input
                  type="range"
                  min="50"
                  max="200"
                  step="5"
                  bind:value={opts.resolutionScale}
                  oninput={() => (optDirty = true)}
                />
              </label>

              <label class="opt-item">
                <span>最大帧率：<b>{opts.maxFps >= 260 ? "无限制" : `${opts.maxFps} FPS`}</b></span>
                <input
                  type="range"
                  min="10"
                  max="260"
                  step="10"
                  bind:value={opts.maxFps}
                  oninput={() => (optDirty = true)}
                />
              </label>

              <label class="opt-item">
                <span>视野（FOV）：<b>{opts.fov}°</b></span>
                <input
                  type="range"
                  min="30"
                  max="110"
                  step="1"
                  bind:value={opts.fov}
                  oninput={() => (optDirty = true)}
                />
              </label>

              <label class="opt-item">
                <span>亮度：<b>{Math.round(opts.gamma * 100)}%</b></span>
                <input
                  type="range"
                  min="0"
                  max="1"
                  step="0.05"
                  bind:value={opts.gamma}
                  oninput={() => (optDirty = true)}
                />
              </label>

              <label class="opt-item">
                <span>界面缩放（GUI Scale）</span>
                <select bind:value={opts.guiScale} onchange={() => (optDirty = true)}>
                  <option value={0}>自动</option>
                  <option value={1}>1x</option>
                  <option value={2}>2x</option>
                  <option value={3}>3x</option>
                  <option value={4}>4x</option>
                  <option value={5}>5x</option>
                  <option value={6}>6x</option>
                </select>
              </label>

              <label class="opt-item">
                <span>图像品质</span>
                <select bind:value={opts.graphicsPreset} onchange={() => (optDirty = true)}>
                  <option value="fast">流畅（Fast）</option>
                  <option value="fancy">高品质（Fancy）</option>
                  <option value="fabulous">极佳（Fabulous）</option>
                  <option value="custom">自定义</option>
                </select>
              </label>

              <label class="opt-item">
                <span>云层渲染</span>
                <select bind:value={opts.clouds} onchange={() => (optDirty = true)}>
                  <option value="false">关闭</option>
                  <option value="fast">流畅（平面）</option>
                  <option value="true">高品质（立体）</option>
                </select>
              </label>

              <label class="opt-item">
                <span>粒子效果</span>
                <select bind:value={opts.particles} onchange={() => (optDirty = true)}>
                  <option value={0}>全部</option>
                  <option value={1}>少量</option>
                  <option value={2}>最少</option>
                </select>
              </label>

              <label class="opt-item">
                <span>Mipmap 级别：<b>{opts.mipmapLevels}</b></span>
                <input
                  type="range"
                  min="0"
                  max="4"
                  step="1"
                  bind:value={opts.mipmapLevels}
                  oninput={() => (optDirty = true)}
                />
              </label>

              <label class="opt-check">
                <input type="checkbox" bind:checked={opts.vsync} onchange={() => (optDirty = true)} />
                <span>垂直同步（VSync）</span>
              </label>
              <label class="opt-check">
                <input
                  type="checkbox"
                  bind:checked={opts.smoothLighting}
                  onchange={() => (optDirty = true)}
                />
                <span>平滑光照（AO）</span>
              </label>
              <label class="opt-check">
                <input
                  type="checkbox"
                  bind:checked={opts.entityShadows}
                  onchange={() => (optDirty = true)}
                />
                <span>实体阴影</span>
              </label>
            </div>
          {:else if optTab === "perf"}
            <div class="opt-grid">
              <label class="opt-item">
                <span>Sunrise 画质档位</span>
                <select bind:value={opts.preset} onchange={() => (optDirty = true)}>
                  <option value="full_performance">极致性能</option>
                  <option value="performance">性能优先</option>
                  <option value="balanced">均衡</option>
                  <option value="quality">画质优先</option>
                  <option value="ultra">极致画质</option>
                  <option value="custom">自定义</option>
                </select>
              </label>

              <label class="opt-item">
                <span>LOD 远景距离：<b>{opts.lodDistance === 0 ? "关闭" : `${opts.lodDistance} 区块`}</b></span>
                <input
                  type="range"
                  min="0"
                  max="256"
                  step="8"
                  bind:value={opts.lodDistance}
                  oninput={() => (optDirty = true)}
                />
              </label>

              <label class="opt-item">
                <span>远景细节</span>
                <select bind:value={opts.farDetail} onchange={() => (optDirty = true)}>
                  <option value="full">完整</option>
                  <option value="reduced">精简（省性能）</option>
                </select>
              </label>

              <label class="opt-item">
                <span>目标帧率（动态分辨率）：<b>{opts.targetFps} FPS</b></span>
                <input
                  type="range"
                  min="30"
                  max="120"
                  step="10"
                  bind:value={opts.targetFps}
                  oninput={() => (optDirty = true)}
                />
              </label>

              <label class="opt-item">
                <span>GPU 剔除</span>
                <select bind:value={opts.gpuCulling} onchange={() => (optDirty = true)}>
                  <option value="false">关闭</option>
                  <option value="auto">自动</option>
                  <option value="true">强制开启</option>
                </select>
              </label>

              <label class="opt-item">
                <span>实体剔除</span>
                <select bind:value={opts.entityCulling} onchange={() => (optDirty = true)}>
                  <option value="off">关闭</option>
                  <option value="sync">同步</option>
                  <option value="async">异步（推荐）</option>
                </select>
              </label>

              <label class="opt-item">
                <span>粒子剔除</span>
                <select bind:value={opts.particleCulling} onchange={() => (optDirty = true)}>
                  <option value="off">关闭</option>
                  <option value="sync">同步</option>
                  <option value="async">异步（推荐）</option>
                </select>
              </label>

              <label class="opt-item">
                <span>树叶剔除</span>
                <select bind:value={opts.leafCulling} onchange={() => (optDirty = true)}>
                  <option value="off">关闭</option>
                  <option value="hidden">隐藏背面</option>
                  <option value="solid">实心化</option>
                  <option value="solid_aggressive">激进实心</option>
                  <option value="hollow">空心</option>
                </select>
              </label>

              <label class="opt-item">
                <span>工作线程数：<b>{opts.workers === 0 ? "自动" : opts.workers}</b></span>
                <input
                  type="range"
                  min="0"
                  max="16"
                  step="1"
                  bind:value={opts.workers}
                  oninput={() => (optDirty = true)}
                />
              </label>

              <label class="opt-item">
                <span>并行刻（Parallel Tick）</span>
                <select bind:value={opts.parallelTick} onchange={() => (optDirty = true)}>
                  <option value="off">关闭</option>
                  <option value="auto">自动</option>
                  <option value="on">开启</option>
                </select>
              </label>

              <label class="opt-check">
                <input
                  type="checkbox"
                  bind:checked={opts.dynamicResolution}
                  onchange={() => (optDirty = true)}
                />
                <span>动态分辨率（保帧率）</span>
              </label>
              <label class="opt-check">
                <input
                  type="checkbox"
                  bind:checked={opts.caveCulling}
                  onchange={() => (optDirty = true)}
                />
                <span>洞穴剔除</span>
              </label>
              <label class="opt-check">
                <input
                  type="checkbox"
                  bind:checked={opts.batteryMode}
                  onchange={() => (optDirty = true)}
                />
                <span>移动端省电模式</span>
              </label>
              <label class="opt-check">
                <input
                  type="checkbox"
                  bind:checked={opts.batchTranslucent}
                  onchange={() => (optDirty = true)}
                />
                <span>半透明批处理</span>
              </label>
              <label class="opt-check">
                <input
                  type="checkbox"
                  bind:checked={opts.shadowCache}
                  onchange={() => (optDirty = true)}
                />
                <span>阴影缓存</span>
              </label>
            </div>
          {:else if optTab === "effects"}
            <div class="opt-grid">
              <label class="opt-item">
                <span>光影包（shaderpacks/）</span>
                <select bind:value={opts.pickedShaderPack} onchange={() => (optDirty = true)}>
                  <option value="">不使用光影</option>
                  {#each opts.availableShaderPacks as sp (sp)}
                    <option value={sp}>{sp}</option>
                  {/each}
                </select>
              </label>

              <label class="opt-item">
                <span>超分辨率（Upscaling）</span>
                <select bind:value={opts.upscaling} onchange={() => (optDirty = true)}>
                  <option value="native">原生</option>
                  <option value="quality">质量</option>
                  <option value="balanced">均衡</option>
                  <option value="performance">性能</option>
                  <option value="ultraPerformance">超高性能</option>
                </select>
              </label>

              <label class="opt-item">
                <span>帧生成</span>
                <select bind:value={opts.frameGeneration} onchange={() => (optDirty = true)}>
                  <option value="off">关闭</option>
                  <option value="fsr3.1">FSR 3.1（非 Apple）</option>
                  <option value="metalfx">MetalFX（Apple）</option>
                </select>
              </label>

              <label class="opt-item">
                <span>HDR 显示</span>
                <select bind:value={opts.hdr} onchange={() => (optDirty = true)}>
                  <option value="false">关闭</option>
                  <option value="auto">自动</option>
                  <option value="true">开启</option>
                </select>
              </label>

              <label class="opt-check">
                <input type="checkbox" bind:checked={opts.fxaa} onchange={() => (optDirty = true)} />
                <span>FXAA 抗锯齿</span>
              </label>
              <label class="opt-check">
                <input type="checkbox" bind:checked={opts.taa} onchange={() => (optDirty = true)} />
                <span>TAA 时域抗锯齿</span>
              </label>
              <label class="opt-check">
                <input type="checkbox" bind:checked={opts.sky} onchange={() => (optDirty = true)} />
                <span>天空渲染</span>
              </label>
              <label class="opt-check">
                <input type="checkbox" bind:checked={opts.fog} onchange={() => (optDirty = true)} />
                <span>雾效</span>
              </label>
              <label class="opt-check">
                <input
                  type="checkbox"
                  bind:checked={opts.weather}
                  onchange={() => (optDirty = true)}
                />
                <span>雨雪天气</span>
              </label>
              <label class="opt-check">
                <input
                  type="checkbox"
                  bind:checked={opts.animatedTextures}
                  onchange={() => (optDirty = true)}
                />
                <span>动态材质动画</span>
              </label>
            </div>
          {:else}
            <div class="opt-grid">
              <label class="opt-check">
                <input
                  type="checkbox"
                  bind:checked={opts.fullbright}
                  onchange={() => (optDirty = true)}
                />
                <span>全亮（夜视 Gamma 增强）</span>
              </label>
              <label class="opt-check">
                <input
                  type="checkbox"
                  bind:checked={opts.dynamicLights}
                  onchange={() => (optDirty = true)}
                />
                <span>手持动态光源（火把照明）</span>
              </label>
              <label class="opt-check">
                <input
                  type="checkbox"
                  bind:checked={opts.hideBlockParticles}
                  onchange={() => (optDirty = true)}
                />
                <span>隐藏破坏方块粒子</span>
              </label>
              <label class="opt-check">
                <input type="checkbox" bind:checked={opts.sort} onchange={() => (optDirty = true)} />
                <span>一键背包/箱子整理</span>
              </label>
              <label class="opt-check">
                <input
                  type="checkbox"
                  bind:checked={opts.mouseTweaks}
                  onchange={() => (optDirty = true)}
                />
                <span>鼠标手势拖拽整理（Mouse Tweaks）</span>
              </label>
              <label class="opt-check">
                <input
                  type="checkbox"
                  bind:checked={opts.pregen}
                  onchange={() => (optDirty = true)}
                />
                <span>区块预生成</span>
              </label>
            </div>
          {/if}

          <div class="drawer-actions">
            <button
              class="btn btn-sm btn-primary"
              disabled={optSaving}
              onclick={saveOptions}
            >
              {optSaving ? "保存中…" : optDirty ? "保存修改 *" : "保存配置"}
            </button>
            <button class="btn btn-sm btn-ghost" onclick={loadOptions}>重新读取</button>
          </div>
        {/if}
      </div>
    {/if}
  </div>

  <!-- 折叠面板 2：Sunrise 资源管理 -->
  <div class="rust-drawer card panel">
    <button class="drawer-head" onclick={toggleResourcesPanel}>
      <span class="drawer-title">📦 Sunrise 资源管理</span>
      <span class="drawer-sub">模组 · 资源包 · 光影 · 存档 · 截图（支持本地导入）</span>
      <span class="drawer-arrow">{resourcesOpen ? "收起 ▲" : "展开 ▼"}</span>
    </button>

    {#if resourcesOpen}
      <div class="drawer-body">
        <div class="chip-row">
          {#each RES_TABS as t (t.id)}
            <button
              class="chip"
              class:active={resTab === t.id}
              onclick={() => switchResTab(t.id)}
            >
              {t.label}
            </button>
          {/each}
        </div>

        <div class="res-toolbar">
          <input
            bind:this={fileInputEl}
            type="file"
            multiple
            accept={RES_TABS.find((t) => t.id === resTab)?.accept ?? "*"}
            style="display:none"
            onchange={onImportFiles}
          />
          <button
            class="btn btn-sm btn-primary"
            disabled={resImporting}
            onclick={() => fileInputEl?.click()}
          >
            {resImporting ? "导入中…" : "+ 导入本地文件"}
          </button>
          {#if resTab === "mods"}
            <button class="btn btn-sm btn-ghost" onclick={openRustModDownload}>
              前往下载 Rust 模组
            </button>
          {/if}
          <button class="btn btn-sm btn-ghost" onclick={() => loadResources(resTab)}>
            刷新
          </button>
          <span class="res-count">共 {resList.length} 项</span>
        </div>

        <div class="version-list">
          {#if resLoading}
            <div class="list-note">读取中…</div>
          {:else if resList.length === 0}
            <div class="list-note">
              暂无文件，可点上方「导入本地文件」或「前往下载 Rust 模组」安装（安装后游戏主界面与「选项 → 模组」均可见）
            </div>
          {:else}
            {#each resList as item (item.name)}
              <div class="v-row">
                <span class="v-name" style="min-width:auto" class:disabled-item={item.disabled}>
                  {item.name}
                </span>
                <span class="v-badges">
                  {bytes(item.sizeBytes)}
                  {#if item.compatBadge}
                    <span
                      class="badge {item.compatLevel === 'err' ? 'badge-err' : item.compatLevel === 'warn' ? 'badge-warn' : 'badge-ok'}"
                      title={item.compatNote ?? ""}
                    >
                      {item.compatBadge}
                    </span>
                  {/if}
                  {#if item.disabled}
                    <span class="badge badge-warn">已禁用</span>
                  {/if}
                </span>
                <span class="v-actions">
                  {#if (resTab === "mods" || resTab === "resourcepacks" || resTab === "shaderpacks") && !item.isDir}
                    <button class="btn btn-sm" onclick={() => toggleResItem(item.name)}>
                      {item.disabled ? "启用" : "禁用"}
                    </button>
                  {/if}
                  {#if resTab === "screenshots" && !item.isDir}
                    <button class="btn btn-sm" onclick={() => void viewSunriseShot(item.name)}>
                      查看
                    </button>
                  {/if}
                  <button
                    class="btn btn-sm btn-danger"
                    onclick={() => deleteResItem(item.name)}
                  >
                    删除
                  </button>
                </span>
              </div>
            {/each}
          {/if}
        </div>
      </div>
    {/if}
  </div>

  {#if shotPreview}
    <div class="shot-modal" role="dialog" aria-modal="true" onclick={() => (shotPreview = null)}>
      <div class="shot-card card panel" onclick={(e) => e.stopPropagation()}>
        <div class="drawer-actions" style="border-top:0;padding-top:0;justify-content:space-between">
          <b>{shotPreview.name}</b>
          <button class="btn btn-sm btn-ghost" onclick={() => (shotPreview = null)}>关闭</button>
        </div>
        <img src={shotPreview.url} alt={shotPreview.name} class="shot-img" />
      </div>
    </div>
  {/if}
</section>

<style>
  .rust-page {
    display: flex;
    flex-direction: column;
    gap: 12px;
    align-items: center;
  }
  .rust-hero {
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
    gap: 10px;
    padding: 30px 22px;
    width: 100%;
    max-width: 680px;
  }
  .rust-title {
    margin: 0;
    font-size: 26px;
    letter-spacing: 0.5px;
  }
  .rust-sub {
    margin: 0 0 4px;
    color: var(--text-dim);
    font-size: 13px;
  }
  .acct-pill {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    padding: 4px 12px;
    border-radius: 999px;
    background: var(--bg-inset);
    font-size: 12.5px;
  }
  .acct-name {
    font-weight: 600;
  }
  .acct-note {
    margin: 0;
    max-width: 480px;
    font-size: 11.5px;
    line-height: 1.5;
    color: var(--text-faint);
  }
  .rust-launch {
    width: 100%;
    max-width: 360px;
    min-height: 52px;
    font-size: 17px;
    font-weight: 600;
    border-radius: 12px;
    margin-top: 4px;
  }
  .rust-launch:disabled {
    opacity: 0.6;
  }
  .rust-running {
    background: var(--danger, #c04040);
  }
  .rust-progress {
    width: 100%;
    max-width: 360px;
    height: 6px;
    border-radius: 3px;
    background: color-mix(in srgb, var(--text-dim) 20%, transparent);
    overflow: hidden;
  }
  .rust-progress-bar {
    height: 100%;
    background: var(--primary, #4a90d9);
    border-radius: 3px;
    transition: width 0.3s ease;
  }
  .rust-progress-indet .rust-progress-bar {
    width: 40%;
    animation: rust-indet 1.2s ease-in-out infinite;
  }
  @keyframes rust-indet {
    0% { margin-left: -40%; }
    100% { margin-left: 100%; }
  }
  .rust-stage {
    margin: 4px 0 0;
    font-size: 13px;
    color: var(--text-dim);
    word-break: break-all;
  }
  .rust-file {
    display: block;
    font-size: 11px;
    opacity: 0.8;
    margin-top: 2px;
  }
  .rust-err {
    margin: 2px 0 0;
    font-size: 13px;
    color: #e06060;
    word-break: break-all;
    white-space: pre-wrap;
    text-align: left;
    max-width: 100%;
  }
  .rust-hint {
    margin: 6px 0 0;
    font-size: 12px;
    line-height: 1.7;
    color: var(--text-dim);
    opacity: 0.85;
  }

  /* 折叠抽屉 */
  .rust-drawer {
    width: 100%;
    max-width: 680px;
    padding: 0;
    overflow: hidden;
  }
  .drawer-head {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 14px 18px;
    background: transparent;
    border: 0;
    color: var(--text);
    cursor: pointer;
    text-align: left;
  }
  .drawer-head:hover {
    background: var(--bg-hover);
  }
  .drawer-title {
    font-size: 14.5px;
    font-weight: 700;
    white-space: nowrap;
  }
  .drawer-sub {
    font-size: 12px;
    color: var(--text-faint);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    flex: 1;
  }
  .drawer-arrow {
    font-size: 12px;
    color: var(--text-dim);
    white-space: nowrap;
  }
  .drawer-body {
    padding: 4px 18px 18px;
    border-top: var(--border-w) solid var(--border-dim);
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .preset-row {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 8px;
  }
  .preset-label {
    font-size: 12.5px;
    color: var(--text-dim);
  }
  .opt-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
    gap: 12px 16px;
  }
  .opt-item {
    display: flex;
    flex-direction: column;
    gap: 5px;
    font-size: 12.5px;
    color: var(--text-dim);
  }
  .opt-item b {
    color: var(--text);
  }
  .opt-check {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 13px;
    color: var(--text);
    cursor: pointer;
    padding: 4px 0;
  }
  .drawer-actions {
    display: flex;
    align-items: center;
    gap: 8px;
    padding-top: 6px;
    border-top: var(--border-w) solid var(--border-dim);
  }
  .res-toolbar {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .res-count {
    margin-left: auto;
    font-size: 12px;
    color: var(--text-faint);
  }
  .disabled-item {
    opacity: 0.55;
    text-decoration: line-through;
  }
  .shot-modal {
    position: fixed;
    inset: 0;
    z-index: 90;
    background: rgba(0, 0, 0, 0.72);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 16px;
  }
  .shot-card {
    max-width: min(92vw, 900px);
    max-height: 90vh;
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 14px;
  }
  .shot-img {
    max-width: 100%;
    max-height: 76vh;
    object-fit: contain;
    border-radius: 8px;
  }
  .engine-switch {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 8px;
    width: 100%;
    max-width: 420px;
    margin: 4px auto 8px;
  }
  .engine-opt {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 2px;
    padding: 8px 12px;
    border-radius: 10px;
    border: 1px solid var(--border, rgba(255, 255, 255, 0.14));
    background: var(--surface-2, rgba(255, 255, 255, 0.04));
    color: inherit;
    text-align: left;
    cursor: pointer;
    transition: border-color 0.15s ease, background 0.15s ease;
  }
  .engine-opt.active {
    border-color: var(--accent, #7c9cff);
    background: color-mix(in srgb, var(--accent, #7c9cff) 16%, transparent);
  }
  .engine-opt:disabled {
    opacity: 0.6;
    cursor: not-allowed;
  }
  .engine-name {
    font-weight: 600;
    font-size: 0.9rem;
  }
  .engine-desc {
    font-size: 0.74rem;
    opacity: 0.75;
  }
</style>
