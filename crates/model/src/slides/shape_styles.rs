//! What a shape takes from its theme: fills, lines and shadows, and the
//! looks of the Shape Styles gallery that are made of them.

use super::*;
use crate::doc::{channels, hsl_of, rgb_of};

/// One change of a theme's color; amounts in 1000ths of a percent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ColorChange {
    LumMod(i32),
    LumOff(i32),
    SatMod(i32),
    SatOff(i32),
    /// Mixed with white: how much of the color is left.
    Tint(i32),
    /// Mixed with black.
    Shade(i32),
}

impl ColorChange {
    /// The changed color, as Office works it out.
    pub fn of(self, rgb: u32) -> u32 {
        Self::all(&[self], rgb)
    }

    /// The color after all these changes. Nothing is rounded between them.
    pub fn all(changes: &[ColorChange], rgb: u32) -> u32 {
        let changed = changes.iter().fold(channels(rgb), |c, x| x.on(c));
        changed.into_iter().fold(0, |out, v| {
            let byte = (v.clamp(0.0, 1.0) * 255.0).round() as u32;
            (out << 8) | byte
        })
    }

    fn on(self, color: [f64; 3]) -> [f64; 3] {
        let part = |v: i32| f64::from(v) / 100_000.0;
        let hsl = |f: &dyn Fn(&mut f64, &mut f64)| {
            let (h, mut s, mut l) = hsl_of(color);
            f(&mut s, &mut l);
            rgb_of(h, s.clamp(0.0, 1.0), l.clamp(0.0, 1.0))
        };
        // Tints and shades mix light, not the numbers of the screen.
        let light = |f: &dyn Fn(f64) -> f64| {
            color.map(|v| {
                let v = match v <= 0.04045 {
                    true => v / 12.92,
                    false => ((v + 0.055) / 1.055).powf(2.4),
                };
                let v = f(v).clamp(0.0, 1.0);
                match v <= 0.003_130_8 {
                    true => v * 12.92,
                    false => 1.055 * v.powf(1.0 / 2.4) - 0.055,
                }
            })
        };
        match self {
            ColorChange::LumMod(v) => hsl(&|_, l| *l *= part(v)),
            ColorChange::LumOff(v) => hsl(&|_, l| *l += part(v)),
            ColorChange::SatMod(v) => hsl(&|s, _| *s *= part(v)),
            ColorChange::SatOff(v) => hsl(&|s, _| *s += part(v)),
            ColorChange::Tint(v) => light(&|c| c * part(v) + 1.0 - part(v)),
            ColorChange::Shade(v) => light(&|c| c * part(v)),
        }
    }
}

/// A fill of a theme, for any color: one stop is a plain fill.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ThemeFill {
    /// The place in 1000ths of a percent, and what becomes of the color.
    pub stops: Vec<(u32, Vec<ColorChange>)>,
    /// Where a gradient goes, in 60,000ths of a degree.
    pub angle: i32,
}

impl ThemeFill {
    /// The colors with their places for a color of a shape.
    fn colors(&self, rgb: u32) -> Vec<(u32, u32)> {
        let one = |changes: &[ColorChange]| ColorChange::all(changes, rgb);
        match self.stops.is_empty() {
            true => vec![(0, rgb)],
            false => self.stops.iter().map(|(at, c)| (*at, one(c))).collect(),
        }
    }

    /// The gradient this is for a color, if it is one.
    pub fn detail(&self, rgb: u32) -> Option<FillDetail> {
        let stop = |(at, rgb): (u32, u32)| GradientStop::new(at, Color::Rgb(rgb));
        (self.stops.len() > 1).then(|| {
            FillDetail::Gradient(Gradient {
                stops: self.colors(rgb).into_iter().map(stop).collect(),
                shape: GradientShape::Linear { angle: self.angle },
            })
        })
    }
}

/// How shapes look when their style is one of the gallery.
#[derive(Clone, Debug, PartialEq)]
pub struct QuickStyle {
    pub style: ShapeStyle,
    pub fill: Option<Fill>,
    pub fill_detail: Option<FillDetail>,
    pub outline: Option<Outline>,
}

