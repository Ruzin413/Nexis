//! Review comments. PowerPoint 365 keeps threads in `modernComment` parts;
//! older versions keep one flat list per slide, where a reply names its
//! parent. Both are read. Comments that did not change stay as they are in
//! the file; a change is written in the new form, for the whole file, as
//! PowerPoint does.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use ed_model::doc::Emu;
use ed_model::slides::*;
use ed_opc::{Package, Relationship, rels_part_name, resolve_target};

use crate::notes::with_ctx;
use crate::read::part_text;
use crate::text::{self, TextOut};
use crate::write::relative;
use crate::xml::{self, Node, Tree};
use crate::{Error, OrigSlide};

const P188: &str = "http://schemas.microsoft.com/office/powerpoint/2018/8/main";
const PC: &str = "http://schemas.microsoft.com/office/powerpoint/2013/main/command";
const DRAWING: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const REL: &str = "http://schemas.microsoft.com/office/2018/10/relationships/";
const COMMENTS_CT: &str = "application/vnd.ms-powerpoint.comments+xml";
const AUTHORS_CT: &str = "application/vnd.ms-powerpoint.authors+xml";
/// The extension by which a slide names its comments.
const SLIDE_EXT: &str = "{6950BFC3-D8DA-4A85-94F7-54DA5524770B}";
const HEAD: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
"#;
/// Old positions count 576 to the inch.
const OLD_UNIT: f64 = 914_400.0 / 576.0;

/// Whether a relationship leads to comments, of the old or the new form.
pub(crate) fn is_comments(rel_type: &str) -> bool {
    rel_type.ends_with("/comments")
}

fn is_old(rel_type: &str) -> bool {
    !rel_type.starts_with(REL)
}

fn guid(id: CommentId) -> String {
    let v = id.0;
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:04X}-{:012X}}}",
        v >> 96,
        v >> 80 & 0xFFFF,
        v >> 64 & 0xFFFF,
        v >> 48 & 0xFFFF,
        v & 0xFFFF_FFFF_FFFF
    )
}

fn read_guid(s: &str) -> Option<CommentId> {
    let hex: String = s.chars().filter(char::is_ascii_hexdigit).collect();
    let shape = hex.len() == 32
        && s.chars()
            .all(|c| c.is_ascii_hexdigit() || "{}-".contains(c));
    let v = shape.then(|| u128::from_str_radix(&hex, 16).ok())??;
    Some(CommentId(v))
}

/// `2026-12-22T12:09:35.531` in milliseconds since 1970.
fn read_time(s: &str) -> Option<i64> {
    let (date, time) = s.split_once('T')?;
    let mut d = date.splitn(3, '-');
    let mut t = time.trim_end_matches('Z').splitn(3, ':');
    let year: i32 = d.next()?.parse().ok()?;
    let two = |s: Option<&str>, max: u8| s?.parse::<u8>().ok().filter(|v| *v <= max);
    let (month, day) = (two(d.next(), 12)?, two(d.next(), 31)?);
    let (hour, minute) = (two(t.next(), 24)?, two(t.next(), 59)?);
    let (second, part) = t
        .next()
        .map_or(("0", ""), |s| s.split_once('.').unwrap_or((s, "")));
    let clock = Clock {
        year: (0..=9999).contains(&year).then_some(year)?,
        month: (month > 0).then_some(month)?,
        day: (day > 0).then_some(day)?,
        hour,
        minute,
        second: two(Some(second), 60)?,
    };
    let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
    let ms: i64 = format!("{digits:0<3}").get(..3)?.parse().ok()?;
    Some(clock.to_unix() * 1000 + ms)
}

fn write_time(ms: i64) -> String {
    let c = Clock::from_unix(ms.div_euclid(1000));
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}",
        c.year.clamp(0, 9999),
        c.month,
        c.day,
        c.hour,
        c.minute,
        c.second,
        ms.rem_euclid(1000)
    )
}

