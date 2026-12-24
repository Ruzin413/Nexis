//! Two versions of a document as one with tracked changes.
//!
//! The newer version stays as it is, ids included; what only the older one
//! has comes back into it as deleted text. Accepting every change gives the
//! newer version, rejecting every change the older one, except for what
//! files cannot track: styles, headers only one of them has, page setup.
//!
//! Paragraphs are matched first, then the words of those that belong
//! together. Text that is gone in one place and new in another was moved.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

use crate::doc::*;
use crate::history::Document;

mod align;
mod waiting;

use align::{Item, Same, align, alike, common, tidy};

/// A paragraph with fewer words is not said to have moved: such ones are
/// often there twice.
const MOVED_WORDS: usize = 4;

/// Where a run of text, a paragraph mark or a row is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Side {
    Both,
    Old,
    New,
}

/// A word, a space, a sign or an object of a paragraph.
struct Token {
    id: u32,
    /// Where the markers right before it start.
    from: usize,
    start: usize,
    end: usize,
}

/// A paragraph taken apart.
struct Text<'a> {
    id: BlockId,
    para: &'a Paragraph,
    /// Where each run ends.
    ends: Vec<usize>,
    /// Where the objects are.
    objects: Vec<usize>,
    tokens: Vec<Token>,
}

impl<'a> Text<'a> {
    /// The runs in `range`, cut at objects: each object is on its own.
    fn runs(&self, range: Range<usize>) -> Vec<(Range<usize>, &'a CharFormat, Option<&'a Inline>)> {
        let mut out = Vec::new();
        let mut at = range.start;
        let mut span = self.ends.partition_point(|e| *e <= at);
        let mut object = self.objects.partition_point(|o| *o < at);
        while at < range.end {
            let Some(s) = self.para.text.spans.get(span) else {
                break;
            };
            let next = self.objects.get(object).copied().unwrap_or(usize::MAX);
            let (end, o) = match next == at {
                true => (at + OBJECT.len_utf8(), self.para.text.objects.get(object)),
                false => (self.ends[span].min(range.end).min(next), None),
            };
            object += usize::from(o.is_some());
            out.push((at..end, &s.format, o));
            at = end;
            while self.ends.get(span).is_some_and(|e| *e <= at) {
                span += 1;
            }
        }
        out
    }

    /// The end of the text before the markers at its end.
    fn last_from(&self) -> usize {
        self.tokens.last().map_or(0, |t| t.end)
    }
}

/// Numbers for words, the same for the same word in both documents.
#[derive(Default)]
struct Words<'a> {
    words: HashMap<&'a str, u32>,
    objects: HashMap<u64, u32>,
    /// By key in either document's media.
    media: HashMap<(bool, &'a str), u64>,
}

/// The first number of objects.
const OBJECTS: u32 = 1 << 30;
/// The number of the end of a paragraph.
const PARAGRAPH: u32 = u32::MAX;

fn hash(value: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    value.hash(&mut h);
    h.finish()
}

/// Whether `c` is part of a word. Vowel signs, the virama and joiners
/// belong to the letter before them.
fn in_word(c: char) -> bool {
    c.is_alphanumeric()
        || matches!(c, '\u{300}'..='\u{36F}' | '\u{200C}' | '\u{200D}')
        || (matches!(c, '\u{900}'..='\u{DFF}') && !matches!(c, '\u{964}' | '\u{965}' | '\u{970}'))
}

/// Characters of scripts without spaces, each of them a word.
fn stands_alone(c: char) -> bool {
    matches!(c, '\u{2E80}'..='\u{9FFF}' | '\u{AC00}'..='\u{D7AF}' | '\u{F900}'..='\u{FAFF}' | '\u{20000}'..='\u{3FFFF}')
}

/// The end of the word, spaces or sign that starts at `start`.
fn piece_end(text: &str, start: usize) -> usize {
    let mut rest = text[start..].char_indices().peekable();
    let Some((_, first)) = rest.next() else {
        return start;
    };
    let after = start + first.len_utf8();
    let spaces = first == ' ' || first == '\u{A0}';
    if !spaces && (!in_word(first) || stands_alone(first)) {
        return after;
    }
    while let Some((i, c)) = rest.next() {
        let goes_on = match spaces {
            true => c == ' ' || c == '\u{A0}',
            false => {
                let inner = matches!(c, '\'' | '\u{2019}' | '\u{AD}');
                in_word(c) && !stands_alone(c)
                    || inner && rest.peek().is_some_and(|(_, n)| in_word(*n))
            }
        };
        if !goes_on {
            return start + i;
        }
    }
    text.len()
}

impl<'a> Words<'a> {
    /// What makes an object the same as another one, whatever its ids.
    fn object(&mut self, doc: &'a Doc, is_new: bool, o: &'a Inline) -> u64 {
        match o {
            Inline::Image(i) => {
                let picture = self.media.entry((is_new, i.media.as_str()));
                let picture = *picture.or_insert_with(|| hash(doc.media.get(&i.media)));
                hash((picture, i.width, i.height, &i.crop, i.rotation, i.flip))
            }
            Inline::Shape(s) => {
                let parts = s.group.as_ref().map(|g| g.parts.len());
                hash((&s.form, s.width, s.height, s.rotation, s.flip, parts))
            }
            Inline::Control(c) => hash((&c.title, &c.tag, &c.text)),
            Inline::Watermark(_) => 0,
            Inline::Opaque(o) => match o.anchor() {
                Some(_) => hash(&o.kind),
                None if o.kind == NOTE_NUMBER || o.page_field().is_some() => hash(&o.kind),
                None => hash((&o.kind, &o.text, &o.raw)),
            },
        }
    }

