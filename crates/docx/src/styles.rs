//! `word/styles.xml`: document defaults and named styles.

use std::collections::BTreeMap;
use std::sync::Arc;

use ed_model::doc::*;

use crate::Error;
use crate::props::{self, Edit, W};
use crate::xml;

/// A styles part with nothing in it, to patch when a file has none.
pub(crate) const EMPTY: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"></w:styles>"#;

const STYLE_ORDER: &[&str] = &[
    "name",
    "aliases",
    "basedOn",
    "next",
    "link",
    "autoRedefine",
    "hidden",
    "uiPriority",
    "semiHidden",
    "unhideWhenUsed",
    "qFormat",
    "locked",
    "personal",
    "personalCompose",
    "personalReply",
    "rsid",
    "pPr",
    "rPr",
    "tblPr",
    "trPr",
    "tcPr",
    "tblStylePr",
];

const ROOT_ORDER: &[&str] = &["docDefaults", "latentStyles", "style"];

fn kind(name: Option<&str>) -> StyleKind {
    match name {
        Some("character") => StyleKind::Character,
        Some("table") => StyleKind::Table,
        Some("numbering") => StyleKind::Numbering,
        _ => StyleKind::Paragraph,
    }
}

fn kind_name(k: StyleKind) -> &'static str {
    match k {
        StyleKind::Paragraph => "paragraph",
        StyleKind::Character => "character",
        StyleKind::Table => "table",
        StyleKind::Numbering => "numbering",
    }
}

/// Reads one `w:style` element.
fn read_style(text: &str, w: &W, part: &str) -> Result<Style, Error> {
    let root = xml::root(text, part)?;
    let attrs = xml::tag_attrs(root.tag(text), part)?;
    let mut s = Style::new(
        xml::get(&attrs, "styleId").unwrap_or(""),
        "",
        kind(xml::get(&attrs, "type")),
    );
    s.is_default = xml::get(&attrs, "default").is_some_and(|v| props::toggle(Some(v)));
    for k in xml::children(text, &root, part)? {
        if k.prefix != w.p() {
            continue;
        }
        let val = || xml::attr(text, &k, "val");
        match k.local.as_str() {
            "name" => s.name = val().unwrap_or_default(),
            "basedOn" => s.based_on = val(),
            "next" => s.next = val(),
            "qFormat" => s.in_gallery = props::toggle(val().as_deref()),
            "pPr" => {
                s.para = props::read_ppr(k.text(text), w, part)?;
                s.para.origin = Some(Arc::from(k.text(text)));
            }
            "rPr" => {
                s.chars = props::read_rpr(k.text(text), w, part)?;
                s.chars.origin = Some(Arc::from(k.text(text)));
            }
            _ => {}
        }
    }
    s.origin = Some(Arc::from(text));
    Ok(s)
}

/// Reads the document defaults and the styles, by id. A repeated id keeps
/// its first definition, as Word does.
pub(crate) fn read(
    text: &str,
    w: &W,
    part: &str,
) -> Result<(Defaults, BTreeMap<String, Style>), Error> {
    let root = xml::root(text, part)?;
    let mut defaults = Defaults::default();
    let mut styles = BTreeMap::new();
    for k in xml::children(text, &root, part)? {
        if k.is(w.p(), "docDefaults") {
            for d in xml::children(text, &k, part)? {
                let inner = xml::children(text, &d, part)?;
                if d.is(w.p(), "rPrDefault")
                    && let Some(r) = inner.iter().find(|r| r.is(w.p(), "rPr"))
                {
                    defaults.chars = props::read_rpr(r.text(text), w, part)?;
                    defaults.chars.origin = Some(Arc::from(r.text(text)));
                }
                if d.is(w.p(), "pPrDefault")
                    && let Some(p) = inner.iter().find(|p| p.is(w.p(), "pPr"))
                {
                    defaults.para = props::read_ppr(p.text(text), w, part)?;
                    defaults.para.origin = Some(Arc::from(p.text(text)));
                }
            }
        } else if k.is(w.p(), "style") {
            let s = read_style(k.text(text), w, part)?;
            if !s.id.is_empty() && !styles.contains_key(&s.id) {
                styles.insert(s.id.clone(), s);
            }
        }
    }
    Ok((defaults, styles))
}

/// Edits that turn property markup `old` into `new`; `new` empty or bare
/// removes it.
fn prop_edit(new: String) -> Edit {
    if new.is_empty() || props::is_bare(&new) {
        Edit::Remove
    } else {
        Edit::Element(new)
    }
}