/// Rows of the gallery; each has a dark color and the six accents.
pub const QUICK_STYLES: [&str; 11] = [
    "Colored Outline",
    "Colored Fill",
    "Light Outline, Colored Fill",
    "Subtle Effect",
    "Moderate Effect",
    "Intense Effect",
    "Transparent",
    "Transparent, Colored Outline",
    "Semitransparent, No Outline",
    "Plain Fill, No Outline",
    "Gradient Fill, No Outline",
];
pub const QUICK_COLORS: [&str; 7] = [
    "Dark", "Accent 1", "Accent 2", "Accent 3", "Accent 4", "Accent 5", "Accent 6",
];

/// The style in this row and column of the gallery.
pub fn quick_style(row: usize, column: usize) -> Option<QuickStyle> {
    use ThemeColor as T;
    let theme = |color, tint, shade| Color::Theme { color, tint, shade };
    let color = [
        T::Dark1,
        T::Accent1,
        T::Accent2,
        T::Accent3,
        T::Accent4,
        T::Accent5,
        T::Accent6,
    ];
    let color = theme(*color.get(column)?, None, None);
    let (dark, light) = (theme(T::Dark1, None, None), theme(T::Light1, None, None));
    let style = |line: u32, fill: u32, effect: u32, font: &Color| QuickStyle {
        style: ShapeStyle {
            line_ref: line,
            line_color: (line > 0 || fill > 0).then(|| color.clone()),
            fill_ref: fill,
            fill_color: (fill > 0).then(|| color.clone()),
            effect_ref: effect,
            effect_color: (fill > 0).then(|| color.clone()),
            font_major: Some(false),
            font_color: Some(font.clone()),
        },
        fill: None,
        fill_detail: None,
        outline: None,
    };
    let no_line = || Outline {
        fill: Some(Fill::None),
        ..Outline::default()
    };
    // The first rows are of the theme, the others say themselves how they are.
    Some(match row {
        0 => {
            let mut s = style(2, 1, 0, &dark);
            s.style.fill_color = Some(light);
            s
        }
        1 => {
            let mut s = style(2, 1, 0, &light);
            if let Color::Theme { color, .. } = color {
                s.style.line_color = Some(Color::Mixed {
                    color,
                    white: false,
                    left: 15_000,
                });
            }
            s
        }
        2 => {
            let mut s = style(3, 1, 1, &light);
            s.style.line_color = Some(light);
            s
        }
        3 => style(1, 2, 1, &dark),
        4 => style(1, 3, 2, &light),
        5 => style(0, 3, 3, &light),
        6 => QuickStyle {
            fill: Some(Fill::None),
            outline: Some(no_line()),
            ..style(0, 0, 0, &color)
        },
        7 => QuickStyle {
            fill: Some(Fill::None),
            outline: Some(Outline {
                width: Some(9525),
                fill: Some(Fill::Solid(color.clone())),
                dash: Some("solid".into()),
                ..Outline::default()
            }),
            ..style(0, 0, 0, &color)
        },
        8 => QuickStyle {
            fill: Some(Fill::Solid(color.clone())),
            fill_detail: Some(FillDetail::see_through(color.clone(), OPAQUE / 2)),
            outline: Some(no_line()),
            ..style(0, 0, 0, &light)
        },
        9 => QuickStyle {
            fill: Some(Fill::Solid(color.clone())),
            outline: Some(no_line()),
            ..style(0, 0, 0, &light)
        },
        10 => {
            let Color::Theme { color: c, .. } = color else {
                return None;
            };
            let stops = vec![
                GradientStop::new(0, theme(c, None, Some(171))),
                GradientStop::new(48_000, theme(c, Some(247), None)),
                GradientStop::new(OPAQUE, theme(c, Some(153), None)),
            ];
            QuickStyle {
                fill: Some(Fill::Other("".into())),
                fill_detail: Some(FillDetail::Gradient(Gradient {
                    stops,
                    shape: GradientShape::Linear { angle: 16_200_000 },
                })),
                outline: Some(no_line()),
                ..style(0, 0, 0, &light)
            }
        }
        _ => return None,
    })
}