    fn take_apart(&mut self, doc: &'a Doc, is_new: bool, id: BlockId) -> Option<Text<'a>> {
        let para = doc.paragraph(id)?;
        let text = para.text.text.as_str();
        let objects: Vec<usize> = para.text.objects_at().map(|(at, _)| at).collect();
        let mut sum = 0;
        let ends = para.text.spans.iter().map(|s| {
            sum += s.len;
            sum
        });
        let ends: Vec<usize> = ends.collect();
        // A tracked change ends a word: a new one stands right after the
        // one it replaces.
        let tracked = |f: &CharFormat| (f.inserted.is_some(), f.deleted.is_some());
        let cuts = para.text.spans.windows(2).zip(&ends);
        let cuts = cuts.filter(|(s, _)| tracked(&s[0].format) != tracked(&s[1].format));
        let mut cuts = cuts.map(|(_, end)| *end).peekable();
        let mut tokens = Vec::new();
        let (mut at, mut from, mut object) = (0, 0, 0);
        while at < text.len() {
            while cuts.next_if(|c| *c <= at).is_some() {}
            let end = piece_end(text, at);
            let end = cuts.peek().map_or(end, |c| end.min(*c));
            let word = if objects.get(object) == Some(&at) {
                let o = &para.text.objects[object];
                object += 1;
                if o.is_marker() || o.is_field_edge() {
                    at = end;
                    continue;
                }
                let key = self.object(doc, is_new, o);
                let n = self.objects.len() as u32;
                OBJECTS + *self.objects.entry(key).or_insert(n)
            } else {
                let n = self.words.len() as u32;
                *self.words.entry(&text[at..end]).or_insert(n)
            };
            tokens.push(Token {
                id: word,
                from,
                start: at,
                end,
            });
            (at, from) = (end, end);
        }
        Some(Text {
            id,
            para,
            ends,
            objects,
            tokens,
        })
    }

    /// The words of a paragraph, sorted; spaces and signs do not count.
    fn of(&mut self, text: &'a str) -> Vec<u32> {
        let mut out = Vec::new();
        let mut at = 0;
        while at < text.len() {
            let end = piece_end(text, at);
            let word = &text[at..end];
            if word.chars().next().is_some_and(in_word) {
                let n = self.words.len() as u32;
                out.push(*self.words.entry(word).or_insert(n));
            }
            at = end;
        }
        out.sort_unstable();
        out
    }

    fn block(&mut self, doc: &'a Doc, is_new: bool, id: BlockId) -> Item {
        match doc.block(id) {
            Some(Block::Paragraph(p)) => {
                let mut h = DefaultHasher::new();
                p.text.text.hash(&mut h);
                for o in &p.text.objects {
                    if !o.is_marker() {
                        self.object(doc, is_new, o).hash(&mut h);
                    }
                }
                Item {
                    key: h.finish(),
                    sort: 0,
                    blank: p.text.text.trim().is_empty(),
                    words: self.of(&p.text.text),
                }
            }
            Some(Block::Table(t)) => {
                let cells = t.rows.iter().flat_map(|r| &r.cells);
                let mut item = self.cells(doc, cells);
                item.sort = 1;
                item
            }
            Some(Block::Opaque(o)) => Item {
                key: hash((&o.kind, &o.text, &o.raw)),
                sort: 2,
                ..Item::default()
            },
            None => Item::default(),
        }
    }

    fn cells(&mut self, doc: &'a Doc, cells: impl Iterator<Item = &'a Cell>) -> Item {
        let mut h = DefaultHasher::new();
        let mut words = Vec::new();
        for c in cells {
            for b in doc.cell_paragraphs(c) {
                if let Some(p) = doc.paragraph(b) {
                    p.text.text.hash(&mut h);
                    words.extend(self.of(&p.text.text));
                }
            }
            0u8.hash(&mut h);
        }
        words.sort_unstable();
        Item {
            key: h.finish(),
            sort: 0,
            blank: words.is_empty(),
            words,
        }
    }
}

/// What stands in a container of the result.
enum Event {
    /// The paragraph, table or other block of the newer version as it is.
    Same(BlockId),
    Text(RichText),
    /// The end of a paragraph, whose text are the events before it.
    Mark {
        side: Side,
        id: BlockId,
        format: ParaFormat,
    },
}

/// Paragraphs that belong together, or one that has no other.
enum Step {
    Pair(Range<usize>, Range<usize>),
    Old(usize),
    New(usize),
}

struct Merger<'a> {
    old: &'a Doc,
    new: &'a Doc,
    /// The newer version, to which everything else comes.
    out: Doc,
    by: Arc<Revision>,
    moved: Arc<Revision>,
    /// Both have tracked changes of their own, which stay.
    combine: bool,
    words: Words<'a>,
    /// Containers that belong together and are still to be compared.
    todo: VecDeque<(Container, Container)>,
    moved_blocks: HashSet<(bool, BlockId)>,
    media: HashMap<String, String>,
    lists: HashMap<u32, u32>,
    /// The comments of the older one: their new ids, none for those that
    /// are in both.
    comments: HashMap<CommentId, Option<CommentId>>,
    styles: HashSet<String>,
}

/// Formatting without what does not show or belongs to a place.
fn look(f: &CharFormat) -> CharFormat {
    CharFormat {
        link: None,
        origin: None,
        ..f.untracked()
    }
}

fn para_look(f: &ParaFormat) -> ParaFormat {
    ParaFormat {
        origin: None,
        ..plain_para(f)
    }
}

fn plain_para(f: &ParaFormat) -> ParaFormat {
    ParaFormat {
        mark: None,
        change: None,
        comment: None,
        ..f.clone()
    }
}

fn is_tracked(f: &CharFormat) -> bool {
    f.inserted.is_some() || f.deleted.is_some()
}

impl<'a> Merger<'a> {
    // ---- Formatting ----

    fn by(&self, moved: bool) -> Option<Arc<Revision>> {
        Some(if moved { &self.moved } else { &self.by }.clone())
    }

    /// The format of text that only one of them has.
    fn only(&self, f: &CharFormat, side: Side, moved: bool) -> CharFormat {
        let mut f = f.clone();
        if self.combine && is_tracked(&f) {
            return f;
        }
        match side {
            Side::Old => f.deleted = self.by(moved),
            Side::New => f.inserted = self.by(moved),
            Side::Both => {}
        }
        f
    }

    /// The format of text that both have, `a` in the older one.
    fn both(&self, a: &CharFormat, b: &CharFormat) -> CharFormat {
        let mut f = b.clone();
        if self.combine {
            f.inserted = a.inserted.clone().or(f.inserted);
            f.deleted = a.deleted.clone().or(f.deleted);
            if f.change.is_some() {
                return f;
            }
            if a.change.is_some() {
                return CharFormat {
                    inserted: f.inserted,
                    deleted: f.deleted,
                    link: f.link,
                    ..a.clone()
                };
            }
        }
        if look(a) != look(b) {
            f.change = Some(Arc::new(FormatChange {
                revision: Revision::clone(&self.by),
                old: CharFormat {
                    link: None,
                    ..a.untracked()
                },
            }));
        }
        f
    }

