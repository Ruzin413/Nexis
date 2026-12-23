//! Outline, shadow and gradient of letters, and joined letters. Word keeps
//! them in the elements of DrawingML with a namespace of its own, `w14`, in
//! which every attribute has the prefix and `alpha` says how much shines
//! through instead of how opaque a colour is.

use std::sync::Arc;

use ed_model::doc::{CharFormat, ShapeFill, ShapeLine};
use ed_model::slides::{Fill, LetterFill, LetterLook, Outline, Shadow, ShadowSetting};
use ed_shapes::Dash;

use crate::Error;
use crate::drawing::{self, View};
use crate::props::W;
use crate::xml::{self, Node, Tree};

const NS: &str = "http://schemas.microsoft.com/office/word/2010/wordml";
/// Word always calls it so, and pieces of markup do not say what it means.
const PREFIX: &str = "w14";
const WHOLE: i64 = 100_000;

/// The elements of [`NS`] in run properties, in the order of its schema.
const ORDER: &[&str] = &[
    "glow",
    "shadow",
    "reflection",
    "textOutline",
    "textFill",
    "scene3d",
    "props3d",
    "ligatures",
    "numForm",
    "numSpacing",
    "stylisticSets",
    "cntxtAlts",
];

/// What the children of a `w:rPr` say.
pub(crate) fn read(
    element: &str,
    nodes: &[Node],
    part: &str,
) -> Result<Option<Arc<LetterLook>>, Error> {
    let mut out = LetterLook::default();
    for n in nodes.iter().filter(|n| n.prefix == PREFIX) {
        if !ORDER[..5].contains(&n.local.as_str()) {
            continue;
        }
        let text = turned(n.text(element), part)?;
        let tree = Tree::parse(&text, 0..text.len(), part)?;
        let view = View {
            xml: &text,
            tree: &tree,
        };
        match n.local.as_str() {
            "glow" => out.glow = view.glow_in(0),
            "reflection" => out.reflection = Some(view.reflection_in(0)),
            "shadow" => out.shadow = view.shadow_in(0).map(ShadowSetting::On),
            "textOutline" => {
                out.outline = match view.fill(0) {
                    None | Some(ShapeFill::None) => None,
                    Some(f) => {
                        let l = view.line(0, drawing::line_color(f), None);
                        Some(Outline {
                            width: Some(l.width),
                            fill: Some(Fill::Solid(l.color)),
                            dash: (l.dash != Dash::default()).then(|| l.dash.name().into()),
                            ..Outline::default()
                        })
                    }
                }
            }
            _ => {
                out.fill = match view.fill(0) {
                    Some(ShapeFill::None) => Some(LetterFill::None),
                    Some(ShapeFill::Gradient(g)) => Some(LetterFill::Gradient(g)),
                    _ => None,
                }
            }
        }
    }
    Ok((out != LetterLook::default()).then(|| Arc::new(out)))
}

/// Whether letters may join, if the children of a `w:rPr` say it.
pub(crate) fn ligatures(element: &str, nodes: &[Node]) -> Option<bool> {
    let n = nodes.iter().find(|n| n.is(PREFIX, "ligatures"))?;
    let val = xml::attr(element, n, "val")?;
    Some(val != "none")
}

/// Whether [`write`] has to change `base`, which says `was`.
pub(crate) fn differ(base: Option<&str>, f: &CharFormat, was: &CharFormat) -> bool {
    f.look != was.look
        || f.ligatures != was.ligatures
        || f.color != was.color && base.is_some_and(|b| b.contains("textFill"))
}

