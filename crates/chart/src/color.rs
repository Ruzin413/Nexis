//! Colours as charts store them: a base, often from the theme, and changes
//! to it.

use ed_render::Color;

/// The document's theme colours, as 0xRRGGBBAA. Defaults to Office's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Theme {
    pub dark1: Color,
    pub light1: Color,
    pub dark2: Color,
    pub light2: Color,
    pub accents: [Color; 6],
    pub link: Color,
    pub followed_link: Color,
}

impl Default for Theme {
    fn default() -> Self {
        Theme {
            dark1: Color(0x000000FF),
            light1: Color(0xFFFFFFFF),
            dark2: Color(0x44546AFF),
            light2: Color(0xE7E6E6FF),
            accents: [
                Color(0x4472C4FF),
                Color(0xED7D31FF),
                Color(0xA5A5A5FF),
                Color(0xFFC000FF),
                Color(0x5B9BD5FF),
                Color(0x70AD47FF),
            ],
            link: Color(0x0563C1FF),
            followed_link: Color(0x954F72FF),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeSlot {
    Dark1,
    Light1,
    Dark2,
    Light2,
    /// 0 to 5.
    Accent(u8),
    Link,
    FollowedLink,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BaseColor {
    /// 0xRRGGBBAA
    Fixed(Color),
    Theme(ThemeSlot),
}

/// A change to a colour; 1.0 is 100%.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ColorMod {
    LumMod(f32),
    LumOff(f32),
    SatMod(f32),
    Tint(f32),
    Shade(f32),
    Alpha(f32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChartColor {
    pub base: BaseColor,
    pub mods: Vec<ColorMod>,
}

impl ChartColor {
    pub fn fixed(rgba: u32) -> Self {
        ChartColor {
            base: BaseColor::Fixed(Color(rgba)),
            mods: Vec::new(),
        }
    }

    pub fn theme(slot: ThemeSlot) -> Self {
        ChartColor {
            base: BaseColor::Theme(slot),
            mods: Vec::new(),
        }
    }

    pub fn resolve(&self, theme: &Theme) -> Color {
        let base = match self.base {
            BaseColor::Fixed(c) => c,
            BaseColor::Theme(slot) => match slot {
                ThemeSlot::Dark1 => theme.dark1,
                ThemeSlot::Light1 => theme.light1,
                ThemeSlot::Dark2 => theme.dark2,
                ThemeSlot::Light2 => theme.light2,
                ThemeSlot::Accent(i) => theme.accents[i as usize % 6],
                ThemeSlot::Link => theme.link,
                ThemeSlot::FollowedLink => theme.followed_link,
            },
        };
        apply(base, &self.mods)
    }
}

/// Office's colour for the series (or pie slice) with this index: the six
/// accents, then darker and lighter turns of them.
pub fn default_color(index: usize) -> ChartColor {
    use ColorMod::{LumMod, LumOff};
    let mods = match index / 6 % 9 {
        0 => vec![],
        1 => vec![LumMod(0.6)],
        2 => vec![LumMod(0.8), LumOff(0.2)],
        3 => vec![LumMod(0.8)],
        4 => vec![LumMod(0.6), LumOff(0.4)],
        5 => vec![LumMod(0.5)],
        6 => vec![LumMod(0.7), LumOff(0.3)],
        7 => vec![LumMod(0.7)],
        _ => vec![LumMod(0.5), LumOff(0.5)],
    };
    ChartColor {
        base: BaseColor::Theme(ThemeSlot::Accent((index % 6) as u8)),
        mods,
    }
}

fn apply(c: Color, mods: &[ColorMod]) -> Color {
    let [r, g, b, a] = c.0.to_be_bytes();
    let mut rgb = [r, g, b].map(|v| v as f32 / 255.0);
    let mut alpha = a as f32 / 255.0;
    for m in mods {
        match *m {
            ColorMod::LumMod(v) => rgb = hsl(rgb, |_, _, l| *l *= v),
            ColorMod::LumOff(v) => rgb = hsl(rgb, |_, _, l| *l += v),
            ColorMod::SatMod(v) => rgb = hsl(rgb, |_, s, _| *s *= v),
            // Tint and shade mix with white and black in linear light.
            ColorMod::Tint(v) => rgb = rgb.map(|c| encode(decode(c) * v + 1.0 - v)),
            ColorMod::Shade(v) => rgb = rgb.map(|c| encode(decode(c) * v)),
            ColorMod::Alpha(v) => alpha *= v,
        }
    }
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color(u32::from_be_bytes([
        byte(rgb[0]),
        byte(rgb[1]),
        byte(rgb[2]),
        byte(alpha),
    ]))
}

fn decode(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn encode(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

fn hsl([r, g, b]: [f32; 3], change: impl Fn(&mut f32, &mut f32, &mut f32)) -> [f32; 3] {
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    let mut l = (max + min) / 2.0;
    let (mut h, mut s) = (0.0, 0.0);
    if d > 0.0 {
        s = d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-6);
        h = if max == r {
            ((g - b) / d).rem_euclid(6.0)
        } else if max == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        };
    }
    change(&mut h, &mut s, &mut l);
    (s, l) = (s.clamp(0.0, 1.0), l.clamp(0.0, 1.0));
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [r + m, g + m, b + m]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn accent1(mods: Vec<ColorMod>) -> u32 {
        ChartColor {
            base: BaseColor::Theme(ThemeSlot::Accent(0)),
            mods,
        }
        .resolve(&Theme::default())
        .0
    }

    fn near(a: u32, b: u32) -> bool {
        a.to_be_bytes()
            .iter()
            .zip(b.to_be_bytes())
            .all(|(x, y)| x.abs_diff(y) <= 1)
    }

    #[test]
    fn theme_variants_match_the_office_palette() {
        use ColorMod::*;
        // Names and values from Office's colour picker for 4472C4.
        assert_eq!(accent1(vec![]), 0x4472C4FF);
        assert!(near(accent1(vec![LumMod(0.75)]), 0x2F5597FF)); // darker 25%
        assert!(near(accent1(vec![LumMod(0.4), LumOff(0.6)]), 0xB4C7E7FF)); // lighter 60%
        // Text 1, lighter 35%: the grey of chart text.
        let grey = ChartColor {
            base: BaseColor::Theme(ThemeSlot::Dark1),
            mods: vec![LumMod(0.65), LumOff(0.35)],
        };
        assert!(near(grey.resolve(&Theme::default()).0, 0x595959FF));
    }
}
