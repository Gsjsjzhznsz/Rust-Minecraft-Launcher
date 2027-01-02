<script lang="ts">
  import { fade } from "svelte/transition";
  import Icon from "../components/Icon.svelte";
  import ControlManage from "../components/ControlManage.svelte";
  import ProgressCard from "../components/ProgressCard.svelte";
  import {
    setSubTitle,
    deleteLwjgl,
    deleteRenderer,
    downloadLwjgl,
    downloadRenderer,
    downloadJavaRuntime,
    importJavaRuntimePack,
    envState,
    mirrorState,
    refreshMirrorSources,
    setMirrorSources,
    permBanners,
    refreshAssetsStatus,
    refreshJavaRuntimes,
    javaState,
    repairAssets,
    requestPermission,
    rendererState,
    rtState,
    saveJvmArgs,
    saveJvmAutoTune,
    saveAutoMemory,
    saveMemorySetting,
    saveDownloadThreads,
    saveVersionIsolation,
    saveSkipIntegrityCheck,
    saveGameLangSync,
    saveTelemetryEnabled,
    saveUpscaleSettings,
    saveVerboseLog,
    settingsState,
    switchRenderer,
  } from "../store.svelte";
  import ThemePicker from "../components/ThemePicker.svelte";
  import PluginStudio from "../components/PluginStudio.svelte";
  import { LANGS, i18nState, getLangLabel, setLang } from "../i18n";
  import { feedbackState, setSfx, setHaptics } from "../feedback.svelte";
  import { quartzDispatch, type GraphicsSettings, type InputSettings } from "../quartz-api";
  import { toast } from "../store.svelte";

  type Sec =
    | "renderer"
    | "resources"
    | "game"
    | "gamepad"
    | "launcher"
    | "java"
    | "controlmanage"
    | "plugins"
    | "about";
  let sec = $state<Sec>("game");
  let showAdvancedGame = $state(false);
  let showAdvancedRender = $state(false);

  const sections: { id: Sec; label: string; icon: string; division?: boolean }[] = [
    { id: "game", label: "游戏", icon: "play" },
    { id: "renderer", label: "渲染器", icon: "gpu" },
    { id: "resources", label: "资源", icon: "download" },
    { id: "java", label: "Java 管理", icon: "coffee" },
    { id: "launcher", label: "启动器", icon: "settings", division: true },
    { id: "controlmanage", label: "控制管理", icon: "sliders" },
    { id: "gamepad", label: "键鼠与手柄", icon: "gamepad" },
    { id: "plugins", label: "插件系统", icon: "puzzle", division: true },
    { id: "about", label: "关于", icon: "info" },
  ];
  const secFullNames: Record<Sec, string> = {
    renderer: "渲染设置",
    resources: "外部资源",
    game: "游戏设置",
    gamepad: "键鼠与手柄",
    launcher: "启动器设置",
    java: "Java 管理",
    controlmanage: "控制管理",
    plugins: "插件系统",
    about: "关于",
  };
  const installedRenderers = $derived(envState.renderers.filter((r) => r.installed));
  $effect(() => {
    setSubTitle(secFullNames[sec]);
  });

  const currentLang = $derived(i18nState.pref);
  const resolvedLangLabel = $derived(getLangLabel(i18nState.lang));
  let jvmInput = $state("");
  let memSlider = $state(1024);
  let jvmInit = $state(false);

  $effect(() => {
    if (!jvmInit && settingsState.memory > 0) {
      jvmInput = settingsState.jvmArgs;
      memSlider = settingsState.memory;
      jvmInit = true;
    }
  });
  $effect(() => {
    if (settingsState.autoMemory && settingsState.memory > 0) {
      memSlider = settingsState.memory;
    }
  });

  const MEM_PRESETS = [1024, 2048, 3072, 4096, 6144, 8192];
  const JVM_TUNE_PROFILES = [
    { id: "auto", label: "智能自动" },
    { id: "low_mem", label: "低内存防闪退" },
    { id: "balanced", label: "均衡低卡顿" },
    { id: "high_fps", label: "高帧率低停顿" },
  ] as const;
  let showJvmTuneArgs = $state(false);
  let showUpscaleAdvanced = $state(false);
  const METALFX_COLOR_MODES = [
    { id: "perceptual", label: "感知 (推荐)" },
    { id: "linear", label: "线性" },
    { id: "hdr", label: "HDR" },
  ] as const;
  function resetUpscaleAdvanced() {
    void saveUpscaleSettings({
      customRenderScale: null,
      metalfxColorMode: "perceptual",
      fsrRcasDenoise: true,
      fgAntiJelly: 0.7,
      fgFlowSmoothness: 0.65,
      fgDisoccThreshold: 0.18,
      fgHudProtection: 0.65,
      fgMaxMotionPx: 48,
    });
  }
  const memPercent = $derived(((memSlider - 512) / (8192 - 512)) * 100);
  const memDirty = $derived(settingsState.memory > 0 && memSlider !== settingsState.memory);

  function onMemInput(e: Event) {
    memSlider = Number((e.target as HTMLInputElement).value);
  }
  function pickMemPreset(mb: number) {
    memSlider = mb;
    void saveMemorySetting(mb);
  }

  /* ---- 下载源镜像三档 ---- */
  const MIRROR_OPTIONS = [
    { id: "auto", label: "自动" },
    { id: "official", label: "官方" },
    { id: "mirror", label: "镜像" },
  ] as const;
  const mirrorBadge = $derived.by(() => {
    const v = `${mirrorState.gameSource}/${mirrorState.addonSource}`;
    if (v === "auto/auto") return { cls: "ok", text: "自动（镜像优先）" };
    if (v.includes("official")) return { cls: "dim", text: "仅官方" };
    return { cls: "info", text: "镜像优先" };
  });
  function applyMirror(game: "auto" | "official" | "mirror", addon: "auto" | "official" | "mirror") {
    void setMirrorSources(game, addon);
  }
  void refreshMirrorSources;
  void refreshAssetsStatus;
  void refreshJavaRuntimes;

  /* ---- 动画速度三档 ---- */
  const MOTION_OPTIONS = [
    { id: "slow", label: "慢" },
    { id: "normal", label: "标准" },
    { id: "fast", label: "快" },
  ] as const;
  type MotionSpeed = (typeof MOTION_OPTIONS)[number]["id"];
  const MOTION_KEY = "quartz.motionSpeed";
  function loadMotionSpeed(): MotionSpeed {
    return (window.localStorage.getItem(MOTION_KEY) as MotionSpeed) || "normal";
  }
  let motionSpeed = $state<MotionSpeed>(loadMotionSpeed());
  function setMotionSpeed(v: MotionSpeed) {
    motionSpeed = v;
    window.localStorage.setItem(MOTION_KEY, v);
    document.documentElement.dataset.motion = v;
  }
  $effect(() => {
    document.documentElement.dataset.motion = motionSpeed;
  });

  /* ---- 全屏 ---- */
  const UPSCALE_BACKENDS = [
    { id: "off", label: "关闭" },
    { id: "auto", label: "自动（按平台）" },
    { id: "metalFx", label: "MetalFX（Apple）" },
    { id: "fsr31", label: "FSR 3.1（非 Apple）" },
  ] as const;
  const UPSCALE_QUALITIES = [
    { id: "native", label: "原生 100%" },
    { id: "ultraQuality", label: "超高质量 77%" },
    { id: "quality", label: "质量 67%" },
    { id: "balanced", label: "平衡 59%" },
    { id: "performance", label: "性能 50%" },
  ] as const;
  const FRAME_GEN_MIN_FPS = [25, 30, 35, 45, 60] as const;

  const MG_BACKENDS = [
    { id: "vulkan", label: "DirectVulkan（推荐）" },
    { id: "gles", label: "DirectGLES" },
    { id: "opengl40", label: "OpenGL 4.0" },
  ] as const;
  const MC26_BACKENDS = [
    { id: "auto", label: "自动（随渲染器）" },
    { id: "opengl", label: "OpenGL (GL)" },
    { id: "vulkan", label: "Vulkan (VK)" },
  ] as const;
  const FPS_CAPS = [0, 60, 90, 120, 144] as const;

  let gfx = $state<GraphicsSettings>({
    resolutionScale: 1.0,
    mobileglBackend: "vulkan",
    mc26GraphicsBackend: "auto",
    vsync: true,
    maxFps: 0,
    nativeRetina: true,
  });
  let inp = $state<InputSettings>({
    keyboardMouseEnabled: true,
    autoHideTouchControls: true,
    pointerCapture: true,
    mouseSensitivity: 1.0,
    scrollSpeed: 1.0,
    invertScroll: false,
    swapCmdCtrl: false,
    enableSideButtons: true,
    gamepadEnabled: true,
    sdlDirectInput: true,
  });
  let showDonateQr = $state(false);
  async function copyQqGroup() {
    try {
      await navigator.clipboard.writeText("1126547426");
      toast("已复制 QQ 群号：1126547426", "ok");
    } catch {
      toast("QQ 群号：1126547426", "info");
    }
  }
  let unifiedLoaded = $state(false);

  $effect(() => {
    if (unifiedLoaded) return;
    unifiedLoaded = true;
    void quartzDispatch<GraphicsSettings>("graphics.settings_get")
      .then((g) => { if (g && typeof g.resolutionScale === "number") gfx = { ...gfx, ...g }; })
      .catch(() => {});
    void quartzDispatch<InputSettings>("input.settings_get")
      .then((x) => { if (x && typeof x.keyboardMouseEnabled === "boolean") inp = { ...inp, ...x }; })
      .catch(() => {});
  });

  async function patchGfx(patch: Partial<GraphicsSettings>) {
    gfx = { ...gfx, ...patch };
    try {
      const next = await quartzDispatch<GraphicsSettings>("graphics.settings_update", patch as Record<string, unknown>);
      gfx = { ...gfx, ...next };
    } catch (e) {
      toast(`画质设置保存失败：${e}`, "err");
    }
  }

  async function patchInput(patch: Partial<InputSettings>) {
    inp = { ...inp, ...patch };
    try {
      const next = await quartzDispatch<InputSettings>("input.settings_update", patch as Record<string, unknown>);
      inp = { ...inp, ...next };
    } catch (e) {
      toast(`外设设置保存失败：${e}`, "err");
    }
  }

  let isFullscreen = $state(!!document.fullscreenElement);
  async function toggleFullscreen() {
    try {
      if (document.fullscreenElement) {
        await document.exitFullscreen();
        isFullscreen = false;
      } else {
        await document.documentElement.requestFullscreen();
        isFullscreen = true;
      }
    } catch {
      /* 忽略受限环境 */
    }
  }
