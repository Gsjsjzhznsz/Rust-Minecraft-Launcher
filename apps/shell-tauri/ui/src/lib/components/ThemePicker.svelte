<script lang="ts">
  import {
    CURATED_THEME_IDS,
    THEMES,
    setTheme,
    setThemeMode,
    setWallpaper,
    setWallpaperBlur,
    setWallpaperDim,
    themeState,
    toggleMotion,
    type ThemeMode,
  } from "../theme.svelte";
  import { toast } from "../store.svelte";
  import Icon from "./Icon.svelte";

  const curatedThemes = THEMES.filter((t) => CURATED_THEME_IDS.includes(t.id));
  const extraThemes = THEMES.filter((t) => !CURATED_THEME_IDS.includes(t.id));
  const extraGroups = [...new Set(extraThemes.map((t) => t.group))];

  let showExtraThemes = $state(!CURATED_THEME_IDS.includes(themeState.id));
  let wpInputEl = $state<HTMLInputElement | null>(null);

  const modeOptions: { id: ThemeMode; label: string }[] = [
    { id: "system", label: "跟随系统" },
    { id: "light", label: "浅色" },
    { id: "dark", label: "深色" },
  ];
  const activeTheme = () => THEMES.find((t) => t.id === themeState.id);

  function onPickWallpaper(e: Event) {
    const input = e.target as HTMLInputElement;
    const file = input.files?.[0];
    if (!file) return;
    if (file.size > 6 * 1024 * 1024) {
      toast("壁纸图片请小于 6 MB", "err");
      input.value = "";
      return;
    }
    const reader = new FileReader();
    reader.onload = () => {
      if (typeof reader.result === "string") {
        setWallpaper(reader.result);
        toast("已应用自定义壁纸", "ok");
      }
    };
    reader.readAsDataURL(file);
    input.value = "";
  }
</script>

