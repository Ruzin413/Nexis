//! One shape outside a presentation: the shapes, text boxes and pictures
//! Excel keeps over the cells of a sheet have the markup of a slide's, with
//! another prefix (`xdr:`) and a few attributes of their own.

use std::collections::HashMap;

use ed_model::doc::Theme;
use ed_model::slides::{ColorMap, LinkTarget, Shape, ShapeId};
use ed_opc::Relationship;

use crate::props::Ctx;
use crate::shapes::{self, ShapeOut};
use crate::text::TextOut;
use crate::{Error, xml};

/// What a relationship id in the markup of a shape stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SingleLink {
    pub id: String,
    /// The key of a picture among the media, or an address.
    pub target: String,
    /// True for an address.
    pub external: bool,
}

fn relationships(links: &[SingleLink]) -> Vec<Relationship> {
    let external = links.iter().filter(|l| l.external);
    external
        .map(|l| Relationship {
            id: l.id.clone(),
            rel_type: format!("{}hyperlink", crate::REL_BASE),
            target: l.target.clone(),
            external: true,
        })
        .collect()
}

fn with_ctx<T>(
    links: &[SingleLink],
    theme: &Theme,
    run: impl FnOnce(&Ctx, shapes::MediaOf) -> T,
) -> T {
    let rels = relationships(links);
    let ctx = Ctx {
        theme,
        map: ColorMap::default(),
        rels: &rels,
        part: "/xl/drawings/drawing1.xml",
        slides: &HashMap::new(),
    };
    let media = |id: &str| {
        let l = links.iter().find(|l| l.id == id && !l.external);
        l.map(|l| l.target.clone())
    };
    run(&ctx, &media)
}

/// Reads an `xdr:sp`, `xdr:cxnSp`, `xdr:pic` or `xdr:grpSp`. What the model
/// does not know becomes opaque, as on a slide.
pub fn read_single(markup: &str, links: &[SingleLink], theme: &Theme) -> Shape {
    let element = markup.replace("<xdr:", "<p:").replace("</xdr:", "</p:");
    with_ctx(links, theme, |ctx, media| {
        shapes::read_shape(&element, ShapeId(0), ctx, media)
    })
}

/// The markup of a shape for a sheet. What did not change since
/// [`read_single`] stays as it was. `links` gets the pictures and addresses
/// that are new and loses those no longer used.
pub fn write_single(
    shape: &Shape,
    links: &mut Vec<SingleLink>,
    theme: &Theme,
) -> Result<String, Error> {
    let before = links.clone();
    let mut next = 2;
    let out = with_ctx(&before, theme, |ctx, media| {
        write(shape, ctx, media, links, &mut next)
    })?;
    let out = out
        .replace("<p:nvPr/>", "")
        .replace("<p:", "<xdr:")
        .replace("</p:", "</xdr:");
    links.retain(|l| out.contains(&format!("\"{}\"", l.id)));
    Ok(out)
}

fn link_id(links: &mut Vec<SingleLink>, target: &str, external: bool) -> String {
    let same = |l: &&SingleLink| l.external == external && l.target == target;
    if let Some(l) = links.iter().find(same) {
        return l.id.clone();
    }
    let mut n = links.len() + 1;
    while links.iter().any(|l| l.id == format!("rId{n}")) {
        n += 1;
    }
    let id = format!("rId{n}");
    links.push(SingleLink {
        id: id.clone(),
        target: target.to_owned(),
        external,
    });
    id
}

fn write(
    shape: &Shape,
    ctx: &Ctx,
    media: shapes::MediaOf,
    links: &mut Vec<SingleLink>,
    next: &mut u32,
) -> Result<String, Error> {
    let old = shape
        .origin
        .as_deref()
        .map(|o| shapes::read_shape(o, shape.id, ctx, media));
    let file_id = *next;
    *next += 1;
    let mut inside = Vec::new();
    for s in shape.group.iter().flat_map(|g| &g.shapes) {
        inside.push(write(s, ctx, media, links, next)?);
    }
    let links = std::cell::RefCell::new(links);
    let mut address = |t: &LinkTarget| match t {
        LinkTarget::Url(url) => Some(link_id(&mut links.borrow_mut(), url, true)),
        _ => None,
    };
    let mut picture = |key: &str| link_id(&mut links.borrow_mut(), key, false);
    let mut out = ShapeOut {
        text: TextOut {
            ctx,
            link_id: &mut address,
        },
        media_id: &mut picture,
        // A sheet has none.
        clip_ids: &mut |_| None,
        file_id,
    };
    let markup = shapes::write_shape(old.as_ref(), shape, &inside, &mut out)?;
    match shape.origin.is_some() {
        true => Ok(markup),
        false => with_macro(markup),
    }
}

