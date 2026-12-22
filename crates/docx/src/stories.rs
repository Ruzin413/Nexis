//! Comments, footnotes and endnotes: parts that hold many small stories.
//!
//! Each `w:comment`, `w:footnote` or `w:endnote` is read as a [`Source`] of
//! its own over a copy of its element, so that it is written like a header:
//! unchanged ones keep their bytes, and an edit touches only its element.
//! Which comments are replies or resolved is in `commentsExtended.xml`,
//! which names a comment by the `w14:paraId` of its last paragraph.
//!
//! An element that cannot be read, a separator, and a second element with
//! the same id are left to the file: they are not in the model.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use ed_model::doc::*;
use ed_model::history::Document;
use ed_opc::{Package, Relationship, resolve_target};

use crate::props::W;
use crate::read::{Reader, id_of};
use crate::write::{Shared, Writer, unchanged_story};
use crate::xml::{self, Node};
use crate::{DocxFile, Error, REL_BASE, Source, r_prefix, replace, w_prefix};

const CT: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.";
const W14_NS: &str = "http://schemas.microsoft.com/office/word/2010/wordml";
const W15_NS: &str = "http://schemas.microsoft.com/office/word/2012/wordml";
const MC_NS: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
const EXTENDED_REL: &str =
    "http://schemas.microsoft.com/office/2011/relationships/commentsExtended";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Footnotes,
    Endnotes,
    Comments,
}

impl Kind {
    const ALL: [Kind; 3] = [Kind::Footnotes, Kind::Endnotes, Kind::Comments];

    /// The root element, which also names the part and its relationship.
    fn name(self) -> &'static str {
        match self {
            Kind::Footnotes => "footnotes",
            Kind::Endnotes => "endnotes",
            Kind::Comments => "comments",
        }
    }

    /// The element of one story.
    fn element(self) -> &'static str {
        match self {
            Kind::Footnotes => "footnote",
            Kind::Endnotes => "endnote",
            Kind::Comments => "comment",
        }
    }

    fn story(self, id: u32) -> Container {
        let note = |kind| Container::Note(NoteId { kind, id });
        match self {
            Kind::Footnotes => note(NoteKind::Footnote),
            Kind::Endnotes => note(NoteKind::Endnote),
            Kind::Comments => Container::Comment(CommentId(id)),
        }
    }

    /// The id of a story if it belongs in this part.
    fn id(self, story: Container) -> Option<u32> {
        let id = match story {
            Container::Note(n) => n.id,
            Container::Comment(c) => c.0,
            _ => return None,
        };
        (self.story(id) == story).then_some(id)
    }
}

/// One comment or note as read.
#[derive(Clone, Debug)]
struct Item {
    story: Container,
    /// Its element in the part.
    range: Range<usize>,
    source: Source,
    info: Option<Arc<CommentInfo>>,
    /// The `w14:paraId` of its last paragraph.
    para_id: Option<String>,
}

