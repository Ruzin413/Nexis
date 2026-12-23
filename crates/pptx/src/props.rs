//! DrawingML formatting: colours, fills, outlines, character and paragraph
//! properties, text box properties. Each is read from its element's text,
//! and written back by changing only what differs from the markup it was
//! read from.

use std::collections::HashMap;
use std::sync::Arc;

use ed_model::doc::*;
use ed_model::slides::*;
use ed_opc::Relationship;

use crate::xml::{self, Node};
use crate::{Error, look};

/// What reading needs besides the markup: the theme and colour map for
/// colours the model cannot hold, and the part's relationships for links.
pub(crate) struct Ctx<'a> {
    pub theme: &'a Theme,
    pub map: ColorMap,
    pub rels: &'a [Relationship],
    /// The part `rels` belongs to.
    pub part: &'a str,
    /// The slides by part name, for links to them.
    pub slides: &'a HashMap<String, SlideId>,
}

/// The element and its direct children.
pub(crate) fn parts(element: &str) -> Result<(Node, Vec<Node>), Error> {
    let root = xml::root(element, "")?;
    let children = xml::children(element, &root, "")?;
    Ok((root, children))
}

pub(crate) fn attrs(element: &str, node: &Node) -> Vec<(String, String)> {
    xml::tag_attrs(node.tag(element), "").unwrap_or_default()
}

fn int(v: Option<&str>) -> Option<i64> {
    let v: i64 = v?.trim().parse().ok()?;
    Some(v.clamp(-1_000_000_000_000, 1_000_000_000_000))
}

pub(crate) fn emu(v: Option<&str>) -> Option<Emu> {
    int(v)
}

pub(crate) fn i32v(v: Option<&str>) -> Option<i32> {
    int(v).map(|v| v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
}

pub(crate) fn u32v(v: Option<&str>) -> Option<u32> {
    int(v).map(|v| v.clamp(0, i64::from(u32::MAX)) as u32)
}

pub(crate) fn toggle(v: Option<&str>) -> Option<bool> {
    v.map(|v| matches!(v, "1" | "true" | "on"))
}

// ---------------------------------------------------------------------------
// Colours

const SCHEME: &[(&str, ThemeColor)] = &[
    ("dk1", ThemeColor::Dark1),
    ("lt1", ThemeColor::Light1),
    ("dk2", ThemeColor::Dark2),
    ("lt2", ThemeColor::Light2),
    ("accent1", ThemeColor::Accent1),
    ("accent2", ThemeColor::Accent2),
    ("accent3", ThemeColor::Accent3),
    ("accent4", ThemeColor::Accent4),
    ("accent5", ThemeColor::Accent5),
    ("accent6", ThemeColor::Accent6),
    ("hlink", ThemeColor::Hyperlink),
    ("folHlink", ThemeColor::FollowedHyperlink),
    ("tx1", ThemeColor::Text1),
    ("bg1", ThemeColor::Background1),
    ("tx2", ThemeColor::Text2),
    ("bg2", ThemeColor::Background2),
];

pub(crate) fn scheme_color(name: &str) -> Option<ThemeColor> {
    SCHEME.iter().find(|(n, _)| *n == name).map(|(_, c)| *c)
}

pub(crate) fn scheme_name(c: ThemeColor) -> &'static str {
    SCHEME
        .iter()
        .find(|(_, x)| *x == c)
        .map_or("tx1", |(n, _)| n)
}

/// Common preset colour names; others read as black.
const PRESET: &[(&str, u32)] = &[
    ("black", 0x000000),
    ("white", 0xFFFFFF),
    ("red", 0xFF0000),
    ("green", 0x008000),
    ("lime", 0x00FF00),
    ("blue", 0x0000FF),
    ("yellow", 0xFFFF00),
    ("cyan", 0x00FFFF),
    ("magenta", 0xFF00FF),
    ("gray", 0x808080),
    ("grey", 0x808080),
    ("silver", 0xC0C0C0),
    ("orange", 0xFFA500),
    ("purple", 0x800080),
    ("navy", 0x000080),
    ("maroon", 0x800000),
    ("darkBlue", 0x00008B),
    ("darkRed", 0x8B0000),
    ("darkGreen", 0x006400),
    ("darkGray", 0xA9A9A9),
    ("lightGray", 0xD3D3D3),
];

fn hex(v: Option<&str>) -> Option<u32> {
    let v = v?.trim();
    (v.len() == 6)
        .then(|| u32::from_str_radix(v, 16).ok())
        .flatten()
}

