//! Dark pages: what the Word page shows, with light and dark swapped.
//! Only the picture on the screen changes, never the document.

use std::sync::atomic::{AtomicBool, Ordering};

use ed_render::{Color, DisplayList, Item};

static PAGES: AtomicBool = AtomicBool::new(false);

pub fn pages() -> bool {
    PAGES.load(Ordering::Relaxed)
}

/// True if this changes what is shown.
pub fn set_pages(dark: bool) -> bool {
    PAGES.swap(dark, Ordering::Relaxed) != dark
}

/// What white and black become, as parts of full brightness.
const PAPER: f32 = 30.0 / 255.0;
const INK: f32 = 232.0 / 255.0;

/// Swaps light and dark in everything but the pictures.
pub fn darken(list: &mut DisplayList) {
    list.items.iter_mut().for_each(item);
}

fn item(item: &mut Item) {
    match item {
        Item::Rect { color, .. }
        | Item::Line { color, .. }
        | Item::Glyphs { color, .. }
        | Item::Path { color, .. } => *color = swap(*color),
        Item::Gradient { gradient, .. } => {
            for (_, color) in &mut gradient.stops {
                *color = swap(*color);
            }
        }
        Item::Rotated { items, .. } => items.iter_mut().for_each(self::item),
        Item::Layer(layer) => layer.items.iter_mut().for_each(self::item),
        Item::Image { .. } | Item::ClippedImage { .. } | Item::Picture { .. } => {}
    }
}

/// The colour as bright as it was dark, with its hue. How far apart two
/// colours are in brightness stays the same, so that text on a highlight
/// can be read as before.
fn swap(color: Color) -> Color {
    let [r, g, b, alpha] = color.0.to_be_bytes();
    let rgb = [r, g, b].map(|v| f32::from(v) / 255.0);
    let bright = 0.299 * rgb[0] + 0.587 * rgb[1] + 0.114 * rgb[2];
    let wanted = INK - bright * (INK - PAPER);
    // As colourful as fits between black and white at that brightness.
    let keep = rgb.iter().fold(1.0_f32, |keep, v| {
        let off = v - bright;
        let room = if off > 0.0 { 1.0 - wanted } else { wanted };
        if off.abs() > 1e-6 {
            keep.min(room / off.abs())
        } else {
            keep
        }
    });
    let [r, g, b] = rgb.map(|v| {
        ((wanted + (v - bright) * keep) * 255.0)
            .round()
            .clamp(0.0, 255.0) as u8
    });
    Color(u32::from_be_bytes([r, g, b, alpha]))
}

#[cfg(test)]
mod tests {
    use ed_render::{Point, Rect};

    use super::*;

    #[test]
    fn paper_turns_dark_and_ink_light() {
        assert_eq!(swap(Color(0xffffffff)), Color(0x1e1e1eff));
        assert_eq!(swap(Color(0x000000ff)), Color(0xe8e8e8ff));
        // How see-through it is stays.
        assert_eq!(swap(Color(0x00000040)), Color(0xe8e8e840));
        // A yellow highlight turns to a dark yellow, blue text to light blue.
        let [r, g, b, _] = swap(Color(0xffff00ff)).0.to_be_bytes();
        assert!(r == g && b < 10 && r < 90, "{r} {g} {b}");
        let [r, g, b, _] = swap(Color(0x0000ffff)).0.to_be_bytes();
        assert!(r == g && b == 255 && r > 180, "{r} {g} {b}");
    }

    #[test]
    fn everything_but_pictures_changes() {
        let rect = Rect::new(0.0, 0.0, 9.0, 9.0);
        let white = Item::Rect {
            rect,
            color: Color(0xffffffff),
        };
        let picture = Item::Image {
            rect,
            media: "a.png".into(),
        };
        let mut list = DisplayList {
            items: vec![
                picture.clone(),
                Item::Rotated {
                    center: Point::new(0.0, 0.0),
                    degrees: 10.0,
                    flip_h: false,
                    flip_v: false,
                    items: vec![white],
                },
            ],
        };
        darken(&mut list);
        assert_eq!(list.items[0], picture);
        let Item::Rotated { items, .. } = &list.items[1] else {
            panic!("still turned");
        };
        assert!(matches!(
            items[0],
            Item::Rect {
                color: Color(0x1e1e1eff),
                ..
            }
        ));
    }

    #[test]
    fn text_stays_as_readable_as_it_was() {
        let bright = |c: Color| {
            let [r, g, b, _] = c.0.to_be_bytes().map(f32::from);
            0.299 * r + 0.587 * g + 0.114 * b
        };
        let steps = [0u32, 1, 60, 127, 200, 254, 255];
        for r in steps {
            for g in steps {
                for b in steps {
                    let color = Color(r << 24 | g << 16 | b << 8 | 0xff);
                    // From 232 for black down to 30 for white.
                    let expected = 232.0 - bright(color) * 202.0 / 255.0;
                    let got = bright(swap(color));
                    assert!((got - expected).abs() <= 0.6, "{r} {g} {b}: {got}");
                }
            }
        }
    }
}
