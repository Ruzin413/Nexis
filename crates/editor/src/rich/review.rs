//! Tracked changes and comments.
//!
//! While changes are tracked, plans mark text as inserted or deleted
//! instead of changing it; [`Core::insertion`] and [`Core::delete_range`]
//! are where that is decided.

use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use ed_model::doc::{
    Anchor, Block, BlockId, Cell, Change, ChangeKind, CharFormat, CommentId, CommentInfo,
    Container, FIELD_END, Inline, NoteId, NoteKind, OBJECT, ParaFormat, ParaProp, Pos, Revision,
    Row,
};
use ed_model::doc_ops::DocOp;
use ed_model::history::Document;
use ed_text::Shaper;

use super::core::Core;
use super::edit::Plan;
use super::proposals::{PROPOSED, PROPOSER};
use super::review_protect::Kind;
use super::runs::Changed;
use super::{DocEditor, Selection};

/// Colours of the people who change a document, as many as Word has.
const AUTHORS: [u32; 8] = [
    0xC0392B, 0x1F6FB2, 0x2E8540, 0x8E44AD, 0xB9770E, 0x117A7A, 0xAD1457, 0x5D4037,
];

/// The colour of what `author` changes and writes.
pub fn author_color(author: &str) -> u32 {
    if author == PROPOSER {
        return PROPOSED;
    }
    let sum = author
        .bytes()
        .fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
    AUTHORS[(sum % AUTHORS.len() as u32) as usize]
}

fn own(r: &Option<Arc<Revision>>) -> bool {
    r.as_ref().is_some_and(|r| r.author == PROPOSER)
}

/// The date `seconds` after 1970 began, as `2026-12-22T10:05:00Z`.
fn iso_date(seconds: u64) -> String {
    let (days, rest) = ((seconds / 86_400) as i64, seconds % 86_400);
    // Days since March 1st of the year 0, in 400 year eras.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day = z.rem_euclid(146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let of_year = day - (365 * year + year / 4 - year / 100);
    let m = (5 * of_year + 2) / 153;
    let d = of_year - (153 * m + 2) / 5 + 1;
    let month = if m < 10 { m + 3 } else { m - 9 };
    let year = year + era * 400 + i64::from(month <= 2);
    let (h, min, s) = (rest / 3600, rest / 60 % 60, rest % 60);
    format!("{year:04}-{month:02}-{d:02}T{h:02}:{min:02}:{s:02}Z")
}

/// Who edits, and whether what they change is tracked.
#[derive(Clone, Debug, Default)]
pub(crate) struct Reviewer {
    pub author: String,
    pub tracking: bool,
    /// Seconds the local time is ahead of UTC.
    pub ahead: i64,
}

impl Reviewer {
    /// The time now as Word writes it: the local time, yet with a "Z".
    pub(crate) fn now(&self) -> String {
        let since = SystemTime::now().duration_since(UNIX_EPOCH);
        let utc = since.map_or(0, |d| d.as_secs());
        iso_date(utc.saturating_add_signed(self.ahead))
    }
}

/// How tracked changes show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ShowChanges {
    /// In colour, deleted text struck out.
    #[default]
    All,
    /// The text as if everything was accepted, with a bar beside changes.
    Simple,
    /// The text as if everything was accepted.
    Final,
    /// The text as it was before the changes.
    Original,
}

/// Which changes and comments show, and how. This is not in the document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Markup {
    pub show: ShowChanges,
    /// Inserted and deleted text. Without it this shows as if accepted, and
    /// so do the changes of the authors in `without`.
    pub text: bool,
    /// Changed formatting.
    pub formatting: bool,
    pub comments: bool,
    /// The people whose changes and comments do not show.
    pub without: BTreeSet<String>,
    /// What is proposed shows as if it were accepted.
    pub taken: bool,
}

impl Default for Markup {
    fn default() -> Self {
        Markup {
            show: ShowChanges::All,
            text: true,
            formatting: true,
            comments: true,
            without: BTreeSet::new(),
            taken: false,
        }
    }
}

impl Markup {
    /// Whether anything of the document may be left out.
    fn hides_some(&self) -> bool {
        self.taken || self.show != ShowChanges::All || !self.text || !self.without.is_empty()
    }

    /// Whether the two differ at most in how proposals show.
    pub(crate) fn same_but_taken(&self, other: &Markup) -> bool {
        (self.show, self.text) == (other.show, other.text)
            && (self.formatting, self.comments) == (other.formatting, other.comments)
            && self.without == other.without
    }

    /// Whether a proposal would change the look of a paragraph.
    pub(crate) fn is_proposed(&self, f: &ParaFormat) -> bool {
        let mark = f.mark.as_deref();
        let mark = mark.is_some_and(|m| own(&m.inserted) || own(&m.deleted));
        mark || f
            .change
            .as_ref()
            .is_some_and(|c| c.revision.author == PROPOSER)
    }

