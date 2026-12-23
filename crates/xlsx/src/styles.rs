//! `styles.xml`: cell formats read into [`Style`], and written back as a
//! patch that keeps what the model does not know (theme fonts, gradients).

use std::collections::{BTreeMap, HashMap};

use ed_model::doc;
use ed_model::sheet::{
    Border, BorderLine, Borders, DEFAULT_FONT_NAME, DEFAULT_FONT_SIZE, HAlign, Look, Pattern,
    Script, Sets, Style, Theme, ThemeColor, ThemeFace, Themed, Turn, UnderlineKind, VAlign,
};

pub(crate) use ed_model::sheet::apply_tint;

use crate::Error;
use crate::parts::is_true;
use crate::xml::{self, Node};

mod lines;
pub(crate) mod look;
mod named;

pub(crate) const PART: &str = "styles.xml";

/// Schema order of the children of `<styleSheet>`.
const ORDER: &[&str] = &[
    "numFmts",
    "fonts",
    "fills",
    "borders",
    "cellStyleXfs",
    "cellXfs",
    "cellStyles",
    "dxfs",
    "tableStyles",
    "colors",
    "extLst",
];

pub(crate) const TEMPLATE: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n",
    "<styleSheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">",
    "<fonts count=\"1\"><font><sz val=\"11\"/><name val=\"Calibri\"/><family val=\"2\"/><scheme val=\"minor\"/></font></fonts>",
    "<fills count=\"2\"><fill><patternFill patternType=\"none\"/></fill>",
    "<fill><patternFill patternType=\"gray125\"/></fill></fills>",
    "<borders count=\"1\"><border><left/><right/><top/><bottom/><diagonal/></border></borders>",
    "<cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs>",
    "<cellXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/></cellXfs>",
    "<cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles>",
    "</styleSheet>"
);

/// Number formats Excel knows by id without listing them.
const BUILT_IN: &[(u32, &str)] = &[
    (0, "General"),
    (1, "0"),
    (2, "0.00"),
    (3, "#,##0"),
    (4, "#,##0.00"),
    (5, "\"$\"#,##0_);(\"$\"#,##0)"),
    (6, "\"$\"#,##0_);[Red](\"$\"#,##0)"),
    (7, "\"$\"#,##0.00_);(\"$\"#,##0.00)"),
    (8, "\"$\"#,##0.00_);[Red](\"$\"#,##0.00)"),
    (9, "0%"),
    (10, "0.00%"),
    (11, "0.00E+00"),
    (12, "# ?/?"),
    (13, "# ??/??"),
    (14, "mm-dd-yy"),
    (15, "d-mmm-yy"),
    (16, "d-mmm"),
    (17, "mmm-yy"),
    (18, "h:mm AM/PM"),
    (19, "h:mm:ss AM/PM"),
    (20, "h:mm"),
    (21, "h:mm:ss"),
    (22, "m/d/yy h:mm"),
    (37, "#,##0_);(#,##0)"),
    (38, "#,##0_);[Red](#,##0)"),
    (39, "#,##0.00_);(#,##0.00)"),
    (40, "#,##0.00_);[Red](#,##0.00)"),
    (41, "_(* #,##0_);_(* \\(#,##0\\);_(* \"-\"_);_(@_)"),
    (
        42,
        "_(\"$\"* #,##0_);_(\"$\"* \\(#,##0\\);_(\"$\"* \"-\"_);_(@_)",
    ),
    (43, "_(* #,##0.00_);_(* \\(#,##0.00\\);_(* \"-\"??_);_(@_)"),
    (
        44,
        "_(\"$\"* #,##0.00_);_(\"$\"* \\(#,##0.00\\);_(\"$\"* \"-\"??_);_(@_)",
    ),
    (45, "mm:ss"),
    (46, "[h]:mm:ss"),
    (47, "mmss.0"),
    (48, "##0.0E+0"),
    (49, "@"),
];

/// Built-in ids whose meaning does not depend on the locale, safe to write.
fn writable_built_in(code: &str) -> Option<u32> {
    BUILT_IN
        .iter()
        .find(|(id, c)| !(5..=8).contains(id) && !(41..=44).contains(id) && *c == code)
        .map(|(id, _)| *id)
}

/// The legacy 64-colour palette that `indexed` colours refer to.
const INDEXED: [u32; 64] = [
    0x000000, 0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00, 0xFF00FF, 0x00FFFF, 0x000000,
    0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00, 0xFF00FF, 0x00FFFF, 0x800000, 0x008000,
    0x000080, 0x808000, 0x800080, 0x008080, 0xC0C0C0, 0x808080, 0x9999FF, 0x993366, 0xFFFFCC,
    0xCCFFFF, 0x660066, 0xFF8080, 0x0066CC, 0xCCCCFF, 0x000080, 0xFF00FF, 0xFFFF00, 0x00FFFF,
    0x800080, 0x800000, 0x008080, 0x0000FF, 0x00CCFF, 0xCCFFFF, 0xCCFFCC, 0xFFFF99, 0x99CCFF,
    0xFF99CC, 0xCC99FF, 0xFFCC99, 0x3366FF, 0x33CCCC, 0x99CC00, 0xFFCC00, 0xFF9900, 0xFF6600,
    0x666699, 0x969696, 0x003366, 0x339966, 0x003300, 0x333300, 0x993300, 0x993366, 0x333399,
    0x333333,
];

/// Colours a workbook resolves `theme` and `indexed` against.
#[derive(Clone, Debug, Default)]
pub(crate) struct Palette {
    /// In SpreadsheetML theme order: lt1, dk1, lt2, dk2, accent1-6, hlink,
    /// folHlink.
    pub theme: Vec<u32>,
    pub indexed: Vec<u32>,
    /// The fonts of the theme for headings and for text.
    pub faces: [String; 2],
}

impl Palette {
    pub fn of(theme: &doc::Theme) -> Palette {
        let mut colors = Theme::of(theme).0.to_vec();
        colors.extend(&theme.colors[10..]);
        Palette {
            theme: colors,
            indexed: Vec::new(),
            faces: [theme.major.latin.clone(), theme.minor.latin.clone()],
        }
    }

