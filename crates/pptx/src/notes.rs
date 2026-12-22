//! Speaker notes: the text of a notes page's body, and new notes pages and
//! notes masters.

use std::collections::HashMap;

use ed_model::doc::{CharFormat, OBJECT, Theme};
use ed_model::slides::*;

use crate::Error;
use crate::props::Ctx;
use crate::text::{self, TextOut};
use crate::xml::{self, Node};

pub(crate) const NOTES_CT: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.notesSlide+xml";
pub(crate) const MASTER_CT: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.notesMaster+xml";
pub(crate) const THEME_CT: &str = "application/vnd.openxmlformats-officedocument.theme+xml";

const HEAD: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
"#;
const NS: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;
const TREE: &str = r#"<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>"#;

/// The body placeholder's text body element, as (`p:sp`, `p:txBody`).
fn body(text: &str, part: &str) -> Result<Option<(Node, Option<Node>)>, Error> {
    let tree = xml::Tree::parse(text, 0..text.len(), part)?;
    let is_body = |i: usize| {
        let mut stack = tree.nodes[i].children.clone();
        while let Some(k) = stack.pop() {
            let n = &tree.nodes[k];
            if n.local == "ph" {
                return xml::attr(text, n, "type").as_deref() == Some("body");
            }
            if n.local != "txBody" {
                stack.extend(&n.children);
            }
        }
        false
    };
    let sp = (0..tree.nodes.len()).find(|i| tree.nodes[*i].local == "sp" && is_body(*i));
    Ok(sp.map(|i| {
        let b = tree.children(i).find(|n| n.local == "txBody").cloned();
        (tree.nodes[i].clone(), b)
    }))
}

pub(crate) fn with_ctx<T>(f: impl FnOnce(&Ctx) -> T) -> T {
    let theme = Theme::default();
    f(&Ctx {
        theme: &theme,
        map: ColorMap::default(),
        rels: &[],
        part: "",
        slides: &HashMap::new(),
    })
}

/// The text of the notes placeholder.
pub(crate) fn read(text: &str, part: &str) -> Result<String, Error> {
    Ok(match body(text, part)? {
        Some((_, Some(b))) => with_ctx(|c| text::read_body(b.text(text), c).to_plain()),
        _ => String::new(),
    })
}

/// The notes page with its text changed to `new`. Only the paragraphs that
/// differ are written; text that stays keeps its formatting.
pub(crate) fn edit(page: &str, part: &str, new: &str) -> Result<String, Error> {
    with_ctx(|ctx| {
        let mut no_link = |_: &LinkTarget| None;
        let mut out = TextOut {
            ctx,
            link_id: &mut no_link,
        };
        let found = body(page, part)?;
        let (range, base, old) = match &found {
            Some((_, Some(b))) => {
                let raw = b.text(page);
                (b.range(), Some(raw), text::read_body(raw, ctx))
            }
            Some((sp, None)) => (sp.inner_end..sp.inner_end, None, TextBody::default()),
            None => {
                let tree = xml::Tree::parse(page, 0..page.len(), part)?;
                let end = tree.nodes.iter().find(|n| n.local == "spTree");
                let end = end.ok_or_else(|| Error::Xml(format!("{part} has no shape tree")))?;
                let id = tree
                    .nodes
                    .iter()
                    .filter(|n| n.local == "cNvPr")
                    .filter_map(|n| crate::props::u32v(xml::attr(page, n, "id").as_deref()))
                    .max()
                    .unwrap_or(1);
                let sp = body_sp(id.saturating_add(1), &TextBody::plain(new), &mut out)?;
                return Ok(xml::splice(page, vec![(end.inner_end..end.inner_end, sp)]));
            }
        };
        let changed = retext(&old, new);
        let s = text::write_body("p:txBody", base, Some(&old), &changed, &mut out)?;
        Ok(xml::splice(page, vec![(range, s)]))
    })
}

