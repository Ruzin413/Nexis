//! Document operations: [`Document`] and [`Inspect`] for [`Doc`].
//!
//! Every operation returns its exact inverse. Operations that create blocks
//! carry the new ids, so redoing an operation or accepting a suggestion
//! makes the same ids again.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use crate::doc::*;
use crate::history::Document;
use crate::suggest::Inspect;

mod compare;
mod drawing;
mod forms;
mod lists;
mod notes;
mod refs;
mod refs_merge;
mod sections;
mod styles;
mod track;
mod track_table;

pub use refs::{
    AUTHORITIES, Citation, ENGLISH_DATES, IndexMark, NEPALI_DATES, PROPERTY_FIELDS, PageLabels,
    RefShows, RefTarget, date_code, format_moment,
};

pub use refs_merge::{ENVELOPES, EnvelopeSize, LABELS, LabelSize, MergeProblem, Merged};

/// A row with the content of its cells.
#[derive(Clone, Debug, PartialEq)]
pub struct RowContent {
    pub row: Row,
    /// Every block in the row's cells, nested ones included.
    pub blocks: Vec<(BlockId, Block)>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DocOp {
    /// Inserts text, with its formatting and objects, at a position.
    InsertText {
        at: Pos,
        text: RichText,
    },
    DeleteText {
        at: Pos,
        len: usize,
    },
    /// Changes properties of the text in `at .. at + len`.
    FormatText {
        at: Pos,
        len: usize,
        props: Vec<CharProp>,
    },
    /// Gives the text from `at` on exactly these runs, as far as they reach.
    SetSpans {
        at: Pos,
        spans: Vec<Span>,
    },
    FormatParagraph {
        block: BlockId,
        props: Vec<ParaProp>,
    },
    SetParaFormat {
        block: BlockId,
        format: ParaFormat,
    },
    /// Moves the text after `at` into a new paragraph `new_id` that follows.
    /// The new paragraph gets `format`, or the split paragraph's format.
    Split {
        at: Pos,
        new_id: BlockId,
        format: Option<ParaFormat>,
    },
    /// Appends the paragraph after `first` (in the same container) to
    /// `first` and removes it.
    Join {
        first: BlockId,
    },
    /// Inserts blocks into `parent` after `after`, or first. Inserting into
    /// a header or footer that does not exist creates it.
    InsertBlocks {
        parent: Container,
        after: Option<BlockId>,
        blocks: Fragment,
    },
    /// Removes `count` neighbouring blocks starting with `first`. A header
    /// or footer that loses its last block is removed.
    DeleteBlocks {
        first: BlockId,
        count: usize,
    },
    MoveBlocks {
        first: BlockId,
        count: usize,
        parent: Container,
        after: Option<BlockId>,
    },
    InsertRow {
        table: BlockId,
        index: usize,
        row: RowContent,
    },
    DeleteRow {
        table: BlockId,
        index: usize,
    },
    /// Inserts a column into a table without merged cells: one cell per
    /// row, in row order. `blocks` holds the cells' content.
    InsertColumn {
        table: BlockId,
        index: usize,
        width: Twips,
        cells: Vec<Cell>,
        blocks: Vec<(BlockId, Block)>,
    },
    DeleteColumn {
        table: BlockId,
        index: usize,
    },
    SetColumnWidths {
        table: BlockId,
        grid: Vec<Twips>,
    },
    /// Defines, replaces (`Some`) or removes (`None`) a style.
    SetStyle {
        id: String,
        style: Option<Style>,
    },
    SetDefaults(Defaults),
    /// Another theme: its colours and fonts change wherever styles and text
    /// refer to them.
    SetTheme(Box<Theme>),
    /// Title, author, comments and so on.
    SetProperties(Box<Properties>),
    SetAbstractNum {
        id: u32,
        def: Option<AbstractNum>,
    },
    SetNum {
        id: u32,
        def: Option<Num>,
    },
    SetPage(PageSetup),
    SetHyphenation(Hyphenation),
    SetNoteNumbers(Box<NoteSetup>),
    SetSources {
        sources: Vec<Source>,
        style: CiteStyle,
    },
    SetMailMerge(Option<Arc<MailMerge>>),
    SetMedia {
        key: String,
        media: Option<Media>,
    },
}

impl DocOp {
    /// Inserts plain text in one format.
    pub fn insert_text(at: Pos, text: &str, format: CharFormat) -> Self {
        DocOp::InsertText {
            at,
            text: RichText::plain(text, format),
        }
    }

    /// Inserts one paragraph into `parent` after `after`.
    pub fn insert_paragraph(
        parent: Container,
        after: Option<BlockId>,
        id: BlockId,
        paragraph: Paragraph,
    ) -> Self {
        DocOp::InsertBlocks {
            parent,
            after,
            blocks: Fragment {
                top: vec![id],
                blocks: vec![(id, Block::Paragraph(paragraph))],
            },
        }
    }
}

impl Doc {
    /// Operations that give a section this header or footer in place of the
    /// one it has. Apply them as one transaction.
    pub fn set_header(&self, place: HeaderPlace, blocks: Fragment) -> Vec<DocOp> {
        let mut ops = self.remove_header(place);
        ops.push(DocOp::InsertBlocks {
            parent: Container::Header(place),
            after: None,
            blocks,
        });
        ops
    }

