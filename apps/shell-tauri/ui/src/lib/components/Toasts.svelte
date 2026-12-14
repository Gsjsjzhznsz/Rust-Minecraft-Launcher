<script lang="ts">
  import { fade, fly } from "svelte/transition";
  import { cubicOut } from "svelte/easing";
  import { dismissToast, toasts } from "../store.svelte";
  import { motionMs } from "../motion";
</script>

<div class="toast-wrap" role="status" aria-live="polite">
  {#each toasts.list as t (t.id)}
    <button
      type="button"
      class="toast {t.kind}"
      title="点击关闭提示"
      in:fly={{ y: 14, duration: motionMs(220), easing: cubicOut }}
      out:fade={{ duration: motionMs(150) }}
      onclick={() => dismissToast(t.id)}
    >
      <span class="toast-dot" aria-hidden="true"></span>
      <span class="toast-msg">{t.msg}</span>
    </button>
  {/each}
</div>

<style>
  .toast {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    text-align: left;
    font-family: inherit;
    cursor: pointer;
    pointer-events: auto;
    transition:
      transform var(--motion-fast) var(--ease-out),
      opacity var(--motion-fast) var(--ease-out);
  }
  .toast:active {
    transform: scale(0.97);
  }
  .toast-dot {
    width: 7px;
    height: 7px;
    border-radius: 999px;
    flex: none;
    background: var(--accent);
  }
  .toast.ok .toast-dot {
    background: var(--ok);
  }
  .toast.err .toast-dot {
    background: var(--err);
  }
  .toast-msg {
    min-width: 0;
    line-height: 1.4;
  }
</style>
