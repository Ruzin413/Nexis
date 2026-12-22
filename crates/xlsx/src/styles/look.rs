//! Differential formats (`<dxf>`): what conditional formatting changes.

use ed_model::sheet::{Border, BorderLine, Borders, Look};

use super::{BORDER_LINES, PART, Palette, side_of};
use crate::Error;
use crate::xml::{self, Node, escape_attr};

/// Whether an on/off element such as `<b/>` is on.
fn on(attrs: &[(String, String)]) -> bool {
    !matches!(xml::get(attrs, "val"), Some("0" | "false" | "none"))
}

/// Reads a `<dxf>`. `formats` are the workbook's own number formats, for a
/// `<numFmt>` that gives only an id.
pub(crate) fn read(
    text: &str,
    node: &Node,
    palette: &Palette,
    formats: &[(u32, String)],
) -> Result<Look, Error> {
    let mut look = Look::default();
    let attrs = |n: &Node| xml::tag_attrs(n.tag(text), PART);
    for c in xml::children(text, node, PART)? {
        match c.local.as_str() {
            "font" => {
                for f in xml::children(text, &c, PART)? {
                    let a = attrs(&f)?;
                    match f.local.as_str() {
                        "b" => look.bold = Some(on(&a)),
                        "i" => look.italic = Some(on(&a)),
                        "u" => look.underline = Some(on(&a)),
                        "strike" => look.strike = Some(on(&a)),
                        "color" => look.font_color = palette.color(&a),
                        _ => {}
                    }
                }
            }
            "numFmt" => {
                let a = attrs(&c)?;
                let id = xml::get(&a, "numFmtId").and_then(|v| v.trim().parse::<u32>().ok());
                let listed = || formats.iter().find(|(i, _)| Some(*i) == id);
                look.number_format = xml::get(&a, "formatCode")
                    .or_else(|| listed().map(|(_, c)| c.as_str()))
                    .map(str::to_owned);
            }
            "fill" => {
                for f in xml::children(text, &c, PART)? {
                    if f.local != "patternFill" {
                        continue;
                    }
                    let pattern = attrs(&f)?;
                    if xml::get(&pattern, "patternType") == Some("none") {
                        continue;
                    }
                    let colors = xml::children(text, &f, PART)?;
                    // For a plain fill these are the other way round than
                    // in cell formats.
                    let color = |name: &str| {
                        let n = colors.iter().find(|n| n.local == name)?;
                        palette.color(&attrs(n).ok()?)
                    };
                    look.fill_color = color("bgColor").or_else(|| color("fgColor"));
                }
            }
            "border" => {
                let mut borders = Borders::default();
                for side in xml::children(text, &c, PART)? {
                    let a = attrs(&side)?;
                    let line = xml::get(&a, "style")
                        .and_then(|v| BORDER_LINES.iter().find(|(_, n)| *n == v))
                        .map(|(l, _)| *l);
                    let Some(line) = line else { continue };
                    let inner = xml::children(text, &side, PART)?;
                    let color = match inner.iter().find(|n| n.local == "color") {
                        Some(n) => palette.color(&attrs(n)?),
                        None => None,
                    };
                    if let Some(slot) = side_of(&mut borders, &side.local) {
                        *slot = Some(Border { line, color });
                    }
                }
                look.borders = (borders != Borders::default()).then_some(borders);
            }
            _ => {}
        }
    }
    Ok(look)
}

/// The `<dxf>` for a look. `format` is the id of its number format.
pub(super) fn write(p: &str, look: &Look, format: Option<u32>) -> String {
    let mut font = String::new();
    let flags = [
        ("b", look.bold),
        ("i", look.italic),
        ("strike", look.strike),
    ];
    for (name, v) in flags {
        match v {
            Some(true) => font += &format!("<{p}{name}/>"),
            Some(false) => font += &format!("<{p}{name} val=\"0\"/>"),
            None => {}
        }
    }
    match look.underline {
        Some(true) => font += &format!("<{p}u/>"),
        Some(false) => font += &format!("<{p}u val=\"none\"/>"),
        None => {}
    }
    if let Some(c) = look.font_color {
        font += &format!("<{p}color rgb=\"FF{c:06X}\"/>");
    }
    let mut out = format!("<{p}dxf>");
    if !font.is_empty() {
        out += &format!("<{p}font>{font}</{p}font>");
    }
    if let (Some(code), Some(id)) = (&look.number_format, format) {
        out += &format!(
            "<{p}numFmt numFmtId=\"{id}\" formatCode=\"{}\"/>",
            escape_attr(code)
        );
    }
    if let Some(c) = look.fill_color {
        out += &format!(
            "<{p}fill><{p}patternFill patternType=\"solid\"><{p}fgColor rgb=\"FF{c:06X}\"/><{p}bgColor rgb=\"FF{c:06X}\"/></{p}patternFill></{p}fill>"
        );
    }
    if let Some(b) = look.borders {
        out += &format!("<{p}border>");
        for (name, side) in [
            ("left", b.left),
            ("right", b.right),
            ("top", b.top),
            ("bottom", b.bottom),
        ] {
            let Some(side) = side else { continue };
            let line = BORDER_LINES.iter().find(|(l, _)| *l == side.line);
            let line = line.map_or("thin", |(_, n)| n);
            debug_assert!(side.line == BorderLine::Thin || line != "thin");
            let color = side
                .color
                .map_or("auto=\"1\"".to_owned(), |c| format!("rgb=\"FF{c:06X}\""));
            out += &format!("<{p}{name} style=\"{line}\"><{p}color {color}/></{p}{name}>");
        }
        out += &format!("</{p}border>");
    }
    out + &format!("</{p}dxf>")
}
