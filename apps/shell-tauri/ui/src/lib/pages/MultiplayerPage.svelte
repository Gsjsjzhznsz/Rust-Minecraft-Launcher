<script lang="ts">
  import { fade } from "svelte/transition";
  import Icon from "../components/Icon.svelte";

  /* 多人联机页 = ZL2 MultiplayerScreen 1:1（源码对照 Terracotta）：
     主菜单 = 启用多人联机（开关）/ 自定义备注列表 / 导出联机日志分享 / EasyTier；
     教学菜单 = 房主教学（启用联机 → 打开联机菜单 → 成为房主 → 对局域网开放 →
       VPN 权限 → 复制邀请码 → 发送邀请码）与房客教学（启用 → 打开联机菜单 →
       成为房客 → VPN 权限 → 加入房间）+ 注意事项（离线账号支持 / 互通性）。
     底层为 EasyTier P2P VPN；本项目联机后端（VPN 服务 + 邀请码协议）为原生层差距，
     开关与加入操作在 APK 后端接入前不可用 —— 页面结构、文案与操作位 1:1 对齐 ZL2。 */

  let mpEnabled = $state(false);
  let noteInput = $state("");
  const notes = $state<string[]>([]);

  function addNote() {
    const v = noteInput.trim();
    if (!v) return;
    notes.push(v);
    noteInput = "";
  }

  const hostSteps = [
    "启用多人联机（首次需确认软件 / P2P / 法律条款）",
    "打开游戏内联机菜单（ZL2 菜单 → 多人联机）",
    "「成为房主」",
    "打开世界：对局域网开放（存档 → 局域网开放）",
    "授予 VPN 权限（虚拟网卡）",
    "复制邀请码",
    "把邀请码发送给房客",
  ];
  const hostNotes = [
    "离线账号同样支持联机",
    "与旧版陶瓦 / PCL CE 邀请码互通（ZL2 同款协议位）",
  ];
  const guestSteps = [
    "启用多人联机（首次需确认软件 / P2P / 法律条款）",
    "打开游戏内联机菜单",
    "「成为房客」",
    "授予 VPN 权限（虚拟网卡）",
    "输入邀请码加入房间",
  ];
  const guestNotes = [
    "离线账号同样支持联机",
    "邀请码失效时可让房主重新生成 / 备用服务器地址直连",
  ];
  const confirmTerms = [
    "软件：联机能力由启动器内置组件提供，仅用于游戏联机。",
    "P2P：联机经 P2P 隧道直连，流量不经中转服务器（ZL2 EasyTier 同架构）。",
    "法律：请遵守当地法规使用联机功能。",
  ];
</script>

<section class="page">
  <div class="page-head rise" style="--i:0">
    <h2>多人联机</h2>
    <p class="page-sub">Terracotta 联机（ZalithLauncher2 MultiplayerScreen 同款操作结构；后端接入中）</p>
  </div>

  <!-- ZL2 MultiplayerOperation：服务未就绪提示 -->
  <div class="card panel rise" style="--i:1">
    <div class="card-title-row">
      <Icon name="cube" />
      <h3>联机服务</h3>
      <span class="badge badge-warn">后端接入中</span>
    </div>
    <p class="page-sub">
      联机依赖 VPN 服务与邀请码协议（原生层能力），当前 APK 尚未内置；下方开关与
      操作位已按 ZL2 结构就位，后端交付后原地生效。
    </p>
  </div>

  <!-- ZL2 MainMenu（SlidingCard 同款四项） -->
  <div class="card panel rise" style="--i:2">
    <div class="card-title-row">
      <Icon name="settings" />
      <h3>联机设置</h3>
    </div>
    <div class="kv kv-row">
      <span class="kv-key">启用多人联机</span>
      <span class="kv-val">{mpEnabled ? "已启用（等待后端）" : "未启用"}</span>
      <button
        class="btn btn-sm {mpEnabled ? 'btn-ghost' : 'btn-primary'}"
        disabled={true}
        onclick={() => (mpEnabled = !mpEnabled)}
        title="联机后端接入后可用"
      >{mpEnabled ? "关闭" : "开启"}</button>
    </div>
    <div class="kv">
      <span class="kv-key">自定义备注列表</span>
      <span class="kv-val">给联机邀请加备注（如「周末生存服」），ZL2 自定义备注列表同位</span>
    </div>
    <div class="add-row">
      <input placeholder="备注内容" autocomplete="off" bind:value={noteInput} onkeydown={(e) => e.key === "Enter" && addNote()} />
      <button class="btn btn-sm btn-primary" onclick={addNote}>添加</button>
    </div>
    {#if notes.length > 0}
      <div class="note-list">
        {#each notes as n, i (i)}
          <div class="v-row">
            <span class="v-name" style="min-width:auto">{n}</span>
            <span class="v-actions">
              <button class="btn btn-sm btn-danger" onclick={() => notes.splice(i, 1)}>删除</button>
            </span>
          </div>
        {/each}
      </div>
    {/if}
    <div class="kv" style="margin-top:10px">
      <span class="kv-key">导出联机日志分享</span>
      <span class="kv-val">联机异常时导出日志分享排查（后端接入后与日志页打通）</span>
    </div>
    <div class="kv">
      <span class="kv-key">EasyTier</span>
      <span class="kv-val">底层为 EasyTier P2P VPN（虚拟网卡 + NAT 穿透），与 ZL2 Terracotta 同架构</span>
    </div>
  </div>

  <!-- ZL2 TutorialMenu：房主 / 房客教学 -->
  <div class="bento rise" style="--i:3">
    <div class="card panel">
      <div class="card-title-row">
        <Icon name="user" />
        <h3>房主教学</h3>
      </div>
      <ol class="tutorial-steps">
        {#each hostSteps as s, i (i)}
          <li>{s}</li>
        {/each}
      </ol>
      <div class="kv">
        <span class="kv-key">注意事项</span>
        {#each hostNotes as n, i (i)}
          <span class="kv-val">· {n}</span>
        {/each}
      </div>
    </div>
    <div class="card panel">
      <div class="card-title-row">
        <Icon name="cube" />
        <h3>房客教学</h3>
      </div>
      <ol class="tutorial-steps">
        {#each guestSteps as s, i (i)}
          <li>{s}</li>
        {/each}
      </ol>
      <div class="kv">
        <span class="kv-key">注意事项</span>
        {#each guestNotes as n, i (i)}
          <span class="kv-val">· {n}</span>
        {/each}
      </div>
    </div>
  </div>

  <!-- ZL2 terracotta_confirm 条款说明 -->
  <div class="card panel rise" style="--i:4">
    <div class="card-title-row">
      <Icon name="shield" />
      <h3>启用前确认</h3>
    </div>
    {#each confirmTerms as t, i (i)}
      <div class="kv"><span class="kv-key">{["软件", "P2P", "法律"][i]}</span><span class="kv-val">{t}</span></div>
    {/each}
  </div>
</section>

<style>
  .kv-row {
    flex-direction: row;
    align-items: center;
    gap: 12px;
  }
  .kv-row .kv-val { flex: 1; }
  .note-list { margin-top: 8px; }
  .tutorial-steps {
    margin: 0;
    padding-left: 20px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: 13.5px;
  }
</style>
