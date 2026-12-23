//! Mail merge in a document: its fields for one person, what is wrong with
//! them, and one document with the text for everybody.

use std::collections::BTreeMap;

use std::sync::Arc;

use crate::doc::*;

use super::DocOp;

mod copy;
mod labels;

pub use copy::Merged;
pub use labels::{ENVELOPES, EnvelopeSize, LABELS, LabelSize};

const MARK: usize = OBJECT.len_utf8();

/// What is wrong with the fields of a mail merge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MergeProblem {
    /// No field at all: everybody would get the same.
    NoFields,
    /// The list has no such column.
    NoColumn { name: String, at: Pos },
    /// A field or rule that cannot be worked out.
    Unclear { code: String, at: Pos },
    /// The column is empty for this many people; `first` is the place of
    /// one of them among those chosen.
    Empty {
        column: String,
        people: usize,
        first: usize,
        at: Pos,
    },
    /// An address needs a part that no column has, by its place in
    /// [`ADDRESS_PARTS`].
    NoPart { part: usize, at: Pos },
}

impl Doc {
    /// The fields of a mail merge that a story has, the outer ones only.
    /// Their [`Field::code`] has the fields inside them.
    pub(crate) fn merge_fields_of(&self, story: Container) -> Vec<Field> {
        let mut out: Vec<Field> = Vec::new();
        // The open fields; `Some` for one that is ours.
        let mut open: Vec<Option<Field>> = Vec::new();
        for block in self.blocks_within(story) {
            let Some(p) = self.paragraph(block) else {
                continue;
            };
            for (at, o) in p.text.objects_at() {
                let Inline::Opaque(o) = o else { continue };
                if o.kind == FIELD_END {
                    if let Some(Some(mut f)) = open.pop() {
                        f.end = Pos::new(block, at);
                        out.push(f);
                    }
                    continue;
                }
                let Some(code) = o.nested_code() else {
                    continue;
                };
                let inside = open.iter().any(Option::is_some);
                let after = Pos::new(block, at + MARK);
                let whole = o.is_whole_field();
                let ours = (!inside && is_merge_field(&code)).then(|| Field {
                    code,
                    start: Pos::new(block, at),
                    result: after,
                    end: after,
                    simple: whole,
                });
                match whole {
                    true => out.extend(ours),
                    false => open.push(ours),
                }
            }
        }
        out
    }

    /// The parts of a paragraph that are such fields, for showing where they
    /// are.
    pub fn merge_ranges(&self, block: BlockId) -> Vec<std::ops::Range<usize>> {
        let mut out = Vec::new();
        let Some(p) = self.paragraph(block) else {
            return out;
        };
        let mut open: Vec<Option<usize>> = Vec::new();
        for (at, o) in p.text.objects_at() {
            let Inline::Opaque(o) = o else { continue };
            if o.kind == FIELD_END {
                if let Some(Some(from)) = open.pop() {
                    out.push(from..at + MARK);
                }
            } else if let Some(code) = o.nested_code() {
                let ours = is_merge_field(&code) && open.iter().all(Option::is_none);
                match o.is_whole_field() {
                    true if ours => out.push(at..at + MARK),
                    true => {}
                    false => open.push(ours.then_some(at)),
                }
            }
        }
        out
    }

    /// All fields of a mail merge, the outer ones only, story by story.
    pub fn merge_fields(&self) -> Vec<Field> {
        let stories = self.stories().into_iter();
        stories.flat_map(|s| self.merge_fields_of(s)).collect()
    }

    /// Shows the values of the person who is at [`MailMerge::at`] of
    /// `chosen`, or the names of the fields without [`MailMerge::preview`].
    /// Only what differs is changed.
    pub fn show_merge(&self, merge: &MailMerge, data: &Recipients, chosen: &[usize]) -> Vec<DocOp> {
        let mut ops = Vec::new();
        for story in self.stories() {
            let mut at = merge.at;
            let mut edits = Vec::new();
            for f in self.merge_fields_of(story) {
                let new = match merge.preview {
                    false => unresolved(&f.code),
                    true => {
                        let row = MergeRow {
                            merge,
                            data,
                            row: chosen.get(at).copied(),
                            record: at + 1,
                            sequence: 1,
                        };
                        row.step(&f.code).map(|s| match s {
                            MergeStep::Text(text) => text,
                            MergeStep::Next => {
                                at += 1;
                                String::new()
                            }
                            MergeStep::Skip => String::new(),
                        })
                    }
                };
                edits.extend(new.map(|n| (f, n)));
            }
            // From the end, so that places stay valid.
            for (f, new) in edits.into_iter().rev() {
                ops.extend(self.set_whole_result(&f, &new));
            }
        }
        ops
    }

