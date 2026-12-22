//! Text bodies (`p:txBody`, `a:txBody`): paragraphs of runs, line breaks
//! and fields.
//!
//! A field (`a:fld`, such as the slide number) is an opaque object showing
//! its text. Anything else inside a paragraph that is not a run, a break or
//! a field (equations, for example) is also an opaque object. Characters a
//! slide cannot hold read as U+FFFD; line feeds inside run text read as
//! spaces, since PowerPoint writes breaks as `a:br`.

use std::sync::Arc;

use ed_model::doc::*;
use ed_model::slides::*;

use crate::props::{self, Ctx, parts};
use crate::xml;
use crate::{Error, headers};

fn clean(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\r' | '\n' => ' ',
            c if slide_char(c) && c != OBJECT => c,
            _ => '\u{FFFD}',
        })
        .collect()
}

/// The decoded text of the `a:t` children of an element.
fn t_text(element: &str, children: &[xml::Node]) -> String {
    let mut out = String::new();
    for c in children.iter().filter(|c| c.local == "t") {
        if let Ok(t) = xml::text_in(element, c.inner(), "") {
            out.push_str(&t);
        }
    }
    out
}

/// All text inside an element, for display of opaque content.
pub(crate) fn all_text(element: &str) -> String {
    let Ok(tree) = xml::Tree::parse(element, 0..element.len(), "") else {
        return String::new();
    };
    let mut out = String::new();
    for n in &tree.nodes {
        if n.local == "t" {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(&xml::text_in(element, n.inner(), "").unwrap_or_default());
        }
    }
    clean(&out)
}

pub(crate) fn read_para(element: &str, ctx: &Ctx) -> SlidePara {
    let mut p = SlidePara::default();
    let Ok((_, children)) = parts(element) else {
        return p;
    };
    for c in &children {
        let t = c.text(element);
        match c.local.as_str() {
            "pPr" => p.format = props::read_ppr(t),
            "endParaRPr" => p.end = props::read_rpr(t, ctx),
            "r" | "br" | "fld" => {
                let kids = parts(t).map(|(_, k)| k).unwrap_or_default();
                let format = kids
                    .iter()
                    .find(|k| k.local == "rPr")
                    .map(|k| props::read_rpr(k.text(t), ctx))
                    .unwrap_or_default();
                match c.local.as_str() {
                    "r" => p.text.push_str(&clean(&t_text(t, &kids)), format),
                    "br" => p.text.push_str("\n", format),
                    _ => p.text.push_object(
                        Inline::Opaque(Opaque {
                            kind: "field".into(),
                            text: clean(&t_text(t, &kids)),
                            raw: Arc::from(t),
                        }),
                        format,
                    ),
                }
            }
            "extLst" => {}
            other => p.text.push_object(
                Inline::Opaque(Opaque {
                    kind: other.to_string(),
                    text: all_text(t),
                    raw: Arc::from(t),
                }),
                CharFormat::default(),
            ),
        }
    }
    p
}

/// Reads a text body; a body without paragraphs gets an empty one.
pub(crate) fn read_body(element: &str, ctx: &Ctx) -> TextBody {
    let mut body = TextBody {
        paragraphs: Vec::new(),
        ..TextBody::default()
    };
    let Ok((_, children)) = parts(element) else {
        return TextBody::default();
    };
    for c in &children {
        let t = c.text(element);
        match c.local.as_str() {
            "bodyPr" => body.props = props::read_body_pr(t),
            "lstStyle" => body.list_style = props::read_list_style(t, ctx),
            "p" => body.paragraphs.push(read_para(t, ctx)),
            _ => {}
        }
    }
    if body.paragraphs.is_empty() {
        body.paragraphs.push(SlidePara::default());
    }
    body
}

/// What writing text needs: reading context and new link relationships.
pub(crate) struct TextOut<'a, 'b> {
    pub ctx: &'a Ctx<'a>,
    pub link_id: &'b mut dyn FnMut(&LinkTarget) -> Option<String>,
}

