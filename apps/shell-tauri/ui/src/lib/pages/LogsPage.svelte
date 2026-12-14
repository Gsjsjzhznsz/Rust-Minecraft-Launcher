<script lang="ts">
  import { fade } from "svelte/transition";
  import Icon from "../components/Icon.svelte";
  import ProgressCard from "../components/ProgressCard.svelte";
  import {
    envState,
    copyDiagnosticBundle,
    uploadDiagnosticBundle,
    copyLogTail,
    uploadLogTail,
    logUpload,
    viewLogTail,
    settingsState,
    refreshLogList,
    launchState,
    rtState,
    stopGame,
    clearConsole,
    copyExitDetail,
    openDiagnostics,
  } from "../store.svelte";
  import { bytes } from "../format";
  import { invoke } from "@tauri-apps/api/core";
  import CrashPanel from "../components/CrashPanel.svelte";

  let logSelect = $state("");
  type LogFilter = "all" | "err" | "sys";
  let consoleFilter = $state<LogFilter>("all");
  let autoScroll = $state(true);

  const filteredLines = $derived.by(() => {
    if (consoleFilter === "all") return launchState.lines;
    if (consoleFilter === "err") {
      return launchState.lines.filter(
        (l) => l.source === "stderr" || /error|exception|fatal/i.test(l.line),
      );
    }
    return launchState.lines.filter((l) => l.source === "quartz");
  });

  const errCount = $derived(
    launchState.lines.filter((l) => l.source === "stderr" || /error|exception|fatal/i.test(l.line))
      .length,
  );

  let rustEngine = $state<{ state: string; secs: number; error: string | null } | null>(null);
  let rustMcEngine = $state<{ state: string; secs: number; error: string | null } | null>(null);
  let rustBusy = $state(false);

  async function refreshRustEngines() {
    rustBusy = true;
    const isIos =
      envState.meta?.os === "ios" ||
      (typeof navigator !== "undefined" &&
        (/iphone|ipad|ipod|ios/i.test(navigator.userAgent) ||
          (navigator.platform === "MacIntel" && (navigator.maxTouchPoints ?? 0) > 1)));
    try {
      rustEngine = (await invoke(
        isIos ? "sunrise_embed_state" : "sunrise_native_state",
      )) as typeof rustEngine;
    } catch {
      rustEngine = null;
    }
    try {
      const s = (await invoke("rustmc_status")) as { engine: typeof rustMcEngine };
      rustMcEngine = s.engine;
    } catch {
      rustMcEngine = null;
    }
    rustBusy = false;
  }

  let logDiag = $state<{
    primary_dir: string;
    fallback_dirs: string[];
    last_ok_dir: string | null;
    write_fails: number;
    last_error: string | null;
  } | null>(null);

  async function refreshLogDiag() {
    try {
      logDiag = await invoke("log_diagnostics");
    } catch {
      logDiag = null;
    }
  }

  const hasDiagIssue = $derived(
    Boolean(rustEngine?.error || rustMcEngine?.error || (logDiag && logDiag.write_fails > 0)),
  );

  $effect(() => {
    void refreshRustEngines();
    void refreshLogList();
    void refreshLogDiag();
  });

  // 自动选中最新一条日志文件，避免用户点按钮时 logSelect 为空
  $effect(() => {
    if (!logSelect && settingsState.logs.length > 0) {
      logSelect = settingsState.logs[0].name;
    }
  });

  let consoleEl = $state<HTMLDivElement | null>(null);
  $effect(() => {
    void filteredLines.length;
    if (autoScroll && consoleEl) {
      consoleEl.scrollTop = consoleEl.scrollHeight;
    }
  });
</script>

