//! Edits made as tracked changes, and accepting or rejecting changes.
//!
//! Everything here returns ordinary operations to apply in order as one
//! transaction, so undo and suggestions work as for any other edit.

use std::collections::HashMap;
use std::sync::Arc;

use crate::doc::*;

use super::DocOp;

/// What happens to a piece of text or a paragraph mark.
enum Fate {
    Keep,
    Set(CharFormat),
    /// Taken out. A marker in it stays, with this formatting.
    Remove(CharFormat),
}

/// The blocks of a container while operations on it are planned from its
/// end towards its start.
struct Siblings {
    ids: Vec<BlockId>,
    index: HashMap<BlockId, usize>,
    /// For each block that is gone a later one; itself for the others.
    alive: Vec<usize>,
}

impl Siblings {
    /// The first block from `i` on that is still there, or the end.
    fn alive_from(&mut self, mut i: usize) -> usize {
        while let Some(&next) = self.alive.get(i)
            && next != i
        {
            // Each look makes the way shorter for the next one.
            self.alive[i] = self.alive.get(next).copied().unwrap_or(next);
            i = self.alive[i];
        }
        i
    }
}

/// Plans operations on paragraphs, the last paragraph first, so that the
/// offsets and blocks of those still to come stay valid.
struct Planner<'a> {
    doc: &'a Doc,
    siblings: HashMap<Container, Siblings>,
    /// The format planned for paragraphs that change.
    formats: HashMap<BlockId, ParaFormat>,
    /// Joins a paragraph that got empty with the next one instead of
    /// deleting it, so that positions in it stay valid.
    keep_first: bool,
    ops: Vec<DocOp>,
}

impl<'a> Planner<'a> {
    fn new(doc: &'a Doc) -> Self {
        Planner {
            doc,
            siblings: HashMap::new(),
            formats: HashMap::new(),
            keep_first: false,
            ops: Vec::new(),
        }
    }

    fn siblings(&mut self, c: Container) -> &mut Siblings {
        let doc = self.doc;
        self.siblings.entry(c).or_insert_with(|| {
            let ids = doc.children(c).unwrap_or_default().to_vec();
            Siblings {
                index: ids.iter().enumerate().map(|(i, b)| (*b, i)).collect(),
                alive: (0..ids.len()).collect(),
                ids,
            }
        })
    }

    /// The block that will follow `id` in its container.
    fn next(&mut self, id: BlockId) -> Option<BlockId> {
        let s = self.siblings(self.doc.parent(id)?);
        let i = *s.index.get(&id)?;
        let next = s.alive_from(i + 1);
        s.ids.get(next).copied()
    }

    fn gone(&mut self, id: BlockId) {
        let Some(c) = self.doc.parent(id) else { return };
        let s = self.siblings(c);
        if let Some(&i) = s.index.get(&id) {
            s.alive[i] = i + 1;
        }
    }

    /// Takes note of the tables that `ops` delete.
    fn without_tables(&mut self, ops: &[DocOp]) {
        for (i, op) in ops.iter().enumerate() {
            let DocOp::DeleteBlocks { first, .. } = op else {
                continue;
            };
            let back = |op: &DocOp| matches!(op, DocOp::InsertBlocks { blocks, .. } if blocks.top.contains(first));
            if !ops.get(i + 1).is_some_and(back) {
                self.gone(*first);
            }
        }
    }

    /// Whether an earlier paragraph stays in the container of `id`.
    fn has_earlier(&mut self, id: BlockId) -> bool {
        let doc = self.doc;
        let Some(c) = doc.parent(id) else {
            return false;
        };
        let s = self.siblings(c);
        let end = s.index.get(&id).copied().unwrap_or(0);
        s.ids[..end].iter().any(|b| doc.paragraph(*b).is_some())
    }

