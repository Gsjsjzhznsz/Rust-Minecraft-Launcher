/* ============ 全局二次确认弹窗 ============ */
export interface ConfirmOptions {
  title: string;
  message: string;
  detail?: string;
  confirmLabel?: string;
  cancelLabel?: string;
  danger?: boolean;
}

export const confirmState = $state<{
  open: boolean;
  title: string;
  message: string;
  detail: string;
  confirmLabel: string;
  cancelLabel: string;
  danger: boolean;
}>({
  open: false,
  title: "",
  message: "",
  detail: "",
  confirmLabel: "确认删除",
  cancelLabel: "取消",
  danger: true,
});

let confirmResolver: ((ok: boolean) => void) | null = null;

export function confirmAction(opts: ConfirmOptions): Promise<boolean> {
  if (confirmResolver) {
    confirmResolver(false);
    confirmResolver = null;
  }
  confirmState.title = opts.title;
  confirmState.message = opts.message;
  confirmState.detail = opts.detail ?? "";
  confirmState.confirmLabel = opts.confirmLabel ?? (opts.danger === false ? "确定" : "确认删除");
  confirmState.cancelLabel = opts.cancelLabel ?? "取消";
  confirmState.danger = opts.danger ?? true;
  confirmState.open = true;
  return new Promise<boolean>((resolve) => {
    confirmResolver = resolve;
  });
}

export function resolveConfirm(ok: boolean) {
  confirmState.open = false;
  const r = confirmResolver;
  confirmResolver = null;
  if (r) r(ok);
}

