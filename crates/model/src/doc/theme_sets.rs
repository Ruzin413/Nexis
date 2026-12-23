//! Whole themes and sets of effects.

use super::*;
use crate::slides::{Shadow, ThemeFill};

/// How the shapes look that follow the theme.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Effects {
    pub name: String,
    /// How thick a thin, a usual and a thick line is.
    pub lines: [Emu; 3],
    /// Below a shape that is plain, lifted a little, and lifted more.
    pub shadows: [Option<Shadow>; 3],
    /// A subtle, a moderate and an intense fill; none are plain ones.
    pub fills: Vec<ThemeFill>,
}

impl Default for Effects {
    /// Those of Office 2013 - 2022.
    fn default() -> Self {
        effects(0)
    }
}

/// Blur, distance, direction in degrees, and opacity in percent.
type Cast = Option<(Emu, Emu, i32, u32)>;

const NONE: Cast = None;

pub const EFFECT_SETS: [(&str, [Emu; 3], [Cast; 3]); 8] = [
    (
        "Office",
        [6350, 12_700, 19_050],
        [NONE, NONE, Some((57_150, 19_050, 90, 63))],
    ),
    (
        "Office 2007 - 2010",
        [9525, 25_400, 38_100],
        [
            Some((40_000, 20_000, 90, 38)),
            Some((40_000, 23_000, 90, 35)),
            Some((40_000, 23_000, 90, 35)),
        ],
    ),
    ("Flat", [6350, 12_700, 19_050], [NONE; 3]),
    ("Fine Lines", [3175, 6350, 9525], [NONE; 3]),
    ("Bold Lines", [19_050, 38_100, 57_150], [NONE; 3]),
    (
        "Soft Shadows",
        [6350, 9525, 12_700],
        [
            Some((63_500, 12_700, 90, 25)),
            Some((127_000, 38_100, 90, 30)),
            Some((190_500, 63_500, 90, 35)),
        ],
    ),
    (
        "Hard Shadows",
        [12_700, 19_050, 28_575],
        [
            Some((0, 25_400, 45, 40)),
            Some((0, 50_800, 45, 45)),
            Some((0, 76_200, 45, 50)),
        ],
    ),
    (
        "Shadows Above",
        [9525, 12_700, 25_400],
        [
            Some((38_100, 19_050, 270, 35)),
            Some((50_800, 38_100, 270, 40)),
            Some((76_200, 50_800, 270, 45)),
        ],
    ),
];

/// One of the [`EFFECT_SETS`]; the first if there is no such place.
pub fn effects(i: usize) -> Effects {
    let (name, lines, shadows) = EFFECT_SETS.get(i).unwrap_or(&EFFECT_SETS[0]);
    Effects {
        name: (*name).into(),
        lines: *lines,
        shadows: shadows.map(|s| {
            let (blur, distance, degrees, percent) = s?;
            Some(Shadow {
                color: Color::Rgb(0),
                alpha: percent * 1000,
                blur,
                distance,
                direction: degrees * 60_000,
            })
        }),
        fills: Vec::new(),
    }
}

/// Colors, fonts and effects that go together.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemeSet {
    pub name: &'static str,
    /// As in [`COLOR_SETS`].
    pub colors: [u32; 12],
    pub headings: &'static str,
    pub text: &'static str,
    /// A place in [`EFFECT_SETS`].
    pub effects: usize,
}

const fn set(
    name: &'static str,
    colors: [u32; 12],
    headings: &'static str,
    text: &'static str,
    effects: usize,
) -> ThemeSet {
    ThemeSet {
        name,
        colors,
        headings,
        text,
        effects,
    }
}

