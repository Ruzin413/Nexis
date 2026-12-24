//! Turning commands into document operations. Every plan is computed from
//! the document as it is, ordered so that each operation's positions are
//! still right after the ones before it.

use ed_model::doc::script;
use ed_model::doc::{
    Anchor, Block, BlockId, CharFormat, Container, Fragment, Inline, LINE_BREAK, OBJECT, Paragraph,
    Pos, RichText, clean_text,
};
use ed_model::doc_ops::DocOp;
use ed_text::Shaper;

use super::core::Core;
use super::runs::is_devanagari;
use super::{Motion, Selection};

/// Operations and the selection after them.
pub(crate) struct Plan {
    pub ops: Vec<DocOp>,
    pub after: Selection,
    /// Done with the selection already in its place, which follows them.
    pub then: Vec<DocOp>,
}

impl Plan {
    pub fn at(ops: Vec<DocOp>, p: Pos) -> Self {
        Plan {
            ops,
            after: Selection { anchor: p, head: p },
            then: Vec::new(),
        }
    }

    pub fn new(ops: Vec<DocOp>, after: Selection) -> Self {
        Plan {
            ops,
            after,
            then: Vec::new(),
        }
    }
}

impl<S: Shaper> Core<S> {
    fn para_len(&self, id: BlockId) -> usize {
        self.para_text(id).len()
    }

    /// Operations deleting the text from `a` to `b` (in reading order). In
    /// one container the paragraphs are joined and whole blocks between
    /// removed; across a table's edge only the text of each paragraph goes.
    pub(crate) fn delete_range(&self, a: Pos, b: Pos) -> Vec<DocOp> {
        if a.block == b.block {
            if b.offset <= a.offset {
                return Vec::new();
            }
            if let Some(by) = self.revision() {
                return self.doc.tracked_delete(a, b, &by).unwrap_or_default();
            }
            return self.delete_text(a.block, a.offset..b.offset);
        }
        if let Some(by) = self.revision() {
            let Some(cells) = self.chosen_paras(a.block, b.block) else {
                return self.doc.tracked_delete(a, b, &by).unwrap_or_default();
            };
            let paras = cells.into_iter().flatten();
            let ops = paras.filter_map(|id| {
                let end = Pos::new(id, self.para_len(id));
                self.doc.tracked_delete(Pos::new(id, 0), end, &by).ok()
            });
            return ops.flatten().collect();
        }
        if let Some(ops) = self.clear_cells(a.block, b.block) {
            return ops;
        }
        let mut ops = Vec::new();
        let parent = self.doc.parent(a.block);
        if let Some(parent) = parent
            && Some(parent) == self.doc.parent(b.block)
        {
            let children = self.doc.children(parent).unwrap_or(&[]);
            let ia = children.iter().position(|x| *x == a.block);
            let ib = children.iter().position(|x| *x == b.block);
            if let (Some(ia), Some(ib)) = (ia, ib)
                && ia < ib
            {
                ops.extend(self.delete_text(b.block, 0..b.offset));
                if ib > ia + 1 {
                    ops.extend(self.stories_of(&children[ia + 1..ib]));
                    ops.push(DocOp::DeleteBlocks {
                        first: children[ia + 1],
                        count: ib - ia - 1,
                    });
                }
                let len = self.para_len(a.block);
                ops.extend(self.delete_text(a.block, a.offset..len));
                ops.push(DocOp::Join { first: a.block });
                return ops;
            }
        }
        let paras = self.paras_between(a.block, b.block);
        for (k, id) in paras.iter().enumerate() {
            let len = self.para_len(*id);
            let s = if k == 0 { a.offset } else { 0 };
            let e = if k + 1 == paras.len() { b.offset } else { len };
            ops.extend(self.delete_text(*id, s..e));
        }
        ops
    }