    fn marks_text(&self, r: &Revision) -> bool {
        if r.author == PROPOSER {
            return !self.taken;
        }
        self.show == ShowChanges::All && self.text && !self.without.contains(&r.author)
    }

    fn off(&self, inserted: Option<&Revision>, deleted: Option<&Revision>) -> bool {
        // Whatever shows of what people changed, proposals do.
        if deleted.is_some_and(|r| r.author == PROPOSER) {
            return self.taken;
        }
        let inserted = inserted.filter(|r| r.author != PROPOSER);
        match self.show {
            ShowChanges::Original => inserted.is_some(),
            _ => deleted.is_some_and(|r| !self.marks_text(r)),
        }
    }

    /// Whether text with this formatting does not show.
    pub(crate) fn hides(&self, f: &CharFormat) -> bool {
        self.off(f.inserted.as_deref(), f.deleted.as_deref())
    }

    /// Whether a row of a table does not show.
    pub(crate) fn hides_row(&self, r: &Row) -> bool {
        self.hides_some() && self.off(r.inserted().map(|r| &**r), r.deleted().map(|r| &**r))
    }

    /// The formatting that shows.
    pub(crate) fn format<'a>(&self, f: &'a CharFormat) -> &'a CharFormat {
        match &f.change {
            Some(c) if self.show == ShowChanges::Original && c.revision.author != PROPOSER => {
                &c.old
            }
            _ => f,
        }
    }

    pub(crate) fn para_format<'a>(&self, f: &'a ParaFormat) -> &'a ParaFormat {
        match &f.change {
            Some(c) if self.show == ShowChanges::Original && c.revision.author != PROPOSER => {
                &c.old
            }
            _ => f,
        }
    }

    /// How a change of text is marked.
    pub(crate) fn changed(&self, f: &CharFormat) -> Option<Changed> {
        let reformed = f.change.as_ref();
        let reformed = reformed.is_some_and(|c| c.revision.author == PROPOSER);
        if !self.taken {
            if own(&f.deleted) {
                return Some(Changed::Deleted(PROPOSED));
            }
            if own(&f.inserted) {
                return Some(Changed::Inserted(PROPOSED));
            }
            if reformed && f.deleted.is_none() && f.inserted.is_none() {
                return Some(Changed::Reformed);
            }
        }
        let on = |r: &&Arc<Revision>| {
            self.text && r.author != PROPOSER && !self.without.contains(&r.author)
        };
        let deleted = f.deleted.as_ref().filter(on);
        let inserted = f.inserted.as_ref().filter(on);
        let format = f.change.as_ref().filter(|c| self.shows_format(&c.revision));
        match self.show {
            ShowChanges::All => match (deleted, inserted) {
                (Some(r), _) => Some(Changed::Deleted(author_color(&r.author))),
                (_, Some(r)) => Some(Changed::Inserted(author_color(&r.author))),
                _ => format.map(|_| Changed::Formatted),
            },
            ShowChanges::Simple => {
                let any = deleted.is_some() || inserted.is_some() || format.is_some();
                any.then_some(Changed::Formatted)
            }
            _ => None,
        }
    }

    fn shows_format(&self, r: &Revision) -> bool {
        self.formatting && r.author != PROPOSER && !self.without.contains(&r.author)
    }

    /// The colour of a paragraph's mark that was inserted or deleted, and
    /// whether it was deleted.
    pub(crate) fn mark(&self, f: &ParaFormat) -> Option<(u32, bool)> {
        let mark = f.mark.as_deref()?;
        match (mark.deleted.as_ref(), mark.inserted.as_ref()) {
            (Some(r), _) if self.marks_text(r) => Some((author_color(&r.author), true)),
            (None, Some(r)) if self.marks_text(r) => Some((author_color(&r.author), false)),
            _ => None,
        }
    }

    /// Whether the paragraph has a bar beside it for its own formatting.
    pub(crate) fn reshaped(&self, f: &ParaFormat) -> bool {
        if self.is_proposed(f) && f.change.is_some() {
            return !self.taken;
        }
        let shown = matches!(self.show, ShowChanges::All | ShowChanges::Simple);
        shown
            && f.change
                .as_ref()
                .is_some_and(|c| self.shows_format(&c.revision))
    }

    /// The colour behind a table's cell that came or goes.
    pub(crate) fn cell_color(&self, c: &Cell) -> Option<u32> {
        match (c.deleted(), c.inserted()) {
            (Some(r), _) if self.marks_text(r) => Some(0xFBE3E4),
            (None, Some(r)) if self.marks_text(r) => Some(0xE2F0FA),
            _ => None,
        }
    }
}

