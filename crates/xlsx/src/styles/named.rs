//! Named cell styles, turned text and patterns in `styles.xml`.

use std::sync::Arc;

use ed_model::sheet::{
    NORMAL_STYLE, NamedStyle, Pattern, PatternKind, Sets, Style, ThemeColor, Turn,
};

use super::{Font, PART, StyleWriter, Styles};
use crate::Error;
use crate::parts::is_true;
use crate::xml::{self, Node};

/// An entry of `cellStyles`.
#[derive(Clone, Debug)]
pub(super) struct Named {
    name: Arc<str>,
    xf: usize,
    built_in: Option<u32>,
    hidden: bool,
}

/// What a saved file gets besides its own.
#[derive(Default)]
pub(super) struct New {
    pub xfs: Vec<String>,
    pub styles: Vec<String>,
    /// By name, with the place in `cellStyleXfs`.
    made: Vec<(Arc<str>, usize)>,
}

impl New {
    pub fn is_empty(&self) -> bool {
        self.xfs.is_empty() && self.styles.is_empty()
    }
}

const PATTERNS: [(PatternKind, &str); 17] = [
    (PatternKind::DarkGray, "darkGray"),
    (PatternKind::MediumGray, "mediumGray"),
    (PatternKind::LightGray, "lightGray"),
    (PatternKind::Gray125, "gray125"),
    (PatternKind::Gray0625, "gray0625"),
    (PatternKind::DarkHorizontal, "darkHorizontal"),
    (PatternKind::DarkVertical, "darkVertical"),
    (PatternKind::DarkDown, "darkDown"),
    (PatternKind::DarkUp, "darkUp"),
    (PatternKind::DarkGrid, "darkGrid"),
    (PatternKind::DarkTrellis, "darkTrellis"),
    (PatternKind::LightHorizontal, "lightHorizontal"),
    (PatternKind::LightVertical, "lightVertical"),
    (PatternKind::LightDown, "lightDown"),
    (PatternKind::LightUp, "lightUp"),
    (PatternKind::LightGrid, "lightGrid"),
    (PatternKind::LightTrellis, "lightTrellis"),
];

pub(super) fn pattern_kind(name: &str) -> Option<PatternKind> {
    PATTERNS.iter().find(|(_, n)| *n == name).map(|(k, _)| *k)
}

/// `places` are those of the pattern and of the color in the theme.
pub(super) fn pattern_fill(
    p: &str,
    color: Option<u32>,
    over: Option<Pattern>,
    places: [Option<ThemeColor>; 2],
) -> String {
    let Some(over) = over else {
        return String::new();
    };
    let kind = PATTERNS.iter().find(|(k, _)| *k == over.kind);
    let kind = kind.map_or("solid", |(_, n)| n);
    let part = |name: &str, color: Option<u32>, place| {
        color.map_or(String::new(), |c| {
            format!("<{p}{name} {}/>", super::color_attrs(c, place))
        })
    };
    format!(
        "<{p}patternFill patternType=\"{kind}\">{}{}</{p}patternFill>",
        part("fgColor", over.color, places[0]),
        part("bgColor", color, places[1])
    )
}

/// Files count up to 90 for text going up, from 91 on for text going down.
pub(super) fn turn(rotation: Option<&str>) -> Turn {
    match rotation.and_then(|r| r.trim().parse::<i32>().ok()) {
        Some(255) => Turn::Stacked,
        Some(r @ 1..=90) => Turn::degrees(r),
        Some(r @ 91..=180) => Turn::degrees(90 - r),
        _ => Turn::Level,
    }
}

pub(super) fn rotation(turn: Turn) -> Option<String> {
    match turn {
        Turn::Level => None,
        Turn::Stacked => Some("255".into()),
        Turn::Degrees(d) if d < 0 => Some((90 - i32::from(d)).to_string()),
        Turn::Degrees(d) => Some(d.to_string()),
    }
}

