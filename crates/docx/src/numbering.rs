//! `word/numbering.xml`: list definitions and list instances.

use std::sync::Arc;

use ed_model::doc::*;

use crate::Error;
use crate::props::{self, Edit, W};
use crate::xml;

pub(crate) const EMPTY: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"></w:numbering>"#;

const LVL_ORDER: &[&str] = &[
    "start",
    "numFmt",
    "lvlRestart",
    "pStyle",
    "isLgl",
    "suff",
    "lvlText",
    "lvlPicBulletId",
    "legacy",
    "lvlJc",
    "pPr",
    "rPr",
];

pub(crate) fn num_format(name: &str, custom: Option<&str>) -> NumFormat {
    match name {
        "decimal" => NumFormat::Decimal,
        "decimalZero" => NumFormat::DecimalZero,
        "upperRoman" => NumFormat::UpperRoman,
        "lowerRoman" => NumFormat::LowerRoman,
        "upperLetter" => NumFormat::UpperLetter,
        "lowerLetter" => NumFormat::LowerLetter,
        "ordinal" => NumFormat::Ordinal,
        "bullet" => NumFormat::Bullet,
        "none" => NumFormat::None,
        // Digits; the names of the letters are swapped, see `NumFormat`.
        "hindiNumbers" => NumFormat::Devanagari,
        "custom"
            if custom.is_some_and(|f| f.starts_with('\u{0967}') || f.starts_with('\u{0966}')) =>
        {
            NumFormat::Devanagari
        }
        other => NumFormat::Other(other.to_string()),
    }
}

pub(crate) fn format_name(f: &NumFormat) -> &str {
    match f {
        NumFormat::Decimal => "decimal",
        NumFormat::DecimalZero => "decimalZero",
        NumFormat::UpperRoman => "upperRoman",
        NumFormat::LowerRoman => "lowerRoman",
        NumFormat::UpperLetter => "upperLetter",
        NumFormat::LowerLetter => "lowerLetter",
        NumFormat::Ordinal => "ordinal",
        NumFormat::Bullet => "bullet",
        NumFormat::None => "none",
        NumFormat::Devanagari => "hindiNumbers",
        NumFormat::Other(s) => s,
    }
}

/// Reads one `w:lvl` element; returns its level index too.
fn read_level(text: &str, w: &W, part: &str) -> Result<(usize, Level), Error> {
    let root = xml::root(text, part)?;
    let index = props::uint(xml::attr(text, &root, "ilvl").as_deref()).unwrap_or(0) as usize;
    let mut l = Level::new(NumFormat::Decimal, "");
    for k in xml::children(text, &root, part)? {
        let val = || xml::attr(text, &k, "val");
        if k.local == "AlternateContent" {
            // Word 2010 writes custom formats as a choice with a fallback.
            let tree = xml::Tree::parse(text, k.range(), part)?;
            let choice = tree.find(tree.top[0], "Choice");
            if let Some(f) = choice.and_then(|c| tree.find(c, "numFmt")) {
                let n = &tree.nodes[f];
                let name = xml::attr(text, n, "val").unwrap_or_default();
                let custom = xml::attr(text, n, "format");
                if let NumFormat::Devanagari = num_format(&name, custom.as_deref()) {
                    l.format = NumFormat::Devanagari;
                    continue;
                }
            }
            if let Some(f) = tree
                .find(tree.top[0], "Fallback")
                .and_then(|c| tree.find(c, "numFmt"))
            {
                l.format = num_format(
                    &xml::attr(text, &tree.nodes[f], "val").unwrap_or_default(),
                    None,
                );
            }
            continue;
        }
        if k.prefix != w.p() {
            continue;
        }
        match k.local.as_str() {
            "start" => l.start = props::uint(val().as_deref()).unwrap_or(1),
            "numFmt" => {
                l.format = num_format(
                    &val().unwrap_or_default(),
                    xml::attr(text, &k, "format").as_deref(),
                )
            }
            "lvlRestart" => l.restart = props::uint(val().as_deref()).map(|v| v.min(9) as u8),
            "suff" => {
                l.end = match val().as_deref() {
                    Some("space") => LabelEnd::Space,
                    Some("nothing") => LabelEnd::Nothing,
                    _ => LabelEnd::Tab,
                }
            }
            "lvlJc" => {
                l.align = match val().as_deref() {
                    Some("center") => Align::Center,
                    Some("right" | "end") => Align::Right,
                    _ => Align::Left,
                }
            }
            "pStyle" => l.style = val(),
            "isLgl" => l.legal = props::toggle(val().as_deref()),
            "lvlText" => l.text = val().unwrap_or_default(),
            "pPr" => {
                l.para = props::read_ppr(k.text(text), w, part)?;
                l.para.origin = Some(Arc::from(k.text(text)));
            }
            "rPr" => {
                l.chars = props::read_rpr(k.text(text), w, part)?;
                l.chars.origin = Some(Arc::from(k.text(text)));
            }
            _ => {}
        }
    }
    l.origin = Some(Arc::from(text));
    Ok((index, l))
}

