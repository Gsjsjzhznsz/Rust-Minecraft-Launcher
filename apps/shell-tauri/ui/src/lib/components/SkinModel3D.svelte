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
   * - 工具条：7 种动画（站立/行走/奔跑/飞行/游泳/潜行/挥手，均为
   *   vendor bundle 实际导出的类，见 export 尾部）、暂停/继续、放大/缩小
   *   （zoom clamp 0.5~2）、正面/背面（相机归位 + 拨 playerWrapper.rotation.y，
   *   与 autoRotate 的累加坐标系同源，不与 OrbitControls 打架）、重置视角
   *   （resetCameraPose）、自转开关、PNG 截图导出（preserveDrawingBuffer
   *   已开 → toDataURL 随时可读）；
   * - capeUrl prop → viewer.loadCape()（null = resetCape 摘披风）；
   *   装载失败仅 console.error，绝不让预览崩。
   *
   * v0.2.58 界面重做（用户裁定「一堆按钮挡住了我的3d预览界面」）：
   * 工具条从画布 absolute 覆盖层改为画布下方独立工具区（正常文档流，
   * 永不遮挡模型）。两层结构：
   *   .skin3d-wrap   —— 仅画布（min-height 兜底 + flex:1 填满父容器，
   *                     画布区域比 v0.2.57 的 240px 高一倍以上）；
   *   .skin3d-tools  —— 视角/导出图标按钮行（纯图标+title，44px 热区，
   *                     6 枚一行，任何宽度不换行）；
   *   .skin3d-anims  —— 动画/视角预设 chips 行（overflow-x 横向滑动，
   *                     禁 wrap —— 此前 15 枚 flex-wrap 堆 3~4 行）。
   * DOM 契约（回归锚点）不变：.skin3d-wrap > canvas —— parity
   * 断言选择器依旧命中。
   */
  import { onMount, onDestroy } from "svelte";
  import Icon from "./Icon.svelte";
  import type {
    SkinViewer,
    IdleAnimation,
  } from "../vendor/skinview3d.esm";
  type SkinView3DMod = typeof import("../vendor/skinview3d.esm");

  let {
    dataUrl = null,
    model = "classic",
    capeUrl = null,
    height = 340,
  }: {
    dataUrl?: string | null;
    model?: string;
    capeUrl?: string | null;
    height?: number;
  } = $props();

  let wrapEl: HTMLDivElement | null = $state(null);
  let canvas: HTMLCanvasElement | null = $state(null);
  let failed = $state(false);

  // 工具条 UI 状态（仅驱动按钮高亮/文案）
  let animKey = $state("idle");
  let paused = $state(false);
  let autoRotate = $state(true);
  let outerLayer = $state(true);
  let backEquip = $state<"cape" | "elytra">("cape");
  let viewerReady = $state(false);

  // 渲染器（非响应式；skinview3d 按需动态加载，避免拖慢启动器首屏解析）
  let viewer: SkinViewer | null = null;
  let skinMod: SkinView3DMod | null = null;
  let ro: ResizeObserver | null = null;
  let destroyed = false;

  /** 7 种动画清单（make 惰性实例化；全部为 vendor 实际导出的动画类）。 */
  const ANIMS: { key: string; label: string; make: (m: SkinView3DMod) => IdleAnimation }[] = [
    { key: "idle", label: "站立", make: (m) => new m.IdleAnimation() },
    { key: "walk", label: "行走", make: (m) => new m.WalkingAnimation() },
    { key: "run", label: "奔跑", make: (m) => new m.RunningAnimation() },
    { key: "fly", label: "飞行", make: (m) => new m.FlyingAnimation() },
    { key: "swim", label: "游泳", make: (m) => new m.SwimAnimation() },
    { key: "crouch", label: "潜行", make: (m) => new m.CrouchAnimation() },
    { key: "wave", label: "挥手", make: (m) => new m.WaveAnimation() },
  ];

  /** 披风装载（mountViewer 初装 + capeUrl 热更新共用）。loadCape(null) 走
   *  resetCape 同步摘除（不返回 Promise），字符串走 <img> 异步解码 ——
   *  两条路都收进 Promise.resolve().catch()，失败只留日志。 */
  function applySkin(url: string | null, mdl: string): void {
    if (!viewer) return;
    const modelType: "default" | "slim" = mdl === "slim" ? "slim" : "default";
    try {
      Promise.resolve(
        viewer.loadSkin(url ?? null, { model: modelType, makeVisible: true }),
      )
        .then(() => {
          viewer?.playerObject?.skin?.setOuterLayerVisible(outerLayer);
        })
        .catch((e) => console.error("[skin3d] 皮肤装载失败", e));
    } catch (e) {
      console.error("[skin3d] 皮肤装载失败", e);
    }
  }

  function applyCape(url: string | null, equip: "cape" | "elytra" = backEquip): void {
    if (!viewer) return;
    try {
      const p = url
        ? viewer.loadCape(url, { backEquipment: equip })
        : viewer.loadCape(null);
      Promise.resolve(p).catch((e) =>
        console.error("[skin3d] 披风/鞘翅装载失败", e),
      );
    } catch (e) {
      console.error("[skin3d] 披风/鞘翅装载失败", e);
    }
  }

  function toggleBackEquip(): void {
    backEquip = backEquip === "cape" ? "elytra" : "cape";
    if (capeUrl) applyCape(capeUrl, backEquip);
  }

  function isAppleWebKit(): boolean {
    if (typeof navigator === "undefined") return false;
    const ua = navigator.userAgent || "";
    const isIOS =
      /iPad|iPhone|iPod/.test(ua) ||
      (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1);
    const isSafari = /Safari/.test(ua) && !/Chrome|Chromium|Edg/.test(ua);
    return isIOS || isSafari;
  }

  function syncViewerSize(): void {
    if (!viewer || !wrapEl) return;
    const rect = wrapEl.getBoundingClientRect();
    const w = Math.round(rect.width || wrapEl.clientWidth);
    const h = Math.round(rect.height || wrapEl.clientHeight || height);
    const vAny = viewer as any;
    if (w > 0 && h > 0 && (w !== vAny.width || h !== vAny.height)) {
      viewer.setSize(w, h);
    }
  }

  async function mountViewer(): Promise<void> {
    if (!canvas || !wrapEl) return;
    try {
      const mod = await import("../vendor/skinview3d.esm");
      if (destroyed || !canvas || !wrapEl) return;
      skinMod = mod;
      const rect = wrapEl.getBoundingClientRect();
      const wCss = Math.round(rect.width || wrapEl.clientWidth || 220);
      const hCss = Math.round(rect.height || wrapEl.clientHeight || height);
      const dpr = Math.min(window.devicePixelRatio || 1, 2);
      viewer = new mod.SkinViewer({
        canvas,
        width: wCss,
        height: hCss,
        pixelRatio: dpr,
        skin: dataUrl ?? null,
        model: model === "slim" ? "slim" : "default",
        fov: 32,
        zoom: 0.85,
        preserveDrawingBuffer: true, // parity 像素断言依赖（无它 readPixels 恒空）
      });
      // iOS 15 WebKit WebGL2 + EffectComposer(depthTexture) + Retina DPR 存在
      // viewport 2x 错位/顶底裁切 bug；Apple WebKit 改为直接 renderer.render，
      // 像素风皮肤更清晰且完全避免离屏 FBO 视口错位。
      if (isAppleWebKit()) {
        const v = viewer as any;
        // EffectComposer 渲染到离屏 RenderTarget 时 Three.js r156 使用 srgb-linear 直通；
        // 绕过 EffectComposer 直出屏幕时若保持默认 outputColorSpace="srgb"，会对本已是
        // sRGB 的皮肤纹理做二次伽马提亮导致整体发白，显式切回 srgb-linear 即可还原原色。
        if (v.renderer) {
          v.renderer.outputColorSpace = "srgb-linear";
        }
        v.render = () => {
          v.renderer?.render(v.scene, v.camera);
        };
      }
      viewer.animation = new mod.IdleAnimation(); // 站立摆手（皮肤站同款 idle）
      viewer.autoRotate = true; // 待机自转；用户拖拽时 OrbitControls 会接管
      viewer.autoRotateSpeed = 1.2;
      viewer.playerObject.skin.setOuterLayerVisible(outerLayer);
      viewerReady = true;
      applySkin(dataUrl ?? null, model);
      applyCape(capeUrl); // 披风初装：走统一入口，失败可 catch（构造器 cape 选项的 promise 无法捕获）
      // 对话框开合/页面过渡/视口旋转引起容器尺寸变化 → 按 wrap 容器实测尺寸同步渲染缓冲
      ro = new ResizeObserver(() => {
        syncViewerSize();
      });
      ro.observe(wrapEl);
      requestAnimationFrame(() => {
        if (!destroyed) syncViewerSize();
      });
    } catch (e) {
      console.error("[skin3d] skinview3d 初始化失败", e);
      viewer = null;
      failed = true;
    }
  }

  // dataUrl / model / capeUrl / outerLayer 变化 → 经 loadSkin 真正热更新（修复此前写死属性不生效的问题）
  $effect(() => {
    const url = dataUrl ?? null;
    const mdl = model;
    const cape = capeUrl ?? null;
    const showOuter = outerLayer;
    const equip = backEquip;
    if (!viewerReady || !viewer) return;
    viewer.playerObject.skin.setOuterLayerVisible(showOuter);
    applySkin(url, mdl);
    applyCape(cape, equip);
  });

  function toggleOuterLayer(): void {
    outerLayer = !outerLayer;
    viewer?.playerObject?.skin?.setOuterLayerVisible(outerLayer);
  }

  function setAnim(key: string): void {
    animKey = key;
    paused = false; // 新动画实例从 paused=false 起播，按钮态同步
    if (!viewer || !skinMod) return;
    const a = ANIMS.find((x) => x.key === key);
    if (!a) return;
    try {
      // animation setter 内部会 resetJoints + 复位姿态，切动画无残留
      viewer.animation = a.make(skinMod);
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
      viewer.zoom = 0.85;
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
    void mountViewer();
  });

  onDestroy(() => {
    destroyed = true;
    ro?.disconnect();
    ro = null;
    viewer?.dispose();
    viewer = null;
  });
