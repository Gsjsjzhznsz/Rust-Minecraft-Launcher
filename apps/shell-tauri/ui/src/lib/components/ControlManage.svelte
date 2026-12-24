<script lang="ts">
  /* v0.2.41 控件布局管理 + 可视化编辑器（用户裁定「参考 FCL 和 ZL2 升级控件系统」）。
     布局库 = Rust quartz_core::controls（game_root/controls/*.json，唯一权威），
     Android GameControls 读 active.json 渲染；classic = 内置流式布局（不可编辑）。
     编辑器画布 = 1280x720 逻辑画布等比缩放，拖拽定位 + 属性面板（键码/鼠标键/
     滚轮/special 动作/可见性/尺寸/透明度），保存经 write_control_layout 落盘。 */
  import Icon from "./Icon.svelte";
  import {
    controlsState,
    loadControlLayouts,
    beginEditLayout,
    newLayoutFromDefaultAsync,
    saveControlLayout,
    removeControlLayout,
    confirmAction,
    activateControlLayout,
    importControlLayout,
    listRemoteControlRepos,
    downloadRemoteControl,
    toast,
  } from "../store.svelte";
  import type { ControlButton, ControlLayout, RemoteControlItem } from "../types";

  const KIND_LABEL: Record<string, string> = {
    key: "按键",
    mouse: "鼠标",
    scroll: "滚轮",
    special: "功能",
    joystick: "摇杆",
    drawer: "抽屉",
    label: "装饰面板",
  };
  const VIS_LABEL: Record<string, string> = { menu: "菜单", game: "游戏内", both: "常显" };
  const SPECIAL_ACTIONS = [
    "mouse_toggle",
    "ime",
    "gui_toggle",
    "menu",
    "send_text",
    "layer_toggle",
    "sensitivity",
    "sprint",
    "pick",
  ];
  const SPECIAL_LABEL: Record<string, string> = {
    mouse_toggle: "虚拟鼠标开关",
    ime: "键盘",
    gui_toggle: "隐藏/显示控件",
    menu: "游戏内菜单",
    send_text: "快捷指令/文本",
    layer_toggle: "切换图层",
    sensitivity: "灵敏度",
    sprint: "疾跑",
    pick: "取方",
  };
  /** 常用 GLFW 键码预设（编辑下拉；手输任意 32-348 也允许）。 */
  const KEY_PRESETS: Array<[number, string]> = [
    [256, "Esc"], [69, "E 背包"], [84, "T 聊天"], [81, "Q 丢弃"], [70, "F 副手"],
    [32, "Space 跳跃"], [340, "左Shift 潜行"], [341, "左Ctrl 疾跑"], [87, "W"], [65, "A"],
    [83, "S"], [68, "D"], [290, "F3 调试"], [293, "F5 视角"], [49, "1"], [50, "2"],
    [51, "3"], [52, "4"], [53, "5"], [54, "6"], [55, "7"], [56, "8"], [57, "9"],
    [257, "Enter"], [258, "Tab"], [45, "-"], [47, "/"],
  ];

  let importText = $state("");
  let showImport = $state(false);
  let repoItems = $state<RemoteControlItem[]>([]);
  let repoLoading = $state(false);
  let repoLoaded = $state(false);
  let repoSource = $state<"all" | "fcl" | "prisma" | "pojav" | "zl2">("all");
  let repoQuery = $state("");
  let repoLimit = $state(30);
  let downloadingId = $state<string | null>(null);

  const REPO_SOURCES = [
    { id: "all", label: "全部仓库" },
    { id: "fcl", label: "FCL 仓库 (含 MCPE)" },
    { id: "prisma", label: "Prisma iOS" },
    { id: "pojav", label: "PojavLauncher" },
    { id: "zl2", label: "Zalith Launcher 2" },
  ] as const;

  const filteredRepoItems = $derived.by(() => {
    const q = repoQuery.trim().toLowerCase();
    return repoItems.filter((it) => {
      if (repoSource !== "all" && it.source !== repoSource) return false;
      if (!q) return true;
      return (
        it.name.toLowerCase().includes(q) ||
        it.description.toLowerCase().includes(q) ||
        (it.author ?? "").toLowerCase().includes(q) ||
        it.tags.some((t) => t.toLowerCase().includes(q))
      );
    });
  });

  async function refreshRepoCatalog(force = false) {
    if (repoLoading) return;
    if (repoLoaded && !force) return;
    repoLoading = true;
    try {
      repoItems = await listRemoteControlRepos("all");
      repoLoaded = true;
    } finally {
      repoLoading = false;
    }
  }

  async function installRemoteItem(item: RemoteControlItem, activate: boolean) {
    if (downloadingId) return;
    downloadingId = item.id;
    try {
      await downloadRemoteControl(item, { activate });
    } finally {
      downloadingId = null;
    }
  }
  let dragId = $state<string | null>(null);
  let canvasEl = $state<HTMLDivElement | null>(null);

  $effect(() => {
    void loadControlLayouts();
    void refreshRepoCatalog(false);
  });

  const editing = $derived(controlsState.editing);
  const sel = $derived(
    editing && controlsState.selIdx >= 0 && controlsState.selIdx < editing.buttons.length
      ? editing.buttons[controlsState.selIdx]
      : null,
  );

  function clampSel() {
    if (editing && controlsState.selIdx >= editing.buttons.length) controlsState.selIdx = -1;
  }

  function addBtn(kind: ControlButton["kind"]) {
    if (!editing) return;
    const n = editing.buttons.length + 1;
    const stick = kind === "joystick";
    const b: ControlButton = {
      id: `btn-${n}-${Math.random().toString(36).slice(2, 5)}`,
      kind,
      label: stick ? "摇杆" : kind === "mouse" ? "鼠标" : kind === "drawer" ? "抽屉" : "新键",
      x: stick ? 40 : 600,
      y: stick ? 528 : 340,
      w: stick ? 128 : 56,
      h: stick ? 128 : 50,
      visibility: kind === "drawer" ? "both" : "game",
      key: kind === "key" ? 69 : null,
      mouseButton: kind === "mouse" ? 0 : null,
      scrollDelta: kind === "scroll" ? 1 : null,
      action: kind === "special" ? "mouse_toggle" : null,
      targetLayer: kind === "drawer" ? "extra" : null,
      forwardLock: stick ? true : null,
    };
    editing.buttons.push(b);
    controlsState.selIdx = editing.buttons.length - 1;
  }

  function delBtn() {
    if (!editing || controlsState.selIdx < 0) return;
    editing.buttons.splice(controlsState.selIdx, 1);
    clampSel();
  }

  function dupBtn() {
    if (!editing || controlsState.selIdx < 0) return;
    const src = editing.buttons[controlsState.selIdx];
    const copy: ControlButton = {
      ...structuredClone($state.snapshot(src) as ControlButton),
      id: `${src.id}-c${Math.random().toString(36).slice(2, 5)}`,
      // v0.2.43：复制偏移按编辑画布实际尺寸夹取（此前硬编码 1280/720）
      x: Math.min(editing.canvas[0] - src.w, src.x + 12),
      y: Math.min(editing.canvas[1] - src.h, src.y + 12),
    };
    editing.buttons.push(copy);
    controlsState.selIdx = editing.buttons.length - 1;
  }

  /* ---- 画布拖拽 ---- */
  function pointerDown(e: PointerEvent, idx: number) {
    controlsState.selIdx = idx;
    dragId = editing?.buttons[idx]?.id ?? null;
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  }
  function pointerMove(e: PointerEvent) {
    if (!dragId || !editing || !canvasEl) return;
    const b = editing.buttons.find((x) => x.id === dragId);
    if (!b) return;
    const rect = canvasEl.getBoundingClientRect();
    const sx = rect.width / editing.canvas[0];
    const sy = rect.height / editing.canvas[1];
    const nx = Math.round((e.clientX - rect.left - (b.w * sx) / 2) / sx);
    const ny = Math.round((e.clientY - rect.top - (b.h * sy) / 2) / sy);
    b.x = Math.max(0, Math.min(editing.canvas[0], nx));
    b.y = Math.max(0, Math.min(editing.canvas[1], ny));
  }
  function pointerUp() {
    dragId = null;
  }

  async function doSave() {
    if (!editing) return;
    await saveControlLayout($state.snapshot(editing) as ControlLayout);
  }

  async function doSaveAs() {
    if (!editing) return;
    const copy = JSON.parse(JSON.stringify(editing)) as ControlLayout;
    copy.id = `layout-${Date.now().toString(36)}`;
    copy.name = `${editing.name}·副本`;
    await saveControlLayout(copy);
    controlsState.editing = copy;
  }

  function doExport() {
    if (!editing) return;
    const text = JSON.stringify($state.snapshot(editing) as ControlLayout, null, 2);
    navigator.clipboard?.writeText(text).then(() => {
      importText = text;
      showImport = true;
    });
  }

  let importName = $state("");
  let importActivate = $state(true);
  let importWarnings = $state<string[]>([]);

  async function onImportFile(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    if (!file) return;
    importText = await file.text();
    if (!importName.trim()) {
      importName = file.name.replace(/\.json$/i, "");
    }
    input.value = "";
  }

  async function doImport() {
    if (!importText.trim()) {
      toast("请先选择文件或粘贴控件 JSON", "err");
      return;
    }
    const id = `import-${Date.now().toString(36)}`;
    const rep = await importControlLayout(importText, {
      id,
      name: importName.trim() || undefined,
      activate: importActivate,
    });
    if (rep) {
      importWarnings = rep.warnings ?? [];
      importText = "";
      importName = "";
      showImport = false;
    }
  }

  function updateComboKeys(raw: string) {
    if (!sel) return;
    const nums = raw
      .split(/[,\s+]+/)
      .map((x) => Number(x.trim()))
      .filter((n) => Number.isInteger(n) && n >= 32 && n <= 348)
      .slice(0, 4);
    sel.keys = nums.length > 1 ? nums : null;
    if (nums.length >= 1) sel.key = nums[0];
  }

  /* ---- v0.2.42 预设库（用户裁定「把 Pojav/FCL/ZL2 默认控件也添加到下载的
     控件页面」）：内置三大启动器默认布局模板，点击即建本地副本（可再编辑）；
     摇杆版优先，WASD 十字/方向键版保留给习惯 Pojav 经典排布的用户。 ---- */
  import { CONTROL_PRESETS } from "../control-presets";
  import { quartzDispatch, type ControlTheme, type ModernControlPreset } from "../quartz-api";

  const STYLE_OPTIONS = [
    { id: "frosted_glass", label: "毛玻璃（推荐）" },
    { id: "minimal_outline", label: "极简描边" },
    { id: "neon_edge", label: "霓虹边缘" },
    { id: "flat_dark", label: "扁平深色" },
  ] as const;
  const SHAPE_OPTIONS = [
    { id: "rounded", label: "圆角" },
    { id: "pill", label: "胶囊" },
    { id: "circle", label: "圆形" },
    { id: "squircle", label: "超椭圆" },
  ] as const;

  let ctlTheme = $state<ControlTheme>({
    presetStyle: "frosted_glass",
    shape: "rounded",
    cornerRadiusDp: 16,
    opacity: 0.78,
    bgColor: "#B8121824",
    activeBgColor: "#CC0284C7",
    borderColor: "#52FFFFFF",
    textColor: "#F8FAFC",
    borderWidthDp: 1.2,
    pressScale: 0.93,
    hapticFeedback: true,
    showIcons: true,
  });
  let rustPresets = $state<ModernControlPreset[]>([]);
  let themeLoaded = $state(false);

  $effect(() => {
    if (themeLoaded) return;
    themeLoaded = true;
    void quartzDispatch<ControlTheme>("controls.theme_get")
      .then((t) => { if (t && t.presetStyle) ctlTheme = { ...ctlTheme, ...t }; })
      .catch(() => {});
    void quartzDispatch<{ presets: ModernControlPreset[] }>("controls.presets")
      .then((r) => { if (Array.isArray(r?.presets)) rustPresets = r.presets; })
      .catch(() => {});
  });

  async function patchTheme(patch: Partial<ControlTheme>) {
    ctlTheme = { ...ctlTheme, ...patch };
    try {
      const next = await quartzDispatch<ControlTheme>("controls.theme_update", patch as Record<string, unknown>);
      ctlTheme = { ...ctlTheme, ...next };
    } catch (e) {
      toast(`按键风格保存失败：${e}`, "err");
    }
  }

  async function applyRustPreset(p: ModernControlPreset) {
    try {
      await quartzDispatch("controls.apply_preset", { presetId: p.id, name: p.id });
      await loadControlLayouts();
      toast(`已一键启用「${p.name}」`, "ok");
    } catch (e) {
      toast(`应用预设失败：${e}`, "err");
    }
  }
  async function installPreset(id: string) {
    const p = CONTROL_PRESETS.find((x) => x.id === id);
    if (!p) return;
    const layout = JSON.parse(JSON.stringify(p.layout)) as ControlLayout;
    layout.id = `preset-${id}-${Date.now().toString(36)}`;
    layout.name = p.name;
    controlsState.editing = layout;
    controlsState.selIdx = -1;
    await saveControlLayout(layout);
    controlsState.editing = null;
    toast(`已添加预设「${p.name}」，可点「编辑」微调后启用`, "ok");
  }
