<script lang="ts">
  import Icon from "./Icon.svelte";

  /* 参照实现 FilterListLayout 1:1 同构（download/addon/elements/_Search.Filter.kt）：
     可展开筛选卡 —— 头部 = 标题 + 已选标签（LittleTextLabel 同款小胶囊）+ 清除按钮 +
     展开箭头（AnimatedVisibility 同款展开体）；展开后为选项列表，单选/多选两种模式。
     平台/排序方式/分类/加载器筛选全部走本组件（参照实现 搜索页右侧筛选面板语义）。 */
  let {
    title,
    items,
    mode = "single",
    selected = [],
    onSelection,
    clearable = true,
    disabledIds = [],
    disabledNote = "",
  }: {
    title: string;
    items: { id: string; label: string; note?: string }[];
    mode?: "single" | "multiple";
    selected: string[];
    onSelection: (ids: string[]) => void;
    clearable?: boolean;
    disabledIds?: string[];
    disabledNote?: string;
  } = $props();

  let expanded = $state(false);

  const labelOf = (id: string): string => items.find((i) => i.id === id)?.label ?? id;

  function pick(id: string) {
    if (disabledIds.includes(id)) return;
    const has = selected.includes(id);
    if (mode === "single") {
      if (has) {
        /* 参照实现 单选 + cancelable：再点已选项 = 清空选择 */
        if (clearable) onSelection([]);
      } else {
        onSelection([id]);
        expanded = false;
      }
    } else {
      onSelection(has ? selected.filter((s) => s !== id) : [...selected, id]);
    }
  }
</script>

<div class="filter-card" data-testid={`filter-${title}`}>
  <div class="fc-head-row">
    <button class="fc-head" aria-expanded={expanded} onclick={() => (expanded = !expanded)}>
      <span class="fc-title">{title}</span>
      <span class="fc-selected">
        {#if selected.length === 0}
          <span class="fc-none">无</span>
        {:else}
          {#each selected as s (s)}
            <span class="fc-tag">{labelOf(s)}</span>
          {/each}
        {/if}
      </span>
      <span class="fc-arrow" class:open={expanded}><Icon name="arrow-down" /></span>
    </button>
    {#if clearable && selected.length > 0}
      <button class="fc-clear" aria-label={`清除${title}筛选`} title={`清除${title}筛选`} onclick={() => onSelection([])}>
        <Icon name="x" />
      </button>
    {/if}
  </div>
  {#if expanded}
    <div class="fc-list">
      {#each items as it (it.id)}
        <button
          class="fc-item"
          class:sel={selected.includes(it.id)}
          class:disabled={disabledIds.includes(it.id)}
          disabled={disabledIds.includes(it.id)}
          title={disabledIds.includes(it.id) ? disabledNote || "暂不可用" : it.note ?? ""}
          onclick={() => pick(it.id)}
        >
          <span class="fc-box">{#if selected.includes(it.id)}<Icon name="check" />{/if}</span>
          <span class="fc-item-label">{it.label}</span>
          {#if disabledIds.includes(it.id)}
            <span class="fc-item-note">{disabledNote || "暂不可用"}</span>
          {/if}
        </button>
      {/each}
    </div>
  {/if}
</div>

<style>
  /* BaseFilterLayout：卡片容器（large 圆角 + 玻璃面板同款语言） */
  .filter-card {
    border: var(--border-w) solid var(--border-dim);
    border-radius: var(--r-md, 14px);
    background: var(--bg-panel);
    overflow: hidden;
  }
  .fc-head-row {
    display: flex;
    align-items: stretch;
  }
  .fc-head {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 10px 12px;
    background: transparent;
    border: none;
    cursor: pointer;
    text-align: left;
  }
  .fc-title {
    font-size: 13px;
    font-weight: 800;
    color: var(--text);
    white-space: nowrap;
    flex-shrink: 0;
  }
  .fc-selected {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    justify-content: flex-end;
  }
  .fc-none {
    font-size: 12px;
    color: var(--text-faint);
  }
  /* LittleTextLabel 同款：已选小胶囊 */
  .fc-tag {
    font-size: 11px;
    font-weight: 700;
    padding: 2px 8px;
    border-radius: var(--r-pill, 999px);
    background: var(--accent-dim, var(--bg-inset));
    color: var(--accent);
    white-space: nowrap;
  }
  .fc-arrow {
    display: inline-flex;
    color: var(--text-faint);
    transition: transform 0.18s ease;
    flex-shrink: 0;
  }
  .fc-arrow.open {
    transform: rotate(180deg);
  }
  .fc-clear {
    display: flex;
    align-items: center;
    padding: 0 10px;
    border: none;
    border-left: var(--border-w) solid var(--border-dim);
    background: transparent;
    color: var(--text-faint);
    cursor: pointer;
  }
  .fc-clear:hover {
    color: var(--err);
    background: var(--bg-hover);
  }
  /* 展开体：选项列表（AnimatedVisibility 同款语义，max 高度内滚动） */
  .fc-list {
    border-top: var(--border-w) solid var(--border-dim);
    max-height: 200px;
    overflow-y: auto;
    padding: 4px;
  }
  .fc-item {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    padding: 7px 8px;
    border: none;
    border-radius: var(--r-sm, 8px);
    background: transparent;
    color: var(--text);
    cursor: pointer;
    font-size: 13px;
    text-align: left;
  }
  .fc-item:hover {
    background: var(--bg-hover);
  }
  .fc-item.sel {
    background: var(--accent-dim, var(--bg-inset));
    font-weight: 700;
  }
  .fc-item.disabled {
    opacity: 0.45;
    cursor: not-allowed;
  }
  /* 单选/多选共用的勾选框（FilterListItem 同款选中态） */
  .fc-box {
    width: 16px;
    height: 16px;
    flex-shrink: 0;
    border-radius: 4px;
    border: var(--border-w) solid var(--border-strong);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    color: transparent;
  }
  .fc-item.sel .fc-box {
    background: var(--accent);
    border-color: var(--accent);
    color: var(--text-on-accent, #fff);
  }
  .fc-item-label {
    flex: 1;
    min-width: 0;
  }
  .fc-item-note {
    font-size: 10px;
    color: var(--warn);
    white-space: nowrap;
  }
</style>
