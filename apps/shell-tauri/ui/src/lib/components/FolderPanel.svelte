<script lang="ts">
  import { fade, fly } from "svelte/transition";
  import { cubicOut } from "svelte/easing";
  import Icon from "./Icon.svelte";
  import { closeFolderPanel, envState, folderState, toast } from "../store.svelte";
  import { motionMs } from "../motion";

  let scope = $state<"java" | "sunrise">("java");

  const javaFolders: { name: string; sub: string; icon: string }[] = [
    { name: "游戏目录", sub: "", icon: "folder" },
    { name: "版本", sub: "versions", icon: "grid" },
    { name: "存档", sub: "saves", icon: "file" },
    { name: "资源包", sub: "resourcepacks", icon: "layers" },
    { name: "光影包", sub: "shaderpacks", icon: "cube" },
    { name: "模组", sub: "mods", icon: "grid" },
    { name: "屏幕截图", sub: "screenshots", icon: "note" },
    { name: "日志", sub: "logs", icon: "console" },
    { name: "崩溃报告", sub: "crash-reports", icon: "note" },
  ];

  const sunriseFolders: { name: string; sub: string; icon: string }[] = [
    { name: "Sunrise 目录", sub: "game", icon: "folder" },
    { name: "模组", sub: "game/mods", icon: "grid" },
    { name: "资源包", sub: "game/resourcepacks", icon: "layers" },
    { name: "光影包", sub: "game/shaderpacks", icon: "cube" },
    { name: "存档", sub: "game/saves", icon: "file" },
    { name: "屏幕截图", sub: "game/screenshots", icon: "note" },
    { name: "修补产物", sub: "resources", icon: "cpu" },
    { name: "图形配置", sub: "game/sunrise-graphics.txt", icon: "settings" },
  ];

  const folders = $derived(scope === "sunrise" ? sunriseFolders : javaFolders);

  let copiedName = $state<string | null>(null);
  let copiedTimer: number | undefined;

  function scopeRoot() {
    const raw = String(envState.gameDir ?? "");
    if (!raw || raw === "读取中…" || raw.startsWith("获取失败")) return raw || "…";
    const clean = raw.replace(/\/+$/, "");
    if (scope === "java") return clean;
    if (clean.endsWith("/.minecraft")) return `${clean.slice(0, -11)}/sunrise`;
    return `${clean}/sunrise`;
  }

  function fullPath(sub: string) {
    const base = scopeRoot();
    if (!base || base === "…" || base === "读取中…" || base.startsWith("获取失败")) return base;
    return sub ? `${base}/${sub}` : base;
  }

  async function copyPath(name: string, sub: string) {
    const path = fullPath(sub);
    try {
      await navigator.clipboard.writeText(path);
      copiedName = name;
      window.clearTimeout(copiedTimer);
      copiedTimer = window.setTimeout(() => {
        copiedName = null;
      }, 1500);
      toast(`已复制：${path}`, "ok");
    } catch {
      toast(path);
    }
  }
</script>

{#if folderState.open}
  <button
    class="folder-scrim"
    aria-label="关闭文件夹面板"
    transition:fade={{ duration: motionMs(140) }}
    onclick={closeFolderPanel}
  ></button>
  <div
    class="folder-panel"
    transition:fly={{ y: -10, duration: motionMs(190), easing: cubicOut }}
    role="menu"
  >
    <div class="folder-head">
      <Icon name="folder" />
      <span class="folder-title">游戏目录</span>
      <span class="title-spacer"></span>
      <button class="btn btn-sm btn-ghost" onclick={closeFolderPanel}>关闭</button>
    </div>
    <div class="chip-row">
      <button class="chip" class:active={scope === "java"} onclick={() => (scope = "java")}>Java 版</button>
      <button class="chip" class:active={scope === "sunrise"} onclick={() => (scope = "sunrise")}>Rust 26.3 (Sunrise)</button>
    </div>
    <div class="folder-path-line">{fullPath(scope === "sunrise" ? "game" : "")}</div>
    <div class="folder-list">
      {#each folders as f (f.name)}
        <button
          class="folder-item"
          class:copied={copiedName === f.name}
          onclick={() => copyPath(f.name, f.sub)}
        >
          <Icon name={f.icon} />
          <span class="folder-name">{f.name}</span>
          <span class="folder-hint">{copiedName === f.name ? "已复制 ✓" : "复制路径"}</span>
        </button>
      {/each}
    </div>
    <p class="folder-note">点击任意子目录可直接复制完整路径。</p>
  </div>
{/if}

<style>
  .folder-scrim {
    position: absolute;
    inset: 0;
    background: transparent;
    border: 0;
    z-index: 58;
    cursor: default;
  }
  .folder-panel {
    position: absolute;
    top: 8px;
    right: 8px;
    width: min(360px, 86%);
    max-height: calc(100% - 16px);
    overflow-y: auto;
    z-index: 59;
    padding: 12px;
    display: flex;
    flex-direction: column;
    gap: 10px;
    background: var(--bg-panel-2);
    backdrop-filter: var(--panel-blur, none);
    -webkit-backdrop-filter: var(--panel-blur, none);
    box-shadow: var(--shadow-pop);
    border: var(--border-w) solid var(--border);
    border-radius: var(--r-lg, 16px);
  }
  .folder-head {
    display: flex;
    align-items: center;
    gap: 8px;
    font-weight: 700;
  }
  .folder-title { font-size: 14px; }
  .folder-path-line {
    font-family: var(--font-mono);
    font-size: 11.5px;
    color: var(--text-faint);
    background: var(--bg-inset);
    border-radius: var(--r-sm, 8px);
    padding: 6px 10px;
    word-break: break-all;
  }
  .folder-list {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 6px;
  }
  .folder-item {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 10px;
    border-radius: var(--r-sm, 8px);
    border: var(--border-w) solid transparent;
    background: transparent;
    color: var(--text-dim);
    cursor: pointer;
    min-width: 0;
    transition:
      background-color var(--motion-fast) var(--ease-out),
      border-color var(--motion-fast) var(--ease-out),
      color var(--motion-fast) var(--ease-out),
      transform var(--motion-fast) var(--ease-out);
  }
  .folder-item:hover { background: var(--bg-hover); color: var(--text); border-color: var(--border-dim); }
  .folder-item:active { transform: scale(0.97); }
  .folder-item.copied {
    background: var(--ok-dim);
    border-color: var(--ok);
    color: var(--ok);
  }
  .folder-item :global(.icon) { width: 18px; height: 18px; flex: none; }
  .folder-name { font-size: 13px; font-weight: 600; white-space: nowrap; }
  .folder-hint {
    margin-left: auto;
    font-size: 10.5px;
    color: var(--text-faint);
    white-space: nowrap;
  }
  .folder-item.copied .folder-hint { color: var(--ok); font-weight: 700; }
  .folder-note { font-size: 11px; color: var(--text-faint); line-height: 1.4; }
</style>
