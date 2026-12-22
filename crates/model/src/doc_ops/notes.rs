//! Edits of comments, footnotes and endnotes, as operations to apply in
//! order as one transaction. Their content is edited like any other text.

use std::sync::Arc;

use crate::doc::*;

use super::DocOp;

/// The largest id Word takes for a comment or note.
const MAX_ID: u32 = 0x7FFF_FFFE;

/// The first free id after the highest one, or the first gap.
fn free_id(used: &std::collections::BTreeSet<u32>) -> u32 {
    match used.last() {
        None => 1,
        Some(&last) if last < MAX_ID => last + 1,
        _ => (1..MAX_ID).find(|i| !used.contains(i)).unwrap_or(MAX_ID),
    }
}

impl Doc {
    /// Where a comment or note may be put: the body, and for a comment also
    /// a note. The files know no other place.
    fn check_anchor(&self, at: Pos, comment: bool) -> Result<(), DocError> {
        self.check_pos(at)?;
        match self.story(at.block) {
            Some(Container::Body) => Ok(()),
            Some(Container::Note(_)) if comment => Ok(()),
            _ => Err(DocError::NoAnchorHere(at.block)),
        }
    }

    /// Untracked formatting for an anchor at `at`, so that it does not end
    /// the link it is put into.
    pub(super) fn anchor_format(&self, at: Pos) -> CharFormat {
        let Some(p) = self.paragraph(at.block) else {
            return CharFormat::default();
        };
        let text = &p.text;
        let before = text.text[..at.offset].char_indices().next_back();
        let before = before.and_then(|(i, _)| text.format_at(i));
        let after = text.format_at(at.offset).filter(|_| at.offset < text.len());
        let mut f = before.or(after).map(CharFormat::untracked);
        if let Some(f) = &mut f
            && after.and_then(|a| a.link.as_ref()) != f.link.as_ref()
        {
            f.link = None;
        }
        f.unwrap_or_default()
    }

    fn insert_anchors(&self, at: Pos, anchors: &[Anchor]) -> DocOp {
        let format = self.anchor_format(at);
        let mut text = RichText::default();
        for a in anchors {
            let mut f = format.clone();
            if matches!(a, Anchor::Comment(_)) {
                f = self.styled("CommentReference", CharFormat::default());
            }
            text.push_object(a.inline(), f);
        }
        DocOp::InsertText { at, text }
    }

    /// The character style `id` if the document has it, else `f`.
    fn styled(&self, id: &str, f: CharFormat) -> CharFormat {
        if self.styles.contains_key(id) {
            CharFormat {
                style: Some(id.into()),
                ..CharFormat::default()
            }
        } else {
            f
        }
    }

    /// `text` as paragraphs, one per line, in the paragraph style `style`
    /// if the document has it.
    pub(super) fn note_blocks(&mut self, text: &str, style: &str, chars: &CharFormat) -> Fragment {
        let format = ParaFormat {
            style: self.styles.contains_key(style).then(|| style.into()),
            ..ParaFormat::default()
        };
        let mut out = Fragment::default();
        for line in clean_text(text).split(LINE_BREAK) {
            let id = self.new_block_id();
            let paragraph = Paragraph {
                text: RichText::plain(line, chars.clone()),
                format: format.clone(),
            };
            out.top.push(id);
            out.blocks.push((id, Block::Paragraph(paragraph)));
        }
        out
    }

    fn comment_blocks(&mut self, info: CommentInfo, text: &str) -> Fragment {
        let mut blocks = self.note_blocks(text, "CommentText", &CharFormat::default());
        if let Some((_, Block::Paragraph(p))) = blocks.blocks.first_mut() {
            p.format.comment = Some(Arc::new(info));
        }
        blocks
    }

    fn new_comment_id(&self) -> CommentId {
        CommentId(free_id(&self.comments().map(|c| c.0).collect()))
    }