    /// Plans one paragraph. `text` decides about each piece of the segment
    /// (told whether it is a marker) and `format` about the paragraph: its
    /// new format and whether its mark goes away.
    fn paragraph(
        &mut self,
        s: &Segment,
        text: impl Fn(&CharFormat, bool) -> Fate,
        format: impl FnOnce(&ParaFormat) -> (ParaFormat, bool),
    ) {
        let Some(p) = self.doc.paragraph(s.block) else {
            return;
        };
        let mut spans: Vec<Span> = Vec::new();
        let mut removed: Vec<(usize, usize)> = Vec::new();
        let mut changed = false;
        for (at, len, f, marker) in pieces(&p.text, s.from, s.to) {
            let new = match text(f, marker) {
                Fate::Keep => f.clone(),
                Fate::Set(new) => {
                    changed |= new != *f;
                    new
                }
                Fate::Remove(new) if marker => {
                    changed |= new != *f;
                    new
                }
                Fate::Remove(_) => {
                    match removed.last_mut() {
                        Some((_, end)) if *end == at => *end = at + len,
                        _ => removed.push((at, at + len)),
                    }
                    f.clone()
                }
            };
            match spans.last_mut() {
                Some(last) if last.format == new => last.len += len,
                _ => spans.push(Span { len, format: new }),
            }
        }
        let (mut now, drop_mark) = format(&p.format);
        let left = p.text.len() - removed.iter().map(|(a, b)| b - a).sum::<usize>();
        // The paragraph this one is joined with, or that takes its place.
        let next = if drop_mark { self.next(s.block) } else { None };
        let next = next.filter(|n| self.doc.paragraph(*n).is_some());
        let goes = drop_mark
            && left == 0
            && !self.keep_first
            && now.comment.is_none()
            && (next.is_some() || (self.next(s.block).is_some() && self.has_earlier(s.block)));
        if goes {
            self.ops.push(DocOp::DeleteBlocks {
                first: s.block,
                count: 1,
            });
            self.gone(s.block);
            return;
        }
        if changed {
            self.ops.push(DocOp::SetSpans {
                at: Pos::new(s.block, s.from),
                spans,
            });
        }
        for (a, b) in removed.iter().rev() {
            self.ops.push(DocOp::DeleteText {
                at: Pos::new(s.block, *a),
                len: b - a,
            });
        }
        if let Some(n) = next {
            let theirs = match self.formats.get(&n) {
                Some(f) => f,
                None => &self.doc.paragraph(n).expect("checked above").format,
            };
            // The mark that stays is the next paragraph's. A paragraph with
            // nothing to show takes the look of that one too.
            let bare = p
                .text
                .objects_at()
                .filter(|(_, o)| o.is_marker())
                .filter(|(at, _)| !removed.iter().any(|(a, b)| a <= at && at < b))
                .count()
                * OBJECT.len_utf8()
                == left;
            now = ParaFormat {
                mark: theirs.mark.clone(),
                comment: now.comment.clone(),
                ..if bare { theirs.clone() } else { now }
            };
        }
        if now != p.format {
            self.ops.push(DocOp::SetParaFormat {
                block: s.block,
                format: now.clone(),
            });
            self.formats.insert(s.block, now);
        }
        if let Some(n) = next {
            self.ops.push(DocOp::Join { first: s.block });
            self.gone(n);
        }
    }
}

/// The formatting runs in `from..to` as (start, length, format, is it a
/// marker), with every marker on its own.
fn pieces(text: &RichText, from: usize, to: usize) -> Vec<(usize, usize, &CharFormat, bool)> {
    let markers: Vec<usize> = text
        .objects_at()
        .filter(|(at, o)| (from..to).contains(at) && o.is_marker())
        .map(|(at, _)| at)
        .collect();
    let mut markers = markers.into_iter().peekable();
    let mut out = Vec::new();
    let mut start = 0;
    for span in &text.spans {
        let (mut a, b) = (start.max(from), (start + span.len).min(to));
        start += span.len;
        while a < b {
            match markers.peek() {
                Some(&m) if m == a => {
                    markers.next();
                    let len = OBJECT.len_utf8();
                    out.push((a, len, &span.format, true));
                    a += len;
                }
                Some(&m) if m < b => {
                    out.push((a, m - a, &span.format, false));
                    a = m;
                }
                _ => {
                    out.push((a, b - a, &span.format, false));
                    a = b;
                }
            }
        }
        if start >= to {
            break;
        }
    }
    out
}

