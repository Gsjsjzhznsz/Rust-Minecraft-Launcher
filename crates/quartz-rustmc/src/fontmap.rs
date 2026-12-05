//! 内嵌中英文字图集（HUD 渲染专用）。
//!
//! 资产由 scripts/gen_rustmc_font.py 生成（Noto Sans SC，18px 字号、24px
//! cell、16 列格子），include_bytes! 编译期嵌入 —— 引擎零外部字体依赖：
//! - assets/font.png  RGBA 白字形 + 透明底；
//! - assets/font.json {"cell","cols","glyphs":[...]}，第 i 个字形位于
//!   col=i%cols、row=i/cols。
//!
//! 缺字渲染为空格（跳过 quad 但推进光标），不 panic、不回退系统字体。

use std::collections::HashMap;
use std::sync::OnceLock;

const FONT_PNG: &[u8] = include_bytes!("../assets/font.png");
const FONT_JSON: &str = include_str!("../assets/font.json");

pub struct FontAtlas {
    cell: u32,
    cols: u32,
    width: u32,
    height: u32,
    map: HashMap<char, usize>,
    rgba: Vec<u8>,
}

static FONT: OnceLock<FontAtlas> = OnceLock::new();

impl FontAtlas {
    pub fn shared() -> &'static FontAtlas {
        FONT.get_or_init(FontAtlas::load)
    }

    fn load() -> FontAtlas {
        let v: serde_json::Value =
            serde_json::from_str(FONT_JSON).expect("内嵌 font.json 必须是合法 JSON");
        let cell = v["cell"].as_u64().unwrap_or(24) as u32;
        let cols = v["cols"].as_u64().unwrap_or(16) as u32;
        let glyphs: Vec<char> = v["glyphs"]
            .as_array()
            .unwrap_or(&Vec::new())
            .iter()
            .filter_map(|g| g.as_str())
            .filter_map(|s| {
                let mut it = s.chars();
                let c = it.next()?;
                if it.next().is_none() {
                    Some(c)
                } else {
                    None // 单字符清单约定：多字符条目跳过
                }
            })
            .collect();
        let map: HashMap<char, usize> = glyphs.iter().enumerate().map(|(i, &c)| (c, i)).collect();

        let mut decoder = png::Decoder::new(std::io::Cursor::new(FONT_PNG));
        decoder.set_transformations(png::Transformations::EXPAND);
        let mut reader = decoder.read_info().expect("内嵌 font.png 必须可解码");
        let mut buf = vec![0u8; reader.output_buffer_size()];
        let info = reader
            .next_frame(&mut buf)
            .expect("内嵌 font.png 帧解码失败");
        let (w, h) = (info.width, info.height);
        let rgba = match info.color_type {
            png::ColorType::Rgba => buf[..(w * h * 4) as usize].to_vec(),
            png::ColorType::Rgb => buf[..(w * h * 3) as usize]
                .as_chunks::<3>()
                .0
                .iter()
                .flat_map(|c| [c[0], c[1], c[2], 255])
                .collect(),
            _ => panic!("font.png 色型不支持：{:?}", info.color_type),
        };

        FontAtlas {
            cell,
            cols,
            width: w,
            height: h,
            map,
            rgba,
        }
    }

    /// 纹理尺寸（像素）。
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// cell 边长（像素，HUD 布局步进）。
    pub fn cell(&self) -> u32 {
        self.cell
    }

    pub fn has(&self, ch: char) -> bool {
        self.map.contains_key(&ch)
    }

    /// 字形 UV（整 cell，无内缩 —— 字形居中自带留白）。缺字返回 None。
    pub fn glyph_uv(&self, ch: char) -> Option<([f32; 2], [f32; 2])> {
        let idx = *self.map.get(&ch)?;
        let col = (idx as u32 % self.cols) as f32;
        let row = (idx as u32 / self.cols) as f32;
        let u = 1.0 / self.cols as f32;
        let vstep = 1.0 / (self.height as f32 / self.cell as f32);
        let v0 = row * vstep;
        Some(([col * u, v0], [(col + 1.0) * u, v0 + vstep]))
    }

    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_and_covers_core_glyphs() {
        let f = FontAtlas::shared();
        assert!(f.width > 0 && f.height > 0);
        assert!(f.cell >= 16);
        assert!(f.has('A'));
        assert!(f.has('0'));
        assert!(f.has('中'));
        assert!(f.has('块'));
        assert!(f.has('·'));
        assert!(!f.has('€')); // 未收录 → None
    }

    #[test]
    fn rgba_dims_match() {
        let f = FontAtlas::shared();
        let (w, h) = f.size();
        assert_eq!(f.rgba().len(), (w * h * 4) as usize);
    }

    #[test]
    fn glyph_uv_in_range() {
        let f = FontAtlas::shared();
        for ch in ['中', 'A', '9', '，'] {
            if let Some((p0, p1)) = f.glyph_uv(ch) {
                assert!((0.0..=1.0).contains(&p0[0]));
                assert!((0.0..=1.0).contains(&p0[1]));
                assert!(p1[0] <= 1.0 && p1[1] <= 1.0);
                assert!(p1[0] > p0[0] && p1[1] > p0[1]);
            } else {
                panic!("核心字形 {ch} 应已收录");
            }
        }
    }

    #[test]
    fn missing_glyph_is_none() {
        let f = FontAtlas::shared();
        assert!(f.glyph_uv('\u{1F600}').is_none());
    }
}
