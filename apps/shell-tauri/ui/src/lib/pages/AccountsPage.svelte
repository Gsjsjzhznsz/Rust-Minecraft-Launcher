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
       authlib-injector 注入，离线/微软账号实装）；
     - v0.2.57 预览卡重设计 = 四段信息层次：卡片头（「玩家预览」标题 +
       当前账号身份行 + 模型徽章 classic/slim）→ 画布区（加载态 chip 覆盖，
       不遮底部工具条）→ 来源信息行（皮肤来源 本地上传/皮肤站/默认形象 +
       披风状态 + 回退说明）→ 操作行（上传/移除皮肤、换/移除披风，复用
       皮肤管理弹窗同一套 handler / invoke 接线）。 */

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
      skinModel = info.model === "slim" ? "slim" : info.model === "classic" ? "classic" : defaultModelForUuid(uuid);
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
      // v0.2.57：操作对象是当前预览账号时回读刷新预览卡（纯前端状态同步）。
      refreshPreviewIfCurrent(skinTarget.uuid);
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
      refreshPreviewIfCurrent(skinTarget.uuid);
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
      refreshPreviewIfCurrent(skinTarget.uuid);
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
      skinModel = defaultModelForUuid(skinTarget.uuid);
      toast("皮肤已清除", "ok");
      refreshPreviewIfCurrent(skinTarget.uuid);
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
  // v0.2.57 预览卡信息层次重设计：皮肤来源独立成态（本地上传 / 皮肤站 /
  // 默认形象），驱动来源徽章与回退说明；装载管线抽成 loadPreviewSkin，
  // effect 首跑与卡片/弹窗操作成功后的回读共用同一入口。
  type SkinSource = "local" | "server" | "default";
  let curSkin = $state<SkinInfo>({ model: null, dataUrl: null, capeUrl: null });
  let curSkinSource = $state<SkinSource>("default");
  let curSkinLoading = $state(false);
  /** v0.2.58：get_account_skin 附带的拉取失败原因（皮肤站不可达/未上传/缺服务器）
   *  —— 此前全静默回退 Steve，用户以为「第三方账号没皮肤」是无解 bug。 */
  let curSkinNote = $state("");

  function kindLabel(kind: string): string {
    return kind === "offline" ? "离线账号" : kind === "microsoft" ? "微软账号" : "外置登录账号";
  }
  /** authlib API 根 → 站点 host（身份行展示皮肤来自哪个皮肤站）。 */
  function hostOf(url: string): string {
    try {
      return new URL(url).host;
    } catch {
      return url;
    }
  }

  /** 当前账号皮肤装载（v0.2.58：后端 get_account_skin 对 authlib 账号
   *  已由 Rust 侧直连皮肤站拉取落盘，返回 source/note；前端旧拉取链仅作
   *  demo 态兑底）。切换账号后的过期响应按 uuid 丢弃，不回写旧账号数据。 */
  async function loadPreviewSkin(acc: AccountEntry) {
    const uuid = acc.uuid;
    curSkinLoading = true;
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const r = await invoke<
        SkinInfo & { source?: string | null; note?: string | null }
      >("get_account_skin", { uuid });
      if (current?.uuid !== uuid) return;
      const info: SkinInfo = {
        model: r.model ?? null,
        dataUrl: r.dataUrl ?? null,
        capeUrl: r.capeUrl ?? null,
      };
      let src: SkinSource =
        r.source === "local" || r.source === "server"
          ? r.source
          : info.dataUrl
            ? "local"
            : "default";
      let note = typeof r.note === "string" ? r.note : "";
      // 兑底：后端未拉到且无诊断信息（旧版后端/demo 态）→ 保留旧前端链重试一次。
      if (!info.dataUrl && src === "default" && acc.kind === "authlib" && !note) {
        const remote = await resolveAuthlibSkin(acc, info);
        if (current?.uuid !== uuid) return;
        if (remote.dataUrl) {
          Object.assign(info, remote);
          src = "server";
          note = "";
        }
      }
      curSkin = info;
      curSkinSource = src;
      curSkinNote = src === "default" ? note : "";
    } catch {
      if (current?.uuid !== uuid) return;
      curSkin = { model: null, dataUrl: null, capeUrl: null };
      curSkinSource = "default";
      curSkinNote = "";
    } finally {
      if (current?.uuid === uuid) curSkinLoading = false;
    }
  }

  $effect(() => {
    const acc = current;
    if (!acc) {
      curSkin = { model: null, dataUrl: null, capeUrl: null };
      curSkinSource = "default";
      curSkinLoading = false;
      curSkinNote = "";
      return;
    }
    void loadPreviewSkin(acc);
  });

  /** 卡片/弹窗皮肤操作成功后，若对象是当前预览账号则回读刷新预览
   *  （同一 get_account_skin 通道；纯前端状态同步，不改 invoke 语义）。 */
  function refreshPreviewIfCurrent(uuid: string) {
    if (current && current.uuid === uuid) void loadPreviewSkin(current);
  }

  /* v0.2.57 预览卡快捷操作：与皮肤管理弹窗共用同一隐藏 file input 和
     同一套 handler / invoke 接线（set/clear_account_skin|cape），仅前置
     对齐 skinTarget / skinModel —— 上传模型跟随当前预览的模型类型。 */
  function cardPickSkin() {
    if (!current || skinBusy) return;
    skinTarget = { uuid: current.uuid, username: current.username };
    skinModel = curSkin.model === "slim" ? "slim" : "classic";
    skinInput?.click();
  }
  function cardPickCape() {
    if (!current || skinBusy) return;
    skinTarget = { uuid: current.uuid, username: current.username };
    capeInput?.click();
  }
  function cardClearSkin() {
    if (!current || skinBusy) return;
    skinTarget = { uuid: current.uuid, username: current.username };
    void clearSkin();
  }
  function cardClearCape() {
    if (!current || skinBusy) return;
    skinTarget = { uuid: current.uuid, username: current.username };
    void clearCape();
  }

  /* 来源徽章（获取中 / 本地上传 / 皮肤站 / 默认形象）与回退说明文案 */
  const curSourceBadge = $derived.by(() => {
    if (curSkinLoading) return { cls: "badge-dim", label: "获取中…" };
    if (curSkinSource === "local") return { cls: "badge-ok", label: "本地上传" };
    if (curSkinSource === "server") return { cls: "badge-info", label: "皮肤站" };
    return { cls: "badge-dim", label: "默认形象" };
  });
  const curSourceNote = $derived.by(() => {
    if (curSkinLoading || !current || curSkinSource !== "default") return "";
    if (curSkinNote) return curSkinNote;
    return current.kind === "authlib"
      ? "未获取到皮肤，展示默认形象；可上传本地皮肤或稍后重试。"
      : "未上传皮肤，展示游戏内默认形象。";
  });
  /** Minecraft Java 版官方规则：按 UUID 4 组 32 位异或奇偶决定离线/默认角色模型
   *  （奇数为纤细 Alex，偶数为经典 Steve）。 */
  function isAlexUuid(uuid: string | null | undefined): boolean {
    if (!uuid) return false;
    const hex = uuid.replace(/-/g, "");
    if (hex.length !== 32) return false;
    const w0 = parseInt(hex.slice(0, 8), 16) | 0;
    const w1 = parseInt(hex.slice(8, 16), 16) | 0;
    const w2 = parseInt(hex.slice(16, 24), 16) | 0;
    const w3 = parseInt(hex.slice(24, 32), 16) | 0;
    return (((w0 ^ w1 ^ w2 ^ w3) & 1) === 1);
  }
  function defaultModelForUuid(uuid: string | null | undefined): "classic" | "slim" {
    return isAlexUuid(uuid) ? "slim" : "classic";
  }

  /** 默认 Steve 皮肤（64x64 含短袖与 3D 外层发丝/袖口细节）。 */
  function defaultSteveDataUrl(): string {
    const c = document.createElement("canvas");
    c.width = 64;
    c.height = 64;
    const g = c.getContext("2d");
    if (!g) return "";
    const skin = "#c69673";
    const hair = "#3a2618";
    const hairDark = "#2d1d12";
    const shirt = "#00a8a8";
    const shirtDark = "#008d8d";
    const pants = "#423896";
    const shoe = "#5b5b5b";
    // 头内层 (0,0)
    g.fillStyle = hair;
    g.fillRect(8, 0, 8, 8); g.fillRect(16, 0, 8, 8);
    g.fillRect(0, 8, 8, 8); g.fillRect(16, 8, 8, 8); g.fillRect(24, 8, 8, 8);
    g.fillStyle = skin;
    g.fillRect(8, 8, 8, 8);
    g.fillRect(0, 11, 8, 5); g.fillRect(16, 11, 8, 5); g.fillRect(24, 14, 8, 2);
    g.fillStyle = hair;
    g.fillRect(8, 8, 8, 2); g.fillRect(8, 10, 1, 1); g.fillRect(15, 10, 1, 1);
    g.fillRect(0, 10, 2, 2); g.fillRect(22, 10, 2, 2);
    g.fillStyle = "#ffffff"; g.fillRect(9, 11, 2, 1); g.fillRect(13, 11, 2, 1);
    g.fillStyle = "#3a3ecf"; g.fillRect(10, 11, 1, 1); g.fillRect(13, 11, 1, 1);
    g.fillStyle = "#9e6d4b"; g.fillRect(11, 12, 2, 1);
    g.fillStyle = "#6d442b"; g.fillRect(10, 13, 4, 1); g.fillRect(10, 14, 1, 1); g.fillRect(13, 14, 1, 1);
    g.fillStyle = "#8b5a3c"; g.fillRect(11, 14, 2, 1);
    // 头 3D 外层 (32,0)：发丝层次
    g.fillStyle = hairDark;
    g.fillRect(40, 0, 8, 8);
    g.fillRect(40, 8, 8, 1);
    g.fillRect(32, 8, 8, 2); g.fillRect(48, 8, 8, 2); g.fillRect(56, 8, 8, 5);
    // 身体内层 (16,16)
    g.fillStyle = shirt;
    g.fillRect(16, 16, 24, 16);
    g.fillStyle = shirtDark;
    g.fillRect(16, 30, 24, 2);
    g.fillStyle = skin;
    g.fillRect(22, 20, 4, 1); g.fillRect(23, 21, 2, 1);
    // 右臂 (40,16) / 左臂 (32,48)：上方青色短袖 + 下方肤色
    g.fillStyle = skin; g.fillRect(40, 16, 16, 16); g.fillRect(32, 48, 16, 16);
    g.fillStyle = shirt; g.fillRect(40, 16, 16, 8); g.fillRect(32, 48, 16, 8);
    // 3D 袖口外层 (40,32) / (48,48)
    g.fillStyle = shirtDark;
    g.fillRect(40, 39, 16, 1); g.fillRect(48, 55, 16, 1);
    // 右腿 (0,16) / 左腿 (16,48)：裤 + 鞋
    g.fillStyle = pants; g.fillRect(0, 16, 16, 16); g.fillRect(16, 48, 16, 16);
    g.fillStyle = shoe; g.fillRect(0, 29, 16, 3); g.fillRect(8, 16, 4, 4);
    g.fillRect(16, 61, 16, 3); g.fillRect(24, 48, 4, 4);
    applyPixelNoise(c, 101);
    return c.toDataURL("image/png");
  }

  /** 默认 Alex 皮肤（64x64 纤细 3px 臂、橘发绿衣长袖 + 3D 外层侧马尾与领口）。 */
  function defaultAlexDataUrl(): string {
    const c = document.createElement("canvas");
    c.width = 64;
    c.height = 64;
    const g = c.getContext("2d");
    if (!g) return "";
    const skin = "#f0c4a0";
    const hair = "#d67d34";
    const hairLight = "#e59348";
    const hairDark = "#b86122";
    const tunic = "#689f38";
    const tunicDark = "#528229";
    const belt = "#5d4037";
    const buckle = "#c9a84c";
    const pants = "#5c4636";
    const boot = "#6e645b";
    // 头内层 (0,0)
    g.fillStyle = hair;
    g.fillRect(8, 0, 8, 8); g.fillRect(16, 0, 8, 8);
    g.fillRect(0, 8, 8, 8); g.fillRect(16, 8, 8, 8); g.fillRect(24, 8, 8, 8);
    g.fillStyle = skin;
    g.fillRect(8, 8, 8, 8);
    g.fillRect(0, 12, 5, 4); g.fillRect(19, 12, 5, 4);
    g.fillStyle = hair;
    g.fillRect(8, 8, 8, 2); g.fillRect(8, 10, 2, 1); g.fillRect(15, 10, 1, 2);
    g.fillStyle = "#ffffff"; g.fillRect(9, 11, 2, 1); g.fillRect(13, 11, 2, 1);
    g.fillStyle = "#3b7a2a"; g.fillRect(10, 11, 1, 1); g.fillRect(13, 11, 1, 1);
    g.fillStyle = "#d19a7e"; g.fillRect(11, 13, 2, 1);
    // 头 3D 外层 (32,0)：橘发刘海与侧马尾
    g.fillStyle = hairLight;
    g.fillRect(40, 0, 8, 8);
    g.fillRect(40, 8, 6, 1);
    g.fillStyle = hairDark;
    g.fillRect(32, 8, 4, 5); g.fillRect(50, 8, 6, 6); g.fillRect(56, 8, 8, 7);
    // 身体内层 (16,16)：绿长袍 + 棕色腰带
    g.fillStyle = tunic;
    g.fillRect(16, 16, 24, 16);
    g.fillStyle = tunicDark;
    g.fillRect(20, 20, 8, 2);
    g.fillStyle = skin;
    g.fillRect(22, 20, 4, 1);
    g.fillStyle = belt;
    g.fillRect(16, 29, 24, 2);
    g.fillStyle = buckle;
    g.fillRect(23, 29, 2, 2);
    // 身体 3D 外层 (16,32)：侧马尾垂落肩部与下摆
    g.fillStyle = hair;
    g.fillRect(26, 36, 2, 4);
    g.fillStyle = tunicDark;
    g.fillRect(20, 46, 8, 2);
    // 右臂 (40,16,14,16) / 左臂 (32,48,14,16)：绿色长袖 + 肤色手部
    g.fillStyle = tunic; g.fillRect(40, 16, 14, 16); g.fillRect(32, 48, 14, 16);
    g.fillStyle = skin;
    g.fillRect(40, 29, 14, 3); g.fillRect(47, 16, 3, 4);
    g.fillRect(32, 61, 14, 3); g.fillRect(39, 48, 3, 4);
    // 3D 袖口外层
    g.fillStyle = tunicDark;
    g.fillRect(40, 44, 14, 1); g.fillRect(48, 60, 14, 1);
    // 右腿 (0,16) / 左腿 (16,48)：棕裤 + 靴
    g.fillStyle = pants; g.fillRect(0, 16, 16, 16); g.fillRect(16, 48, 16, 16);
    g.fillStyle = boot; g.fillRect(0, 29, 16, 3); g.fillRect(8, 16, 4, 4);
    g.fillRect(16, 61, 16, 3); g.fillRect(24, 48, 4, 4);
    applyPixelNoise(c, 202);
    return c.toDataURL("image/png");
  }

  /** 给程序化兜底贴图叠加原版风格的微弱像素明暗颗粒（避免未下客户端前显得过于平滑卡通）。 */
  function applyPixelNoise(c: HTMLCanvasElement, seed: number) {
    const g = c.getContext("2d");
    if (!g) return;
    const img = g.getImageData(0, 0, c.width, c.height);
    const d = img.data;
    for (let y = 0; y < c.height; y++) {
      for (let x = 0; x < c.width; x++) {
        const i = (y * c.width + x) * 4;
        if (d[i + 3] === 0) continue;
        // 避开眼睛与五官像素，保留清晰轮廓
        if (x >= 9 && x <= 14 && y >= 11 && y <= 14) continue;
        const h = Math.imul((x * 374761393 + y * 668265263 + seed) | 0, 1274126177);
        const delta = (((h >>> 24) & 31) - 16) * 0.65;
        d[i] = Math.max(0, Math.min(255, Math.round(d[i] + delta)));
        d[i + 1] = Math.max(0, Math.min(255, Math.round(d[i + 1] + delta)));
        d[i + 2] = Math.max(0, Math.min(255, Math.round(d[i + 2] + delta)));
      }
    }
    g.putImageData(img, 0, 0);
  }

  let vanillaDefaultSkins = $state<{ steve: string | null; alex: string | null }>({
    steve: null,
    alex: null,
  });
  $effect(() => {
    let cancelled = false;
    void (async () => {
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        const r = await invoke<{ steve?: string | null; alex?: string | null }>("get_default_skins");
        if (!cancelled && r) {
          vanillaDefaultSkins = {
            steve: r.steve ?? null,
            alex: r.alex ?? null,
          };
        }
      } catch {
        /* 演示模式或尚未下载任何客户端时回退兜底像素贴图 */
      }
    })();
    return () => {
      cancelled = true;
    };
  });

  const fallbackSteveSkin = $derived(defaultSteveDataUrl());
  const fallbackAlexSkin = $derived(defaultAlexDataUrl());
  const defaultSteveSkin = $derived(vanillaDefaultSkins.steve ?? fallbackSteveSkin);
  const defaultAlexSkin = $derived(vanillaDefaultSkins.alex ?? fallbackAlexSkin);
  const effectiveCurModel = $derived<"classic" | "slim">(
    curSkin.model === "slim"
      ? "slim"
      : curSkin.model === "classic"
        ? "classic"
        : defaultModelForUuid(current?.uuid),
  );
  const effectiveCurSkin = $derived(
    curSkin.dataUrl ?? (effectiveCurModel === "slim" ? defaultAlexSkin : defaultSteveSkin),
  );
  const curModelLabel = $derived(effectiveCurModel === "slim" ? "纤细 Alex" : "经典 Steve");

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
    <!-- ActionsLayout（参照实现 weight 3）：3D 皮肤预览卡 + 添加账号。
         v0.2.57 四段层次：卡片头（标题+账号身份+模型徽章）→ 画布区
         （加载态 chip，不遮底部工具条）→ 来源信息行 → 操作行。 -->
    <div class="card panel acc-actions">
      <div class="acc-pv-head">
        <div class="acc-pv-title">
          <Icon name="user" />
          <h3>玩家预览</h3>
          {#if current}
            <span class="badge badge-dim">{curModelLabel}</span>
          {:else}
            <span class="badge badge-dim">未选择账号</span>
          {/if}
        </div>
        {#if current}
          <div class="acc-pv-who">
            <span class="avatar" style={avatarStyle(current.uuid)}>{avatarLetter(current.username)}</span>
            <div class="acc-pv-who-text">
              <span class="acc-pv-name">{current.username}</span>
              <span class="acc-pv-kind">
                {kindLabel(current.kind)}{current.kind === "authlib" && current.authlibServer ? ` · ${hostOf(current.authlibServer)}` : ""}
              </span>
            </div>
          </div>
        {/if}
      </div>

      <!-- v0.2.58：SkinModel3D 工具区已移出画布（组件内正常文档流），
           root 在 stage 弹性父容器里自动撑满。 -->
      <div class="acc-pv-stage">
        {#if current}
          <SkinModel3D
            dataUrl={effectiveCurSkin}
            model={effectiveCurModel}
            capeUrl={curSkin.capeUrl}
            height={300}
          />
          {#if curSkinLoading}
            <div class="acc-pv-loading" role="status">
              <span class="acc-pv-spin" aria-hidden="true"></span>
              皮肤加载中…
            </div>
          {/if}
        {:else}
          <SkinModel3D dataUrl={defaultSteveSkin} model="classic" height={300} />
        {/if}
      </div>

      {#if current}
        <div class="acc-pv-meta" aria-live="polite">
          <div class="acc-pv-meta-row">
            <span class="acc-pv-meta-key">皮肤来源</span>
            <span class="badge {curSourceBadge.cls}">{curSourceBadge.label}</span>
          </div>
          <div class="acc-pv-meta-row">
            <span class="acc-pv-meta-key">披风</span>
            <span class="badge {curSkin.capeUrl ? "badge-ok" : "badge-dim"}">{curSkin.capeUrl ? "已配置披风" : "未配置披风"}</span>
          </div>
          {#if curSourceNote}
            <p class="acc-pv-note">{curSourceNote}</p>
          {/if}
        </div>

        <div class="acc-pv-ops" role="toolbar" aria-label="皮肤快捷操作">
          <button class="btn btn-sm btn-primary" disabled={skinBusy} onclick={cardPickSkin}>
            {curSkin.dataUrl ? "更换皮肤" : "上传皮肤"}
          </button>
          {#if curSkin.dataUrl}
            <button class="btn btn-sm btn-danger" disabled={skinBusy} onclick={cardClearSkin}>移除皮肤</button>
          {/if}
          <button class="btn btn-sm" disabled={skinBusy} onclick={cardPickCape}>
            {curSkin.capeUrl ? "更换披风" : "上传披风"}
          </button>
          {#if curSkin.capeUrl}
            <button class="btn btn-sm btn-danger" disabled={skinBusy} onclick={cardClearCape}>移除披风</button>
          {/if}
        </div>
        <p class="acc-pv-hint">拖拽旋转 · 双指缩放</p>
      {:else}
        <p class="acc-pv-hint">添加账号后可预览并更换皮肤与披风。</p>
      {/if}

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
              <div class="acc-type">{kindLabel(a.kind)}</div>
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

  <!-- 隐藏文件选择：预览卡与皮肤管理弹窗共用（同一 handler / invoke 接线）。
       v0.2.57 前自弹窗 {#if} 块内迁出至页面级常驻，卡片快捷操作随时可用。 -->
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

  <!-- 登录方式弹窗（参照实现 LoginMenuOperation：离线 / 微软 / authlib） -->
  {#if loginOpen}
    <button type="button" class="dlg-scrim" aria-label="关闭登录弹窗" onclick={() => (loginOpen = false)}></button>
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
        <!-- v0.2.71 EULA 合规（HMCL 同款警示）：离线模式不校验购买状态，
             必须明示正版要求，避免被解读为鼓励无授权游玩 -->
        <div class="alert alert-warn" style="margin-top:8px">
          <b>正版授权提示（Minecraft EULA）</b>：离线模式不验证购买状态，仅供
          <b>已购买 Minecraft: Java Edition</b> 的玩家用于单人游戏与局域网联机。
          加入正版服务器、使用 Realms 或 Microsoft 登录请选择「微软账号」方式；
          未购买请在 minecraft.net 购买后再使用本启动器。Quartz 是非官方第三方
          启动器，与 Mojang/Microsoft 无从属关系。
        </div>
      {:else if loginMethod === "microsoft"}
        <p class="page-sub">验证码自动复制，浏览器授权后返回即可。</p>
        {#if settingsState.azureState.startsWith("未配置")}
          <div class="alert alert-warn" style="margin-top:8px">
            首次微软登录需填写一次 Azure Client ID。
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
    <button type="button" class="dlg-scrim" aria-label="关闭皮肤管理弹窗" onclick={() => (skinOpen = false)}></button>
    <div class="dlg skin-dlg card panel" transition:fade={{ duration: 160 }}>
      <div class="card-title-row">
        <Icon name="user" />
        <h3>皮肤管理 · {skinTarget.username}</h3>
      </div>
      <p class="page-sub">
        本地皮肤经内置 Yggdrasil 皮肤服务（authlib-injector）注入游戏，
        本地生效，不影响正版多人皮肤。
      </p>
      <div class="skin-preview">
        <SkinModel3D dataUrl={skinInfo.dataUrl ?? (skinModel === "slim" ? defaultAlexSkin : defaultSteveSkin)} model={skinModel} capeUrl={skinInfo.capeUrl} height={280} />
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
  /* v0.2.57 预览卡四段层次样式：全部消费主题 token（21+ 套主题随动），
     不硬编码色值；圆角/动效走 --r-* / --motion-* / --ease-*。 */
  .acc-pv-head {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .acc-pv-title {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }
  .acc-pv-title h3 {
    flex: 1;
    min-width: 0;
    font-family: var(--font-display);
    font-size: 14px;
    font-weight: 700;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .acc-pv-title :global(.icon) {
    width: 18px;
    height: 18px;
    flex: none;
    color: var(--accent);
  }
  /* 账号身份行：头像 + 用户名 + 账号类型（外置账号附皮肤站 host） */
  .acc-pv-who {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
  }
  .acc-pv-who .avatar {
    width: 38px;
    height: 38px;
    font-size: 16px;
  }
  .acc-pv-who-text {
    display: flex;
    flex-direction: column;
    gap: 1px;
    min-width: 0;
  }
  .acc-pv-name {
    font-size: 15px;
    font-weight: 800;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .acc-pv-kind {
    font-size: 11.5px;
    color: var(--text-faint);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  /* 画布区：居中留白 + 内嵌面板感；flex:1 吃掉卡片余高（与右列等高时
     模型垂直居中），加载态 chip 覆盖左上角（底部工具条与画布拖拽
     不受影响 —— pointer-events:none） */
  .acc-pv-stage {
    position: relative;
    flex: 1;
    display: flex;
    align-items: center;
    justify-content: center;
    min-height: 0;
    padding: 10px;
    border: var(--border-w) solid var(--border-dim);
    border-radius: var(--r-md);
    background: var(--bg-inset);
  }
  .acc-pv-loading {
    position: absolute;
    top: 10px;
    left: 10px;
    z-index: 3;
    display: inline-flex;
    align-items: center;
    gap: 7px;
    padding: 5px 12px;
    border: var(--border-w) solid var(--border-dim);
    border-radius: var(--r-pill);
    background: var(--bg-panel-2);
    color: var(--text-dim);
    font-size: 12px;
    font-weight: 600;
    pointer-events: none;
    -webkit-backdrop-filter: blur(6px);
    backdrop-filter: blur(6px);
  }
  .acc-pv-spin {
    width: 12px;
    height: 12px;
    flex: none;
    border: 2px solid var(--border-dim);
    border-top-color: var(--accent);
    border-radius: var(--r-pill);
    animation: acc-pv-spin 0.9s linear infinite;
  }
  @keyframes acc-pv-spin {
    to {
      transform: rotate(360deg);
    }
  }
  /* 来源信息行：键左值右（徽章），回退说明小字附注 */
  .acc-pv-meta {
    display: flex;
    flex-direction: column;
    gap: 7px;
  }
  .acc-pv-meta-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
  }
  .acc-pv-meta-key {
    flex: none;
    font-size: 12px;
    color: var(--text-faint);
  }
  .acc-pv-note {
    font-size: 11.5px;
    color: var(--text-faint);
    line-height: 1.55;
  }
  /* 操作行：窄屏自动换行成两列，按钮拉伸等宽 */
  .acc-pv-ops {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .acc-pv-ops .btn {
    flex: 1 1 auto;
    min-height: 40px;
  }
  .acc-pv-hint {
    font-size: 11.5px;
    color: var(--text-faint);
    line-height: 1.5;
  }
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
       正常使用」根因）。恢复上下堆叠：预览全宽 + 按钮底部全宽。
       v0.2.57：预览卡画布内边距与操作行间距随窄屏收紧。 */
    .acc-pv-stage { padding: 8px; }
    .acc-pv-loading { top: 8px; left: 8px; }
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
  /* v0.2.52：皮肤/披风状态徽章并排（弹窗窄屏不挤断） */
  .skin-badges {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    justify-content: center;
  }
</style>
