//! The theme of a workbook: what cells take from it, and another in its place.

use std::sync::Arc;

use super::{Border, NamedStyle, Style, Theme, Workbook, apply_tint};
use crate::doc;

/// A color of the theme, by its place in [`Theme`], lighter or darker:
/// from -1 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemeColor {
    pub place: u8,
    pub tint: f64,
}

/// Which font of the theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ThemeFace {
    /// The one for headings.
    Major,
    /// The one for text.
    Minor,
}

/// What a style takes from the theme. An entry counts only while the style
/// still has the color or font that it stands for: who gives a cell another
/// color need not look here.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Themed {
    pub font: Option<ThemeColor>,
    pub fill: Option<ThemeColor>,
    /// Of the lines or dots over the fill.
    pub pattern: Option<ThemeColor>,
    /// Left, right, top and bottom.
    pub lines: [Option<ThemeColor>; 4],
    pub face: Option<ThemeFace>,
}

impl Themed {
    pub const NONE: Themed = Themed {
        font: None,
        fill: None,
        pattern: None,
        lines: [None; 4],
        face: None,
    };
}

impl Theme {
    pub fn color(&self, c: ThemeColor) -> Option<u32> {
        let base = *self.0.get(usize::from(c.place))?;
        Some(apply_tint(base, c.tint))
    }

    /// `c`, when it still gives `now`.
    pub fn stands(&self, c: Option<ThemeColor>, now: Option<u32>) -> Option<ThemeColor> {
        c.filter(|c| now.is_some() && self.color(*c) == now)
    }

    /// The colors of a theme in the order of workbooks.
    pub fn of(design: &doc::Theme) -> Theme {
        let c = &design.colors;
        let mut out = [0; 10];
        out[..4].copy_from_slice(&[c[1], c[0], c[3], c[2]]);
        out[4..].copy_from_slice(&c[4..10]);
        Theme(out)
    }
}

/// Notes which colors of the styles that every workbook has are those of the
/// theme they were made for.
pub(super) fn mark_built_in(styles: &mut [NamedStyle], theme: &Theme) {
    const TINTS: [f64; 5] = [
        0.0,
        0.79998168889431442,
        0.59999389629810485,
        0.39997558519241921,
        0.499984740745262,
    ];
    for s in styles {
        // Two accents may be the same color: the name says which it is.
        let digit = s.name.strip_suffix(|c: char| c.is_ascii_digit());
        let own = digit.filter(|n| n.ends_with("Accent"));
        let own = own.and_then(|n| s.name[n.len()..].parse::<u8>().ok());
        let accent = own.map_or(4, |n| 3 + n.clamp(1, 6));
        let find = |color: Option<u32>| {
            let tinted = TINTS.map(|tint| ThemeColor {
                place: accent,
                tint,
            });
            let plain = [0, 1, 2, 3].map(|place| ThemeColor { place, tint: 0.0 });
            let all = tinted.into_iter().chain(plain);
            color.and_then(|c| all.into_iter().find(|t| theme.color(*t) == Some(c)))
        };
        let look = &mut s.style;
        let b = &look.borders;
        look.themed = Themed {
            font: find(look.font_color),
            fill: find(look.fill_color),
            pattern: None,
            lines: [b.left, b.right, b.top, b.bottom].map(|l| find(l.and_then(|l| l.color))),
            face: None,
        };
    }
}

/// Everything in a workbook that is kept as the theme gives it.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct BookDesign {
    pub design: Option<Arc<doc::Theme>>,
    pub theme: Theme,
    pub styles: Vec<Style>,
    pub cell_styles: Vec<NamedStyle>,
}

/// From one theme to another.
struct Change<'a> {
    was: (&'a Theme, &'a doc::Theme),
    now: (&'a Theme, &'a doc::Theme),
}

impl Change<'_> {
    fn color(&self, themed: Option<ThemeColor>, color: &mut Option<u32>) {
        if let Some(c) = self.was.0.stands(themed, *color) {
            *color = self.now.0.color(c);
        }
    }

    fn style(&self, s: &mut Style) {
        let t = s.themed;
        self.color(t.font, &mut s.font_color);
        self.color(t.fill, &mut s.fill_color);
        if let Some(p) = &mut s.pattern {
            self.color(t.pattern, &mut p.color);
        }
        let b = &mut s.borders;
        let sides = [&mut b.left, &mut b.right, &mut b.top, &mut b.bottom];
        for (side, themed) in sides.into_iter().zip(t.lines) {
            if let Some(Border { color, .. }) = side {
                self.color(themed, color);
            }
        }
        if let (Some(face), Some(name)) = (t.face, &mut s.font_name)
            && name.as_str() == face_of(self.was.1, face)
        {
            *name = face_of(self.now.1, face).to_owned();
        }
    }
}

/// The name of a font of the theme.
pub fn face_of(design: &doc::Theme, face: ThemeFace) -> &str {
    match face {
        ThemeFace::Major => &design.major.latin,
        ThemeFace::Minor => &design.minor.latin,
    }
}

impl Workbook {
    /// The theme, with its fonts and effects; the usual one when the file
    /// has none.
    pub fn design(&self) -> Arc<doc::Theme> {
        self.design.clone().unwrap_or_else(|| {
            let [light, dark, light2, dark2, accents @ ..] = self.theme.0;
            let mut usual = doc::Theme::default();
            usual.colors[..4].copy_from_slice(&[dark, light, dark2, light2]);
            usual.colors[4..10].copy_from_slice(&accents);
            Arc::new(usual)
        })
    }