    /// The format of a paragraph both have, and of its mark.
    fn both_paras(&mut self, a: &ParaFormat, b: &ParaFormat) -> ParaFormat {
        let a = self.para_format(a);
        let mut f = b.clone();
        if self.combine {
            let none = CharFormat::default();
            let (x, y) = (a.mark.as_deref(), b.mark.as_deref());
            let mut mark = y.unwrap_or(&none).clone();
            let x = x.unwrap_or(&none);
            mark.inserted = x.inserted.clone().or(mark.inserted);
            mark.deleted = x.deleted.clone().or(mark.deleted);
            f.mark = (mark != none).then(|| Arc::new(mark));
            if f.change.is_some() {
                return f;
            }
            if a.change.is_some() {
                return ParaFormat {
                    mark: f.mark,
                    comment: f.comment,
                    ..a
                };
            }
        }
        self.para_change(&mut f, &a);
        f
    }

    /// Notes in `f` that it was `a` before, if that looks different.
    fn para_change(&self, f: &mut ParaFormat, a: &ParaFormat) {
        if para_look(a) != para_look(f) {
            f.change = Some(Arc::new(ParaChange {
                revision: Revision::clone(&self.by),
                old: plain_para(a),
            }));
        }
    }

    fn mark(&self, f: &mut ParaFormat, side: Side, moved: bool) {
        let mark = f.mark.as_deref().cloned().unwrap_or_default();
        f.mark = Some(Arc::new(self.only(&mark, side, moved)));
    }

    // ---- What comes over from the older one ----

    fn style(&mut self, id: &str) {
        if !self.styles.insert(id.to_string()) || self.out.styles.contains_key(id) {
            return;
        }
        if let Some(s) = self.old.styles.get(id) {
            let mut s = s.clone();
            s.is_default = false;
            s.para = self.para_format(&s.para);
            for other in [s.based_on.clone(), s.next.clone()].into_iter().flatten() {
                self.style(&other);
            }
            self.out.styles.insert(id.to_string(), s);
        }
    }

    fn list(&mut self, id: u32) -> u32 {
        if id == 0 {
            return 0;
        }
        if let Some(known) = self.lists.get(&id) {
            return *known;
        }
        let (theirs, ours) = (&self.old.numbering, &self.new.numbering);
        let same = |id: &u32| {
            let (a, b) = (theirs.nums.get(id), ours.nums.get(id));
            a == b && {
                let of = |n: &Numbering| {
                    let def = n.abstracts.get(&n.nums.get(id)?.abstract_id)?;
                    Some(def.levels.clone())
                };
                of(theirs) == of(ours)
            }
        };
        let now = match theirs.nums.get(&id) {
            _ if same(&id) => id,
            None => id,
            Some(num) => {
                let numbering = &mut self.out.numbering;
                let mut num = num.clone();
                if let Some(def) = theirs.abstracts.get(&num.abstract_id) {
                    let free = numbering.abstracts.keys().last().map_or(0, |k| k + 1);
                    numbering.abstracts.insert(free, def.clone());
                    num.abstract_id = free;
                }
                let free = numbering.nums.keys().last().map_or(1, |k| k + 1);
                numbering.nums.insert(free, num);
                free
            }
        };
        self.lists.insert(id, now);
        now
    }

    fn char_format(&mut self, f: &CharFormat) -> CharFormat {
        if let Some(s) = &f.style {
            self.style(s);
        }
        f.clone()
    }

    fn para_format(&mut self, f: &ParaFormat) -> ParaFormat {
        let mut f = f.clone();
        f.list = f.list.map(|l| self.list(l));
        if let Some(s) = f.style.clone() {
            self.style(&s);
        }
        f
    }

    /// A copy of an object of the older one, or the text to put instead.
    fn object(&mut self, o: &Inline) -> Result<Inline, String> {
        // Links to other parts of the old file mean nothing in the new one.
        let linked = |raw: &str| raw.contains(" r:");
        match o {
            Inline::Image(i) => {
                let key = match self.media.get(&i.media) {
                    Some(k) => k.clone(),
                    None => {
                        let Some(bytes) = self.old.media.get(&i.media) else {
                            return Err(String::new());
                        };
                        let same = self.out.media.iter().find(|(_, m)| *m == bytes);
                        let key = same.map(|(k, _)| k.clone()).unwrap_or_else(|| {
                            let mut key = i.media.clone();
                            let mut n = 1;
                            while self.out.media.contains_key(&key) {
                                n += 1;
                                key = format!("old{n}-{}", i.media);
                            }
                            self.out.media.insert(key.clone(), bytes.clone());
                            key
                        });
                        self.media.insert(i.media.clone(), key.clone());
                        key
                    }
                };
                Ok(Inline::Image(Image {
                    media: key,
                    origin: None,
                    ..i.clone()
                }))
            }
            Inline::Shape(s) => {
                let mut s = s.clone();
                if s.origin.as_deref().is_some_and(linked) {
                    s.origin = None;
                }
                if let Some(id) = s.text {
                    let new = self.out.new_box_id();
                    self.copy_story(Container::Box(id), Container::Box(new));
                    s.text = self.out.boxes.contains_key(&new).then_some(new);
                }
                if s.group.is_some() {
                    self.copy_parts(&mut s)?;
                }
                Ok(Inline::Shape(s))
            }
            Inline::Opaque(x) => match x.anchor() {
                Some(Anchor::Note(id)) => {
                    let used = self.out.notes.keys().filter(|n| n.kind == id.kind);
                    let free = used.map(|n| n.id).max().unwrap_or(0) + 1;
                    let new = NoteId { id: free, ..id };
                    self.copy_story(Container::Note(id), Container::Note(new));
                    match self.out.notes.contains_key(&new) {
                        true => Ok(Anchor::Note(new).inline()),
                        false => Err(String::new()),
                    }
                }
                _ if linked(&x.raw) => Err(x.text.clone()),
                _ => Ok(o.clone()),
            },
            Inline::Control(_) | Inline::Watermark(_) => Ok(o.clone()),
        }
    }

