<script lang="ts">
  import Icon from "../components/Icon.svelte";
  import {
    setSubTitle,
    toast,
    mpState,
    refreshMultiplayer,
    mpDetectLanPort,
    mpStartAutoScan,
    mpCancelAutoScan,
    mpCreateRoom,
    mpJoinRoom,
    mpLeaveRoom,
    mpToggle,
    mpShareLogs,
  } from "../store.svelte";

  $effect(() => {
    setSubTitle("");
    void refreshMultiplayer();
    const timer = setInterval(() => {
      if (mpState.status?.running || mpState.status?.scanning) {
        void refreshMultiplayer();
      }
    }, 2500);
    return () => clearInterval(timer);
  });

  let customNodes = $state(mpState.cfg.peer !== "tcp://public.easytier.top:11010");
  let joinCodeInput = $state("");

  type TutTab = "notice" | "host" | "guest";
  let tutTab = $state<TutTab>("notice");
  const tutTabs: { id: TutTab; label: string }[] = [
    { id: "notice", label: "用户须知" },
    { id: "host", label: "房主教程" },
    { id: "guest", label: "房客教程" },
  ];

  const confirmTerms = [
    {
      key: "内核",
      val: "内置纯 Rust EasyTier v2.6.4 用户态核心（LGPL-3.0），启用 KCP 弱网加速、Zstd 压缩、低延迟优先路由与多公共节点容灾",
    },
    {
      key: "免配置",
      val: "房主支持 UDP 224.0.2.60:4445 局域网组播 + 日志双轨自动探测开房；访客自动向本地广播，打开游戏「多人游戏」即可双击进入",
    },
    {
      key: "法律",
      val: "须遵守所在国家与地区法律法规",
    },
  ];

  const hostSteps = [
    "点「自动等待开房」（推荐），或先在游戏内点击「对局域网开放」",
    "Quartz 自动通过局域网组播与日志双轨捕获端口并生成标准陶瓦联机码（U/XXXX-XXXX-XXXX-XXXX，与 HMCL / FCL / ZL2 / 陶瓦互通）",
    "内置多公共中继节点 + KCP/Zstd 加速自动就绪，无需 VPN 权限",
    "点击「复制联机码」发给好友即可等待加入",
  ];
  const guestSteps = [
    "粘贴好友分享的陶瓦联机码（U/XXXX-XXXX-XXXX-XXXX，支持直接粘贴整段聊天消息，也兼容旧版 QZ- 码），点击「一键加入」",
    "自动优先复用同端口并同时转发 TCP + UDP（兼容语音等模组）",
    "系统自动向本机广播局域网房间：打开游戏「多人游戏」底部直接双击进入",
    "若 iOS/系统受组播权限限制未刷出列表，可在「直接连接」输入页面显示的 127.0.0.1 地址",
  ];
  const tutNotes = [
    "离线账号同样支持联机，后台每 5 秒对 MC 端口执行实时探活",
    "iOS / Android / 桌面均采用进程内 Rust 用户态核心（no-tun + smoltcp），无需子进程与 VPN 权限",
  ];

  function aboutEasyTier() {
    toast("EasyTier：开源 P2P 组网（LGPL-3.0）——已内置纯 Rust 用户态核心 v2.6.4（KCP + Zstd + 低延迟优先）", "");
  }

  async function copyText(text: string, label: string) {
    try {
      await navigator.clipboard?.writeText(text);
      toast(`已复制${label}：${text}`, "ok");
    } catch {
      toast(`${label}：${text}`, "");
    }
  }

  const st = $derived(mpState.status);
  const room = $derived(st?.session ?? null);
  const statusText = $derived.by(() => {
    if (!st) return "检测中…";
    if (st.scanning) return "正在监听游戏内「对局域网开放」…";
    if (st.running) return st.peers > 0 ? `已组网（${st.peers} 个对端）` : "运行中（等待组网…）";
    if (st.error) return "异常";
    return "未启用";
  });
</script>

