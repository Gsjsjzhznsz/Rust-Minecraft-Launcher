<!-- 背景层：每主题的装饰在 themes.css 中以 CSS 定义，支持自定义壁纸 + 模糊与暗角遮罩。 -->
<script lang="ts">
  import StrokeDecor from "./StrokeDecor.svelte";
  import { themeState } from "../theme.svelte";
</script>

<div class="backdrop" aria-hidden="true">
  {#if themeState.wallpaper}
    <div
      class="custom-wp-img"
      style="background-image:url({themeState.wallpaper});filter:blur({themeState.wallpaperBlur}px);transform:scale({1 + themeState.wallpaperBlur * 0.005})"
    ></div>
    <div
      class="custom-wp-dim"
      style="background:rgba(0,0,0,{themeState.wallpaperDim / 100})"
    ></div>
  {/if}
  <StrokeDecor variant="backdrop-geo" />
</div>

<style>
  .custom-wp-img,
  .custom-wp-dim {
    position: fixed;
    inset: 0;
    pointer-events: none;
  }
  .custom-wp-img {
    background-size: cover;
    background-position: center;
    background-repeat: no-repeat;
    z-index: 0;
  }
  .custom-wp-dim {
    z-index: 1;
  }
</style>