/// A colour element (`a:srgbClr`, `a:schemeClr`, ...). Luminance changes
/// of theme colours become tint or shade of the model; anything the model cannot hold
/// exactly becomes the RGB value it shows as.
pub(crate) fn read_color(element: &str, ctx: &Ctx) -> Option<Color> {
    let (root, children) = parts(element).ok()?;
    let a = attrs(element, &root);
    let val = xml::get(&a, "val");
    let mut lum_mod: Option<f64> = None;
    let mut lum_off: Option<f64> = None;
    let mut tint: Option<f64> = None;
    let mut shade: Option<f64> = None;
    let mut other_mods = false;
    for c in &children {
        let v = int(xml::get(&attrs(element, c), "val")).map(|v| v as f64 / 100_000.0);
        match c.local.as_str() {
            "lumMod" => lum_mod = v,
            "lumOff" => lum_off = v,
            "tint" => tint = v,
            "shade" => shade = v,
            // Transparency does not change the colour itself.
            "alpha" => {}
            _ => other_mods = true,
        }
    }
    let base = match root.local.as_str() {
        "srgbClr" => Color::Rgb(hex(val)?),
        "sysClr" => Color::Rgb(hex(xml::get(&a, "lastClr")).unwrap_or(0)),
        "prstClr" => Color::Rgb(
            PRESET
                .iter()
                .find(|(n, _)| Some(*n) == val)
                .map_or(0, |(_, v)| *v),
        ),
        "scrgbClr" => {
            let ch = |k: &str| encode(int(xml::get(&a, k)).unwrap_or(0) as f64 / 100_000.0);
            Color::Rgb((ch("r") << 16) | (ch("g") << 8) | ch("b"))
        }
        "schemeClr" => Color::Theme {
            // The placeholder colour of theme styles reads as Text 1.
            color: val.and_then(scheme_color).unwrap_or(ThemeColor::Text1),
            tint: None,
            shade: None,
        },
        _ => return None,
    };
    let byte = |v: f64| (v * 255.0).round().clamp(0.0, 255.0) as u8;
    let (m, o) = (lum_mod.unwrap_or(1.0), lum_off.unwrap_or(0.0));
    let plain = lum_mod.is_none() && lum_off.is_none() && tint.is_none() && shade.is_none();
    if plain && !other_mods {
        return Some(base);
    }
    if let (Color::Theme { color, .. }, false) = (&base, other_mods) {
        let color = *color;
        if tint.is_none() && shade.is_none() {
            if o == 0.0 && m <= 1.0 {
                return Some(Color::Theme {
                    color,
                    tint: None,
                    shade: Some(byte(m)),
                });
            }
            if (m + o - 1.0).abs() < 1e-3 {
                return Some(Color::Theme {
                    color,
                    tint: Some(byte(m)),
                    shade: None,
                });
            }
        }
    }
    let change = |c: &Node| {
        let v = int(xml::get(&attrs(element, c), "val"))?;
        let v = v.clamp(-10_000_000, 10_000_000) as i32;
        Some(match c.local.as_str() {
            "lumMod" => ColorChange::LumMod(v),
            "lumOff" => ColorChange::LumOff(v),
            "tint" => ColorChange::Tint(v),
            "shade" => ColorChange::Shade(v),
            _ => return None,
        })
    };
    let changes: Vec<ColorChange> = children.iter().filter_map(change).collect();
    if let (Color::Theme { color, .. }, [one], false) = (&base, &changes[..], other_mods) {
        let mixed = match *one {
            ColorChange::Tint(left) => Some((true, left)),
            ColorChange::Shade(left) => Some((false, left)),
            _ => None,
        };
        if let Some((white, left)) = mixed.filter(|m| (0..=100_000).contains(&m.1)) {
            return Some(Color::Mixed {
                color: *color,
                white,
                left,
            });
        }
    }
    // What it shows as.
    let rgb = resolve_rgb(ctx.theme, ctx.map, &base);
    Some(Color::Rgb(ColorChange::all(&changes, rgb)))
}

/// A channel from linear light, as a byte.
fn encode(linear: f64) -> u32 {
    let s = if linear <= 0.003_130_8 {
        linear * 12.92
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    };
    (s.clamp(0.0, 1.0) * 255.0).round() as u32
}