/// A mark format, or none when it says nothing.
fn some_mark(f: CharFormat) -> Option<Arc<CharFormat>> {
    (f != CharFormat::default()).then(|| Arc::new(f))
}

/// Which changes to accept or reject.
#[derive(Default)]
pub(crate) struct Only {
    kind: Option<ChangeKind>,
    author: Option<String>,
}

impl Only {
    pub fn wants(&self, kind: ChangeKind, r: &Revision) -> bool {
        self.kind.is_none_or(|k| k == kind) && self.author.as_ref().is_none_or(|a| *a == r.author)
    }
}

/// Accepts or rejects the wanted changes in `f`.
fn settle(f: &CharFormat, accept: bool, only: &Only) -> Fate {
    let on = |k, r: &Option<Arc<Revision>>| r.as_ref().is_some_and(|r| only.wants(k, r));
    let inserted = on(ChangeKind::Inserted, &f.inserted);
    let deleted = on(ChangeKind::Deleted, &f.deleted);
    let change = f.change.as_deref();
    let change = change.filter(|c| only.wants(ChangeKind::Formatted, &c.revision));
    if !(inserted || deleted || change.is_some()) {
        return Fate::Keep;
    }
    let mut new = match change {
        Some(c) if !accept => CharFormat {
            link: f.link.clone(),
            ..c.old.clone()
        },
        Some(_) => CharFormat {
            change: None,
            ..f.clone()
        },
        None => f.clone(),
    };
    new.inserted = f.inserted.clone().filter(|_| !inserted);
    new.deleted = f.deleted.clone().filter(|_| !deleted);
    if (accept && deleted) || (!accept && inserted) {
        Fate::Remove(new)
    } else {
        Fate::Set(new)
    }
}

/// Text formatting `props` applied to `f` as a tracked change.
fn tracked_props(f: &CharFormat, props: &[CharProp], by: &Revision) -> CharFormat {
    let mut new = f.clone();
    for p in props {
        new.apply(p);
    }
    let own = f.inserted.as_ref().is_some_and(|r| r.author == by.author);
    if new == *f || own {
        return new;
    }
    let old = match &f.change {
        Some(c) => c.old.clone(),
        None => CharFormat {
            link: None,
            ..f.untracked()
        },
    };
    let plain = CharFormat {
        link: None,
        ..new.untracked()
    };
    new.change = match &f.change {
        _ if plain == old => None,
        Some(c) => Some(c.clone()),
        None => Some(Arc::new(FormatChange {
            revision: by.clone(),
            old,
        })),
    };
    new
}

impl Doc {
    /// Inserts `text` as a tracked insertion.
    pub fn tracked_insert(&self, at: Pos, mut text: RichText, by: &Revision) -> Vec<DocOp> {
        let by = Arc::new(by.clone());
        for s in &mut text.spans {
            s.format.inserted = Some(by.clone());
            s.format.deleted = None;
            s.format.change = None;
        }
        text.normalize();
        if text.is_empty() {
            return Vec::new();
        }
        vec![DocOp::InsertText { at, text }]
    }

    /// Deletes the text between two positions as a tracked deletion: it
    /// stays in the document, marked. What `by` inserted goes away at once,
    /// and comment anchors stay. The earlier of the two positions is still
    /// valid afterwards. Inside one paragraph the cost does not
    /// depend on the size of the document.
    pub fn tracked_delete(
        &self,
        start: Pos,
        end: Pos,
        by: &Revision,
    ) -> Result<Vec<DocOp>, DocError> {
        let mut segments = self.segments(start, end)?;
        let (mut ops, gone) = self.delete_tables_between(&segments, by);
        segments.retain(|s| !gone.contains(&s.block));
        let mut plan = Planner::new(self);
        plan.without_tables(&ops);
        self.plan_delete(&mut plan, &segments, by);
        ops.extend(plan.ops);
        Ok(ops)
    }