    /// The formatting text typed at `p` gets: the pending format, else that
    /// of the character before (the one after at a paragraph's start).
    pub(crate) fn typing_format(&self, p: Pos) -> CharFormat {
        if let Some(f) = &self.pending {
            return f.clone();
        }
        let Some(para) = self.doc.paragraph(p.block) else {
            return CharFormat::default();
        };
        let text = &para.text;
        if text.is_empty() {
            // As the end of the paragraph says, which all of them have.
            let mark = para.format.mark.as_deref();
            return mark.map(CharFormat::untracked).unwrap_or_default();
        }
        // Behind the number of a note the text goes on as before it.
        let is_note = |i: usize| {
            let anchor = text.object_at(i).and_then(Inline::anchor);
            matches!(anchor, Some(Anchor::Note(_)))
        };
        let mut before = text.text[..p.offset].char_indices().rev().map(|(i, _)| i);
        let before = match p.offset {
            0 => Some(0),
            _ => before.find(|i| !is_note(*i)),
        };
        let f = before.and_then(|i| text.format_at(i));
        let f = f.map(CharFormat::untracked);
        let mut f = f.unwrap_or_default();
        // A link does not grow at its end.
        if f.link.is_some() {
            let after = text.format_at(p.offset).filter(|_| p.offset < text.len());
            if after.and_then(|a| a.link.as_ref()) != f.link.as_ref() {
                f.link = None;
                f.origin = None;
            }
        }
        f
    }

    /// Operations inserting `text` (where `\n` starts a new paragraph) at
    /// `p` in `format`, and where the inserted text ends.
    pub(crate) fn insert_ops(
        &mut self,
        p: Pos,
        text: &str,
        format: &CharFormat,
    ) -> (Vec<DocOp>, Pos) {
        let text = clean_text(text);
        let format = &self.fresh(format);
        // Whether the first piece goes on in Nepali text; the others are
        // paragraphs of their own.
        let goes_on = match self.doc.paragraph(p.block) {
            Some(para) if !para.text.is_empty() => script::goes_on(&para.text, p.offset),
            _ => Some(format.complex == Some(true)),
        };
        let mut ops = Vec::new();
        let mut cur = p;
        let pieces: Vec<&str> = text.split(LINE_BREAK).collect();
        if let [first, middle @ .., last] = &pieces[..]
            && !middle.is_empty()
            && let Some(parent) = self.doc.parent(p.block)
        {
            // Whole paragraphs go in at once: one operation, however many.
            let para = self.doc.paragraph(p.block);
            let mut para_format = para.map(|x| x.format.clone()).unwrap_or_default();
            if format.inserted.is_some() {
                let mark = CharFormat {
                    inserted: format.inserted.clone(),
                    ..CharFormat::default()
                };
                para_format.mark = Some(std::sync::Arc::new(mark));
            }
            let last_id = self.doc.new_block_id();
            ops.extend(self.split_ops(p, last_id, None));
            let blocks: Vec<(BlockId, Block)> = middle
                .iter()
                .map(|piece| {
                    let text = script::plain(piece, format, Some(false));
                    let format = para_format.clone();
                    let paragraph = Paragraph { text, format };
                    (self.doc.new_block_id(), Block::Paragraph(paragraph))
                })
                .collect();
            ops.push(DocOp::InsertBlocks {
                parent,
                after: Some(p.block),
                blocks: Fragment {
                    top: blocks.iter().map(|b| b.0).collect(),
                    blocks,
                },
            });
            let ends = [
                (p, first, goes_on),
                (Pos::new(last_id, 0), last, Some(false)),
            ];
            for (at, piece, goes_on) in ends {
                if !piece.is_empty() {
                    let text = script::plain(piece, format, goes_on);
                    ops.push(DocOp::InsertText { at, text });
                }
            }
            return (ops, Pos::new(last_id, last.len()));
        }
        for (k, piece) in pieces.into_iter().enumerate() {
            if k > 0 {
                let new_id = self.doc.new_block_id();
                ops.extend(self.split_ops(cur, new_id, None));
                cur = Pos::new(new_id, 0);
            }
            if !piece.is_empty() {
                ops.push(DocOp::InsertText {
                    at: cur,
                    text: script::plain(piece, format, if k == 0 { goes_on } else { Some(false) }),
                });
                cur.offset += piece.len();
            }
        }
        (ops, cur)
    }

