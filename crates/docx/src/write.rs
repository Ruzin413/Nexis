//! Writes `word/document.xml`, headers and footers from the model, copying
//! every unchanged block from the original text.

mod control;
mod drawing;
mod special;

use std::cell::Cell as Counter;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

use ed_model::doc::*;
use ed_opc::{Package, Relationship, resolve_target};

use crate::headers::{Refs, references};
use crate::props::{self, Edit, W};
use crate::read::{
    BORDER_SIDES, OrigBlock, PAGE_NUMBERS, Wrapper, border_pages_name, field_format_run, id_of,
    read_grid, read_page, read_tcpr, section_start_name,
};
use crate::xml;
use crate::{DocxFile, Error, REL_BASE, REL_NS, Source, note_numbers};

const TCPR_ORDER: &[&str] = &[
    "cnfStyle",
    "tcW",
    "gridSpan",
    "hMerge",
    "vMerge",
    "tcBorders",
    "shd",
    "noWrap",
    "tcMar",
    "textDirection",
    "tcFitText",
    "vAlign",
    "hideMark",
    "headers",
    "cellIns",
    "cellDel",
    "cellMerge",
    "tcPrChange",
];

const SECT_ORDER: &[&str] = &[
    "headerReference",
    "footerReference",
    "footnotePr",
    "endnotePr",
    "type",
    "pgSz",
    "pgMar",
    "paperSrc",
    "pgBorders",
    "lnNumType",
    "pgNumType",
    "cols",
    "formProt",
    "vAlign",
    "noEndnote",
    "titlePg",
    "textDirection",
    "bidi",
    "rtlGutter",
    "docGrid",
    "printerSettings",
    "sectPrChange",
];

/// What the writers of all parts of one save share.
#[derive(Default)]
pub(crate) struct Shared {
    /// The next id for a tracked change; 0 before the first is needed.
    pub next_id: Counter<u64>,
    /// Comments that were read and are not there any more.
    pub gone: HashSet<u32>,
    /// The ids in the file of bookmarks that were made here.
    pub bookmarks: std::cell::RefCell<HashMap<u32, u64>>,
}

impl Shared {
    fn next_id(&self, file: &DocxFile) -> u64 {
        let id = match self.next_id.get() {
            0 => {
                let ids = file.sources().map(|s| max_annotation_id(&s.xml));
                ids.max().unwrap_or(0) + 1
            }
            id => id,
        };
        self.next_id.set(id + 1);
        id
    }

    fn bookmark_id(&self, file: &DocxFile, id: u32) -> u64 {
        let mut ids = self.bookmarks.borrow_mut();
        *ids.entry(id).or_insert_with(|| self.next_id(file))
    }
}

pub(crate) struct Writer<'a> {
    shared: &'a Shared,
    /// Comment anchors that are written already.
    anchors: HashSet<Anchor>,
    file: &'a DocxFile,
    /// The part being written, as it was read.
    pub(crate) source: &'a Source,
    /// What the part holds: the body, or a header or footer.
    story: Container,
    pub(crate) doc: &'a Doc,
    package: &'a mut Package,
    pub(crate) w: W,
    rels: Vec<Relationship>,
    /// Prefix bound to the relationships namespace on the root, if any.
    r: Option<String>,
    pub next_drawing: u64,
    media_rels: HashMap<String, String>,
    /// Header and footer references to change.
    pub refs: Refs,
}

impl<'a> Writer<'a> {
    pub fn new(
        file: &'a DocxFile,
        source: &'a Source,
        story: Container,
        doc: &'a Doc,
        package: &'a mut Package,
        shared: &'a Shared,
    ) -> Result<Self, Error> {
        let rels = package.relationships(Some(&source.part))?;
        Ok(Writer {
            shared,
            anchors: HashSet::new(),
            w: source.w.clone(),
            r: source.r.clone(),
            file,
            source,
            story,
            doc,
            package,
            rels,
            next_drawing: 1,
            media_rels: HashMap::new(),
            refs: Refs::new(),
        })
    }

