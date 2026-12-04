<script lang="ts">
  import { fade } from "svelte/transition";
  import Icon from "../components/Icon.svelte";
  import SkinModel3D from "../components/SkinModel3D.svelte";
  import {
    accountsState,
    addAccount,
    authlibDetect,
    authlibForm,
    authlibLogin,
    authlibProfiles,
    downloadAuthlibAgent,
    refreshAuthlib,
    removeAccount,
    saveAzureClientId,
    setSubTitle,
    startMsLogin,
    switchAccount,
    settingsState,
    toast,
  } from "../store.svelte";
  import { avatarLetter, avatarStyle } from "../format";
  import type { AccountEntry } from "../types";
  import { authlibSkinCached, type SkinInfo } from "../authlib-skin";

  /* 账号页 = 参照实现 AccountManageScreen 1:1（源码对照 b827540）：
     Row[ ActionsLayout (weight 3) | AccountsLayout (weight 7) ]
     - ActionsLayout = 玩家皮肤模型预览 +「添加账号」按钮；
     - AccountsLayout = 账号卡列表（单选圆点 + 头像 + 用户名 + 账号类型 +
       操作：皮肤管理 / 刷新 / 复制 UUID / 删除）；
     - 登录 = 弹窗内三方式（离线 / 微软设备码 / authlib 外置）；
     - v0.2.42 皮肤管理 = 本地皮肤上传（PNG → 本机 Yggdrasil 皮肤服务，
       authlib-injector 注入，离线/微软账号实装）。 */

  $effect(() => {
    setSubTitle("");
  });

  let newName = $state("");
  let adding = $state(false);

  let authlibServer = $state("");
  let authlibUser = $state("");
  let authlibPass = $state("");
  /* v0.2.38：多角色账号 —— 服务器返回多个 availableProfiles 时按名选。 */
  let authlibProfile = $state("");
  /* v0.2.43：登录 busy 态（此前点击无反馈 + 失败静默 = 「完全用不了」观感） */
  let authlibBusy = $state(false);
  /* v0.2.43：内置外置服务器列表（authlib-injector 生态常用站，其余任意
   * 根域名可自动探测）；社区镜像/自建站直接填地址即可。 */
  const AUTHLIB_SERVERS = [
    { name: "LittleSkin", url: "https://littleskin.cn/api/yggdrasil" },
    { name: "MUA 皮肤站", url: "https://skin.mualliance.ltd/api/yggdrasil" },
  ];

  /* 登录方式弹窗（参照实现 LoginMenuOperation）：离线 / 微软 / authlib */
  type LoginMethod = "offline" | "microsoft" | "authlib";
  let loginOpen = $state(false);
  let loginMethod = $state<LoginMethod>("offline");

  /* 微软登录一次性配置（参照实现/FCL 内置凭据不暴露；本项目凭据由使用者自备） */
  let azureInput = $state("");

  /* v0.2.42 皮肤管理弹窗状态（v0.2.52 增披风：capeUrl 预览/上传/清除）。
     SkinInfo 类型自 lib/authlib-skin.ts 引入（v0.2.55 authlib 远程拉取共用）。 */
  let skinOpen = $state(false);
  let skinTarget = $state<{ uuid: string; username: string } | null>(null);
  let skinInfo = $state<SkinInfo>({ model: null, dataUrl: null, capeUrl: null });
  let skinModel = $state("classic");
  let skinBusy = $state(false);
  let skinInput = $state<HTMLInputElement | null>(null);
  let capeInput = $state<HTMLInputElement | null>(null);

  /** v0.2.55 authlib 外置登录账号皮肤补全：get_account_skin 只读本地落盘皮肤
   *  （离线/微软上传通道），authlib 账号从未上传 → dataUrl 恒空 = 预览无模型。
   *  本地未配置时从其 Yggdrasil 服务器拉 profile 纹理（littleskin 即
   *  /api/yggdrasil/sessionserver/session/minecraft/profile/<uuid>?unsigned=false），
   *  会话内缓存只拉一次；失败静默保留原 info = 默认形象，不阻塞 UI。
   *  优先级：本地已上传皮肤 > 服务器纹理（与 get_account_skin 语义一致）。 */
  async function resolveAuthlibSkin(
    acc: AccountEntry | undefined,
    info: SkinInfo,
  ): Promise<SkinInfo> {
    if (info.dataUrl || acc?.kind !== "authlib" || !acc.authlibServer) return info;
    const remote = await authlibSkinCached(acc.uuid, acc.authlibServer);
    return remote ?? info;
  }

  async function openSkin(uuid: string, username: string) {
    skinTarget = { uuid, username };
    skinOpen = true;
    skinBusy = true;
    skinInfo = { model: null, dataUrl: null, capeUrl: null };
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const r = await invoke<SkinInfo>("get_account_skin", { uuid });
      // v0.2.52：get_account_skin 返回附 capeUrl（可能无皮肤但有披风），直接透传。
      let info: SkinInfo = { model: r.model ?? null, dataUrl: r.dataUrl ?? null, capeUrl: r.capeUrl ?? null };
      // v0.2.55：authlib 账号本地未上传 → 从外置服务器拉 profile 纹理补全。
      info = await resolveAuthlibSkin(accountsState.list.find((a) => a.uuid === uuid), info);
      skinInfo = info;
      skinModel = info.model === "slim" ? "slim" : "classic";
    } catch {
      /* 无皮肤/失败按空处理 */
    } finally {
      skinBusy = false;
    }
  }

  async function onSkinPicked(e: Event) {
    const input = e.target as HTMLInputElement;
    const file = input.files?.[0];
    if (!file || !skinTarget) return;
    skinBusy = true;
    try {
      const buf = new Uint8Array(await file.arrayBuffer());
      let bin = "";
      for (let i = 0; i < buf.length; i += 0x8000) {
        bin += String.fromCharCode(...buf.subarray(i, i + 0x8000));
      }
      const bytes = Array.from(buf);
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("set_account_skin", { uuid: skinTarget.uuid, model: skinModel, bytes });
      skinInfo = { ...skinInfo, model: skinModel, dataUrl: `data:image/png;base64,${btoa(bin)}` };
      toast("皮肤已保存（下次启动生效）", "ok");
    } catch (err) {
      toast(String(err), "err");
    } finally {
      skinBusy = false;
      input.value = "";
    }
  }

  /* v0.2.52 披风上传/清除：与皮肤同构（分块 btoa 造 data URL 即时预览，
   * 字节数组走 invoke；落盘在 quartz-core::skin::save_cape）。*/
  async function onCapePicked(e: Event) {
    const input = e.target as HTMLInputElement;
    const file = input.files?.[0];
    if (!file || !skinTarget) return;
    skinBusy = true;
    try {
      const buf = new Uint8Array(await file.arrayBuffer());
      let bin = "";
      for (let i = 0; i < buf.length; i += 0x8000) {
        bin += String.fromCharCode(...buf.subarray(i, i + 0x8000));
      }
      const bytes = Array.from(buf);
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("set_account_cape", { uuid: skinTarget.uuid, bytes });
      // 保留皮肤字段只更新披风（皮肤与披风互不依赖）。
      skinInfo = { ...skinInfo, capeUrl: `data:image/png;base64,${btoa(bin)}` };
      toast("披风已保存（下次启动生效）", "ok");
    } catch (err) {
      toast(String(err), "err");
    } finally {
      skinBusy = false;
      input.value = "";
    }
  }

  async function clearCape() {
    if (!skinTarget) return;
    skinBusy = true;
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("clear_account_cape", { uuid: skinTarget.uuid });
      skinInfo = { ...skinInfo, capeUrl: null };
      toast("披风已清除", "ok");
    } catch (err) {
      toast(String(err), "err");
    } finally {
      skinBusy = false;
    }
  }

  async function clearSkin() {
    if (!skinTarget) return;
    skinBusy = true;
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("clear_account_skin", { uuid: skinTarget.uuid });
      // 披风与皮肤互不依赖：清皮肤不动披风字段。
      skinInfo = { ...skinInfo, model: null, dataUrl: null };
      toast("皮肤已清除", "ok");
    } catch (err) {
      toast(String(err), "err");
    } finally {
      skinBusy = false;
    }
  }

  const confirmArmed = $state<{ uuid: string | null }>({ uuid: null });
  let armTimer: number | undefined;

  const current = $derived(accountsState.list.find((a) => a.selected) ?? null);

  // ---- v0.2.45 账号 3D 皮肤模型预览（参照皮肤站 skinview3d）----
  // 当前账号皮肤（get_account_skin：本地上传皮肤 / 皮肤站 textures）。
  let curSkin = $state<SkinInfo>({ model: null, dataUrl: null, capeUrl: null });
  let curSkinLoading = $state(false);
  $effect(() => {
    const acc = current;
    if (!acc) {
      curSkin = { model: null, dataUrl: null, capeUrl: null };
      return;
    }
    curSkinLoading = true;
    (async () => {
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        const r = await invoke<SkinInfo>("get_account_skin", { uuid: acc.uuid });
        let info: SkinInfo = { model: r.model ?? null, dataUrl: r.dataUrl ?? null, capeUrl: r.capeUrl ?? null };
        // v0.2.55：authlib 账号本地未上传 → 外置服务器 profile 纹理补全（缓存/静默）。
        if (!info.dataUrl) info = await resolveAuthlibSkin(acc, info);
        curSkin = info;
      } catch {
        curSkin = { model: null, dataUrl: null, capeUrl: null };
      } finally {
        curSkinLoading = false;
      }
    })();
  });

  /** 默认 Steve 皮肤（64x64 程序化生成）：未配置皮肤时预览模型不空白 ——
   *  头(发/脸/眼/嘴) + 青色上衣 + 蓝裤 + 肤色手臂，与游戏内默认形象一致。 */
  function defaultSkinDataUrl(): string {
    const c = document.createElement("canvas");
    c.width = 64;
    c.height = 64;
    const g = c.getContext("2d");
    if (!g) return "";
    const skin = "#b58b67";
    const hair = "#3b2a1e";
    const shirt = "#00a8a8";
    const pants = "#4a3fa3";
    const shoe = "#555555";
    // 头 6 面（uv 0,0）：top/bottom=发色，right/left/back=发+肤，front=脸
    g.fillStyle = hair; g.fillRect(8, 0, 8, 8); g.fillRect(16, 0, 8, 8);
    g.fillRect(0, 8, 8, 8); g.fillRect(16, 8, 8, 8); g.fillRect(24, 8, 8, 8);
    g.fillStyle = skin; g.fillRect(8, 8, 8, 8);
    g.fillStyle = hair; g.fillRect(8, 8, 8, 2);
    g.fillStyle = "#ffffff"; g.fillRect(9, 11, 2, 1); g.fillRect(13, 11, 2, 1);
    g.fillStyle = "#3a3ecf"; g.fillRect(10, 11, 1, 1); g.fillRect(13, 11, 1, 1);
    g.fillStyle = "#8a5c3f"; g.fillRect(11, 12, 2, 1); g.fillRect(10, 13, 4, 1);
    // 身体（16,16）：前=青衫
    g.fillStyle = shirt;
    g.fillRect(16, 16, 24, 16); g.fillRect(20, 20, 8, 12); g.fillRect(28, 20, 4, 12);
    g.fillStyle = skin; g.fillRect(20, 20, 8, 1);
    // 右臂（40,16）/左臂（32,48）：肤色
    g.fillStyle = skin; g.fillRect(40, 16, 16, 16); g.fillRect(32, 48, 16, 16);
    // 右腿（0,16）/左腿（16,48）：裤 + 鞋
    g.fillStyle = pants; g.fillRect(0, 16, 16, 16); g.fillRect(16, 48, 16, 16);
    g.fillStyle = shoe; g.fillRect(0, 28, 16, 4); g.fillRect(16, 60, 16, 4);
    return c.toDataURL("image/png");
  }
  const defaultSkin = $derived(defaultSkinDataUrl());

  async function submitAdd() {
    if (!newName.trim()) {
      accountsState.error = "请输入用户名";
      return;
    }
    adding = true;
    const ok = await addAccount(newName.trim());
    if (ok) newName = "";
    adding = false;
  }

  function armDelete(uuid: string, username: string, btn: HTMLButtonElement) {
    if (confirmArmed.uuid === uuid) {
      void removeAccount(uuid, username);
      confirmArmed.uuid = null;
      return;
    }
    confirmArmed.uuid = uuid;
    btn.textContent = "确认删除？";
    window.clearTimeout(armTimer);
    armTimer = window.setTimeout(() => {
      confirmArmed.uuid = null;
      btn.textContent = "删除";
    }, 3000);
  }

  async function submitAuthlib() {
    if (authlibBusy) return;
    authlibBusy = true;
    try {
      // v0.2.43：服务器自动探测 —— 填根域名（如 littleskin.cn）也能用：
      // 补 https:// 后试 / 与 /api/yggdrasil 候选，命中 Yggdrasil 元数据即回填
      // 规范化 API 根；探测失败原样提交（登录时报错可见）。
      const raw = authlibServer.trim();
      if (raw && !raw.startsWith("http")) {
        const detected = await authlibDetect(raw);
        if (detected) authlibServer = detected;
      }
      const ok = await authlibLogin(authlibServer.trim(), authlibUser.trim(), authlibPass, authlibProfile);
      if (ok) {
        loginOpen = false;
        authlibPass = "";
        authlibProfile = "";
      }
    } finally {
      authlibBusy = false;
    }
  }

  function copyUuid(uuid: string) {
    navigator.clipboard?.writeText(uuid).then(
      () => toast("已复制账号 UUID", "ok"),
      () => toast(uuid),
    );
  }
