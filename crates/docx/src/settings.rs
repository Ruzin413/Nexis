//! What `word/settings.xml` says about the layout of the whole document.

use ed_model::doc::Hyphenation;

use crate::Error;
use crate::props::{self, Edit, W};
use crate::xml;

/// Hyphenation, and whether the spaces between two paragraphs are added up.
pub(crate) fn read(text: &str, w: &W, part: &str) -> Result<(Hyphenation, bool), Error> {
    let mut h = Hyphenation::default();
    let mut adds_spacing = false;
    let root = xml::root(text, part)?;
    for k in xml::children(text, &root, part)? {
        if k.prefix != w.p() {
            continue;
        }
        let val = xml::attr(text, &k, "val");
        let val = val.as_deref();
        match k.local.as_str() {
            "autoHyphenation" => h.auto = props::toggle(val),
            "hyphenationZone" => h.zone = props::int(val).unwrap_or(h.zone),
            "consecutiveHyphenLimit" => h.limit = props::uint(val).unwrap_or(0),
            "doNotHyphenateCaps" => h.caps = !props::toggle(val),
            "compat" => {
                adds_spacing = xml::children(text, &k, part)?
                    .iter()
                    .find(|c| c.is(w.p(), "doNotUseHTMLParagraphAutoSpacing"))
                    .is_some_and(|c| props::toggle(xml::attr(text, c, "val").as_deref()));
            }
            _ => {}
        }
    }
    if !h.is_valid() {
        h = Hyphenation {
            auto: h.auto,
            caps: h.caps,
            ..Hyphenation::default()
        };
    }
    Ok((h, adds_spacing))
}

/// The edits of the settings that turn `was` into `now`.
pub(crate) fn edits(now: &Hyphenation, was: &Hyphenation, w: &W) -> Vec<(&'static str, Edit)> {
    let switch = |name: &str, on: bool| match on {
        true => Edit::Element(format!("<{}/>", w.q(name))),
        false => Edit::Remove,
    };
    let number = |name: &str, v: Option<i64>| match v {
        Some(v) => Edit::Element(format!("<{} {}=\"{v}\"/>", w.q(name), w.q("val"))),
        None => Edit::Remove,
    };
    let mut out = Vec::new();
    if now.auto != was.auto {
        out.push(("autoHyphenation", switch("autoHyphenation", now.auto)));
    }
    if now.limit != was.limit {
        let v = (now.limit > 0).then_some(now.limit.into());
        out.push((
            "consecutiveHyphenLimit",
            number("consecutiveHyphenLimit", v),
        ));
    }
    if now.zone != was.zone {
        let v = (now.zone != Hyphenation::default().zone).then_some(now.zone.into());
        out.push(("hyphenationZone", number("hyphenationZone", v)));
    }
    if now.caps != was.caps {
        out.push((
            "doNotHyphenateCaps",
            switch("doNotHyphenateCaps", !now.caps),
        ));
    }
    out
}