    /// The range typing replaces: the composition, else the selection.
    pub(crate) fn target(&self) -> (Pos, Pos) {
        match &self.composition {
            Some((b, r)) => (Pos::new(*b, r.start), Pos::new(*b, r.end)),
            None => self.ordered(),
        }
    }

    /// Replace `a..b` with `text`.
    pub(crate) fn plan_replace(&mut self, a: Pos, b: Pos, text: &str) -> Plan {
        let format = self.typing_format(a);
        self.insertion(a, b, |c, at| c.insert_ops(at, text, &format))
    }

    /// Replace `a..b` in one paragraph with formatted text without breaks.
    pub(crate) fn plan_put(&mut self, a: Pos, b: Pos, text: RichText) -> Plan {
        let mut text = text;
        for s in &mut text.spans {
            s.format = self.fresh(&s.format);
        }
        let para = self.doc.paragraph(a.block);
        if para.is_some_and(|p| script::goes_on(&p.text, a.offset).is_some()) {
            script::mark_scripts(&mut text, false);
        }
        self.insertion(a, b, |_, at| {
            let end = Pos::new(at.block, at.offset + text.len());
            (vec![DocOp::InsertText { at, text }], end)
        })
    }

    pub(crate) fn plan_backspace(&mut self) -> Plan {
        let (a, b) = self.ordered();
        if a != b {
            return self.deletion(a, b, a);
        }
        let p = self.sel.head;
        if p.offset > 0 {
            let text = self.para_text(p.block).to_string();
            let prev = match self.layout(p.block) {
                Some(l) => l.prev_stop(p.offset),
                None => 0,
            };
            // Where comments are is not what is taken back.
            let cluster = &text[prev..p.offset];
            let bare = cluster.trim_end_matches(OBJECT);
            let cluster = if bare.is_empty() { cluster } else { bare };
            let end = Pos::new(p.block, prev + cluster.len());
            // In Devanagari, Backspace takes back the last sign typed.
            let from = match cluster.chars().next_back() {
                Some(last)
                    if cluster.chars().nth(1).is_some() && cluster.chars().any(is_devanagari) =>
                {
                    end.offset - last.len_utf8()
                }
                _ => prev,
            };
            let at = Pos::new(p.block, from);
            return self.deletion(at, end, at);
        }
        let Some((parent, index)) = self.sibling_index(p.block) else {
            return Plan::at(Vec::new(), p);
        };
        if index == 0 {
            return Plan::at(Vec::new(), p);
        }
        let prev = self.doc.children(parent).expect("has a parent")[index - 1];
        match self.doc.block(prev) {
            Some(Block::Paragraph(pp)) => {
                if self.reviewer.tracking {
                    let end = Pos::new(prev, pp.text.len());
                    self.deletion(end, p, end)
                } else if pp.text.is_empty() {
                    Plan::at(
                        vec![DocOp::DeleteBlocks {
                            first: prev,
                            count: 1,
                        }],
                        p,
                    )
                } else {
                    let len = pp.text.len();
                    Plan::at(vec![DocOp::Join { first: prev }], Pos::new(prev, len))
                }
            }
            Some(Block::Opaque(_)) => Plan::at(
                vec![DocOp::DeleteBlocks {
                    first: prev,
                    count: 1,
                }],
                p,
            ),
            _ => {
                // Into the table before, without deleting.
                let to = self.prev_para(p.block).unwrap_or(p.block);
                Plan::at(Vec::new(), Pos::new(to, self.para_len(to)))
            }
        }
    }

