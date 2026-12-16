<!-- 背景层：每主题的装饰在 themes.css 中以 CSS 定义（瑞士网格 / 终端扫描线 /
     Fluent 云母 / 像素方格），叠加极简描边几何线框，无动画循环、不阻塞交互。 -->
<script lang="ts">
  import StrokeDecor from "./StrokeDecor.svelte";
</script>

<div class="backdrop" aria-hidden="true">
  <StrokeDecor variant="backdrop-geo" />
</div>
