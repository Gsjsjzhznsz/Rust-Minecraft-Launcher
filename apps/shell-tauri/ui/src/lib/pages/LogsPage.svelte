<script lang="ts">
  import { fade } from "svelte/transition";
  import Icon from "../components/Icon.svelte";
  import ProgressCard from "../components/ProgressCard.svelte";
  import {
    copyLogTail,
    uploadLogTail,
    logUpload,
    viewLogTail,
    settingsState,
    refreshLogList,
    launchState,
    rtState,
    stopGame,
    clearConsole,
    copyExitDetail,
    openDiagnostics,
  } from "../store.svelte";
  import { bytes } from "../format";
  import { invoke } from "@tauri-apps/api/core";
  import CrashPanel from "../components/CrashPanel.svelte";

  /* 日志查看页（参照实现 LogViewScreen 1:1 操作架构）：
     日志列表 → 查看 / 复制 / 上传 mclo.gs 生成分享链接 / 刷新；
     「启动控制台」为 参照实现 GameScreen 日志（游戏内日志球）的演示态等价物：
     网页端无游戏窗口，实时输出在此展示。 */
  let logSelect = $state("");

  /* v0.2.69：Rust 26.3 原生引擎状态卡（用户实锤：日志页只有游戏 JVM 日志，
     启动器自身/原生引擎的错误无处可查）——Sunrise 原生（sunrise_native_state）
     与 Rust MC 原生（rustmc_status.engine）两路状态 + 引擎错误全文直接
     可见；进页拉一次 + 手动刷新。 */
  let rustEngine = $state<{ state: string; secs: number; error: string | null } | null>(null);
  let rustMcEngine = $state<{ state: string; secs: number; error: string | null } | null>(null);
  let rustBusy = $state(false);

  async function refreshRustEngines() {
    rustBusy = true;
    try {
      rustEngine = (await invoke("sunrise_native_state")) as typeof rustEngine;
    } catch (e) {
      rustEngine = { state: "unknown", secs: 0, error: String(e) };
    }
    try {
      const s = (await invoke("rustmc_status")) as { engine: typeof rustMcEngine };
      rustMcEngine = s.engine;
    } catch (e) {
      rustMcEngine = { state: "unknown", secs: 0, error: String(e) };
    }
    rustBusy = false;
  }

  /* v0.2.72：日志链自诊断（「没有日志」从此可判）—— 主目录/兑底目录/
     实际成功写入目录/失败计数/最近错误。写入目标不可写（看 lastError）
     还是读取端目录漂移（看 lastOkDir）一目了然。 */
  let logDiag = $state<{
    primary_dir: string;
    fallback_dirs: string[];
    last_ok_dir: string | null;
    write_fails: number;
    last_error: string | null;
  } | null>(null);

  async function refreshLogDiag() {
    try {
      logDiag = await invoke("log_diagnostics");
    } catch (e) {
      logDiag = null;
    }
  }

  $effect(() => {
    void refreshRustEngines();
    // v0.2.72：进页自动拉日志列表 + 自诊断（此前只手动刷新，用户看到的
    // 「暂无日志」可能是陈旧列表）。
    void refreshLogList();
    void refreshLogDiag();
  });

  const consoleBox: { box: HTMLDivElement | null } = { box: null };
  $effect(() => {
    if (consoleBox.box) consoleBox.box.scrollTop = consoleBox.box.scrollHeight;
  });
</script>

