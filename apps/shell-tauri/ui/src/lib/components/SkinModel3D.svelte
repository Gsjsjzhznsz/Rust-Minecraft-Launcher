<script lang="ts">
  /**
   * SkinModel3D.svelte —— 账号 3D 皮肤模型预览。
   *
   * v0.2.51 起改用 skinview3d 3.4.2（vendor ESM，见 lib/vendor/）。
   * v0.2.45–0.2.50 的手写 WebGL1 引擎连续两轮实机缺陷（旋转矩阵列归零
   * + UV v 累加错位，v0.2.50 修复后仍炸出第三处）：loadSkin 把纹理宽
   * 硬编码 64（buildMesh(...,64,img.height)），littleskin 生态的 HD 皮肤
   * （128x128 等）UV 采样整片错乱 —— 实机「皮肤模型依旧异常」。手写
   * 管线覆盖面（HD/legacy/slim/披风/自动适配）远小于成熟库，按用户要求
   * 换 skinview3d（Blessing Skin / 皮肤站同款查看器，MIT）：
   * - 自动处理 64x64 / 64x32（老皮肤镜像补左手）/ HD（128/256/512，
   *   按宽度等比缩放 UV）；
   * - model="slim"（Alex 3px 臂）/ classic（Steve 4px 臂）；
   * - OrbitControls 触控旋转 + 捏合缩放 + idle 摆手动画；
   * - preserveDrawingBuffer 供 ui_parity_check readPixels/toDataURL 断言。
   *
   * v0.2.52 功能扩充（此前仅 IdleAnimation + 自转，用户反馈「功能有点少」）：
   * - 底部工具条：7 种动画（站立/行走/奔跑/飞行/游泳/潜行/挥手，均为
   *   vendor bundle 实际导出的类，见 export 尾部）、暂停/继续、放大/缩小
   *   （zoom clamp 0.5~2.0）、正面/背面（相机归位 + 拨 playerWrapper.rotation.y，
   *   与 autoRotate 的累加坐标系同源，不与 OrbitControls 打架）、重置视角
   *   （resetCameraPose）、自转开关、PNG 截图导出（preserveDrawingBuffer
   *   已开 → toDataURL 随时可读）；
   * - capeUrl prop → viewer.loadCape()（null = resetCape 摘披风）；
   *   装载失败仅 console.error，绝不让预览崩。
   *
   * DOM 契约（回归锚点）：.skin3d-wrap > canvas —— parity 断言选择器。
   * 工具条是 canvas 的兄弟节点（absolute 覆盖层），不改画布几何。
   */
  import { onMount, onDestroy } from "svelte";
  import Icon from "./Icon.svelte";
  import {
    SkinViewer,
    IdleAnimation,
    WalkingAnimation,
    RunningAnimation,
    FlyingAnimation,
    SwimAnimation,
    CrouchAnimation,
    WaveAnimation,
  } from "../vendor/skinview3d.esm";

  let {
    dataUrl = null,
    model = "classic",
    capeUrl = null,
    height = 260,
  }: {
    dataUrl?: string | null;
    model?: string;
    capeUrl?: string | null;
    height?: number;
  } = $props();

  let canvas: HTMLCanvasElement | null = $state(null);
  let wrap: HTMLDivElement | null = $state(null);
  let failed = $state(false);

  // 工具条 UI 状态（仅驱动按钮高亮/文案）
  let animKey = $state("idle");
  let paused = $state(false);
  let autoRotate = $state(true);

  // 渲染器（非响应式；skinview3d 内部持有 rAF 循环）
  let viewer: SkinViewer | null = null;
  let ro: ResizeObserver | null = null;

  /** 7 种动画清单（make 惰性实例化；全部为 vendor 实际导出的动画类）。 */
  const ANIMS: { key: string; label: string; make: () => IdleAnimation }[] = [
    { key: "idle", label: "站立", make: () => new IdleAnimation() },
    { key: "walk", label: "行走", make: () => new WalkingAnimation() },
    { key: "run", label: "奔跑", make: () => new RunningAnimation() },
    { key: "fly", label: "飞行", make: () => new FlyingAnimation() },
    { key: "swim", label: "游泳", make: () => new SwimAnimation() },
    { key: "crouch", label: "潜行", make: () => new CrouchAnimation() },
    { key: "wave", label: "挥手", make: () => new WaveAnimation() },
  ];

  /** 披风装载（mountViewer 初装 + capeUrl 热更新共用）。loadCape(null) 走
   *  resetCape 同步摘除（不返回 Promise），字符串走 <img> 异步解码 ——
   *  两条路都收进 Promise.resolve().catch()，失败只留日志。 */
  function applyCape(url: string | null): void {
    if (!viewer) return;
    try {
      Promise.resolve(viewer.loadCape(url ?? null)).catch((e) =>
        console.error("[skin3d] 披风装载失败", e),
      );
    } catch (e) {
      console.error("[skin3d] 披风装载失败", e);
    }
  }

  function mountViewer(): void {
    if (!canvas) return;
    try {
      const wCss = canvas.clientWidth || 220;
      const hCss = canvas.clientHeight || height;
      viewer = new SkinViewer({
        canvas,
        width: wCss,
        height: hCss,
        skin: dataUrl ?? null,
        model: model === "slim" ? "slim" : "default",
        fov: 32,
        zoom: 0.9,
        preserveDrawingBuffer: true, // parity 像素断言依赖（无它 readPixels 恒空）
      });
      viewer.animation = new IdleAnimation(); // 站立摆手（皮肤站同款 idle）
      viewer.autoRotate = true; // 待机自转；用户拖拽时 OrbitControls 会接管
      viewer.autoRotateSpeed = 1.2;
      applyCape(capeUrl); // 披风初装：走统一入口，失败可 catch（构造器 cape 选项的 promise 无法捕获）
      // 对话框开合/视口旋转引起容器尺寸变化 → 同步渲染缓冲
      ro = new ResizeObserver(() => {
        if (!viewer || !canvas) return;
        const w = canvas.clientWidth;
        const h = canvas.clientHeight || height;
        if (w > 0 && h > 0) viewer.setSize(w, h);
      });
      if (canvas.parentElement) ro.observe(canvas.parentElement);
    } catch (e) {
      console.error("[skin3d] skinview3d 初始化失败", e);
      viewer = null;
      failed = true;
    }
  }

  // dataUrl / model / capeUrl 变化 → 热更新（首跑时 viewer 未就绪跳过，onMount 兜底）
  $effect(() => {
    if (!viewer) return;
    try {
      viewer.skin = dataUrl ?? null;
      viewer.model = model === "slim" ? "slim" : "default";
      applyCape(capeUrl); // 披风从有到无 = loadCape(null) → resetCape
    } catch (e) {
      console.error("[skin3d] 皮肤更新失败", e);
    }
  });

  function setAnim(key: string): void {
    animKey = key;
    paused = false; // 新动画实例从 paused=false 起播，按钮态同步
    if (!viewer) return;
    const a = ANIMS.find((x) => x.key === key);
    if (!a) return;
    try {
      // animation setter 内部会 resetJoints + 复位姿态，切动画无残留
      viewer.animation = a.make();
    } catch (e) {
      console.error("[skin3d] 动画切换失败", e);
    }
  }

  function togglePause(): void {
    if (!viewer?.animation) return;
    viewer.animation.paused = !viewer.animation.paused;
    paused = viewer.animation.paused;
  }

  /** zoom 步进（clamp 0.5~2.0）：skinview3d 的相机距离下限 10 会吞掉过小
   *  zoom，因此前端自行夹取，保证按钮手感一致。 */
  function zoomBy(d: number): void {
    if (!viewer) return;
    try {
      viewer.zoom = Math.min(2, Math.max(0.5, viewer.zoom + d));
    } catch (e) {
      console.error("[skin3d] 缩放失败", e);
    }
  }

  /** 正面/背面：相机归位（resetCameraPose）+ 拨模型根节点 yaw ——
   *  camera 默认停在 +z 看脸，所以 wrapper yaw 0=正面、π=背面。
   *  直接设与 autoRotate 的累加坐标系一致（不做补间，避免和
   *  OrbitControls 阻尼互相拉扯）。 */
  function faceView(back: boolean): void {
    if (!viewer) return;
    try {
      viewer.resetCameraPose();
      viewer.playerWrapper.rotation.y = back ? Math.PI : 0;
    } catch (e) {
      console.error("[skin3d] 视角切换失败", e);
    }
  }

  /** 重置视角：相机归位 + 模型 yaw 归零 + zoom 回初始 0.9。 */
  function resetView(): void {
    if (!viewer) return;
    try {
      viewer.resetCameraPose();
      viewer.playerWrapper.rotation.y = 0;
      viewer.zoom = 0.9;
    } catch (e) {
      console.error("[skin3d] 视角重置失败", e);
    }
  }

  function toggleRotate(): void {
    if (!viewer) return;
    autoRotate = !autoRotate;
    viewer.autoRotate = autoRotate;
  }

  /** PNG 截图导出：preserveDrawingBuffer:true 已开 → toDataURL 随时可读；
   *  经临时 <a download> 触发浏览器下载（WebView 同样支持）。 */
  function screenshot(): void {
    if (!viewer) return;
    try {
      const url = viewer.canvas.toDataURL("image/png");
      const a = document.createElement("a");
      a.href = url;
      a.download = `skin-${Date.now()}.png`;
      document.body.appendChild(a);
      a.click();
      a.remove();
    } catch (e) {
      console.error("[skin3d] 截图导出失败", e);
    }
  }

  onMount(() => {
    if (!canvas) return;
    if (typeof ResizeObserver === "undefined" || !("WebGL2RenderingContext" in window)) {
      // 极旧 WebView：无 WebGL2 / ResizeObserver —— 走文字兜底
      failed = true;
      return;
    }
    mountViewer();
  });

  onDestroy(() => {
    ro?.disconnect();
    ro = null;
    viewer?.dispose();
    viewer = null;
  });