/// The people who wrote comments, by their id in the file: a GUID in the new
/// form, a number in the old.
#[derive(Default)]
pub(crate) struct Authors(HashMap<String, Arc<CommentAuthor>>);

impl Authors {
    fn get(&self, id: Option<String>) -> Arc<CommentAuthor> {
        id.and_then(|id| self.0.get(&id.to_ascii_uppercase()).cloned())
            .unwrap_or_default()
    }

    fn add(&mut self, text: &str, part: &str) -> Result<(), Error> {
        let tree = Tree::parse(text, 0..text.len(), part)?;
        for n in &tree.nodes {
            if !matches!(n.local.as_str(), "author" | "cmAuthor") {
                continue;
            }
            let a = xml::tag_attrs(n.tag(text), part)?;
            let get = |k: &str| xml::get(&a, k).unwrap_or_default().to_string();
            let author = CommentAuthor {
                name: get("name"),
                initials: get("initials"),
                user: get("userId"),
                provider: get("providerId"),
            };
            self.0
                .insert(get("id").to_ascii_uppercase(), Arc::new(author));
        }
        Ok(())
    }
}

/// The parts that list the authors: the relationship, its target.
fn author_parts(package: &Package, main: &str) -> Vec<(Relationship, String)> {
    let rels = package.relationships(Some(main)).unwrap_or_default();
    targets(package, main, rels, |t| {
        t.ends_with("/authors") || t.ends_with("/commentAuthors")
    })
}

fn targets(
    package: &Package,
    from: &str,
    rels: Vec<Relationship>,
    wanted: impl Fn(&str) -> bool,
) -> Vec<(Relationship, String)> {
    rels.into_iter()
        .filter(|r| !r.external && wanted(&r.rel_type))
        .filter_map(|r| {
            let t = resolve_target(Some(from), &r.target).ok()?;
            package.part(&t).is_some().then_some((r, t))
        })
        .collect()
}

fn comment_parts(package: &Package, slide: &str) -> Vec<(Relationship, String)> {
    let rels = package.relationships(Some(slide)).unwrap_or_default();
    targets(package, slide, rels, is_comments)
}

pub(crate) fn read_authors(package: &Package, main: &str) -> Authors {
    let mut authors = Authors::default();
    for (_, part) in author_parts(package, main) {
        // A damaged list leaves the comments without names.
        let _ = part_text(package, &part).and_then(|t| authors.add(t, &part));
    }
    authors
}

/// A comment of the new form and where it is in its part.
struct Found {
    comment: Comment,
    node: usize,
    replies: Vec<usize>,
}

fn body_text(text: &str, body: Option<&Node>) -> String {
    let Some(b) = body else {
        return String::new();
    };
    with_ctx(|c| text::read_body(b.text(text), c).to_plain())
}

