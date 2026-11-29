<script lang="ts">
  import Icon from "../components/Icon.svelte";
  import { setSubTitle, toast } from "../store.svelte";

  /* 多人联机页 = ZL2 MultiplayerScreen 1:1（源码对照 b827540）：
     AnimatedRow[ TutorialMenu (weight .5) | MainMenu (weight .5) ]
     - TutorialMenu = BackgroundCard + SecondaryTabRow（用户须知 / 房主教程 / 房客教程）
       + pager 内容（确认条款 / 房主步骤 / 房客步骤）；
     - MainMenu = SettingsCardColumn（启用多人联机 / 自定义 EasyTier 服务器节点 /
       分享联机核心日志 / 关于 EasyTier）。
     底层为 EasyTier P2P VPN；联机后端（VPN 服务 + 邀请码协议）为原生层差距，
     开关与分享操作在 APK 后端接入前不可用 —— 页面结构、文案与操作位 1:1 对齐 ZL2。 */

  $effect(() => {
    setSubTitle("");
  });

  let mpEnabled = $state(false);
  let customNodes = $state(false);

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
    "启用多人联机（首次需确认软件 / P2P / 法律条款）",
    "打开游戏内联机菜单（ZL2 菜单 → 多人联机）",
    "「成为房主」",
    "打开世界：对局域网开放（存档 → 局域网开放）",
    "授予 VPN 权限（虚拟网卡）",
    "复制邀请码",
    "把邀请码发送给房客",
  ];
  const guestSteps = [
    "启用多人联机（首次需确认软件 / P2P / 法律条款）",
    "打开游戏内联机菜单",
    "「成为房客」",
    "授予 VPN 权限（虚拟网卡）",
    "输入邀请码加入房间",
  ];
  const tutNotes = [
    "离线账号同样支持联机",
    "邀请码失效时可让房主重新生成 / 备用服务器地址直连",
  ];

  function shareLogs() {
    toast("联机核心日志分享为原生层能力（后端接入后生效）");
  }
  function aboutEasyTier() {
    toast("EasyTier：开源 P2P 组网（easytier.top）——底层与 ZL2 Terracotta 同架构");
  }
</script>

<section class="page">
  <div class="mp-layout rise" style="--i:0">
    <!-- TutorialMenu（ZL2 weight .5）：SecondaryTabRow + 分页内容 -->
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

    <!-- MainMenu（ZL2 weight .5）：SettingsCardColumn -->
    <div class="card panel mp-main">
      <div class="card-title-row">
        <Icon name="settings" />
        <h3>联机设置</h3>
      </div>
      <div class="kv kv-row">
        <span class="kv-key">启用多人联机</span>
        <span class="kv-val">{mpEnabled ? "已启用（等待后端）" : "未启用"}</span>
        <button
          class="btn btn-sm mp-switch {mpEnabled ? 'on' : ''}"
          disabled={true}
          onclick={() => (mpEnabled = !mpEnabled)}
          title="联机后端接入后可用"
          aria-pressed={mpEnabled}
        ><span class="mp-knob"></span></button>
      </div>
      <div class="kv kv-row">
        <span class="kv-key">自定义 EasyTier 服务器节点</span>
        <span class="kv-val">{customNodes ? "已开启" : "已关闭"}</span>
        <button
          class="btn btn-sm mp-switch {customNodes ? 'on' : ''}"
          disabled={true}
          onclick={() => (customNodes = !customNodes)}
          title="联机后端接入后可用"
          aria-pressed={customNodes}
        ><span class="mp-knob"></span></button>
      </div>
      <div class="kv kv-row">
        <span class="kv-key">分享联机核心日志</span>
        <span class="kv-val">联机异常时导出核心日志分享排查</span>
        <button class="btn btn-sm btn-ghost" onclick={shareLogs}>分享</button>
      </div>
      <div class="kv kv-row">
        <span class="kv-key">关于 EasyTier</span>
        <span class="kv-val">底层 P2P 组网引擎（开源）</span>
        <button class="btn btn-sm btn-ghost" onclick={aboutEasyTier}>关于</button>
      </div>
    </div>
  </div>
</section>

<style>
  /* ZL2 AnimatedRow[ TutorialMenu .5 | MainMenu .5 ] */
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

  /* ZL2 SwitchSettingsCard 开关位（后端接入前禁用态） */
  .mp-switch {
    position: relative;
    width: 44px;
    height: 26px;
    padding: 0;
    border-radius: var(--r-pill);
    border: var(--border-w) solid var(--border);
    background: var(--bg-inset);
    flex: none;
    opacity: 0.75;
    cursor: not-allowed;
  }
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