<section class="page">
  <div class="mp-layout rise" style="--i:0">
    <div class="card panel mp-tutorial">
      <div class="mp-tabs" role="tablist">
        {#each tutTabs as t (t.id)}
          <button
            class="mp-tab"
            class:active={tutTab === t.id}
            role="tab"
            aria-selected={tutTab === t.id}
            onclick={() => (tutTab = t.id)}
          >{t.label}</button>
        {/each}
      </div>

      <div class="mp-tab-body">
        {#if tutTab === "notice"}
          <div class="kv-list">
            {#each confirmTerms as t (t.key)}
              <div class="kv">
                <span class="kv-key">{t.key}</span>
                <span class="kv-val">{t.val}</span>
              </div>
            {/each}
          </div>
        {:else if tutTab === "host"}
          <ol class="tutorial-steps">
            {#each hostSteps as s, i (i)}
              <li>{s}</li>
            {/each}
          </ol>
        {:else}
          <ol class="tutorial-steps">
            {#each guestSteps as s, i (i)}
              <li>{s}</li>
            {/each}
          </ol>
        {/if}
        {#if tutTab !== "notice"}
          <div class="mp-note">
            {#each tutNotes as n, i (i)}
              <span>· {n}</span>
            {/each}
          </div>
        {/if}
      </div>
    </div>

    <div class="card panel mp-main">
      <div class="card-title-row">
        <Icon name="spark" />
        <h3>一键联机码</h3>
        <span class="badge badge-{room ? 'ok' : st?.scanning ? 'warn' : 'dim'}">
          {room ? (room.role === "host" ? "房主在线" : "已加入房间") : st?.scanning ? "等待开房" : "KCP + 多节点"}
        </span>
      </div>
      <p class="page-sub">
        基于内置 EasyTier 用户态核心：支持自动探测局域网端口、多人列表自动刷出与弱网 KCP 加速。
      </p>

      <div class="mp-status" style="flex-wrap:wrap">
        <span
          class="mp-dot"
          class:on={st?.running && st.peers > 0}
          class:run={st?.running || st?.scanning}
        ></span>
        <span class="mp-status-text">{statusText}</span>
        {#if st?.relayCount && st.relayCount > 0}
          <span class="badge badge-dim">{st.relayCount} 节点冗余</span>
        {/if}
        {#if st?.lanBroadcasting}
          <span class="badge badge-ok">局域网自动广播</span>
        {/if}
        {#if st?.mcHealth === "healthy"}
          <span class="badge badge-ok">MC 端口在线</span>
        {:else if st?.mcHealth === "lost"}
          <span class="badge badge-err">MC 端口无响应</span>
        {:else if st?.forwarded && st?.running}
          <span class="badge badge-ok">转发就位</span>
        {/if}
      </div>
      {#if st?.error}
        <p class="mp-err">{st.error.slice(0, 160)}</p>
      {/if}

      {#if room}
        <div class="mp-form" style="padding:10px;border-radius:12px;background:rgba(56,189,248,0.08);border:1px solid rgba(56,189,248,0.28)">
          <div class="kv kv-row">
            <span class="kv-key">房间联机码</span>
            <span class="kv-val" style="font-weight:700;letter-spacing:0.08em">{room.inviteCode}</span>
            <button class="btn btn-sm btn-primary" onclick={() => void copyText(room.inviteCode, "联机码")}>复制联机码</button>
          </div>
          <div class="kv kv-row">
            <span class="kv-key">{room.role === "host" ? "本机局域网端口" : "游戏内直连地址"}</span>
            <span class="kv-val">{room.joinAddress}</span>
            <button class="btn btn-sm btn-ghost" onclick={() => void copyText(room.joinAddress, "连接地址")}>复制地址</button>
          </div>
          <p class="hint" style="margin:4px 0 0">
            {room.role === "host"
              ? `请保持游戏内「对局域网开放」监听端口 ${room.hostPort}，并将联机码发给好友（已启用 ${room.relayPeers?.length ?? st?.relayCount ?? 4} 节点冗余 + KCP 加速）。`
              : st?.lanBroadcasting
                ? "已向本地局域网自动广播：直接打开游戏「多人游戏」列表底部双击进入；也可在「直接连接」输入上方地址。"
                : "在游戏「多人游戏 → 直接连接」输入上方地址即可进入房主世界。"}
          </p>
          <div style="display:flex;justify-content:flex-end;gap:8px;margin-top:6px">
            <button class="btn btn-sm btn-danger" disabled={mpState.busy} onclick={mpLeaveRoom}>退出房间</button>
          </div>
        </div>
      {:else if st?.scanning}
        <div class="mp-form" style="padding:10px;border-radius:12px;background:rgba(250,204,21,0.08);border:1px solid rgba(250,204,21,0.3)">
          <div class="kv kv-row">
            <span class="kv-key">自动等待开房中</span>
            <span class="kv-val">正在监听 UDP 224.0.2.60:4445 与 latest.log</span>
            <button class="btn btn-sm btn-ghost" onclick={() => void mpCancelAutoScan()}>取消等待</button>
          </div>
          <p class="hint" style="margin:4px 0 0">
            现在切换到游戏内点击「对局域网开放」，检测到世界端口后会自动建房并生成联机码。
          </p>
        </div>
      {:else}
        <div class="mp-form">
          <div style="display:flex;gap:8px;flex-wrap:wrap;align-items:center">
            <button class="btn btn-sm btn-primary" disabled={mpState.busy} onclick={() => void mpStartAutoScan()}>自动等待开房</button>
            <button class="btn btn-sm btn-ghost" disabled={mpState.busy} onclick={() => void mpCreateRoom()}>立即一键开房</button>
            <button class="btn btn-sm btn-ghost" disabled={mpState.busy} onclick={mpDetectLanPort}>检测局域网端口</button>
            {#if mpState.lanProbe?.detected && mpState.lanProbe.port}
              <span class="badge badge-ok">
                {mpState.lanProbe.source === "udp-multicast" ? "组播" : "日志"}端口 {mpState.lanProbe.port}
              </span>
            {/if}
          </div>
          <div style="display:flex;gap:8px;margin-top:8px;align-items:center">
            <input
              style="flex:1"
              placeholder="粘贴陶瓦/HMCL/FCL/ZL2 联机码（例如 U/XXXX-XXXX-XXXX-XXXX）"
              bind:value={joinCodeInput}
              autocomplete="off"
              spellcheck="false"
            />
            <button class="btn btn-sm btn-primary" disabled={mpState.busy} onclick={() => void mpJoinRoom(joinCodeInput)}>一键加入</button>
          </div>
        </div>
      {/if}

      <details style="margin-top:12px">
        <summary style="cursor:pointer;font-weight:600;opacity:0.85;padding:6px 0">高级手动模式与自定义中继节点</summary>

        {#if st?.running && !room}
          <p class="hint">
            游戏内直连 <b>127.0.0.1:{mpState.cfg.localPort}</b>{st.peers === 0
              ? "（等待组网，检查节点地址与网络名/密码）"
              : ""}
          </p>
        {/if}

        <div class="kv kv-row">
          <span class="kv-key">启用手动组网</span>
          <span class="kv-val">{mpState.enabled && !room ? "已启用" : "未启用"}</span>
          <button
            class="btn btn-sm mp-switch {mpState.enabled && !room ? 'on' : ''}"
            class:busy={mpState.busy}
            onclick={mpToggle}
            aria-label="切换多人联机"
            aria-pressed={mpState.enabled && !room}
            disabled={mpState.busy}
          ><span class="mp-knob"></span></button>
        </div>

        <div class="kv kv-row">
          <span class="kv-key">自定义 EasyTier 服务器节点</span>
          <span class="kv-val">{customNodes ? "自定义优先 + 公共冗余" : "官方多节点自动容灾"}</span>
          <button
            class="btn btn-sm mp-switch {customNodes ? 'on' : ''}"
            onclick={() => (customNodes = !customNodes)}
            aria-label="切换自定义服务器节点"
            aria-pressed={customNodes}
          ><span class="mp-knob"></span></button>
        </div>

        {#if customNodes}
          <div class="mp-form">
            <label>
              <span>节点地址（支持多个，用逗号分隔，如 tcp://地址:端口）</span>
              <input bind:value={mpState.cfg.peer} autocomplete="off" spellcheck="false" />
            </label>
          </div>
        {/if}
        <div class="mp-form">
          <label>
            <span>网络名称（房主与房客一致）</span>
            <input bind:value={mpState.cfg.networkName} autocomplete="off" spellcheck="false" />
          </label>
          <label>
            <span>网络密码（房主与房客一致）</span>
            <input bind:value={mpState.cfg.networkSecret} autocomplete="off" spellcheck="false" />
          </label>
          <div class="mp-form-row">
            <label>
              <span>房主虚拟 IP</span>
              <input bind:value={mpState.cfg.hostVip} autocomplete="off" spellcheck="false" />
            </label>
            <label>
              <span>游戏端口</span>
              <input
                type="number"
                min="1"
                max="65535"
                bind:value={mpState.cfg.gamePort}
              />
            </label>
            <label>
              <span>本地端口</span>
              <input
                type="number"
                min="1"
                max="65535"
                bind:value={mpState.cfg.localPort}
              />
            </label>
          </div>
          <label class="mp-check">
            <input type="checkbox" bind:checked={mpState.cfg.enableUdp} />
            <span>同时转发 UDP（SimpleVoiceChat / Geyser 等；一键加入默认已开启 TCP+UDP）</span>
          </label>
        </div>

        <div class="kv kv-row">
          <span class="kv-key">分享联机核心日志</span>
          <span class="kv-val">联机异常时导出核心日志分享排查</span>
          <button class="btn btn-sm btn-ghost" onclick={mpShareLogs}>分享</button>
        </div>
        <div class="kv kv-row">
          <span class="kv-key">关于 EasyTier</span>
          <span class="kv-val">底层 P2P 组网引擎（开源）</span>
          <button class="btn btn-sm btn-ghost" onclick={aboutEasyTier}>关于</button>
        </div>
      </details>
    </div>
  </div>
</section>

<style>
  .mp-layout {
    display: flex;
    gap: 14px;
    align-items: stretch;
  }
  .mp-tutorial,
  .mp-main { flex: 1 1 0; min-width: 0; display: flex; flex-direction: column; }
  @media (max-width: 540px) {
    .mp-layout { flex-direction: column; }
  }

  .mp-tabs {
    display: flex;
    gap: 0;
    border-bottom: var(--border-w) solid var(--border-dim);
    margin-bottom: 12px;
  }
  .mp-tab {
    flex: 1;
    padding: 9px 6px;
    border: none;
    border-bottom: 2px solid transparent;
    background: transparent;
    color: var(--text-dim);
    font-size: 13px;
    font-weight: 600;
    cursor: pointer;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    margin-bottom: -1px;
  }
  .mp-tab:hover { color: var(--text); background: var(--bg-hover); }
  .mp-tab.active {
    color: var(--accent);
    border-bottom-color: var(--accent);
  }
  .mp-tab-body { min-height: 120px; }
  .kv-list { display: flex; flex-direction: column; gap: 8px; }
  .mp-note {
    margin-top: 10px;
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 12px;
    color: var(--text-faint);
  }

  .kv-row {
    flex-direction: row;
    align-items: center;
    gap: 12px;
  }
  .kv-row .kv-val { flex: 1; }

  .mp-status {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 10px;
    border-radius: var(--r-md, 12px);
    background: var(--bg-inset);
    font-size: 13px;
    font-weight: 600;
    margin-bottom: 8px;
  }
  .mp-dot {
    width: 9px;
    height: 9px;
    border-radius: var(--r-pill);
    background: var(--text-faint);
    flex: none;
  }
  .mp-dot.run { background: var(--warn); }
  .mp-dot.on { background: var(--ok); }
  .mp-status-text { flex: 1; min-width: 0; }
  .mp-err {
    margin: 0 0 8px;
    font-size: 11.5px;
    color: var(--err);
    word-break: break-all;
    line-height: 1.5;
  }

  .mp-form {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin: 6px 0 10px;
  }
  .mp-form label {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 12px;
    color: var(--text-dim);
  }
  .mp-form-row {
    display: grid;
    grid-template-columns: 1.4fr 1fr 1fr;
    gap: 8px;
  }
  @media (max-width: 480px) {
    .mp-form-row { grid-template-columns: 1fr; }
  }
  .mp-check {
    flex-direction: row !important;
    align-items: center;
    gap: 8px !important;
    font-size: 12px;
    color: var(--text-dim);
    cursor: pointer;
  }
  .mp-check input { width: auto; }

  .mp-switch {
    position: relative;
    width: 44px;
    height: 24px;
    padding: 0;
    border-radius: var(--r-pill);
    background: var(--bg-inset);
    border: var(--border-w) solid var(--border);
    flex: none;
    transition: background var(--dur-fast) var(--ease), border-color var(--dur-fast) var(--ease);
  }
  .mp-switch.on {
    background: var(--accent);
    border-color: var(--accent);
  }
  .mp-switch.busy { opacity: 0.6; pointer-events: none; }
  .mp-knob {
    position: absolute;
    top: 2px;
    left: 2px;
    width: 18px;
    height: 18px;
    border-radius: var(--r-pill);
    background: var(--text);
    transition: transform var(--dur-fast) var(--ease);
  }
  .mp-switch.on .mp-knob {
    transform: translateX(20px);
    background: var(--bg);
  }
  .tutorial-steps {
    margin: 0;
    padding-left: 18px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: 12.5px;
    line-height: 1.55;
    color: var(--text-dim);
  }
</style>