/// A `w:style` element for `s`, built on the markup it was read from.
pub(crate) fn write_style(s: &Style, w: &W, doc: &Doc) -> Result<String, Error> {
    let base = s.origin.as_deref();
    let was = match base {
        Some(b) => read_style(b, w, "style")?,
        None => Style::new("", "", s.kind),
    };
    let mut edits: Vec<(&str, Edit)> = Vec::new();
    let val = |v: &Option<String>| match v {
        Some(v) => Edit::Attrs(vec![(w.q("val"), Some(v.clone()))], false),
        None => Edit::Remove,
    };
    if s.name != was.name || base.is_none() {
        edits.push(("name", val(&Some(s.name.clone()))));
    }
    if s.based_on != was.based_on {
        edits.push(("basedOn", val(&s.based_on)));
    }
    if s.next != was.next {
        edits.push(("next", val(&s.next)));
    }
    if s.in_gallery != was.in_gallery {
        let edit = match s.in_gallery {
            true => Edit::Element(format!("<{}/>", w.q("qFormat"))),
            false => Edit::Remove,
        };
        edits.push(("qFormat", edit));
    }
    if s.para != was.para {
        edits.push(("pPr", prop_edit(props::write_ppr(&s.para, w, doc, &[])?)));
    }
    if s.chars != was.chars {
        edits.push(("rPr", prop_edit(props::write_rpr(&s.chars, w, doc)?)));
    }
    let text = props::patch(base, &w.q("style"), w, STYLE_ORDER, edits, "style")?;
    if base.is_some() && s.id == was.id && s.kind == was.kind && s.is_default == was.is_default {
        return Ok(text);
    }
    let root = xml::root(&text, "style")?;
    let custom = match base {
        Some(b) => xml::attr(b, &xml::root(b, "style")?, "customStyle").is_some(),
        None => !s.is_default && doc.builtin_style(&s.name).is_none(),
    };
    let tag = xml::set_attrs(
        root.tag(&text),
        &[
            (w.q("type"), Some(kind_name(s.kind).to_string())),
            (w.q("default"), s.is_default.then(|| "1".to_string())),
            (w.q("customStyle"), custom.then(|| "1".to_string())),
            (w.q("styleId"), Some(s.id.clone())),
        ],
        "style",
    )?;
    Ok(xml::splice(&text, vec![(root.start..root.tag_end, tag)]))
}

fn write_defaults(d: &Defaults, w: &W, doc: &Doc) -> Result<String, Error> {
    let rpr = props::write_rpr(&d.chars, w, doc)?;
    let ppr = props::write_ppr(&d.para, w, doc, &[])?;
    let wrap = |name: &str, inner: String| {
        if inner.is_empty() {
            format!("<{}/>", w.q(name))
        } else {
            format!("<{n}>{inner}</{n}>", n = w.q(name))
        }
    };
    Ok(format!(
        "<{n}>{}{}</{n}>",
        wrap("rPrDefault", rpr),
        wrap("pPrDefault", ppr),
        n = w.q("docDefaults")
    ))
}

/// The styles part with the model's changes since `base` applied.
pub(crate) fn patch(
    text: &str,
    w: &W,
    doc: &Doc,
    base_defaults: &Defaults,
    base: &BTreeMap<String, Style>,
    part: &str,
) -> Result<String, Error> {
    let root = xml::root(text, part)?;
    let kids = xml::children(text, &root, part)?;
    let mut edits = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for k in &kids {
        if !k.is(w.p(), "style") {
            continue;
        }
        let id = xml::attr(text, k, "styleId").unwrap_or_default();
        if !seen.insert(id.clone()) || !base.contains_key(&id) {
            continue;
        }
        match doc.styles.get(&id) {
            None => edits.push((k.range(), String::new())),
            Some(s) if Some(s) != base.get(&id) => edits.push((k.range(), write_style(s, w, doc)?)),
            Some(_) => {}
        }
    }
    let mut added = String::new();
    for s in doc.styles.values() {
        if !base.contains_key(&s.id) {
            added.push_str(&write_style(s, w, doc)?);
        }
    }
    if doc.defaults != *base_defaults {
        let new = write_defaults(&doc.defaults, w, doc)?;
        match kids.iter().find(|k| k.is(w.p(), "docDefaults")) {
            Some(k) => edits.push((k.range(), new)),
            None => {
                let rank = |n: &str| ROOT_ORDER.iter().position(|o| *o == n);
                let at = kids
                    .iter()
                    .find(|k| k.prefix == w.p() && rank(&k.local).is_some_and(|r| r > 0))
                    .map_or(root.inner_end, |k| k.start);
                edits.push((at..at, new));
            }
        }
    }
    if root.empty {
        let mut out = xml::open_tag(root.tag(text));
        for (_, e) in edits {
            out.push_str(&e);
        }
        out.push_str(&added);
        out.push_str(&format!("</{}>", xml::tag_name(root.tag(text))));
        return Ok(format!("{}{out}{}", &text[..root.start], &text[root.end..]));
    }
    let end = root.inner_end;
    edits.push((end..end, added));
    Ok(xml::splice(text, edits))
}