/// Reads a part of the new form. `corner` is where the shape with an id in
/// the file is, for comments on shapes, which may have no place of their own.
fn read_new(
    text: &str,
    part: &str,
    authors: &Authors,
    corner: &dyn Fn(u32) -> Option<(Emu, Emu)>,
) -> Result<(Tree, Vec<Found>), Error> {
    let tree = Tree::parse(text, 0..text.len(), part)?;
    let mut seen = HashSet::new();
    let mut remark = |i: usize| {
        let n = &tree.nodes[i];
        let id = xml::attr(text, n, "id").as_deref().and_then(read_guid);
        // Ids that are missing or used twice get a place of their own.
        let mut id = id.unwrap_or(CommentId(i as u128));
        while !seen.insert(id) {
            id.0 = id.0.wrapping_add(1);
        }
        Remark {
            id,
            author: authors.get(xml::attr(text, n, "authorId")),
            created: xml::attr(text, n, "created")
                .and_then(|t| read_time(&t))
                .unwrap_or(0),
            text: body_text(text, tree.children(i).find(|c| c.local == "txBody")),
        }
    };
    let mut found = Vec::new();
    let Some(root) = tree.nodes.first() else {
        return Ok((tree, found));
    };
    let comments = root.children.iter().copied();
    let comments = comments.filter(|i| tree.nodes[*i].local == "cm");
    for i in comments.take(MAX_COMMENTS) {
        let first = remark(i);
        let kids = &tree.nodes[i].children;
        let of = |local: &str| kids.iter().copied().find(|c| tree.nodes[*c].local == local);
        let number = |n: &Node, k: &str| xml::attr(text, n, k)?.parse::<Emu>().ok();
        let own = of("pos").map(|p| &tree.nodes[p]);
        let own = own.and_then(|p| Some((number(p, "x")?, number(p, "y")?)));
        let shape = || {
            let of_shape = |n: &&Node| {
                matches!(
                    n.local.as_str(),
                    "spMk" | "picMk" | "grpSpMk" | "graphicFrameMk" | "cxnSpMk"
                )
            };
            let mark = tree.nodes.iter().find(|n| {
                n.start > tree.nodes[i].start && n.end < tree.nodes[i].end && of_shape(n)
            })?;
            corner(xml::attr(text, mark, "id")?.parse().ok()?)
        };
        let replies: Vec<usize> = of("replyLst")
            .map(|l| tree.nodes[l].children.clone())
            .unwrap_or_default()
            .into_iter()
            .filter(|r| tree.nodes[*r].local == "reply")
            .take(MAX_COMMENTS)
            .collect();
        let status = xml::attr(text, &tree.nodes[i], "status");
        found.push(Found {
            comment: Comment {
                first,
                at: own.or_else(shape).unwrap_or((0, 0)),
                resolved: status.is_some_and(|s| s != "active"),
                replies: replies.iter().map(|r| remark(*r)).collect(),
            },
            node: i,
            replies,
        });
    }
    Ok((tree, found))
}

/// Reads a part of the old form.
fn read_old(text: &str, part: &str, authors: &Authors) -> Result<Vec<Comment>, Error> {
    let tree = Tree::parse(text, 0..text.len(), part)?;
    // FNV-1a, so that no two slides have the same ids.
    let name = part.bytes().fold(0xCBF2_9CE4_8422_2325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01B3)
    });
    let name = u128::from(name);
    // By author and number within the author's comments.
    let mut at: HashMap<(String, String), usize> = HashMap::new();
    let mut out: Vec<Comment> = Vec::new();
    let Some(root) = tree.nodes.first() else {
        return Ok(out);
    };
    for &i in root.children.iter().take(MAX_COMMENTS) {
        let n = &tree.nodes[i];
        if n.local != "cm" {
            continue;
        }
        let get = |n: &Node, k: &str| xml::attr(text, n, k).unwrap_or_default();
        let inside = |local: &str| {
            let within = |x: &&Node| x.start > n.start && x.end < n.end && x.local == local;
            tree.nodes[i..]
                .iter()
                .take_while(|x| x.start < n.end)
                .find(within)
        };
        let key = (get(n, "authorId"), get(n, "idx"));
        let bias = inside("threadingInfo").and_then(|t| xml::attr(text, t, "timeZoneBias"));
        let bias: i64 = bias.and_then(|b| b.parse().ok()).unwrap_or(0);
        let created = read_time(&get(n, "dt")).unwrap_or(0);
        let words = match inside("text") {
            Some(t) => xml::text_in(text, t.inner(), part)?,
            None => String::new(),
        };
        let number = |k: &str| {
            let v = inside("pos").and_then(|p| xml::attr(text, p, k));
            let v: f64 = v.and_then(|v| v.parse::<i32>().ok()).map_or(0.0, f64::from);
            (v * OLD_UNIT).round() as Emu
        };
        let remark = Remark {
            // The same each time the file is opened.
            id: CommentId(name << 32 | i as u128),
            author: authors.get(Some(key.0.clone())),
            created: created + bias.clamp(-1440, 1440) * 60_000,
            text: words.replace("\r\n", "\n").replace('\r', "\n"),
        };
        let parent = inside("parentCm").map(|p| (get(p, "authorId"), get(p, "idx")));
        match parent.and_then(|p| at.get(&p).copied()) {
            Some(k) => {
                out[k].replies.push(remark);
                at.insert(key, k);
            }
            None => {
                at.insert(key, out.len());
                out.push(Comment {
                    first: remark,
                    at: (number("x"), number("y")),
                    resolved: false,
                    replies: Vec::new(),
                });
            }
        }
    }
    Ok(out)
}

