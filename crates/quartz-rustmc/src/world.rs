//! 体素世界（v1）：区块 16×128×16、种子化 value-noise 高度图、水面、沙滩、
//! 确定性树。平台无关纯逻辑（仅 std），供 mesher / engine / 单测消费。
//!
//! 生成语义（v0.2.59 冻结）：
//! - 高度 `terrain_height`：SplitMix64 晶格哈希 + smoothstep 双线性插值的
//!   三倍频 value-noise fBm（周期 64/32/16，幅值 1.0/0.5/0.25），高度 =
//!   30 + n×30，钳制 [4, 110]；
//! - 柱填充：y=0 基岩；1..=h-4 石头；h-3..=h-1 泥土；y=h 顶块 ——
//!   h < 水位+2 时为沙（湖床/海滩），其余草方块；h < 水位时 h+1..=水位 填水；
//! - 树：仅草顶柱、哈希门控（1/48 概率）、且树冠 5×5 足迹整体落在本区块
//!   内部（局部坐标 2..=13）时才生成 —— v1 取舍：彻底避免跨区块写入的
//!   顺序依赖，代价是区块边缘 2 格内无树（视觉可接受，收益是确定性 + 无锁）。
//!
//! 缺失区块语义：`get_block` 对未生成区块返回 Air（mesher 据此把边界视为
//! 空气出面；engine 在邻居到位后对已网格化区块做重网格化）；y 越界返回 Air。

use std::collections::HashMap;

pub const CHUNK_X: usize = 16;
pub const CHUNK_Y: usize = 128;
pub const CHUNK_Z: usize = 16;
pub const WATER_LEVEL: i32 = 38;

/// 体素方块（v1 九种 + 空气；u8 数值即磁盘/网络序，勿重排）。
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Block {
    Air = 0,
    Grass = 1,
    Dirt = 2,
    Stone = 3,
    Sand = 4,
    Water = 5,
    Log = 6,
    Leaves = 7,
    Bedrock = 8,
    Planks = 9,
}

impl Block {
    pub fn from_u8(v: u8) -> Block {
        match v {
            1 => Block::Grass,
            2 => Block::Dirt,
            3 => Block::Stone,
            4 => Block::Sand,
            5 => Block::Water,
            6 => Block::Log,
            7 => Block::Leaves,
            8 => Block::Bedrock,
            9 => Block::Planks,
            _ => Block::Air,
        }
    }

    /// 实体方块：碰撞与网格剔除口径（空气/水除外；树叶 v1 视为实体）。
    pub fn is_solid(self) -> bool {
        !matches!(self, Block::Air | Block::Water)
    }

    /// 半透明：仅水（渲染排序特例；树叶 v1 不透明）。
    pub fn is_translucent(self) -> bool {
        self == Block::Water
    }
}

/// 单区块：16×128×16 字节体素，索引序 (y*CHUNK_Z + z)*CHUNK_X + x
/// （y 主序 —— 柱扫描与列生成缓存友好）。
pub struct Chunk {
    blocks: Box<[u8; CHUNK_X * CHUNK_Y * CHUNK_Z]>,
}

impl Chunk {
    pub fn new_filled(b: Block) -> Chunk {
        Chunk {
            blocks: Box::new([b as u8; CHUNK_X * CHUNK_Y * CHUNK_Z]),
        }
    }

    /// 局部坐标读取；越界返回 Air（调用方无需防御）。
    pub fn get(&self, x: usize, y: usize, z: usize) -> Block {
        if x >= CHUNK_X || y >= CHUNK_Y || z >= CHUNK_Z {
            return Block::Air;
        }
        Block::from_u8(self.blocks[(y * CHUNK_Z + z) * CHUNK_X + x])
    }

    /// 局部坐标写入；越界为无害 no-op。
    pub fn set(&mut self, x: usize, y: usize, z: usize, b: Block) {
        if x < CHUNK_X && y < CHUNK_Y && z < CHUNK_Z {
            self.blocks[(y * CHUNK_Z + z) * CHUNK_X + x] = b as u8;
        }
    }

    /// 整区块全空（引擎跳过空区块的网格化/上传）。
    pub fn is_all_air(&self) -> bool {
        self.blocks.iter().all(|&b| b == 0)
    }
}