</script>

<section class="page page-wide">
  <div class="page-head rise" style="--i:0">
    <h2>设置</h2>
    <p class="page-sub">内存、渲染器、Java、主题与下载源。</p>
  </div>

  <div class="set-layout rise" style="--i:1">
    <nav class="set-rail card panel" aria-label="设置分区">
      {#each sections as s (s.id)}
        {#if s.division}
          <div class="set-rail-divider"></div>
        {/if}
        <button class="set-rail-item" class:active={sec === s.id} onclick={() => (sec = s.id)}>
          <Icon name={s.icon} />
          <span>{s.label}</span>
        </button>
      {/each}
    </nav>

    <div class="set-rail-mobile chip-row">
      {#each sections as s (s.id)}
        <button class="chip" class:active={sec === s.id} onclick={() => (sec = s.id)}>
          {s.label}
        </button>
      {/each}
    </div>

    <div class="set-content">
      <!-- 游戏分区 -->
      {#if sec === "game"}
        <div class="card panel rise" style="--i:1">
          <div class="card-title-row">
            <Icon name="bars" />
            <h3>游戏内存分配</h3>
            <span class="badge badge-{memDirty ? 'warn' : 'ok'}">
              {settingsState.autoMemory && !memDirty ? `自动 · ${settingsState.memory} MB` : `${memSlider} MB`}
            </span>
          </div>
          <div class="chip-row" style="margin-bottom:12px">
            <button
              class="chip"
              class:active={settingsState.autoMemory && !memDirty}
              onclick={() => void saveAutoMemory(true)}
            >
              自动调整
            </button>
            {#each MEM_PRESETS as mb (mb)}
              <button
                class="chip"
                class:active={!settingsState.autoMemory && memSlider === mb}
                onclick={() => pickMemPreset(mb)}
              >
                {mb / 1024} GB
              </button>
            {/each}
          </div>
          <input
            type="range"
            min="512"
            max="8192"
            step="256"
            value={memSlider}
            style="--mem-p: {memPercent}%"
            oninput={onMemInput}
          />
          <p class="hint">
            {#if settingsState.autoMemory && !memDirty}
              已开启自动调整：按设备物理内存与 iOS/Android 安全余量动态分配（当前 {settingsState.memory} MB）；拖动滑块或点击具体档位可切回手动。
            {:else}
              建议：原版 1–2 GB，大型整合包 3–4 GB 以上（范围 512–8192 MB），或点击「自动调整」按设备自动分配。
            {/if}
          </p>
          <div style="margin-top:10px">
            <button
              class="btn btn-sm btn-primary"
              onclick={() => saveMemorySetting(memSlider)}
            >
              {memDirty
                ? `保存手动内存 (${memSlider} MB)`
                : settingsState.autoMemory
                  ? "锁定当前值为手动"
                  : "保存内存设置"}
            </button>
          </div>
        </div>

        <div class="card panel rise" style="--i:2">
          <div class="card-title-row">
            <Icon name="download" />
            <h3>下载与版本隔离</h3>
          </div>
          <div class="kv">
            <span class="kv-key">下载并发线程</span>
            <span class="kv-val">
              {settingsState.downloadThreads > 0
                ? `${settingsState.downloadThreads} 线程`
                : "自动（最高 256 并发）"}
            </span>
          </div>
          <div class="chip-row">
            {#each [0, 64, 128, 256, 512, 1024] as t (t)}
              <button
                class="chip"
                class:active={settingsState.downloadThreads === t}
                onclick={() => saveDownloadThreads(t)}
              >
                {t === 0 ? "自动" : `${t} 线程`}
              </button>
            {/each}
          </div>
          <p class="hint">网络不稳定时可适当调低。</p>

          <div class="set-switch-row" style="margin-top:12px">
            <div class="set-switch-info">
              <div class="set-switch-title">版本隔离</div>
              <div class="set-switch-sub">
                {settingsState.versionIsolation
                  ? "已开启：各版本独立保存存档、模组与配置"
                  : "已关闭：所有版本共用 .minecraft 目录"}
              </div>
            </div>
            <button
              type="button"
              role="switch"
              class="qz-switch"
              class:on={settingsState.versionIsolation}
              aria-checked={settingsState.versionIsolation}
              aria-label="切换版本隔离"
              onclick={() => saveVersionIsolation(!settingsState.versionIsolation)}
            >
              <span class="qz-switch-thumb"></span>
            </button>
          </div>
        </div>

        <div class="adv-disclosure-bar">
          <button
            class="btn btn-sm btn-ghost adv-disclosure-btn"
            onclick={() => (showAdvancedGame = !showAdvancedGame)}
            aria-expanded={showAdvancedGame}
          >
            <span>{showAdvancedGame ? "▾ 收起高级与开发者选项" : "▸ 展开高级与开发者选项（JVM 调优 / 自定义参数 / 文件完整性）"}</span>
          </button>
        </div>

        {#if showAdvancedGame}
        <div class="card panel rise" style="--i:3">
          <div class="card-title-row">
            <Icon name="spark" />
            <h3>JVM 自动调优</h3>
            <span class="badge badge-{settingsState.jvmAutoTune ? 'ok' : 'dim'}">
              {settingsState.jvmAutoTune
                ? (settingsState.jvmTunePreview?.resolvedLabel ?? "已开启")
                : "已关闭"}
            </span>
          </div>
          <p class="page-sub">
            启动游戏时自动探测设备内存、CPU 核数、系统平台与 Java 版本，注入无冲突的低卡顿 GC 参数；若下方填写了自定义 GC 参数，自动以自定义优先。
          </p>
          <div class="set-switch-row" style="margin-top:8px">
            <div class="set-switch-info">
              <div class="set-switch-title">启用自动调优（推荐）</div>
              <div class="set-switch-sub">
                {settingsState.jvmAutoTune
                  ? (settingsState.jvmTunePreview?.reason ?? "已开启：启动时自动生成最优 GC 调优参数")
                  : "已关闭：仅使用版本默认参数与下方自定义 JVM 参数"}
              </div>
            </div>
            <button
              type="button"
              role="switch"
              class="qz-switch"
              class:on={settingsState.jvmAutoTune}
              aria-checked={settingsState.jvmAutoTune}
              aria-label="切换 JVM 自动调优"
              onclick={() => saveJvmAutoTune(!settingsState.jvmAutoTune)}
            >
              <span class="qz-switch-thumb"></span>
            </button>
          </div>

          {#if settingsState.jvmAutoTune}
            <div class="chips" style="margin-top:10px">
              {#each JVM_TUNE_PROFILES as p}
                <button
                  type="button"
                  class="chip"
                  class:active={settingsState.jvmTuneProfile === p.id}
                  onclick={() => saveJvmAutoTune(true, p.id)}
                >
                  {p.label}
                </button>
              {/each}
            </div>
          {/if}

          {#if settingsState.jvmTunePreview}
            <div class="kv" style="margin-top:10px">
              <span class="kv-key">设备硬件</span>
              <span class="kv-val">
                {settingsState.jvmTunePreview.totalRamMb} MB 内存 · {settingsState.jvmTunePreview.cpuCores} 核（{settingsState.jvmTunePreview.platform}）
              </span>
            </div>
            <div class="kv">
              <span class="kv-key">推荐堆内存</span>
              <span class="kv-val">
                {settingsState.jvmTunePreview.recommendedMemoryMb} MB
                {#if settingsState.memory !== settingsState.jvmTunePreview.recommendedMemoryMb}
                  <button
                    type="button"
                    class="btn btn-sm btn-ghost"
                    style="margin-left:8px;padding:2px 8px;font-size:11.5px"
                    onclick={() => pickMemPreset(settingsState.jvmTunePreview!.recommendedMemoryMb)}
                  >
                    一键应用
                  </button>
                {/if}
              </span>
            </div>
            {#if settingsState.jvmAutoTune && settingsState.jvmTunePreview.args.length > 0}
              <div style="margin-top:8px">
                <button
                  type="button"
                  class="btn btn-sm btn-ghost"
                  onclick={() => (showJvmTuneArgs = !showJvmTuneArgs)}
                >
                  {showJvmTuneArgs
                    ? "收起自动注入参数"
                    : `查看自动注入参数（${settingsState.jvmTunePreview.args.length} 项）`}
                </button>
                {#if showJvmTuneArgs}
                  <pre class="tree" style="margin-top:8px;white-space:pre-wrap;font-size:11.5px">{settingsState.jvmTunePreview.args.join("\n")}</pre>
                {/if}
              </div>
            {/if}
          {/if}
        </div>

        <div class="card panel rise" style="--i:4">
          <div class="card-title-row">
            <Icon name="console" />
            <h3>自定义 JVM 参数</h3>
          </div>
          <p class="page-sub">每行一条，-Xmx 由内存设置自动管理；与自动调优冲突的参数会优先保留此处的自定义项。</p>
          <textarea
            class="tree"
            rows="3"
            placeholder={"-XX:+UseG1GC\n-Dfml.ignoreInvalidMinecraftCertificates=true"}
            bind:value={jvmInput}
          ></textarea>
          <button
            class="btn btn-sm btn-primary"
            style="margin-top:10px"
            onclick={() => saveJvmArgs(jvmInput)}
          >
            保存 JVM 参数
          </button>
        </div>

        <div class="card panel rise" style="--i:4">
          <div class="card-title-row">
            <Icon name="refresh" />
            <h3>游戏文件完整性</h3>
            <span class="badge badge-{settingsState.assetsBadge.cls}">{settingsState.assetsBadge.text}</span>
          </div>
          <p class="page-sub">启动前自动校验客户端 JAR、依赖库与资源文件完整性并补全缺失/损坏文件，也可手动修复。</p>
          <div class="set-switch-row" style="margin-top:8px;margin-bottom:10px">
            <div class="set-switch-info">
              <div class="set-switch-title">跳过完整性校验</div>
              <div class="set-switch-sub">
                {settingsState.skipIntegrityCheck
                  ? "已开启：启动前跳过客户端、依赖库与资源文件校验（适合离线或自定义客户端）"
                  : "已关闭（推荐）：启动前校验文件完整性并自动修复缺失或损坏项"}
              </div>
            </div>
            <button
              type="button"
              role="switch"
              class="qz-switch"
              class:on={settingsState.skipIntegrityCheck}
              aria-checked={settingsState.skipIntegrityCheck}
              aria-label="切换跳过完整性校验"
              onclick={() => saveSkipIntegrityCheck(!settingsState.skipIntegrityCheck)}
            >
              <span class="qz-switch-thumb"></span>
            </button>
          </div>
          <div class="kv"><span class="kv-key">资产索引</span><span class="kv-val">{settingsState.assetsIndex}</span></div>
          <div class="kv"><span class="kv-key">对象文件</span><span class="kv-val">{settingsState.assetsObjects}</span></div>
          <button class="btn btn-sm btn-primary" style="margin-top:8px" onclick={repairAssets}>
            修复资源文件
          </button>
        </div>
        {/if}

      <!-- 渲染器分区（仅展示已在「资源」页下载的渲染器） -->
      {:else if sec === "renderer"}
        <div class="card panel rise" style="--i:1">
          <div class="card-title-row">
            <Icon name="cube" />
            <h3>已下载渲染器</h3>
            <span class="badge badge-{envState.rendererBadge.cls}">{envState.rendererBadge.text}</span>
          </div>
          <p class="page-sub">
            仅显示你在「资源」页已下载的渲染器；启动器严格按你的选择加载，不自动下载、不默认预设、也不强制改写游戏图形后端。
          </p>
          {#if installedRenderers.length === 0}
            <div class="res-empty">
              <div class="res-empty-title">尚未下载任何渲染器</div>
              <p class="res-empty-sub">
                渲染器与游戏运行库均已外置至发行版按需获取。请先前往「资源」页手动下载需要的渲染器，下载后会自动出现在此处供你选用。
              </p>
              <button class="btn btn-sm btn-primary" onclick={() => (sec = "resources")}>
                前往「资源」页下载
              </button>
            </div>
          {:else}
            <div>
              {#each installedRenderers as r (r.id)}
                <div class="renderer-row">
                  <div class="renderer-row-main">
                    <span class="renderer-name">{r.name}</span>
                    {#if r.active}
                      <span class="badge badge-ok">使用中</span>
                    {:else}
                      <span class="badge badge-dim">已就绪</span>
                    {/if}
                  </div>
                  <div class="renderer-row-note">{r.note}</div>
                  {#if !r.active}
                    <button class="btn btn-sm btn-primary renderer-act" onclick={() => switchRenderer(r.id, r.name)}>
                      切换使用
                    </button>
                  {/if}
                </div>
              {/each}
            </div>
          {/if}
          <div class="kv" style="margin-top:8px">
            <span class="kv-key">需要更多渲染器？</span>
            <button class="btn btn-sm btn-ghost" onclick={() => (sec = "resources")}>前往资源页管理</button>
          </div>
          <p class="hint">单版本覆盖请在「版本管理」中设置。</p>
        </div>

        <div class="adv-disclosure-bar">
          <button
            class="btn btn-sm btn-ghost adv-disclosure-btn"
            onclick={() => (showAdvancedRender = !showAdvancedRender)}
            aria-expanded={showAdvancedRender}
          >
            <span>{showAdvancedRender ? "▾ 收起高级图形与实验性选项" : "▸ 展开高级图形与实验性选项（MetalFX / FSR 3.1 超分与帧生成）"}</span>
          </button>
        </div>

        {#if showAdvancedRender}
        <div class="card panel rise" style="--i:2">
          <div class="card-title-row">
            <Icon name="spark" />
            <h3>实验性超分与帧生成（MetalFX / FSR 3.1）</h3>
            <span class="badge badge-{settingsState.upscale.backend === 'off' ? 'dim' : 'ok'}">
              {settingsState.upscale.backend === "off"
                ? "未开启"
                : `${settingsState.upscale.backend === "metalFx" ? "MetalFX" : settingsState.upscale.backend === "fsr31" ? "FSR 3.1" : "自动"}${settingsState.upscale.frameGen ? " · 2x 帧生成" : ""}`}
            </span>
          </div>
          <p class="page-sub">
            Apple（iOS / macOS）通过通用 MetalFX 呈现代理层支持所有渲染器（GL4ES / ANGLE / Zink / MoltenVK / Sunrise）；非 Apple 平台使用开源 AMD FSR 3.1 管线。
          </p>
          <div class="kv kv-row">
            <span class="kv-key">超分引擎</span>
            <span class="kv-val">自动模式：Apple 走 MetalFX，其余走 FSR 3.1</span>
          </div>
          <div class="chip-row">
            {#each UPSCALE_BACKENDS as b (b.id)}
              <button
                class="chip"
                class:active={settingsState.upscale.backend === b.id}
                onclick={() => void saveUpscaleSettings({ backend: b.id })}
              >{b.label}</button>
            {/each}
          </div>
          {#if settingsState.upscale.backend !== "off"}
            <div class="kv kv-row" style="margin-top:10px">
              <span class="kv-key">渲染分辨率档位</span>
              <span class="kv-val">推荐「质量 67%」兼顾画质与帧率</span>
            </div>
            <div class="chip-row">
              {#each UPSCALE_QUALITIES as q (q.id)}
                <button
                  class="chip"
                  class:active={settingsState.upscale.quality === q.id}
                  onclick={() => void saveUpscaleSettings({ quality: q.id })}
                >{q.label}</button>
              {/each}
            </div>
            <div class="kv kv-row" style="margin-top:10px">
              <span class="kv-key">RCAS 锐化强度</span>
              <span class="kv-val">{Math.round(settingsState.upscale.sharpness * 100)}%</span>
              <input
                type="range"
                min="0"
                max="1"
                step="0.05"
                value={settingsState.upscale.sharpness}
                onchange={(e) => void saveUpscaleSettings({ sharpness: Number((e.target as HTMLInputElement).value) })}
                style="width:140px"
              />
            </div>
            <div class="kv kv-row" style="margin-top:10px">
              <span class="kv-key">实验性 2x 帧生成</span>
              <span class="kv-val">{settingsState.upscale.frameGen ? "已开启（光流插帧 + 卡顿熔断）" : "已关闭"}</span>
              <button
                class="btn btn-sm {settingsState.upscale.frameGen ? 'btn-primary' : 'btn-ghost'}"
                onclick={() => void saveUpscaleSettings({ frameGen: !settingsState.upscale.frameGen })}
              >{settingsState.upscale.frameGen ? "关闭" : "开启"}</button>
            </div>
            {#if settingsState.upscale.frameGen}
              <div class="kv kv-row" style="margin-top:8px">
                <span class="kv-key">最低原生 FPS 熔断阈值</span>
                <span class="kv-val">低于 {settingsState.upscale.frameGenMinFps} FPS 自动停插保延迟</span>
              </div>
              <div class="chip-row">
                {#each FRAME_GEN_MIN_FPS as fps (fps)}
                  <button
                    class="chip"
                    class:active={settingsState.upscale.frameGenMinFps === fps}
                    onclick={() => void saveUpscaleSettings({ frameGenMinFps: fps })}
                  >{fps} FPS</button>
                {/each}
              </div>
            {/if}
            <div class="kv kv-row" style="margin-top:10px">
              <span class="kv-key">FX 实时监测叠加层</span>
              <span class="kv-val">{settingsState.upscale.showOverlay ? "已开启（显示超分倍率、原生/插帧 FPS 与门控状态）" : "已关闭"}</span>
              <button
                class="btn btn-sm {settingsState.upscale.showOverlay ? 'btn-primary' : 'btn-ghost'}"
                onclick={() => void saveUpscaleSettings({ showOverlay: !settingsState.upscale.showOverlay })}
              >{settingsState.upscale.showOverlay ? "关闭" : "开启"}</button>
            </div>
            <div class="kv kv-row" style="margin-top:10px">
              <span class="kv-key">高级微调（MetalFX / FSR / 帧生成）</span>
              <span class="kv-val">自定义渲染倍率、色彩空间、防果冻与光流参数</span>
              <button
                class="btn btn-sm btn-ghost"
                onclick={() => (showUpscaleAdvanced = !showUpscaleAdvanced)}
              >{showUpscaleAdvanced ? "收起" : "展开"}</button>
            </div>
            {#if showUpscaleAdvanced}
              <div class="subcard" style="margin-top:8px;padding:10px 12px;border-radius:10px;background:rgba(255,255,255,0.03);border:1px solid rgba(255,255,255,0.08)">
                <div class="kv kv-row">
                  <span class="kv-key">自定义渲染倍率</span>
                  <span class="kv-val">
                    {settingsState.upscale.customRenderScale != null
                      ? `${Math.round(settingsState.upscale.customRenderScale * 100)}%（自定义）`
                      : "跟随档位预设"}
                  </span>
                  <div style="display:flex;align-items:center;gap:6px">
                    <input
                      type="range"
                      min="0.50"
                      max="1.00"
                      step="0.01"
                      value={settingsState.upscale.customRenderScale ?? 0.67}
                      onchange={(e) =>
                        void saveUpscaleSettings({
                          customRenderScale: Number((e.target as HTMLInputElement).value),
                        })}
                      style="width:120px"
                    />
                    {#if settingsState.upscale.customRenderScale != null}
                      <button
                        class="btn btn-sm btn-ghost"
                        onclick={() => void saveUpscaleSettings({ customRenderScale: null })}
                      >预设</button>
                    {/if}
                  </div>
                </div>
                <div class="kv kv-row" style="margin-top:8px">
                  <span class="kv-key">MetalFX 色彩空间</span>
                  <span class="kv-val">感知模式最适合 MC sRGB 画面</span>
                </div>
                <div class="chip-row">
                  {#each METALFX_COLOR_MODES as m (m.id)}
                    <button
                      class="chip"
                      class:active={(settingsState.upscale.metalfxColorMode ?? "perceptual") === m.id}
                      onclick={() => void saveUpscaleSettings({ metalfxColorMode: m.id })}
                    >{m.label}</button>
                  {/each}
                </div>
                <div class="kv kv-row" style="margin-top:8px">
                  <span class="kv-key">FSR / RCAS 锐化降噪</span>
                  <span class="kv-val">{(settingsState.upscale.fsrRcasDenoise ?? true) ? "已开启（抑制锐化振铃噪点）" : "已关闭"}</span>
                  <button
                    class="btn btn-sm {(settingsState.upscale.fsrRcasDenoise ?? true) ? 'btn-primary' : 'btn-ghost'}"
                    onclick={() =>
                      void saveUpscaleSettings({
                        fsrRcasDenoise: !(settingsState.upscale.fsrRcasDenoise ?? true),
                      })}
                  >{(settingsState.upscale.fsrRcasDenoise ?? true) ? "关闭" : "开启"}</button>
                </div>
                <div class="kv kv-row" style="margin-top:10px">
                  <span class="kv-key">帧生成防果冻强度</span>
                  <span class="kv-val">{Math.round((settingsState.upscale.fgAntiJelly ?? 0.7) * 100)}%</span>
                  <input
                    type="range"
                    min="0"
                    max="1"
                    step="0.05"
                    value={settingsState.upscale.fgAntiJelly ?? 0.7}
                    onchange={(e) =>
                      void saveUpscaleSettings({
                        fgAntiJelly: Number((e.target as HTMLInputElement).value),
                      })}
                    style="width:140px"
                  />
                </div>
                <div class="kv kv-row" style="margin-top:8px">
                  <span class="kv-key">光流平滑度（抑制方块扭曲）</span>
                  <span class="kv-val">{Math.round((settingsState.upscale.fgFlowSmoothness ?? 0.65) * 100)}%</span>
                  <input
                    type="range"
                    min="0"
                    max="1"
                    step="0.05"
                    value={settingsState.upscale.fgFlowSmoothness ?? 0.65}
                    onchange={(e) =>
                      void saveUpscaleSettings({
                        fgFlowSmoothness: Number((e.target as HTMLInputElement).value),
                      })}
                    style="width:140px"
                  />
                </div>
                <div class="kv kv-row" style="margin-top:8px">
                  <span class="kv-key">遮挡/重影回退阈值</span>
                  <span class="kv-val">{(settingsState.upscale.fgDisoccThreshold ?? 0.18).toFixed(2)}（越低越防重影）</span>
                  <input
                    type="range"
                    min="0.08"
                    max="0.40"
                    step="0.02"
                    value={settingsState.upscale.fgDisoccThreshold ?? 0.18}
                    onchange={(e) =>
                      void saveUpscaleSettings({
                        fgDisoccThreshold: Number((e.target as HTMLInputElement).value),
                      })}
                    style="width:140px"
                  />
                </div>
                <div class="kv kv-row" style="margin-top:8px">
                  <span class="kv-key">HUD 与准星保护灵敏度</span>
                  <span class="kv-val">{Math.round((settingsState.upscale.fgHudProtection ?? 0.65) * 100)}%</span>
                  <input
                    type="range"
                    min="0"
                    max="1"
                    step="0.05"
                    value={settingsState.upscale.fgHudProtection ?? 0.65}
                    onchange={(e) =>
                      void saveUpscaleSettings({
                        fgHudProtection: Number((e.target as HTMLInputElement).value),
                      })}
                    style="width:140px"
                  />
                </div>
                <div class="kv kv-row" style="margin-top:8px">
                  <span class="kv-key">单帧最大位移上限</span>
                  <span class="kv-val">{settingsState.upscale.fgMaxMotionPx ?? 48} px（防甩视角撕裂）</span>
                  <input
                    type="range"
                    min="16"
                    max="96"
                    step="4"
                    value={settingsState.upscale.fgMaxMotionPx ?? 48}
                    onchange={(e) =>
                      void saveUpscaleSettings({
                        fgMaxMotionPx: Number((e.target as HTMLInputElement).value),
                      })}
                    style="width:140px"
                  />
                </div>
                <div style="margin-top:10px;display:flex;justify-content:flex-end">
                  <button class="btn btn-sm btn-ghost" onclick={resetUpscaleAdvanced}>恢复默认高级参数</button>
                </div>
              </div>
            {/if}
          {/if}
          <p class="hint">修改后将在下次启动游戏或 Sunrise 引擎时生效；关闭状态下完全零开销透传。</p>
        </div>

        {/if}

        <div class="card panel rise" style="--i:3">
          <div class="card-title-row">
            <Icon name="sliders" />
            <h3>基础画面与后端设置</h3>
          </div>
          <p class="page-sub">控制基础分辨率缩放、MobileGL 后端与垂直同步（旧版 FSR 1.0 已由上方统一 MetalFX / FSR 3.1 替代）</p>
          <div class="kv kv-row">
            <span class="kv-key">基础分辨率缩放</span>
            <span class="kv-val">{Math.round(gfx.resolutionScale * 100)}%</span>
            <input
              type="range"
              min="0.25"
              max="1"
              step="0.05"
              value={gfx.resolutionScale}
              onchange={(e) => void patchGfx({ resolutionScale: Number((e.target as HTMLInputElement).value) })}
              style="width:140px"
            />
          </div>
          <div class="kv kv-row" style="margin-top:8px">
            <span class="kv-key">MobileGL 后端</span>
            <span class="kv-val">DirectVulkan 零回读延迟最低</span>
          </div>
          <div class="chip-row">
            {#each MG_BACKENDS as b (b.id)}
              <button
                class="chip"
                class:active={gfx.mobileglBackend === b.id}
                onclick={() => void patchGfx({ mobileglBackend: b.id })}
              >{b.label}</button>
            {/each}
          </div>
          <div class="kv kv-row" style="margin-top:10px">
            <span class="kv-key">26.2+ 渲染后端</span>
            <span class="kv-val">自动模式下 MobileGL 走 GL，MoltenVK 走 VK</span>
          </div>
          <div class="chip-row">
            {#each MC26_BACKENDS as b (b.id)}
              <button
                class="chip"
                class:active={gfx.mc26GraphicsBackend === b.id}
                onclick={() => void patchGfx({ mc26GraphicsBackend: b.id })}
              >{b.label}</button>
            {/each}
          </div>
          <div class="kv kv-row" style="margin-top:10px">
            <span class="kv-key">垂直同步（VSync）</span>
            <span class="kv-val">{gfx.vsync ? "已开启" : "已关闭"}</span>
            <button
              class="btn btn-sm {gfx.vsync ? 'btn-primary' : 'btn-ghost'}"
              onclick={() => void patchGfx({ vsync: !gfx.vsync })}
            >{gfx.vsync ? "关闭" : "开启"}</button>
          </div>
          <div class="kv kv-row">
            <span class="kv-key">帧率上限</span>
            <span class="kv-val">{gfx.maxFps === 0 ? "不限制" : `${gfx.maxFps} FPS`}</span>
          </div>
          <div class="chip-row">
            {#each FPS_CAPS as fps (fps)}
              <button
                class="chip"
                class:active={gfx.maxFps === fps}
                onclick={() => void patchGfx({ maxFps: fps })}
              >{fps === 0 ? "不限" : `${fps} FPS`}</button>
            {/each}
          </div>
        </div>

      <!-- 外部资源手动下载分区 -->
      {:else if sec === "resources"}
        <div class="card panel rise" style="--i:1">
          <div class="card-title-row">
            <Icon name="download" />
            <h3>游戏核心运行库（外部资源）</h3>
            <span class="badge badge-{envState.lwjglOk ? 'ok' : 'warn'}">
              {envState.lwjglOk ? "已就绪" : "未下载"}
            </span>
          </div>
          <p class="page-sub">
            游戏启动依赖的原生库（LWJGL3、SDL3、OpenAL、FreeType、Shaderc、SPIRV-Cross 等）托管于发行版按需下载，不随安装包静态捆绑。
          </p>
          <div class="renderer-row">
            <div class="renderer-row-main">
              <span class="renderer-name">{envState.lwjglName}</span>
              {#if envState.lwjglOk}
                <span class="badge badge-ok">已下载</span>
              {:else}
                <span class="badge badge-warn">未下载</span>
              {/if}
            </div>
            <div class="renderer-row-note">{envState.lwjglNote} · {envState.lwjglSizeHint}</div>
            <div class="res-actions">
              <button class="btn btn-sm btn-primary" onclick={downloadLwjgl}>
                {envState.lwjglOk ? "重新下载" : "下载"}
              </button>
              {#if envState.lwjglOk}
                <button class="btn btn-sm btn-ghost" onclick={deleteLwjgl}>删除</button>
              {/if}
            </div>
          </div>
          <ProgressCard
            title={rendererState.kind === "lwjgl" ? "核心运行库" : "外置渲染器"}
            stage={rendererState.stage}
            percent={rendererState.percent}
            current={rendererState.current}
            total={rendererState.total}
            file={rendererState.file}
            visible={rendererState.visible}
            status={null}
          />
        </div>

        <div class="card panel rise" style="--i:2">
          <div class="card-title-row">
            <Icon name="cube" />
            <h3>外置图形渲染器</h3>
            <span class="badge badge-dim">
              已下载 {installedRenderers.length} / {envState.renderers.length}
            </span>
          </div>
          <p class="page-sub">
            所有渲染器默认不内置。在此手动下载后，会自动显示在「渲染器」页面供切换选用。
          </p>
          <div>
            {#each envState.renderers as r (r.id)}
              <div class="renderer-row">
                <div class="renderer-row-main">
                  <span class="renderer-name">{r.name}</span>
                  {#if r.active && r.installed}
                    <span class="badge badge-ok">使用中</span>
                  {:else if r.installed}
                    <span class="badge badge-ok">已下载</span>
                  {:else if !r.specAvailable}
                    <span class="badge badge-dim">暂无源</span>
                  {:else}
                    <span class="badge badge-dim">未下载</span>
                  {/if}
                </div>
                <div class="renderer-row-note">{r.note} · {r.sizeHint}</div>
                <div class="res-actions">
                  {#if r.specAvailable}
                    <button
                      class="btn btn-sm {r.installed ? 'btn-ghost' : 'btn-primary'}"
                      onclick={() => downloadRenderer(r.id)}
                    >
                      {r.installed ? "重新下载" : "下载"}
                    </button>
                  {/if}
                  {#if r.installed}
                    <button class="btn btn-sm btn-ghost" onclick={() => (sec = "renderer")}>
                      去选用
                    </button>
                    <button class="btn btn-sm btn-ghost" onclick={() => deleteRenderer(r.id, r.name)}>
                      删除
                    </button>
                  {/if}
                </div>
              </div>
            {/each}
          </div>
        </div>

        <div class="card panel rise" style="--i:3">
          <div class="card-title-row">
            <Icon name="layers" />
            <h3>Java 运行时（JRE）</h3>
            <button class="btn btn-sm btn-ghost" style="margin-left:auto" onclick={() => (sec = "java")}>
              更多 / 本地导入
            </button>
          </div>
          <p class="page-sub">各版本 Minecraft 对应的外部 Java 运行时，可提前手动下载。</p>
          {#if javaState.list === null}
            <div class="list-note">检测中…</div>
          {:else}
            {#each javaState.list as j (j.major)}
              <div class="kv" style="flex-direction:row;align-items:center;gap:12px">
                <span class="kv-key" style="min-width:70px">Java {j.major}</span>
                <span class="kv-val" style="flex:1">
                  {#if j.installed}
                    已就绪{j.version ? `（${j.version}）` : ""}
                  {:else if j.specAvailable}
                    未下载
                  {:else}
                    暂无下载源
                  {/if}
                </span>
                {#if j.installed}
                  <span class="badge badge-ok">已下载</span>
                {:else if j.specAvailable}
                  <button class="btn btn-sm btn-primary" onclick={() => downloadJavaRuntime(j.major)}>
                    下载
                  </button>
                {:else}
                  <span class="badge badge-dim">无源</span>
                {/if}
              </div>
            {/each}
          {/if}
          <ProgressCard
            title="Java 运行时"
            stage={rtState.stage}
            percent={rtState.percent}
            current={rtState.current}
            total={rtState.total}
            file={rtState.file}
            visible={rtState.visible}
            status={null}
          />
        </div>

      <!-- 键鼠与手柄外设分区 -->
      {:else if sec === "gamepad"}
        <div class="card panel rise" style="--i:1">
          <div class="card-title-row">
            <Icon name="console" />
            <h3>实体键盘与鼠标</h3>
            <span class="badge badge-{inp.keyboardMouseEnabled ? 'ok' : 'dim'}">
              {inp.keyboardMouseEnabled ? "已启用" : "已关闭"}
            </span>
          </div>
          <p class="page-sub">
            支持蓝牙或 OTG 外接键盘与鼠标直连游戏。
          </p>
          <div class="kv kv-row">
            <span class="kv-key">启用实体键鼠</span>
            <span class="kv-val">{inp.keyboardMouseEnabled ? "已开启" : "已关闭"}</span>
            <button
              class="btn btn-sm {inp.keyboardMouseEnabled ? 'btn-primary' : 'btn-ghost'}"
              onclick={() => void patchInput({ keyboardMouseEnabled: !inp.keyboardMouseEnabled })}
            >{inp.keyboardMouseEnabled ? "关闭" : "开启"}</button>
          </div>
          <div class="kv kv-row">
            <span class="kv-key">键鼠接入自动隐藏触控键</span>
            <span class="kv-val">{inp.autoHideTouchControls ? "自动隐藏（视野纯净）" : "始终显示触控键"}</span>
            <button
              class="btn btn-sm {inp.autoHideTouchControls ? 'btn-primary' : 'btn-ghost'}"
              onclick={() => void patchInput({ autoHideTouchControls: !inp.autoHideTouchControls })}
            >{inp.autoHideTouchControls ? "关闭" : "开启"}</button>
          </div>
          <div class="kv kv-row">
            <span class="kv-key">原生指针捕获（360° 视角）</span>
            <span class="kv-val">{inp.pointerCapture ? "已开启" : "已关闭（系统原生光标）"}</span>
            <button
              class="btn btn-sm {inp.pointerCapture ? 'btn-primary' : 'btn-ghost'}"
              onclick={() => void patchInput({ pointerCapture: !inp.pointerCapture })}
            >{inp.pointerCapture ? "关闭" : "开启"}</button>
          </div>
          <div class="kv kv-row">
            <span class="kv-key">SDL 键鼠与手柄直通（仅 SDL3 引擎）</span>
            <span class="kv-val">{inp.sdlDirectInput ? "已开启（完全交由 SDL3 与模组处理）" : "已关闭（由启动器接管映射）"}</span>
            <button
              class="btn btn-sm {inp.sdlDirectInput ? 'btn-primary' : 'btn-ghost'}"
              onclick={() => void patchInput({ sdlDirectInput: !inp.sdlDirectInput })}
            >{inp.sdlDirectInput ? "关闭" : "开启"}</button>
          </div>
          <div class="kv kv-row">
            <span class="kv-key">鼠标灵敏度</span>
            <span class="kv-val">{inp.mouseSensitivity.toFixed(1)}x</span>
            <input
              type="range"
              min="0.1"
              max="5"
              step="0.1"
              value={inp.mouseSensitivity}
              onchange={(e) => void patchInput({ mouseSensitivity: Number((e.target as HTMLInputElement).value) })}
              style="width:140px"
            />
          </div>
          <div class="kv kv-row">
            <span class="kv-key">滚轮切栏速度</span>
            <span class="kv-val">{inp.scrollSpeed.toFixed(1)}x</span>
            <input
              type="range"
              min="0.2"
              max="4"
              step="0.2"
              value={inp.scrollSpeed}
              onchange={(e) => void patchInput({ scrollSpeed: Number((e.target as HTMLInputElement).value) })}
              style="width:140px"
            />
          </div>
          <div class="kv kv-row">
            <span class="kv-key">反转滚轮方向</span>
            <span class="kv-val">{inp.invertScroll ? "已反转" : "默认"}</span>
            <button
              class="btn btn-sm {inp.invertScroll ? 'btn-primary' : 'btn-ghost'}"
              onclick={() => void patchInput({ invertScroll: !inp.invertScroll })}
            >{inp.invertScroll ? "关闭" : "开启"}</button>
          </div>
          <div class="kv kv-row">
            <span class="kv-key">鼠标侧键（Mouse4 / Mouse5）</span>
            <span class="kv-val">{inp.enableSideButtons ? "已启用" : "已禁用"}</span>
            <button
              class="btn btn-sm {inp.enableSideButtons ? 'btn-primary' : 'btn-ghost'}"
              onclick={() => void patchInput({ enableSideButtons: !inp.enableSideButtons })}
            >{inp.enableSideButtons ? "关闭" : "开启"}</button>
          </div>
          <div class="kv kv-row">
            <span class="kv-key">Command 映射为 Left Ctrl（iOS）</span>
            <span class="kv-val">{inp.swapCmdCtrl ? "已互换（方便疾跑）" : "保持原键"}</span>
            <button
              class="btn btn-sm {inp.swapCmdCtrl ? 'btn-primary' : 'btn-ghost'}"
              onclick={() => void patchInput({ swapCmdCtrl: !inp.swapCmdCtrl })}
            >{inp.swapCmdCtrl ? "关闭" : "开启"}</button>
          </div>
        </div>

        <div class="card panel rise" style="--i:2">
          <div class="card-title-row">
            <Icon name="console" />
            <h3>蓝牙 / USB 游戏手柄</h3>
            <span class="badge badge-{inp.gamepadEnabled ? 'ok' : 'dim'}">{inp.gamepadEnabled ? "即插即用" : "已关闭"}</span>
          </div>
          <p class="page-sub">
            支持 Xbox / PlayStation / MFi 物理手柄经 GLFW 桥直通接入。
          </p>
          <div class="kv kv-row">
            <span class="kv-key">启用手柄直通</span>
            <span class="kv-val">{inp.gamepadEnabled ? "已开启" : "已关闭"}</span>
            <button
              class="btn btn-sm {inp.gamepadEnabled ? 'btn-primary' : 'btn-ghost'}"
              onclick={() => void patchInput({ gamepadEnabled: !inp.gamepadEnabled })}
            >{inp.gamepadEnabled ? "关闭" : "开启"}</button>
          </div>
        </div>

      <!-- 启动器分区 -->
      {:else if sec === "launcher"}
        <div class="card panel rise" style="--i:1">
          <div class="card-title-row">
            <Icon name="layers" />
            <h3>外观 · 设计语言</h3>
            <span class="badge badge-dim">实时生效</span>
          </div>
          <p class="page-sub">
            4 套精选默认主题 + 可展开风格扩展包与自定义壁纸，点选即时生效。
          </p>
          <ThemePicker />
        </div>

        <div class="card panel rise" style="--i:2">
          <div class="card-title-row">
            <Icon name="settings" />
            <h3>语言 / Language</h3>
            <span class="badge badge-dim">实时生效</span>
            {#if currentLang === "auto"}
              <span class="badge" data-no-i18n>{resolvedLangLabel}</span>
            {/if}
          </div>
          <p class="page-sub">切换启动器界面语言（游戏与模组名称保持原文）。</p>
          <div class="chip-row" data-no-i18n>
            {#each LANGS as l (l.id)}
              <button
                class="chip"
                class:active={currentLang === l.id}
                title={l.subLabel}
                onclick={() => setLang(l.id)}
              >
                {l.label}
              </button>
            {/each}
          </div>

          <div class="kv" style="margin-top:14px">
            <span class="kv-key">启动时自动同步游戏语言</span>
            <span class="badge badge-dim">兼容 1.7–26.x · 不覆盖局内修改</span>
          </div>
          <div class="chip-row">
            <button
              class="chip"
              class:active={settingsState.gameLangSync === "launcher"}
              onclick={() => saveGameLangSync("launcher")}
            >
              跟随启动器语言
            </button>
            <button
              class="chip"
              class:active={settingsState.gameLangSync === "system"}
              onclick={() => saveGameLangSync("system")}
            >
              跟随系统语言
            </button>
            <button
              class="chip"
              class:active={settingsState.gameLangSync === "off"}
              onclick={() => saveGameLangSync("off")}
            >
              关闭
            </button>
          </div>

          <div class="set-switch-row" style="margin-top:14px">
            <div class="set-switch-info">
              <div class="set-switch-title">匿名使用数据统计</div>
              <div class="set-switch-sub">
                {settingsState.telemetryEnabled
                  ? "已开启（默认）：仅上报匿名启动器版本与平台统计，不含账号与个人隐私"
                  : "已关闭：不会发送任何匿名统计数据"}
              </div>
            </div>
            <button
              type="button"
              role="switch"
              class="qz-switch"
              class:on={settingsState.telemetryEnabled}
              aria-checked={settingsState.telemetryEnabled}
              aria-label="切换匿名使用数据统计"
              onclick={() => saveTelemetryEnabled(!settingsState.telemetryEnabled)}
            >
              <span class="qz-switch-knob"></span>
            </button>
          </div>
        </div>

        <div class="card panel rise" style="--i:3">
          <div class="card-title-row">
            <Icon name="spark" />
            <h3>动画与交互反馈</h3>
          </div>
          <div class="kv">
            <span class="kv-key">界面动画速度</span>
          </div>
          <div class="chip-row">
            {#each MOTION_OPTIONS as m (m.id)}
              <button class="chip" class:active={motionSpeed === m.id} onclick={() => setMotionSpeed(m.id)}>
                {m.label}
              </button>
            {/each}
          </div>

          <div class="set-switch-row" style="margin-top:12px">
            <div class="set-switch-info">
              <div class="set-switch-title">全屏显示</div>
              <div class="set-switch-sub">{isFullscreen ? "已全屏" : "窗口模式"}</div>
            </div>
            <button
              type="button"
              role="switch"
              class="qz-switch"
              class:on={isFullscreen}
              aria-checked={isFullscreen}
              aria-label="切换全屏显示"
              onclick={toggleFullscreen}
            >
              <span class="qz-switch-thumb"></span>
            </button>
          </div>

          <div class="set-switch-row">
            <div class="set-switch-info">
              <div class="set-switch-title">点击提示音</div>
              <div class="set-switch-sub">交互时播放轻脆反馈音效</div>
            </div>
            <button
              type="button"
              role="switch"
              class="qz-switch"
              class:on={feedbackState.sfx}
              aria-checked={feedbackState.sfx}
              aria-label="切换点击提示音"
              onclick={() => setSfx(!feedbackState.sfx)}
            >
              <span class="qz-switch-thumb"></span>
            </button>
          </div>

          <div class="set-switch-row">
            <div class="set-switch-info">
              <div class="set-switch-title">触觉振动反馈</div>
              <div class="set-switch-sub">移动端操作时轻振反馈（需设备支持）</div>
            </div>
            <button
              type="button"
              role="switch"
              class="qz-switch"
              class:on={feedbackState.haptics}
              aria-checked={feedbackState.haptics}
              aria-label="切换触觉振动反馈"
              onclick={() => setHaptics(!feedbackState.haptics)}
            >
              <span class="qz-switch-thumb"></span>
            </button>
          </div>

          <div class="set-switch-row">
            <div class="set-switch-info">
              <div class="set-switch-title">详细启动日志</div>
              <div class="set-switch-sub">记录详细启动与渲染日志，便于排查问题</div>
            </div>
            <button
              type="button"
              role="switch"
              class="qz-switch"
              class:on={settingsState.verboseLog}
              aria-checked={settingsState.verboseLog}
              aria-label="切换详细启动日志"
              onclick={() => saveVerboseLog(!settingsState.verboseLog)}
            >
              <span class="qz-switch-thumb"></span>
            </button>
          </div>
        </div>

        <div class="card panel rise" style="--i:4">
          <div class="card-title-row">
            <Icon name="download" />
            <h3>下载源镜像</h3>
            <span class="badge badge-{mirrorBadge.cls}">{mirrorBadge.text}</span>
          </div>
          <p class="page-sub">
            优先国内高速镜像，失败自动回退官方源。
          </p>
          <div class="kv"><span class="kv-key">游戏源（版本清单 / 依赖库 / 资源）</span></div>
          <div class="chip-row">
            {#each MIRROR_OPTIONS as o (o.id)}
              <button
                class="chip"
                class:active={mirrorState.gameSource === o.id}
                onclick={() => applyMirror(o.id, mirrorState.addonSource)}
              >
                {o.label}
              </button>
            {/each}
          </div>
          <div class="kv" style="margin-top:10px"><span class="kv-key">资源平台源（Modrinth / CurseForge）</span></div>
          <div class="chip-row">
            {#each MIRROR_OPTIONS as o (o.id)}
              <button
                class="chip"
                class:active={mirrorState.addonSource === o.id}
                onclick={() => applyMirror(mirrorState.gameSource, o.id)}
              >
                {o.label}
              </button>
            {/each}
          </div>
        </div>

        <div class="card panel rise" style="--i:5">
          <div class="card-title-row">
            <Icon name="folder" />
            <h3>存储与权限</h3>
            <span class="badge badge-{envState.storageBadge.cls}">{envState.storageBadge.text}</span>
          </div>
          <div class="kv"><span class="kv-key">游戏根目录</span><code class="path-line">{envState.gameDir}</code></div>
          <div class="kv"><span class="kv-key">存储模式</span><span class="kv-val">{envState.storageMode}</span></div>
          <div class="kv"><span class="kv-key">可用空间</span><span class="kv-val">{envState.storageFree}</span></div>
          <div class="kv"><span class="kv-key">完整文件权限</span><span class="kv-val">{envState.permState}</span></div>
          <div class="kv"><span class="kv-key">标准布局</span><span class="kv-val">{envState.layoutStatus}</span></div>
          {#if permBanners.settings}
            <div class="alert alert-warn" transition:fade>
              未授予完整文件权限。
              <button class="btn btn-sm btn-primary" style="margin-top:8px" onclick={requestPermission}>
                授权完整文件权限
              </button>
            </div>
          {/if}
        </div>

      <!-- Java 管理分区 -->
      {:else if sec === "java"}
        <div class="card panel rise" style="--i:1">
          <div class="card-title-row">
            <Icon name="layers" />
            <h3>Java 运行时管理</h3>
          </div>
          <p class="page-sub">
            启动时自动按需下载，也支持提前下载或从 <code>quartz-game/jre-import/</code> 导入。
          </p>
          {#if javaState.list === null}
            <div class="list-note">检测中…</div>
          {:else}
            {#each javaState.list as j (j.major)}
              <div class="kv" style="flex-direction:row;align-items:center;gap:12px">
                <span class="kv-key" style="min-width:70px">Java {j.major}</span>
                <span class="kv-val" style="flex:1">
                  {#if j.installed}
                    已就绪{j.version ? `（${j.version}）` : ""}
                  {:else if j.specAvailable}
                    未下载（启动需要时自动获取）
                  {:else}
                    暂无下载源
                  {/if}
                </span>
                {#if j.installed}
                  <span class="badge badge-ok">就绪</span>
                {:else if j.specAvailable}
                  <button class="btn btn-sm btn-primary" onclick={() => downloadJavaRuntime(j.major)}>
                    下载
                  </button>
                {:else}
                  <span class="badge badge-dim">无源</span>
                {/if}
              </div>
            {/each}
            <div class="kv" style="flex-direction:row;align-items:center;gap:12px">
              <span class="kv-key" style="min-width:70px">本地导入</span>
              <span class="kv-val" style="flex:1">扫描 jre-import/ 目录中的 tar.xz / zip 运行时包</span>
              <button class="btn btn-sm btn-primary" onclick={() => importJavaRuntimePack()}>导入</button>
            </div>
          {/if}
          <ProgressCard
            title="Java 运行时"
            stage={rtState.stage}
            percent={rtState.percent}
            current={rtState.current}
            total={rtState.total}
            file={rtState.file}
            visible={rtState.visible}
            status={null}
          />
        </div>

      <!-- 控制管理分区 -->
      {:else if sec === "controlmanage"}
        <div class="card panel rise" style="--i:1">
          <div class="card-title-row">
            <Icon name="grid" />
            <h3>控制布局管理</h3>
          </div>
          <ControlManage />
        </div>

      <!-- 关于分区 -->
      {:else if sec === "plugins"}
        <PluginStudio />
      {:else if sec === "about"}
        <div class="card panel rise" style="--i:1">
          <div class="card-title-row">
            <Icon name="check" />
            <h3>关于</h3>
          </div>
          <div class="kv"><span class="kv-key">应用</span><span class="kv-val">{envState.meta?.name ?? "Quartz Launcher"}</span></div>
          <div class="kv"><span class="kv-key">版本</span><span class="kv-val">v{envState.meta?.version ?? "-"}</span></div>
          <div class="kv"><span class="kv-key">平台</span><span class="kv-val">{envState.meta ? `${envState.meta.os} · ${envState.meta.arch}` : "-"}</span></div>
          <div class="kv"><span class="kv-key">下载源</span><span class="kv-val">piston-meta.mojang.com（官方）+ BMCLAPI 镜像自适应</span></div>
          <div class="kv"><span class="kv-key">内容源</span><span class="kv-val">Modrinth + CurseForge (MCIM)</span></div>
          <div class="kv"><span class="kv-key">开源许可</span><span class="kv-val">Apache-2.0（所有渲染器与游戏运行库均为外部按需下载，各自保留原许可证）</span></div>
          <div class="kv"><span class="kv-key">官方文档</span><span class="kv-val"><a href="https://gsjsjzhznsz.github.io/Rust-Minecraft-Launcher/" target="_blank" rel="noreferrer">gsjsjzhznsz.github.io/Rust-Minecraft-Launcher</a></span></div>
          <div class="kv"><span class="kv-key">开源仓库</span><span class="kv-val"><a href="https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher" target="_blank" rel="noreferrer">GitHub · Rust-Minecraft-Launcher</a></span></div>
        </div>

        <div class="card panel rise" style="--i:1.5">
          <div class="card-title-row">
            <Icon name="user" />
            <h3>社区联系与捐赠支持</h3>
          </div>
          <div class="kv">
            <span class="kv-key">交流 QQ 群</span>
            <span class="kv-val" style="display:flex;align-items:center;gap:8px;flex-wrap:wrap;">
              <code>1126547426</code>
              <button class="btn btn-sm btn-ghost" onclick={copyQqGroup}>一键复制群号</button>
              <span class="muted">用户交流、问题反馈与构建发布通知</span>
            </span>
          </div>
          <div class="kv">
            <span class="kv-key">捐赠支持</span>
            <span class="kv-val" style="display:flex;align-items:center;gap:10px;flex-wrap:wrap;">
              <a class="btn btn-sm btn-primary" href="https://afdian.com/a/yiqiu4178" target="_blank" rel="noreferrer">前往爱发电赞助</a>
              <button class="btn btn-sm btn-ghost" onclick={() => (showDonateQr = !showDonateQr)}>
                {showDonateQr ? "收起微信赞赏码" : "查看微信赞赏码"}
              </button>
            </span>
          </div>
          {#if showDonateQr}
            <div style="margin-top:12px;text-align:center;">
              <img src="donate.webp" alt="微信赞赏码" style="max-width:220px;width:100%;border-radius:12px;border:1px solid var(--border-subtle);" />
              <p class="page-sub" style="margin-top:6px;">感谢您对 Quartz Launcher 开发的赞助与支持！</p>
            </div>
          {/if}
        </div>

        <div class="card panel rise" style="--i:2">
          <div class="card-title-row">
            <Icon name="check" />
            <h3>Minecraft EULA 合规声明</h3>
          </div>
          <p class="page-sub">
            <b>Quartz 是独立的非官方第三方启动器</b>，与 Mojang Studios、Microsoft Corporation、Xbox Game Studios 无任何从属、授权或合作关系。
            "Minecraft" 及 "我的世界" 是 Mojang Synergies AB / Microsoft Corporation 的注册商标，相关标识仅作描述性使用。
          </p>
          <p class="page-sub">
            <b>游戏文件来源</b>：本启动器不捆绑 Minecraft 客户端或资源文件，版本清单、依赖库与资源均在运行时从官方或镜像通道按官方校验和获取。
          </p>
          <p class="page-sub">
            <b>授权要求</b>：加入正版服务器与 Realms 需已购买 Minecraft: Java Edition 并通过 Microsoft 账号登录；离线模式仅供单机或局域网使用。
          </p>
          <p class="page-sub">
            条款全文：<a href="https://www.minecraft.net/eula" target="_blank" rel="noreferrer">Minecraft EULA</a>
            · <a href="https://www.minecraft.net/usage-guidelines" target="_blank" rel="noreferrer">Usage Guidelines</a>
          </p>
        </div>

        <div class="card panel rise" style="--i:3">
          <div class="card-title-row">
            <Icon name="file" />
            <h3>标准 .minecraft 目录结构</h3>
          </div>
          <pre class="tree">files/
├── .minecraft/
│   ├── versions/&lt;v&gt;/&lt;v&gt;.jar · &lt;v&gt;.json
│   ├── libraries/&lt;group&gt;/&lt;artifact&gt;/&lt;ver&gt;/
│   ├── assets/indexes/ · objects/&lt;hash[:2]&gt;/
│   ├── saves/  mods/  resourcepacks/  shaderpacks/
│   └── config/  logs/  options.txt
├── accounts.json
└── jres/&lt;jre-id&gt;/</pre>
        </div>
      {/if}
    </div>
  </div>
</section>

<style>
  .page-wide { width: 100%; }
  .set-layout {
    display: flex;
    gap: 14px;
    align-items: flex-start;
  }
  .set-rail {
    width: 108px;
    flex-shrink: 0;
    display: flex;
    flex-direction: column;
    align-items: stretch;
    gap: 4px;
    padding: 10px 8px;
    position: sticky;
    top: 12px;
  }
  .set-rail-item {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 4px;
    padding: 9px 6px;
    border: var(--border-w) solid transparent;
    border-radius: var(--r-md, 12px);
    background: transparent;
    color: var(--text-faint);
    cursor: pointer;
    font-family: inherit;
    font-size: 12px;
    font-weight: 700;
    transition:
      background-color var(--motion-fast) var(--ease-out),
      color var(--motion-fast) var(--ease-out),
      border-color var(--motion-fast) var(--ease-out);
  }
  .set-rail-item:hover { background: var(--bg-hover); color: var(--text); }
  .set-rail-item.active {
    background: var(--accent-dim);
    color: var(--accent);
    border-color: var(--accent-border);
  }
  .set-rail-divider {
    width: 40%;
    margin: 6px auto;
    border-top: 1px solid var(--border);
    opacity: 0.4;
  }
  .set-rail-mobile { display: none; }
  .set-content {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  /* 主流切换开关行 */
  .set-switch-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 14px;
    padding: 10px 0;
    border-bottom: 1px dashed var(--border-dim);
  }
  .set-switch-row:last-of-type { border-bottom: none; }
  .set-switch-info {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .set-switch-title {
    font-size: 14px;
    font-weight: 700;
  }
  .set-switch-sub {
    font-size: 12px;
    color: var(--text-faint);
    line-height: 1.45;
  }
  .qz-switch {
    position: relative;
    width: 46px;
    height: 26px;
    flex: none;
    border-radius: 999px;
    border: var(--border-w) solid var(--border);
    background: var(--bg-inset);
    cursor: pointer;
    padding: 0;
    transition:
      background-color var(--motion-fast) var(--ease-out),
      border-color var(--motion-fast) var(--ease-out);
  }
  .qz-switch.on {
    background: var(--accent);
    border-color: var(--accent-border);
  }
  .qz-switch-thumb {
    position: absolute;
    top: 2px;
    left: 2px;
    width: 20px;
    height: 20px;
    border-radius: 50%;
    background: var(--text-on-accent);
    box-shadow: 0 2px 6px rgba(0, 0, 0, 0.22);
    transition: transform var(--motion-fast) var(--ease-out);
  }
  .qz-switch.on .qz-switch-thumb {
    transform: translateX(20px);
  }

  @media (max-width: 540px) {
    .set-layout { flex-direction: column; }
    .set-rail { display: none; }
    .set-rail-mobile {
      display: flex;
      flex-wrap: nowrap;
      overflow-x: auto;
      width: 100%;
      padding-bottom: 4px;
    }
    .set-rail-mobile .chip { flex: none; }
    .set-content { width: 100%; }
  }

  .renderer-row {
    display: flex;
    flex-direction: column;
    align-items: stretch;
    gap: 4px;
    padding: 8px 0;
    border-bottom: 1px solid var(--border-dim);
  }
  .renderer-row:last-child { border-bottom: none; }
  .renderer-row-main {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
    min-width: 0;
  }
  .renderer-name {
    font-weight: 700;
    font-size: 13.5px;
    word-break: keep-all;
  }
  .renderer-row-note {
    font-size: 12px;
    color: var(--text-dim);
    line-height: 1.5;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .renderer-act { align-self: flex-start; margin-top: 2px; }
  .res-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 4px;
  }
  .res-empty {
    padding: 18px 16px;
    border-radius: 12px;
    border: 1px dashed var(--line, rgba(255, 255, 255, 0.14));
    background: var(--surface-2, rgba(255, 255, 255, 0.03));
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 8px;
    margin: 8px 0;
  }
  .res-empty-title {
    font-weight: 600;
    font-size: 14px;
  }
  .res-empty-sub {
    margin: 0;
    font-size: 12.5px;
    opacity: 0.78;
    line-height: 1.55;
  }
  .adv-disclosure-bar {
    margin: 4px 0 6px;
  }
  .adv-disclosure-btn {
    width: 100%;
    justify-content: flex-start;
    font-size: 13px;
    color: var(--text-dim);
  }
</style>
