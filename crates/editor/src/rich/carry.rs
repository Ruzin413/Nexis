//! Text that goes to another document takes along what it uses: styles, lists,
//! notes, the text of shapes, pictures, charts and files.
//!
//! A copy is a small document of its own. Nothing in it points at the file it
//! came from, so it can be saved, read in another window and put anywhere.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use ed_model::doc::{
    Anchor, Block, BlockId, CharFormat, Container, Doc, Fragment, Inline, LINE_BREAK, Num, OBJECT,
    ParaFormat, Paragraph, RichText, Style, StyleKind, Table, workbook_key,
};
use ed_model::doc_ops::DocOp;
use ed_model::history::Document;
use ed_text::Shaper;

use super::DocEditor;
use super::core::Core;
use super::format::Clip;
use super::table_design::prefix;

/// Text boxes in shapes in text boxes, and so on.
const MOST_DEEP: usize = 16;

pub(super) struct Carrier<'d> {
    pub(super) from: &'d Doc,
    pub(super) to: &'d mut Doc,
    /// Both are of one document: lists have the numbers they had, and markup
    /// that points into the file still does.
    pub(super) same: bool,
    /// Markup stays, to be looked at again when it is known where it goes.
    pub(super) keep: bool,
    /// The markup of tables means the same in both.
    pub(super) markup: bool,
    pub(super) ops: Vec<DocOp>,
    pub(super) undo: Vec<DocOp>,
    pub(super) styles: HashMap<String, Option<String>>,
    pub(super) nums: HashMap<u32, Option<u32>>,
    pub(super) defs: HashMap<u32, u32>,
    pub(super) media: HashMap<String, String>,
    pub(super) deep: usize,
}

/// What a copy brings to a document.
struct Carried {
    /// To be done before the text comes, and what takes it back.
    ops: Vec<DocOp>,
    undo: Vec<DocOp>,
    blocks: Fragment,
}

/// Whether markup uses nothing but Word's own words: other names would have to
/// be declared, and relationships belong to one file.
pub(super) fn is_plain_markup(raw: &str) -> bool {
    let mut in_tag = false;
    let mut quote = None;
    let mut word = String::new();
    for c in raw.chars() {
        match (in_tag, quote) {
            (false, _) => in_tag = c == '<',
            (true, Some(q)) => {
                if c == q {
                    quote = None;
                }
            }
            (true, None) => match c {
                '"' | '\'' => quote = Some(c),
                ':' if !matches!(word.as_str(), "w" | "xml" | "xmlns") => return false,
                '>' => in_tag = false,
                _ => {}
            },
        }
        match c.is_ascii_alphanumeric() {
            true => word.push(c),
            false => word.clear(),
        }
    }
    true
}

impl<'d> Carrier<'d> {
    pub(super) fn new(from: &'d Doc, to: &'d mut Doc, (same, keep): (bool, bool)) -> Self {
        Carrier {
            markup: prefix(from) == "w:" && prefix(to) == "w:",
            from,
            to,
            same,
            keep,
            ops: Vec::new(),
            undo: Vec::new(),
            styles: HashMap::new(),
            nums: HashMap::new(),
            defs: HashMap::new(),
            media: HashMap::new(),
            deep: 0,
        }
    }
}

