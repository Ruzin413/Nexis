//! What a table cell has besides its text (`a:tcPr`): margins, where the text
//! stands, its direction, the lines around it and the fill.

use std::sync::Arc;

use ed_model::slides::{BodyProps, CellLines, Outline, SlideCell, TextBody};

use crate::Error;
use crate::props::{self, Ctx, FILLS, attrs, parts, rename, set_children, set_root_attrs};

const ORDER: &[&str] = &[
    "lnL",
    "lnR",
    "lnT",
    "lnB",
    "lnTlToBr",
    "lnBlToTr",
    "cell3D",
    "noFill",
    "solidFill",
    "gradFill",
    "blipFill",
    "pattFill",
    "grpFill",
    "headers",
    "extLst",
];

/// The names a cell has for what a text body calls otherwise.
const NAMES: [(&str, &str); 6] = [
    ("marL", "lIns"),
    ("marR", "rIns"),
    ("marT", "tIns"),
    ("marB", "bIns"),
    ("vert", "vert"),
    ("anchor", "anchor"),
];

/// The cell's properties as those of a text body.
fn read_props(element: &str) -> BodyProps {
    let Ok((root, _)) = parts(element) else {
        return BodyProps::default();
    };
    let mut body = String::from("<a:bodyPr");
    for (name, value) in attrs(element, &root) {
        if let Some((_, new)) = NAMES.iter().find(|n| n.0 == name) {
            body.push_str(&format!(r#" {new}="{}""#, crate::xml::escape_attr(&value)));
        }
    }
    body.push_str("/>");
    props::read_body_pr(&body)
}

/// Takes over what `element`, the cell's `a:tcPr`, says.
pub(crate) fn read(element: &str, ctx: &Ctx, cell: &mut SlideCell) {
    let Ok((_, children)) = parts(element) else {
        return;
    };
    cell.origin = Some(Arc::from(element));
    cell.fill = props::fill_of(element, &children, ctx);
    cell.text.props = cell.text.props.overlay(&read_props(element));
    let line = |name: &str| {
        let ln = children.iter().find(|c| c.local == name)?;
        props::read_outline(ln.text(element), ctx)
    };
    cell.lines = CellLines {
        left: line("lnL"),
        right: line("lnR"),
        top: line("lnT"),
        bottom: line("lnB"),
    };
}

/// The text without what is written with the cell.
pub(crate) fn only_text(text: &TextBody) -> TextBody {
    let mut text = text.clone();
    let p = &mut text.props;
    (p.inset_left, p.inset_right, p.inset_top, p.inset_bottom) = (None, None, None, None);
    (p.vertical, p.anchor) = (None, None);
    text
}

/// The `a:tcPr` of a cell, changed from its origin where it differs.
pub(crate) fn write(cell: &SlideCell, ctx: &Ctx) -> Result<String, Error> {
    let base = cell.origin.as_deref().unwrap_or("<a:tcPr/>");
    let mut old = SlideCell::new("");
    if cell.origin.is_some() {
        read(base, ctx, &mut old);
    }
    let mut s = base.to_string();
    let pick = |p: &BodyProps| {
        let num = |v: Option<i64>| v.map(|v| v.to_string());
        [
            num(p.inset_left),
            num(p.inset_right),
            num(p.inset_top),
            num(p.inset_bottom),
            p.vertical.clone(),
            p.anchor.map(|a| props::anchor_name(a).to_string()),
        ]
    };
    let (was, now) = (pick(&old.text.props), pick(&cell.text.props));
    let names = NAMES.iter().map(|n| n.0);
    let changes = names.zip(was.into_iter().zip(now));
    let changes: Vec<(&str, Option<String>)> = changes
        .filter(|(_, (a, b))| a != b)
        .map(|(name, (_, b))| (name, b))
        .collect();
    if !changes.is_empty() {
        s = set_root_attrs(&s, &changes)?;
    }
    if old.fill != cell.fill {
        let fill = cell.fill.as_ref().map(props::fill_xml).unwrap_or_default();
        s = set_children(&s, FILLS, &fill, ORDER)?;
    }
    let (a, b) = (&old.lines, &cell.lines);
    for (name, was, now) in [
        ("lnL", &a.left, &b.left),
        ("lnR", &a.right, &b.right),
        ("lnT", &a.top, &b.top),
        ("lnB", &a.bottom, &b.bottom),
    ] {
        if was == now {
            continue;
        }
        let line = match now {
            Some(new) => {
                let (_, had) = parts(&s)?;
                let had = had.iter().find(|c| c.local == name).map(|c| c.text(&s));
                let had = had.map(|h| rename(h, "a:ln")).transpose()?;
                let plain = Outline::default();
                let old = was.as_ref().unwrap_or(&plain);
                let ln = props::write_outline(had.as_deref(), old, new)?;
                rename(&ln, &format!("a:{name}"))?
            }
            None => String::new(),
        };
        s = set_children(&s, &[name], &line, ORDER)?;
    }
    Ok(s)
}

#[cfg(test)]
#[path = "form_cell_tests.rs"]
mod tests;
