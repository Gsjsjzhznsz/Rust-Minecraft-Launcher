<script lang="ts">
  /* v0.2.68 重做：Rust 26.3 一键启动页（单按钮）。
     用户裁定（2026-12-08）：「rust能不能就只有一个按钮，就是启动rust 26.3。
     没有其他的东西，一键配置完成」；并批评此前方案「完全没有看过其他移动端
     的启动器，纯靠猜」——本轮改为对齐真实启动器的实证做法：
     - PojavLauncher iOS（PojavLauncherTeam/PojavLauncher_iOS，主界面即一个
       "Play" 按钮，LauncherNavigationController.m:80-90/287-299：点击后静默
       完成账号校验 → 资源下载 → JIT → 启动 JVM，全程无其它按钮）；
     - FCL/ZL2/Pojav 安卓编排（docs/OTHER-LAUNCHERS-SCAN.md + 三仓库源码
       复核）：「缺了就补」的幂等自愈链 —— 已就绪项 sha1 校验直接跳过；
     - NCLR（NativeCraftLauncherRust/NCLR）：Horizon/sunrise 系 Rust 引擎
       在 iOS/安卓原生运行的先例（staticlib + C ABI + 设备端 exporter）。
     页面 = 一个按钮 + 进度行 + 状态行，仅此三样：
     - 一键配置：sunrise_one_click（后端既有编排：①资产全量下载幂等续传；
       ②已修补直接完成；③CI 预构建修补产物免 JDK 导入；④回退设备端修补
       自动补装 JDK），进度经 sunrise://progress 事件呈现；
     - 启动：iOS = 进程内 embed 桥（sunrise_embed_launch，CAMetalLayer +
       引擎线程）；安卓 = NativeActivity（sunrise_native_launch，crates/
       sunrise-native cdylib，链路与 librustmc.so 同构）；桌面 = 独立进程
       sunrise_launch；
     - 停止：运行中同一按钮变「停止」（iOS embed_stop / 安卓 finishInstance /
       桌面引擎窗口自带关闭）。 */

  import { invoke } from "@tauri-apps/api/core";
  import { envState, setSubTitle, toast, appendLog } from "../store.svelte";

  type EngineStateT = { state: string; secs: number; error: string | null };

  /* v0.2.69：启动/停止/失败全链写入日志页控制台（launchState.lines）——
     真机实锤：JNI 错误只在页面状态行一闪而过，用户切到「日志查看」页
     看到的仍是游戏 JVM 日志，启动器自身的错误完全无处可查。 */
  function rustLog(source: string, line: string) {
    appendLog(source, `[Rust 26.3] ${line}`);
    // v0.2.77：同步落盘 launcher-YYYYMMDD.log —— appendLog 只是内存控制台，
    // 重启即丢；「一键配置失败 / 引擎启动失败」此前在日志页完全无据可查
    // （实锤：12/5 后用户日志零新增，Rust 尝试全部消失）。失败静默：
    // 日志不能拖垮启动链路，UI 状态卡仍是主诊断通道。
    void invoke("log_event", { cat: "RUST", msg: `[Rust 26.3] ${line}` }).catch(() => {});
  }

  /* ---- 运行平台判定：优先消费后端 app_meta.os（Rust std::env::consts::OS），
     兜底 UA + iPadOS 13+ 桌面模式 UA（Macintosh + maxTouchPoints > 1），
     避免 iPad WKWebView 报 MacIntel 被误判为桌面独立进程。 ---- */
  const uaPlatform = typeof navigator !== "undefined" ? navigator.userAgent : "";
  const isIpadDesktopUa =
    typeof navigator !== "undefined" &&
    navigator.platform === "MacIntel" &&
    (navigator.maxTouchPoints ?? 0) > 1;
  const isAndroid = $derived(
    envState.meta?.os === "android" || /android/i.test(uaPlatform),
  );
  const isIos = $derived(
    envState.meta?.os === "ios" ||
      /iphone|ipad|ipod|ios/i.test(uaPlatform) ||
      isIpadDesktopUa,
  );
  const isMobile = $derived(isAndroid || isIos);

  /* ---- 页面状态机：idle → configuring → starting → running ⇄ stopping ---- */
  let phase = $state<"idle" | "configuring" | "starting" | "running" | "stopping">("idle");
  let stage = $state("");
  let stageFile = $state("");
  let stageErr = $state("");
  let progCur = $state(0);
  let progTotal = $state(0);
  let engine = $state<EngineStateT | null>(null);
  let enginePoll: ReturnType<typeof setInterval> | null = null;
  let unlistenProgress: (() => void) | null = null;
  let oneClickWaiter: {
    resolve: () => void;
    reject: (err: Error) => void;
  } | null = null;

  const ENGINE_LABELS: Record<string, string> = {
    starting: "引擎启动中",
    running: "引擎运行中",
    exited: "引擎已退出",
    failed: "引擎失败",
    orphaned: "引擎孤儿化",
    stopped: "未运行",
    unknown: "状态未知",
  };

  const btnLabel = $derived(
    phase === "configuring"
      ? "配置中…"
      : phase === "starting"
        ? "启动中…"
        : phase === "running"
          ? "■ 停止 Rust 26.3"
          : phase === "stopping"
            ? "停止中…"
            : "▶ 启动 Rust 26.3",
  );

  const btnDisabled = $derived(phase === "configuring" || phase === "starting" || phase === "stopping");

  const progPercent = $derived(
    progTotal > 0 ? Math.min(100, Math.round((progCur / progTotal) * 100)) : null,
  );

  async function startRust() {
    phase = "configuring";
    stageErr = "";
    stage = "一键配置：下载游戏与修补产物（已有部分自动跳过）";
    stageFile = "";
    progCur = 0;
    progTotal = 0;
    rustLog("quartz", "一键配置开始（下载游戏与修补产物，已有部分自动跳过）");
    try {
      // ① 一键配置（后端幂等编排：缺了就补，已就绪直接跳过 —— 后端在后台任务执行
      //    下载与本地导出，必须等待 sunrise://progress 终态 done=true 才算完成，
      //    否则会立即抢跑启动并导致下载锁未释放、后续重试全被拒）
      const waitDone = new Promise<void>((resolve, reject) => {
        oneClickWaiter = { resolve, reject };
      });
      await invoke("sunrise_one_click", {});
      await waitDone;
    } catch (e) {
      oneClickWaiter = null;
      stageErr = String(e);
      rustLog("err", `一键配置失败：${String(e)}`);
      phase = "idle";
      stage = "";
      return;
    }
    // ② 启动引擎（按平台分派；iOS 进程内 / 安卓 NativeActivity / 桌面独立进程）
    phase = "starting";
    stage = "启动 Rust 26.3 引擎…";
    rustLog("quartz", `一键配置完成，启动引擎（${isIos ? "iOS 进程内" : isAndroid ? "安卓 NativeActivity" : "桌面独立进程"}）…`);
    try {
      if (isIos) {
        await invoke("sunrise_embed_launch", {});
      } else if (isAndroid) {
        await invoke("sunrise_native_launch", {});
      } else {
        await invoke("sunrise_launch", { width: 1280, height: 720 });
      }
      phase = "running";
      stage = "引擎启动中（首次进世界需要数秒）";
      rustLog("quartz", "launch 命令返回成功，轮询引擎状态…");
      toast("Rust 26.3 已启动", "ok");
      startEnginePolling();
    } catch (e) {
      stageErr = String(e);
      rustLog("err", `引擎启动失败：${String(e)}`);
      phase = "idle";
      stage = "";
    }
  }

  async function stopRust() {
    phase = "stopping";
    try {
      if (isIos) {
        await invoke("sunrise_embed_stop_cmd", {});
      } else if (isAndroid) {
        await invoke("sunrise_native_stop", {});
      }
      // 桌面：引擎是独立窗口进程，用户直接关窗口；无壳层停止命令。
      rustLog("quartz", "已请求停止引擎");
    } catch (e) {
      stageErr = String(e);
      rustLog("err", `停止引擎失败：${String(e)}`);
    }
    stopEnginePolling();
    engine = null;
    phase = "idle";
    stage = "";
  }

  async function onButton() {
    if (phase === "running") {
      await stopRust();
      return;
    }
    if (phase !== "idle") return; // configuring/starting/stopping 期间不可点
    await startRust();
  }

  function startEnginePolling() {
    if (enginePoll) return;
    enginePoll = setInterval(async () => {
      if (!isMobile) return; // 桌面引擎无状态命令（独立进程）
      try {
        engine = (await invoke(
          isIos ? "sunrise_embed_state" : "sunrise_native_state",
        )) as EngineStateT;
        if (engine.state === "running") {
          phase = "running";
          stage = "引擎运行中";
        } else if (["exited", "failed", "orphaned"].includes(engine.state)) {
          stopEnginePolling();
          phase = "idle";
          stage = ENGINE_LABELS[engine.state] ?? "引擎已退出";
          if (engine.error) {
            stageErr = engine.error;
            rustLog("err", `引擎异常退出（${engine.state}）：${engine.error}`);
          } else {
            rustLog("err", `引擎异常退出（${engine.state}）`);
          }
        }
      } catch {
        /* 命令缺失等场景静默 */
      }
    }, 1500);
  }

  function stopEnginePolling() {
    if (enginePoll) {
      clearInterval(enginePoll);
      enginePoll = null;
    }
  }

  /* 一键配置进度：sunrise://progress（stage/current/total/file/done/error） */
  function handleProgress(p: Record<string, unknown>) {
    if (typeof p.stage === "string" && p.stage) stage = p.stage;
    stageFile = typeof p.file === "string" ? p.file : "";
    if (typeof p.current === "number") progCur = p.current;
    if (typeof p.total === "number") progTotal = p.total;
    const errText = typeof p.error === "string" && p.error ? p.error : "";
    if (errText) stageErr = errText;
    if (p.done === true && oneClickWaiter) {
      const waiter = oneClickWaiter;
      oneClickWaiter = null;
      if (errText) {
        waiter.reject(new Error(errText));
      } else {
        waiter.resolve();
      }
    }
  }

  $effect(() => {
    setSubTitle("Rust 26.3 · 一键启动");
    let disposed = false;
    const listen = async () => {
      try {
        const { listen } = await import("@tauri-apps/api/event");
        const u1 = await listen<Record<string, unknown>>("sunrise://progress", (ev) => {
          handleProgress(ev.payload ?? {});
        });
        if (disposed) {
          u1();
          return;
        }
        unlistenProgress = u1;
      } catch {
        /* 非 Tauri 环境忽略 */
      }
    };
    void listen();
    return () => {
      disposed = true;
      if (oneClickWaiter) {
        oneClickWaiter.reject(new Error("页面已离开，一键配置等待取消"));
        oneClickWaiter = null;
      }
      stopEnginePolling();
      if (unlistenProgress) {
        unlistenProgress();
        unlistenProgress = null;
      }
    };
  });
