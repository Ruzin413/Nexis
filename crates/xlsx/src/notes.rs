//! Comments on cells: the comments part, the shapes Excel shows them in
//! (VML), and the threads newer versions keep beside them.

use std::collections::BTreeMap;

use ed_model::sheet::{CellRef, Comment};
use ed_opc::Package;

use crate::links::{self, Links};
use crate::refs;
use crate::workbook::RELS_NS;
use crate::xml::{self, Node, escape_text};
use crate::{Error, replace};

const COMMENTS_CT: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.comments+xml";
const VML_CT: &str = "application/vnd.openxmlformats-officedocument.vmlDrawing";

const EMPTY: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n",
    "<comments xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">",
    "<authors></authors><commentList></commentList></comments>"
);

struct Note {
    at: CellRef,
    comment: Comment,
    /// Its element in the comments part.
    xml: String,
    author_id: usize,
}

struct Notes {
    link: String,
    part: String,
    authors: Vec<String>,
    list: Vec<Note>,
}

/// The comments of a sheet.
pub(crate) fn read(package: &Package, sheet: &str) -> Result<BTreeMap<CellRef, Comment>, Error> {
    let notes = read_notes(package, sheet)?;
    let list = notes.map(|n| n.list).unwrap_or_default();
    Ok(list.into_iter().map(|n| (n.at, n.comment)).collect())
}

fn text_of(package: &Package, part: &str) -> Result<Option<String>, Error> {
    match package.part(part) {
        Some(bytes) => Ok(Some(xml::utf8(bytes, part)?.to_owned())),
        None => Ok(None),
    }
}

fn read_notes(package: &Package, sheet: &str) -> Result<Option<Notes>, Error> {
    let Some((link, part)) = links::linked(package, sheet, "/comments")? else {
        return Ok(None);
    };
    let Some(text) = text_of(package, &part)? else {
        return Ok(None);
    };
    let mut threads = read_threads(package, sheet)?;
    let mut notes = Notes {
        link,
        part,
        authors: Vec::new(),
        list: Vec::new(),
    };
    let part = notes.part.clone();
    let root = xml::root(&text, &part)?;
    for section in xml::children(&text, &root, &part)? {
        for n in xml::children(&text, &section, &part)? {
            match (section.local.as_str(), n.local.as_str()) {
                ("authors", "author") => {
                    let name = xml::element_text(&text, &n, &part)?;
                    notes.authors.push(xml::decode_xstring(&name));
                }
                ("commentList", "comment") => {
                    let attrs = xml::tag_attrs(n.tag(&text), &part)?;
                    let at = xml::get(&attrs, "ref").and_then(|r| refs::parse_cell(r.trim()));
                    let Some(at) = at else { continue };
                    let id = xml::get(&attrs, "authorId").and_then(|v| v.trim().parse().ok());
                    let author_id: usize = id.unwrap_or(0);
                    let comment = threads.remove(&at).map_or_else(
                        || {
                            Ok::<_, Error>(Comment {
                                author: notes.authors.get(author_id).cloned().unwrap_or_default(),
                                text: rich_text(&text, &n, &part)?,
                            })
                        },
                        Ok,
                    )?;
                    if notes.list.iter().any(|o| o.at == at) {
                        continue;
                    }
                    notes.list.push(Note {
                        at,
                        comment,
                        xml: text[n.range()].to_owned(),
                        author_id,
                    });
                }
                _ => {}
            }
        }
    }
    Ok(Some(notes))
}

/// The text of a comment without its formatting.
fn rich_text(text: &str, node: &Node, part: &str) -> Result<String, Error> {
    let mut out = String::new();
    for t in xml::children(text, node, part)? {
        if t.local != "text" {
            continue;
        }
        for r in xml::children(text, &t, part)? {
            match r.local.as_str() {
                "t" => out += &xml::element_text(text, &r, part)?,
                "r" => {
                    for t in xml::children(text, &r, part)? {
                        if t.local == "t" {
                            out += &xml::element_text(text, &t, part)?;
                        }
                    }
                }
                _ => {}
            }
        }
    }
    Ok(xml::decode_xstring(&out).replace("\r\n", "\n"))
}

