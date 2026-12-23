//! The patterns behind cells, dot by dot as Excel draws them on the screen.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use ed_model::sheet::{Pattern, PatternKind, Style};
use gpui::{Bounds, Image, ImageFormat, Pixels, Point, RenderImage, SvgRenderer, point, px, size};

use crate::paint::Draw;

/// Dots on a side of a picture; a multiple of 8, after which all repeat.
const SIDE: usize = 128;

/// Pictures of the patterns in use, by pattern and color behind.
#[derive(Default)]
pub(crate) struct Tiles(RefCell<HashMap<(Pattern, u32), Option<Arc<RenderImage>>>>);

/// Whether the dot at `x`, `y` belongs to the pattern.
fn dot(kind: PatternKind, x: usize, y: usize) -> bool {
    use PatternKind::*;
    let (up, down) = ((x + y) % 4, (x + 4 - y % 4) % 4);
    match kind {
        DarkGray => (x + y) % 2 == 0,
        MediumGray => y % 2 == 0 && x % 2 == (y / 2) % 2,
        LightGray => y % 2 == 0 && x % 4 == y % 4,
        Gray125 => y % 4 == 0 && x % 4 == (y / 2) % 4,
        Gray0625 => y % 4 == 0 && x % 8 == y % 8,
        DarkHorizontal => y % 4 < 2,
        DarkVertical => x % 4 < 2,
        DarkDown => down < 2,
        DarkUp => up < 2,
        DarkGrid => (x / 2 + y / 2) % 2 == 0,
        DarkTrellis => y % 2 == 0 || (x % 4 == 1 || x % 4 == 2) == (y % 4 == 1),
        LightHorizontal => y % 4 == 0,
        LightVertical => x % 4 == 0,
        LightDown => down == 0,
        LightUp => up == 0,
        LightGrid => x % 4 == 0 || y % 4 == 0,
        LightTrellis => up == 0 || down == 0,
    }
}

/// A picture of the pattern as a file any reader knows.
fn picture(p: Pattern, back: u32) -> Vec<u8> {
    let rgb = |c: u32| [(c >> 16) as u8, (c >> 8) as u8, c as u8];
    let (front, back) = (rgb(p.color.unwrap_or_default()), rgb(back));
    let mut bytes = format!("P6 {SIDE} {SIDE} 255\n").into_bytes();
    for y in 0..SIDE {
        for x in 0..SIDE {
            bytes.extend(if dot(p.kind, x, y) { front } else { back });
        }
    }
    bytes
}

impl Tiles {
    fn get(&self, p: Pattern, back: u32) -> Option<Arc<RenderImage>> {
        let mut known = self.0.borrow_mut();
        // Somebody trying colors does not fill the memory.
        if known.len() > 200 {
            known.clear();
        }
        let made = known.entry((p, back)).or_insert_with(|| {
            Image::from_bytes(ImageFormat::Pnm, picture(p, back))
                .to_image_data(SvgRenderer::new(Arc::new(())))
                .ok()
        });
        made.clone()
    }

    /// Covers `b` with the pattern of `style`. The dots of cells side by side
    /// fit together: they count from `origin`. False if there is no pattern.
    pub fn put(
        &self,
        d: &mut Vec<Draw>,
        style: &Style,
        b: Bounds<Pixels>,
        origin: Point<Pixels>,
        scale: f32,
        clip: Bounds<Pixels>,
    ) -> bool {
        let Some(p) = style.pattern else { return false };
        let Some(image) = self.get(p, style.fill_color.unwrap_or(0xFFFFFF)) else {
            return false;
        };
        let clip = b.intersect(&clip);
        if f32::from(clip.size.width) <= 0.0 || f32::from(clip.size.height) <= 0.0 {
            return true;
        }
        let side = SIDE as f32 / scale;
        let first = |at: Pixels, from: Pixels| (f32::from(at - from) / side).floor() as i32;
        let end = clip.bottom_right();
        for row in first(clip.origin.y, origin.y).. {
            let y = origin.y + px(row as f32 * side);
            if y >= end.y {
                break;
            }
            for col in first(clip.origin.x, origin.x).. {
                let x = origin.x + px(col as f32 * side);
                if x >= end.x {
                    break;
                }
                let tile = Bounds::new(point(x, y), size(px(side), px(side)));
                d.push(Draw::Picture(image.clone(), tile, clip));
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How much of the cell each covers, measured on a page of the real Excel.
    #[test]
    fn patterns_cover_as_much_as_in_excel() {
        for (kind, share) in [
            (PatternKind::DarkGray, 0.5),
            (PatternKind::MediumGray, 0.25),
            (PatternKind::LightGray, 0.125),
            (PatternKind::Gray125, 0.0625),
            (PatternKind::Gray0625, 0.03125),
            (PatternKind::DarkHorizontal, 0.5),
            (PatternKind::DarkVertical, 0.5),
            (PatternKind::DarkDown, 0.5),
            (PatternKind::DarkUp, 0.5),
            (PatternKind::DarkGrid, 0.5),
            (PatternKind::DarkTrellis, 0.75),
            (PatternKind::LightHorizontal, 0.25),
            (PatternKind::LightVertical, 0.25),
            (PatternKind::LightDown, 0.25),
            (PatternKind::LightUp, 0.25),
            (PatternKind::LightGrid, 0.4375),
        ] {
            let dots = (0..64).filter(|i| dot(kind, i % 8, i / 8)).count();
            assert_eq!(dots as f64 / 64.0, share, "{kind:?}");
        }
        let kind = PatternKind::DarkDown;
        let color = Some(0x102030);
        let bytes = picture(Pattern { kind, color }, 0xFFFFFF);
        assert_eq!(bytes.len(), "P6 128 128 255\n".len() + 128 * 128 * 3);
        assert_eq!(bytes[15..21], [0x10, 0x20, 0x30, 0x10, 0x20, 0x30]);
    }
}