    /// Operations that remove a header or footer; the section then uses that
    /// of the section before it. None if there is nothing to remove.
    pub fn remove_header(&self, place: HeaderPlace) -> Vec<DocOp> {
        let blocks = self.children(Container::Header(place)).unwrap_or_default();
        blocks
            .first()
            .map(|first| DocOp::DeleteBlocks {
                first: *first,
                count: blocks.len(),
            })
            .into_iter()
            .collect()
    }
}

impl Document for Doc {
    type Op = DocOp;
    type Error = DocError;

    fn apply(&mut self, op: &DocOp) -> Result<DocOp, DocError> {
        match op {
            DocOp::InsertText { at, text } => self.insert_text(*at, text),
            DocOp::DeleteText { at, len } => self.delete_text(*at, *len),
            DocOp::FormatText { at, len, props } => self.format_text(*at, *len, props),
            DocOp::SetSpans { at, spans } => self.set_spans(*at, spans),
            DocOp::FormatParagraph { block, props } => self.format_paragraph(*block, props),
            DocOp::SetParaFormat { block, format } => {
                check_level(format)?;
                let p = self.paragraph_mut(*block)?;
                let old = std::mem::replace(&mut p.format, format.clone());
                Ok(DocOp::SetParaFormat {
                    block: *block,
                    format: old,
                })
            }
            DocOp::Split { at, new_id, format } => self.split(*at, *new_id, format.as_ref()),
            DocOp::Join { first } => self.join(*first),
            DocOp::InsertBlocks {
                parent,
                after,
                blocks,
            } => self.insert_blocks(*parent, *after, blocks),
            DocOp::DeleteBlocks { first, count } => self.delete_blocks(*first, *count),
            DocOp::MoveBlocks {
                first,
                count,
                parent,
                after,
            } => self.move_blocks(*first, *count, *parent, *after),
            DocOp::InsertRow { table, index, row } => self.insert_row(*table, *index, row),
            DocOp::DeleteRow { table, index } => self.delete_row(*table, *index),
            DocOp::InsertColumn {
                table,
                index,
                width,
                cells,
                blocks,
            } => self.insert_column(*table, *index, *width, cells, blocks),
            DocOp::DeleteColumn { table, index } => self.delete_column(*table, *index),
            DocOp::SetColumnWidths { table, grid } => {
                let t = self.table_mut(*table)?;
                if grid.len() != t.grid.len() {
                    return Err(DocError::WrongCellCount {
                        expected: t.grid.len(),
                        found: grid.len(),
                    });
                }
                let old = std::mem::replace(&mut t.grid, grid.clone());
                Ok(DocOp::SetColumnWidths {
                    table: *table,
                    grid: old,
                })
            }
            DocOp::SetStyle { id, style } => self.set_style(id, style.as_ref()),
            DocOp::SetDefaults(d) => {
                check_level(&d.para)?;
                Ok(DocOp::SetDefaults(std::mem::replace(
                    &mut self.defaults,
                    d.clone(),
                )))
            }
            DocOp::SetTheme(t) => {
                let old = std::mem::replace(&mut self.theme, (**t).clone());
                Ok(DocOp::SetTheme(Box::new(old)))
            }
            DocOp::SetProperties(p) => {
                let old = std::mem::replace(&mut self.properties, (**p).clone());
                Ok(DocOp::SetProperties(Box::new(old)))
            }
            DocOp::SetAbstractNum { id, def } => {
                if def.is_none() && self.numbering.nums.values().any(|n| n.abstract_id == *id) {
                    return Err(DocError::NumberingInUse(*id));
                }
                if let Some(d) = def
                    && d.levels.len() > 9
                {
                    return Err(DocError::BadLevel(d.levels.len() as u8 - 1));
                }
                let old = match def {
                    Some(d) => self.numbering.abstracts.insert(*id, d.clone()),
                    None => self.numbering.abstracts.remove(id),
                };
                Ok(DocOp::SetAbstractNum { id: *id, def: old })
            }
            DocOp::SetNum { id, def } => {
                if let Some(d) = def
                    && !self.numbering.abstracts.contains_key(&d.abstract_id)
                {
                    return Err(DocError::NoNumbering(d.abstract_id));
                }
                let old = match def {
                    Some(d) => self.numbering.nums.insert(*id, d.clone()),
                    None => self.numbering.nums.remove(id),
                };
                Ok(DocOp::SetNum { id: *id, def: old })
            }
            DocOp::SetPage(p) => {
                if !p.is_valid() {
                    return Err(DocError::BadPage);
                }
                Ok(DocOp::SetPage(std::mem::replace(&mut self.page, *p)))
            }
            DocOp::SetHyphenation(h) => {
                if !h.is_valid() {
                    return Err(DocError::BadPage);
                }
                let old = std::mem::replace(&mut self.hyphenation, *h);
                Ok(DocOp::SetHyphenation(old))
            }
            DocOp::SetNoteNumbers(n) => {
                if !n.footnotes.is_valid() || !n.endnotes.is_valid() {
                    return Err(DocError::BadPage);
                }
                let old = std::mem::replace(&mut self.note_numbers, (**n).clone());
                Ok(DocOp::SetNoteNumbers(Box::new(old)))
            }
            DocOp::SetSources { sources, style } => Ok(DocOp::SetSources {
                sources: std::mem::replace(&mut self.sources, sources.clone()),
                style: std::mem::replace(&mut self.cite_style, *style),
            }),
            DocOp::SetMailMerge(m) => Ok(DocOp::SetMailMerge(std::mem::replace(
                &mut self.mail_merge,
                m.clone(),
            ))),
            DocOp::SetMedia { key, media } => {
                if media.is_none() && self.media_in_use(key) {
                    return Err(DocError::MediaInUse(key.clone()));
                }
                let old = match media {
                    Some(m) => self.media.insert(key.clone(), m.clone()),
                    None => self.media.remove(key),
                };
                Ok(DocOp::SetMedia {
                    key: key.clone(),
                    media: old,
                })
            }
        }
    }
}

fn check_level(f: &ParaFormat) -> Result<(), DocError> {
    match f.list_level {
        Some(l) if l > 8 => Err(DocError::BadLevel(l)),
        _ => Ok(()),
    }
}

fn not_para(doc: &Doc, id: BlockId) -> DocError {
    if doc.block(id).is_some() {
        DocError::NotParagraph(id)
    } else {
        DocError::NoBlock(id)
    }
}

impl Doc {
    fn paragraph_mut(&mut self, id: BlockId) -> Result<&mut Paragraph, DocError> {
        let err = not_para(self, id);
        match self.nodes.get_mut(&id).map(|n| &mut n.block) {
            Some(Block::Paragraph(p)) => Ok(p),
            _ => Err(err),
        }
    }

