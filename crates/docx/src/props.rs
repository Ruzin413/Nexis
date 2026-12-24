//! Character and paragraph properties (`w:rPr`, `w:pPr`): read into the
//! model, and written back by changing only the properties that differ from
//! the markup they were read from.

use ed_model::doc::*;

use crate::read::{BORDER_LINES, border_line_name, hex_color};
use crate::xml::{self, Node};
use crate::{Error, effects};

/// The WordprocessingML prefix of a part, without the colon; empty for the
/// default namespace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct W(pub String);

impl W {
    /// A qualified element or attribute name.
    pub fn q(&self, local: &str) -> String {
        if self.0.is_empty() {
            local.to_string()
        } else {
            format!("{}:{local}", self.0)
        }
    }

    pub fn p(&self) -> &str {
        &self.0
    }
}

pub(crate) const RPR_ORDER: &[&str] = &[
    "ins",
    "del",
    "moveFrom",
    "moveTo",
    "rStyle",
    "rFonts",
    "b",
    "bCs",
    "i",
    "iCs",
    "caps",
    "smallCaps",
    "strike",
    "dstrike",
    "outline",
    "shadow",
    "emboss",
    "imprint",
    "noProof",
    "snapToGrid",
    "vanish",
    "webHidden",
    "color",
    "spacing",
    "w",
    "kern",
    "position",
    "sz",
    "szCs",
    "highlight",
    "u",
    "effect",
    "bdr",
    "shd",
    "fitText",
    "vertAlign",
    "rtl",
    "cs",
    "em",
    "lang",
    "eastAsianLayout",
    "specVanish",
    "oMath",
    "rPrChange",
];

pub(crate) const PPR_ORDER: &[&str] = &[
    "pStyle",
    "keepNext",
    "keepLines",
    "pageBreakBefore",
    "framePr",
    "widowControl",
    "numPr",
    "suppressLineNumbers",
    "pBdr",
    "shd",
    "tabs",
    "suppressAutoHyphens",
    "kinsoku",
    "wordWrap",
    "overflowPunct",
    "topLinePunct",
    "autoSpaceDE",
    "autoSpaceDN",
    "bidi",
    "adjustRightInd",
    "snapToGrid",
    "spacing",
    "ind",
    "contextualSpacing",
    "mirrorIndents",
    "suppressOverlap",
    "jc",
    "textDirection",
    "textAlignment",
    "textboxTightWrap",
    "outlineLvl",
    "divId",
    "cnfStyle",
    "rPr",
    "sectPr",
    "pPrChange",
];

// ---------------------------------------------------------------------------
// Patching

pub(crate) enum Edit {
    Remove,
    /// Replaces or inserts the whole element.
    Element(String),
    /// Sets or removes attributes (qualified names), creating the element
    /// when it is missing and a value is set. With `drop_empty`, an empty
    /// element left without attributes is removed.
    Attrs(Vec<(String, Option<String>)>, bool),
}

/// Changes children of the element `base` (or of a new `<name>` element)
/// so that `order`, the schema's sequence, still holds. Returns `base`
/// unchanged when there are no edits.
pub(crate) fn patch(
    base: Option<&str>,
    name: &str,
    w: &W,
    order: &[&str],
    edits: Vec<(&str, Edit)>,
    part: &str,
) -> Result<String, Error> {
    let owned;
    let base = match base {
        Some(b) => b,
        None => {
            owned = format!("<{name}/>");
            &owned
        }
    };
    if edits.is_empty() {
        return Ok(base.to_string());
    }
    let root = xml::root(base, part)?;
    let children = xml::children(base, &root, part)?;
    let rank = |n: &str| order.iter().position(|o| *o == n);
    let insert_pos = |local: &str| {
        let mine = rank(local).unwrap_or(order.len());
        children
            .iter()
            .find(|c| c.prefix == w.p() && rank(&c.local).is_some_and(|r| r > mine))
            .map_or(root.inner_end, |c| c.start)
    };
    // (range, rank for ordering inserts at one place, text)
    let mut splices: Vec<(std::ops::Range<usize>, usize, String)> = Vec::new();
    for (local, edit) in edits {
        let found = children.iter().find(|c| c.is(w.p(), local));
        let r = rank(local).unwrap_or(order.len());
        match (edit, found) {
            (Edit::Remove, Some(c)) => splices.push((c.range(), r, String::new())),
            (Edit::Remove, None) => {}
            (Edit::Element(s), Some(c)) => splices.push((c.range(), r, s)),
            (Edit::Element(s), None) => {
                let p = insert_pos(local);
                splices.push((p..p, r, s));
            }
            (Edit::Attrs(changes, drop_empty), Some(c)) => {
                let tag = xml::set_attrs(c.tag(base), &changes, part)?;
                if drop_empty && c.empty && !xml::has_attrs(&tag) {
                    splices.push((c.range(), r, String::new()));
                } else if c.empty {
                    splices.push((c.range(), r, tag));
                } else {
                    splices.push((c.start..c.tag_end, r, tag));
                }
            }
            (Edit::Attrs(changes, _), None) => {
                let set: Vec<_> = changes.iter().filter(|(_, v)| v.is_some()).collect();
                if !set.is_empty() {
                    let mut s = format!("<{}", w.q(local));
                    for (k, v) in set {
                        let v = v.as_deref().unwrap_or("");
                        s.push_str(&format!(" {k}=\"{}\"", xml::escape_attr(v)));
                    }
                    s.push_str("/>");
                    let p = insert_pos(local);
                    splices.push((p..p, r, s));
                }
            }
        }
    }
    splices.sort_by_key(|(range, r, _)| (range.start, range.end, *r));
    if root.empty {
        // Only inserts are possible; open the element.
        let mut out = xml::open_tag(root.tag(base));
        for (_, _, s) in splices {
            out.push_str(&s);
        }
        out.push_str(&format!("</{}>", xml::tag_name(root.tag(base))));
        return Ok(out);
    }
    Ok(xml::splice(
        base,
        splices.into_iter().map(|(r, _, s)| (r, s)).collect(),
    ))
}