pub(crate) fn read(text: &str, w: &W, part: &str) -> Result<Numbering, Error> {
    let root = xml::root(text, part)?;
    let mut n = Numbering::default();
    for k in xml::children(text, &root, part)? {
        if k.is(w.p(), "abstractNum") {
            let Some(id) = props::uint(xml::attr(text, &k, "abstractNumId").as_deref()) else {
                continue;
            };
            let mut levels: Vec<Option<Level>> = vec![None; 9];
            let mut style_link = None;
            for l in xml::children(text, &k, part)? {
                if l.is(w.p(), "lvl") {
                    let (i, level) = read_level(l.text(text), w, part)?;
                    if i < 9 && levels[i].is_none() {
                        levels[i] = Some(level);
                    }
                } else if l.is(w.p(), "numStyleLink") {
                    style_link = xml::attr(text, &l, "val");
                }
            }
            while levels.last().is_some_and(Option::is_none) {
                levels.pop();
            }
            let levels = levels
                .into_iter()
                .map(|l| l.unwrap_or_else(|| Level::new(NumFormat::None, "")))
                .collect();
            n.abstracts.entry(id).or_insert(AbstractNum {
                levels,
                style_link,
                origin: Some(Arc::from(k.text(text))),
            });
        } else if k.is(w.p(), "num") {
            let Some(id) = props::uint(xml::attr(text, &k, "numId").as_deref()) else {
                continue;
            };
            let mut num = Num {
                origin: Some(Arc::from(k.text(text))),
                ..Num::default()
            };
            for c in xml::children(text, &k, part)? {
                if c.is(w.p(), "abstractNumId") {
                    num.abstract_id =
                        props::uint(xml::attr(text, &c, "val").as_deref()).unwrap_or(0);
                } else if c.is(w.p(), "lvlOverride") {
                    let level = props::uint(xml::attr(text, &c, "ilvl").as_deref()).unwrap_or(0);
                    for s in xml::children(text, &c, part)? {
                        if s.is(w.p(), "startOverride")
                            && let Some(v) = props::uint(xml::attr(text, &s, "val").as_deref())
                            && level < 9
                        {
                            num.start_overrides.insert(level as u8, v);
                        } else if s.is(w.p(), "lvl") && level < 9 {
                            let (_, own) = read_level(s.text(text), w, part)?;
                            num.levels.insert(level as u8, own);
                        }
                    }
                }
            }
            n.nums.entry(id).or_insert(num);
        }
    }
    Ok(n)
}