    /// Marks text as deleted, and the marks between paragraphs.
    pub(crate) fn delete_segments(&self, segments: &[Segment], by: &Revision) -> Vec<DocOp> {
        let mut plan = Planner::new(self);
        self.plan_delete(&mut plan, segments, by);
        plan.ops
    }

    fn plan_delete(&self, plan: &mut Planner, segments: &[Segment], by: &Revision) {
        let revision = Arc::new(by.clone());
        let own = |f: &CharFormat| f.inserted.as_ref().is_some_and(|r| r.author == by.author);
        plan.keep_first = true;
        for s in segments.iter().rev() {
            let next = if s.mark { plan.next(s.block) } else { None };
            // The mark that ends a cell, or stands before a table, stays.
            let mark = next.is_some_and(|n| self.paragraph(n).is_some());
            plan.paragraph(
                s,
                |f, marker| {
                    if marker || f.deleted.is_some() {
                        Fate::Keep
                    } else if own(f) {
                        Fate::Remove(f.clone())
                    } else {
                        Fate::Set(CharFormat {
                            deleted: Some(revision.clone()),
                            ..f.clone()
                        })
                    }
                },
                |f| {
                    let m = f.mark.as_deref().cloned().unwrap_or_default();
                    if !mark || m.deleted.is_some() {
                        return (f.clone(), false);
                    }
                    if own(&m) {
                        return (f.clone(), true);
                    }
                    let mut f = f.clone();
                    f.mark = Some(Arc::new(CharFormat {
                        deleted: Some(revision.clone()),
                        ..m
                    }));
                    (f, false)
                },
            );
        }
    }

    /// Replaces the text between two positions with `text`, tracked: the
    /// new text follows the deleted text.
    pub fn tracked_replace(
        &self,
        start: Pos,
        end: Pos,
        text: RichText,
        by: &Revision,
    ) -> Result<Vec<DocOp>, DocError> {
        let segments = self.segments(start, end)?;
        let last = segments.last().expect("a range has a paragraph");
        let mut ops = self.tracked_insert(Pos::new(last.block, last.to), text, by);
        ops.extend(self.tracked_delete(start, end, by)?);
        Ok(ops)
    }

    /// Splits a paragraph at `at`, tracked. As with [`DocOp::Split`] the new
    /// paragraph `new_id` follows and gets `format`, or the same format.
    pub fn tracked_split(
        &self,
        at: Pos,
        new_id: BlockId,
        format: Option<ParaFormat>,
        by: &Revision,
    ) -> Result<Vec<DocOp>, DocError> {
        let old = &self.check_pos(at)?.format;
        // The old mark ends the second half; the first half's is new.
        let mark = old.mark.as_deref().map(CharFormat::untracked);
        let mark = CharFormat {
            inserted: Some(Arc::new(by.clone())),
            ..mark.unwrap_or_default()
        };
        let second = ParaFormat {
            mark: old.mark.clone(),
            comment: None,
            ..format.unwrap_or_else(|| old.clone())
        };
        Ok(vec![
            DocOp::Split {
                at,
                new_id,
                format: Some(second),
            },
            DocOp::FormatParagraph {
                block: at.block,
                props: vec![ParaProp::Mark(Some(Arc::new(mark)))],
            },
        ])
    }

    /// Changes character formatting as a tracked change. Setting text back
    /// to how it was removes the change. Files cannot track where a link
    /// goes, so as in Word text with a new link replaces the old text.
    pub fn tracked_format(
        &self,
        start: Pos,
        end: Pos,
        props: &[CharProp],
        by: &Revision,
    ) -> Result<Vec<DocOp>, DocError> {
        let segments = self.segments(start, end)?;
        let links = |p: &&CharProp| matches!(p, CharProp::Link(_));
        if let Some(CharProp::Link(link)) = props.iter().rev().find(links) {
            let rest: Vec<_> = props.iter().filter(|p| !links(p)).cloned().collect();
            let ops = segments.iter().rev();
            let ops = ops.flat_map(|s| self.tracked_link(s, link, &rest, by));
            return Ok(ops.collect());
        }
        let mut plan = Planner::new(self);
        for s in segments {
            plan.paragraph(
                &s,
                |f, marker| match marker {
                    true => Fate::Keep,
                    false => Fate::Set(tracked_props(f, props, by)),
                },
                |f| (f.clone(), false),
            );
        }
        Ok(plan.ops)
    }