/// Whether an element has no attributes and no children.
pub(crate) fn is_bare(element: &str) -> bool {
    let Ok(root) = xml::root(element, "") else {
        return false;
    };
    !xml::has_attrs(root.tag(element)) && (root.empty || element[root.inner()].trim().is_empty())
}

// ---------------------------------------------------------------------------
// Values

pub(crate) fn toggle(value: Option<&str>) -> bool {
    !matches!(value, Some("0" | "false" | "off"))
}

pub(crate) fn int(value: Option<&str>) -> Option<i32> {
    let v: i64 = value?.trim().parse().ok()?;
    i32::try_from(v.clamp(-31_680_000, 31_680_000)).ok()
}

pub(crate) fn uint(value: Option<&str>) -> Option<u32> {
    value?.trim().parse().ok()
}

fn hex_byte(value: Option<&str>) -> Option<u8> {
    u8::from_str_radix(value?.trim(), 16).ok()
}

const THEME_COLORS: &[(&str, ThemeColor)] = &[
    ("dark1", ThemeColor::Dark1),
    ("light1", ThemeColor::Light1),
    ("dark2", ThemeColor::Dark2),
    ("light2", ThemeColor::Light2),
    ("accent1", ThemeColor::Accent1),
    ("accent2", ThemeColor::Accent2),
    ("accent3", ThemeColor::Accent3),
    ("accent4", ThemeColor::Accent4),
    ("accent5", ThemeColor::Accent5),
    ("accent6", ThemeColor::Accent6),
    ("hyperlink", ThemeColor::Hyperlink),
    ("followedHyperlink", ThemeColor::FollowedHyperlink),
    ("text1", ThemeColor::Text1),
    ("background1", ThemeColor::Background1),
    ("text2", ThemeColor::Text2),
    ("background2", ThemeColor::Background2),
];

const HIGHLIGHTS: &[(&str, Highlight)] = &[
    ("none", Highlight::None),
    ("black", Highlight::Black),
    ("blue", Highlight::Blue),
    ("cyan", Highlight::Cyan),
    ("green", Highlight::Green),
    ("magenta", Highlight::Magenta),
    ("red", Highlight::Red),
    ("yellow", Highlight::Yellow),
    ("white", Highlight::White),
    ("darkBlue", Highlight::DarkBlue),
    ("darkCyan", Highlight::DarkCyan),
    ("darkGreen", Highlight::DarkGreen),
    ("darkMagenta", Highlight::DarkMagenta),
    ("darkRed", Highlight::DarkRed),
    ("darkYellow", Highlight::DarkYellow),
    ("darkGray", Highlight::DarkGray),
    ("lightGray", Highlight::LightGray),
];

const THEME_FONTS: &[(&str, ThemeFont)] = &[
    ("majorAscii", ThemeFont::MajorAscii),
    ("majorHAnsi", ThemeFont::MajorHAnsi),
    ("majorEastAsia", ThemeFont::MajorEastAsia),
    ("majorBidi", ThemeFont::MajorBidi),
    ("minorAscii", ThemeFont::MinorAscii),
    ("minorHAnsi", ThemeFont::MinorHAnsi),
    ("minorEastAsia", ThemeFont::MinorEastAsia),
    ("minorBidi", ThemeFont::MinorBidi),
];

fn lookup<T: Copy + PartialEq>(table: &[(&str, T)], name: &str) -> Option<T> {
    table.iter().find(|(n, _)| *n == name).map(|(_, v)| *v)
}