    fn x(&self) -> &'a str {
        &self.source.xml
    }

    /// Whether a block and everything in it is as read.
    fn unchanged(&self, id: BlockId) -> bool {
        let renumbered = self.renumbered() && self.doc.section_break(id).is_some();
        !self.refs.contains_key(&Section::EndedBy(id))
            && !renumbered
            && unchanged(self.source, self.doc, id)
    }

    pub fn unchanged_part(&self) -> bool {
        self.refs.is_empty()
            && (self.story != Container::Body || !self.page_changed())
            && unchanged_story(self.source, self.doc, self.story)
    }

    /// Whether notes are numbered in another way: every section says it.
    fn renumbered(&self) -> bool {
        self.doc.note_numbers != self.file.note_numbers
    }

    /// Whether the last section's properties differ; the switch for even
    /// pages is not one of them.
    fn page_changed(&self) -> bool {
        let was = PageSetup {
            even_and_odd: self.doc.page.even_and_odd,
            background: self.doc.page.background,
            ..self.file.page
        };
        self.doc.page != was || self.renumbered()
    }

    /// The new text of the part.
    pub fn text(&mut self) -> Result<String, Error> {
        let x = self.x();
        let content = self.source.content.clone();
        let mut out = String::with_capacity(x.len() + 1024);
        let open = &x[..content.start];
        let empty_body = open.ends_with("/>");
        match open.strip_suffix("/>") {
            Some(o) => {
                out.push_str(o.trim_end());
                out.push('>');
            }
            None => out.push_str(open),
        }
        let trailing = self.source.trailing.clone();
        let blocks = self.doc.children(self.story).unwrap_or_default();
        self.anchors = self.kept_anchors();
        self.container(self.story, blocks, trailing, &mut out)?;
        let mut end = content.end;
        if self.story == Container::Body {
            let f = self.file;
            let changed = self.page_changed() || self.refs.contains_key(&Section::Last);
            let sect = f.sect_pr.as_ref().map(|r| &x[r.clone()]);
            if changed {
                out.push_str(&self.section(Section::Last, sect, &self.doc.page)?);
            } else {
                out.push_str(sect.unwrap_or(""));
            }
            let after = f.sect_pr.as_ref().map_or(f.tail.start, |r| r.end);
            out.push_str(&x[after..f.tail.end]);
            end = f.tail.end;
        } else {
            self.end_with_paragraph(blocks, &mut out);
        }
        if empty_body {
            let tag = &open[open.rfind('<').unwrap_or(0)..];
            out.push_str(&format!("</{}>", xml::tag_name(tag)));
        }
        out.push_str(&x[end..]);
        self.with_namespaces(out)
    }

    /// The comment anchors in paragraphs that will be copied as they are.
    fn kept_anchors(&self) -> HashSet<Anchor> {
        let mut out = HashSet::new();
        for id in self.doc.blocks_within(self.story) {
            let Some(p) = self.doc.paragraph(id) else {
                continue;
            };
            let mut anchors = p.text.objects.iter().filter_map(Inline::anchor).peekable();
            if anchors.peek().is_some() && self.unchanged(id) {
                out.extend(anchors);
            }
        }
        out
    }

    /// Declares on the root the namespaces that markup copied from another
    /// part uses and this part does not know.
    fn with_namespaces(&self, text: String) -> Result<String, Error> {
        let tag = self.source.root_tag();
        let mut has = xml::tag_attrs(tag, &self.source.part)?;
        if !self.source.outer.is_empty() {
            has.extend(xml::tag_attrs(&self.source.outer, &self.source.part)?);
        }
        let mut add: Vec<(String, Option<String>)> = Vec::new();
        for tag in self.file.root_tags() {
            for (k, v) in xml::tag_attrs(tag, &self.source.part)? {
                let Some(p) = k.strip_prefix("xmlns:") else {
                    continue;
                };
                if !has.iter().any(|(h, _)| *h == k)
                    && !add.iter().any(|(a, _)| *a == k)
                    && (text.contains(&format!("<{p}:")) || text.contains(&format!(" {p}:")))
                {
                    add.push((k, Some(v)));
                }
            }
        }
        if add.is_empty() {
            return Ok(text);
        }
        let new = xml::set_attrs(tag, &add, &self.source.part)?;
        // The root's tag is where it was, unless it was an empty element.
        let root = self.source.root.clone();
        let end = if tag.ends_with("/>") {
            xml::root(&text, &self.source.part)?.tag_end
        } else {
            root.end
        };
        Ok(xml::splice(
            &text,
            vec![(root.start..end, xml::open_tag(&new))],
        ))
    }

    /// Word wants every cell, header and footer to end with a paragraph.
    fn end_with_paragraph(&self, blocks: &[BlockId], out: &mut String) {
        let last = blocks.last().and_then(|b| self.doc.block(*b));
        if matches!(last, None | Some(Block::Table(_))) {
            out.push_str(&format!("<{}/>", self.w.q("p")));
        }
    }

    /// The `w:sectPr` of a section: `base` with the page setup and the
    /// header and footer references brought up to date.
    fn section(
        &self,
        section: Section,
        base: Option<&str>,
        page: &PageSetup,
    ) -> Result<String, Error> {
        let w = &self.w;
        let sect = self.with_note_numbers(base, self.sect_pr(base, page)?)?;
        let Some(changes) = self.refs.get(&section) else {
            return Ok(sect);
        };
        let have = references(&sect, w)?;
        let mut edits = Vec::new();
        let mut new = String::new();
        for (kind, pages, id) in changes {
            let mut id = id.as_deref();
            for r in have.iter().filter(|r| r.kind == *kind && r.pages == *pages) {
                let text = match id.take() {
                    Some(id) => {
                        let attr = (r.id.0.clone(), Some(id.to_string()));
                        xml::set_attrs(r.node.tag(&sect), &[attr], "sectPr")?
                    }
                    None => String::new(),
                };
                let end = if text.is_empty() {
                    r.node.end
                } else {
                    r.node.tag_end
                };
                edits.push((r.node.start..end, text));
            }
            if let Some(id) = id {
                let name = match kind {
                    HeaderKind::Header => "headerReference",
                    HeaderKind::Footer => "footerReference",
                };
                let pages = match pages {
                    HeaderPages::Default => "default",
                    HeaderPages::First => "first",
                    HeaderPages::Even => "even",
                };
                let (r, decl) = self.r_attr();
                new.push_str(&format!(
                    "<{} {}=\"{pages}\"{decl} {r}:id=\"{}\"/>",
                    w.q(name),
                    w.q("type"),
                    xml::escape_attr(id)
                ));
            }
        }
        let root = xml::root(&sect, "sectPr")?;
        if root.empty {
            let tag = root.tag(&sect);
            let name = xml::tag_name(tag);
            return Ok(format!("{}{new}</{name}>", xml::open_tag(tag)));
        }
        edits.push((root.tag_end..root.tag_end, new));
        edits.sort_by_key(|(r, _)| (r.start, r.end));
        Ok(xml::splice(&sect, edits))
    }

    fn with_note_numbers(&self, base: Option<&str>, sect: String) -> Result<String, Error> {
        let (w, part) = (&self.w, "sectPr");
        let usual = NoteSetup::default();
        let was = match base {
            Some(_) => &self.file.note_numbers,
            None => &usual,
        };
        let now = &self.doc.note_numbers;
        if now == was {
            return Ok(sect);
        }
        let root = xml::root(&sect, part)?;
        let kids = xml::children(&sect, &root, part)?;
        let edits = note_numbers::edits(&sect, &kids, (now, was), &[], w, part)?;
        props::patch(Some(&sect), &w.q("sectPr"), w, SECT_ORDER, edits, part)
    }

    fn sect_pr(&self, base: Option<&str>, p: &PageSetup) -> Result<String, Error> {
        let w = &self.w;
        let was = match base {
            Some(b) => read_page(b, w, "sectPr")?,
            None => PageSetup {
                columns: Columns::default(),
                ..PageSetup::a4()
            },
        };
        let set = |v: i32| Some(v.to_string());
        let mut size = Vec::new();
        let mut margins = Vec::new();
        for (name, now, then, list) in [
            ("w", p.width, was.width, 0),
            ("h", p.height, was.height, 0),
            ("top", p.top, was.top, 1),
            ("right", p.right, was.right, 1),
            ("bottom", p.bottom, was.bottom, 1),
            ("left", p.left, was.left, 1),
            ("header", p.header, was.header, 1),
            ("footer", p.footer, was.footer, 1),
            ("gutter", p.gutter, was.gutter, 1),
        ] {
            if now != then || base.is_none() {
                let target = if list == 0 { &mut size } else { &mut margins };
                target.push((w.q(name), set(now)));
            }
        }
        if p.landscape != was.landscape || (base.is_none() && p.landscape) {
            size.push((w.q("orient"), p.landscape.then(|| "landscape".to_string())));
        }
        let mut edits = Vec::new();
        if !size.is_empty() {
            edits.push(("pgSz", Edit::Attrs(size, false)));
        }
        if !margins.is_empty() {
            edits.push(("pgMar", Edit::Attrs(margins, false)));
        }
        if p.first_page != was.first_page {
            let edit = if p.first_page {
                Edit::Element(format!("<{}/>", w.q("titlePg")))
            } else {
                Edit::Remove
            };
            edits.push(("titlePg", edit));
        }
        if p.start != was.start {
            let name = section_start_name(p.start);
            let attr = (w.q("val"), Some(name.to_string()));
            edits.push(("type", Edit::Attrs(vec![attr], false)));
        }
        if p.line_numbers != was.line_numbers {
            let edit = match &p.line_numbers {
                None => Edit::Remove,
                Some(n) => {
                    let set = |name: &str, v: Option<String>| (w.q(name), v);
                    let restart = match n.restart {
                        LineRestart::Page => None,
                        LineRestart::Section => Some("newSection".into()),
                        LineRestart::Never => Some("continuous".into()),
                    };
                    // Word counts the first number from 0 here.
                    let start = (n.start > 1).then(|| (n.start - 1).to_string());
                    let attrs = vec![
                        set("countBy", Some(n.every.to_string())),
                        set("start", start),
                        set("distance", n.distance.map(|d| d.to_string())),
                        set("restart", restart),
                    ];
                    Edit::Attrs(attrs, false)
                }
            };
            edits.push(("lnNumType", edit));
        }
        let mut numbers = Vec::new();
        if p.number_format != was.number_format && p.number_format != PageNumbers::Other {
            let name = PAGE_NUMBERS.iter().find(|n| n.0 == p.number_format);
            numbers.push((w.q("fmt"), name.map(|n| n.1.to_string())));
        }
        if p.first_number != was.first_number {
            numbers.push((w.q("start"), p.first_number.map(|n| n.to_string())));
        }
        if !numbers.is_empty() {
            edits.push(("pgNumType", Edit::Attrs(numbers, true)));
        }
        if p.borders != was.borders {
            edits.push(("pgBorders", borders(base, &p.borders, &was.borders, w)?));
        }
        if p.columns != was.columns {
            edits.push(("cols", Edit::Element(columns(&p.columns, w))));
        }
        props::patch(base, &w.q("sectPr"), w, SECT_ORDER, edits, "sectPr")
    }

    /// Writes the blocks of a container. Markup that stood in front of a
    /// deleted block goes in front of the next surviving block, or at the
    /// end, so bookmarks and comment anchors are never lost. The tags of a
    /// content control that was read through are left out when a block it
    /// came with is gone or the order changed, since they might not match.
    fn container(
        &mut self,
        c: Container,
        ids: &[BlockId],
        trailing: Range<usize>,
        out: &mut String,
    ) -> Result<(), Error> {
        let x = self.x();
        let (shared, w) = (self.shared, self.w.clone());
        let origins = &self.source.origins;
        let present: HashSet<BlockId> = ids.iter().copied().collect();
        let orig = origins.containers.get(&c);
        let orig = orig.map_or(&[][..], Vec::as_slice);
        let cut = self.lost_wrappers(orig, ids, &present, &trailing);
        let markup = |r: Range<usize>| -> String {
            let mut s = String::new();
            let mut at = r.start;
            let mut tags: Vec<_> = cut
                .iter()
                .filter(|t| r.start <= t.start && t.end <= r.end)
                .collect();
            tags.sort_by_key(|t| t.start);
            for t in tags {
                s.push_str(&x[at..t.start.max(at)]);
                at = t.end.max(at);
            }
            s.push_str(&x[at..r.end]);
            without_gone(shared, &w, &s)
        };
        let mut before: HashMap<BlockId, String> = HashMap::new();
        let mut at_end = String::new();
        let mut marks: Option<(HashSet<&str>, HashSet<Anchor>)> = None;
        for (k, id) in orig.iter().enumerate() {
            if self.doc.story(*id) == Some(self.story) {
                continue;
            }
            let o = &origins.blocks[id];
            let mut lead = markup(o.leading.clone());
            if o.lifted {
                // Its markers may have gone on into another paragraph.
                let marks = marks.get_or_insert_with(|| self.markers());
                let nodes = xml::elements(&lead, 0..lead.len(), "markers")?;
                // A new comment can have the number of one that is gone.
                let there = nodes.iter().filter(|n| {
                    let anchor = id_of(&lead, n).and_then(|id| match n.local.as_str() {
                        "commentRangeStart" => Some(Anchor::CommentStart(CommentId(id))),
                        "commentRangeEnd" => Some(Anchor::CommentEnd(CommentId(id))),
                        _ => None,
                    });
                    marks.0.contains(n.text(&lead)) || anchor.is_some_and(|a| marks.1.contains(&a))
                });
                let there = there.map(|n| (n.range(), String::new())).collect();
                lead = xml::splice(&lead, there);
            }
            if lead.trim().is_empty() {
                continue;
            }
            match orig[k + 1..].iter().find(|s| present.contains(s)) {
                Some(s) => before.entry(*s).or_default().push_str(&lead),
                None => at_end.push_str(&lead),
            }
        }
        for id in ids {
            if let Some(extra) = before.get(id) {
                out.push_str(extra);
            }
            let o = origins.blocks.get(id);
            let same = o.is_some() && self.unchanged(*id);
            if let Some(o) = o.filter(|o| same || !o.lifted) {
                out.push_str(&markup(o.leading.clone()));
            }
            match o {
                Some(o) if same => out.push_str(&x[o.range.clone()]),
                _ => self.block(*id, out)?,
            }
        }
        out.push_str(&at_end);
        out.push_str(&markup(trailing.clone()));
        Ok(())
    }

    /// The markup of every marker in the text of this story, and the
    /// anchors in it.
    fn markers(&self) -> (HashSet<&'a str>, HashSet<Anchor>) {
        let doc: &'a Doc = self.doc;
        let blocks = doc.blocks_within(self.story).into_iter();
        let objects = blocks.filter_map(|b| doc.paragraph(b));
        let objects = objects.flat_map(|p| &p.text.objects);
        let raw = objects.filter_map(|o| match o {
            Inline::Opaque(o) if o.is_marker() => Some(&*o.raw),
            _ => None,
        });
        let raw = raw.collect();
        let blocks = doc.blocks_within(self.story).into_iter();
        let objects = blocks.filter_map(|b| doc.paragraph(b));
        let anchors = objects.flat_map(|p| p.text.objects.iter().filter_map(Inline::anchor));
        (raw, anchors.collect())
    }

    /// The tags of content controls that were read through and cannot stay:
    /// nothing is left in them, or blocks have moved, so that the tags might
    /// not match any more.
    fn lost_wrappers(
        &self,
        orig: &[BlockId],
        ids: &[BlockId],
        present: &HashSet<BlockId>,
        trailing: &Range<usize>,
    ) -> Vec<Range<usize>> {
        let origins = &self.source.origins;
        if origins.wrappers.is_empty() || ids == orig {
            return Vec::new();
        }
        let kept = ids.iter().filter(|b| origins.blocks.contains_key(b));
        let was = orig.iter().filter(|b| present.contains(b));
        let elsewhere = |b: &&BlockId| !present.contains(b) && self.doc.block(**b).is_some();
        if !kept.eq(was) || orig.iter().any(|b| elsewhere(&b)) {
            return origins.wrappers.concat();
        }
        // Where the markup that holds a tag goes: in front of this block.
        let place = |t: &Range<usize>| {
            let holds = |r: &Range<usize>| r.start <= t.start && t.end <= r.end;
            if holds(trailing) {
                return Some(ids.len());
            }
            let first = orig
                .iter()
                .position(|b| holds(&origins.blocks[b].leading))?;
            let next = orig[first..].iter().find(|b| present.contains(b));
            Some(next.map_or(ids.len(), |n| {
                ids.iter().position(|b| b == n).unwrap_or(ids.len())
            }))
        };
        let empty = |w: &&Wrapper| place(&w[0]) == place(&w[1]);
        let lost = origins.wrappers.iter().filter(empty);
        lost.flatten().cloned().collect()
    }

    fn block(&mut self, id: BlockId, out: &mut String) -> Result<(), Error> {
        let doc = self.doc;
        match doc.block(id) {
            Some(Block::Paragraph(p)) => self.paragraph(id, p, out),
            Some(Block::Table(t)) => self.table(t, out),
            Some(Block::Opaque(o)) => {
                out.push_str(&self.kept(&o.raw)?);
                Ok(())
            }
            None => Ok(()),
        }
    }

    fn paragraph(&mut self, id: BlockId, p: &Paragraph, out: &mut String) -> Result<(), Error> {
        let w = self.w.clone();
        let o = self
            .source
            .origins
            .blocks
            .get(&id)
            .filter(|o| matches!(o.snapshot, Block::Paragraph(_)));
        match o {
            Some(o) => out.push_str(&o.start_tag),
            None => out.push_str(&format!("<{}>", w.q("p"))),
        }
        let mut extra = o.map_or(Vec::new(), |o| o.extra.clone());
        let section = Section::EndedBy(id);
        if self.doc.parent(id) == Some(Container::Body) {
            extra.retain(|(k, _)| k != "sectPr");
        }
        if self.doc.parent(id) == Some(Container::Body)
            && let Some(end) = self.doc.section_break(id)
        {
            let base = match end.origin.as_deref() {
                Some(b) if !self.file.holds_break(self.doc, id) => Some(without_refs(b, &w)?),
                b => b.map(str::to_string),
            };
            let sect = self.section(section, base.as_deref(), &end.page)?;
            extra.push(("sectPr".into(), sect));
        }
        if let Some(mark) = &p.format.mark {
            let rpr = self.mark_rpr(mark)?;
            if !rpr.is_empty() {
                extra.push(("rPr".into(), rpr));
            }
        }
        if let Some(c) = &p.format.change {
            let old = props::write_ppr(&c.old, &w, self.doc, &[])?;
            extra.push((
                "pPrChange".into(),
                self.change("pPrChange", &c.revision, &old, "pPr")?,
            ));
        }
        out.push_str(&props::write_ppr(&p.format, &w, self.doc, &extra)?);
        self.runs(&p.text, out)?;
        out.push_str(&format!("</{}>", w.q("p")));
        Ok(())
    }

    /// The start tag of the element that marks a tracked change, with an id
    /// of its own.
    fn revision_tag(&self, name: &str, r: &Revision) -> Result<String, Error> {
        let w = &self.w;
        let (id, author, date) = (w.q("id"), w.q("author"), w.q("date"));
        let new = self.shared.next_id(self.file).to_string();
        if let Some(o) = &r.origin {
            let attrs = [
                (id, Some(new)),
                (author, Some(r.author.clone())),
                (date, r.date.clone()),
            ];
            let tag = xml::set_attrs(o, &attrs, "tracked change")?;
            return Ok(format!(
                "<{}{}",
                w.q(name),
                &tag[1 + xml::tag_name(&tag).len()..]
            ));
        }
        let mut s = format!(
            "<{} {id}=\"{new}\" {author}=\"{}\"",
            w.q(name),
            xml::escape_attr(&r.author)
        );
        if let Some(d) = &r.date {
            s.push_str(&format!(" {date}=\"{}\"", xml::escape_attr(d)));
        }
        s.push('>');
        Ok(s)
    }

    /// An empty element that marks what it is in as changed.
    fn revision_mark(&self, name: &str, r: &Revision) -> Result<Edit, Error> {
        let tag = self.revision_tag(name, r)?;
        let tag = format!("{}/>", tag.trim_end_matches('>'));
        Ok(Edit::Element(tag))
    }

    /// A tracked change of formatting around the old properties.
    fn change(&self, name: &str, r: &Revision, old: &str, empty: &str) -> Result<String, Error> {
        let w = &self.w;
        let bare = format!("<{}/>", w.q(empty));
        let old = if old.is_empty() { &bare } else { old };
        Ok(format!(
            "{}{old}</{}>",
            self.revision_tag(name, r)?,
            w.q(name)
        ))
    }

    /// The `w:rPr` of a run with its tracked change of formatting.
    fn rpr(&self, f: &CharFormat) -> Result<String, Error> {
        let rpr = props::write_rpr(f, &self.w, self.doc)?;
        let Some(c) = &f.change else {
            return Ok(rpr);
        };
        let old = props::write_rpr(&c.old, &self.w, self.doc)?;
        let change = self.change("rPrChange", &c.revision, &old, "rPr")?;
        self.patch_rpr(&rpr, vec![("rPrChange", Edit::Element(change))])
    }

    fn patch_rpr(&self, rpr: &str, edits: Vec<(&str, Edit)>) -> Result<String, Error> {
        let base = (!rpr.is_empty()).then_some(rpr);
        let w = &self.w;
        props::patch(base, &w.q("rPr"), w, props::RPR_ORDER, edits, "rPr")
    }

    /// The `w:rPr` of a paragraph mark.
    fn mark_rpr(&self, f: &CharFormat) -> Result<String, Error> {
        let mut edits = Vec::new();
        for (r, names) in [
            (&f.inserted, ["ins", "moveTo"]),
            (&f.deleted, ["del", "moveFrom"]),
        ] {
            if let Some(r) = r {
                let name = names[usize::from(r.moved)];
                edits.push((name, self.revision_mark(name, r)?));
            }
        }
        let rpr = self.rpr(f)?;
        match edits.is_empty() {
            true => Ok(rpr),
            false => self.patch_rpr(&rpr, edits),
        }
    }

    /// Writes runs and objects. A link goes around tracked insertions, and
    /// those around deletions.
    fn runs(&mut self, text: &RichText, out: &mut String) -> Result<(), Error> {
        let mut link: Option<&Link> = None;
        // Tracked changes that are open, with their end tags.
        let mut open: [Option<(&Revision, String)>; 2] = [None, None];
        let mut at = 0;
        let mut object = 0;
        for span in &text.spans {
            let s = &text.text[at..at + span.len];
            at += span.len;
            let f = &span.format;
            let want = [f.inserted.as_deref(), f.deleted.as_deref()];
            let same = |i: usize| open[i].as_ref().map(|o| o.0) == want[i];
            let new_link = f.link.as_ref() != link;
            let from = if new_link || !same(0) {
                0
            } else if !same(1) {
                1
            } else {
                2
            };
            for o in open[from..].iter_mut().rev() {
                if let Some((_, end)) = o.take() {
                    out.push_str(&end);
                }
            }
            if new_link {
                if link.is_some() {
                    out.push_str(&format!("</{}>", self.w.q("hyperlink")));
                }
                if let Some(l) = &f.link {
                    out.push_str(&self.hyperlink_tag(l)?);
                }
                link = f.link.as_ref();
            }
            for i in from..2 {
                if let Some(r) = want[i] {
                    let name = [["ins", "moveTo"], ["del", "moveFrom"]][i][usize::from(r.moved)];
                    out.push_str(&self.revision_tag(name, r)?);
                    open[i] = Some((r, format!("</{}>", self.w.q(name))));
                }
            }
            for (k, piece) in s.split(OBJECT).enumerate() {
                if k > 0 {
                    match text.objects.get(object) {
                        Some(Inline::Opaque(o)) if o.is_equation() => {
                            let alone = crate::equation::is_alone(&text.text, object);
                            out.push_str(&self.equation(&o.raw, f, alone)?);
                        }
                        Some(Inline::Opaque(o)) => {
                            let markup = self.object(o, f)?;
                            out.push_str(&self.deleted_names(markup, struck(f)));
                        }
                        Some(Inline::Image(i)) => out.push_str(&match i.stands.as_deref() {
                            Some(stands) => self.special(i, stands, f)?,
                            None => self.image(i, f)?,
                        }),
                        Some(Inline::Shape(s)) => out.push_str(&self.shape(s, f)?),
                        Some(Inline::Control(c)) => out.push_str(&self.control(c, f)?),
                        Some(Inline::Watermark(m)) => out.push_str(&self.watermark(m, f)?),
                        None => {}
                    }
                    object += 1;
                }
                if !piece.is_empty() {
                    self.text_run(piece, f, out)?;
                }
            }
        }
        for (_, end) in open.into_iter().rev().flatten() {
            out.push_str(&end);
        }
        if link.is_some() {
            out.push_str(&format!("</{}>", self.w.q("hyperlink")));
        }
        Ok(())
    }

    /// An object that is not a picture.
    fn object(&mut self, o: &Opaque, f: &CharFormat) -> Result<String, Error> {
        if let Some(field) = o.page_field() {
            return self.page_field(field, o, f);
        }
        if let Some(a) = o.anchor() {
            return self.anchor(a, o, f);
        }
        if o.kind == NOTE_NUMBER && o.raw.is_empty() {
            let name = match self.story {
                Container::Note(n) if n.kind == NoteKind::Footnote => "footnoteRef",
                Container::Note(_) => "endnoteRef",
                _ => return Ok(String::new()),
            };
            return self.run_around(&format!("<{}/>", self.w.q(name)), f);
        }
        if !o.raw.starts_with('<') {
            if o.kind == FIELD_END {
                return self.run_around(&self.field_mark("end"), f);
            }
            if o.kind == BOOKMARK {
                return self.bookmark(&o.raw);
            }
            if let Some(code) = o.nested_code() {
                let mut out = String::new();
                for part in self.field_code(&code) {
                    out.push_str(&self.run_around(&part, f)?);
                }
                return Ok(out);
            }
        }
        let mut raw = self.kept(&o.raw)?;
        let run =
            raw.starts_with(&format!("<{}", self.w.q("r"))) && xml::tag_name(&raw) == self.w.q("r");
        if run && f.change.is_none() && raw.contains("rPrChange") {
            raw = self.settled(&raw);
        }
        Ok(raw)
    }

    pub(crate) fn field_mark(&self, kind: &str) -> String {
        let w = &self.w;
        format!("<{} {}=\"{kind}\"/>", w.q("fldChar"), w.q("fldCharType"))
    }

    /// A marker of a bookmark that was made here, from its short form.
    fn bookmark(&self, raw: &str) -> Result<String, Error> {
        let w = &self.w;
        let tag = format!("<{raw}/>");
        let attrs = xml::tag_attrs(&tag, "bookmark")?;
        let id = xml::get(&attrs, "id").and_then(|i| i.parse().ok());
        let id = self.shared.bookmark_id(self.file, id.unwrap_or(0));
        let id = format!("{}=\"{id}\"", w.q("id"));
        Ok(match xml::get(&attrs, "name") {
            Some(name) => format!(
                "<{} {id} {}=\"{}\"/>",
                w.q("bookmarkStart"),
                w.q("name"),
                xml::escape_attr(name)
            ),
            None => format!("<{} {id}/>", w.q("bookmarkEnd")),
        })
    }

    /// A run around `inner`.
    fn run_around(&self, inner: &str, f: &CharFormat) -> Result<String, Error> {
        let tag = props::run_tag(f, &self.w);
        Ok(format!("{tag}{}{inner}</{}>", self.rpr(f)?, self.w.q("r")))
    }

    /// Runs without their tracked changes of formatting.
    fn settled(&self, raw: &str) -> String {
        let Ok(tree) = xml::Tree::parse(raw, 0..raw.len(), "run") else {
            return raw.to_string();
        };
        let cut = tree.nodes.iter().filter(|n| n.is(self.w.p(), "rPrChange"));
        let cut = cut.map(|n| (n.range(), String::new())).collect();
        xml::splice(raw, cut)
    }

    /// The anchor of a comment or note. It is left out where it means
    /// nothing: its comment is gone, it was copied, or it is in a part that
    /// cannot refer to such.
    fn anchor(&mut self, a: Anchor, o: &Opaque, f: &CharFormat) -> Result<String, Error> {
        let read = o.raw.starts_with('<');
        let target = match a {
            Anchor::Note(n) => Container::Note(n),
            Anchor::Comment(c) | Anchor::CommentStart(c) | Anchor::CommentEnd(c) => {
                if !self.anchors.insert(a) {
                    return Ok(String::new());
                }
                Container::Comment(c)
            }
        };
        let known = !read || self.file.stories.has(target);
        let fits = match (self.story, target) {
            (Container::Body, _) | (Container::Note(_), Container::Comment(_)) => true,
            _ => read && holds_markup(self.source, &o.raw),
        };
        if !fits || (known && self.doc.children(target).is_none()) {
            return Ok(String::new());
        }
        if read {
            return self.kept(&o.raw);
        }
        let w = &self.w;
        let element = |name: &str| format!("<{} {}=\"{}\"/>", w.q(name), w.q("id"), a.id());
        match a {
            Anchor::CommentStart(_) => Ok(element("commentRangeStart")),
            Anchor::CommentEnd(_) => Ok(element("commentRangeEnd")),
            Anchor::Comment(_) => self.run_around(&element("commentReference"), f),
            Anchor::Note(n) => self.run_around(
                &element(match n.kind {
                    NoteKind::Footnote => "footnoteReference",
                    NoteKind::Endnote => "endnoteReference",
                }),
                f,
            ),
        }
    }

    /// Kept runs with the element names that deleted text has, or that
    /// other text has. Runs with changes or text boxes in them stay.
    fn deleted_names(&self, raw: String, deleted: bool) -> String {
        let w = &self.w;
        let names = [("t", "delText"), ("instrText", "delInstrText")];
        let wanted = |(plain, del): (&str, &str)| match deleted {
            true => (w.q(plain), w.q(del)),
            false => (w.q(del), w.q(plain)),
        };
        let found = |name: &str| {
            let at = raw.find(&format!("</{name}>"));
            at.is_some() || raw.contains(&format!("<{name}/>"))
        };
        if !names.iter().any(|n| found(&wanted(*n).0))
            || raw.contains("txbxContent")
            || ["ins", "del", "moveTo", "moveFrom"]
                .iter()
                .any(|n| raw.contains(&format!("<{} ", w.q(n))))
        {
            return raw;
        }
        let mut out = raw;
        for n in names {
            let (from, to) = wanted(n);
            for (open, close) in [("<", ">"), ("<", " "), ("<", "/>"), ("</", ">")] {
                out = out.replace(
                    &format!("{open}{from}{close}"),
                    &format!("{open}{to}{close}"),
                );
            }
        }
        out
    }

    /// A PAGE or NUMPAGES field: its own markup, in the format it has now,
    /// or a new complex field.
    fn page_field(&self, field: PageField, o: &Opaque, f: &CharFormat) -> Result<String, Error> {
        let w = &self.w;
        let raw = &*o.raw;
        let rpr = self.rpr(f)?;
        if raw.is_empty() {
            let code = match field {
                PageField::Page => "PAGE",
                PageField::PageCount => "NUMPAGES",
            };
            let shown = if o.text.is_empty() { "1" } else { &o.text };
            let mark = |kind: &str| self.field_mark(kind);
            let (i, t) = (w.q("instrText"), w.q("t"));
            let run = props::run_tag(f, w);
            let parts = [
                mark("begin"),
                format!("<{i} xml:space=\"preserve\"> {code} </{i}>"),
                mark("separate"),
                format!("<{t}>{}</{t}>", xml::escape_text(shown)),
                mark("end"),
            ];
            return Ok(parts
                .iter()
                .map(|p| format!("{run}{rpr}{p}</{}>", w.q("r")))
                .collect());
        }
        let Ok(tree) = xml::Tree::parse(raw, 0..raw.len(), "field") else {
            return Ok(raw.to_string());
        };
        let runs: Vec<usize> = (0..tree.nodes.len())
            .filter(|i| tree.nodes[*i].is(w.p(), "r"))
            .collect();
        if runs.is_empty() {
            return Ok(raw.to_string());
        }
        let old = tree.child(field_format_run(&tree, &runs, w), w.p(), "rPr");
        let was = match old {
            Some(r) => props::read_rpr(tree.nodes[r].text(raw), w, "field")?,
            None => CharFormat::default(),
        };
        let now = CharFormat {
            link: None,
            origin: None,
            ..f.untracked()
        };
        if was == now && raw.contains("rPrChange") == f.change.is_some() {
            return Ok(raw.to_string());
        }
        let edits = runs
            .iter()
            .map(|i| {
                let at = tree.nodes[*i].tag_end;
                let range = tree
                    .child(*i, w.p(), "rPr")
                    .map_or(at..at, |r| tree.nodes[r].range());
                (range, rpr.clone())
            })
            .collect();
        Ok(xml::splice(raw, edits))
    }

    /// Markup kept from the file. If it came from another part, the
    /// relationships it uses are added to this one.
    fn kept(&mut self, raw: &str) -> Result<String, Error> {
        let file = self.file;
        let pattern = |s: &Source| s.r.as_ref().map(|r| format!(" {r}:"));
        let linked = file.link_marks.iter().any(|m| raw.contains(m));
        if !linked || holds_markup(self.source, raw) {
            return Ok(raw.to_string());
        }
        for from in file.sources() {
            let Some(pattern) = pattern(from) else {
                continue;
            };
            if !raw.contains(&pattern) || !holds_markup(from, raw) {
                continue;
            }
            let rels = self.package.relationships(Some(&from.part))?;
            let mut out = String::new();
            let mut rest = raw;
            while let Some(i) = rest.find(&pattern) {
                let (before, attr) = rest.split_at(i + pattern.len());
                out.push_str(before);
                rest = attr;
                let name = attr
                    .find(|c: char| !c.is_ascii_alphanumeric())
                    .unwrap_or(attr.len());
                let Some(value) = attr[name..].strip_prefix("=\"") else {
                    continue;
                };
                let Some((id, after)) = value.split_once('"') else {
                    continue;
                };
                if let Some(rel) = rels.iter().find(|r| r.id == id) {
                    let new = self.copy_rel(from, rel)?;
                    out.push_str(&format!("{}=\"{new}\"", &attr[..name]));
                    rest = &rest[rest.len() - after.len()..];
                }
            }
            out.push_str(rest);
            return Ok(out);
        }
        Ok(raw.to_string())
    }

    /// The id under which this part has a relationship of another part.
    fn copy_rel(&mut self, from: &Source, rel: &Relationship) -> Result<String, Error> {
        let target = if rel.external {
            rel.target.clone()
        } else {
            resolve_target(Some(&from.part), &rel.target)?
        };
        let same = self.rels.iter().find(|r| {
            r.external == rel.external && r.rel_type == rel.rel_type && r.target == target
        });
        if let Some(r) = same {
            return Ok(r.id.clone());
        }
        let part = Some(self.source.part.as_str());
        let id = self.package.unused_relationship_id(part)?;
        let new = Relationship {
            id: id.clone(),
            target,
            ..rel.clone()
        };
        self.package.add_relationship(part, new.clone())?;
        self.rels.push(new);
        Ok(id)
    }

    fn text_run(&self, s: &str, f: &CharFormat, out: &mut String) -> Result<(), Error> {
        let w = &self.w;
        out.push_str(&props::run_tag(f, w));
        out.push_str(&self.rpr(f)?);
        let mut buf = String::new();
        let flush = |buf: &mut String, out: &mut String| {
            if buf.is_empty() {
                return;
            }
            let t = w.q(if struck(f) { "delText" } else { "t" });
            let preserve = buf.starts_with(' ') || buf.ends_with(' ') || buf.contains("  ");
            let space = if preserve {
                " xml:space=\"preserve\""
            } else {
                ""
            };
            out.push_str(&format!("<{t}{space}>{}</{t}>", xml::escape_text(buf)));
            buf.clear();
        };
        for c in s.chars() {
            let element = match c {
                TAB => format!("<{}/>", w.q("tab")),
                LINE_BREAK => format!("<{}/>", w.q("br")),
                PAGE_BREAK => format!("<{} {}=\"page\"/>", w.q("br"), w.q("type")),
                COLUMN_BREAK => format!("<{} {}=\"column\"/>", w.q("br"), w.q("type")),
                WRAP_BREAK => format!(
                    "<{} {}=\"textWrapping\" {}=\"all\"/>",
                    w.q("br"),
                    w.q("type"),
                    w.q("clear")
                ),
                '\u{2011}' => format!("<{}/>", w.q("noBreakHyphen")),
                '\u{AD}' => format!("<{}/>", w.q("softHyphen")),
                c => {
                    buf.push(c);
                    continue;
                }
            };
            flush(&mut buf, out);
            out.push_str(&element);
        }
        flush(&mut buf, out);
        out.push_str(&format!("</{}>", w.q("r")));
        Ok(())
    }

    /// The prefix for `r:id` attributes, and a declaration if the root
    /// does not bind one.
    fn r_attr(&self) -> (String, String) {
        match &self.r {
            Some(p) => (p.clone(), String::new()),
            None => ("r".into(), format!(" xmlns:r=\"{REL_NS}\"")),
        }
    }

    fn hyperlink_tag(&mut self, l: &Link) -> Result<String, Error> {
        let w = self.w.clone();
        let mut s = format!("<{}", w.q("hyperlink"));
        if let Some(url) = &l.url {
            let id = self.link_rel(url)?;
            let (r, decl) = self.r_attr();
            s.push_str(&format!("{decl} {r}:id=\"{}\"", xml::escape_attr(&id)));
        }
        if let Some(a) = &l.anchor {
            s.push_str(&format!(" {}=\"{}\"", w.q("anchor"), xml::escape_attr(a)));
        }
        if let Some(t) = &l.tooltip {
            s.push_str(&format!(" {}=\"{}\"", w.q("tooltip"), xml::escape_attr(t)));
        }
        s.push_str(&format!(" {}=\"1\">", w.q("history")));
        Ok(s)
    }

    fn add_rel(&mut self, rel_type: &str, target: &str, external: bool) -> Result<String, Error> {
        let part = self.source.part.clone();
        let id = self.package.unused_relationship_id(Some(&part))?;
        let rel = Relationship {
            id: id.clone(),
            rel_type: format!("{REL_BASE}{rel_type}"),
            target: target.to_string(),
            external,
        };
        self.package.add_relationship(Some(&part), rel.clone())?;
        self.rels.push(rel);
        Ok(id)
    }

    fn link_rel(&mut self, url: &str) -> Result<String, Error> {
        if let Some(r) = self
            .rels
            .iter()
            .find(|r| r.external && r.rel_type.ends_with("/hyperlink") && r.target == url)
        {
            return Ok(r.id.clone());
        }
        self.add_rel("hyperlink", url, true)
    }

    /// The tracked change `name` with the properties `props` from the
    /// origin before it.
    fn table_change(&self, name: &str, props: &str, c: &TableChange) -> Result<Edit, Error> {
        let old = match &c.origin {
            Some(o) => {
                let root = xml::root(o, props)?;
                let kids = xml::children(o, &root, props)?;
                let old = kids.iter().find(|k| k.is(self.w.p(), props));
                old.map_or("", |k| k.text(o))
            }
            None => "",
        };
        let change = self.change(name, &c.revision, old, props)?;
        Ok(Edit::Element(change))
    }

    /// Edits the properties `props` in what stands before the content of a
    /// table or row. They go after the element `after` when new.
    fn patch_head(
        &self,
        head: &str,
        props: &str,
        after: &str,
        order: &[&str],
        edits: Vec<(&str, Edit)>,
    ) -> Result<String, Error> {
        if edits.is_empty() {
            return Ok(head.to_string());
        }
        let w = &self.w;
        let kids = xml::elements(head, 0..head.len(), props)?;
        let old = kids.iter().find(|k| k.is(w.p(), props));
        let base = old.map(|k| k.text(head));
        let new = props::patch(base, &w.q(props), w, order, edits, props)?;
        let at = kids.iter().find(|k| k.is(w.p(), after));
        let at = at.map_or(0, |k| k.end);
        let range = old.map_or(at..at, |k| k.range());
        Ok(xml::splice(head, vec![(range, new)]))
    }

    fn table(&mut self, t: &Table, out: &mut String) -> Result<(), Error> {
        let w = self.w.clone();
        let grid_xml = |grid: &[Twips]| {
            let mut s = format!("<{}>", w.q("tblGrid"));
            for g in grid {
                s.push_str(&format!("<{} {}=\"{g}\"/>", w.q("gridCol"), w.q("w")));
            }
            s.push_str(&format!("</{}>", w.q("tblGrid")));
            s
        };
        match &t.origin {
            Some(o) => {
                let root = xml::root(o, "table")?;
                let mut inner = o[root.inner()].to_string();
                if read_grid(o, &w, "table")? != t.grid {
                    let kids = xml::children(o, &root, "table")?;
                    let shift = root.tag_end;
                    let new = grid_xml(&t.grid);
                    inner = match kids.iter().find(|k| k.is(w.p(), "tblGrid")) {
                        Some(g) => xml::splice(&inner, vec![(g.start - shift..g.end - shift, new)]),
                        None => {
                            let at = kids
                                .iter()
                                .find(|k| k.is(w.p(), "tblPr"))
                                .map_or(0, |k| k.end - shift);
                            xml::splice(&inner, vec![(at..at, new)])
                        }
                    };
                }
                if let Some(c) = t.change() {
                    let edit = self.table_change("tblPrChange", "tblPr", c)?;
                    let edits = vec![("tblPrChange", edit)];
                    inner = self.patch_head(&inner, "tblPr", "", &["tblPrChange"], edits)?;
                    if let Some(grid) = &c.grid {
                        let name = w.q("tblGridChange");
                        let id = self.shared.next_id(self.file);
                        let old = grid_xml(grid);
                        let old = format!("<{name} {}=\"{id}\">{old}</{name}>", w.q("id"));
                        let edits = vec![("tblGridChange", Edit::Element(old))];
                        let order = ["tblGridChange"];
                        inner = self.patch_head(&inner, "tblGrid", "tblPr", &order, edits)?;
                    }
                }
                out.push_str(&xml::open_tag(root.tag(o)));
                out.push_str(&inner);
            }
            None => {
                let border = |side: &str| {
                    format!(
                        "<{} {}=\"single\" {}=\"4\" {}=\"0\" {}=\"auto\"/>",
                        w.q(side),
                        w.q("val"),
                        w.q("sz"),
                        w.q("space"),
                        w.q("color")
                    )
                };
                let borders: String = ["top", "left", "bottom", "right", "insideH", "insideV"]
                    .iter()
                    .map(|s| border(s))
                    .collect();
                out.push_str(&format!(
                    "<{tbl}><{pr}><{tw} {ww}=\"0\" {wt}=\"auto\"/><{b}>{borders}</{b}><{look} {val}=\"04A0\"/></{pr}>{grid}",
                    tbl = w.q("tbl"),
                    pr = w.q("tblPr"),
                    tw = w.q("tblW"),
                    ww = w.q("w"),
                    wt = w.q("type"),
                    b = w.q("tblBorders"),
                    look = w.q("tblLook"),
                    val = w.q("val"),
                    grid = grid_xml(&t.grid),
                ));
            }
        }
        for row in &t.rows {
            let mut edits = Vec::new();
            if let Some(r) = row.inserted() {
                edits.push(("ins", self.revision_mark("ins", r)?));
            }
            if let Some(r) = row.deleted() {
                edits.push(("del", self.revision_mark("del", r)?));
            }
            if let Some(c) = row.change() {
                let edit = self.table_change("trPrChange", "trPr", c)?;
                edits.push(("trPrChange", edit));
            }
            let (open, head) = match &row.origin {
                Some(o) => {
                    let root = xml::root(o, "row")?;
                    (xml::open_tag(root.tag(o)), &o[root.inner()])
                }
                None => (format!("<{}>", w.q("tr")), ""),
            };
            out.push_str(&open);
            let order = ["ins", "del", "trPrChange"];
            out.push_str(&self.patch_head(head, "trPr", "tblPrEx", &order, edits)?);
            let mut column = 0usize;
            for cell in &row.cells {
                let width: Twips = t.grid.iter().skip(column).take(cell.span as usize).sum();
                column += cell.span as usize;
                self.cell(cell, width, out)?;
            }
            out.push_str(&format!("</{}>", w.q("tr")));
        }
        out.push_str(&format!("</{}>", w.q("tbl")));
        Ok(())
    }

    fn cell(&mut self, cell: &Cell, grid_width: Twips, out: &mut String) -> Result<(), Error> {
        let w = self.w.clone();
        let (open, tcpr_base) = match &cell.origin {
            Some(o) => {
                let root = xml::root(o, "cell")?;
                let tcpr = xml::children(o, &root, "cell")?
                    .into_iter()
                    .find(|k| k.is(w.p(), "tcPr"))
                    .map(|k| k.text(o).to_string());
                (xml::open_tag(root.tag(o)), tcpr)
            }
            None => (format!("<{}>", w.q("tc")), None),
        };
        let (span, merge, width) = match &tcpr_base {
            Some(t) => read_tcpr(t, &w, "cell")?,
            None => (1, None, None),
        };
        let mut edits = Vec::new();
        let new_width = cell.width.or(tcpr_base.is_none().then_some(grid_width));
        if new_width != width {
            edits.push((
                "tcW",
                match new_width {
                    Some(v) => Edit::Attrs(
                        vec![
                            (w.q("w"), Some(v.to_string())),
                            (w.q("type"), Some("dxa".into())),
                        ],
                        false,
                    ),
                    None => Edit::Remove,
                },
            ));
        }
        if cell.span != span {
            edits.push((
                "gridSpan",
                match cell.span {
                    1 => Edit::Remove,
                    s => Edit::Attrs(vec![(w.q("val"), Some(s.to_string()))], false),
                },
            ));
        }
        if cell.v_merge != merge {
            edits.push((
                "vMerge",
                match cell.v_merge {
                    None => Edit::Remove,
                    Some(VMerge::Restart) => {
                        Edit::Element(format!("<{} {}=\"restart\"/>", w.q("vMerge"), w.q("val")))
                    }
                    Some(VMerge::Continue) => Edit::Element(format!("<{}/>", w.q("vMerge"))),
                },
            ));
        }
        if let Some(t) = &cell.tracked {
            if let Some(r) = &t.inserted {
                edits.push(("cellIns", self.revision_mark("cellIns", r)?));
            }
            if let Some(r) = &t.deleted {
                edits.push(("cellDel", self.revision_mark("cellDel", r)?));
            }
            if let Some(c) = cell.change(TableLevel::Cell) {
                let edit = self.table_change("tcPrChange", "tcPr", c)?;
                edits.push(("tcPrChange", edit));
            }
        }
        out.push_str(&open);
        if tcpr_base.is_some() || !edits.is_empty() {
            let tcpr = props::patch(
                tcpr_base.as_deref(),
                &w.q("tcPr"),
                &w,
                TCPR_ORDER,
                edits,
                "tcPr",
            )?;
            out.push_str(&tcpr);
        }
        let trailing = self
            .source
            .origins
            .cell_trailing
            .get(&cell.id)
            .cloned()
            .unwrap_or(0..0);
        self.container(Container::Cell(cell.id), &cell.blocks, trailing, out)?;
        self.end_with_paragraph(&cell.blocks, out);
        out.push_str(&format!("</{}>", w.q("tc")));
        Ok(())
    }
}

