//! Fields in text, and whether title slides show date, footer and number.

use ed_model::doc::{CharFormat, Opaque};

use crate::Error;
use crate::props::{self, Ctx, parts, toggle};
use crate::xml::{self, Node};

/// Says "0" when title slides have none of the special placeholders.
const ON_TITLE: &str = "showSpecialPlsOnTitleSld";

/// The markup of an object in text. A field whose formatting changed since
/// it was read takes `rpr`; the rest is written as it is.
pub(crate) fn object_xml(
    o: &Opaque,
    format: &CharFormat,
    rpr: &str,
    ctx: &Ctx,
) -> Result<String, Error> {
    if o.kind != "field" {
        return Ok(o.raw.to_string());
    }
    let (root, children) = parts(&o.raw)?;
    let old = children.iter().find(|c| c.local == "rPr");
    let was = old.map(|n| props::read_rpr(n.text(&o.raw), ctx));
    if was.unwrap_or_default() == *format {
        return Ok(o.raw.to_string());
    }
    // New markup says no language; the field's own decides how it shows.
    let lang = old.and_then(|n| xml::attr(&o.raw, n, "lang"));
    let rpr = match (rpr.is_empty(), &lang) {
        (true, None) => String::new(),
        (true, Some(l)) => format!(r#"<a:rPr lang="{}"/>"#, xml::escape_attr(l)),
        (false, _) => props::set_root_attrs(rpr, &[("lang", lang)])?,
    };
    let at = old.map_or(root.tag_end..root.tag_end, Node::range);
    Ok(xml::splice(&o.raw, vec![(at, rpr)]))
}

/// Whether the presentation leaves them out on title slides.
pub(crate) fn read_no_title(text: &str, root: &Node) -> bool {
    toggle(xml::attr(text, root, ON_TITLE).as_deref()) == Some(false)
}

/// The start tag of the presentation element saying so.
pub(crate) fn write_no_title(tag: &str, none: bool, part: &str) -> Result<String, Error> {
    xml::set_attrs(tag, &[(ON_TITLE.into(), none.then(|| "0".into()))], part)
}

#[cfg(test)]
mod tests {
    use ed_model::doc::{CharProp, Theme};
    use ed_model::history::Document;
    use ed_model::slide_ops::SlideOp;
    use ed_model::slides::*;
    use std::collections::HashMap;

    use super::*;
    use crate::{blank, open, save_new};

    fn all(updating: bool) -> Footers {
        Footers {
            date: Some(match updating {
                true => FooterDate::Updating(DateField::new(4, false)),
                false => FooterDate::Fixed("२०८३ पुस ७".into()),
            }),
            number: true,
            footer: Some("Budget & plan — बजेट".into()),
        }
    }

    #[test]
    fn footers_survive_a_file() {
        for updating in [true, false] {
            let (mut p, file) = blank().unwrap();
            let layout = *p.layouts.keys().nth(1).unwrap();
            let op = p.add_slide(layout, 1).unwrap();
            p.apply(&op).unwrap();
            for op in p.footer_ops_for_all(&all(updating), true).unwrap() {
                p.apply(&op).unwrap();
            }
            let bytes = file.save(&p).unwrap();
            let (back, file) = open(&bytes).unwrap();
            let ids = back.slide_ids().to_vec();
            assert!(back.no_title_footers);
            assert_eq!(back.slide(ids[0]).unwrap().footers(), Footers::default());
            assert_eq!(back.slide(ids[1]).unwrap().footers(), all(updating));
            // And off again.
            let mut again = back.clone();
            let ops = again.footer_ops_for_all(&Footers::default(), false);
            for op in ops.unwrap() {
                again.apply(&op).unwrap();
            }
            let (last, _) = open(&file.save(&again).unwrap()).unwrap();
            assert!(!last.no_title_footers);
            let s = last.slide(last.slide_ids()[1]).unwrap();
            assert_eq!(s.footers(), Footers::default());
        }
    }

    #[test]
    fn a_field_made_bold_is_saved_bold_and_stays_a_field() {
        let (mut p, _) = blank().unwrap();
        let slide = p.slide_ids()[0];
        let f = Footers {
            number: true,
            ..Footers::default()
        };
        for op in p.footer_ops(slide, &f).unwrap() {
            p.apply(&op).unwrap();
        }
        let id = p.slide(slide).unwrap().shapes.last().unwrap().id;
        let at = TextLoc::shape(slide, id).at(0, 0);
        p.apply(&SlideOp::FormatText {
            at,
            len: ed_model::doc::OBJECT.len_utf8(),
            props: vec![CharProp::Bold(Some(true)), CharProp::Size(Some(40))],
        })
        .unwrap();
        let (back, _) = open(&save_new(&p).unwrap()).unwrap();
        let slide = back.slide_ids()[0];
        let s = back.slide(slide).unwrap();
        assert!(s.footers().number);
        let at = TextLoc::shape(slide, s.shapes.last().unwrap().id).at(0, 0);
        let c = back.char_format(at).unwrap();
        assert!(c.bold);
        assert_eq!(c.size, 40);
    }

    #[test]
    fn a_field_keeps_its_language_without_other_formatting() {
        let raw =
            r#"<a:fld id="{1}" type="datetime1"><a:rPr lang="ne-NP" b="1"/><a:t>x</a:t></a:fld>"#;
        let o = Opaque {
            kind: "field".into(),
            text: "x".into(),
            raw: raw.into(),
        };
        let theme = Theme::default();
        let ctx = Ctx {
            theme: &theme,
            map: ColorMap::default(),
            rels: &[],
            part: "",
            slides: &HashMap::new(),
        };
        let plain = object_xml(&o, &CharFormat::default(), "", &ctx).unwrap();
        assert_eq!(plain, raw.replace(r#" b="1""#, ""));
    }
}
