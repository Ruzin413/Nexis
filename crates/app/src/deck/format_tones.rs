//! Slides without colors, to see how they come out of a black printer. Only
//! what the screen shows changes, never the presentation.

use ed_render::{Affine, Color, Item, Point, Rect};
use ed_ui::actions::SlideTones;

const WHITE: Color = Color(0xFFFF_FFFF);
const BLACK: Color = Color(0x0000_00FF);

/// How bright a color is, from 0 to 1.
fn bright(c: Color) -> f32 {
    let [r, g, b, _] = c.0.to_be_bytes().map(|v| f32::from(v) / 255.0);
    0.299 * r + 0.587 * g + 0.114 * b
}

fn alpha(c: Color) -> f32 {
    (c.0 & 0xFF) as f32 / 255.0
}

fn with_alpha(gray: u32, of: Color) -> Color {
    Color(gray * 0x0101_0100 | (of.0 & 0xFF))
}

struct Tones {
    to: SlideTones,
    page: Rect,
    /// The areas filled so far and how bright they are.
    filled: Vec<(Rect, f32)>,
}

/// The upright box around `points`.
fn around(points: impl IntoIterator<Item = Point>) -> Option<Rect> {
    let mut all = points.into_iter();
    let p = all.next()?;
    let (mut a, mut b) = (p, p);
    for p in all {
        a = Point::new(a.x.min(p.x), a.y.min(p.y));
        b = Point::new(b.x.max(p.x), b.y.max(p.y));
    }
    Some(Rect::new(a.x, a.y, b.x - a.x, b.y - a.y))
}

fn corners(r: Rect) -> [Point; 4] {
    [
        Point::new(r.x, r.y),
        Point::new(r.x + r.w, r.y),
        Point::new(r.x + r.w, r.y + r.h),
        Point::new(r.x, r.y + r.h),
    ]
}

fn area(cmds: &[ed_render::PathCmd]) -> Option<Rect> {
    use ed_render::PathCmd as P;
    around(cmds.iter().flat_map(|c| match *c {
        P::MoveTo(a) | P::LineTo(a) => vec![a],
        P::QuadTo(a, b) => vec![a, b],
        P::CubicTo(a, b, c) => vec![a, b, c],
        P::Close => vec![],
    }))
}

impl Tones {
    /// Whether something lies over the whole slide: its background.
    fn behind(&self, r: Rect) -> bool {
        let p = self.page;
        r.x <= p.x + 1.0
            && r.y <= p.y + 1.0
            && r.x + r.w >= p.x + p.w - 1.0
            && r.y + r.h >= p.y + p.h - 1.0
    }

    fn fill(&mut self, color: Color, place: Option<Rect>) -> Color {
        let back = place.is_some_and(|r| self.behind(r));
        if back {
            // What was under it does not show any more.
            self.filled.clear();
            return with_alpha(0xFF, color);
        }
        let gray = match self.to {
            SlideTones::Pure => 1.0,
            _ => bright(color),
        };
        if let Some(r) = place.filter(|_| alpha(color) > 0.5) {
            self.filled.push((r, gray));
        }
        with_alpha((gray * 255.0).round() as u32, color)
    }

    /// Black on what is light, white on what is dark.
    fn ink(&self, color: Color, at: Point) -> Color {
        let under = self.filled.iter().rev().find(|f| f.0.contains(at));
        let ink = if under.is_some_and(|f| f.1 < 0.5) {
            WHITE
        } else {
            BLACK
        };
        Color(ink.0 & !0xFF | (color.0 & 0xFF))
    }

    fn line(&self, color: Color) -> Color {
        match self.to {
            SlideTones::Pure => with_alpha(0, color),
            _ => with_alpha((bright(color) * 255.0).round() as u32, color),
        }
    }