<section class="page">
  <div class="page-head rise" style="--i:0">
    <h2>日志与诊断</h2>
    <p class="page-sub">遇到卡死或闪退，直接点下方一键复制或生成链接发给开发者，无需手动翻文件。</p>
  </div>

  <!-- 0. 顶部一键排障条（单点汇总：环境 + 最新启动/启动器/引擎/崩溃日志 + 控制台） -->
  <div class="card panel rise" style="--i:0;display:flex;flex-wrap:wrap;align-items:center;gap:10px">
    <button class="btn btn-primary" onclick={copyDiagnosticBundle}>一键复制全部排障日志</button>
    <button class="btn btn-ghost" disabled={logUpload.busy} onclick={uploadDiagnosticBundle}>
      {logUpload.busy ? "正在生成链接…" : "一键上传生成分享链接 (mclo.gs)"}
    </button>
    {#if logUpload.url}
      <a href={logUpload.url} target="_blank" rel="noreferrer" style="font-size:12.5px;word-break:break-all">
        已复制：{logUpload.url}
      </a>
    {/if}
    {#if logUpload.error}
      <span style="font-size:12.5px;color:var(--err)">{logUpload.error}</span>
    {/if}
  </div>

  <!-- 1. 实时控制台置顶（主流启动器核心视图） -->
  <div class="card panel rise" style="--i:1">
    <div class="card-title-row">
      <Icon name="console" />
      <h3>实时控制台</h3>
      <span class="badge badge-{launchState.badgeCls}">{launchState.badgeText}</span>
      <span class="title-spacer"></span>
      {#if launchState.stopVisible}
        <button class="btn btn-sm btn-danger" onclick={stopGame}>停止游戏</button>
      {/if}
      <button class="btn btn-sm btn-ghost" onclick={openDiagnostics}>启动诊断</button>
      <button class="btn btn-sm btn-ghost" onclick={clearConsole}>清屏</button>
    </div>

    <div class="log-filter-bar">
      <div class="chip-row">
        <button
          class="chip"
          class:active={consoleFilter === "all"}
          onclick={() => (consoleFilter = "all")}
        >
          全部 ({launchState.lines.length})
        </button>
        <button
          class="chip"
          class:active={consoleFilter === "err"}
          onclick={() => (consoleFilter = "err")}
        >
          错误 ({errCount})
        </button>
        <button
          class="chip"
          class:active={consoleFilter === "sys"}
          onclick={() => (consoleFilter = "sys")}
        >
          启动器
        </button>
      </div>
      <button
        class="chip"
        class:active={autoScroll}
        onclick={() => (autoScroll = !autoScroll)}
      >
        自动滚底：{autoScroll ? "开" : "关"}
      </button>
    </div>

    <div class="console-box" bind:this={consoleEl}>
      {#if filteredLines.length === 0}
        <div class="console-line dim">当前筛选条件下暂无日志输出</div>
      {:else}
        {#each filteredLines as l}
          <div
            class="console-line {l.source === 'stderr'
              ? 'err'
              : l.source === 'quartz'
                ? 'sys'
                : l.source === 'dim'
                  ? 'dim'
                  : ''}"
          >
            {l.line}
          </div>
        {/each}
      {/if}
    </div>

    {#if launchState.exitText !== null}
      <div class="exit-detail" transition:fade>
        <div class="exit-detail-head">
          <span class="exit-detail-title">游戏退出详情（含日志尾部）</span>
          <button class="btn btn-sm btn-ghost" onclick={copyExitDetail}>复制</button>
          <button class="btn btn-sm btn-ghost" onclick={() => (launchState.exitText = null)}>关闭</button>
        </div>
        <pre class="exit-detail-text">{launchState.exitText}</pre>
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

  <!-- 2. 崩溃分析 -->
  <div class="card panel rise" style="--i:2">
    <CrashPanel />
  </div>

  <!-- 3. 历史日志文件 -->
  <div class="card panel rise" style="--i:3">
    <div class="card-title-row">
      <Icon name="file" />
      <h3>历史日志文件</h3>
      <span class="badge badge-dim">{settingsState.logs.length} 个文件</span>
      <span class="title-spacer"></span>
      <button class="btn btn-sm btn-ghost" onclick={refreshLogList}>刷新</button>
    </div>
    <div class="kv" style="gap:8px">
      <select bind:value={logSelect}>
        {#if settingsState.logs.length === 0}
          <option value="">暂无日志文件（启动应用或游戏后自动生成）</option>
        {:else}
          {#each settingsState.logs as l (l.name)}
            <option value={l.name}>
              {l.name}（{bytes(l.size)}，{new Date(l.modifiedMs).toLocaleString()}）
            </option>
          {/each}
        {/if}
      </select>
      <div style="display:flex;gap:8px;margin-top:6px;flex-wrap:wrap">
        <button class="btn btn-sm btn-primary" onclick={() => viewLogTail(logSelect)}>查看尾部</button>
        <button class="btn btn-sm btn-ghost" onclick={() => copyLogTail(logSelect)}>复制内容</button>
        <button
          class="btn btn-sm btn-ghost"
          disabled={logUpload.busy}
          onclick={() => uploadLogTail(logSelect)}
        >
          {logUpload.busy ? "上传中…" : "上传 mclo.gs 分享"}
        </button>
      </div>
    </div>
    {#if logUpload.url}
      <div class="alert alert-ok" transition:fade>
        分享链接（已复制到剪贴板）：
        <a href={logUpload.url} target="_blank" rel="noreferrer" style="word-break:break-all">
          {logUpload.url}
        </a>
      </div>
    {/if}
    {#if logUpload.error}
      <div class="alert alert-error" transition:fade>{logUpload.error}</div>
    {/if}
    {#if settingsState.logText !== null}
      <pre class="tree" style="max-height:300px;overflow:auto">{settingsState.logText}</pre>
    {/if}
  </div>

  <!-- 4. 高级诊断折叠区（原生引擎状态 + 日志写入链自检；出现异常时自动展开） -->
  <details class="card panel diag-details rise" style="--i:4" open={hasDiagIssue}>
    <summary class="diag-summary">
      <Icon name="cpu" />
      <span>高级诊断（原生引擎与日志写入状态）</span>
      {#if hasDiagIssue}
        <span class="badge badge-err">检测到异常</span>
      {:else}
        <span class="badge badge-ok">正常</span>
      {/if}
      <span class="diag-chevron"><Icon name="chevron-down" /></span>
    </summary>

    <div class="diag-body">
      <div class="diag-subhead">
        <strong>原生引擎状态</strong>
        <button class="btn btn-sm btn-ghost" disabled={rustBusy} onclick={refreshRustEngines}>刷新</button>
      </div>
      <div class="kv" style="gap:6px">
        <div class="diag-row">
          <b>Sunrise 26.3</b>
          <span class="badge badge-{rustEngine && rustEngine.state === 'running' ? 'ok' : 'dim'}">
            {rustEngine?.state ?? "未知"}
          </span>
          {#if rustEngine && rustEngine.secs > 0}
            <span class="badge badge-dim">{Math.round(rustEngine.secs)}s</span>
          {/if}
        </div>
        <div class="diag-row">
          <b>Rust MC</b>
          <span class="badge badge-{rustMcEngine && rustMcEngine.state === 'running' ? 'ok' : 'dim'}">
            {rustMcEngine?.state ?? "未知"}
          </span>
          {#if rustMcEngine && rustMcEngine.secs > 0}
            <span class="badge badge-dim">{Math.round(rustMcEngine.secs)}s</span>
          {/if}
        </div>
        {#if rustEngine?.error}
          <pre class="tree" style="max-height:140px;overflow:auto">Sunrise 引擎错误：{rustEngine.error}</pre>
        {/if}
        {#if rustMcEngine?.error}
          <pre class="tree" style="max-height:140px;overflow:auto">Rust MC 引擎错误：{rustMcEngine.error}</pre>
        {/if}
      </div>

      <div class="diag-subhead" style="margin-top:10px">
        <strong>日志写入链自检</strong>
        <button class="btn btn-sm btn-ghost" onclick={refreshLogDiag}>刷新</button>
      </div>
      <div class="kv" style="gap:6px">
        <div>
          <b>主日志目录</b>
          <span class="page-sub" style="word-break:break-all;margin-left:6px">
            {logDiag?.primary_dir ?? "…"}
          </span>
        </div>
        {#if logDiag?.fallback_dirs?.length}
          <div>
            <b>备用目录</b>
            <span class="page-sub" style="word-break:break-all;margin-left:6px">
              {logDiag.fallback_dirs.join("；")}
            </span>
          </div>
        {/if}
        <div class="diag-row">
          <b>写入状态</b>
          {#if logDiag === null}
            <span class="badge badge-dim">未知</span>
          {:else if logDiag.write_fails === 0}
            <span class="badge badge-ok">正常（{logDiag.last_ok_dir ?? "主目录"}）</span>
          {:else}
            <span class="badge badge-err">失败 {logDiag.write_fails} 次</span>
          {/if}
        </div>
        {#if logDiag?.last_error}
          <pre class="tree" style="max-height:140px;overflow:auto">最近写入错误：{logDiag.last_error}</pre>
        {/if}
      </div>
    </div>
  </details>
</section>

<style>
  .log-filter-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    flex-wrap: wrap;
    margin-bottom: 10px;
  }
  .diag-details {
    padding: 0;
    overflow: hidden;
  }
  .diag-summary {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 14px 18px;
    font-size: 14px;
    font-weight: 700;
    cursor: pointer;
    list-style: none;
    user-select: none;
  }
  .diag-summary::-webkit-details-marker {
    display: none;
  }
  .diag-chevron {
    margin-left: auto;
    display: flex;
    color: var(--text-faint);
    transition: transform var(--motion-fast) var(--ease-out);
  }
  .diag-details[open] .diag-chevron {
    transform: rotate(180deg);
  }
  .diag-body {
    padding: 0 18px 16px;
    border-top: 1px dashed var(--border-dim);
    padding-top: 12px;
  }
  .diag-subhead {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-bottom: 4px;
    font-size: 13px;
  }
  .diag-row {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }
</style>
