/* Quartz 统一动效时长工具 —— 让所有 Svelte JS 过渡同步响应设置页动效档位
   （html[data-motion="off" | "fast" | "standard" | "slow"]）与系统无障碍
   prefers-reduced-motion: reduce。 */

export function prefersReducedMotion(): boolean {
  if (typeof window === "undefined") return false;
  const mode = document.documentElement.dataset.motion;
  if (mode === "off") return true;
  return window.matchMedia?.("(prefers-reduced-motion: reduce)").matches ?? false;
}

export function motionMs(baseMs: number): number {
  if (prefersReducedMotion()) return 0;
  if (typeof document === "undefined") return baseMs;
  const mode = document.documentElement.dataset.motion;
  if (mode === "fast") return Math.round(baseMs * 0.55);
  if (mode === "slow") return Math.round(baseMs * 1.55);
  return baseMs;
}