/// Threads by cell, each as one comment with the answers below.
fn read_threads(package: &Package, sheet: &str) -> Result<BTreeMap<CellRef, Comment>, Error> {
    let mut out: BTreeMap<CellRef, Comment> = BTreeMap::new();
    let Some((_, part)) = links::linked(package, sheet, "/threadedComment")? else {
        return Ok(out);
    };
    let Some(text) = text_of(package, &part)? else {
        return Ok(out);
    };
    let people = people(package)?;
    let root = xml::root(&text, &part)?;
    for n in xml::children(&text, &root, &part)? {
        let attrs = xml::tag_attrs(n.tag(&text), &part)?;
        let at = xml::get(&attrs, "ref").and_then(|r| refs::parse_cell(r.trim()));
        let Some(at) = at else { continue };
        let mut words = String::new();
        for t in xml::children(&text, &n, &part)? {
            if t.local == "text" {
                words = xml::element_text(&text, &t, &part)?;
            }
        }
        let person = xml::get(&attrs, "personId").and_then(|id| people.get(id));
        let author = person.cloned().unwrap_or_default();
        match out.get_mut(&at) {
            Some(first) => first.text += &format!("\n\n{author}: {words}"),
            None => {
                let text = words;
                out.insert(at, Comment { author, text });
            }
        }
    }
    Ok(out)
}

/// Names of the people who wrote threads, by id.
fn people(package: &Package) -> Result<BTreeMap<String, String>, Error> {
    let mut out = BTreeMap::new();
    let parts = package.part_names().into_iter();
    let parts = parts.filter(|n| {
        package
            .content_type(n)
            .is_some_and(|t| t == "application/vnd.ms-excel.person+xml")
    });
    for name in parts.map(str::to_owned).collect::<Vec<_>>() {
        let Some(text) = text_of(package, &name)? else {
            continue;
        };
        let root = xml::root(&text, &name)?;
        for n in xml::children(&text, &root, &name)? {
            let attrs = xml::tag_attrs(n.tag(&text), &name)?;
            if let (Some(id), Some(who)) = (xml::get(&attrs, "id"), xml::get(&attrs, "displayName"))
            {
                out.insert(id.to_owned(), who.to_owned());
            }
        }
    }
    Ok(out)
}

/// Brings the comments of a sheet to what `model` says. `block` numbers the
/// shapes of a new VML part.
pub(crate) fn write(
    package: &mut Package,
    sheet: &str,
    model: &BTreeMap<CellRef, Comment>,
    block: usize,
    links: &mut Links,
) -> Result<(), Error> {
    let old = read_notes(package, sheet)?;
    let list = old.as_ref().map_or(&[][..], |n| &n.list);
    let same =
        list.len() == model.len() && list.iter().all(|n| model.get(&n.at) == Some(&n.comment));
    if same {
        return Ok(());
    }
    // Which comment of the file each one was: the one in its place, or else
    // one that moved.
    let mut used = vec![false; list.len()];
    let mut from: BTreeMap<CellRef, usize> = BTreeMap::new();
    for in_place in [true, false] {
        for (at, c) in model {
            if from.contains_key(at) {
                continue;
            }
            let fits = |i: &usize| {
                let n: &Note = &list[*i];
                !used[*i] && n.comment == *c && (!in_place || n.at == *at)
            };
            if let Some(i) = (0..list.len()).find(fits) {
                used[i] = true;
                from.insert(*at, i);
            }
        }
    }
    write_comments(package, sheet, model, old.as_ref(), &from)?;
    write_shapes(package, sheet, model, list, &from, block, links)?;
    write_threads(package, sheet, list, &from)
}

