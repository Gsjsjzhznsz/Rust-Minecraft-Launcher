<script lang="ts">
  import { fade } from "svelte/transition";
  import Icon from "./Icon.svelte";
  import { closeTaskMenu, taskState } from "../store.svelte";

  /* 任务菜单侧板（参照实现 MainScreen 顶部任务菜单 1:1）：
     全局任务流列表 —— 下载/导入/修复/启动编排实时进度卡，失败红、完成绿。 */
  const kindIcon: Record<string, string> = {
    download: "download",
    import: "folder",
    repair: "refresh",
    runtime: "cube",
    renderer: "cube",
    launch: "play",
  };
</script>

{#if taskState.open}
  <button class="task-scrim" aria-label="关闭任务菜单" onclick={closeTaskMenu}></button>
  <aside class="task-panel" transition:fade={{ duration: 160 }}>
    <div class="card-title-row">
      <Icon name="assignment" />
      <h3>任务菜单</h3>
      <span class="badge badge-dim">{taskState.list.filter((f) => !f.done).length} 进行中</span>
      <span class="title-spacer"></span>
      <button class="btn btn-sm btn-ghost" onclick={closeTaskMenu}>关闭</button>
    </div>
    {#if taskState.list.length === 0}
      <div class="list-note">暂无任务记录</div>
    {:else}
      {#each taskState.list as f (f.id)}
        <div class="card panel task-card" class:task-err={!!f.error}>
          <div class="task-head">
            <span class="task-kind"><Icon name={kindIcon[f.kind] ?? "download"} /></span>
            <span class="task-label">{f.label}</span>
            <span class="badge badge-{f.error ? 'err' : f.done ? 'ok' : 'warn'}">
              {f.error ? "失败" : f.done ? "完成" : "进行中"}
            </span>
          </div>
          <div class="task-stage">{f.error ?? f.stage}</div>
          {#if !f.done && !f.error}
            <div class="task-bar">
              <div class="task-bar-fill" style="width: {f.percent}%"></div>
            </div>
          {/if}
        </div>
      {/each}
    {/if}
  </aside>
{/if}

<style>
  /* 参照实现 MainScreen TaskMenu 同款覆盖层：fillMaxWidth(0.3) + CenterStart 锚定 + 6dp 内边距
     （挂在 .content 内，覆盖内容区而非整屏，不遮顶栏） */
  .task-scrim {
    position: absolute;
    inset: 0;
    background: rgba(0, 0, 0, 0.12);
    border: 0;
    z-index: 60;
  }
  .task-panel {
    position: absolute;
    top: 6px;
    left: 6px;
    bottom: 6px;
    width: 30%;
    min-width: 220px;
    max-width: 480px;
    overflow-y: auto;
    z-index: 61;
    padding: 14px;
    display: flex;
    flex-direction: column;
    gap: 10px;
    /* 侧板需要可读性：玻璃主题 = panel-2 + 模糊；参照实现 族由 themes 层压成实色 */
    background: var(--bg-panel-2);
    backdrop-filter: var(--panel-blur, none);
    -webkit-backdrop-filter: var(--panel-blur, none);
    box-shadow: var(--shadow-pop);
    border: var(--border-w) solid var(--border);
    border-radius: var(--r-lg, 16px);
  }
  .task-card {
    padding: 12px 14px;
    background: var(--bg-panel);
    backdrop-filter: var(--panel-blur, none);
    -webkit-backdrop-filter: var(--panel-blur, none);
  }
  .task-card.task-err {
    border-color: var(--err, #b3261e);
  }
  .task-head {
    display: flex;
    align-items: center;
    gap: 8px;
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
    height: 100%;
    background: var(--accent);
    border-radius: var(--r-pill);
    transition: width var(--motion-fast) var(--ease-out);
  }
</style>