/// A comment thread on the page, for the margin.
#[derive(Clone, Debug, PartialEq)]
pub struct CommentCard {
    pub id: CommentId,
    /// Where its text starts, from the page's left edge and the viewport's
    /// top, and the height of the line.
    pub x: f32,
    pub y: f32,
    pub height: f32,
    pub resolved: bool,
    /// The caret is in its text.
    pub active: bool,
    /// The comment and the answers to it.
    pub notes: Vec<CommentText>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CommentText {
    pub id: CommentId,
    pub author: String,
    /// ISO 8601.
    pub date: Option<String>,
    pub text: String,
}

/// Where comments are; worked out again after edits that touch them.
#[derive(Default)]
pub(crate) struct Comments {
    /// Commented text by paragraph.
    pub marks: HashMap<BlockId, Vec<(Range<usize>, CommentId)>>,
    /// Threads in reading order and the paragraph they start in.
    pub threads: Vec<(CommentId, BlockId)>,
    /// By the comment that starts the thread.
    pub replies: HashMap<CommentId, Vec<CommentId>>,
    pub stale: bool,
}

impl Comments {
    /// Follows text that came (`+`) or went (`-`) in a paragraph.
    pub fn shift(&mut self, block: BlockId, at: usize, removed: usize, added: usize) {
        let Some(marks) = self.marks.get_mut(&block) else {
            return;
        };
        let new = |p: usize, end: bool| {
            if p < at || (p == at && !end) || (p == at && removed == 0 && end) {
                p
            } else {
                p.max(at + removed) - removed + added
            }
        };
        for (r, _) in marks {
            *r = new(r.start, false)..new(r.end, true);
        }
    }
}

impl<S: Shaper> Core<S> {
    // ---- What shows ----

    /// Whether nothing of a paragraph shows, not even an empty line: its
    /// text is hidden, and its end too or the text goes on after another
    /// paragraph whose end is.
    pub(crate) fn is_unseen(&self, id: BlockId) -> bool {
        if self.is_in_folded(id) {
            return true;
        }
        if !self.markup.hides_some() {
            return false;
        }
        // Whether text shows, and whether the end does.
        let seen = |id: BlockId| {
            self.doc.paragraph(id).map(|p| {
                let text = p.text.spans.iter().any(|s| !self.markup.hides(&s.format));
                let mark = p.format.mark.as_deref();
                (text, mark.is_none_or(|m| !self.markup.hides(m)))
            })
        };
        match seen(id) {
            Some((false, false)) => return true,
            // An empty paragraph that nobody touched.
            Some((false, true)) => {}
            _ => return false,
        }
        let Some(parent) = self.doc.parent(id) else {
            return false;
        };
        let (kids, Some(at)) = (self.doc.children(parent), self.doc.index_of(id)) else {
            return false;
        };
        let before = kids.unwrap_or_default()[..at].iter().rev();
        let mut joined = before.map_while(|b| seen(*b).filter(|s| !s.1));
        joined.any(|s| s.0)
    }

    // ---- Tracking ----

    /// Who and when, while changes are tracked.
    pub(crate) fn revision(&self) -> Option<Revision> {
        let r = &self.reviewer;
        r.tracking.then(|| Revision::new(&r.author, &r.now()))
    }

    /// `f` for new text: marked as inserted while changes are tracked.
    pub(crate) fn fresh(&self, f: &CharFormat) -> CharFormat {
        CharFormat {
            inserted: self.revision().map(Arc::new),
            ..f.untracked()
        }
    }

    /// Puts something in the place of `a..b`. `insert` gets where it goes
    /// and returns the operations and where it ends. While changes are
    /// tracked the deleted text stays, and the new text follows it.
    pub(crate) fn insertion(
        &mut self,
        a: Pos,
        b: Pos,
        insert: impl FnOnce(&mut Self, Pos) -> (Vec<DocOp>, Pos),
    ) -> Plan {
        let b = self.before_mark(a, b);
        let mut deleted = self.delete_range(a, b);
        if self.reviewer.tracking && a != b && self.cell_rect(a.block, b.block).is_none() {
            let (ops, end) = insert(self, b);
            return Plan {
                then: deleted,
                ..Plan::at(ops, end)
            };
        }
        let (ops, end) = insert(self, a);
        deleted.extend(ops);
        Plan::at(deleted, end)
    }

    /// Deletes `a..b` and puts the caret at `to`, one of the two.
    pub(crate) fn deletion(&self, a: Pos, b: Pos, to: Pos) -> Plan {
        let ops = self.delete_range(a, b);
        match self.reviewer.tracking {
            // The caret follows what goes away and what only gets a mark.
            true => Plan {
                then: ops,
                ..Plan::at(Vec::new(), to)
            },
            false => match self.whole_paragraphs(a, b) {
                Some(ops) => Plan::at(ops, b),
                None => Plan::at(ops, a),
            },
        }
    }

    /// Whole paragraphs go with their marks, and what follows keeps its look.
    fn whole_paragraphs(&self, a: Pos, b: Pos) -> Option<Vec<DocOp>> {
        if a.offset != 0 || b.offset != 0 || a.block == b.block {
            return None;
        }
        let ((parent, i), (other, j)) =
            (self.sibling_index(a.block)?, self.sibling_index(b.block)?);
        let gone = self.doc.children(parent)?.get(i..j)?;
        if parent != other || self.cell_rect(a.block, b.block).is_some() {
            return None;
        }
        let mut ops = self.stories_of(gone);
        ops.push(DocOp::DeleteBlocks {
            first: a.block,
            count: j - i,
        });
        Some(ops)
    }