    pub fn color(&self, attrs: &[(String, String)]) -> Option<u32> {
        let tint = xml::get(attrs, "tint")
            .and_then(|t| t.trim().parse::<f64>().ok())
            .filter(|t| t.is_finite())
            .unwrap_or(0.0);
        let base = if let Some(rgb) = xml::get(attrs, "rgb") {
            let rgb = rgb.trim();
            let hex = if rgb.len() == 8 { rgb.get(2..)? } else { rgb };
            u32::from_str_radix(hex, 16)
                .ok()
                .filter(|v| *v <= 0xFFFFFF)?
        } else if let Some(theme) = xml::get(attrs, "theme") {
            *self.theme.get(theme.trim().parse::<usize>().ok()?)?
        } else {
            let i: usize = xml::get(attrs, "indexed")?.trim().parse().ok()?;
            if self.indexed.is_empty() {
                *INDEXED.get(i)?
            } else {
                *self.indexed.get(i)?
            }
        };
        Some(apply_tint(base, tint))
    }
}

impl Palette {
    /// The place in the theme that a color names.
    fn place(&self, attrs: &[(String, String)]) -> Option<ThemeColor> {
        if self.theme.len() < 10 || xml::get(attrs, "rgb").is_some() {
            return None;
        }
        let number = |name| xml::get(attrs, name).map(str::trim);
        let place = number("theme")?.parse().ok().filter(|p| *p < 10)?;
        let tint = number("tint").and_then(|t| t.parse::<f64>().ok());
        let tint = tint.filter(|t| t.is_finite()).unwrap_or(0.0);
        Some(ThemeColor { place, tint })
    }

    /// What of `style.themed` still counts.
    fn themed(&self, style: &Style) -> Themed {
        if self.theme.len() < 10 {
            return Themed::NONE;
        }
        let (theme, t) = (self.model_theme(), style.themed);
        let b = &style.borders;
        let line = |i: usize, b: Option<Border>| theme.stands(t.lines[i], b.and_then(|b| b.color));
        Themed {
            font: theme.stands(t.font, style.font_color),
            fill: theme.stands(t.fill, style.fill_color),
            pattern: theme.stands(t.pattern, style.pattern.and_then(|p| p.color)),
            lines: [
                line(0, b.left),
                line(1, b.right),
                line(2, b.top),
                line(3, b.bottom),
            ],
            face: t.face.filter(|f| {
                let name = &self.faces[usize::from(*f == ThemeFace::Minor)];
                !name.is_empty() && style.font_name.as_ref() == Some(name)
            }),
        }
    }

    /// For the styles of tables. A file without a theme gets the usual one.
    pub fn model_theme(&self) -> Theme {
        let colors = self.theme.first_chunk::<10>();
        colors.map_or_else(Theme::default, |c| Theme(*c))
    }
}

/// Reads the theme's colour scheme.
pub(crate) fn theme_colors(xml: &str, part: &str) -> Result<Vec<u32>, Error> {
    let root = xml::root(xml, part)?;
    let mut scheme = None;
    for child in xml::children(xml, &root, part)? {
        if child.local == "themeElements" {
            for c in xml::children(xml, &child, part)? {
                if c.local == "clrScheme" {
                    scheme = Some(c);
                }
            }
        }
    }
    let Some(scheme) = scheme else {
        return Ok(Vec::new());
    };
    let mut by_name = HashMap::new();
    for entry in xml::children(xml, &scheme, part)? {
        for value in xml::children(xml, &entry, part)? {
            let attrs = xml::tag_attrs(value.tag(xml), part)?;
            let hex = match value.local.as_str() {
                "srgbClr" => xml::get(&attrs, "val"),
                "sysClr" => xml::get(&attrs, "lastClr"),
                _ => None,
            };
            if let Some(v) = hex.and_then(|h| u32::from_str_radix(h, 16).ok()) {
                by_name.insert(entry.local.clone(), v & 0xFFFFFF);
            }
        }
    }
    let order = [
        "lt1", "dk1", "lt2", "dk2", "accent1", "accent2", "accent3", "accent4", "accent5",
        "accent6", "hlink", "folHlink",
    ];
    Ok(order
        .iter()
        .map(|n| by_name.get(*n).copied().unwrap_or(0))
        .collect())
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Font {
    bold: bool,
    italic: bool,
    underline: Option<UnderlineKind>,
    script: Script,
    strike: bool,
    color: Option<u32>,
    name: Option<String>,
    size: Option<f64>,
    place: Option<ThemeColor>,
    face: Option<ThemeFace>,
}

/// The attributes of a color.
fn color_attrs(color: u32, place: Option<ThemeColor>) -> String {
    match place {
        Some(c) if c.tint == 0.0 => format!("theme=\"{}\"", c.place),
        Some(c) => format!("theme=\"{}\" tint=\"{}\"", c.place, c.tint),
        None => format!("rgb=\"FF{color:06X}\""),
    }
}

impl Font {
    fn of(style: &Style) -> Font {
        Font {
            bold: style.bold,
            italic: style.italic,
            underline: style.underline.then_some(style.underline_kind),
            script: style.script,
            strike: style.strike,
            color: style.font_color,
            name: style.font_name.clone(),
            size: style.font_size,
            place: style.themed.font,
            face: style.themed.face,
        }
    }
}

/// Schema order of the children of `<font>`.
const FONT_ORDER: &[&str] = &[
    "b",
    "i",
    "strike",
    "condense",
    "extend",
    "outline",
    "shadow",
    "u",
    "vertAlign",
    "sz",
    "color",
    "name",
    "family",
    "charset",
    "scheme",
];

const BORDER_LINES: &[(BorderLine, &str)] = &[
    (BorderLine::Thin, "thin"),
    (BorderLine::Medium, "medium"),
    (BorderLine::Thick, "thick"),
    (BorderLine::Double, "double"),
    (BorderLine::Hair, "hair"),
    (BorderLine::Dotted, "dotted"),
    (BorderLine::Dashed, "dashed"),
    (BorderLine::MediumDashed, "mediumDashed"),
    (BorderLine::DashDot, "dashDot"),
    (BorderLine::MediumDashDot, "mediumDashDot"),
    (BorderLine::DashDotDot, "dashDotDot"),
    (BorderLine::MediumDashDotDot, "mediumDashDotDot"),
    (BorderLine::SlantDashDot, "slantDashDot"),
];

/// What Excel allows.
const MAX_INDENT: u32 = 250;

/// Alignment as read. Values the model has no name for become the nearest
/// one, and stay in the file until the user picks another.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Alignment {
    h: HAlign,
    /// 0 without a side to count from.
    indent: u32,
    v: VAlign,
    wrap: bool,
    turn: Turn,
    shrink: bool,
}

