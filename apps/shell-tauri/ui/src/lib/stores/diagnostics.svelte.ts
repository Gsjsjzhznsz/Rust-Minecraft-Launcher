import { IS_DEMO } from "../demo";
import { invoke } from "@tauri-apps/api/core";
import { toast } from "./toast.svelte";
import { launchState } from "../store.svelte";

/* ============ 日志上传分享（参照实现 mclo.gs / FCL logshare 同款） ============ */
export const logUpload = $state({ busy: false, url: null as string | null, error: "" });

/** 一键复制完整排障包（环境 + 最新启动/启动器/引擎/崩溃日志 + 实时控制台）。 */
export async function copyDiagnosticBundle() {
  try {
    const consoleTail = launchState.lines
      .slice(-80)
      .map((l) => l.line)
      .join("\n");
    const text = await invoke<string>("export_diagnostic_bundle", { consoleTail });
    await navigator.clipboard?.writeText(text);
    toast("已复制完整排障日志（直接粘贴发给开发者即可）", "ok");
  } catch (e) {
    toast(`导出排障日志失败：${String(e)}`, "err");
  }
}

/** 一键上传完整排障包到 mclo.gs，并自动复制短链接。 */
export async function uploadDiagnosticBundle() {
  if (IS_DEMO) {
    logUpload.url = "https://api.mclo.gs/1/demo";
    toast("演示模式：真实应用会上传完整排障包到 mclo.gs", "");
    return;
  }
  logUpload.busy = true;
  logUpload.error = "";
  logUpload.url = null;
  try {
    const consoleTail = launchState.lines
      .slice(-80)
      .map((l) => l.line)
      .join("\n");
    const text = await invoke<string>("export_diagnostic_bundle", { consoleTail });
    const body = new URLSearchParams({ content: text });
    const resp = await fetch("https://api.mclo.gs/1/log", {
      method: "POST",
      headers: { "Content-Type": "application/x-www-form-urlencoded" },
      body: body.toString(),
    });
    const data = (await resp.json()) as { success: boolean; url?: string; error?: string };
    if (data.success && data.url) {
      logUpload.url = data.url;
      await navigator.clipboard?.writeText(data.url).catch(() => {});
      toast("排障日志已上传，短链接已复制到剪贴板", "ok");
    } else {
      throw new Error(data.error ?? "上传失败");
    }
  } catch (e) {
    logUpload.error = String(e);
    toast(`上传失败：${String(e)}`, "err");
  } finally {
    logUpload.busy = false;
  }
}

export async function uploadLogTail(name: string) {
  if (!name) {
    toast("暂无日志", "err");
    return;
  }
  if (IS_DEMO) {
    logUpload.url = "https://api.mclo.gs/1/demo";
    toast("演示模式：真实 APK 中会把日志上传 mclo.gs 生成分享链接", "");
    return;
  }
  logUpload.busy = true;
  logUpload.error = "";
  logUpload.url = null;
  try {
    const text = await invoke<string>("read_log_tail", { name });
    const body = new URLSearchParams({ content: text });
    const resp = await fetch("https://api.mclo.gs/1/log", {
      method: "POST",
      headers: { "Content-Type": "application/x-www-form-urlencoded" },
      body: body.toString(),
    });
    const data = (await resp.json()) as { success: boolean; url?: string; error?: string };
    if (data.success && data.url) {
      logUpload.url = data.url;
      await navigator.clipboard?.writeText(data.url).catch(() => {});
      toast("已上传 mclo.gs，链接已复制", "ok");
    } else {
      throw new Error(data.error ?? "上传失败");
    }
  } catch (e) {
    logUpload.error = String(e);
    toast(`日志上传失败：${String(e)}`, "err");
  } finally {
    logUpload.busy = false;
  }
}

/* ============ 实例扩展操作（重命名 / 复制） ============ */