/// The comments of a slide. What cannot be read is left out, and stays in
/// the file.
pub(crate) fn read(
    package: &Package,
    slide: &str,
    authors: &Authors,
    corner: &dyn Fn(u32) -> Option<(Emu, Emu)>,
) -> Vec<Comment> {
    let mut out = Vec::new();
    for (rel, part) in comment_parts(package, slide) {
        let Ok(text) = part_text(package, &part) else {
            continue;
        };
        if is_old(&rel.rel_type) {
            out.extend(read_old(text, &part, authors).unwrap_or_default());
        } else if let Ok((_, found)) = read_new(text, &part, authors, corner) {
            out.extend(found.into_iter().map(|f| f.comment));
        }
    }
    let clean = |s: &mut String| s.retain(slide_char);
    for r in out.iter_mut().flat_map(Comment::remarks_mut) {
        clean(&mut r.text);
        if [
            &r.author.name,
            &r.author.initials,
            &r.author.user,
            &r.author.provider,
        ]
        .iter()
        .any(|t| !t.chars().all(slide_char))
        {
            let a = Arc::make_mut(&mut r.author);
            for text in [&mut a.name, &mut a.initials, &mut a.user, &mut a.provider] {
                clean(text);
            }
        }
    }
    out
}

/// The ids of the authors in the new form, and the markup of the new ones.
struct AuthorIds {
    known: Vec<(String, Arc<CommentAuthor>)>,
    added: String,
}

impl AuthorIds {
    fn id(&mut self, a: &Arc<CommentAuthor>) -> String {
        // As PowerPoint names people without an account.
        fn or(s: &str, other: &str) -> String {
            if s.is_empty() { other } else { s }.to_string()
        }
        let name = or(&a.name, "Author");
        let a = CommentAuthor {
            initials: or(&a.initials, "A"),
            user: or(&a.user, &name),
            provider: or(&a.provider, "None"),
            name,
        };
        if let Some((id, _)) = self.known.iter().find(|(_, k)| **k == a) {
            return id.clone();
        }
        let id = guid(CommentId::random());
        self.added.push_str(&format!(
            r#"<p188:author xmlns:p188="{P188}" id="{id}" name="{}" initials="{}" userId="{}" providerId="{}"/>"#,
            xml::escape_attr(&a.name),
            xml::escape_attr(&a.initials),
            xml::escape_attr(&a.user),
            xml::escape_attr(&a.provider),
        ));
        self.known.push((id.clone(), Arc::new(a)));
        id
    }
}

fn body_xml(text: &str) -> Result<String, Error> {
    let text = if text.is_empty() { " " } else { text };
    with_ctx(|ctx| {
        let mut no_link = |_: &LinkTarget| None;
        let mut out = TextOut {
            ctx,
            link_id: &mut no_link,
        };
        text::write_body("p188:txBody", None, None, &TextBody::plain(text), &mut out)
    })
}

fn reply_xml(r: &Remark, ids: &mut AuthorIds) -> Result<String, Error> {
    Ok(format!(
        r#"<p188:reply xmlns:p188="{P188}" xmlns:a="{DRAWING}" id="{}" authorId="{}" created="{}">{}</p188:reply>"#,
        guid(r.id),
        ids.id(&r.author),
        write_time(r.created),
        body_xml(&r.text)?
    ))
}

