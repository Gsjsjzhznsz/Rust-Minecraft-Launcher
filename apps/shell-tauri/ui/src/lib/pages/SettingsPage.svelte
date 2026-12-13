<script lang="ts">
  import { fade } from "svelte/transition";
  import Icon from "../components/Icon.svelte";
  import ControlManage from "../components/ControlManage.svelte";
  import ProgressCard from "../components/ProgressCard.svelte";
  import {
    setSubTitle,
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
    saveMemorySetting,
    saveDownloadThreads,
    saveVersionIsolation,
    saveVerboseLog,
    settingsState,
    switchRenderer,
  } from "../store.svelte";
  import ThemePicker from "../components/ThemePicker.svelte";
  import { LANGS, getLang, setLang } from "../i18n";
  import { feedbackState, setSfx, setHaptics } from "../feedback.svelte";
  import { quartzDispatch, type GraphicsSettings, type InputSettings } from "../quartz-api";
  import { toast } from "../store.svelte";

  /* 设置页 = 参照实现 SettingsScreen 1:1 八分区：渲染器 / 游戏 / 手柄 /
     启动器 / Java 管理 / 控制管理 / 关于。
     v0.2.42：原「控制」占位卡（纯说明文案）与「控制管理」合并 —— 用户裁定
     「为什么设置有 2 个控制」，现在控制只有一个入口（控制管理）。 */
  type Sec =
    | "renderer"
    | "game"
    | "gamepad"
    | "launcher"
    | "java"
    | "controlmanage"
    | "about";
  let sec = $state<Sec>("renderer");
  /* 参照实现 settingItems 同款：顺序与两条分隔线（Java 管理后、关于后）。 */
  const sections: { id: Sec; label: string; icon: string; division?: boolean }[] = [
    { id: "renderer", label: "渲染器", icon: "cube" },
    { id: "game", label: "游戏", icon: "play" },
    { id: "gamepad", label: "键鼠与手柄", icon: "console" },
    { id: "launcher", label: "启动器", icon: "settings" },
    { id: "java", label: "Java 管理", icon: "layers", division: true },
    { id: "controlmanage", label: "控制管理", icon: "grid" },
    { id: "about", label: "关于", icon: "check", division: true },
  ];
  const secFullNames: Record<Sec, string> = {
    renderer: "渲染设置",
    game: "游戏设置",
    gamepad: "键鼠与手柄",
    launcher: "启动器设置",
    java: "Java 管理",
    controlmanage: "控制管理",
    about: "关于",
  };
  $effect(() => {
    setSubTitle(secFullNames[sec]);
  });

  const currentLang = getLang();
  let jvmInput = $state("");
  let memSlider = $state(1024);
  let jvmInit = $state(false);

  /* 首次进入把后端值填进本地输入控件。
     v0.2.43 修复：此前以 jvmArgs !== "" 为门控 —— 绝大多数用户没填过自定义
     JVM 参数，滑杆永远停在 1024，保存过的内存值不回显（用户实测「内存设置
     无法正常使用」的 UI 侧根因）。改为只要后端 memory 到位即回填。 */
  $effect(() => {
    if (!jvmInit && settingsState.memory > 0) {
      jvmInput = settingsState.jvmArgs;
      memSlider = settingsState.memory;
      jvmInit = true;
    }
  });

  const memPercent = $derived(((memSlider - 512) / (8192 - 512)) * 100);

  function onMemInput(e: Event) {
    memSlider = Number((e.target as HTMLInputElement).value);
  }

  /* ---- 下载源镜像三档（参照实现 settings_launcher_mirror_* 同款） ---- */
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

  /* ---- 动画速度三档（参照实现 settings_launcher_animate_speed 同款；CSS 变量档位） ---- */
  const MOTION_OPTIONS = [
    { id: "slow", label: "慢" },
    { id: "normal", label: "标准" },
    { id: "fast", label: "快" },
  ] as const;
  type MotionSpeed = (typeof MOTION_OPTIONS)[number]["id"];
  const MOTION_KEY = "quartz.motionSpeed";
  function loadMotionSpeed(): MotionSpeed {
    return ((window.localStorage.getItem(MOTION_KEY) as MotionSpeed) || "normal");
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

  /* ---- 全屏（参照实现 settings_launcher_full_screen 同款语义） ---- */
  /* ---- 跨平台 FSR 1.0 + RCAS + MobileGL 画质增强（Android & iOS 共用） ---- */
  const FSR_PRESETS = [
    { id: "off", label: "关闭 (100%)" },
    { id: "ultra_quality", label: "超高质量 (77%)" },
    { id: "quality", label: "质量 (67%)" },
    { id: "balanced", label: "平衡 (59%)" },
    { id: "performance", label: "性能 (50%)" },
  ] as const;
  const MG_BACKENDS = [
    { id: "vulkan", label: "DirectVulkan（推荐）" },
    { id: "gles", label: "DirectGLES" },
    { id: "opengl40", label: "OpenGL 4.0" },
  ] as const;
  const FPS_CAPS = [0, 60, 90, 120, 144] as const;

  let gfx = $state<GraphicsSettings>({
    fsrPreset: "off",
    fsrRcas: 2,
    resolutionScale: 1.0,
    mobileglBackend: "vulkan",
    vsync: true,
    maxFps: 0,
    nativeRetina: true,
    fsrScale: 1.0,
    rcasSharpness: 0.33,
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
  });
  let unifiedLoaded = $state(false);

  $effect(() => {
    if (unifiedLoaded) return;
    unifiedLoaded = true;
    void quartzDispatch<GraphicsSettings>("graphics.settings_get")
      .then((g) => { if (g && g.fsrPreset) gfx = { ...gfx, ...g }; })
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
      /* WebView 可能拒绝无手势全屏 —— 静默 */
    }
  }
</script>

<section class="page page-wide">
  <div class="page-head rise" style="--i:0">
    <h2>设置</h2>
    <p class="page-sub">八分区侧栏（参照启动器 SettingsScreen 同款结构与分隔线）</p>
  </div>

  <div class="set-layout rise" style="--i:1">
    <!-- 参照实现 TabMenu：NavigationRailItem 分区列表（Java 管理 / 关于后分隔线） -->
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
    <div class="set-content">

  <!-- 渲染器分区 -->
  {#if sec === "renderer"}
    <div class="card panel rise" style="--i:1">
      <div class="card-title-row">
        <Icon name="cube" />
        <h3>渲染层</h3>
        <span class="badge badge-{envState.rendererBadge.cls}">{envState.rendererBadge.text}</span>
      </div>
      <p class="page-sub">GL 转译层与 JRE、LWJGL 一样全部在线下载，不随 APK 内置</p>
      <div>
        {#each envState.renderers as r (r.id)}
          <!-- v0.2.42：两行式渲染器卡（用户实测竖屏下「kw 渲染器一行只有一个字」：
               原单行 flex 塞 名称+说明+徽标+两按钮，窄屏被挤到逐字换行） -->
          <div class="renderer-row">
            <div class="renderer-row-main">
              <span class="renderer-name">{r.name}</span>
              {#if r.active}
                <span class="badge badge-ok">使用中</span>
              {:else if r.installed}
                <span class="badge badge-dim">已安装</span>
              {:else if !r.specAvailable}
                <span class="badge badge-dim">暂无源</span>
              {/if}
            </div>
            <div class="renderer-row-note">{r.note} · {r.sizeHint}</div>
            {#if r.specAvailable && !r.installed}
              <button class="btn btn-sm btn-primary renderer-act" onclick={() => downloadRenderer(r.id)}>下载</button>
            {/if}
            {#if r.installed && !r.active}
              <button class="btn btn-sm btn-ghost renderer-act" onclick={() => switchRenderer(r.id, r.name)}>切换</button>
            {/if}
          </div>
        {/each}
      </div>
      <div class="kv">
        <span class="kv-key">LWJGL 安卓包</span>
        <span class="kv-val">{envState.lwjglState}</span>
        {#if !envState.lwjglOk}
          <button class="btn btn-sm btn-primary" onclick={downloadLwjgl}>下载</button>
        {/if}
      </div>
      <ProgressCard
        title="渲染层"
        stage={rendererState.stage}
        percent={rendererState.percent}
        current={rendererState.current}
        total={rendererState.total}
        file={rendererState.file}
        visible={rendererState.visible}
        status={null}
      />
      <p class="hint">按实例覆盖渲染层：版本管理 → 版本卡片 → 设置（版本级优先于全局）</p>
    </div>

    <div class="card panel rise" style="--i:2">
      <div class="card-title-row">
        <Icon name="spark" />
        <h3>FSR 1.0 超分与画质增强</h3>
        <span class="badge badge-{gfx.fsrPreset === 'off' ? 'dim' : 'ok'}">
          {gfx.fsrPreset === "off" ? "未开启" : `FSR ${Math.round(gfx.fsrScale * 100)}%`}
        </span>
      </div>
      <p class="page-sub">Android（MobileGL / MobileGlues / Zink）与 iOS 统一生效，降低渲染负载同时保持画面清晰</p>
      <div class="kv kv-row">
        <span class="kv-key">FSR 1.0 超分档位</span>
        <span class="kv-val">推荐「质量」或「平衡」，帧率提升明显</span>
      </div>
      <div class="chip-row">
        {#each FSR_PRESETS as p (p.id)}
          <button
            class="chip"
            class:active={gfx.fsrPreset === p.id}
            onclick={() => void patchGfx({ fsrPreset: p.id })}
          >{p.label}</button>
        {/each}
      </div>
      <div class="kv kv-row" style="margin-top:10px">
        <span class="kv-key">RCAS 锐化强度</span>
        <span class="kv-val">{gfx.fsrRcas} / 6</span>
        <input
          type="range"
          min="0"
          max="6"
          step="1"
          value={gfx.fsrRcas}
          onchange={(e) => void patchGfx({ fsrRcas: Number((e.target as HTMLInputElement).value) })}
          style="width:140px"
        />
      </div>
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

  <!-- 游戏分区 -->
  {:else if sec === "game"}
    <div class="card panel rise" style="--i:1">
      <div class="card-title-row">
        <Icon name="bars" />
        <h3>性能</h3>
      </div>
      <div class="kv"><span class="kv-key">游戏内存分配</span><span class="kv-val">{memSlider} MB</span></div>
      <input
        type="range"
        min="512"
        max="8192"
        step="256"
        value={memSlider}
        style="--mem-p: {memPercent}%"
        oninput={onMemInput}
      />
      <div class="kv"><span class="kv-key">建议</span><span class="kv-val">2GB 内存设备 ≤1024MB；4GB 设备 1536–2048MB；上限与后端一致（512–8192MB）</span></div>
      <button class="btn btn-sm btn-primary" onclick={() => saveMemorySetting(memSlider)}>保存内存设置</button>
    </div>

    <div class="card panel rise" style="--i:2">
      <div class="card-title-row">
        <Icon name="download" />
        <h3>下载与隔离</h3>
        <span class="badge badge-dim">v0.2.66</span>
      </div>
      <div class="kv"><span class="kv-key">下载线程数</span>
        <span class="kv-val">{settingsState.downloadThreads > 0 ? `${settingsState.downloadThreads} 线程` : "自动（最高 256 并发）"}</span>
      </div>
      <div class="chip-row">
        {#each [0, 64, 128, 256, 512, 1024] as t (t)}
          <button
            class="chip"
            class:active={settingsState.downloadThreads === t}
            onclick={() => saveDownloadThreads(t)}
          >{t === 0 ? "自动" : `${t} 线程`}</button>
        {/each}
      </div>
      <p class="hint">与主流启动器同量级的数百并发 + 大文件分片（rustmc/游戏/资源/渲染层统一生效）；弱网可回低档</p>
      <div class="kv kv-row" style="margin-top:10px">
        <span class="kv-key">版本隔离</span>
        <span class="kv-val">{settingsState.versionIsolation ? "已开启（各版本独立存档/模组/配置）" : "已关闭（共用 .minecraft）"}</span>
        <button
          class="btn btn-sm {settingsState.versionIsolation ? 'btn-ghost' : 'btn-primary'}"
          onclick={() => saveVersionIsolation(!settingsState.versionIsolation)}
        >{settingsState.versionIsolation ? "关闭隔离" : "开启隔离"}</button>
      </div>
      <p class="hint">FCL/HMCL 同款语义：开启后 gameDir 落 versions/版本号/（资源/库仍全局共享）；「版本管理」里选中的实例优先于本开关</p>
    </div>

    <div class="card panel rise" style="--i:3">
      <div class="card-title-row">
        <Icon name="console" />
        <h3>启动参数</h3>
      </div>
      <p class="page-sub">自定义 JVM 参数（每行一条，追加到启动计划；-Xmx 由内存设置管理，无需重复填写）</p>
      <textarea class="tree" rows="3" placeholder={"-XX:+UseG1GC&#10;-Dfml.ignoreInvalidMinecraftCertificates=true"} bind:value={jvmInput}></textarea>
      <button class="btn btn-sm btn-primary" style="margin-top:10px" onclick={() => saveJvmArgs(jvmInput)}>
        保存 JVM 参数
      </button>
    </div>

    <div class="card panel rise" style="--i:4">
      <div class="card-title-row">
        <Icon name="refresh" />
        <h3>游戏文件维护</h3>
        <span class="badge badge-{settingsState.assetsBadge.cls}">{settingsState.assetsBadge.text}</span>
      </div>
      <p class="page-sub">启动编排（完整性校验与修复）每.onStart 自动执行；也可在此手动修复</p>
      <div class="kv"><span class="kv-key">资产索引</span><span class="kv-val">{settingsState.assetsIndex}</span></div>
      <div class="kv"><span class="kv-key">对象文件</span><span class="kv-val">{settingsState.assetsObjects}</span></div>
      <button class="btn btn-sm btn-primary" style="margin-top:8px" onclick={repairAssets}>修复资源文件</button>
    </div>

  <!-- 键鼠与手柄外设分区（Android KeyEvent / iOS GCKeyboard & GCMouse 统一映射） -->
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
        支持蓝牙 / OTG 实体键盘与鼠标直连游戏，纯 Rust 统一完成 Android KeyEvent 与 iOS USB HID → GLFW 键码映射。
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
        <span class="kv-val">{inp.pointerCapture ? "已开启" : "已关闭"}</span>
        <button
          class="btn btn-sm {inp.pointerCapture ? 'btn-primary' : 'btn-ghost'}"
          onclick={() => void patchInput({ pointerCapture: !inp.pointerCapture })}
        >{inp.pointerCapture ? "关闭" : "开启"}</button>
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
        <Icon name="grid" />
        <h3>蓝牙 / USB 游戏手柄</h3>
        <span class="badge badge-{inp.gamepadEnabled ? 'ok' : 'dim'}">{inp.gamepadEnabled ? "直通开启" : "已关闭"}</span>
      </div>
      <p class="page-sub">
        支持 Xbox / PlayStation / MFi 物理手柄即插即用，经原生桥直通至游戏输入层。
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
        <Icon name="settings" />
        <h3>详细启动日志</h3>
        <span class="badge badge-dim">诊断</span>
      </div>
      <p class="page-sub">
        关闭时只记录启动阶段和错误；开启后额外记录完整 JVM argv、classpath、
        JLI/renderer 阶段，便于定位黑屏。下次启动生效。
      </p>
      <div class="kv kv-row">
        <span class="kv-key">详细日志</span>
        <span class="kv-val">{settingsState.verboseLog ? "已开启" : "关闭"}</span>
        <button class="btn btn-sm {settingsState.verboseLog ? 'btn-primary' : 'btn-ghost'}"
          onclick={() => saveVerboseLog(!settingsState.verboseLog)}>
          {settingsState.verboseLog ? "关闭" : "开启"}
        </button>
      </div>
    </div>

    <div class="card panel rise" style="--i:1">
      <div class="card-title-row">
        <Icon name="settings" />
        <h3>语言</h3>
        <span class="badge badge-dim">Language / Ngôn ngữ</span>
      </div>
      <p class="page-sub">界面语言即时切换；英文 / 越南文覆盖导航、设置、任务与主要操作，游戏/模组名称保持原文。</p>
      <div class="chip-row">
        {#each LANGS as l (l.id)}
          <button class="chip" class:active={currentLang === l.id} onclick={() => setLang(l.id)}>
            {l.label}
          </button>
        {/each}
      </div>
    </div>

    <div class="card panel rise" style="--i:1">
      <div class="card-title-row">
        <Icon name="layers" />
        <h3>外观 · 设计语言</h3>
        <span class="badge badge-dim">实时切换</span>
      </div>
      <p class="page-sub">
        28 种设计语言，分六组：经典预设 / 玻璃与光 / 产品语言 / 极简理性 / 质感趣味 / 极客霓虹。
        经典预设组为七套 MD3 表达式预设（釉烬/绒玫/雾澜/冰川/原野暮光/钛影/静林之晨），
        支持明暗双模式跟随系统；其余语言配色取材 Style Atlas 图鉴。
        点击卡片即时应用全站，选择会被记住；侧栏与顶栏的色点可随时快切。默认：玻璃拟态。
      </p>
      <ThemePicker />
    </div>

    <div class="card panel rise" style="--i:2">
      <div class="card-title-row">
        <Icon name="spark" />
        <h3>动画与显示</h3>
      </div>
      <div class="kv kv-row">
        <span class="kv-key">动画速度</span>
        <span class="kv-val">界面过渡与反馈节奏（慢 / 标准 / 快 三档）</span>
      </div>
      <div class="chip-row">
        {#each MOTION_OPTIONS as m (m.id)}
          <button class="chip" class:active={motionSpeed === m.id} onclick={() => setMotionSpeed(m.id)}>
            {m.label}
          </button>
        {/each}
      </div>
      <div class="kv kv-row" style="margin-top:10px">
        <span class="kv-key">全屏显示</span>
        <span class="kv-val">{isFullscreen ? "已全屏" : "窗口化"}</span>
        <button class="btn btn-sm {isFullscreen ? 'btn-ghost' : 'btn-primary'}" onclick={toggleFullscreen}>
          {isFullscreen ? "退出全屏" : "进入全屏"}
        </button>
      </div>
      <p class="hint">全屏覆盖浏览器/WebView 安全区，隐藏系统状态栏</p>
      <!-- v0.2.37 交互反馈：清脆音效 + 振动（全局点击捕获，开关即时生效） -->
      <div class="kv kv-row" style="margin-top:10px">
        <span class="kv-key">清脆音效</span>
        <span class="kv-val">{feedbackState.sfx ? "已开启" : "已关闭"}</span>
        <button class="btn btn-sm {feedbackState.sfx ? 'btn-ghost' : 'btn-primary'}" onclick={() => setSfx(!feedbackState.sfx)}>
          {feedbackState.sfx ? "关闭" : "开启"}
        </button>
      </div>
      <div class="kv kv-row">
        <span class="kv-key">振动反馈</span>
        <span class="kv-val">{feedbackState.haptics ? "已开启" : "已关闭"}</span>
        <button class="btn btn-sm {feedbackState.haptics ? 'btn-ghost' : 'btn-primary'}" onclick={() => setHaptics(!feedbackState.haptics)}>
          {feedbackState.haptics ? "关闭" : "开启"}
        </button>
      </div>
      <p class="hint">点击按钮播放合成提示音（高频短音 40ms）并轻振 8ms；振动需设备支持（iOS 网页自动降级为仅音效）</p>
    </div>

    <div class="card panel rise" style="--i:3">
      <div class="card-title-row">
        <Icon name="download" />
        <h3>下载源镜像</h3>
        <span class="badge badge-{mirrorBadge.cls}">{mirrorBadge.text}</span>
      </div>
      <p class="page-sub">
        三档策略（自动 / 官方 / 镜像）：游戏源 = Mojang 官方 ↔ BMCLAPI
        （bmclapi2.bangbang93.com）；资源平台源 = Modrinth / CurseForge 官方 ↔ MCIM
        公共镜像（mod.mcimirror.top，CurseForge 免密钥）。
        镜像档位下镜像优先、失败自动回退官方。
      </p>
      <div class="kv"><span class="kv-key">游戏源（版本清单/库/资源）</span></div>
      <div class="chip-row">
        {#each MIRROR_OPTIONS as o (o.id)}
          <button class="chip" class:active={mirrorState.gameSource === o.id} onclick={() => applyMirror(o.id, mirrorState.addonSource)}>
            {o.label}
          </button>
        {/each}
      </div>
      <div class="kv" style="margin-top:10px"><span class="kv-key">资源平台源（Modrinth / CurseForge）</span></div>
      <div class="chip-row">
        {#each MIRROR_OPTIONS as o (o.id)}
          <button class="chip" class:active={mirrorState.addonSource === o.id} onclick={() => applyMirror(mirrorState.gameSource, o.id)}>
            {o.label}
          </button>
        {/each}
      </div>
    </div>

    <div class="card panel rise" style="--i:4">
      <div class="card-title-row">
        <Icon name="folder" />
        <h3>存储</h3>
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
        <Icon name="cube" />
        <h3>Java 运行时管理</h3>
      </div>
      <p class="page-sub">
        按游戏版本自动选择合适的 Java 大版本（启动前自动下载对应运行时）；也可在此手动预下载。
        离线备用：把 .tar.xz / .zip 放进 <code>quartz-game/jre-import/</code>（文件 App / adb），点「导入」即装（iOS 仅 TrollStore 渠道可导伪签包）。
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
              <button class="btn btn-sm btn-primary" onclick={() => downloadJavaRuntime(j.major)}>下载</button>
            {:else}
              <span class="badge badge-dim">无源</span>
            {/if}
          </div>
        {/each}
        <div class="kv" style="flex-direction:row;align-items:center;gap:12px">
          <span class="kv-key" style="min-width:70px">本地导入</span>
          <span class="kv-val" style="flex:1">扫 jre-import/ 目录取最新包（tar.xz / zip），自动识别版本</span>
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

  <!-- 控制管理分区：v0.2.41 布局库 + 可视化编辑器（FCL/ZL2 对标） -->
  {:else if sec === "controlmanage"}
    <div class="card panel rise" style="--i:1">
      <div class="card-title-row">
        <Icon name="grid" />
        <h3>控制布局管理</h3>
        <span class="badge badge-dim">v0.2.41</span>
      </div>
      <ControlManage />
    </div>

  <!-- 关于分区 -->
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
      <div class="kv"><span class="kv-key">内容源</span><span class="kv-val">Modrinth（CurseForge / MCIM 接入中）</span></div>
      <div class="kv"><span class="kv-key">开源许可</span><span class="kv-val">GPL-3.0</span></div>
    </div>

    <!-- v0.2.71 EULA 合规声明（Rust 启动器生态通行模板：sunrise 上游 /
         Modrinth App / WUHUICL 同款四要素）：非官方声明 + 商标归属 +
         授权要求 + 官方来源说明 -->
    <div class="card panel rise" style="--i:2">
      <div class="card-title-row">
        <Icon name="check" />
        <h3>Minecraft EULA 合规声明</h3>
      </div>
      <p class="page-sub">
        <b>Quartz 是独立的非官方第三方启动器</b>，与 Mojang Studios、Microsoft
        Corporation、Xbox Game Studios 无任何从属、授权或合作关系。
        "Minecraft" 及 "我的世界" 是 Mojang Synergies AB / Microsoft Corporation
        的注册商标，相关标识仅作描述性使用。
      </p>
      <p class="page-sub">
        <b>游戏文件来源</b>：本启动器不捆绑 Minecraft 客户端、资源或任何 Mojang
        制作的内容 —— Java 链路的版本清单、库与资源文件全部在运行时从 Mojang 官方服务器
        （piston-meta.mojang.com / libraries.minecraft.net / resources.download.minecraft.net）
        获取（镜像档位仅改传输通道，文件本体与校验和均为官方原件）。
      </p>
      <p class="page-sub">
        <b>授权要求</b>：加入正版服务器与 Realms 需已购买 Minecraft: Java Edition
        并通过 Microsoft 账号登录；离线模式仅供已购玩家单机/局域网使用。
        本启动器免费开源，不销售游戏内容，不提供任何绕过授权的途径。
      </p>
      <p class="page-sub">
        条款全文：<a href="https://www.minecraft.net/eula" target="_blank" rel="noreferrer">Minecraft EULA</a>
        · <a href="https://www.minecraft.net/usage-guidelines" target="_blank" rel="noreferrer">Usage Guidelines（使用指南）</a>
      </p>
    </div>

    <div class="card panel rise" style="--i:2">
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
  /* 0.2.34 横屏适配：全宽贴两缘（上限移除，类名保留作语义锚点） */
  .page-wide { width: 100%; }
  .set-layout {
    display: flex;
    gap: 14px;
    align-items: flex-start;
  }
  .set-rail {
    width: 104px;
    flex-shrink: 0;
    display: flex;
    flex-direction: column;
    align-items: stretch;
    gap: 6px;
    padding: 12px 8px;
    position: sticky;
    top: 12px;
  }
  .set-rail-item {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 4px;
    padding: 9px 6px;
    border: none;
    border-radius: var(--r-md, 12px);
    background: transparent;
    color: var(--text-faint);
    cursor: pointer;
    font-size: 12px;
    font-weight: 700;
  }
  .set-rail-item:hover { background: var(--bg-hover); color: var(--text); }
  .set-rail-item.active {
    background: var(--bg-inset);
    color: var(--text);
    border: var(--border-w) solid var(--border);
  }
  .set-rail-divider {
    width: 40%;
    margin: 8px auto;
    border-top: 1px solid var(--border);
    opacity: 0.4;
  }
  .set-content {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 16px;
  }
  /* 横屏锁定后视口宽度 ≥ ~600px（用户设备 703）：左侧 Rail 常驻（参照实现 无折叠档），
     仅极窄窗口（网页演示缩窗）才退化为两列网格 */
  @media (max-width: 540px) {
    .set-layout { flex-direction: column; }
    .set-rail {
      width: 100%;
      flex-direction: row;
      flex-wrap: wrap;
      position: static;
    }
    .set-rail-divider { display: none; }
    .set-rail-item { flex: 1 1 40%; flex-direction: row; justify-content: center; }
    .set-content { width: 100%; }
  }
  /* v0.2.42 渲染器两行式卡：竖屏不再逐字换行（原单行 min-width:110px 名称 +
     flex 说明 + 徽标 + 按钮在窄屏挤爆） */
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
</style>
