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
    /// For each block the first block from it on that is still there.
    alive: Vec<usize>,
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
        let next = *s.alive.get(i + 1)?;
        s.ids.get(next).copied()
    }

    fn gone(&mut self, id: BlockId) {
        let Some(c) = self.doc.parent(id) else { return };
        let s = self.siblings(c);
        if let Some(&i) = s.index.get(&id) {
            s.alive[i] = s.alive.get(i + 1).copied().unwrap_or(s.ids.len());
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

/// Accepts or rejects the changes in `f` of the wanted kind.
fn settle(f: &CharFormat, accept: bool, only: Option<ChangeKind>) -> Fate {
    let on = |k| only.is_none_or(|o| o == k);
    let inserted = f.inserted.is_some() && on(ChangeKind::Inserted);
    let deleted = f.deleted.is_some() && on(ChangeKind::Deleted);
    let change = f.change.as_deref().filter(|_| on(ChangeKind::Formatted));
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
        let revision = Arc::new(by.clone());
        let own = |f: &CharFormat| f.inserted.as_ref().is_some_and(|r| r.author == by.author);
        let mut plan = Planner::new(self);
        plan.keep_first = true;
        for s in self.segments(start, end)?.iter().rev() {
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
        Ok(plan.ops)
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
    /// to how it was removes the change.
    pub fn tracked_format(
        &self,
        start: Pos,
        end: Pos,
        props: &[CharProp],
        by: &Revision,
    ) -> Result<Vec<DocOp>, DocError> {
        let mut plan = Planner::new(self);
        for s in self.segments(start, end)? {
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
        Ok(self.settle_segments(&self.segments(start, end)?, accept, None))
    }

    /// Accepts or rejects one change, as [`Doc::changes`] gave it.
    pub fn settle_change(&self, change: &Change, accept: bool) -> Result<Vec<DocOp>, DocError> {
        let mut segments = self.segments(change.start, change.end)?;
        if let Some(last) = segments.last_mut() {
            last.mark = change.mark;
        }
        Ok(self.settle_segments(&segments, accept, Some(change.kind)))
    }

    /// Accepts or rejects every change in the document, headers, footers,
    /// notes and comments included.
    pub fn settle_all_changes(&self, accept: bool) -> Vec<DocOp> {
        self.stories()
            .into_iter()
            .flat_map(|s| self.settle_segments(&self.story_segments(s), accept, None))
            .collect()
    }

    fn settle_segments(
        &self,
        segments: &[Segment],
        accept: bool,
        only: Option<ChangeKind>,
    ) -> Vec<DocOp> {
        let mut plan = Planner::new(self);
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
                        && only.is_none_or(|k| k == ChangeKind::ParagraphFormatted)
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
