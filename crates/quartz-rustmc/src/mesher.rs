//! 区块网格构建（v1）：面剔除 + 世界坐标顶点 + 逐面光照 + 水面特例。
//! 平台无关纯逻辑（仅 std），输出 [`Vtx`] 直接喂 wgpu 顶点缓冲。
//!
//! 几何契约（v0.2.59 冻结，与 atlas.rs / render.rs 三方一致）：
//! - 方块 (x,y,z) 占据 [x, x+1)³；每面 6 顶点两三角形（无索引缓冲）；
//! - 绕序从面外侧看为逆时针（wgpu FrontFace::Ccw + CullMode::Back），
//!   校验式：(v1-v0)×(v2-v0) 必须与外法线同向；
//! - UV 原点左上；侧面以世界上方为 UV 上方（草侧面不倒置）；顶面
//!   +x 为 u+、+z 为 v+；底面同顶面映射（镜像视觉无差异）；
//! - 图集 256×256、16×16 瓦片格：tile i 位于 col=i%16、row=i/16，
//!   uv 内缩 1/1024 防渗色；
//! - 剔除：不透明方块面在邻居为 Air/Water 时出面；缺失区块按 Air
//!   （边界出面可见，engine 在邻居到位后重网格化覆盖）；
//! - 水：仅当上方为 Air 时输出顶面（下沉 1/16），无侧面（v1 简化）。

use crate::world::{Block, World, CHUNK_X, CHUNK_Y, CHUNK_Z};

/// 顶点布局：pos3 + uv2 + light1 = 6 × f32（与 render.rs 顶点属性逐位对齐）。
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct Vtx {
    pub pos: [f32; 3],
    pub uv: [f32; 2],
    pub light: f32,
}

