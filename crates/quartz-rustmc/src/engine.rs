//! 引擎主循环（平台无关）：输入 → 相机 → 物理 → 区块调度 → 绘制 → 状态上报。
//!
//! iOS 路径：[`run_ios`]（ObjC 胶水递 CAMetalLayer，独立引擎线程自驱）；
//! Android 路径见 android.rs（NativeActivity 主线程驱动，共用 [`Engine`]）。
//!
//! v1 物理口径：AABB 玩家（0.6×1.8）、重力/跳跃/分轴碰撞；未加载区块视为
//! 实体墙（防坠落虚空）。区块生成预算 4/帧、网格化预算 2/帧（近处优先），
//! 远端区块连数据一起驱逐（[`World::evict_chunk`]）。

use crate::cfg::LaunchCfg;
use crate::fontmap::FontAtlas;
use crate::input::{InputState, TouchEv};
use crate::math::{in_front, look_dir, Mat4};
use crate::mesher;
use crate::render::{chunk_vertex_buffer, ChunkDraw, Gpu, HudUniforms, HudVtx, WorldUniforms};
use crate::status::{StatusFields, StatusWriter};
use crate::world::{terrain_height, Block, World, WATER_LEVEL};
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};
use std::time::Instant;

const EYE: f32 = 1.62;
const PLAYER_H: f32 = 1.8;
const PLAYER_R: f32 = 0.3;
const GRAVITY: f32 = 24.0;
const JUMP_V: f32 = 8.4;
const WALK: f32 = 4.5;
const FOV_Y_DEG: f32 = 70.0;
const SKY: [f32; 4] = [0.62, 0.80, 0.95, 1.0];
/// 无 async 运行时依赖的最小 block_on（wgpu 适配器/设备 future 都是
/// 就绪型短 future，自旋让出即可）。宿主单测不触碰 GPU → 平台构建外
/// 允许 dead_code。
#[allow(dead_code)]
pub(crate) fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = std::pin::pin!(fut);
    let waker = Waker::noop();
    let mut cx = Context::from_waker(waker);
    loop {
        match fut.as_mut().poll(&mut cx) {
            Poll::Ready(v) => return v,
            Poll::Pending => std::thread::yield_now(),
        }
    }
}

/// 玩家状态（pos = 脚底中心）。
pub struct Player {
    pub pos: [f32; 3],
    pub vel: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub on_ground: bool,
}

/// 引擎状态机（iOS/Android 共用；不含 GPU 上下文 —— Gpu 由调用方传入）。
pub struct Engine {
    pub cfg: LaunchCfg,
    pub world: World,
    pub player: Player,
    pub input: InputState,
    /// 已网格化区块 → (顶点缓冲, 顶点数)。
    pub bufs: HashMap<(i32, i32), (wgpu::Buffer, u32)>,
    /// 待（重）网格化集合。
    pub dirty: HashSet<(i32, i32)>,
    pub status: StatusWriter,
    pub backend: String,
    pub fps: f32,
    pub loaded: u32,
    pub pending: u32,
    started: Instant,
    last_frame: Option<Instant>,
    frames: u32,
}

impl Engine {
    pub fn new(cfg: LaunchCfg, backend: &str) -> Engine {
        let status = StatusWriter::new(cfg.data_dir.join("engine-status.json"));
        let mut world = World::new(cfg.seed);
        let (sx, sz) = find_spawn(cfg.seed);
        // 平整出生点：3×3×5 清障（树干/树冠可能恰好压住出生柱，导致首帧
        // AABB 嵌入实体 → 所有移动轴被堵死），中心区块先行 ensure。
        world.ensure_chunk(sx.div_euclid(16), sz.div_euclid(16));
        for dx in -1..=1 {
            for dz in -1..=1 {
                let (wx, wz) = (sx + dx, sz + dz);
                let hh = terrain_height(cfg.seed, wx, wz);
                for y in (hh + 1)..=(hh + 5) {
                    world.set_block(wx, y, wz, Block::Air);
                }
            }
        }
        let sy = terrain_height(cfg.seed, sx, sz) as f32 + 1.2;
        Engine {
            cfg,
            world,
            player: Player {
                pos: [sx as f32 + 0.5, sy, sz as f32 + 0.5],
                vel: [0.0; 3],
                yaw: 0.0,
                pitch: 0.0,
                on_ground: false,
            },
            input: InputState::new(),
            bufs: HashMap::new(),
            dirty: HashSet::new(),
            status,
            backend: backend.to_string(),
            fps: 0.0,
            loaded: 0,
            pending: 0,
            started: Instant::now(),
            last_frame: None,
            frames: 0,
        }
    }