    fn table_mut(&mut self, id: BlockId) -> Result<&mut Table, DocError> {
        let err = if self.block(id).is_some() {
            DocError::NotTable(id)
        } else {
            DocError::NoBlock(id)
        };
        match self.nodes.get_mut(&id).map(|n| &mut n.block) {
            Some(Block::Table(t)) => Ok(t),
            _ => Err(err),
        }
    }

    fn format_paragraph(&mut self, block: BlockId, props: &[ParaProp]) -> Result<DocOp, DocError> {
        let p = self.paragraph(block).ok_or_else(|| not_para(self, block))?;
        let mut format = p.format.clone();
        let mut end = None;
        for prop in props {
            format.apply(prop);
            if let ParaProp::Section(s) = prop {
                end = Some(s.as_deref().cloned());
            }
        }
        check_level(&format)?;
        let mut undo = None;
        if let Some(end) = end {
            if self.parent(block) != Some(Container::Body) {
                return Err(DocError::NotInContainer(block));
            }
            let mut was: Vec<ParaProp> = props.iter().map(|q| q.of(&p.format)).collect();
            let old = self.set_section_break(block, end)?;
            for w in &mut was {
                if let ParaProp::Section(s) = w {
                    *s = old.clone().map(Arc::new);
                }
            }
            undo = Some(was);
        }
        let old = std::mem::replace(&mut self.paragraph_mut(block)?.format, format);
        Ok(match undo {
            Some(props) => DocOp::FormatParagraph { block, props },
            None => DocOp::SetParaFormat { block, format: old },
        })
    }

    /// Checks a range `at .. at + len` and returns its end.
    fn check_range(&self, at: Pos, len: usize) -> Result<usize, DocError> {
        let p = self.check_pos(at)?;
        let end = at
            .offset
            .checked_add(len)
            .filter(|e| p.text.text.is_char_boundary(*e));
        end.ok_or(DocError::BadOffset {
            block: at.block,
            offset: at.offset.saturating_add(len),
        })
    }

    fn insert_text(&mut self, at: Pos, text: &RichText) -> Result<DocOp, DocError> {
        self.check_pos(at)?;
        self.check_block(&Block::Paragraph(Paragraph {
            text: text.clone(),
            format: ParaFormat::default(),
        }))?;
        let p = self.paragraph_mut(at.block)?;
        p.text.insert(at.offset, text.clone());
        Ok(DocOp::DeleteText {
            at,
            len: text.len(),
        })
    }

    fn delete_text(&mut self, at: Pos, len: usize) -> Result<DocOp, DocError> {
        let end = self.check_range(at, len)?;
        let p = self.paragraph_mut(at.block)?;
        let removed = p.text.remove(at.offset..end);
        Ok(DocOp::InsertText { at, text: removed })
    }

    fn format_text(&mut self, at: Pos, len: usize, props: &[CharProp]) -> Result<DocOp, DocError> {
        let end = self.check_range(at, len)?;
        let p = self.paragraph_mut(at.block)?;
        let old = p.text.slice(at.offset..end).spans;
        let mut new = old.clone();
        for s in &mut new {
            for prop in props {
                s.format.apply(prop);
            }
        }
        replace_spans(&mut p.text, at.offset, end, new);
        Ok(DocOp::SetSpans { at, spans: old })
    }