impl Carrier<'_> {
    pub(super) fn add(&mut self, op: DocOp) -> bool {
        match self.to.apply(&op) {
            Ok(back) => {
                self.undo.push(back);
                self.ops.push(op);
                true
            }
            Err(_) => false,
        }
    }

    /// The id that a style has here. One with the same name keeps the look it
    /// has here, as in Word; an unknown one comes in with those it is based on.
    pub(super) fn style(&mut self, id: &str) -> Option<String> {
        if let Some(known) = self.styles.get(id) {
            return known.clone();
        }
        let theirs = self.from.styles.get(id)?.clone();
        let name = theirs.name.to_lowercase();
        let mut own = self.to.styles.values();
        let own = own.find(|s| s.kind == theirs.kind && s.name.to_lowercase() == name);
        if let Some(own) = own.map(|s| s.id.clone()) {
            self.styles.insert(id.into(), Some(own.clone()));
            return Some(own);
        }
        let new = std::iter::once(id.to_string())
            .chain((1..).map(|n| format!("{id}{n}")))
            .find(|n| !self.to.styles.contains_key(n))?;
        // Before the others, for styles may name each other in a circle.
        self.styles.insert(id.into(), Some(new.clone()));
        let table = theirs.kind == StyleKind::Table && self.markup;
        let kept = theirs.origin.clone();
        let kept = kept.filter(|o| self.keep || table && is_plain_markup(o));
        let based_on = theirs.based_on.as_deref().and_then(|b| self.style(b));
        let mut para = self.para_format(&theirs.para);
        para.style = None;
        let style = Style {
            id: new.clone(),
            based_on: based_on.filter(|b| *b != new),
            next: None,
            is_default: false,
            para,
            chars: self.chars(&theirs.chars),
            origin: kept,
            ..theirs
        };
        let op = DocOp::SetStyle {
            id: new.clone(),
            style: Some(style),
        };
        if self.add(op) {
            return Some(new);
        }
        self.styles.insert(id.into(), None);
        None
    }

    pub(super) fn chars(&mut self, f: &CharFormat) -> CharFormat {
        CharFormat {
            style: f.style.as_deref().and_then(|s| self.style(s)),
            origin: f.origin.clone().filter(|_| self.keep),
            ..f.untracked()
        }
    }

    pub(super) fn para_format(&mut self, f: &ParaFormat) -> ParaFormat {
        let list = f.list.map(|n| if n == 0 { Some(0) } else { self.num(n) });
        let list = list.flatten();
        ParaFormat {
            style: f.style.as_deref().and_then(|s| self.style(s)),
            list_level: f.list_level.filter(|_| list.is_some() || f.list.is_none()),
            list,
            mark: None,
            change: None,
            comment: None,
            origin: f.origin.clone().filter(|_| self.keep),
            ..f.clone()
        }
    }

    pub(super) fn num(&mut self, num: u32) -> Option<u32> {
        if self.same && self.to.numbering.nums.contains_key(&num) {
            return Some(num);
        }
        if let Some(known) = self.nums.get(&num) {
            return *known;
        }
        self.nums.insert(num, None);
        let theirs = self.from.numbering.nums.get(&num)?.clone();
        let def = match self.defs.get(&theirs.abstract_id) {
            Some(def) => *def,
            None => {
                let mut def = self
                    .from
                    .numbering
                    .abstracts
                    .get(&theirs.abstract_id)?
                    .clone();
                // A list style only points to another definition.
                if def.levels.is_empty() {
                    let levels = (0..9).map_while(|l| self.from.list_level(num, l));
                    def.levels = levels.cloned().collect();
                }
                for l in &mut def.levels {
                    *l = self.level(l);
                }
                (def.style_link, def.origin) = (None, None);
                let own = &self.to.numbering.abstracts;
                let next = own.keys().next_back().map_or(0, |n| n.saturating_add(1));
                let id = theirs.abstract_id;
                let id = if own.contains_key(&id) { next } else { id };
                if !self.add(DocOp::SetAbstractNum { id, def: Some(def) }) {
                    return None;
                }
                self.defs.insert(theirs.abstract_id, id);
                id
            }
        };
        // The number it had, where that is free: then a copy finds its list
        // again in the document it is from.
        let nums = &self.to.numbering.nums;
        let next = nums.keys().next_back().map_or(1, |n| n.saturating_add(1));
        let id = if nums.contains_key(&num) {
            next.max(1)
        } else {
            num
        };
        let own: BTreeMap<_, _> = theirs
            .levels
            .iter()
            .map(|(n, l)| (*n, self.level(l)))
            .collect();
        let def = Num {
            abstract_id: def,
            levels: own,
            origin: None,
            ..theirs
        };
        let done = self.add(DocOp::SetNum { id, def: Some(def) });
        self.nums.insert(num, done.then_some(id));
        done.then_some(id)
    }

    fn level(&mut self, l: &ed_model::doc::Level) -> ed_model::doc::Level {
        let mut l = l.clone();
        // Styles here have numbers of their own, or none.
        (l.style, l.origin) = (None, None);
        (l.para.origin, l.chars.origin) = (None, None);
        l.chars.style = l.chars.style.as_deref().and_then(|s| self.style(s));
        l
    }

    /// The name that a picture or another file has here.
    fn file(&mut self, key: &str) -> Option<String> {
        if let Some(known) = self.media.get(key) {
            return Some(known.clone());
        }
        let theirs = self.from.media.get(key)?.clone();
        let book = workbook_key(key);
        let numbers = self.from.media.get(&book).cloned();
        // The same name may be another picture here, and the same picture have
        // another name.
        let is_it = |(k, m): (&String, &ed_model::doc::Media)| {
            *m == theirs && self.to.media.get(&workbook_key(k)) == numbers.as_ref()
        };
        let mut there = self.to.media.iter();
        let there = there.find(|m| is_it(*m)).map(|m| m.0.clone());
        let new = match there {
            Some(there) => there,
            None => {
                let ending = match theirs.is_chart() {
                    true => "chart.xml",
                    false => key.rsplit(['/', '.']).next().unwrap_or("bin"),
                };
                let new = self.to.new_media_key(ending, 0);
                let media = Some(theirs);
                let done = self.add(DocOp::SetMedia {
                    key: new.clone(),
                    media,
                });
                if !done {
                    return None;
                }
                if let Some(numbers) = numbers {
                    self.add(DocOp::SetMedia {
                        key: workbook_key(&new),
                        media: Some(numbers),
                    });
                }
                new
            }
        };
        self.media.insert(key.into(), new.clone());
        Some(new)
    }

    /// `Err` is what stands for an object that has to stay behind.
    fn object(&mut self, o: &Inline) -> Result<Inline, String> {
        let nothing = Err(String::new());
        match o {
            Inline::Image(i) => {
                let mut i = i.clone();
                let Some(key) = self.file(&i.media) else {
                    return Err(i.description);
                };
                i.media = key;
                if let Some(ed_model::doc::Stands::File(f)) = i.stands.as_deref() {
                    let Some(file) = self.file(&f.file) else {
                        return Err(i.description);
                    };
                    let mut f = f.clone();
                    f.file = file;
                    i.stands = Some(ed_model::doc::Stands::File(f).into());
                }
                if !self.keep {
                    i.origin = None;
                }
                Ok(Inline::Image(i))
            }
            Inline::Shape(s) => {
                let mut s = s.clone();
                if !self.keep {
                    s.origin = None;
                }
                if let Some(id) = s.text {
                    let new = self.to.new_box_id();
                    let done = self.story(Container::Box(id), Container::Box(new));
                    s.text = done.then_some(new);
                }
                if let Some(g) = &mut s.group {
                    let parts = std::mem::take(&mut g.parts);
                    for mut p in parts {
                        if let Ok(object) = self.object(&p.object) {
                            p.object = object;
                            g.parts.push(p);
                        }
                    }
                }
                Ok(Inline::Shape(s))
            }
            Inline::Control(c) => {
                let mut c = c.clone();
                if !self.keep {
                    c.origin = None;
                }
                Ok(Inline::Control(c))
            }
            Inline::Watermark(_) => nothing,
            Inline::Opaque(x) => match x.anchor() {
                Some(Anchor::Note(id)) => {
                    let free = |n: &u32| {
                        let new = ed_model::doc::NoteId { id: *n, ..id };
                        self.to.children(Container::Note(new)).is_none()
                    };
                    let Some(n) = (1..).find(free) else {
                        return nothing;
                    };
                    let new = ed_model::doc::NoteId { id: n, ..id };
                    match self.story(Container::Note(id), Container::Note(new)) {
                        true => Ok(Anchor::Note(new).inline()),
                        false => nothing,
                    }
                }
                // Remarks and bookmarks are there once.
                _ if o.is_marker() => nothing,
                _ if self.keep || x.is_equation() => Ok(o.clone()),
                _ if x.kind == ed_model::doc::NOTE_NUMBER => {
                    let mut x = x.clone();
                    x.raw = Arc::from("");
                    Ok(Inline::Opaque(x))
                }
                _ => match x.page_field() {
                    Some(field) => Ok(field.inline()),
                    None if self.markup && is_plain_markup(&x.raw) => Ok(o.clone()),
                    None => Err(x.text.replace('\n', " ")),
                },
            },
        }
    }

    /// The text of a note or shape. False when there is none.
    fn story(&mut self, from: Container, to: Container) -> bool {
        if self.deep >= MOST_DEEP {
            return false;
        }
        let ids = self.from.children(from).unwrap_or_default().to_vec();
        self.deep += 1;
        let mut blocks = Fragment::default();
        let source = self.from;
        blocks.top = self.blocks(&ids, &|id| source.block(id), &mut blocks.blocks);
        self.deep -= 1;
        if blocks.top.is_empty() {
            return false;
        }
        self.add(DocOp::InsertBlocks {
            parent: to,
            after: None,
            blocks,
        })
    }

    fn text(&mut self, r: &RichText) -> RichText {
        let mut out = RichText::default();
        let mut at = 0;
        let mut objects = r.objects.iter();
        for s in &r.spans {
            let run = &r.text[at..at + s.len];
            at += s.len;
            let look = self.chars(&s.format);
            let mut rest = run;
            while let Some(i) = rest.find(OBJECT) {
                out.push_str(&rest[..i], look.clone());
                rest = &rest[i + OBJECT.len_utf8()..];
                match objects.next().map(|o| self.object(o)) {
                    Some(Ok(o)) => out.push_object(o, look.clone()),
                    Some(Err(words)) => {
                        let fine = |c: &char| *c != OBJECT && *c != LINE_BREAK;
                        let words: String = words.chars().filter(fine).collect();
                        out.push_str(&words, look.clone());
                    }
                    None => {}
                }
            }
            out.push_str(rest, look);
        }
        out.normalize();
        out
    }

    fn paragraph(&mut self, p: &Paragraph) -> Paragraph {
        Paragraph {
            text: self.text(&p.text),
            format: self.para_format(&p.format),
        }
    }

    fn table(&mut self, t: &Table) -> Table {
        let mut t = t.clone();
        for c in t.rows.iter_mut().flat_map(|r| &mut r.cells) {
            c.id = self.to.new_cell_id();
            c.tracked = None;
        }
        let keep = self.keep;
        let fits = |o: &mut Option<Arc<str>>, markup: bool| {
            if !keep && !(markup && o.as_deref().is_some_and(is_plain_markup)) {
                *o = None;
            }
        };
        fits(&mut t.origin, self.markup);
        for r in &mut t.rows {
            fits(&mut r.origin, self.markup);
            r.cells
                .iter_mut()
                .for_each(|c| fits(&mut c.origin, self.markup));
        }
        // Its style may be called something else here.
        if let Some(o) = t.origin.take() {
            t.origin = Some(self.restyled(&o));
        }
        t
    }

    fn restyled(&mut self, markup: &Arc<str>) -> Arc<str> {
        let place = || {
            let tag = markup.find("tblStyle ")?;
            let end = tag + markup[tag..].find('>')?;
            let from = tag + markup[tag..end].find("val=\"")? + 5;
            let to = from + markup[from..end].find('"')?;
            Some((from, to))
        };
        let Some((from, to)) = place() else {
            return markup.clone();
        };
        match self.style(&markup[from..to]) {
            Some(new) => format!("{}{new}{}", &markup[..from], &markup[to..]).into(),
            None => markup.clone(),
        }
    }

    /// Copies of the blocks and of those in their cells, with new ids.
    pub(super) fn blocks<'b>(
        &mut self,
        ids: &[BlockId],
        block: &dyn Fn(BlockId) -> Option<&'b Block>,
        out: &mut Vec<(BlockId, Block)>,
    ) -> Vec<BlockId> {
        let mut top = Vec::with_capacity(ids.len());
        for id in ids {
            let new = match block(*id) {
                Some(Block::Paragraph(p)) => Block::Paragraph(self.paragraph(p)),
                Some(Block::Table(t)) => {
                    let mut t = self.table(t);
                    for c in t.rows.iter_mut().flat_map(|r| &mut r.cells) {
                        c.blocks = self.blocks(&c.blocks, block, out);
                    }
                    Block::Table(t)
                }
                Some(Block::Opaque(o)) if self.keep => Block::Opaque(o.clone()),
                Some(Block::Opaque(o)) => {
                    let text = o.text.replace(OBJECT, "");
                    let text = RichText::plain(&text, CharFormat::default());
                    Block::Paragraph(Paragraph {
                        text,
                        format: ParaFormat::default(),
                    })
                }
                None => continue,
            };
            let id = self.to.new_block_id();
            top.push(id);
            out.push((id, new));
        }
        top
    }
}

