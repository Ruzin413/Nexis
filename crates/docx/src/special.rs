//! Files in the document and lines for signatures. Both are pictures in the
//! older drawing language, VML, with a word on what they stand for.

use ed_model::doc::{Embedded, Emu, Image, SignatureLine, Stands};

use crate::docprops::clean;
use crate::drawing::View;
use crate::props::W;
use crate::{Error, xml};

const V_NS: &str = "urn:schemas-microsoft-com:vml";
const O_NS: &str = "urn:schemas-microsoft-com:office:office";
/// Twips and EMU of a point.
const TWIPS: i64 = 20;
const POINT: f64 = 12_700.0;

/// What a `w:object` or `w:pict` shows; its picture and its file are still
/// ids of relationships.
pub(crate) fn read(v: View, i: usize) -> Option<Image> {
    let shape = v.kid(i, "shape").or_else(|| v.kid(i, "rect"))?;
    let style = v.attr(shape, "style").unwrap_or_default();
    let styled = |name: &str| {
        let mut parts = style.split(';').filter_map(|p| p.split_once(':'));
        parts.find(|p| p.0.trim() == name).map(|p| p.1.trim())
    };
    // One beside the text has a place that the model would lose.
    if styled("position").is_some_and(|p| p != "static") {
        return None;
    }
    let picture = v.kid(shape, "imagedata")?;
    let stands = match v.kid(i, "OLEObject") {
        Some(o) => {
            if v.attr(o, "Type").as_deref() != Some("Embed") {
                return None;
            }
            Stands::File(Embedded {
                file: v.attr(o, "id")?,
                program: v.attr(o, "ProgID").unwrap_or_default(),
                icon: v.attr(o, "DrawAspect").as_deref() == Some("Icon"),
            })
        }
        None => {
            let l = v.kid(shape, "signatureline")?;
            let on = |a: &str| {
                v.attr(l, a)
                    .is_some_and(|v| matches!(&*v, "t" | "true" | "1"))
            };
            let is = |a: &str| {
                v.attr(l, a)
                    .is_some_and(|v| matches!(&*v, "f" | "false" | "0"))
            };
            let text = |a: &str| v.attr(l, a).unwrap_or_default();
            Stands::Signature(SignatureLine {
                signer: text("suggestedsigner"),
                title: text("suggestedsigner2"),
                email: text("suggestedsigneremail"),
                instructions: text("signinginstructions"),
                comments: on("allowcomments"),
                date: !is("showsigndate"),
                id: text("id"),
            })
        }
    };
    let [width, height] = ["width", "height"].map(|n| styled(n).and_then(length));
    Some(Image {
        media: v.attr(picture, "id")?,
        width: width?,
        height: height?,
        name: v
            .attr(shape, "id")
            .filter(|id| !id.starts_with(NUMBERED))
            .map(|id| from_id(&id))
            .unwrap_or_default(),
        description: v.attr(shape, "alt").unwrap_or_default(),
        stands: Some(Box::new(stands)),
        ..Image::default()
    })
}

/// How the id of a shape without a name begins.
const NUMBERED: &str = "_x0000_";

fn numbered(n: u64) -> String {
    format!("{NUMBERED}i{}", 1024 + n)
}

/// A name as an id, as Word writes it: `Picture_x0020_1`.
fn to_id(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        match c.is_alphanumeric() || matches!(c, '_' | '-' | '.') || !c.is_ascii() {
            true => out.push(c),
            false => out.push_str(&format!("_x{:04x}_", u32::from(c))),
        }
    }
    out
}

fn from_id(id: &str) -> String {
    let mut out = String::new();
    let mut rest = id;
    while let Some(at) = rest.find("_x") {
        out.push_str(&rest[..at]);
        let code = rest
            .get(at + 2..at + 6)
            .filter(|_| rest[at + 2..].get(4..5) == Some("_"));
        let c = code.and_then(|c| u32::from_str_radix(c, 16).ok());
        match c.and_then(char::from_u32) {
            Some(c) => {
                out.push(c);
                rest = &rest[at + 7..];
            }
            None => {
                out.push_str("_x");
                rest = &rest[at + 2..];
            }
        }
    }
    out + rest
}

