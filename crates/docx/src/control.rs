//! Content controls that hold one piece of text: their properties read into
//! the model and changed in place.

use ed_model::doc::{
    ChoiceItem, Control, ControlKind, LINE_BREAK, OBJECT, TAB, allowed_char, format_date,
};

use crate::Error;
use crate::docprops::clean;
use crate::props::{self, Edit, W};
use crate::xml::{self, Tree};

const W14: &str = "http://schemas.microsoft.com/office/word/2010/wordml";

/// Properties of controls that are more than a field for text.
const OTHER: &[&str] = &[
    "dataBinding",
    "picture",
    "equation",
    "citation",
    "bibliography",
    "group",
    "docPartObj",
    "docPartList",
    "repeatingSection",
    "repeatingSectionItem",
    "entityPicker",
];

/// The children of `w:sdtPr` in the schema's order.
const ORDER: &[&str] = &[
    "rPr",
    "alias",
    "tag",
    "id",
    "lock",
    "placeholder",
    "temporary",
    "showingPlcHdr",
    "dataBinding",
    "label",
    "tabIndex",
    "comboBox",
    "date",
    "dropDownList",
    "richText",
    "text",
];

/// The control `i` with the runs its text is in; `None` for one that holds
/// more than text or is bound to other data.
pub(crate) fn read(
    xml: &str,
    tree: &Tree,
    i: usize,
    w: &W,
    part: &str,
) -> Result<Option<(Control, Vec<usize>)>, Error> {
    let Some(content) = tree.child(i, w.p(), "sdtContent") else {
        return Ok(None);
    };
    let mut c = Control {
        kind: ControlKind::Text { lines: true },
        title: String::new(),
        tag: String::new(),
        text: String::new(),
        placeholder: false,
        locked: false,
        fixed: false,
        origin: None,
    };
    let mut plain = false;
    if let Some(pr) = tree.child(i, w.p(), "sdtPr") {
        for k in &tree.nodes[pr].children {
            let n = &tree.nodes[*k];
            let val = || xml::attr(xml, n, "val").unwrap_or_default();
            match n.local.as_str() {
                other if OTHER.contains(&other) => return Ok(None),
                "alias" => c.title = val(),
                "tag" => c.tag = val(),
                "lock" => {
                    let lock = val();
                    c.locked = matches!(lock.as_str(), "contentLocked" | "sdtContentLocked");
                    c.fixed = matches!(lock.as_str(), "sdtLocked" | "sdtContentLocked");
                }
                "showingPlcHdr" => {
                    c.placeholder = props::toggle(xml::attr(xml, n, "val").as_deref())
                }
                "text" => {
                    let lines = xml::attr(xml, n, "multiLine");
                    let lines = lines.is_some_and(|v| props::toggle(Some(&v)));
                    c.kind = ControlKind::Text { lines };
                    plain = true;
                }
                "comboBox" | "dropDownList" => {
                    let items = tree.children(*k).filter(|x| x.is(w.p(), "listItem"));
                    let items = items.map(|x| {
                        let value = xml::attr(xml, x, "value").unwrap_or_default();
                        let shown = xml::attr(xml, x, "displayText");
                        ChoiceItem {
                            shown: shown.unwrap_or_else(|| value.clone()),
                            value,
                        }
                    });
                    c.kind = ControlKind::Choice {
                        items: items.collect(),
                        free: n.local == "comboBox",
                    };
                    plain = true;
                }
                "date" => {
                    let day = xml::attr(xml, n, "fullDate");
                    let day = day.and_then(|d| d.get(..10).map(str::to_string));
                    let format = tree.child(*k, w.p(), "dateFormat");
                    let format = format.and_then(|f| xml::attr(xml, &tree.nodes[f], "val"));
                    c.kind = ControlKind::Date {
                        value: day.filter(|d| format_date(d, "").is_some()),
                        format: format.unwrap_or_else(|| "M/d/yyyy".into()),
                    };
                    plain = true;
                }
                "checkbox" => {
                    let of = |name: &str| {
                        let k = tree.children(*k).find(|x| x.local == name)?;
                        xml::attr(xml, k, "val")
                    };
                    let mark = |name: &str, usual: char| {
                        of(name)
                            .and_then(|h| u32::from_str_radix(&h, 16).ok())
                            .and_then(char::from_u32)
                            .filter(|c| allowed_char(*c) && *c != OBJECT)
                            .unwrap_or(usual)
                    };
                    c.kind = ControlKind::CheckBox {
                        checked: of("checked").is_some_and(|v| props::toggle(Some(&v))),
                        on: mark("checkedState", '\u{2612}'),
                        off: mark("uncheckedState", '\u{2610}'),
                    };
                    plain = true;
                }
                _ => {}
            }
        }
    }
    let mut runs = Vec::new();
    for k in &tree.nodes[content].children {
        let n = &tree.nodes[*k];
        if n.is(w.p(), "proofErr") {
            continue;
        }
        if !n.is(w.p(), "r") || !run_text(xml, tree, *k, w, part, &mut c.text)? {
            return Ok(None);
        }
        runs.push(*k);
    }
    // Rich text keeps its looks as long as they are the same all over.
    let looks = |r: &usize| {
        let rpr = tree.child(*r, w.p(), "rPr");
        rpr.map_or("", |p| tree.nodes[p].text(xml))
    };
    let one = runs.windows(2).all(|r| looks(&r[0]) == looks(&r[1]));
    Ok((plain || one).then_some((c, runs)))
}

