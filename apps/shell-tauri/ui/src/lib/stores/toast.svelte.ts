/* ============ Toast ============ */
export type Toast = { id: number; msg: string; kind: "ok" | "err" | "info" | "" };
export const toasts = $state<{ list: Toast[] }>({ list: [] });
let toastSeq = 0;
export function dismissToast(id: number) {
  const i = toasts.list.findIndex((t) => t.id === id);
  if (i >= 0) toasts.list.splice(i, 1);
}

export function toast(msg: string, kind: "ok" | "err" | "info" | "" = "") {
  const id = ++toastSeq;
  if (toasts.list.length >= 4) {
    toasts.list.shift();
  }
  toasts.list.push({ id, msg, kind });
  window.setTimeout(() => {
    dismissToast(id);
  }, kind === "err" ? 4200 : 3200);
}

/* ============ 会话 / 导航 ============ */