    pub(crate) fn split_ops(
        &self,
        at: Pos,
        new_id: BlockId,
        format: Option<ParaFormat>,
    ) -> Vec<DocOp> {
        let Some(by) = self.revision() else {
            return vec![DocOp::Split { at, new_id, format }];
        };
        // The paragraph may have changed by the time of the split: only its
        // own mark matters here.
        let start = Pos::new(at.block, 0);
        let ops = self.doc.tracked_split(start, new_id, format.clone(), &by);
        let mut ops = ops.unwrap_or_else(|_| vec![DocOp::Split { at, new_id, format }]);
        if let Some(DocOp::Split { at: place, .. }) = ops.first_mut() {
            *place = at;
        }
        ops
    }

    /// Formatting operations as tracked ones, while changes are tracked.
    pub(crate) fn track_formats(&self, ops: Vec<DocOp>) -> Vec<DocOp> {
        let Some(by) = self.revision() else {
            return ops;
        };
        let mut out = Vec::new();
        for op in ops {
            let tracked = match &op {
                DocOp::FormatParagraph { block, props }
                    if !props.iter().any(|p| matches!(p, ParaProp::Section(_))) =>
                {
                    let at = Pos::new(*block, 0);
                    self.doc.tracked_format_paragraphs(at, at, props, &by).ok()
                }
                DocOp::FormatText { at, len, props } => {
                    let end = Pos::new(at.block, at.offset + len);
                    self.doc.tracked_format(*at, end, props, &by).ok()
                }
                _ => None,
            };
            match tracked {
                Some(ops) => out.extend(ops),
                None => out.push(op),
            }
        }
        out
    }

    // ---- Deleting text that holds objects ----

    /// Deletes `range` of one paragraph for good. Footnotes go with their
    /// numbers; a comment goes when all of its text does, else the marks of
    /// comments and bookmarks stay.
    pub(crate) fn delete_text(&self, block: BlockId, range: Range<usize>) -> Vec<DocOp> {
        if range.is_empty() {
            return Vec::new();
        }
        let whole = || {
            vec![DocOp::DeleteText {
                at: Pos::new(block, range.start),
                len: range.len(),
            }]
        };
        let Some(p) = self
            .doc
            .paragraph(block)
            .filter(|p| !p.text.objects.is_empty())
        else {
            return whole();
        };
        let inside: Vec<(usize, &Inline)> = p
            .text
            .objects_at()
            .filter(|(at, _)| range.contains(at))
            .collect();
        if inside.is_empty() {
            return whole();
        }
        let count = |id: CommentId| {
            let of = |a: Anchor| match a {
                Anchor::CommentStart(c) | Anchor::CommentEnd(c) | Anchor::Comment(c) => c == id,
                Anchor::Note(_) => false,
            };
            let all = inside.iter().filter_map(|(_, o)| o.anchor());
            all.filter(|a| of(*a)).count()
        };
        // The two ends of a field go together or not at all.
        let (mut open, mut whole_fields) = (Vec::new(), Vec::new());
        for (at, o) in inside.iter().filter(|(_, o)| o.is_field_edge()) {
            match o {
                Inline::Opaque(o) if o.kind == FIELD_END => {
                    whole_fields.extend(open.pop().into_iter().flat_map(|start| [start, *at]));
                }
                _ => open.push(*at),
            }
        }
        let mut stories = Vec::new();
        let mut ops = Vec::new();
        let mut end = range.end;
        for (at, o) in inside.iter().rev() {
            match o.anchor() {
                Some(Anchor::Note(id)) => stories.push(Container::Note(id)),
                Some(Anchor::CommentStart(id) | Anchor::CommentEnd(id) | Anchor::Comment(id))
                    if count(id) == 3 =>
                {
                    if let Some(Anchor::Comment(_)) = o.anchor() {
                        stories.push(Container::Comment(id));
                    }
                }
                _ if o.is_marker() || o.is_field_edge() && !whole_fields.contains(at) => {
                    let after = at + OBJECT.len_utf8();
                    if end > after {
                        ops.push(DocOp::DeleteText {
                            at: Pos::new(block, after),
                            len: end - after,
                        });
                    }
                    end = *at;
                }
                _ => {}
            }
        }
        if end > range.start {
            ops.push(DocOp::DeleteText {
                at: Pos::new(block, range.start),
                len: end - range.start,
            });
        }
        ops.extend(stories.into_iter().filter_map(|s| self.delete_story(s)));
        ops
    }

    fn delete_story(&self, story: Container) -> Option<DocOp> {
        let blocks = self.doc.children(story)?;
        Some(DocOp::DeleteBlocks {
            first: *blocks.first()?,
            count: blocks.len(),
        })
    }

