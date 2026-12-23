//! Kinds of underlines, small raised or lowered letters, and lines across
//! cells.

use ed_model::sheet::{Border, Diagonal, Script, UnderlineKind};

use super::BORDER_LINES;
use crate::parts::is_true;
use crate::xml;

type Attrs = [(String, String)];

const UNDERLINES: [(UnderlineKind, &str); 3] = [
    (UnderlineKind::Double, "double"),
    (UnderlineKind::Accounting, "singleAccounting"),
    (UnderlineKind::DoubleAccounting, "doubleAccounting"),
];

pub(super) fn underline(attrs: &Attrs) -> Option<UnderlineKind> {
    let val = xml::get(attrs, "val");
    let known = UNDERLINES.iter().find(|(_, n)| Some(*n) == val);
    (val != Some("none")).then(|| known.map_or(UnderlineKind::Single, |k| k.0))
}

pub(super) fn underline_attr(kind: UnderlineKind) -> String {
    let known = UNDERLINES.iter().find(|(k, _)| *k == kind);
    known.map_or(String::new(), |(_, n)| format!(" val=\"{n}\""))
}

pub(super) fn script(attrs: &Attrs) -> Script {
    match xml::get(attrs, "val") {
        Some("superscript") => Script::Super,
        Some("subscript") => Script::Sub,
        _ => Script::Normal,
    }
}

pub(super) fn script_attr(script: Script) -> Option<String> {
    match script {
        Script::Normal => None,
        Script::Super => Some(" val=\"superscript\"".into()),
        Script::Sub => Some(" val=\"subscript\"".into()),
    }
}

/// The lines across a cell: `attrs` are those of `<border>`.
pub(super) fn diagonal(border: Border, attrs: &Attrs) -> Option<Diagonal> {
    let on = |name| is_true(xml::get(attrs, name));
    let (up, down) = (on("diagonalUp"), on("diagonalDown"));
    (up || down).then_some(Diagonal { border, up, down })
}

/// `<diagonal>`, and what `<border>` says about it.
pub(super) fn written(
    p: &str,
    line: Option<Diagonal>,
) -> (String, [(&'static str, Option<&'static str>); 2]) {
    let Some(d) = line.filter(|d| d.up || d.down) else {
        let none = [("diagonalUp", None), ("diagonalDown", None)];
        return (format!("<{p}diagonal/>"), none);
    };
    let known = BORDER_LINES.iter().find(|(l, _)| *l == d.border.line);
    let style = known.map_or("thin", |(_, n)| n);
    let color = match d.border.color {
        Some(c) => format!("rgb=\"FF{c:06X}\""),
        None => "auto=\"1\"".to_owned(),
    };
    let element = format!("<{p}diagonal style=\"{style}\"><{p}color {color}/></{p}diagonal>");
    let on = |yes: bool| yes.then_some("1");
    let attrs = [("diagonalUp", on(d.up)), ("diagonalDown", on(d.down))];
    (element, attrs)
}