fn write_comments(
    package: &mut Package,
    sheet: &str,
    model: &BTreeMap<CellRef, Comment>,
    old: Option<&Notes>,
    from: &BTreeMap<CellRef, usize>,
) -> Result<(), Error> {
    if model.is_empty() {
        if let Some(old) = old {
            links::unlink(package, sheet, std::slice::from_ref(&old.link))?;
        }
        return Ok(());
    }
    let part = old.map_or_else(
        || links::free_name(package, "/xl/comments", ".xml"),
        |n| n.part.clone(),
    );
    let text = text_of(package, &part)?.unwrap_or_else(|| EMPTY.to_owned());
    let root = xml::root(&text, &part)?;
    let p = root.prefix.clone();
    let mut authors = old.map_or(Vec::new(), |n| n.authors.clone());
    let mut body = String::new();
    for (at, c) in model {
        let name = refs::cell_name(*at);
        if let Some(note) = from.get(at).and_then(|i| old?.list.get(*i)) {
            let node = xml::root(&note.xml, &part)?;
            let set = [("ref", Some(name.as_str()))];
            body += &xml::set_attrs(node.tag(&note.xml), &set, &part)?;
            body += &note.xml[node.tag_end..];
            continue;
        }
        // An edited comment keeps its author.
        let here = old.and_then(|n| n.list.iter().find(|n| n.at == *at));
        let same_author = here.filter(|n| authors.get(n.author_id) == Some(&c.author));
        let id = same_author
            .map(|n| n.author_id)
            .or_else(|| authors.iter().position(|a| *a == c.author));
        let id = id.unwrap_or_else(|| {
            authors.push(c.author.clone());
            authors.len() - 1
        });
        body += &format!(
            "<{p}comment ref=\"{name}\" authorId=\"{id}\"><{p}text><{p}r><{p}rPr><{p}sz val=\"9\"/><{p}color indexed=\"81\"/><{p}rFont val=\"Tahoma\"/><{p}family val=\"2\"/></{p}rPr>{}</{p}r></{p}text></{p}comment>",
            xml::t_element(&p, &c.text)
        );
    }
    let mut names = String::new();
    for a in &authors {
        let a = escape_text(&xml::encode_xstring(a));
        names += &format!("<{p}author>{a}</{p}author>");
    }
    let mut edits = Vec::new();
    for s in xml::children(&text, &root, &part)? {
        let new = match s.local.as_str() {
            "authors" => &names,
            "commentList" => &body,
            _ => continue,
        };
        let tag = xml::open_tag(s.tag(&text));
        edits.push((s.range(), format!("{tag}{new}</{p}{}>", s.local)));
    }
    let new = xml::splice(&text, edits);
    if old.is_some() {
        return replace(package, &part, COMMENTS_CT, new);
    }
    package.set_part(&part, COMMENTS_CT, new)?;
    links::link(package, sheet, &part, "comments")?;
    Ok(())
}

/// The shapes in a VML part. It is not always well-formed XML, so they are
/// found as text: where each one is, and the cell of a comment's shape.
fn shapes(text: &str) -> Vec<(std::ops::Range<usize>, Option<CellRef>)> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(start) = text[at..].find("<v:shape ").map(|i| at + i) {
        let Some(end) = text[start..].find("</v:shape>") else {
            break;
        };
        let end = start + end + "</v:shape>".len();
        let shape = &text[start..end];
        let number = |tag: &str| -> Option<u32> {
            let (_, rest) = shape.split_once(&format!("<x:{tag}>"))?;
            rest.split_once('<')?.0.trim().parse().ok()
        };
        let note = shape.contains("ObjectType=\"Note\"");
        let cell = || {
            Some(CellRef {
                row: number("Row")?,
                col: number("Column")?,
            })
        };
        out.push((start..end, note.then(cell).flatten()));
        at = end;
    }
    out
}

/// The text between `<tag>` and `</tag>` replaced.
fn set_text(shape: &str, tag: &str, new: &str) -> String {
    let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
    let start = shape.find(&open).map(|i| i + open.len());
    let end = start.and_then(|s| Some(s + shape[s..].find(&close)?));
    match (start, end) {
        (Some(s), Some(e)) => format!("{}{new}{}", &shape[..s], &shape[e..]),
        _ => shape.to_owned(),
    }
}