    /// `map` is from the units of the item to the slide's.
    fn item(&mut self, item: &mut Item, map: &Affine) {
        let on_slide = |r: Rect| around(corners(r).map(|p| map.apply(p)));
        match item {
            Item::Rect { rect, color } => *color = self.fill(*color, on_slide(*rect)),
            Item::Path {
                cmds,
                color,
                stroke: None,
            } => *color = self.fill(*color, area(cmds).and_then(on_slide)),
            Item::Path { color, .. } | Item::Line { color, .. } => *color = self.line(*color),
            Item::Glyphs {
                origin,
                size,
                color,
                ..
            } => {
                // In the letters, above the line they stand on.
                let at = map.apply(Point::new(origin.x + 1.0, origin.y - *size * 0.3));
                *color = self.ink(*color, at);
            }
            Item::Gradient { cmds, gradient } => {
                let place = area(cmds).and_then(on_slide);
                let count = gradient.stops.len().max(1) as f32;
                let mean = gradient.stops.iter().map(|s| bright(s.1)).sum::<f32>() / count;
                let back = place.is_some_and(|r| self.behind(r));
                let pure = self.to == SlideTones::Pure;
                for (_, color) in &mut gradient.stops {
                    *color = match back || pure {
                        true => with_alpha(0xFF, *color),
                        false => self.line(*color),
                    };
                }
                match place {
                    Some(_) if back => self.filled.clear(),
                    Some(r) => self.filled.push((r, if pure { 1.0 } else { mean })),
                    None => {}
                }
            }
            Item::Rotated {
                center,
                degrees,
                flip_h,
                flip_v,
                items,
            } => {
                let map = map.then(&Affine::rotation(*center, *degrees, *flip_h, *flip_v));
                items.iter_mut().for_each(|i| self.item(i, &map));
            }
            Item::Layer(layer) => layer.items.iter_mut().for_each(|i| self.item(i, map)),
            Item::ClippedImage { clip, .. } => {
                let back = on_slide(*clip).is_some_and(|r| self.behind(r));
                if back {
                    self.filled.clear();
                    *item = Item::Rect {
                        rect: self.page,
                        color: WHITE,
                    };
                }
            }
            Item::Image { .. } | Item::Picture { .. } => {}
        }
    }
}

/// Takes the colors out of a slide that is drawn at `page`. The background
/// becomes white and the text black, or white on dark shapes. Pictures are
/// left to who paints them.
pub(super) fn without_colors(items: &mut [Item], page: Rect, to: SlideTones) {
    if to == SlideTones::Color {
        return;
    }
    let mut tones = Tones {
        to,
        page,
        filled: Vec::new(),
    };
    for item in items {
        tones.item(item, &Affine::IDENTITY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slide() -> Vec<Item> {
        let glyphs = |x, y, color| Item::Glyphs {
            origin: Point::new(x, y),
            size: 20.0,
            color: Color(color),
            glyphs: Vec::new(),
        };
        let rect = |x, y, w, h, color| Item::Rect {
            rect: Rect::new(x, y, w, h),
            color: Color(color),
        };
        vec![
            rect(0.0, 0.0, 960.0, 540.0, 0x1F38_64FF),
            glyphs(20.0, 100.0, 0xFFFF_FFFF),
            rect(100.0, 200.0, 200.0, 100.0, 0x0000_80FF),
            glyphs(110.0, 250.0, 0xFFFF_FFFF),
            rect(400.0, 200.0, 200.0, 100.0, 0xFFFF_00FF),
            glyphs(410.0, 250.0, 0xFF00_00FF),
        ]
    }

    fn colors(to: SlideTones) -> Vec<u32> {
        let mut items = slide();
        without_colors(&mut items, Rect::new(0.0, 0.0, 960.0, 540.0), to);
        let color = |i: &Item| match i {
            Item::Rect { color, .. } | Item::Glyphs { color, .. } => color.0,
            _ => 0,
        };
        items.iter().map(color).collect()
    }

    #[test]
    fn text_can_be_read_without_colors() {
        let gray = colors(SlideTones::Gray);
        // White paper with black letters, whatever they were.
        assert_eq!(gray[..2], [0xFFFF_FFFF, 0x0000_00FF]);
        // Navy is 14.6 of 255 bright, yellow 225.9.
        assert_eq!(gray[2..4], [0x0F0F_0FFF, 0xFFFF_FFFF]);
        assert_eq!(gray[4..], [0xE2E2_E2FF, 0x0000_00FF]);
        let pure = colors(SlideTones::Pure);
        assert_eq!(
            pure,
            [
                0xFFFF_FFFF,
                0x0000_00FF,
                0xFFFF_FFFF,
                0x0000_00FF,
                0xFFFF_FFFF,
                0x0000_00FF
            ]
        );
        assert_eq!(colors(SlideTones::Color)[0], 0x1F38_64FF);
    }
}