impl Alignment {
    fn read(attrs: &[(String, String)]) -> Alignment {
        let indent = xml::get(attrs, "indent").and_then(|n| n.parse().ok());
        Alignment {
            indent: match xml::get(attrs, "horizontal") {
                Some("left" | "right") => indent.unwrap_or(0).min(MAX_INDENT),
                _ => 0,
            },
            h: match xml::get(attrs, "horizontal") {
                Some("left" | "fill") => HAlign::Left,
                Some("center" | "centerContinuous") => HAlign::Center,
                Some("right") => HAlign::Right,
                Some("justify" | "distributed") => HAlign::Justify,
                _ => HAlign::General,
            },
            v: match xml::get(attrs, "vertical") {
                Some("top" | "justify") => VAlign::Top,
                Some("center" | "distributed") => VAlign::Center,
                _ => VAlign::Bottom,
            },
            wrap: matches!(xml::get(attrs, "wrapText"), Some("1" | "true")),
            turn: named::turn(xml::get(attrs, "textRotation")),
            shrink: matches!(xml::get(attrs, "shrinkToFit"), Some("1" | "true")),
        }
    }

    fn of(style: &Style) -> Alignment {
        Alignment {
            h: style.h_align,
            indent: match style.h_align {
                HAlign::Left | HAlign::Right => style.indent.min(MAX_INDENT),
                _ => 0,
            },
            v: style.v_align,
            wrap: style.wrap,
            turn: style.turn,
            shrink: style.shrink,
        }
    }

    /// The attributes that turn `self` into `wanted`.
    fn changes(self, wanted: Alignment) -> Vec<(&'static str, Option<String>)> {
        let mut out: Vec<(&str, Option<&str>)> = Vec::new();
        if self.h != wanted.h {
            out.push((
                "horizontal",
                match wanted.h {
                    HAlign::General => None,
                    HAlign::Left => Some("left"),
                    HAlign::Center => Some("center"),
                    HAlign::Right => Some("right"),
                    HAlign::Justify => Some("justify"),
                },
            ));
            // An indent only goes with the sides.
            if !matches!(wanted.h, HAlign::Left | HAlign::Right) {
                out.push(("indent", None));
            }
        }
        if self.v != wanted.v {
            out.push((
                "vertical",
                match wanted.v {
                    VAlign::Top => Some("top"),
                    VAlign::Center => Some("center"),
                    VAlign::Bottom => None,
                },
            ));
        }
        if self.wrap != wanted.wrap {
            out.push(("wrapText", wanted.wrap.then_some("1")));
        }
        if self.shrink != wanted.shrink {
            out.push(("shrinkToFit", wanted.shrink.then_some("1")));
        }
        let own = |v: Option<&str>| v.map(str::to_owned);
        let mut out: Vec<_> = out.into_iter().map(|(k, v)| (k, own(v))).collect();
        if self.indent != wanted.indent {
            out.retain(|(k, _)| *k != "indent");
            out.push((
                "indent",
                (wanted.indent > 0).then(|| wanted.indent.to_string()),
            ));
        }
        if self.turn != wanted.turn {
            out.push(("textRotation", named::rotation(wanted.turn)));
        }
        out
    }
}

#[derive(Clone, Copy, Debug)]
struct Xf {
    num_fmt: u32,
    font: usize,
    fill: usize,
    border: usize,
    alignment: Alignment,
    unlocked: bool,
    formula_hidden: bool,
    /// The place of its named style in `cellStyleXfs`.
    named: usize,
}

/// What was read from `styles.xml`.
#[derive(Clone, Debug)]
pub(crate) struct Styles {
    /// The part's text; the template for a file that had none.
    xml: String,
    custom_formats: Vec<(u32, String)>,
    fonts: Vec<Font>,
    /// Color and pattern.
    fills: Vec<(Option<u32>, Option<Pattern>)>,
    /// The colors of the theme among them.
    fill_places: Vec<(Option<ThemeColor>, Option<ThemeColor>)>,
    /// Whether each fill is `patternType="none"`.
    fill_none: Vec<bool>,
    borders: Vec<Borders>,
    line_places: Vec<[Option<ThemeColor>; 4]>,
    xfs: Vec<Xf>,
    named: Vec<named::Named>,
    /// Entries of `cellStyleXfs`.
    style_xfs: Vec<Xf>,
    style_sets: Vec<Sets>,
    /// The formats of conditional formatting, by id.
    pub looks: Vec<Look>,
    /// The colours that theme and index numbers stand for.
    pub palette: Palette,
}

fn flag(attrs: &[(String, String)]) -> bool {
    !matches!(xml::get(attrs, "val"), Some("0" | "false"))
}