    /// 出生点周边同步预生成（半径 2，防首帧坠落/空视野）。
    pub fn pregen_spawn(&mut self) {
        let pcx = (self.player.pos[0] / 16.0).floor() as i32;
        let pcz = (self.player.pos[2] / 16.0).floor() as i32;
        for dx in -2..=2 {
            for dz in -2..=2 {
                self.world.ensure_chunk(pcx + dx, pcz + dz);
                self.dirty.insert((pcx + dx, pcz + dz));
            }
        }
    }

    pub fn feed(&mut self, ev: TouchEv) {
        self.input.feed(ev);
    }

    /// 一帧：视角 → 物理 → 区块调度 → uniform → 绘制 → 状态落盘。
    pub fn frame(&mut self, gpu: &mut Gpu) {
        let now = Instant::now();
        let dt = self
            .last_frame
            .map(|t| now.duration_since(t).as_secs_f32())
            .unwrap_or(1.0 / 60.0)
            .clamp(0.001, 0.05);
        self.last_frame = Some(now);

        self.input
            .set_screen(gpu.screen[0] as f32, gpu.screen[1] as f32);

        // 视角（屏 y 向下 → 拖动向下 = 低头）
        let ld = self.input.take_look_delta();
        let k = 0.0045 * self.cfg.sensitivity;
        self.player.yaw += ld[0] * k;
        self.player.pitch = (self.player.pitch - ld[1] * k).clamp(-1.553, 1.553);

        self.physics(dt);
        self.update_chunks(&gpu.device);

        // 相机与雾
        let aspect = gpu.screen[0] as f32 / gpu.screen[1] as f32;
        let far = (self.cfg.render_distance as f32 * 32.0).max(160.0);
        let pers = Mat4::perspective_rh_zo(FOV_Y_DEG.to_radians(), aspect, 0.1, far);
        let eye = [
            self.player.pos[0],
            self.player.pos[1] + EYE,
            self.player.pos[2],
        ];
        let view = Mat4::view_from(eye, self.player.yaw, self.player.pitch);
        let mvp = pers.mul(&view);
        let rd_blocks = self.cfg.render_distance as f32 * 16.0;
        gpu.update_world_uniform(&WorldUniforms {
            mvp: mvp.0,
            fog: [rd_blocks * 0.45, rd_blocks * 0.92, 0.0, 0.0],
            sky: SKY,
        });
        let ortho = Mat4::ortho_px(gpu.screen[0] as f32, gpu.screen[1] as f32);
        gpu.update_hud_uniform(&HudUniforms {
            mvp: ortho.0,
            color: [1.0, 1.0, 1.0, 0.92],
        });

        // 绘制（距离 + 视锥粗剔除）
        let dir = look_dir(self.player.yaw, self.player.pitch);
        let mut draws: Vec<ChunkDraw> = Vec::with_capacity(self.bufs.len());
        for (key, (buf, verts)) in &self.bufs {
            let center = [(key.0 * 16 + 8) as f32, 64.0, (key.1 * 16 + 8) as f32];
            let d2 = (center[0] - eye[0]).powi(2) + (center[2] - eye[2]).powi(2);
            if d2 > (rd_blocks * 1.35).powi(2) {
                continue;
            }
            if !in_front(eye, dir, center, 24.0) {
                continue;
            }
            draws.push(ChunkDraw { buf, verts: *verts });
        }
        let hud = self.build_hud(gpu.screen[0] as f32);
        let _ = gpu.draw_frame(&draws, &hud, SKY);

        // 状态
        if dt > 0.0 {
            self.fps = self.fps * 0.9 + (1.0 / dt) * 0.1;
        }
        self.frames += 1;
        let f = self.fields("running", None);
        self.status.maybe_write(&f);
    }

    pub fn fields(&self, state: &str, error: Option<String>) -> StatusFields {
        StatusFields {
            state: state.into(),
            backend: self.backend.clone(),
            fps: self.fps,
            chunks_loaded: self.loaded,
            chunks_pending: self.pending,
            error,
            uptime_s: self.started.elapsed().as_secs_f32(),
        }
    }