    /// Like `set_result`, also when the result has several paragraphs.
    fn set_whole_result(&self, f: &Field, new: &str) -> Vec<DocOp> {
        let (a, b) = (f.start.block, f.end.block);
        if a == b {
            return self.set_result(f, new);
        }
        let (Some(first), Some(parent)) = (self.paragraph(a), self.parent(a)) else {
            return Vec::new();
        };
        let kids = self.children(parent).unwrap_or_default();
        let place = |id| kids.iter().position(|k| *k == id);
        let (Some(from), Some(to)) = (place(a), place(b)) else {
            return Vec::new();
        };
        if from >= to || kids[from..to].iter().any(|k| self.paragraph(*k).is_none()) {
            return Vec::new();
        }
        let mut ops = Vec::new();
        if f.end.offset > 0 {
            ops.push(DocOp::DeleteText {
                at: Pos::new(b, 0),
                len: f.end.offset,
            });
        }
        if to - from > 1 {
            ops.push(DocOp::DeleteBlocks {
                first: kids[from + 1],
                count: to - from - 1,
            });
        }
        let len = first.text.len() - f.result.offset;
        if len > 0 {
            ops.push(DocOp::DeleteText { at: f.result, len });
        }
        ops.push(DocOp::Join { first: a });
        if !new.is_empty() {
            let format = match len {
                0 => first.text.format_at(f.start.offset),
                _ => first.text.format_at(f.result.offset),
            };
            let format = format.cloned().unwrap_or_default();
            ops.push(DocOp::insert_text(f.result, &clean_text(new), format));
        }
        ops
    }

    /// What would go wrong, in reading order. One look at every value.
    pub fn merge_problems(
        &self,
        merge: &MailMerge,
        data: &Recipients,
        chosen: &[usize],
    ) -> Vec<MergeProblem> {
        let fields = self.merge_fields();
        if fields.is_empty() {
            return vec![MergeProblem::NoFields];
        }
        let mut out: Vec<MergeProblem> = Vec::new();
        let mut columns: BTreeMap<usize, Pos> = BTreeMap::new();
        let mut parts: BTreeMap<usize, Pos> = BTreeMap::new();
        for f in &fields {
            let at = f.start;
            for name in columns_named(&f.code) {
                match MergeRow::column_for(merge, data, &name) {
                    // A rule can be about whether there is something.
                    Some(c) if f.code.trim_start().starts_with("MERGEFIELD") => {
                        columns.entry(c).or_insert(at);
                    }
                    Some(_) => {}
                    None => out.push(MergeProblem::NoColumn { name, at }),
                }
            }
            for sign in ["_FIRST0_", "_LAST0_", "_STREET1_", "_CITY_"] {
                let Some(part) = ADDRESS_PARTS.iter().position(|p| p.sign == sign) else {
                    continue;
                };
                if f.code.contains(sign) && merge.part_column(data, part).is_none() {
                    parts.entry(part).or_insert(at);
                }
            }
            let row = MergeRow {
                merge,
                data,
                row: chosen.first().copied(),
                record: 1,
                sequence: 1,
            };
            if row.step(&f.code).is_none() {
                out.push(MergeProblem::Unclear {
                    code: f.code.replace([FIELD_IN, FIELD_SHOWS, FIELD_OUT], " "),
                    at,
                });
            }
        }
        // A name in one column is no problem without a second one.
        let first = ADDRESS_PARTS.iter().position(|p| p.sign == "_FIRST0_");
        let last = ADDRESS_PARTS.iter().position(|p| p.sign == "_LAST0_");
        if let (Some(first), Some(last)) = (first, last)
            && parts.contains_key(&first) != parts.contains_key(&last)
        {
            parts.remove(&first);
            parts.remove(&last);
        }
        let no_part = |(part, at)| MergeProblem::NoPart { part, at };
        out.extend(parts.into_iter().map(no_part));
        for (c, at) in columns {
            let empty = |r: &&usize| data.value(**r, c).trim().is_empty();
            let people = chosen.iter().filter(empty).count();
            if people > 0 {
                out.push(MergeProblem::Empty {
                    column: data.columns()[c].clone(),
                    people,
                    first: chosen.iter().position(|r| empty(&r)).unwrap_or(0),
                    at,
                });
            }
        }
        out
    }
}
