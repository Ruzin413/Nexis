//! Comments with replies: the part with what was written, by whom and when,
//! and the list of the people. Older programs show the plain comment that
//! stands beside each of them.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::sync::Arc;

use ed_model::sheet::{CellRef, Comment, Thread};
use ed_model::slides::{Clock, CommentAuthor, CommentId, Remark};
use ed_opc::{Package, resolve_target};

use crate::links;
use crate::notes::text_of;
use crate::refs;
use crate::xml::{self, escape_attr, escape_text};
use crate::{Error, replace};

const PART_CT: &str = "application/vnd.ms-excel.threadedcomments+xml";
const PART_REL: &str = "http://schemas.microsoft.com/office/2017/10/relationships/threadedComment";
const PEOPLE_CT: &str = "application/vnd.ms-excel.person+xml";
const PEOPLE_REL: &str = "http://schemas.microsoft.com/office/2017/10/relationships/person";
const NS: &str = "http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments";
const START: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n";

/// `{1DCD5F5D-3A5D-4E0C-A5F5-0F6D4F1B2C3D}`
pub(crate) fn guid(id: CommentId) -> String {
    let h = format!("{:032X}", id.0);
    let parts = [&h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..]];
    format!("{{{}}}", parts.join("-"))
}

fn read_guid(s: &str) -> Option<CommentId> {
    let hex: String = s.trim_matches(['{', '}']).split('-').collect();
    let good = hex.len() == 32 && hex.bytes().all(|b| b.is_ascii_hexdigit());
    good.then(|| u128::from_str_radix(&hex, 16).ok())
        .flatten()
        .map(CommentId)
}

/// `2026-12-22T12:09:35.53` in milliseconds since 1970.
fn read_time(s: &str) -> Option<i64> {
    let (date, time) = s.trim().split_once('T')?;
    let numbers = |s: &str, by: char| -> Option<[u32; 3]> {
        let mut all = s.splitn(3, by).map(|n| n.parse::<u32>().ok());
        Some([all.next()??, all.next()??, all.next()??])
    };
    let [year, month, day] = numbers(date, '-')?;
    let (whole, part) = time.split_once('.').unwrap_or((time, ""));
    let [hour, minute, second] = numbers(whole.trim_end_matches('Z'), ':')?;
    let fits = year <= 9_999
        && (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && hour <= 24
        && minute <= 59
        && second <= 60;
    let clock = fits.then_some(Clock {
        year: year as i32,
        month: month as u8,
        day: day as u8,
        hour: hour as u8,
        minute: minute as u8,
        second: second as u8,
    })?;
    let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
    let ms: i64 = format!("{digits:0<3}").get(..3)?.parse().ok()?;
    Some(clock.to_unix() * 1000 + ms)
}

fn write_time(ms: i64) -> String {
    let c = Clock::from_unix(ms.div_euclid(1000));
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:02}",
        c.year.clamp(0, 9999),
        c.month,
        c.day,
        c.hour,
        c.minute,
        c.second,
        ms.rem_euclid(1000) / 10
    )
}

/// The comments with replies of a sheet, by their cells.
pub(crate) fn read(package: &Package, sheet: &str) -> Result<BTreeMap<CellRef, Comment>, Error> {
    let mut out: BTreeMap<CellRef, Comment> = BTreeMap::new();
    let Some((_, part)) = links::linked(package, sheet, "/threadedComment")? else {
        return Ok(out);
    };
    let Some(text) = text_of(package, &part)? else {
        return Ok(out);
    };
    let people = people(package)?;
    // The same author many times is one author.
    let mut authors: HashMap<String, Arc<CommentAuthor>> = HashMap::new();
    let root = xml::root(&text, &part)?;
    for (i, n) in xml::children(&text, &root, &part)?.into_iter().enumerate() {
        let attrs = xml::tag_attrs(n.tag(&text), &part)?;
        let at = xml::get(&attrs, "ref").and_then(|r| refs::parse_cell(r.trim()));
        let Some(at) = at else { continue };
        let mut words = String::new();
        for t in xml::children(&text, &n, &part)? {
            if t.local == "text" {
                words = xml::element_text(&text, &t, &part)?.replace("\r\n", "\n");
            }
        }
        let person = xml::get(&attrs, "personId").and_then(|id| people.get(id));
        let author = person.cloned().unwrap_or_default();
        // Without a readable id the place in the part tells them apart.
        let id = xml::get(&attrs, "id").and_then(read_guid);
        let id = id.unwrap_or(CommentId(i as u128 + 1));
        let created = xml::get(&attrs, "dT").and_then(read_time).unwrap_or(0);
        let thread = out.get_mut(&at).and_then(|c| c.thread.as_mut());
        match thread {
            Some(thread) => {
                let known = authors
                    .entry(author)
                    .or_insert_with_key(|name| Arc::new(CommentAuthor::new(name)));
                thread.replies.push(Remark {
                    id,
                    author: known.clone(),
                    created,
                    text: words,
                });
            }
            None => {
                let done = xml::get(&attrs, "done").is_some_and(|v| matches!(v, "1" | "true"));
                let thread = Some(Thread {
                    id,
                    created,
                    resolved: done,
                    replies: Vec::new(),
                });
                let text = words;
                out.insert(
                    at,
                    Comment {
                        author,
                        text,
                        thread,
                    },
                );
            }
        }
    }
    Ok(out)
}

