<script lang="ts">
  import { pluginState, loadOrHotReloadPlugin } from "../plugins/plugin-manager.svelte";
  import { goBack } from "../store.svelte";

  const activePage = $derived(
    pluginState.pages.find((p) => p.id === pluginState.activePageId) ?? pluginState.pages[0] ?? null,
  );

  let hostEl = $state<HTMLElement | null>(null);

  $effect(() => {
    const pg = activePage;
    const el = hostEl;
    if (!pg || !el) return;
    el.innerHTML = "";
    let cleanup: void | (() => void);
    try {
      cleanup = pg.mount(el);
    } catch (err) {
      el.innerHTML = `<pre style="color:#fca5a5">${String(err)}</pre>`;
    }
    return () => {
      if (typeof cleanup === "function") cleanup();
      el.innerHTML = "";
    };
  });
</script>

<div class="pph-wrap">
  {#if activePage}
    <div class="pph-bar">
      <b data-no-i18n>{activePage.title}</b>
      <span class="pph-id" data-no-i18n>({activePage.pluginId})</span>
      <span class="pph-spacer"></span>
      <button
        class="btn btn-sm btn-ghost"
        onclick={() => void loadOrHotReloadPlugin(activePage.pluginId, false)}
      >
        ⚡ 热重载
      </button>
      <button class="btn btn-sm btn-ghost" onclick={() => goBack()}>返回</button>
    </div>
    <div class="pph-host" bind:this={hostEl}></div>
  {:else}
    <div class="card panel">
      <p>该插件页面已卸载或不可用。</p>
      <button class="btn btn-sm btn-primary" onclick={() => goBack()}>返回</button>
    </div>
  {/if}
</div>

<style>
  .pph-wrap { display: flex; flex-direction: column; gap: 12px; }
  .pph-bar { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
  .pph-id { font-size: 12px; color: var(--text-dim); }
  .pph-spacer { flex: 1; }
  .pph-host { min-height: 180px; }
</style>
