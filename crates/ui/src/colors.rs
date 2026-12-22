//! Colours as people choose them: the theme's with their lighter and darker
//! ones, the standard ones, those used last, and any other.

use gpui::{App, Global};

/// The slots of a theme in the order of `Theme::colors` in ed-model.
pub const SLOTS: [&str; 12] = [
    "Text 1",
    "Background 1",
    "Text 2",
    "Background 2",
    "Accent 1",
    "Accent 2",
    "Accent 3",
    "Accent 4",
    "Accent 5",
    "Accent 6",
    "Link",
    "Visited link",
];

/// Slots from left to right as the picker shows them.
pub const SHOWN: [u8; 10] = [1, 0, 3, 2, 4, 5, 6, 7, 8, 9];

pub const STANDARD: [(&str, u32); 10] = [
    ("Dark red", 0xC00000),
    ("Red", 0xFF0000),
    ("Orange", 0xFFC000),
    ("Yellow", 0xFFFF00),
    ("Light green", 0x92D050),
    ("Green", 0x00B050),
    ("Light blue", 0x00B0F0),
    ("Blue", 0x0070C0),
    ("Dark blue", 0x002060),
    ("Purple", 0x7030A0),
];

/// The colours of a new file.
pub const OFFICE: [u32; 12] = [
    0x000000, 0xFFFFFF, 0x44546A, 0xE7E6E6, 0x4472C4, 0xED7D31, 0xA5A5A5, 0xFFC000, 0x5B9BD5,
    0x70AD47, 0x0563C1, 0x954F72,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Paint {
    /// No colour of its own: automatic text, no fill, no line.
    #[default]
    Clear,
    /// A colour of the theme, which changes with it. `tint` is in percent:
    /// 40 is 40% lighter, -25 is 25% darker.
    Theme { slot: u8, tint: i8 },
    /// 0xRRGGBB
    Rgb(u32),
}

impl Paint {
    pub fn rgb(self, theme: &[u32; 12]) -> Option<u32> {
        match self {
            Paint::Clear => None,
            Paint::Theme { slot, tint } => Some(tinted(*theme.get(usize::from(slot))?, tint)),
            Paint::Rgb(c) => Some(c),
        }
    }

    /// Its name for tooltips and screen readers.
    pub fn name(self) -> String {
        match self {
            Paint::Clear => "None".into(),
            Paint::Theme { slot, tint } => {
                let name = SLOTS.get(usize::from(slot)).unwrap_or(&"Theme colour");
                match tint {
                    0 => (*name).into(),
                    1.. => format!("{name}, {tint}% lighter"),
                    _ => format!("{name}, {}% darker", tint.unsigned_abs()),
                }
            }
            Paint::Rgb(c) => STANDARD
                .iter()
                .find(|s| s.1 == c)
                .map_or_else(|| format!("#{c:06X}"), |s| s.0.into()),
        }
    }
}

/// The five steps below a colour of the theme, from the top: dark colours get
/// lighter ones, light colours darker ones, as Office does it.
pub fn tints(color: u32) -> [i8; 5] {
    let (_, _, light) = to_hsl(color);
    match color {
        0x000000 => [50, 35, 25, 15, 5],
        0xFFFFFF => [-5, -15, -25, -35, -50],
        _ if light < 0.2 => [90, 75, 50, 25, 10],
        _ if light > 0.8 => [-10, -25, -50, -75, -90],
        _ => [80, 60, 40, -25, -50],
    }
}

pub fn tinted(color: u32, tint: i8) -> u32 {
    if tint == 0 {
        return color;
    }
    let (h, s, l) = to_hsl(color);
    let by = f32::from(tint.unsigned_abs().min(100)) / 100.;
    let l = if tint > 0 {
        l * (1. - by) + by
    } else {
        l * (1. - by)
    };
    from_hsl(h, s, l)
}

fn parts(color: u32) -> [f32; 3] {
    [16, 8, 0].map(|shift| ((color >> shift) & 255) as f32 / 255.)
}

fn joined(parts: [f32; 3]) -> u32 {
    parts
        .iter()
        .fold(0, |c, p| c << 8 | (p.clamp(0., 1.) * 255.).round() as u32)
}

/// Hue, saturation and lightness, all from 0 to 1.
pub fn to_hsl(color: u32) -> (f32, f32, f32) {
    let (h, max, min) = hue(color);
    let l = (max + min) / 2.;
    let s = if max == min {
        0.
    } else {
        (max - min) / (1. - (2. * l - 1.).abs())
    };
    (h, s, l)
}

pub fn from_hsl(h: f32, s: f32, l: f32) -> u32 {
    let c = (1. - (2. * l - 1.).abs()) * s;
    let base = l - c / 2.;
    joined(pure(h).map(|p| base + c * p))
}

/// Hue, saturation and value: what the square of the picker shows.
pub fn to_hsv(color: u32) -> (f32, f32, f32) {
    let (h, max, min) = hue(color);
    (h, if max == 0. { 0. } else { (max - min) / max }, max)
}

pub fn from_hsv(h: f32, s: f32, v: f32) -> u32 {
    joined(pure(h).map(|p| v * (1. - s + s * p)))
}

/// The hue with the largest and the smallest part.
fn hue(color: u32) -> (f32, f32, f32) {
    let [r, g, b] = parts(color);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    let h = if d == 0. {
        0.
    } else if max == r {
        ((g - b) / d).rem_euclid(6.)
    } else if max == g {
        (b - r) / d + 2.
    } else {
        (r - g) / d + 4.
    };
    (h / 6., max, min)
}

/// The full colour of a hue.
fn pure(h: f32) -> [f32; 3] {
    let h = h.rem_euclid(1.) * 6.;
    [
        (h - 3.).abs() - 1.,
        2. - (h - 2.).abs(),
        2. - (h - 4.).abs(),
    ]
    .map(|p| p.clamp(0., 1.))
}

/// Reads "#1A2B3C", "1a2b3c", "#abc" or "26, 43, 60".
pub fn read(text: &str) -> Option<u32> {
    let text = text.trim();
    let parts: Vec<_> = text
        .split([',', ' ', ';'])
        .filter(|p| !p.is_empty())
        .collect();
    if parts.len() == 3 {
        return parts
            .iter()
            .try_fold(0, |c, p| Some(c << 8 | u32::from(p.parse::<u8>().ok()?)));
    }
    let hex = text.strip_prefix('#').unwrap_or(text);
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let c = u32::from_str_radix(hex, 16).ok()?;
    match hex.len() {
        6 => Some(c),
        3 => Some((c >> 8) * 0x110000 + (c >> 4 & 15) * 0x1100 + (c & 15) * 0x11),
        _ => None,
    }
}

/// Colours used last, the newest first. The app keeps them in its settings.
#[derive(Clone, Default, PartialEq)]
pub struct Recent(pub Vec<u32>);

impl Global for Recent {}

pub fn recent(cx: &App) -> &[u32] {
    cx.try_global::<Recent>().map_or(&[], |r| &r.0)
}

/// Remembers a colour that is not one of the theme or the standard ones.
pub fn used(paint: Paint, cx: &mut App) {
    let Paint::Rgb(color) = paint else { return };
    if STANDARD.iter().any(|s| s.1 == color) || recent(cx).first() == Some(&color) {
        return;
    }
    let list = &mut cx.default_global::<Recent>().0;
    list.retain(|c| *c != color);
    list.insert(0, color);
    list.truncate(10);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tints_are_those_of_office() {
        // Accent 1 of the Office theme, as PowerPoint names and paints them.
        let near = |a: u32, b: u32| {
            let (a, b) = (parts(a), parts(b));
            (0..3).all(|i| (a[i] - b[i]).abs() < 1.6 / 255.)
        };
        for (tint, want) in [
            (80, 0xDAE3F3),
            (60, 0xB4C7E7),
            (40, 0x8FAADC),
            (-25, 0x2F5597),
            (-50, 0x203864),
        ] {
            let got = tinted(0x4472C4, tint);
            assert!(near(got, want), "{tint}: {got:06X}, not {want:06X}");
        }
        assert_eq!(tinted(0, 50), 0x808080);
        assert!(near(tinted(0xFFFFFF, -15), 0xD9D9D9));
        assert_eq!(tints(0x4472C4), [80, 60, 40, -25, -50]);
        assert_eq!(tints(0xE7E6E6), [-10, -25, -50, -75, -90]);
    }

    #[test]
    fn colours_come_back_from_both_ways_of_counting() {
        for c in [
            0x000000, 0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0x4472C4, 0xED7D31, 0x808080,
            0x123456, 0xFF00FE,
        ] {
            let (h, s, l) = to_hsl(c);
            assert_eq!(from_hsl(h, s, l), c, "{c:06X}");
            let (h, s, v) = to_hsv(c);
            assert_eq!(from_hsv(h, s, v), c, "{c:06X}");
        }
        assert_eq!(to_hsv(0x00FF00), (1. / 3., 1., 1.));
    }

    #[test]
    fn colours_are_read_as_people_write_them() {
        assert_eq!(read("#1a2B3c"), Some(0x1A2B3C));
        assert_eq!(read("abc"), Some(0xAABBCC));
        assert_eq!(read(" 26, 43 ,60"), Some(0x1A2B3C));
        assert_eq!(read("255 0 0"), Some(0xFF0000));
        for wrong in ["", "#12", "red", "256,0,0", "1,2", "#1234567", "+12345"] {
            assert_eq!(read(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn names_say_what_a_colour_is() {
        let tint = |tint| Paint::Theme { slot: 4, tint }.name();
        assert_eq!(tint(0), "Accent 1");
        assert_eq!(tint(40), "Accent 1, 40% lighter");
        assert_eq!(tint(-25), "Accent 1, 25% darker");
        assert_eq!(Paint::Rgb(0xC00000).name(), "Dark red");
        assert_eq!(Paint::Rgb(0x010203).name(), "#010203");
    }
}