impl Styles {
    pub fn parse(text: &str, palette: &Palette) -> Result<(Styles, Palette), Error> {
        let mut styles = Styles {
            xml: text.to_string(),
            custom_formats: Vec::new(),
            fonts: Vec::new(),
            fills: Vec::new(),
            fill_places: Vec::new(),
            fill_none: Vec::new(),
            borders: Vec::new(),
            line_places: Vec::new(),
            xfs: Vec::new(),
            named: Vec::new(),
            style_xfs: Vec::new(),
            style_sets: Vec::new(),
            looks: Vec::new(),
            palette: Palette::default(),
        };
        let mut palette = palette.clone();
        let root = xml::root(text, PART)?;
        let sections = xml::children(text, &root, PART)?;
        // Custom indexed colours apply to everything else, so read them first.
        for s in sections.iter().filter(|s| s.local == "colors") {
            for c in xml::children(text, s, PART)? {
                if c.local == "indexedColors" {
                    palette.indexed.clear();
                    for rgb in xml::children(text, &c, PART)? {
                        let attrs = xml::tag_attrs(rgb.tag(text), PART)?;
                        let v = xml::get(&attrs, "rgb")
                            .and_then(|h| u32::from_str_radix(h, 16).ok())
                            .unwrap_or(0);
                        palette.indexed.push(v & 0xFFFFFF);
                    }
                }
            }
        }
        for s in &sections {
            match s.local.as_str() {
                "numFmts" => {
                    for f in xml::children(text, s, PART)? {
                        let attrs = xml::tag_attrs(f.tag(text), PART)?;
                        if let (Some(id), Some(code)) = (
                            xml::get(&attrs, "numFmtId").and_then(|v| v.trim().parse().ok()),
                            xml::get(&attrs, "formatCode"),
                        ) {
                            styles.custom_formats.push((id, code.to_string()));
                        }
                    }
                }
                "fonts" => {
                    for f in xml::children(text, s, PART)? {
                        let mut font = Font::default();
                        for c in xml::children(text, &f, PART)? {
                            let attrs = xml::tag_attrs(c.tag(text), PART)?;
                            match c.local.as_str() {
                                "b" => font.bold = flag(&attrs),
                                "i" => font.italic = flag(&attrs),
                                "u" => font.underline = lines::underline(&attrs),
                                "vertAlign" => font.script = lines::script(&attrs),
                                "strike" => font.strike = flag(&attrs),
                                "color" => {
                                    font.color = palette.color(&attrs);
                                    font.place = palette.place(&attrs);
                                }
                                "scheme" => {
                                    font.face = match xml::get(&attrs, "val") {
                                        Some("major") => Some(ThemeFace::Major),
                                        Some("minor") => Some(ThemeFace::Minor),
                                        _ => None,
                                    };
                                }
                                "name" => {
                                    font.name = xml::get(&attrs, "val")
                                        .filter(|n| !n.is_empty())
                                        .map(str::to_string);
                                }
                                "sz" => {
                                    font.size = xml::get(&attrs, "val")
                                        .and_then(|v| v.trim().parse::<f64>().ok())
                                        .filter(|v| (1.0..=409.0).contains(v));
                                }
                                _ => {}
                            }
                        }
                        styles.fonts.push(font);
                    }
                }
                "fills" => {
                    for f in xml::children(text, s, PART)? {
                        let mut color = None;
                        let mut over = None;
                        let mut none = false;
                        let mut places = (None, None);
                        for p in xml::children(text, &f, PART)? {
                            if p.local != "patternFill" {
                                continue;
                            }
                            let attrs = xml::tag_attrs(p.tag(text), PART)?;
                            let pattern = xml::get(&attrs, "patternType").unwrap_or("none");
                            none = pattern == "none";
                            if let Some(kind) = named::pattern_kind(pattern) {
                                let mut lines = None;
                                for c in xml::children(text, &p, PART)? {
                                    let attrs = xml::tag_attrs(c.tag(text), PART)?;
                                    match c.local.as_str() {
                                        "fgColor" => {
                                            lines = palette.color(&attrs);
                                            places.1 = palette.place(&attrs);
                                        }
                                        "bgColor" => {
                                            color = palette.color(&attrs);
                                            places.0 = palette.place(&attrs);
                                        }
                                        _ => {}
                                    }
                                }
                                over = Some(Pattern { kind, color: lines });
                            }
                            if pattern == "solid" {
                                for c in xml::children(text, &p, PART)? {
                                    if c.local == "fgColor" {
                                        let attrs = xml::tag_attrs(c.tag(text), PART)?;
                                        color = palette.color(&attrs);
                                        places.0 = palette.place(&attrs);
                                    }
                                }
                            }
                        }
                        styles.fills.push((color, over));
                        styles.fill_places.push(places);
                        styles.fill_none.push(none);
                    }
                }
                "borders" => {
                    for b in xml::children(text, s, PART)? {
                        let mut borders = Borders::default();
                        let mut places = [None; 4];
                        let own = xml::tag_attrs(b.tag(text), PART)?;
                        for side in xml::children(text, &b, PART)? {
                            let attrs = xml::tag_attrs(side.tag(text), PART)?;
                            let line = xml::get(&attrs, "style").and_then(|v| {
                                BORDER_LINES.iter().find(|(_, n)| *n == v).map(|(l, _)| *l)
                            });
                            let Some(line) = line else { continue };
                            let mut color = None;
                            for c in xml::children(text, &side, PART)? {
                                if c.local == "color" {
                                    let attrs = xml::tag_attrs(c.tag(text), PART)?;
                                    color = palette.color(&attrs);
                                    let place =
                                        SIDES.iter().position(|s| s.contains(&&*side.local));
                                    if let Some(i) = place {
                                        places[i] = palette.place(&attrs);
                                    }
                                }
                            }
                            if let Some(slot) = side_of(&mut borders, &side.local) {
                                *slot = Some(Border { line, color });
                            } else if side.local == "diagonal" {
                                borders.diagonal = lines::diagonal(Border { line, color }, &own);
                            }
                        }
                        styles.borders.push(borders);
                        styles.line_places.push(places);
                    }
                }
                "cellStyles" => styles.named = named::read(text, s)?,
                "cellXfs" | "cellStyleXfs" => {
                    for x in xml::children(text, s, PART)? {
                        let mut alignment = Alignment::default();
                        let (mut unlocked, mut formula_hidden) = (false, false);
                        for c in xml::children(text, &x, PART)? {
                            let attrs = xml::tag_attrs(c.tag(text), PART)?;
                            match c.local.as_str() {
                                "alignment" => alignment = Alignment::read(&attrs),
                                "protection" => {
                                    let is =
                                        |name| xml::get(&attrs, name).map(|v| is_true(Some(v)));
                                    unlocked = is("locked") == Some(false);
                                    formula_hidden = is("hidden") == Some(true);
                                }
                                _ => {}
                            }
                        }
                        let attrs = xml::tag_attrs(x.tag(text), PART)?;
                        let num = |name| {
                            xml::get(&attrs, name)
                                .and_then(|v| v.trim().parse::<u32>().ok())
                                .unwrap_or(0)
                        };
                        let xf = Xf {
                            num_fmt: num("numFmtId"),
                            font: num("fontId") as usize,
                            fill: num("fillId") as usize,
                            border: num("borderId") as usize,
                            alignment,
                            unlocked,
                            formula_hidden,
                            named: num("xfId") as usize,
                        };
                        match s.local.as_str() {
                            "cellXfs" => styles.xfs.push(xf),
                            _ => {
                                styles.style_xfs.push(xf);
                                styles.style_sets.push(named::sets(&attrs));
                            }
                        }
                    }
                }
                "dxfs" => {
                    for x in xml::children(text, s, PART)? {
                        let read = look::read(text, &x, &palette, &styles.custom_formats);
                        styles.looks.push(read?);
                    }
                }
                _ => {}
            }
        }
        styles.palette = palette.clone();
        Ok((styles, palette))
    }

