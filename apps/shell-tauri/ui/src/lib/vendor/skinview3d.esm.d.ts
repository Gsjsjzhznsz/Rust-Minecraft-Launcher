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

/** three.js Object3D 最小子集：披风/正背面视角需要直接拨 playerWrapper 旋转
 *  （viewer.autoRotate 内部就是累加 playerWrapper.rotation.y，同一坐标系）。 */
export declare class Object3DLike {
  rotation: { x: number; y: number; z: number };
}

export declare class SkinObject {
  modelType: "default" | "slim";
  setInnerLayerVisible(visible: boolean): void;
  setOuterLayerVisible(visible: boolean): void;
}

export declare class PlayerObject {
  readonly skin: SkinObject;
  /** 背部装备显隐："cape" 披风 / "elytra" 鞘翅 / null 无（loadCape 成功后自动置 "cape"） */
  backEquipment: "cape" | "elytra" | null;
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
    cape?: string | null;
  });
  readonly canvas: HTMLCanvasElement;
  readonly controls: OrbitControlsLike;
  /** 玩家模型根节点（披风/正背面视角切换直接拨它的 rotation.y） */
  readonly playerWrapper: Object3DLike;
  readonly playerObject: PlayerObject;
  /** 装载皮肤：null = resetSkin；字符串（http/data URL）异步解码并应用模型与 3D 外层 */
  loadSkin(
    source: string | null,
    options?: {
      model?: "auto-detect" | "default" | "slim";
      makeVisible?: boolean;
      ears?: boolean | "load-only";
    },
  ): Promise<void> | void;
  fov: number;
  zoom: number;
  autoRotate: boolean;
  autoRotateSpeed: number;
  /** 当前动画（Idle/Walking 等 PlayerAnimation 子类实例；setter 自动 resetJoints） */
  animation: { paused: boolean } | null;
  /** 装载披风：null = 摘掉（同步 resetCape，不返回 Promise）；
   *  字符串（http/data URL）→ 内部建 <img> 异步解码后重绘披风纹理，
   *  解码失败 promise reject（调用方必须 catch，避免 unhandled rejection）。 */
  loadCape(
    source: string | null,
    options?: { makeVisible?: boolean; backEquipment?: "cape" | "elytra" },
  ): Promise<void> | void;
  /** 相机归位（position=(0,0,1) + rotation 清零 + 按当前 zoom 重算距离）——
   *  「重置视角」按钮直接用，不必手动摆 OrbitControls。 */
  resetCameraPose(): void;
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