    /// Links the text of one segment and formats it with `rest`.
    fn tracked_link(
        &self,
        s: &Segment,
        link: &Option<Link>,
        rest: &[CharProp],
        by: &Revision,
    ) -> Vec<DocOp> {
        let Some(p) = self.paragraph(s.block) else {
            return Vec::new();
        };
        let revision = Arc::new(by.clone());
        // Notes and the like must not be there twice: they get no link.
        let whole = |at: &usize| matches!(p.text.object_at(*at), None | Some(Inline::Image(_)));
        let mut spans: Vec<Span> = Vec::new();
        let mut twice: Vec<(usize, RichText)> = Vec::new();
        for (at, len, f, marker) in pieces(&p.text, s.from, s.to) {
            if marker {
                spans.push(Span {
                    len,
                    format: f.clone(),
                });
                continue;
            }
            let mut a = at;
            while a < at + len {
                let text = &p.text.text[a..at + len];
                let object = text.match_indices(OBJECT).map(|(i, _)| a + i);
                let object = object.into_iter().find(|i| !whole(i));
                let b = match object {
                    Some(i) if i == a => a + OBJECT.len_utf8(),
                    Some(i) => i,
                    None => at + len,
                };
                let mut format = tracked_props(f, rest, by);
                let own = f.inserted.as_ref().is_some_and(|r| r.author == by.author);
                if object == Some(a) || f.link == *link || f.deleted.is_some() {
                } else if own {
                    format.link = link.clone();
                } else {
                    let mut new = CharFormat {
                        link: link.clone(),
                        ..f.untracked()
                    };
                    for prop in rest {
                        new.apply(prop);
                    }
                    new.inserted = Some(revision.clone());
                    let mut text = p.text.slice(a..b);
                    let end = text.len();
                    text.spans = vec![Span {
                        len: end,
                        format: new,
                    }];
                    match twice.last_mut() {
                        Some((end, before)) if *end == a => {
                            *end = b;
                            before.append(text);
                        }
                        _ => twice.push((b, text)),
                    }
                    format = CharFormat {
                        deleted: Some(revision.clone()),
                        ..f.clone()
                    };
                }
                match spans.last_mut() {
                    Some(last) if last.format == format => last.len += b - a,
                    _ => spans.push(Span { len: b - a, format }),
                }
                a = b;
            }
        }
        let mut ops = Vec::new();
        if !spans.is_empty() {
            ops.push(DocOp::SetSpans {
                at: Pos::new(s.block, s.from),
                spans,
            });
        }
        let twice = twice.into_iter().rev();
        ops.extend(twice.map(|(at, text)| DocOp::InsertText {
            at: Pos::new(s.block, at),
            text,
        }));
        ops
    }

    /// Changes the formatting of every paragraph between two positions as a
    /// tracked change.
    pub fn tracked_format_paragraphs(
        &self,
        start: Pos,
        end: Pos,
        props: &[ParaProp],
        by: &Revision,
    ) -> Result<Vec<DocOp>, DocError> {
        let plain = |f: &ParaFormat| ParaFormat {
            mark: None,
            change: None,
            comment: None,
            ..f.clone()
        };
        let mut ops = Vec::new();
        for s in self.segments(start, end)? {
            let Some(p) = self.paragraph(s.block) else {
                continue;
            };
            let mut new = p.format.clone();
            for prop in props {
                new.apply(prop);
            }
            if new == p.format {
                continue;
            }
            let old = match &p.format.change {
                Some(c) => c.old.clone(),
                None => plain(&p.format),
            };
            new.change = match &p.format.change {
                _ if plain(&new) == old => None,
                Some(c) => Some(c.clone()),
                None => Some(Arc::new(ParaChange {
                    revision: by.clone(),
                    old,
                })),
            };
            ops.push(DocOp::SetParaFormat {
                block: s.block,
                format: new,
            });
        }
        Ok(ops)
    }