    /// Operations for the notes and comments whose places go away with
    /// whole blocks.
    pub(crate) fn stories_of(&self, blocks: &[BlockId]) -> Vec<DocOp> {
        let mut out = Vec::new();
        for b in blocks {
            let nested;
            let paras: &[BlockId] = match self.doc.table(*b) {
                Some(_) => {
                    nested = self.table_paras(*b);
                    &nested
                }
                None => std::slice::from_ref(b),
            };
            let objects = paras.iter().filter_map(|p| self.doc.paragraph(*p));
            let objects = objects.flat_map(|p| &p.text.objects);
            out.extend(objects.filter_map(|o| match o.anchor()? {
                Anchor::Note(id) => self.delete_story(Container::Note(id)),
                Anchor::Comment(id) => self.delete_story(Container::Comment(id)),
                _ => None,
            }));
        }
        out
    }

    /// Keeps where comments and notes are up to date after an operation.
    pub(crate) fn follow_anchors(&mut self, op: &DocOp, inverse: &DocOp) {
        let objects = |op: &DocOp| match op {
            DocOp::InsertText { text, .. } => !text.objects.is_empty(),
            DocOp::InsertBlocks { blocks, .. } => blocks.blocks.iter().any(|(_, b)| match b {
                Block::Paragraph(p) => !p.text.objects.is_empty(),
                _ => false,
            }),
            _ => false,
        };
        let touches = objects(op) || objects(inverse);
        self.notes_changed |= touches;
        self.comments.stale |= touches;
        if self.comments.threads.is_empty() && self.note_refs.is_empty() {
            return;
        }
        let marked = |b: &BlockId| self.comments.marks.contains_key(b);
        let noted = |b: &BlockId| self.note_refs.iter().any(|r| r.1 == *b);
        match op {
            DocOp::InsertText { at, text } => {
                self.comments.shift(at.block, at.offset, 0, text.len())
            }
            DocOp::DeleteText { at, len } => self.comments.shift(at.block, at.offset, *len, 0),
            DocOp::Split { at, .. } => {
                let (m, n) = (marked(&at.block), noted(&at.block));
                self.comments.stale |= m;
                self.notes_changed |= n;
            }
            DocOp::Join { first } => {
                let second = match inverse {
                    DocOp::Split { new_id, .. } => *new_id,
                    _ => *first,
                };
                let (m, n) = (marked(first) || marked(&second), noted(&second));
                self.comments.stale |= m;
                self.notes_changed |= n;
            }
            DocOp::SetPage(_)
            | DocOp::SetMedia { .. }
            | DocOp::FormatText { .. }
            | DocOp::SetSpans { .. }
            | DocOp::FormatParagraph { .. }
            | DocOp::SetParaFormat { .. }
            | DocOp::SetColumnWidths { .. } => {}
            DocOp::InsertBlocks { .. } => self.comments.stale = true,
            _ => {
                self.comments.stale = true;
                self.notes_changed = true;
            }
        }
    }

    /// Numbers the notes again and lays out what shows another number.
    pub(crate) fn refresh_notes(&mut self) {
        let mut labels = NoteLabels::default();
        self.note_refs.clear();
        for kind in [NoteKind::Footnote, NoteKind::Endnote] {
            for r in self.doc.note_refs(kind) {
                self.note_refs.push((r.id, r.at.block));
                labels.insert(r.id, r.label);
            }
        }
        let old = std::mem::replace(&mut self.note_labels, labels);
        let renamed = |(id, _): &&(NoteId, BlockId)| old.get(id) != self.note_labels.get(id);
        let renamed: Vec<BlockId> = self.note_refs.iter().filter(renamed).map(|r| r.1).collect();
        let same = |id: &NoteId| old.get(id) == self.note_labels.get(id);
        self.note_flows.retain(|id, _| same(id));
        self.note_sizes.retain(|id, _| same(id));
        if matches!(self.story, Container::Note(id) if !same(&id)) {
            let shown: Vec<BlockId> = self.items.iter().map(|i| i.id).collect();
            shown.into_iter().for_each(|b| self.touch(b));
        }
        if !renamed.is_empty() {
            self.in_body(|c| renamed.into_iter().for_each(|b| c.touch(b)));
        }
    }

    // ---- Comments ----