</script>

<div class="ctl-manage">
  {#if !editing}
    <p class="page-sub">
      多布局并存 / 可视化编辑 / 导入导出 JSON / 设为启用 —— 布局经 game_root/controls/
      「经典布局」为内置默认方案，随时可切回。
      修改在下次启动游戏时生效。
    </p>

    <!-- 现代按键视觉主题（毛玻璃 / 极简描边 / 霓虹边缘 / 扁平深色） -->
    <div class="preset-head dim">按键视觉风格（Android & iOS 共用，下次进游戏自动应用）</div>
    <div class="layout-row" style="flex-direction:column;align-items:stretch;gap:8px">
      <div class="chip-row">
        {#each STYLE_OPTIONS as s (s.id)}
          <button
            class="chip"
            class:active={ctlTheme.presetStyle === s.id}
            onclick={() => void patchTheme({ presetStyle: s.id })}
          >{s.label}</button>
        {/each}
      </div>
      <div class="chip-row">
        {#each SHAPE_OPTIONS as sh (sh.id)}
          <button
            class="chip"
            class:active={ctlTheme.shape === sh.id}
            onclick={() => void patchTheme({ shape: sh.id })}
          >{sh.label}</button>
        {/each}
      </div>
      <div class="ops-row" style="justify-content:space-between;flex-wrap:wrap">
        <span class="dim">不透明度 {Math.round(ctlTheme.opacity * 100)}% · 圆角 {Math.round(ctlTheme.cornerRadiusDp)}dp</span>
        <input
          type="range"
          min="0.25"
          max="1"
          step="0.05"
          value={ctlTheme.opacity}
          onchange={(e) => void patchTheme({ opacity: Number((e.target as HTMLInputElement).value) })}
          style="width:120px"
        />
        <button
          class="btn btn-sm {ctlTheme.hapticFeedback ? 'btn-primary' : 'btn-ghost'}"
          onclick={() => void patchTheme({ hapticFeedback: !ctlTheme.hapticFeedback })}
        >触觉反馈：{ctlTheme.hapticFeedback ? "开" : "关"}</button>
      </div>
    </div>

    {#if rustPresets.length > 0}
      <div class="preset-head dim">现代推荐预设（纯 Rust 跨平台布局，点「一键启用」即可）</div>
      {#each rustPresets as rp (rp.id)}
        <div class="layout-row">
          <div class="layout-info">
            <b>{rp.name}</b>
            <span class="dim">{rp.description}</span>
          </div>
          <button class="btn btn-sm btn-primary" onclick={() => void applyRustPreset(rp)}>一键启用</button>
        </div>
      {/each}
    {/if}

    <div class="layout-row classic">
      <div class="layout-info">
        <b>基岩新触控（默认）</b>
        <span class="dim">内置基岩版新触控排布（左摇杆 + 右弧形跳跃/潜行/攻击/使用 + 顶部工具抽屉）</span>
      </div>
      <button
        class="btn btn-sm {controlsState.activeId === null ? 'btn-primary' : 'btn-ghost'}"
        onclick={() => void activateControlLayout("classic")}
      >
        {controlsState.activeId === null ? "使用中" : "启用"}
      </button>
    </div>

    {#each controlsState.layouts as l (l.id)}
      <div class="layout-row" class:active={controlsState.activeId === l.id}>
        <div class="layout-info">
          <b>{l.name}</b>
          <span class="dim">{l.id} · {l.buttons.length} 键</span>
        </div>
        <div class="layout-ops">
          <button class="btn btn-sm btn-ghost" onclick={() => beginEditLayout(l)}>编辑</button>
          <button
            class="btn btn-sm {controlsState.activeId === l.id ? 'btn-primary' : 'btn-ghost'}"
            onclick={() => void activateControlLayout(l.id)}
          >
            {controlsState.activeId === l.id ? "使用中" : "启用"}
          </button>
          <button class="btn btn-sm btn-danger" aria-label="删除布局" onclick={async () => {
            const ok = await confirmAction({
              title: "删除按键布局",
              message: "确定要删除此自定义按键布局吗？此操作无法撤销。",
              detail: l.name,
            });
            if (ok) void removeControlLayout(l.id);
          }}>删</button>
        </div>
      </div>
    {/each}

    <div class="ops-row">
      <button class="btn btn-sm btn-primary" onclick={() => void newLayoutFromDefaultAsync()}>从基岩新触控默认新建</button>
      <button class="btn btn-sm btn-ghost" onclick={() => (showImport = !showImport)}>导入他端控件（Pojav / FCL / ZL2 / JSON）</button>
      {#if controlsState.loading}<span class="dim">加载中…</span>{/if}
    </div>

    <!-- 全网启动器控件仓库（FCL / MCPE / Prisma iOS / Pojav / ZL2 原始协议直下原生运行） -->
    <div class="preset-head dim" style="display:flex;justify-content:space-between;align-items:center">
      <span>全网启动器控件仓库（原生协议直下运行 · {filteredRepoItems.length} 项）</span>
      <button class="btn btn-sm btn-ghost" disabled={repoLoading} onclick={() => void refreshRepoCatalog(true)}>
        {repoLoading ? "拉取中…" : "刷新仓库"}
      </button>
    </div>
    <div class="layout-row" style="flex-direction:column;align-items:stretch;gap:8px">
      <div class="chip-row">
        {#each REPO_SOURCES as src (src.id)}
          <button
            class="chip"
            class:active={repoSource === src.id}
            onclick={() => { repoSource = src.id; repoLimit = 30; }}
          >{src.label}</button>
        {/each}
      </div>
      <input
        class="name-input"
        bind:value={repoQuery}
        placeholder="搜索控件名称、MCPE、摇杆、作者或标签…"
      />
      {#if repoLoading && repoItems.length === 0}
        <div class="dim">正在同步 FCL / Prisma iOS / Pojav / ZL2 控件仓库…</div>
      {:else if filteredRepoItems.length === 0}
        <div class="dim">未找到匹配控件，可换关键词或刷新仓库。</div>
      {:else}
        <div class="repo-list">
          {#each filteredRepoItems.slice(0, repoLimit) as item (item.id)}
            <div class="repo-item">
              <div class="layout-info">
                <div style="display:flex;align-items:center;gap:6px;flex-wrap:wrap">
                  <b>{item.name}</b>
                  <span class="repo-badge">{item.sourceLabel}</span>
                  {#if item.author}<span class="dim">by {item.author}</span>{/if}
                </div>
                {#if item.description}
                  <span class="dim">{item.description}</span>
                {/if}
                {#if item.tags.length > 0}
                  <div class="repo-tags">
                    {#each item.tags.slice(0, 5) as tag}
                      <span class="repo-tag">{tag}</span>
                    {/each}
                  </div>
                {/if}
              </div>
              <div class="layout-ops">
                <button
                  class="btn btn-sm btn-ghost"
                  disabled={downloadingId !== null}
                  onclick={() => void installRemoteItem(item, false)}
                >{downloadingId === item.id ? "下载中…" : "下载"}</button>
                <button
                  class="btn btn-sm btn-primary"
                  disabled={downloadingId !== null}
                  onclick={() => void installRemoteItem(item, true)}
                >下载并启用</button>
              </div>
            </div>
          {/each}
        </div>
        {#if filteredRepoItems.length > repoLimit}
          <button class="btn btn-sm btn-ghost" onclick={() => (repoLimit += 40)}>
            显示更多（还有 {filteredRepoItems.length - repoLimit} 个控件）
          </button>
        {/if}
      {/if}
    </div>

    <!-- v0.2.42 预设库：Pojav / FCL / ZL2 默认控件模板 -->
    <div class="preset-head dim">预设库（三大启动器默认控件模板，点「添加」入布局库）</div>
    {#each CONTROL_PRESETS as p (p.id)}
      <div class="layout-row">
        <div class="layout-info">
          <b>{p.name}</b>
          <span class="dim">{p.desc}</span>
        </div>
        <button class="btn btn-sm btn-primary" onclick={() => void installPreset(p.id)}>添加</button>
      </div>
    {/each}

    {#if showImport}
      <div class="layout-row" style="flex-direction:column;align-items:stretch;gap:8px">
        <div class="dim">
          原生支持 <b>Pojav / Prisma</b>、
          <b>FCL</b>、
          <b>Zalith 2</b> 及 <b>Quartz</b> 布局，按屏幕实时适配。
        </div>
        <div class="ops-row">
          <label class="btn btn-sm btn-ghost" style="cursor:pointer">
            选择 .json 文件
            <input type="file" accept=".json,application/json,text/plain" onchange={onImportFile} style="display:none" />
          </label>
          <input class="name-input" bind:value={importName} placeholder="自定义名称（可选，留空自动识别）" />
          <label class="chk"><input type="checkbox" bind:checked={importActivate} /> 导入后立即启用</label>
        </div>
        <textarea
          class="io-area"
          bind:value={importText}
          rows="6"
          placeholder="选择文件或直接粘贴 Pojav / FCL / ZL2 / Quartz 控件 JSON…"
        ></textarea>
        <div class="ops-row">
          <button class="btn btn-sm btn-primary" onclick={() => void doImport()}>智能识别并导入</button>
          <button class="btn btn-sm btn-ghost" onclick={() => (showImport = false)}>取消</button>
        </div>
      </div>
    {/if}
    {#if importWarnings.length > 0}
      <div class="layout-row" style="flex-direction:column;align-items:flex-start;gap:4px">
        <span class="dim">导入兼容提示（{importWarnings.length} 条）：</span>
        {#each importWarnings as w}
          <span class="dim">· {w}</span>
        {/each}
      </div>
    {/if}
  {:else if editing}
    <div class="editor-head">
      <button class="btn btn-sm btn-ghost" onclick={() => (controlsState.editing = null)}>← 返回列表</button>
      <input class="name-input" bind:value={editing.name} placeholder="布局名称" />
      <button class="btn btn-sm btn-primary" onclick={() => void doSave()}>保存</button>
      <button class="btn btn-sm btn-ghost" onclick={() => void doSaveAs()}>另存</button>
      <button class="btn btn-sm btn-ghost" onclick={doExport}>导出</button>
    </div>
    <div class="editor-sub dim">画布 {editing.canvas[0]}×{editing.canvas[1]} · {editing.buttons.length} 键 · 拖拽定位 · 选中后右侧改属性</div>

    <div class="editor-body">
      <div
        class="canvas"
        role="application"
        aria-label="触控布局画布"
        bind:this={canvasEl}
        onpointermove={pointerMove}
        onpointerup={pointerUp}
        onpointercancel={pointerUp}
      >
        {#each editing.buttons as b, i (b.id)}
          <button
            class="cbtn kind-{b.kind}"
            class:sel={controlsState.selIdx === i}
            class:vis-menu={b.visibility === "menu"}
            class:vis-game={b.visibility === "game"}
            style:left="{(b.x / editing.canvas[0]) * 100}%"
            style:top="{(b.y / editing.canvas[1]) * 100}%"
            style:width="{(b.w / editing.canvas[0]) * 100}%"
            style:height="{(b.h / editing.canvas[1]) * 100}%"
            style:opacity={b.opacity ?? 1}
            style:background={b.bgColor ? `#${b.bgColor.replace("#","").slice(-6)}` : undefined}
            style:border-color={b.strokeColor ? `#${b.strokeColor.replace("#","").slice(-6)}` : undefined}
            style:border-width={b.strokeWidth !== undefined && b.strokeWidth !== null ? `${b.strokeWidth}px` : undefined}
            style:color={b.textColor ? `#${b.textColor.replace("#","").slice(-6)}` : undefined}
            style:border-radius={b.cornerRadii ? `${b.cornerRadii[0]}px ${b.cornerRadii[1]}px ${b.cornerRadii[2]}px ${b.cornerRadii[3]}px` : (b.cornerRadius !== undefined && b.cornerRadius !== null ? `${b.cornerRadius}px` : undefined)}
            style:font-size={b.textSize ? `${Math.max(8, Math.min(18, b.textSize * 0.65))}px` : undefined}
            onpointerdown={(e) => pointerDown(e, i)}
          >
            {#if b.visibility === "menu"}<span class="corner">菜</span>{/if}
            {b.label}
          </button>
        {/each}
        <span class="canvas-note dim">1280×720 画布（灰区=游戏内专用；标「菜」=菜单专用）</span>
      </div>

      <div class="props">
        {#if sel}
          <div class="kv"><span class="kv-key">标签</span>
            <input class="prop-input" bind:value={sel.label} />
          </div>
          <div class="kv"><span class="kv-key">类型</span>
            <select class="prop-input" bind:value={sel.kind}>
              <option value="joystick">摇杆</option>
              <option value="key">按键 / 组合键</option>
              <option value="mouse">鼠标</option>
              <option value="scroll">滚轮</option>
              <option value="special">高级功能</option>
              <option value="drawer">折叠抽屉</option>
              <option value="label">装饰 / HUD 面板</option>
            </select>
          </div>
          {#if sel.kind === "key"}
            <div class="kv"><span class="kv-key">主键码</span>
              <select class="prop-input" value={String(sel.key ?? 0)} onchange={(e) => (sel.key = Number((e.currentTarget as HTMLSelectElement).value))}>
                {#each KEY_PRESETS as [code, name]}
                  <option value={String(code)} selected={sel.key === code}>{code} · {name}</option>
                {/each}
              </select>
              <input class="prop-input" type="number" min="32" max="348" bind:value={sel.key} />
            </div>
            <div class="kv"><span class="kv-key">组合键</span>
              <input
                class="prop-input"
                value={(sel.keys ?? (sel.key ? [sel.key] : [])).join(",")}
                onchange={(e) => updateComboKeys((e.currentTarget as HTMLInputElement).value)}
                placeholder="如 341,81 (Ctrl+Q)"
              />
            </div>
            <label class="chk"><input type="checkbox" bind:checked={sel.doubleTapSprint} /> 双击疾跑（W 键）</label>
            <label class="chk"><input type="checkbox" bind:checked={sel.toggle} /> 切换锁定（点按保持/再点释放）</label>
            <label class="chk"><input type="checkbox" bind:checked={sel.passThrough} /> 触摸穿透（按住可滑动转视角）</label>
            <label class="chk"><input type="checkbox" bind:checked={sel.swipeable} /> 滑动连按（手指划过自动触发）</label>
          {:else if sel.kind === "mouse"}
            <div class="kv"><span class="kv-key">鼠标键</span>
              <select class="prop-input" bind:value={sel.mouseButton}>
                <option value={0}>左键</option>
                <option value={1}>右键</option>
                <option value={2}>中键</option>
              </select>
            </div>
            <label class="chk"><input type="checkbox" bind:checked={sel.hold} /> 按住锁定（点击开/关）</label>
            <label class="chk"><input type="checkbox" bind:checked={sel.passThrough} /> 触摸穿透（按住可滑动转视角）</label>
          {:else if sel.kind === "joystick"}
            <label class="chk"><input type="checkbox" bind:checked={sel.forwardLock} /> 前推满锁定自动疾跑</label>
          {:else if sel.kind === "scroll"}
            <div class="kv"><span class="kv-key">方向</span>
              <select class="prop-input" value={String(sel.scrollDelta ?? 1)} onchange={(e) => (sel.scrollDelta = Number((e.currentTarget as HTMLSelectElement).value))}>
                <option value="1">▲ 上滚</option>
                <option value="-1">▼ 下滚</option>
              </select>
            </div>
          {:else if sel.kind === "drawer"}
            <div class="kv"><span class="kv-key">目标层</span>
              <input class="prop-input" bind:value={sel.targetLayer} placeholder="图层/抽屉组 ID" />
            </div>
          {:else if sel.kind === "special"}
            <div class="kv"><span class="kv-key">动作</span>
              <select class="prop-input" bind:value={sel.action}>
                {#each SPECIAL_ACTIONS as a}
                  <option value={a}>{SPECIAL_LABEL[a]}（{a}）</option>
                {/each}
              </select>
            </div>
            {#if sel.action === "send_text"}
              <div class="kv"><span class="kv-key">指令文本</span>
                <input class="prop-input" bind:value={sel.text} placeholder="/gamemode creative" />
              </div>
              <label class="chk"><input type="checkbox" bind:checked={sel.sendEnter} /> 发送后自动回车</label>
            {:else if sel.action === "layer_toggle"}
              <div class="kv"><span class="kv-key">目标层</span>
                <input class="prop-input" bind:value={sel.targetLayer} placeholder="图层 ID" />
              </div>
            {/if}
          {/if}
          <div class="kv"><span class="kv-key">所属层</span>
            <input class="prop-input" bind:value={sel.layer} placeholder="留空=常驻主层" />
          </div>
          <div class="kv"><span class="kv-key">可见</span>
            <select class="prop-input" bind:value={sel.visibility}>
              <option value="both">常显</option>
              <option value="game">游戏内</option>
              <option value="menu">菜单</option>
            </select>
          </div>
          <div class="kv"><span class="kv-key">宽×高</span>
            <input class="prop-input" type="number" min="24" max="400" bind:value={sel.w} />
            <input class="prop-input" type="number" min="24" max="400" bind:value={sel.h} />
          </div>
          <div class="kv"><span class="kv-key">透明度</span>
            <input class="prop-input" type="number" min="0.1" max="1" step="0.05" bind:value={sel.opacity} />
          </div>
          <div class="ops-row">
            <button class="btn btn-sm btn-ghost" onclick={dupBtn}>复制按钮</button>
            <button class="btn btn-sm btn-danger" onclick={delBtn}>删除按钮</button>
          </div>
        {:else}
          <p class="dim">点选画布按钮编辑属性</p>
          <div class="ops-row">
            <button class="btn btn-sm btn-ghost" onclick={() => addBtn("joystick")}>+摇杆</button>
            <button class="btn btn-sm btn-ghost" onclick={() => addBtn("key")}>+按键</button>
            <button class="btn btn-sm btn-ghost" onclick={() => addBtn("mouse")}>+鼠标</button>
            <button class="btn btn-sm btn-ghost" onclick={() => addBtn("scroll")}>+滚轮</button>
            <button class="btn btn-sm btn-ghost" onclick={() => addBtn("special")}>+功能</button>
            <button class="btn btn-sm btn-ghost" onclick={() => addBtn("drawer")}>+抽屉</button>
          </div>
        {/if}
      </div>
    </div>
  {/if}
</div>

<style>
  .ctl-manage { display: flex; flex-direction: column; gap: 10px; }
  .layout-row { display: flex; align-items: center; justify-content: space-between; gap: 8px; border: 1px solid var(--border, #2a3442); border-radius: 10px; padding: 8px 10px; }
  .layout-row.active { border-color: var(--accent, #628895); }
  .layout-info { display: flex; flex-direction: column; gap: 2px; min-width: 0; }
  .layout-info b { font-size: 13px; }
  .dim { color: var(--dim, #8b93a3); font-size: 11px; }
  .layout-ops { display: flex; gap: 6px; flex-shrink: 0; }
  .ops-row { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  .io-area { width: 100%; font-size: 11px; background: var(--bg-deep, #0d1117); color: var(--text, #e8ebf1); border: 1px solid var(--border, #2a3442); border-radius: 8px; padding: 8px; }
  .editor-head { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  .name-input { flex: 1; min-width: 120px; font-size: 13px; background: var(--bg-deep, #0d1117); color: var(--text, #e8ebf1); border: 1px solid var(--border, #2a3442); border-radius: 8px; padding: 6px 10px; }
  .editor-sub { font-size: 11px; }
  .editor-body { display: flex; gap: 10px; align-items: stretch; }
  .canvas { position: relative; flex: 1.4; aspect-ratio: 1280 / 720; background: var(--bg-deep, #0d1117); border: 1px solid var(--border, #2a3442); border-radius: 12px; overflow: hidden; touch-action: none; }
  .canvas-note { position: absolute; right: 6px; bottom: 4px; font-size: 9px; pointer-events: none; }
  .cbtn { position: absolute; background: rgba(20, 26, 38, 0.7); color: #e8ebf1; border: 1px solid #62889566; border-radius: 10px; font-size: 10px; font-weight: 700; cursor: grab; padding: 0; overflow: hidden; white-space: nowrap; }
  .cbtn.sel { outline: 2px solid #f59e0b; z-index: 2; }
  .cbtn.vis-menu { border-style: dashed; }
  .cbtn.vis-game { border-style: solid; background: rgba(38, 50, 70, 0.8); }
  .corner { position: absolute; right: 1px; top: 0; font-size: 8px; color: #f59e0b; }
  .props { flex: 1; display: flex; flex-direction: column; gap: 8px; min-width: 200px; }
  .preset-head { font-size: 12px; margin-top: 4px; }
  /* v0.2.42：竖屏（窄窗）编辑器改纵向堆叠 —— 用户实测「控制修改为什么要用
     竖屏」（横排画布+属性在窄屏互相挤压），竖屏下画布全宽、属性在下。 */
  @media (max-width: 720px) {
    .editor-body { flex-direction: column; }
    .props { min-width: 0; width: 100%; }
  }
  .kv { display: flex; align-items: center; gap: 6px; flex-wrap: wrap; }
  .kv-key { flex: 0 0 56px; font-size: 12px; color: var(--dim, #8b93a3); }
  .prop-input { font-size: 12px; background: var(--bg-deep, #0d1117); color: var(--text, #e8ebf1); border: 1px solid var(--border, #2a3442); border-radius: 6px; padding: 4px 6px; max-width: 140px; }
  .chk { font-size: 12px; color: var(--text, #e8ebf1); display: flex; gap: 6px; align-items: center; }
  .repo-list { display: flex; flex-direction: column; gap: 6px; max-height: 360px; overflow-y: auto; }
  .repo-item { display: flex; align-items: center; justify-content: space-between; gap: 8px; border: 1px solid var(--border, #2a3442); border-radius: 8px; padding: 8px; background: rgba(13, 17, 23, 0.45); }
  .repo-badge { font-size: 10px; padding: 1px 6px; border-radius: 999px; background: rgba(98, 136, 149, 0.22); color: #93c5fd; border: 1px solid rgba(98, 136, 149, 0.4); }
  .repo-tags { display: flex; gap: 4px; flex-wrap: wrap; margin-top: 2px; }
  .repo-tag { font-size: 10px; padding: 1px 5px; border-radius: 4px; background: rgba(255, 255, 255, 0.06); color: var(--dim, #8b93a3); }
</style>
