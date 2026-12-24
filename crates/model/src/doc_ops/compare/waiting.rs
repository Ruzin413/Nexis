//! A document as proposals would make it, with what they change marked in
//! it: the page shows this while they wait. Only the blocks they touch are
//! compared, and every block keeps its id, so that a place in the one is a
//! place in the other.

use super::*;
use crate::doc_ops::DocOp;

impl Doc {
    /// This document, which changing `touched` made of `old`, with those
    /// changes marked as by `by`. What is gone comes back where it was,
    /// marked as deleted. New tables stay as they would be.
    pub fn marked_since(&self, old: &Doc, touched: &[BlockId], by: &Revision) -> Doc {
        let mut m = merger(old, self, by, false);
        m.out.protection = old.protection.clone();
        m.out.tracking = old.tracking;
        let mut seen = HashSet::new();
        let mut gone: HashMap<Container, HashSet<BlockId>> = HashMap::new();
        for id in touched.iter().copied().filter(|id| seen.insert(*id)) {
            let mut events = Vec::new();
            match (old.block(id), self.block(id)) {
                (Some(Block::Paragraph(a)), Some(Block::Paragraph(b))) if a != b => {
                    m.paragraphs(&[id], &[id], &mut events)
                }
                // In a new table nothing is marked.
                (None, Some(Block::Paragraph(_))) if m.stands_in_old(id) => {
                    m.added(id, &mut events)
                }
                (Some(_), None) => {
                    let parent = old.parent(id).filter(|p| self.children(*p).is_some());
                    if let Some(parent) = parent {
                        gone.entry(parent).or_default().insert(id);
                    }
                }
                _ => {}
            }
            if let Some(p) = paragraph_of(events) {
                m.set_paragraph(id, p);
            }
        }
        for (parent, ids) in gone {
            m.bring_back(parent, &ids);
        }
        while let Some((a, b)) = m.todo.pop_front() {
            m.container(a, b);
        }
        m.out
    }

    /// Operations after which this document, which changing `touched` made
    /// of `old`, has those changes as tracked ones by `by`.
    pub fn ops_to_mark(&self, old: &Doc, touched: &[BlockId], by: &Revision) -> Vec<DocOp> {
        let seen = self.marked_since(old, touched, by);
        let mut ops = Vec::new();
        let mut done = HashSet::new();
        let mut parents = Vec::new();
        for id in touched.iter().copied().filter(|id| done.insert(*id)) {
            if self.block(id).is_none() {
                let parent = old.parent(id).filter(|p| self.children(*p).is_some());
                parents.extend(parent.filter(|p| !parents.contains(p)));
                continue;
            }
            let (Some(now), Some(then)) = (self.paragraph(id), seen.paragraph(id)) else {
                continue;
            };
            let at = Pos::new(id, 0);
            if now.text != then.text {
                if !now.text.is_empty() {
                    let len = now.text.len();
                    ops.push(DocOp::DeleteText { at, len });
                }
                if !then.text.is_empty() {
                    let text = then.text.clone();
                    ops.push(DocOp::InsertText { at, text });
                }
            }
            if now.format != then.format {
                let format = then.format.clone();
                ops.push(DocOp::SetParaFormat { block: id, format });
            }
        }
        for parent in parents {
            let mut after = None;
            for id in seen.children(parent).unwrap_or_default() {
                if self.block(*id).is_none() {
                    let mut all = Vec::new();
                    seen.deep(*id, &mut all);
                    let blocks = all
                        .iter()
                        .filter_map(|b| Some((*b, seen.block(*b)?.clone())));
                    let blocks = Fragment {
                        top: vec![*id],
                        blocks: blocks.collect(),
                    };
                    ops.push(DocOp::InsertBlocks {
                        parent,
                        after,
                        blocks,
                    });
                }
                after = Some(*id);
            }
        }
        ops
    }
}

