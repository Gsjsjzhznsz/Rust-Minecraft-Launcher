<script lang="ts">
  /**
   * SkinModel3D.svelte —— 账号 3D 皮肤模型预览（v0.2.45）。
   *
   * 参照皮肤站（LittleSkin / Blessing Skin Server 的 skinview3d）交互与
   * Minecraft 官方玩家模型几何：头/身/双臂/双腿 + 全部半透明覆盖层
   * （帽/外套/袖/裤），MC 标准 64x64 UV 布局（64x32 老皮肤 left 复用
   * right 镜像兼容），面光照按 MC 语义（顶 1.0 / 底 0.5 / 前后 0.8 /
   * 左右 0.6），NEAREST 采样 + alpha<0.5 discard 镂空。
   *
   * 零外部依赖：原生 WebGL1 单 program（position/uv/shade + 纹理），
   * 触控拖拽旋转 + 滚轮/双指捏合缩放 + idle 自转。
   */
  import { onMount, onDestroy } from "svelte";

  let { dataUrl = null, model = "classic", height = 260 }: {
    dataUrl?: string | null;
    model?: string;
    height?: number;
  } = $props();

  let canvas: HTMLCanvasElement | null = $state(null);
  let wrap: HTMLDivElement | null = $state(null);
  let failed = $state(false);

  // ---- 渲染状态（非响应式，引擎内部持有） ----
  let gl: WebGLRenderingContext | null = null;
  let prog: WebGLProgram | null = null;
  let tex: WebGLTexture | null = null;
  let idxCount = 0;
  let idxBuf: WebGLBuffer | null = null;
  let attrLoc = { pos: 0, uv: 0, shade: 0 };
  let uniLoc: { mvp: WebGLUniformLocation | null } = { mvp: null };
  let raf = 0;
  let dead = false;

  // 相机（用户可改）
  let yaw = 0.6;
  let pitch = 0.08;
  let dist = 78;
  let dragging = false;
  let lastX = 0;
  let lastY = 0;
  let pinchBase = 0;
  let pinchDist0 = 0;
  let autoTimer = 0;
  let lastFrame = 0;

  interface Box {
    w: number;
    h: number;
    d: number;
    u: number;
    v: number;
    x: number;
    y: number;
    z: number;
    // 摆动动画锚点（肩/髋）：局部旋转 pivot（世界坐标，绕 X 轴）
    pivotX: number;
    pivotZ: number;
    swing: 0 | 1 | 2 | 3; // 0 无 / 1 右臂 / 2 左臂 / 3 腿
    inflate: number;
  }

  /** MC 官方盒子 UV 表（64x64；slim 手臂 3 宽）。 */
  function boxes(isSlim: boolean, legacy: boolean): Box[] {
    const aw = isSlim ? 3 : 4; // 手臂宽
    const ax = isSlim ? 4.5 : 6; // 手臂中心 x
    const list: Box[] = [
      // 头 + 帽层
      { w: 8, h: 8, d: 8, u: 0, v: 0, x: 0, y: 28, z: 0, pivotX: 0, pivotZ: 0, swing: 0, inflate: 0 },
      { w: 8, h: 8, d: 8, u: 32, v: 0, x: 0, y: 28, z: 0, pivotX: 0, pivotZ: 0, swing: 0, inflate: 0.5 },
      // 身体 + 外套
      { w: 8, h: 12, d: 4, u: 16, v: 16, x: 0, y: 18, z: 0, pivotX: 0, pivotZ: 0, swing: 0, inflate: 0 },
      { w: 8, h: 12, d: 4, u: 16, v: 32, x: 0, y: 18, z: 0, pivotX: 0, pivotZ: 0, swing: 0, inflate: 0.25 },
      // 右臂 + 袖
      { w: aw, h: 12, d: 4, u: 40, v: 16, x: -ax, y: 18, z: 0, pivotX: -ax, pivotZ: 0, swing: 1, inflate: 0 },
      { w: aw, h: 12, d: 4, u: 40, v: 32, x: -ax, y: 18, z: 0, pivotX: -ax, pivotZ: 0, swing: 1, inflate: 0.25 },
      // 左臂 + 袖（64x32 老皮肤：left 复用 right UV，运行时镜像）
      { w: aw, h: 12, d: 4, u: legacy ? 40 : 32, v: legacy ? 16 : 48, x: ax, y: 18, z: 0, pivotX: ax, pivotZ: 0, swing: 2, inflate: 0 },
      { w: aw, h: 12, d: 4, u: legacy ? 40 : 48, v: legacy ? 32 : 48, x: ax, y: 18, z: 0, pivotX: ax, pivotZ: 0, swing: 2, inflate: 0.25 },
      // 右腿 + 裤
      { w: 4, h: 12, d: 4, u: 0, v: 16, x: -2, y: 6, z: 0, pivotX: -2, pivotZ: 0, swing: 3, inflate: 0 },
      { w: 4, h: 12, d: 4, u: 0, v: 32, x: -2, y: 6, z: 0, pivotX: -2, pivotZ: 0, swing: 3, inflate: 0.25 },
      // 左腿 + 裤
      { w: 4, h: 12, d: 4, u: legacy ? 0 : 16, v: legacy ? 16 : 48, x: 2, y: 6, z: 0, pivotX: 2, pivotZ: 0, swing: 3, inflate: 0 },
      { w: 4, h: 12, d: 4, u: 0, v: 48, x: 2, y: 6, z: 0, pivotX: 2, pivotZ: 0, swing: 3, inflate: 0.25 },
    ];
    return list;
  }

  /** 生成一个 box 的 6 面 quad（pos/uv/shade）—— MC UV 规则。 */
  function pushBox(
    verts: number[],
    idx: number[],
    b: Box,
    texW: number,
    texH: number,
    legacyMirror: boolean
  ): void {
    const { w, h, d, x, y, z, inflate } = b;
    const hw = w / 2 + inflate;
    const hh = h / 2 + inflate;
    const hd = d / 2 + inflate;

    // 面: [8 顶点角(xyz), 4 uv 角, shade]
    interface Face {
      c: [number, number, number][]; // 4 corners（逆时针，外向）
      uvr: [number, number, number, number]; // (u,v,w,h) 像素矩形
      shade: number;
      flipU?: boolean;
    }
    const faces: Face[] = [
      // top: (u+d, v, w, d)
      {
        c: [[x-hw,y+hh,z-hd],[x+hw,y+hh,z-hd],[x+hw,y+hh,z+hd],[x-hw,y+hh,z+hd]],
        uvr: [b.u+d, b.v, w, d], shade: 1.0,
      },
      // bottom: (u+d+w, v, w, d)
      {
        c: [[x-hw,y-hh,z+hd],[x+hw,y-hh,z+hd],[x+hw,y-hh,z-hd],[x-hw,y-hh,z-hd]],
        uvr: [b.u+d+w, b.v, w, d], shade: 0.5,
      },
      // right(-X): (u, v+d, d, h)
      {
        c: [[x-hw,y+hh,z-hd],[x-hw,y+hh,z+hd],[x-hw,y-hh,z+hd],[x-hw,y-hh,z-hd]],
        uvr: [b.u, b.v+d, d, h], shade: 0.6,
      },
      // front(+Z): (u+d, v+d, w, h)
      {
        c: [[x+hw,y+hh,z+hd],[x-hw,y+hh,z+hd],[x-hw,y-hh,z+hd],[x+hw,y-hh,z+hd]],
        uvr: [b.u+d, b.v+d, w, h], shade: 0.8, flipU: legacyMirror,
      },
      // left(+X): (u+d+w, v+d, d, h)
      {
        c: [[x+hw,y+hh,z-hd],[x+hw,y+hh,z+hd],[x+hw,y-hh,z+hd],[x+hw,y-hh,z-hd]],
        uvr: [b.u+d+w, b.v+d, d, h], shade: 0.6, flipU: legacyMirror,
      },
      // back(-Z): (u+d+w+d, v+d, w, h)
      {
        c: [[x-hw,y+hh,z-hd],[x+hw,y+hh,z-hd],[x+hw,y-hh,z-hd],[x-hw,y-hh,z-hd]],
        uvr: [b.u+d+w+d, b.v+d, w, h], shade: 0.8, flipU: legacyMirror,
      },
    ];
    for (const f of faces) {
      const base = verts.length / 6;
      const [fu, fv, fw, fh] = f.uvr;
      // v0.2.50 根因修复：uvr 是**纹理绝对像素矩形**（b.u/b.v 已含在
      // fu/fv 里），此前 uvv = v0 + fv/texH 把 b.v 重复累加 —— v>0 的盒子
      // （身体/双臂/双腿）整体向下错位采样：躯干拿到手臂皮肤色、腿只剩
      // 鞋色灰柱、袖/裤覆盖层采到透明区被 discard 整件消失。
      const uvv = fv / texH;
      const uvh = fh / texH;
      // UV 角顺序：左上、右上、右下、左下（flipU 镜像老皮肤 left 面）
      const corners = [
        [fu / texW, uvv],
        [(fu + fw) / texW, uvv],
        [(fu + fw) / texW, uvv + uvh],
        [fu / texW, uvv + uvh],
      ];
      f.c.forEach((c, i) => {
        const [cu, cv] = corners[f.flipU ? 3 - i : i];
        verts.push(c[0], c[1], c[2], cu, cv, f.shade);
      });
      idx.push(base, base + 1, base + 2, base, base + 2, base + 3);
    }
  }

  const VS = `
    attribute vec3 aPos; attribute vec2 aUv; attribute float aShade;
    uniform mat4 uMvp; varying vec2 vUv; varying float vShade;
    void main(){ vUv=aUv; vShade=aShade; gl_Position=uMvp*vec4(aPos,1.0); }
  `;
  const FS = `
    precision mediump float; varying vec2 vUv; varying float vShade;
    uniform sampler2D uTex;
    void main(){
      vec4 c = texture2D(uTex, vUv);
      if (c.a < 0.5) discard;
      gl_FragColor = vec4(c.rgb * vShade, c.a);
    }
  `;

  function compile(canvasEl: HTMLCanvasElement): boolean {
    // preserveDrawingBuffer：240px 预览画布开销可忽略；无它则合成后
    // readPixels/toDataURL 恒空白（ui_parity_check 的非空白断言依赖此）。
    gl = canvasEl.getContext("webgl", { alpha: true, antialias: true, premultipliedAlpha: false, preserveDrawingBuffer: true }) as WebGLRenderingContext | null;
    if (!gl) return false;
    const mk = (type: number, src: string) => {
      const s = gl!.createShader(type)!;
      gl!.shaderSource(s, src);
      gl!.compileShader(s);
      if (!gl!.getShaderParameter(s, gl!.COMPILE_STATUS)) return null;
      return s;
    };
    const vs = mk(gl.VERTEX_SHADER, VS);
    const fs = mk(gl.FRAGMENT_SHADER, FS);
    if (!vs || !fs) return false;
    prog = gl.createProgram()!;
    gl.attachShader(prog, vs);
    gl.attachShader(prog, fs);
    gl.linkProgram(prog);
    if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) return false;
    gl.useProgram(prog);
    attrLoc = {
      pos: gl.getAttribLocation(prog, "aPos"),
      uv: gl.getAttribLocation(prog, "aUv"),
      shade: gl.getAttribLocation(prog, "aShade"),
    };
    uniLoc = { mvp: gl.getUniformLocation(prog, "uMvp") };
    gl.enable(gl.DEPTH_TEST);
    gl.enable(gl.CULL_FACE);
    gl.cullFace(gl.BACK);
    gl.clearColor(0, 0, 0, 0);
    return true;
  }

  /** mat4：透视 × 视图 × 模型（含摆动）—— 手写最小矩阵。 */
  function buildMesh(
    isSlim: boolean,
    legacy: boolean,
    texW: number,
    texH: number
  ): { verts: Float32Array; idx: Uint16Array } {
    const verts: number[] = [];
    const idx: number[] = [];
    for (const b of boxes(isSlim, legacy)) {
      pushBox(verts, idx, b, texW, texH, legacy);
    }
    return { verts: new Float32Array(verts), idx: new Uint16Array(idx) };
  }

  function matMul(a: Float32Array, b2: Float32Array): Float32Array {
    const o = new Float32Array(16);
    for (let r = 0; r < 4; r++)
      for (let c = 0; c < 4; c++) {
        let s = 0;
        for (let k = 0; k < 4; k++) s += a[k * 4 + r] * b2[c * 4 + k];
        o[c * 4 + r] = s;
      }
    return o;
  }
  function perspective(fovDeg: number, aspect: number, near: number, far: number): Float32Array {
    const f = 1 / Math.tan((fovDeg * Math.PI) / 360);
    const nf = 1 / (near - far);
    const m = new Float32Array(16);
    m[0] = f / aspect; m[5] = f; m[10] = (far + near) * nf;
    m[11] = -1; m[14] = 2 * far * near * nf;
    return m;
  }
  function rotateAxis(axis: "x" | "y" | "z", rad: number): Float32Array {
    const c = Math.cos(rad), s = Math.sin(rad);
    const m = new Float32Array(16); m[15] = 1;
    // v0.2.50 根因修复：X/Y 旋转此前漏设「旋转轴上的对角元 1」（Float32Array
    // 默认 0）—— X 旋转缺 m[0]=1、Y 旋转缺 m[5]=1，模型/视图矩阵对应行/列
    // 整列归零，全部顶点投影到视锥外一条线上 → 每帧照常 drawElements（432
    // 顶点）但屏幕永远空白（v0.2.45 上线以来 3D 预览从未渲染出来过；
    // parity/ui_parity_check 只断言无 JS 错误，测不出这类视觉缺陷）。
    if (axis === "x") { m[0]=1; m[5]=c; m[6]=s; m[9]=-s; m[10]=c; }
    if (axis === "y") { m[0]=c; m[5]=1; m[2]=-s; m[8]=s; m[10]=c; }
    if (axis === "z") { m[0]=c; m[1]=s; m[4]=-s; m[5]=c; }
    return m;
  }
  function translate(x: number, y: number, z: number): Float32Array {
    const m = new Float32Array(16); m[0]=m[5]=m[10]=m[15]=1;
    m[12]=x; m[13]=y; m[14]=z; return m;
  }

  function frame(now: number): void {
    if (dead || !gl || !prog || !canvas) return;
    raf = requestAnimationFrame(frame);
    const dt = lastFrame ? Math.min((now - lastFrame) / 1000, 0.1) : 0.016;
    lastFrame = now;
    if (!dragging) {
      autoTimer += dt;
      yaw += dt * 0.6; // idle 自转
    }
    // 画布尺寸（DPR）
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const wCss = canvas.clientWidth || 220;
    const hCss = canvas.clientHeight || height;
    if (canvas.width !== Math.floor(wCss * dpr) || canvas.height !== Math.floor(hCss * dpr)) {
      canvas.width = Math.floor(wCss * dpr);
      canvas.height = Math.floor(hCss * dpr);
      gl.viewport(0, 0, canvas.width, canvas.height);
    }
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    if (!tex) return;

    const aspect = canvas.width / Math.max(canvas.height, 1);
    const proj = perspective(22, aspect, 8, 400);
    // v0.2.50：窄画布自适应拉远 —— 固定 dist=78 时，可见水平半宽
    // = dist·tan(fov/2)·aspect，aspect<0.8（窄条/竖屏挤压布局）就横向
    // 裁剪出视锥，模型整块不可见。按模型半宽 ~13.5（含手臂+覆盖层）
    // 反解最小距离，窄到哪都能看全。
    const fitDist = 13.5 / (Math.tan((22 * Math.PI) / 360) * Math.max(aspect, 0.05));
    const distNow = Math.max(dist, fitDist);
    // 相机：绕 Y 轴 yaw（yaw 直接是模型旋转 —— 皮肤站同款模型自转语义）
    const view = matMul(translate(0, -16, -distNow), rotateAxis("x", pitch));
    const model = matMul(rotateAxis("y", yaw), translate(0, 0, 0));
    const mvp = matMul(proj, matMul(view, model));
    gl.uniformMatrix4fv(uniLoc.mvp, false, mvp);
    gl.drawElements(gl.TRIANGLES, idxCount, gl.UNSIGNED_SHORT, 0);
  }

  /** 皮肤加载：dataUrl → Image → texture（NEAREST，翻转 Y）→ 重建 mesh。 */
  async function loadSkin(url: string | null): Promise<void> {
    if (!gl || !canvas) return;
    if (!url) {
      tex = null;
      return;
    }
    const img = new Image();
    img.crossOrigin = "anonymous";
    await new Promise<void>((resolve) => {
      img.onload = () => resolve();
      img.onerror = () => resolve();
      img.src = url;
    });
    if (!img.width || !img.height) return;
    const legacy = img.height === 32; // 64x32 老皮肤
    const isSlim = model === "slim";
    const mesh = buildMesh(isSlim, legacy, 64, img.height);
    if (tex) gl.deleteTexture(tex);
    tex = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, tex);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, img);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);

    if (idxBuf) gl.deleteBuffer(idxBuf);
    const vbo = gl.createBuffer();
    idxBuf = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, vbo);
    gl.bufferData(gl.ARRAY_BUFFER, mesh.verts, gl.STATIC_DRAW);
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, idxBuf);
    gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, mesh.idx, gl.STATIC_DRAW);

    const stride = 24;
    gl.enableVertexAttribArray(attrLoc.pos);
    gl.vertexAttribPointer(attrLoc.pos, 3, gl.FLOAT, false, stride, 0);
    gl.enableVertexAttribArray(attrLoc.uv);
    gl.vertexAttribPointer(attrLoc.uv, 2, gl.FLOAT, false, stride, 12);
    gl.enableVertexAttribArray(attrLoc.shade);
    gl.vertexAttribPointer(attrLoc.shade, 1, gl.FLOAT, false, stride, 20);
    idxCount = mesh.idx.length;
  }

  // 交互：拖拽旋转 + 滚轮缩放 + 双指捏合
  function onPointerDown(e: PointerEvent): void {
    dragging = true;
    lastX = e.clientX;
    lastY = e.clientY;
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  }
  function onPointerMove(e: PointerEvent): void {
    if (!dragging) return;
    yaw += (e.clientX - lastX) * 0.012;
    pitch += (e.clientY - lastY) * 0.008;
    pitch = Math.max(-1.2, Math.min(1.2, pitch));
    lastX = e.clientX;
    lastY = e.clientY;
  }
  function onPointerUp(e: PointerEvent): void {
    dragging = false;
    try { (e.currentTarget as HTMLElement).releasePointerCapture(e.pointerId); } catch {}
  }
  function onWheel(e: WheelEvent): void {
    e.preventDefault();
    dist = Math.max(45, Math.min(160, dist + (e.deltaY > 0 ? 6 : -6)));
  }
  function onTouchStart(e: TouchEvent): void {
    if (e.touches.length === 2) {
      pinchDist0 = Math.hypot(
        e.touches[0].clientX - e.touches[1].clientX,
        e.touches[0].clientY - e.touches[1].clientY
      );
      pinchBase = dist;
    }
  }
  function onTouchMove(e: TouchEvent): void {
    if (e.touches.length === 2 && pinchDist0 > 0) {
      const d = Math.hypot(
        e.touches[0].clientX - e.touches[1].clientX,
        e.touches[0].clientY - e.touches[1].clientY
      );
      dist = Math.max(45, Math.min(160, pinchBase * (pinchDist0 / Math.max(d, 1))));
    }
  }

  // dataUrl / model 变化重载
  $effect(() => {
    const u = dataUrl;
    const m = model;
    if (gl && u !== undefined) {
      void loadSkin(u);
      void m;
      autoTimer = 0;
    }
  });

  onMount(() => {
    if (!canvas || !compile(canvas)) {
      failed = true;
      return;
    }
    void loadSkin(dataUrl ?? null);
    raf = requestAnimationFrame(frame);
  });

  onDestroy(() => {
    dead = true;
    if (raf) cancelAnimationFrame(raf);
  });
</script>

<div class="skin3d-wrap" bind:this={wrap} style="height:{height}px">
  {#if failed}
    <div class="skin3d-fallback">当前环境不支持 WebGL 预览</div>
  {:else}
    <canvas
      bind:this={canvas}
      onpointerdown={onPointerDown}
      onpointermove={onPointerMove}
      onpointerup={onPointerUp}
      onpointercancel={onPointerUp}
      onwheel={onWheel}
      ontouchstart={onTouchStart}
      ontouchmove={onTouchMove}
      style="touch-action:none"
    ></canvas>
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