    /// The texts and pictures of the parts of a group, for the new document.
    fn copy_parts(&mut self, s: &mut Shape) -> Result<(), String> {
        let mut parts = std::mem::take(&mut s.group).unwrap_or_default();
        for p in &mut parts.parts {
            p.object = self.object(&p.object)?;
        }
        s.group = Some(parts);
        Ok(())
    }

    /// Appends text of the older one, without what only marks a place.
    fn take(
        &mut self,
        out: &mut RichText,
        t: &Text,
        range: Range<usize>,
        paint: impl Fn(&Self, &CharFormat) -> CharFormat,
    ) {
        for (r, f, o) in t.runs(range) {
            let comment = o.and_then(|o| o.anchor()).filter(|_| self.combine);
            if let Some(a) = comment
                && let Anchor::Comment(id) | Anchor::CommentStart(id) | Anchor::CommentEnd(id) = a
            {
                let Some(Some(id)) = self.comments.get(&id).copied() else {
                    continue;
                };
                let new = match a {
                    Anchor::CommentStart(_) => Anchor::CommentStart(id),
                    Anchor::CommentEnd(_) => Anchor::CommentEnd(id),
                    _ => Anchor::Comment(id),
                };
                out.push_object(new.inline(), f.untracked());
                continue;
            }
            if o.is_some_and(|o| o.is_marker() || o.is_field_edge()) {
                continue;
            }
            let f = self.char_format(f);
            let f = paint(self, &f);
            match o.map(|o| self.object(o)) {
                None => out.push_str(&t.para.text.text[r], f),
                Some(Ok(o)) => out.push_object(o, f),
                Some(Err(words)) => out.push_str(&words, f),
            }
        }
    }

    /// Copies all of a story, a note for example, as it is.
    fn copy_story(&mut self, from: Container, to: Container) {
        let ids = self.old.children(from).unwrap_or_default().to_vec();
        let ids = self.copy_blocks(&ids, to, None);
        if !ids.is_empty()
            && let Some(kids) = self.out.children_mut(to)
        {
            *kids = ids;
        }
    }

    /// Copies blocks of the older one into the container `to`, without
    /// entering them there; as deleted ones with `Some(moved)`.
    fn copy_blocks(&mut self, ids: &[BlockId], to: Container, gone: Option<bool>) -> Vec<BlockId> {
        let old = self.old;
        let mut out = Vec::new();
        for (n, id) in ids.iter().enumerate() {
            let block = match old.block(*id) {
                Some(Block::Paragraph(_)) => {
                    let Some(t) = self.words.take_apart(old, false, *id) else {
                        continue;
                    };
                    let mut text = RichText::default();
                    self.take(&mut text, &t, 0..t.para.text.len(), |m, f| match gone {
                        Some(moved) => m.only(f, Side::Old, moved),
                        None => f.clone(),
                    });
                    let mut format = self.para_format(&t.para.format);
                    // The mark that ends a cell stays.
                    if let Some(moved) = gone.filter(|_| n + 1 < ids.len()) {
                        self.mark(&mut format, Side::Old, moved);
                    }
                    Block::Paragraph(Paragraph { text, format })
                }
                Some(Block::Table(t)) => {
                    let mut t = t.clone();
                    for row in &mut t.rows {
                        self.copy_row(row, gone);
                    }
                    Block::Table(t)
                }
                _ => continue,
            };
            out.push(self.put(to, block));
        }
        out
    }

    /// Gives a row of the older one cells of its own.
    fn copy_row(&mut self, row: &mut Row, gone: Option<bool>) {
        for cell in &mut row.cells {
            cell.id = self.out.new_cell_id();
            cell.blocks = self.copy_blocks(&cell.blocks, Container::Cell(cell.id), gone);
            if gone.is_some() {
                self.track_cell(cell, Side::Old);
            }
        }
    }

    fn track_cell(&self, cell: &mut Cell, side: Side) {
        if self.combine && (cell.inserted().is_some() || cell.deleted().is_some()) {
            return;
        }
        let by = self.by(false);
        cell.track(|t| match side {
            Side::Old => t.row_deleted = by,
            _ => t.row_inserted = by,
        });
    }

    /// Puts a block into the result, but not into the list of `to`.
    fn put(&mut self, to: Container, block: Block) -> BlockId {
        let id = self.out.new_block_id();
        if let Block::Table(t) = &block {
            for c in t.rows.iter().flat_map(|r| &r.cells) {
                self.out.cells.insert(c.id, id);
            }
        }
        self.out.nodes.insert(id, Node { parent: to, block });
        id
    }

    // ---- What only the newer one has ----

    /// The text in `range` of the newer one, whose tokens `added` are new.
    fn keep(
        &self,
        out: &mut RichText,
        t: &Text,
        range: Range<usize>,
        edges: &HashSet<usize>,
        paint: impl Fn(&CharFormat) -> CharFormat,
    ) {
        for (r, f, o) in t.runs(range) {
            match o {
                // Marks of places stay when the text around them goes.
                Some(o) if o.is_field_edge() && edges.contains(&r.start) => {
                    out.push_object(o.clone(), self.only(f, Side::New, false))
                }
                Some(o) if o.is_marker() || o.is_field_edge() => {
                    out.push_object(o.clone(), f.clone())
                }
                Some(o) => out.push_object(o.clone(), paint(f)),
                None => out.push_str(&t.para.text.text[r], paint(f)),
            }
        }
    }

    /// Marks blocks of the newer one as new, all but the last mark of the
    /// cell they fill.
    fn add_blocks(&mut self, ids: &[BlockId]) {
        for (n, id) in ids.iter().enumerate() {
            if let Some(t) = self.words.take_apart(self.new, true, *id) {
                let mut text = RichText::default();
                let edges = new_fields(&t, &vec![true; t.tokens.len()]);
                let end = t.para.text.len();
                self.keep(&mut text, &t, 0..end, &edges, |f| {
                    self.only(f, Side::New, false)
                });
                let mut format = t.para.format.clone();
                if n + 1 < ids.len() {
                    self.mark(&mut format, Side::New, false);
                }
                self.set_paragraph(*id, Paragraph { text, format });
            } else if let Some(t) = self.new.table(*id) {
                for r in 0..t.rows.len() {
                    self.add_row(*id, r, r);
                }
            }
        }
    }