    /// This workbook in another theme, for
    /// [`SheetOp::SetDesign`](super::super::sheet_ops::SheetOp::SetDesign).
    pub fn designed(&self, design: doc::Theme) -> BookDesign {
        let (was, theme) = (self.design(), Theme::of(&design));
        let change = Change {
            was: (&self.theme, &was),
            now: (&theme, &design),
        };
        let mut styles = self.styles.clone();
        for s in &mut styles {
            change.style(s);
        }
        let mut cell_styles = self.cell_styles.clone();
        for s in &mut cell_styles {
            change.style(&mut s.style);
        }
        if styles.is_empty() {
            styles.push(Style::default());
        }
        // The font of a workbook that names none is that of the usual theme.
        if let Some(first) = styles.first_mut()
            && first.font_name.is_none()
            && was.minor.latin == super::DEFAULT_FONT_NAME
            && design.minor.latin != super::DEFAULT_FONT_NAME
        {
            first.font_name = Some(design.minor.latin.clone());
            first.themed.face = Some(ThemeFace::Minor);
        }
        BookDesign {
            design: Some(Arc::new(design)),
            theme,
            styles,
            cell_styles,
        }
    }

    /// Puts `new` in place and gives what was there.
    pub fn swap_design(&mut self, mut new: BookDesign) -> BookDesign {
        std::mem::swap(&mut self.design, &mut new.design);
        std::mem::swap(&mut self.theme, &mut new.theme);
        std::mem::swap(&mut self.styles, &mut new.styles);
        std::mem::swap(&mut self.cell_styles, &mut new.cell_styles);
        new
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::THEMES;
    use crate::sheet::{BorderLine, Borders};

    fn accent(place: u8, tint: f64) -> Option<ThemeColor> {
        Some(ThemeColor { place, tint })
    }

    /// Accent 1 of Office 2013 is 4472C4 and 40 % lighter it is 8EA9DB; that
    /// of Facet is 90C226, as Excel's own lists of colors say.
    #[test]
    fn what_follows_the_theme_changes_and_the_rest_stays() {
        let of_theme = Style {
            font_color: Some(0x4472C4),
            fill_color: Some(0x8EA9DB),
            font_name: Some("Calibri".into()),
            borders: Borders {
                top: Some(Border {
                    line: BorderLine::Thin,
                    color: Some(0x4472C4),
                }),
                ..Borders::default()
            },
            themed: Themed {
                font: accent(4, 0.0),
                fill: accent(4, 0.39997558519241921),
                lines: [None, None, accent(4, 0.0), None],
                face: Some(ThemeFace::Minor),
                ..Themed::NONE
            },
            ..Style::default()
        };
        let own = Style {
            font_color: Some(0x4472C4),
            font_name: Some("Calibri".into()),
            ..Style::default()
        };
        // It was given another color since, and another font.
        let changed = Style {
            fill_color: Some(0xFF0000),
            font_name: Some("Mangal".into()),
            ..of_theme.clone()
        };
        let mut wb = Workbook {
            styles: vec![Style::default(), of_theme, own.clone(), changed],
            ..Workbook::default()
        };
        let before = wb.clone();
        let facet = THEMES.iter().find(|t| t.name == "Facet").unwrap();
        let new = wb.designed(wb.design().with_all(facet));
        let old = wb.swap_design(new);
        let s = &wb.styles[1];
        assert_eq!(s.font_color, Some(0x90C226));
        assert_eq!(s.borders.top.unwrap().color, Some(0x90C226));
        assert_eq!(s.fill_color, wb.theme.color(s.themed.fill.unwrap()));
        assert_ne!(s.fill_color, Some(0x8EA9DB));
        assert_eq!(s.font_name.as_deref(), Some("Trebuchet MS"));
        assert_eq!(wb.styles[0].font_name.as_deref(), Some("Trebuchet MS"));
        assert_eq!(wb.styles[2], own);
        assert_eq!(wb.styles[3].fill_color, Some(0xFF0000));
        assert_eq!(wb.styles[3].font_color, Some(0x90C226));
        assert_eq!(wb.styles[3].font_name.as_deref(), Some("Mangal"));
        // And back, for undo.
        wb.swap_design(old);
        assert_eq!(wb, before);
    }

    /// `20% - Accent2` is accent 2, 80 % lighter, with dark 1 for the text;
    /// `Bad` has colors of its own.
    #[test]
    fn styles_of_every_workbook_follow_the_theme() {
        let all = NamedStyle::built_in(&Theme::default());
        let themed = |name: &str| all.iter().find(|s| &*s.name == name).unwrap().style.themed;
        assert_eq!(themed("20% - Accent2").fill, accent(5, 0.79998168889431442));
        assert_eq!(themed("20% - Accent2").font, accent(1, 0.0));
        assert_eq!(themed("Accent6").fill, accent(9, 0.0));
        assert_eq!(themed("Accent6").font, accent(0, 0.0));
        assert_eq!(themed("Heading 3").lines[3], accent(4, 0.39997558519241921));
        assert_eq!(themed("Bad"), Themed::NONE);
    }

    #[test]
    fn the_theme_of_a_workbook_has_the_order_of_files() {
        assert_eq!(Theme::of(&doc::Theme::default()), Theme::default());
        let wb = Workbook::default();
        assert_eq!(*wb.design(), doc::Theme::default());
    }
}