    fn set_spans(&mut self, at: Pos, spans: &[Span]) -> Result<DocOp, DocError> {
        let len = spans
            .iter()
            .try_fold(0usize, |a, s| a.checked_add(s.len))
            .ok_or(DocError::BadSpans("runs are too long"))?;
        let end = self.check_range(at, len)?;
        let p = self.paragraph_mut(at.block)?;
        let mut edge = at.offset;
        for s in spans {
            edge += s.len;
            if s.len == 0 || !p.text.text.is_char_boundary(edge) {
                return Err(DocError::BadSpans(
                    "a run is empty or ends inside a character",
                ));
            }
        }
        let old = p.text.slice(at.offset..end).spans;
        replace_spans(&mut p.text, at.offset, end, spans.to_vec());
        Ok(DocOp::SetSpans { at, spans: old })
    }

    fn split(
        &mut self,
        at: Pos,
        new_id: BlockId,
        format: Option<&ParaFormat>,
    ) -> Result<DocOp, DocError> {
        self.check_pos(at)?;
        if let Some(f) = format {
            check_level(f)?;
        }
        if self.nodes.contains_key(&new_id) {
            return Err(DocError::IdInUse(new_id.0));
        }
        let parent = self.parent(at.block).ok_or(DocError::NoBlock(at.block))?;
        let index = self.index_of(at.block).ok_or(DocError::NoBlock(at.block))?;
        let p = self.paragraph_mut(at.block)?;
        let end = p.text.len();
        let tail = p.text.remove(at.offset..end);
        let format = format.cloned().unwrap_or_else(|| p.format.clone());
        self.nodes.insert(
            new_id,
            Node {
                parent,
                block: Block::Paragraph(Paragraph { text: tail, format }),
            },
        );
        self.reserve(new_id.0);
        self.children_mut(parent)
            .expect("the parent exists")
            .insert(index + 1, new_id);
        self.split_break(at.block, new_id);
        Ok(DocOp::Join { first: at.block })
    }

    fn join(&mut self, first: BlockId) -> Result<DocOp, DocError> {
        let len = match self.block(first) {
            Some(Block::Paragraph(p)) => p.text.len(),
            _ => return Err(not_para(self, first)),
        };
        let parent = self.parent(first).ok_or(DocError::NoBlock(first))?;
        let index = self.index_of(first).ok_or(DocError::NoBlock(first))?;
        let second = *self
            .children(parent)
            .and_then(|c| c.get(index + 1))
            .ok_or(DocError::NothingToJoin(first))?;
        if self.paragraph(second).is_none() {
            return Err(DocError::NothingToJoin(first));
        }
        self.children_mut(parent)
            .expect("the parent exists")
            .remove(index + 1);
        self.join_break(first, second);
        let Some(Node {
            block: Block::Paragraph(p),
            ..
        }) = self.nodes.remove(&second)
        else {
            unreachable!("checked to be a paragraph");
        };
        self.paragraph_mut(first)?.text.append(p.text);
        Ok(DocOp::Split {
            at: Pos::new(first, len),
            new_id: second,
            format: Some(p.format),
        })
    }

    /// Checks new blocks: unused, unique ids; each block reached exactly
    /// once from `roots` and the blocks of `cells`, through table cells;
    /// every block valid on its own.
    fn check_new(
        &self,
        roots: &[BlockId],
        cells: &[&Cell],
        blocks: &[(BlockId, Block)],
    ) -> Result<(), DocError> {
        let mut map: HashMap<BlockId, &Block> = HashMap::with_capacity(blocks.len());
        for (id, b) in blocks {
            if self.nodes.contains_key(id) || map.insert(*id, b).is_some() {
                return Err(DocError::IdInUse(id.0));
            }
            self.check_block(b)?;
        }
        let mut seen_cells = HashSet::new();
        let nested = blocks.iter().filter_map(|(_, b)| match b {
            Block::Table(t) => Some(t.rows.iter().flat_map(|r| &r.cells)),
            _ => None,
        });
        for c in cells.iter().copied().chain(nested.flatten()) {
            if self.cells.contains_key(&c.id) || !seen_cells.insert(c.id) {
                return Err(DocError::IdInUse(c.id.0));
            }
            if c.span == 0 || c.span > 63 {
                return Err(DocError::BadSpan(c.span));
            }
        }
        let mut stack: Vec<BlockId> = roots.to_vec();
        stack.extend(cells.iter().flat_map(|c| c.blocks.iter().copied()));
        let mut reached = HashSet::new();
        while let Some(id) = stack.pop() {
            let block = map
                .get(&id)
                .ok_or(DocError::BadFragment("a listed block is missing"))?;
            if !reached.insert(id) {
                return Err(DocError::BadFragment("a block is listed twice"));
            }
            if let Block::Table(t) = block {
                stack.extend(t.rows.iter().flat_map(|r| &r.cells).flat_map(|c| &c.blocks));
            }
        }
        if reached.len() != map.len() {
            return Err(DocError::BadFragment("a block is not reached from the top"));
        }
        Ok(())
    }

