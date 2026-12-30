<script lang="ts">
  /* v0.2.41 崩溃分析卡（用户裁定「添加崩溃分析系统，要复杂高级的」）：
     退出即由 Rust crash.rs 规则引擎分析（25+ 规则 / 栈摘要 / 启动时间线），
     crash://report 事件直达本卡；历史落盘 crash-reports/ 可回看。 */
  import { fade } from "svelte/transition";
  import Icon from "./Icon.svelte";
  import {
    crashState,
    loadCrashHistory,
    openCrashReport,
    deleteCrashReport,
    confirmAction,
    renderCrashText,
    analyzeLatestCrash,
  } from "../store.svelte";

  const SEV_LABEL: Record<string, string> = {
    fatal: "致命",
    error: "崩溃",
    warn: "警告",
    info: "提示",
    ok: "正常",
  };
  const CAT_LABEL: Record<string, string> = {
    renderer: "渲染",
    memory: "内存",
    java: "Java",
    mod: "模组",
    network: "网络",
    storage: "存储",
    launcher: "启动器",
    noise: "噪声",
    unknown: "未知",
  };
  let showStack = $state(false);
  let showTimeline = $state(false);
  let copied = $state(false);

  $effect(() => {
    void loadCrashHistory();
  });

  function copyAnalysis() {
    if (!crashState.latest) return;
    navigator.clipboard?.writeText(renderCrashText(crashState.latest)).then(
      () => {
        copied = true;
        setTimeout(() => (copied = false), 1500);
      },
      () => {},
    );
  }
</script>

