<!-- 极简描边装饰层：纯细线 SVG，零动画循环、pointer-events:none，自动跟随主题 currentColor -->
<script lang="ts">
  import Icon from "./Icon.svelte";

  let {
    variant = "watermark",
    icon = "quartz",
  }: {
    variant?: "watermark" | "corners" | "divider" | "backdrop-geo";
    icon?: string;
  } = $props();
</script>

{#if variant === "watermark"}
  <span class="stroke-wm" aria-hidden="true">
    <Icon name={icon} strokeWidth={1.1} />
  </span>
{:else if variant === "corners"}
  <span class="stroke-corners" aria-hidden="true">
    <svg class="sc-tl" viewBox="0 0 14 14"><path d="M1 10V2a1 1 0 0 1 1-1h8" /></svg>
    <svg class="sc-br" viewBox="0 0 14 14"><path d="M13 4v8a1 1 0 0 1-1 1H4" /></svg>
  </span>
{:else if variant === "divider"}
  <div class="stroke-divider" aria-hidden="true">
    <span class="sd-line"></span>
    <svg class="sd-gem" viewBox="0 0 16 16"><path d="M8 2 14 8 8 14 2 8Z" /></svg>
    <span class="sd-line"></span>
  </div>
{:else if variant === "backdrop-geo"}
  <svg class="backdrop-stroke-geo" viewBox="0 0 1200 760" preserveAspectRatio="xMidYMid slice" aria-hidden="true">
    <!-- 右上：极简等轴测立方体线框 -->
    <g transform="translate(970 72)" stroke="currentColor" fill="none" stroke-width="1">
      <path d="M72 8 136 44v72l-64 36-64-36V44z" />
      <path d="M72 80 136 44M72 80v72M72 80 8 44" stroke-dasharray="3 4" />
      <circle cx="72" cy="8" r="2.2" />
      <circle cx="136" cy="44" r="2.2" />
      <circle cx="8" cy="44" r="2.2" />
    </g>
    <!-- 左下：极简石英棱镜线框 -->
    <g transform="translate(62 520)" stroke="currentColor" fill="none" stroke-width="1">
      <path d="M56 6 104 52 56 138 8 52Z" />
      <path d="M8 52h96M56 6 36 52l20 86 20-86Z" stroke-dasharray="2.5 4" />
    </g>
    <!-- 中右：极简细线圆弧与十字定位标 -->
    <g transform="translate(760 490)" stroke="currentColor" fill="none" stroke-width="0.9">
      <circle cx="120" cy="120" r="96" stroke-dasharray="5 7" />
      <circle cx="120" cy="120" r="54" />
      <path d="M120 12v14M120 214v14M12 120h14M214 120h14" />
      <path d="M120 112v16M112 120h16" />
    </g>
    <!-- 左上：极简定位十字点 -->
    <g stroke="currentColor" fill="none" stroke-width="1">
      <path d="M150 114v10M145 119h10" />
      <path d="M380 86v8M376 90h8" />
      <path d="M620 640v10M615 645h10" />
      <rect x="242" y="218" width="10" height="10" rx="2" transform="rotate(45 247 223)" />
      <rect x="860" y="302" width="12" height="12" rx="2" transform="rotate(45 866 308)" />
    </g>
  </svg>
{/if}

<style>
  .stroke-wm {
    position: absolute;
    right: -6px;
    bottom: -10px;
    width: 84px;
    height: 84px;
    color: var(--text);
    opacity: 0.065;
    pointer-events: none;
    user-select: none;
    transition:
      opacity var(--motion-fast) var(--ease-out),
      transform var(--motion-fast) var(--ease-out);
  }
  .stroke-wm :global(.icon) {
    width: 100%;
    height: 100%;
  }
  :global(.card-decorated:hover) .stroke-wm {
    opacity: 0.115;
    transform: translate(-2px, -2px) scale(1.03);
  }

  .stroke-corners {
    position: absolute;
    inset: 8px;
    pointer-events: none;
    user-select: none;
    color: var(--accent);
    opacity: 0.28;
  }
  .stroke-corners svg {
    position: absolute;
    width: 13px;
    height: 13px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.3;
    stroke-linecap: round;
  }
  .sc-tl { top: 0; left: 0; }
  .sc-br { bottom: 0; right: 0; }

  .stroke-divider {
    display: flex;
    align-items: center;
    gap: 10px;
    margin: 10px 0;
    color: var(--border-strong);
    opacity: 0.65;
    pointer-events: none;
  }
  .sd-line {
    flex: 1;
    height: 1px;
    background: linear-gradient(90deg, transparent, currentColor, transparent);
  }
  .sd-gem {
    width: 10px;
    height: 10px;
    fill: none;
    stroke: var(--accent);
    stroke-width: 1.5;
    opacity: 0.7;
  }

  .backdrop-stroke-geo {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    color: var(--text);
    opacity: 0.055;
    pointer-events: none;
  }
</style>
