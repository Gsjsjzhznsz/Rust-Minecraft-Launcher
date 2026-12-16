/* Quartz 全权限 Hook 引擎（优先级拦截管道 + 全局 Tauri IPC 劫持 + 实时调用追踪） */

export interface HookContext {
  hookName: string;
  pluginId: string;
  cancelled: boolean;
  cancelValue: unknown;
  /** 中止后续 Hook 与原始调用，并以 replacement 作为返回值。 */
  cancel: (replacement?: unknown) => void;
}

export type HookHandler<T = any> = (payload: T, ctx: HookContext) => T | void | Promise<T | void>;

export interface HookRegistration {
  id: number;
  hookName: string;
  pluginId: string;
  priority: number;
  handler: HookHandler;
  createdAt: number;
}

export interface HookTraceEntry {
  id: number;
  ts: number;
  hookName: string;
  pluginId: string;
  durationMs: number;
  cancelled: boolean;
  summary: string;
}

let nextRegId = 1;
let nextTraceId = 1;
const MAX_TRACE = 80;

export const hookState = $state<{
  registrations: HookRegistration[];
  trace: HookTraceEntry[];
  ipcHookInstalled: boolean;
}>({
  registrations: [],
  trace: [],
  ipcHookInstalled: false,
});

function pushTrace(entry: Omit<HookTraceEntry, "id">) {
  hookState.trace = [
    { id: nextTraceId++, ...entry },
    ...hookState.trace.slice(0, MAX_TRACE - 1),
  ];
}

export function clearHookTrace() {
  hookState.trace = [];
}

/** 注册 Hook（priority 越大越先执行），返回释放函数用于热重载清理。 */
export function registerHook<T = any>(
  hookName: string,
  handler: HookHandler<T>,
  opts: { pluginId: string; priority?: number },
): () => void {
  const reg: HookRegistration = {
    id: nextRegId++,
    hookName,
    pluginId: opts.pluginId,
    priority: opts.priority ?? 0,
    handler: handler as HookHandler,
    createdAt: Date.now(),
  };
  const next = [...hookState.registrations, reg].sort((a, b) => b.priority - a.priority || a.id - b.id);
  hookState.registrations = next;

  return () => {
    hookState.registrations = hookState.registrations.filter((r) => r.id !== reg.id);
  };
}

/** 注销某个插件注册的全部 Hook（热重载/禁用时自动调用）。 */
export function unregisterPluginHooks(pluginId: string) {
  hookState.registrations = hookState.registrations.filter((r) => r.pluginId !== pluginId);
}

/** 执行可修改、可拦截的 Hook 过滤管道。 */
export async function runHookFilter<T>(
  hookName: string,
  initialPayload: T,
  summaryLabel?: string,
): Promise<{ value: T; cancelled: boolean; cancelValue: unknown }> {
  const list = hookState.registrations.filter((r) => r.hookName === hookName || r.hookName === "*");
  if (list.length === 0) {
    return { value: initialPayload, cancelled: false, cancelValue: undefined };
  }

  let current = initialPayload;
  for (const reg of list) {
    const t0 = performance.now();
    let cancelled = false;
    let cancelValue: unknown = undefined;
    const ctx: HookContext = {
      hookName,
      pluginId: reg.pluginId,
      get cancelled() {
        return cancelled;
      },
      get cancelValue() {
        return cancelValue;
      },
      cancel(replacement?: unknown) {
        cancelled = true;
        cancelValue = replacement;
      },
    };
    try {
      const res = await reg.handler(current, ctx);
      if (res !== undefined) {
        current = res as T;
      }
      pushTrace({
        ts: Date.now(),
        hookName,
        pluginId: reg.pluginId,
        durationMs: Math.round((performance.now() - t0) * 100) / 100,
        cancelled,
        summary: summaryLabel ?? hookName,
      });
      if (cancelled) {
        return { value: current, cancelled: true, cancelValue };
      }
    } catch (err) {
      pushTrace({
        ts: Date.now(),
        hookName,
        pluginId: reg.pluginId,
        durationMs: Math.round((performance.now() - t0) * 100) / 100,
        cancelled: false,
        summary: `ERROR: ${String(err).slice(0, 80)}`,
      });
      console.error(`[Quartz Hook] ${reg.pluginId} in ${hookName} failed:`, err);
    }
  }
  return { value: current, cancelled: false, cancelValue: undefined };
}

/** 广播只读事件 Hook。 */
export async function emitHookEvent<T>(hookName: string, payload: T, summaryLabel?: string) {
  await runHookFilter(hookName, payload, summaryLabel);
}

/** 拦截 Tauri v2 全局 invoke 通道，让插件拥有启动器全部前后端命令的修改与拦截权限。
 *  安全护栏：plugin_* 内部管理命令不走拦截，避免异常插件锁死插件管理页。 */
export function installGlobalIpcHook() {
  if (hookState.ipcHookInstalled || typeof window === "undefined") return;
  const internals = (window as unknown as { __TAURI_INTERNALS__?: { invoke?: (...a: any[]) => Promise<any> } })
    .__TAURI_INTERNALS__;
  if (!internals || typeof internals.invoke !== "function") return;

  const rawInvoke = internals.invoke.bind(internals);
  internals.invoke = async (cmd: string, args?: Record<string, unknown>, options?: unknown) => {
    if (typeof cmd === "string" && cmd.startsWith("plugin_")) {
      return rawInvoke(cmd, args, options);
    }

    const beforeReq = { cmd, args: args ?? {}, options };
    const beforeRes = await runHookFilter("ipc:before", beforeReq, `ipc:before ${cmd}`);
    if (beforeRes.cancelled) {
      return beforeRes.cancelValue;
    }

    const finalCmd = beforeRes.value?.cmd ?? cmd;
    const finalArgs = beforeRes.value?.args ?? args;

    // 针对启动命令额外派发语义化 launch:before / sunrise:before_launch
    if (finalCmd === "launch_game") {
      const lRes = await runHookFilter("launch:before", { cmd: finalCmd, args: finalArgs }, `launch:before`);
      if (lRes.cancelled) return lRes.cancelValue;
    } else if (
      finalCmd === "sunrise_launch" ||
      finalCmd === "sunrise_embed_launch" ||
      finalCmd === "sunrise_native_launch"
    ) {
      const sRes = await runHookFilter(
        "sunrise:before_launch",
        { cmd: finalCmd, args: finalArgs },
        `sunrise:before_launch`,
      );
      if (sRes.cancelled) return sRes.cancelValue;
    }

    try {
      let result = await rawInvoke(finalCmd, finalArgs, beforeRes.value?.options ?? options);
      const afterRes = await runHookFilter(
        "ipc:after",
        { cmd: finalCmd, args: finalArgs, result },
        `ipc:after ${finalCmd}`,
      );
      if (afterRes.cancelled) return afterRes.cancelValue;
      result = afterRes.value?.result ?? result;

      if (finalCmd === "check_unhandled_crash" || finalCmd === "analyze_latest_crash") {
        const cRes = await runHookFilter("crash:after_analyze", result, `crash:after_analyze`);
        if (!cRes.cancelled) result = cRes.value;
      }
      return result;
    } catch (error) {
      const errRes = await runHookFilter(
        "ipc:error",
        { cmd: finalCmd, args: finalArgs, error },
        `ipc:error ${finalCmd}`,
      );
      if (errRes.cancelled) return errRes.cancelValue;
      throw errRes.value?.error ?? error;
    }
  };

  hookState.ipcHookInstalled = true;
}
