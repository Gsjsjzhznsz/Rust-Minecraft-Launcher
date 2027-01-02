<script lang="ts">
  import { fade } from "svelte/transition";
  import Icon from "../components/Icon.svelte";
  import { invoke } from "@tauri-apps/api/core";
  import {
    contentState,
    setSubTitle,
    session,
    toast,
    deleteContent,
    duplicateInstance,
    instanceAction,
    instancesState,
    launch,
    versionsState,
    navigateToDownload,
    refreshContent,
    refreshInstances,
    renameInstance,
    setInstanceMemory,
    setVersionIsolation,
    setInstanceRenderer,
    toggleContent,
    showPage,
    envState,
    settingsState,
    confirmAction,
  } from "../store.svelte";
  import { bytes } from "../format";

  type Cat = "all" | "vanilla" | "modded";
  let cat = $state<Cat>("all");
  let search = $state("");
  const pinned = $state<string[]>(
    JSON.parse(window.localStorage.getItem("quartz.pinnedInstances") ?? "[]") as string[],
  );
  function savePin() {
    window.localStorage.setItem("quartz.pinnedInstances", JSON.stringify(pinned));
  }
  function togglePin(id: string) {
    const i = pinned.indexOf(id);
    if (i >= 0) pinned.splice(i, 1);
    else pinned.push(id);
    savePin();
    openMenuId = null;
    void refreshInstances();
  }

  const isVanilla = (desc: string): boolean => desc.includes("原版");

  const filteredInstances = $derived.by(() => {
    let list = [...(instancesState.list ?? [])];
    if (cat === "vanilla") list = list.filter((i) => isVanilla(i.loaderDesc));
    if (cat === "modded") list = list.filter((i) => !isVanilla(i.loaderDesc));
    if (search.trim()) {
      const q = search.trim().toLowerCase();
      list = list.filter(
        (i) =>
          i.name.toLowerCase().includes(q) ||
          i.mcVersion.toLowerCase().includes(q) ||
          i.loaderDesc.toLowerCase().includes(q),
      );
    }
    list.sort((a, b) => {
      const pa = pinned.includes(a.id) ? 0 : 1;
      const pb = pinned.includes(b.id) ? 0 : 1;
      return pa - pb;
    });
    return list;
  });

  const counts = $derived.by(() => {
    const all = instancesState.list ?? [];
    return {
      all: all.length,
      vanilla: all.filter((i) => isVanilla(i.loaderDesc)).length,
      modded: all.filter((i) => !isVanilla(i.loaderDesc)).length,
    };
  });

  type VTab =
    | "overview"
    | "mods"
    | "resourcepacks"
    | "shaderpacks"
    | "saves"
    | "screenshots"
    | "servers";
  const vTabNames: Record<VTab, string> = {
    overview: "版本概览",
    mods: "模组管理",
    resourcepacks: "资源包管理",
    shaderpacks: "光影包管理",
    saves: "存档管理",
    screenshots: "截图管理",
    servers: "服务器列表",
  };
  let expandedId = $state<string | null>(null);
  let vTab = $state<VTab>("overview");
  $effect(() => {
    setSubTitle(expandedId ? vTabNames[vTab] : "");
  });
  let memDraft = $state<Record<string, number>>({});
  let memCustomOpen = $state<Record<string, boolean>>({});

  function isCustomMemory(inst: { id: string; memoryMb: number }): boolean {
    if (memCustomOpen[inst.id] !== undefined) return memCustomOpen[inst.id];
    return inst.memoryMb > 0;
  }

  function onMemoryModeChange(inst: { id: string; memoryMb: number }, mode: string) {
    if (mode === "global") {
      memCustomOpen[inst.id] = false;
      void setInstanceMemory(inst.id, 0);
    } else {
      memCustomOpen[inst.id] = true;
      const fallback = inst.memoryMb > 0 ? inst.memoryMb : (settingsState.memory || 2048);
      memDraft[inst.id] = fallback;
    }
  }
  let renamingId = $state<string | null>(null);
  let renameDraft = $state("");

  /* 更多菜单与删除二次确认 */
  let openMenuId = $state<string | null>(null);
  let deleteArmedId = $state<string | null>(null);
  let deleteArmTimer: number | undefined;

  function toggleMoreMenu(id: string) {
    if (openMenuId === id) {
      openMenuId = null;
      deleteArmedId = null;
    } else {
      openMenuId = id;
      deleteArmedId = null;
    }
  }

  function closeMenus() {
    openMenuId = null;
    deleteArmedId = null;
  }

  function toggleExpand(inst: { id: string; memoryMb: number }) {
    openMenuId = null;
    if (expandedId === inst.id) {
      expandedId = null;
    } else {
      expandedId = inst.id;
      vTab = "overview";
      modUpdates = null;
      preflightReport = null;
      detailedSaves = null;
      expandedSaveFolder = null;
      memCustomOpen[inst.id] = inst.memoryMb > 0;
      memDraft[inst.id] = inst.memoryMb > 0 ? inst.memoryMb : (settingsState.memory || 2048);
    }
  }

  type ModUpdateItem = {
    fileName: string;
    sha1: string;
    projectId: string;
    currentVersionId: string;
    latestVersionId: string;
    latestVersionNumber: string;
    latestFileName: string;
    downloadUrl: string;
    latestSha1: string;
    fileSize: number;
    hasUpdate: boolean;
  };
  type ModPreflightIssue = {
    severity: "error" | "warn";
    code: string;
    modId: string;
    fileName: string;
    message: string;
  };
  type ModPreflightReport = {
    scannedJars: number;
    issues: ModPreflightIssue[];
  };
  type SaveWorldInfo = {
    folderName: string;
    worldName: string;
    gameMode: string;
    hardcore: boolean;
    allowCommands: boolean;
    seed: number | null;
    mcVersion: string | null;
    lastPlayedMs: number;
    sizeBytes: number;
    backupCount: number;
    datapackCount: number;
  };
  type SaveBackupInfo = {
    fileName: string;
    createdAtSecs: number;
    sizeBytes: number;
  };
  type SaveDatapackEntry = {
    name: string;
    isDir: boolean;
    sizeBytes: number;
    disabled: boolean;
  };

  let modUpdates = $state<ModUpdateItem[] | null>(null);
  let modChecking = $state(false);
  let modUpdating = $state(false);
  let preflightReport = $state<ModPreflightReport | null>(null);
  let preflightLoading = $state(false);

  let detailedSaves = $state<SaveWorldInfo[] | null>(null);
  let savesLoading = $state(false);
  let expandedSaveFolder = $state<string | null>(null);
  let saveBackups = $state<SaveBackupInfo[]>([]);
  let saveDatapacks = $state<SaveDatapackEntry[]>([]);
  let saveBusy = $state(false);

  function inferLoader(desc: string): string | null {
    const d = desc.toLowerCase();
    if (d.includes("neoforge")) return "neoforge";
    if (d.includes("fabric")) return "fabric";
    if (d.includes("quilt")) return "quilt";
    if (d.includes("forge")) return "forge";
    return null;
  }

  async function runCheckModUpdates(inst: { id: string; mcVersion: string; loaderDesc: string }) {
    if (modChecking) return;
    modChecking = true;
    try {
      const res = await invoke<ModUpdateItem[]>("check_mod_updates_cmd", {
        instanceId: inst.id,
        versionId: inst.mcVersion,
        loader: inferLoader(inst.loaderDesc),
      });
      modUpdates = res;
      const count = res.filter((x) => x.hasUpdate).length;
      if (res.length === 0) toast("当前未匹配到 Modrinth 收录模组", "ok");
      else if (count === 0) toast(`已检查 ${res.length} 个模组，均为最新版本`, "ok");
      else toast(`发现 ${count} 个模组可更新`, "ok");
    } catch (e) {
      toast(`检查模组更新失败：${String(e)}`, "err");
    } finally {
      modChecking = false;
    }
  }

  async function runApplyModUpdates(inst: { id: string; mcVersion: string; loaderDesc: string }) {
    if (!modUpdates || modUpdating) return;
    const updatable = modUpdates.filter((x) => x.hasUpdate);
    if (updatable.length === 0) return;
    modUpdating = true;
    try {
      const summary = await invoke<{
        updatedCount: number;
        backupDir: string | null;
        failed: string[];
      }>("apply_mod_updates_cmd", {
        instanceId: inst.id,
        versionId: inst.mcVersion,
        items: updatable,
      });
      if (summary.failed.length > 0) {
        toast(`已升级 ${summary.updatedCount} 个模组，${summary.failed.length} 个失败`, "err");
      } else {
        toast(`已升级 ${summary.updatedCount} 个模组（旧版已自动备份）`, "ok");
      }
      modUpdates = null;
      await refreshContent();
    } catch (e) {
      toast(`应用模组更新失败：${String(e)}`, "err");
    } finally {
      modUpdating = false;
    }
  }

  async function runPreflightMods(inst: { id: string; mcVersion: string }) {
    if (preflightLoading) return;
    preflightLoading = true;
    try {
      preflightReport = await invoke<ModPreflightReport>("preflight_mods_cmd", {
        instanceId: inst.id,
        versionId: inst.mcVersion,
      });
      if (preflightReport.issues.length === 0) {
        toast(`预检通过：已扫描 ${preflightReport.scannedJars} 个模组，未发现冲突`, "ok");
      } else {
        toast(`预检发现 ${preflightReport.issues.length} 项依赖或版本提示`, "err");
      }
    } catch (e) {
      toast(`模组依赖预检失败：${String(e)}`, "err");
    } finally {
      preflightLoading = false;
    }
  }

  async function loadDetailedSaves(inst: { id: string; mcVersion: string }) {
    savesLoading = true;
    try {
      detailedSaves = await invoke<SaveWorldInfo[]>("list_saves_detailed_cmd", {
        instanceId: inst.id,
        versionId: inst.mcVersion,
      });
    } catch (e) {
      toast(`读取存档详情失败：${String(e)}`, "err");
      detailedSaves = [];
    } finally {
      savesLoading = false;
    }
  }

  async function toggleSaveDetail(inst: { id: string; mcVersion: string }, folder: string) {
    if (expandedSaveFolder === folder) {
      expandedSaveFolder = null;
      return;
    }
    expandedSaveFolder = folder;
    saveBusy = true;
    try {
      const [bks, dps] = await Promise.all([
        invoke<SaveBackupInfo[]>("list_save_backups_cmd", {
          instanceId: inst.id,
          versionId: inst.mcVersion,
          worldFolder: folder,
        }),
        invoke<SaveDatapackEntry[]>("list_save_datapacks_cmd", {
          instanceId: inst.id,
          versionId: inst.mcVersion,
          worldFolder: folder,
        }),
      ]);
      saveBackups = bks;
      saveDatapacks = dps;
    } catch (e) {
      toast(`读取存档备份/数据包失败：${String(e)}`, "err");
      saveBackups = [];
      saveDatapacks = [];
    } finally {
      saveBusy = false;
    }
  }

  async function runBackupSave(inst: { id: string; mcVersion: string }, folder: string) {
    if (saveBusy) return;
    saveBusy = true;
    try {
      const bk = await invoke<SaveBackupInfo>("backup_save_cmd", {
        instanceId: inst.id,
        versionId: inst.mcVersion,
        worldFolder: folder,
        maxKeep: 3,
      });
      toast(`已备份存档：${bk.fileName}`, "ok");
      await loadDetailedSaves(inst);
      if (expandedSaveFolder === folder) {
        saveBackups = await invoke<SaveBackupInfo[]>("list_save_backups_cmd", {
          instanceId: inst.id,
          versionId: inst.mcVersion,
          worldFolder: folder,
        });
      }
    } catch (e) {
      toast(`备份存档失败：${String(e)}`, "err");
    } finally {
      saveBusy = false;
    }
  }

  async function runRestoreSave(
    inst: { id: string; mcVersion: string },
    folder: string,
    backupFile: string,
  ) {
    const ok = await confirmAction({
      title: "回滚存档",
      message: "将使用该备份覆盖当前世界存档目录，确认继续？",
      detail: `${folder} ← ${backupFile}`,
    });
    if (!ok) return;
    saveBusy = true;
    try {
      await invoke("restore_save_backup_cmd", {
        instanceId: inst.id,
        versionId: inst.mcVersion,
        worldFolder: folder,
        backupFile,
      });
      toast(`已回滚存档：${folder}`, "ok");
      await loadDetailedSaves(inst);
    } catch (e) {
      toast(`回滚失败：${String(e)}`, "err");
    } finally {
      saveBusy = false;
    }
  }

  async function runToggleDatapack(
    inst: { id: string; mcVersion: string },
    folder: string,
    datapackName: string,
  ) {
    saveBusy = true;
    try {
      await invoke("toggle_save_datapack_cmd", {
        instanceId: inst.id,
        versionId: inst.mcVersion,
        worldFolder: folder,
        datapackName,
      });
      saveDatapacks = await invoke<SaveDatapackEntry[]>("list_save_datapacks_cmd", {
        instanceId: inst.id,
        versionId: inst.mcVersion,
        worldFolder: folder,
      });
    } catch (e) {
      toast(`切换数据包失败：${String(e)}`, "err");
    } finally {
      saveBusy = false;
    }
  }

  function switchVTab(t: VTab) {
    vTab = t;
    modUpdates = null;
    preflightReport = null;
    expandedSaveFolder = null;
    if (
      t === "mods" ||
      t === "resourcepacks" ||
      t === "shaderpacks" ||
      t === "saves" ||
      t === "screenshots"
    ) {
      contentState.kind = t;
      void refreshContent();
      if (t === "saves" && expandedId) {
        const inst = (instancesState.list ?? []).find((x) => x.id === expandedId);
        if (inst) void loadDetailedSaves(inst);
      }
    }
  }

  let shotViewer = $state<{ name: string; url: string } | null>(null);
  let shotLoading = $state(false);
  let contentImportEl = $state<HTMLInputElement | null>(null);
  let contentImporting = $state(false);
  let sunriseExpanded = $state(false);
  let sunriseTab = $state<"mods" | "resourcepacks" | "shaderpacks" | "saves" | "screenshots">("mods");
  let sunriseItems = $state<{ name: string; sizeBytes: number; isDir: boolean; modifiedAt: number; disabled: boolean }[]>([]);
  let sunriseLoading = $state(false);
  let sunriseImportEl = $state<HTMLInputElement | null>(null);

  async function loadSunriseContent(tab = sunriseTab) {
    sunriseLoading = true;
    try {
      sunriseItems = await invoke("list_content_cmd", { kind: tab, instanceId: "__sunrise__" });
    } catch (e) {
      toast(`读取 Sunrise 资源失败：${String(e)}`, "err");
      sunriseItems = [];
    } finally {
      sunriseLoading = false;
    }
  }
  async function toggleSunriseCard() {
    sunriseExpanded = !sunriseExpanded;
    if (sunriseExpanded) await loadSunriseContent(sunriseTab);
  }
  async function switchSunriseTab(t: typeof sunriseTab) {
    sunriseTab = t;
    await loadSunriseContent(t);
  }
  async function toggleSunriseItem(name: string) {
    try {
      await invoke("toggle_content_cmd", { kind: sunriseTab, name, instanceId: "__sunrise__" });
      await loadSunriseContent(sunriseTab);
    } catch (e) {
      toast(String(e), "err");
    }
  }
  async function deleteSunriseItem(name: string) {
    const ok = await confirmAction({
      title: "删除 Sunrise 内容",
      message: "确定要从 Sunrise 引擎中永久删除此项吗？此操作无法撤销。",
      detail: name,
    });
    if (!ok) return;
    try {
      await invoke("delete_content_cmd", { kind: sunriseTab, name, instanceId: "__sunrise__" });
      toast(`已删除 ${name}`, "ok");
      await loadSunriseContent(sunriseTab);
    } catch (e) {
      toast(String(e), "err");
    }
  }
  async function openSunriseShot(name: string) {
    if (shotLoading) return;
    shotLoading = true;
    try {
      const url = await invoke<string>("read_screenshot_data", { instanceId: "__sunrise__", name });
      shotViewer = { name, url };
    } catch (e) {
      toast(String(e), "err");
    } finally {
      shotLoading = false;
    }
  }
  async function onImportSunriseFiles(e: Event) {
    const input = e.target as HTMLInputElement;
    const files = input.files;
    if (!files || files.length === 0) return;
    contentImporting = true;
    let ok = 0;
    try {
      for (const file of Array.from(files)) {
        const buf = await file.arrayBuffer();
        await invoke("import_content_bytes_cmd", {
          kind: sunriseTab,
          filename: file.name,
          bytes: Array.from(new Uint8Array(buf)),
          instanceId: "__sunrise__",
        });
        ok += 1;
      }
      if (ok > 0) {
        toast(`已导入 ${ok} 个文件到 Sunrise`, "ok");
        await loadSunriseContent(sunriseTab);
      }
    } catch (err) {
      toast(`导入失败：${String(err)}`, "err");
    } finally {
      contentImporting = false;
      input.value = "";
    }
  }

  async function onImportLocalContent(e: Event, instanceId: string) {
    const input = e.target as HTMLInputElement;
    const files = input.files;
    if (!files || files.length === 0) return;
    if (
      vTab !== "mods" &&
      vTab !== "resourcepacks" &&
      vTab !== "shaderpacks" &&
      vTab !== "saves" &&
      vTab !== "screenshots"
    ) {
      return;
    }
    contentImporting = true;
    let okCount = 0;
    try {
      for (const file of Array.from(files)) {
        const buf = await file.arrayBuffer();
        await invoke("import_content_bytes_cmd", {
          kind: vTab,
          filename: file.name,
          bytes: Array.from(new Uint8Array(buf)),
          instanceId,
        });
        okCount += 1;
      }
      if (okCount > 0) {
        toast(`已导入 ${okCount} 个文件`, "ok");
        await refreshContent();
      }
    } catch (err) {
      toast(`导入失败：${String(err)}`, "err");
    } finally {
      contentImporting = false;
      input.value = "";
    }
  }

  function shotPortal(node: HTMLElement) {
    document.body.appendChild(node);
    return {
      destroy() {
        node.remove();
      },
    };
  }

  async function openScreenshot(name: string) {
    if (shotLoading) return;
    shotLoading = true;
    try {
      const url = await invoke<string>("read_screenshot_data", {
        instanceId: instancesState.selectedId,
        name,
      });
      shotViewer = { name, url };
    } catch (e) {
      toast(String(e), "err");
    } finally {
      shotLoading = false;
    }
  }
  function closeScreenshot() {
    shotViewer = null;
  }

  function armRename(inst: { id: string; name: string }) {
    openMenuId = null;
    renamingId = renamingId === inst.id ? null : inst.id;
    renameDraft = inst.name;
  }
  function submitRename(inst: { id: string }) {
    void renameInstance(inst.id, renameDraft);
    renamingId = null;
  }

  async function selectVersion(inst: { id: string; mcVersion: string; loaderVersionId?: string | null; selected: boolean }) {
    if (!inst.selected) {
      await instanceAction("select", inst.id);
    }
    if (inst.loaderVersionId && versionsState.installed.includes(inst.loaderVersionId)) {
      versionsState.selected = inst.loaderVersionId;
    } else if (versionsState.installed.includes(inst.id)) {
      versionsState.selected = inst.id;
    } else if (versionsState.installed.includes(inst.mcVersion)) {
      versionsState.selected = inst.mcVersion;
    }
    window.localStorage.setItem("quartz.selectedVersion", versionsState.selected);
  }

  async function launchFromVersion(inst: { id: string; mcVersion: string; loaderVersionId?: string | null; selected: boolean }) {
    await selectVersion(inst);
    void launch();
  }

  async function handleDeleteClick(inst: { id: string; name?: string }) {
    openMenuId = null;
    const ok = await confirmAction({
      title: "删除版本",
      message: "删除后将永久移除该版本实例及其存档、模组与配置文件，无法恢复。",
      detail: inst.name ? `${inst.name} (${inst.id})` : inst.id,
    });
    if (!ok) return;
    await instanceAction("delete", inst.id);
    void refreshInstances();
  }

  async function handleDeleteContentClick(name: string) {
    const ok = await confirmAction({
      title: "删除文件",
      message: "确定要永久删除此文件吗？此操作无法撤销。",
      detail: name,
    });
    if (!ok) return;
    await deleteContent(name);
  }

  /* ---- 服务器列表 ---- */
  interface ServerEntryL {
    id: string;
    name: string;
    address: string;
  }
  const serversByInstance = $state<Record<string, ServerEntryL[]>>(loadServers());
  function loadServers(): Record<string, ServerEntryL[]> {
    try {
      return JSON.parse(window.localStorage.getItem("quartz.servers") ?? "{}") as Record<
        string,
        ServerEntryL[]
      >;
    } catch {
      return {};
    }
  }
  function persistServers() {
    window.localStorage.setItem("quartz.servers", JSON.stringify(serversByInstance));
  }
  function serversOf(id: string): ServerEntryL[] {
    return serversByInstance[id] ?? [];
  }
  let serverEdit = $state<{
    instanceId: string;
    editId: string | null;
    name: string;
    address: string;
  } | null>(null);
  function armServerAdd(instanceId: string) {
    serverEdit = { instanceId, editId: null, name: "", address: "" };
  }
  function armServerEdit(instanceId: string, entry: ServerEntryL) {
    serverEdit = { instanceId, editId: entry.id, name: entry.name, address: entry.address };
  }
  function submitServer() {
    if (!serverEdit) return;
    const list = serversByInstance[serverEdit.instanceId] ?? [];
    if (serverEdit.editId) {
      const i = list.findIndex((e) => e.id === serverEdit?.editId);
      if (i >= 0) {
        list[i] = {
          id: list[i].id,
          name: serverEdit.name.trim(),
          address: serverEdit.address.trim(),
        };
      }
    } else {
      list.push({
        id: `srv-${Date.now()}`,
        name: serverEdit.name.trim() || "未命名服务器",
        address: serverEdit.address.trim(),
      });
    }
    serversByInstance[serverEdit.instanceId] = list;
    persistServers();
    serverEdit = null;
  }
  async function deleteServer(instanceId: string, entryId: string, entryName?: string) {
    const ok = await confirmAction({
      title: "删除服务器",
      message: "确定要从列表中移除该服务器条目吗？",
      detail: entryName || entryId,
    });
    if (!ok) return;
    const list = (serversByInstance[instanceId] ?? []).filter((e) => e.id !== entryId);
    serversByInstance[instanceId] = list;
    persistServers();
  }

  /* ---- 版本导出三步流 ---- */
  type ExportStep = "type" | "info" | "files";
  const EXPORT_FORMATS = [
    {
      id: "mrpack",
      label: "Modrinth（.mrpack）",
      note: "modrinth.index.json + overrides，兼容 Modrinth / Prism / HMCL",
    },
    {
      id: "curseforge",
      label: "CurseForge（manifest.zip）",
      note: "manifest.json + overrides，兼容 CurseForge / PCL2 / HMCL",
    },
    {
      id: "multimc",
      label: "MultiMC（mmc-pack.zip）",
      note: "mmc-pack.json + instance.cfg + .minecraft，兼容 MultiMC / Prism",
    },
  ] as const;
  let exportState = $state<{
    instanceId: string | null;
    step: ExportStep;
    format: "mrpack" | "curseforge" | "multimc";
    name: string;
    version: string;
    author: string;
    summary: string;
    files: string[];
  } | null>(null);
  function armExport(instanceId: string, name: string) {
    openMenuId = null;
    exportState = {
      instanceId,
      step: "type",
      format: "curseforge",
      name: `${name} 整合包`,
      version: "1.0.0",
      author: session.account?.username ?? "",
      summary: "",
      files: ["mods/", "config/"],
    };
  }
  function exportSelectableFiles(): string[] {
    return ["mods/", "resourcepacks/", "shaderpacks/", "saves/", "config/", "options.txt"];
  }
  function toggleExportFile(f: string) {
    if (!exportState) return;
    const i = exportState.files.indexOf(f);
    if (i >= 0) exportState.files.splice(i, 1);
    else exportState.files.push(f);
  }
  async function finishExport() {
    if (!exportState || !exportState.instanceId) return;
    const req = exportState;
    const inst = instancesState.list.find((x) => x.id === req.instanceId);
    exportState = null;
    try {
      const loaderParts = (inst?.loaderDesc ?? "").trim().split(/\s+/);
      const loaderKind =
        loaderParts[0] && !loaderParts[0].includes("原版")
          ? loaderParts[0].toLowerCase()
          : null;
      const loaderVersion = loaderParts[1] ?? null;
      const res = await invoke<{
        outputPath: string;
        formatLabel?: string;
        fileCount: number;
        totalBytes: number;
      }>("export_modpack_cmd", {
        versionId: inst?.mcVersion ?? req.instanceId,
        instanceId: req.instanceId,
        packName: req.name || inst?.name || req.instanceId,
        format: req.format,
        packVersion: req.version || "1.0.0",
        author: req.author || "",
        summary: req.summary || "",
        files: req.files,
        loaderKind,
        loaderVersion,
      });
      const label = res.formatLabel ?? req.format;
      toast(`已导出 ${label} 整合包（${res.fileCount} 个文件）：${res.outputPath}`, "ok");
    } catch (e) {
      toast(`导出整合包失败：${String(e)}`, "err");
    }
  }