    pub(crate) fn plan_delete(&mut self) -> Plan {
        let (a, b) = self.ordered();
        if a != b {
            return self.deletion(a, b, a);
        }
        let p = self.sel.head;
        let len = self.para_len(p.block);
        if p.offset < len {
            let next = match self.layout(p.block) {
                Some(l) => l.next_stop(p.offset),
                None => len,
            };
            let end = Pos::new(p.block, next.max(p.offset));
            return self.deletion(p, end, end);
        }
        let Some((parent, index)) = self.sibling_index(p.block) else {
            return Plan::at(Vec::new(), p);
        };
        let Some(&next) = self.doc.children(parent).and_then(|c| c.get(index + 1)) else {
            return Plan::at(Vec::new(), p);
        };
        match self.doc.block(next) {
            Some(Block::Paragraph(_)) => {
                if self.reviewer.tracking {
                    let end = Pos::new(next, 0);
                    self.deletion(p, end, end)
                } else if len == 0 {
                    Plan::at(
                        vec![DocOp::DeleteBlocks {
                            first: p.block,
                            count: 1,
                        }],
                        Pos::new(next, 0),
                    )
                } else {
                    Plan::at(vec![DocOp::Join { first: p.block }], p)
                }
            }
            Some(Block::Opaque(_)) => Plan::at(
                vec![DocOp::DeleteBlocks {
                    first: next,
                    count: 1,
                }],
                p,
            ),
            _ => Plan::at(Vec::new(), p),
        }
    }

    pub(crate) fn sibling_index(&self, id: BlockId) -> Option<(Container, usize)> {
        let parent = self.doc.parent(id)?;
        let index = self.doc.children(parent)?.iter().position(|b| *b == id)?;
        Some((parent, index))
    }

    // ---- Movement ----

    pub(crate) fn move_cursor(&mut self, motion: Motion, extend: bool) {
        let (s, e) = self.ordered();
        let collapse = !extend && s != e;
        let mut goal_x = None;
        let mut upstream = false;
        let head = self.sel.head;
        let new = match motion {
            Motion::Left if collapse => s,
            Motion::Right if collapse => e,
            Motion::Left => self.prev_pos(head),
            Motion::Right => self.next_pos(head),
            Motion::WordLeft => self.word_left(head),
            Motion::WordRight => self.word_right(head),
            Motion::Up | Motion::Down => {
                let (p, up, gx) = self.vertical(motion == Motion::Down);
                goal_x = Some(gx);
                upstream = up;
                p
            }
            Motion::LineStart | Motion::LineEnd => {
                let text = self.para_text(head.block).to_string();
                let up = self.upstream;
                match self.layout(head.block) {
                    Some(l) => {
                        let k = l.line_index(head.offset, up);
                        if motion == Motion::LineStart {
                            Pos::new(head.block, l.lines[k].start)
                        } else {
                            let end = l.line_end_stop(&text, k);
                            upstream = k + 1 < l.lines.len()
                                && end == l.lines[k].end
                                && end > l.lines[k].start;
                            Pos::new(head.block, end)
                        }
                    }
                    None => head,
                }
            }
            Motion::DocStart => Pos::new(self.first_para().unwrap_or(head.block), 0),
            Motion::DocEnd => {
                let last = self.last_para().unwrap_or(head.block);
                Pos::new(last, self.para_len(last))
            }
        };
        self.sel.head = new;
        if !extend {
            self.sel.anchor = new;
        }
        self.upstream = upstream;
        self.goal_x = goal_x;
        self.pending = None;
        self.composition = None;
        self.reveal();
    }

