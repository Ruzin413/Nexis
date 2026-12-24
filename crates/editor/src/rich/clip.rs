//! Copying and pasting tables, and parts of them.

use std::collections::HashMap;
use std::sync::Arc;

use ed_model::doc::script;
use ed_model::doc::{
    Block, BlockId, CharFormat, CharProp, Container, Doc, Fragment, Inline, OBJECT, ParaFormat,
    Paragraph, Pos, RichText, StyleKind, Table,
};
use ed_model::doc_ops::DocOp;
use ed_text::Shaper;

use super::core::Core;
use super::styles::char_props;

/// `r` as it can be pasted into `doc`: without the styles that it lacks,
/// and without its objects if it lacks a picture of them.
fn fitting_text(r: &RichText, doc: &Doc) -> RichText {
    let has = |o: &Inline| match o {
        Inline::Image(i) => i.keys().all(|k| doc.media.contains_key(k)),
        _ => true,
    };
    if !r.objects.iter().all(has) {
        let text: String = r.text.chars().filter(|c| *c != OBJECT).collect();
        let format = r.spans.first().map(|s| s.format.clone());
        return RichText::plain(&text, format.unwrap_or_default());
    }
    let mut r = r.clone();
    for s in &mut r.spans {
        let style = s.format.style.as_ref();
        if style.is_some_and(|s| !doc.styles.contains_key(s)) {
            s.format.style = None;
        }
    }
    r.normalize();
    r
}

/// The same for the format of a paragraph.
pub(super) fn fitting_format(f: &ParaFormat, doc: &Doc) -> ParaFormat {
    let mut f = f.clone();
    let style = f.style.as_ref();
    if style.is_some_and(|s| !doc.styles.contains_key(s)) {
        f.style = None;
    }
    let list = f.list.filter(|l| *l != 0);
    if list.is_some_and(|l| !doc.numbering.nums.contains_key(&l)) {
        (f.list, f.list_level) = (None, None);
    }
    f
}

impl<S: Shaper> Core<S> {
    /// Text to be pasted, as a tracked insertion if changes are tracked.
    pub(super) fn text_to_paste(&self, r: &RichText) -> RichText {
        let by = self.revision().map(Arc::new);
        let mut text = fitting_text(r, &self.doc);
        for s in &mut text.spans {
            s.format = s.format.untracked();
            s.format.inserted = by.clone();
        }
        script::mark_scripts(&mut text, false);
        text.normalize();
        text
    }

    /// Text cut out of a paragraph with a style of its own keeps the look
    /// it had from that, where the text around it looks different.
    pub(super) fn keep_look(&self, text: &mut RichText, from: &ParaFormat, to: &ParaFormat) {
        let default = self.doc.default_style(StyleKind::Paragraph).map(|s| &s.id);
        let style = from.style.as_ref().or(default);
        let known = style.is_some_and(|s| self.doc.styles.contains_key(s));
        if !known || style == default || style == to.style.as_ref().or(default) {
            return;
        }
        let plain = CharFormat::default();
        let unset = char_props(&plain);
        let was = char_props(&self.doc.resolve_char(from, &plain));
        let here = char_props(&self.doc.resolve_char(to, &plain));
        for s in &mut text.spans {
            let own = char_props(&s.format);
            let differ = (0..unset.len()).filter(|&i| was[i] != here[i] && own[i] == unset[i]);
            let props: Vec<&CharProp> = differ.map(|i| &was[i]).collect();
            props.into_iter().for_each(|p| s.format.apply(p));
        }
        text.normalize();
    }

    /// The blocks of a selection that cannot be told in paragraphs: the
    /// chosen cells as a table of their own, or everything from the first
    /// paragraph to the last with a table between them.
    pub(super) fn copy_blocks(&self) -> Option<Fragment> {
        let (a, b) = self.ordered();
        let mut out = Fragment::default();
        let tables = self.items.iter().any(|i| self.doc.table(i.id).is_some());
        if tables && self.selects_all() {
            // The text may begin or end with a table.
            for item in &self.items {
                self.collect(item.id, &mut out.blocks);
                out.top.push(item.id);
            }
            return Some(out);
        }
        if let Some(rect) = self.cell_rect(a.block, b.block) {
            let table = self.cells_alone(&rect)?;
            self.collect_cells(&table, &mut out.blocks);
            out.blocks.push((rect.table, Block::Table(table)));
            out.top.push(rect.table);
            return Some(out);
        }
        let (parent, first) = self.sibling_index(a.block)?;
        let (other, last) = self.sibling_index(b.block)?;
        let between = self.doc.children(parent)?.get(first..=last)?;
        let is_table = |b: &BlockId| self.doc.table(*b).is_some();
        if parent != other || !between.iter().any(is_table) {
            return None;
        }
        for id in between {
            if *id == a.block || *id == b.block {
                let mut p = self.doc.paragraph(*id)?.clone();
                let from = if *id == a.block { a.offset } else { 0 };
                let to = if *id == b.block {
                    b.offset
                } else {
                    p.text.len()
                };
                p.text = p.text.slice(from..to);
                out.blocks.push((*id, Block::Paragraph(p)));
            } else {
                self.collect(*id, &mut out.blocks);
            }
            out.top.push(*id);
        }
        Some(out)
    }