    /// Accepts or rejects every change between two positions.
    pub fn settle_changes(
        &self,
        start: Pos,
        end: Pos,
        accept: bool,
    ) -> Result<Vec<DocOp>, DocError> {
        Ok(self.settle_segments(&self.segments(start, end)?, accept, &Only::default()))
    }

    /// Accepts or rejects one change, as [`Doc::changes`] gave it.
    pub fn settle_change(&self, change: &Change, accept: bool) -> Result<Vec<DocOp>, DocError> {
        let mut segments = self.segments(change.start, change.end)?;
        if let Some(last) = segments.last_mut() {
            last.mark = change.mark;
        }
        let mut only = Only {
            kind: Some(change.kind),
            author: None,
        };
        let text = match change.kind {
            ChangeKind::RowInserted | ChangeKind::CellInserted => ChangeKind::Inserted,
            ChangeKind::RowDeleted | ChangeKind::CellDeleted => ChangeKind::Deleted,
            _ => return Ok(self.settle_segments(&segments, accept, &only)),
        };
        // With a row or cell goes what its author did to the text in it.
        only.author = Some(change.author.clone());
        let (mut ops, gone) = self.settle_tables(&segments, accept, &only);
        segments.retain(|s| !gone.contains(&s.block));
        only.kind = Some(text);
        ops.extend(self.settle_text(&segments, accept, &only, Planner::new(self)));
        Ok(ops)
    }

    /// Accepts or rejects every change in the document, headers, footers,
    /// notes and comments included.
    pub fn settle_all_changes(&self, accept: bool) -> Vec<DocOp> {
        self.stories()
            .into_iter()
            .flat_map(|s| self.settle_segments(&self.story_segments(s), accept, &Only::default()))
            .collect()
    }

    fn settle_segments(&self, segments: &[Segment], accept: bool, only: &Only) -> Vec<DocOp> {
        let (mut ops, gone) = self.settle_tables(segments, accept, only);
        let mut plan = Planner::new(self);
        plan.without_tables(&ops);
        let mut segments = segments.to_vec();
        segments.retain(|s| !gone.contains(&s.block));
        ops.extend(self.settle_text(&segments, accept, only, plan));
        ops
    }

    fn settle_text(
        &self,
        segments: &[Segment],
        accept: bool,
        only: &Only,
        mut plan: Planner,
    ) -> Vec<DocOp> {
        for s in segments.iter().rev() {
            let Some(p) = self.paragraph(s.block) else {
                continue;
            };
            let whole = s.mark || (s.from == 0 && s.to == p.text.len());
            let tracked = p.format.change.is_some()
                || p.format.mark.is_some()
                || p.text.spans.iter().any(|s| {
                    let f = &s.format;
                    f.inserted.is_some() || f.deleted.is_some() || f.change.is_some()
                });
            if !tracked {
                continue;
            }
            plan.paragraph(
                s,
                |f, _| settle(f, accept, only),
                |f| {
                    let mut new = f.clone();
                    if let Some(c) = &f.change
                        && whole
                        && only.wants(ChangeKind::ParagraphFormatted, &c.revision)
                    {
                        new = match accept {
                            true => ParaFormat {
                                change: None,
                                ..new
                            },
                            false => ParaFormat {
                                mark: f.mark.clone(),
                                comment: f.comment.clone(),
                                change: None,
                                ..c.old.clone()
                            },
                        };
                    }
                    let mut drop_mark = false;
                    if let Some(m) = &f.mark
                        && s.mark
                    {
                        match settle(m, accept, only) {
                            Fate::Keep => {}
                            Fate::Set(m) => new.mark = some_mark(m),
                            Fate::Remove(m) => {
                                new.mark = some_mark(m);
                                drop_mark = true;
                            }
                        }
                    }
                    (new, drop_mark)
                },
            );
        }
        plan.ops
    }
}