    pub(crate) fn last_para(&self) -> Option<BlockId> {
        let mut cur = self.first_para()?;
        // Walk from the last item instead of the first.
        for it in self.items.iter().rev() {
            match self.doc.block(it.id) {
                Some(Block::Paragraph(_)) => return Some(it.id),
                Some(Block::Table(_)) => {
                    if let Some(b) = self.table_paras(it.id).last() {
                        return Some(*b);
                    }
                }
                _ => {}
            }
        }
        while let Some(n) = self.next_para(cur) {
            cur = n;
        }
        Some(cur)
    }

    fn prev_pos(&mut self, p: Pos) -> Pos {
        if p.offset == 0 {
            return match self.prev_para(p.block) {
                Some(b) => Pos::new(b, self.para_len(b)),
                None => p,
            };
        }
        match self.layout(p.block) {
            Some(l) => Pos::new(p.block, l.prev_stop(p.offset)),
            None => p,
        }
    }

    fn next_pos(&mut self, p: Pos) -> Pos {
        if p.offset >= self.para_len(p.block) {
            return match self.next_para(p.block) {
                Some(b) => Pos::new(b, 0),
                None => p,
            };
        }
        match self.layout(p.block) {
            Some(l) => Pos::new(p.block, l.next_stop(p.offset)),
            None => p,
        }
    }

    fn word_right(&mut self, p: Pos) -> Pos {
        let text = self.para_text(p.block).to_string();
        if p.offset >= text.len() {
            return self.next_pos(p);
        }
        // To the start of the next word, as in Word: behind this one and the
        // blanks after it.
        let mut target = p.offset;
        let on_blank = text[target..].starts_with(char::is_whitespace);
        if !on_blank {
            let end = self.shaper.word_at(&text, target).end;
            target = end.clamp(target, text.len());
        }
        let rest = text[target..].trim_start();
        let target = text.len() - rest.len();
        let t = match self.layout(p.block) {
            Some(l) => l.ceil_stop(target),
            None => target,
        };
        if t > p.offset {
            Pos::new(p.block, t)
        } else {
            self.next_pos(p)
        }
    }

    fn word_left(&mut self, p: Pos) -> Pos {
        if p.offset == 0 {
            return self.prev_pos(p);
        }
        let text = self.para_text(p.block).to_string();
        let mut at = p.offset;
        for c in text[..at].chars().rev().take_while(|c| c.is_whitespace()) {
            at -= c.len_utf8();
        }
        let target = match text[..at].chars().next_back() {
            None => 0,
            Some(c) => {
                let i = at - c.len_utf8();
                let r = self.shaper.word_at(&text, i);
                if r.start <= i { r.start } else { i }
            }
        };
        let t = match self.layout(p.block) {
            Some(l) => l.floor_stop(target),
            None => target,
        };
        if t < p.offset {
            Pos::new(p.block, t)
        } else {
            self.prev_pos(p)
        }
    }

    /// The paragraph a line below or above the last or first line of `id`:
    /// in a table the one in the cell there, not in the next cell.
    fn para_beside(&mut self, id: BlockId, down: bool, x: f32) -> Option<BlockId> {
        let step = |c: &Self, id| {
            if down {
                c.next_para(id)
            } else {
                c.prev_para(id)
            }
        };
        let i = self.item_of(id)?;
        let x = x - self.sheet(i).left;
        let next = step(self, id);
        if let Some(n) = next
            && self.doc.parent(n) == self.doc.parent(id)
            && self.table_of(id).is_some()
        {
            return Some(n);
        }
        if self.items[i].id != id {
            if let Some(n) = self.beside_cell(id, down, x) {
                return Some(n);
            }
            let ids = self.table_paras(self.items[i].id);
            let end = if down { ids.last() } else { ids.first() };
            let end = *end?;
            return step(self, end);
        }
        let n = next?;
        let j = self.item_of(n)?;
        if self.items[j].id == n {
            return Some(n);
        }
        self.ensure_item(j);
        self.enter_table(j, down, x).or(Some(n))
    }

