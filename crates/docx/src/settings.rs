//! What `word/settings.xml` says about the layout of the whole document.

use ed_model::doc::{Hyphenation, NoteSetup};

use crate::props::{self, Edit, W};
use crate::xml::{self, Node};
use crate::{Error, note_numbers};

/// The name of the setting that says which Word a file is laid out for.
const MODE: &str = "compatibilityMode";

/// What the settings say about the layout.
#[derive(Default)]
pub(crate) struct Layout {
    pub hyphenation: Hyphenation,
    pub note_numbers: NoteSetup,
    /// The spaces between two paragraphs are added up.
    pub adds_spacing: bool,
    pub compat_mode: Option<u8>,
}

/// The `w:compatSetting` with the version of Word.
fn mode<'a>(text: &str, kids: &'a [Node], w: &W) -> Option<&'a Node> {
    let named = |k: &&Node| xml::attr(text, k, "name").as_deref() == Some(MODE);
    kids.iter()
        .filter(|k| k.is(w.p(), "compatSetting"))
        .find(named)
}

pub(crate) fn read(text: &str, w: &W, part: &str) -> Result<Layout, Error> {
    let mut compat_mode = None;
    let mut h = Hyphenation::default();
    let mut adds_spacing = false;
    let root = xml::root(text, part)?;
    let kids = xml::children(text, &root, part)?;
    let mut note_numbers = NoteSetup::default();
    note_numbers::read(text, &kids, w, &mut note_numbers, part)?;
    for k in kids {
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
                let kids = xml::children(text, &k, part)?;
                compat_mode = mode(text, &kids, w)
                    .and_then(|k| props::uint(xml::attr(text, k, "val").as_deref()))
                    .and_then(|v| u8::try_from(v).ok());
                adds_spacing = kids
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
    Ok(Layout {
        hyphenation: h,
        note_numbers,
        adds_spacing,
        compat_mode,
    })
}

/// The edit that makes `settings` ask for the layout of Word `version`.
pub(crate) fn set_mode(
    settings: &str,
    kids: &[Node],
    version: u8,
    w: &W,
    part: &str,
) -> Result<(&'static str, Edit), Error> {
    let old = kids.iter().find(|k| k.is(w.p(), "compat"));
    let old = old.map_or(format!("<{}/>", w.q("compat")), |k| k.text(settings).into());
    let root = xml::root(&old, part)?;
    let inner = xml::children(&old, &root, part)?;
    let new = if let Some(k) = mode(&old, &inner, w) {
        let version = vec![(w.q("val"), Some(version.to_string()))];
        let tag = xml::set_attrs(k.tag(&old), &version, part)?;
        xml::splice(&old, vec![(k.start..k.tag_end, tag)])
    } else {
        let one = format!(
            "<{} {}=\"{MODE}\" {}=\"http://schemas.microsoft.com/office/word\" {}=\"{version}\"/>",
            w.q("compatSetting"),
            w.q("name"),
            w.q("uri"),
            w.q("val"),
        );
        match root.empty {
            true => format!("{}{one}</{}>", xml::open_tag(&old), w.q("compat")),
            false => xml::splice(&old, vec![(root.inner_end..root.inner_end, one)]),
        }
    };
    Ok(("compat", Edit::Element(new)))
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