    /// A new comment on the text between two positions, which may be the
    /// same. `text` is its content, a paragraph per line.
    pub fn add_comment(
        &mut self,
        start: Pos,
        end: Pos,
        info: CommentInfo,
        text: &str,
    ) -> Result<(CommentId, Vec<DocOp>), DocError> {
        self.check_anchor(start, true)?;
        self.check_anchor(end, true)?;
        let segments = self.segments(start, end)?;
        let (first, last) = (segments[0], segments[segments.len() - 1]);
        let start = Pos::new(first.block, first.from);
        let end = Pos::new(last.block, last.to);
        let id = self.new_comment_id();
        let info = CommentInfo {
            reply_to: None,
            ..info
        };
        let ops = vec![
            // The end first, so that the start's offset still holds.
            self.insert_anchors(end, &[Anchor::CommentEnd(id), Anchor::Comment(id)]),
            self.insert_anchors(start, &[Anchor::CommentStart(id)]),
            DocOp::InsertBlocks {
                parent: Container::Comment(id),
                after: None,
                blocks: self.comment_blocks(info, text),
            },
        ];
        Ok((id, ops))
    }

    /// A reply at the end of the thread that `to` is in.
    pub fn reply_to_comment(
        &mut self,
        to: CommentId,
        info: CommentInfo,
        text: &str,
    ) -> Result<(CommentId, Vec<DocOp>), DocError> {
        let root = self.comment_thread(to);
        let ranges = self.comment_ranges();
        let in_thread = |r: &&CommentRange| r.id == root || self.comment_thread(r.id) == root;
        let thread: Vec<&CommentRange> = ranges.iter().filter(in_thread).collect();
        let (Some(first), Some(last)) = (thread.first(), thread.last()) else {
            return Err(DocError::NoComment(to));
        };
        let id = self.new_comment_id();
        let after = Pos::new(
            last.reference.block,
            last.reference.offset + OBJECT.len_utf8(),
        );
        let start = first.start;
        let info = CommentInfo {
            reply_to: Some(root),
            resolved: self.comment(root).is_some_and(|c| c.resolved),
            ..info
        };
        let ops = vec![
            self.insert_anchors(after, &[Anchor::CommentEnd(id), Anchor::Comment(id)]),
            self.insert_anchors(start, &[Anchor::CommentStart(id)]),
            DocOp::InsertBlocks {
                parent: Container::Comment(id),
                after: None,
                blocks: self.comment_blocks(info, text),
            },
        ];
        Ok((id, ops))
    }

    /// Replaces the content of a comment with `text`, a paragraph per line.
    pub fn set_comment_text(&mut self, id: CommentId, text: &str) -> Result<Vec<DocOp>, DocError> {
        let info = self.comment(id).ok_or(DocError::NoComment(id))?;
        let parent = Container::Comment(id);
        let old = self.children(parent).unwrap_or_default().to_vec();
        let (Some(first), Some(last)) = (old.first(), old.last()) else {
            return Err(DocError::NoComment(id));
        };
        Ok(vec![
            DocOp::InsertBlocks {
                parent,
                after: Some(*last),
                blocks: self.comment_blocks(info, text),
            },
            DocOp::DeleteBlocks {
                first: *first,
                count: old.len(),
            },
        ])
    }

    /// Marks the whole thread that `id` is in as resolved or open again.
    pub fn resolve_comment(&self, id: CommentId, resolved: bool) -> Result<Vec<DocOp>, DocError> {
        let root = self.comment_thread(id);
        let mut ids = vec![root];
        ids.extend(self.comment_replies(root));
        let mut ops = Vec::new();
        for id in ids {
            let (block, info) = self.comment_head(id).ok_or(DocError::NoComment(id))?;
            let info = info.cloned().unwrap_or_default();
            if info.resolved != resolved {
                let info = CommentInfo { resolved, ..info };
                ops.push(DocOp::FormatParagraph {
                    block,
                    props: vec![ParaProp::Comment(Some(Arc::new(info)))],
                });
            }
        }
        Ok(ops)
    }

