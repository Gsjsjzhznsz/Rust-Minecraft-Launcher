import { invoke } from "@tauri-apps/api/core";
import type { MirrorSources } from "../types";
import { toast } from "./toast.svelte";

export const mirrorState = $state<MirrorSources>({ gameSource: "auto", addonSource: "auto" });
export let mirrorStateLoaded = false;

export async function refreshMirrorSources() {
  try {
    const m = await invoke<MirrorSources>("get_mirror_sources");
    mirrorState.gameSource = m.gameSource ?? "auto";
    mirrorState.addonSource = m.addonSource ?? "auto";
    mirrorStateLoaded = true;
  } catch {
    /* 演示态保持默认 auto */
    mirrorStateLoaded = true;
  }
}

export async function setMirrorSources(game: MirrorSources["gameSource"], addon: MirrorSources["addonSource"]) {
  mirrorState.gameSource = game;
  mirrorState.addonSource = addon;
  try {
    await invoke("set_mirror_sources", { game, addon });
    toast("下载源档位已保存", "ok");
  } catch (e) {
    /* 演示态：仅前端内存生效 */
  }
}

/* ============ 本地整合包导入（.mrpack / .zip） ============ */