/// Markup between blocks without the anchors of deleted comments.
fn without_gone(shared: &Shared, w: &W, markup: &str) -> String {
    if shared.gone.is_empty() || !markup.contains("commentRange") {
        return markup.to_string();
    }
    let nodes = xml::elements(markup, 0..markup.len(), "comments").unwrap_or_default();
    let cut = nodes
        .iter()
        .filter(|n| n.is(w.p(), "commentRangeStart") || n.is(w.p(), "commentRangeEnd"))
        .filter(|n| id_of(markup, n).is_some_and(|id| shared.gone.contains(&id)))
        .map(|n| (n.range(), String::new()));
    xml::splice(markup, cut.collect())
}

/// Whether a block and everything in it is as it was read from `source`.
pub(crate) fn unchanged(source: &Source, doc: &Doc, id: BlockId) -> bool {
    let Some(o) = source.origins.blocks.get(&id) else {
        return false;
    };
    match (doc.block(id), &o.snapshot) {
        (Some(Block::Paragraph(a)), Block::Paragraph(b)) => {
            (a == b || same_but_info(a, b))
                && same_break(source, o, doc, id)
                && a.text.objects.iter().all(|o| match o {
                    Inline::Shape(s) => {
                        let mut boxes = s.boxes().into_iter();
                        boxes.all(|b| unchanged_story(source, doc, Container::Box(b)))
                    }
                    _ => true,
                })
        }
        (Some(Block::Opaque(a)), Block::Opaque(b)) => a == b,
        (Some(Block::Table(a)), Block::Table(b)) => {
            a == b
                && a.rows
                    .iter()
                    .flat_map(|r| &r.cells)
                    .flat_map(|c| &c.blocks)
                    .all(|b| unchanged(source, doc, *b))
        }
        _ => false,
    }
}