/// A shape for a comment on another cell than before.
fn moved_shape(shape: &str, from: CellRef, to: CellRef) -> String {
    let anchor = shape.split_once("<x:Anchor>").and_then(|(_, rest)| {
        let list = rest.split_once('<')?.0;
        let mut v: Vec<i64> = Vec::new();
        for n in list.split(',') {
            v.push(n.trim().parse().ok()?);
        }
        let dc = i64::from(to.col) - i64::from(from.col);
        let dr = i64::from(to.row) - i64::from(from.row);
        for (i, by) in [(0, dc), (2, dr), (4, dc), (6, dr)] {
            *v.get_mut(i)? = (v.get(i)?.saturating_add(by)).max(0);
        }
        let v: Vec<String> = v.iter().map(i64::to_string).collect();
        Some(v.join(", "))
    });
    let mut out = set_text(shape, "x:Row", &to.row.to_string());
    out = set_text(&out, "x:Column", &to.col.to_string());
    match anchor {
        Some(a) => set_text(&out, "x:Anchor", &a),
        None => out,
    }
}

fn new_shape(id: usize, at: CellRef, text: &str) -> String {
    let top = at.row.saturating_sub(1);
    // Room for the text, so that it can be read in Excel.
    let lines: usize = text.lines().map(|l| 1 + l.chars().count() / 26).sum();
    let bottom = top + 4 + (lines.saturating_sub(5) as u32).min(40);
    format!(
        "<v:shape id=\"_x0000_s{id}\" type=\"#_x0000_t202\" style='position:absolute;margin-left:60pt;margin-top:1.5pt;width:108pt;height:60pt;z-index:1;visibility:hidden' fillcolor=\"#ffffe1\" o:insetmode=\"auto\"><v:fill color2=\"#ffffe1\"/><v:shadow on=\"t\" color=\"black\" obscured=\"t\"/><v:path o:connecttype=\"none\"/><v:textbox style='mso-direction-alt:auto'><div style='text-align:left'></div></v:textbox><x:ClientData ObjectType=\"Note\"><x:MoveWithCells/><x:SizeWithCells/><x:Anchor>{}, 15, {top}, 10, {}, 15, {bottom}, 4</x:Anchor><x:AutoFill>False</x:AutoFill><x:Row>{}</x:Row><x:Column>{}</x:Column></x:ClientData></v:shape>",
        at.col + 1,
        at.col + 3,
        at.row,
        at.col
    )
}