    /// The template, for a package without `styles.xml`.
    pub fn template(palette: &Palette) -> Styles {
        let (styles, _) = Styles::parse(TEMPLATE, palette)
            .unwrap_or_else(|_| unreachable!("the template is valid"));
        styles
    }

    pub fn text(&self) -> &str {
        &self.xml
    }

    /// The styles of the file in another theme. What conditional formatting
    /// gives stays as it was read, for comparing with the sheets.
    pub fn in_design(&self, was: &doc::Theme, now: &doc::Theme) -> Result<Styles, Error> {
        let renamed = crate::page_setup_theme::rename_faces(&self.xml, was, now)?;
        let text = renamed.as_deref().unwrap_or(&self.xml);
        let palette = Palette {
            indexed: self.palette.indexed.clone(),
            ..Palette::of(now)
        };
        let (mut styles, _) = Styles::parse(text, &palette)?;
        styles.looks.clone_from(&self.looks);
        Ok(styles)
    }

    pub fn xf_count(&self) -> usize {
        self.xfs.len()
    }

    pub fn format_code(&self, id: u32) -> String {
        if let Some((_, code)) = self.custom_formats.iter().find(|(i, _)| *i == id) {
            return code.clone();
        }
        BUILT_IN
            .iter()
            .find(|(i, _)| *i == id)
            .map_or("General", |(_, c)| c)
            .to_string()
    }

    fn style_of(&self, xf: &Xf) -> Style {
        let font = self.fonts.get(xf.font).cloned().unwrap_or_default();
        let (fill_color, pattern) = self.fills.get(xf.fill).copied().unwrap_or_default();
        Style {
            number_format: self.format_code(xf.num_fmt),
            bold: font.bold,
            italic: font.italic,
            font_color: font.color,
            fill_color,
            pattern,
            font_name: font.name,
            font_size: font.size,
            underline: font.underline.is_some(),
            underline_kind: font.underline.unwrap_or_default(),
            script: font.script,
            strike: font.strike,
            h_align: xf.alignment.h,
            indent: xf.alignment.indent,
            v_align: xf.alignment.v,
            wrap: xf.alignment.wrap,
            borders: self.borders.get(xf.border).copied().unwrap_or_default(),
            unlocked: xf.unlocked,
            formula_hidden: xf.formula_hidden,
            turn: xf.alignment.turn,
            shrink: xf.alignment.shrink,
            cell_style: self.name_of(xf.named),
            themed: Themed {
                font: font.place,
                fill: self.fill_places.get(xf.fill).and_then(|p| p.0),
                pattern: self.fill_places.get(xf.fill).and_then(|p| p.1),
                lines: self.line_places.get(xf.border).copied().unwrap_or_default(),
                face: font.face,
            },
        }
    }

    /// `style` with the default font spelled out where it names none.
    fn resolved(&self, style: &Style) -> Style {
        let normal = self.xfs.first().and_then(|x| self.fonts.get(x.font));
        let mut style = style.clone();
        if style.font_name.is_none() {
            let name = normal.and_then(|f| f.name.clone());
            style.font_name = Some(name.unwrap_or_else(|| DEFAULT_FONT_NAME.to_string()));
            style.themed.face = normal.and_then(|f| f.face);
        }
        if style.font_size.is_none() {
            style.font_size = normal.and_then(|f| f.size).or(Some(DEFAULT_FONT_SIZE));
        }
        style.themed = self.palette.themed(&style);
        style
    }

    /// One [`Style`] per cell format, so a cell's `s` is its `StyleId`.
    pub fn model(&self) -> Vec<Style> {
        let mut out: Vec<Style> = self.xfs.iter().map(|x| self.style_of(x)).collect();
        if out.is_empty() {
            out.push(Style {
                number_format: "General".into(),
                ..Style::default()
            });
        }
        out
    }
}

/// The names of the sides, in the order of [`Themed::lines`].
const SIDES: [[&str; 2]; 4] = [
    ["left", "start"],
    ["right", "end"],
    ["top", "top"],
    ["bottom", "bottom"],
];

fn side_of<'a>(borders: &'a mut Borders, name: &str) -> Option<&'a mut Option<Border>> {
    match name {
        "left" | "start" => Some(&mut borders.left),
        "right" | "end" => Some(&mut borders.right),
        "top" => Some(&mut borders.top),
        "bottom" => Some(&mut borders.bottom),
        _ => None,
    }
}

/// Whether two styles look the same; an empty number format is General.
pub(crate) fn same_style(a: &Style, b: &Style) -> bool {
    let general = |s: &str| s.is_empty() || s.eq_ignore_ascii_case("general");
    let formats = a.number_format == b.number_format
        || (general(&a.number_format) && general(&b.number_format));
    formats
        && Font::of(a) == Font::of(b)
        && (a.fill_color, a.pattern) == (b.fill_color, b.pattern)
        && a.cell_style == b.cell_style
        && Alignment::of(a) == Alignment::of(b)
        && a.borders == b.borders
        && a.themed == b.themed
        && (a.unlocked, a.formula_hidden) == (b.unlocked, b.formula_hidden)
}

/// Color, pattern, and their places in the theme.
type Fill = (
    Option<u32>,
    Option<Pattern>,
    Option<ThemeColor>,
    Option<ThemeColor>,
);
type Lines = [Option<ThemeColor>; 4];

fn fill_of(style: &Style) -> Fill {
    let t = &style.themed;
    (style.fill_color, style.pattern, t.fill, t.pattern)
}

/// Builds the new `styles.xml` from the cell formats the sheets ask for.
pub(crate) struct StyleWriter<'a> {
    styles: &'a Styles,
    model: &'a [Style],
    /// Per original format: the model changed it, so it is rewritten.
    changed: Vec<bool>,
    new_formats: Vec<(u32, String)>,
    new_fonts: Vec<String>,
    new_fills: Vec<String>,
    new_borders: Vec<String>,
    new_xfs: Vec<String>,
    new_looks: Vec<(Look, String)>,
    new_named: named::New,
    replaced_xfs: BTreeMap<usize, String>,
    derived: HashMap<(usize, usize), u32>,
    /// By the font derived from and the wanted font's debug text.
    fonts_made: HashMap<(usize, String), usize>,
    fills_made: Vec<(Fill, usize)>,
    borders_made: Vec<((usize, Borders, Lines), usize)>,
    /// The `<xf>` elements of `cellXfs`, as written.
    xf_text: Vec<String>,
    font_nodes: Vec<Node>,
    border_nodes: Vec<Node>,
    prefix: String,
}

