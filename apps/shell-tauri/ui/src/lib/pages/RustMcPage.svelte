<script lang="ts">
  /* v0.2.58 新增：Rust MC 页 —— 接入 Horizon 26.3 Rust 原生 Minecraft（非 Java 引擎）。
     背景：Horizon 是 Rust 重写的 Minecraft Java 26.3 客户端，完全无 JVM，WebGPU 渲染；
     Quartz 通过内嵌 WebView + 本地自定义协议加载 Horizon，本页负责安装状态展示、
     安装包下载（事件 "horizon://progress" 汇报进度）与一键启动。 */

  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import Icon from "../components/Icon.svelte";
  import { setSubTitle, toast } from "../store.svelte";

  /* horizon_status 返回结构：installed=引擎是否已装，bootReady=资源包 boot.tar.gz，wasmReady=引擎 wasm */
  type HorizonStatus = {
    installed: boolean;
    version: string | null;
    bootReady: boolean;
    wasmReady: boolean;
  };

  /* horizon://progress 事件 payload：下载/解包进度，done=true 表示整体完成 */
  type HorizonProgress = {
    stage: string;
    current: number;
    total: number;
    file: string;
    done: boolean;
    error: string | null;
  };

  let status = $state<HorizonStatus | null>(null);
  let loading = $state(true);
  let downloading = $state(false);
  let progress = $state<HorizonProgress | null>(null);
  let launching = $state(false);

  /* 字节转 MB（保留 1 位小数）；total=0 时上层显示「不定大小」 */
  const mb = (n: number) => (n / 1048576).toFixed(1);

  async function refreshStatus() {
    try {
      status = await invoke<HorizonStatus>("horizon_status");
    } catch (e) {
      toast(String(e), "err");
    } finally {
      loading = false;
    }
  }

  /* 下载安装包（后台执行）：命令立即返回，进度经 "horizon://progress" 事件推送 */
  async function download() {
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

  /* 启动 Rust MC：内嵌 WebView 经本地自定义协议加载 Horizon */
  async function open() {
    if (launching) return;
    launching = true;
    try {
      await invoke("horizon_open");
      toast("Horizon 已启动", "ok");
    } catch (e) {
      toast(String(e), "err");
    } finally {
      launching = false;
    }
  }

  /* 进度事件处理：error 非空报错收尾；done 后重拉状态刷新徽章 */
  function onProgress(p: HorizonProgress) {
    if (p.error) {
      downloading = false;
      progress = null;
      void refreshStatus();
      toast(`Horizon 下载失败：${p.error}`, "err");
      return;
    }
    progress = p;
    if (p.done) {
      downloading = false;
      progress = null;
      toast("Horizon 26.3 安装包已就绪", "ok");
      void refreshStatus();
    }
  }

  $effect(() => {
    setSubTitle("");
    void refreshStatus();
    /* 组件卸载时 unlisten，防止切页后残留监听重复 toast（与 authlib://progress 同款写法） */
    let un: (() => void) | undefined;
    void listen<HorizonProgress>("horizon://progress", (ev) => onProgress(ev.payload)).then(
      (fn) => (un = fn),
    );
    return () => un?.();
  });

  /* 进度百分比（total=0 时不定大小，走不定进度条动画） */
  const percent = $derived(
    progress && progress.total > 0
      ? Math.min(100, Math.round((progress.current / progress.total) * 100))
      : null,
  );

  /* 卡2 功能对齐清单（与 Horizon 启动器逐项对齐） */
  const feats = [
    { icon: "camera", text: "MCPE 触屏手势（拖=视角 / 点=放置 / 长按=挖掘）+ 左半屏摇杆" },
    { icon: "bars", text: "快捷栏滑动换槽" },
    { icon: "console", text: "虚拟键盘面板 + 中文 IME 组字输入" },
    { icon: "note", text: "中文默认（options.txt lang:zh_cn 老档自动升级 + unicode 字形页兜底）" },
    { icon: "settings", text: "灵敏度 / 控件大小 / 不透明度设置" },
    { icon: "group", text: "ws/wss 直连联机 + 局域网 TCP 25580" },
    { icon: "layers", text: ".hmod 模组加载（horizon-mods 目录）" },
    { icon: "refresh", text: "panic 自救自动重启" },
    { icon: "cube", text: "WebGPU 渲染后端（Vulkan/Metal 驱动）" },
  ];
</script>

<section class="page">
  <div class="rustmc-layout rise" style="--i:0">
    <!-- 卡1：Horizon 状态 + 下载/启动 -->
    <div class="card panel rustmc-main">
      <div class="card-title-row">
        <Icon name="console" />
        <h3>Horizon 26.3 · Rust 原生 Minecraft</h3>
      </div>

      <p class="rustmc-desc">
        Horizon 是 Rust 重写的 Minecraft Java 26.3 客户端，完全无 JVM，WebGPU 渲染。Quartz
        通过内嵌 WebView + 本地自定义协议运行，无需安装 Java。
      </p>

      <!-- 状态区：安装/资源包/引擎 wasm 三枚徽章（真实状态来自 horizon_status） -->
      <div class="rustmc-badges">
        {#if loading}
          <span class="badge badge-dim">检测中…</span>
        {:else if status}
          {#if status.installed}
            <span class="badge badge-ok">已安装{status.version ? ` · v${status.version}` : ""}</span>
          {:else}
            <span class="badge badge-dim">未安装</span>
          {/if}
          <span class="badge {status.bootReady ? 'badge-ok' : 'badge-dim'}">
            资源包 boot.tar.gz {status.bootReady ? "✓" : "✗"}
          </span>
          <span class="badge {status.wasmReady ? 'badge-ok' : 'badge-dim'}">
            引擎 wasm {status.wasmReady ? "✓" : "✗"}
          </span>
        {/if}
      </div>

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
            aria-label="Horizon 安装包下载进度"
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={percent ?? undefined}
          >
            <div class="rustmc-progress-fill" style={percent !== null ? `width:${percent}%` : ""}></div>
          </div>
          {#if progress.file}
            <p class="rustmc-file">{progress.file}</p>
          {/if}
        </div>
      {/if}

      <!-- 操作区：未安装主按钮=下载安装包；已安装主按钮=启动 + 次按钮=重装 -->
      <div class="rustmc-actions">
        {#if !loading && status?.installed}
          <button
            class="btn btn-primary rustmc-open"
            disabled={launching}
            onclick={open}
          >{launching ? "启动中…" : "启动 Rust MC"}</button>
        {/if}
        <button
          class="btn {status?.installed ? 'btn-ghost' : 'btn-primary'}"
          disabled={downloading}
          onclick={download}
        >{downloading ? "下载中…" : status?.installed ? "重新下载安装包" : "下载安装包"}</button>
      </div>
    </div>

    <!-- 卡2：与 Horizon 启动器功能对齐清单 -->
    <div class="card panel rustmc-feats">
      <div class="card-title-row">
        <Icon name="check" />
        <h3>与 Horizon 启动器功能对齐</h3>
      </div>
      <ul class="rustmc-feat-list">
        {#each feats as f (f.text)}
          <li class="rustmc-feat">
            <span class="rustmc-feat-icon"><Icon name={f.icon} /></span>
            <span class="rustmc-feat-text">{f.text}</span>
          </li>
        {/each}
      </ul>
    </div>

    <!-- 卡3：兼容性提示 -->
    <div class="card panel rustmc-compat">
      <div class="card-title-row">
        <Icon name="shield" />
        <h3>兼容性提示</h3>
      </div>
      <div class="kv-list">
        <div class="kv">
          <span class="kv-key">Android</span>
          <span class="kv-val">需要 WebView 支持 WebGPU：Chromium 内核 121+，且设备支持 Vulkan</span>
        </div>
        <div class="kv">
          <span class="kv-key">iOS</span>
          <span class="kv-val">需要 iOS 26+ 的 WKWebView（系统内置 WebGPU 支持）</span>
        </div>
        <div class="kv">
          <span class="kv-key">白屏 / 黑屏</span>
          <span class="kv-val">多为 WebGPU 不可用或资源包未装好；可在「日志」页查看 horizon 相关输出排查</span>
        </div>
      </div>
    </div>
  </div>
</section>

<style>
  /* 参照 MultiplayerPage 卡片布局：宽屏三卡并排（主卡占双列），窄屏纵向堆叠 */
  .rustmc-layout {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 14px;
    align-items: stretch;
  }
  .rustmc-main { grid-column: 1 / -1; }
  .rustmc-main,
  .rustmc-feats,
  .rustmc-compat {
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

  /* 下载进度条（v0.2.58：total=0 时走不定大小动画，参照顶栏任务胶囊骨架条） */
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
  /* total=0：不定大小来回滑动（与 Shell 任务胶囊 taskline 同款节奏） */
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

  /* 操作区：主按钮（启动/下载）+ 次按钮（重装） */
  .rustmc-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    margin-top: auto;
  }
  .rustmc-open { min-width: 140px; }

  /* 卡2 功能清单：icon 方块 + 单行文案 */
  .rustmc-feat-list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .rustmc-feat {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
  }
  .rustmc-feat-icon {
    flex: none;
    width: 30px;
    height: 30px;
    display: flex;
    align-items: center;
    justify-content: center;
    border-radius: var(--r-md, 10px);
    background: var(--bg-inset, var(--bg-hover));
    color: var(--accent);
  }
  .rustmc-feat-icon :global(.icon) { width: 16px; height: 16px; }
  .rustmc-feat-text {
    color: var(--text);
    font-size: 12.5px;
    line-height: 1.55;
    min-width: 0;
  }

  /* 卡3 兼容性提示：kv 键值行复用全局样式 */
  .rustmc-compat .kv-list { display: flex; flex-direction: column; gap: 10px; }
</style>