pub(super) fn read(text: &str, section: &Node) -> Result<Vec<Named>, Error> {
    let mut out = Vec::new();
    for c in xml::children(text, section, PART)? {
        let attrs = xml::tag_attrs(c.tag(text), PART)?;
        let number = |name| xml::get(&attrs, name).and_then(|v| v.trim().parse::<u32>().ok());
        out.push(Named {
            name: xml::get(&attrs, "name").unwrap_or_default().into(),
            xf: number("xfId").unwrap_or(0) as usize,
            built_in: number("builtinId"),
            hidden: is_true(xml::get(&attrs, "hidden")),
        });
    }
    Ok(out)
}

/// What a style of `cellStyleXfs` gives its cells.
pub(super) fn sets(attrs: &[(String, String)]) -> Sets {
    let on = |name| xml::get(attrs, name).is_none_or(|v| is_true(Some(v)));
    Sets {
        number: on("applyNumberFormat"),
        font: on("applyFont"),
        fill: on("applyFill"),
        border: on("applyBorder"),
        alignment: on("applyAlignment"),
        protection: on("applyProtection"),
    }
}

impl Styles {
    /// The name of a style other than the one every cell has.
    pub(super) fn name_of(&self, xf: usize) -> Option<Arc<str>> {
        let named = self.named.iter().find(|n| n.xf == xf)?;
        let normal = named.built_in == Some(0) || &*named.name == NORMAL_STYLE;
        (!normal && !named.name.is_empty()).then(|| named.name.clone())
    }

    /// The styles of the file for the list to choose from.
    pub fn named(&self) -> Vec<NamedStyle> {
        let shown = self.named.iter().filter(|n| !n.hidden);
        shown
            .filter_map(|n| {
                Some(NamedStyle {
                    name: n.name.clone(),
                    built_in: n.built_in,
                    sets: self.style_sets.get(n.xf).copied()?,
                    style: Style {
                        cell_style: None,
                        ..self.style_of(self.style_xfs.get(n.xf)?)
                    },
                })
            })
            .collect()
    }
}

impl StyleWriter<'_> {
    /// The `xfId` of a style. One the file does not have yet is added.
    pub(super) fn named_id(&mut self, name: Option<&str>) -> Result<usize, Error> {
        let known = |n: &&Named| match name {
            Some(name) => &*n.name == name,
            None => n.built_in == Some(0) || &*n.name == NORMAL_STYLE,
        };
        if let Some(n) = self.styles.named.iter().find(known) {
            return Ok(n.xf);
        }
        let Some(name) = name else { return Ok(0) };
        if let Some((_, id)) = self.new_named.made.iter().find(|(n, _)| &**n == name) {
            return Ok(*id);
        }
        let all = NamedStyle::built_in(&self.styles.palette.model_theme());
        let Some(style) = all.into_iter().find(|s| &*s.name == name) else {
            return Ok(0);
        };
        let p = self.prefix.clone();
        let first = self.styles.style_xfs.len();
        if first + self.new_named.xfs.len() == 0 {
            // The first place belongs to the style of all other cells.
            self.new_named.xfs.push(format!(
                "<{p}xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/>"
            ));
            self.new_named.styles.push(format!(
                "<{p}cellStyle name=\"{NORMAL_STYLE}\" xfId=\"0\" builtinId=\"0\"/>"
            ));
        }
        let (sets, look) = (style.sets, &style.style);
        let plain = self.styles.resolved(&Style::default());
        let wanted = self.styles.resolved(look);
        let base = self.styles.xfs.first().map_or(0, |x| x.font);
        let now = self.styles.fonts.get(base).cloned().unwrap_or_default();
        let font = match Font::of(&wanted) == Font::of(&plain) {
            true => base,
            false => {
                let color = wanted.font_color.or(now.color);
                let own = wanted.font_color.is_some();
                let place = if own { wanted.themed.font } else { now.place };
                let wanted = Font {
                    color,
                    place,
                    ..Font::of(&wanted)
                };
                self.font_id(base, now, wanted)?
            }
        };
        let number = self.format_id(&look.number_format);
        let fill = match look.fill_color {
            Some(_) => self.fill_id((look.fill_color, None, wanted.themed.fill, None)),
            None => 0,
        };
        let border = match sets.border {
            true => self.border_id(usize::MAX, look.borders, wanted.themed.lines)?,
            false => 0,
        };
        let off: String = [
            ("applyNumberFormat", sets.number),
            ("applyFont", sets.font),
            ("applyFill", sets.fill),
            ("applyBorder", sets.border),
            ("applyAlignment", sets.alignment),
            ("applyProtection", sets.protection),
        ]
        .iter()
        .filter(|(_, on)| !on)
        .map(|(name, _)| format!(" {name}=\"0\""))
        .collect();
        let id = first + self.new_named.xfs.len();
        self.new_named.xfs.push(format!(
            "<{p}xf numFmtId=\"{number}\" fontId=\"{font}\" fillId=\"{fill}\" borderId=\"{border}\"{off}/>"
        ));
        let built_in = style.built_in.unwrap_or_default();
        self.new_named.styles.push(format!(
            "<{p}cellStyle name=\"{}\" xfId=\"{id}\" builtinId=\"{built_in}\"/>",
            xml::escape_attr(name)
        ));
        self.new_named.made.push((style.name.clone(), id));
        Ok(id)
    }
}

