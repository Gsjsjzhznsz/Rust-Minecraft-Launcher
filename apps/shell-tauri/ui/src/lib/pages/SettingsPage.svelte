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

  type Sec =
    | "renderer"
    | "game"
    | "gamepad"
    | "launcher"
    | "java"
    | "controlmanage"
    | "about";
  let sec = $state<Sec>("game");

  const sections: { id: Sec; label: string; icon: string; division?: boolean }[] = [
    { id: "game", label: "游戏", icon: "play" },
    { id: "renderer", label: "渲染器", icon: "cube" },
    { id: "java", label: "Java 管理", icon: "layers" },
    { id: "launcher", label: "启动器", icon: "settings", division: true },
    { id: "controlmanage", label: "控制管理", icon: "grid" },
    { id: "gamepad", label: "手柄", icon: "console" },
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
  });

  const currentLang = getLang();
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

  const MEM_PRESETS = [1024, 2048, 3072, 4096, 6144, 8192];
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
    <p class="page-sub">配置游戏内存、版本隔离、渲染器、Java 运行时、外观主题与下载镜像源。</p>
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
            <span class="badge badge-{memDirty ? 'warn' : 'ok'}">{memSlider} MB</span>
          </div>
          <div class="chip-row" style="margin-bottom:12px">
            {#each MEM_PRESETS as mb (mb)}
              <button
                class="chip"
                class:active={memSlider === mb}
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
          <p class="hint">建议：原版 1–2 GB，大型整合包 3–4 GB 以上（范围 512–8192 MB）。</p>
          <div style="margin-top:10px">
            <button
              class="btn btn-sm btn-primary"
              onclick={() => saveMemorySetting(memSlider)}
            >
              {memDirty ? `保存内存设置 (${memSlider} MB)` : "保存内存设置"}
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
          <p class="hint">适用于游戏本体、资源与渲染层下载；网络不稳定时可调低线程数。</p>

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

        <div class="card panel rise" style="--i:3">
          <div class="card-title-row">
            <Icon name="console" />
            <h3>自定义 JVM 参数</h3>
          </div>
          <p class="page-sub">每行一条附加参数；-Xmx 已由内存设置自动管理，无需重复填写。</p>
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
          <p class="page-sub">每次启动游戏前会自动校验并补全缺失资源，也可在此手动触发修复。</p>
          <div class="kv"><span class="kv-key">资产索引</span><span class="kv-val">{settingsState.assetsIndex}</span></div>
          <div class="kv"><span class="kv-key">对象文件</span><span class="kv-val">{settingsState.assetsObjects}</span></div>
          <button class="btn btn-sm btn-primary" style="margin-top:8px" onclick={repairAssets}>
            修复资源文件
          </button>
        </div>

      <!-- 渲染器分区 -->
      {:else if sec === "renderer"}
        <div class="card panel rise" style="--i:1">
          <div class="card-title-row">
            <Icon name="cube" />
            <h3>渲染器管理</h3>
            <span class="badge badge-{envState.rendererBadge.cls}">{envState.rendererBadge.text}</span>
          </div>
          <p class="page-sub">按需在线下载并切换 OpenGL / Vulkan 转译渲染层。</p>
          <div>
            {#each envState.renderers as r (r.id)}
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
                  <button class="btn btn-sm btn-primary renderer-act" onclick={() => downloadRenderer(r.id)}>
                    下载
                  </button>
                {/if}
                {#if r.installed && !r.active}
                  <button class="btn btn-sm btn-ghost renderer-act" onclick={() => switchRenderer(r.id, r.name)}>
                    切换使用
                  </button>
                {/if}
              </div>
            {/each}
          </div>
          <div class="kv">
            <span class="kv-key">LWJGL 运行库</span>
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
          <p class="hint">需要针对单个版本覆盖渲染器时，请前往「版本管理 → 设置 → 概览」。</p>
        </div>

      <!-- 手柄分区 -->
      {:else if sec === "gamepad"}
        <div class="card panel rise" style="--i:1">
          <div class="card-title-row">
            <Icon name="console" />
            <h3>手柄支持</h3>
            <span class="badge badge-ok">即插即用</span>
          </div>
          <p class="page-sub">
            支持蓝牙与 USB 物理手柄经 GLFW 直通接入，自定义按键映射与摇杆死区调节将随后续版本更新。
          </p>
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
            内置 28 套设计语言与明暗主题，点击卡片即时切换全站外观。
          </p>
          <ThemePicker />
        </div>

        <div class="card panel rise" style="--i:2">
          <div class="card-title-row">
            <Icon name="settings" />
            <h3>语言 / Language</h3>
          </div>
          <p class="page-sub">切换启动器界面语言（游戏与模组名称保持原文）。</p>
          <div class="chip-row">
            {#each LANGS as l (l.id)}
              <button class="chip" class:active={currentLang === l.id} onclick={() => setLang(l.id)}>
                {l.label}
              </button>
            {/each}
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
              <div class="set-switch-sub">记录完整 JVM 参数与渲染器初始化链路，便于排查黑屏或崩溃</div>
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
            镜像档位下优先使用国内高速镜像（BMCLAPI / MCIM），失败时自动回退官方源。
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
            启动游戏时会自动匹配并下载对应版本的 Java 运行时；也可在此提前下载或从 <code>quartz-game/jre-import/</code> 本地导入。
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
          <div class="kv"><span class="kv-key">开源许可</span><span class="kv-val">GPL-3.0</span></div>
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
</style>