    pub fn write_stopped(&mut self) {
        let f = self.fields("stopped", None);
        let _ = self.status.write_now(&f);
    }

    // ------------------------------------------------------------------
    // 物理
    // ------------------------------------------------------------------

    fn physics(&mut self, dt: f32) {
        let mv = self.input.move_vec();
        let yaw = self.player.yaw;
        // fwd = 视线水平投影；right = fwd 左转 -90°（yaw=0 时 +X）
        let fwd = [yaw.sin(), -yaw.cos()];
        let right = [-fwd[1], fwd[0]];
        // 摇杆上推（mv[1] < 0）= 前进
        let amount = -mv[1];
        let vx = (right[0] * mv[0] + fwd[0] * amount) * WALK;
        let vz = (right[1] * mv[0] + fwd[1] * amount) * WALK;
        self.player.vel[0] = vx;
        self.player.vel[2] = vz;
        self.player.vel[1] -= GRAVITY * dt;
        if self.input.jump_held() && self.player.on_ground {
            self.player.vel[1] = JUMP_V;
        }
        self.player.on_ground = false;
        self.move_axis(dt * self.player.vel[0], 0.0, 0.0);
        self.move_axis(0.0, 0.0, dt * self.player.vel[2]);
        self.move_axis(0.0, dt * self.player.vel[1], 0.0);
    }

    /// 碰撞口径：未加载区块视为实体（防坠落虚空）。
    fn solid_at(&self, x: i32, y: i32, z: i32) -> bool {
        if y < 0 {
            return true;
        }
        if y >= crate::world::CHUNK_Y as i32 {
            return false;
        }
        let cx = x.div_euclid(16);
        let cz = z.div_euclid(16);
        if !self.world.has_chunk(cx, cz) {
            return true;
        }
        self.world.get_block(x, y, z).is_solid()
    }

    /// 分轴移动 + AABB 碰撞（首次命中实体即回退该轴）。
    fn move_axis(&mut self, dx: f32, dy: f32, dz: f32) {
        let p = self.player.pos;
        let nx = p[0] + dx;
        let ny = p[1] + dy;
        let nz = p[2] + dz;
        let x0 = (nx - PLAYER_R).floor() as i32;
        let x1 = (nx + PLAYER_R).floor() as i32;
        let y0 = ny.floor() as i32;
        let y1 = (ny + PLAYER_H).floor() as i32;
        let z0 = (nz - PLAYER_R).floor() as i32;
        let z1 = (nz + PLAYER_R).floor() as i32;
        for bx in x0..=x1 {
            for by in y0..=y1 {
                for bz in z0..=z1 {
                    if self.solid_at(bx, by, bz) {
                        if dy < 0.0 {
                            self.player.on_ground = true;
                            self.player.vel[1] = 0.0;
                        } else if dy > 0.0 {
                            self.player.vel[1] = 0.0;
                        }
                        return;
                    }
                }
            }
        }
        self.player.pos = [nx, ny, nz];
    }

    // ------------------------------------------------------------------
    // 区块调度
    // ------------------------------------------------------------------

