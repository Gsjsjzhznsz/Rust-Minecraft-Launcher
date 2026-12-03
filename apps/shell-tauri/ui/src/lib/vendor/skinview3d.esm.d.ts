/**
 * skinview3d 3.4.2 类型声明 —— 仅本仓库用到的子集（官方 .d.ts 依赖
 * three 类型包，不引入；由 scripts/vendor_skinview3d.py 转换产物配套维护）。
 */
declare class OrbitControlsLike {
  enableRotate: boolean;
  enableZoom: boolean;
  enablePan: boolean;
  enabled: boolean;
  autoRotate: boolean;
  autoRotateSpeed: number;
  update(): void;
  dispose(): void;
}

export declare class SkinViewer {
  constructor(options?: {
    canvas?: HTMLCanvasElement;
    width?: number;
    height?: number;
    /** 皮肤 URL / data URL；null/undefined 不加载 */
    skin?: string | null;
    /** default = Steve 型（4px 臂），slim = Alex 型（3px 臂） */
    model?: "default" | "slim";
    fov?: number;
    zoom?: number;
    renderPaused?: boolean;
    /** ui_parity_check 的 readPixels/toDataURL 断言依赖 */
    preserveDrawingBuffer?: boolean;
    pixelRatio?: number | "match-device";
    enableControls?: boolean;
  });
  readonly canvas: HTMLCanvasElement;
  readonly controls: OrbitControlsLike;
  /** 皮肤 URL / data URL（setter 触发重载；64x32 老皮肤自动镜像补左手） */
  skin: string | null;
  model: "default" | "slim";
  fov: number;
  zoom: number;
  autoRotate: boolean;
  autoRotateSpeed: number;
  /** 当前动画（Idle/Walking 等 PlayerAnimation 子类实例） */
  animation: unknown;
  setSize(width: number, height: number): void;
  dispose(): void;
}

export declare class IdleAnimation {
  constructor(speed?: number);
  progress: number;
  paused: boolean;
  speed: number;
}

export declare class WalkingAnimation extends IdleAnimation {
  constructor(speed?: number);
  headBobbing: boolean;
}

export declare class RunningAnimation extends IdleAnimation {
  constructor(speed?: number);
}

export declare class FlyingAnimation extends IdleAnimation {
  constructor(speed?: number);
}

export declare class SwimAnimation extends IdleAnimation {
  constructor(speed?: number);
}

export declare class CrouchAnimation extends IdleAnimation {
  constructor(speed?: number);
}

export declare class WaveAnimation extends IdleAnimation {
  constructor(whichArm?: "left" | "right");
}