<div class="tp-group">精选默认主题</div>
<div class="tp-grid">
  {#each curatedThemes as t (t.id)}
    <button
      class="tp-card"
      class:active={themeState.id === t.id}
      onclick={() => setTheme(t.id)}
      aria-pressed={themeState.id === t.id}
    >
      {#if themeState.id === t.id}
        <span class="badge badge-ok">使用中</span>
      {/if}
      <div class="tp-preview" data-theme={t.id}>
        <div class="tp-bar"><i></i><i></i><i></i></div>
        <div class="tp-title">Quartz</div>
        <div class="tp-line"></div>
        <div class="tp-line short"></div>
        <span class="tp-btn">启动</span>
      </div>
      <div class="tp-info">
        <span class="tp-name">{t.name}<span class="tp-en">{t.en}</span></span>
        <span class="tp-tagline">{t.tagline}</span>
        <span class="tp-tags">
          {#each t.tags as tag (tag)}
            <span class="tp-tag">{tag}</span>
          {/each}
        </span>
      </div>
    </button>
  {/each}
</div>

<div class="extra-toggle-row">
  <button
    class="btn btn-sm btn-ghost"
    onclick={() => (showExtraThemes = !showExtraThemes)}
    aria-expanded={showExtraThemes}
  >
    {showExtraThemes ? "收起扩展风格包" : `展开更多风格扩展包（+${extraThemes.length} 套）`}
  </button>
</div>

{#if showExtraThemes}
  {#each extraGroups as g (g)}
    <div class="tp-group">{g}</div>
    <div class="tp-grid">
      {#each extraThemes.filter((t) => t.group === g) as t (t.id)}
        <button
          class="tp-card"
          class:active={themeState.id === t.id}
          onclick={() => setTheme(t.id)}
          aria-pressed={themeState.id === t.id}
        >
          {#if themeState.id === t.id}
            <span class="badge badge-ok">使用中</span>
          {/if}
          <div class="tp-preview" data-theme={t.id}>
            <div class="tp-bar"><i></i><i></i><i></i></div>
            <div class="tp-title">Quartz</div>
            <div class="tp-line"></div>
            <div class="tp-line short"></div>
            <span class="tp-btn">启动</span>
          </div>
          <div class="tp-info">
            <span class="tp-name">{t.name}<span class="tp-en">{t.en}</span></span>
            <span class="tp-tagline">{t.tagline}</span>
            <span class="tp-tags">
              {#each t.tags as tag (tag)}
                <span class="tp-tag">{tag}</span>
              {/each}
            </span>
          </div>
        </button>
      {/each}
    </div>
  {/each}
{/if}

{#if activeTheme()?.dualMode}
  <div class="mode-row" data-mode-row>
    <span class="mode-label">深色模式</span>
    <div class="mode-chips" role="group" aria-label="深色模式">
      {#each modeOptions as m (m.id)}
        <button
          class="chip"
          class:active={themeState.mode === m.id}
          data-mode-opt={m.id}
          onclick={() => setThemeMode(m.id)}
          aria-pressed={themeState.mode === m.id}
        >{m.label}</button>
      {/each}
    </div>
  </div>
{/if}

<div class="wp-section">
  <div class="wp-head">
    <span class="mode-label">自定义壁纸</span>
    <div class="wp-actions">
      <input
        bind:this={wpInputEl}
        type="file"
        accept="image/png,image/jpeg,image/webp"
        style="display:none"
        onchange={onPickWallpaper}
      />
      <button class="btn btn-sm btn-primary" onclick={() => wpInputEl?.click()}>
        {themeState.wallpaper ? "更换壁纸" : "导入本地图片"}
      </button>
      {#if themeState.wallpaper}
        <button
          class="btn btn-sm btn-danger"
          onclick={() => {
            setWallpaper(null);
            toast("已恢复主题默认背景", "ok");
          }}
        >
          清除壁纸
        </button>
      {/if}
    </div>
  </div>
  {#if themeState.wallpaper}
    <div class="wp-sliders">
      <label class="wp-slider-row">
        <span>背景模糊：{themeState.wallpaperBlur}px</span>
        <input
          type="range"
          min="0"
          max="24"
          step="1"
          value={themeState.wallpaperBlur}
          oninput={(e) => setWallpaperBlur(Number((e.target as HTMLInputElement).value))}
        />
      </label>
      <label class="wp-slider-row">
        <span>暗角遮罩：{themeState.wallpaperDim}%</span>
        <input
          type="range"
          min="0"
          max="80"
          step="5"
          value={themeState.wallpaperDim}
          oninput={(e) => setWallpaperDim(Number((e.target as HTMLInputElement).value))}
        />
      </label>
    </div>
  {/if}
</div>

<div class="motion-row">
  <button
    class="motion-switch"
    class:on={themeState.motion}
    onclick={toggleMotion}
    aria-pressed={themeState.motion}
  >
    <span class="knob"></span>
    <span>{themeState.motion ? "动效已启用" : "动效已减少"}</span>
  </button>
  <button class="btn btn-sm" onclick={() => toast("即时反馈 · ease-out", "ok")}>
    <Icon name="play" />
    体验反馈动效
  </button>
</div>

<style>
  .extra-toggle-row {
    margin: 12px 0 6px;
  }
  .mode-row {
    display: flex;
    align-items: center;
    gap: 12px;
    flex-wrap: wrap;
    margin-top: 12px;
  }
  .mode-label {
    font-size: 13px;
    font-weight: 600;
    color: var(--text-dim);
  }
  .mode-chips {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
  }
  .wp-section {
    margin-top: 14px;
    padding-top: 12px;
    border-top: 1px solid var(--border);
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .wp-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    flex-wrap: wrap;
  }
  .wp-actions {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
  }
  .wp-sliders {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(180px, 1fr));
    gap: 12px;
  }
  .wp-slider-row {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 12.5px;
    color: var(--text-dim);
  }
</style>