#[derive(Clone, Debug)]
struct Part {
    kind: Kind,
    source: Source,
    items: Vec<Item>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Stories {
    parts: Vec<Part>,
    known: HashSet<Container>,
    /// Name and text of `commentsExtended.xml`.
    extended: Option<(String, String)>,
}

/// Parent and resolved state by paragraph id.
type Extended = HashMap<String, (Option<String>, bool)>;

pub(crate) fn read(package: &Package, main: &str, rels: &[Relationship], doc: &mut Doc) -> Stories {
    let mut out = Stories::default();
    let find = |suffix: &str| -> Option<String> {
        rels.iter()
            .find(|r| !r.external && r.rel_type.ends_with(suffix))
            .and_then(|r| resolve_target(Some(main), &r.target).ok())
            .filter(|p| package.part(p).is_some())
    };
    let mut extended = Extended::new();
    if let Some(part) = find("/commentsExtended")
        && let Ok(text) = xml::utf8(package.part(&part).unwrap_or_default(), &part)
        && let Ok(map) = read_extended(text)
    {
        extended = map;
        out.extended = Some((part, text.to_string()));
    }
    for kind in Kind::ALL {
        let Some(part) = find(&format!("/{}", kind.name())) else {
            continue;
        };
        if let Ok(part) = read_part(package, &part, kind, &extended, doc) {
            out.known.extend(part.items.iter().map(|i| i.story));
            out.parts.push(part);
        }
    }
    out
}

fn read_extended(text: &str) -> Result<Extended, Error> {
    let root = xml::root(text, "comments")?;
    let mut out = Extended::new();
    for n in xml::children(text, &root, "comments")? {
        let attrs = xml::tag_attrs(n.tag(text), "comments")?;
        if let ("commentEx", Some(id)) = (n.local.as_str(), xml::get(&attrs, "paraId")) {
            let parent = xml::get(&attrs, "paraIdParent").map(str::to_uppercase);
            let done = xml::get(&attrs, "done").is_some_and(|v| crate::props::toggle(Some(v)));
            out.insert(id.to_uppercase(), (parent, done));
        }
    }
    Ok(out)
}

/// The `w14:paraId` of the last paragraph among `nodes`.
fn last_para_id(text: &str, nodes: &[Node], w: &W) -> Option<String> {
    let p = nodes.iter().rfind(|n| n.is(w.p(), "p"))?;
    Some(xml::attr(text, p, "paraId")?.to_uppercase())
}

fn read_part(
    package: &Package,
    part: &str,
    kind: Kind,
    extended: &Extended,
    doc: &mut Doc,
) -> Result<Part, Error> {
    let text = xml::utf8(package.part(part).unwrap_or_default(), part)?.to_string();
    let w = w_prefix(&text, part)?;
    let root = xml::root(&text, part)?;
    let r = r_prefix(root.tag(&text));
    let rels = package.relationships(Some(part))?;
    // Which elements there are, and for comments who they are by paragraph.
    let mut found: Vec<(u32, Node, Vec<Node>, Option<String>)> = Vec::new();
    let mut ids = HashSet::new();
    let mut by_para: HashMap<String, u32> = HashMap::new();
    for n in xml::children(&text, &root, part)? {
        let normal = matches!(
            xml::attr(&text, &n, "type").as_deref(),
            None | Some("normal")
        );
        let Some(id) = id_of(&text, &n) else { continue };
        if !n.is(w.p(), kind.element()) || !normal || !ids.insert(id) {
            continue;
        }
        let xml = n.text(&text);
        let own = xml::root(xml, part)?;
        let nodes = xml::children(xml, &own, part)?;
        let para = last_para_id(xml, &nodes, &w);
        if let Some(p) = &para {
            by_para.entry(p.clone()).or_insert(id);
        }
        found.push((id, n, nodes, para));
    }
    let mut items = Vec::new();
    for (id, n, nodes, para_id) in found {
        let story = kind.story(id);
        let xml = n.text(&text).to_string();
        let own = xml::root(&xml, part)?;
        let info = match kind {
            Kind::Comments => {
                let attrs = xml::tag_attrs(own.tag(&xml), part)?;
                let get = |k: &str| xml::get(&attrs, k).map(str::to_string);
                let more = para_id.as_ref().and_then(|p| extended.get(p));
                let parent = more.and_then(|(p, _)| by_para.get(p.as_ref()?)).copied();
                Some(Arc::new(CommentInfo {
                    author: get("author").unwrap_or_default(),
                    initials: get("initials").unwrap_or_default(),
                    date: get("date"),
                    resolved: more.is_some_and(|m| m.1),
                    reply_to: parent.filter(|p| *p != id).map(CommentId),
                }))
            }
            _ => None,
        };
        let content = own.inner();
        let mut reader = Reader::new(&xml, w.clone(), part, &rels, package, doc);
        reader.comment = info.clone();
        let read = reader.container(story, &nodes, content.start, content.end);
        let origins = std::mem::take(&mut reader.origins);
        let (Ok(trailing), Some(blocks)) = (read, doc.children(story)) else {
            // Take out what was read before the error.
            if let Some(first) = doc.children(story).and_then(|b| b.first()).copied() {
                let count = doc.children(story).map_or(0, <[_]>::len);
                let _ = doc.apply(&ed_model::doc_ops::DocOp::DeleteBlocks { first, count });
            }
            continue;
        };
        // A comment that starts with a table has its paragraph further on.
        let info = info.filter(|_| {
            let held = |b: &BlockId| {
                doc.paragraph(*b)
                    .is_some_and(|p| p.format.comment.is_some())
            };
            blocks.iter().any(held)
        });
        items.push(Item {
            story,
            range: n.range(),
            info,
            para_id,
            source: Source {
                part: part.to_string(),
                w: w.clone(),
                root: own.start..own.tag_end,
                outer: xml::open_tag(root.tag(&text)),
                r: r.clone(),
                content,
                trailing,
                origins,
                xml,
            },
        });
    }
    let end = root.inner_end;
    let source = Source {
        part: part.to_string(),
        root: root.start..root.tag_end,
        outer: String::new(),
        w,
        r,
        content: root.inner(),
        trailing: end..end,
        origins: Default::default(),
        xml: text,
    };
    Ok(Part {
        kind,
        source,
        items,
    })
}

impl Stories {
    pub fn sources(&self) -> impl Iterator<Item = &Source> {
        self.parts
            .iter()
            .flat_map(|p| p.items.iter().map(|i| &i.source))
    }