/// What only the shape `n` has in the markup.
pub(crate) fn shape_id(n: u64) -> String {
    format!("\"{}\"", numbered(n))
}

/// The run with this in another size and with another description.
pub(crate) fn patch(v: View, i: usize, was: &Image, now: &Image) -> Result<String, Error> {
    let shape = v.kid(i, "shape").or_else(|| v.kid(i, "rect"));
    let node = &v.tree.nodes[shape.unwrap_or(i)];
    let mut attrs = Vec::new();
    if (was.width, was.height) != (now.width, now.height) {
        let style = xml::attr(v.xml, node, "style").unwrap_or_default();
        let others = style.split(';').filter(|p| {
            let name = p.split(':').next().unwrap_or_default().trim();
            !matches!(name, "width" | "height" | "")
        });
        let mut parts: Vec<String> = others.map(String::from).collect();
        for (name, v) in [("width", now.width), ("height", now.height)] {
            parts.push(format!("{name}:{:.2}pt", points(v)));
        }
        attrs.push(("style".to_string(), Some(parts.join(";"))));
    }
    if was.description != now.description {
        let text = clean(&now.description);
        attrs.push(("alt".to_string(), (!text.is_empty()).then_some(text)));
    }
    if was.name != now.name {
        let id = xml::attr(v.xml, node, "id").unwrap_or_default();
        // The file refers to the shape by its number.
        let number = match xml::attr(v.xml, node, "spid") {
            Some(number) => number,
            None => id,
        };
        match now.name.is_empty() {
            true => attrs.push(("id".to_string(), Some(number.to_string()))),
            false => {
                attrs.push(("id".to_string(), Some(to_id(&clean(&now.name)))));
                attrs.push(("o:spid".to_string(), Some(number.to_string())));
            }
        }
    }
    if attrs.is_empty() {
        return Ok(v.xml.to_string());
    }
    let tag = xml::set_attrs(node.tag(v.xml), &attrs, "object")?;
    Ok(xml::splice(v.xml, vec![(node.start..node.tag_end, tag)]))
}

fn points(v: Emu) -> f64 {
    v.clamp(0, 20_116_800) as f64 / POINT
}

/// A length of a VML style in EMU.
fn length(s: &str) -> Option<Emu> {
    let at = s.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(s.len());
    let points = match &s[at..] {
        "pt" => 1.0,
        "in" => 72.0,
        "cm" => 72.0 / 2.54,
        "mm" => 72.0 / 25.4,
        "px" => 0.75,
        "pc" => 12.0,
        "" => 1.0 / POINT,
        _ => return None,
    };
    let v = s[..at].trim().parse::<f64>().ok()? * points * POINT;
    (v.is_finite() && (0.0..=20_116_800.0 * 4.0).contains(&v)).then_some(v.round() as Emu)
}

/// Pictures in VML refer to this.
const TYPE: &str = "<v:shapetype id=\"_x0000_t75\" coordsize=\"21600,21600\" o:spt=\"75\" \
o:preferrelative=\"t\" path=\"m@4@5l@4@11@9@11@9@5xe\" filled=\"f\" stroked=\"f\">\
<v:stroke joinstyle=\"miter\"/><v:formulas><v:f eqn=\"if lineDrawn pixelLineWidth 0\"/>\
<v:f eqn=\"sum @0 1 0\"/><v:f eqn=\"sum 0 0 @1\"/><v:f eqn=\"prod @2 1 2\"/>\
<v:f eqn=\"prod @3 21600 pixelWidth\"/><v:f eqn=\"prod @3 21600 pixelHeight\"/>\
<v:f eqn=\"sum @0 0 1\"/><v:f eqn=\"prod @6 1 2\"/><v:f eqn=\"prod @7 21600 pixelWidth\"/>\
<v:f eqn=\"sum @8 21600 0\"/><v:f eqn=\"prod @7 21600 pixelHeight\"/>\
<v:f eqn=\"sum @10 21600 0\"/></v:formulas>\
<v:path o:extrusionok=\"f\" gradientshapeok=\"t\" o:connecttype=\"rect\"/>\
<o:lock v:ext=\"edit\" aspectratio=\"t\"/></v:shapetype>";

