<script lang="ts">
  import { fade, fly } from "svelte/transition";
  import { cubicOut } from "svelte/easing";
  import Icon from "./Icon.svelte";
  import { closeTaskMenu, taskState } from "../store.svelte";
  import { bytes } from "../format";
  import { motionMs } from "../motion";
  import type { TaskFlow } from "../types";

  const kindIcon: Record<string, string> = {
    download: "download",
    import: "box",
    repair: "refresh",
    runtime: "cube",
    renderer: "cube",
    launch: "play",
  };

  const runningCount = $derived(taskState.list.filter((f) => !f.done && !f.error).length);
  const finishedCount = $derived(taskState.list.filter((f) => f.done || !!f.error).length);

  /* 任务面板打开且有运行中任务时每秒刷新一次耗时显示 */
  let nowTick = $state(Date.now());
  $effect(() => {
    if (!taskState.open || runningCount === 0) return;
    nowTick = Date.now();
    const timer = window.setInterval(() => {
      nowTick = Date.now();
    }, 1000);
    return () => window.clearInterval(timer);
  });

  function clearFinished() {
    taskState.list = taskState.list.filter((f) => !f.done && !f.error);
  }

  function formatProgress(f: TaskFlow): string {
    const cur = f.current ?? 0;
    const tot = f.total ?? 0;
    if (cur <= 0 && tot <= 0) return "";
    if (f.unit === "bytes") {
      return tot > 0 ? `${bytes(cur)} / ${bytes(tot)}` : bytes(cur);
    }
    return tot > 0 ? `${cur} / ${tot} 项` : `${cur} 项`;
  }

  function formatSpeed(f: TaskFlow): string {
    if (f.done || f.error || !f.speedBps || f.speedBps < 1) return "";
    return `${bytes(f.speedBps)}/s`;
  }

  function formatDuration(f: TaskFlow, now: number): string {
    const end = f.done || f.error ? f.updatedMs : now;
    const sec = Math.max(0, Math.floor((end - f.createdMs) / 1000));
    if (sec < 60) return `${sec}s`;
    const m = Math.floor(sec / 60);
    const s = sec % 60;
    return `${m}m ${s.toString().padStart(2, "0")}s`;
  }

  function badgeLabel(f: TaskFlow): string {
    if (f.error) return "失败";
    if (f.done) return "完成";
    if (f.percent > 0) return `${f.percent.toFixed(1)}%`;
    return "进行中";
  }
</script>