fn write_level(l: &Level, index: usize, w: &W, doc: &Doc) -> Result<String, Error> {
    let base = l.origin.as_deref();
    let was = match base {
        Some(b) => read_level(b, w, "lvl")?.1,
        // Nothing matches, so every property is written.
        None => Level {
            start: u32::MAX,
            ..Level::new(NumFormat::Other(String::new()), "\u{0}")
        },
    };
    let mut base_text = base.map(str::to_string);
    let mut edits: Vec<(&str, Edit)> = Vec::new();
    let val = |v: String| Edit::Attrs(vec![(w.q("val"), Some(v))], false);
    if l.start != was.start {
        edits.push(("start", val(l.start.to_string())));
    }
    if l.format != was.format {
        // Drop a Word 2010 choice so the new format is the only one.
        if let Some(b) = &base_text {
            let root = xml::root(b, "lvl")?;
            let cut: Vec<_> = xml::children(b, &root, "lvl")?
                .into_iter()
                .filter(|k| k.local == "AlternateContent")
                .map(|k| (k.range(), String::new()))
                .collect();
            base_text = Some(xml::splice(b, cut));
        }
        let edit = Edit::Element(format!(
            "<{} {}=\"{}\"/>",
            w.q("numFmt"),
            w.q("val"),
            xml::escape_attr(format_name(&l.format))
        ));
        edits.push(("numFmt", edit));
    }
    if l.restart != was.restart {
        edits.push((
            "lvlRestart",
            match l.restart {
                Some(r) => val(r.to_string()),
                None => Edit::Remove,
            },
        ));
    }
    if l.legal != was.legal {
        edits.push((
            "isLgl",
            if l.legal {
                Edit::Element(format!("<{}/>", w.q("isLgl")))
            } else {
                Edit::Remove
            },
        ));
    }
    if l.style != was.style {
        edits.push(("pStyle", l.style.clone().map_or(Edit::Remove, val)));
    }
    if l.end != was.end {
        let name = match l.end {
            LabelEnd::Tab => None,
            LabelEnd::Space => Some("space"),
            LabelEnd::Nothing => Some("nothing"),
        };
        edits.push(("suff", name.map_or(Edit::Remove, |n| val(n.into()))));
    }
    if l.text != was.text {
        edits.push(("lvlText", val(l.text.clone())));
    }
    if l.align != was.align || base.is_none() {
        let name = match l.align {
            Align::Center => "center",
            Align::Right => "right",
            _ => "left",
        };
        edits.push(("lvlJc", val(name.into())));
    }
    if l.para != was.para {
        let p = props::write_ppr(&l.para, w, doc, &[])?;
        edits.push((
            "pPr",
            if p.is_empty() {
                Edit::Remove
            } else {
                Edit::Element(p)
            },
        ));
    }
    if l.chars != was.chars {
        let r = props::write_rpr(&l.chars, w, doc)?;
        edits.push((
            "rPr",
            if r.is_empty() {
                Edit::Remove
            } else {
                Edit::Element(r)
            },
        ));
    }
    let text = props::patch(
        base_text.as_deref(),
        &w.q("lvl"),
        w,
        LVL_ORDER,
        edits,
        "lvl",
    )?;
    let root = xml::root(&text, "lvl")?;
    let tag = xml::set_attrs(
        root.tag(&text),
        &[(w.q("ilvl"), Some(index.to_string()))],
        "lvl",
    )?;
    Ok(xml::splice(&text, vec![(root.start..root.tag_end, tag)]))
}

fn write_abstract(
    id: u32,
    a: &AbstractNum,
    base: Option<&AbstractNum>,
    w: &W,
    doc: &Doc,
) -> Result<String, Error> {
    let mut levels = String::new();
    for (i, l) in a.levels.iter().enumerate() {
        let same = base.and_then(|b| b.levels.get(i)) == Some(l);
        match (&l.origin, same) {
            (Some(o), true) => levels.push_str(o),
            _ => levels.push_str(&write_level(l, i, w, doc)?),
        }
    }
    // How Word's dialogs treat the list; the labels do not depend on it.
    let grows = |l: &Level| l.text.matches('%').count() > 1 || l.style.is_some();
    let kind = match a.levels.iter().any(grows) {
        true => "multilevel",
        false => "hybridMultilevel",
    };
    match a.origin.as_deref() {
        Some(o) => {
            let root = xml::root(o, "abstractNum")?;
            let kept: String = xml::children(o, &root, "abstractNum")?
                .iter()
                .filter(|k| !k.is(w.p(), "lvl"))
                .map(|k| k.text(o))
                .collect();
            let tag = xml::set_attrs(
                &xml::open_tag(root.tag(o)),
                &[(w.q("abstractNumId"), Some(id.to_string()))],
                "abstractNum",
            )?;
            Ok(format!("{tag}{kept}{levels}</{}>", w.q("abstractNum")))
        }
        None => Ok(format!(
            "<{n} {a}=\"{id}\"><{m} {v}=\"{kind}\"/>{levels}</{n}>",
            n = w.q("abstractNum"),
            a = w.q("abstractNumId"),
            m = w.q("multiLevelType"),
            v = w.q("val"),
        )),
    }
}

