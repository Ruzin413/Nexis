//! Turning commands into document operations. Every plan is computed from
//! the document as it is, ordered so that each operation's positions are
//! still right after the ones before it.

use ed_model::doc::{
    Block, BlockId, CharFormat, Container, Fragment, LINE_BREAK, Paragraph, Pos, RichText,
    clean_text,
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
}

impl Plan {
    pub fn at(ops: Vec<DocOp>, p: Pos) -> Self {
        Plan {
            ops,
            after: Selection { anchor: p, head: p },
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
            return if b.offset > a.offset {
                vec![DocOp::DeleteText {
                    at: a,
                    len: b.offset - a.offset,
                }]
            } else {
                Vec::new()
            };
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
                if b.offset > 0 {
                    ops.push(DocOp::DeleteText {
                        at: Pos::new(b.block, 0),
                        len: b.offset,
                    });
                }
                if ib > ia + 1 {
                    ops.push(DocOp::DeleteBlocks {
                        first: children[ia + 1],
                        count: ib - ia - 1,
                    });
                }
                let len = self.para_len(a.block);
                if a.offset < len {
                    ops.push(DocOp::DeleteText {
                        at: a,
                        len: len - a.offset,
                    });
                }
                ops.push(DocOp::Join { first: a.block });
                return ops;
            }
        }
        let paras = self.paras_between(a.block, b.block);
        for (k, id) in paras.iter().enumerate() {
            let len = self.para_len(*id);
            let s = if k == 0 { a.offset } else { 0 };
            let e = if k + 1 == paras.len() { b.offset } else { len };
            if e > s {
                ops.push(DocOp::DeleteText {
                    at: Pos::new(*id, s),
                    len: e - s,
                });
            }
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
            return CharFormat::default();
        }
        let before = if p.offset == 0 {
            0
        } else {
            text.text[..p.offset]
                .char_indices()
                .next_back()
                .map_or(0, |(i, _)| i)
        };
        let mut f = text.format_at(before).cloned().unwrap_or_default();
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
        let mut ops = Vec::new();
        let mut cur = p;
        let pieces: Vec<&str> = text.split(LINE_BREAK).collect();
        if let [first, middle @ .., last] = &pieces[..]
            && !middle.is_empty()
            && let Some(parent) = self.doc.parent(p.block)
        {
            // Whole paragraphs go in at once: one operation, however many.
            let para = self.doc.paragraph(p.block);
            let para_format = para.map(|x| x.format.clone()).unwrap_or_default();
            let last_id = self.doc.new_block_id();
            ops.push(DocOp::Split {
                at: p,
                new_id: last_id,
                format: None,
            });
            let blocks: Vec<(BlockId, Block)> = middle
                .iter()
                .map(|piece| {
                    let text = RichText::plain(piece, format.clone());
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
            for (at, piece) in [(p, first), (Pos::new(last_id, 0), last)] {
                if !piece.is_empty() {
                    let text = RichText::plain(piece, format.clone());
                    ops.push(DocOp::InsertText { at, text });
                }
            }
            return (ops, Pos::new(last_id, last.len()));
        }
        for (k, piece) in pieces.into_iter().enumerate() {
            if k > 0 {
                let new_id = self.doc.new_block_id();
                ops.push(DocOp::Split {
                    at: cur,
                    new_id,
                    format: None,
                });
                cur = Pos::new(new_id, 0);
            }
            if !piece.is_empty() {
                ops.push(DocOp::InsertText {
                    at: cur,
                    text: RichText::plain(piece, format.clone()),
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
        let mut ops = self.delete_range(a, b);
        let (more, end) = self.insert_ops(a, text, &format);
        ops.extend(more);
        Plan::at(ops, end)
    }

    pub(crate) fn plan_backspace(&mut self) -> Plan {
        let (a, b) = self.ordered();
        if a != b {
            return Plan::at(self.delete_range(a, b), a);
        }
        let p = self.sel.head;
        if p.offset > 0 {
            let text = self.para_text(p.block).to_string();
            let prev = match self.layout(p.block) {
                Some(l) => l.prev_stop(p.offset),
                None => 0,
            };
            let cluster = &text[prev..p.offset];
            // In Devanagari, Backspace takes back the last sign typed.
            let from = match cluster.chars().next_back() {
                Some(last)
                    if cluster.chars().nth(1).is_some() && cluster.chars().any(is_devanagari) =>
                {
                    p.offset - last.len_utf8()
                }
                _ => prev,
            };
            let at = Pos::new(p.block, from);
            return Plan::at(
                vec![DocOp::DeleteText {
                    at,
                    len: p.offset - from,
                }],
                at,
            );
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
                if pp.text.is_empty() {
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
            return Plan::at(self.delete_range(a, b), a);
        }
        let p = self.sel.head;
        let len = self.para_len(p.block);
        if p.offset < len {
            let next = match self.layout(p.block) {
                Some(l) => l.next_stop(p.offset),
                None => len,
            };
            return Plan::at(
                vec![DocOp::DeleteText {
                    at: p,
                    len: next.max(p.offset) - p.offset,
                }],
                p,
            );
        }
        let Some((parent, index)) = self.sibling_index(p.block) else {
            return Plan::at(Vec::new(), p);
        };
        let Some(&next) = self.doc.children(parent).and_then(|c| c.get(index + 1)) else {
            return Plan::at(Vec::new(), p);
        };
        match self.doc.block(next) {
            Some(Block::Paragraph(_)) => {
                if len == 0 {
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
        let mut at = p.offset;
        for c in text[at..].chars().take_while(|c| c.is_whitespace()) {
            at += c.len_utf8();
        }
        let target = if at >= text.len() {
            text.len()
        } else {
            let r = self.shaper.word_at(&text, at);
            if r.end > at {
                r.end.min(text.len())
            } else {
                at
            }
        };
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

    /// New head, its affinity, and the x to keep (absolute).
    fn vertical(&mut self, down: bool) -> (Pos, bool, f32) {
        let head = self.sel.head;
        let up = self.upstream;
        let (cx, _, _) = self.caret(head, up);
        let goal = self.goal_x.unwrap_or(cx);
        let Some(l) = self.layout(head.block) else {
            return (head, false, goal);
        };
        let k = l.line_index(head.offset, up);
        let lines = l.lines.len();
        let (target, line) = if down {
            if k + 1 < lines {
                (head.block, k + 1)
            } else if let Some(n) = self.next_para(head.block) {
                (n, 0)
            } else {
                return (Pos::new(head.block, self.para_len(head.block)), false, goal);
            }
        } else if k > 0 {
            (head.block, k - 1)
        } else if let Some(pb) = self.prev_para(head.block) {
            let n = self.layout(pb).map_or(1, |l| l.lines.len());
            (pb, n - 1)
        } else {
            return (Pos::new(head.block, 0), false, goal);
        };
        let (ox, _) = self.origin(target);
        let text = self.para_text(target).to_string();
        match self.layout(target) {
            Some(l) => {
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
