<script lang="ts">
  import { fly } from "svelte/transition";
  import { cubicOut } from "svelte/easing";
  import { launch, launchPhase, launchOverallPercent, showPage } from "../store.svelte";
  import { motionMs } from "../motion";

  const overall = $derived(launchOverallPercent());

  function openLogs() {
    showPage("logs");
  }

  function retryLaunch() {
    void launch();
  }
</script>

{#if launchPhase.active}
  <div
    class="launch-overlay"
    transition:fly={{ y: 20, duration: motionMs(240), easing: cubicOut }}
  >
    <div class="lo-card card panel" class:is-err={launchPhase.failed}>
      <div class="lo-head">
        <span class="lo-spin" class:err={launchPhase.failed} aria-hidden="true"></span>
        <strong>{launchPhase.failed ? "启动失败" : "正在启动"}</strong>
        <span class="lo-stage">{launchPhase.label || "准备中…"}</span>
        {#if launchPhase.failed}
          <button class="btn btn-sm btn-primary lo-retry" onclick={retryLaunch}>重试</button>
        {/if}
        <button
          class="btn btn-sm btn-ghost lo-close"
          aria-label="收起启动进度"
          onclick={() => (launchPhase.active = false)}
        >
          收起
        </button>
      </div>
      <div class="lo-bar" aria-hidden="true">
        <div
          class="lo-fill"
          class:err={launchPhase.failed}
          class:shimmer={!launchPhase.failed}
          style="width: {Math.max(4, overall)}%"
        ></div>
      </div>
      <div class="lo-detail">
        <span>
          {Math.round(overall)}%{launchPhase.detail ? ` · ${launchPhase.detail}` : ""}
        </span>
        <button class="lo-log-btn" onclick={openLogs}>查看日志 →</button>
      </div>
    </div>
  </div>
{/if}

<style>
  .launch-overlay {
    position: fixed;
    left: 50%;
    bottom: calc(84px + var(--qz-safe-bottom, env(safe-area-inset-bottom, 0px)));
    transform: translateX(-50%);
    z-index: 90;
    width: min(520px, calc(100% - 24px));
    pointer-events: none;
  }
  .lo-card {
    padding: 12px 16px;
    box-shadow: var(--shadow-pop);
    pointer-events: auto;
    transition: border-color var(--motion-status) var(--ease-out);
  }
  .lo-card.is-err {
    border-color: var(--err);
  }
  .lo-head {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }
  .lo-spin {
    flex: none;
    width: 14px;
    height: 14px;
    border-radius: 50%;
    border: 2px solid var(--accent);
    border-top-color: transparent;
    animation: lo-rot 0.85s linear infinite;
  }
  .lo-spin.err {
    border-color: var(--err);
    border-top-color: var(--err);
    background: var(--err);
    animation: none;
  }
  @keyframes lo-rot {
    to {
      transform: rotate(360deg);
    }
  }
  .lo-stage {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 12.5px;
    color: var(--text-dim);
  }
  .lo-bar {
    height: 6px;
    border-radius: var(--r-pill);
    background: var(--accent-dim);
    overflow: hidden;
    margin-top: 8px;
  }
  .lo-fill {
    position: relative;
    height: 100%;
    border-radius: var(--r-pill);
    background: linear-gradient(90deg, var(--accent), var(--info));
    transition: width var(--motion-surface) var(--ease-out);
    overflow: hidden;
  }
  .lo-fill.shimmer::after {
    content: "";
    position: absolute;
    inset: 0;
    background: linear-gradient(
      90deg,
      transparent 0%,
      rgba(255, 255, 255, 0.42) 50%,
      transparent 100%
    );
    animation: qz-shimmer 1.35s var(--ease-standard) infinite;
  }
  .lo-fill.err {
    background: var(--err);
  }
  .lo-detail {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
    font-size: 11.5px;
    color: var(--text-faint);
    margin-top: 7px;
    font-variant-numeric: tabular-nums;
  }
  .lo-detail span:first-child {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .lo-log-btn {
    flex: none;
    border: none;
    background: transparent;
    color: var(--accent);
    font-family: inherit;
    font-size: 11.5px;
    font-weight: 700;
    cursor: pointer;
    padding: 2px 4px;
    border-radius: 6px;
    transition: background-color var(--motion-fast) var(--ease-out);
  }
  .lo-log-btn:hover {
    background: var(--accent-dim);
  }
  .lo-retry,
  .lo-close {
    flex: none;
  }
</style>