    /// Whether all of the text is selected, from its first letter to its last.
    pub(super) fn selects_all(&self) -> bool {
        let (a, b) = self.ordered();
        let last = b.offset == self.para_text(b.block).len();
        let whole = a.offset == 0 && last;
        whole && self.first_para() == Some(a.block) && self.last_para() == Some(b.block)
    }

    fn collect(&self, id: BlockId, out: &mut Vec<(BlockId, Block)>) {
        let Some(block) = self.doc.block(id) else {
            return;
        };
        if let Block::Table(t) = block {
            self.collect_cells(t, out);
        }
        out.push((id, block.clone()));
    }

    fn collect_cells(&self, t: &Table, out: &mut Vec<(BlockId, Block)>) {
        let cells = t.rows.iter().flat_map(|r| &r.cells);
        let blocks = cells.flat_map(|c| &c.blocks);
        blocks.for_each(|b| self.collect(*b, out));
    }

    /// Puts copied blocks at `at`. `None` in a cell, which takes text only.
    /// `notes` go along when they are its own.
    pub(super) fn paste_blocks(
        &mut self,
        at: Pos,
        clip: &Fragment,
        notes: bool,
    ) -> Option<(Vec<DocOp>, Pos)> {
        let (parent, index) = self.sibling_index(at.block)?;
        if matches!(parent, Container::Cell(_)) {
            return None;
        }
        let landing = self.doc.paragraph(at.block)?.format.clone();
        let mut all = self.fresh_blocks(clip, notes);
        // Text cut out of paragraphs goes on in the paragraph it lands in.
        let mut text_of = |all: &mut Fragment, id: Option<BlockId>| -> Option<RichText> {
            let id = id?;
            let k = all.blocks.iter().position(|b| b.0 == id)?;
            let Block::Paragraph(p) = &all.blocks[k].1 else {
                return None;
            };
            let (mut text, format) = (p.text.clone(), p.format.clone());
            all.blocks.remove(k);
            all.top.retain(|b| *b != id);
            self.keep_look(&mut text, &format, &landing);
            Some(text)
        };
        let end = all.top.last().copied();
        let tail = text_of(&mut all, end).unwrap_or_default();
        let mut ops = Vec::new();
        let (after, rest) = if at.offset == 0 {
            (index.checked_sub(1), at.block)
        } else {
            let start = all.top.first().copied();
            let lead = text_of(&mut all, start).unwrap_or_default();
            let split = Pos::new(at.block, at.offset + lead.len());
            if !lead.is_empty() {
                ops.push(DocOp::InsertText { at, text: lead });
            }
            let rest = self.doc.new_block_id();
            ops.extend(self.split_ops(split, rest, None));
            (Some(index), rest)
        };
        let after = after.and_then(|i| self.doc.children(parent)?.get(i).copied());
        // Two tables side by side would be one in Word.
        let is_table = |b: Option<BlockId>| b.is_some_and(|b| self.doc.table(b).is_some());
        let first = all.top.first().copied();
        let starts = all.blocks.iter().find(|b| Some(b.0) == first);
        if is_table(after) && starts.is_some_and(|b| matches!(b.1, Block::Table(_))) {
            let blank = self.doc.new_block_id();
            all.blocks
                .push((blank, Block::Paragraph(Paragraph::default())));
            all.top.insert(0, blank);
        }
        if !all.top.is_empty() {
            ops.push(DocOp::InsertBlocks {
                parent,
                after,
                blocks: all,
            });
        }
        let end = Pos::new(rest, tail.len());
        if !tail.is_empty() {
            let at = Pos::new(rest, 0);
            ops.push(DocOp::InsertText { at, text: tail });
        }
        Some((ops, end))
    }

