<script lang="ts">
  import { fade } from "svelte/transition";
  import Icon from "../components/Icon.svelte";
  import {
    copyLogTail,
    uploadLogTail,
    logUpload,
    viewLogTail,
    settingsState,
    refreshLogList,
  } from "../store.svelte";
  import { bytes } from "../format";

  /* 日志查看页（ZL2 LogViewScreen 1:1 操作架构）：
     日志列表 → 查看 / 复制 / 上传 mclo.gs 生成分享链接 / 刷新。 */
  let logSelect = $state("");
</script>

<section class="page">
  <div class="page-head rise" style="--i:0">
    <h2>日志查看</h2>
    <p class="page-sub">启动日志浏览 / 上传分享（ZalithLauncher2 LogViewScreen 同款操作）</p>
  </div>

  <div class="card panel rise" style="--i:1">
    <div class="card-title-row">
      <Icon name="file" />
      <h3>启动日志</h3>
      <span class="badge badge-dim">{settingsState.logs.length} 个文件</span>
      <span class="title-spacer"></span>
      <button class="btn btn-sm btn-ghost" onclick={refreshLogList}>刷新</button>
    </div>
    <div class="kv" style="gap:8px">
      <select bind:value={logSelect}>
        {#if settingsState.logs.length === 0}
          <option value="">暂无日志（先启动一次游戏）</option>
        {:else}
          {#each settingsState.logs as l (l.name)}
            <option value={l.name}>{l.name}（{bytes(l.size)}，{new Date(l.modifiedMs).toLocaleString()}）</option>
          {/each}
        {/if}
      </select>
      <div style="display:flex;gap:8px;margin-top:6px;flex-wrap:wrap">
        <button class="btn btn-sm btn-primary" onclick={() => viewLogTail(logSelect)}>查看尾部</button>
        <button class="btn btn-sm btn-ghost" onclick={() => copyLogTail(logSelect)}>复制</button>
        <button class="btn btn-sm btn-ghost" disabled={logUpload.busy} onclick={() => uploadLogTail(logSelect)}>
          {logUpload.busy ? "上传中…" : "上传 mclo.gs"}
        </button>
      </div>
    </div>
    {#if logUpload.url}
      <div class="alert alert-ok" transition:fade>
        分享链接（已复制到剪贴板）：<a href={logUpload.url} target="_blank" rel="noreferrer" style="word-break:break-all">{logUpload.url}</a>
      </div>
    {/if}
    {#if logUpload.error}
      <div class="alert alert-error" transition:fade>{logUpload.error}</div>
    {/if}
    {#if settingsState.logText !== null}
      <pre class="tree" style="max-height:300px;overflow:auto">{settingsState.logText}</pre>
    {/if}
  </div>

  <div class="card panel rise" style="--i:2">
    <div class="card-title-row">
      <Icon name="console" />
      <h3>排障指引</h3>
    </div>
    <p class="page-sub">
      游戏崩溃时：① 选择 latest.log 查看尾部 ② 上传 mclo.gs 得到分享链接
      ③ 把链接与退出码一起发给开发者。异常退出（非 0）的崩溃证据（hs_err / logcat
      摘录）已由启动器自动落盘并附在退出详情里。
    </p>
  </div>
</section>
