//! Edits of pictures, charts and shapes, as operations to apply in order as
//! one transaction.

use crate::doc::*;

use super::DocOp;

const MARK: usize = OBJECT.len_utf8();

impl Doc {
    /// Puts `new` in place of the object at `at`, with the same formatting:
    /// for a new size, crop, place, fill or description. Take the object
    /// from [`Doc::object_at`], change it and give it here.
    pub fn replace_object(&self, at: Pos, new: Inline) -> Result<Vec<DocOp>, DocError> {
        let p = self.check_pos(at)?;
        let old = p.text.object_at(at.offset).ok_or(DocError::NoObject(at))?;
        if *old == new {
            return Ok(Vec::new());
        }
        let format = p.text.format_at(at.offset).cloned().unwrap_or_default();
        let mut text = RichText::default();
        text.push_object(new, format);
        Ok(vec![
            DocOp::DeleteText { at, len: MARK },
            DocOp::InsertText { at, text },
        ])
    }

    /// Puts a shape into the text at `at`. With `text`, a paragraph per
    /// line, it is a text box; its container is in the first result, and its
    /// text is edited like any other. As in Word, notes, comments and text
    /// boxes hold no shapes.
    pub fn insert_shape(
        &mut self,
        at: Pos,
        mut shape: Shape,
        text: Option<&str>,
    ) -> Result<(Option<BoxId>, Vec<DocOp>), DocError> {
        self.check_pos(at)?;
        if !matches!(
            self.story(at.block),
            Some(Container::Body | Container::Header(_))
        ) {
            return Err(DocError::NoAnchorHere(at.block));
        }
        let mut ops = Vec::new();
        shape.text = text.map(|_| self.new_box_id());
        if let (Some(id), Some(text)) = (shape.text, text) {
            ops.push(DocOp::InsertBlocks {
                parent: Container::Box(id),
                after: None,
                blocks: self.note_blocks(text, "", &CharFormat::default()),
            });
        }
        let id = shape.text;
        let mut object = RichText::default();
        object.push_object(Inline::Shape(shape), self.anchor_format(at));
        ops.push(DocOp::InsertText { at, text: object });
        Ok((id, ops))
    }

    /// Takes the object at `at` out, a shape with its text.
    pub fn delete_object(&self, at: Pos) -> Result<Vec<DocOp>, DocError> {
        let object = self.check_pos(at)?.text.object_at(at.offset);
        let object = object.ok_or(DocError::NoObject(at))?;
        let mut ops = vec![DocOp::DeleteText { at, len: MARK }];
        if let Inline::Shape(s) = object {
            for id in s.boxes() {
                ops.extend(self.empty_box(id));
            }
        }
        Ok(ops)
    }

    /// Takes the text of a shape out.
    pub fn empty_box(&self, id: BoxId) -> Option<DocOp> {
        let blocks = self.children(Container::Box(id))?;
        Some(DocOp::DeleteBlocks {
            first: *blocks.first()?,
            count: blocks.len(),
        })
    }

    /// A copy of the text of a shape in a container of its own, for a shape
    /// that is copied: give the copy the new [`Shape::text`].
    pub fn copy_box(&mut self, id: BoxId) -> Option<(BoxId, DocOp)> {
        let ids = self.children(Container::Box(id))?.to_vec();
        let mut blocks = Fragment::default();
        blocks.top = self.copies(&ids, &mut blocks.blocks);
        let copy = self.new_box_id();
        let op = DocOp::InsertBlocks {
            parent: Container::Box(copy),
            after: None,
            blocks,
        };
        Some((copy, op))
    }

    /// Copies of blocks and all in them with ids of their own.
    pub(super) fn copies(
        &mut self,
        ids: &[BlockId],
        out: &mut Vec<(BlockId, Block)>,
    ) -> Vec<BlockId> {
        let mut top = Vec::new();
        for id in ids {
            let Some(mut block) = self.block(*id).cloned() else {
                continue;
            };
            if let Block::Table(t) = &mut block {
                for cell in t.rows.iter_mut().flat_map(|r| &mut r.cells) {
                    cell.id = self.new_cell_id();
                    cell.blocks = self.copies(&cell.blocks, out);
                }
            }
            let new = self.new_block_id();
            top.push(new);
            out.push((new, block));
        }
        top
    }

    /// The shapes whose text is in a box, by box: for finding a shape from
    /// a place in its text. One pass over the document.
    pub fn box_shapes(&self) -> std::collections::BTreeMap<BoxId, Pos> {
        let mut out = std::collections::BTreeMap::new();
        for story in self.stories() {
            for b in self.blocks_within(story) {
                let objects = self
                    .paragraph(b)
                    .into_iter()
                    .flat_map(|p| p.text.objects_at());
                for (at, o) in objects {
                    if let Inline::Shape(s) = o {
                        for id in s.boxes() {
                            out.entry(id).or_insert(Pos::new(b, at));
                        }
                    }
                }
            }
        }
        out
    }
}
