<script lang="ts">
  import Icon from "../components/Icon.svelte";
  import {
    setSubTitle,
    toast,
    envState,
    mpState,
    refreshMultiplayer,
    mpToggle,
    mpDownloadCore,
    mpShareLogs,
  } from "../store.svelte";
  import {
    quartzDispatch,
    type AutoMultiplayerSession,
    type AutoMultiplayerStatus,
    type LanPortProbe,
  } from "../quartz-api";

  /* 多人联机页 = 参照实现 MultiplayerScreen 1:1（源码对照 b827540）：
     AnimatedRow[ TutorialMenu (weight .5) | MainMenu (weight .5) ]
     - TutorialMenu = BackgroundCard + SecondaryTabRow（用户须知 / 房主教程 / 房客教程）
       + pager 内容（确认条款 / 房主步骤 / 房客步骤）；
     - MainMenu = SettingsCardColumn（启用多人联机 / 自定义 EasyTier 服务器节点 /
       分享联机核心日志 / 关于 EasyTier）。
     后端（2026-11-29 落地）：EasyTier 内核运行时下载 + --no-tun --port-forward
     直连模式（沙箱双节点 E2E PASS）——房主 PC 跑官方 EasyTier（TUN），平板侧
     免 VPN 权限，游戏内直连 127.0.0.1:<本地端口>。 */

  const isIos = $derived(
    envState.meta?.os === "ios" ||
      (typeof navigator !== "undefined" &&
        (/iPad|iPhone|iPod/i.test(navigator.userAgent) ||
          (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1)))
  );

  $effect(() => {
    setSubTitle("");
    if (!isIos) {
      void refreshMultiplayer();
    }
  });

  /* 沙箱内验证过的关键事实（写进教程，防拍脑袋文案）：
     - EasyTier 过滤 127.x 作为对端地址 —— 组网地址必须真实可达/公网节点；
     - MC Java 联机走 TCP（LAN 世界连接同为 TCP），UDP 转发仅 Geyser 等场景。 */
  let customNodes = $state(mpState.cfg.peer !== "tcp://public.easytier.top:11010");

  type TutTab = "notice" | "host" | "guest";
  let tutTab = $state<TutTab>("notice");
  const tutTabs: { id: TutTab; label: string }[] = [
    { id: "notice", label: "用户须知" },
    { id: "host", label: "房主教程" },
    { id: "guest", label: "房客教程" },
  ];

  const confirmTerms = [
    {
      key: "软件",
      val: "陶瓦联机是第三方开源自由软件，问题请通过相关渠道反馈",
    },
    {
      key: "P2P",
      val: "使用 P2P 技术，联机成功后用户直接连接，不经第三方服务器转发流量，体验与参与者网络情况相关",
    },
    {
      key: "法律",
      val: "须遵守所在国家与地区法律法规",
    },
  ];

  const hostSteps = [
    "在电脑上安装 EasyTier（官方 GUI 或 easytier-core）",
    "组网：房主与房客使用同一「网络名称 + 密码」（此处填入联机设置）",
    "记下电脑的虚拟 IP（EasyTier 默认从 10.144.144.1 起分配）",
    "打开存档 → 「对局域网开放」，记下游戏端口（默认 25565）",
    "把「房主虚拟 IP + 游戏端口」发给房客",
  ];
  const guestSteps = [
    "联机设置中填写节点 / 网络名称 / 密码 / 房主虚拟 IP / 端口",
    "打开「启用多人联机」（首次自动下载联机内核，约 6MB）",
    "状态行显示「已组网」后，打开游戏",
    "多人游戏 → 直接连接，地址填 127.0.0.1（端口即本地端口）",
    "连不上时用「分享联机核心日志」排查节点连通性",
  ];
  const tutNotes = [
    "离线账号同样支持联机",
    "平板侧免 VPN 权限（--no-tun 端口转发直连，实测链路可用）",
  ];

  function aboutEasyTier() {
    toast("EasyTier：开源 P2P 组网（easytier.top）——内核官方静态二进制 v2.6.4", "");
  }

  /* ---- 零手动配置一键自动联机（纯 Rust 后端驱动） ---- */
  let autoSession = $state<AutoMultiplayerSession | null>(null);
  let lanProbe = $state<LanPortProbe | null>(null);
  let joinCodeInput = $state("");
  let autoBusy = $state(false);
  let autoInit = $state(false);

  $effect(() => {
    if (autoInit || isIos) return;
    autoInit = true;
    void quartzDispatch<AutoMultiplayerStatus>("multiplayer.status")
      .then((res) => { autoSession = res?.session ?? null; })
      .catch(() => {});
  });

  async function probeLanPort() {
    autoBusy = true;
    try {
      lanProbe = await quartzDispatch<LanPortProbe>("multiplayer.detect_lan_port");
      if (lanProbe.detected && lanProbe.port) {
        toast(`已自动检测到局域网端口 ${lanProbe.port}`, "ok");
      } else {
        toast(lanProbe.hint ?? "未检测到开放中的局域网世界", "");
      }
    } catch (e) {
      toast(`端口检测失败：${e}`, "err");
    } finally {
      autoBusy = false;
    }
  }

  async function createAutoRoom() {
    autoBusy = true;
    try {
      const res = await quartzDispatch<{ session: AutoMultiplayerSession }>(
        "multiplayer.create_room",
        lanProbe?.port ? { port: lanProbe.port } : {},
      );
      autoSession = res.session;
      toast(`房间已创建，邀请码：${res.session.inviteCode}`, "ok");
    } catch (e) {
      toast(`创建房间失败：${e}`, "err");
    } finally {
      autoBusy = false;
    }
  }

  async function joinAutoRoom() {
    const code = joinCodeInput.trim();
    if (!code) {
      toast("请先输入好友分享的邀请码（如 QZ-XXXX-XXXX）", "err");
      return;
    }
    autoBusy = true;
    try {
      const res = await quartzDispatch<{ session: AutoMultiplayerSession }>(
        "multiplayer.join_room",
        { inviteCode: code },
      );
      autoSession = res.session;
      toast(`已加入房间，游戏内直连 ${res.session.joinAddress}`, "ok");
    } catch (e) {
      toast(`加入房间失败：${e}`, "err");
    } finally {
      autoBusy = false;
    }
  }

  async function leaveAutoRoom() {
    autoBusy = true;
    try {
      await quartzDispatch("multiplayer.leave_room");
      autoSession = null;
      toast("已退出当前联机房间", "ok");
    } finally {
      autoBusy = false;
    }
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
  const statusText = $derived.by(() => {
    if (mpState.downloading) return `下载内核 ${Math.round(mpState.downloadPercent)}%`;
    if (!st) return "检测中…";
    if (st.running) return st.peers > 0 ? `已组网（${st.peers} 个对端）` : "运行中（组网中…）";
    if (!st.coreInstalled) return "未安装内核";
    if (st.error) return "异常";
    return "未启用";
  });
</script>

<section class="page">
  {#if isIos}
    <div class="card panel rise" style="--i:0;max-width:760px;margin:0 auto">
      <div class="card-title-row">
        <Icon name="spark" />
        <h3>iOS 联机说明</h3>
        <span class="badge badge-dim">沙盒限制</span>
      </div>
      <p class="page-sub" style="margin-top:8px">
        EasyTier 异地组网依赖独立子进程与虚拟网卡（TUN），受 iOS 沙盒机制限制无法在 iOS 上直接运行。
      </p>
      <div class="kv-list" style="margin-top:12px">
        <div class="kv">
          <span class="kv-key">局域网联机</span>
          <span class="kv-val">与好友处于同一 Wi-Fi 时，可直接在游戏内「多人游戏」加入局域网世界或输入局域网 IP:端口直连。</span>
        </div>
        <div class="kv">
          <span class="kv-key">公网服务器</span>
          <span class="kv-val">Java 版与 Rust 26.3（Horizon / Sunrise）均支持直接连接公网服务器地址。</span>
        </div>
        <div class="kv">
          <span class="kv-key">Horizon / Sunrise 联机</span>
          <span class="kv-val">Rust 26.3 引擎内置 Play with Friends 与服务器列表，无需额外配置组网核心。</span>
        </div>
      </div>
    </div>
  {:else}
  <div class="mp-layout rise" style="--i:0">
    <!-- TutorialMenu（参照实现 weight .5）：SecondaryTabRow + 分页内容 -->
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

    <!-- MainMenu（参照实现 weight .5）：一键自动联机优先 + 高级手动模式折叠 -->
    <div class="card panel mp-main">
      <div class="card-title-row">
        <Icon name="spark" />
        <h3>一键自动联机</h3>
        <span class="badge badge-{autoSession ? 'ok' : 'dim'}">
          {autoSession ? (autoSession.role === "host" ? "房主在线" : "已加入房间") : "免手动配置"}
        </span>
      </div>
      <p class="page-sub">
        自动探测局域网端口，房主生成邀请码、好友输入即可直连。
      </p>

      {#if autoSession}
        <div class="mp-form" style="padding:10px;border-radius:12px;background:rgba(56,189,248,0.08);border:1px solid rgba(56,189,248,0.28)">
          <div class="kv kv-row">
            <span class="kv-key">房间邀请码</span>
            <span class="kv-val" style="font-weight:700;letter-spacing:0.08em">{autoSession.inviteCode}</span>
            <button class="btn btn-sm btn-primary" onclick={() => void copyText(autoSession!.inviteCode, "邀请码")}>复制邀请码</button>
          </div>
          <div class="kv kv-row">
            <span class="kv-key">游戏内直连地址</span>
            <span class="kv-val">{autoSession.joinAddress}</span>
            <button class="btn btn-sm btn-ghost" onclick={() => void copyText(autoSession!.joinAddress, "连接地址")}>复制地址</button>
          </div>
          <p class="hint" style="margin:4px 0 0">Java 版与 Rust 26.3（Sunrise）均可在「多人游戏 → 直接连接」输入上方地址联机。</p>
          <div style="display:flex;justify-content:flex-end;gap:8px;margin-top:6px">
            <button class="btn btn-sm btn-danger" disabled={autoBusy} onclick={leaveAutoRoom}>退出房间</button>
          </div>
        </div>
      {:else}
        <div class="mp-form">
          <div style="display:flex;gap:8px;flex-wrap:wrap">
            <button class="btn btn-sm btn-primary" disabled={autoBusy} onclick={createAutoRoom}>房主一键开房</button>
            <button class="btn btn-sm btn-ghost" disabled={autoBusy} onclick={probeLanPort}>自动检测局域网端口</button>
            {#if lanProbe?.detected && lanProbe.port}
              <span class="badge badge-ok">检测到端口 {lanProbe.port}</span>
            {/if}
          </div>
          <div style="display:flex;gap:8px;margin-top:8px;align-items:center">
            <input
              style="flex:1"
              placeholder="输入好友邀请码（例如 QZ-7K4M-9P2X）"
              bind:value={joinCodeInput}
              autocomplete="off"
              spellcheck="false"
            />
            <button class="btn btn-sm btn-primary" disabled={autoBusy} onclick={joinAutoRoom}>一键加入</button>
          </div>
        </div>
      {/if}

      <details style="margin-top:12px">
        <summary style="cursor:pointer;font-weight:600;opacity:0.85;padding:6px 0">高级手动模式（EasyTier 自定义节点与端口转发）</summary>

      <!-- 状态行（内核/进程/组网对端真实数据） -->
      <div class="mp-status">
        <span
          class="mp-dot"
          class:on={st?.running && st.peers > 0}
          class:run={st?.running}
        ></span>
        <span class="mp-status-text">{statusText}</span>
        {#if st?.coreInstalled}
          <span class="badge badge-dim">内核 {st.coreVersion ?? "?"}</span>
        {/if}
        {#if st?.forwarded && st?.running}
          <span class="badge badge-ok">转发就位</span>
        {/if}
      </div>
      {#if st?.running}
        <p class="hint">
          游戏内直连 <b>127.0.0.1:{mpState.cfg.localPort}</b>{st.peers === 0
            ? "（等待组网，检查节点地址与网络名/密码）"
            : ""}
        </p>
      {/if}
      {#if st?.error}
        <p class="mp-err">{st.error.slice(0, 160)}</p>
      {/if}

      <div class="kv kv-row">
        <span class="kv-key">启用多人联机</span>
        <span class="kv-val">{mpState.enabled ? "已启用" : "未启用"}</span>
        <button
          class="btn btn-sm mp-switch {mpState.enabled ? 'on' : ''}"
          class:busy={mpState.busy || mpState.downloading}
          onclick={mpToggle}
          aria-label="切换多人联机"
          aria-pressed={mpState.enabled}
          disabled={mpState.busy || mpState.downloading}
        ><span class="mp-knob"></span></button>
      </div>

      <div class="kv kv-row">
        <span class="kv-key">自定义 EasyTier 服务器节点</span>
        <span class="kv-val">{customNodes ? "已开启" : "官方公共节点"}</span>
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
            <span>节点地址（tcp://地址:端口）</span>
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
          <span>同时转发 UDP（Geyser/基岩互通等场景；MC Java 联机只需 TCP）</span>
        </label>
      </div>

      <div class="kv kv-row">
        <span class="kv-key">联机内核</span>
        <span class="kv-val">
          {st?.coreInstalled
            ? `已安装（EasyTier ${st.coreVersion ?? "?"}）`
            : "未安装 —— 启用联机时自动下载（约 6MB）"}
        </span>
        {#if !st?.coreInstalled}
          <button
            class="btn btn-sm btn-ghost"
            disabled={mpState.downloading}
            onclick={mpDownloadCore}
          >{mpState.downloading ? `${Math.round(mpState.downloadPercent)}%` : "下载"}</button>
        {/if}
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
  {/if}
</section>

<style>
  /* 参照实现 AnimatedRow[ TutorialMenu .5 | MainMenu .5 ] */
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

  /* SecondaryTabRow：顶贴标签栏 */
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

  /* 状态行（真实后端数据） */
  .mp-status {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 10px;
    border-radius: var(--r-md, 12px);
    background: var(--bg-inset);
    font-size: 13px;
    font-weight: 600;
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
    margin: 0;
    font-size: 11.5px;
    color: var(--err);
    word-break: break-all;
    line-height: 1.5;
  }

  /* 配置表单 */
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
    font-size: 11.5px;
    color: var(--text-dim);
    font-weight: 600;
  }
  .mp-form input {
    padding: 8px 10px;
    font-size: 13px;
  }
  /* 勾选框不参与文本输入样式（全局 input 宽度会把方框拉满整行） */
  .mp-form input[type="checkbox"] {
    width: auto;
    flex: none;
    padding: 0;
    accent-color: var(--accent);
  }
  .mp-check span { flex: 1; min-width: 0; }
  .mp-form-row {
    display: flex;
    gap: 8px;
  }
  .mp-form-row label { flex: 1; min-width: 0; }
  .mp-check {
    flex-direction: row !important;
    align-items: center;
    gap: 8px !important;
    font-weight: 500 !important;
  }

  /* 参照实现 SwitchSettingsCard 开关位 */
  .mp-switch {
    position: relative;
    width: 44px;
    height: 26px;
    padding: 0;
    border-radius: var(--r-pill);
    border: var(--border-w) solid var(--border);
    background: var(--bg-inset);
    flex: none;
    cursor: pointer;
  }
  .mp-switch.busy { opacity: 0.6; cursor: wait; }
  .mp-switch .mp-knob {
    position: absolute;
    top: 2px;
    left: 2px;
    width: 20px;
    height: 20px;
    border-radius: var(--r-pill);
    background: var(--bg-panel);
    border: var(--border-w) solid var(--border-dim);
    transition: transform var(--motion-fast) var(--ease-out);
  }
  .mp-switch.on { background: var(--accent-dim); border-color: var(--accent); }
  .mp-switch.on .mp-knob {
    transform: translateX(18px);
    background: var(--accent);
    border-color: transparent;
  }

  .tutorial-steps {
    margin: 0;
    padding-left: 20px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: 13.5px;
  }
</style>