    pub fn root_tags(&self) -> impl Iterator<Item = &str> {
        self.parts.iter().map(|p| p.source.root_tag())
    }

    /// Whether this comment or note was read into the model.
    pub fn has(&self, story: Container) -> bool {
        self.known.contains(&story)
    }

    pub fn shared(&self, doc: &Doc) -> Shared {
        let gone = self.known.iter().filter_map(|s| match s {
            Container::Comment(c) if doc.children(*s).is_none() => Some(c.0),
            _ => None,
        });
        Shared {
            gone: gone.collect(),
            ..Shared::default()
        }
    }
}

/// The comments and notes that anchors in `texts` refer to.
fn referred<'a>(texts: impl Iterator<Item = &'a RichText>) -> HashSet<Container> {
    texts
        .flat_map(|t| &t.objects)
        .filter_map(|o| match o.anchor()? {
            Anchor::Comment(c) => Some(Container::Comment(c)),
            Anchor::Note(n) => Some(Container::Note(n)),
            _ => None,
        })
        .collect()
}

impl DocxFile {
    /// The comments and notes to write: those the text refers to, and those
    /// nothing referred to when the file was read. The others lost their
    /// reference in an edit; Word would not show them either.
    fn wanted_stories(&self, doc: &Doc) -> HashSet<Container> {
        let paragraphs = |c| {
            let ids = doc.blocks_within(c).into_iter();
            ids.filter_map(|b| doc.paragraph(b)).map(|p| &p.text)
        };
        let holds = |c: &Container| !matches!(c, Container::Comment(_));
        let mut wanted = referred(doc.stories().into_iter().filter(holds).flat_map(paragraphs));
        let lost: Vec<Container> = self.stories.known.difference(&wanted).copied().collect();
        if !lost.is_empty() {
            let snapshots = self.sources().flat_map(|s| s.origins.blocks.values());
            let before = referred(snapshots.filter_map(|o| match &o.snapshot {
                Block::Paragraph(p) => Some(&p.text),
                _ => None,
            }));
            wanted.extend(lost.into_iter().filter(|s| !before.contains(s)));
        }
        wanted.retain(|s| doc.children(*s).is_some());
        wanted
    }

    /// Writes the comments and notes that changed. Returns the settings that
    /// new note parts need.
    pub(crate) fn save_stories(
        &self,
        doc: &Doc,
        package: &mut Package,
        shared: &Shared,
        next_drawing: &mut u64,
    ) -> Result<Vec<(&'static str, &'static str)>, Error> {
        if self.stories.parts.is_empty() && doc.stories().iter().all(|s| !is_small(*s)) {
            return Ok(Vec::new());
        }
        let wanted = self.wanted_stories(doc);
        let mut settings = Vec::new();
        for kind in Kind::ALL {
            let mut stories: Vec<Container> = wanted
                .iter()
                .copied()
                .filter(|s| kind.id(*s).is_some())
                .collect();
            stories.sort_by_key(|s| kind.id(*s));
            let part = self.stories.parts.iter().find(|p| p.kind == kind);
            if part.is_none() && stories.is_empty() {
                continue;
            }
            let new = self.save_part(kind, part, &stories, doc, package, shared, next_drawing)?;
            if new {
                match kind {
                    Kind::Footnotes => settings.push(("footnotePr", "footnote")),
                    Kind::Endnotes => settings.push(("endnotePr", "endnote")),
                    Kind::Comments => {}
                }
            }
        }
        Ok(settings)
    }