<section class="page">
  <div class="page-head rise" style="--i:0">
    <h2>日志查看</h2>
    <p class="page-sub">日志文件浏览 / 实时输出 / 上传分享（参照启动器 LogViewScreen 同款操作）</p>
  </div>

  <!-- v0.2.69：Rust 26.3 原生引擎状态（启动器自身链路错误直达） -->
  <div class="card panel rise" style="--i:1">
    <div class="card-title-row">
      <Icon name="console" />
      <h3>Rust 26.3 原生引擎状态</h3>
      <span class="title-spacer"></span>
      <button class="btn btn-sm btn-ghost" disabled={rustBusy} onclick={refreshRustEngines}>刷新</button>
    </div>
    <div class="kv" style="gap:6px">
      <div>
        <b>Sunrise 26.3（安卓原生）</b>
        <span class="badge badge-{rustEngine && rustEngine.state === 'running' ? 'ok' : 'dim'}">{rustEngine?.state ?? "未知"}</span>
        {#if rustEngine && rustEngine.secs > 0}<span class="badge badge-dim">{Math.round(rustEngine.secs)}s</span>{/if}
      </div>
      <div>
        <b>Rust MC（安卓原生）</b>
        <span class="badge badge-{rustMcEngine && rustMcEngine.state === 'running' ? 'ok' : 'dim'}">{rustMcEngine?.state ?? "未知"}</span>
        {#if rustMcEngine && rustMcEngine.secs > 0}<span class="badge badge-dim">{Math.round(rustMcEngine.secs)}s</span>{/if}
      </div>
      {#if rustEngine?.error}
        <pre class="tree" style="max-height:140px;overflow:auto">Sunrise 引擎错误：{rustEngine.error}</pre>
      {/if}
      {#if rustMcEngine?.error}
        <pre class="tree" style="max-height:140px;overflow:auto">Rust MC 引擎错误：{rustMcEngine.error}</pre>
      {/if}
      {#if !rustEngine?.error && !rustMcEngine?.error && rustEngine?.state === "stopped" && rustMcEngine?.state === "stopped"}
        <p class="page-sub">两路原生引擎均未运行。启动失败时的错误详情会出现在这里与上方「启动控制台」。</p>
      {/if}
    </div>
  </div>

  <!-- v0.2.72：日志链自诊断（「没有日志」从此可判） -->
  <div class="card panel rise" style="--i:1">
    <div class="card-title-row">
      <Icon name="file" />
      <h3>日志链自诊断</h3>
      <span class="title-spacer"></span>
      <button class="btn btn-sm btn-ghost" onclick={refreshLogDiag}>刷新</button>
    </div>
    <div class="kv" style="gap:6px">
      <div><b>主日志目录</b><span class="page-sub" style="word-break:break-all">{logDiag?.primary_dir ?? "…"}</span></div>
      {#if logDiag?.fallback_dirs?.length}
        <div><b>兑底目录</b><span class="page-sub" style="word-break:break-all">{logDiag.fallback_dirs.join("；")}</span></div>
      {/if}
      <div>
        <b>写入状态</b>
        {#if logDiag === null}
          <span class="badge badge-dim">未知</span>
        {:else if logDiag.write_fails === 0}
          <span class="badge badge-ok">正常（已写入 {logDiag.last_ok_dir ?? "主目录"}）</span>
        {:else}
          <span class="badge badge-err">失败 {logDiag.write_fails} 次</span>
        {/if}
      </div>
      {#if logDiag?.last_error}
        <pre class="tree" style="max-height:140px;overflow:auto">最近写入错误：{logDiag.last_error}</pre>
      {/if}
      <p class="page-sub">若列表为空且写入正常：当前目录确实无日志（新装设备首次启动前）；若写入失败：上方错误已写明目录与原因。</p>
    </div>
  </div>

  <!-- 启动控制台（实时输出） -->
  <div class="card panel rise" style="--i:2">
    <div class="card-title-row">
      <Icon name="console" />
      <h3>启动控制台</h3>
      <span class="badge badge-{launchState.badgeCls}">{launchState.badgeText}</span>
      <span class="title-spacer"></span>
      {#if launchState.stopVisible}
        <button class="btn btn-sm btn-danger" onclick={stopGame}>停止游戏</button>
      {/if}
      <!-- v0.2.42：启动诊断入口（开机不再自动弹横幅，用户裁定） -->
      <button class="btn btn-sm btn-ghost" onclick={openDiagnostics}>启动诊断</button>
      <button class="btn btn-sm btn-ghost" onclick={clearConsole}>清屏</button>
    </div>
    <div class="console-box" bind:this={consoleBox.box}>
      {#each launchState.lines as l}
        <div class="console-line {l.source === 'stderr' ? 'err' : l.source === 'quartz' ? 'sys' : l.source === 'dim' ? 'dim' : ''}">{l.line}</div>
      {/each}
    </div>
    {#if launchState.exitText !== null}
      <div class="exit-detail" transition:fade>
        <div class="exit-detail-head">
          <span class="exit-detail-title">游戏退出详情（含日志尾部）</span>
          <button class="btn btn-sm btn-ghost" onclick={copyExitDetail}>复制</button>
          <button class="btn btn-sm btn-ghost" onclick={() => (launchState.exitText = null)}>关闭</button>
        </div>
        <pre class="exit-detail-text">{launchState.exitText}</pre>
      </div>
    {/if}
    <ProgressCard
      title="Java 运行时"
      stage={rtState.stage}
      percent={rtState.percent}
      current={rtState.current}
      total={rtState.total}
      file={rtState.file}
      visible={rtState.visible}
      status={null}
    />
  </div>

  <!-- v0.2.41 崩溃分析（退出即分析：规则库/栈摘要/时间线，crash://report 直达） -->
  <div class="card panel rise" style="--i:2">
    <CrashPanel />
  </div>

  <div class="card panel rise" style="--i:3">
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
          <option value="">暂无日志（App 启动即写入 launcher-*.log；游戏日志需启动一次游戏）</option>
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

  <div class="card panel rise" style="--i:4">
    <div class="card-title-row">
      <Icon name="console" />
      <h3>排障指引</h3>
    </div>
    <p class="page-sub">
      游戏崩溃时：① 选择 launch-*.log 查看尾部 ② 上传 mclo.gs 得到分享链接
      ③ 把链接与退出码一起发给开发者。异常退出（非 0）的崩溃证据（hs_err / logcat
      摘录）已由启动器自动落盘并附在退出详情里。
    </p>
    <p class="page-sub">
      <b>启动器事件日志（launcher-*.log）</b>：App 每次启动都会写入 —— 启动器版本、
      存储根与模式、页面切换、登录、下载/导入任务、引擎启停与错误全链。黑屏或
      启动失败时重启 App 进本页，选最新的 launcher-*.log 点「查看尾部」即可看到根因，
      无需连接电脑抓 logcat。
    </p>
    <p class="page-sub">
      <b>启动闪退（app 直接退出）时</b>：闪退日志仍已落盘 —— 重开本 App 进「日志查看」页，
      列表里最新的 launch-*.log 即闪退现场（含 dyld / JLI 报错），点「查看尾部」或直接
      「上传 mclo.gs」即可。也可用系统「文件」App：我的 iPhone/iPad（Quartz）→
      quartz-game → logs → launch-*.log。
    </p>
  </div>
</section>
