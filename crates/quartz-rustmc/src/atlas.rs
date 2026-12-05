//! 程序化材质图集（256×256 RGBA，16×16 瓦片格）。
//!
//! v1 资产策略：引擎零外部依赖 —— 材质全部运行期程序化生成（确定性
//! 哈希噪声），瓦片索引与 mesher.rs `Tile` 严格一致：
//! 0 草顶 / 1 草侧 / 2 泥土 / 3 石头 / 4 沙 / 5 水 / 6 原木侧 /
//! 7 原木顶 / 8 树叶 / 9 基岩 / 10 木板。
//!
//! 中文 HUD 字形走独立字图集（fontmap.rs），两张纹理分别绑定。

const TILE_PX: u32 = 16;
pub const ATLAS_SIZE: u32 = 256;

/// 像素级确定性哈希（与 world.rs SplitMix64 同族，独立盐域）。
fn px_hash(seed: u64, x: u32, y: u32, salt: u64) -> u64 {
    let mut h = seed ^ salt ^ ((x as u64) << 32) ^ (y as u64);
    h = h.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = h;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// hash ∈ [0,1) 的快捷读法。
fn px_f(seed: u64, x: u32, y: u32, salt: u64) -> f32 {
    (px_hash(seed, x, y, salt) >> 11) as f32 / (1u64 << 53) as f32
}

type Painter = fn(u32, u32, u64) -> [u8; 4];

/// 基色 + 噪声抖动的通用笔刷。
fn noisy(base: [u8; 3], amp: f32) -> impl Fn(u32, u32, u64) -> [u8; 4] {
    move |x, y, seed| {
        let n = (px_f(seed, x, y, 0xA1) - 0.5) * 2.0 * amp;
        shade(base, n, 255)
    }
}

fn shade(base: [u8; 3], delta: f32, alpha: u8) -> [u8; 4] {
    let c = |v: u8| (v as f32 + delta).clamp(0.0, 255.0) as u8;
    [c(base[0]), c(base[1]), c(base[2]), alpha]
}

/// 各瓦片绘制函数（与 Tile 索引顺序一致）。
const PAINTERS: [Painter; 11] = [
    // GrassTop
    |x, y, s| noisy([110, 180, 70], 16.0)(x, y, s),
    // GrassSide：泥土主体 + 顶部 3 行草皮 + 第 4 行锯齿过渡
    |x, y, s| {
        if y < 3 {
            noisy([110, 180, 70], 14.0)(x, y, s)
        } else if y == 3 && px_hash(s, x, y, 0x51) % 2 == 0 {
            noisy([110, 180, 70], 14.0)(x, y, s)
        } else {
            noisy([134, 96, 67], 14.0)(x, y, s)
        }
    },
    // Dirt
    |x, y, s| noisy([134, 96, 67], 16.0)(x, y, s),
    // Stone
    |x, y, s| noisy([125, 127, 130], 11.0)(x, y, s),
    // Sand
    |x, y, s| noisy([219, 206, 160], 9.0)(x, y, s),
    // Water：横向波纹（每 8 行一条暗带 + 微噪声）
    |x, y, s| {
        let wave = ((y + ((px_hash(s, x, y, 0x71) % 3) as u32)) % 8) < 2;
        let base = if wave { [52, 104, 205] } else { [63, 118, 228] };
        noisy(base, 6.0)(x, y, s)
    },
    // LogSide：竖条纹
    |x, y, s| {
        let base = if x % 4 == 0 {
            [86, 66, 28]
        } else {
            [106, 82, 35]
        };
        noisy(base, 8.0)(x, y, s)
    },
    // LogTop：年轮（切比雪夫距离交替）
    |x, y, s| {
        let d = (x as i32 - 7).abs().max((y as i32 - 7).abs()) as u32;
        let base = if d % 2 == 0 {
            [168, 133, 84]
        } else {
            [128, 100, 60]
        };
        noisy(base, 6.0)(x, y, s)
    },
    // Leaves：深绿噪声 + 随机深色叶隙
    |x, y, s| {
        if px_hash(s, x, y, 0x81) % 10 == 0 {
            [52, 104, 28, 255]
        } else {
            noisy([72, 142, 42], 22.0)(x, y, s)
        }
    },
    // Bedrock：重噪声灰黑
    |x, y, s| noisy([70, 70, 74], 30.0)(x, y, s),
    // Planks：横板 + 板缝
    |x, y, s| {
        let seam = y % 8 == 0 || (x == ((y / 8) % 2) * 8 + 3);
        let base = if seam { [120, 95, 58] } else { [158, 128, 80] };
        noisy(base, 7.0)(x, y, s)
    },
];

/// 构建整张图集（RGBA8，未预乘；alpha 恒 255）。
pub fn build_atlas_rgba() -> Vec<u8> {
    let mut buf = vec![0u8; (ATLAS_SIZE * ATLAS_SIZE * 4) as usize];
    for tile in 0u8..11 {
        let col = (tile as u32 % 16) * TILE_PX;
        let row = (tile as u32 / 16) * TILE_PX;
        let painter = PAINTERS[tile as usize];
        let seed = 0x5EED_0000 + tile as u64 * 0x1000;
        for y in 0..TILE_PX {
            for x in 0..TILE_PX {
                let px = painter(x, y, seed);
                let i = (((row + y) * ATLAS_SIZE + (col + x)) * 4) as usize;
                buf[i..i + 4].copy_from_slice(&px);
            }
        }
    }
    buf
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesher::Tile;

    #[test]
    fn atlas_dims_and_alpha() {
        let a = build_atlas_rgba();
        assert_eq!(a.len(), (ATLAS_SIZE * ATLAS_SIZE * 4) as usize);
        // 11 张瓦片全部落位（每瓦片抽样四角）
        for t in 0..11u8 {
            let col = (t as u32 % 16) * TILE_PX;
            let row = (t as u32 / 16) * TILE_PX;
            for (x, y) in [(0u32, 0u32), (15, 0), (0, 15), (15, 15)] {
                let i = (((row + y) * ATLAS_SIZE + (col + x)) * 4) as usize;
                assert_eq!(a[i + 3], 255, "tile {t} 角 ({x},{y}) alpha 应为 255");
            }
        }
        // 未覆盖区域（tile 11+）保持零（透明）—— 世界网格不会采样到
        let i = ((16 * ATLAS_SIZE + 16) * 4) as usize;
        assert_eq!(&a[i..i + 4], &[0, 0, 0, 0]);
    }

    #[test]
    fn tiles_differ_and_deterministic() {
        let a = build_atlas_rgba();
        let b = build_atlas_rgba();
        assert_eq!(a, b, "程序化材质必须确定性（重跑字节一致）");
        let tile_px = |t: u8, x: u32, y: u32| -> [u8; 4] {
            let col = (t as u32 % 16) * TILE_PX + x;
            let row = (t as u32 / 16) * TILE_PX + y;
            let i = ((row * ATLAS_SIZE + col) * 4) as usize;
            [a[i], a[i + 1], a[i + 2], a[i + 3]]
        };
        assert_ne!(tile_px(0, 8, 8), tile_px(3, 8, 8), "草顶 vs 石头");
        assert_ne!(tile_px(5, 8, 8), tile_px(9, 8, 8), "水 vs 基岩");
    }

    #[test]
    fn tile_count_matches_mesher() {
        // mesher::Tile 最后一个成员的 discriminant + 1 = 瓦片总数
        let n = Tile::Planks as u8 + 1;
        assert_eq!(n, 11);
    }
}