fn paragraph_of(events: Vec<Event>) -> Option<Paragraph> {
    let mut text = RichText::default();
    let mut end = None;
    for e in events {
        match e {
            Event::Text(t) => text.append(t),
            Event::Mark { format, .. } => end = Some(format),
            Event::Same(_) => {}
        }
    }
    text.normalize();
    end.map(|format| Paragraph { text, format })
}

impl Merger<'_> {
    /// Whether the older one has the place this block of the newer is in.
    fn stands_in_old(&self, id: BlockId) -> bool {
        match self.new.parent(id) {
            Some(Container::Cell(c)) => self.old.cell(c).is_some(),
            _ => true,
        }
    }

    /// Puts the blocks `ids`, which only the older one has, back between
    /// those that were beside them.
    fn bring_back(&mut self, parent: Container, ids: &HashSet<BlockId>) {
        let old = self.old;
        // By the block before them that is still there.
        let mut behind: HashMap<Option<BlockId>, Vec<BlockId>> = HashMap::new();
        let now: HashSet<BlockId> = self
            .new
            .children(parent)
            .unwrap_or_default()
            .iter()
            .copied()
            .collect();
        let mut last = None;
        for id in old.children(parent).unwrap_or_default() {
            if now.contains(id) {
                last = Some(*id);
            } else if ids.contains(id) {
                behind.entry(last).or_default().push(*id);
                self.strike(*id, parent);
            }
        }
        if let Some(kids) = self.out.children_mut(parent) {
            let mut all = behind.remove(&None).unwrap_or_default();
            for id in std::mem::take(kids) {
                all.push(id);
                all.extend(behind.remove(&Some(id)).unwrap_or_default());
            }
            *kids = all;
        }
    }

    /// Copies a block of the older one, all of it marked as deleted.
    fn strike(&mut self, id: BlockId, parent: Container) {
        let Some(node) = self.old.nodes.get(&id) else {
            return;
        };
        let mut block = node.block.clone();
        match &mut block {
            Block::Paragraph(p) => {
                for s in &mut p.text.spans {
                    s.format = self.only(&s.format, Side::Old, false);
                }
                self.mark(&mut p.format, Side::Old, false);
            }
            Block::Table(t) => {
                for c in t.rows.iter_mut().flat_map(|r| &mut r.cells) {
                    self.track_cell(c, Side::Old);
                    self.out.cells.insert(c.id, id);
                    for b in &c.blocks {
                        self.strike(*b, Container::Cell(c.id));
                    }
                }
            }
            Block::Opaque(_) => {}
        }
        self.out.nodes.insert(id, Node { parent, block });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn by() -> Revision {
        Revision::new("Proposals", "")
    }

    /// The text of a paragraph with -gone- and +new+ parts.
    fn marked(doc: &Doc, id: BlockId) -> String {
        let p = doc.paragraph(id).unwrap();
        let mut out = String::new();
        let mut at = 0;
        for s in &p.text.spans {
            let part = &p.text.text[at..at + s.len];
            at += s.len;
            match (&s.format.inserted, &s.format.deleted) {
                (Some(_), _) => out += &format!("+{part}+"),
                (_, Some(_)) => out += &format!("-{part}-"),
                _ => out += part,
            }
        }
        out
    }

    fn doc(lines: &[&str]) -> (Doc, Vec<BlockId>) {
        let mut d = Doc::new();
        let first = d.body()[0];
        for l in lines {
            let p = Paragraph::new(l, ParaFormat::default());
            d.append(Container::Body, Block::Paragraph(p)).unwrap();
        }
        let gone = DocOp::DeleteBlocks { first, count: 1 };
        d.apply(&gone).unwrap();
        let ids = d.body().to_vec();
        (d, ids)
    }

    #[test]
    fn changed_new_and_deleted_paragraphs_keep_their_ids() {
        let (old, ids) = doc(&["One old word", "Two", "Three", "यो पुरानो हो"]);
        let mut new = old.clone();
        let extra = new.new_block_id();
        let ops = [
            DocOp::DeleteText {
                at: Pos::new(ids[0], 4),
                len: 3,
            },
            DocOp::insert_text(Pos::new(ids[0], 4), "new", CharFormat::default()),
            DocOp::DeleteBlocks {
                first: ids[1],
                count: 2,
            },
            DocOp::insert_paragraph(
                Container::Body,
                Some(ids[0]),
                extra,
                Paragraph::new("Between", ParaFormat::default()),
            ),
            DocOp::insert_text(Pos::new(ids[3], 0), "अब ", CharFormat::default()),
        ];
        for op in &ops {
            new.apply(op).unwrap();
        }
        let touched = [ids[0], ids[1], ids[2], extra, ids[3]];
        let seen = new.marked_since(&old, &touched, &by());
        assert_eq!(seen.body(), [ids[0], ids[1], ids[2], extra, ids[3]]);
        let all: Vec<String> = seen.body().iter().map(|b| marked(&seen, *b)).collect();
        assert_eq!(
            all,
            [
                "One -old-+new+ word",
                "-Two-",
                "-Three-",
                "+Between+",
                "+अब +यो पुरानो हो"
            ]
        );
        // Neither of the two is changed, and what is marked is all there is.
        assert_eq!(old.body(), ids);
        assert_eq!(new.body(), [ids[0], extra, ids[3]]);
        let own = seen.changes().into_iter().all(|c| c.author == "Proposals");
        assert!(own);
        // The same by operations, which can be undone and settled.
        let mut tracked = new.clone();
        for op in new.ops_to_mark(&old, &touched, &by()) {
            tracked.apply(&op).unwrap();
        }
        assert_eq!(tracked.body(), seen.body());
        for b in seen.body() {
            assert_eq!(tracked.paragraph(*b), seen.paragraph(*b));
        }
        for (accept, like) in [(true, &new), (false, &old)] {
            let mut d = tracked.clone();
            for op in tracked.settle_all_changes(accept) {
                d.apply(&op).unwrap();
            }
            let text = |d: &Doc| {
                let all = d.body().iter().map(|b| d.paragraph(*b).unwrap());
                all.map(|p| p.text.text.clone()).collect::<Vec<_>>()
            };
            assert_eq!(text(&d), text(like), "{accept}");
        }
    }

    #[test]
    fn copies_share_what_nobody_touched() {
        let (old, ids) = doc(&["One", "Two", "Three"]);
        let mut copy = old.clone();
        copy.apply(&DocOp::insert_text(
            Pos::new(ids[1], 0),
            "x",
            CharFormat::default(),
        ))
        .unwrap();
        let marked_copy = copy.marked_since(&old, &[ids[1]], &by());
        for (id, shared) in ids.iter().zip([true, false, true]) {
            assert_eq!(old.nodes.is_shared(&copy.nodes, id), shared);
            assert_eq!(old.nodes.is_shared(&marked_copy.nodes, id), shared);
        }
        assert_eq!(old.paragraph(ids[1]).unwrap().text.text, "Two");
    }

    #[test]
    fn a_new_look_is_marked_and_what_was_first_comes_back_first() {
        let (old, ids) = doc(&["First", "Second"]);
        let mut new = old.clone();
        new.apply(&DocOp::DeleteBlocks {
            first: ids[0],
            count: 1,
        })
        .unwrap();
        new.apply(&DocOp::FormatText {
            at: Pos::new(ids[1], 0),
            len: 6,
            props: vec![CharProp::Bold(Some(true))],
        })
        .unwrap();
        let seen = new.marked_since(&old, &ids, &by());
        assert_eq!(seen.body(), ids);
        assert_eq!(marked(&seen, ids[0]), "-First-");
        let f = &seen.paragraph(ids[1]).unwrap().text.spans[0].format;
        assert_eq!(f.bold, Some(true));
        assert_eq!(f.change.as_ref().unwrap().old.bold, None);
        // Blocks nobody has do no harm.
        let odd = [BlockId(99_999)];
        assert_eq!(new.marked_since(&old, &odd, &by()).body(), new.body());
    }
}