    /// Marks row `row` of the newer table as new; `at` is where it is now.
    fn add_row(&mut self, table: BlockId, row: usize, at: usize) {
        let new = self.new;
        let Some(r) = new.table(table).and_then(|t| t.rows.get(row)) else {
            return;
        };
        for c in &r.cells {
            self.add_blocks(&c.blocks);
        }
        if let Some(Block::Table(t)) = self.out.nodes.get_mut(&table).map(|n| &mut n.block)
            && let Some(r) = t.rows.get_mut(at)
        {
            let mut cells = std::mem::take(&mut r.cells);
            for c in &mut cells {
                self.track_cell(c, Side::New);
            }
            if let Some(Block::Table(t)) = self.out.nodes.get_mut(&table).map(|n| &mut n.block) {
                t.rows[at].cells = cells;
            }
        }
    }

    fn set_paragraph(&mut self, id: BlockId, p: Paragraph) {
        if let Some(n) = self.out.nodes.get_mut(&id) {
            n.block = Block::Paragraph(p);
        }
    }

    // ---- Comparing ----

    fn container(&mut self, a: Container, b: Container) {
        let (old, new) = (self.old, self.new);
        let theirs = old.children(a).unwrap_or_default();
        let ours = new.children(b).unwrap_or_default();
        let x: Vec<Item> = theirs
            .iter()
            .map(|id| self.words.block(old, false, *id))
            .collect();
        let y: Vec<Item> = ours
            .iter()
            .map(|id| self.words.block(new, true, *id))
            .collect();
        let mut pairs = align(&x, &y);
        // Tables that do not fit together are taken for two.
        pairs.retain(|(i, j)| x[*i].sort != 1 || self.fits(theirs[*i], ours[*j]));
        if a == Container::Body {
            self.find_moved(theirs, ours, (&x, &y), &pairs);
        }
        let steps = self.steps(theirs, ours, (&x, &y), &pairs);
        let last_pair = steps
            .iter()
            .rposition(|s| matches!(s, Step::Pair(..)))
            .filter(|k| k + 1 < steps.len());
        let mut events = Vec::new();
        for (k, step) in steps.into_iter().enumerate() {
            match step {
                Step::Pair(i, j) => {
                    let (p, q) = (theirs[i.start], ours[j.start]);
                    if new.table(q).is_some() {
                        self.table(p, q);
                        events.push(Event::Same(q));
                    } else if new.paragraph(q).is_none()
                        || (Some(k) != last_pair && i.len() == 1 && self.equal(p, q, j.len()))
                    {
                        events.push(Event::Same(q));
                    } else {
                        self.paragraphs(&theirs[i], &ours[j], &mut events);
                    }
                }
                Step::Old(i) => self.gone(theirs[i], b, &mut events),
                Step::New(j) => self.added(ours[j], &mut events),
            }
        }
        self.fix_end(&mut events);
        self.build(b, events);
    }

    /// Whether a paragraph is the same in both and can stay as it is.
    fn equal(&self, a: BlockId, b: BlockId, count: usize) -> bool {
        count == 1
            && self
                .old
                .paragraph(a)
                .zip(self.new.paragraph(b))
                .is_some_and(|(a, b)| a == b && a.text.objects.is_empty())
    }

    /// Whether two tables can be shown as one with changes.
    fn fits(&self, a: BlockId, b: BlockId) -> bool {
        let (Some(a), Some(b)) = (self.old.table(a), self.new.table(b)) else {
            return false;
        };
        let cells = |t: &Table| t.rows.iter().map(|r| r.cells.len()).collect::<Vec<_>>();
        (a.is_simple() && b.is_simple() && a.grid.len() == b.grid.len()) || cells(a) == cells(b)
    }

    /// Finds paragraphs that are gone in one place and there in another.
    fn find_moved(
        &mut self,
        theirs: &[BlockId],
        ours: &[BlockId],
        (x, y): (&[Item], &[Item]),
        pairs: &[(usize, usize)],
    ) {
        let (a, b): (HashSet<usize>, HashSet<usize>) = pairs.iter().copied().unzip();
        let long = |i: &Item| i.sort == 0 && i.words.len() >= MOVED_WORDS;
        let mut places: HashMap<u64, Vec<usize>> = HashMap::new();
        for j in (0..y.len())
            .rev()
            .filter(|j| !b.contains(j) && long(&y[*j]))
        {
            places.entry(y[j].key).or_default().push(j);
        }
        for i in (0..x.len()).filter(|i| !a.contains(i) && long(&x[*i])) {
            if let Some(j) = places.get_mut(&x[i].key).and_then(Vec::pop) {
                self.moved_blocks.insert((false, theirs[i]));
                self.moved_blocks.insert((true, ours[j]));
            }
        }
    }

    /// The order in which everything comes, what is gone before what is new.
    /// A paragraph that was split, or two that were joined, belong together.
    fn steps(
        &self,
        theirs: &[BlockId],
        ours: &[BlockId],
        (x, y): (&[Item], &[Item]),
        pairs: &[(usize, usize)],
    ) -> Vec<Step> {
        let mut out = Vec::new();
        let (mut i, mut j) = (0, 0);
        let free = |new: bool, k: usize| {
            let (item, id) = if new {
                (&y[k], ours[k])
            } else {
                (&x[k], theirs[k])
            };
            item.sort == 0 && !item.blank && !self.moved_blocks.contains(&(new, id))
        };
        for (n, &(a, b)) in pairs.iter().enumerate() {
            let (mut old, mut new) = (a..a + 1, b..b + 1);
            let next = pairs.get(n + 1).copied().unwrap_or((x.len(), y.len()));
            if x[a].sort == 0 && x[a].key != y[b].key {
                let mut one = x[a].words.clone();
                let mut other = y[b].words.clone();
                let mut likeness = alike(&one, &other);
                let mut better = |mine: &mut Vec<u32>, more: &Item, rest: &Vec<u32>| {
                    let mut all = [&mine[..], &more.words].concat();
                    all.sort_unstable();
                    let now = alike(&all, rest);
                    let is = now > likeness + 0.05;
                    if is {
                        (*mine, likeness) = (all, now);
                    }
                    is
                };
                while new.end < next.1
                    && free(true, new.end)
                    && better(&mut other, &y[new.end], &one)
                {
                    new.end += 1;
                }
                while new.start > j
                    && free(true, new.start - 1)
                    && better(&mut other, &y[new.start - 1], &one)
                {
                    new.start -= 1;
                }
                while old.end < next.0
                    && free(false, old.end)
                    && better(&mut one, &x[old.end], &other)
                {
                    old.end += 1;
                }
                while old.start > i
                    && free(false, old.start - 1)
                    && better(&mut one, &x[old.start - 1], &other)
                {
                    old.start -= 1;
                }
            }
            out.extend((i..old.start).map(Step::Old));
            out.extend((j..new.start).map(Step::New));
            (i, j) = (old.end, new.end);
            out.push(Step::Pair(old, new));
        }
        out.extend((i..x.len()).map(Step::Old));
        out.extend((j..y.len()).map(Step::New));
        out
    }

