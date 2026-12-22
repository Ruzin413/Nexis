//! Edits of sections, as operations to apply in order as one transaction.

use std::sync::Arc;

use crate::doc::*;

use super::DocOp;

fn end_with(block: BlockId, end: Option<SectionBreak>) -> DocOp {
    DocOp::FormatParagraph {
        block,
        props: vec![ParaProp::Section(end.map(Arc::new))],
    }
}

impl Doc {
    /// The operation that gives a section this page setup: paper, margins,
    /// columns and where it starts. `None` if there is no such section.
    /// [`PageSetup::even_and_odd`] only counts for [`Section::Last`].
    pub fn set_section_page(&self, section: Section, page: PageSetup) -> Option<DocOp> {
        match section {
            Section::Last => Some(DocOp::SetPage(page)),
            Section::EndedBy(b) => {
                let origin = self.section_break(b)?.origin.clone();
                Some(end_with(b, Some(SectionBreak { page, origin })))
            }
        }
    }

    /// Operations that give every section the setup `change` makes of its
    /// own, such as new margins for the whole document.
    pub fn set_all_pages(&self, change: impl Fn(&PageSetup) -> PageSetup) -> Vec<DocOp> {
        self.sections()
            .into_iter()
            .filter_map(|s| {
                let old = self.section_page(s)?;
                let new = change(old);
                (new != *old).then(|| self.set_section_page(s, new))?
            })
            .collect()
    }

    /// Starts a new section at `at`, a place in a paragraph of the body
    /// itself. The text before keeps its look, headers included; the
    /// section from `at` on has the same page setup and starts as `start`
    /// says. Returns the paragraph the new section begins with too.
    pub fn insert_section_break(
        &mut self,
        at: Pos,
        start: SectionStart,
    ) -> Result<(BlockId, Vec<DocOp>), DocError> {
        let len = self.check_pos(at)?.text.len();
        if self.parent(at.block) != Some(Container::Body) {
            return Err(DocError::NotInContainer(at.block));
        }
        // The section to cut in two, and where it ends once that is done.
        let section = self
            .section_of(at.block)
            .ok_or(DocError::NoBlock(at.block))?;
        let mut second = section;
        let index = self.index_of(at.block).unwrap_or(0);
        let before = index.checked_sub(1).map(|i| self.body()[i]);
        let after = self.body().get(index + 1).copied();
        let free = |b: &BlockId| self.paragraph(*b).is_some() && self.section_break(*b).is_none();

        let mut ops = Vec::new();
        // The paragraph that will end the first section, and the first of
        // the second.
        let (end, first) = if at.offset == 0
            && let Some(b) = before.filter(free)
        {
            (b, at.block)
        } else if at.offset == len
            && let Some(next) = after
            && free(&at.block)
        {
            (at.block, next)
        } else if at.offset == 0 {
            let id = self.new_block_id();
            let empty = Paragraph::default();
            ops.push(DocOp::insert_paragraph(Container::Body, before, id, empty));
            (id, at.block)
        } else {
            let new_id = self.new_block_id();
            ops.push(DocOp::Split {
                at,
                new_id,
                format: None,
            });
            if section == Section::EndedBy(at.block) {
                second = Section::EndedBy(new_id);
            }
            (at.block, new_id)
        };

        let old = match section {
            Section::EndedBy(b) => self.section_break(b).cloned().unwrap_or_default(),
            Section::Last => SectionBreak {
                page: self.page,
                origin: self.page_origin.clone(),
            },
        };
        let page = PageSetup {
            start,
            first_number: None,
            ..old.page
        };
        ops.push(end_with(end, Some(old.clone())));
        // The headers belong to the first of the two; the second goes on
        // with them.
        ops.extend(self.move_headers(section, Section::EndedBy(end), |_| true));
        ops.push(match second {
            Section::Last => DocOp::SetPage(page),
            Section::EndedBy(b) => end_with(b, Some(SectionBreak { page, ..old })),
        });
        Ok((first, ops))
    }

    /// Removes the section break at the end of a paragraph. As in Word its
    /// text gets the page setup and the headers of the section that follows,
    /// but the section starts where it did. A paragraph with nothing but the
    /// break goes too.
    pub fn remove_section_break(&self, block: BlockId) -> Result<Vec<DocOp>, DocError> {
        let old = self
            .section_break(block)
            .ok_or(DocError::NoSection(block))?;
        let sections = self.sections();
        let this = Section::EndedBy(block);
        let next = sections
            .iter()
            .position(|s| *s == this)
            .and_then(|i| sections.get(i + 1))
            .ok_or(DocError::NoSection(block))?;
        let page = PageSetup {
            start: old.page.start,
            first_number: old.page.first_number,
            ..*self.section_page(*next).ok_or(DocError::NoSection(block))?
        };
        // What the next section took over from this one becomes its own.
        let mut ops = self.move_headers(this, *next, |to| {
            self.children(Container::Header(to)).is_none()
        });
        ops.extend(self.set_section_page(*next, page));
        ops.push(end_with(block, None));
        let index = self.index_of(block).unwrap_or(0);
        if self.paragraph(block).is_some_and(|p| p.text.is_empty())
            && self.body().get(index + 1).is_some()
        {
            ops.push(DocOp::DeleteBlocks {
                first: block,
                count: 1,
            });
        }
        Ok(ops)
    }

    /// Operations that move the headers and footers one section defines to
    /// another, where `to` picks the place.
    fn move_headers(
        &self,
        from: Section,
        to: Section,
        wanted: impl Fn(HeaderPlace) -> bool,
    ) -> Vec<DocOp> {
        self.headers
            .iter()
            .filter(|(p, _)| p.section == from)
            .filter_map(|(p, ids)| {
                let place = HeaderPlace { section: to, ..*p };
                wanted(place).then_some(())?;
                Some(DocOp::MoveBlocks {
                    first: *ids.first()?,
                    count: ids.len(),
                    parent: Container::Header(place),
                    after: None,
                })
            })
            .collect()
    }
}
