//! Colours that come from a document, shown on the app's own ground.

use gpui::Rgba;

use crate::theme::rgb;

/// What small text needs, after WCAG 2.2.
const LEAST: f32 = 4.5;

/// The colour of a document's text for a card or list of the app: as it is,
/// or as much lighter or darker as it takes to be read on `ground`.
pub fn readable(color: u32, ground: u32) -> Rgba {
    readable_on(rgb(color), rgb(ground))
}

fn readable_on(color: Rgba, ground: Rgba) -> Rgba {
    let to = match luminance(ground) < 0.18 {
        true => 1.0,
        false => 0.0,
    };
    let mixed = |k: u8| {
        let part = |c: f32| c + (to - c) * f32::from(k) / 20.0;
        Rgba {
            r: part(color.r),
            g: part(color.g),
            b: part(color.b),
            a: color.a,
        }
    };
    let good = |c: &Rgba| contrast(*c, ground) >= LEAST;
    (0..20).map(mixed).find(good).unwrap_or_else(|| mixed(20))
}

fn luminance(c: Rgba) -> f32 {
    let part = |v: f32| match v <= 0.04045 {
        true => v / 12.92,
        false => ((v + 0.055) / 1.055).powf(2.4),
    };
    0.2126 * part(c.r) + 0.7152 * part(c.g) + 0.0722 * part(c.b)
}

fn contrast(a: Rgba, b: Rgba) -> f32 {
    let (a, b) = (luminance(a) + 0.05, luminance(b) + 0.05);
    a.max(b) / a.min(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contrast_is_that_of_wcag() {
        let of = |a, b| contrast(gpui::rgb(a), gpui::rgb(b));
        assert!((of(0x000000, 0xffffff) - 21.0).abs() < 0.01);
        assert!((of(0x777777, 0xffffff) - 4.48).abs() < 0.01);
    }

    #[test]
    fn headings_can_be_read_on_a_dark_card() {
        let (dark, white) = (gpui::rgb(0x292929), gpui::rgb(0xffffff));
        // The colours of Heading 1 and 3, black, and a yellow on white.
        for (color, ground) in [
            (0x2f5496, dark),
            (0x1f3763, dark),
            (0x000000, dark),
            (0xffff00, white),
        ] {
            let color = gpui::rgb(color);
            assert!(contrast(color, ground) < LEAST);
            assert!(contrast(readable_on(color, ground), ground) >= LEAST);
        }
        // Blue stays blue.
        let blue = readable_on(gpui::rgb(0x1f3763), dark);
        assert!(blue.b > blue.g && blue.g > blue.r);
        // What can be read is not touched.
        let blue = gpui::rgb(0x2f5496);
        assert_eq!(readable_on(blue, white), blue);
    }
}