    pub(crate) fn refresh_comments(&mut self) {
        if !std::mem::take(&mut self.comments.stale) {
            return;
        }
        self.comments.marks.clear();
        self.comments.threads.clear();
        self.comments.replies.clear();
        if self.doc.comments().next().is_none() {
            return;
        }
        let mut replies: HashMap<_, Vec<_>> = HashMap::new();
        for id in self.doc.comments() {
            let thread = self.doc.comment_thread(id);
            if thread != id {
                replies.entry(thread).or_default().push(id);
            }
        }
        self.comments.replies = replies;
        for c in self.doc.comment_ranges() {
            let first = self.doc.comment_thread(c.id) == c.id;
            if !first || self.doc.story(c.start.block) != Some(Container::Body) {
                continue;
            }
            self.comments.threads.push((c.id, c.start.block));
            let paras = match c.start.block == c.end.block {
                true => vec![c.start.block],
                false => self.in_body(|core| core.paras_between(c.start.block, c.end.block)),
            };
            for b in paras {
                let len = self.para_text(b).len();
                let start = if b == c.start.block {
                    c.start.offset
                } else {
                    0
                };
                let end = if b == c.end.block { c.end.offset } else { len };
                let marks = self.comments.marks.entry(b).or_default();
                marks.push((start.min(end)..end, c.id));
            }
        }
    }

    /// The comment whose text the caret is in.
    pub(crate) fn comment_at(&self, p: Pos) -> Option<CommentId> {
        let marks = self.comments.marks.get(&p.block)?;
        let inside = |r: &Range<usize>| r.start <= p.offset && p.offset <= r.end;
        let found = marks.iter().filter(|(r, _)| inside(r));
        found.min_by_key(|(r, _)| r.len()).map(|m| m.1)
    }
}

impl<S: Shaper> DocEditor<S> {
    // ---- What shows ----

    /// Which changes and comments show, and how.
    pub fn markup(&self) -> &Markup {
        &self.core.markup
    }

    /// Only the page changes, not the document.
    pub fn set_markup(&mut self, markup: Markup) {
        if self.core.markup == markup {
            return;
        }
        let hid = self.core.markup.hides_some() || markup.hides_some();
        self.core.markup = markup;
        // Colours alone are in the layout too.
        self.core.touch_all();
        self.core.in_body(|c| c.touch_all());
        self.core.sync();
        if hid {
            // The caret may be in what does not show any more.
            let head = self.core.sel.head.block;
            if self.core.is_unseen(head) {
                let near = self.core.next_para(head).or(self.core.prev_para(head));
                let to = Pos::new(near.unwrap_or(head), 0);
                self.core.sel = Selection {
                    anchor: to,
                    head: to,
                };
            }
            self.core.reveal();
        }
    }

    /// Everybody who changed or commented on something, sorted.
    pub fn reviewers(&self) -> Vec<String> {
        let doc = &self.core.doc;
        let changes = doc.changes().into_iter().map(|c| c.author);
        let comments = doc.comments().filter_map(|c| Some(doc.comment(c)?.author));
        let all: BTreeSet<String> = changes.chain(comments).collect();
        all.into_iter().collect()
    }

    // ---- Tracked changes ----

    /// The name tracked changes and comments get.
    pub fn set_author(&mut self, name: &str) {
        self.core.reviewer.author = name.to_string();
    }

    /// Seconds the local time is ahead of UTC, for the dates of changes and
    /// comments.
    pub fn set_local_offset(&mut self, seconds: i32) {
        self.core.reviewer.ahead = seconds.into();
    }

    pub fn author(&self) -> &str {
        &self.core.reviewer.author
    }

    /// Who changes something now, and when.
    pub fn signature(&self) -> Revision {
        let r = &self.core.reviewer;
        Revision::new(&r.author, &r.now())
    }

    pub fn is_tracking(&self) -> bool {
        self.core.reviewer.tracking
    }

    /// This goes into the file, too. A document that allows only tracked
    /// changes stays as it is.
    pub fn set_tracking(&mut self, on: bool) {
        if !on && !self.check_settle() {
            return;
        }
        self.history.end_merge();
        self.core.reviewer.tracking = on;
        if self.core.doc.tracking != on {
            self.core.doc.tracking = on;
            self.mark_unsaved();
        }
    }

    /// Selects the next or the previous tracked change, going round at the
    /// end. Returns false when there is none.
    pub fn next_change(&mut self, forward: bool) -> bool {
        self.core.sync();
        let changes = self.core.doc.changes_of(self.core.story);
        let core = &self.core;
        let (a, b) = core.ordered();
        // Changes in tables inside tables have no place on the page.
        let shown = changes
            .iter()
            .filter(|c| core.item_of(c.start.block).is_some());
        let shown: Vec<&Change> = shown.collect();
        let at = core.key(if forward { b } else { a });
        let found = match forward {
            true => {
                let next = |c: &&&Change| match a == b {
                    true => core.key(c.start) >= at,
                    false => core.key(c.start) >= at && core.key(c.end) > at,
                };
                shown.iter().find(next).or(shown.first())
            }
            false => {
                let before = |c: &&&Change| core.key(c.end) <= at && core.key(c.start) < at;
                shown.iter().rfind(before).or(shown.last())
            }
        };
        let Some((start, end)) = found.map(|c| (c.start, c.end)) else {
            return false;
        };
        self.select_range(start, end);
        true
    }

    /// Whether the selection or the caret touches a tracked change.
    pub fn change_here(&self) -> bool {
        !self.changes_here().is_empty()
    }

