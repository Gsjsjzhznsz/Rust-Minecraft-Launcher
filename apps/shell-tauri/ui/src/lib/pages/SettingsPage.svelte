<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { fade } from "svelte/transition";
  import Icon from "../components/Icon.svelte";
  import ControlManage from "../components/ControlManage.svelte";
  import ProgressCard from "../components/ProgressCard.svelte";
  import {
    setSubTitle,
    toast,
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
    settingsState,
    switchRenderer,
  } from "../store.svelte";
  import ThemePicker from "../components/ThemePicker.svelte";
  import { feedbackState, setSfx, setHaptics } from "../feedback.svelte";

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
  let iosRenderer = $state(-1);
  let switching = $state(false);
  async function setIosRenderer(value: number) {
    if (switching) return;
    switching = true;
    try {
      iosRenderer = await invoke<number>("ios_renderer", { value });
    } catch (error) {
      toast(String(error), "err");
    } finally {
      switching = false;
    }
  }
  $effect(() => {
    if (envState.meta?.nativeControls) void invoke<number>("ios_renderer", { value: -1 })
      .then(value => { iosRenderer = value; }).catch(error => toast(String(error), "err"));
  });
  let openingControls = $state(false);
  async function selectSection(id: Sec) {
    if (id !== "controlmanage" || !envState.meta?.nativeControls) {
      sec = id;
      return;
    }
    if (openingControls) return;
    openingControls = true;
    try {
      await invoke("open_ios_controls");
    } catch (error) {
      toast(String(error), "err");
    } finally {
      openingControls = false;
    }
  }
  /* 参照实现 settingItems 同款：顺序与两条分隔线（Java 管理后、关于后）。 */
  const sections: { id: Sec; label: string; icon: string; division?: boolean }[] = [
    { id: "renderer", label: "渲染器", icon: "cube" },
    { id: "game", label: "游戏", icon: "play" },
    { id: "gamepad", label: "手柄", icon: "console" },
    { id: "launcher", label: "启动器", icon: "settings" },
    { id: "java", label: "Java 管理", icon: "layers", division: true },
    { id: "controlmanage", label: "控制管理", icon: "grid" },
    { id: "about", label: "关于", icon: "check", division: true },
  ];
  const secFullNames: Record<Sec, string> = {
    renderer: "渲染设置",
    game: "游戏设置",
    gamepad: "手柄设置",
    launcher: "启动器设置",
    java: "Java 管理",
    controlmanage: "控制管理",
    about: "关于",
  };
  $effect(() => {
    setSubTitle(secFullNames[sec]);
    if (sec === "java" && envState.meta?.nativeControls) void refreshJavaRuntimes();
  });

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
    <p class="page-sub">{envState.meta?.nativeControls ? "点按「键位」编辑游戏触控布局" : "八分区侧栏（参照启动器 SettingsScreen 同款结构与分隔线）"}</p>
  </div>

  <div class="set-layout rise" style="--i:1">
    <!-- 参照实现 TabMenu：NavigationRailItem 分区列表（Java 管理 / 关于后分隔线） -->
    <nav class="set-rail card panel" aria-label="设置分区">
      {#each sections as s (s.id)}
        {#if s.division}
          <div class="set-rail-divider"></div>
        {/if}
        <button class="set-rail-item" class:active={sec === s.id} onclick={() => selectSection(s.id)}>
          <Icon name={s.icon} />
          <span>{s.id === "controlmanage" && envState.meta?.nativeControls ? "键位" : s.label}</span>
        </button>
      {/each}
    </nav>
    <div class="set-content">

  <!-- 渲染器分区 -->
  {#if sec === "renderer" && envState.meta?.nativeControls}
    <div class="card panel rise" style="--i:1">
      <div class="card-title-row"><Icon name="cube" /><h3>游戏渲染器</h3></div>
      <p class="page-sub">所有实例共用，下次启动游戏时生效。</p>
      {#each ["ANGLE", "Zink", "MobileGlues"] as name, id}
        <div class="renderer-row">
          <div class="renderer-row-main">
            <span class="renderer-name">{name}</span>
            {#if iosRenderer === id}<span class="badge badge-ok">已选择</span>{/if}
          </div>
          <div class="renderer-row-note">{["默认 · OpenGL / Metal", "实验性 · Mesa / Vulkan / MoltenVK", "实验性 · OpenGL / GLES / ANGLE Metal"][id]}</div>
          {#if iosRenderer !== id}
            <button class="btn btn-sm btn-primary renderer-act" disabled={switching || iosRenderer < 0} onclick={() => setIosRenderer(id)}>选择</button>
          {/if}
        </div>
      {/each}
    </div>
  {:else if sec === "renderer"}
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

  <!-- 手柄分区（原生层架构位） -->
  {:else if sec === "gamepad"}
    <div class="card panel rise" style="--i:1">
      <div class="card-title-row">
        <Icon name="grid" />
        <h3>手柄</h3>
        <span class="badge badge-dim">原生层</span>
      </div>
      <p class="page-sub">
        物理手柄经 GLFW 桥直通（参照实现 SDL 直通同位能力）；蓝牙 / USB 手柄即插即用，
        按键映射与死区设置随原生层交付。
      </p>
    </div>

  <!-- 启动器分区 -->
  {:else if sec === "launcher"}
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
      {#if envState.meta?.nativeControls}
        <p class="page-sub">原版 1.20.1 使用 Java 17，1.21.11 使用 Java 21，26.x 正式版按 Java 25 尝试启动。下载到 java_runtimes 后按版本自动匹配，优先使用同一主版本的自选目录。</p>
        <p class="list-note">已安装仅表示文件齐全。iOS 会在启动时检查动态库签名。</p>
        <button class="btn btn-primary" onclick={() => invoke("open_ios_runtimes").catch(error => toast(String(error), "err"))}>扫描并选择 Java</button>
      {:else}
      <p class="page-sub">
        按游戏版本自动选择合适的 Java 大版本（启动前自动下载对应运行时）；也可在此手动预下载。
        离线备用：把 .tar.xz / .zip 放进 <code>quartz-game/jre-import/</code>（文件 App / adb），点「导入」即装（iOS 仅 TrollStore 渠道可导伪签包）。
      </p>
      {/if}
      {#if javaState.list === null}
        <div class="list-note">检测中…</div>
      {:else}
        {#each javaState.list.filter(j => !envState.meta?.nativeControls || j.major !== 8) as j (j.major)}
          <div class="kv" style="flex-direction:row;align-items:center;gap:12px">
            <span class="kv-key" style="min-width:70px">Java {j.major}</span>
            <span class="kv-val" style="flex:1">
              {#if j.installed}
                {envState.meta?.nativeControls ? "已安装" : "已就绪"}{j.version ? `（${j.version}）` : ""}
              {:else if j.specAvailable}
                未下载（启动需要时自动获取）
              {:else}
                暂无下载源
              {/if}
            </span>
            {#if j.installed && envState.meta?.nativeControls}
              <button class="btn btn-sm" disabled={rtState.visible} onclick={() => downloadJavaRuntime(j.major)}>重新下载</button>
            {:else if j.installed}
              <span class="badge badge-ok">就绪</span>
            {:else if j.specAvailable}
              <button class="btn btn-sm btn-primary" disabled={rtState.visible} onclick={() => downloadJavaRuntime(j.major)}>下载</button>
            {:else}
              <span class="badge badge-dim">无源</span>
            {/if}
          </div>
        {/each}
        {#if !envState.meta?.nativeControls}
        <div class="kv" style="flex-direction:row;align-items:center;gap:12px">
          <span class="kv-key" style="min-width:70px">本地导入</span>
          <span class="kv-val" style="flex:1">扫 jre-import/ 目录取最新包（tar.xz / zip），自动识别版本</span>
          <button class="btn btn-sm btn-primary" onclick={() => importJavaRuntimePack()}>导入</button>
        </div>
        {/if}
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
