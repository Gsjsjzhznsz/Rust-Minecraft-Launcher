import { invoke } from "@tauri-apps/api/core";

export interface GraphicsSettings {
  fsrPreset: "off" | "ultra_quality" | "quality" | "balanced" | "performance";
  fsrRcas: number;
  resolutionScale: number;
  mobileglBackend: "vulkan" | "gles" | "opengl40";
  vsync: boolean;
  maxFps: number;
  nativeRetina: boolean;
  fsrScale: number;
  rcasSharpness: number;
}

export interface ControlTheme {
  presetStyle: "frosted_glass" | "minimal_outline" | "neon_edge" | "flat_dark";
  shape: "rounded" | "pill" | "circle" | "squircle";
  cornerRadiusDp: number;
  opacity: number;
  bgColor: string;
  activeBgColor: string;
  borderColor: string;
  textColor: string;
  borderWidthDp: number;
  pressScale: number;
  hapticFeedback: boolean;
  showIcons: boolean;
}

export interface ModernControlPreset {
  id: string;
  name: string;
  description: string;
  recommendedStyle: string;
}

export interface AutoMultiplayerSession {
  role: "host" | "guest";
  inviteCode: string;
  roomName: string;
  localPort: number;
  relayEndpoint: string;
  joinAddress: string;
  autoDetectedPort: boolean;
  createdAt: number;
}

export interface AutoMultiplayerStatus {
  active: boolean;
  mode: string;
  session: AutoMultiplayerSession | null;
}

export interface LanPortProbe {
  detected: boolean;
  port: number | null;
  reachable: boolean;
  sourceLog?: string;
  hint?: string;
}

export interface InputSettings {
  keyboardMouseEnabled: boolean;
  autoHideTouchControls: boolean;
  pointerCapture: boolean;
  mouseSensitivity: number;
  scrollSpeed: number;
  invertScroll: boolean;
  swapCmdCtrl: boolean;
  enableSideButtons: boolean;
  gamepadEnabled: boolean;
}

/**
 * 调用纯 Rust 跨平台统一后端 `quartz_app::dispatch`（Android / iOS / Desktop 共用）。
 */
export async function quartzDispatch<T = Record<string, unknown>>(
  cmd: string,
  args: Record<string, unknown> = {},
): Promise<T> {
  return invoke<T>("quartz_dispatch", { cmd, args });
}