impl<'a> StyleWriter<'a> {
    pub fn new(styles: &'a Styles, baseline: &[Style], model: &'a [Style]) -> Result<Self, Error> {
        let text = styles.xml.as_str();
        let root = xml::root(text, PART)?;
        let sections = xml::children(text, &root, PART)?;
        let mut xf_text = Vec::new();
        let mut font_nodes = Vec::new();
        let mut border_nodes = Vec::new();
        for s in &sections {
            match s.local.as_str() {
                "cellXfs" => {
                    for x in xml::children(text, s, PART)? {
                        xf_text.push(text[x.range()].to_string());
                    }
                }
                "fonts" => font_nodes = xml::children(text, s, PART)?,
                "borders" => border_nodes = xml::children(text, s, PART)?,
                _ => {}
            }
        }
        let changed = (0..styles.xfs.len())
            .map(|i| match (model.get(i), baseline.get(i)) {
                (Some(m), Some(b)) => !same_style(m, b),
                _ => false,
            })
            .collect();
        let mut writer = StyleWriter {
            styles,
            model,
            changed,
            new_formats: Vec::new(),
            new_fonts: Vec::new(),
            new_fills: Vec::new(),
            new_borders: Vec::new(),
            new_xfs: Vec::new(),
            new_looks: Vec::new(),
            new_named: named::New::default(),
            replaced_xfs: BTreeMap::new(),
            derived: HashMap::new(),
            fonts_made: HashMap::new(),
            fills_made: Vec::new(),
            borders_made: Vec::new(),
            xf_text,
            font_nodes,
            border_nodes,
            prefix: root.prefix.clone(),
        };
        for i in 0..writer.changed.len() {
            if writer.changed[i] {
                let text = writer.derive(i, &model[i])?;
                writer.replaced_xfs.insert(i, text);
            }
        }
        Ok(writer)
    }

    /// The `s` to write for a cell with model style `style`. `original` is
    /// the cell's format in the file, if it was there: a new format is
    /// derived from it, so borders and alignment stay.
    pub fn xf_for(&mut self, style: usize, original: Option<usize>) -> Result<u32, Error> {
        let n = self.styles.xfs.len();
        if style < n && (original.is_none() || original == Some(style)) {
            return Ok(style as u32);
        }
        let base = original
            .filter(|o| *o < n)
            .unwrap_or(if style < n { style } else { 0 });
        let Some(model) = self.model.get(style) else {
            return Ok(0);
        };
        let current = |s: &Styles| s.resolved(&s.style_of(&s.xfs[base]));
        if base < n && same_style(&self.styles.resolved(model), &current(self.styles)) {
            return Ok(base as u32);
        }
        if let Some(id) = self.derived.get(&(base, style)) {
            return Ok(*id);
        }
        let text = self.derive(base, model)?;
        // The model's own format may already be exactly this.
        if style < n && !self.changed[style] && self.xf_text.get(style) == Some(&text) {
            return Ok(style as u32);
        }
        let id = (n + self.new_xfs.len()) as u32;
        self.new_xfs.push(text);
        self.derived.insert((base, style), id);
        Ok(id)
    }

    /// An `<xf>` that is format `base` with the model's attributes.
    fn derive(&mut self, base: usize, model: &Style) -> Result<String, Error> {
        let p = self.prefix.clone();
        let xf = self.styles.xfs.get(base).copied().unwrap_or(Xf {
            num_fmt: 0,
            font: 0,
            fill: 0,
            border: 0,
            alignment: Alignment::default(),
            unlocked: false,
            formula_hidden: false,
            named: 0,
        });
        let current = &self.styles.resolved(&self.styles.style_of(&xf));
        let model = &self.styles.resolved(model);
        let mut changes: Vec<(&str, Option<String>)> = Vec::new();
        let general = |s: &str| s.is_empty() || s.eq_ignore_ascii_case("general");
        let same_format = current.number_format == model.number_format
            || (general(&current.number_format) && general(&model.number_format));
        if !same_format {
            let id = self.format_id(&model.number_format);
            changes.push(("numFmtId", Some(id.to_string())));
            changes.push(("applyNumberFormat", Some("1".into())));
        }
        if Font::of(current) != Font::of(model) {
            let id = self.font_id(xf.font, Font::of(current), Font::of(model))?;
            changes.push(("fontId", Some(id.to_string())));
            changes.push(("applyFont", Some("1".into())));
        }
        if current.cell_style != model.cell_style {
            let id = self.named_id(model.cell_style.as_deref())?;
            changes.push(("xfId", Some(id.to_string())));
        }
        if fill_of(current) != fill_of(model) {
            let id = self.fill_id(fill_of(model));
            changes.push(("fillId", Some(id.to_string())));
            changes.push(("applyFill", Some("1".into())));
        }
        if (current.borders, current.themed.lines) != (model.borders, model.themed.lines) {
            let id = self.border_id(xf.border, model.borders, model.themed.lines)?;
            changes.push(("borderId", Some(id.to_string())));
            changes.push(("applyBorder", Some("1".into())));
        }
        let alignment = Alignment::of(current).changes(Alignment::of(model));
        let alignment: Vec<(&str, Option<&str>)> =
            alignment.iter().map(|(k, v)| (*k, v.as_deref())).collect();
        if !alignment.is_empty() {
            changes.push(("applyAlignment", Some("1".into())));
        }
        let mut protection: Vec<(&str, Option<&str>)> = Vec::new();
        if current.unlocked != model.unlocked {
            protection.push(("locked", model.unlocked.then_some("0")));
        }
        if current.formula_hidden != model.formula_hidden {
            protection.push(("hidden", model.formula_hidden.then_some("1")));
        }
        if !protection.is_empty() {
            changes.push(("applyProtection", Some("1".into())));
        }
        let blank =
            format!("<{p}xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/>");
        let original = self.xf_text.get(base).unwrap_or(&blank);
        if changes.is_empty() {
            return Ok(original.clone());
        }
        let node = xml::root(original, PART)?;
        let refs: Vec<(&str, Option<&str>)> =
            changes.iter().map(|(k, v)| (*k, v.as_deref())).collect();
        let tag = xml::set_attrs(node.tag(original), &refs, PART)?;
        if alignment.is_empty() && protection.is_empty() {
            return Ok(format!("{tag}{}", &original[node.tag_end..]));
        }
        let mut body = String::new();
        let children = xml::children(original, &node, PART)?;
        // The schema has them in this order.
        for (name, set) in [("alignment", &alignment), ("protection", &protection)] {
            let old = children.iter().find(|c| c.local == name);
            let bare = format!("<{p}{name}/>");
            let element = xml::set_attrs(old.map_or(&bare, |c| c.tag(original)), set, PART)?;
            if !xml::tag_attrs(&element, PART)?.is_empty() {
                body.push_str(element.trim_end_matches("/>").trim_end_matches('>'));
                body.push_str("/>");
            }
        }
        for c in &children {
            if !matches!(c.local.as_str(), "alignment" | "protection") {
                body.push_str(&original[c.range()]);
            }
        }
        let open = tag.trim_end_matches("/>").trim_end_matches('>');
        Ok(if body.is_empty() {
            format!("{open}/>")
        } else {
            format!("{open}>{body}</{p}xf>")
        })
    }