/// Copies of `blocks`, whose parts are in `from`, that fit `to`. What `to`
/// lacks is in it afterwards; `undo` takes it out again, from its last on.
fn carry(from: &Doc, blocks: &Fragment, to: &mut Doc, (same, keep): (bool, bool)) -> Carried {
    let mut c = Carrier::new(from, to, (same, keep));
    let own: HashMap<BlockId, &Block> = blocks.blocks.iter().map(|b| (b.0, &b.1)).collect();
    let mut out = Fragment::default();
    out.top = c.blocks(&blocks.top, &|id| own.get(&id).copied(), &mut out.blocks);
    Carried {
        ops: c.ops,
        undo: c.undo,
        blocks: out,
    }
}

/// Without styles of its own but for the usual ones, and without text.
fn shell(of: &Doc) -> Doc {
    let mut out = Doc::default();
    out.defaults = of.defaults.clone();
    out.theme = of.theme.clone();
    out.note_numbers = of.note_numbers.clone();
    out.compat_mode = of.compat_mode;
    out.adds_spacing = of.adds_spacing;
    // It tells what the markup calls things.
    out.page_origin = of.page_origin.clone();
    out.defaults.para.origin = None;
    out.defaults.chars.origin = None;
    for (id, s) in of.styles.iter().filter(|s| s.1.is_default) {
        let mut s = s.clone();
        (s.origin, s.based_on, s.next) = (None, None, None);
        (s.para.origin, s.chars.origin, s.para.list) = (None, None, None);
        out.styles.insert(id.clone(), s);
    }
    out
}