/// The relationships of a new one: how its prefix is called and declared,
/// the picture, and the file.
pub(crate) struct Links<'a> {
    pub r: &'a str,
    pub decl: &'a str,
    pub picture: &'a str,
    pub file: &'a str,
}

pub(crate) fn new(i: &Image, stands: &Stands, links: &Links, n: u64, w: &W) -> String {
    let Links {
        r,
        decl,
        picture,
        file,
    } = links;
    let text = |s: &str| xml::escape_attr(&clean(s));
    let id = numbered(n);
    let named = match i.name.is_empty() {
        true => format!("id=\"{id}\""),
        false => format!("id=\"{}\" o:spid=\"{id}\"", text(&to_id(&i.name))),
    };
    let (tag, attrs, own, inner, after) = match stands {
        Stands::File(e) => {
            let twips = |v: Emu| (points(v) * TWIPS as f64).round() as i64;
            let aspect = if e.icon { "Icon" } else { "Content" };
            (
                w.q("object"),
                format!(
                    " {}=\"{}\" {}=\"{}\"",
                    w.q("dxaOrig"),
                    twips(i.width),
                    w.q("dyaOrig"),
                    twips(i.height)
                ),
                " o:ole=\"\"",
                String::new(),
                format!(
                    "<o:OLEObject Type=\"Embed\" ProgID=\"{}\" ShapeID=\"{id}\" \
DrawAspect=\"{aspect}\" ObjectID=\"_{}\"{decl} {r}:id=\"{file}\"/>",
                    text(&e.program),
                    1_700_000_000 + n
                ),
            )
        }
        Stands::Signature(l) => {
            let flag = |on: bool| if on { "t" } else { "f" };
            let instructions = match l.instructions.is_empty() {
                true => String::new(),
                false => format!(
                    " signinginstructionsset=\"t\" o:signinginstructions=\"{}\"",
                    text(&l.instructions)
                ),
            };
            (
                w.q("pict"),
                String::new(),
                "",
                format!(
                    "<o:lock v:ext=\"edit\" ungrouping=\"t\" rotation=\"t\" cropping=\"t\" \
verticies=\"t\" text=\"t\" grouping=\"t\"/><o:signatureline v:ext=\"edit\" id=\"{}\" \
provid=\"{{00000000-0000-0000-0000-000000000000}}\" o:suggestedsigner=\"{}\" \
o:suggestedsigner2=\"{}\" o:suggestedsigneremail=\"{}\"{instructions} allowcomments=\"{}\" \
showsigndate=\"{}\" issignatureline=\"t\"/>",
                    text(&l.id),
                    text(&l.signer),
                    text(&l.title),
                    text(&l.email),
                    flag(l.comments),
                    flag(l.date)
                ),
                String::new(),
            )
        }
    };
    let (width, height) = (points(i.width), points(i.height));
    let alt = match i.description.is_empty() {
        true => String::new(),
        false => format!(" alt=\"{}\"", text(&i.description)),
    };
    format!(
        "<{tag}{attrs} xmlns:v=\"{V_NS}\" xmlns:o=\"{O_NS}\">{TYPE}<v:shape {named} \
type=\"#_x0000_t75\"{alt} style=\"width:{width:.2}pt;height:{height:.2}pt\"{own}>\
<v:imagedata{decl} {r}:id=\"{picture}\" o:title=\"\"/>{inner}</v:shape>{after}</{tag}>"
    )
}