fn replies_xml(replies: &[Remark], ids: &mut AuthorIds) -> Result<String, Error> {
    if replies.is_empty() {
        return Ok(String::new());
    }
    let all: Result<String, Error> = replies.iter().map(|r| reply_xml(r, ids)).collect();
    Ok(format!(
        r#"<p188:replyLst xmlns:p188="{P188}">{}</p188:replyLst>"#,
        all?
    ))
}

/// `place` is the slide's creation id and its number in the presentation.
fn comment_xml(c: &Comment, place: (u64, u32), ids: &mut AuthorIds) -> Result<String, Error> {
    let status = if c.resolved {
        r#" status="resolved""#
    } else {
        ""
    };
    let r = &c.first;
    Ok(format!(
        r#"<p188:cm xmlns:p188="{P188}" xmlns:a="{DRAWING}" id="{}" authorId="{}"{status} created="{}"><pc:sldMkLst xmlns:pc="{PC}"><pc:docMk/><pc:sldMk cId="{}" sldId="{}"/></pc:sldMkLst><p188:pos x="{}" y="{}"/>{}{}</p188:cm>"#,
        guid(r.id),
        ids.id(&r.author),
        write_time(r.created),
        place.0,
        place.1,
        c.at.0,
        c.at.1,
        replies_xml(&c.replies, ids)?,
        body_xml(&r.text)?
    ))
}