    fn update_chunks(&mut self, device: &wgpu::Device) {
        let rd = self.cfg.render_distance as i32;
        let pcx = (self.player.pos[0] / 16.0).floor() as i32;
        let pcz = (self.player.pos[2] / 16.0).floor() as i32;

        // 生成预算：近→远
        let mut want: Vec<(i32, i32, i32)> = Vec::new();
        for dx in -rd..=rd {
            for dz in -rd..=rd {
                let (cx, cz) = (pcx + dx, pcz + dz);
                if !self.world.has_chunk(cx, cz) {
                    want.push((dx * dx + dz * dz, cx, cz));
                }
            }
        }
        want.sort_by_key(|w| w.0);
        for (_, cx, cz) in want.iter().take(4) {
            self.world.ensure_chunk(*cx, *cz);
            self.dirty.insert((*cx, *cz));
        }

        // 网格化预算：近→远；首网格化时把已有缓冲的邻居标记重网格化
        //（边界面更新；双方都网格化后不再互标 → 无循环）。
        let mut jobs: Vec<(i32, i32, i32)> = self
            .dirty
            .iter()
            .filter(|&&(cx, cz)| self.world.has_chunk(cx, cz))
            .map(|&(cx, cz)| {
                let dx = cx - pcx;
                let dz = cz - pcz;
                (dx * dx + dz * dz, cx, cz)
            })
            .collect();
        jobs.sort_by_key(|j| j.0);
        for (meshed, (_, cx, cz)) in jobs.into_iter().enumerate() {
            if meshed >= 2 {
                break;
            }
            let key = (cx, cz);
            let first_mesh = !self.bufs.contains_key(&key);
            let verts = mesher::mesh_chunk(&self.world, cx, cz);
            if verts.is_empty() {
                self.bufs.remove(&key);
            } else {
                let n = verts.len() as u32;
                let buf = chunk_vertex_buffer(device, &verts);
                self.bufs.insert(key, (buf, n));
            }
            self.dirty.remove(&key);
            if first_mesh {
                for n in [(cx + 1, cz), (cx - 1, cz), (cx, cz + 1), (cx, cz - 1)] {
                    if self.bufs.contains_key(&n) {
                        self.dirty.insert(n);
                    }
                }
            }
        }
        self.loaded = self.bufs.len() as u32;
        self.pending = self.dirty.len() as u32;

        // 驱逐（每 120 帧）：视距外 2 区块连顶点缓冲与体素数据一起回收。
        if self.frames.is_multiple_of(120) {
            let keep = rd + 2;
            let stale: Vec<(i32, i32)> = self
                .bufs
                .keys()
                .filter(|&&(cx, cz)| (cx - pcx).abs() > keep || (cz - pcz).abs() > keep)
                .copied()
                .collect();
            for key in stale {
                self.bufs.remove(&key);
                self.dirty.remove(&key);
                self.world.evict_chunk(key.0, key.1);
            }
        }
    }

    // ------------------------------------------------------------------
    // HUD
    // ------------------------------------------------------------------

    /// HUD 顶点构建（pub：桌面镜像运行器 examples/mirror 离屏截帧用）。
    pub fn build_hud(&self, screen_w: f32) -> Vec<HudVtx> {
        let font = FontAtlas::shared();
        let scale = (screen_w / 720.0).clamp(1.0, 2.2);
        let cell = font.cell() as f32 * scale;
        let mut v = Vec::with_capacity(256);
        // 右上角退出按钮（触区口径见 input.rs QUIT_W/QUIT_H，二者对齐）：
        // 画布全屏盖住 WebView，这是 iOS 唯一的游戏内退出入口。
        push_text(
            &mut v,
            font,
            "退出",
            screen_w - cell * 2.0 - 16.0,
            10.0,
            cell,
        );
        // 首行诊断：按字符截断避让右上角按钮（缺字/超宽都不允许压进按钮区）。
        let l1 = format!(
            "{} · {:.0} fps · 区块 {}/{} · {:.1},{:.1},{:.1}",
            self.cfg.nickname,
            self.fps,
            self.loaded,
            self.pending,
            self.player.pos[0],
            self.player.pos[1],
            self.player.pos[2]
        );
        let reserve = cell * 2.0 + 40.0; // 按钮宽 + 右侧边距 + 余量
        let max_chars = ((screen_w - reserve) / cell).floor().max(12.0) as usize;
        let l1: String = l1.chars().take(max_chars).collect();
        push_text(&mut v, font, &l1, 12.0, 10.0, cell);
        if self.started.elapsed().as_secs_f32() < 12.0 {
            push_text(
                &mut v,
                font,
                "左下区域移动 · 右侧滑动转视角 · 右下跳跃 · 右上角退出",
                12.0,
                cell * 2.2,
                cell,
            );
        }
        v
    }
}

/// 等宽位图文本 → HUD 四边形（缺字推进一个 cell，不渲染）。
fn push_text(out: &mut Vec<HudVtx>, font: &FontAtlas, text: &str, x: f32, y: f32, cell: f32) {
    let mut cx = x;
    let mut cy = y;
    for ch in text.chars() {
        if ch == '\n' {
            cx = x;
            cy += cell;
            continue;
        }
        if let Some((uv0, uv1)) = font.glyph_uv(ch) {
            let quad = [
                (cx, cy, uv0[0], uv0[1]),
                (cx + cell, cy, uv1[0], uv0[1]),
                (cx + cell, cy + cell, uv1[0], uv1[1]),
                (cx, cy + cell, uv0[0], uv1[1]),
            ];
            for (i0, i1, i2) in [(0usize, 1, 2), (0, 2, 3)] {
                for i in [i0, i1, i2] {
                    out.push(HudVtx {
                        pos: [quad[i].0, quad[i].1],
                        uv: [quad[i].2, quad[i].3],
                    });
                }
            }
        }
        cx += cell;
    }
}