    /// Deletes a comment; with the first of a thread go its replies.
    pub fn delete_comment(&self, id: CommentId) -> Result<Vec<DocOp>, DocError> {
        let parent = Container::Comment(id);
        if self.children(parent).is_none() {
            return Err(DocError::NoComment(id));
        }
        let mut ids = vec![id];
        ids.extend(self.comment_replies(id));
        let mut ops = self.delete_anchors(|a| {
            matches!(a, Anchor::Comment(c) | Anchor::CommentStart(c) | Anchor::CommentEnd(c)
                if ids.contains(&c))
        });
        for id in ids {
            ops.extend(self.delete_story(Container::Comment(id)));
        }
        Ok(ops)
    }

    /// Operations that delete every anchor that `which` picks.
    fn delete_anchors(&self, which: impl Fn(Anchor) -> bool) -> Vec<DocOp> {
        let mut found = Vec::new();
        for story in self.stories() {
            self.each_anchor(story, |at, a| {
                if which(a) {
                    found.push(at);
                }
            });
        }
        found
            .into_iter()
            .rev()
            .map(|at| DocOp::DeleteText {
                at,
                len: OBJECT.len_utf8(),
            })
            .collect()
    }

    /// Operations that delete every block of a header, note or comment.
    fn delete_story(&self, story: Container) -> Option<DocOp> {
        let blocks = self.children(story)?;
        Some(DocOp::DeleteBlocks {
            first: *blocks.first()?,
            count: blocks.len(),
        })
    }

    /// A new footnote or endnote at `at`, with `text` as its content, a
    /// paragraph per line. To track it, set [`CharProp::Inserted`] on its
    /// one-character reference afterwards.
    pub fn add_note(
        &mut self,
        kind: NoteKind,
        at: Pos,
        text: &str,
    ) -> Result<(NoteId, Vec<DocOp>), DocError> {
        self.check_anchor(at, false)?;
        let used = self.notes.keys().filter(|n| n.kind == kind).map(|n| n.id);
        let id = NoteId {
            kind,
            id: free_id(&used.collect()),
        };
        let name = match kind {
            NoteKind::Footnote => "Footnote",
            NoteKind::Endnote => "Endnote",
        };
        let raised = CharFormat {
            vertical: Some(VerticalAlign::Superscript),
            ..CharFormat::default()
        };
        let raised = self.styled(&format!("{name}Reference"), raised);
        let style = format!("{name}Text");
        let small = CharFormat {
            size: Some(20),
            size_cs: Some(20),
            ..CharFormat::default()
        };
        let chars = match self.styles.contains_key(&style) {
            true => CharFormat::default(),
            false => small,
        };
        let mut blocks = self.note_blocks(text, &style, &chars);
        if let Some((_, Block::Paragraph(p))) = blocks.blocks.first_mut() {
            let number = Inline::Opaque(Opaque {
                kind: NOTE_NUMBER.into(),
                text: String::new(),
                raw: Arc::from(""),
            });
            let mut start = RichText::default();
            start.push_object(number, raised.clone());
            start.push_str(" ", chars);
            start.append(std::mem::take(&mut p.text));
            p.text = start;
        }
        let mut reference = RichText::default();
        reference.push_object(Anchor::Note(id).inline(), raised);
        Ok((
            id,
            vec![
                DocOp::InsertText {
                    at,
                    text: reference,
                },
                DocOp::InsertBlocks {
                    parent: Container::Note(id),
                    after: None,
                    blocks,
                },
            ],
        ))
    }

    /// Deletes a note and its reference.
    pub fn delete_note(&self, id: NoteId) -> Result<Vec<DocOp>, DocError> {
        let story = self
            .delete_story(Container::Note(id))
            .ok_or(DocError::NoNote(id))?;
        let mut ops = self.delete_anchors(|a| a == Anchor::Note(id));
        ops.push(story);
        Ok(ops)
    }
}