/// Whether there are notes or shapes with text, which a copy needs for itself.
pub fn has_stories(doc: &Doc) -> bool {
    fn told(o: &Inline) -> bool {
        match o {
            Inline::Shape(s) => {
                let parts = s.group.iter().flat_map(|g| &g.parts);
                s.text.is_some() || parts.map(|p| &p.object).any(told)
            }
            o => matches!(o.anchor(), Some(Anchor::Note(_))),
        }
    }
    let mut left: Vec<BlockId> = doc.body().to_vec();
    while let Some(id) = left.pop() {
        match doc.block(id) {
            Some(Block::Paragraph(p)) if p.text.objects.iter().any(told) => return true,
            Some(Block::Table(t)) => {
                left.extend(t.rows.iter().flat_map(|r| &r.cells).flat_map(|c| &c.blocks));
            }
            _ => {}
        }
    }
    false
}

/// `r` without the places of remarks and bookmarks, which are there once.
fn without_markers(r: &RichText) -> RichText {
    let marks = r.objects_at().filter(|(_, o)| o.is_marker());
    let marks: Vec<usize> = marks.map(|m| m.0).collect();
    let mut out = r.clone();
    for at in marks.into_iter().rev() {
        let rest = out.slice(at + OBJECT.len_utf8()..out.len());
        out = out.slice(0..at);
        out.append(rest);
    }
    out
}