    pub fn format_id(&mut self, code: &str) -> u32 {
        if code.is_empty() || code.eq_ignore_ascii_case("general") {
            return 0;
        }
        if let Some(id) = writable_built_in(code) {
            return id;
        }
        let all = self.styles.custom_formats.iter().chain(&self.new_formats);
        if let Some((id, _)) = all.clone().find(|(_, c)| c == code) {
            return *id;
        }
        let id = all
            .map(|(id, _)| id.saturating_add(1))
            .max()
            .unwrap_or(164)
            .max(164);
        self.new_formats.push((id, code.to_string()));
        id
    }

    /// Font `base`, which reads as `current`, with what differs in `wanted`.
    fn font_id(&mut self, base: usize, current: Font, wanted: Font) -> Result<usize, Error> {
        let key = (base, format!("{wanted:?}"));
        if let Some(id) = self.fonts_made.get(&key) {
            return Ok(*id);
        }
        let p = &self.prefix;
        let text = self.styles.xml.as_str();
        // Only what changed is replaced: a theme colour with its tint, a
        // double underline or the theme font stay otherwise.
        let mut replaced: Vec<&str> = Vec::new();
        let mut children: Vec<(String, String)> = Vec::new();
        let mut put = |local: &str, attr: String| {
            children.push((local.to_string(), format!("<{p}{local}{attr}/>")));
        };
        for (name, was, on) in [
            ("b", current.bold, wanted.bold),
            ("i", current.italic, wanted.italic),
            ("strike", current.strike, wanted.strike),
        ] {
            if was != on {
                replaced.push(name);
                if on {
                    put(name, String::new());
                }
            }
        }
        if current.underline != wanted.underline {
            replaced.push("u");
            if let Some(kind) = wanted.underline {
                put("u", lines::underline_attr(kind));
            }
        }
        if current.script != wanted.script {
            replaced.push("vertAlign");
            if let Some(attr) = lines::script_attr(wanted.script) {
                put("vertAlign", attr);
            }
        }
        if (current.color, current.place) != (wanted.color, wanted.place) {
            replaced.push("color");
            if let Some(c) = wanted.color {
                put("color", format!(" {}", color_attrs(c, wanted.place)));
            }
        }
        if current.size != wanted.size {
            replaced.push("sz");
            if let Some(size) = wanted.size {
                put("sz", format!(" val=\"{}\"", xml::number(size)));
            }
        }
        if (&current.name, current.face) != (&wanted.name, wanted.face) {
            replaced.extend(["name", "family", "charset", "scheme"]);
            if let Some(name) = &wanted.name {
                put("name", format!(" val=\"{}\"", xml::escape_attr(name)));
            }
            if let Some(face) = wanted.face {
                let face = match face {
                    ThemeFace::Major => "major",
                    ThemeFace::Minor => "minor",
                };
                put("scheme", format!(" val=\"{face}\""));
            }
        }
        if let Some(node) = self.font_nodes.get(base) {
            for c in xml::children(text, node, PART)? {
                if !replaced.contains(&c.local.as_str()) {
                    children.push((c.local.clone(), text[c.range()].to_string()));
                }
            }
        }
        children.sort_by_key(|(local, _)| {
            FONT_ORDER
                .iter()
                .position(|n| n == local)
                .unwrap_or(FONT_ORDER.len())
        });
        let body: String = children.into_iter().map(|(_, xml)| xml).collect();
        let id = self.styles.fonts.len() + self.new_fonts.len();
        self.new_fonts.push(format!("<{p}font>{body}</{p}font>"));
        self.fonts_made.insert(key, id);
        Ok(id)
    }

    /// Border `base` with the sides that differ in `wanted`; its other lines
    /// stay.
    fn border_id(&mut self, base: usize, wanted: Borders, places: Lines) -> Result<usize, Error> {
        let key = (base, wanted, places);
        if let Some((_, id)) = self.borders_made.iter().find(|(k, _)| *k == key) {
            return Ok(*id);
        }
        let old_places = self.styles.line_places.get(base).copied();
        let old_places = old_places.unwrap_or_default();
        let p = &self.prefix;
        let text = self.styles.xml.as_str();
        let mut current = self.styles.borders.get(base).copied().unwrap_or_default();
        let node = self.border_nodes.get(base);
        let children = match node {
            Some(n) => xml::children(text, n, PART)?,
            None => Vec::new(),
        };
        let mut wanted_sides = wanted;
        let mut body = String::new();
        for (i, [name, alias]) in SIDES.into_iter().enumerate() {
            let was = side_of(&mut current, name).and_then(|b| *b);
            let now = side_of(&mut wanted_sides, name).and_then(|b| *b);
            let old = children
                .iter()
                .find(|c| c.local == name || c.local == alias);
            match (old, now) {
                (Some(c), _) if (was, old_places[i]) == (now, places[i]) => {
                    body.push_str(&text[c.range()])
                }
                (_, None) => body.push_str(&format!("<{p}{name}/>")),
                (_, Some(b)) => {
                    let line = BORDER_LINES
                        .iter()
                        .find(|(l, _)| *l == b.line)
                        .map_or("thin", |(_, n)| n);
                    let color = match b.color {
                        Some(c) => color_attrs(c, places[i]),
                        None => "auto=\"1\"".to_string(),
                    };
                    body.push_str(&format!(
                        "<{p}{name} style=\"{line}\"><{p}color {color}/></{p}{name}>"
                    ));
                }
            }
        }
        let mut tag = node.map_or(format!("<{p}border>"), |n| n.tag(text).to_string());
        let redrawn = current.diagonal != wanted.diagonal;
        if redrawn {
            let (element, attrs) = lines::written(p, wanted.diagonal);
            body.push_str(&element);
            tag = xml::set_attrs(&tag, &attrs, PART)?;
        }
        for c in children
            .iter()
            .filter(|c| side_of(&mut current, &c.local).is_none())
            .filter(|c| !(redrawn && c.local == "diagonal"))
        {
            body.push_str(&text[c.range()]);
        }
        let open = tag.trim_end_matches("/>").trim_end_matches('>');
        let id = self.styles.borders.len() + self.new_borders.len();
        self.new_borders.push(format!("{open}>{body}</{p}border>"));
        self.borders_made.push((key, id));
        Ok(id)
    }