</script>

<svelte:window onclick={closeMenus} />

<section class="page page-wide">
  <div class="page-head rise" style="--i:0">
    <h2>版本管理</h2>
    <p class="page-sub">管理实例配置、模组、资源包、光影与存档。</p>
  </div>

  <div class="vm-layout rise" style="--i:1">
    <!-- 左侧游戏目录栏 -->
    <aside class="vm-left card panel">
      <div class="vm-left-title">
        <Icon name="folder" />
        <span>游戏目录</span>
      </div>
      <div class="game-path-list">
        <div class="game-path-item selected">
          <span class="game-path-name">默认目录</span>
          <code class="game-path">{envState.gameDir}</code>
        </div>
      </div>
      <button
        class="btn btn-sm btn-ghost vm-left-btn"
        onclick={() => toast("自定义多游戏目录将在后续版本支持", "")}
      >
        <Icon name="plus" />
        <span>添加游戏路径</span>
      </button>
      <button
        class="btn btn-sm btn-ghost vm-left-btn"
        onclick={() => toast("冗余文件清理功能即将推出", "")}
      >
        清理游戏文件
      </button>
    </aside>

    <!-- 右侧版本列表 -->
    <div class="vm-main">
      <div class="vm-toolbar">
        <div class="vm-toolbar-actions card panel">
          <button class="btn btn-sm btn-primary vm-tool-btn" onclick={() => navigateToDownload("game")}>
            <Icon name="download" />
            <span>安装新版本</span>
          </button>
          <button class="btn btn-sm btn-ghost vm-tool-btn" onclick={() => void refreshInstances()}>
            <Icon name="refresh" />
            <span>刷新</span>
          </button>
        </div>
        <div class="vm-toolbar-cats card panel">
          {#each [{ id: "all", label: "全部", n: counts.all }, { id: "vanilla", label: "原版", n: counts.vanilla }, { id: "modded", label: "带加载器", n: counts.modded }] as c (c.id)}
            <button class="chip" class:active={cat === c.id} onclick={() => (cat = c.id as Cat)}>
              {c.label} ({c.n})
            </button>
          {/each}
        </div>
        <div class="search-box vm-search">
          <Icon name="search" />
          <input placeholder="搜索版本名 / MC 版本 / 加载器" autocomplete="off" bind:value={search} />
        </div>
      </div>

      <!-- 置顶 Sunrise 原生引擎版本卡 -->
      <div class="card panel vm-card" style="margin-bottom:10px">
        <div class="vm-card-row">
          <span class="avatar" style="background:rgba(168,85,247,0.18);color:#c084fc">R</span>
          <div class="vm-card-meta">
            <div class="vm-card-name">
              <span>Rust 26.3（Sunrise 原生引擎）</span>
              <span class="badge badge-purple">原生 Rust</span>
              <span class="badge badge-ok">无需 JIT</span>
            </div>
            <div class="vm-card-sub">独立目录 sunrise/game · 支持原生/WASM 模组、资源包、光影与存档</div>
          </div>
          <div class="vm-card-actions">
            <button class="btn btn-sm btn-primary" onclick={() => showPage("rustmc")}>去启动</button>
            <button class="btn btn-sm btn-ghost" onclick={() => void toggleSunriseCard()}>
              {sunriseExpanded ? "收起" : "管理资源"}
            </button>
          </div>
        </div>
        {#if sunriseExpanded}
          <div class="instance-settings" in:fade={{ duration: 140 }}>
            <div class="chip-row">
              {#each [{ id: "mods", label: "模组" }, { id: "resourcepacks", label: "资源包" }, { id: "shaderpacks", label: "光影" }, { id: "saves", label: "存档" }, { id: "screenshots", label: "截图" }] as t (t.id)}
                <button
                  class="chip"
                  class:active={sunriseTab === t.id}
                  onclick={() => void switchSunriseTab(t.id as typeof sunriseTab)}
                >
                  {t.label}
                </button>
              {/each}
              <button class="chip" onclick={() => showPage("rustmc")}>高级画质选项 →</button>
            </div>
            <div class="kv kv-row">
              <span class="kv-key">作用域</span>
              <span class="kv-val">Sunrise 原生引擎（sunrise/game/{sunriseTab}）</span>
              <input
                bind:this={sunriseImportEl}
                type="file"
                multiple
                style="display:none"
                onchange={onImportSunriseFiles}
              />
              <button
                class="btn btn-sm btn-primary"
                disabled={contentImporting}
                onclick={() => sunriseImportEl?.click()}
              >
                {contentImporting ? "导入中…" : "+ 导入本地文件"}
              </button>
            </div>
            <div class="version-list">
              {#if sunriseLoading}
                <div class="list-note">加载中…</div>
              {:else if sunriseItems.length === 0}
                <div class="list-note">暂无文件，可点上方「+ 导入本地文件」或前往「下载」选择安装到 Rust 26.3</div>
              {:else}
                {#each sunriseItems as item (item.name)}
                  <div class="v-row">
                    <span class="v-name" style="min-width:auto" class:disabled-item={item.disabled}>{item.name}</span>
                    <span class="v-badges">
                      {bytes(item.sizeBytes)}
                      {#if item.disabled}<span class="badge badge-warn">已禁用</span>{/if}
                    </span>
                    <span class="v-actions">
                      {#if (sunriseTab === "mods" || sunriseTab === "resourcepacks" || sunriseTab === "shaderpacks") && !item.isDir}
                        <button class="btn btn-sm" onclick={() => void toggleSunriseItem(item.name)}>
                          {item.disabled ? "启用" : "禁用"}
                        </button>
                      {/if}
                      {#if sunriseTab === "screenshots" && !item.isDir}
                        <button class="btn btn-sm" onclick={() => void openSunriseShot(item.name)}>查看</button>
                      {/if}
                      <button class="btn btn-sm btn-danger" onclick={() => void deleteSunriseItem(item.name)}>删除</button>
                    </span>
                  </div>
                {/each}
              {/if}
            </div>
          </div>
        {/if}
      </div>

      {#if instancesState.list === null}
        <div class="list-note panel">加载中…</div>
      {:else if filteredInstances.length === 0}
        <div class="vm-empty panel">
          <p>
            {instancesState.list.length === 0
              ? "还没有安装任何版本"
              : "没有匹配当前筛选条件的版本"}
          </p>
          {#if instancesState.list.length === 0}
            <button
              class="btn btn-primary"
              style="margin-top:12px"
              onclick={() => navigateToDownload("game")}
            >
              前往下载 Minecraft
            </button>
          {/if}
        </div>
      {:else}
        <div class="account-list">
          {#each filteredInstances as inst (inst.id)}
            <div class="card panel account-card" class:selected={inst.selected} class:menu-open={openMenuId === inst.id}>
              {#if renamingId === inst.id}
                <div class="vm-rename-row">
                  <span class="avatar">{inst.name.slice(0, 1).toUpperCase()}</span>
                  <input
                    bind:value={renameDraft}
                    onkeydown={(e) => e.key === "Enter" && submitRename(inst)}
                  />
                  <button class="btn btn-sm btn-primary" onclick={() => submitRename(inst)}>保存</button>
                  <button class="btn btn-sm btn-ghost" onclick={() => (renamingId = null)}>取消</button>
                </div>
              {:else}
                <button
                  class="vm-item-main"
                  onclick={() => void selectVersion(inst)}
                  aria-label="设为当前版本"
                >
                  <span class="avatar">{inst.name.slice(0, 1).toUpperCase()}</span>
                  <div class="account-info">
                    <div class="account-name">
                      {#if pinned.includes(inst.id)}<span class="badge badge-warn">置顶</span>{/if}
                      <span>{inst.name}</span>
                      {#if inst.selected}<span class="badge badge-ok">当前</span>{/if}
                      {#if inst.renderer}<span class="badge badge-dim">{inst.renderer}</span>{/if}
                    </div>
                    <div class="account-sub">
                      {inst.mcVersion} · {inst.loaderDesc} · Java {inst.javaMajor} · {inst.memoryMb > 0 ? `${inst.memoryMb} MB（独立）` : '跟随全局内存'}
                    </div>
                  </div>
                </button>
              {/if}

              <!-- 高频操作外露：启动 + 版本设置 + 更多菜单 -->
              <div class="account-actions">
                <button
                  class="btn btn-sm btn-primary vm-play-btn"
                  title="启动该版本"
                  onclick={() => void launchFromVersion(inst)}
                >
                  <Icon name="play" />
                  <span>启动</span>
                </button>
                <button
                  class="btn btn-sm"
                  class:btn-active-tab={expandedId === inst.id}
                  onclick={() => toggleExpand(inst)}
                >
                  <Icon name="settings" />
                  <span>{expandedId === inst.id ? "收起" : "设置"}</span>
                </button>

                <div class="vm-more-wrap">
                  <button
                    class="btn btn-sm btn-ghost vm-more-btn"
                    aria-label="更多操作"
                    aria-expanded={openMenuId === inst.id}
                    onclick={(e) => {
                      e.stopPropagation();
                      toggleMoreMenu(inst.id);
                    }}
                  >
                    <Icon name="more" />
                  </button>

                  {#if openMenuId === inst.id}
                    <div
                      class="vm-more-menu card panel"
                      role="menu"
                      tabindex="-1"
                      transition:fade={{ duration: 110 }}
                      onclick={(e) => e.stopPropagation()}
                    >
                      <button class="vm-menu-item" onclick={() => armRename(inst)}>
                        <Icon name="edit" />
                        <span>重命名</span>
                      </button>
                      <button
                        class="vm-menu-item"
                        onclick={() => {
                          openMenuId = null;
                          void duplicateInstance(inst.id);
                        }}
                      >
                        <Icon name="copy" />
                        <span>复制实例</span>
                      </button>
                      <button class="vm-menu-item" onclick={() => armExport(inst.id, inst.name)}>
                        <Icon name="download" />
                        <span>导出整合包</span>
                      </button>
                      <button class="vm-menu-item" onclick={() => togglePin(inst.id)}>
                        <Icon name="pin" />
                        <span>{pinned.includes(inst.id) ? "取消置顶" : "置顶"}</span>
                      </button>
                      <div class="vm-menu-sep"></div>
                      <button
                        class="vm-menu-item danger"
                        onclick={() => void handleDeleteClick(inst)}
                      >
                        <Icon name="trash" />
                        <span>删除版本</span>
                      </button>
                    </div>
                  {/if}
                </div>
              </div>

              <!-- 展开的版本设置面板 -->
              {#if expandedId === inst.id}
                <div class="instance-settings" in:fade={{ duration: 140 }}>
                  <div class="chip-row">
                    {#each [{ id: "overview", label: "概览" }, { id: "mods", label: "模组" }, { id: "resourcepacks", label: "资源包" }, { id: "shaderpacks", label: "光影" }, { id: "saves", label: "存档" }, { id: "screenshots", label: "截图" }, { id: "servers", label: "服务器" }] as t (t.id)}
                      <button
                        class="chip"
                        class:active={vTab === t.id}
                        onclick={() => switchVTab(t.id as VTab)}
                      >
                        {t.label}
                      </button>
                    {/each}
                    <button class="chip" onclick={() => showPage("logs")}>日志</button>
                  </div>

                  {#if vTab === "overview"}
                    <div class="kv" style="margin-bottom:8px">
                      <span class="kv-key">版本隔离（按版本覆盖）</span>
                      <select
                        style="flex:1"
                        value={inst.isolationMode ?? "global"}
                        onchange={(e) =>
                          void setVersionIsolation(
                            inst.id,
                            (e.target as HTMLSelectElement).value as "global" | "on" | "off",
                          )}
                      >
                        <option value="global">
                          跟随全局（当前 {inst.isolationEffective ? "已隔离" : "共享 .minecraft"}）
                        </option>
                        <option value="on">强制隔离（独立 versions/{inst.id}）</option>
                        <option value="off">强制共享（共用 .minecraft）</option>
                      </select>
                    </div>
                    <div class="kv">
                      <span class="kv-key">内存分配（按版本覆盖）</span>
                      <select
                        style="flex:1"
                        value={isCustomMemory(inst) ? "custom" : "global"}
                        onchange={(e) => onMemoryModeChange(inst, (e.target as HTMLSelectElement).value)}
                      >
                        <option value="global">
                          跟随全局（当前 {settingsState.autoMemory ? "自动 " : ""}{settingsState.memory} MB）
                        </option>
                        <option value="custom">独立指定内存</option>
                      </select>
                    </div>
                    {#if isCustomMemory(inst)}
                      <div class="kv" style="margin-top:8px">
                        <span class="kv-key">独立内存上限</span>
                        <span class="kv-val">{memDraft[inst.id] ?? (inst.memoryMb || settingsState.memory)} MB</span>
                      </div>
                      <input
                        type="range"
                        min="512"
                        max="8192"
                        step="256"
                        value={memDraft[inst.id] ?? (inst.memoryMb || settingsState.memory)}
                        oninput={(e) => (memDraft[inst.id] = Number((e.target as HTMLInputElement).value))}
                      />
                      <button
                        class="btn btn-sm btn-primary"
                        style="margin-top:8px;align-self:flex-start"
                        onclick={() => setInstanceMemory(inst.id, memDraft[inst.id] ?? (inst.memoryMb || settingsState.memory))}
                      >
                        保存独立内存
                      </button>
                    {/if}
                    <div class="kv" style="margin-top:10px">
                      <span class="kv-key">渲染层（按版本覆盖）</span>
                      <select
                        style="flex:1"
                        value={inst.renderer ?? ""}
                        onchange={(e) =>
                          setInstanceRenderer(inst.id, (e.target as HTMLSelectElement).value || null)}
                      >
                        <option value="">跟随全局</option>
                        {#each envState.renderers.filter((r) => r.installed) as r (r.id)}
                          <option value={r.id}>{r.name}</option>
                        {/each}
                      </select>
                    </div>
                    <p class="hint">单版本设置优先于全局设置。</p>
                  {:else if vTab === "servers"}
                    <div class="kv kv-row">
                      <span class="kv-key">多人联机服务器</span>
                      <span class="kv-val">{serversOf(inst.id).length} 个条目</span>
                      <button class="btn btn-sm btn-primary" onclick={() => armServerAdd(inst.id)}>
                        添加服务器
                      </button>
                    </div>
                    {#if serverEdit && serverEdit.instanceId === inst.id}
                      <div class="add-row">
                        <input placeholder="服务器名称" bind:value={serverEdit.name} />
                        <input placeholder="地址（host:port）" bind:value={serverEdit.address} />
                        <button class="btn btn-sm btn-primary" onclick={submitServer}>保存</button>
                        <button class="btn btn-sm btn-ghost" onclick={() => (serverEdit = null)}>取消</button>
                      </div>
                    {/if}
                    <div class="version-list">
                      {#if serversOf(inst.id).length === 0}
                        <div class="list-note">暂无服务器条目，点击「添加服务器」创建</div>
                      {:else}
                        {#each serversOf(inst.id) as entry (entry.id)}
                          <div class="v-row">
                            <span class="avatar avatar-sm">{entry.name.slice(0, 1).toUpperCase()}</span>
                            <div style="flex:1;min-width:0">
                              <div class="v-name" style="min-width:auto">{entry.name}</div>
                              <div class="hint">{entry.address}</div>
                            </div>
                            <span class="v-actions">
                              <button
                                class="btn btn-sm btn-primary"
                                onclick={async () => {
                                  await selectVersion(inst);
                                  void launch(entry.address);
                                }}
                              >
                                进服
                              </button>
                              <button class="btn btn-sm btn-ghost" onclick={() => armServerEdit(inst.id, entry)}>
                                编辑
                              </button>
                              <button
                                class="btn btn-sm btn-danger"
                                onclick={() => void deleteServer(inst.id, entry.id, entry.name)}
                              >
                                删除
                              </button>
                            </span>
                          </div>
                        {/each}
                      {/if}
                    </div>
                  {:else}
                    <div class="kv kv-row">
                      <span class="kv-key">作用域</span>
                      <span class="kv-val">
                        {instancesState.selectedId === inst.id
                          ? `版本 ${inst.name}`
                          : "切到该版本后生效（点击版本行即可选中）"}
                      </span>
                      <input
                        bind:this={contentImportEl}
                        type="file"
                        multiple
                        style="display:none"
                        onchange={(e) => onImportLocalContent(e, inst.id)}
                      />
                      <button
                        class="btn btn-sm btn-primary"
                        disabled={contentImporting}
                        onclick={() => contentImportEl?.click()}
                      >
                        {contentImporting ? "导入中…" : "+ 导入本地文件"}
                      </button>
                    </div>
                    {#if vTab === "mods"}
                      <div class="mod-tools-bar">
                        <button
                          class="btn btn-sm"
                          disabled={modChecking}
                          onclick={() => runCheckModUpdates(inst)}
                        >
                          {modChecking ? "检查更新中…" : "检查模组更新"}
                        </button>
                        {#if modUpdates && modUpdates.some((x) => x.hasUpdate)}
                          <button
                            class="btn btn-sm btn-primary"
                            disabled={modUpdating}
                            onclick={() => runApplyModUpdates(inst)}
                          >
                            {modUpdating
                              ? "升级中…"
                              : `一键升级 (${modUpdates.filter((x) => x.hasUpdate).length})`}
                          </button>
                        {/if}
                        <button
                          class="btn btn-sm"
                          disabled={preflightLoading}
                          onclick={() => runPreflightMods(inst)}
                        >
                          {preflightLoading ? "预检中…" : "依赖与版本预检"}
                        </button>
                      </div>
                      {#if modUpdates && modUpdates.some((x) => x.hasUpdate)}
                        <div class="mod-diagnostic-box">
                          <div class="mod-diag-title">可更新模组（升级前自动备份至 mods/.backup/）</div>
                          {#each modUpdates.filter((x) => x.hasUpdate) as up (up.sha1)}
                            <div class="mod-diag-row">
                              <span class="mod-diag-name">{up.fileName}</span>
                              <span class="badge badge-ok">→ {up.latestVersionNumber}</span>
                            </div>
                          {/each}
                        </div>
                      {/if}
                      {#if preflightReport}
                        <div class="mod-diagnostic-box">
                          <div class="mod-diag-title">
                            预检结果（已扫描 {preflightReport.scannedJars} 个模组 · {preflightReport.issues.length} 项提示）
                          </div>
                          {#if preflightReport.issues.length === 0}
                            <div class="mod-diag-row">全部模组前置依赖与 MC 版本校验通过。</div>
                          {:else}
                            {#each preflightReport.issues as iss, idx (idx)}
                              <div class="mod-diag-row">
                                <span class="badge" class:badge-danger={iss.severity === "error"} class:badge-warn={iss.severity === "warn"}>
                                  {iss.severity === "error" ? "冲突" : "提示"}
                                </span>
                                <span>{iss.message}</span>
                              </div>
                            {/each}
                          {/if}
                        </div>
                      {/if}
                    {/if}
                    {#if vTab === "saves"}
                      <div class="version-list">
                        {#if savesLoading && detailedSaves === null}
                          <div class="list-note">正在解析存档 level.dat…</div>
                        {:else if !detailedSaves || detailedSaves.length === 0}
                          <div class="list-note">暂无世界存档，进入单人游戏创建世界后将自动显示</div>
                        {:else}
                          {#each detailedSaves as world (world.folderName)}
                            <div class="v-row save-row">
                              <div class="save-main">
                                <div class="save-title-line">
                                  <span class="v-name" style="min-width:auto">{world.worldName}</span>
                                  <span class="badge">{world.gameMode}</span>
                                  {#if world.hardcore}
                                    <span class="badge badge-danger">极限</span>
                                  {/if}
                                  {#if world.mcVersion}
                                    <span class="badge badge-dim">{world.mcVersion}</span>
                                  {/if}
                                </div>
                                <div class="v-badges">
                                  {bytes(world.sizeBytes)}
                                  {#if world.seed !== null}
                                    · 种子 {world.seed}
                                  {/if}
                                  · 备份 {world.backupCount} · 数据包 {world.datapackCount}
                                </div>
                              </div>
                              <span class="v-actions">
                                <button
                                  class="btn btn-sm"
                                  disabled={saveBusy}
                                  onclick={() => runBackupSave(inst, world.folderName)}
                                >
                                  备份
                                </button>
                                <button
                                  class="btn btn-sm"
                                  onclick={() => toggleSaveDetail(inst, world.folderName)}
                                >
                                  {expandedSaveFolder === world.folderName ? "收起" : "备份/数据包"}
                                </button>
                                <button
                                  class="btn btn-sm btn-danger"
                                  onclick={async () => {
                                    await handleDeleteContentClick(world.folderName);
                                    await loadDetailedSaves(inst);
                                  }}
                                >
                                  删除
                                </button>
                              </span>
                            </div>
                            {#if expandedSaveFolder === world.folderName}
                              <div class="mod-diagnostic-box">
                                <div class="mod-diag-title">历史备份（启动前自动轮转保留最近 3 份）</div>
                                {#if saveBackups.length === 0}
                                  <div class="mod-diag-row">暂无备份，点击「备份」可立即创建。</div>
                                {:else}
                                  {#each saveBackups as bk (bk.fileName)}
                                    <div class="mod-diag-row">
                                      <span class="mod-diag-name">{bk.fileName}</span>
                                      <span class="v-badges">{bytes(bk.sizeBytes)}</span>
                                      <button
                                        class="btn btn-sm"
                                        disabled={saveBusy}
                                        onclick={() => runRestoreSave(inst, world.folderName, bk.fileName)}
                                      >
                                        回滚
                                      </button>
                                    </div>
                                  {/each}
                                {/if}
                                <div class="mod-diag-title" style="margin-top:8px">世界数据包 (datapacks/)</div>
                                {#if saveDatapacks.length === 0}
                                  <div class="mod-diag-row">该世界尚未安装数据包。</div>
                                {:else}
                                  {#each saveDatapacks as dp (dp.name)}
                                    <div class="mod-diag-row">
                                      <span class="mod-diag-name" class:disabled-item={dp.disabled}>{dp.name}</span>
                                      {#if dp.disabled}
                                        <span class="badge badge-warn">已禁用</span>
                                      {/if}
                                      <button
                                        class="btn btn-sm"
                                        disabled={saveBusy}
                                        onclick={() => runToggleDatapack(inst, world.folderName, dp.name)}
                                      >
                                        {dp.disabled ? "启用" : "禁用"}
                                      </button>
                                    </div>
                                  {/each}
                                {/if}
                              </div>
                            {/if}
                          {/each}
                        {/if}
                      </div>
                    {:else}
                    <div class="version-list">
                      {#if contentState.error}
                        <div class="list-note">加载失败：{contentState.error}</div>
                      {:else if contentState.list === null}
                        <div class="list-note">加载中…</div>
                      {:else if contentState.list.length === 0}
                        <div class="list-note">暂无内容，可在「下载」页获取</div>
                      {:else}
                        {#each contentState.list as item (item.name)}
                          <div class="v-row">
                            <span
                              class="v-name"
                              style="min-width:auto"
                              class:disabled-item={item.disabled}
                            >
                              {item.name}
                            </span>
                            <span class="v-badges">
                              {bytes(item.sizeBytes)}
                              {#if item.modifiedAt}
                                · {new Date(item.modifiedAt * 1000).toLocaleDateString()}
                              {/if}
                              {#if item.disabled}
                                <span class="badge badge-warn">已禁用</span>
                              {/if}
                            </span>
                            <span class="v-actions">
                              {#if (vTab === "mods" || vTab === "resourcepacks" || vTab === "shaderpacks") && !item.isDir}
                                <button class="btn btn-sm" onclick={() => toggleContent(item.name)}>
                                  {item.disabled ? "启用" : "禁用"}
                                </button>
                              {/if}
                              {#if vTab === "screenshots" && !item.isDir}
                                <button class="btn btn-sm" onclick={() => openScreenshot(item.name)}>
                                  查看
                                </button>
                              {/if}
                              <button
                                class="btn btn-sm btn-danger"
                                onclick={() => handleDeleteContentClick(item.name)}
                              >
                                删除
                              </button>
                            </span>
                          </div>
                        {/each}
                      {/if}
                    </div>
                    {/if}
                    {#if vTab === "mods" || vTab === "resourcepacks" || vTab === "shaderpacks"}
                      <p class="hint">禁用仅重命名为 .disabled，随时可恢复；可直接导入本地 .jar / .zip 文件。</p>
                    {/if}
                  {/if}
                </div>
              {/if}

              <!-- 版本导出三步流 -->
              {#if exportState && exportState.instanceId === inst.id}
                <div class="instance-settings export-flow" in:fade={{ duration: 140 }}>
                  <div class="card-title-row">
                    <Icon name="download" />
                    <h3>导出版本整合包</h3>
                    <span class="title-spacer"></span>
                    <button class="btn btn-sm btn-ghost" onclick={() => (exportState = null)}>关闭</button>
                  </div>
                  {#if exportState.step === "type"}
                    <div class="export-steps">
                      <span class="badge badge-ok">① 选格式</span>
                      <span class="badge badge-dim">② 编辑信息</span>
                      <span class="badge badge-dim">③ 选文件</span>
                    </div>
                    {#each EXPORT_FORMATS as f (f.id)}
                      <button
                        class="dlg-item"
                        class:checked={exportState.format === f.id}
                        onclick={() => (exportState ? (exportState.format = f.id) : null)}
                      >
                        <span class="dlg-item-main">
                          <span class="dlg-item-name">{f.label}</span>
                          <span class="dlg-item-sub">{f.note}</span>
                        </span>
                      </button>
                    {/each}
                    <button
                      class="btn btn-primary"
                      style="align-self:flex-start"
                      onclick={() => exportState && (exportState.step = "info")}
                    >
                      下一步
                    </button>
                  {:else if exportState.step === "info"}
                    <div class="export-steps">
                      <span class="badge badge-dim">① 选格式</span>
                      <span class="badge badge-ok">② 编辑信息</span>
                      <span class="badge badge-dim">③ 选文件</span>
                    </div>
                    <div class="add-row"><input placeholder="整合包名称" bind:value={exportState.name} /></div>
                    <div class="add-row">
                      <input placeholder="版本号" bind:value={exportState.version} />
                      <input placeholder="作者" bind:value={exportState.author} />
                    </div>
                    <textarea
                      class="tree"
                      rows="2"
                      placeholder="简介（显示在平台主页）"
                      bind:value={exportState.summary}
                    ></textarea>
                    <div class="kv">
                      <span class="kv-key">格式</span>
                      <span class="kv-val">
                        {EXPORT_FORMATS.find((f) => f.id === exportState?.format)?.label}
                      </span>
                    </div>
                    <div style="display:flex;gap:8px">
                      <button
                        class="btn btn-ghost"
                        onclick={() => exportState && (exportState.step = "type")}
                      >
                        上一步
                      </button>
                      <button
                        class="btn btn-primary"
                        onclick={() => exportState && (exportState.step = "files")}
                      >
                        下一步
                      </button>
                    </div>
                  {:else}
                    <div class="export-steps">
                      <span class="badge badge-dim">① 选格式</span>
                      <span class="badge badge-dim">② 编辑信息</span>
                      <span class="badge badge-ok">③ 选文件</span>
                    </div>
                    <div class="chip-row">
                      {#each exportSelectableFiles() as f (f)}
                        <button
                          class="chip"
                          class:active={exportState.files.includes(f)}
                          onclick={() => toggleExportFile(f)}
                        >
                          {f}
                        </button>
                      {/each}
                    </div>
                    <p class="hint">
                      已选 {exportState.files.length} 类文件 · 格式：
                      {exportState.format === "curseforge"
                        ? "manifest.json + overrides/"
                        : "mmc-pack.json + instance.cfg"}
                    </p>
                    <div style="display:flex;gap:8px">
                      <button
                        class="btn btn-ghost"
                        onclick={() => exportState && (exportState.step = "info")}
                      >
                        上一步
                      </button>
                      <button
                        class="btn btn-primary"
                        disabled={exportState.files.length === 0}
                        onclick={finishExport}
                      >
                        生成导出清单
                      </button>
                    </div>
                  {/if}
                </div>
              {/if}
            </div>
          {/each}
        </div>
      {/if}
    </div>
  </div>

  {#if shotViewer}
    <div class="shot-root" use:shotPortal transition:fade={{ duration: 140 }}>
      <button class="shot-backdrop" aria-label="关闭截图" onclick={closeScreenshot}></button>
      <img class="shot-img" src={shotViewer.url} alt={shotViewer.name} />
      <div class="shot-bar">
        <span class="shot-name">{shotViewer.name}</span>
        <button class="btn btn-sm btn-ghost" onclick={closeScreenshot}>关闭</button>
      </div>
    </div>
  {/if}
</section>

<style>
  .account-card.menu-open {
    position: relative;
    z-index: 40;
  }

  .shot-root {
    position: fixed;
    inset: 0;
    z-index: 70;
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .shot-backdrop {
    position: absolute;
    inset: 0;
    border: none;
    background: rgba(0, 0, 0, 0.82);
    cursor: zoom-out;
  }
  .shot-img {
    position: relative;
    max-width: 92vw;
    max-height: 86vh;
    object-fit: contain;
    border-radius: var(--r-md, 12px);
    box-shadow: 0 12px 40px rgba(0, 0, 0, 0.5);
    background: #000;
  }
  .shot-bar {
    position: absolute;
    top: 10px;
    right: 12px;
    display: flex;
    align-items: center;
    gap: 10px;
    color: #fff;
    font-size: 12.5px;
  }
  .shot-name {
    max-width: 40vw;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    opacity: 0.85;
  }

  .page-wide { width: 100%; }
  .vm-layout {
    display: flex;
    gap: 14px;
    align-items: flex-start;
  }
  @media (max-width: 640px) {
    .vm-layout { flex-direction: column; }
    .vm-left { width: 100%; }
  }
  .vm-left {
    flex: 0 0 23%;
    min-width: 170px;
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 14px;
  }
  .vm-left-title {
    display: flex;
    align-items: center;
    gap: 8px;
    font-weight: 800;
  }
  .game-path-list {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .game-path-item {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 10px 12px;
    border-radius: var(--r-md, 12px);
    border: var(--border-w) solid var(--border);
    background: var(--bg-inset);
  }
  .game-path-item.selected {
    border-color: var(--accent);
  }
  .game-path-name {
    font-weight: 700;
    font-size: 13.5px;
  }
  .game-path {
    font-size: 11px;
    color: var(--text-faint);
    overflow-wrap: anywhere;
  }
  .vm-left-btn { width: 100%; justify-content: flex-start; }

  .vm-main {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .vm-toolbar {
    display: flex;
    gap: 10px;
    flex-wrap: wrap;
    align-items: center;
  }
  .vm-toolbar-actions {
    display: flex;
    gap: 8px;
    padding: 6px 8px;
  }
  .vm-tool-btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .vm-toolbar-cats {
    display: flex;
    gap: 6px;
    padding: 6px 8px;
    overflow-x: auto;
  }
  .vm-search {
    flex: 1;
    min-width: 170px;
  }
  .vm-empty {
    padding: 44px 16px;
    text-align: center;
    color: var(--text-faint);
  }
  .vm-item-main {
    flex: 1;
    display: flex;
    align-items: center;
    gap: 12px;
    min-width: 0;
    padding: 0;
    border: none;
    background: transparent;
    color: inherit;
    cursor: pointer;
    text-align: left;
    font-family: inherit;
  }
  .vm-rename-row {
    flex: 1;
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }
  .vm-rename-row input {
    flex: 1;
    min-width: 120px;
    padding: 7px 10px;
    font-size: 13.5px;
  }
  .vm-play-btn :global(.icon) {
    width: 15px;
    height: 15px;
  }
  .btn-active-tab {
    border-color: var(--accent);
    background: var(--accent-dim);
    color: var(--accent);
  }

  /* 更多下拉菜单 */
  .vm-more-wrap {
    position: relative;
  }
  .vm-more-btn {
    padding: 7px 8px;
  }
  .vm-more-menu {
    position: absolute;
    right: 0;
    top: calc(100% + 6px);
    min-width: 156px;
    padding: 6px;
    z-index: 50;
    display: flex;
    flex-direction: column;
    gap: 2px;
    box-shadow: var(--shadow-pop);
  }
  .vm-menu-item {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    padding: 8px 10px;
    border: none;
    border-radius: var(--r-sm, 10px);
    background: transparent;
    color: var(--text);
    font-family: inherit;
    font-size: 13px;
    font-weight: 600;
    cursor: pointer;
    text-align: left;
    white-space: nowrap;
  }
  .vm-menu-item :global(.icon) {
    width: 16px;
    height: 16px;
    color: var(--text-dim);
  }
  .vm-menu-item:hover {
    background: var(--bg-hover);
  }
  .vm-menu-item.danger {
    color: var(--err);
  }
  .vm-menu-item.danger :global(.icon) {
    color: var(--err);
  }
  .vm-menu-item.danger:hover {
    background: var(--err-dim);
  }
  .vm-menu-sep {
    height: 1px;
    margin: 4px 6px;
    background: var(--border-dim);
  }

  .disabled-item {
    opacity: 0.52;
    text-decoration: line-through;
  }
  .export-flow {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .export-steps {
    display: flex;
    gap: 8px;
  }
  .dlg-item {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 10px 12px;
    border: var(--border-w) solid var(--border-dim);
    border-radius: var(--r-md, 12px);
    background: var(--bg-inset);
    cursor: pointer;
    text-align: left;
    width: 100%;
  }
  .dlg-item.checked {
    border-color: var(--accent);
    background: var(--accent-dim, var(--bg-hover));
  }
  .dlg-item-main {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 1px;
  }
  .dlg-item-name {
    font-weight: 700;
    font-size: 13.5px;
  }
  .dlg-item-sub {
    font-size: 11.5px;
    color: var(--text-faint);
  }
  .kv-row {
    flex-direction: row;
    align-items: center;
    gap: 12px;
  }
  .kv-row .kv-val { flex: 1; }
  .instance-settings {
    flex-basis: 100%;
    border-top: 1px dashed var(--border-dim);
    padding-top: 12px;
    margin-top: 12px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .mod-tools-bar {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin: 8px 0;
  }
  .mod-diagnostic-box {
    background: color-mix(in srgb, var(--surface-2) 85%, transparent);
    border: 1px solid var(--border);
    border-radius: 10px;
    padding: 10px 12px;
    margin: 6px 0 10px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: 12.5px;
  }
  .mod-diag-title {
    font-weight: 600;
    color: var(--ink);
  }
  .mod-diag-row {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
    color: var(--ink-muted);
  }
  .mod-diag-name {
    color: var(--ink);
    font-family: var(--font-mono, monospace);
    font-size: 12px;
    word-break: break-all;
  }
  .save-row {
    align-items: flex-start;
  }
  .save-main {
    display: flex;
    flex-direction: column;
    gap: 4px;
    flex: 1;
    min-width: 0;
  }
  .save-title-line {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
  }
</style>