/// The part with the comments that changed since `text` was written changed;
/// the others stay as they are.
fn edit(
    text: &str,
    (tree, found): (&Tree, &[Found]),
    new: &[Comment],
    place: (u64, u32),
    ids: &mut AuthorIds,
) -> Result<String, Error> {
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    let retext = |i: usize, new: &str| -> Result<(Range<usize>, String), Error> {
        let n = &tree.nodes[i];
        let at = tree.children(i).find(|c| c.local == "txBody");
        let at = at.map_or(n.inner_end..n.inner_end, Node::range);
        // The new body names its own namespaces.
        let body = body_xml(new)?;
        let named = format!(r#"<p188:txBody xmlns:p188="{P188}" xmlns:a="{DRAWING}""#);
        Ok((at, body.replacen("<p188:txBody", &named, 1)))
    };
    for f in found {
        let old = &f.comment;
        let n = &tree.nodes[f.node];
        let Some(c) = new.iter().find(|c| c.id() == old.id()) else {
            edits.push((n.range(), String::new()));
            continue;
        };
        if c == old {
            continue;
        }
        if c.resolved != old.resolved {
            let status = c.resolved.then(|| "resolved".to_string());
            let tag = xml::set_attrs(n.tag(text), &[("status".into(), status)], "")?;
            edits.push((n.start..n.tag_end, tag));
        }
        if c.at != old.at
            && let Some(p) = tree.children(f.node).find(|c| c.local == "pos")
        {
            let pos = [("x", c.at.0), ("y", c.at.1)].map(|(k, v)| (k.into(), Some(v.to_string())));
            edits.push((p.start..p.tag_end, xml::set_attrs(p.tag(text), &pos, "")?));
        }
        if c.first.text != old.first.text {
            edits.push(retext(f.node, &c.first.text)?);
        }
        if c.replies == old.replies {
            continue;
        }
        let list = tree.children(f.node).find(|c| c.local == "replyLst");
        let list = match list {
            Some(l)
                if c.replies
                    .iter()
                    .any(|r| old.replies.iter().any(|o| o.id == r.id)) =>
            {
                l
            }
            _ => {
                // Before the text, or in the place of the old list.
                let body = tree.children(f.node).find(|c| c.local == "txBody");
                let before = body.map_or(n.inner_end, |b| b.start);
                let at = list.map_or(before..before, Node::range);
                edits.push((at, replies_xml(&c.replies, ids)?));
                continue;
            }
        };
        for (o, i) in old.replies.iter().zip(&f.replies) {
            match c.replies.iter().find(|r| r.id == o.id) {
                None => edits.push((tree.nodes[*i].range(), String::new())),
                Some(r) if r.text != o.text => edits.push(retext(*i, &r.text)?),
                Some(_) => {}
            }
        }
        let added: Result<String, Error> = c
            .replies
            .iter()
            .filter(|r| !old.replies.iter().any(|o| o.id == r.id))
            .map(|r| reply_xml(r, ids))
            .collect();
        edits.push((list.inner_end..list.inner_end, added?));
    }
    let mut added = String::new();
    for c in new {
        if !found.iter().any(|f| f.comment.id() == c.id()) {
            added.push_str(&comment_xml(c, place, ids)?);
        }
    }
    let root = &tree.nodes[0];
    if root.tag(text).ends_with("/>") {
        let tag = xml::open_tag(root.tag(text));
        let end = format!("</{}>", xml::tag_name(root.tag(text)));
        return Ok(xml::splice(
            text,
            vec![(root.range(), format!("{tag}{added}{end}"))],
        ));
    }
    edits.push((root.inner_end..root.inner_end, added));
    Ok(xml::splice(text, edits))
}

/// The number a slide got when it was made, which comments name it by.
fn creation_id(slide: &str) -> u64 {
    let id = || {
        let tree = Tree::parse(slide, 0..slide.len(), "").ok()?;
        let of = |i: usize, local: &str| {
            let kids = tree.nodes[i].children.iter().copied();
            kids.clone().find(|c| tree.nodes[*c].local == local)
        };
        let exts = of(of(0, "cSld")?, "extLst")?;
        let mut exts = tree.nodes[exts].children.iter();
        let id = exts.find_map(|e| of(*e, "creationId"))?;
        xml::attr(slide, &tree.nodes[id], "val")?.parse().ok()
    };
    id().unwrap_or(0)
}

/// The slide's markup naming the relationship to its comments, or none.
fn with_rel(slide: &str, part: &str, rel: Option<&str>) -> Result<String, Error> {
    let root = xml::root(slide, part)?;
    let children = xml::children(slide, &root, part)?;
    let list = children.iter().find(|c| c.local == "extLst");
    let exts = match list {
        Some(l) => xml::children(slide, l, part)?,
        None => Vec::new(),
    };
    let old = exts
        .iter()
        .find(|e| xml::attr(slide, e, "uri").as_deref() == Some(SLIDE_EXT));
    let r = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let p = "http://schemas.openxmlformats.org/presentationml/2006/main";
    let ext = rel.map(|id| {
        format!(
            r#"<p:ext xmlns:p="{p}" uri="{SLIDE_EXT}"><p188:commentRel xmlns:p188="{P188}" xmlns:r="{r}" r:id="{id}"/></p:ext>"#
        )
    });
    let edit = match (ext, old, list) {
        (None, None, _) => return Ok(slide.to_string()),
        (None, Some(_), Some(l)) if exts.len() == 1 => (l.range(), String::new()),
        (None, Some(o), _) => (o.range(), String::new()),
        (Some(e), Some(o), _) => (o.range(), e),
        (Some(e), None, Some(l)) if l.inner_end > l.tag_end => (l.inner_end..l.inner_end, e),
        (Some(e), None, Some(l)) => (
            l.range(),
            format!(r#"<p:extLst xmlns:p="{p}">{e}</p:extLst>"#),
        ),
        (Some(e), None, None) => (
            root.inner_end..root.inner_end,
            format!(r#"<p:extLst xmlns:p="{p}">{e}</p:extLst>"#),
        ),
    };
    Ok(xml::splice(slide, vec![edit]))
}

/// A slide as it is written.
pub(crate) struct Written<'a> {
    pub part: &'a str,
    /// Its number in the presentation.
    pub number: u32,
    pub slide: &'a Slide,
    /// The slide as read, `None` for a new one.
    pub before: Option<&'a Slide>,
}

fn remove(package: &mut Package, from: &str, rel: &str, part: &str) -> Result<(), Error> {
    package.remove_relationship(Some(from), rel)?;
    package.remove_part(part);
    package.remove_part(&rels_part_name(Some(part)));
    Ok(())
}

fn relate(package: &mut Package, from: &str, to: &str, kind: &str) -> Result<String, Error> {
    let id = package.unused_relationship_id(Some(from))?;
    package.add_relationship(
        Some(from),
        Relationship {
            id: id.clone(),
            rel_type: format!("{REL}{kind}"),
            target: relative(from, to),
            external: false,
        },
    )?;
    Ok(id)
}

/// Writes the comments that changed. The slides' own parts are written.
pub(crate) fn write(
    package: &mut Package,
    main: &str,
    slides: &[Written<'_>],
) -> Result<(), Error> {
    let changed = |s: &Written| match s.before {
        Some(b) => b.comments != s.slide.comments,
        None => true,
    };
    let touched: Vec<&Written> = slides.iter().filter(|s| changed(s)).collect();
    if touched.is_empty() {
        return Ok(());
    }
    let old_authors: Vec<_> = author_parts(package, main)
        .into_iter()
        .filter(|(r, _)| is_old(&r.rel_type))
        .collect();
    // New slides without comments change nothing for the others.
    let converts = !old_authors.is_empty()
        && touched
            .iter()
            .any(|s| s.before.is_some() || !s.slide.comments.is_empty());
    let known = read_authors(package, main);
    let new_authors = author_parts(package, main)
        .into_iter()
        .find(|(r, _)| !is_old(&r.rel_type));
    let mut ids = AuthorIds {
        known: match &new_authors {
            Some((_, part)) => {
                let mut a = Authors::default();
                let _ = part_text(package, part).and_then(|t| a.add(t, part));
                a.0.into_iter().collect()
            }
            None => Vec::new(),
        },
        added: String::new(),
    };
    for s in slides {
        let parts = comment_parts(package, s.part);
        let old_form = parts.iter().any(|(r, _)| is_old(&r.rel_type));
        if !(changed(s) || converts && old_form) {
            continue;
        }
        let new = &s.slide.comments;
        for (r, part) in &parts {
            if is_old(&r.rel_type) || new.is_empty() {
                remove(package, s.part, &r.id, part)?;
            }
        }
        let markup = part_text(package, s.part)?.to_string();
        let now = parts.iter().find(|(r, _)| !is_old(&r.rel_type));
        let rel = if new.is_empty() {
            None
        } else {
            let place = (creation_id(&markup), s.number);
            let old = now.and_then(|(_, part)| {
                let text = part_text(package, part).ok()?;
                let read = read_new(text, part, &known, &|_| None).ok()?;
                (!read.0.nodes.is_empty()).then_some((text, read))
            });
            let text = match &old {
                Some((text, (tree, found))) => {
                    // Places are compared with what was read, not with what a
                    // comment on a shape is shown at.
                    let mut found_at = Vec::new();
                    for f in found {
                        let shown = s.before.and_then(|b| b.comment(f.comment.id()));
                        found_at.push(Found {
                            comment: shown.unwrap_or(&f.comment).clone(),
                            node: f.node,
                            replies: f.replies.clone(),
                        });
                    }
                    edit(text, (tree, &found_at), new, place, &mut ids)?
                }
                None => {
                    let all: Result<String, Error> = new
                        .iter()
                        .map(|c| comment_xml(c, place, &mut ids))
                        .collect();
                    format!(
                        r#"{HEAD}<p188:cmLst xmlns:a="{DRAWING}" xmlns:p188="{P188}">{}</p188:cmLst>"#,
                        all?
                    )
                }
            };
            Some(match now {
                Some((r, part)) => {
                    package.set_part(part, COMMENTS_CT, text)?;
                    r.id.clone()
                }
                None => {
                    let name = |n: usize| {
                        let more = if n == 0 {
                            String::new()
                        } else {
                            format!("_{n}")
                        };
                        format!(
                            "/ppt/comments/modernComment_{:X}_{:X}{more}.xml",
                            place.1, place.0
                        )
                    };
                    let mut names = (0..).map(name);
                    let part = names
                        .find(|n| package.part(n).is_none())
                        .expect("names do not end");
                    package.set_part(&part, COMMENTS_CT, text)?;
                    relate(package, s.part, &part, "comments")?
                }
            })
        };
        let named = with_rel(&markup, s.part, rel.as_deref())?;
        if named != markup {
            package.set_part(s.part, crate::write::SLIDE_CT, named)?;
        }
    }
    if converts {
        for (r, part) in &old_authors {
            remove(package, main, &r.id, part)?;
        }
    }
    write_authors(package, main, new_authors.map(|(_, p)| p), ids)
}

fn write_authors(
    package: &mut Package,
    main: &str,
    part: Option<String>,
    ids: AuthorIds,
) -> Result<(), Error> {
    if ids.added.is_empty() {
        return Ok(());
    }
    let new = format!(
        r#"{HEAD}<p188:authorLst xmlns:p188="{P188}">{}</p188:authorLst>"#,
        ids.added
    );
    match part {
        Some(part) => {
            // A damaged list must not keep the file from being saved.
            let old = part_text(package, &part).and_then(|t| Ok((t, xml::root(t, &part)?)));
            let edited = match old {
                Ok((text, root)) if root.inner_end > root.tag_end => {
                    xml::splice(text, vec![(root.inner_end..root.inner_end, ids.added)])
                }
                _ => new,
            };
            package.set_part(&part, AUTHORS_CT, edited)?;
        }
        None => {
            let names = (0..).map(|n| match n {
                0 => "/ppt/authors.xml".to_string(),
                n => format!("/ppt/authors{n}.xml"),
            });
            let mut names = names;
            let part = names
                .find(|n| package.part(n).is_none())
                .expect("names do not end");
            package.set_part(&part, AUTHORS_CT, new)?;
            relate(package, main, &part, "authors")?;
        }
    }
    Ok(())
}

/// The markup of a shape with this alternative text.
pub(crate) fn set_description(shape: String, text: &str) -> Result<String, Error> {
    set_own(shape, "descr", (!text.is_empty()).then(|| text.to_string()))
}

/// The markup of a shape with an attribute of its name, or without it.
pub(crate) fn set_own(shape: String, key: &str, to: Option<String>) -> Result<String, Error> {
    let tree = Tree::parse(&shape, 0..shape.len(), "")?;
    let Some(n) = tree.nodes.iter().find(|n| n.local == "cNvPr") else {
        return Ok(shape);
    };
    if xml::attr(&shape, n, key) == to {
        return Ok(shape);
    }
    let tag = xml::set_attrs(n.tag(&shape), &[(key.into(), to)], "")?;
    Ok(xml::splice(&shape, vec![(n.start..n.tag_end, tag)]))
}

/// Reads the comments of every slide into the presentation.
pub(crate) fn read_all(
    package: &Package,
    main: &str,
    pres: &mut Presentation,
    slides: &[OrigSlide],
) {
    let authors = read_authors(package, main);
    for s in slides {
        if comment_parts(package, &s.part).is_empty() {
            continue;
        }
        let corner = |file_id: u32| {
            let shape =
                pres.slide(s.id)?.shapes.iter().find(|x| {
                    x.origin.as_deref().and_then(crate::shapes::file_id) == Some(file_id)
                })?;
            let t = pres.shape_transform(s.id, shape.id)?;
            Some((t.x + t.width, t.y))
        };
        let comments = read(package, &s.part, &authors, &corner);
        let op = ed_model::slide_ops::SlideOp::SetComments {
            slide: s.id,
            comments,
        };
        // Every character that is refused was left out.
        let _ = ed_model::history::Document::apply(pres, &op);
    }
}

#[cfg(test)]
#[path = "comments_tests.rs"]
mod tests;