impl<S: Shaper> Core<S> {
    /// The selected text, table cells and all, with the notes in it.
    fn selection_blocks(&self) -> Option<Fragment> {
        let (a, b) = self.ordered();
        if a == b {
            return None;
        }
        if let Some(blocks) = self.copy_blocks() {
            return Some(blocks);
        }
        let mut out = Fragment::default();
        for id in self.covered_paras(a.block, b.block) {
            let Some(p) = self.doc.paragraph(id) else {
                continue;
            };
            let from = if id == a.block { a.offset } else { 0 };
            let to = match id == b.block {
                true => b.offset,
                false => p.text.len(),
            };
            let p = Paragraph {
                text: without_markers(&p.text.slice(from..to)),
                format: p.format.clone(),
            };
            out.top.push(id);
            out.blocks.push((id, Block::Paragraph(p)));
        }
        (!out.top.is_empty()).then_some(out)
    }
}

/// `blocks` of `from` as a document of their own.
fn alone(from: &Doc, blocks: &Fragment, keep: bool) -> Option<Doc> {
    let mut out = shell(from);
    let carried = carry(from, blocks, &mut out, (false, keep));
    let body = DocOp::InsertBlocks {
        parent: Container::Body,
        after: None,
        blocks: carried.blocks,
    };
    out.apply(&body).ok()?;
    Some(out)
}

