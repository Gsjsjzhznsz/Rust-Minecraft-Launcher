/* 交互反馈：清脆音效 + 振动（v0.2.37 用户裁定新增）。
   - 音效 = WebAudio 现场合成，零音频资产：2.1kHz 三角波主音 + 3.2kHz 谐波，
     40ms 指数衰减包络 —— 高频短促即「清脆」；AudioContext 惰性创建于首次
     手势回调内（浏览器自动播放策略要求用户激活后才可出声）。
   - 振动 = navigator.vibrate 轻振 8ms（Android WebView 需 Manifest
     VIBRATE 权限；iOS / 桌面无此 API，自动静默降级为仅音效）。
   - 开关持久化 quartz.sfx / quartz.haptics，默认均开；设置页「动画与显示」
     分区可切。全局 pointerdown 捕获挂一次：命中的是可点元素（button /
     a / role=button）才发声，输入框打字不响。 */

export const feedbackState = $state({ sfx: true, haptics: true });

const SFX_KEY = "quartz.sfx";
const HAPTICS_KEY = "quartz.haptics";
const CLICKABLE = "button, a[href], [role='button']";

let ctx: AudioContext | null = null;
let installed = false;

function readBool(key: string): boolean {
  try {
    const v = window.localStorage.getItem(key);
    return v === null ? true : v === "1";
  } catch {
    return true;
  }
}

function persist(key: string, on: boolean) {
  try {
    window.localStorage.setItem(key, on ? "1" : "0");
  } catch { /* 隐私模式静默 */ }
}

/** 合成一声清脆短音（40ms 双谐波 + 指数衰减）。 */
function synthTick() {
  try {
    if (!ctx) {
      const AC = window.AudioContext ?? (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
      if (!AC) return;
      ctx = new AC();
    }
    if (ctx.state === "suspended") void ctx.resume();
    const t = ctx.currentTime;
    const gain = ctx.createGain();
    gain.gain.setValueAtTime(0.0001, t);
    gain.gain.exponentialRampToValueAtTime(0.22, t + 0.004);
    gain.gain.exponentialRampToValueAtTime(0.0001, t + 0.05);
    gain.connect(ctx.destination);
    for (const [freq, vol] of [[2100, 1], [3200, 0.45]] as const) {
      const osc = ctx.createOscillator();
      osc.type = "triangle";
      osc.frequency.setValueAtTime(freq, t);
      const g2 = ctx.createGain();
      g2.gain.value = vol;
      osc.connect(g2).connect(gain);
      osc.start(t);
      osc.stop(t + 0.06);
    }
  } catch {
    /* 音频设备不可用静默 */
  }
}

/** 播放点击音（受音效开关控制；供需要精确时机的调用方直接使用）。 */
export function playTick() {
  if (feedbackState.sfx) synthTick();
}

/** 轻振（受振动开关控制；无 vibrate API 的平台静默）。 */
export function buzz(ms = 8) {
  if (!feedbackState.haptics) return;
  try {
    navigator.vibrate?.(ms);
  } catch { /* ignore */ }
}

export function setSfx(on: boolean) {
  feedbackState.sfx = on;
  persist(SFX_KEY, on);
  if (on) playTick(); // 打开瞬间给一声确认
}

export function setHaptics(on: boolean) {
  feedbackState.haptics = on;
  persist(HAPTICS_KEY, on);
  if (on) buzz(16); // 打开瞬间给一次确认
}

/** mount 前同步调用：恢复开关并安装全局点击捕获（幂等）。 */
export function initFeedback() {
  feedbackState.sfx = readBool(SFX_KEY);
  feedbackState.haptics = readBool(HAPTICS_KEY);
  if (installed) return;
  installed = true;
  try {
    document.addEventListener(
      "pointerdown",
      (e) => {
        if (!feedbackState.sfx && !feedbackState.haptics) return;
        const el = e.target instanceof Element ? e.target.closest(CLICKABLE) : null;
        if (!el) return;
        if (el.hasAttribute("disabled") || el.getAttribute("aria-disabled") === "true") return;
        if (el.matches("input, textarea, select")) return;
        playTick();
        buzz(8);
      },
      { capture: true, passive: true },
    );
  } catch {
    /* 老内核静默降级 */
  }
}
