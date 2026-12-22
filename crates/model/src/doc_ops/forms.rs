//! Edits of content controls and watermarks, as operations to apply in
//! order as one transaction.

use std::collections::BTreeSet;

use crate::doc::*;

use super::DocOp;

impl Doc {
    /// Puts a content control into the text.
    pub fn insert_control(&self, at: Pos, control: Control) -> Result<Vec<DocOp>, DocError> {
        self.check_pos(at)?;
        let mut text = RichText::default();
        text.push_object(Inline::Control(control), self.anchor_format(at));
        Ok(vec![DocOp::InsertText { at, text }])
    }

    /// Puts `new` in place of the content control at `at`: take it from
    /// [`Doc::control_at`], fill it in and give it here. What is filled in
    /// loses the looks of the prompt. One that is locked keeps what it
    /// holds, and there are no operations.
    pub fn set_control(&self, at: Pos, new: Control) -> Result<Vec<DocOp>, DocError> {
        let old = self.control_at(at).ok_or(DocError::NoObject(at))?;
        let holds = |c: &Control| (c.kind.clone(), c.text.clone(), c.placeholder);
        if old.locked && new.locked && holds(old) != holds(&new) {
            return Ok(Vec::new());
        }
        let filled = old.placeholder && !new.placeholder;
        let mut ops = self.replace_object(at, Inline::Control(new))?;
        if filled && let Some(DocOp::InsertText { text, .. }) = ops.last_mut() {
            for span in &mut text.spans {
                let style = span.format.style.as_ref().and_then(|s| self.styles.get(s));
                if style.is_some_and(|s| s.name.eq_ignore_ascii_case("placeholder text")) {
                    span.format.style = None;
                }
            }
        }
        Ok(ops)
    }

    /// Gives every page this watermark, or takes the watermark away. Pages
    /// without a header get one to hold it. Pictures as watermarks stay.
    pub fn set_watermark(&mut self, new: Option<&Watermark>) -> Vec<DocOp> {
        let mut ops: Vec<DocOp> = Vec::new();
        for (at, _) in self.watermarks().into_iter().rev() {
            let len = OBJECT.len_utf8();
            ops.push(DocOp::DeleteText { at, len });
        }
        let Some(new) = new else {
            return ops;
        };
        let mut object = RichText::default();
        object.push_object(Inline::Watermark(new.clone()), CharFormat::default());
        let mut have: BTreeSet<HeaderPlace> = BTreeSet::new();
        let mut made = Vec::new();
        for section in self.sections() {
            let first = self.section_page(section).is_some_and(|p| p.first_page);
            let kinds = [
                (HeaderPages::Default, true),
                (HeaderPages::First, first),
                (HeaderPages::Even, self.page.even_and_odd),
            ];
            for (pages, _) in kinds.into_iter().filter(|(_, used)| *used) {
                match self.header_for(section, HeaderKind::Header, pages) {
                    Some(place) => {
                        have.insert(place);
                    }
                    // Later sections use the first one that is made.
                    None if !made.contains(&pages) => {
                        made.push(pages);
                        let place = HeaderPlace::new(section, HeaderKind::Header, pages);
                        let mut p = Paragraph {
                            text: object.clone(),
                            ..Paragraph::default()
                        };
                        let header = |s: &&Style| s.name.eq_ignore_ascii_case("header");
                        p.format.style = self.styles.values().find(header).map(|s| s.id.clone());
                        let id = self.new_block_id();
                        let parent = Container::Header(place);
                        ops.push(DocOp::insert_paragraph(parent, None, id, p));
                    }
                    None => {}
                }
            }
        }
        for place in have {
            let blocks = self.children(Container::Header(place)).unwrap_or_default();
            let text = blocks.iter().find(|b| self.paragraph(**b).is_some());
            if let Some(b) = text {
                ops.push(DocOp::InsertText {
                    at: Pos::new(*b, 0),
                    text: object.clone(),
                });
            }
        }
        ops
    }
}
