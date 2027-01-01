/* Quartz 插件 WebAssembly 运行时（基于 WebView 原生 WebAssembly，零 JIT 兼容 iOS/Android/桌面） */

export interface PluginWasmRuntime {
  instance: WebAssembly.Instance;
  exports: Record<string, any>;
  exportNames: string[];
  memory: WebAssembly.Memory | null;
  byteLength: number;
  /** 调用任意 WASM 导出函数（支持数字参数）。 */
  call: (fnName: string, ...args: number[]) => unknown;
}

function base64ToBytes(b64: string): Uint8Array {
  const bin = atob(b64);
  const bytes = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) {
    bytes[i] = bin.charCodeAt(i);
  }
  return bytes;
}

export async function instantiatePluginWasm(
  pluginId: string,
  wasmBase64: string,
  host: {
    onLog: (msg: string) => void;
    onToast: (msg: string, kind?: "ok" | "err" | "info") => void;
    onEmitHook: (hookName: string, payloadJson: string) => void;
  },
): Promise<PluginWasmRuntime> {
  const bytes = base64ToBytes(wasmBase64);
  const decoder = new TextDecoder("utf-8");
  let exportedMemory: WebAssembly.Memory | null = null;

  const readStr = (ptr: number, len: number): string => {
    if (!exportedMemory || len <= 0) return "";
    const view = new Uint8Array(exportedMemory.buffer, ptr, len);
    return decoder.decode(view);
  };

  const imports: WebAssembly.Imports = {
    quartz: {
      log(ptr: number, len: number) {
        host.onLog(readStr(ptr, len));
      },
      toast(ptr: number, len: number, level: number) {
        const kind = level === 2 ? "err" : level === 1 ? "ok" : "info";
        host.onToast(readStr(ptr, len), kind);
      },
      emit_hook(namePtr: number, nameLen: number, jsonPtr: number, jsonLen: number) {
        host.onEmitHook(readStr(namePtr, nameLen), readStr(jsonPtr, jsonLen));
      },
      now_ms(): number {
        return Date.now();
      },
    },
    env: {
      abort() {
        host.onLog(`[wasm:${pluginId}] abort() called`);
      },
    },
  };

  const instantiated = (await WebAssembly.instantiate(bytes, imports)) as unknown as { instance: WebAssembly.Instance };
  const { instance } = instantiated;
  const exportsObj = instance.exports as Record<string, any>;
  if (exportsObj.memory instanceof WebAssembly.Memory) {
    exportedMemory = exportsObj.memory;
  }

  const exportNames = Object.keys(exportsObj);

  return {
    instance,
    exports: exportsObj,
    exportNames,
    memory: exportedMemory,
    byteLength: bytes.byteLength,
    call(fnName: string, ...args: number[]) {
      const fn = exportsObj[fnName];
      if (typeof fn !== "function") {
        throw new Error(`WASM 导出函数不存在：${fnName}`);
      }
      return fn(...args);
    },
  };
}