<div class="crash-panel">
  <div class="card-title-row">
    <Icon name="console" />
    <h3>崩溃分析</h3>
    {#if crashState.latest}
      <span class="badge sev-{crashState.latest.severity}">
        {SEV_LABEL[crashState.latest.severity] ?? crashState.latest.severity}
      </span>
    {/if}
    {#if crashState.latest?.engine}
      <span class="badge">{crashState.latest.engine === "sunrise" ? "Rust 26.3" : "Java"}</span>
    {/if}
    {#if crashState.latest?.recoveredFromPrevious}
      <span class="badge sev-fatal">上次闪退恢复</span>
    {/if}
    <span class="title-spacer"></span>
    <button class="btn btn-sm btn-ghost" disabled={crashState.analyzing} onclick={() => void analyzeLatestCrash("java", false)}>分析 Java</button>
    <button class="btn btn-sm btn-ghost" disabled={crashState.analyzing} onclick={() => void analyzeLatestCrash("sunrise", false)}>分析 Rust 26.3</button>
    <button class="btn btn-sm btn-ghost" onclick={() => void loadCrashHistory()}>刷新</button>
  </div>

  {#if crashState.latest}
    <div class="crash-head" transition:fade>
      <div class="crash-headline">{crashState.latest.headline}</div>
      <div class="crash-meta">
        退出码 {crashState.latest.exitCode}（{crashState.latest.exitKind}） · 版本
        {crashState.latest.versionId || "-"} · 停在阶段「{crashState.latest.lastStage}」
        {#if crashState.latest.officialReportFile}· 官方报告：{crashState.latest.officialReportFile}{/if}
        {#if crashState.latest.gameLogFile}· {crashState.latest.gameLogFile}{/if}
      </div>
      {#if crashState.latest.suspectedMods && crashState.latest.suspectedMods.length}
        <div class="suspected-mods">
          <span>疑似模组/库：</span>
          {#each crashState.latest.suspectedMods as mod}
            <span class="pill" data-no-i18n>{mod}</span>
          {/each}
        </div>
      {/if}

      {#if crashState.latest.findings.length}
        <div class="findings">
          {#each crashState.latest.findings as f}
            <div class="finding sev-{f.severity}">
              <div class="finding-title">
                <span class="dot"></span>
                <b>{f.title}</b>
                <span class="pill">{CAT_LABEL[f.category] ?? f.category}</span>
                <span class="conf">置信 {f.confidence}</span>
              </div>
              <div class="finding-detail">{f.detail}</div>
              <div class="finding-sug">→ {f.suggestion}</div>
            </div>
          {/each}
        </div>
      {/if}

      {#if crashState.latest.stack}
        <button class="fold" onclick={() => (showStack = !showStack)}>
          {showStack ? "▾" : "▸"} 栈摘要（{crashState.latest.stack.exception.slice(0, 60)}…）
        </button>
        {#if showStack}
          <pre class="stack">{crashState.latest.stack.exception}
{#each crashState.latest.stack.causedBy as c}Caused by: {c}
{/each}{#each crashState.latest.stack.frames as f}  {f}
{/each}{#if crashState.latest.stack.mcCrashReport}（检测到 Minecraft 官方崩溃报告段）{/if}</pre>
        {/if}
      {/if}

      {#if crashState.latest.timeline.length}
        <button class="fold" onclick={() => (showTimeline = !showTimeline)}>
          {showTimeline ? "▾" : "▸"} 启动时间线（{crashState.latest.timeline.length} 阶段）
        </button>
        {#if showTimeline}
          <div class="timeline">
            {#each crashState.latest.timeline as tl, i}
              <div class="tl-row" class:last={i === crashState.latest.timeline.length - 1}>
                <span class="tl-stage">{tl.stage}</span>
                <span class="tl-line">{tl.line}</span>
              </div>
            {/each}
          </div>
        {/if}
      {/if}

      <div class="crash-actions">
        <button class="btn btn-sm btn-primary" onclick={copyAnalysis}>
          {copied ? "已复制" : "复制分析"}
        </button>
        <button class="btn btn-sm btn-ghost" onclick={() => (crashState.latest = null)}>关闭</button>
      </div>
    </div>
  {:else}
    <p class="crash-empty">
      {crashState.seen
        ? "暂无展开的分析（可在下方历史中查看）。"
        : "游戏退出后自动生成崩溃原因与日志摘要。"}
    </p>
  {/if}

  {#if crashState.history.length}
    <div class="crash-history">
      <div class="hist-title">历史报告（{crashState.history.length}）</div>
      {#each crashState.history as h}
        <div class="hist-row" class:open={crashState.openId === h.id}>
          <button class="hist-main" onclick={() => void openCrashReport(h.id)}>
            <span class="badge sev-{h.severity}">{SEV_LABEL[h.severity] ?? h.severity}</span>
            <span class="hist-head">{h.headline}</span>
            <span class="hist-meta">退出 {h.exitCode} · {new Date(h.createdAt * 1000).toLocaleString()}</span>
          </button>
          <button class="hist-del" aria-label="删除报告" onclick={async () => {
            const ok = await confirmAction({
              title: "删除崩溃报告",
              message: "确定要删除这条崩溃诊断记录吗？",
              detail: h.headline,
            });
            if (ok) void deleteCrashReport(h.id);
          }}>×</button>
        </div>
      {/each}
    </div>
  {/if}
</div>

<style>
  .crash-panel { display: flex; flex-direction: column; gap: 10px; }
  .badge.sev-fatal { background: #7f1d1d; color: #fecaca; }
  .badge.sev-error { background: #92610e; color: #fef3c7; }
  .badge.sev-warn { background: #1e3a5f; color: #dbeafe; }
  .badge.sev-info { background: #1f2937; color: #9ca3af; }
  .badge.sev-ok { background: #14532d; color: #dcfce7; }
  .crash-head { display: flex; flex-direction: column; gap: 8px; }
  .crash-headline { font-size: 15px; font-weight: 700; color: var(--text, #e8ebf1); }
  .crash-meta { font-size: 12px; color: var(--dim, #8b93a3); }
  .findings { display: flex; flex-direction: column; gap: 8px; }
  .finding { border: 1px solid var(--border, #2a3442); border-radius: 10px; padding: 8px 10px; }
  .finding.sev-fatal { border-left: 3px solid #b91c1c; }
  .finding.sev-error { border-left: 3px solid #d97706; }
  .finding.sev-warn { border-left: 3px solid #3b82f6; }
  .finding.sev-info { border-left: 3px solid #4b5563; }
  .finding-title { display: flex; align-items: center; gap: 6px; font-size: 13px; flex-wrap: wrap; }
  .finding-title .dot { width: 6px; height: 6px; border-radius: 50%; background: currentColor; }
  .pill { font-size: 10px; padding: 1px 6px; border-radius: 999px; background: var(--border, #2a3442); color: var(--dim, #8b93a3); }
  .conf { font-size: 10px; color: var(--dim, #8b93a3); }
  .finding-detail { font-size: 12px; color: var(--dim, #8b93a3); margin-top: 4px; word-break: break-all; }
  .finding-sug { font-size: 12px; color: var(--text, #e8ebf1); margin-top: 4px; }
  .fold { background: none; border: none; color: var(--dim, #8b93a3); font-size: 12px; cursor: pointer; text-align: left; padding: 2px 0; }
  .stack { font-size: 11px; line-height: 1.5; background: var(--bg-deep, #0d1117); border-radius: 8px; padding: 8px 10px; overflow: auto; max-height: 220px; word-break: break-all; white-space: pre-wrap; }
  .timeline { display: flex; flex-direction: column; gap: 2px; }
  .tl-row { display: flex; gap: 8px; font-size: 11px; }
  .tl-row.last .tl-stage { color: #f59e0b; }
  .tl-stage { flex: 0 0 76px; color: var(--dim, #8b93a3); }
  .tl-line { color: var(--dim, #8b93a3); word-break: break-all; }
  .crash-actions { display: flex; gap: 8px; }
  .crash-empty { font-size: 12px; color: var(--dim, #8b93a3); }
  .crash-history { display: flex; flex-direction: column; gap: 6px; border-top: 1px solid var(--border, #2a3442); padding-top: 8px; }
  .hist-title { font-size: 12px; color: var(--dim, #8b93a3); }
  .hist-row { display: flex; align-items: center; gap: 6px; }
  .hist-row.open .hist-main { outline: 1px solid var(--accent, #628895); }
  .hist-main { flex: 1; display: flex; align-items: center; gap: 8px; background: none; border: none; cursor: pointer; padding: 4px 6px; border-radius: 8px; color: var(--text, #e8ebf1); min-width: 0; }
  .hist-head { font-size: 12px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .hist-meta { font-size: 10px; color: var(--dim, #8b93a3); flex-shrink: 0; }
  .hist-del { background: none; border: none; color: var(--dim, #8b93a3); cursor: pointer; font-size: 14px; padding: 2px 6px; }
</style>