/// 出生点搜索：从原点向外按 8 格步进找第一块水面以上的干燥柱。
fn find_spawn(seed: u64) -> (i32, i32) {
    for r in 0..=64 {
        let step = 8.max(r); // 近处细扫，远处粗扫
        for z in (-r..=r).step_by(step as usize) {
            for x in (-r..=r).step_by(step as usize) {
                let h = terrain_height(seed, x, z);
                if h > WATER_LEVEL + 1 && h < 80 {
                    return (x, z);
                }
            }
        }
    }
    (8, 8)
}

// ---------------------------------------------------------------------------
// iOS 路径
// ---------------------------------------------------------------------------

/// iOS 引擎线程入口（rustmc_ios_start 拉起；stop 置位或游戏内退出后返回）。
/// 无论正常/异常退出都摘除画布视图（quartz_rustmc_ui_stop）：画布全屏盖在
/// WebView 上，残留即「被困黑屏」—— v0.2.61 热修同源（崩溃 + 无退出入口
/// 双通道都会被困）。ui_stop 幂等（无可摘视图 rc=-1，无害）。
pub fn run_ios(view: *mut std::ffi::c_void, cfg: LaunchCfg, stop: Arc<AtomicBool>) {
    let result = run_ios_inner(view, cfg.clone(), stop);
    #[cfg(target_os = "ios")]
    unsafe {
        quartz_rustmc_ui_stop();
    }
    #[cfg(not(target_os = "ios"))]
    let _ = &view;
    match result {
        Ok(()) => {}
        Err(e) => {
            // 引擎初始化失败：状态文件写错误态（UI 轮询可见），rc 语义由
            // rustmc_ios_start 同步返回部分负责，异步错误只能走状态文件。
            let w = StatusWriter::new(cfg.data_dir.join("engine-status.json"));
            let f = StatusFields {
                state: "error".into(),
                backend: "auto".into(),
                fps: 0.0,
                chunks_loaded: 0,
                chunks_pending: 0,
                error: Some(e),
                uptime_s: 0.0,
            };
            let _ = w.write_now(&f);
        }
    }
}

extern "C" {
    /// QuartzRustMcUi.m：画布像素尺寸（w×h，主线程读取，内部 dispatch_sync）。
    #[cfg(target_os = "ios")]
    fn quartz_rustmc_ui_size(out_w: *mut f64, out_h: *mut f64) -> std::ffi::c_int;
    /// QuartzRustMcUi.m：画布 backing layer（CAMetalLayer）指针。
    #[cfg(target_os = "ios")]
    fn quartz_rustmc_ui_layer() -> *mut std::ffi::c_void;
    /// QuartzRustMcUi.m：主线程移除画布视图（幂等；无可摘视图 rc=-1）。
    #[cfg(target_os = "ios")]
    fn quartz_rustmc_ui_stop() -> std::ffi::c_int;
    /// QuartzRustMcUi.m：App 是否前台活跃（1=Active）。v0.2.62 新增：
    /// 锁屏/后台时 CAMetalLayer 不再回收 drawable，nextDrawable 永久阻塞
    /// 是引擎「卡死且停不下来」的已确认根因 —— 不活跃时暂停绘制轮询。
    #[cfg(target_os = "ios")]
    fn quartz_rustmc_ui_active() -> std::ffi::c_int;
}

