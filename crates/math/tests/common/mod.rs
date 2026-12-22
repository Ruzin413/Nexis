use std::sync::Arc;

use ed_math::*;
use ed_render::{FontId, Glyph};

/// Every letter as wide as half its size.
pub struct Fixed;

impl Words for Fixed {
    fn shape(&self, text: &str, size: f32, _bold: bool, _italic: bool) -> Shaped {
        let w = size / 2.0;
        let chars = text.char_indices().enumerate();
        Shaped {
            width: w * text.chars().count() as f32,
            ascent: 0.75 * size,
            descent: 0.25 * size,
            glyphs: chars
                .clone()
                .map(|(i, (_, c))| Glyph {
                    font: FontId(7),
                    id: c as u32,
                    x: w * i as f32,
                    y: 0.0,
                })
                .collect(),
            stops: chars.map(|(i, (at, _))| (at, w * i as f32)).collect(),
        }
    }
}

/// Cambria Math, where Windows is.
pub fn cambria() -> Option<MathFont> {
    let data = std::fs::read("C:/Windows/Fonts/cambria.ttc").ok()?;
    MathFont::new(Arc::from(data), 1).ok()
}

pub fn laid(font: &MathFont, row: &Row, display: bool) -> Layout {
    let settings = Settings {
        font,
        id: FontId(1),
        words: &Fixed,
        size: 12.0,
        display,
        width: None,
    };
    layout(row, &settings)
}
