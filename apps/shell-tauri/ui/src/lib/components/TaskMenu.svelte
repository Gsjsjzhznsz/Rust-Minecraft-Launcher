<script lang="ts">
  import { fade, fly } from "svelte/transition";
  import { cubicOut } from "svelte/easing";
  import Icon from "./Icon.svelte";
  import { closeTaskMenu, taskState } from "../store.svelte";
  import { motionMs } from "../motion";

  const kindIcon: Record<string, string> = {
    download: "download",
    import: "folder",
    repair: "refresh",
    runtime: "cube",
    renderer: "cube",
    launch: "play",
  };

  const runningCount = $derived(taskState.list.filter((f) => !f.done && !f.error).length);
  const finishedCount = $derived(taskState.list.filter((f) => f.done || !!f.error).length);

  function clearFinished() {
    taskState.list = taskState.list.filter((f) => !f.done && !f.error);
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
          <div class="card panel task-card" class:task-err={!!f.error}>
            <div class="task-head">
              <span class="task-kind"><Icon name={kindIcon[f.kind] ?? "download"} /></span>
              <span class="task-label">{f.label}</span>
              <span class="badge badge-{f.error ? 'err' : f.done ? 'ok' : 'warn'}">
                {f.error ? "失败" : f.done ? "完成" : `${Math.round(f.percent)}%`}
              </span>
            </div>
            <div class="task-stage">{f.error ?? f.stage}</div>
            {#if !f.done && !f.error}
              <div class="task-bar">
                <div class="task-bar-fill" style="width: {Math.max(4, f.percent)}%"></div>
              </div>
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
    width: min(380px, calc(100vw - 20px));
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
  .task-stage {
    font-size: 12px;
    color: var(--text-faint);
    margin-top: 6px;
    word-break: break-all;
  }
  .task-bar {
    height: 6px;
    border-radius: var(--r-pill);
    background: var(--bg-inset);
    margin-top: 8px;
    overflow: hidden;
  }
  .task-bar-fill {
    position: relative;
    height: 100%;
    background: var(--accent);
    border-radius: var(--r-pill);
    transition: width var(--motion-surface) var(--ease-out);
    overflow: hidden;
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
</style>