fn people_parts(package: &Package) -> Vec<String> {
    let all = package.part_names().into_iter();
    let ours = |n: &&str| package.content_type(n).is_some_and(|t| t == PEOPLE_CT);
    all.filter(ours).map(str::to_owned).collect()
}

/// Names of the people who wrote comments, by id.
fn people(package: &Package) -> Result<BTreeMap<String, String>, Error> {
    let mut out = BTreeMap::new();
    for name in people_parts(package) {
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

/// The ids of these people; who is not in the file yet gets one.
fn ids_of<'a>(
    package: &mut Package,
    names: impl Iterator<Item = &'a str>,
) -> Result<HashMap<String, String>, Error> {
    let known = people(package)?;
    let mut out: HashMap<String, String> = known.into_iter().map(|(id, n)| (n, id)).collect();
    let mut new = String::new();
    let part = people_parts(package).into_iter().next();
    let old = match &part {
        Some(part) => text_of(package, part)?,
        None => None,
    };
    let old = old.unwrap_or_else(|| format!("{START}<personList xmlns=\"{NS}\"></personList>"));
    let where_ = part.as_deref().unwrap_or("persons");
    let root = xml::root(&old, where_)?;
    let p = &root.prefix;
    for name in names {
        if out.contains_key(name) {
            continue;
        }
        let id = guid(CommentId::random());
        let shown = escape_attr(name);
        let _ = write!(
            new,
            "<{p}person displayName=\"{shown}\" id=\"{id}\" userId=\"{shown}\" providerId=\"None\"/>"
        );
        out.insert(name.to_owned(), id);
    }
    if new.is_empty() {
        return Ok(out);
    }
    let kept = &old[root.tag_end..root.inner_end];
    let tag = xml::open_tag(root.tag(&old));
    let whole = format!("{}{tag}{kept}{new}</{p}{}>", &old[..root.start], root.local);
    if let Some(part) = part {
        replace(package, &part, PEOPLE_CT, whole)?;
        return Ok(out);
    }
    let part = links::free_name(package, "/xl/persons/person", ".xml");
    package.set_part(&part, PEOPLE_CT, whole)?;
    let workbook = package.relationships(None)?;
    let workbook = workbook
        .iter()
        .find(|r| !r.external && r.rel_type.ends_with("/officeDocument"));
    let workbook = workbook.ok_or(Error::Missing("workbook part"))?;
    let workbook = resolve_target(None, &workbook.target)?;
    links::link(package, &workbook, &part, PEOPLE_REL)?;
    Ok(out)
}

/// The name that stands for the author in the plain comment beside a thread.
pub(crate) fn plain_author(t: &Thread) -> String {
    format!("tc={}", guid(t.id))
}

/// What the plain comment beside a thread says.
pub(crate) fn plain_text(c: &Comment) -> String {
    let mut out = format!("[Threaded comment]\n\nComment:\n    {}", c.text);
    for r in c.thread.iter().flat_map(|t| &t.replies) {
        let _ = write!(out, "\nReply:\n    {}", r.text);
    }
    out
}

/// Brings the threads of a sheet to what `model` says. What was not edited
/// keeps its element, with the people it mentions.
pub(crate) fn write(
    package: &mut Package,
    sheet: &str,
    model: &BTreeMap<CellRef, Comment>,
) -> Result<(), Error> {
    let threads = model
        .iter()
        .filter_map(|(at, c)| Some((*at, c, c.thread.as_ref()?)));
    let threads: Vec<(CellRef, &Comment, &Thread)> = threads.collect();
    let link = links::linked(package, sheet, "/threadedComment")?;
    if threads.is_empty() {
        return match link {
            Some((id, _)) => links::unlink(package, sheet, &[id]),
            None => Ok(()),
        };
    }
    let names = threads.iter().flat_map(|(_, c, t)| {
        let replies = t.replies.iter().map(|r| r.author.name.as_str());
        std::iter::once(c.author.as_str()).chain(replies)
    });
    let people = ids_of(package, names)?;
    let part = link.as_ref().map(|l| l.1.clone());
    let old = match &part {
        Some(part) => text_of(package, part)?,
        None => None,
    };
    let old = old
        .unwrap_or_else(|| format!("{START}<ThreadedComments xmlns=\"{NS}\"></ThreadedComments>"));
    let where_ = part.as_deref().unwrap_or("threads");
    let root = xml::root(&old, where_)?;
    let p = &root.prefix;
    let mut was: HashMap<CommentId, (String, xml::Node)> = HashMap::new();
    for n in xml::children(&old, &root, where_)? {
        let attrs = xml::tag_attrs(n.tag(&old), where_)?;
        let Some(id) = xml::get(&attrs, "id").and_then(read_guid) else {
            continue;
        };
        for t in xml::children(&old, &n, where_)? {
            if t.local == "text" {
                let words = xml::element_text(&old, &t, where_)?.replace("\r\n", "\n");
                was.insert(id, (words, n));
                break;
            }
        }
    }
    let mut body = String::new();
    let mut seen: HashSet<CommentId> = HashSet::new();
    for (at, c, t) in threads {
        // A copied cell has a copy of the thread, which needs an id of its own.
        let mut own = |id: CommentId| match seen.insert(id) {
            true => id,
            false => CommentId::random(),
        };
        let cell = refs::cell_name(at);
        let first = own(t.id);
        let parent = guid(first);
        let mut one = |id: CommentId, author: &str, created: i64, words: &str, reply: bool| {
            let kept = was.get(&id).filter(|(w, _)| w == words);
            let id = guid(id);
            let set = [
                ("ref", Some(cell.as_str())),
                ("parentId", reply.then_some(parent.as_str())),
                ("done", (!reply && t.resolved).then_some("1")),
            ];
            if let Some((_, n)) = kept {
                body += &xml::set_attrs(n.tag(&old), &set, where_)?;
                body += &old[n.tag_end..n.end];
                return Ok::<_, Error>(());
            }
            let person = people.get(author).map_or("", |s| s);
            let _ = write!(
                body,
                "<{p}threadedComment ref=\"{cell}\" dT=\"{}\" personId=\"{person}\" id=\"{id}\"",
                write_time(created)
            );
            for (name, value) in set.iter().skip(1) {
                if let Some(value) = value {
                    let _ = write!(body, " {name}=\"{value}\"");
                }
            }
            let _ = write!(
                body,
                "><{p}text>{}</{p}text></{p}threadedComment>",
                escape_text(words)
            );
            Ok(())
        };
        one(first, &c.author, t.created, &c.text, false)?;
        for r in &t.replies {
            one(own(r.id), &r.author.name, r.created, &r.text, true)?;
        }
    }
    let tag = xml::open_tag(root.tag(&old));
    let start = &old[..root.start];
    let whole = format!("{start}{tag}{body}</{p}{}>", root.local);
    match part {
        Some(part) => replace(package, &part, PART_CT, whole),
        None => {
            let part = links::free_name(package, "/xl/threadedComments/threadedComment", ".xml");
            package.set_part(&part, PART_CT, whole)?;
            links::link(package, sheet, &part, PART_REL)?;
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_and_ids_are_those_of_excel() {
        let ms = read_time("2019-11-07T22:18:50.73").unwrap();
        // date -u -d "2019-11-07 22:18:50" +%s
        assert_eq!(ms, 1_573_165_130_730);
        assert_eq!(write_time(ms), "2019-11-07T22:18:50.73");
        for bad in ["", "2019-11-07", "2019-13-01T00:00:00", "T", "2019-01-01T9"] {
            assert_eq!(read_time(bad), None, "{bad}");
        }
        let id = "{1DCD5F5D-3A5D-4E0C-A5F5-0F6D4F1B2C3D}";
        assert_eq!(guid(read_guid(id).unwrap()), id);
        assert_eq!(read_guid("{12}"), None);
    }
}