/// Whether a paragraph of the body ends the section it ended in the file.
fn same_break(source: &Source, o: &OrigBlock, doc: &Doc, id: BlockId) -> bool {
    if doc.parent(id) != Some(Container::Body) {
        return true;
    }
    match (o.section(), doc.section_break(id)) {
        (None, None) => true,
        (Some(was), Some(now)) => {
            now.origin.as_deref() == Some(was)
                && read_page(was, &source.w, "sectPr").unwrap_or_default() == now.page
        }
        _ => false,
    }
}

/// A `w:cols` element.
fn columns(c: &Columns, w: &W) -> String {
    let mut s = format!("<{}", w.q("cols"));
    if c.count > 1 || c.own().is_some() {
        s.push_str(&format!(" {}=\"{}\"", w.q("num"), c.count));
    }
    if c.separator {
        s.push_str(&format!(" {}=\"1\"", w.q("sep")));
    }
    s.push_str(&format!(" {}=\"{}\"", w.q("space"), c.gap));
    let Some(own) = c.own() else {
        return s + "/>";
    };
    s.push_str(&format!(" {}=\"0\">", w.q("equalWidth")));
    for (i, c) in own.iter().enumerate() {
        s.push_str(&format!("<{} {}=\"{}\"", w.q("col"), w.q("w"), c.width));
        if i + 1 < own.len() {
            s.push_str(&format!(" {}=\"{}\"", w.q("space"), c.gap));
        }
        s.push_str("/>");
    }
    s + &format!("</{}>", w.q("cols"))
}

