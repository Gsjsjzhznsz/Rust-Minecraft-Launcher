<script lang="ts">
  import Icon from "../components/Icon.svelte";

  /* 多人联机页（ZL2 MultiplayerScreen / Terracotta 同位操作架构）：
     房主/房客双模式说明 + 能力状态。ZL2 底层为 EasyTier P2P VPN；
     本项目联机后端（VPN 服务 + 邀请码协议）在 roadmap 中，页面先立架构位。 */
</script>

<section class="page">
  <div class="page-head rise" style="--i:0">
    <h2>多人联机</h2>
    <p class="page-sub">内置联机（ZalithLauncher2 Terracotta 同位架构页）</p>
  </div>

  <div class="card panel rise" style="--i:1">
    <div class="card-title-row">
      <Icon name="cube" />
      <h3>联机模式</h3>
      <span class="badge badge-warn">后端接入中</span>
    </div>
    <div class="kv"><span class="kv-key">房主</span><span class="kv-val">扫描局域网世界 → 开房 → 邀请码自动复制（ZL2 同款）</span></div>
    <div class="kv"><span class="kv-key">房客</span><span class="kv-val">输入邀请码加入（兼容旧版陶瓦 / PCL CE 格式，ZL2 同款协议位）</span></div>
    <div class="kv"><span class="kv-key">底层</span><span class="kv-val">EasyTier P2P VPN（虚拟网卡 + NAT 穿透；ZL2 Terracotta 同架构）</span></div>
    <p class="hint">
      状态说明：联机依赖 VPN 服务与邀请码协议，属原生层能力；架构位与本页已按
      ZL2 MultiplayerScreen 建好，后端接入后在同一页面交付建房/加入/玩家列表。
    </p>
  </div>

  <div class="card panel rise" style="--i:2">
    <div class="card-title-row">
      <Icon name="console" />
      <h3>当前可用联机方式</h3>
    </div>
    <div class="kv"><span class="kv-key">局域网</span><span class="kv-val">同一 WiFi 下：世界 → 对局域网开放，好友多人游戏直连</span></div>
    <div class="kv"><span class="kv-key">服务器</span><span class="kv-val">多人游戏 → 添加服务器地址（外网服务器不受影响）</span></div>
  </div>
</section>