</script>

<section class="page">
  <div class="rust-hero card panel">
    <h2 class="rust-title">Rust 26.3</h2>
    <p class="rust-sub">原生 Rust 引擎 · 无 JVM · 无 JIT · 一键自动配置</p>

    <button
      class="btn btn-primary rust-launch"
      class:rust-running={phase === "running"}
      disabled={btnDisabled}
      onclick={onButton}
    >
      {btnLabel}
    </button>

    {#if progPercent !== null && (phase === "configuring" || phase === "starting")}
      <div class="rust-progress" role="progressbar" aria-valuenow={progPercent} aria-valuemin="0" aria-valuemax="100">
        <div class="rust-progress-bar" style={`width: ${progPercent}%`}></div>
      </div>
    {:else if phase === "configuring" || phase === "starting"}
      <div class="rust-progress rust-progress-indet">
        <div class="rust-progress-bar"></div>
      </div>
    {/if}

    {#if stage || engine}
      <p class="rust-stage">
        {engine && phase === "running"
          ? `● ${ENGINE_LABELS[engine.state] ?? engine.state}${engine.secs > 0 ? ` · ${Math.round(engine.secs)}s` : ""}`
          : stage}
        {#if stageFile}
          <span class="rust-file">{stageFile}</span>
        {/if}
      </p>
    {/if}

    {#if stageErr}
      <p class="rust-err">{stageErr}</p>
    {/if}

    <p class="rust-hint">
      {isIos
        ? "启动后引擎接管全屏（Metal 渲染）：左半屏点按/拖动 = 指针，右半屏拖动 = 视角，第二根手指 = 滚轮。"
        : isAndroid
          ? "启动后进入原生全屏引擎：左半屏点按/拖动 = 指针，右半屏拖动 = 视角，左下角摇杆区 = 移动，第二根手指 = 滚轮。"
          : "桌面端以独立窗口启动 Rust 26.3。"}
      首次配置需要下载游戏与修补产物（数分钟，已有部分自动跳过；中断重按即续传）。
    </p>
  </div>
</section>

<style>
  .rust-hero {
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
    gap: 10px;
    padding: 34px 22px;
    max-width: 560px;
    margin: 0 auto;
  }
  .rust-title {
    margin: 0;
    font-size: 26px;
    letter-spacing: 0.5px;
  }
  .rust-sub {
    margin: 0 0 10px;
    color: var(--text-dim);
    font-size: 13px;
  }
  .rust-launch {
    width: 100%;
    max-width: 360px;
    min-height: 52px;
    font-size: 17px;
    font-weight: 600;
    border-radius: 12px;
  }
  .rust-launch:disabled {
    opacity: 0.6;
  }
  .rust-running {
    background: var(--danger, #c04040);
  }
  .rust-progress {
    width: 100%;
    max-width: 360px;
    height: 6px;
    border-radius: 3px;
    background: color-mix(in srgb, var(--text-dim) 20%, transparent);
    overflow: hidden;
  }
  .rust-progress-bar {
    height: 100%;
    background: var(--primary, #4a90d9);
    border-radius: 3px;
    transition: width 0.3s ease;
  }
  .rust-progress-indet .rust-progress-bar {
    width: 40%;
    animation: rust-indet 1.2s ease-in-out infinite;
  }
  @keyframes rust-indet {
    0% { margin-left: -40%; }
    100% { margin-left: 100%; }
  }
  .rust-stage {
    margin: 4px 0 0;
    font-size: 13px;
    color: var(--text-dim);
    word-break: break-all;
  }
  .rust-file {
    display: block;
    font-size: 11px;
    opacity: 0.8;
    margin-top: 2px;
  }
  .rust-err {
    margin: 2px 0 0;
    font-size: 13px;
    color: #e06060;
    word-break: break-all;
    white-space: pre-wrap;
    text-align: left;
    max-width: 100%;
  }
  .rust-hint {
    margin: 10px 0 0;
    font-size: 12px;
    line-height: 1.7;
    color: var(--text-dim);
    opacity: 0.85;
  }
</style>