/// A `w:sectPr` without its header and footer references.
fn without_refs(sect: &str, w: &W) -> Result<String, Error> {
    let root = xml::root(sect, "sectPr")?;
    let kids = xml::children(sect, &root, "sectPr")?;
    let cut = kids
        .iter()
        .filter(|k| k.is(w.p(), "headerReference") || k.is(w.p(), "footerReference"))
        .map(|k| (k.range(), String::new()));
    Ok(xml::splice(sect, cut.collect()))
}

/// Whether only the comment's author, date or state differs, which is not
/// written in the paragraph.
fn same_but_info(a: &Paragraph, b: &Paragraph) -> bool {
    a.format.comment != b.format.comment
        && a.text == b.text
        && ParaFormat {
            comment: b.format.comment.clone(),
            ..a.format.clone()
        } == b.format
}

/// Whether the blocks of a story are as they were read from `source`.
pub(crate) fn unchanged_story(source: &Source, doc: &Doc, story: Container) -> bool {
    let orig = source.origins.containers.get(&story);
    let now = doc.children(story).unwrap_or_default();
    orig.map_or(&[][..], Vec::as_slice) == now && now.iter().all(|id| unchanged(source, doc, *id))
}

/// The highest id of a comment, note, bookmark or tracked change. Ids that
/// leave no room are not counted.
fn max_annotation_id(xml: &str) -> u64 {
    let ids = xml.match_indices("id=\"").filter_map(|(i, m)| {
        let rest = &xml[i + m.len()..];
        rest[..rest.find('"')?].parse::<u64>().ok()
    });
    ids.filter(|id| *id < 1 << 30).max().unwrap_or(0)
}