fn name_of<T: Copy + PartialEq>(table: &[(&'static str, T)], v: T) -> &'static str {
    table.iter().find(|(_, x)| *x == v).map_or("", |(n, _)| n)
}

pub(crate) fn theme_color(name: &str) -> Option<ThemeColor> {
    lookup(THEME_COLORS, name)
}

fn underline(name: &str) -> Underline {
    match name {
        "none" => Underline::None,
        "single" => Underline::Single,
        "words" => Underline::Words,
        "double" => Underline::Double,
        "thick" => Underline::Thick,
        "dotted" => Underline::Dotted,
        "dash" => Underline::Dash,
        "wave" => Underline::Wave,
        other => Underline::Other(other.to_string()),
    }
}

fn underline_name(u: &Underline) -> &str {
    match u {
        Underline::None => "none",
        Underline::Single => "single",
        Underline::Words => "words",
        Underline::Double => "double",
        Underline::Thick => "thick",
        Underline::Dotted => "dotted",
        Underline::Dash => "dash",
        Underline::Wave => "wave",
        Underline::Other(s) => s,
    }
}

fn align(name: &str) -> Align {
    match name {
        "left" | "start" => Align::Left,
        "center" => Align::Center,
        "right" | "end" => Align::Right,
        "both" => Align::Justify,
        "distribute" => Align::Distribute,
        other => Align::Other(other.to_string()),
    }
}

fn align_name(a: &Align) -> &str {
    match a {
        Align::Left => "left",
        Align::Center => "center",
        Align::Right => "right",
        Align::Justify => "both",
        Align::Distribute => "distribute",
        Align::Other(s) => s,
    }
}

// ---------------------------------------------------------------------------
// Reading

/// The children of a property element given as text.
fn prop_children(element: &str, part: &str) -> Result<Vec<Node>, Error> {
    let root = xml::root(element, part)?;
    xml::children(element, &root, part)
}

/// Reads `w:rPr` (or the `w:rPr` inside a `w:r`). The origin is not set.
pub(crate) fn read_rpr(element: &str, w: &W, part: &str) -> Result<CharFormat, Error> {
    let mut f = CharFormat::default();
    let root = xml::root(element, part)?;
    let mut nodes = xml::children(element, &root, part)?;
    if root.local == "r" {
        match nodes.iter().find(|n| n.is(w.p(), "rPr")) {
            Some(rpr) => nodes = xml::children(element, rpr, part)?,
            None => return Ok(f),
        }
    }
    for n in &nodes {
        if n.prefix != w.p() {
            continue;
        }
        let attrs = xml::tag_attrs(n.tag(element), part)?;
        let val = xml::get(&attrs, "val");
        match n.local.as_str() {
            "rStyle" => f.style = val.map(str::to_string),
            "rFonts" => {
                let font = |theme: &str, name: &str| {
                    xml::get(&attrs, theme)
                        .and_then(|t| lookup(THEME_FONTS, t))
                        .map(FontRef::Theme)
                        .or_else(|| xml::get(&attrs, name).map(|n| FontRef::Name(n.into())))
                };
                f.font = font("asciiTheme", "ascii").or_else(|| font("hAnsiTheme", "hAnsi"));
                f.font_east_asia = font("eastAsiaTheme", "eastAsia");
                f.font_cs = font("cstheme", "cs");
            }
            "b" => f.bold = Some(toggle(val)),
            "bCs" => f.bold_cs = Some(toggle(val)),
            "i" => f.italic = Some(toggle(val)),
            "iCs" => f.italic_cs = Some(toggle(val)),
            "strike" => f.strike = Some(toggle(val)),
            "dstrike" => f.double_strike = Some(toggle(val)),
            "color" => {
                f.color = match xml::get(&attrs, "themeColor").and_then(theme_color) {
                    Some(color) => Some(Color::Theme {
                        color,
                        tint: hex_byte(xml::get(&attrs, "themeTint")),
                        shade: hex_byte(xml::get(&attrs, "themeShade")),
                    }),
                    None => match val {
                        Some("auto") => Some(Color::Auto),
                        Some(v) => u32::from_str_radix(v, 16)
                            .ok()
                            .filter(|_| v.len() == 6)
                            .map(Color::Rgb),
                        None => None,
                    },
                }
            }
            "sz" => f.size = uint(val),
            "szCs" => f.size_cs = uint(val),
            // Word counts in twentieths of a point, the model in hundredths.
            "spacing" => f.spacing = int(val).map(|v| v * 5),
            "kern" => f.kern = uint(val),
            "position" => f.raise = int(val),
            "lang" => {
                f.language = val.map(str::to_string);
                f.language_cs = xml::get(&attrs, "bidi").map(str::to_string);
            }
            "noProof" => f.no_proof = Some(toggle(val)),
            "cs" => f.complex = Some(toggle(val)),
            "highlight" => f.highlight = val.and_then(|v| lookup(HIGHLIGHTS, v)),
            "u" => f.underline = val.map(underline),
            "vertAlign" => {
                f.vertical = match val {
                    Some("superscript") => Some(VerticalAlign::Superscript),
                    Some("subscript") => Some(VerticalAlign::Subscript),
                    Some("baseline") => Some(VerticalAlign::Baseline),
                    _ => None,
                }
            }
            _ => {}
        }
    }
    if nodes.iter().any(|n| n.prefix != w.p()) {
        f.look = effects::read(element, &nodes, part)?;
        f.ligatures = effects::ligatures(element, &nodes);
    }
    Ok(f)
}

/// The large first letter that a `w:framePr` makes, if it is one.
fn drop_cap(kind: Option<&str>, lines: u32, gap: Twips) -> Option<DropCap> {
    let in_margin = match kind? {
        "drop" => false,
        "margin" => true,
        _ => return None,
    };
    Some(DropCap {
        in_margin,
        lines: lines.clamp(1, 10) as u8,
        gap: gap.clamp(0, 31_680),
    })
}

/// Reads `w:pPr`. The origin is not set.
pub(crate) fn read_ppr(element: &str, w: &W, part: &str) -> Result<ParaFormat, Error> {
    let mut f = ParaFormat::default();
    for n in prop_children(element, part)? {
        if n.prefix != w.p() {
            continue;
        }
        let attrs = xml::tag_attrs(n.tag(element), part)?;
        let get = |k: &str| xml::get(&attrs, k);
        match n.local.as_str() {
            "pStyle" => f.style = get("val").map(str::to_string),
            "numPr" => {
                for c in xml::children(element, &n, part)? {
                    let a = xml::tag_attrs(c.tag(element), part)?;
                    let v = xml::get(&a, "val");
                    if c.is(w.p(), "ilvl") {
                        f.list_level = uint(v).map(|l| l.min(8) as u8);
                    } else if c.is(w.p(), "numId") {
                        f.list = uint(v);
                    }
                }
            }
            "spacing" => {
                f.space_before = int(get("before"));
                f.space_after = int(get("after"));
                f.line_spacing = int(get("line")).map(|line| match get("lineRule") {
                    Some("exact") => LineSpacing::Exact(line),
                    Some("atLeast") => LineSpacing::AtLeast(line),
                    _ => LineSpacing::Auto(line.max(0) as u32),
                });
            }
            "ind" => {
                f.indent_left = int(get("start")).or_else(|| int(get("left")));
                f.indent_right = int(get("end")).or_else(|| int(get("right")));
                f.indent_first = match (int(get("hanging")), int(get("firstLine"))) {
                    (Some(h), _) => Some(-h),
                    (None, first) => first,
                };
            }
            "jc" => f.align = get("val").map(align),
            "keepNext" => f.keep_next = Some(toggle(get("val"))),
            "keepLines" => f.keep_lines = Some(toggle(get("val"))),
            "pageBreakBefore" => f.page_break_before = Some(toggle(get("val"))),
            "widowControl" => f.widow_control = Some(toggle(get("val"))),
            "contextualSpacing" => f.contextual = Some(toggle(get("val"))),
            "suppressLineNumbers" => f.no_line_numbers = Some(toggle(get("val"))),
            "framePr" => {
                f.drop_cap = drop_cap(
                    get("dropCap"),
                    uint(get("lines")).unwrap_or(1),
                    int(get("hSpace")).unwrap_or(0),
                )
            }
            "suppressAutoHyphens" => f.no_hyphens = Some(toggle(get("val"))),
            "outlineLvl" => f.outline = uint(get("val")).map(|l| l.min(9) as u8),
            "pBdr" => {
                let mut b = ParaBorders::default();
                for c in xml::children(element, &n, part)? {
                    let side = match c.local.as_str() {
                        _ if c.prefix != w.p() => continue,
                        "top" => &mut b.top,
                        "left" | "start" => &mut b.left,
                        "bottom" => &mut b.bottom,
                        "right" | "end" => &mut b.right,
                        "between" => &mut b.between,
                        _ => continue,
                    };
                    let line = read_border(&xml::tag_attrs(c.tag(element), part)?);
                    *side = Some(line.map_or(BorderSide::None, BorderSide::Line));
                }
                f.borders = Some(b.into());
            }
            "shd" => f.shading = read_shading(&attrs),
            "tabs" => {
                let mut tabs = Vec::new();
                for c in xml::children(element, &n, part)? {
                    let a = xml::tag_attrs(c.tag(element), part)?;
                    let pos = int(xml::get(&a, "pos"));
                    let (true, Some(pos)) = (c.is(w.p(), "tab"), pos) else {
                        continue;
                    };
                    tabs.push(TabStop {
                        pos,
                        align: named(TAB_ALIGNS, xml::get(&a, "val")),
                        leader: named(TAB_LEADERS, xml::get(&a, "leader")),
                    });
                }
                tabs.sort_by_key(|t| t.pos);
                tabs.dedup_by_key(|t| t.pos);
                f.tabs = Some(tabs.into());
            }
            _ => {}
        }
    }
    Ok(f)
}

/// What `w:shd` looks like; patterns become the colour they look like from
/// afar. `None` if it says nothing.
fn read_shading(attrs: &[(String, String)]) -> Option<Color> {
    let get = |k: &str| xml::get(attrs, k);
    let color = |rgb: &str, theme: &str, tint: &str, shade: &str| {
        if let Some(color) = get(theme).and_then(theme_color) {
            return Some(Color::Theme {
                color,
                tint: hex_byte(get(tint)),
                shade: hex_byte(get(shade)),
            });
        }
        match get(rgb)? {
            "auto" => Some(Color::Auto),
            v => hex_color(v).map(Color::Rgb),
        }
    };
    let back = color("fill", "themeFill", "themeFillTint", "themeFillShade");
    let front = || color("color", "themeColor", "themeTint", "themeShade");
    let part = match get("val")? {
        "clear" => return back,
        "nil" => return Some(Color::Auto),
        "solid" => {
            return Some(
                front()
                    .filter(|c| *c != Color::Auto)
                    .unwrap_or(Color::Rgb(0)),
            );
        }
        name => match name.strip_prefix("pct") {
            Some(n) => uint(Some(n))?.min(100),
            None if name.starts_with("thin") => 25,
            None => 50,
        },
    };
    let rgb = |color: Option<Color>, attr: &str, auto: u32| match color {
        // The file says next to a theme colour what it looks like.
        Some(Color::Theme { .. }) => get(attr).and_then(hex_color).unwrap_or(auto),
        Some(Color::Rgb(c)) => c,
        _ => auto,
    };
    let (front, back) = (rgb(front(), "color", 0), rgb(back, "fill", 0xFF_FFFF));
    let mixed = [16, 8, 0].map(|shift| {
        let of = |c: u32| c >> shift & 0xFF;
        ((of(front) * part + of(back) * (100 - part) + 50) / 100) << shift
    });
    Some(Color::Rgb(mixed.into_iter().sum()))
}

const TAB_ALIGNS: &[(&str, TabAlign)] = &[
    ("left", TabAlign::Left),
    ("start", TabAlign::Left),
    ("center", TabAlign::Center),
    ("right", TabAlign::Right),
    ("end", TabAlign::Right),
    ("decimal", TabAlign::Decimal),
    ("bar", TabAlign::Bar),
    ("clear", TabAlign::Clear),
    // Word treats the old list tab as a left one.
    ("num", TabAlign::Left),
];

const TAB_LEADERS: &[(&str, TabLeader)] = &[
    ("none", TabLeader::None),
    ("dot", TabLeader::Dot),
    ("hyphen", TabLeader::Hyphen),
    ("underscore", TabLeader::Underscore),
    ("heavy", TabLeader::Heavy),
    ("middleDot", TabLeader::MiddleDot),
];

fn named<T: Copy + Default>(table: &[(&str, T)], name: Option<&str>) -> T {
    let found = table.iter().find(|(n, _)| Some(*n) == name);
    found.map_or(T::default(), |(_, v)| *v)
}

// ---------------------------------------------------------------------------
// Writing

fn val(w: &W, v: impl ToString) -> Edit {
    Edit::Attrs(vec![(w.q("val"), Some(v.to_string()))], false)
}

fn toggle_edit(w: &W, local: &str, v: Option<bool>) -> Edit {
    match v {
        None => Edit::Remove,
        Some(true) => Edit::Element(format!("<{}/>", w.q(local))),
        Some(false) => val(w, "0"),
    }
}

fn opt_val<T: ToString>(w: &W, v: Option<T>) -> Edit {
    match v {
        None => Edit::Remove,
        Some(v) => val(w, v),
    }
}

/// The sides of `w:pBdr` in the order of the schema.
const PARA_SIDES: [&str; 6] = ["top", "left", "bottom", "right", "between", "bar"];

/// The line that the attributes of one side of a border describe.
pub(crate) fn read_border(attrs: &[(String, String)]) -> Option<PageBorder> {
    let get = |k: &str| xml::get(attrs, k);
    let name = get("val").filter(|v| !matches!(*v, "nil" | "none"))?;
    let line = BORDER_LINES.iter().find(|(l, _)| *l == name);
    let number = |a: &str| uint(get(a)).unwrap_or(0);
    Some(PageBorder {
        line: line.map_or(BorderLine::Other, |(_, l)| *l),
        width: number("sz").clamp(2, 96) as u8,
        space: number("space").min(31) as u8,
        color: get("color").and_then(hex_color),
        shadow: get("shadow").is_some_and(|v| toggle(Some(v))),
    })
}

pub(crate) fn border_tag(side: &str, b: &PageBorder, w: &W) -> String {
    let color = b.color.map_or("auto".to_string(), |c| format!("{c:06X}"));
    let shadow = match b.shadow {
        true => format!(" {}=\"1\"", w.q("shadow")),
        false => String::new(),
    };
    format!(
        "<{} {}=\"{}\" {}=\"{}\" {}=\"{}\" {}=\"{color}\"{shadow}/>",
        w.q(side),
        w.q("val"),
        border_line_name(b.line),
        w.q("sz"),
        b.width,
        w.q("space"),
        b.space,
        w.q("color"),
    )
}

/// The `w:rPr` inside a run origin, or the origin itself.
fn rpr_base(origin: &str, w: &W) -> Result<Option<String>, Error> {
    let root = xml::root(origin, "run")?;
    if root.local != "r" {
        return Ok(Some(origin.to_string()));
    }
    Ok(xml::children(origin, &root, "run")?
        .into_iter()
        .find(|c| c.is(w.p(), "rPr"))
        .map(|c| c.text(origin).to_string()))
}

/// The run start tag a format was read from, or a plain one.
pub(crate) fn run_tag(f: &CharFormat, w: &W) -> String {
    if let Some(o) = &f.origin
        && let Ok(root) = xml::root(o, "run")
        && root.local == "r"
    {
        return xml::open_tag(root.tag(o));
    }
    format!("<{}>", w.q("r"))
}

/// `w:rPr` for `f`, built on the markup it was read from. Empty when there
/// is nothing to write.
pub(crate) fn write_rpr(f: &CharFormat, w: &W, doc: &Doc) -> Result<String, Error> {
    let base = match &f.origin {
        Some(o) => rpr_base(o, w)?,
        None => None,
    };
    let was = match &base {
        Some(b) => read_rpr(b, w, "rPr")?,
        None => CharFormat::default(),
    };
    let mut edits: Vec<(&str, Edit)> = Vec::new();
    if f.style != was.style {
        edits.push(("rStyle", opt_val(w, f.style.clone())));
    }
    let mut fonts: Vec<(String, Option<String>)> = Vec::new();
    let mut font = |slots: [(&str, &str); 2], v: &Option<FontRef>| {
        let (theme, name) = match v {
            None => (None, None),
            Some(FontRef::Name(n)) => (None, Some(n.clone())),
            Some(FontRef::Theme(t)) => (Some(name_of(THEME_FONTS, *t).to_string()), None),
        };
        for (theme_attr, name_attr) in slots {
            if theme_attr.is_empty() {
                continue;
            }
            fonts.push((w.q(theme_attr), theme.clone()));
            fonts.push((w.q(name_attr), name.clone()));
        }
    };
    if f.font != was.font {
        font([("asciiTheme", "ascii"), ("hAnsiTheme", "hAnsi")], &f.font);
    }
    if f.font_east_asia != was.font_east_asia {
        font([("eastAsiaTheme", "eastAsia"), ("", "")], &f.font_east_asia);
    }
    if f.font_cs != was.font_cs {
        font([("cstheme", "cs"), ("", "")], &f.font_cs);
    }
    if !fonts.is_empty() {
        edits.push(("rFonts", Edit::Attrs(fonts, true)));
    }
    for (local, now, then) in [
        ("b", f.bold, was.bold),
        ("bCs", f.bold_cs, was.bold_cs),
        ("i", f.italic, was.italic),
        ("iCs", f.italic_cs, was.italic_cs),
        ("strike", f.strike, was.strike),
        ("dstrike", f.double_strike, was.double_strike),
        ("noProof", f.no_proof, was.no_proof),
        ("cs", f.complex, was.complex),
    ] {
        if now != then {
            edits.push((local, toggle_edit(w, local, now)));
        }
    }
    if f.color != was.color {
        let edit = match &f.color {
            None => Edit::Remove,
            Some(c) => {
                let (v, theme, tint, shade) = match c {
                    Color::Auto => ("auto".to_string(), None, None, None),
                    Color::Rgb(v) => (format!("{v:06X}"), None, None, None),
                    // `w:themeTint` counts in another way.
                    Color::Mixed { .. } => (format!("{:06X}", doc.color_rgb(c)), None, None, None),
                    Color::Theme { color, tint, shade } => (
                        format!("{:06X}", doc.color_rgb(c)),
                        Some(name_of(THEME_COLORS, *color).to_string()),
                        tint.map(|t| format!("{t:02X}")),
                        shade.map(|s| format!("{s:02X}")),
                    ),
                };
                Edit::Attrs(
                    vec![
                        (w.q("val"), Some(v)),
                        (w.q("themeColor"), theme),
                        (w.q("themeTint"), tint),
                        (w.q("themeShade"), shade),
                    ],
                    false,
                )
            }
        };
        edits.push(("color", edit));
    }
    if f.size != was.size {
        edits.push(("sz", opt_val(w, f.size)));
    }
    if f.size_cs != was.size_cs {
        edits.push(("szCs", opt_val(w, f.size_cs)));
    }
    if f.raise != was.raise {
        edits.push(("position", opt_val(w, f.raise)));
    }
    if f.spacing != was.spacing {
        let twips = f.spacing.map(|v| (f64::from(v) / 5.0).round() as i32);
        edits.push(("spacing", opt_val(w, twips)));
    }
    if f.kern != was.kern {
        edits.push(("kern", opt_val(w, f.kern)));
    }
    let mut lang = Vec::new();
    if f.language != was.language {
        lang.push((w.q("val"), f.language.clone()));
    }
    if f.language_cs != was.language_cs {
        lang.push((w.q("bidi"), f.language_cs.clone()));
    }
    if !lang.is_empty() {
        edits.push(("lang", Edit::Attrs(lang, true)));
    }
    if f.highlight != was.highlight {
        edits.push((
            "highlight",
            opt_val(w, f.highlight.map(|h| name_of(HIGHLIGHTS, h))),
        ));
    }
    if f.underline != was.underline {
        edits.push(("u", opt_val(w, f.underline.as_ref().map(underline_name))));
    }
    if f.vertical != was.vertical {
        let v = f.vertical.map(|v| match v {
            VerticalAlign::Baseline => "baseline",
            VerticalAlign::Superscript => "superscript",
            VerticalAlign::Subscript => "subscript",
        });
        edits.push(("vertAlign", opt_val(w, v)));
    }
    let effects = effects::differ(base.as_deref(), f, &was);
    if base.is_none() && edits.is_empty() && !effects {
        return Ok(String::new());
    }
    let new = patch(base.as_deref(), &w.q("rPr"), w, RPR_ORDER, edits, "rPr")?;
    match effects {
        true => effects::write(&new, w, f, &was),
        false => Ok(new),
    }
}

/// `w:pPr` for `f`, built on the markup it was read from, with `extra`
/// elements (local name, markup) such as a section break added. Empty when
/// there is nothing to write.
pub(crate) fn write_ppr(
    f: &ParaFormat,
    w: &W,
    doc: &Doc,
    extra: &[(String, String)],
) -> Result<String, Error> {
    let base = f.origin.as_deref();
    let was = match base {
        Some(b) => read_ppr(b, w, "pPr")?,
        None => ParaFormat::default(),
    };
    let mut edits: Vec<(&str, Edit)> = Vec::new();
    if f.style != was.style {
        edits.push(("pStyle", opt_val(w, f.style.clone())));
    }
    if (f.list, f.list_level) != (was.list, was.list_level) {
        let edit = if f.list.is_none() && f.list_level.is_none() {
            Edit::Remove
        } else {
            let mut s = format!("<{}>", w.q("numPr"));
            if let Some(l) = f.list_level {
                s.push_str(&format!("<{} {}=\"{l}\"/>", w.q("ilvl"), w.q("val")));
            }
            if let Some(n) = f.list {
                s.push_str(&format!("<{} {}=\"{n}\"/>", w.q("numId"), w.q("val")));
            }
            s.push_str(&format!("</{}>", w.q("numPr")));
            Edit::Element(s)
        };
        edits.push(("numPr", edit));
    }
    let mut spacing: Vec<(String, Option<String>)> = Vec::new();
    if f.space_before != was.space_before {
        spacing.push((w.q("before"), f.space_before.map(|v| v.to_string())));
        spacing.push((w.q("beforeLines"), None));
        spacing.push((w.q("beforeAutospacing"), None));
    }
    if f.space_after != was.space_after {
        spacing.push((w.q("after"), f.space_after.map(|v| v.to_string())));
        spacing.push((w.q("afterLines"), None));
        spacing.push((w.q("afterAutospacing"), None));
    }
    if f.line_spacing != was.line_spacing {
        let (line, rule) = match f.line_spacing {
            None => (None, None),
            Some(LineSpacing::Auto(v)) => (Some(v.to_string()), Some("auto")),
            Some(LineSpacing::AtLeast(v)) => (Some(v.to_string()), Some("atLeast")),
            Some(LineSpacing::Exact(v)) => (Some(v.to_string()), Some("exact")),
        };
        spacing.push((w.q("line"), line));
        spacing.push((w.q("lineRule"), rule.map(str::to_string)));
    }
    if !spacing.is_empty() {
        edits.push(("spacing", Edit::Attrs(spacing, true)));
    }
    let mut ind: Vec<(String, Option<String>)> = Vec::new();
    let uses_start = base.is_some_and(|b| b.contains(&format!("{}=", w.q("start"))));
    if f.indent_left != was.indent_left {
        let (on, off) = if uses_start {
            ("start", "left")
        } else {
            ("left", "start")
        };
        ind.push((w.q(on), f.indent_left.map(|v| v.to_string())));
        ind.push((w.q(off), None));
        ind.push((w.q(&format!("{on}Chars")), None));
    }
    if f.indent_right != was.indent_right {
        let (on, off) = if uses_start {
            ("end", "right")
        } else {
            ("right", "end")
        };
        ind.push((w.q(on), f.indent_right.map(|v| v.to_string())));
        ind.push((w.q(off), None));
        ind.push((w.q(&format!("{on}Chars")), None));
    }
    if f.indent_first != was.indent_first {
        let (first, hanging) = match f.indent_first {
            None => (None, None),
            Some(v) if v < 0 => (None, Some((-v).to_string())),
            Some(v) => (Some(v.to_string()), None),
        };
        ind.push((w.q("firstLine"), first));
        ind.push((w.q("hanging"), hanging));
        ind.push((w.q("firstLineChars"), None));
        ind.push((w.q("hangingChars"), None));
    }
    if !ind.is_empty() {
        edits.push(("ind", Edit::Attrs(ind, true)));
    }
    if f.align != was.align {
        edits.push(("jc", opt_val(w, f.align.as_ref().map(align_name))));
    }
    if f.tabs != was.tabs {
        let edit = match f.tabs.as_deref() {
            None | Some([]) => Edit::Remove,
            Some(tabs) => {
                let mut s = format!("<{}>", w.q("tabs"));
                for t in tabs {
                    let align = name_of(TAB_ALIGNS, t.align);
                    s.push_str(&format!("<{} {}=\"{align}\"", w.q("tab"), w.q("val")));
                    if t.leader != TabLeader::None {
                        let leader = name_of(TAB_LEADERS, t.leader);
                        s.push_str(&format!(" {}=\"{leader}\"", w.q("leader")));
                    }
                    s.push_str(&format!(" {}=\"{}\"/>", w.q("pos"), t.pos));
                }
                s.push_str(&format!("</{}>", w.q("tabs")));
                Edit::Element(s)
            }
        };
        edits.push(("tabs", edit));
    }
    if f.outline != was.outline {
        edits.push(("outlineLvl", opt_val(w, f.outline)));
    }
    for (local, now, then) in [
        ("keepNext", f.keep_next, was.keep_next),
        ("keepLines", f.keep_lines, was.keep_lines),
        (
            "pageBreakBefore",
            f.page_break_before,
            was.page_break_before,
        ),
        ("widowControl", f.widow_control, was.widow_control),
        ("contextualSpacing", f.contextual, was.contextual),
        (
            "suppressLineNumbers",
            f.no_line_numbers,
            was.no_line_numbers,
        ),
        ("suppressAutoHyphens", f.no_hyphens, was.no_hyphens),
    ] {
        if now != then {
            edits.push((local, toggle_edit(w, local, now)));
        }
    }
    if f.drop_cap != was.drop_cap {
        let edit = match &f.drop_cap {
            None => Edit::Remove,
            Some(d) => {
                let attrs = [
                    (
                        "dropCap",
                        if d.in_margin { "margin" } else { "drop" }.to_string(),
                    ),
                    ("lines", d.lines.to_string()),
                    ("hSpace", d.gap.to_string()),
                    ("wrap", "around".to_string()),
                    ("vAnchor", "text".to_string()),
                    (
                        "hAnchor",
                        if d.in_margin { "page" } else { "text" }.to_string(),
                    ),
                ];
                let attrs = attrs.iter().filter(|a| a.0 != "hSpace" || d.gap != 0);
                let attrs = attrs.map(|(k, v)| format!(" {}=\"{v}\"", w.q(k)));
                let attrs: String = attrs.collect();
                Edit::Element(format!("<{}{attrs}/>", w.q("framePr")))
            }
        };
        edits.push(("framePr", edit));
    }
    if f.borders != was.borders {
        let now = f.borders.as_deref().copied().unwrap_or_default();
        let was = was.borders.as_deref().copied().unwrap_or_default();
        let old = match base {
            Some(b) => prop_children(b, "pPr")?
                .into_iter()
                .find(|n| n.is(w.p(), "pBdr"))
                .map(|n| n.text(b).to_string()),
            None => None,
        };
        let mut sides = Vec::new();
        for (i, side) in PARA_SIDES.into_iter().take(5).enumerate() {
            let now = now.sides()[i];
            if now != was.sides()[i] {
                let edit = match now {
                    None => Edit::Remove,
                    Some(BorderSide::None) => {
                        Edit::Element(format!("<{} {}=\"nil\"/>", w.q(side), w.q("val")))
                    }
                    Some(BorderSide::Line(line)) => Edit::Element(border_tag(side, &line, w)),
                };
                sides.push((side, edit));
            }
        }
        let new = patch(old.as_deref(), &w.q("pBdr"), w, &PARA_SIDES, sides, "pPr")?;
        let edit = match is_bare(&new) {
            true => Edit::Remove,
            false => Edit::Element(new),
        };
        edits.push(("pBdr", edit));
    }
    if f.shading != was.shading {
        let edit = f.shading.as_ref().map_or(Edit::Remove, |c| {
            let rgb = match c {
                Color::Auto => "auto".into(),
                _ => format!("{:06X}", doc.color_rgb(c)),
            };
            let theme = match c {
                Color::Theme { color, tint, shade } => {
                    let part = |name: &str, v: &Option<u8>| {
                        v.map_or(String::new(), |v| format!(" {}=\"{v:02X}\"", w.q(name)))
                    };
                    format!(
                        " {}=\"{}\"{}{}",
                        w.q("themeFill"),
                        name_of(THEME_COLORS, *color),
                        part("themeFillTint", tint),
                        part("themeFillShade", shade),
                    )
                }
                _ => String::new(),
            };
            Edit::Element(format!(
                "<{} {}=\"clear\" {}=\"auto\" {}=\"{rgb}\"{theme}/>",
                w.q("shd"),
                w.q("val"),
                w.q("color"),
                w.q("fill"),
            ))
        });
        edits.push(("shd", edit));
    }
    for (local, markup) in extra {
        edits.push((local.as_str(), Edit::Element(markup.clone())));
    }
    if base.is_none() && edits.is_empty() {
        return Ok(String::new());
    }
    patch(base, &w.q("pPr"), w, PPR_ORDER, edits, "pPr")
}