fn write_num(id: u32, n: &Num, base: Option<&Num>, w: &W, doc: &Doc) -> Result<String, Error> {
    let tag = match n.origin.as_deref() {
        Some(o) => {
            let root = xml::root(o, "num")?;
            xml::set_attrs(
                &xml::open_tag(root.tag(o)),
                &[(w.q("numId"), Some(id.to_string()))],
                "num",
            )?
        }
        None => format!("<{} {}=\"{id}\">", w.q("num"), w.q("numId")),
    };
    let mut s = format!(
        "{tag}<{} {}=\"{}\"/>",
        w.q("abstractNumId"),
        w.q("val"),
        n.abstract_id
    );
    let mut changed: Vec<u8> = n.start_overrides.keys().copied().collect();
    changed.extend(n.levels.keys());
    changed.sort_unstable();
    changed.dedup();
    for i in changed {
        let tag = w.q("lvlOverride");
        s.push_str(&format!("<{tag} {}=\"{i}\">", w.q("ilvl")));
        if let Some(start) = n.start_overrides.get(&i) {
            let name = w.q("startOverride");
            s.push_str(&format!("<{name} {}=\"{start}\"/>", w.q("val")));
        }
        if let Some(l) = n.levels.get(&i) {
            match (&l.origin, base.and_then(|b| b.levels.get(&i)) == Some(l)) {
                (Some(o), true) => s.push_str(o),
                _ => s.push_str(&write_level(l, i.into(), w, doc)?),
            }
        }
        s.push_str(&format!("</{tag}>"));
    }
    s.push_str(&format!("</{}>", w.q("num")));
    Ok(s)
}

/// The numbering part with the model's changes since `base` applied.
pub(crate) fn patch(
    text: &str,
    w: &W,
    doc: &Doc,
    base: &Numbering,
    part: &str,
) -> Result<String, Error> {
    let root = xml::root(text, part)?;
    let kids = xml::children(text, &root, part)?;
    let now = &doc.numbering;
    let mut edits = Vec::new();
    let mut seen_abs = std::collections::HashSet::new();
    let mut seen_num = std::collections::HashSet::new();
    for k in &kids {
        if k.is(w.p(), "abstractNum") {
            let Some(id) = props::uint(xml::attr(text, k, "abstractNumId").as_deref()) else {
                continue;
            };
            if !seen_abs.insert(id) || !base.abstracts.contains_key(&id) {
                continue;
            }
            match now.abstracts.get(&id) {
                None => edits.push((k.range(), String::new())),
                Some(a) if Some(a) != base.abstracts.get(&id) => edits.push((
                    k.range(),
                    write_abstract(id, a, base.abstracts.get(&id), w, doc)?,
                )),
                Some(_) => {}
            }
        } else if k.is(w.p(), "num") {
            let Some(id) = props::uint(xml::attr(text, k, "numId").as_deref()) else {
                continue;
            };
            if !seen_num.insert(id) || !base.nums.contains_key(&id) {
                continue;
            }
            match now.nums.get(&id) {
                None => edits.push((k.range(), String::new())),
                Some(n) if Some(n) != base.nums.get(&id) => {
                    edits.push((k.range(), write_num(id, n, base.nums.get(&id), w, doc)?))
                }
                Some(_) => {}
            }
        }
    }
    let mut new_abs = String::new();
    for (id, a) in &now.abstracts {
        if !base.abstracts.contains_key(id) {
            new_abs.push_str(&write_abstract(*id, a, None, w, doc)?);
        }
    }
    let mut new_nums = String::new();
    for (id, n) in &now.nums {
        if !base.nums.contains_key(id) {
            new_nums.push_str(&write_num(*id, n, None, w, doc)?);
        }
    }
    let abs_at = kids
        .iter()
        .find(|k| k.is(w.p(), "num") || k.is(w.p(), "numIdMacAtCleanup"))
        .map_or(root.inner_end, |k| k.start);
    let num_at = kids
        .iter()
        .find(|k| k.is(w.p(), "numIdMacAtCleanup"))
        .map_or(root.inner_end, |k| k.start);
    if root.empty {
        let body = format!("{new_abs}{new_nums}");
        let open = xml::open_tag(root.tag(text));
        let close = format!("</{}>", xml::tag_name(root.tag(text)));
        return Ok(format!(
            "{}{open}{body}{close}{}",
            &text[..root.start],
            &text[root.end..]
        ));
    }
    edits.push((abs_at..abs_at, new_abs));
    edits.push((num_at..num_at, new_nums));
    Ok(xml::splice(text, edits))
}