/// iOS 主路径：CAMetalLayer 口径建 Surface（wgpu metal 后端原生支持）。
///
/// v0.2.62 防卡死三护栏（对应真机「运行中但 0 FPS 且停不下来」复盘）：
/// 1. 画布摘除护栏：ui_size 连续失联（画布被摘/窗口重建）→ 跳出主循环，
///    引擎线程正常退出（原来会继续对已摘除的 layer 请求 drawable）；
/// 2. 不活跃护栏：锁屏/后台（ui_active=0）暂停绘制，避免 nextDrawable
///    在 drawable 池耗尽后永久阻塞 —— 解锁后自动恢复，无需杀进程；
/// 3. 心跳护栏：initing/暂停期间每 ≤1s 续写 engine-status.json，壳层的
///    陈旧检测（>6s 无续写 = 已死）不会把慢启动误判为停止。
#[cfg(target_os = "ios")]
fn run_ios_inner(
    view: *mut std::ffi::c_void,
    cfg: LaunchCfg,
    stop: Arc<AtomicBool>,
) -> Result<(), String> {
    let _ = view; // 句柄仅用于断言（surface 走 CAMetalLayer 口径）
    let instance = crate::render::make_instance();

    let mut eng = Engine::new(cfg, "auto");
    eng.pregen_spawn();
    let _ = eng.status.write_now(&StatusFields::initing("auto"));

    // 等画布尺寸就绪（ui_start 已建视图；轮询兜底旋转/重建竞态）。每 10 次
    // （约 500ms）重写一次 initing 心跳 + 全程响应 stop。
    let mut size = [1u32, 1];
    for i in 0..40 {
        if stop.load(std::sync::atomic::Ordering::SeqCst) {
            eng.write_stopped();
            return Ok(());
        }
        let (mut w, mut h) = (0f64, 0f64);
        let rc = unsafe { quartz_rustmc_ui_size(&mut w, &mut h) };
        if rc == 1 && w > 1.0 && h > 1.0 {
            size = [w as u32, h as u32];
            break;
        }
        if i % 10 == 9 {
            let _ = eng.status.write_now(&StatusFields::initing("auto"));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }

    // Surface：直接用 CAMetalLayer（wgpu metal 后端原生口径；layer 由
    // 画布视图持有，视图在 ui_stop（引擎停止后）才摘除 → 生命周期安全）
    let layer = unsafe { quartz_rustmc_ui_layer() };
    if layer.is_null() {
        return Err("无法获取 CAMetalLayer（画布视图未就绪）".into());
    }
    let surface = unsafe {
        instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(layer))
    }
    .map_err(|e| format!("Metal Surface 创建失败：{e}"))?;
    let mut gpu = block_on(Gpu::new(&instance, surface, size))?;
    eng.backend = gpu.backend.clone();
    let f = eng.fields("running", None);
    let _ = eng.status.write_now(&f);
    // Gpu::new 的 block_on 自旋不响应 stop：进主循环前补一次检查
    if stop.load(std::sync::atomic::Ordering::SeqCst) {
        eng.write_stopped();
        return Ok(());
    }

    let mut paused = false;
    let mut last_heartbeat = Instant::now();
    while !stop.load(std::sync::atomic::Ordering::SeqCst) {
        // 尺寸跟随（旋转/分屏）：每帧主队列同步读一次像素尺寸，变更即
        // 重配置 surface（含深度缓冲重建），无变更 no-op。画布失联（被摘/
        // 窗口重建中）→ 跳出主循环正常停机，不再对已摘除的 layer 取帧。
        let (mut w, mut h) = (0f64, 0f64);
        let size_rc = unsafe { quartz_rustmc_ui_size(&mut w, &mut h) };
        if size_rc != 1 {
            break;
        }
        if w > 1.0 && h > 1.0 {
            gpu.resize(w as u32, h as u32);
        }

        // 不活跃护栏（锁屏/后台）：跳过绘制轮询（nextDrawable 会因 drawable
        // 池不再回收而永久阻塞）；每约 1s 续写一次 running 心跳，解锁即恢复。
        if unsafe { quartz_rustmc_ui_active() } != 1 {
            if !paused {
                paused = true;
                last_heartbeat = Instant::now();
            }
            if last_heartbeat.elapsed() >= std::time::Duration::from_secs(1) {
                let f = eng.fields("running", None);
                let _ = eng.status.write_now(&f);
                last_heartbeat = Instant::now();
            }
            std::thread::sleep(std::time::Duration::from_millis(150));
            continue;
        }
        paused = false;

        eng.input.begin_frame();
        for ev in crate::input::drain_global() {
            eng.input.feed(ev);
        }
        // 游戏内退出按钮（HUD 右上角）：触发即跳出主循环 → 状态写 stopped，
        // 画布由 run_ios 兑底摘除（WebView UI 恢复可达）。
        if eng.input.take_quit_requested() {
            break;
        }
        eng.frame(&mut gpu);
    }
    eng.write_stopped();
    Ok(())
}

/// 非 iOS 宿主（Linux 单测/CI）：无 CAMetalLayer，不进入引擎主循环。
#[cfg(not(target_os = "ios"))]
fn run_ios_inner(
    _view: *mut std::ffi::c_void,
    _cfg: LaunchCfg,
    _stop: Arc<AtomicBool>,
) -> Result<(), String> {
    Err("Rust MC 原生引擎仅 iOS/Android 宿主可运行".into())
}