    /// A block only the older one has.
    fn gone(&mut self, id: BlockId, to: Container, events: &mut Vec<Event>) {
        let old = self.old;
        if let Some(t) = self.words.take_apart(old, false, id) {
            let moved = self.moved_blocks.contains(&(false, id));
            let mut text = RichText::default();
            let all = 0..t.para.text.len();
            self.take(&mut text, &t, all, |m, f| m.only(f, Side::Old, moved));
            let mut format = self.para_format(&t.para.format);
            format.comment = None;
            self.mark(&mut format, Side::Old, moved);
            events.push(Event::Text(text));
            let id = self.out.new_block_id();
            let side = Side::Old;
            events.push(Event::Mark { side, id, format });
        } else if old.table(id).is_some() {
            let ids = self.copy_blocks(&[id], to, Some(false));
            events.extend(ids.into_iter().map(Event::Same));
        }
    }

    /// A block only the newer one has.
    fn added(&mut self, id: BlockId, events: &mut Vec<Event>) {
        let Some(t) = self.words.take_apart(self.new, true, id) else {
            self.add_blocks(&[id]);
            events.push(Event::Same(id));
            return;
        };
        let moved = self.moved_blocks.contains(&(true, id));
        let mut text = RichText::default();
        let edges = new_fields(&t, &vec![true; t.tokens.len()]);
        let all = 0..t.para.text.len();
        let paint = |f: &CharFormat| self.only(f, Side::New, moved);
        self.keep(&mut text, &t, all, &edges, paint);
        let mut format = t.para.format.clone();
        self.mark(&mut format, Side::New, moved);
        events.push(Event::Text(text));
        let side = Side::New;
        events.push(Event::Mark { side, id, format });
    }

    /// Paragraphs that belong together, word by word. Their last ends are
    /// the same one.
    fn paragraphs(&mut self, theirs: &[BlockId], ours: &[BlockId], events: &mut Vec<Event>) {
        let (old, new) = (self.old, self.new);
        let a: Vec<Text> = theirs
            .iter()
            .filter_map(|id| self.words.take_apart(old, false, *id))
            .collect();
        let b: Vec<Text> = ours
            .iter()
            .filter_map(|id| self.words.take_apart(new, true, *id))
            .collect();
        // Every token and every end of a paragraph but the last, by place.
        let line = |all: &[Text]| {
            let mut places = Vec::new();
            for (p, t) in all.iter().enumerate() {
                places.extend((0..=t.tokens.len()).map(|k| (p, k)));
            }
            places.pop();
            places
        };
        let (from, to) = (line(&a), line(&b));
        let id = |all: &[Text], (p, k): (usize, usize)| {
            let t = all[p].tokens.get(k);
            t.map_or(PARAGRAPH, |t| t.id)
        };
        let x: Vec<u32> = from.iter().map(|p| id(&a, *p)).collect();
        let y: Vec<u32> = to.iter().map(|p| id(&b, *p)).collect();
        let size = |is_new: bool, i: usize| {
            let (all, (p, k)) = if is_new { (&b, to[i]) } else { (&a, from[i]) };
            // An end of a paragraph that is the same is never by chance.
            all[p].tokens.get(k).map_or(1000, |t| {
                let word = &all[p].para.text.text[t.start..t.end];
                word.chars().count()
            })
        };
        let mut same = tidy(common(&x, &y), &x, &y, size);
        same.push(Same {
            old: x.len(),
            new: y.len(),
            len: 0,
        });
        let mut is_new: Vec<Vec<bool>> = b.iter().map(|t| vec![true; t.tokens.len()]).collect();
        for s in &same {
            for (p, k) in &to[s.new..s.new + s.len] {
                if let Some(n) = is_new[*p].get_mut(*k) {
                    *n = false;
                }
            }
        }
        let edges = b.iter().zip(&is_new).map(|(t, n)| new_fields(t, n));
        let edges: Vec<HashSet<usize>> = edges.collect();

        let mut text = RichText::default();
        let (mut i, mut j) = (0, 0);
        for s in same {
            while i < s.old {
                let (p, k) = from[i];
                let t = &a[p];
                let Some(token) = t.tokens.get(k) else {
                    let rest = t.last_from()..t.para.text.len();
                    self.take(&mut text, t, rest, |m, f| m.only(f, Side::Old, false));
                    let mut format = self.para_format(&t.para.format);
                    format.comment = None;
                    self.mark(&mut format, Side::Old, false);
                    events.push(Event::Text(std::mem::take(&mut text)));
                    let (side, id) = (Side::Old, self.out.new_block_id());
                    events.push(Event::Mark { side, id, format });
                    i += 1;
                    continue;
                };
                // Neighbours go in one piece.
                let mut n = 1;
                while i + n < s.old && from[i + n].0 == p && k + n < t.tokens.len() {
                    n += 1;
                }
                let range = token.from..t.tokens[k + n - 1].end;
                self.take(&mut text, t, range, |m, f| m.only(f, Side::Old, false));
                i += n;
            }
            while j < s.new {
                let (p, k) = to[j];
                let t = &b[p];
                let paint = |f: &CharFormat| self.only(f, Side::New, false);
                let Some(token) = t.tokens.get(k) else {
                    let rest = t.last_from()..t.para.text.len();
                    self.keep(&mut text, t, rest, &edges[p], paint);
                    let mut format = t.para.format.clone();
                    self.mark(&mut format, Side::New, false);
                    events.push(Event::Text(std::mem::take(&mut text)));
                    let (side, id) = (Side::New, t.id);
                    events.push(Event::Mark { side, id, format });
                    j += 1;
                    continue;
                };
                let mut n = 1;
                while j + n < s.new && to[j + n].0 == p && k + n < t.tokens.len() {
                    n += 1;
                }
                let range = token.from..t.tokens[k + n - 1].end;
                self.keep(&mut text, t, range, &edges[p], paint);
                j += n;
            }
            for _ in 0..s.len {
                let ((p, k), (q, l)) = (from[i], to[j]);
                self.shared(&mut text, (&a[p], k), (&b[q], l), &edges[q]);
                if k == a[p].tokens.len() {
                    self.shared_mark(&mut text, &a[p], &b[q], events);
                }
                (i, j) = (i + 1, j + 1);
            }
        }
        if let (Some(t), Some(u)) = (a.last(), b.last())
            && let Some(edges) = edges.last()
        {
            self.shared(&mut text, (t, t.tokens.len()), (u, u.tokens.len()), edges);
            self.shared_mark(&mut text, t, u, events);
        }
    }

