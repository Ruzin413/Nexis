//! How notes are numbered: `w:footnotePr` and `w:endnotePr`. Word writes
//! them into the settings and into every section; a section's wins.

use ed_model::doc::{NoteKind, NoteNumbers, NoteRestart, NoteSetup};

use crate::Error;
use crate::numbering::{format_name, num_format};
use crate::props::{self, Edit, W};
use crate::xml::{self, Node};

const KINDS: [(NoteKind, &str); 2] = [
    (NoteKind::Footnote, "footnotePr"),
    (NoteKind::Endnote, "endnotePr"),
];

const ORDER: &[&str] = &[
    "pos",
    "numFmt",
    "numStart",
    "numRestart",
    "footnote",
    "endnote",
];

/// Takes over what an element with `kids` says, such as `w:settings` or
/// `w:sectPr`.
pub(crate) fn read(
    text: &str,
    kids: &[Node],
    w: &W,
    into: &mut NoteSetup,
    part: &str,
) -> Result<(), Error> {
    for (kind, name) in KINDS {
        let Some(pr) = kids.iter().find(|k| k.is(w.p(), name)) else {
            continue;
        };
        let mut new = into.of(kind).clone();
        for k in xml::children(text, pr, part)? {
            let val = xml::attr(text, &k, "val");
            let val = val.as_deref();
            match (k.local.as_str(), val) {
                ("numFmt", Some(name)) => {
                    let custom = xml::attr(text, &k, "format");
                    new.format = num_format(name, custom.as_deref());
                }
                ("numStart", _) => new.start = props::uint(val).unwrap_or(1),
                ("numRestart", _) => {
                    new.restart = match val {
                        Some("eachSect") => NoteRestart::Section,
                        Some("eachPage") => NoteRestart::Page,
                        _ => NoteRestart::Never,
                    }
                }
                _ => {}
            }
        }
        if new.is_valid() {
            *into.of_mut(kind) = new;
        }
    }
    Ok(())
}

fn number_edits(now: &NoteNumbers, was: &NoteNumbers, w: &W) -> Vec<(&'static str, Edit)> {
    let set = |name, value: &str| (name, vec![(w.q("val"), Some(value.to_string()))]);
    let mut out = Vec::new();
    if now.format != was.format {
        out.push(set("numFmt", format_name(&now.format)));
    }
    if now.start != was.start {
        out.push(set("numStart", &now.start.to_string()));
    }
    if now.restart != was.restart {
        let name = match now.restart {
            NoteRestart::Never => "continuous",
            NoteRestart::Section => "eachSect",
            NoteRestart::Page => "eachPage",
        };
        out.push(set("numRestart", name));
    }
    let edit = |(name, attrs)| (name, Edit::Attrs(attrs, false));
    out.into_iter().map(edit).collect()
}

/// The edits of an element with `kids` that turn `was` into `now`. `new`
/// is what an element that is missing has to hold already.
pub(crate) fn edits(
    text: &str,
    kids: &[Node],
    (now, was): (&NoteSetup, &NoteSetup),
    new: &[(&'static str, String)],
    w: &W,
    part: &str,
) -> Result<Vec<(&'static str, Edit)>, Error> {
    let mut out = Vec::new();
    for (kind, name) in KINDS {
        let there = kids.iter().find(|k| k.is(w.p(), name));
        let new = new.iter().find(|n| n.0 == name).map(|n| n.1.as_str());
        let new = new.filter(|_| there.is_none());
        let edits = number_edits(now.of(kind), was.of(kind), w);
        if edits.is_empty() && new.is_none() {
            continue;
        }
        let base = there.map(|k| k.text(text)).or(new);
        let changed = props::patch(base, &w.q(name), w, ORDER, edits, part)?;
        out.push((name, Edit::Element(changed)));
    }
    Ok(out)
}