/// The borders of a page; sides that did not change keep their markup.
fn borders(base: Option<&str>, now: &PageBorders, was: &PageBorders, w: &W) -> Result<Edit, Error> {
    if now.is_empty() {
        return Ok(Edit::Remove);
    }
    let part = "sectPr";
    let name = w.q("pgBorders");
    let mut old = format!("<{name}/>");
    if let Some(b) = base {
        let root = xml::root(b, part)?;
        let kids = xml::children(b, &root, part)?;
        if let Some(n) = kids.iter().find(|n| n.is(w.p(), "pgBorders")) {
            old = n.text(b).to_string();
        }
    }
    let mut edits = Vec::new();
    for (i, side) in BORDER_SIDES.into_iter().enumerate() {
        let now = now.sides()[i];
        if now == was.sides()[i] {
            continue;
        }
        let edit = now.map_or(Edit::Remove, |b| {
            Edit::Element(props::border_tag(side, &b, w))
        });
        edits.push((side, edit));
    }
    let new = props::patch(Some(&old), &name, w, &BORDER_SIDES, edits, part)?;
    let mut attrs = Vec::new();
    if now.pages != was.pages {
        let pages = border_pages_name(now.pages).to_string();
        attrs.push((w.q("display"), Some(pages)));
    }
    if now.from_edge != was.from_edge {
        let from = if now.from_edge { "page" } else { "text" };
        attrs.push((w.q("offsetFrom"), Some(from.to_string())));
    }
    let root = xml::root(&new, part)?;
    let tag = xml::set_attrs(root.tag(&new), &attrs, part)?;
    Ok(Edit::Element(xml::splice(
        &new,
        vec![(root.start..root.tag_end, tag)],
    )))
}