    /// One token both have, with the markers before it.
    fn shared(
        &mut self,
        out: &mut RichText,
        (a, k): (&Text, usize),
        (b, l): (&Text, usize),
        edges: &HashSet<usize>,
    ) {
        let (x, y) = (a.tokens.get(k), b.tokens.get(l));
        let marks = |t: &Text, token: Option<&Token>| match token {
            Some(t) => t.from..t.start,
            None => t.last_from()..t.para.text.len(),
        };
        if self.combine {
            let theirs = marks(a, x);
            self.take(out, a, theirs, |_, f| f.clone());
        }
        self.keep(out, b, marks(b, y), edges, CharFormat::clone);
        let (Some(x), Some(y)) = (x, y) else { return };
        // The runs of the two may end at different places.
        let theirs = a.runs(x.start..x.end);
        let mut theirs = theirs.iter().peekable();
        for (r, f, o) in b.runs(y.start..y.end) {
            let mut at = r.start;
            while at < r.end {
                let there = at - y.start + x.start;
                while theirs.peek().is_some_and(|(r, ..)| r.end <= there) {
                    theirs.next();
                }
                let Some((old, g, p)) = theirs.peek() else {
                    out.push_str(&b.para.text.text[at..r.end], f.clone());
                    break;
                };
                let end = r.end.min(old.end - x.start + y.start);
                let format = match *g == f && !self.combine {
                    true => f.clone(),
                    false => {
                        let g = self.char_format(g);
                        self.both(&g, f)
                    }
                };
                match o {
                    Some(o) => {
                        self.belong(p.unwrap_or(o), o);
                        out.push_object(o.clone(), format);
                    }
                    None => out.push_str(&b.para.text.text[at..end], format),
                }
                at = end;
            }
        }
    }

    /// The texts of notes and shapes that both have are compared as well.
    fn belong(&mut self, a: &Inline, b: &Inline) {
        let texts = |o: &Inline| match (o, o.anchor()) {
            (_, Some(Anchor::Note(id))) => vec![Container::Note(id)],
            (Inline::Shape(s), _) => s.boxes().into_iter().map(Container::Box).collect(),
            _ => Vec::new(),
        };
        self.todo.extend(texts(a).into_iter().zip(texts(b)));
    }

    fn shared_mark(&mut self, text: &mut RichText, a: &Text, b: &Text, events: &mut Vec<Event>) {
        let format = self.both_paras(&a.para.format, &b.para.format);
        events.push(Event::Text(std::mem::take(text)));
        let (side, id) = (Side::Both, b.id);
        events.push(Event::Mark { side, id, format });
    }

    /// The last mark of a container stays, whatever comes or goes: when
    /// paragraphs were added at the end, the one before them got a new end.
    fn fix_end(&self, events: &mut Vec<Event>) {
        let kind = |e: &Event| match e {
            Event::Mark { side, .. } => Some(*side),
            _ => None,
        };
        let own = |e: &Event| match e {
            Event::Mark { format, .. } => format
                .mark
                .as_deref()
                .and_then(|m| m.inserted.as_ref().or(m.deleted.as_ref()))
                .is_some_and(|r| r.author == self.by.author),
            _ => false,
        };
        let Some(last) = events.len().checked_sub(1) else {
            return;
        };
        let Some(end) = kind(&events[last]).filter(|s| *s != Side::Both && own(&events[last]))
        else {
            return;
        };
        // The nearest end of another kind, with only paragraphs after it.
        let mut before = None;
        for k in (0..last).rev() {
            match kind(&events[k]) {
                None if matches!(events[k], Event::Same(_)) => break,
                Some(s) if s != end => {
                    before = Some((k, s));
                    break;
                }
                _ => {}
            }
        }
        let Some((k, side)) = before else { return };
        let clear = |f: &mut ParaFormat| {
            let mark = f.mark.as_deref().map(CharFormat::untracked);
            f.mark = mark.filter(|m| *m != CharFormat::default()).map(Arc::new);
        };
        if side == Side::Both {
            if let Event::Mark { format, .. } = &mut events[k] {
                self.mark(format, end, false);
            }
        } else if own(&events[k]) {
            // The last paragraph that is gone and the first new one are one.
            if let Event::Mark { format: was, .. } = events.remove(k) {
                let next = events[k..].iter_mut().find_map(|e| match e {
                    Event::Mark { format, .. } => Some(format),
                    _ => None,
                });
                if let Some(f) = next.filter(|f| f.change.is_none()) {
                    self.para_change(f, &was);
                }
            }
        } else {
            return;
        }
        if let Some(Event::Mark { format, .. }) = events.last_mut() {
            clear(format);
        }
    }

    /// Puts what `events` say into the container.
    fn build(&mut self, to: Container, events: Vec<Event>) {
        let mut ids = Vec::new();
        let mut text = RichText::default();
        for e in events {
            match e {
                Event::Same(id) => ids.push(id),
                Event::Text(t) if text.is_empty() => text = t,
                Event::Text(t) => text.append(t),
                Event::Mark { id, format, .. } => {
                    text.normalize();
                    let text = std::mem::take(&mut text);
                    let block = Block::Paragraph(Paragraph { text, format });
                    self.out.nodes.insert(id, Node { parent: to, block });
                    ids.push(id);
                }
            }
        }
        if let Some(kids) = self.out.children_mut(to)
            && !ids.is_empty()
        {
            *kids = ids;
        }
    }