</script>

<section class="page">
  <div class="acc-layout rise" style="--i:0">
    <!-- ActionsLayout（参照实现 weight 3）：皮肤模型预览 + 添加账号 -->
    <div class="card panel acc-actions">
      <div class="acc-preview" class:empty={!current}>
        {#if current}
          <SkinModel3D dataUrl={curSkin.dataUrl ?? defaultSkin} model={curSkin.model === "slim" ? "slim" : "classic"} capeUrl={curSkin.capeUrl} height={240} />
          <div class="acc-preview-name">{current.username}</div>
          <div class="acc-preview-note">
            {current.kind === "offline" ? "离线账号" : current.kind === "microsoft" ? "微软账号" : "外置登录账号"}
            · 拖拽旋转 / 双指缩放 · {curSkinLoading ? "皮肤加载中…" : curSkin.dataUrl ? "已配置皮肤" : "默认形象"}{curSkin.capeUrl ? " · 已配置披风" : ""}
          </div>
        {:else}
          <SkinModel3D dataUrl={defaultSkin} model="classic" height={240} />
          <div class="acc-preview-name">未选择账号</div>
          <div class="acc-preview-note">添加账号后此处显示当前账号皮肤预览</div>
        {/if}
      </div>
      <button class="btn btn-primary acc-add" onclick={() => (loginOpen = true)}>添加账号</button>
    </div>

    <!-- AccountsLayout（参照实现 weight 7）：账号卡列表 -->
    <div class="acc-list">
      {#if accountsState.list.length === 0}
        <div class="card panel list-note acc-empty">还没有账号，先添加一个离线账号</div>
      {:else}
        {#each accountsState.list as a (a.uuid)}
          <div
            class="card panel acc-card"
            class:selected={a.selected}
            role="button"
            tabindex="0"
            onclick={() => !a.selected && switchAccount(a.uuid, a.username)}
            onkeydown={(e) => (e.key === "Enter" || e.key === " ") && !a.selected && switchAccount(a.uuid, a.username)}
          >
            <span class="acc-radio" aria-hidden="true"></span>
            <span class="avatar" style={avatarStyle(a.uuid)}>{avatarLetter(a.username)}</span>
            <div class="acc-info">
              <div class="acc-name">{a.username}</div>
              <div class="acc-type">
                {a.kind === "offline" ? "离线账号" : a.kind === "microsoft" ? "微软账号" : "外置登录账号"}
              </div>
            </div>
            <div class="acc-actions-row" role="toolbar">
              <!-- v0.2.55：3D 皮肤预览入口正经化（原 30px 裸图标 < 44px 移动端
                   最小热区，用户裁定「按钮能不能写好点」）→ 图标+文案按钮。 -->
              <button
                class="acc-skin-btn"
                title="皮肤管理与 3D 预览"
                onclick={() => openSkin(a.uuid, a.username)}
              >
                <Icon name="user" />
                <span class="acc-skin-btn-text">皮肤管理</span>
              </button>
              <button class="acc-act" title="刷新" aria-label="刷新账号" onclick={() => void refreshAuthlib()}>
                <Icon name="refresh" />
              </button>
              <button class="acc-act" title="复制 UUID" aria-label="复制 UUID" onclick={() => copyUuid(a.uuid)}>
                <Icon name="note" />
              </button>
              <button
                class="acc-act danger"
                title="删除"
                onclick={(e) => {
                  e.stopPropagation();
                  armDelete(a.uuid, a.username, e.currentTarget);
                }}
              >删除</button>
            </div>
          </div>
        {/each}
      {/if}
    </div>
  </div>

  <!-- 登录方式弹窗（参照实现 LoginMenuOperation：离线 / 微软 / authlib） -->
  {#if loginOpen}
    <div class="dlg-scrim" onclick={() => (loginOpen = false)}></div>
    <div class="dlg login-dlg card panel" transition:fade={{ duration: 160 }}>
      <div class="dlg-tabs">
        {#each [{ id: "offline", label: "离线账号" }, { id: "microsoft", label: "微软账号" }, { id: "authlib", label: "外置登录" }] as m (m.id)}
          <button
            class="chip"
            class:active={loginMethod === m.id}
            onclick={() => (loginMethod = m.id as LoginMethod)}
          >{m.label}</button>
        {/each}
      </div>

      {#if loginMethod === "offline"}
        <div class="add-row">
          <input
            maxlength="16"
            placeholder="输入用户名（3-16 位字母 / 数字 / 下划线）"
            autocomplete="off"
            bind:value={newName}
            onkeydown={(e) => e.key === "Enter" && submitAdd()}
          />
          <button class="btn btn-primary" disabled={adding} onclick={submitAdd}>添加</button>
        </div>
      {:else if loginMethod === "microsoft"}
        <p class="page-sub">设备码流程：验证代码自动复制到剪贴板 → 浏览器完成授权 → 自动回到应用</p>
        {#if settingsState.azureState.startsWith("未配置")}
          <div class="alert alert-warn" style="margin-top:8px">
            首次使用微软登录需要配置一次 Azure Public Client ID（参照实现/FCL 为内置凭据；本项目凭据由使用者自备）。
            <div class="add-row" style="margin-top:8px">
              <input placeholder="Azure client_id（GUID）" autocomplete="off" bind:value={azureInput} />
              <button class="btn btn-sm btn-primary" onclick={() => saveAzureClientId(azureInput.trim())}>保存</button>
            </div>
          </div>
        {/if}
        <button class="btn btn-primary" style="margin-top:10px" onclick={startMsLogin}>开始微软登录</button>
        {#if settingsState.msPrompt}
          <div class="alert alert-warn" transition:fade>{settingsState.msPrompt}</div>
        {/if}
        {#if settingsState.msResult}
          <div class="alert alert-{settingsState.msResult.ok ? 'ok' : 'error'}" transition:fade>
            {settingsState.msResult.text}
          </div>
        {/if}
      {:else}
        <div class="kv">
          <span class="kv-key">Agent</span>
          <span class="kv-val">{settingsState.authlibState}</span>
          <button class="btn btn-sm btn-primary" onclick={downloadAuthlibAgent}>下载 agent</button>
        </div>
        <div class="add-row" style="margin-top:10px">
          <input
            placeholder="认证服务器地址（填根域名如 littleskin.cn 也能自动识别）"
            autocomplete="off"
            bind:value={authlibServer}
          />
        </div>
        <div class="dlg-tabs" style="margin-top:6px">
          {#each AUTHLIB_SERVERS as s}
            <button class="chip" class:active={authlibServer === s.url} onclick={() => (authlibServer = s.url)}>{s.name}</button>
          {/each}
        </div>
        <div class="add-row" style="margin-top:10px">
          <input placeholder="邮箱或用户名" autocomplete="off" bind:value={authlibUser} />
          <input type="password" placeholder="密码" autocomplete="off" bind:value={authlibPass} />
        </div>
        {#if authlibProfiles.list.length > 1}
          <!-- v0.2.43：多角色账号出角色选择器（此前只会报错列名字，无处可选） -->
          <div class="dlg-tabs" style="margin-top:8px">
            {#each authlibProfiles.list as p}
              <button class="chip" class:active={authlibProfiles.selected === p.name} onclick={() => (authlibProfiles.selected = p.name)}>{p.name}</button>
            {/each}
          </div>
          <p class="hint" style="margin-top:4px">该账号有 {authlibProfiles.list.length} 个角色，选择后点击登录。</p>
        {:else}
          <div class="add-row" style="margin-top:8px">
            <input
              placeholder="角色名（可选；账号有多角色时填）"
              autocomplete="off"
              bind:value={authlibProfile}
            />
          </div>
        {/if}
        <div class="add-row" style="margin-top:8px">
          <button class="btn btn-primary" disabled={authlibBusy || authlibProfiles.loading} onclick={submitAuthlib}>
            {authlibBusy || authlibProfiles.loading ? "登录中…" : "登录"}
          </button>
        </div>
        <p class="hint" style="margin-top:6px">
          登录成功后启动会自动下载 authlib-injector agent（无需手动）。
        </p>
        {#if authlibForm.error}
          <div class="alert alert-error" transition:fade>{authlibForm.error}</div>
        {/if}
      {/if}

      {#if accountsState.error}
        <div class="alert alert-error" transition:fade>{accountsState.error}</div>
      {/if}

      <div class="dlg-foot">
        <button class="btn btn-sm btn-ghost" onclick={() => (loginOpen = false)}>关闭</button>
      </div>
    </div>
  {/if}

  <!-- v0.2.42 皮肤管理弹窗（本地皮肤上传 + 模型选择 + 清除） -->
  {#if skinOpen && skinTarget}
    <div class="dlg-scrim" onclick={() => (skinOpen = false)}></div>
    <div class="dlg skin-dlg card panel" transition:fade={{ duration: 160 }}>
      <div class="card-title-row">
        <Icon name="user" />
        <h3>皮肤管理 · {skinTarget.username}</h3>
      </div>
      <p class="page-sub">
        本地皮肤经内置 Yggdrasil 皮肤服务（authlib-injector）注入游戏，
        离线/微软账号均生效；第三方服务器与原版多人皮肤不变。
      </p>
      <div class="skin-preview">
        <SkinModel3D dataUrl={skinInfo.dataUrl ?? defaultSkin} model={skinModel} capeUrl={skinInfo.capeUrl} height={210} />
        <div class="skin-badges">
          {#if skinInfo.dataUrl}
            <span class="badge badge-ok">已配置（{skinInfo.model === "slim" ? "纤细" : "经典"}）</span>
          {:else}
            <span class="badge badge-dim">未配置（游戏内默认形象）</span>
          {/if}
          {#if skinInfo.capeUrl}
            <span class="badge badge-ok">披风已配置</span>
          {:else}
            <span class="badge badge-dim">披风未配置</span>
          {/if}
        </div>
      </div>
      <div class="dlg-tabs">
        <button class="chip" class:active={skinModel === "classic"} onclick={() => (skinModel = "classic")}>经典（Steve）</button>
        <button class="chip" class:active={skinModel === "slim"} onclick={() => (skinModel = "slim")}>纤细（Alex）</button>
      </div>
      <input
        bind:this={skinInput}
        type="file"
        accept="image/png,.png"
        style="display:none"
        onchange={onSkinPicked}
      />
      <input
        bind:this={capeInput}
        type="file"
        accept="image/png,.png"
        style="display:none"
        onchange={onCapePicked}
      />
      <div class="ops-row" style="display:flex;gap:8px;flex-wrap:wrap">
        <button class="btn btn-sm btn-primary" disabled={skinBusy} onclick={() => skinInput?.click()}>
          {skinBusy ? "处理中…" : "上传 / 更换皮肤 PNG"}
        </button>
        <button class="btn btn-sm btn-primary" disabled={skinBusy} onclick={() => capeInput?.click()}>
          上传披风 PNG
        </button>
        {#if skinInfo.dataUrl}
          <button class="btn btn-sm btn-danger" disabled={skinBusy} onclick={clearSkin}>清除皮肤</button>
        {/if}
        {#if skinInfo.capeUrl}
          <button class="btn btn-sm btn-danger" disabled={skinBusy} onclick={clearCape}>清除披风</button>
        {/if}
        <button class="btn btn-sm btn-ghost" onclick={() => (skinOpen = false)}>关闭</button>
      </div>
    </div>
  {/if}
</section>

<style>
  /* 参照实现 Row[ ActionsLayout 3 | AccountsLayout 7 ] */
  .acc-layout {
    display: flex;
    gap: 14px;
    align-items: stretch;
  }
  .acc-actions {
    flex: 0 0 30%;
    min-width: 180px;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .acc-preview {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 8px;
    padding: 18px 12px;
    border-radius: var(--r-md, 12px);
    background: var(--bg-inset);
    min-height: 140px;
    text-align: center;
  }
  .acc-avatar { width: 64px; height: 64px; font-size: 26px; }
  .acc-preview-name { font-weight: 800; font-size: 15px; }
  .acc-preview-note { font-size: 11.5px; color: var(--text-faint); line-height: 1.5; }
  .acc-add { width: 100%; }
  .acc-list {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .acc-empty { padding: 28px 16px; text-align: center; color: var(--text-faint); }
  .acc-card {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 12px 14px;
    text-align: left;
    cursor: pointer;
    border-color: var(--border-dim);
  }
  .acc-card.selected { border-color: var(--primary, var(--accent)); }
  .acc-radio {
    width: 18px;
    height: 18px;
    border-radius: 999px;
    border: 2px solid var(--text-faint);
    flex: none;
    position: relative;
  }
  .acc-card.selected .acc-radio { border-color: var(--primary, var(--accent)); }
  .acc-card.selected .acc-radio::after {
    content: "";
    position: absolute;
    inset: 3px;
    border-radius: 999px;
    background: var(--primary, var(--accent));
  }
  .acc-info { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 2px; }
  .acc-name { font-weight: 700; font-size: 14px; }
  .acc-type { font-size: 11.5px; color: var(--text-faint); }
  .acc-actions-row { display: flex; align-items: center; gap: 6px; flex: none; }
  /* v0.2.55：3D 皮肤预览入口 = 图标 + 文案正经按钮（原 30px 裸图标过小），
     设计语言对齐 .btn/.btn-ghost：token 配色 + hover/active/disabled 全态，
     视觉 40px 高、热区经 ::after 外扩至 ≥44px（移动端最小热区）。 */
  .acc-skin-btn {
    position: relative;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    min-height: 40px;
    padding: 0 12px;
    border-radius: var(--r-sm, 12px);
    border: var(--border-w, 1px) solid var(--border-dim);
    background: var(--bg-panel);
    color: var(--text);
    font-family: inherit;
    font-size: 12.5px;
    font-weight: 700;
    white-space: nowrap;
    cursor: pointer;
    transition:
      background-color var(--motion-fast, 140ms) var(--ease-out, ease-out),
      border-color var(--motion-fast, 140ms) var(--ease-out, ease-out),
      transform var(--motion-fast, 140ms) var(--ease-out, ease-out);
  }
  .acc-skin-btn::after {
    /* ≥44px 命中热区外扩（伪元素不可见，只吃点击） */
    content: "";
    position: absolute;
    inset: -2px;
    border-radius: inherit;
  }
  .acc-skin-btn:hover { background: var(--bg-hover); border-color: var(--border); }
  .acc-skin-btn:active { transform: var(--btn-active-t, scale(0.97)); }
  .acc-skin-btn:disabled { opacity: 0.42; cursor: not-allowed; transform: none; }
  .acc-skin-btn:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
  .acc-skin-btn :global(.icon) { width: 16px; height: 16px; color: var(--accent); flex: none; }
  .acc-act {
    position: relative;
    display: flex;
    align-items: center;
    justify-content: center;
    width: 40px;
    height: 40px;
    border-radius: var(--r-sm, 12px);
    border: none;
    background: transparent;
    color: var(--text-dim);
    cursor: pointer;
    font-size: 11px;
    transition:
      background-color var(--motion-fast, 140ms) var(--ease-out, ease-out),
      color var(--motion-fast, 140ms) var(--ease-out, ease-out),
      transform var(--motion-fast, 140ms) var(--ease-out, ease-out);
  }
  .acc-act::after {
    /* 原命中区仅 30px < 移动端 44px 下限：热区外扩补齐 */
    content: "";
    position: absolute;
    inset: -2px;
    border-radius: inherit;
  }
  .acc-act:hover { background: var(--bg-hover); color: var(--text); }
  .acc-act:active { transform: var(--btn-active-t, scale(0.94)); }
  .acc-act:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
  .acc-act.danger { color: var(--err); width: auto; padding: 0 10px; font-weight: 700; }
  .acc-act :global(.icon) { width: 18px; height: 18px; }

  @media (max-width: 540px) {
    .acc-layout { flex-direction: column; }
    /* v0.2.50：竖屏恢复（fullSensor，v0.2.38）后手机竖屏必命中本断点。
       此前 `.acc-actions { flex-direction: row }` 把 3D 预览与「添加账号」
       按钮横排抢宽 —— flex:1 的预览被挤到 min-content（实测 48px），叠加
       SkinModel3D 固定 fov 的横向裁剪 = 整块空白（实机「皮肤 3D 预览无法
       正常使用」根因）。恢复上下堆叠：预览全宽 + 按钮底部全宽。 */
    .acc-preview { min-height: 0; }
    /* v0.2.55：窄屏账号卡横排宽度吃紧 —— 皮肤管理按钮收成 40px 图标态
       （title/aria 保留语义，热区仍 ≥44px）；宽屏（横屏/平板）显示全文案。 */
    .acc-skin-btn { padding: 0 10px; }
    .acc-skin-btn-text { display: none; }
  }

  /* 登录方式弹窗（参照实现 LoginMenuOperation 位置语义） */
  .dlg-scrim {
    position: fixed;
    inset: 0;
    background: rgba(0, 0, 0, 0.35);
    z-index: 90;
  }
  .login-dlg {
    position: fixed;
    left: 50%;
    top: 50%;
    transform: translate(-50%, -50%);
    width: min(420px, 92vw);
    max-height: 86vh;
    overflow-y: auto;
    z-index: 91;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .dlg-tabs { display: flex; gap: 6px; flex-wrap: wrap; }
  .dlg-foot { display: flex; justify-content: flex-end; }

  /* v0.2.42 皮肤弹窗 */
  .skin-dlg {
    position: fixed;
    left: 50%;
    top: 50%;
    transform: translate(-50%, -50%);
    width: min(400px, 92vw);
    max-height: 86vh;
    overflow-y: auto;
    z-index: 91;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .skin-preview {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    padding: 14px;
    border-radius: var(--r-md, 12px);
    background: var(--bg-inset);
  }
  .skin-preview img {
    width: 160px;
    image-rendering: pixelated;
    border-radius: 6px;
  }
  /* v0.2.52：皮肤/披风状态徽章并排（弹窗窄屏不挤断） */
  .skin-badges {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    justify-content: center;
  }
</style>