/// Themes by the names, colors and fonts they have in Office.
pub const THEMES: [ThemeSet; 12] = [
    set(
        "Office 2013 - 2022",
        COLOR_SETS[0].1,
        "Calibri Light",
        "Calibri",
        0,
    ),
    set(
        "Office",
        [
            0x000000, 0xFFFFFF, 0x0E2841, 0xE8E8E8, 0x156082, 0xE97132, 0x196B24, 0x0F9ED5,
            0xA02B93, 0x4EA72E, 0x467886, 0x96607D,
        ],
        "Aptos Display",
        "Aptos",
        0,
    ),
    set(
        "Office 2007 - 2010",
        COLOR_SETS[1].1,
        "Cambria",
        "Calibri",
        1,
    ),
    set(
        "Facet",
        [
            0x000000, 0xFFFFFF, 0x2C3C43, 0xEBEBEB, 0x90C226, 0x54A021, 0xE6B91E, 0xE76618,
            0xC42F1A, 0x918655, 0x99CA3C, 0xB9D181,
        ],
        "Trebuchet MS",
        "Trebuchet MS",
        6,
    ),
    set(
        "Gallery",
        [
            0x000000, 0xFFFFFF, 0x454545, 0xDFDBD5, 0xB71E42, 0xDE478E, 0xBC72F0, 0x795FAF,
            0x586EA6, 0x6892A0, 0xFA2B5C, 0xBC658E,
        ],
        "Gill Sans MT",
        "Gill Sans MT",
        5,
    ),
    set(
        "Integral",
        [
            0x000000, 0xFFFFFF, 0x335B74, 0xDFE3E5, 0x1CADE4, 0x2683C6, 0x27CED7, 0x42BA97,
            0x3E8853, 0x62A39F, 0x6B9F25, 0xB26B02,
        ],
        "Tw Cen MT Condensed",
        "Tw Cen MT",
        2,
    ),
    set(
        "Ion",
        [
            0x000000, 0xFFFFFF, 0x1E5155, 0xEBEBEB, 0xB01513, 0xEA6312, 0xE6B729, 0x6AAC90,
            0x54849A, 0x9E5E9B, 0x58C1BA, 0x9DFFCB,
        ],
        "Century Gothic",
        "Century Gothic",
        5,
    ),
    set(
        "Ion Boardroom",
        [
            0x000000, 0xFFFFFF, 0x3B3059, 0xEBEBEB, 0xB31166, 0xE33D6F, 0xE45F3C, 0xE9943A,
            0x9B6BF2, 0xD53DD0, 0x8F8F8F, 0xA5A5A5,
        ],
        "Century Gothic",
        "Century Gothic",
        5,
    ),
    set(
        "Organic",
        [
            0x000000, 0xFFFFFF, 0x212121, 0xDADADA, 0x83992A, 0x3C9770, 0x44709D, 0xA23C33,
            0xD97828, 0xDEB340, 0xA8BF4D, 0xB4CA80,
        ],
        "Garamond",
        "Garamond",
        3,
    ),
    set("Retrospect", COLOR_SETS[8].1, "Calibri Light", "Calibri", 1),
    set(
        "Slice",
        [
            0x000000, 0xFFFFFF, 0x146194, 0x76DBF4, 0x052F61, 0xA50E82, 0x14967C, 0x6A9E1F,
            0xE87D37, 0xC62324, 0x0D2E46, 0x356A95,
        ],
        "Century Gothic",
        "Century Gothic",
        4,
    ),
    set(
        "Wisp",
        [
            0x000000, 0xFFFFFF, 0x766F54, 0xE3EACF, 0xA53010, 0xDE7E18, 0x9F8351, 0x728653,
            0x92AA4C, 0x6AAC91, 0xFB4A18, 0xFB9318,
        ],
        "Century Gothic",
        "Century Gothic",
        7,
    ),
];

impl Theme {
    /// This theme with everything of one of the [`THEMES`]. The fonts for
    /// Devanagari and other scripts stay.
    pub fn with_all(&self, set: &ThemeSet) -> Theme {
        let mut new = self
            .with_colors(set.name, set.colors)
            .with_fonts(set.name, set.headings, set.text)
            .with_effects(set.effects);
        new.name = set.name.into();
        new
    }

    /// This theme with one of the [`EFFECT_SETS`].
    pub fn with_effects(&self, i: usize) -> Theme {
        Theme {
            effects: effects(i),
            ..self.clone()
        }
    }

    /// Which of the [`THEMES`] this is, whatever its name.
    pub fn set(&self) -> Option<usize> {
        THEMES.iter().position(|t| {
            t.colors == self.colors
                && t.headings == self.major.latin
                && t.text == self.minor.latin
                && effects(t.effects).looks_like(&self.effects)
        })
    }

    pub fn effect_set(&self) -> Option<usize> {
        (0..EFFECT_SETS.len()).find(|i| effects(*i).looks_like(&self.effects))
    }

    /// How thick a line of a shape is.
    pub fn line_width(&self, l: &ShapeLine) -> Emu {
        let i = l.themed.map(|n| usize::from(n.clamp(1, 3)) - 1);
        i.map_or(l.width, |i| self.effects.lines[i])
    }

    /// The shadow below a shape: its own, or that of the theme.
    pub fn shape_shadow<'a>(&'a self, s: &'a Shape) -> Option<&'a Shadow> {
        s.shadow.as_ref().or_else(|| {
            let i = usize::from(s.effect?.clamp(1, 3)) - 1;
            self.effects.shadows[i].as_ref()
        })
    }
}

impl Effects {
    fn looks_like(&self, other: &Effects) -> bool {
        (self.lines, &self.shadows) == (other.lines, &other.shadows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_theme_is_known_again_and_leaves_devanagari_alone() {
        let mut old = Theme::default();
        old.minor.cs = "Noto Sans Devanagari".into();
        for (i, set) in THEMES.iter().enumerate() {
            let new = old.with_all(set);
            assert_eq!(new.set(), Some(i), "{}", set.name);
            assert_eq!(new.minor.cs, "Noto Sans Devanagari");
            assert_eq!(new.effect_set(), Some(set.effects));
        }
        assert_eq!(old.with_colors("x", [0; 12]).set(), None);
    }

    #[test]
    fn shapes_follow_the_effects_unless_they_say_otherwise() {
        let bold = Theme::default().with_effects(4);
        let mut line = ShapeLine {
            width: 100,
            ..ShapeLine::default()
        };
        assert_eq!(bold.line_width(&line), 100);
        line.themed = Some(2);
        assert_eq!(bold.line_width(&line), 38_100);
        let mut shape = Shape {
            effect: Some(3),
            ..Shape::default()
        };
        assert_eq!(bold.shape_shadow(&shape), None);
        let office = Theme::default();
        assert_eq!(office.shape_shadow(&shape).unwrap().alpha, 63_000);
        shape.shadow = Some(Shadow::default());
        assert_eq!(office.shape_shadow(&shape), Some(&Shadow::default()));
    }
}