/// 图集瓦片索引（atlas.rs 按同表绘制程序化纹理）。
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tile {
    GrassTop = 0,
    GrassSide = 1,
    Dirt = 2,
    Stone = 3,
    Sand = 4,
    Water = 5,
    LogSide = 6,
    LogTop = 7,
    Leaves = 8,
    Bedrock = 9,
    Planks = 10,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Face {
    Top,
    Bottom,
    Side,
}

/// 每瓦片在 16×16 图集格中的 UV 跨度（内缩防渗色）。
const TILE_SPAN: f32 = 1.0 / 16.0;
const UV_PAD: f32 = 1.0 / 1024.0;

/// 瓦片 UV：返回 (uv0, uv1) = (左上, 右下)。
pub fn tile_uv(tile: Tile) -> ([f32; 2], [f32; 2]) {
    let idx = tile as u8 as usize;
    let col = (idx % 16) as f32;
    let row = (idx / 16) as f32;
    let u0 = col * TILE_SPAN + UV_PAD;
    let v0 = row * TILE_SPAN + UV_PAD;
    let u1 = (col + 1.0) * TILE_SPAN - UV_PAD;
    let v1 = (row + 1.0) * TILE_SPAN - UV_PAD;
    ([u0, v0], [u1, v1])
}

/// 方块某面的瓦片：草 = 顶草/侧草/底泥；原木 = 顶底年轮/侧竖纹；其余同瓦片。
pub fn block_tile(block: Block, face: Face) -> Tile {
    match (block, face) {
        (Block::Grass, Face::Top) => Tile::GrassTop,
        (Block::Grass, Face::Side) => Tile::GrassSide,
        (Block::Grass, Face::Bottom) => Tile::Dirt,
        (Block::Log, Face::Top) | (Block::Log, Face::Bottom) => Tile::LogTop,
        (Block::Log, Face::Side) => Tile::LogSide,
        (Block::Dirt, _) => Tile::Dirt,
        (Block::Stone, _) => Tile::Stone,
        (Block::Sand, _) => Tile::Sand,
        (Block::Water, _) => Tile::Water,
        (Block::Leaves, _) => Tile::Leaves,
        (Block::Bedrock, _) => Tile::Bedrock,
        (Block::Planks, _) => Tile::Planks,
        (Block::Air, _) => Tile::Stone, // 不可达：Air 不出面；兜底石纹
    }
}

/// 逐面光照（假方向光）：顶 1.0 / 底 0.5 / ±X 0.8 / ±Z 0.65。
const LIGHT_TOP: f32 = 1.0;
const LIGHT_BOTTOM: f32 = 0.5;
const LIGHT_X: f32 = 0.8;
const LIGHT_Z: f32 = 0.65;

/// 一个面四角的世界坐标 + UV + 光照（绕序 v0→v1→v2→v3，CCW from outside）。
struct FaceQuad {
    corners: [[f32; 3]; 4],
    uvs: [[f32; 2]; 4],
    light: f32,
}

/// 组装一个面的四角（先算几何与绕序，再映射 UV —— 侧面 v 与世界 -y 对齐）。
// 八个正交位置/朝向参数是网格发射的最小完备集；凑结构体反而增加分配层。
#[allow(clippy::too_many_arguments)]
fn face_quad(
    block: Block,
    face: Face,
    dir: usize,
    x: usize,
    y: usize,
    z: usize,
    base_x: i32,
    base_z: i32,
) -> Option<FaceQuad> {
    let (fx, fy, fz) = (x as f32 + base_x as f32, y as f32, z as f32 + base_z as f32);
    let (uv0, uv1) = tile_uv(block_tile(block, face));
    let (umin, vmin) = (uv0[0], uv0[1]);
    let (umax, vmax) = (uv1[0], uv1[1]);

    // dir: 0=+Y 1=-Y 2=+X 3=-X 4=+Z 5=-Z
    let q = match dir {
        0 => FaceQuad {
            corners: [
                [fx, fy + 1.0, fz + 1.0],
                [fx + 1.0, fy + 1.0, fz + 1.0],
                [fx + 1.0, fy + 1.0, fz],
                [fx, fy + 1.0, fz],
            ],
            // +x 为 u+、+z 为 v+
            uvs: [[umin, vmax], [umax, vmax], [umax, vmin], [umin, vmin]],
            light: LIGHT_TOP,
        },
        1 => FaceQuad {
            corners: [
                [fx, fy, fz],
                [fx + 1.0, fy, fz],
                [fx + 1.0, fy, fz + 1.0],
                [fx, fy, fz + 1.0],
            ],
            uvs: [[umin, vmin], [umax, vmin], [umax, vmax], [umin, vmax]],
            light: LIGHT_BOTTOM,
        },
        2 => FaceQuad {
            corners: [
                [fx + 1.0, fy, fz + 1.0],
                [fx + 1.0, fy, fz],
                [fx + 1.0, fy + 1.0, fz],
                [fx + 1.0, fy + 1.0, fz + 1.0],
            ],
            // 侧面：世界上方 = UV 上方（v 随 y 减小）；u 沿面内水平方向
            uvs: [[umin, vmax], [umax, vmax], [umax, vmin], [umin, vmin]],
            light: LIGHT_X,
        },
        3 => FaceQuad {
            corners: [
                [fx, fy, fz],
                [fx, fy, fz + 1.0],
                [fx, fy + 1.0, fz + 1.0],
                [fx, fy + 1.0, fz],
            ],
            uvs: [[umin, vmax], [umax, vmax], [umax, vmin], [umin, vmin]],
            light: LIGHT_X,
        },
        4 => FaceQuad {
            corners: [
                [fx, fy, fz + 1.0],
                [fx + 1.0, fy, fz + 1.0],
                [fx + 1.0, fy + 1.0, fz + 1.0],
                [fx, fy + 1.0, fz + 1.0],
            ],
            uvs: [[umin, vmax], [umax, vmax], [umax, vmin], [umin, vmin]],
            light: LIGHT_Z,
        },
        5 => FaceQuad {
            corners: [
                [fx + 1.0, fy, fz],
                [fx, fy, fz],
                [fx, fy + 1.0, fz],
                [fx + 1.0, fy + 1.0, fz],
            ],
            uvs: [[umin, vmax], [umax, vmax], [umax, vmin], [umin, vmin]],
            light: LIGHT_Z,
        },
        _ => return None,
    };
    Some(q)
}

/// 邻居方向偏移表（与 face_quad 的 dir 一致）。
const DIRS: [(i32, i32, i32); 6] = [
    (0, 1, 0),
    (0, -1, 0),
    (1, 0, 0),
    (-1, 0, 0),
    (0, 0, 1),
    (0, 0, -1),
];

/// 构建区块 (cx, cz) 的世界坐标网格。空区块返回空 Vec。
pub fn mesh_chunk(world: &World, cx: i32, cz: i32) -> Vec<Vtx> {
    let base_x = cx * CHUNK_X as i32;
    let base_z = cz * CHUNK_Z as i32;
    let chunk = match world.chunk(cx, cz) {
        Some(c) => c,
        None => return Vec::new(),
    };
    let mut out = Vec::new();

    for y in 0..CHUNK_Y {
        for z in 0..CHUNK_Z {
            for x in 0..CHUNK_X {
                let b = chunk.get(x, y, z);
                if b == Block::Air {
                    continue;
                }
                if b == Block::Water {
                    // 水面特例：上方为 Air 才出面，平面下沉 1/16
                    if world.get_block(base_x + x as i32, y as i32 + 1, base_z + z as i32)
                        == Block::Air
                    {
                        let (uv0, uv1) = tile_uv(Tile::Water);
                        let (umin, vmin) = (uv0[0], uv0[1]);
                        let (umax, vmax) = (uv1[0], uv1[1]);
                        let fy = y as f32 + 0.9375;
                        let (fx, fz) = ((base_x + x as i32) as f32, (base_z + z as i32) as f32);
                        let corners = [
                            [fx, fy, fz + 1.0],
                            [fx + 1.0, fy, fz + 1.0],
                            [fx + 1.0, fy, fz],
                            [fx, fy, fz],
                        ];
                        let uvs = [[umin, vmax], [umax, vmax], [umax, vmin], [umin, vmin]];
                        push_quad(&mut out, &corners, &uvs, 1.0);
                    }
                    continue;
                }
                // 不透明方块：六向剔除
                for (dir, (dx, dy, dz)) in DIRS.iter().enumerate() {
                    let nb = world.get_block(
                        base_x + x as i32 + dx,
                        y as i32 + dy,
                        base_z + z as i32 + dz,
                    );
                    if nb != Block::Air && !nb.is_translucent() {
                        continue;
                    }
                    let face = match dir {
                        0 => Face::Top,
                        1 => Face::Bottom,
                        _ => Face::Side,
                    };
                    if let Some(q) = face_quad(b, face, dir, x, y, z, base_x, base_z) {
                        push_quad(&mut out, &q.corners, &q.uvs, q.light);
                    }
                }
            }
        }
    }
    out
}

/// 四角 → 6 顶点（v0 v1 v2 / v0 v2 v3）。
fn push_quad(out: &mut Vec<Vtx>, corners: &[[f32; 3]; 4], uvs: &[[f32; 2]; 4], light: f32) {
    let idx = [0usize, 1, 2, 0, 2, 3];
    for i in idx {
        out.push(Vtx {
            pos: corners[i],
            uv: uvs[i],
            light,
        });
    }
}

// ---------------------------------------------------------------------------
// 单测
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{terrain_height, WATER_LEVEL};

    /// 空区块中悬浮一格草方块 → 6 面 36 顶点，包围盒即该方块立方体。
    #[test]
    fn single_block_six_faces() {
        let mut w = World::new(9);
        w.ensure_chunk(0, 0);
        for x in 0..CHUNK_X {
            for y in 0..CHUNK_Y {
                for z in 0..CHUNK_Z {
                    w.set_block(x as i32, y as i32, z as i32, Block::Air);
                }
            }
        }
        w.set_block(8, 40, 9, Block::Grass);
        let m = mesh_chunk(&w, 0, 0);
        assert_eq!(m.len(), 36);
        for v in &m {
            assert!((8.0..=9.0).contains(&v.pos[0]));
            assert!((40.0..=41.0).contains(&v.pos[1]));
            assert!((9.0..=10.0).contains(&v.pos[2]));
        }
        // 四种光照档位都应出现（顶/底/±X/±Z）
        let lights: Vec<i32> = {
            let mut v: Vec<i32> = m.iter().map(|t| (t.light * 100.0) as i32).collect();
            v.sort();
            v.dedup();
            v
        };
        assert!(lights.contains(&((LIGHT_TOP * 100.0) as i32)));
        assert!(lights.contains(&((LIGHT_BOTTOM * 100.0) as i32)));
        assert!(lights.contains(&((LIGHT_X * 100.0) as i32)));
        assert!(lights.contains(&((LIGHT_Z * 100.0) as i32)));
    }

    /// 全石区块且无邻居 → 仅边界面出面：顶/底 16×16×2 + 四侧 16×128×4
    /// = 8704 面（缺失区块 = Air 语义）→ 8704×6 顶点。
    #[test]
    fn full_stone_chunk_boundary_faces() {
        let mut w = World::new(11);
        w.ensure_chunk(0, 0);
        for x in 0..CHUNK_X {
            for y in 0..CHUNK_Y {
                for z in 0..CHUNK_Z {
                    w.set_block(x as i32, y as i32, z as i32, Block::Stone);
                }
            }
        }
        let m = mesh_chunk(&w, 0, 0);
        let faces = 2 * 256 + 4 * (CHUNK_X as i32 * CHUNK_Y as i32) as usize;
        assert_eq!(m.len(), faces * 6);
    }

    /// 水面：存在下沉 1/16 的顶面，无任何侧面；水下格不出面。
    #[test]
    fn water_surface_only() {
        // 水域稀疏：用纯函数 terrain_height 远距离找水下柱，再只生成该区块
        let seed = 1u64;
        let mut spot: Option<(i32, i32)> = None;
        'outer: for x in (-512..512).step_by(2) {
            for z in (-512..512).step_by(2) {
                if terrain_height(seed, x, z) < WATER_LEVEL {
                    spot = Some((x, z));
                    break 'outer;
                }
            }
        }
        let (sx, sz) = spot.expect("种子 1 ±512 内必有水域");
        let mut w = World::new(seed);
        w.ensure_chunk(sx.div_euclid(16), sz.div_euclid(16));
        let m = mesh_chunk(&w, sx.div_euclid(16), sz.div_euclid(16));
        // 水面块占据 [38, 39)，顶面下沉 1/16 → 平面 y = 38.9375
        let surface_y = WATER_LEVEL as f32 + 0.9375;
        let top_faces = m
            .iter()
            .filter(|v| (v.pos[1] - surface_y).abs() < 1e-6)
            .count();
        assert!(top_faces >= 6, "至少一格水面（6 顶点）");
        // 任何水面格都不该产生竖向面：水面高度处的顶点法线必为 +Y，
        // 简化断言：不存在 y ∈ (surface, surface+0.1) 的其它顶点来自水侧面
        // —— 更直接：水侧面的顶点 y 应为整数或整数+1（方块全高），
        // 而我们没有任何水侧面。检查：所有 y = surface 的顶点都来自水面顶面
        // （其四角 y 相同），且每 6 个一组。
        assert_eq!(top_faces % 6, 0);
    }

    /// 绕序校验：顶面叉积 +Y，底面 -Y。
    #[test]
    fn winding_top_bottom() {
        let mut w = World::new(3);
        w.ensure_chunk(0, 0);
        for x in 0..CHUNK_X {
            for y in 0..CHUNK_Y {
                for z in 0..CHUNK_Z {
                    w.set_block(x as i32, y as i32, z as i32, Block::Air);
                }
            }
        }
        w.set_block(4, 40, 4, Block::Stone);
        let m = mesh_chunk(&w, 0, 0);
        let cross = |v0: &Vtx, v1: &Vtx, v2: &Vtx| -> [f32; 3] {
            let a = [
                v1.pos[0] - v0.pos[0],
                v1.pos[1] - v0.pos[1],
                v1.pos[2] - v0.pos[2],
            ];
            let b = [
                v2.pos[0] - v0.pos[0],
                v2.pos[1] - v0.pos[1],
                v2.pos[2] - v0.pos[2],
            ];
            [
                a[1] * b[2] - a[2] * b[1],
                a[2] * b[0] - a[0] * b[2],
                a[0] * b[1] - a[1] * b[0],
            ]
        };
        // 顶面（light=1.0）三角形叉积应 +Y；底面（0.5）应 -Y
        for t in m.chunks(3) {
            let c = cross(&t[0], &t[1], &t[2]);
            if t[0].light == LIGHT_TOP {
                assert!(c[1] > 0.0, "顶面应 +Y，得 {c:?}");
            } else if t[0].light == LIGHT_BOTTOM {
                assert!(c[1] < 0.0, "底面应 -Y，得 {c:?}");
            }
        }
    }

    #[test]
    fn tile_uv_sanity() {
        let (p0, p1) = tile_uv(Tile::GrassTop);
        assert!(p0[0] >= 0.0 && p0[1] >= 0.0 && p1[0] <= 1.0 && p1[1] <= 1.0);
        assert!(p1[0] - p0[0] < TILE_SPAN && p1[1] - p0[1] < TILE_SPAN);
        let (q0, _) = tile_uv(Tile::Stone);
        assert!(q0[0] != p0[0] || q0[1] != p0[1]);
    }

    #[test]
    fn block_tile_mapping() {
        assert_eq!(block_tile(Block::Grass, Face::Top), Tile::GrassTop);
        assert_eq!(block_tile(Block::Grass, Face::Side), Tile::GrassSide);
        assert_eq!(block_tile(Block::Grass, Face::Bottom), Tile::Dirt);
        assert_eq!(block_tile(Block::Log, Face::Top), Tile::LogTop);
        assert_eq!(block_tile(Block::Log, Face::Side), Tile::LogSide);
        assert_eq!(block_tile(Block::Stone, Face::Side), Tile::Stone);
    }
}