/// Adds the attributes a sheet's shapes must have.
fn with_macro(markup: String) -> Result<String, Error> {
    let root = xml::root(&markup, "")?;
    let names: &[&str] = match root.local.as_str() {
        "sp" => &["macro", "textlink"],
        "cxnSp" | "pic" | "graphicFrame" => &["macro"],
        _ => return Ok(markup),
    };
    let set: Vec<_> = names
        .iter()
        .map(|n| (n.to_string(), Some(String::new())))
        .collect();
    let tag = xml::set_attrs(root.tag(&markup), &set, "")?;
    Ok(xml::splice(&markup, vec![(root.start..root.tag_end, tag)]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_model::slides::{AutoShape, Geometry, ShapeKind, Transform};
    use proptest::prelude::*;

    /// As Excel 2016 writes a text box.
    const BOX: &str = r#"<xdr:sp macro="" textlink=""><xdr:nvSpPr><xdr:cNvPr id="2" name="TextBox 1"/><xdr:cNvSpPr txBox="1"/></xdr:nvSpPr><xdr:spPr><a:xfrm><a:off x="609600" y="190500"/><a:ext cx="1828800" cy="571500"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:solidFill><a:schemeClr val="lt1"/></a:solidFill></xdr:spPr><xdr:style><a:lnRef idx="0"><a:scrgbClr r="0" g="0" b="0"/></a:lnRef><a:fillRef idx="0"><a:scrgbClr r="0" g="0" b="0"/></a:fillRef><a:effectRef idx="0"><a:scrgbClr r="0" g="0" b="0"/></a:effectRef><a:fontRef idx="minor"><a:schemeClr val="dk1"/></a:fontRef></xdr:style><xdr:txBody><a:bodyPr vertOverflow="clip" wrap="square" rtlCol="0" anchor="t"/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US" sz="1100"/><a:t>नमस्ते &amp; hello</a:t></a:r></a:p></xdr:txBody></xdr:sp>"#;

    fn text(shape: &Shape) -> String {
        let ShapeKind::Auto(a) = &shape.kind else {
            panic!("not a shape")
        };
        let body = a.text.as_ref().expect("has text");
        body.paragraphs
            .iter()
            .map(|p| p.text.text.as_str())
            .collect()
    }

    #[test]
    fn a_text_box_of_a_sheet_reads_and_keeps_its_markup() {
        let shape = read_single(BOX, &[], &Theme::default());
        assert_eq!(shape.name, "TextBox 1");
        assert_eq!(text(&shape), "नमस्ते & hello");
        let same = write_single(&shape, &mut Vec::new(), &Theme::default()).unwrap();
        assert_eq!(same, BOX);
        let mut turned = shape.clone();
        turned.transform.as_mut().unwrap().rotation = 2_700_000;
        let new = write_single(&turned, &mut Vec::new(), &Theme::default()).unwrap();
        assert_eq!(new, BOX.replace("<a:xfrm>", r#"<a:xfrm rot="2700000">"#));
    }

    #[test]
    fn a_new_shape_has_what_a_sheet_asks_for() {
        let kind = ShapeKind::Auto(AutoShape {
            geometry: Geometry::Rect,
            text: None,
            text_box: false,
            connector: false,
        });
        let mut shape = Shape::new(ShapeId(0), "Rectangle 1", kind);
        shape.transform = Some(Transform {
            width: 100,
            height: 50,
            ..Transform::default()
        });
        shape.link = Some(ed_model::slides::ShapeLink::new(LinkTarget::Url(
            "https://example.com/".into(),
        )));
        let mut links = Vec::new();
        let xml = write_single(&shape, &mut links, &Theme::default()).unwrap();
        assert!(xml.starts_with(r#"<xdr:sp macro="" textlink=""><xdr:nvSpPr>"#));
        assert!(!xml.contains("p:nvPr"), "{xml}");
        assert_eq!(links.len(), 1);
        let back = read_single(&xml, &links, &Theme::default());
        assert_eq!(back.link, shape.link);
        assert_eq!(back.transform, shape.transform);
        // Without the link its relationship goes too.
        let plain = Shape { link: None, ..back };
        write_single(&plain, &mut links, &Theme::default()).unwrap();
        assert!(links.is_empty());
    }

    proptest! {
        #[test]
        fn broken_markup_is_no_panic(cut in 0..BOX.len(), junk in ".{0,12}") {
            let mut s: String = BOX.chars().take(cut).collect();
            s.push_str(&junk);
            let shape = read_single(&s, &[], &Theme::default());
            let _ = write_single(&shape, &mut Vec::new(), &Theme::default());
        }
    }
}