/// A copy as it can be saved: nothing in it needs the file it is from.
pub fn part_to_save(part: &Doc) -> Option<Doc> {
    let mut out = alone(part, &body_of(part), false)?;
    out.page_origin = None;
    Some(out)
}

impl<S: Shaper> DocEditor<S> {
    /// The selection as a document of its own, with all it needs. The last
    /// paragraph is cut short, as in [`Clip::paragraphs`].
    pub fn copy_along(&self) -> Option<Doc> {
        if self.in_equation() {
            return None;
        }
        let core = &self.core;
        let mut blocks = core.selection_blocks()?;
        if core.selects_all() && self.header_open().is_none() {
            // All of the text ends with the mark of its last paragraph.
            let id = core.doc.body().iter().map(|b| b.0).max().unwrap_or(0);
            let used = blocks.blocks.iter().map(|b| b.0.0).max().unwrap_or(0);
            let id = BlockId(id.max(used) + 1);
            blocks.top.push(id);
            let blank = Block::Paragraph(Paragraph::default());
            blocks.blocks.push((id, blank));
        }
        alone(&core.doc, &blocks, true)
    }

    /// Pastes what [`DocEditor::copy_along`] gave as one undo step. `same` says
    /// that it is from this document, whose lists it goes on with. False when
    /// it cannot be put here.
    pub fn paste_along(&mut self, part: &Doc, same: bool) -> bool {
        if self.in_equation() {
            return false;
        }
        self.history.end_merge();
        let carried = carry(part, &body_of(part), &mut self.core.doc, (same, same));
        let clip = clip_of(&carried.blocks);
        let mut plan = self.core.plan_paste(&clip);
        for op in carried.undo.iter().rev() {
            let _ = self.core.doc.apply(op);
        }
        plan.ops.splice(0..0, carried.ops);
        let done = self.run("Paste", None, plan).is_ok();
        self.core.composition = None;
        self.history.end_merge();
        done
    }
}

fn body_of(doc: &Doc) -> Fragment {
    fn collect(doc: &Doc, id: BlockId, out: &mut Vec<(BlockId, Block)>) {
        let Some(b) = doc.block(id) else { return };
        if let Block::Table(t) = b {
            let cells = t.rows.iter().flat_map(|r| &r.cells);
            cells
                .flat_map(|c| &c.blocks)
                .for_each(|b| collect(doc, *b, out));
        }
        out.push((id, b.clone()));
    }
    let mut out = Fragment {
        top: doc.body().to_vec(),
        blocks: Vec::new(),
    };
    for id in doc.body() {
        collect(doc, *id, &mut out.blocks);
    }
    out
}

/// The copy in the form that a paste within a document has.
fn clip_of(blocks: &Fragment) -> Clip {
    let own: HashMap<BlockId, &Block> = blocks.blocks.iter().map(|b| (b.0, &b.1)).collect();
    let tables = own.values().any(|b| matches!(b, Block::Table(_)));
    let paragraph = |b: &&Block| match b {
        Block::Paragraph(p) => Some(p.clone()),
        _ => None,
    };
    let paragraphs: Vec<Paragraph> = match tables {
        // Those of the cells too, for where only text can be.
        true => {
            let all = blocks.blocks.iter().map(|b| &b.1);
            all.filter_map(|b| paragraph(&b)).collect()
        }
        false => {
            let top = blocks.top.iter().filter_map(|id| own.get(id));
            top.filter_map(paragraph).collect()
        }
    };
    let text: Vec<&str> = paragraphs.iter().map(|p| p.text.text.as_str()).collect();
    let mut text = text.join("\n");
    text.retain(|c| c != OBJECT);
    Clip {
        text,
        paragraphs,
        blocks: tables.then(|| blocks.clone()),
        own_notes: true,
    }
}

/// The clip that a part stands for, to tell others what is in it.
pub(super) fn clip_of_part(part: &Doc) -> Clip {
    clip_of(&body_of(part))
}
