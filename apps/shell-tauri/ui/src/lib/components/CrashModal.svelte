<script lang="ts">
  import { fade, scale } from "svelte/transition";
  import { cubicOut } from "svelte/easing";
  import Icon from "./Icon.svelte";
  import {
    crashState,
    closeCrashModal,
    renderCrashText,
    showPage,
    toast,
  } from "../store.svelte";

  const SEV_LABEL: Record<string, string> = {
    fatal: "致命崩溃",
    error: "运行崩溃",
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
  let copied = $state(false);

  const report = $derived(crashState.modalReport);
  const isSunrise = $derived((report?.engine ?? "java") === "sunrise");

  function copyReport() {
    if (!report) return;
    navigator.clipboard?.writeText(renderCrashText(report)).then(
      () => {
        copied = true;
        toast("已复制崩溃诊断报告", "ok");
        setTimeout(() => (copied = false), 1500);
      },
      () => {},
    );
  }

  function openLogs() {
    closeCrashModal();
    showPage("logs");
  }

  function openEngineOrSettings() {
    closeCrashModal();
    showPage(isSunrise ? "rustmc" : "settings");
  }
</script>

{#if crashState.modalOpen && report}
  <div
    class="cm-backdrop"
    role="presentation"
    transition:fade={{ duration: 160 }}
    onclick={(e) => {
      if (e.target === e.currentTarget) closeCrashModal();
    }}
  >
    <div
      class="cm-dialog"
      role="dialog"
      aria-modal="true"
      aria-label="崩溃诊断报告"
      transition:scale={{ duration: 180, start: 0.96, easing: cubicOut }}
    >
      <header class="cm-header">
        <div class="cm-badges">
          <span class="cm-badge sev-{report.severity}">
            {SEV_LABEL[report.severity] ?? report.severity}
          </span>
          <span class="cm-badge engine-{isSunrise ? 'sunrise' : 'java'}">
            {isSunrise ? "Rust 26.3 引擎" : "Java 版"}
          </span>
          {#if report.recoveredFromPrevious}
            <span class="cm-badge recovered">上次闪退自动捕获</span>
          {/if}
        </div>
        <button class="cm-close" aria-label="关闭" onclick={closeCrashModal}>×</button>
      </header>

      <div class="cm-body">
        <h2 class="cm-headline">{report.headline}</h2>
        <div class="cm-meta">
          <span>版本：{report.versionId || "-"}</span>
          <span>·</span>
          <span>退出码：{report.exitCode}（{report.exitKind}）</span>
          <span>·</span>
          <span>阶段：{report.lastStage}</span>
          {#if report.officialReportFile}
            <span>·</span>
            <span>官方报告：{report.officialReportFile}</span>
          {/if}
        </div>

        {#if report.recoveredFromPrevious}
          <div class="cm-notice">
            检测到上次运行游戏时启动器意外中止，系统已自动从本地崩溃报告与日志中恢复本次诊断结果。
          </div>
        {/if}

        {#if report.suspectedMods && report.suspectedMods.length > 0}
          <div class="cm-section">
            <div class="cm-sec-title">疑似冲突模组 / 原生库</div>
            <div class="cm-mods">
              {#each report.suspectedMods as mod}
                <span class="cm-mod-pill" data-no-i18n>{mod}</span>
              {/each}
            </div>
          </div>
        {/if}

        {#if report.findings.length > 0}
          <div class="cm-section">
            <div class="cm-sec-title">诊断结论与修复建议</div>
            <div class="cm-findings">
              {#each report.findings.slice(0, 4) as f}
                <div class="cm-finding sev-{f.severity}">
                  <div class="cm-f-top">
                    <b>{f.title}</b>
                    <span class="cm-pill">{CAT_LABEL[f.category] ?? f.category}</span>
                    <span class="cm-conf">置信 {f.confidence}%</span>
                  </div>
                  <div class="cm-f-detail">{f.detail}</div>
                  <div class="cm-f-sug">建议：{f.suggestion}</div>
                </div>
              {/each}
            </div>
          </div>
        {/if}

        {#if report.stack}
          <div class="cm-section">
            <button class="cm-fold" onclick={() => (showStack = !showStack)}>
              {showStack ? "▾" : "▸"} 异常调用栈（{report.stack.exception.slice(0, 56)}{report.stack.exception.length > 56 ? "…" : ""}）
            </button>
            {#if showStack}
              <pre class="cm-stack" data-no-i18n>{report.stack.exception}
{#each report.stack.causedBy as c}Caused by: {c}
{/each}{#each report.stack.frames as f}  {f}
{/each}</pre>
            {/if}
          </div>
        {/if}
      </div>

      <footer class="cm-footer">
        <button class="btn btn-sm btn-primary" onclick={copyReport}>
          <Icon name="copy" />
          <span>{copied ? "已复制" : "复制诊断报告"}</span>
        </button>
        <button class="btn btn-sm btn-ghost" onclick={openEngineOrSettings}>
          {isSunrise ? "前往 Rust MC" : "前往设置"}
        </button>
        <button class="btn btn-sm btn-ghost" onclick={openLogs}>查看完整日志</button>
        <span class="cm-spacer"></span>
        <button class="btn btn-sm btn-ghost" onclick={closeCrashModal}>知道了</button>
      </footer>
    </div>
  </div>
{/if}

<style>
  .cm-backdrop {
    position: fixed;
    inset: 0;
    z-index: 1200;
    background: rgba(6, 10, 18, 0.72);
    backdrop-filter: blur(8px);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 16px;
  }
  .cm-dialog {
    width: min(620px, 100%);
    max-height: min(86vh, 720px);
    display: flex;
    flex-direction: column;
    border-radius: 16px;
    border: 1px solid rgba(248, 113, 113, 0.35);
    background: var(--bg-elev, #141923);
    color: var(--text, #e8ebf1);
    box-shadow: 0 24px 64px rgba(0, 0, 0, 0.55);
    overflow: hidden;
  }
  .cm-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 14px 16px 10px;
    border-bottom: 1px solid var(--border-dim, rgba(255, 255, 255, 0.08));
  }
  .cm-badges {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .cm-badge {
    font-size: 11px;
    font-weight: 700;
    padding: 3px 8px;
    border-radius: 999px;
  }
  .cm-badge.sev-fatal { background: #7f1d1d; color: #fecaca; }
  .cm-badge.sev-error { background: #92400e; color: #fde68a; }
  .cm-badge.sev-warn { background: #1e3a5f; color: #bfdbfe; }
  .cm-badge.sev-info { background: #1f2937; color: #d1d5db; }
  .cm-badge.sev-ok { background: #14532d; color: #bbf7d0; }
  .cm-badge.engine-sunrise { background: rgba(245, 158, 11, 0.18); color: #fbbf24; border: 1px solid rgba(245, 158, 11, 0.35); }
  .cm-badge.engine-java { background: rgba(59, 130, 246, 0.18); color: #93c5fd; border: 1px solid rgba(59, 130, 246, 0.35); }
  .cm-badge.recovered { background: rgba(239, 68, 68, 0.16); color: #fca5a5; border: 1px solid rgba(239, 68, 68, 0.35); }
  .cm-close {
    width: 28px;
    height: 28px;
    border-radius: 8px;
    border: none;
    background: transparent;
    color: var(--text-dim, #9ca3af);
    font-size: 20px;
    cursor: pointer;
  }
  .cm-close:hover {
    background: rgba(255, 255, 255, 0.08);
    color: var(--text, #fff);
  }
  .cm-body {
    padding: 14px 16px;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .cm-headline {
    margin: 0;
    font-size: 16px;
    font-weight: 700;
    line-height: 1.4;
  }
  .cm-meta {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    font-size: 12px;
    color: var(--text-dim, #9ca3af);
  }
  .cm-notice {
    font-size: 12px;
    line-height: 1.5;
    padding: 9px 11px;
    border-radius: 10px;
    background: rgba(245, 158, 11, 0.12);
    border: 1px solid rgba(245, 158, 11, 0.28);
    color: #fde68a;
  }
  .cm-section {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .cm-sec-title {
    font-size: 12px;
    font-weight: 700;
    color: var(--text-dim, #9ca3af);
  }
  .cm-mods {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .cm-mod-pill {
    font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
    font-size: 11px;
    padding: 3px 8px;
    border-radius: 6px;
    background: rgba(239, 68, 68, 0.14);
    border: 1px solid rgba(239, 68, 68, 0.35);
    color: #fecaca;
  }
  .cm-findings {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .cm-finding {
    padding: 10px 12px;
    border-radius: 10px;
    background: rgba(255, 255, 255, 0.04);
    border-left: 3px solid #6b7280;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .cm-finding.sev-fatal { border-left-color: #ef4444; }
  .cm-finding.sev-error { border-left-color: #f59e0b; }
  .cm-finding.sev-warn { border-left-color: #3b82f6; }
  .cm-f-top {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
    font-size: 13px;
  }
  .cm-pill {
    font-size: 10px;
    padding: 1px 6px;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.08);
    color: var(--text-dim, #cbd5e1);
  }
  .cm-conf {
    margin-left: auto;
    font-size: 11px;
    color: var(--text-dim, #94a3b8);
  }
  .cm-f-detail {
    font-size: 12px;
    color: var(--text-dim, #cbd5e1);
    line-height: 1.45;
  }
  .cm-f-sug {
    font-size: 12px;
    color: #93c5fd;
    line-height: 1.45;
  }
  .cm-fold {
    align-self: flex-start;
    border: none;
    background: transparent;
    color: var(--accent, #60a5fa);
    font-size: 12px;
    cursor: pointer;
    padding: 2px 0;
  }
  .cm-stack {
    margin: 0;
    padding: 10px;
    border-radius: 8px;
    background: rgba(0, 0, 0, 0.35);
    font-size: 11px;
    line-height: 1.45;
    overflow-x: auto;
    max-height: 200px;
    color: #e2e8f0;
  }
  .cm-footer {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
    padding: 12px 16px;
    border-top: 1px solid var(--border-dim, rgba(255, 255, 255, 0.08));
  }
  .cm-spacer {
    flex: 1;
  }
</style>
