//! The document theme: the colours and fonts that styles refer to.

use super::*;
use crate::slides::ColorChange;

/// Fonts of one theme font group: Latin, East Asian, complex script, and
/// per-script choices such as `Deva`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct ThemeFonts {
    pub latin: String,
    pub east_asia: String,
    pub cs: String,
    pub scripts: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Theme {
    pub name: String,
    /// dk1, lt1, dk2, lt2, accent1-6, hlink, folHlink as 0xRRGGBB.
    pub colors: [u32; 12],
    pub major: ThemeFonts,
    pub minor: ThemeFonts,
    /// The names of the set of colours and the set of fonts.
    pub color_name: String,
    pub font_name: String,
    pub effects: Effects,
}

impl ThemeFonts {
    /// The face for complex scripts: Word's themes name one per script.
    fn complex(&self) -> &str {
        match (self.cs.as_str(), self.scripts.get("Deva")) {
            ("", Some(face)) => face,
            (cs, _) => cs,
        }
    }
}

impl Default for Theme {
    /// The Office 2013-2022 theme, with Carlito-compatible Calibri fonts.
    fn default() -> Self {
        let fonts = |latin: &str| ThemeFonts {
            latin: latin.into(),
            ..ThemeFonts::default()
        };
        Theme {
            name: "Office Theme".into(),
            effects: Effects::default(),
            colors: [
                0x000000, 0xFFFFFF, 0x44546A, 0xE7E6E6, 0x4472C4, 0xED7D31, 0xA5A5A5, 0xFFC000,
                0x5B9BD5, 0x70AD47, 0x0563C1, 0x954F72,
            ],
            major: fonts("Calibri Light"),
            minor: fonts("Calibri"),
            color_name: "Office".into(),
            font_name: "Office".into(),
        }
    }
}

impl Theme {
    /// The face a theme font stands for.
    pub fn font(&self, t: ThemeFont) -> &str {
        use ThemeFont::*;
        match t {
            MajorAscii | MajorHAnsi => &self.major.latin,
            MajorEastAsia => &self.major.east_asia,
            MajorBidi => self.major.complex(),
            MinorAscii | MinorHAnsi => &self.minor.latin,
            MinorEastAsia => &self.minor.east_asia,
            MinorBidi => self.minor.complex(),
        }
    }

    /// 0xRRGGBB of a colour; automatic is black. Tint and shade change the
    /// luminance in HSL, as Word and PowerPoint do.
    pub fn color_rgb(&self, c: &Color) -> u32 {
        match *c {
            Color::Auto => 0,
            Color::Rgb(v) => v,
            Color::Theme { color, tint, shade } => {
                let base = self.colors[color.slot()];
                if tint.is_none() && shade.is_none() {
                    return base;
                }
                let (h, s, mut l) = to_hsl(base);
                if let Some(v) = shade {
                    l *= f64::from(v) / 255.0;
                }
                if let Some(v) = tint {
                    let t = f64::from(v) / 255.0;
                    l = l * t + (1.0 - t);
                }
                from_hsl(h, s, l.clamp(0.0, 1.0))
            }
            Color::Mixed { color, white, left } => {
                let change = match white {
                    true => ColorChange::Tint(left),
                    false => ColorChange::Shade(left),
                };
                change.of(self.colors[color.slot()])
            }
        }
    }
}