fn has_content(f: &CharFormat) -> bool {
    f.origin.is_some() || *f != CharFormat::default()
}

pub(crate) fn write_para(p: &SlidePara, out: &mut TextOut) -> Result<String, Error> {
    let mut s = String::from("<a:p>");
    if p.format.origin.is_some() || p.format != SlideParaFormat::default() {
        s.push_str(&props::write_ppr("a:pPr", &p.format, None)?);
    }
    let text = &p.text;
    let mut at = 0;
    let mut object = 0;
    for span in &text.spans {
        let piece = &text.text[at..at + span.len];
        at += span.len;
        let rpr = props::write_rpr("a:rPr", &span.format, out.ctx, out.link_id)?;
        let rpr = if has_content(&span.format) {
            rpr
        } else {
            String::new()
        };
        let mut run = String::new();
        let flush = |run: &mut String, s: &mut String| {
            if !run.is_empty() {
                s.push_str(&format!(
                    "<a:r>{rpr}<a:t>{}</a:t></a:r>",
                    xml::escape_text(run)
                ));
                run.clear();
            }
        };
        for c in piece.chars() {
            match c {
                LINE_BREAK => {
                    flush(&mut run, &mut s);
                    s.push_str(&format!("<a:br>{rpr}</a:br>"));
                }
                OBJECT => {
                    flush(&mut run, &mut s);
                    if let Some(Inline::Opaque(o)) = text.objects.get(object) {
                        s.push_str(&headers::object_xml(o, &span.format, &rpr, out.ctx)?);
                    }
                    object += 1;
                }
                c => run.push(c),
            }
        }
        flush(&mut run, &mut s);
    }
    if has_content(&p.end) {
        s.push_str(&props::write_rpr(
            "a:endParaRPr",
            &p.end,
            out.ctx,
            out.link_id,
        )?);
    }
    s.push_str("</a:p>");
    Ok(s)
}

/// A text body named `name` for `new`. Paragraphs equal to the one at the
/// same place in `old` keep their markup from `base`, as do the body and
/// list style properties when unchanged.
pub(crate) fn write_body(
    name: &str,
    base: Option<&str>,
    old: Option<&TextBody>,
    new: &TextBody,
    out: &mut TextOut,
) -> Result<String, Error> {
    if let (Some(b), Some(o)) = (base, old)
        && o == new
    {
        return Ok(b.to_string());
    }
    let mut body_pr: Option<&str> = None;
    let mut list: Option<&str> = None;
    let mut paras: Vec<&str> = Vec::new();
    let mut open = format!("<{name}>");
    if let Some(b) = base {
        let (root, children) = parts(b)?;
        open = xml::open_tag(root.tag(b));
        for c in &children {
            match c.local.as_str() {
                "bodyPr" => body_pr = Some(c.text(b)),
                "lstStyle" => list = Some(c.text(b)),
                "p" => paras.push(c.text(b)),
                _ => {}
            }
        }
    }
    let close = format!("</{}>", xml::tag_name(&open));
    let empty = TextBody::default();
    let old = old.unwrap_or(&empty);
    let mut s = open;
    match body_pr {
        Some(raw) if old.props == new.props => s.push_str(raw),
        _ => s.push_str(&props::write_body_pr(body_pr, &new.props)?),
    }
    match list {
        Some(raw) if old.list_style == new.list_style => s.push_str(raw),
        _ => s.push_str(&props::write_list_style(&new.list_style, out.ctx)?),
    }
    for (i, p) in new.paragraphs.iter().enumerate() {
        match (paras.get(i), old.paragraphs.get(i)) {
            (Some(raw), Some(o)) if o == p => s.push_str(raw),
            _ => s.push_str(&write_para(p, out)?),
        }
    }
    s.push_str(&close);
    Ok(s)
}