    /// The same blocks with ids that this document has not used.
    fn fresh_blocks(&mut self, clip: &Fragment, notes: bool) -> Fragment {
        let ids = clip.blocks.iter().map(|b| (b.0, self.doc.new_block_id()));
        let ids: HashMap<BlockId, BlockId> = ids.collect();
        let new = |old: &[BlockId]| -> Vec<BlockId> {
            old.iter().filter_map(|b| ids.get(b).copied()).collect()
        };
        let mut blocks = Vec::new();
        for (id, block) in &clip.blocks {
            let block = match block {
                Block::Paragraph(p) => Block::Paragraph(Paragraph {
                    text: match notes {
                        true => self.text_to_paste(&p.text),
                        false => self.text_to_paste(&Self::without_anchors(&p.text)),
                    },
                    format: ParaFormat {
                        change: None,
                        comment: None,
                        mark: None,
                        origin: None,
                        ..fitting_format(&p.format, &self.doc)
                    },
                }),
                Block::Table(t) => {
                    let mut t = t.clone();
                    for cell in t.rows.iter_mut().flat_map(|r| &mut r.cells) {
                        cell.id = self.doc.new_cell_id();
                        cell.blocks = new(&cell.blocks);
                        cell.tracked = None;
                    }
                    Block::Table(t)
                }
                Block::Opaque(o) => Block::Opaque(o.clone()),
            };
            blocks.push((ids[id], block));
        }
        Fragment {
            top: new(&clip.top),
            blocks,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::DocEditor;
    use super::super::columns_tests::text;
    use super::*;

    type Ed = DocEditor<ed_text::FakeShaper>;

    /// The body, a table as its rows.
    fn body(e: &Ed) -> Vec<String> {
        let doc = e.doc();
        let words = |b: &BlockId| doc.paragraph(*b).unwrap().text.text.clone();
        let mut out = Vec::new();
        for b in doc.body() {
            let Some(t) = doc.table(*b) else {
                out.push(words(b));
                continue;
            };
            for r in &t.rows {
                let cells = r.cells.iter().map(|c| words(&c.blocks[0]));
                out.push(format!("| {}", cells.collect::<Vec<_>>().join(" ")));
            }
        }
        out
    }

    /// "Body 0", a table of 3 × 3 with the letters a to i, "Body 1".
    fn with_table() -> (Ed, BlockId) {
        let mut e = text(2);
        let second = Pos::new(e.doc().body()[1], 0);
        e.select_range(second, second);
        assert!(e.insert_table(3, 3));
        for (i, c) in ('a'..='i').enumerate() {
            if i > 0 {
                assert!(e.tab_cell(false));
            }
            e.type_text(&c.to_string());
        }
        let table = e.doc().body()[1];
        assert!(e.doc().table(table).is_some());
        (e, table)
    }

    fn cell(e: &Ed, table: BlockId, r: usize, c: usize) -> Pos {
        Pos::new(e.doc().table(table).unwrap().rows[r].cells[c].blocks[0], 0)
    }

    #[test]
    fn copied_cells_are_pasted_as_a_table() {
        let (mut e, table) = with_table();
        let old = body(&e);
        let (from, to) = (cell(&e, table, 1, 1), cell(&e, table, 2, 2));
        e.select_range(from, to);
        let clip = e.copy().unwrap();
        let last = *e.doc().body().last().unwrap();
        e.select_range(Pos::new(last, 2), Pos::new(last, 2));
        e.paste_clip(&clip);
        let (start, end) = old.last().unwrap().split_at(2);
        let mut wanted = old[..old.len() - 1].to_vec();
        wanted.extend([start, "| e f", "| h i", end].map(String::from));
        assert_eq!(body(&e), wanted);
        // The caret is after the table, and all of it is one step.
        e.type_text("x");
        assert_eq!(*body(&e).last().unwrap(), format!("x{end}"));
        e.undo();
        e.undo();
        assert_eq!(body(&e), old);
        // In a cell there is only the text.
        let at = cell(&e, table, 0, 0);
        e.select_range(at, at);
        e.paste_clip(&clip);
        assert_eq!(e.doc().body().len(), 3);
    }

    #[test]
    fn a_table_between_copied_text_comes_with_it() {
        let (mut e, _) = with_table();
        let old = body(&e);
        let all = e.doc().body().to_vec();
        e.select_range(Pos::new(all[0], 2), Pos::new(all[2], 3));
        let clip = e.copy().unwrap();
        let end = Pos::new(all[2], old.last().unwrap().len());
        e.select_range(end, end);
        e.paste_clip(&clip);
        let mut wanted = old.clone();
        wanted.last_mut().unwrap().push_str(&old[0][2..]);
        wanted.extend(old[1..4].iter().cloned());
        wanted.push(old[4][..3].into());
        assert_eq!(body(&e), wanted);
        e.undo();
        assert_eq!(body(&e), old);
        // At the start of a paragraph the text before the table is one.
        let start = Pos::new(all[0], 0);
        e.select_range(start, start);
        e.paste_clip(&clip);
        assert_eq!(body(&e)[0], old[0][2..]);
        assert_eq!(body(&e)[1..4], old[1..4]);
        assert_eq!(body(&e)[4], format!("{}{}", &old[4][..3], old[0]));
    }

    #[test]
    fn a_word_out_of_a_heading_keeps_its_look() {
        let mut e = text(3);
        let all = e.doc().body().to_vec();
        e.select_range(Pos::new(all[0], 0), Pos::new(all[0], 0));
        assert!(e.use_style("Heading1"));
        e.select_range(Pos::new(all[0], 0), Pos::new(all[0], 4));
        let size = e.char_state().size;
        let clip = e.copy().unwrap();
        e.select_range(Pos::new(all[1], 0), Pos::new(all[1], 0));
        assert_ne!(e.char_state().size, size);
        e.paste_clip(&clip);
        e.select_range(Pos::new(all[1], 0), Pos::new(all[1], 4));
        assert_eq!(e.char_state().size, size);
        e.select_range(Pos::new(all[1], 5), Pos::new(all[1], 6));
        assert_ne!(e.char_state().size, size);
    }
}
