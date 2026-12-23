//! The size of the slides, and lighter and darker variants of a theme.

use ed_model::slides::{SlideError, SlideId, SlideSize};
use ed_text::Shaper;

use crate::editor::SlideEditor;
use crate::looks::COLOR_THEMES;

/// Dark 1, light 1, dark 2, light 2, accents 1 to 6, link, followed link.
pub type Colors = [u32; 12];

pub const VARIANTS: usize = 4;

fn light(c: u32) -> u32 {
    let part = |shift: u32| (c >> shift) & 255;
    299 * part(16) + 587 * part(8) + 114 * part(0)
}

/// A color between two, `share` of the way to the second.
fn between(a: u32, b: u32, share: f32) -> u32 {
    let part = |shift: u32| {
        let of = |c: u32| ((c >> shift) & 255) as f32;
        ((of(a) + (of(b) - of(a)) * share).round() as u32) << shift
    };
    part(16) | part(8) | part(0)
}

/// The same accents on white, on a light tint, on the theme's dark color
/// and on near black.
pub fn variants(c: &Colors) -> [Colors; VARIANTS] {
    // A template brings its own.
    let own = crate::template::ours::sets_with(c);
    if let Some(own) = own.and_then(|s| <[Colors; VARIANTS]>::try_from(s).ok()) {
        return own;
    }
    // A built-in theme's own numbers, so that a variant leads back to it.
    let own = COLOR_THEMES.iter().find(|t| t.1[4..10] == c[4..10]);
    let c = own.map_or(c, |t| &t.1);
    let sorted = |a: u32, b: u32| if light(a) < light(b) { (a, b) } else { (b, a) };
    let ((dark, pale), (dark2, pale2)) = (sorted(c[0], c[1]), sorted(c[2], c[3]));
    let with = |text: u32, back: u32, text2: u32, back2: u32| {
        let mut v = *c;
        v[..4].copy_from_slice(&[text, back, text2, back2]);
        // Links that can be read on it.
        let far = if light(back) < 128_000 {
            0xFFFFFF
        } else {
            0x000000
        };
        for link in &mut v[10..12] {
            if light(*link).abs_diff(light(back)) < 90_000 {
                *link = between(*link, far, 0.55);
            }
        }
        v
    };
    let deep = between(dark2, 0x000000, 0.35);
    let black = between(dark, 0x101010, 0.6);
    let mut all = [
        with(dark, 0xFFFFFF, dark2, pale2),
        with(dark, between(pale2, c[4], 0.06), dark2, 0xFFFFFF),
        with(0xFFFFFF, deep, pale2, between(deep, 0xFFFFFF, 0.12)),
        with(pale, black, pale2, between(black, 0xFFFFFF, 0.14)),
    ];
    // The theme as it is made comes first, light or dark.
    if light(c[1]) < 128_000 {
        all.rotate_right(1);
        all[0] = *c;
    }
    all
}

impl<S: Shaper> SlideEditor<S> {
    /// The variants of the current slide's theme.
    pub fn variants(&self) -> Option<[Colors; VARIANTS]> {
        let slide = self.deck.view.slide.unwrap_or(SlideId(0));
        let now = &self.deck.pres.colors(slide)?.0.colors;
        // They stay where they are when one of them is chosen.
        let same = self.variants_of.as_ref().map(variants);
        let same = same.filter(|all| all.contains(now));
        Some(same.unwrap_or_else(|| variants(now)))
    }

    pub fn set_variant(&mut self, index: usize) -> Result<(), SlideError> {
        let Some(colors) = self.variants().and_then(|v| v.get(index).copied()) else {
            return Ok(());
        };
        let slide = self.deck.view.slide.unwrap_or(SlideId(0));
        let now = self.deck.pres.colors(slide).map(|t| t.0.colors);
        let same = self.variants_of.as_ref().map(variants);
        if !same.is_some_and(|all| now.is_some_and(|n| all.contains(&n))) {
            self.variants_of = now;
        }
        self.change_theme("Variant", |t| t.colors = colors)
    }

    /// Another size for every slide; see
    /// [`ed_model::slides::Presentation::resize_op`].
    pub fn set_slide_size(&mut self, size: SlideSize, fill: bool) -> Result<(), SlideError> {
        if size == self.deck.pres.size {
            return Ok(());
        }
        let op = self.deck.pres.resize_op(size, fill)?;
        self.change("Slide size", vec![op])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How well letters stand out, by the web's rule.
    fn contrast(a: u32, b: u32) -> f64 {
        let of = |c: u32| {
            let part = |shift: u32| {
                let v = f64::from((c >> shift) & 255) / 255.0;
                if v <= 0.03928 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0) + 0.05
        };
        let (a, b) = (of(a), of(b));
        a.max(b) / a.min(b)
    }

    #[test]
    fn every_variant_can_be_read() {
        for (name, colors) in COLOR_THEMES {
            let all = variants(&colors);
            for (i, v) in all.iter().enumerate() {
                assert!(contrast(v[0], v[1]) >= 7.0, "{name} {i} text");
                assert!(contrast(v[2], v[1]) >= 4.5, "{name} {i} second text");
                assert!(contrast(v[10], v[1]) >= 3.0, "{name} {i} link");
                assert_eq!(v[4..10], colors[4..10]);
                // Any variant offers the same ones again.
                assert_eq!(variants(v), all, "{name} {i}");
                assert_eq!(all.iter().filter(|x| *x == v).count(), 1);
            }
        }
    }

    #[test]
    fn a_built_in_theme_is_its_own_first_variant() {
        for (name, colors) in COLOR_THEMES {
            assert_eq!(variants(&colors)[0], colors, "{name}");
        }
    }
}