/// Whether `raw` was read from this part as an object or opaque block.
fn holds_markup(source: &Source, raw: &str) -> bool {
    source.origins.blocks.values().any(|o| match &o.snapshot {
        Block::Opaque(o) => &*o.raw == raw,
        Block::Paragraph(p) => p.text.objects.iter().any(|i| {
            let from = match i {
                Inline::Opaque(o) => Some(&o.raw),
                Inline::Image(i) => i.origin.as_ref(),
                Inline::Shape(s) => s.origin.as_ref(),
                Inline::Control(c) => c.origin.as_ref(),
                Inline::Watermark(m) => m.origin.as_ref(),
            };
            from.is_some_and(|f| **f == *raw)
        }),
        Block::Table(_) => false,
    })
}

/// The highest `wp:docPr` id in a document, so new pictures get unique ids.
pub(crate) fn max_drawing_id(xml: &str) -> u64 {
    let mut max = 0;
    for (i, _) in xml.match_indices("docPr ") {
        let rest = &xml[i..];
        let tag = &rest[..rest.find('>').unwrap_or(rest.len())];
        if let Some(at) = tag.find(" id=\"") {
            let digits: String = tag[at + 5..]
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            max = max.max(digits.parse().unwrap_or(0));
        }
    }
    max
}

/// Whether text is written as deleted text. Text that was moved away is not:
/// Word calls a file with deleted text in a move corrupted.
fn struck(f: &CharFormat) -> bool {
    f.deleted.as_ref().is_some_and(|r| !r.moved)
}