    /// Writes one part. Returns whether it is new.
    #[allow(clippy::too_many_arguments)]
    fn save_part(
        &self,
        kind: Kind,
        part: Option<&Part>,
        stories: &[Container],
        doc: &Doc,
        package: &mut Package,
        shared: &Shared,
        next_drawing: &mut u64,
    ) -> Result<bool, Error> {
        let file = match part {
            Some(_) => String::new(),
            None => self.unused_part(kind.name(), package),
        };
        let created;
        let source = match part {
            Some(p) => &p.source,
            None => {
                let dir = self.main.part.rsplit_once('/').map_or("", |(d, _)| d);
                created = self.empty_part(format!("{dir}/{file}"), kind.name());
                &created
            }
        };
        if part.is_none() {
            // The part has to be there for its relationships.
            let ct = format!("{CT}{}+xml", kind.name());
            let rel = format!("{REL_BASE}{}", kind.name());
            self.add_part_as(package, &file, &ct, rel, source.xml.clone())?;
        }
        let items: HashMap<Container, &Item> = part
            .iter()
            .flat_map(|p| &p.items)
            .map(|i| (i.story, i))
            .collect();
        // The new text of each story that needs one.
        let mut texts: HashMap<Container, String> = HashMap::new();
        for &story in stories {
            let info = match story {
                Container::Comment(c) => doc.comment(c),
                _ => None,
            };
            let blank;
            let (from, same) = match items.get(&story) {
                Some(i) => (&i.source, unchanged_story(&i.source, doc, story)),
                None => {
                    blank = empty_story(source, kind, kind.id(story).unwrap_or(0));
                    (&blank, false)
                }
            };
            let was = items.get(&story).and_then(|i| i.info.as_deref());
            let signed = |i: &CommentInfo| (i.author.clone(), i.initials.clone(), i.date.clone());
            let resign = info.as_ref().filter(|i| was.map(signed) != Some(signed(i)));
            if same && resign.is_none() {
                continue;
            }
            let mut text = if same {
                from.xml.clone()
            } else {
                let mut w = Writer::new(self, from, story, doc, package, shared)?;
                w.next_drawing = *next_drawing;
                let text = w.text()?;
                *next_drawing = w.next_drawing;
                text
            };
            if let Some(i) = resign {
                let w = &source.w;
                let root = xml::root(&text, kind.name())?;
                let initials = (!i.initials.is_empty()).then(|| i.initials.clone());
                let attrs = [
                    (w.q("author"), Some(i.author.clone())),
                    (w.q("date"), i.date.clone()),
                    (w.q("initials"), initials),
                ];
                let tag = xml::set_attrs(root.tag(&text), &attrs, kind.name())?;
                text.replace_range(root.start..root.tag_end, &tag);
            }
            texts.insert(story, text);
        }
        let mut root_tag = xml::open_tag(source.root_tag());
        if kind == Kind::Comments {
            self.save_extended(
                source,
                &items,
                stories,
                &mut texts,
                &mut root_tag,
                doc,
                package,
            )?;
        }
        let gone = items.keys().any(|s| !stories.contains(s));
        if part.is_some() && texts.is_empty() && !gone {
            return Ok(false);
        }

        let keep: HashSet<&Container> = stories.iter().collect();
        let mut edits = vec![(source.root.clone(), root_tag)];
        for i in part.iter().flat_map(|p| &p.items) {
            if !keep.contains(&i.story) {
                edits.push((i.range.clone(), String::new()));
            } else if let Some(t) = texts.remove(&i.story) {
                edits.push((i.range.clone(), t));
            }
        }
        let mut new = String::new();
        if part.is_none() && kind != Kind::Comments {
            new = separators(&source.w, kind);
        }
        for s in stories {
            new.extend(texts.remove(s));
        }
        if source.root_tag().ends_with("/>") {
            new.push_str(&format!("</{}>", xml::tag_name(source.root_tag())));
        }
        edits.push((source.content.end..source.content.end, new));
        let ct = format!("{CT}{}+xml", kind.name());
        replace(package, &source.part, &ct, xml::splice(&source.xml, edits))?;
        Ok(part.is_none())
    }