/// Sets of colours by the names Word gives them, for a menu.
pub const COLOR_SETS: [(&str, [u32; 12]); 13] = [
    (
        "Office",
        [
            0x000000, 0xFFFFFF, 0x44546A, 0xE7E6E6, 0x4472C4, 0xED7D31, 0xA5A5A5, 0xFFC000,
            0x5B9BD5, 0x70AD47, 0x0563C1, 0x954F72,
        ],
    ),
    (
        "Office 2007 - 2010",
        [
            0x000000, 0xFFFFFF, 0x1F497D, 0xEEECE1, 0x4F81BD, 0xC0504D, 0x9BBB59, 0x8064A2,
            0x4BACC6, 0xF79646, 0x0000FF, 0x800080,
        ],
    ),
    (
        "Grayscale",
        [
            0x000000, 0xFFFFFF, 0x000000, 0xF8F8F8, 0xDDDDDD, 0xB2B2B2, 0x969696, 0x808080,
            0x5F5F5F, 0x4D4D4D, 0x5F5F5F, 0x919191,
        ],
    ),
    (
        "Blue Warm",
        [
            0x000000, 0xFFFFFF, 0x242852, 0xACCBF9, 0x4A66AC, 0x629DD1, 0x297FD5, 0x7F8FA9,
            0x5AA2AE, 0x9D90A0, 0x9454C3, 0x3EBBF0,
        ],
    ),
    (
        "Blue",
        [
            0x000000, 0xFFFFFF, 0x17406D, 0xDBEFF9, 0x0F6FC6, 0x009DD9, 0x0BD0D9, 0x10CF9B,
            0x7CCA62, 0xA5C249, 0xF49100, 0x85DFD0,
        ],
    ),
    (
        "Blue Green",
        [
            0x000000, 0xFFFFFF, 0x373545, 0xCEDBE6, 0x3494BA, 0x58B6C0, 0x75BDA7, 0x7A8C8E,
            0x84ACB6, 0x2683C6, 0x6B9F25, 0x9F6715,
        ],
    ),
    (
        "Green",
        [
            0x000000, 0xFFFFFF, 0x455F51, 0xE3DED1, 0x549E39, 0x8AB833, 0xC0CF3A, 0x029676,
            0x4AB5C4, 0x0989B1, 0x6B9F25, 0xBA6906,
        ],
    ),
    (
        "Yellow",
        [
            0x000000, 0xFFFFFF, 0x39302A, 0xE5DEDB, 0xFFCA08, 0xF8931D, 0xCE8D3E, 0xEC7016,
            0xE64823, 0x9C6A6A, 0x2998E3, 0x7F723D,
        ],
    ),
    (
        "Orange",
        [
            0x000000, 0xFFFFFF, 0x637052, 0xCCDDEA, 0xE48312, 0xBD582C, 0x865640, 0x9B8357,
            0xC2BC80, 0x94A088, 0x2998E3, 0x8C8C8C,
        ],
    ),
    (
        "Orange Red",
        [
            0x000000, 0xFFFFFF, 0x696464, 0xE9E5DC, 0xD34817, 0x9B2D1F, 0xA28E6A, 0x956251,
            0x918485, 0x855D5D, 0xCC9900, 0x96A9A9,
        ],
    ),
    (
        "Red",
        [
            0x000000, 0xFFFFFF, 0x323232, 0xE5C243, 0xA5300F, 0xD55816, 0xE19825, 0xB19C7D,
            0x7F5F52, 0xB27D49, 0x6B9F25, 0xB26B02,
        ],
    ),
    (
        "Red Violet",
        [
            0x000000, 0xFFFFFF, 0x454551, 0xD8D9DC, 0xE32D91, 0xC830CC, 0x4EA6DC, 0x4775E7,
            0x8971E1, 0xD54773, 0x6B9F25, 0x8C8C8C,
        ],
    ),
    (
        "Violet",
        [
            0x000000, 0xFFFFFF, 0x373545, 0xDCD8DC, 0xAD84C6, 0x8784C7, 0x5D739A, 0x6997AF,
            0x84ACB6, 0x6F8183, 0x69A020, 0x8C8C8C,
        ],
    ),
];

/// Sets of fonts, for headings and for text, by Word's names.
pub const FONT_SETS: [(&str, &str, &str); 9] = [
    ("Office", "Calibri Light", "Calibri"),
    ("Office 2007 - 2010", "Cambria", "Calibri"),
    ("Calibri", "Calibri", "Calibri"),
    ("Arial", "Arial", "Arial"),
    ("Cambria", "Cambria", "Cambria"),
    ("Georgia", "Georgia", "Georgia"),
    ("Times New Roman-Arial", "Times New Roman", "Arial"),
    ("Arial-Times New Roman", "Arial", "Times New Roman"),
    ("Trebuchet MS", "Trebuchet MS", "Trebuchet MS"),
];

impl Theme {
    /// This theme with one of the [`COLOR_SETS`].
    pub fn with_colors(&self, name: &str, colors: [u32; 12]) -> Theme {
        Theme {
            colors,
            color_name: name.into(),
            ..self.clone()
        }
    }

    /// This theme with one of the [`FONT_SETS`] for Latin text. The fonts
    /// for Devanagari and other scripts stay.
    pub fn with_fonts(&self, name: &str, headings: &str, text: &str) -> Theme {
        let mut new = self.clone();
        new.major.latin = headings.into();
        new.minor.latin = text.into();
        new.font_name = name.into();
        new
    }
}

/// Hue in degrees, saturation and lightness in 0..=1.
pub(crate) fn to_hsl(rgb: u32) -> (f64, f64, f64) {
    hsl_of(channels(rgb))
}

/// Red, green and blue in 0..=1.
pub(crate) fn channels(rgb: u32) -> [f64; 3] {
    [16, 8, 0].map(|shift| f64::from((rgb >> shift) & 0xFF) / 255.0)
}

pub(crate) fn hsl_of([r, g, b]: [f64; 3]) -> (f64, f64, f64) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let d = max - min;
    if d == 0.0 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    (h, s, l)
}

fn from_hsl(h: f64, s: f64, l: f64) -> u32 {
    from_hsl_with(h, s, l, false)
}

/// RGB from HSL; Word truncates each channel, PowerPoint rounds.
pub(crate) fn from_hsl_with(h: f64, s: f64, l: f64, round: bool) -> u32 {
    let [r, g, b] = rgb_of(h, s, l);
    let byte = |v: f64| {
        let v = v * 255.0;
        let v = if round { v.round() } else { (v + 1e-6).floor() };
        v.clamp(0.0, 255.0) as u32
    };
    (byte(r) << 16) | (byte(g) << 8) | byte(b)
}

/// Red, green and blue in 0..=1 from HSL.
pub(crate) fn rgb_of(h: f64, s: f64, l: f64) -> [f64; 3] {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [r + m, g + m, b + m]
}