    fn changes_here(&self) -> Vec<Change> {
        let (a, b) = self.core.ordered();
        if a != b {
            return self.core.doc.changes_in(a, b).unwrap_or_default();
        }
        // The change the caret is in or right behind, as a whole.
        let len = self.core.para_text(a.block).len();
        let (from, to) = (Pos::new(a.block, 0), Pos::new(a.block, len));
        let near = self.core.doc.changes_in(from, to).unwrap_or_default();
        let at = near
            .iter()
            .find(|c| c.start.offset <= a.offset && a.offset <= c.end.offset)
            .cloned();
        at.into_iter().collect()
    }

    /// Accepts or rejects the changes in the selection or the one at the
    /// caret, then goes to the next.
    pub fn settle_here(&mut self, accept: bool) -> bool {
        if !self.check_settle() {
            return false;
        }
        let (a, b) = self.core.ordered();
        let ops = if a != b {
            self.core.doc.settle_changes(a, b, accept)
        } else {
            match self.changes_here().first() {
                Some(c) => self.core.doc.settle_change(c, accept),
                None => return self.next_change(true),
            }
        };
        let label = if accept {
            "Accept change"
        } else {
            "Reject change"
        };
        let done = ops.is_ok_and(|ops| !ops.is_empty() && self.apply_ops(label, ops).is_ok());
        if done {
            let head = self.core.sel.head;
            self.core.sel = Selection { anchor: head, head };
            self.next_change(true);
        }
        done
    }

    /// Accepts or rejects every change in the document as one undo step.
    pub fn settle_all(&mut self, accept: bool) {
        if !self.check_settle() {
            return;
        }
        let ops = self.core.doc.settle_all_changes(accept);
        let label = if accept { "Accept all" } else { "Reject all" };
        let _ = self.apply_ops(label, ops);
    }

    // ---- Comments ----

    /// Whether there are comments to show in the margin.
    pub fn has_comments(&mut self) -> bool {
        self.core.refresh_comments();
        self.core.markup.comments && !self.core.comments.threads.is_empty()
    }

    /// Whether a comment can be put on the selection.
    pub fn can_comment(&self) -> bool {
        self.core.story == Container::Body
    }

    /// The comment whose text the caret is in.
    pub fn comment_here(&self) -> Option<CommentId> {
        self.core.comment_at(self.core.sel.head)
    }

    /// Comments on the selection, or on the word at the caret.
    pub fn add_comment(&mut self, text: &str) -> Option<CommentId> {
        if !self.can_comment() || text.trim().is_empty() {
            return None;
        }
        let kept = self.core.sel;
        let (mut a, mut b) = self.core.ordered();
        if a == b {
            self.core.select_word(a);
            (a, b) = self.core.ordered();
            self.core.sel = kept;
        }
        let info = self.comment_info();
        let made = self.core.doc.add_comment(a, b, info, text.trim());
        let (id, ops) = made.ok()?;
        self.apply_as(Kind::Comment, "Comment", ops).ok()?;
        Some(id)
    }

    fn comment_info(&self) -> CommentInfo {
        let author = self.core.reviewer.author.clone();
        let initials = author
            .split_whitespace()
            .filter_map(|w| w.chars().next())
            .take(3)
            .collect();
        CommentInfo {
            author,
            initials,
            date: Some(self.core.reviewer.now()),
            ..CommentInfo::default()
        }
    }

    pub fn reply_to_comment(&mut self, to: CommentId, text: &str) -> bool {
        if text.trim().is_empty() {
            return false;
        }
        let info = self.comment_info();
        match self.core.doc.reply_to_comment(to, info, text.trim()) {
            Ok((_, ops)) => self.apply_as(Kind::Comment, "Reply", ops).is_ok(),
            Err(_) => false,
        }
    }

    pub fn set_comment_text(&mut self, id: CommentId, text: &str) -> bool {
        match self.core.doc.set_comment_text(id, text.trim()) {
            Ok(ops) => self.apply_as(Kind::Comment, "Edit comment", ops).is_ok(),
            Err(_) => false,
        }
    }

    pub fn resolve_comment(&mut self, id: CommentId, resolved: bool) -> bool {
        match self.core.doc.resolve_comment(id, resolved) {
            Ok(ops) => self.apply_as(Kind::Comment, "Resolve comment", ops).is_ok(),
            Err(_) => false,
        }
    }

    pub fn delete_comment(&mut self, id: CommentId) -> bool {
        match self.core.doc.delete_comment(id) {
            Ok(ops) => self.apply_as(Kind::Comment, "Delete comment", ops).is_ok(),
            Err(_) => false,
        }
    }