/// The markup of a colour.
pub(crate) fn color_xml(c: &Color) -> String {
    match c {
        Color::Auto => r#"<a:schemeClr val="tx1"/>"#.into(),
        Color::Rgb(v) => format!(r#"<a:srgbClr val="{:06X}"/>"#, v & 0xFF_FFFF),
        Color::Theme { color, tint, shade } => {
            let name = scheme_name(*color);
            let pct = |v: u8| (u32::from(v) * 100_000 + 127) / 255;
            let mut mods = String::new();
            if let Some(t) = tint {
                let m = pct(*t);
                mods.push_str(&format!(
                    r#"<a:lumMod val="{m}"/><a:lumOff val="{}"/>"#,
                    100_000 - m
                ));
            }
            if let Some(s) = shade {
                mods.push_str(&format!(r#"<a:lumMod val="{}"/>"#, pct(*s)));
            }
            if mods.is_empty() {
                format!(r#"<a:schemeClr val="{name}"/>"#)
            } else {
                format!(r#"<a:schemeClr val="{name}">{mods}</a:schemeClr>"#)
            }
        }
        Color::Mixed { color, white, left } => {
            let name = scheme_name(*color);
            let change = if *white { "tint" } else { "shade" };
            format!(r#"<a:schemeClr val="{name}"><a:{change} val="{left}"/></a:schemeClr>"#)
        }
    }
}

// ---------------------------------------------------------------------------
// Fills and outlines

pub(crate) const FILLS: &[&str] = &[
    "noFill",
    "solidFill",
    "gradFill",
    "blipFill",
    "pattFill",
    "grpFill",
];

/// A fill element's meaning.
pub(crate) fn read_fill(element: &str, ctx: &Ctx) -> Option<Fill> {
    let (root, children) = parts(element).ok()?;
    Some(match root.local.as_str() {
        "noFill" => Fill::None,
        "solidFill" => match children.first() {
            Some(c) => Fill::Solid(read_color(c.text(element), ctx)?),
            None => Fill::Other(element.into()),
        },
        _ => Fill::Other(element.into()),
    })
}

/// The first fill among `children`.
pub(crate) fn fill_of(element: &str, children: &[Node], ctx: &Ctx) -> Option<Fill> {
    children
        .iter()
        .find(|c| FILLS.contains(&c.local.as_str()))
        .and_then(|c| read_fill(c.text(element), ctx))
}

pub(crate) fn fill_xml(f: &Fill) -> String {
    match f {
        Fill::None => "<a:noFill/>".into(),
        Fill::Solid(c) => format!("<a:solidFill>{}</a:solidFill>", color_xml(c)),
        Fill::Other(raw) => raw.to_string(),
    }
}

/// A colour where the theme is not known: one of its names stays a name.
fn color_alone(element: &str) -> Option<Color> {
    let ctx = Ctx {
        theme: &Theme::default(),
        map: ColorMap::default(),
        rels: &[],
        part: "",
        slides: &HashMap::new(),
    };
    read_color(element, &ctx)
}

/// The first element inside of one.
fn kids_of(element: &str) -> Option<String> {
    let (_, children) = parts(element).ok()?;
    Some(children.first()?.text(element).to_owned())
}

pub(crate) fn read_outline(element: &str, ctx: &Ctx) -> Option<Outline> {
    let (root, children) = parts(element).ok()?;
    let a = attrs(element, &root);
    Some(Outline {
        width: emu(xml::get(&a, "w")),
        fill: fill_of(element, &children, ctx),
        dash: children
            .iter()
            .find(|c| c.local == "prstDash")
            .and_then(|c| xml::get(&attrs(element, c), "val").map(str::to_string)),
        ends: crate::form::read_ends(element, &children),
        alpha: children
            .iter()
            .find(|c| c.local == "solidFill")
            .and_then(|c| kids_of(c.text(element)))
            .map(|color| look::alpha_of(&color))
            .filter(|a| *a < OPAQUE),
    })
}

const LN_ORDER: &[&str] = &[
    "noFill",
    "solidFill",
    "gradFill",
    "pattFill",
    "prstDash",
    "custDash",
    "round",
    "bevel",
    "miter",
    "headEnd",
    "tailEnd",
    "extLst",
];

/// `a:ln` for `new`, changed from `base` where it differs from `old`.
pub(crate) fn write_outline(
    base: Option<&str>,
    old: &Outline,
    new: &Outline,
) -> Result<String, Error> {
    let mut s = base.unwrap_or("<a:ln/>").to_string();
    if old.width != new.width {
        s = set_root_attrs(&s, &[("w", new.width.map(|w| w.to_string()))])?;
    }
    if (&old.fill, old.alpha) != (&new.fill, new.alpha) {
        let f = match (&new.fill, new.alpha) {
            (Some(Fill::Solid(c)), Some(alpha)) => {
                format!("<a:solidFill>{}</a:solidFill>", look::color_xml(c, alpha)?)
            }
            (fill, _) => fill.as_ref().map(fill_xml).unwrap_or_default(),
        };
        s = set_children(&s, FILLS, &f, LN_ORDER)?;
    }
    if old.dash != new.dash {
        let d = new
            .dash
            .as_ref()
            .map(|d| format!(r#"<a:prstDash val="{}"/>"#, xml::escape_attr(d)))
            .unwrap_or_default();
        s = set_children(&s, &["prstDash", "custDash"], &d, LN_ORDER)?;
    }
    crate::form::patch_ends(s, old, new, LN_ORDER)
}

// ---------------------------------------------------------------------------
// Editing elements as text

/// `element` with the children whose local name is in `names` replaced by
/// `new` (nothing removes them), placed where `order` puts `names[0]`.
pub(crate) fn set_children(
    element: &str,
    names: &[&str],
    new: &str,
    order: &[&str],
) -> Result<String, Error> {
    let (root, children) = parts(element)?;
    let rank = |n: &str| order.iter().position(|o| *o == n).unwrap_or(order.len());
    let mine = rank(names[0]);
    let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for c in &children {
        if names.contains(&c.local.as_str()) {
            edits.push((c.range(), String::new()));
        }
    }
    let at = children
        .iter()
        .find(|c| !names.contains(&c.local.as_str()) && rank(&c.local) > mine)
        .map_or(root.inner_end, |c| c.start);
    if root.empty {
        if new.is_empty() {
            return Ok(element.to_string());
        }
        let open = xml::open_tag(root.tag(element));
        let name = xml::tag_name(root.tag(element));
        return Ok(format!(
            "{}{open}{new}</{name}>{}",
            &element[..root.start],
            &element[root.end..]
        ));
    }
    edits.push((at..at, new.to_string()));
    Ok(splice_stable(element, edits))
}

/// Like [`xml::splice`], but an insert at the end of a removed range lands
/// after the removal.
fn splice_stable(xml: &str, mut edits: Vec<(std::ops::Range<usize>, String)>) -> String {
    edits.sort_by_key(|(r, _)| (r.start, r.end != r.start, r.end));
    let mut out = String::with_capacity(xml.len());
    let mut at = 0;
    for (range, text) in edits {
        if range.start < at {
            continue;
        }
        out.push_str(&xml[at..range.start]);
        out.push_str(&text);
        at = range.end;
    }
    out.push_str(&xml[at..]);
    out
}

/// Sets (Some) or removes (None) attributes of the root element.
pub(crate) fn set_root_attrs(
    element: &str,
    changes: &[(&str, Option<String>)],
) -> Result<String, Error> {
    let root = xml::root(element, "")?;
    let changes: Vec<(String, Option<String>)> = changes
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect();
    let tag = xml::set_attrs(root.tag(element), &changes, "")?;
    Ok(format!(
        "{}{tag}{}",
        &element[..root.start],
        &element[root.tag_end..]
    ))
}

/// The element renamed to `name`.
pub(crate) fn rename(element: &str, name: &str) -> Result<String, Error> {
    let root = xml::root(element, "")?;
    let old = xml::tag_name(root.tag(element));
    if old == name {
        return Ok(element.to_string());
    }
    let tag = root.tag(element);
    let new_tag = format!("<{name}{}", &tag[1 + old.len()..]);
    if root.empty {
        return Ok(new_tag);
    }
    Ok(format!(
        "{new_tag}{}</{name}>",
        &element[root.tag_end..root.inner_end]
    ))
}

// ---------------------------------------------------------------------------
// Character properties

const RPR_ORDER: &[&str] = &[
    "ln",
    "noFill",
    "solidFill",
    "gradFill",
    "blipFill",
    "pattFill",
    "grpFill",
    "effectLst",
    "effectDag",
    "highlight",
    "uLnTx",
    "uLn",
    "uFillTx",
    "uFill",
    "latin",
    "ea",
    "cs",
    "sym",
    "hlinkClick",
    "hlinkMouseOver",
    "rtl",
    "extLst",
];

const UNDERLINES: &[(&str, Underline)] = &[
    ("none", Underline::None),
    ("sng", Underline::Single),
    ("words", Underline::Words),
    ("dbl", Underline::Double),
    ("heavy", Underline::Thick),
    ("dotted", Underline::Dotted),
    ("dash", Underline::Dash),
    ("wavy", Underline::Wave),
];

fn underline(v: &str) -> Underline {
    UNDERLINES
        .iter()
        .find(|(n, _)| *n == v)
        .map_or_else(|| Underline::Other(v.to_string()), |(_, u)| u.clone())
}

fn underline_name(u: &Underline) -> &str {
    match u {
        Underline::Other(s) => s,
        u => UNDERLINES
            .iter()
            .find(|(_, x)| x == u)
            .map_or("sng", |(n, _)| n),
    }
}

fn font_ref(v: &str) -> Option<FontRef> {
    use ThemeFont::*;
    Some(match v {
        "" => return None,
        "+mj-lt" => FontRef::Theme(MajorAscii),
        "+mj-ea" => FontRef::Theme(MajorEastAsia),
        "+mj-cs" => FontRef::Theme(MajorBidi),
        "+mn-lt" => FontRef::Theme(MinorAscii),
        "+mn-ea" => FontRef::Theme(MinorEastAsia),
        "+mn-cs" => FontRef::Theme(MinorBidi),
        name => FontRef::Name(name.to_string()),
    })
}

fn font_name(f: &FontRef) -> String {
    use ThemeFont::*;
    match f {
        FontRef::Name(n) => n.clone(),
        FontRef::Theme(t) => match t {
            MajorAscii | MajorHAnsi => "+mj-lt",
            MajorEastAsia => "+mj-ea",
            MajorBidi => "+mj-cs",
            MinorAscii | MinorHAnsi => "+mn-lt",
            MinorEastAsia => "+mn-ea",
            MinorBidi => "+mn-cs",
        }
        .to_string(),
    }
}

fn highlight_of(rgb: u32) -> Option<Highlight> {
    use Highlight::*;
    [
        Black,
        Blue,
        Cyan,
        Green,
        Magenta,
        Red,
        Yellow,
        White,
        DarkBlue,
        DarkCyan,
        DarkGreen,
        DarkMagenta,
        DarkRed,
        DarkYellow,
        DarkGray,
        LightGray,
    ]
    .into_iter()
    .find(|h| h.rgb() == Some(rgb))
}

/// Reads `a:rPr`, `a:defRPr` or `a:endParaRPr`; the origin is the markup.
pub(crate) fn read_rpr(element: &str, ctx: &Ctx) -> CharFormat {
    let mut f = CharFormat {
        origin: Some(element.into()),
        ..CharFormat::default()
    };
    let Ok((root, children)) = parts(element) else {
        return f;
    };
    let a = attrs(element, &root);
    f.bold = toggle(xml::get(&a, "b"));
    f.italic = toggle(xml::get(&a, "i"));
    f.underline = xml::get(&a, "u").map(underline);
    match xml::get(&a, "strike") {
        Some("sngStrike") => f.strike = Some(true),
        Some("dblStrike") => f.double_strike = Some(true),
        Some("noStrike") => f.strike = Some(false),
        _ => {}
    }
    f.language = xml::get(&a, "lang").map(str::to_string);
    f.no_proof = toggle(xml::get(&a, "noProof"));
    f.spacing = i32v(xml::get(&a, "spc")).map(|s| s.clamp(-400_000, 400_000));
    let mut letters = LetterLook::default();
    // Hundredths of a point to half-points.
    f.size = u32v(xml::get(&a, "sz")).map(|s| (s + 25) / 50);
    f.vertical = i32v(xml::get(&a, "baseline")).map(|b| match b {
        0 => VerticalAlign::Baseline,
        b if b > 0 => VerticalAlign::Superscript,
        _ => VerticalAlign::Subscript,
    });
    for c in &children {
        let ca = attrs(element, c);
        match c.local.as_str() {
            "solidFill" => {
                if let Some(Fill::Solid(color)) = read_fill(c.text(element), ctx) {
                    f.color = Some(color);
                }
                letters.fill = letter_fill(c.text(element), ctx);
            }
            "ln" => letters.outline = read_outline(c.text(element), ctx),
            "noFill" => letters.fill = Some(LetterFill::None),
            "effectLst" => letters.shadow = look::read_shadow(c.text(element), ctx),
            "highlight" => {
                let t = c.text(element);
                let color = parts(t)
                    .ok()
                    .and_then(|(_, inner)| read_color(inner.first()?.text(t), ctx));
                f.highlight = color.and_then(|c| match c {
                    Color::Rgb(v) => highlight_of(v),
                    _ => None,
                });
            }
            "gradFill" => letters.fill = letter_fill(c.text(element), ctx),
            "latin" => f.font = xml::get(&ca, "typeface").and_then(font_ref),
            "ea" => f.font_east_asia = xml::get(&ca, "typeface").and_then(font_ref),
            "cs" => f.font_cs = xml::get(&ca, "typeface").and_then(font_ref),
            "hlinkClick" => {
                let id = xml::get(&ca, "id");
                let rel = id.and_then(|id| ctx.rels.iter().find(|r| r.id == id));
                let action = xml::get(&ca, "action").unwrap_or("");
                let to_slide = id
                    .and_then(|id| look::linked_slide(id, ctx))
                    .and_then(|s| LinkTarget::Slide(s).text_link());
                f.link = Some(Link {
                    url: rel.filter(|r| r.external).map(|r| r.target.clone()),
                    anchor: (!action.is_empty() || rel.is_some_and(|r| !r.external)).then(|| {
                        rel.filter(|r| !r.external)
                            .map_or(action.to_string(), |r| r.target.clone())
                    }),
                    tooltip: xml::get(&ca, "tooltip").map(str::to_string),
                });
                if let (Some(l), Some(s)) = (&mut f.link, to_slide) {
                    l.anchor = s.anchor;
                }
            }
            _ => {}
        }
    }
    f.look = (!letters.is_plain()).then(|| Arc::new(letters));
    f
}

/// A gradient or a see-through color of letters.
fn letter_fill(element: &str, ctx: &Ctx) -> Option<LetterFill> {
    match look::read_detail(element, ctx, &|_| None)? {
        FillDetail::Gradient(g) => Some(LetterFill::Gradient(g)),
        FillDetail::Picture(_) => None,
    }
}

fn plain(f: &CharFormat) -> CharFormat {
    CharFormat {
        origin: None,
        ..f.clone()
    }
}

/// Character properties as an element named `name`, changed from their
/// origin where they differ. `link_id` gives a relationship id for a new
/// link's address or slide.
pub(crate) fn write_rpr(
    name: &str,
    new: &CharFormat,
    ctx: &Ctx,
    link_id: &mut dyn FnMut(&LinkTarget) -> Option<String>,
) -> Result<String, Error> {
    let (mut s, old) = match &new.origin {
        Some(o) => (rename(o, name)?, read_rpr(o, ctx)),
        None => (format!("<{name}/>"), CharFormat::default()),
    };
    if plain(&old) == plain(new) {
        return Ok(s);
    }
    let mut changes: Vec<(&str, Option<String>)> = Vec::new();
    let flag = |v: Option<bool>| v.map(|b| if b { "1" } else { "0" }.to_string());
    if old.bold != new.bold {
        changes.push(("b", flag(new.bold)));
    }
    if old.italic != new.italic {
        changes.push(("i", flag(new.italic)));
    }
    if old.underline != new.underline {
        changes.push((
            "u",
            new.underline.as_ref().map(|u| underline_name(u).into()),
        ));
    }
    if old.strike != new.strike || old.double_strike != new.double_strike {
        let v = match (new.double_strike, new.strike) {
            (Some(true), _) => Some("dblStrike"),
            (_, Some(true)) => Some("sngStrike"),
            (_, Some(false)) | (Some(false), None) => Some("noStrike"),
            (None, None) => None,
        };
        changes.push(("strike", v.map(str::to_string)));
    }
    if old.size != new.size {
        changes.push(("sz", new.size.map(|v| (v.clamp(2, 8000) * 50).to_string())));
    }
    if old.vertical != new.vertical {
        let v = new.vertical.map(|v| match v {
            VerticalAlign::Baseline => "0",
            VerticalAlign::Superscript => "30000",
            VerticalAlign::Subscript => "-25000",
        });
        changes.push(("baseline", v.map(str::to_string)));
    }
    if old.spacing != new.spacing {
        changes.push(("spc", new.spacing.map(|s| s.to_string())));
    }
    if old.language != new.language {
        changes.push(("lang", new.language.clone()));
    }
    if old.no_proof != new.no_proof {
        changes.push(("noProof", flag(new.no_proof)));
    }
    if !changes.is_empty() {
        s = set_root_attrs(&s, &changes)?;
    }
    let (none, was, now) = (LetterLook::default(), &old.look, &new.look);
    let (was, now) = (was.as_deref(), now.as_deref());
    let (was, now) = (was.unwrap_or(&none), now.unwrap_or(&none));
    if old.color != new.color || was.fill != now.fill {
        let f = match (&now.fill, &new.color) {
            (Some(LetterFill::None), _) => fill_xml(&Fill::None),
            (Some(LetterFill::Gradient(g)), _) => {
                let detail = FillDetail::Gradient(g.clone());
                look::detail_xml(&detail, &mut |_| String::new())?
            }
            (None, Some(c)) => fill_xml(&Fill::Solid(c.clone())),
            (None, None) => String::new(),
        };
        s = set_children(&s, FILLS, &f, RPR_ORDER)?;
    }
    if was.outline != now.outline || was.shadow != now.shadow {
        let (_, had) = parts(&s)?;
        let had = |name: &str| had.iter().find(|c| c.local == name);
        let ln = had("ln").map(|c| c.text(&s).to_string());
        let effects = had("effectLst").map(|c| c.text(&s).to_string());
        if was.outline != now.outline {
            let plain = Outline::default();
            let old = was.outline.as_ref().unwrap_or(&plain);
            let ln = match &now.outline {
                Some(new) => write_outline(ln.as_deref(), old, new)?,
                None => String::new(),
            };
            s = set_children(&s, &["ln"], &ln, RPR_ORDER)?;
        }
        if was.shadow != now.shadow {
            let (old, new) = (was.shadow.as_ref(), now.shadow.as_ref());
            let effects = look::write_shadow(effects.as_deref(), old, new)?;
            s = set_children(&s, &["effectLst"], &effects, RPR_ORDER)?;
        }
    }
    if old.highlight != new.highlight {
        let h = new
            .highlight
            .and_then(Highlight::rgb)
            .map(|v| format!("<a:highlight>{}</a:highlight>", color_xml(&Color::Rgb(v))))
            .unwrap_or_default();
        s = set_children(&s, &["highlight"], &h, RPR_ORDER)?;
    }
    for (local, o, n) in [
        ("latin", &old.font, &new.font),
        ("ea", &old.font_east_asia, &new.font_east_asia),
        ("cs", &old.font_cs, &new.font_cs),
    ] {
        if o != n {
            let e = n
                .as_ref()
                .map(|f| {
                    format!(
                        r#"<a:{local} typeface="{}"/>"#,
                        xml::escape_attr(&font_name(f))
                    )
                })
                .unwrap_or_default();
            s = set_children(&s, &[local], &e, RPR_ORDER)?;
        }
    }
    if old.link != new.link {
        let target = new.link.as_ref().and_then(LinkTarget::of_text);
        let tooltip = new.link.as_ref().and_then(|l| l.tooltip.as_deref());
        let e = target.map_or(String::new(), |t| look::link_xml(&t, tooltip, link_id));
        s = set_children(&s, &["hlinkClick"], &e, RPR_ORDER)?;
    }
    Ok(s)
}

// ---------------------------------------------------------------------------
// Paragraph properties

const PPR_ORDER: &[&str] = &[
    "lnSpc",
    "spcBef",
    "spcAft",
    "buClrTx",
    "buClr",
    "buSzTx",
    "buSzPct",
    "buSzPts",
    "buFontTx",
    "buFont",
    "buNone",
    "buAutoNum",
    "buChar",
    "buBlip",
    "tabLst",
    "defRPr",
    "extLst",
];

const BULLETS: &[&str] = &["buNone", "buAutoNum", "buChar", "buBlip"];

fn align(v: &str) -> Align {
    match v {
        "l" => Align::Left,
        "ctr" => Align::Center,
        "r" => Align::Right,
        "just" => Align::Justify,
        "dist" => Align::Distribute,
        other => Align::Other(other.to_string()),
    }
}

fn align_name(a: &Align) -> &str {
    match a {
        Align::Left => "l",
        Align::Center => "ctr",
        Align::Right => "r",
        Align::Justify => "just",
        Align::Distribute => "dist",
        Align::Other(s) => s,
    }
}

fn read_spacing(element: &str) -> Option<Spacing> {
    let (_, children) = parts(element).ok()?;
    let c = children.first()?;
    let v = i32v(xml::get(&attrs(element, c), "val"))?;
    match c.local.as_str() {
        "spcPct" => Some(Spacing::Percent(v)),
        "spcPts" => Some(Spacing::Points(v)),
        _ => None,
    }
}

fn spacing_xml(local: &str, s: &Spacing) -> String {
    match s {
        Spacing::Percent(v) => format!(r#"<a:{local}><a:spcPct val="{v}"/></a:{local}>"#),
        Spacing::Points(v) => format!(r#"<a:{local}><a:spcPts val="{v}"/></a:{local}>"#),
    }
}

/// Reads `a:pPr` or a level's `a:lvlNpPr`; the origin is the markup.
pub(crate) fn read_ppr(element: &str) -> SlideParaFormat {
    let mut f = SlideParaFormat {
        origin: Some(element.into()),
        ..SlideParaFormat::default()
    };
    let Ok((root, children)) = parts(element) else {
        return f;
    };
    let a = attrs(element, &root);
    f.align = xml::get(&a, "algn").map(align);
    f.level = u32v(xml::get(&a, "lvl")).map(|l| l.min(8) as u8);
    f.margin_left = emu(xml::get(&a, "marL"));
    f.indent = emu(xml::get(&a, "indent"));
    for c in &children {
        let t = c.text(element);
        let ca = attrs(element, c);
        match c.local.as_str() {
            "lnSpc" => f.line_spacing = read_spacing(t),
            "spcBef" => f.space_before = read_spacing(t),
            "spcAft" => f.space_after = read_spacing(t),
            "buFontTx" => f.bullet_font = Some(BulletFont::OfText),
            "buClrTx" => f.bullet_color = Some(BulletColor::OfText),
            "buClr" => {
                let color = kids_of(t).and_then(|c| color_alone(&c));
                f.bullet_color = color.map(BulletColor::Of);
            }
            "buFont" => {
                let name = xml::get(&ca, "typeface").and_then(font_ref);
                f.bullet_font = name.map(BulletFont::Named);
            }
            "buNone" => f.bullet = Some(Bullet::None),
            "buChar" => {
                f.bullet = Some(Bullet::Char(
                    xml::get(&ca, "char").unwrap_or("•").to_string(),
                ))
            }
            "buAutoNum" => {
                f.bullet = Some(Bullet::AutoNumber {
                    scheme: xml::get(&ca, "type").unwrap_or("arabicPeriod").to_string(),
                    start: u32v(xml::get(&ca, "startAt")).unwrap_or(1),
                })
            }
            "buBlip" => f.bullet = Some(Bullet::Other(t.into())),
            _ => {}
        }
    }
    f
}

fn plain_para(f: &SlideParaFormat) -> SlideParaFormat {
    SlideParaFormat {
        origin: None,
        ..f.clone()
    }
}

/// Paragraph properties as an element named `name`, changed from their
/// origin where they differ; `def_rpr` replaces the level's default run
/// properties when given.
pub(crate) fn write_ppr(
    name: &str,
    new: &SlideParaFormat,
    def_rpr: Option<String>,
) -> Result<String, Error> {
    let (mut s, old) = match &new.origin {
        Some(o) => (rename(o, name)?, read_ppr(o)),
        None => (format!("<{name}/>"), SlideParaFormat::default()),
    };
    if plain_para(&old) != plain_para(new) {
        let mut changes: Vec<(&str, Option<String>)> = Vec::new();
        if old.align != new.align {
            changes.push(("algn", new.align.as_ref().map(|a| align_name(a).into())));
        }
        if old.level != new.level {
            changes.push(("lvl", new.level.map(|l| l.to_string())));
        }
        if old.margin_left != new.margin_left {
            changes.push(("marL", new.margin_left.map(|v| v.to_string())));
        }
        if old.indent != new.indent {
            changes.push(("indent", new.indent.map(|v| v.to_string())));
        }
        if !changes.is_empty() {
            s = set_root_attrs(&s, &changes)?;
        }
        for (local, o, n) in [
            ("lnSpc", &old.line_spacing, &new.line_spacing),
            ("spcBef", &old.space_before, &new.space_before),
            ("spcAft", &old.space_after, &new.space_after),
        ] {
            if o != n {
                let e = n
                    .as_ref()
                    .map(|v| spacing_xml(local, v))
                    .unwrap_or_default();
                s = set_children(&s, &[local], &e, PPR_ORDER)?;
            }
        }
        if old.bullet_font != new.bullet_font {
            let e = match &new.bullet_font {
                None => String::new(),
                Some(BulletFont::OfText) => "<a:buFontTx/>".into(),
                Some(BulletFont::Named(f)) => {
                    let name = font_name(f);
                    format!(r#"<a:buFont typeface="{}"/>"#, xml::escape_attr(&name))
                }
            };
            s = set_children(&s, &["buFontTx", "buFont"], &e, PPR_ORDER)?;
        }
        if old.bullet != new.bullet {
            let e = match &new.bullet {
                None => String::new(),
                Some(Bullet::None) => "<a:buNone/>".into(),
                Some(Bullet::Char(c)) => {
                    format!(r#"<a:buChar char="{}"/>"#, xml::escape_attr(c))
                }
                Some(Bullet::AutoNumber { scheme, start }) => {
                    let at = if *start == 1 {
                        String::new()
                    } else {
                        format!(r#" startAt="{start}""#)
                    };
                    format!(r#"<a:buAutoNum type="{}"{at}/>"#, xml::escape_attr(scheme))
                }
                Some(Bullet::Other(raw)) => raw.to_string(),
            };
            s = set_children(&s, BULLETS, &e, PPR_ORDER)?;
        }
    }
    if let Some(d) = def_rpr {
        s = set_children(&s, &["defRPr"], &d, PPR_ORDER)?;
    }
    Ok(s)
}

// ---------------------------------------------------------------------------
// Text box properties and list styles

fn anchor(v: &str) -> Option<TextAnchor> {
    Some(match v {
        "t" => TextAnchor::Top,
        "ctr" => TextAnchor::Middle,
        "b" => TextAnchor::Bottom,
        "just" => TextAnchor::Justified,
        "dist" => TextAnchor::Distributed,
        _ => return None,
    })
}

pub(crate) fn anchor_name(a: TextAnchor) -> &'static str {
    match a {
        TextAnchor::Top => "t",
        TextAnchor::Middle => "ctr",
        TextAnchor::Bottom => "b",
        TextAnchor::Justified => "just",
        TextAnchor::Distributed => "dist",
    }
}

pub(crate) fn read_body_pr(element: &str) -> BodyProps {
    let Ok((root, children)) = parts(element) else {
        return BodyProps::default();
    };
    let a = attrs(element, &root);
    BodyProps {
        anchor: xml::get(&a, "anchor").and_then(anchor),
        inset_left: emu(xml::get(&a, "lIns")),
        inset_top: emu(xml::get(&a, "tIns")),
        inset_right: emu(xml::get(&a, "rIns")),
        inset_bottom: emu(xml::get(&a, "bIns")),
        wrap: xml::get(&a, "wrap").map(|w| w != "none"),
        autofit: children.iter().find_map(|c| match c.local.as_str() {
            "noAutofit" => Some(Autofit::None),
            "spAutoFit" => Some(Autofit::Resize),
            "normAutofit" => {
                let ca = attrs(element, c);
                Some(Autofit::Shrink {
                    font_scale: u32v(xml::get(&ca, "fontScale")),
                    line_reduction: u32v(xml::get(&ca, "lnSpcReduction")),
                })
            }
            _ => None,
        }),
        rotation: i32v(xml::get(&a, "rot")),
        vertical: xml::get(&a, "vert").map(str::to_string),
        warp: children
            .iter()
            .find(|c| c.local == "prstTxWarp")
            .and_then(|c| crate::form::read_warp(c.text(element))),
        columns: u32v(xml::get(&a, "numCol")).map(|n| n.clamp(1, 16)),
        column_gap: emu(xml::get(&a, "spcCol")),
    }
}

const BODY_PR_ORDER: &[&str] = &[
    "prstTxWarp",
    "noAutofit",
    "normAutofit",
    "spAutoFit",
    "scene3d",
    "sp3d",
    "flatTx",
    "extLst",
];

pub(crate) fn write_body_pr(base: Option<&str>, new: &BodyProps) -> Result<String, Error> {
    let (mut s, old) = match base {
        Some(b) => (b.to_string(), read_body_pr(b)),
        None => ("<a:bodyPr/>".to_string(), BodyProps::default()),
    };
    if old == *new {
        return Ok(s);
    }
    let mut changes: Vec<(&str, Option<String>)> = Vec::new();
    let num = |v: Option<i64>| v.map(|v| v.to_string());
    if old.anchor != new.anchor {
        changes.push(("anchor", new.anchor.map(|a| anchor_name(a).into())));
    }
    for (k, o, n) in [
        ("lIns", old.inset_left, new.inset_left),
        ("tIns", old.inset_top, new.inset_top),
        ("rIns", old.inset_right, new.inset_right),
        ("bIns", old.inset_bottom, new.inset_bottom),
    ] {
        if o != n {
            changes.push((k, num(n)));
        }
    }
    if old.wrap != new.wrap {
        changes.push((
            "wrap",
            new.wrap
                .map(|w| if w { "square" } else { "none" }.to_string()),
        ));
    }
    if old.rotation != new.rotation {
        changes.push(("rot", new.rotation.map(|r| r.to_string())));
    }
    if old.vertical != new.vertical {
        changes.push(("vert", new.vertical.clone()));
    }
    if old.columns != new.columns {
        changes.push(("numCol", new.columns.map(|n| n.to_string())));
    }
    if old.column_gap != new.column_gap {
        changes.push(("spcCol", num(new.column_gap)));
    }
    if !changes.is_empty() {
        s = set_root_attrs(&s, &changes)?;
    }
    if old.warp != new.warp {
        let warp = new.warp.as_ref().map(crate::form::warp_xml);
        s = set_children(
            &s,
            &["prstTxWarp"],
            &warp.unwrap_or_default(),
            BODY_PR_ORDER,
        )?;
    }
    if old.autofit != new.autofit {
        let e = match new.autofit {
            None => String::new(),
            Some(Autofit::None) => "<a:noAutofit/>".into(),
            Some(Autofit::Resize) => "<a:spAutoFit/>".into(),
            Some(Autofit::Shrink {
                font_scale,
                line_reduction,
            }) => {
                let mut e = String::from("<a:normAutofit");
                if let Some(v) = font_scale {
                    e.push_str(&format!(r#" fontScale="{v}""#));
                }
                if let Some(v) = line_reduction {
                    e.push_str(&format!(r#" lnSpcReduction="{v}""#));
                }
                e.push_str("/>");
                e
            }
        };
        s = set_children(
            &s,
            &["noAutofit", "normAutofit", "spAutoFit"],
            &e,
            BODY_PR_ORDER,
        )?;
    }
    Ok(s)
}

/// Reads `a:lstStyle`, `p:titleStyle`, `p:defaultTextStyle` and the like.
pub(crate) fn read_list_style(element: &str, ctx: &Ctx) -> ListStyle {
    let mut style = ListStyle::default();
    let Ok((_, children)) = parts(element) else {
        return style;
    };
    for c in &children {
        let Some(n) = c
            .local
            .strip_prefix("lvl")
            .and_then(|r| r.strip_suffix("pPr"))
            .and_then(|d| d.parse::<usize>().ok())
        else {
            continue;
        };
        if !(1..=9).contains(&n) {
            continue;
        }
        let t = c.text(element);
        let chars = parts(t)
            .ok()
            .and_then(|(_, kids)| {
                kids.iter()
                    .find(|k| k.local == "defRPr")
                    .map(|k| read_rpr(k.text(t), ctx))
            })
            .unwrap_or_default();
        style.levels[n - 1] = Some(LevelStyle {
            para: read_ppr(t),
            chars,
        });
    }
    style
}

/// `a:lstStyle` for `new`, each level written from its origin.
pub(crate) fn write_list_style(new: &ListStyle, ctx: &Ctx) -> Result<String, Error> {
    if new.is_empty() {
        return Ok("<a:lstStyle/>".into());
    }
    let mut s = String::from("<a:lstStyle>");
    for (i, l) in new.levels.iter().enumerate() {
        let Some(l) = l else { continue };
        let name = format!("a:lvl{}pPr", i + 1);
        let def = write_rpr("a:defRPr", &l.chars, ctx, &mut |_| None)?;
        let def = (l.chars.origin.is_some() || l.chars != CharFormat::default()).then_some(def);
        s.push_str(&write_ppr(&name, &l.para, def)?);
    }
    s.push_str("</a:lstStyle>");
    Ok(s)
}

#[cfg(test)]
#[path = "props_color_tests.rs"]
mod color_tests;

#[cfg(test)]
#[path = "props_bullet_tests.rs"]
mod bullet_tests;