    /// Puts checked blocks into the arena under `parent`.
    fn attach(&mut self, parent: Container, id: BlockId, map: &mut HashMap<BlockId, Block>) {
        let block = map.remove(&id).expect("checked by check_new");
        self.reserve(id.0);
        if let Block::Table(t) = &block {
            for c in t.rows.iter().flat_map(|r| &r.cells) {
                self.cells.insert(c.id, id);
                self.reserve(c.id.0);
                for child in &c.blocks {
                    self.attach(Container::Cell(c.id), *child, map);
                }
            }
        }
        self.nodes.insert(id, Node { parent, block });
    }

    /// Takes a block and everything in it out of the arena.
    fn detach(&mut self, id: BlockId, out: &mut Vec<(BlockId, Block)>) {
        let Some(node) = self.nodes.remove(&id) else {
            return;
        };
        if let Block::Table(t) = &node.block {
            for c in t.rows.iter().flat_map(|r| &r.cells) {
                self.cells.remove(&c.id);
            }
        }
        let children: Vec<BlockId> = match &node.block {
            Block::Table(t) => t
                .rows
                .iter()
                .flat_map(|r| &r.cells)
                .flat_map(|c| c.blocks.iter().copied())
                .collect(),
            _ => Vec::new(),
        };
        out.push((id, node.block));
        for child in children {
            self.detach(child, out);
        }
    }

    /// Index after which to insert: 0 for `None`, else after `after`.
    fn insert_index(&self, parent: Container, after: Option<BlockId>) -> Result<usize, DocError> {
        self.check_container(parent)?;
        let children = self.children(parent).unwrap_or_default();
        match after {
            None => Ok(0),
            Some(a) => children
                .iter()
                .position(|b| *b == a)
                .map(|i| i + 1)
                .ok_or(DocError::NotInContainer(a)),
        }
    }

    fn insert_blocks(
        &mut self,
        parent: Container,
        after: Option<BlockId>,
        fragment: &Fragment,
    ) -> Result<DocOp, DocError> {
        let index = self.insert_index(parent, after)?;
        let Some(&first) = fragment.top.first() else {
            return Err(DocError::BadFragment("there are no blocks"));
        };
        self.check_new(&fragment.top, &[], &fragment.blocks)?;
        let mut map: HashMap<BlockId, Block> = fragment.blocks.iter().cloned().collect();
        for id in &fragment.top {
            self.attach(parent, *id, &mut map);
        }
        let children = self.children_mut(parent).expect("checked above");
        children.splice(index..index, fragment.top.iter().copied());
        Ok(DocOp::DeleteBlocks {
            first,
            count: fragment.top.len(),
        })
    }

    /// Container and index range of `count` blocks from `first`.
    fn block_range(
        &self,
        first: BlockId,
        count: usize,
    ) -> Result<(Container, Range<usize>), DocError> {
        let parent = self.parent(first).ok_or(DocError::NoBlock(first))?;
        let index = self.index_of(first).ok_or(DocError::NoBlock(first))?;
        let len = self.children(parent).map_or(0, <[_]>::len);
        match index.checked_add(count) {
            Some(end) if count > 0 && end <= len => Ok((parent, index..end)),
            _ => Err(DocError::BadRange { first, count }),
        }
    }

    fn delete_blocks(&mut self, first: BlockId, count: usize) -> Result<DocOp, DocError> {
        let (parent, range) = self.block_range(first, count)?;
        let children = self.children_mut(parent).expect("checked above");
        let after = range.start.checked_sub(1).map(|i| children[i]);
        let top: Vec<BlockId> = children.drain(range).collect();
        self.drop_empty_story(parent);
        let mut blocks = Vec::new();
        for id in &top {
            self.detach(*id, &mut blocks);
        }
        Ok(DocOp::InsertBlocks {
            parent,
            after,
            blocks: Fragment { top, blocks },
        })
    }

    fn move_blocks(
        &mut self,
        first: BlockId,
        count: usize,
        to: Container,
        after: Option<BlockId>,
    ) -> Result<DocOp, DocError> {
        let (from, range) = self.block_range(first, count)?;
        self.insert_index(to, after)?;
        let moved: Vec<BlockId> = self.children(from).expect("checked")[range.clone()].to_vec();
        if after.is_some_and(|a| moved.contains(&a)) {
            return Err(DocError::MoveIntoSelf);
        }
        // The destination must not lie inside a moved table.
        let mut c = to;
        while let Container::Cell(cell) = c {
            let table = self.cells[&cell];
            if moved.contains(&table) {
                return Err(DocError::MoveIntoSelf);
            }
            c = self
                .parent(table)
                .expect("a table in the arena has a parent");
        }
        let children = self.children_mut(from).expect("checked");
        let old_after = range.start.checked_sub(1).map(|i| children[i]);
        children.drain(range);
        let index = self.insert_index(to, after).expect("checked above");
        self.children_mut(to)
            .expect("checked above")
            .splice(index..index, moved.iter().copied());
        for id in &moved {
            self.nodes.get_mut(id).expect("moved blocks exist").parent = to;
        }
        self.drop_empty_story(from);
        Ok(DocOp::MoveBlocks {
            first,
            count,
            parent: from,
            after: old_after,
        })
    }

