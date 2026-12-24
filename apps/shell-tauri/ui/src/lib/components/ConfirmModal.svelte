<script lang="ts">
  import { fade, scale } from "svelte/transition";
  import { cubicOut } from "svelte/easing";
  import { confirmState, resolveConfirm } from "../store.svelte";
  import Icon from "./Icon.svelte";
</script>

{#if confirmState.open}
  <div
    class="cfm-backdrop"
    role="presentation"
    transition:fade={{ duration: 140 }}
    onclick={(e) => {
      if (e.target === e.currentTarget) resolveConfirm(false);
    }}
  >
    <div
      class="cfm-dialog"
      class:danger={confirmState.danger}
      role="alertdialog"
      aria-modal="true"
      aria-labelledby="cfm-title"
      aria-describedby="cfm-msg"
      transition:scale={{ duration: 160, start: 0.95, easing: cubicOut }}
    >
      <div class="cfm-head">
        <span class="cfm-icon" class:danger={confirmState.danger} aria-hidden="true">
          <Icon name={confirmState.danger ? "trash" : "info"} size="sm" />
        </span>
        <h3 id="cfm-title" class="cfm-title">{confirmState.title}</h3>
      </div>

      <p id="cfm-msg" class="cfm-msg">{confirmState.message}</p>

      {#if confirmState.detail}
        <div class="cfm-detail" data-no-i18n>{confirmState.detail}</div>
      {/if}

      <div class="cfm-actions">
        <button
          type="button"
          class="btn btn-ghost"
          onclick={() => resolveConfirm(false)}
        >
          {confirmState.cancelLabel}
        </button>
        <button
          type="button"
          class={confirmState.danger ? "btn btn-danger" : "btn btn-primary"}
          onclick={() => resolveConfirm(true)}
        >
          {confirmState.confirmLabel}
        </button>
      </div>
    </div>
  </div>
{/if}

<style>
  .cfm-backdrop {
    position: fixed;
    inset: 0;
    z-index: 1400;
    background: rgba(6, 10, 18, 0.68);
    backdrop-filter: blur(8px);
    -webkit-backdrop-filter: blur(8px);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 16px;
  }
  .cfm-dialog {
    width: min(400px, 100%);
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 18px 20px;
    border-radius: 16px;
    border: 1px solid var(--border, rgba(255, 255, 255, 0.12));
    background: var(--bg-elev, #141923);
    color: var(--text, #e8ebf1);
    box-shadow: 0 24px 64px rgba(0, 0, 0, 0.55);
  }
  .cfm-dialog.danger {
    border-color: rgba(248, 113, 113, 0.35);
  }
  .cfm-head {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .cfm-icon {
    width: 32px;
    height: 32px;
    border-radius: 10px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    background: var(--bg-inset, rgba(255, 255, 255, 0.06));
    color: var(--accent, #60a5fa);
  }
  .cfm-icon.danger {
    background: rgba(239, 68, 68, 0.16);
    color: #f87171;
  }
  .cfm-title {
    margin: 0;
    font-size: 15.5px;
    font-weight: 700;
    line-height: 1.3;
  }
  .cfm-msg {
    margin: 0;
    font-size: 13.5px;
    line-height: 1.55;
    color: var(--text-dim, #a1a1aa);
  }
  .cfm-detail {
    padding: 8px 10px;
    border-radius: 10px;
    border: 1px solid var(--border-dim, rgba(255, 255, 255, 0.08));
    background: var(--bg-inset, rgba(0, 0, 0, 0.22));
    font-family: var(--mono, monospace);
    font-size: 12px;
    color: var(--text, #e8ebf1);
    word-break: break-all;
  }
  .cfm-actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 4px;
  }
</style>