</script>

<div class="skin3d-wrap" bind:this={wrap} style="height:{height}px">
  {#if failed}
    <div class="skin3d-fallback">当前环境不支持 3D 皮肤预览</div>
  {:else}
    <canvas bind:this={canvas} style="touch-action:none"></canvas>
    <!-- 工具条：absolute 覆盖层 + pointer-events:none 容器（空隙不拦截画布
         拖拽，仅按钮可点），不改变 .skin3d-wrap > canvas 几何 —— parity
         断言的画布宽度/像素检查不受影响。
         v0.2.55 按钮正经化（用户裁定「3d皮肤预览的按钮能不能写好点」）：
         动画组 / 操作组两行分组；动作按钮 = Icon 图标 + 文案；全部 token
         配色（随 21 套主题走）、hover/active/disabled/aria-pressed 全态；
         视觉紧凑但点击热区经 ::after 外扩至 ≥44px（移动端最小热区）。 -->
    <div class="skin3d-bar">
      <div class="skin3d-bar-row" role="group" aria-label="动作动画">
        {#each ANIMS as a (a.key)}
          <button
            class="skin3d-chip"
            class:on={animKey === a.key}
            aria-pressed={animKey === a.key}
            onclick={() => setAnim(a.key)}>{a.label}</button
          >
        {/each}
      </div>
      <div class="skin3d-bar-row" role="toolbar" aria-label="视角与导出">
        <button
          class="skin3d-chip skin3d-op"
          aria-pressed={paused}
          onclick={togglePause}>
          <Icon name={paused ? "play" : "pause"} />
          {paused ? "继续" : "暂停"}
        </button>
        <button class="skin3d-chip skin3d-op" onclick={() => zoomBy(0.1)}>
          <Icon name="zoom-in" />放大
        </button>
        <button class="skin3d-chip skin3d-op" onclick={() => zoomBy(-0.1)}>
          <Icon name="zoom-out" />缩小
        </button>
        <button class="skin3d-chip skin3d-op" onclick={() => faceView(false)}>正面</button>
        <button class="skin3d-chip skin3d-op" onclick={() => faceView(true)}>背面</button>
        <button class="skin3d-chip skin3d-op" onclick={resetView}>
          <Icon name="refresh" />重置
        </button>
        <button
          class="skin3d-chip skin3d-op"
          aria-pressed={autoRotate}
          onclick={toggleRotate}>
          <Icon name="rotate" />自转
        </button>
        <button class="skin3d-chip skin3d-op" onclick={screenshot}>
          <Icon name="camera" />截图
        </button>
      </div>
    </div>
  {/if}
</div>

<style>
  .skin3d-wrap {
    width: 100%;
    position: relative;
    overflow: hidden;
    border-radius: 12px;
    background: linear-gradient(180deg, rgba(255, 255, 255, 0.04), rgba(255, 255, 255, 0.01));
    cursor: grab;
  }
  .skin3d-wrap:active {
    cursor: grabbing;
  }
  .skin3d-wrap canvas {
    width: 100%;
    height: 100%;
    display: block;
    outline: none;
  }
  .skin3d-fallback {
    position: absolute;
    inset: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    font-size: 12px;
    opacity: 0.55;
  }
  /* 工具条：底部半透明覆盖（容器 pointer-events:none → 空隙透给画布拖拽）。
     v0.2.55：两行分组（动画 / 视角与导出），全部消费主题 token ——
     原 rgba 硬编码暗色胶囊在浅色主题（glass 等 21 套）下对比度脏。 */
  .skin3d-bar {
    position: absolute;
    left: 6px;
    right: 6px;
    bottom: 6px;
    z-index: 2;
    display: flex;
    flex-direction: column;
    gap: 6px;
    align-items: center;
    pointer-events: none;
  }
  .skin3d-bar-row {
    display: flex;
    flex-wrap: wrap; /* 手机窄屏自动换行 */
    gap: 6px;
    justify-content: center;
    align-items: center;
    pointer-events: none;
  }
  /* 统一按钮基形：token 配色 + 全态 + ≥44px 点击热区（视觉保持紧凑，
     热区经 ::after 向外扩 7px —— 30px 视觉 + 7×2 ≈ 44px，移动端最小
     热区规范；伪元素不接收视觉，只吃点击，且不参与 flex 布局）。 */
  .skin3d-chip {
    pointer-events: auto;
    position: relative;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 5px;
    min-height: 30px;
    padding: 5px 12px;
    border-radius: var(--r-pill, 999px);
    border: var(--border-w, 1px) solid var(--border-dim, rgba(255, 255, 255, 0.5));
    background: var(--bg-panel-2, rgba(10, 12, 16, 0.55));
    color: var(--text, #e8ebf1);
    font-family: inherit;
    font-size: 12px;
    font-weight: 600;
    line-height: 1.2;
    white-space: nowrap;
    cursor: pointer;
    -webkit-backdrop-filter: blur(6px);
    backdrop-filter: blur(6px);
    transition:
      transform var(--motion-fast, 140ms) var(--ease-out, ease-out),
      background-color var(--motion-fast, 140ms) var(--ease-out, ease-out),
      border-color var(--motion-fast, 140ms) var(--ease-out, ease-out),
      color var(--motion-fast, 140ms) var(--ease-out, ease-out);
  }
  /* ≥44px 命中热区外扩（伪元素不可见） */
  .skin3d-chip::after {
    content: "";
    position: absolute;
    inset: -7px;
    border-radius: inherit;
  }
  .skin3d-chip:hover {
    background: var(--bg-hover, rgba(36, 33, 67, 0.06));
    border-color: var(--border, rgba(255, 255, 255, 0.72));
    color: var(--text, #e8ebf1);
  }
  .skin3d-chip:active { transform: var(--btn-active-t, scale(0.94)); }
  .skin3d-chip:disabled { opacity: 0.42; cursor: not-allowed; transform: none; }
  .skin3d-chip :global(.icon) { width: 14px; height: 14px; flex: none; }
  /* 动作动画 chip：选中 = 强调色描边（皮肤站同款语义） */
  .skin3d-chip.on {
    background: var(--accent-dim, transparent);
    border-color: var(--accent, #4aa3ff);
    color: var(--accent, #4aa3ff);
  }
  .skin3d-chip.on :global(.icon) { color: var(--accent, #4aa3ff); }
  /* 视角/导出操作组：强调色图标与动画组拉开层级 */
  .skin3d-op :global(.icon) { color: var(--accent, #4aa3ff); }
  .skin3d-op.on { background: var(--accent-dim, transparent); }

</style>