/// `rpr` with the effects of `f` instead of those of `was`.
pub(crate) fn write(rpr: &str, w: &W, f: &CharFormat, was: &CharFormat) -> Result<String, Error> {
    const PART: &str = "rPr";
    let root = xml::root(rpr, PART)?;
    let kids = xml::children(rpr, &root, PART)?;
    let none = LetterLook::default();
    let now = f.look.as_deref().unwrap_or(&none);
    let then = was.look.as_deref().unwrap_or(&none);
    let mut new: Vec<(&str, Option<String>)> = Vec::new();
    if now.shadow != then.shadow {
        let own = shadow_of(now).map(drawing::shadow);
        new.push(("shadow", own));
    }
    if now.outline != then.outline {
        new.push(("textOutline", outline_of(now).as_ref().map(outline)));
    }
    // Another colour takes the place of any fill the letters had.
    if now.fill != then.fill || f.color != was.color {
        let own = now.fill.as_ref().map(|f| match f {
            LetterFill::None => "<a:noFill/>".into(),
            LetterFill::Gradient(g) => drawing::gradient(g),
        });
        new.push((
            "textFill",
            own.map(|g| format!("<a:textFill>{g}</a:textFill>")),
        ));
    }
    if now.glow != then.glow {
        new.push(("glow", now.glow.as_ref().map(drawing::glow)));
    }
    if now.reflection != then.reflection {
        let own = now.reflection.as_ref().map(drawing::reflection);
        new.push(("reflection", own));
    }
    let mut own: Vec<(&str, String)> = Vec::new();
    for (local, markup) in &new {
        if let Some(m) = markup {
            own.push((local, wordml(m, local)?));
        }
    }
    if f.ligatures != was.ligatures {
        new.push(("ligatures", None));
        let val = match f.ligatures {
            Some(true) => "standardContextual",
            Some(false) => "none",
            None => "",
        };
        if !val.is_empty() {
            let e = format!("<w14:ligatures xmlns:w14=\"{NS}\" w14:val=\"{val}\"/>");
            own.push(("ligatures", e));
        }
    }
    let mut before = String::new();
    let mut last = "";
    for k in &kids {
        if k.is(w.p(), "rPrChange") {
            last = k.text(rpr);
        } else if k.prefix != PREFIX {
            before.push_str(k.text(rpr));
        } else if !new.iter().any(|(l, _)| *l == k.local) {
            own.push((&k.local, k.text(rpr).to_string()));
        }
    }
    let rank = |l: &str| ORDER.iter().position(|o| *o == l).unwrap_or(ORDER.len());
    own.sort_by_key(|(l, _)| rank(l));
    if before.is_empty() && own.is_empty() && last.is_empty() {
        return Ok(String::new());
    }
    let own: String = own.into_iter().map(|(_, e)| e).collect();
    let tag = xml::open_tag(root.tag(rpr));
    let name = xml::tag_name(&tag);
    Ok(format!("{tag}{before}{own}{last}</{name}>"))
}

fn shadow_of(look: &LetterLook) -> Option<&Shadow> {
    match look.shadow.as_ref()? {
        ShadowSetting::On(s) => Some(s),
        ShadowSetting::Off => None,
    }
}

fn outline_of(look: &LetterLook) -> Option<ShapeLine> {
    let l = look.outline.as_ref()?;
    let Some(Fill::Solid(color)) = &l.fill else {
        return None;
    };
    Some(ShapeLine {
        color: color.clone(),
        width: l.width.unwrap_or(9525),
        dash: l.dash.as_deref().map_or(Dash::default(), Dash::from_name),
        ..ShapeLine::default()
    })
}

fn outline(l: &ShapeLine) -> String {
    let color = drawing::color(&l.color, 0);
    let dash = match drawing::dash(l.dash) {
        d if d.is_empty() => "<a:prstDash val=\"solid\"/>".to_string(),
        d => d,
    };
    format!(
        "<a:ln w=\"{}\" cap=\"rnd\" cmpd=\"sng\" algn=\"ctr\"><a:solidFill>{color}</a:solidFill>{dash}<a:round/></a:ln>",
        l.width.clamp(0, 20_116_800)
    )
}

/// DrawingML as an element of [`NS`] called `local`.
fn wordml(markup: &str, local: &str) -> Result<String, Error> {
    let tree = Tree::parse(markup, 0..markup.len(), "rPr")?;
    let root = tree.nodes.first().map(|n| n.start);
    let mut edits = Vec::new();
    for n in &tree.nodes {
        let is_root = Some(n.start) == root;
        let name = if is_root { local } else { &n.local };
        let mut tag = format!("<{PREFIX}:{name}");
        if is_root {
            tag.push_str(&format!(" xmlns:{PREFIX}=\"{NS}\""));
        }
        for (key, value) in xml::tag_attrs(n.tag(markup), "rPr")? {
            if key == "rotWithShape" {
                continue;
            }
            tag.push_str(&format!(" {PREFIX}:{key}=\"{}\"", xml::escape_attr(&value)));
            if is_root && local == "shadow" && key == "dir" {
                // The format wants all of them.
                for (key, value) in [("sx", WHOLE), ("sy", WHOLE), ("kx", 0), ("ky", 0)] {
                    tag.push_str(&format!(" {PREFIX}:{key}=\"{value}\""));
                }
            }
        }
        tag.push_str(if n.empty { "/>" } else { ">" });
        edits.push((n.start..n.tag_end, tag));
        if !n.empty {
            edits.push((n.inner_end..n.end, format!("</{PREFIX}:{name}>")));
        }
    }
    let text = xml::splice(markup, edits);
    turned(&text, "rPr")
}

/// `markup` with every `alpha` counted from the other end.
fn turned(markup: &str, part: &str) -> Result<String, Error> {
    if !markup.contains(":alpha") {
        return Ok(markup.to_string());
    }
    let tree = Tree::parse(markup, 0..markup.len(), part)?;
    let alphas = tree.nodes.iter().filter(|n| n.local == "alpha");
    let edits = alphas.filter_map(|n| {
        let v: i64 = xml::attr(markup, n, "val")?.trim().parse().ok()?;
        let v = WHOLE - v.clamp(0, WHOLE);
        Some((n.range(), format!("<{PREFIX}:alpha {PREFIX}:val=\"{v}\"/>")))
    });
    Ok(xml::splice(markup, edits.collect()))
}