    fn insert_row(
        &mut self,
        table: BlockId,
        index: usize,
        content: &RowContent,
    ) -> Result<DocOp, DocError> {
        let t = self.table(table).ok_or_else(|| self.not_table(table))?;
        if index > t.rows.len() {
            return Err(DocError::NoRowOrColumn(index));
        }
        let cells: Vec<&Cell> = content.row.cells.iter().collect();
        self.check_new(&[], &cells, &content.blocks)?;
        let mut map: HashMap<BlockId, Block> = content.blocks.iter().cloned().collect();
        for c in &content.row.cells {
            self.cells.insert(c.id, table);
            self.reserve(c.id.0);
            for b in &c.blocks {
                self.attach(Container::Cell(c.id), *b, &mut map);
            }
        }
        self.table_mut(table)?
            .rows
            .insert(index, content.row.clone());
        Ok(DocOp::DeleteRow { table, index })
    }

    fn delete_row(&mut self, table: BlockId, index: usize) -> Result<DocOp, DocError> {
        let t = self.table_mut(table)?;
        if index >= t.rows.len() {
            return Err(DocError::NoRowOrColumn(index));
        }
        let row = t.rows.remove(index);
        let mut blocks = Vec::new();
        for c in &row.cells {
            self.cells.remove(&c.id);
            for b in &c.blocks {
                self.detach(*b, &mut blocks);
            }
        }
        Ok(DocOp::InsertRow {
            table,
            index,
            row: RowContent { row, blocks },
        })
    }

    fn insert_column(
        &mut self,
        table: BlockId,
        index: usize,
        width: Twips,
        cells: &[Cell],
        blocks: &[(BlockId, Block)],
    ) -> Result<DocOp, DocError> {
        let t = self.table(table).ok_or_else(|| self.not_table(table))?;
        if !t.is_simple() {
            return Err(DocError::TableNotSimple);
        }
        if index > t.grid.len() {
            return Err(DocError::NoRowOrColumn(index));
        }
        if cells.len() != t.rows.len() {
            return Err(DocError::WrongCellCount {
                expected: t.rows.len(),
                found: cells.len(),
            });
        }
        if cells.iter().any(|c| c.span != 1 || c.v_merge.is_some()) {
            return Err(DocError::TableNotSimple);
        }
        let refs: Vec<&Cell> = cells.iter().collect();
        self.check_new(&[], &refs, blocks)?;
        let mut map: HashMap<BlockId, Block> = blocks.iter().cloned().collect();
        for c in cells {
            self.cells.insert(c.id, table);
            self.reserve(c.id.0);
            for b in &c.blocks {
                self.attach(Container::Cell(c.id), *b, &mut map);
            }
        }
        let t = self.table_mut(table)?;
        t.grid.insert(index, width);
        for (row, cell) in t.rows.iter_mut().zip(cells) {
            row.cells.insert(index, cell.clone());
        }
        Ok(DocOp::DeleteColumn { table, index })
    }

    fn delete_column(&mut self, table: BlockId, index: usize) -> Result<DocOp, DocError> {
        let t = self.table_mut(table)?;
        if !t.is_simple() {
            return Err(DocError::TableNotSimple);
        }
        if index >= t.grid.len() {
            return Err(DocError::NoRowOrColumn(index));
        }
        let width = t.grid.remove(index);
        let cells: Vec<Cell> = t.rows.iter_mut().map(|r| r.cells.remove(index)).collect();
        let mut blocks = Vec::new();
        for c in &cells {
            self.cells.remove(&c.id);
            for b in &c.blocks {
                self.detach(*b, &mut blocks);
            }
        }
        Ok(DocOp::InsertColumn {
            table,
            index,
            width,
            cells,
            blocks,
        })
    }

    fn not_table(&self, id: BlockId) -> DocError {
        if self.block(id).is_some() {
            DocError::NotTable(id)
        } else {
            DocError::NoBlock(id)
        }
    }

    fn set_style(&mut self, id: &str, style: Option<&Style>) -> Result<DocOp, DocError> {
        if let Some(s) = style {
            if s.id != id {
                return Err(DocError::StyleKey {
                    key: id.into(),
                    id: s.id.clone(),
                });
            }
            check_level(&s.para)?;
            // Following `based_on` from the new style must not come back.
            let mut seen = HashSet::from([id.to_string()]);
            let mut next = s.based_on.clone();
            while let Some(b) = next {
                if !seen.insert(b.clone()) {
                    return Err(DocError::StyleCycle(id.into()));
                }
                next = self.styles.get(&b).and_then(|x| x.based_on.clone());
            }
        }
        let old = match style {
            Some(s) => self.styles.insert(id.to_string(), s.clone()),
            None => self.styles.remove(id),
        };
        if style.is_none() && old.is_none() {
            return Err(DocError::NoStyle(id.into()));
        }
        Ok(DocOp::SetStyle {
            id: id.into(),
            style: old,
        })
    }

    fn media_in_use(&self, key: &str) -> bool {
        self.nodes.values().any(|n| match &n.block {
            Block::Paragraph(p) => p
                .text
                .objects
                .iter()
                .any(|o| matches!(o, Inline::Image(i) if i.media == key)),
            _ => false,
        })
    }