/// `old` with its plain text changed to `new` in one replacement.
fn retext(old: &TextBody, new: &str) -> TextBody {
    let was = old.to_plain();
    let front: usize = was
        .chars()
        .zip(new.chars())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    let back: usize = was[front..]
        .chars()
        .rev()
        .zip(new[front..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    let locate = |mut at: usize| {
        for (i, p) in old.paragraphs.iter().enumerate() {
            if at <= p.text.len() {
                return (i, at);
            }
            at -= p.text.len() + 1;
        }
        (old.paragraphs.len() - 1, 0)
    };
    let (p0, a) = locate(front);
    let (p1, b) = locate(was.len() - back);
    let added = &new[front..new.len() - back];
    let (first, last) = (&old.paragraphs[p0], &old.paragraphs[p1]);
    // As the text before the change, else as what follows.
    let before = first.text.slice(0..a);
    let format = before.spans.last().or(first.text.spans.first());
    let format = format.map(|s| s.format.clone()).unwrap_or_default();
    let format = CharFormat {
        link: None,
        origin: format.origin.filter(|_| format.link.is_none()),
        ..format
    };
    let mut paras: Vec<SlidePara> = Vec::new();
    for (i, line) in added.split('\n').enumerate() {
        let mut p = SlidePara {
            text: if i == 0 {
                first.text.slice(0..a)
            } else {
                Default::default()
            },
            format: first.format.clone(),
            end: first.end.clone(),
        };
        let line: String = line.chars().filter(|c| *c != OBJECT).collect();
        p.text.push_str(&line, format.clone());
        paras.push(p);
    }
    if let Some(p) = paras.last_mut() {
        p.text.append(last.text.slice(b..last.text.len()));
        if paras.len() > 1 || p1 != p0 {
            // The paragraph that ends the change keeps its own mark.
            let p = paras.last_mut().expect("split gives a line");
            p.end = last.end.clone();
        }
    }
    let mut body = old.clone();
    body.paragraphs.splice(p0..=p1, paras);
    body
}

fn body_sp(id: u32, body: &TextBody, out: &mut TextOut) -> Result<String, Error> {
    Ok(format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="Notes Placeholder {}"/><p:cNvSpPr><a:spLocks noGrp="1"/></p:cNvSpPr><p:nvPr><p:ph type="body" idx="1"/></p:nvPr></p:nvSpPr><p:spPr/>{}</p:sp>"#,
        id - 1,
        text::write_body("p:txBody", None, None, body, out)?
    ))
}

/// A new notes page: the slide's picture and the text.
pub(crate) fn page(notes: &str) -> Result<String, Error> {
    let sp = with_ctx(|ctx| {
        let mut no_link = |_: &LinkTarget| None;
        let mut out = TextOut {
            ctx,
            link_id: &mut no_link,
        };
        body_sp(3, &TextBody::plain(notes), &mut out)
    })?;
    Ok(format!(
        r#"{HEAD}<p:notes {NS}><p:cSld><p:spTree>{TREE}<p:sp><p:nvSpPr><p:cNvPr id="2" name="Slide Image Placeholder 1"/><p:cNvSpPr><a:spLocks noGrp="1" noRot="1" noChangeAspect="1"/></p:cNvSpPr><p:nvPr><p:ph type="sldImg"/></p:nvPr></p:nvSpPr><p:spPr/></p:sp>{sp}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:notes>"#
    ))
}

/// A notes master for a portrait page of 7.5 by 10 inches, laid out as
/// PowerPoint's: the slide's picture above the text, page number below.
pub(crate) fn master(size: SlideSize) -> String {
    // The picture is 3,086,100 high, or 5,486,400 wide if that is smaller.
    let (w, h) = (size.width.max(1) as f64, size.height.max(1) as f64);
    let scale = (3_086_100.0 / h).min(5_486_400.0 / w);
    let (pw, ph) = ((w * scale).round() as i64, (h * scale).round() as i64);
    let px = (6_858_000 - pw) / 2;
    let styles: String = (0..9)
        .map(|i| {
            format!(
                r#"<a:lvl{}pPr marL="{}" algn="l" defTabSz="914400" rtl="0" eaLnBrk="1" latinLnBrk="0" hangingPunct="1"><a:defRPr sz="1200" kern="1200"><a:solidFill><a:schemeClr val="tx1"/></a:solidFill><a:latin typeface="+mn-lt"/><a:ea typeface="+mn-ea"/><a:cs typeface="+mn-cs"/></a:defRPr></a:lvl{0}pPr>"#,
                i + 1,
                457_200 * i,
            )
        })
        .collect();
    format!(
        r##"{HEAD}<p:notesMaster {NS}><p:cSld><p:bg><p:bgRef idx="1001"><a:schemeClr val="bg1"/></p:bgRef></p:bg><p:spTree>{TREE}<p:sp><p:nvSpPr><p:cNvPr id="2" name="Slide Image Placeholder 1"/><p:cNvSpPr><a:spLocks noGrp="1" noRot="1" noChangeAspect="1"/></p:cNvSpPr><p:nvPr><p:ph type="sldImg" idx="2"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="{px}" y="1143000"/><a:ext cx="{pw}" cy="{ph}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:noFill/><a:ln w="12700"><a:solidFill><a:prstClr val="black"/></a:solidFill></a:ln></p:spPr></p:sp><p:sp><p:nvSpPr><p:cNvPr id="3" name="Notes Placeholder 2"/><p:cNvSpPr><a:spLocks noGrp="1"/></p:cNvSpPr><p:nvPr><p:ph type="body" sz="quarter" idx="3"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="685800" y="4400550"/><a:ext cx="5486400" cy="3600450"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr vert="horz" lIns="91440" tIns="45720" rIns="91440" bIns="45720" rtlCol="0"/><a:lstStyle/><a:p><a:pPr lvl="0"/><a:r><a:rPr lang="en-US"/><a:t>Click to edit Master text styles</a:t></a:r></a:p></p:txBody></p:sp><p:sp><p:nvSpPr><p:cNvPr id="4" name="Slide Number Placeholder 3"/><p:cNvSpPr><a:spLocks noGrp="1"/></p:cNvSpPr><p:nvPr><p:ph type="sldNum" sz="quarter" idx="5"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="3884613" y="8685213"/><a:ext cx="2971800" cy="458787"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr vert="horz" lIns="91440" tIns="45720" rIns="91440" bIns="45720" rtlCol="0" anchor="b"/><a:lstStyle><a:lvl1pPr algn="r"><a:defRPr sz="1200"/></a:lvl1pPr></a:lstStyle><a:p><a:fld id="{{0C5E1B7A-2D34-4F68-8A9B-6E1F3C7D9A20}}" type="slidenum"><a:rPr lang="en-US"/><a:t>&#8249;#&#8250;</a:t></a:fld><a:endParaRPr lang="en-US"/></a:p></p:txBody></p:sp></p:spTree></p:cSld><p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/><p:notesStyle>{styles}</p:notesStyle></p:notesMaster>"##
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(old: &str, new: &str) -> Vec<String> {
        retext(&TextBody::plain(old), new)
            .paragraphs
            .iter()
            .map(|p| p.text.text.clone())
            .collect()
    }

    #[test]
    fn changing_plain_text() {
        for (old, new) in [
            ("", "one"),
            ("one\ntwo", "one\nनयाँ\ntwo"),
            ("one\ntwo\nthree", "three"),
            ("क्ष\nत्र", "क्षि\nत्र"),
            ("a\n\nb", "a\nb"),
            ("aaa", "aa"),
            ("one\ntwo", ""),
            ("same", "same"),
        ] {
            let want: Vec<&str> = new.split('\n').collect();
            assert_eq!(lines(old, new), want, "{old:?} to {new:?}");
        }
    }
}