// ---------------------------------------------------------------------------
// 单测（平台无关逻辑）
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(data_dir: &str) -> LaunchCfg {
        // 固定种子：物理/位移类断言必须确定性（随机种子会踩中随机地形）
        LaunchCfg::from_json(&format!(r#"{{"data_dir":"{data_dir}","seed":12345}}"#)).unwrap()
    }

    #[test]
    fn spawn_finds_dry_land() {
        for seed in [1u64, 42, 2026] {
            let (x, z) = find_spawn(seed);
            let h = terrain_height(seed, x, z);
            assert!(h > WATER_LEVEL + 1, "种子 {seed} 出生点应在水面上");
        }
    }

    #[test]
    fn engine_physics_falls_and_lands() {
        let dir = std::env::temp_dir().join(format!("qmc-eng-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut eng = Engine::new(cfg(dir.to_str().unwrap()), "test");
        eng.pregen_spawn();
        // 从高处落到地表
        eng.player.pos[1] = 100.0;
        for _ in 0..400 {
            eng.physics(1.0 / 60.0);
        }
        let ground = terrain_height(
            eng.cfg.seed,
            eng.player.pos[0] as i32,
            eng.player.pos[2] as i32,
        ) as f32;
        assert!(
            (eng.player.pos[1] - ground).abs() < 1.5,
            "应落在地表附近：y={} ground={ground}",
            eng.player.pos[1]
        );
        assert!(eng.player.on_ground);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn engine_walk_respects_walls() {
        let dir = std::env::temp_dir().join(format!("qmc-eng2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut eng = Engine::new(cfg(dir.to_str().unwrap()), "test");
        eng.pregen_spawn();
        // 朝固定方向走 1 秒，位置必须变化且不穿入实体（先设屏幕尺寸：
        // InputState 分区判定依赖 screen，未初始化时Began 会被吞进视角区）
        let start = eng.player.pos;
        eng.player.yaw = 0.0;
        eng.input.set_screen(800.0, 600.0);
        eng.input.feed(TouchEv {
            x: 100.0,
            y: 500.0,
            phase: crate::input::Phase::Began,
            id: 1,
        });
        eng.input.feed(TouchEv {
            x: 100.0,
            y: 500.0 - 52.0,
            phase: crate::input::Phase::Moved,
            id: 1,
        }); // 满程前进
        for _ in 0..60 {
            eng.physics(1.0 / 60.0);
        }
        let moved = ((eng.player.pos[0] - start[0]).powi(2)
            + (eng.player.pos[2] - start[2]).powi(2))
        .sqrt();
        // 阈值取保守值：出生点 -Z 方向可能是上坡（撞山即停是正确物理），
        // 断言目标只是「摇杆满程确实驱动了位移」而非「走满 4.5 格」。
        assert!(moved > 0.05, "摇杆满程应产生位移：moved={moved}");
        // 玩家身体不得嵌入实体方块
        let p = eng.player.pos;
        let solid = |x: i32, y: i32, z: i32| {
            if !(0..128).contains(&y) {
                return false;
            }
            let (cx, cz) = (x.div_euclid(16), z.div_euclid(16));
            if !eng.world.has_chunk(cx, cz) {
                return false;
            }
            eng.world.get_block(x, y, z).is_solid()
        };
        let mut overlap = false;
        for bx in (p[0] - 0.29).floor() as i32..=(p[0] + 0.29).floor() as i32 {
            for by in p[1].floor() as i32..=(p[1] + 1.79).floor() as i32 {
                for bz in (p[2] - 0.29).floor() as i32..=(p[2] + 0.29).floor() as i32 {
                    if solid(bx, by, bz) {
                        overlap = true;
                    }
                }
            }
        }
        assert!(!overlap, "玩家 AABB 不得与实体方块重叠");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hud_text_builds_quads() {
        let dir = std::env::temp_dir().join(format!("qmc-eng3-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let eng = Engine::new(cfg(dir.to_str().unwrap()), "test");
        let v = eng.build_hud(800.0);
        // 首行 + 提示行：ASCII 与 CJK 混排，应有可观顶点数
        assert!(v.len() > 100, "HUD 顶点数应可观：{}", v.len());
        assert_eq!(v.len() % 3, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