    /// Deletes all comments, or those that are resolved, as one step.
    pub fn delete_comments(&mut self, resolved: bool) {
        let doc = &self.core.doc;
        let gone = |id: &CommentId| {
            let thread = doc.comment_thread(*id);
            thread == *id && (!resolved || doc.comment(*id).is_some_and(|c| c.resolved))
        };
        let gone: Vec<CommentId> = doc.comments().filter(gone).collect();
        let mut trial = doc.clone();
        let mut all = Vec::new();
        for id in gone {
            let Ok(ops) = trial.delete_comment(id) else {
                continue;
            };
            if ops.iter().any(|op| trial.apply(op).is_err()) {
                return;
            }
            all.extend(ops);
        }
        if !all.is_empty() {
            let _ = self.apply_as(Kind::Comment, "Delete comments", all);
        }
    }

    /// The comment threads whose text starts in or near the viewport.
    pub fn comment_cards(&mut self) -> Vec<CommentCard> {
        self.seen(|e| e.find_comment_cards())
    }

    fn find_comment_cards(&mut self) -> Vec<CommentCard> {
        self.core.settle();
        self.core.refresh_comments();
        if self.core.comments.threads.is_empty() || !self.core.markup.comments {
            return Vec::new();
        }
        let head = self.core.sel.head;
        let active = self.core.comment_at(head);
        let core = &mut self.core;
        let top = core.view_top();
        let height = core.view_height as f64;
        let near = core.in_body(|c| {
            let from = c.scroll_item;
            let threads = &c.comments.threads;
            let first = threads.partition_point(|t| c.item_of(t.1).is_some_and(|i| i < from));
            let mut out = Vec::new();
            for k in first.. {
                let Some((id, block)) = c.comments.threads.get(k).copied() else {
                    break;
                };
                let Some(i) = c.item_of(block) else { continue };
                if c.item_top(i) > top + height {
                    break;
                }
                let marks = c.comments.marks.get(&block);
                let mark = marks.and_then(|m| m.iter().find(|m| m.1 == id));
                let at = mark.map_or(0, |m| m.0.start);
                let (x, y, h) = c.caret(Pos::new(block, at), false);
                if y >= top - 40.0 && y < top + height {
                    out.push((id, x, (y - top) as f32, h));
                }
            }
            out
        });
        let doc = &self.core.doc;
        let replies = &self.core.comments.replies;
        let one = |id: CommentId| {
            let info = doc.comment(id).unwrap_or_default();
            CommentText {
                id,
                author: info.author,
                date: info.date,
                text: doc.story_text(Container::Comment(id)),
            }
        };
        let without = &self.core.markup.without;
        near.into_iter()
            .filter(|n| {
                without.is_empty()
                    || doc
                        .comment(n.0)
                        .is_none_or(|c| !without.contains(&c.author))
            })
            .map(|(id, x, y, height)| CommentCard {
                id,
                x,
                y,
                height,
                resolved: doc.comment(id).is_some_and(|c| c.resolved),
                active: active == Some(id),
                notes: std::iter::once(id)
                    .chain(replies.get(&id).into_iter().flatten().copied())
                    .map(one)
                    .collect(),
            })
            .collect()
    }

    /// Selects the text of a comment.
    pub fn show_comment(&mut self, id: CommentId) -> bool {
        self.core.refresh_comments();
        self.close_header();
        let found = self.core.doc.comment_ranges();
        let Some(c) = found.iter().find(|c| c.id == id) else {
            return false;
        };
        self.select_range(c.start, c.end);
        true
    }

    /// Goes to the next or previous comment, round at the end.
    pub fn next_comment(&mut self, forward: bool) -> Option<CommentId> {
        self.close_header();
        self.core.refresh_comments();
        let core = &self.core;
        let here = self.core.key(self.core.ordered().0);
        let place = |(id, block): &(CommentId, BlockId)| {
            let marks = core.comments.marks.get(block)?;
            let at = marks.iter().find(|m| m.1 == *id)?.0.start;
            Some((core.key(Pos::new(*block, at)), *id))
        };
        let all: Vec<_> = core.comments.threads.iter().filter_map(place).collect();
        let found = match forward {
            true => all.iter().find(|c| c.0 > here).or(all.first()),
            false => all.iter().rfind(|c| c.0 < here).or(all.last()),
        };
        let id = found?.1;
        self.show_comment(id).then_some(id)
    }
}

/// Whether text at a paragraph's place says something about a change kind
/// that has no text of its own.
pub fn change_label(kind: ChangeKind) -> &'static str {
    match kind {
        ChangeKind::Inserted => "Inserted",
        ChangeKind::Deleted => "Deleted",
        ChangeKind::Formatted => "Formatted",
        ChangeKind::ParagraphFormatted => "Paragraph formatted",
        ChangeKind::RowInserted => "Row inserted",
        ChangeKind::RowDeleted => "Row deleted",
        ChangeKind::CellInserted => "Cell inserted",
        ChangeKind::CellDeleted => "Cell deleted",
        ChangeKind::TableFormatted => "Table formatted",
    }
}

/// The labels notes show, by note.
pub(crate) type NoteLabels = HashMap<NoteId, String>;