/// Adds the text of a run; false if it holds anything else.
fn run_text(
    xml: &str,
    tree: &Tree,
    run: usize,
    w: &W,
    part: &str,
    out: &mut String,
) -> Result<bool, Error> {
    for n in tree.children(run) {
        if n.prefix != w.p() {
            return Ok(false);
        }
        match n.local.as_str() {
            "rPr" | "lastRenderedPageBreak" => {}
            "t" | "delText" => {
                let s = crate::read::t_text(xml, n, part)?;
                if !s.chars().all(|c| allowed_char(c) && c != OBJECT) {
                    return Ok(false);
                }
                out.push_str(&s);
            }
            "tab" => out.push(TAB),
            "cr" => out.push(LINE_BREAK),
            "br" if !xml::has_attrs(n.tag(xml)) => out.push(LINE_BREAK),
            "noBreakHyphen" => out.push('\u{2011}'),
            "softHyphen" => out.push('\u{AD}'),
            _ => return Ok(false),
        }
    }
    Ok(true)
}

/// The `w:sdtPr` of a control: `base`, which says `was`, brought up to date,
/// or a new one.
pub(crate) fn properties(
    base: Option<(&str, &Control)>,
    now: &Control,
    w: &W,
) -> Result<String, Error> {
    let part = "content control";
    let was = base.map(|(_, c)| c);
    let val = |s: &str| Edit::Attrs(vec![(w.q("val"), Some(clean(s)))], false);
    let mut edits = Vec::new();
    for (name, then, text) in [
        ("alias", was.map(|c| &c.title), &now.title),
        ("tag", was.map(|c| &c.tag), &now.tag),
    ] {
        if then.map_or("", |t| t) != text {
            let edit = if text.is_empty() {
                Edit::Remove
            } else {
                val(text)
            };
            edits.push((name, edit));
        }
    }
    let lock = |c: &Control| match (c.locked, c.fixed) {
        (true, true) => Some("sdtContentLocked"),
        (true, false) => Some("contentLocked"),
        (false, true) => Some("sdtLocked"),
        (false, false) => None,
    };
    if was.and_then(lock) != lock(now) {
        edits.push(("lock", lock(now).map_or(Edit::Remove, val)));
    }
    if was.is_some_and(|c| c.placeholder) != now.placeholder {
        edits.push((
            "showingPlcHdr",
            match now.placeholder {
                true => Edit::Element(format!("<{}/>", w.q("showingPlcHdr"))),
                false => Edit::Remove,
            },
        ));
    }
    let mut check = None;
    if was.is_none_or(|c| c.kind != now.kind) {
        match &now.kind {
            ControlKind::Text { lines } => {
                let lines = lines.then(|| "1".to_string());
                let tag = xml::set_attrs(
                    &format!("<{}/>", w.q("text")),
                    &[(w.q("multiLine"), lines)],
                    part,
                )?;
                edits.push(("text", Edit::Element(tag)));
            }
            ControlKind::Choice { items, free } => {
                let (name, other) = match free {
                    true => ("comboBox", "dropDownList"),
                    false => ("dropDownList", "comboBox"),
                };
                let mut s = format!("<{}>", w.q(name));
                let mut values = std::collections::HashSet::new();
                for i in items {
                    // Word wants values that differ and are not empty.
                    let value = if i.value.is_empty() {
                        &i.shown
                    } else {
                        &i.value
                    };
                    if value.is_empty() || !values.insert(value) {
                        continue;
                    }
                    s.push_str(&format!(
                        "<{} {}=\"{}\" {}=\"{}\"/>",
                        w.q("listItem"),
                        w.q("displayText"),
                        xml::escape_attr(&clean(&i.shown)),
                        w.q("value"),
                        xml::escape_attr(&clean(value)),
                    ));
                }
                s.push_str(&format!("</{}>", w.q(name)));
                edits.push((name, Edit::Element(s)));
                edits.push((other, Edit::Remove));
            }
            ControlKind::Date { value, format } => {
                let old = match base {
                    Some((b, _)) => {
                        let root = xml::root(b, part)?;
                        let kids = xml::children(b, &root, part)?;
                        let old = kids.iter().find(|k| k.is(w.p(), "date"));
                        old.map(|n| n.text(b).to_string())
                    }
                    None => None,
                };
                let old = old.unwrap_or_else(|| {
                    format!(
                        "<{d}><{} {v}=\"en-US\"/><{} {v}=\"dateTime\"/><{} {v}=\"gregorian\"/></{d}>",
                        w.q("lid"),
                        w.q("storeMappedDataAs"),
                        w.q("calendar"),
                        d = w.q("date"),
                        v = w.q("val"),
                    )
                });
                let day = value.as_ref().filter(|v| format_date(v, "").is_some());
                let day = day.map(|v| format!("{v}T00:00:00Z"));
                let root = xml::root(&old, part)?;
                let tag = xml::set_attrs(root.tag(&old), &[(w.q("fullDate"), day)], part)?;
                let dated = xml::splice(&old, vec![(root.start..root.tag_end, tag)]);
                let order = &["dateFormat", "lid", "storeMappedDataAs", "calendar"];
                let edit = vec![("dateFormat", val(format))];
                let name = w.q("date");
                let new = props::patch(Some(&dated), &name, w, order, edit, part)?;
                edits.push(("date", Edit::Element(new)));
            }
            ControlKind::CheckBox { checked, on, off } => check = Some((*checked, *on, *off)),
        }
    }
    let name = w.q("sdtPr");
    let out = props::patch(base.map(|(b, _)| b), &name, w, ORDER, edits, part)?;
    match check {
        Some(c) => with_check(&out, c),
        None => Ok(out),
    }
}