    /// Brings `commentsExtended.xml` up to date. A comment it has to name
    /// gets a paragraph id, which may change its text and the root tag.
    #[allow(clippy::too_many_arguments)]
    fn save_extended(
        &self,
        source: &Source,
        items: &HashMap<Container, &Item>,
        stories: &[Container],
        texts: &mut HashMap<Container, String>,
        root_tag: &mut String,
        doc: &Doc,
        package: &mut Package,
    ) -> Result<(), Error> {
        let w = &source.w;
        let old = match &self.stories.extended {
            Some((_, t)) => read_extended(t)?,
            None => Extended::new(),
        };
        // Who is resolved and who answers whom, as it should be.
        let mut state: HashMap<Container, (Option<Container>, bool)> = HashMap::new();
        let mut parents = HashSet::new();
        for &s in stories {
            let Container::Comment(id) = s else { continue };
            let info = doc.comment(id).unwrap_or_default();
            let root = Container::Comment(doc.comment_thread(id));
            let parent =
                (info.reply_to.is_some() && root != s && stories.contains(&root)).then_some(root);
            parents.extend(parent);
            state.insert(s, (parent, info.resolved));
        }
        let mut ids: HashMap<Container, String> = HashMap::new();
        let mut fresh: Option<FreshIds> = None;
        for &s in stories {
            let current = match texts.get(&s) {
                None => items.get(&s).and_then(|i| i.para_id.clone()),
                Some(t) => {
                    let root = xml::root(t, "comments")?;
                    last_para_id(t, &xml::children(t, &root, "comments")?, w)
                }
            };
            if let Some(id) = current {
                ids.insert(s, id);
                continue;
            }
            let (parent, resolved) = &state[&s];
            if parent.is_none() && !resolved && !parents.contains(&s) {
                continue;
            }
            // Give its last paragraph an id.
            let text = match texts.remove(&s) {
                Some(t) => t,
                None => items[&s].source.xml.clone(),
            };
            let root = xml::root(&text, "comments")?;
            let nodes = xml::children(&text, &root, "comments")?;
            let Some(p) = nodes.iter().rfind(|n| n.is(w.p(), "p")) else {
                texts.insert(s, text);
                continue;
            };
            let id = fresh.get_or_insert_with(|| FreshIds::new(self)).next();
            let prefix = declare_w14(root_tag)?;
            let attr = (format!("{prefix}:paraId"), Some(id.clone()));
            let tag = xml::set_attrs(p.tag(&text), &[attr], "comments")?;
            texts.insert(s, xml::splice(&text, vec![(p.start..p.tag_end, tag)]));
            ids.insert(s, id);
        }

        // Entries to change, remove and add.
        let by_id: HashMap<&str, Container> = ids.iter().map(|(s, i)| (i.as_str(), *s)).collect();
        let was_ours: HashSet<&str> = items
            .values()
            .filter_map(|i| i.para_id.as_deref())
            .collect();
        let entry = |s: Container| -> (Option<String>, bool) {
            let (parent, resolved) = &state[&s];
            (parent.and_then(|p| ids.get(&p).cloned()), *resolved)
        };
        let blank = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w15:commentsEx xmlns:w15=\"{W15_NS}\" xmlns:mc=\"{MC_NS}\" mc:Ignorable=\"w15\"/>"
        );
        let text = self.stories.extended.as_ref().map_or(&blank, |(_, t)| t);
        let root = xml::root(text, "comments")?;
        let prefix = root.prefix.clone();
        let q = |n: &str| match prefix.is_empty() {
            true => n.to_string(),
            false => format!("{prefix}:{n}"),
        };
        let attrs = |(parent, done): (Option<String>, bool)| {
            [
                (q("paraIdParent"), parent),
                (q("done"), Some(u8::from(done).to_string())),
            ]
        };
        let mut edits = Vec::new();
        for n in xml::children(text, &root, "comments")? {
            let Some(id) = xml::attr(text, &n, "paraId").map(|i| i.to_uppercase()) else {
                continue;
            };
            match by_id.get(id.as_str()) {
                Some(s) => {
                    let now = entry(*s);
                    if old.get(&id) != Some(&now) {
                        let tag = xml::set_attrs(n.tag(text), &attrs(now), "comments")?;
                        edits.push((n.start..n.tag_end, tag));
                    }
                }
                None if was_ours.contains(id.as_str()) => edits.push((n.range(), String::new())),
                None => {}
            }
        }
        let mut new = String::new();
        for &s in stories {
            let Some(id) = ids.get(&s) else { continue };
            let now = entry(s);
            let needed =
                now.0.is_some() || now.1 || parents.contains(&s) || !items.contains_key(&s);
            if needed && !old.contains_key(id) {
                new.push_str(&format!("<{} {}=\"{id}\"", q("commentEx"), q("paraId")));
                if let Some(p) = now.0 {
                    new.push_str(&format!(" {}=\"{p}\"", q("paraIdParent")));
                }
                new.push_str(&format!(" {}=\"{}\"/>", q("done"), u8::from(now.1)));
            }
        }
        if edits.is_empty() && new.is_empty() {
            return Ok(());
        }
        if root.empty {
            let tag = xml::open_tag(root.tag(text));
            let new = format!("{tag}{new}</{}>", xml::tag_name(root.tag(text)));
            edits.push((root.range(), new));
        } else {
            edits.push((root.inner_end..root.inner_end, new));
        }
        let text = xml::splice(text, edits);
        let ct = format!("{CT}commentsExtended+xml");
        match &self.stories.extended {
            Some((part, _)) => replace(package, part, &ct, text),
            None => {
                let file = self.unused_part("commentsExtended", package);
                self.add_part_as(package, &file, &ct, EXTENDED_REL.to_string(), text)
            }
        }
    }

    /// A file name next to the main part that is not taken.
    fn unused_part(&self, name: &str, package: &Package) -> String {
        let dir = self.main.part.rsplit_once('/').map_or("", |(d, _)| d);
        std::iter::once(format!("{name}.xml"))
            .chain((1..).map(|n| format!("{name}{n}.xml")))
            .find(|f| package.part(&format!("{dir}/{f}")).is_none())
            .expect("an unused name exists")
    }
}

