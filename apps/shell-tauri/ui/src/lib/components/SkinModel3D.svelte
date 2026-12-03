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
   * DOM 契约（回归锚点）：.skin3d-wrap > canvas —— parity 断言选择器。
   */
  import { onMount, onDestroy } from "svelte";
  import { SkinViewer, IdleAnimation } from "../vendor/skinview3d.esm";

  let { dataUrl = null, model = "classic", height = 260 }: {
    dataUrl?: string | null;
    model?: string;
    height?: number;
  } = $props();

  let canvas: HTMLCanvasElement | null = $state(null);
  let wrap: HTMLDivElement | null = $state(null);
  let failed = $state(false);

  // 渲染器（非响应式；skinview3d 内部持有 rAF 循环）
  let viewer: SkinViewer | null = null;
  let ro: ResizeObserver | null = null;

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

  // dataUrl / model 变化 → 热更新（首跑时 viewer 未就绪跳过，onMount 兜底）
  $effect(() => {
    if (!viewer) return;
    try {
      viewer.skin = dataUrl ?? null;
      viewer.model = model === "slim" ? "slim" : "default";
    } catch (e) {
      console.error("[skin3d] 皮肤更新失败", e);
    }
  });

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
</style>