#[cfg(test)]
mod tests {
    use ed_model::sheet::{Cell, CellRef, CellValue, Sheet, StyleId, Workbook};

    use super::*;

    fn all_kinds() -> Vec<Style> {
        let mut styles = vec![Style::default()];
        for named in NamedStyle::built_in(&Default::default()) {
            let mut s = Style::default();
            named.put_on(&mut s);
            styles.push(s);
        }
        let turns = [45, -45, 90, -90, 30].map(Turn::degrees);
        styles.extend(turns.into_iter().chain([Turn::Stacked]).map(|turn| Style {
            turn,
            ..Style::default()
        }));
        styles.extend(PatternKind::ALL.map(|kind| Style {
            fill_color: Some(0xFFFF00),
            pattern: Some(Pattern {
                kind,
                color: Some(0xFF0000),
            }),
            ..Style::default()
        }));
        styles.push(Style {
            shrink: true,
            ..Style::default()
        });
        styles
    }

    #[test]
    fn looks_come_back_from_a_file() {
        let styles = all_kinds();
        let mut sheet = Sheet {
            name: "नमुना".into(),
            ..Sheet::default()
        };
        for i in 0..styles.len() as u32 {
            let cell = Cell {
                value: CellValue::Text("a".into()),
                style: StyleId(i),
                ..Cell::default()
            };
            sheet.cells.insert(CellRef { row: i, col: 0 }, cell);
        }
        let book = Workbook {
            sheets: vec![sheet],
            styles: styles.clone(),
            ..Workbook::default()
        };
        let bytes = crate::save_new(&book).unwrap();
        let (back, file) = crate::open(&bytes).unwrap();
        for (i, wanted) in styles.iter().enumerate() {
            let at = CellRef {
                row: i as u32,
                col: 0,
            };
            let got = &back.styles[back.sheets[0].cells[&at].style.0 as usize];
            assert_eq!(
                (got.turn, got.shrink, got.pattern, got.fill_color),
                (
                    wanted.turn,
                    wanted.shrink,
                    wanted.pattern,
                    wanted.fill_color
                ),
            );
            assert_eq!(got.cell_style, wanted.cell_style);
            assert_eq!(got.borders, wanted.borders);
        }
        assert_eq!(back.cell_styles.len(), 47);
        for style in NamedStyle::built_in(&back.theme) {
            let own = back.cell_styles.iter().find(|s| s.name == style.name);
            let own = own.unwrap();
            assert_eq!((own.built_in, own.sets), (style.built_in, style.sets));
        }
        // Saved again without a change it stays as it is.
        let again = file.save(&back).unwrap();
        let (third, _) = crate::open(&again).unwrap();
        assert_eq!(third.styles, back.styles);
    }

    #[test]
    fn rotations_are_counted_as_in_files() {
        for (file, turn) in [
            ("45", Turn::Degrees(45)),
            ("90", Turn::Degrees(90)),
            ("135", Turn::Degrees(-45)),
            ("180", Turn::Degrees(-90)),
            ("255", Turn::Stacked),
        ] {
            assert_eq!(super::turn(Some(file)), turn);
            assert_eq!(rotation(turn).as_deref(), Some(file));
        }
        assert_eq!(super::turn(Some("181")), Turn::Level);
    }
}