</script>

<div class="skin3d-root">
  {#if failed}
    <div class="skin3d-wrap" style="height:var(--skin3d-h, {height}px)">
      <div class="skin3d-fallback">当前环境不支持 3D 皮肤预览</div>
    </div>
  {:else}
    <!-- v0.2.58：画布独占一区（无覆盖层）；明确高度避免 iOS 15 flex 子 canvas
         height:100% 退化为默认 150px，ResizeObserver 观察 wrapEl 同步渲染缓冲 -->
    <div class="skin3d-wrap" bind:this={wrapEl} style="height:var(--skin3d-h, {height}px)">
      <canvas bind:this={canvas} style="touch-action:none"></canvas>
    </div>
    <!-- 工具区（正常文档流，位于画布下方，永不遮挡模型）：
         行 1 = 视角/导出图标按钮（纯图标 + title/aria-label，44px 热区）；
         行 2 = 动画 + 视角预设 chips（overflow-x 横滑，禁 wrap）。 -->
    <div class="skin3d-controls">
      <div class="skin3d-tools" role="toolbar" aria-label="视角与导出">
        <button
          class="skin3d-tool"
          aria-pressed={paused}
          title={paused ? "继续动画" : "暂停动画"}
          aria-label={paused ? "继续动画" : "暂停动画"}
          onclick={togglePause}>
          <Icon name={paused ? "play" : "pause"} />
        </button>
        <button class="skin3d-tool" title="放大" aria-label="放大" onclick={() => zoomBy(0.1)}>
          <Icon name="zoom-in" />
        </button>
        <button class="skin3d-tool" title="缩小" aria-label="缩小" onclick={() => zoomBy(-0.1)}>
          <Icon name="zoom-out" />
        </button>
        <button
          class="skin3d-tool"
          class:on={autoRotate}
          aria-pressed={autoRotate}
          title={autoRotate ? "关闭自转" : "开启自转"}
          aria-label={autoRotate ? "关闭自转" : "开启自转"}
          onclick={toggleRotate}>
          <Icon name="rotate" />
        </button>
        <button class="skin3d-tool" title="重置视角" aria-label="重置视角" onclick={resetView}>
          <Icon name="refresh" />
        </button>
        <button class="skin3d-tool" title="PNG 截图导出" aria-label="PNG 截图导出" onclick={screenshot}>
          <Icon name="camera" />
        </button>
      </div>
      <div class="skin3d-anims" role="group" aria-label="动作动画与视角预设">
        {#each ANIMS as a (a.key)}
          <button
            class="skin3d-chip"
            class:on={animKey === a.key}
            aria-pressed={animKey === a.key}
            onclick={() => setAnim(a.key)}>{a.label}</button
          >
        {/each}
        <span class="skin3d-sep" aria-hidden="true"></span>
        <button
          class="skin3d-chip"
          class:on={outerLayer}
          aria-pressed={outerLayer}
          title={outerLayer ? "隐藏 3D 外层（帽子/外套/袖套）" : "显示 3D 外层（帽子/外套/袖套）"}
          onclick={toggleOuterLayer}>3D 图层</button>
        {#if capeUrl}
          <button
            class="skin3d-chip"
            class:on={backEquip === "elytra"}
            aria-pressed={backEquip === "elytra"}
            title={backEquip === "elytra" ? "切回披风形态" : "切换为鞘翅形态预览"}
            onclick={toggleBackEquip}>{backEquip === "elytra" ? "鞘翅" : "披风"}</button>
        {/if}
        <button class="skin3d-chip" onclick={() => faceView(false)}>正面</button>
        <button class="skin3d-chip" onclick={() => faceView(true)}>背面</button>
      </div>
    </div>
  {/if}
</div>

<style>
  /* v0.2.58 界面重做：root 纵向 flex（画布区 + 下方工具区）；wrap 挂
     flex:1 —— 在 .acc-pv-stage 等弹性父容器里自动撑满可用高度，
     独立使用时由内联 min-height（height prop）兜底。 */
  .skin3d-root {
    display: flex;
    flex-direction: column;
    gap: 8px;
    width: 100%;
    height: 100%;
    min-height: 0;
  }
  .skin3d-wrap {
    width: 100%;
    flex: 1 1 auto;
    min-height: 180px;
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
    position: absolute;
    inset: 0;
    width: 100% !important;
    height: 100% !important;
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
  /* 行 1：视角/导出图标按钮（44px 圆形热区，一行 6 枚不换行）。 */
  .skin3d-tools {
    display: flex;
    flex-wrap: nowrap;
    gap: 8px;
    justify-content: center;
    align-items: center;
  }
  .skin3d-tool {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 44px;
    height: 44px;
    flex: none;
    padding: 0;
    border-radius: var(--r-pill, 999px);
    border: var(--border-w, 1px) solid var(--border-dim, rgba(255, 255, 255, 0.5));
    background: var(--bg-panel-2, rgba(10, 12, 16, 0.55));
    color: var(--text, #e8ebf1);
    cursor: pointer;
    -webkit-backdrop-filter: blur(6px);
    backdrop-filter: blur(6px);
    transition:
      transform var(--motion-fast, 140ms) var(--ease-out, ease-out),
      background-color var(--motion-fast, 140ms) var(--ease-out, ease-out),
      border-color var(--motion-fast, 140ms) var(--ease-out, ease-out),
      color var(--motion-fast, 140ms) var(--ease-out, ease-out);
  }
  .skin3d-tool :global(.icon) {
    width: 20px;
    height: 20px;
    color: var(--accent, #4aa3ff);
  }
  .skin3d-tool:hover {
    background: var(--bg-hover, rgba(36, 33, 67, 0.06));
    border-color: var(--border, rgba(255, 255, 255, 0.72));
  }
  .skin3d-tool:active { transform: var(--btn-active-t, scale(0.94)); }
  .skin3d-tool.on {
    background: var(--accent-dim, transparent);
    border-color: var(--accent, #4aa3ff);
  }
  .skin3d-tool.on :global(.icon) { color: var(--accent, #4aa3ff); }

  @media (max-width: 400px) {
    .skin3d-tools { gap: 5px; }
    .skin3d-tool {
      position: relative;
      width: 36px;
      height: 36px;
    }
    .skin3d-tool::after {
      content: "";
      position: absolute;
      inset: -4px;
      border-radius: inherit;
    }
    .skin3d-tool :global(.icon) {
      width: 17px;
      height: 17px;
    }
  }

  @media (max-height: 680px) and (orientation: portrait) {
    .skin3d-root { gap: 6px; }
    .skin3d-wrap { min-height: 148px; }
    .skin3d-anims { padding: 1px 2px 2px; }
    .skin3d-chip { min-height: 28px; padding: 4px 10px; font-size: 11.5px; }
  }
  /* 行 2：动画/视角预设 chips —— overflow-x 横向滑动（禁 wrap，永远单行），
     滚动条隐藏、两端渐隐提示可滑。 */
  .skin3d-anims {
    display: flex;
    flex-wrap: nowrap;
    gap: 6px;
    align-items: center;
    overflow-x: auto;
    padding: 2px 4px 4px;
    scrollbar-width: none;
  }
  .skin3d-anims::-webkit-scrollbar { display: none; }
  .skin3d-sep {
    flex: none;
    width: 1px;
    height: 18px;
    margin: 0 2px;
    background: var(--border-dim, rgba(255, 255, 255, 0.4));
  }
  /* 统一 chip 基形：token 配色 + 全态 + ≥44px 点击热区（视觉保持紧凑，
     热区经 ::after 向外扩 —— 30px 视觉 + 7×2 ≈ 44px，移动端最小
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

</style>