/// Puts the state of a check box into a `w:sdtPr`.
fn with_check(pr: &str, (checked, on, off): (bool, char, char)) -> Result<String, Error> {
    let part = "content control";
    let root = xml::root(pr, part)?;
    let kids = xml::children(pr, &root, part)?;
    let state = u8::from(checked).to_string();
    if let Some(old) = kids.iter().find(|k| k.local == "checkbox") {
        let name = |local: &str| match old.prefix.as_str() {
            "" => local.to_string(),
            p => format!("{p}:{local}"),
        };
        let inner = xml::children(pr, old, part)?;
        let mut edits = Vec::new();
        let mut missing = String::new();
        for (local, value) in [
            ("checked", state),
            ("checkedState", format!("{:04X}", u32::from(on))),
            ("uncheckedState", format!("{:04X}", u32::from(off))),
        ] {
            let Some(n) = inner.iter().find(|k| k.local == local) else {
                if local == "checked" {
                    missing = format!("<{} {}=\"{value}\"/>", name(local), name("val"));
                }
                continue;
            };
            let was = xml::attr(pr, n, "val").unwrap_or_default();
            if !was.eq_ignore_ascii_case(&value) {
                let tag = xml::set_attrs(n.tag(pr), &[(name("val"), Some(value))], part)?;
                edits.push((n.start..n.tag_end, tag));
            }
        }
        if old.empty {
            let tag = old.tag(pr);
            let all = format!("{}{missing}</{}>", xml::open_tag(tag), xml::tag_name(tag));
            edits = vec![(old.range(), all)];
        } else {
            edits.push((old.tag_end..old.tag_end, missing));
        }
        return Ok(xml::splice(pr, edits));
    }
    let new = format!(
        "<w14:checkbox xmlns:w14=\"{W14}\"><w14:checked w14:val=\"{state}\"/>\
<w14:checkedState w14:val=\"{:04X}\" w14:font=\"MS Gothic\"/>\
<w14:uncheckedState w14:val=\"{:04X}\" w14:font=\"MS Gothic\"/></w14:checkbox>",
        u32::from(on),
        u32::from(off),
    );
    if root.empty {
        let tag = root.tag(pr);
        return Ok(format!(
            "{}{new}</{}>",
            xml::open_tag(tag),
            xml::tag_name(tag)
        ));
    }
    Ok(xml::splice(pr, vec![(root.inner_end..root.inner_end, new)]))
}
