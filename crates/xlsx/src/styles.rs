//! `styles.xml`: cell formats read into [`Style`], and written back as a
//! patch that keeps what the model does not know (borders, alignment, font
//! names and sizes, protection).

use std::collections::{BTreeMap, HashMap};

use ed_model::sheet::Style;

use crate::Error;
use crate::xml::{self, Node};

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
    "<fonts count=\"1\"><font><sz val=\"11\"/><name val=\"Calibri\"/><family val=\"2\"/></font></fonts>",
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
        "_(\"$\"* #,##0.00_)_(\"$\"* \\(#,##0.00\\)_(\"$\"* \"-\"??_)_(@_)",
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
}

impl Palette {
    fn color(&self, attrs: &[(String, String)]) -> Option<u32> {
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

/// Excel's tint: a lightness change in HLS space. Excel works in whole
/// numbers on a 0-240 scale (the Windows colour dialog's), and its results
/// differ from floating-point HSL in the last bit, so this does the same.
pub(crate) fn apply_tint(rgb: u32, tint: f64) -> u32 {
    if tint == 0.0 || !tint.is_finite() {
        return rgb;
    }
    let (h, l, s) = rgb_to_hls(rgb);
    let lf = l as f64;
    let l = if tint < 0.0 {
        lf * (1.0 + tint)
    } else {
        lf * (1.0 - tint) + HLS_MAX as f64 * tint
    };
    hls_to_rgb(h, (l.floor() as i64).clamp(0, HLS_MAX), s)
}

const HLS_MAX: i64 = 240;
const RGB_MAX: i64 = 255;

fn rgb_to_hls(rgb: u32) -> (i64, i64, i64) {
    let r = i64::from((rgb >> 16) & 0xFF);
    let g = i64::from((rgb >> 8) & 0xFF);
    let b = i64::from(rgb & 0xFF);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = ((max + min) * HLS_MAX + RGB_MAX) / (2 * RGB_MAX);
    if max == min {
        return (HLS_MAX * 2 / 3, l, 0);
    }
    let s = if l <= HLS_MAX / 2 {
        ((max - min) * HLS_MAX + (max + min) / 2) / (max + min)
    } else {
        ((max - min) * HLS_MAX + (2 * RGB_MAX - max - min) / 2) / (2 * RGB_MAX - max - min)
    };
    let delta = |c: i64| ((max - c) * (HLS_MAX / 6) + (max - min) / 2) / (max - min);
    let mut h = if r == max {
        delta(b) - delta(g)
    } else if g == max {
        HLS_MAX / 3 + delta(r) - delta(b)
    } else {
        2 * HLS_MAX / 3 + delta(g) - delta(r)
    };
    if h < 0 {
        h += HLS_MAX;
    }
    if h > HLS_MAX {
        h -= HLS_MAX;
    }
    (h, l, s)
}

fn hls_to_rgb(h: i64, l: i64, s: i64) -> u32 {
    let byte = |v: i64| v.clamp(0, 255) as u32;
    if s == 0 {
        let v = byte(l * RGB_MAX / HLS_MAX);
        return (v << 16) | (v << 8) | v;
    }
    let m2 = if l <= HLS_MAX / 2 {
        (l * (HLS_MAX + s) + HLS_MAX / 2) / HLS_MAX
    } else {
        l + s - (l * s + HLS_MAX / 2) / HLS_MAX
    };
    let m1 = 2 * l - m2;
    let hue = |mut h: i64| {
        if h < 0 {
            h += HLS_MAX;
        }
        if h > HLS_MAX {
            h -= HLS_MAX;
        }
        let n = if h < HLS_MAX / 6 {
            m1 + ((m2 - m1) * h + HLS_MAX / 12) / (HLS_MAX / 6)
        } else if h < HLS_MAX / 2 {
            m2
        } else if h < HLS_MAX * 2 / 3 {
            m1 + ((m2 - m1) * (HLS_MAX * 2 / 3 - h) + HLS_MAX / 12) / (HLS_MAX / 6)
        } else {
            m1
        };
        byte((n * RGB_MAX + HLS_MAX / 2) / HLS_MAX)
    };
    (hue(h + HLS_MAX / 3) << 16) | (hue(h) << 8) | hue(h - HLS_MAX / 3)
}

#[derive(Clone, Debug, PartialEq)]
struct Font {
    bold: bool,
    italic: bool,
    color: Option<u32>,
}

#[derive(Clone, Copy, Debug)]
struct Xf {
    num_fmt: u32,
    font: usize,
    fill: usize,
}

/// What was read from `styles.xml`.
#[derive(Clone, Debug)]
pub(crate) struct Styles {
    /// The part's text; the template for a file that had none.
    xml: String,
    custom_formats: Vec<(u32, String)>,
    fonts: Vec<Font>,
    fills: Vec<Option<u32>>,
    /// Whether each fill is `patternType="none"`.
    fill_none: Vec<bool>,
    xfs: Vec<Xf>,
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
            fill_none: Vec::new(),
            xfs: Vec::new(),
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
                        let mut font = Font {
                            bold: false,
                            italic: false,
                            color: None,
                        };
                        for c in xml::children(text, &f, PART)? {
                            let attrs = xml::tag_attrs(c.tag(text), PART)?;
                            match c.local.as_str() {
                                "b" => font.bold = flag(&attrs),
                                "i" => font.italic = flag(&attrs),
                                "color" => font.color = palette.color(&attrs),
                                _ => {}
                            }
                        }
                        styles.fonts.push(font);
                    }
                }
                "fills" => {
                    for f in xml::children(text, s, PART)? {
                        let mut color = None;
                        let mut none = false;
                        for p in xml::children(text, &f, PART)? {
                            if p.local != "patternFill" {
                                continue;
                            }
                            let attrs = xml::tag_attrs(p.tag(text), PART)?;
                            let pattern = xml::get(&attrs, "patternType").unwrap_or("none");
                            none = pattern == "none";
                            if pattern == "solid" {
                                for c in xml::children(text, &p, PART)? {
                                    if c.local == "fgColor" {
                                        let attrs = xml::tag_attrs(c.tag(text), PART)?;
                                        color = palette.color(&attrs);
                                    }
                                }
                            }
                        }
                        styles.fills.push(color);
                        styles.fill_none.push(none);
                    }
                }
                "cellXfs" => {
                    for x in xml::children(text, s, PART)? {
                        let attrs = xml::tag_attrs(x.tag(text), PART)?;
                        let num = |name| {
                            xml::get(&attrs, name)
                                .and_then(|v| v.trim().parse::<u32>().ok())
                                .unwrap_or(0)
                        };
                        styles.xfs.push(Xf {
                            num_fmt: num("numFmtId"),
                            font: num("fontId") as usize,
                            fill: num("fillId") as usize,
                        });
                    }
                }
                _ => {}
            }
        }
        Ok((styles, palette))
    }

    /// The template, for a package without `styles.xml`.
    pub fn template() -> Styles {
        let (styles, _) = Styles::parse(TEMPLATE, &Palette::default())
            .unwrap_or_else(|_| unreachable!("the template is valid"));
        styles
    }

    pub fn xf_count(&self) -> usize {
        self.xfs.len()
    }

    fn format_code(&self, id: u32) -> String {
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
        let font = self.fonts.get(xf.font);
        Style {
            number_format: self.format_code(xf.num_fmt),
            bold: font.is_some_and(|f| f.bold),
            italic: font.is_some_and(|f| f.italic),
            font_color: font.and_then(|f| f.color),
            fill_color: self.fills.get(xf.fill).copied().flatten(),
        }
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

/// Whether two styles look the same; an empty number format is General.
pub(crate) fn same_style(a: &Style, b: &Style) -> bool {
    let general = |s: &str| s.is_empty() || s.eq_ignore_ascii_case("general");
    let formats = a.number_format == b.number_format
        || (general(&a.number_format) && general(&b.number_format));
    formats
        && a.bold == b.bold
        && a.italic == b.italic
        && a.font_color == b.font_color
        && a.fill_color == b.fill_color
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
    new_xfs: Vec<String>,
    replaced_xfs: BTreeMap<usize, String>,
    derived: HashMap<(usize, usize), u32>,
    fonts_made: HashMap<(usize, bool, bool, Option<u32>), usize>,
    fills_made: HashMap<Option<u32>, usize>,
    /// The `<xf>` elements of `cellXfs`, as written.
    xf_text: Vec<String>,
    font_nodes: Vec<Node>,
    prefix: String,
}

impl<'a> StyleWriter<'a> {
    pub fn new(styles: &'a Styles, baseline: &[Style], model: &'a [Style]) -> Result<Self, Error> {
        let text = styles.xml.as_str();
        let root = xml::root(text, PART)?;
        let sections = xml::children(text, &root, PART)?;
        let mut xf_text = Vec::new();
        let mut font_nodes = Vec::new();
        for s in &sections {
            match s.local.as_str() {
                "cellXfs" => {
                    for x in xml::children(text, s, PART)? {
                        xf_text.push(text[x.range()].to_string());
                    }
                }
                "fonts" => font_nodes = xml::children(text, s, PART)?,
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
            new_xfs: Vec::new(),
            replaced_xfs: BTreeMap::new(),
            derived: HashMap::new(),
            fonts_made: HashMap::new(),
            fills_made: HashMap::new(),
            xf_text,
            font_nodes,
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
        if base < n && same_style(model, &self.styles.style_of(&self.styles.xfs[base])) {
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
        });
        let current = self.styles.style_of(&xf);
        let mut changes: Vec<(&str, Option<String>)> = Vec::new();
        let general = |s: &str| s.is_empty() || s.eq_ignore_ascii_case("general");
        let same_format = current.number_format == model.number_format
            || (general(&current.number_format) && general(&model.number_format));
        if !same_format {
            let id = self.format_id(&model.number_format);
            changes.push(("numFmtId", Some(id.to_string())));
            changes.push(("applyNumberFormat", Some("1".into())));
        }
        if current.bold != model.bold
            || current.italic != model.italic
            || current.font_color != model.font_color
        {
            let id = self.font_id(xf.font, model)?;
            changes.push(("fontId", Some(id.to_string())));
            changes.push(("applyFont", Some("1".into())));
        }
        if current.fill_color != model.fill_color {
            let id = self.fill_id(model.fill_color);
            changes.push(("fillId", Some(id.to_string())));
            changes.push(("applyFill", Some("1".into())));
        }
        let Some(original) = self.xf_text.get(base) else {
            let mut tag = format!("<{p}xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"");
            for (k, v) in &changes {
                if let Some(v) = v {
                    tag.push_str(&format!(" {k}=\"{v}\""));
                }
            }
            tag.push_str("/>");
            return Ok(tag);
        };
        if changes.is_empty() {
            return Ok(original.clone());
        }
        let node = xml::root(original, PART)?;
        let refs: Vec<(&str, Option<&str>)> =
            changes.iter().map(|(k, v)| (*k, v.as_deref())).collect();
        let tag = xml::set_attrs(node.tag(original), &refs, PART)?;
        Ok(format!("{tag}{}", &original[node.tag_end..]))
    }

    fn format_id(&mut self, code: &str) -> u32 {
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

    fn font_id(&mut self, base: usize, model: &Style) -> Result<usize, Error> {
        let key = (base, model.bold, model.italic, model.font_color);
        if let Some(id) = self.fonts_made.get(&key) {
            return Ok(*id);
        }
        let wanted = Font {
            bold: model.bold,
            italic: model.italic,
            color: model.font_color,
        };
        let p = &self.prefix;
        let text = self.styles.xml.as_str();
        // An unchanged colour keeps its element, theme and tint included.
        let keep_color = self
            .styles
            .fonts
            .get(base)
            .is_some_and(|f| f.color == wanted.color);
        let mut children = Vec::new();
        if let Some(node) = self.font_nodes.get(base) {
            for c in xml::children(text, node, PART)? {
                let ours =
                    matches!(c.local.as_str(), "b" | "i") || (c.local == "color" && !keep_color);
                if !ours {
                    children.push((c.local.clone(), text[c.range()].to_string()));
                }
            }
        }
        let mut body = String::new();
        if wanted.bold {
            body.push_str(&format!("<{p}b/>"));
        }
        if wanted.italic {
            body.push_str(&format!("<{p}i/>"));
        }
        let color = wanted
            .color
            .filter(|_| !keep_color)
            .map(|c| format!("<{p}color rgb=\"FF{c:06X}\"/>"));
        let mut placed = false;
        for (local, child) in &children {
            if !placed && matches!(local.as_str(), "name" | "family" | "charset" | "scheme") {
                body.push_str(color.as_deref().unwrap_or(""));
                placed = true;
            }
            body.push_str(child);
        }
        if !placed {
            body.push_str(color.as_deref().unwrap_or(""));
        }
        let id = self.styles.fonts.len() + self.new_fonts.len();
        self.new_fonts.push(format!("<{p}font>{body}</{p}font>"));
        self.fonts_made.insert(key, id);
        Ok(id)
    }

    fn fill_id(&mut self, color: Option<u32>) -> usize {
        if let Some(id) = self.fills_made.get(&color) {
            return *id;
        }
        let existing = match color {
            None => self.styles.fill_none.iter().position(|n| *n),
            Some(_) => None,
        };
        let id = existing.unwrap_or_else(|| {
            let p = &self.prefix;
            let pattern = match color {
                Some(c) => format!(
                    "<{p}patternFill patternType=\"solid\"><{p}fgColor rgb=\"FF{c:06X}\"/><{p}bgColor indexed=\"64\"/></{p}patternFill>"
                ),
                None => format!("<{p}patternFill patternType=\"none\"/>"),
            };
            self.new_fills.push(format!("<{p}fill>{pattern}</{p}fill>"));
            self.styles.fills.len() + self.new_fills.len() - 1
        });
        self.fills_made.insert(color, id);
        id
    }

    /// The new part text, or `None` when nothing changed.
    pub fn finish(self) -> Result<Option<String>, Error> {
        if self.new_formats.is_empty()
            && self.new_fonts.is_empty()
            && self.new_fills.is_empty()
            && self.new_xfs.is_empty()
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
        let plans: [(&str, &[String], usize); 4] = [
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
            ("cellXfs", &self.new_xfs, xf_total),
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