/// 世界：种子 + 区块字典（懒生成）。
pub struct World {
    seed: u64,
    chunks: HashMap<(i32, i32), Chunk>,
}

impl World {
    pub fn new(seed: u64) -> World {
        World {
            seed,
            chunks: HashMap::new(),
        }
    }

    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// 区块不存在则生成（确定性：同种子同坐标必得同字节）。
    pub fn ensure_chunk(&mut self, cx: i32, cz: i32) {
        if !self.chunks.contains_key(&(cx, cz)) {
            self.chunks.insert((cx, cz), gen_chunk(self.seed, cx, cz));
        }
    }

    pub fn has_chunk(&self, cx: i32, cz: i32) -> bool {
        self.chunks.contains_key(&(cx, cz))
    }

    /// 驱逐区块（远端内存回收；返回是否确有区块被移除）。
    pub fn evict_chunk(&mut self, cx: i32, cz: i32) -> bool {
        self.chunks.remove(&(cx, cz)).is_some()
    }

    pub fn chunk(&self, cx: i32, cz: i32) -> Option<&Chunk> {
        self.chunks.get(&(cx, cz))
    }

    /// 世界坐标读取：y 越界或区块缺失 → Air。
    pub fn get_block(&self, x: i32, y: i32, z: i32) -> Block {
        if y < 0 || y >= CHUNK_Y as i32 {
            return Block::Air;
        }
        let cx = x.div_euclid(CHUNK_X as i32);
        let cz = z.div_euclid(CHUNK_Z as i32);
        let lx = x.rem_euclid(CHUNK_X as i32) as usize;
        let lz = z.rem_euclid(CHUNK_Z as i32) as usize;
        self.chunks
            .get(&(cx, cz))
            .map(|c| c.get(lx, y as usize, lz))
            .unwrap_or(Block::Air)
    }

    /// 世界坐标写入：区块缺失为无害 no-op。
    pub fn set_block(&mut self, x: i32, y: i32, z: i32, b: Block) {
        if y < 0 || y >= CHUNK_Y as i32 {
            return;
        }
        let cx = x.div_euclid(CHUNK_X as i32);
        let cz = z.div_euclid(CHUNK_Z as i32);
        let lx = x.rem_euclid(CHUNK_X as i32) as usize;
        let lz = z.rem_euclid(CHUNK_Z as i32) as usize;
        if let Some(c) = self.chunks.get_mut(&(cx, cz)) {
            c.set(lx, y as usize, lz, b);
        }
    }
}

// ---------------------------------------------------------------------------
// 噪声与地形
// ---------------------------------------------------------------------------

/// SplitMix64 —— 晶格哈希的底座混合（公开常量可查证，无隐藏状态）。
fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = x;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// 晶格点 (x, z) 的伪随机值 ∈ [0, 1)。salt 区分地形/树两套哈希域。
fn lattice(seed: u64, x: i64, z: i64, salt: u64) -> f32 {
    let h = splitmix64(
        seed ^ salt
            ^ ((x as u64).wrapping_mul(0xA24B_AED4_963E_E407))
            ^ ((z as u64).rotate_left(17)),
    );
    (h >> 11) as f32 / (1u64 << 53) as f32
}