{#if taskState.open}
  <button
    class="task-scrim"
    aria-label="关闭任务菜单"
    transition:fade={{ duration: motionMs(160) }}
    onclick={closeTaskMenu}
  ></button>
  <aside
    class="task-panel"
    transition:fly={{ x: 28, duration: motionMs(240), easing: cubicOut }}
  >
    <div class="card-title-row">
      <Icon name="assignment" />
      <h3>任务列表</h3>
      <span class="badge badge-{runningCount > 0 ? 'warn' : 'dim'}">{runningCount} 进行中</span>
      <span class="title-spacer"></span>
      {#if finishedCount > 0}
        <button class="btn btn-sm btn-ghost" onclick={clearFinished}>清理已完成</button>
      {/if}
      <button class="btn btn-sm btn-ghost" aria-label="关闭" onclick={closeTaskMenu}>
        <Icon name="x" />
      </button>
    </div>

    {#if taskState.list.length === 0}
      <div class="list-note">暂无任务记录</div>
    {:else}
      <div class="task-list">
        {#each taskState.list as f (f.id)}
          {@const progText = formatProgress(f)}
          {@const speedText = formatSpeed(f)}
          {@const durText = formatDuration(f, nowTick)}
          {@const isIndeterminate = !f.done && !f.error && f.percent <= 0}
          <div class="card panel task-card" class:task-err={!!f.error}>
            <div class="task-head">
              <span class="task-kind"><Icon name={kindIcon[f.kind] ?? "download"} /></span>
              <span class="task-label" title={f.label}>{f.label}</span>
              <span class="badge badge-{f.error ? 'err' : f.done ? 'ok' : 'warn'}">
                {badgeLabel(f)}
              </span>
            </div>

            <div class="task-meta">
              <span class="task-stage-pill">{f.stage}</span>
              {#if progText}
                <span class="task-metric">{progText}</span>
              {/if}
              {#if speedText}
                <span class="task-speed">{speedText}</span>
              {/if}
              <span class="task-dur">{f.done || f.error ? `耗时 ${durText}` : `已用 ${durText}`}</span>
            </div>

            {#if !f.done && !f.error}
              <div class="task-bar">
                <div
                  class="task-bar-fill"
                  class:is-indeterminate={isIndeterminate}
                  style="width: {isIndeterminate ? 35 : Math.max(4, Math.min(100, f.percent))}%"
                ></div>
              </div>
            {/if}

            {#if f.error}
              <div class="task-error-box">{f.error}</div>
            {:else if f.file}
              <div class="task-file" title={f.file}>{f.file}</div>
            {:else if f.detail}
              <div class="task-file" title={f.detail}>{f.detail}</div>
            {/if}
          </div>
        {/each}
      </div>
    {/if}
  </aside>
{/if}

<style>
  .task-scrim {
    position: fixed;
    inset: 0;
    background: rgba(0, 0, 0, 0.22);
    border: 0;
    z-index: 60;
  }
  /* 右侧抽屉：紧贴顶栏右上角任务入口正下方，符合主流桌面/移动端空间直觉 */
  .task-panel {
    position: fixed;
    top: calc(46px + var(--qz-safe-top, env(safe-area-inset-top, 0px)));
    right: 10px;
    bottom: calc(14px + var(--qz-safe-bottom, env(safe-area-inset-bottom, 0px)));
    width: min(420px, calc(100vw - 20px));
    overflow-y: auto;
    z-index: 61;
    padding: 14px;
    display: flex;
    flex-direction: column;
    gap: 10px;
    background: var(--bg-panel-2);
    backdrop-filter: var(--panel-blur, none);
    -webkit-backdrop-filter: var(--panel-blur, none);
    box-shadow: var(--shadow-pop);
    border: var(--border-w) solid var(--border);
    border-radius: var(--r-lg, 18px);
  }
  .task-list {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .task-card {
    padding: 12px 14px;
    background: var(--bg-panel);
    backdrop-filter: var(--panel-blur, none);
    -webkit-backdrop-filter: var(--panel-blur, none);
    transition: border-color var(--motion-fast) var(--ease-out);
  }
  .task-card.task-err {
    border-color: var(--err, #b3261e);
  }
  .task-head {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .task-kind {
    display: flex;
    color: var(--accent);
    flex-shrink: 0;
  }
  .task-label {
    flex: 1;
    font-weight: 700;
    font-size: 13.5px;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .task-meta {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px 10px;
    margin-top: 7px;
    font-size: 11.5px;
    color: var(--text-faint);
    font-variant-numeric: tabular-nums;
  }
  .task-stage-pill {
    padding: 1px 7px;
    border-radius: var(--r-pill);
    background: var(--bg-inset);
    color: var(--text-soft, var(--text));
    font-weight: 600;
  }
  .task-metric {
    color: var(--text-soft, var(--text));
  }
  .task-speed {
    color: var(--accent);
    font-weight: 600;
  }
  .task-dur {
    margin-left: auto;
    opacity: 0.82;
  }
  .task-bar {
    height: 6px;
    border-radius: var(--r-pill);
    background: var(--bg-inset);
    margin-top: 8px;
    overflow: hidden;
    position: relative;
  }
  .task-bar-fill {
    position: relative;
    height: 100%;
    background: var(--accent);
    border-radius: var(--r-pill);
    transition: width var(--motion-surface) var(--ease-out);
    overflow: hidden;
  }
  .task-bar-fill.is-indeterminate {
    animation: qz-task-slide 1.25s ease-in-out infinite;
  }
  .task-bar-fill::after {
    content: "";
    position: absolute;
    inset: 0;
    background: linear-gradient(
      90deg,
      transparent 0%,
      rgba(255, 255, 255, 0.36) 50%,
      transparent 100%
    );
    animation: qz-shimmer 1.4s var(--ease-standard) infinite;
  }
  .task-file {
    font-size: 11.5px;
    font-family: var(--font-mono, ui-monospace, monospace);
    color: var(--text-faint);
    margin-top: 7px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .task-error-box {
    font-size: 12px;
    color: var(--err, #ef4444);
    margin-top: 7px;
    word-break: break-word;
    line-height: 1.4;
  }
  @keyframes qz-task-slide {
    0% {
      transform: translateX(-110%);
    }
    100% {
      transform: translateX(300%);
    }
  }
</style>