    /// Operations that set character properties on the text between two
    /// positions, in reading order across paragraphs and tables. Both must
    /// be in the body, or in the same header or footer.
    pub fn format_range(
        &self,
        start: Pos,
        end: Pos,
        props: &[CharProp],
    ) -> Result<Vec<DocOp>, DocError> {
        self.range_ops(start, end, |at, len| {
            (len > 0).then(|| DocOp::FormatText {
                at,
                len,
                props: props.to_vec(),
            })
        })
    }

    /// Operations that set paragraph properties on every paragraph between
    /// two positions.
    pub fn format_paragraphs(
        &self,
        start: Pos,
        end: Pos,
        props: &[ParaProp],
    ) -> Result<Vec<DocOp>, DocError> {
        self.range_ops(start, end, |at, _| {
            Some(DocOp::FormatParagraph {
                block: at.block,
                props: props.to_vec(),
            })
        })
    }

    fn range_ops(
        &self,
        start: Pos,
        end: Pos,
        mut f: impl FnMut(Pos, usize) -> Option<DocOp>,
    ) -> Result<Vec<DocOp>, DocError> {
        Ok(self
            .segments(start, end)?
            .iter()
            .filter_map(|s| f(Pos::new(s.block, s.from), s.to - s.from))
            .collect())
    }
}

/// Replaces the runs of `text[start..end]` with `spans` and normalises.
fn replace_spans(text: &mut RichText, start: usize, end: usize, spans: Vec<Span>) {
    let mut out = Vec::with_capacity(text.spans.len() + spans.len() + 2);
    let mut at = 0;
    let mut inserted = false;
    for s in std::mem::take(&mut text.spans) {
        let (a, b) = (at, at + s.len);
        if a < start {
            out.push(Span {
                len: b.min(start) - a,
                format: s.format.clone(),
            });
        }
        if b > start && !inserted {
            out.extend(spans.iter().cloned());
            inserted = true;
        }
        if b > end {
            out.push(Span {
                len: b - a.max(end),
                format: s.format,
            });
        }
        at = b;
    }
    if !inserted {
        out.extend(spans);
    }
    text.spans = out;
    text.normalize();
}

// ---------------------------------------------------------------------------
// Suggestions

/// What a document operation reads or changes.
#[derive(Clone, Debug, PartialEq)]
pub enum DocTarget {
    /// A block's own content: a paragraph whole, a table's rows and cells
    /// without their blocks, an opaque block.
    Block(BlockId),
    /// Which container a block is in and which block follows it.
    Following(BlockId),
    /// The first block of a container.
    First(Container),
    Style(String),
    Defaults,
    Theme,
    Properties,
    AbstractNum(u32),
    Num(u32),
    Page,
    Hyphenation,
    NoteNumbers,
    Sources,
    MailMerge,
    Media(String),
    /// The section break a paragraph ends with.
    Section(BlockId),
}

#[derive(Clone, Debug, PartialEq)]
pub enum DocValue {
    Block(Option<Box<Block>>),
    Following(Option<(Container, Option<BlockId>)>),
    First(Option<BlockId>),
    Style(Option<Box<Style>>),
    Defaults(Box<Defaults>),
    Theme(Box<Theme>),
    Properties(Box<Properties>),
    AbstractNum(Option<AbstractNum>),
    Num(Option<Num>),
    Page(Box<PageSetup>),
    Hyphenation(Hyphenation),
    NoteNumbers(Box<NoteSetup>),
    Sources(Vec<Source>, CiteStyle),
    MailMerge(Option<Arc<MailMerge>>),
    Media(Option<Media>),
    Section(Option<Box<SectionBreak>>),
}

impl Doc {
    /// A block and every block nested in it.
    fn deep(&self, id: BlockId, out: &mut Vec<BlockId>) {
        out.push(id);
        if let Some(Block::Table(t)) = self.block(id) {
            for b in t.rows.iter().flat_map(|r| &r.cells).flat_map(|c| &c.blocks) {
                self.deep(*b, out);
            }
        }
    }

    fn range_ids(&self, first: BlockId, count: usize) -> Vec<BlockId> {
        match self.block_range(first, count) {
            Ok((parent, range)) => self.children(parent).expect("checked")[range].to_vec(),
            Err(_) => vec![first],
        }
    }

    fn place_target(&self, parent: Container, after: Option<BlockId>) -> DocTarget {
        match after {
            Some(a) => DocTarget::Following(a),
            None => DocTarget::First(parent),
        }
    }
}

impl Inspect for Doc {
    type Target = DocTarget;
    type Value = DocValue;