fn smoothstep(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// 周期 `period` 的双线性 value-noise，坐标连续、种子确定。
fn value_noise(seed: u64, x: f32, z: f32, period: f32, salt: u64) -> f32 {
    let fx = x / period;
    let fz = z / period;
    let x0 = fx.floor() as i64;
    let z0 = fz.floor() as i64;
    let tx = smoothstep(fx - x0 as f32);
    let tz = smoothstep(fz - z0 as f32);
    let a = lattice(seed, x0, z0, salt);
    let b = lattice(seed, x0 + 1, z0, salt);
    let c = lattice(seed, x0, z0 + 1, salt);
    let d = lattice(seed, x0 + 1, z0 + 1, salt);
    let top = a + (b - a) * tx;
    let bottom = c + (d - c) * tx;
    top + (bottom - top) * tz
}

/// 地表高度（不含树）：30 + fBm×30，钳制 [4, 110]。
/// 水位 38 → 水域覆盖约 2.7%（实测 3 种子全局扫描），成湖不稀泥。
pub fn terrain_height(seed: u64, x: i32, z: i32) -> i32 {
    let (xf, zf) = (x as f32, z as f32);
    let n = value_noise(seed, xf, zf, 64.0, 0x1) * 1.0
        + value_noise(seed, xf, zf, 32.0, 0x2) * 0.5
        + value_noise(seed, xf, zf, 16.0, 0x3) * 0.25;
    let n = n / 1.75;
    let h = 30.0 + n * 30.0;
    h.clamp(4.0, 110.0) as i32
}

/// 树门控哈希（与地形不同 salt 域）：1/48 概率成树。
fn tree_gate(seed: u64, x: i32, z: i32) -> bool {
    let h = splitmix64(
        seed ^ 0x9E37_79B9_7F4A_7C15
            ^ ((x as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F))
            ^ ((z as u64).rotate_left(31)),
    );
    h % 48 == 0
}

/// 生成区块（柱填充 + 区块内树）。
fn gen_chunk(seed: u64, cx: i32, cz: i32) -> Chunk {
    let mut c = Chunk::new_filled(Block::Air);
    let base_x = cx * CHUNK_X as i32;
    let base_z = cz * CHUNK_Z as i32;

    for lx in 0..CHUNK_X {
        for lz in 0..CHUNK_Z {
            let wx = base_x + lx as i32;
            let wz = base_z + lz as i32;
            let h = terrain_height(seed, wx, wz);
            let hu = h as usize;
            c.set(lx, 0, lz, Block::Bedrock);
            for y in 1..=hu {
                let b = if y < hu.saturating_sub(3) {
                    Block::Stone
                } else if y < hu {
                    Block::Dirt
                } else if h < WATER_LEVEL + 2 {
                    Block::Sand
                } else {
                    Block::Grass
                };
                c.set(lx, y, lz, b);
            }
            if h < WATER_LEVEL {
                for y in (h + 1)..=WATER_LEVEL {
                    c.set(lx, y as usize, lz, Block::Water);
                }
            }
        }
    }

    // 树：足迹 5×5 全落本区块 → 局部坐标 2..=13（含树冠半径 2 + 中心）。
    for lx in 2..=(CHUNK_X - 3) {
        for lz in 2..=(CHUNK_Z - 3) {
            let wx = base_x + lx as i32;
            let wz = base_z + lz as i32;
            if !tree_gate(seed, wx, wz) {
                continue;
            }
            let h = terrain_height(seed, wx, wz);
            if h < WATER_LEVEL + 2 {
                continue; // 沙滩/水下无树
            }
            let hu = h as usize;
            // 树冠（先判空气才落）：h+3/h+4 为 5×5（|dx|+|dz|≤3），h+5 为
            // 3×3（|dx|+|dz|≤2），h+6 单块；树干随后覆盖，绝不回头改树叶。
            for (dy, radius, manhattan) in [(3usize, 2i32, 3i32), (4, 2, 3), (5, 1, 2)] {
                let y = hu + dy;
                for dx in -radius..=radius {
                    for dz in -radius..=radius {
                        if dx.abs() + dz.abs() > manhattan {
                            continue;
                        }
                        let px = (lx as i32 + dx) as usize;
                        let pz = (lz as i32 + dz) as usize;
                        if c.get(px, y, pz) == Block::Air {
                            c.set(px, y, pz, Block::Leaves);
                        }
                    }
                }
            }
            if c.get(lx, hu + 6, lz) == Block::Air {
                c.set(lx, hu + 6, lz, Block::Leaves);
            }
            for dy in 1..=4usize {
                c.set(lx, hu + dy, lz, Block::Log);
            }
        }
    }
    c
}

// ---------------------------------------------------------------------------
// 单测
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terrain_height_bounds_and_determinism() {
        for seed in [1u64, 42, 0xDEAD_BEEF] {
            for x in -200..200 {
                for z in -50..50 {
                    let h = terrain_height(seed, x, z);
                    assert!((4..=110).contains(&h));
                    assert_eq!(h, terrain_height(seed, x, z));
                }
            }
        }
    }

    #[test]
    fn different_seeds_differ_somewhere() {
        let mut differs = false;
        for x in -64..64 {
            for z in -64..64 {
                if terrain_height(1, x, z) != terrain_height(2, x, z) {
                    differs = true;
                }
            }
        }
        assert!(differs);
    }

    #[test]
    fn ensure_chunk_deterministic_bytes() {
        let mut a = World::new(12345);
        let mut b = World::new(12345);
        a.ensure_chunk(3, -2);
        b.ensure_chunk(3, -2);
        for x in (3 * 16)..((3 + 1) * 16) {
            for z in ((-2) * 16)..((-1) * 16) {
                for y in 0..CHUNK_Y as i32 {
                    assert_eq!(a.get_block(x, y, z), b.get_block(x, y, z));
                }
            }
        }
    }

    #[test]
    fn get_set_roundtrip_and_oob() {
        let mut w = World::new(7);
        w.ensure_chunk(0, 0);
        w.set_block(5, 10, 7, Block::Log);
        assert_eq!(w.get_block(5, 10, 7), Block::Log);
        // 跨区块坐标（负象限）
        w.ensure_chunk(-1, -1);
        w.set_block(-3, 20, -9, Block::Planks);
        assert_eq!(w.get_block(-3, 20, -9), Block::Planks);
        // y 越界
        assert_eq!(w.get_block(5, -1, 7), Block::Air);
        assert_eq!(w.get_block(5, CHUNK_Y as i32, 7), Block::Air);
        // 缺失区块
        assert_eq!(w.get_block(500, 10, 500), Block::Air);
        // set 到缺失区块为 no-op
        w.set_block(500, 10, 500, Block::Stone);
        assert_eq!(w.get_block(500, 10, 500), Block::Air);
    }

    #[test]
    fn water_exists_for_some_seed() {
        // 水域稀疏（约 2.7% 柱占比）且局部（近原点）可能无湖：
        // 每种子扫 ±16 区块（±256 柱），5 种子联合必命中。
        let mut found = false;
        'seeds: for seed in 1u64..=5 {
            let mut w = World::new(seed);
            for cx in -16..=16 {
                for cz in -16..=16 {
                    w.ensure_chunk(cx, cz);
                }
            }
            for x in -256..256 {
                for z in -256..256 {
                    if w.get_block(x, WATER_LEVEL, z) == Block::Water {
                        found = true;
                        break 'seeds;
                    }
                }
            }
        }
        assert!(found, "5 种子 × 33×33 区块内应存在水面");
    }

    #[test]
    fn tree_invariants() {
        let mut w = World::new(20260601);
        for cx in -2..=2 {
            for cz in -2..=2 {
                w.ensure_chunk(cx, cz);
            }
        }
        let mut logs: Vec<(i32, i32, i32)> = Vec::new();
        for x in (-32)..32 {
            for z in (-32)..32 {
                for y in 0..CHUNK_Y as i32 {
                    let b = w.get_block(x, y, z);
                    // 树干底必有草；连续 4 节原木
                    if b == Block::Log {
                        logs.push((x, y, z));
                        // 树干中段下方仍是原木；底段下方必是草
                        let below = w.get_block(x, y - 1, z);
                        assert!(below == Block::Grass || below == Block::Log);
                        if below == Block::Grass {
                            // 树干恰 4 节：向上 3 节仍是原木，第 5 格不是
                            for dy in 1..=3 {
                                assert_eq!(w.get_block(x, y + dy, z), Block::Log);
                            }
                            assert_ne!(w.get_block(x, y + 4, z), Block::Log);
                            // 树干列受足迹门控（树叶可外溢到边缘列）
                            let lx = x.rem_euclid(16);
                            let lz = z.rem_euclid(16);
                            assert!((2..=13).contains(&lx), "树干列 x={x} 局部 {lx} 越界");
                            assert!((2..=13).contains(&lz));
                        }
                    }
                }
            }
        }
        assert!(!logs.is_empty(), "10×10 区块范围内应至少存在一棵树");
    }

    #[test]
    fn block_semantics() {
        assert!(!Block::Air.is_solid() && !Block::Water.is_solid());
        assert!(Block::Leaves.is_solid());
        assert!(Block::Water.is_translucent());
        assert!(!Block::Stone.is_translucent());
        assert_eq!(Block::from_u8(9), Block::Planks);
        assert_eq!(Block::from_u8(200), Block::Air);
    }

    #[test]
    fn all_air_scan() {
        let c = Chunk::new_filled(Block::Air);
        assert!(c.is_all_air());
        let mut c2 = Chunk::new_filled(Block::Air);
        c2.set(3, 4, 5, Block::Stone);
        assert!(!c2.is_all_air());
    }
}