fn is_small(story: Container) -> bool {
    matches!(story, Container::Note(_) | Container::Comment(_))
}

/// An element for a new comment or note in the part `source`.
fn empty_story(source: &Source, kind: Kind, id: u32) -> Source {
    let w = &source.w;
    let name = w.q(kind.element());
    let tag = format!("<{name} {}=\"{id}\">", w.q("id"));
    let at = tag.len();
    Source {
        part: source.part.clone(),
        root: 0..at,
        outer: xml::open_tag(source.root_tag()),
        xml: format!("{tag}</{name}>"),
        w: w.clone(),
        r: source.r.clone(),
        content: at..at,
        trailing: at..at,
        origins: Default::default(),
    }
}

/// The lines between text and notes that Word expects in a notes part.
fn separators(w: &W, kind: Kind) -> String {
    let (n, ty, id, p, r) = (
        w.q(kind.element()),
        w.q("type"),
        w.q("id"),
        w.q("p"),
        w.q("r"),
    );
    let line = |i: i32, name: &str| {
        format!(
            "<{n} {ty}=\"{name}\" {id}=\"{i}\"><{p}><{r}><{}/></{r}></{p}></{n}>",
            w.q(name)
        )
    };
    line(-1, "separator") + &line(0, "continuationSeparator")
}

/// The prefix for `w14`, declared on the root and marked as one that older
/// readers may ignore if it is new there.
fn declare_w14(root: &mut String) -> Result<String, Error> {
    if let Some(p) = xml::prefix_for(root, W14_NS).filter(|p| !p.is_empty()) {
        return Ok(p);
    }
    let mc = xml::prefix_for(root, MC_NS).filter(|p| !p.is_empty());
    let mut attrs = vec![("xmlns:w14".to_string(), Some(W14_NS.to_string()))];
    if mc.is_none() {
        attrs.push(("xmlns:mc".into(), Some(MC_NS.into())));
    }
    let name = format!("{}:Ignorable", mc.as_deref().unwrap_or("mc"));
    let have = xml::tag_attrs(root, "comments")?;
    let have = have.iter().find(|(k, _)| *k == name);
    let ignorable = match have {
        Some((_, v)) => format!("{v} w14"),
        None => "w14".to_string(),
    };
    attrs.push((name, Some(ignorable)));
    *root = xml::set_attrs(root, &attrs, "comments")?;
    Ok("w14".into())
}

/// Paragraph ids that no paragraph of the file has.
struct FreshIds {
    used: HashSet<String>,
    next: u32,
}

impl FreshIds {
    fn new(file: &DocxFile) -> Self {
        let mut used = HashSet::new();
        for s in file.sources() {
            for (i, m) in s.xml.match_indices("paraId=\"") {
                let id = s.xml[i + m.len()..].split('"').next();
                used.extend(id.map(str::to_uppercase));
            }
        }
        FreshIds {
            used,
            next: 0x4E58_0001,
        }
    }

    fn next(&mut self) -> String {
        loop {
            // Word wants ids below 0x80000000.
            let id = format!("{:08X}", self.next);
            self.next = (self.next + 1) & 0x7FFF_FFFF;
            if self.next != 0 && !self.used.contains(&id) {
                return id;
            }
        }
    }
}