    fn fill_id(&mut self, fill: Fill) -> usize {
        if let Some((_, id)) = self.fills_made.iter().find(|(f, _)| *f == fill) {
            return *id;
        }
        let (color, over, place, over_place) = fill;
        let existing = match color {
            _ if over.is_some() => None,
            None => self.styles.fill_none.iter().position(|n| *n),
            Some(_) => None,
        };
        let id = existing.unwrap_or_else(|| {
            let p = &self.prefix;
            let pattern = match color {
                _ if over.is_some() => named::pattern_fill(p, color, over, [over_place, place]),
                Some(c) => format!(
                    "<{p}patternFill patternType=\"solid\"><{p}fgColor {}/><{p}bgColor indexed=\"64\"/></{p}patternFill>",
                    color_attrs(c, place)
                ),
                None => format!("<{p}patternFill patternType=\"none\"/>"),
            };
            self.new_fills.push(format!("<{p}fill>{pattern}</{p}fill>"));
            self.styles.fills.len() + self.new_fills.len() - 1
        });
        self.fills_made.push((fill, id));
        id
    }

    /// The `dxfId` of a look.
    pub fn look_id(&mut self, look: &Look) -> usize {
        let new = self.new_looks.iter().map(|(l, _)| l);
        if let Some(id) = self.styles.looks.iter().chain(new).position(|l| l == look) {
            return id;
        }
        let format = look.number_format.as_ref().map(|code| self.format_id(code));
        let text = look::write(&self.prefix, look, format);
        self.new_looks.push((look.clone(), text));
        self.styles.looks.len() + self.new_looks.len() - 1
    }

    /// The new part text, or `None` when nothing changed.
    pub fn finish(self) -> Result<Option<String>, Error> {
        if self.new_formats.is_empty()
            && self.new_fonts.is_empty()
            && self.new_fills.is_empty()
            && self.new_borders.is_empty()
            && self.new_xfs.is_empty()
            && self.new_looks.is_empty()
            && self.new_named.is_empty()
            && self.replaced_xfs.is_empty()
        {
            return Ok(None);
        }
        let text = self.styles.xml.as_str();
        let root = xml::root(text, PART)?;
        let sections = xml::children(text, &root, PART)?;
        let p = &self.prefix;
        let mut edits = Vec::new();
        let formats: Vec<String> = self
            .new_formats
            .iter()
            .map(|(id, code)| {
                format!(
                    "<{p}numFmt numFmtId=\"{id}\" formatCode=\"{}\"/>",
                    xml::escape_attr(code)
                )
            })
            .collect();
        let xf_total = self.styles.xfs.len() + self.new_xfs.len();
        let looks: Vec<String> = self.new_looks.iter().map(|(_, xml)| xml.clone()).collect();
        let plans: [(&str, &[String], usize); 8] = [
            (
                "cellStyleXfs",
                &self.new_named.xfs,
                self.styles.style_xfs.len() + self.new_named.xfs.len(),
            ),
            (
                "cellStyles",
                &self.new_named.styles,
                self.styles.named.len() + self.new_named.styles.len(),
            ),
            (
                "numFmts",
                &formats,
                self.styles.custom_formats.len() + formats.len(),
            ),
            (
                "fonts",
                &self.new_fonts,
                self.styles.fonts.len() + self.new_fonts.len(),
            ),
            (
                "fills",
                &self.new_fills,
                self.styles.fills.len() + self.new_fills.len(),
            ),
            (
                "borders",
                &self.new_borders,
                self.styles.borders.len() + self.new_borders.len(),
            ),
            ("cellXfs", &self.new_xfs, xf_total),
            ("dxfs", &looks, self.styles.looks.len() + looks.len()),
        ];
        let mut new_root = None;
        for (name, added, count) in plans {
            let replacing = name == "cellXfs" && !self.replaced_xfs.is_empty();
            if added.is_empty() && !replacing {
                continue;
            }
            let count = count.to_string();
            match sections.iter().find(|s| s.local == name) {
                Some(s) => {
                    let tag = xml::set_attrs(s.tag(text), &[("count", Some(&count))], PART)?;
                    let tag = if s.empty {
                        format!("{}>", tag.trim_end_matches("/>"))
                    } else {
                        tag
                    };
                    let mut body = String::new();
                    if replacing {
                        for (i, x) in xml::children(text, s, PART)?.iter().enumerate() {
                            match self.replaced_xfs.get(&i) {
                                Some(new) => body.push_str(new),
                                None => body.push_str(&text[x.range()]),
                            }
                        }
                    } else if !s.empty {
                        body.push_str(&text[s.inner()]);
                    }
                    body.push_str(&added.concat());
                    edits.push((s.range(), format!("{tag}{body}</{p}{name}>")));
                }
                None => {
                    let at = xml::insert_at(&root, &sections, ORDER, name);
                    let element = format!(
                        "<{p}{name} count=\"{count}\">{}</{p}{name}>",
                        added.concat()
                    );
                    if root.empty {
                        new_root.get_or_insert_with(String::new).push_str(&element);
                    } else {
                        edits.push((at..at, element));
                    }
                }
            }
        }
        if let Some(body) = new_root {
            let tag = root.tag(text).trim_end_matches("/>").to_string();
            let local = format!("{p}styleSheet");
            edits.push((root.range(), format!("{tag}>{body}</{local}>")));
        }
        Ok(Some(xml::splice(text, edits)))
    }
}