    fn targets(&self, op: &DocOp) -> Vec<DocTarget> {
        use DocTarget as T;
        match op {
            DocOp::InsertText { at, .. }
            | DocOp::DeleteText { at, .. }
            | DocOp::FormatText { at, .. }
            | DocOp::SetSpans { at, .. } => vec![T::Block(at.block)],
            DocOp::FormatParagraph { block, props } => {
                let end = |p: &ParaProp| matches!(p, ParaProp::Section(_));
                let mut v = Vec::new();
                if props.is_empty() || !props.iter().all(end) {
                    v.push(T::Block(*block));
                }
                if props.iter().any(end) {
                    v.push(T::Section(*block));
                }
                v
            }
            DocOp::SetParaFormat { block, .. } => vec![T::Block(*block)],
            DocOp::Split { at, .. } => vec![T::Block(at.block), T::Following(at.block)],
            DocOp::Join { first } => {
                let mut v = vec![T::Block(*first), T::Following(*first)];
                if let (Some(parent), Some(i)) = (self.parent(*first), self.index_of(*first))
                    && let Some(next) = self.children(parent).and_then(|c| c.get(i + 1))
                {
                    v.push(T::Block(*next));
                    v.push(T::Following(*next));
                }
                v
            }
            DocOp::InsertBlocks { parent, after, .. } => vec![self.place_target(*parent, *after)],
            DocOp::DeleteBlocks { first, count } => {
                let mut ids = Vec::new();
                for id in self.range_ids(*first, *count) {
                    self.deep(id, &mut ids);
                }
                ids.into_iter().map(T::Block).collect()
            }
            DocOp::MoveBlocks {
                first,
                count,
                parent,
                after,
            } => {
                let mut v: Vec<DocTarget> = self
                    .range_ids(*first, *count)
                    .into_iter()
                    .map(T::Following)
                    .collect();
                v.push(self.place_target(*parent, *after));
                v
            }
            DocOp::InsertRow { table, .. }
            | DocOp::InsertColumn { table, .. }
            | DocOp::SetColumnWidths { table, .. } => vec![T::Block(*table)],
            DocOp::DeleteRow { table, index } => {
                let mut ids = vec![*table];
                if let Some(row) = self.table(*table).and_then(|t| t.rows.get(*index)) {
                    for b in row.cells.iter().flat_map(|c| &c.blocks) {
                        self.deep(*b, &mut ids);
                    }
                }
                ids.into_iter().map(T::Block).collect()
            }
            DocOp::DeleteColumn { table, index } => {
                let mut ids = vec![*table];
                if let Some(t) = self.table(*table) {
                    for b in t
                        .rows
                        .iter()
                        .filter_map(|r| r.cells.get(*index))
                        .flat_map(|c| &c.blocks)
                    {
                        self.deep(*b, &mut ids);
                    }
                }
                ids.into_iter().map(T::Block).collect()
            }
            DocOp::SetStyle { id, .. } => vec![T::Style(id.clone())],
            DocOp::SetDefaults(_) => vec![T::Defaults],
            DocOp::SetTheme(_) => vec![T::Theme],
            DocOp::SetProperties(_) => vec![T::Properties],
            DocOp::SetAbstractNum { id, .. } => vec![T::AbstractNum(*id)],
            DocOp::SetNum { id, .. } => vec![T::Num(*id)],
            DocOp::SetPage(_) => vec![T::Page],
            DocOp::SetHyphenation(_) => vec![T::Hyphenation],
            DocOp::SetNoteNumbers(_) => vec![T::NoteNumbers],
            DocOp::SetSources { .. } => vec![T::Sources],
            DocOp::SetMailMerge(_) => vec![T::MailMerge],
            DocOp::SetMedia { key, .. } => vec![T::Media(key.clone())],
        }
    }

    fn read(&self, target: &DocTarget) -> DocValue {
        match target {
            DocTarget::Block(id) => DocValue::Block(self.block(*id).cloned().map(Box::new)),
            DocTarget::Following(id) => DocValue::Following(self.parent(*id).map(|parent| {
                let next = self
                    .index_of(*id)
                    .and_then(|i| self.children(parent).and_then(|c| c.get(i + 1)).copied());
                (parent, next)
            })),
            DocTarget::First(c) => {
                DocValue::First(self.children(*c).and_then(|c| c.first()).copied())
            }
            DocTarget::Style(id) => DocValue::Style(self.styles.get(id).cloned().map(Box::new)),
            DocTarget::Defaults => DocValue::Defaults(Box::new(self.defaults.clone())),
            DocTarget::Theme => DocValue::Theme(Box::new(self.theme.clone())),
            DocTarget::Properties => DocValue::Properties(Box::new(self.properties.clone())),
            DocTarget::AbstractNum(id) => {
                DocValue::AbstractNum(self.numbering.abstracts.get(id).cloned())
            }
            DocTarget::Num(id) => DocValue::Num(self.numbering.nums.get(id).cloned()),
            DocTarget::Page => DocValue::Page(Box::new(self.page)),
            DocTarget::Hyphenation => DocValue::Hyphenation(self.hyphenation),
            DocTarget::NoteNumbers => DocValue::NoteNumbers(Box::new(self.note_numbers.clone())),
            DocTarget::Sources => DocValue::Sources(self.sources.clone(), self.cite_style),
            DocTarget::MailMerge => DocValue::MailMerge(self.mail_merge.clone()),
            DocTarget::Media(k) => DocValue::Media(self.media.get(k).cloned()),
            DocTarget::Section(b) => {
                DocValue::Section(self.section_break(*b).cloned().map(Box::new))
            }
        }
    }
}

#[cfg(test)]
mod tests;