    /// The rows and cells of two tables that fit together.
    fn table(&mut self, a: BlockId, b: BlockId) {
        let (old, new) = (self.old, self.new);
        let (Some(x), Some(y)) = (old.table(a), new.table(b)) else {
            return;
        };
        let pairs: Vec<(usize, usize)> = match x.is_simple() && y.is_simple() {
            true => {
                let w = &mut self.words;
                let theirs = x.rows.iter().map(|r| w.cells(old, r.cells.iter()));
                let theirs: Vec<Item> = theirs.collect();
                let ours = y.rows.iter().map(|r| w.cells(new, r.cells.iter()));
                align(&theirs, &ours.collect::<Vec<Item>>())
            }
            false => (0..x.rows.len()).map(|i| (i, i)).collect(),
        };
        // From the end, so that places before stay.
        let (mut i, mut j) = (x.rows.len(), y.rows.len());
        let ends = pairs.iter().rev().copied().map(Some).chain([None]);
        for pair in ends {
            let (p, q) = pair.map_or((0, 0), |(p, q)| (p + 1, q + 1));
            for row in q..j {
                self.add_row(b, row, row);
            }
            let gone: Vec<Row> = x.rows[p..i].to_vec();
            let gone: Vec<Row> = gone
                .into_iter()
                .map(|mut r| {
                    self.copy_row(&mut r, Some(false));
                    r
                })
                .collect();
            for c in gone.iter().flat_map(|r| &r.cells) {
                self.out.cells.insert(c.id, b);
            }
            if let Some(Block::Table(t)) = self.out.nodes.get_mut(&b).map(|n| &mut n.block) {
                t.rows.splice(q..q, gone);
            }
            if let Some((p, q)) = pair {
                let cells = x.rows[p].cells.iter().zip(&y.rows[q].cells);
                self.todo
                    .extend(cells.map(|(c, d)| (Container::Cell(c.id), Container::Cell(d.id))));
                (i, j) = (p, q);
            }
        }
    }

    // ---- Comments of the older one ----

    fn copy_comments(&mut self) {
        let (old, new) = (self.old, self.new);
        let what = |doc: &Doc, id| (doc.comment(id), doc.story_text(Container::Comment(id)));
        let ours: Vec<_> = new.comments().map(|id| (id, what(new, id))).collect();
        let mut free = new.comments().map(|c| c.0).max().unwrap_or(0);
        for id in old.comments() {
            let this = what(old, id);
            let same = ours.iter().any(|(_, o)| {
                let who = |c: &Option<CommentInfo>| {
                    let c = c.as_ref();
                    c.map(|c| (c.author.clone(), c.date.clone()))
                };
                o.1 == this.1 && who(&o.0) == who(&this.0)
            });
            let new = (!same).then(|| {
                free += 1;
                CommentId(free)
            });
            self.comments.insert(id, new);
        }
        for id in old.comments() {
            let Some(Some(to)) = self.comments.get(&id).copied() else {
                continue;
            };
            self.copy_story(Container::Comment(id), Container::Comment(to));
            let Some((head, Some(info))) = self.out.comment_head(to) else {
                continue;
            };
            let mut info = info.clone();
            info.reply_to = info.reply_to.map(|r| match self.comments.get(&r) {
                Some(Some(new)) => *new,
                _ => r,
            });
            if let Some(Block::Paragraph(p)) = self.out.nodes.get_mut(&head).map(|n| &mut n.block) {
                p.format.comment = Some(Arc::new(info));
            }
        }
    }
}

/// The edges of fields in a paragraph whose result is all new, so that the
/// field comes and goes as a whole.
fn new_fields(t: &Text, is_new: &[bool]) -> HashSet<usize> {
    let mut out = HashSet::new();
    let mut open = Vec::new();
    for (at, o) in t.objects.iter().zip(&t.para.text.objects) {
        let Inline::Opaque(o) = o else { continue };
        if o.kind == FIELD_END {
            let Some(start) = open.pop() else { continue };
            let inside = t.tokens.iter().zip(is_new);
            let mut inside = inside.filter(|(t, _)| start < t.start && t.end <= *at);
            let first = inside.next();
            if first.is_some_and(|f| *f.1) && inside.all(|f| *f.1) {
                out.extend([start, *at]);
            }
        } else if o.kind.starts_with("field") {
            open.push(*at);
        }
    }
    out
}

/// The document with every tracked change accepted.
fn settled(doc: &Doc) -> Cow<'_, Doc> {
    if doc.changes().is_empty() {
        return Cow::Borrowed(doc);
    }
    let mut out = doc.clone();
    for op in doc.settle_all_changes(true) {
        if out.apply(&op).is_err() {
            return Cow::Borrowed(doc);
        }
    }
    Cow::Owned(out)
}

fn merger<'a>(old: &'a Doc, new: &'a Doc, by: &Revision, combine: bool) -> Merger<'a> {
    let moved = Revision {
        moved: true,
        ..by.clone()
    };
    Merger {
        old,
        new,
        out: new.clone(),
        by: Arc::new(by.clone()),
        moved: Arc::new(moved),
        combine,
        words: Words::default(),
        todo: VecDeque::new(),
        moved_blocks: HashSet::new(),
        media: HashMap::new(),
        lists: HashMap::new(),
        comments: HashMap::new(),
        styles: HashSet::new(),
    }
}

fn merge(old: &Doc, new: &Doc, by: &Revision, combine: bool) -> Doc {
    let mut m = merger(old, new, by, combine);
    if combine {
        m.copy_comments();
    }
    // The result is there to be worked on.
    m.out.protection = None;
    m.out.tracking = false;
    m.todo.push_back((Container::Body, Container::Body));
    for place in new.headers.keys().filter(|p| old.headers.contains_key(p)) {
        let c = Container::Header(*place);
        m.todo.push_back((c, c));
    }
    while let Some((a, b)) = m.todo.pop_front() {
        m.container(a, b);
    }
    m.out
}

impl Doc {
    /// This document with all that changed since `old` as tracked changes
    /// by `by`. Changes already tracked in the two count as accepted.
    pub fn compared_with(&self, old: &Doc, by: &Revision) -> Doc {
        merge(&settled(old), &settled(self), by, false)
    }

    /// The tracked changes and comments of both documents in one: two
    /// copies of a document that two people have worked on. What differs
    /// without being tracked is shown as changed by `by` in this one.
    pub fn combined_with(&self, other: &Doc, by: &Revision) -> Doc {
        merge(other, self, by, true)
    }
}