    /// New head, its affinity, and the x to keep (absolute).
    fn vertical(&mut self, down: bool) -> (Pos, bool, f32) {
        let head = self.sel.head;
        let up = self.upstream;
        let (cx, _, _) = self.flow_caret(head, up);
        let goal = self.goal_x.unwrap_or(cx);
        let Some(l) = self.layout(head.block) else {
            return (head, false, goal);
        };
        let k = l.line_index(head.offset, up);
        let (target, line) = if down {
            if let Some(k) = l.row_below(k) {
                (head.block, k)
            } else if let Some(n) = self.para_beside(head.block, true, goal) {
                (n, 0)
            } else {
                return (Pos::new(head.block, self.para_len(head.block)), false, goal);
            }
        } else if let Some(k) = l.row_above(k) {
            (head.block, k)
        } else if let Some(pb) = self.para_beside(head.block, false, goal) {
            let n = self.layout(pb).map_or(1, |l| l.lines.len());
            (pb, n - 1)
        } else {
            return (Pos::new(head.block, 0), false, goal);
        };
        let (ox, _) = self.origin(target);
        let text = self.para_text(target).to_string();
        match self.layout(target) {
            Some(l) => {
                let line = l.nearest_in_row(line, goal - ox);
                let (off, up) = l.hit(&text, line, goal - ox);
                (Pos::new(target, off), up, goal)
            }
            None => (Pos::new(target, 0), false, goal),
        }
    }

    pub(crate) fn select_word(&mut self, p: Pos) {
        let text = self.para_text(p.block).to_string();
        let r = self.shaper.word_at(&text, p.offset);
        let s = r.start.min(p.offset);
        let e = r.end.min(text.len()).max(p.offset);
        let (s, e) = match self.layout(p.block) {
            Some(l) => (l.floor_stop(s), l.ceil_stop(e)),
            None => (s, e),
        };
        self.sel = Selection {
            anchor: Pos::new(p.block, s),
            head: Pos::new(p.block, e),
        };
        self.upstream = false;
        self.goal_x = None;
        self.pending = None;
    }

    /// The paragraph below `id` in the same column of blocks.
    fn paragraph_below(&self, id: BlockId) -> Option<BlockId> {
        let next = self.next_para(id)?;
        let (here, there) = (self.sibling_index(id)?, self.sibling_index(next)?);
        (here.0 == there.0 && here.1 + 1 == there.1).then_some(next)
    }

    pub(crate) fn select_paragraph(&mut self, p: Pos) {
        let end = match self.paragraph_below(p.block) {
            Some(next) => Pos::new(next, 0),
            None => Pos::new(p.block, self.para_len(p.block)),
        };
        self.sel = Selection {
            anchor: Pos::new(p.block, 0),
            head: end,
        };
        self.upstream = false;
        self.goal_x = None;
        self.pending = None;
    }

    /// Where the selection ends for text that takes its place: as in Word
    /// whole paragraphs leave the mark of the last, with its look.
    pub(crate) fn before_mark(&self, a: Pos, b: Pos) -> Pos {
        if a.offset != 0 || b.offset != 0 || a.block == b.block {
            return b;
        }
        let Some((parent, i)) = self.sibling_index(b.block) else {
            return b;
        };
        let above = i.checked_sub(1).and_then(|i| {
            let id = *self.doc.children(parent)?.get(i)?;
            self.doc
                .paragraph(id)
                .map(|_| Pos::new(id, self.para_len(id)))
        });
        // Only the mark is selected: then it goes.
        above.filter(|p| *p != a).unwrap_or(b)
    }

    pub(crate) fn select_all(&mut self) {
        let first = self.first_para();
        let last = self.last_para();
        if let (Some(f), Some(l)) = (first, last) {
            self.sel = Selection {
                anchor: Pos::new(f, 0),
                head: Pos::new(l, self.para_len(l)),
            };
        }
        self.upstream = false;
        self.goal_x = None;
        self.pending = None;
        self.composition = None;
    }
}
