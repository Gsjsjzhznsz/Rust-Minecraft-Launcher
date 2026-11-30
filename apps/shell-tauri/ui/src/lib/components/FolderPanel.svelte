<script lang="ts">
  import { fade } from "svelte/transition";
  import Icon from "./Icon.svelte";
  import { closeFolderPanel, envState, folderState, toast } from "../store.svelte";

  /* 顶栏文件夹快捷面板（参照实现 TopBar 文件夹图标同位）：
     打开游戏目录的常用子目录清单（参照实现 版本概览「快捷操作」同款列表：
     版本 / 存档 / 资源包 / 光影包 / 模组 / 屏幕截图 / 日志 / 崩溃报告）。
     点击 = 复制完整路径（文件管理器完整界面为原生层后续接入项）。 */
  const folders: { name: string; sub: string; icon: string }[] = [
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

  function fullPath(sub: string) {
    const base = String(envState.gameDir ?? "");
    if (!base || base === "读取中…" || base.startsWith("获取失败")) return base || "…";
    return sub ? `${base.replace(/\/+$/, "")}/${sub}` : base;
  }

  async function copyPath(sub: string) {
    const path = fullPath(sub);
    try {
      await navigator.clipboard.writeText(path);
      toast(`已复制：${path}`, "ok");
    } catch {
      toast(path);
    }
  }
</script>

{#if folderState.open}
  <button class="folder-scrim" aria-label="关闭文件夹面板" onclick={closeFolderPanel}></button>
  <div class="folder-panel" transition:fade={{ duration: 140 }} role="menu">
    <div class="folder-head">
      <Icon name="folder" />
      <span class="folder-title">游戏目录</span>
      <span class="title-spacer"></span>
      <button class="btn btn-sm btn-ghost" onclick={closeFolderPanel}>关闭</button>
    </div>
    <div class="folder-path-line">{fullPath("")}</div>
    <div class="folder-list">
      {#each folders as f (f.name)}
        <button class="folder-item" onclick={() => copyPath(f.sub)}>
          <Icon name={f.icon} />
          <span class="folder-name">{f.name}</span>
          <span class="folder-hint">复制路径</span>
        </button>
      {/each}
    </div>
    <p class="folder-note">完整文件管理器为原生层接入项，当前提供快捷目录入口。</p>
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
    width: min(360px, 82%);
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
  }
  .folder-item:hover { background: var(--bg-hover); color: var(--text); border-color: var(--border-dim); }
  .folder-item :global(.icon) { width: 18px; height: 18px; flex: none; }
  .folder-name { font-size: 13px; font-weight: 600; white-space: nowrap; }
  .folder-hint {
    margin-left: auto;
    font-size: 10.5px;
    color: var(--text-faint);
    white-space: nowrap;
  }
  .folder-note { font-size: 11px; color: var(--text-faint); line-height: 1.4; }
</style>