impl Presentation {
    /// The colors a shape's style gives it, when no fill of its own or of
    /// its placeholder does.
    fn style_colors(&self, slide: SlideId, s: &Shape) -> Option<(Vec<(u32, u32)>, i32)> {
        let st = s.style.as_ref().filter(|st| st.fill_ref > 0)?;
        let rgb = self.rgb(slide, st.fill_color.as_ref()?);
        let fills = self.colors(slide).map(|t| &t.0.effects.fills);
        let i = st.fill_ref as usize - 1;
        Some(match fills.and_then(|f| f.get(i)) {
            Some(fill) => (fill.colors(rgb), fill.angle),
            None => (vec![(0, rgb)], 0),
        })
    }

    /// The plain color, or the first of a gradient, a style fills with.
    pub fn style_fill(&self, slide: SlideId, s: &Shape) -> Option<u32> {
        Some(self.style_colors(slide, s)?.0.first()?.1)
    }

    /// The gradient a style fills with, if it is one and nothing else is set.
    pub fn style_detail(&self, slide: SlideId, s: &Shape) -> Option<FillDetail> {
        if s.fill.is_some() || s.style.as_ref()?.fill_ref < 2 {
            return None;
        }
        let (colors, angle) = self.style_colors(slide, s)?;
        if colors.len() < 2 || self.inherited(slide, s.id).iter().any(|x| x.fill.is_some()) {
            return None;
        }
        let stop = |(at, rgb): &(u32, u32)| GradientStop::new(*at, Color::Rgb(*rgb));
        Some(FillDetail::Gradient(Gradient {
            stops: colors.iter().map(stop).collect(),
            shape: GradientShape::Linear { angle },
        }))
    }

    /// The shadow of a style, if nothing else is set.
    pub fn style_shadow(&self, slide: SlideId, s: &Shape) -> Option<&Shadow> {
        let i = s.style.as_ref()?.effect_ref.checked_sub(1)?;
        let set = s.shadow.is_some();
        if set
            || self
                .inherited(slide, s.id)
                .iter()
                .any(|x| x.shadow.is_some())
        {
            return None;
        }
        let shadows = &self.colors(slide)?.0.effects.shadows;
        shadows.get(i as usize)?.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_of_colors_are_those_of_office() {
        // Accents darker 25% and lighter 40, 60 and 80%: `ForeColor.RGB` of
        // PowerPoint 16 after `ForeColor.Brightness` was set.
        assert_eq!(ColorChange::LumMod(75_000).of(0x4472C4), 0x2F5597);
        let lighter = |by: i32, rgb| {
            let changes = [ColorChange::LumMod(100_000 - by), ColorChange::LumOff(by)];
            ColorChange::all(&changes, rgb)
        };
        assert_eq!(lighter(40_000, 0x4472C4), 0x8FAADC);
        assert_eq!(lighter(40_000, 0xED7D31), 0xF4B183);
        assert_eq!(lighter(60_000, 0xFFC000), 0xFFE699);
        assert_eq!(lighter(80_000, 0x5B9BD5), 0xDEEBF7);
        assert_eq!(ColorChange::Tint(100_000).of(0x4472C4), 0x4472C4);
        assert_eq!(ColorChange::Shade(0).of(0x4472C4), 0);
        assert_eq!(ColorChange::Tint(0).of(0x4472C4), 0xFFFFFF);
        // Half the light of white is 188 on the screen.
        assert_eq!(ColorChange::Shade(50_000).of(0xFFFFFF), 0xBCBCBC);
    }

    #[test]
    fn every_place_of_the_gallery_has_a_style() {
        for row in 0..QUICK_STYLES.len() {
            for column in 0..QUICK_COLORS.len() {
                assert!(quick_style(row, column).is_some(), "{row} {column}");
            }
        }
        assert_eq!(quick_style(11, 0), None);
        assert_eq!(quick_style(0, 7), None);
        // As PowerPoint writes "Intense Effect - Accent 1".
        let s = quick_style(5, 1).unwrap().style;
        assert_eq!((s.line_ref, s.fill_ref, s.effect_ref), (0, 3, 3));
    }
}