fn write_shapes(
    package: &mut Package,
    sheet: &str,
    model: &BTreeMap<CellRef, Comment>,
    list: &[Note],
    from: &BTreeMap<CellRef, usize>,
    block: usize,
    links: &mut Links,
) -> Result<(), Error> {
    // A sheet can also have a VML part for its page header.
    let id = legacy_link(package, sheet)?;
    let part = match &id {
        Some(id) => links::by_id(package, sheet, id)?,
        None => None,
    };
    let blank = format!(
        "<xml xmlns:v=\"urn:schemas-microsoft-com:vml\" xmlns:o=\"urn:schemas-microsoft-com:office:office\" xmlns:x=\"urn:schemas-microsoft-com:office:excel\"><o:shapelayout v:ext=\"edit\"><o:idmap v:ext=\"edit\" data=\"{block}\"/></o:shapelayout><v:shapetype id=\"_x0000_t202\" coordsize=\"21600,21600\" o:spt=\"202\" path=\"m,l,21600r21600,l21600,xe\"><v:stroke joinstyle=\"miter\"/><v:path gradientshapeok=\"t\" o:connecttype=\"rect\"/></v:shapetype></xml>"
    );
    let text = match &part {
        Some(p) => package
            .part(p)
            .map(|b| String::from_utf8_lossy(b).into_owned()),
        None => None,
    };
    let text = text.unwrap_or(blank);
    let old = shapes(&text);
    let ids = text.split("id=\"_x0000_s").skip(1);
    let ids = ids.filter_map(|t| t.split_once('"')?.0.parse::<usize>().ok());
    let mut next = ids.max().unwrap_or(block * 1024) + 1;
    let mut new = String::new();
    for (at, c) in model {
        let was = from.get(at).map(|i| list[*i].at);
        let shape = was.and_then(|w| Some((w, old.iter().find(|(_, cell)| *cell == Some(w))?)));
        match shape {
            Some((w, (range, _))) => new += &moved_shape(&text[range.clone()], w, *at),
            None => {
                new += &new_shape(next, *at, &c.text);
                next += 1;
            }
        }
    }
    let mut edits: Vec<_> = old
        .iter()
        .filter(|(_, cell)| cell.is_some())
        .map(|(range, _)| (range.clone(), String::new()))
        .collect();
    let end = text.rfind("</xml>").unwrap_or(text.len());
    edits.push((end..end, new));
    let others = old.iter().any(|(_, cell)| cell.is_none());
    if model.is_empty() && !others {
        if let Some(id) = id {
            links::unlink(package, sheet, &[id])?;
            links.push(("legacyDrawing", String::new()));
        }
        return Ok(());
    }
    let new = xml::splice(&text, edits);
    if let Some(part) = part {
        return replace(package, &part, VML_CT, new);
    }
    let part = links::free_name(package, "/xl/drawings/vmlDrawing", ".vml");
    package.set_part(&part, VML_CT, new)?;
    let id = links::link(package, sheet, &part, "vmlDrawing")?;
    links.push((
        "legacyDrawing",
        format!("legacyDrawing xmlns:r=\"{RELS_NS}\" r:id=\"{id}\""),
    ));
    Ok(())
}

/// The id in the sheet's `<legacyDrawing>`.
fn legacy_link(package: &Package, sheet: &str) -> Result<Option<String>, Error> {
    let Some(text) = text_of(package, sheet)? else {
        return Ok(None);
    };
    // After the cells, which can be long.
    let tail = text.rfind("sheetData").map_or(&text[..], |i| &text[i..]);
    let Some(start) = tail.find("legacyDrawing ") else {
        return Ok(None);
    };
    let tag = tail[start..].split('>').next().unwrap_or("");
    let id = tag
        .split_once(":id=\"")
        .and_then(|(_, r)| r.split_once('"'));
    Ok(id.map(|(id, _)| id.to_owned()))
}

/// Threads follow their comments; those of a comment that was edited or
/// deleted go, and what is left is a plain comment.
fn write_threads(
    package: &mut Package,
    sheet: &str,
    list: &[Note],
    from: &BTreeMap<CellRef, usize>,
) -> Result<(), Error> {
    let Some((id, part)) = links::linked(package, sheet, "/threadedComment")? else {
        return Ok(());
    };
    let Some(text) = text_of(package, &part)? else {
        return Ok(());
    };
    let now = |at: CellRef| {
        let (to, _) = from.iter().find(|(_, i)| list[**i].at == at)?;
        Some(*to)
    };
    let root = xml::root(&text, &part)?;
    let mut edits = Vec::new();
    let nodes = xml::children(&text, &root, &part)?;
    let mut left = nodes.len();
    for n in &nodes {
        let attrs = xml::tag_attrs(n.tag(&text), &part)?;
        let at = xml::get(&attrs, "ref").and_then(|r| refs::parse_cell(r.trim()));
        match at.and_then(now) {
            Some(to) => {
                let set = [("ref", Some(refs::cell_name(to)))];
                let set = set.each_ref().map(|(k, v)| (*k, v.as_deref()));
                let tag = xml::set_attrs(n.tag(&text), &set, &part)?;
                edits.push((n.start..n.tag_end, tag));
            }
            None => {
                left -= 1;
                edits.push((n.range(), String::new()));
            }
        }
    }
    if left == 0 {
        return links::unlink(package, sheet, &[id]);
    }
    replace(package, &part, "application/xml", xml::splice(&text, edits))
}
