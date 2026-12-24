//! The document with its layout: which blocks are where, and what changed.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use ed_model::doc::{
    Block, BlockId, CharFormat, Color, Container, Doc, DocError, HeaderPlace, NoteId, PageNumbers,
    ParaProp, Paragraph, Pos, Theme, VMerge,
};
use ed_model::doc_ops::DocOp;
use ed_model::history::Document;
use ed_text::{RunStyle, ShapedText, Shaper, StyledRun};

use super::borders::ink_on;
use super::find::Find;
use super::keep::Ties;
use super::look::{TableLook, Under};
use super::notes::Placed;
use super::objects::{Floats, Objects};
use super::objects_wrap::Zone;
use super::pages::{Anchor, Editing, Flow, Part};
use super::para::{Foot, Geometry, LabelPlace, Pages, ParaLayout};
use super::review::{Comments, Markup, NoteLabels, Reviewer};
use super::runs::{self, FontCache, Shown};
use super::signs;
use super::table::TableGeom;
use super::word_marks::WordMarks;
use super::{EdOp, Selection};
use crate::fenwick::Fenwick;

/// Grey space above each page and below the last.
pub(crate) const PAGE_GAP: f32 = 20.0;
/// Height of an opaque block's box.
pub(crate) const OPAQUE_HEIGHT: f32 = 26.0;

#[derive(Clone, Debug)]
pub(crate) enum Geom {
    /// Laid out in [`Core::layouts`].
    Para,
    Table(Box<TableGeom>),
    Opaque {
        label: ShapedText,
        /// Top from the item's top, after placing on pages.
        top: f32,
    },
}

pub(crate) struct Item {
    pub id: BlockId,
    pub words: usize,
    pub len16: usize,
    /// `None` when the item must be laid out again.
    pub geom: Option<Geom>,
    /// Top it was last placed at, and [`Core::sheets_rev`] then. While both
    /// hold there is nothing to do for the item.
    pub placed: Option<(f64, u64, Foot, Ties)>,
    /// Space a paragraph leaves below itself, part of its height.
    pub after: f32,
    /// [`Pages::foot`] after the item.
    pub foot: Foot,
    /// Where tables and opaque blocks were last placed.
    pub flowed_at: Option<(f64, Pages)>,
    /// Page number and page count its page fields show, if it has any.
    pub shown: Option<(usize, usize)>,
    /// Column width a table was laid out in.
    pub width: f32,
    /// Paragraphs of a table whose text changed since `geom` was made.
    pub edited: Vec<BlockId>,
    /// The objects of other items its text goes around.
    pub around: Vec<Zone>,
    /// Lines that have numbers, once they were counted.
    pub lines: Option<u32>,
}

pub struct Core<S: Shaper> {
    pub(crate) shaper: S,
    pub(crate) doc: Doc,
    pub(crate) objects: Objects,
    // The flow being edited: see `pages`.
    pub(crate) story: Container,
    pub(crate) anchor: Anchor,
    pub(crate) parts: Vec<Part>,
    /// A section of the body has columns: see `columns`.
    pub(crate) columned: bool,
    /// Knows where words can be divided.
    pub(crate) divide: Option<super::hyphens::Divide>,
    /// Columns are being made equally long.
    pub(crate) balancing: bool,
    /// The part of the flow that is painted; `None` for all in view.
    pub(crate) clip: Option<(f64, f64)>,
    /// What page fields show in a header; the body has them by position.
    pub(crate) shown: Option<(usize, usize)>,
    /// Blocks came or went since [`Core::sync_items`].
    pub(crate) dirty: bool,
    /// Tables whose cells may hold other paragraphs than `owner` says.
    pub(crate) stale_tables: Vec<BlockId>,
    pub(crate) floats: Floats,
    /// What [`Core::measure`] found for the paragraphs of tables.
    cell_sizes: HashMap<BlockId, (usize, usize)>,
    pub(crate) items: Vec<Item>,
    /// Every block that has a place, top blocks and table cell paragraphs,
    /// to the item they are in and about where that is: see
    /// [`Core::item_of`].
    pub(crate) owner: HashMap<BlockId, (BlockId, usize)>,
    /// How far the places in `owner` may be off.
    pub(crate) drift: usize,
    pub(crate) layouts: HashMap<BlockId, ParaLayout>,
    pub(crate) looks: HashMap<BlockId, Arc<TableLook>>,
    pub(crate) units: Fenwick<i64>,
    pub(crate) heights: Fenwick<f64>,
    pub(crate) sel: Selection,
    pub(crate) upstream: bool,
    pub(crate) goal_x: Option<f32>,
    pub(crate) composition: Option<(BlockId, Range<usize>)>,
    /// Formatting for the next typed text, set by a formatting command with
    /// nothing selected. Any movement drops it.
    pub(crate) pending: Option<CharFormat>,
    /// The body, while a header or footer is being edited.
    pub(crate) body: Option<Box<Flow>>,
    pub(crate) editing: Option<Editing>,
    /// The selection to go back to in the body.
    pub(crate) body_sel: Selection,
    /// By place, page, page count and left edge; page and count are 0
    /// without page fields.
    pub(crate) shown_headers: HashMap<(HeaderPlace, usize, usize, u32, PageNumbers), Flow>,
    /// How the page is numbered whose header or box is laid out.
    pub(crate) numbers_as: PageNumbers,
    /// Column and height each header was measured at.
    pub(crate) header_heights: HashMap<HeaderPlace, (f32, f64)>,
    pub(crate) headers_changed: bool,
    /// Counts changes to the geometry of any sheet.
    pub(crate) sheets_rev: u64,
    /// Counts changes to styles and to the theme.
    pub(crate) styles_rev: u64,
    /// Colours and fonts that are being tried, not in the document.
    pub(crate) shown_theme: Option<Box<Theme>>,
    pub(crate) labels_changed: bool,
    pub(crate) find: Option<Find>,
    pub(crate) equation: super::equation_edit::Editing,
    pub(crate) word_marks: WordMarks,
    /// The word that is read aloud.
    pub(crate) spoken: Option<(BlockId, std::ops::Range<usize>)>,
    /// The fields of a mail merge have a grey ground.
    pub(crate) merge_shade: bool,
    /// Spaces, tabs and ends of paragraphs are drawn.
    pub(crate) symbols: bool,
    /// Lines to put objects at are drawn on the pages.
    pub(crate) grid: bool,
    pub(crate) view: super::view_kinds::Showing,
    pub(crate) outline: super::view_outline::Outline,
    /// Not all lines above the view have been counted for their numbers.
    pub(crate) counting: bool,
    pub(crate) reviewer: Reviewer,
    pub(crate) comments: Comments,
    pub(crate) markup: Markup,
    /// What the references to notes show, and the paragraphs they are in.
    pub(crate) note_labels: NoteLabels,
    pub(crate) note_refs: Vec<(NoteId, BlockId)>,
    pub(crate) notes_changed: bool,
    /// Notes laid out, but not the one being edited.
    pub(crate) note_flows: HashMap<NoteId, Flow>,
    /// The width notes were measured at, and their lines.
    pub(crate) note_sizes: HashMap<NoteId, (f32, super::notes::NoteLines)>,
    pub(crate) endnotes: Vec<Placed>,
    /// Height of the endnotes, below the last item.
    pub(crate) tail: f64,
    /// A line being dragged: x from the page's left edge.
    pub(crate) guide: Option<f32>,
    /// Drawing for paper: no caret, marks or fading.
    pub(crate) printing: bool,
    pub(crate) view_height: f32,
    /// The viewport top is `scroll_off` pixels into item `scroll_item`.
    /// Negative only in item 0, down to the space above the first line.
    pub(crate) scroll_item: usize,
    pub(crate) scroll_off: f64,
    pub(crate) words: usize,
    pub(crate) labels: HashMap<BlockId, String>,
    pub(crate) fonts: FontCache,
    pub(crate) show_cursor: bool,
    /// Paragraphs shaped since the document was loaded.
    pub(crate) shaped: usize,
    /// What was done to the document, for its copy with the proposals.
    pub(crate) log: Option<Vec<DocOp>>,
    /// In such a copy: the blocks that are not as in the document.
    pub(crate) marked: std::collections::HashSet<BlockId>,
}

pub(crate) fn count_words(text: &str) -> usize {
    // Objects in a word, such as where a comment starts, do not end it.
    text.split_whitespace()
        .filter(|w| w.chars().any(|c| c != ed_model::doc::OBJECT))
        .count()
}

impl<S: Shaper> Core<S> {
    pub fn new(shaper: S, doc: Doc) -> Self {
        let blank = Doc::new();
        let first = Pos::new(blank.body()[0], 0);
        let mut core = Core {
            shaper,
            doc: blank,
            objects: Objects::default(),
            story: Container::Body,
            anchor: Anchor::Body,
            parts: Vec::new(),
            columned: false,
            divide: None,
            balancing: false,
            clip: None,
            shown: None,
            dirty: false,
            stale_tables: Vec::new(),
            floats: Floats::default(),
            cell_sizes: HashMap::new(),
            items: Vec::new(),
            owner: HashMap::new(),
            drift: 0,
            layouts: HashMap::new(),
            looks: HashMap::new(),
            units: Fenwick::default(),
            heights: Fenwick::default(),
            sel: Selection {
                anchor: first,
                head: first,
            },
            upstream: false,
            goal_x: None,
            composition: None,
            pending: None,
            body: None,
            editing: None,
            body_sel: Selection {
                anchor: first,
                head: first,
            },
            shown_headers: HashMap::new(),
            numbers_as: PageNumbers::Decimal,
            header_heights: HashMap::new(),
            headers_changed: false,
            sheets_rev: 0,
            styles_rev: 0,
            shown_theme: None,
            labels_changed: false,
            find: None,
            equation: Default::default(),
            word_marks: WordMarks::default(),
            spoken: None,
            merge_shade: false,
            symbols: false,
            grid: false,
            view: Default::default(),
            outline: Default::default(),
            counting: false,
            reviewer: Reviewer::default(),
            comments: Comments::default(),
            markup: Markup::default(),
            note_labels: NoteLabels::default(),
            note_refs: Vec::new(),
            notes_changed: false,
            note_flows: HashMap::new(),
            note_sizes: HashMap::new(),
            endnotes: Vec::new(),
            tail: 0.0,
            guide: None,
            printing: false,
            view_height: 600.0,
            scroll_item: 0,
            scroll_off: 0.0,
            words: 0,
            labels: HashMap::new(),
            fonts: FontCache::default(),
            show_cursor: true,
            shaped: 0,
            log: None,
            marked: Default::default(),
        };
        core.load(doc);
        core
    }

    /// Shows `doc` from its start, forgetting the one shown before.
    pub(crate) fn load(&mut self, mut doc: Doc) {
        if !doc.body().iter().any(|b| doc.paragraph(*b).is_some()) {
            let _ = doc.append(Container::Body, Block::Paragraph(Paragraph::default()));
        }
        let r = &mut self.reviewer;
        r.tracking = doc.tracking || doc.protection.as_ref().is_some_and(|p| p.tracks());
        self.markup = Markup::default();
        self.doc = doc;
        self.objects = Objects::default();
        self.floats = Floats::default();
        self.styles_rev += 1;
        self.shown_theme = None;
        self.body = None;
        self.editing = None;
        self.story = Container::Body;
        self.anchor = Anchor::Body;
        self.shown = None;
        self.dirty = false;
        self.find = None;
        self.equation = Default::default();
        self.comments = Comments {
            stale: true,
            ..Comments::default()
        };
        self.note_labels.clear();
        self.note_flows.clear();
        self.note_sizes.clear();
        self.endnotes.clear();
        self.tail = 0.0;
        self.notes_changed = false;
        self.refresh_notes();
        self.stale_tables.clear();
        self.shown_headers.clear();
        self.header_heights.clear();
        self.headers_changed = false;
        self.words = 0;
        self.items.clear();
        self.owner.clear();
        self.parts.clear();
        self.layouts.clear();
        // The ids of its blocks may be those of the last document.
        self.looks.clear();
        self.spoken = None;
        self.heights = Fenwick::default();
        self.units = Fenwick::default();
        self.fonts.clear();
        self.composition = None;
        self.pending = None;
        self.goal_x = None;
        self.upstream = false;
        self.sync_items();
        self.set_page();
        // The estimates need the column's width.
        let heights = (0..self.items.len()).map(|i| self.estimate(self.items[i].id));
        self.heights = Fenwick::new(heights.collect());
        self.place_parts(1, true);
        self.labels = self.compute_labels();
        let first = self.first_para().unwrap_or(self.doc.body()[0]);
        self.sel = Selection {
            anchor: Pos::new(first, 0),
            head: Pos::new(first, 0),
        };
        self.scroll_item = 0;
        self.scroll_off = -self.base();
    }

    /// Absolute y of the first item's top.
    pub(crate) fn base(&self) -> f64 {
        match self.anchor {
            Anchor::Body => self.parts[0].sheet.pages.text_top(0),
            Anchor::Top(y) => y,
            Anchor::Bottom(y) => y - self.heights.total(),
        }
    }

    pub(crate) fn item_top(&self, i: usize) -> f64 {
        self.base() + self.heights.prefix(i)
    }

    // ---- Items ----

    fn new_item(&mut self, id: BlockId) -> Item {
        let (words, len16) = self.measure(id);
        Item {
            id,
            words,
            len16,
            geom: None,
            placed: None,
            after: 0.0,
            foot: Foot::default(),
            flowed_at: None,
            shown: None,
            width: 0.0,
            edited: Vec::new(),
            around: Vec::new(),
            lines: None,
        }
    }

    /// Words and UTF-16 length (each paragraph + 1) of a body block.
    fn measure(&mut self, id: BlockId) -> (usize, usize) {
        self.note_floats(id);
        match self.doc.block(id) {
            Some(Block::Paragraph(p)) => size_of(p),
            Some(Block::Table(_)) => {
                let mut words = 0;
                let mut len = 0;
                for b in self.table_paras(id) {
                    if let Some(p) = self.doc.paragraph(b) {
                        let size = size_of(p);
                        words += size.0;
                        len += size.1;
                        self.cell_sizes.insert(b, size);
                    }
                }
                (words, len.max(1))
            }
            _ => (0, 1),
        }
    }

    /// The paragraphs of a table, in reading order. Paragraphs of tables
    /// nested in it, and of cells hidden by a merged one, are not included.
    pub(crate) fn table_paras(&self, table: BlockId) -> Vec<BlockId> {
        let Some(t) = self.doc.table(table) else {
            return Vec::new();
        };
        t.rows
            .iter()
            .flat_map(|r| &r.cells)
            .filter(|c| c.v_merge != Some(VMerge::Continue))
            .flat_map(|c| &c.blocks)
            .copied()
            .filter(|b| self.doc.paragraph(*b).is_some())
            .collect()
    }

    pub(crate) fn estimate(&self, id: BlockId) -> f64 {
        if self.is_folded(id) {
            return 0.0;
        }
        let line = 20.0;
        match self.doc.block(id) {
            Some(Block::Paragraph(p)) => {
                if let Some(l) = self.layouts.get(&id) {
                    return l.plain_height() as f64;
                }
                let w = p.text.text.chars().count() as f32 * 7.0;
                (w / self.parts.first().map_or(600.0, |p| p.sheet.column))
                    .ceil()
                    .max(1.0) as f64
                    * line
                    + 10.0
            }
            Some(Block::Table(t)) => t.rows.len().max(1) as f64 * (line + 4.0),
            _ => OPAQUE_HEIGHT as f64,
        }
    }

    /// The item holding `block`. `owner` says about where it is; blocks
    /// that came or went before it have moved it a little.
    pub(crate) fn item_of(&self, block: BlockId) -> Option<usize> {
        let (item, hint) = *self.owner.get(&block)?;
        if self.items.get(hint).is_some_and(|it| it.id == item) {
            return Some(hint);
        }
        let n = self.items.len();
        let is = |i: usize| self.items.get(i).is_some_and(|it| it.id == item);
        // The hint may be beyond the end by now.
        (0..=n.max(hint))
            .find_map(|d| {
                let below = hint.checked_sub(d).filter(|i| is(*i));
                below.or_else(|| hint.checked_add(d).filter(|i| is(*i)))
            })
            .filter(|_| n > 0)
    }

    fn own(&mut self, i: usize) {
        let id = self.items[i].id;
        if self.find.is_some() {
            let paras = self.item_paras(id);
            if let Some(find) = &mut self.find {
                find.stale.extend(paras);
            }
        }
        self.owner.insert(id, (id, i));
        if self.doc.table(id).is_some() {
            for b in self.table_paras(id) {
                self.owner.insert(b, (id, i));
            }
        }
    }

    /// Makes the items follow the story's blocks again, keeping what is
    /// known of blocks still there. Only what lies between the first and the
    /// last difference is looked at.
    pub(crate) fn sync_items(&mut self) {
        let blocks = self.doc.children(self.story).unwrap_or_default().to_vec();
        let (old, new) = (self.items.len(), blocks.len());
        let same = |(it, b): (&Item, &BlockId)| it.id == *b;
        let head = self
            .items
            .iter()
            .zip(&blocks)
            .take_while(|p| same(*p))
            .count();
        let tail = self.items[head..]
            .iter()
            .rev()
            .zip(blocks[head..].iter().rev())
            .take_while(|p| same(*p))
            .count();
        if head + tail < old.max(new) {
            let mut heights = self.heights.vals().to_vec();
            let mut units = self.units.vals().to_vec();
            let gone_heights = heights[head..old - tail].to_vec();
            let gone: Vec<Item> = self.items.drain(head..old - tail).collect();
            let mut gone: HashMap<BlockId, (Item, f64)> = gone
                .into_iter()
                .zip(gone_heights)
                .map(|(it, h)| (it.id, (it, h)))
                .collect();
            let (mut items, mut hs) = (Vec::new(), Vec::new());
            for id in &blocks[head..new - tail] {
                let (item, h) = gone.remove(id).unwrap_or_else(|| {
                    let item = self.new_item(*id);
                    self.words += item.words;
                    (item, self.estimate(*id))
                });
                items.push(item);
                hs.push(h);
            }
            for (id, (item, _)) in gone {
                self.words -= item.words;
                self.layouts.remove(&id);
                self.owner.remove(&id);
                self.floats.forget(id);
                if let Some(find) = &mut self.find {
                    find.stale.push(id);
                }
            }
            heights.splice(head..old - tail, hs);
            units.splice(head..old - tail, items.iter().map(|it| it.len16 as i64));
            self.heights = Fenwick::new(heights);
            self.units = Fenwick::new(units);
            self.items.splice(head..head, items);
            self.drift += old.abs_diff(new);
            if self.drift > 64 {
                self.drift = 0;
                self.owner.clear();
                (0..new).for_each(|i| self.own(i));
            } else {
                (head..new - tail).for_each(|i| self.own(i));
            }
        }
        for t in std::mem::take(&mut self.stale_tables) {
            if let Some(i) = self.item_of(t) {
                self.own(i);
            }
        }
        self.dirty = false;
    }

    /// Brings items, sections, headers and list labels up to date after
    /// operations.
    pub(crate) fn sync(&mut self) {
        let mut structure = false;
        if self.dirty || !self.stale_tables.is_empty() {
            self.sync_items();
            structure = true;
        }
        if self.body.is_some() {
            structure |= self.in_body(|c| {
                let changed = c.dirty || !c.stale_tables.is_empty();
                if changed {
                    c.sync_items();
                }
                changed
            });
            if self.items.is_empty() {
                self.headers_changed = true;
                self.leave_header();
            }
        }
        self.refresh_outline();
        if self.labels_changed {
            self.labels_changed = false;
            self.refresh_labels();
            if self.body.is_some() {
                self.in_body(|c| c.refresh_labels());
            }
        }
        if std::mem::take(&mut self.notes_changed) {
            self.refresh_notes();
        }
        let sections = self.body_parts().len() > 1 || self.doc.sections().len() > 1;
        if self.headers_changed || (structure && sections) {
            self.headers_changed = false;
            self.set_page();
        }
        self.search_stale();
    }

    /// Whether the paragraph is, or was, in a list.
    pub(crate) fn in_list(&self, id: BlockId) -> bool {
        !self.doc.numbering.nums.is_empty()
            && (self.labels.contains_key(&id)
                || self.doc.paragraph(id).is_some_and(|p| {
                    self.doc
                        .resolve_para(&p.format)
                        .list
                        .is_some_and(|n| n != 0)
                }))
    }

    /// The text or format of paragraph `block` changed, nothing around it.
    /// In a table only its row is looked at again.
    fn touch_text(&mut self, block: BlockId) {
        self.word_marks.recheck(block);
        let known = self.cell_sizes.get(&block).copied();
        let place = self.item_of(block).filter(|i| self.items[*i].id != block);
        let (Some(old), Some(i), Some(p)) = (known, place, self.doc.paragraph(block)) else {
            return self.touch(block);
        };
        let new = size_of(p);
        self.cell_sizes.insert(block, new);
        self.layouts.remove(&block);
        if let Some(find) = &mut self.find {
            find.stale.push(block);
        }
        self.words = self.words + new.0 - old.0;
        self.note_floats(self.items[i].id);
        let item = &mut self.items[i];
        item.words = item.words + new.0 - old.0;
        item.len16 = item.len16 + new.1 - old.1;
        item.placed = None;
        if !item.edited.contains(&block) {
            item.edited.push(block);
        }
        self.units.set(i, item.len16 as i64);
    }

    /// The content of the item holding `block` changed.
    pub(crate) fn touch(&mut self, block: BlockId) {
        self.layouts.remove(&block);
        self.looks.remove(&block);
        if let Some(find) = &mut self.find {
            find.stale.push(block);
        }
        let Some(i) = self.item_of(block) else {
            return;
        };
        let id = self.items[i].id;
        if self.doc.table(id).is_some() {
            self.stale_tables.push(id);
        }
        let (words, len16) = self.measure(id);
        let item = &mut self.items[i];
        self.words = self.words - item.words + words;
        item.words = words;
        item.len16 = len16;
        item.geom = None;
        item.edited.clear();
        item.placed = None;
        item.flowed_at = None;
        self.units.set(i, len16 as i64);
    }

    fn compute_labels(&self) -> HashMap<BlockId, String> {
        if self.doc.numbering.nums.is_empty() {
            return HashMap::new();
        }
        self.doc.list_labels()
    }

    /// List labels may have changed: recount them and lay out again the
    /// paragraphs whose label is different.
    pub(crate) fn refresh_labels(&mut self) {
        let new = self.compute_labels();
        let mut changed: Vec<BlockId> = Vec::new();
        for (id, l) in &new {
            if self.labels.get(id) != Some(l) {
                changed.push(*id);
            }
        }
        for id in self.labels.keys() {
            if !new.contains_key(id) {
                changed.push(*id);
            }
        }
        self.labels = new;
        for id in changed {
            if self.doc.block(id).is_some() {
                self.touch(id);
            }
        }
    }

    /// Everything is laid out again, as after a style change.
    pub(crate) fn touch_all(&mut self) {
        self.layouts.clear();
        self.looks.clear();
        self.fonts.clear();
        for item in &mut self.items {
            item.geom = None;
            item.placed = None;
            item.flowed_at = None;
        }
        self.header_heights.clear();
        self.note_flows.clear();
        self.note_sizes.clear();
        self.objects.boxes.clear();
        self.headers_changed = true;
        self.labels = self.compute_labels();
    }

    /// Updates the layout after `op` was applied; `inverse` is its undo.
    fn after_op(&mut self, op: &DocOp, inverse: &DocOp) {
        self.note_headers(op, inverse);
        self.follow_anchors(op, inverse);
        self.floats.after_op();
        self.note_outline(op);
        self.update(op, inverse);
        if self.body.is_some() {
            // The operation may belong to the body, as when undoing.
            let sel = (self.sel, self.composition.clone());
            self.in_body(|c| c.update(op, inverse));
            (self.sel, self.composition) = sel;
        }
    }

    /// A header or footer that `op` changes has to be laid out again.
    fn note_headers(&mut self, op: &DocOp, inverse: &DocOp) {
        let story = match (op, inverse) {
            (DocOp::InsertBlocks { parent, .. }, _) | (_, DocOp::InsertBlocks { parent, .. }) => {
                match parent {
                    Container::Cell(c) => self.doc.cell_table(*c).and_then(|t| self.doc.story(t)),
                    story => Some(*story),
                }
            }
            _ => op_block(op).and_then(|b| self.doc.story(b)),
        };
        if let Some(Container::Header(place)) = story {
            self.header_heights.remove(&place);
            self.headers_changed = true;
        }
        if let Some(Container::Box(id)) = story {
            self.box_changed(id);
        }
        if let Some(Container::Note(id)) = story {
            self.note_flows.remove(&id);
            self.note_sizes.remove(&id);
            let at = self.note_refs.iter().find(|r| r.0 == id).map(|r| r.1);
            self.in_body(|c| {
                if let Some(i) = at.and_then(|b| c.item_of(b)) {
                    c.items[i].placed = None;
                }
            });
        }
    }

    fn update(&mut self, op: &DocOp, inverse: &DocOp) {
        match op {
            DocOp::InsertText { at, text } => {
                self.touch_text(at.block);
                let n = text.len();
                self.map_positions(|p| {
                    if p.block == at.block && p.offset > at.offset {
                        Pos::new(p.block, p.offset + n)
                    } else {
                        p
                    }
                });
            }
            DocOp::DeleteText { at, len } => {
                self.touch_text(at.block);
                let (s, e) = (at.offset, at.offset + len);
                self.map_positions(|p| {
                    if p.block != at.block || p.offset <= s {
                        p
                    } else if p.offset < e {
                        Pos::new(p.block, s)
                    } else {
                        Pos::new(p.block, p.offset - len)
                    }
                });
            }
            DocOp::FormatText { at, .. } | DocOp::SetSpans { at, .. } => self.touch_text(at.block),
            DocOp::FormatParagraph { block, .. } | DocOp::SetParaFormat { block, .. } => {
                if let DocOp::FormatParagraph { props, .. } = op {
                    let end = |p: &ParaProp| matches!(p, ParaProp::Section(_));
                    self.headers_changed |= props.iter().any(end);
                }
                self.labels_changed |= self.in_list(*block);
                self.touch_text(*block);
            }
            DocOp::Split { at, new_id, .. } => {
                self.touch(at.block);
                self.layouts.remove(new_id);
                self.labels_changed |= self.in_list(at.block) || self.in_list(*new_id);
                self.dirty = true;
                let (b, o, n) = (at.block, at.offset, *new_id);
                self.map_positions(|p| {
                    if p.block == b && p.offset > o {
                        Pos::new(n, p.offset - o)
                    } else {
                        p
                    }
                });
            }
            DocOp::Join { first } => {
                // The inverse splits where the second paragraph began.
                let (second, len) = match inverse {
                    DocOp::Split { at, new_id, .. } => (*new_id, at.offset),
                    _ => (*first, 0),
                };
                self.touch(*first);
                self.labels_changed |= self.in_list(*first) || self.in_list(second);
                self.layouts.remove(&second);
                let f = *first;
                self.map_positions(|p| {
                    if p.block == second {
                        Pos::new(f, p.offset + len)
                    } else {
                        p
                    }
                });
                self.dirty = true;
            }
            DocOp::InsertBlocks { parent, blocks, .. } => {
                // An id may come back with other content.
                for (b, _) in &blocks.blocks {
                    self.touch(*b);
                    self.labels_changed |= self.in_list(*b);
                }
                if let Container::Cell(c) = parent
                    && let Some(t) = self.doc.cell_table(*c)
                {
                    self.touch_table(t);
                }
                self.dirty = true;
            }
            DocOp::DeleteBlocks { .. } | DocOp::MoveBlocks { .. } => {
                if let DocOp::MoveBlocks { .. } = op {
                    self.labels_changed |= !self.doc.numbering.nums.is_empty();
                }
                for b in block_ids(inverse) {
                    self.labels_changed |= self.labels.contains_key(&b);
                    if let Some(i) = self.item_of(b) {
                        let id = self.items[i].id;
                        self.touch(id);
                    }
                }
                if let DocOp::MoveBlocks {
                    parent: Container::Cell(c),
                    ..
                } = op
                    && let Some(t) = self.doc.cell_table(*c)
                {
                    self.touch_table(t);
                }
                self.dirty = true;
            }
            DocOp::InsertRow { table, .. }
            | DocOp::DeleteRow { table, .. }
            | DocOp::InsertColumn { table, .. }
            | DocOp::DeleteColumn { table, .. }
            | DocOp::SetColumnWidths { table, .. } => {
                self.touch_table(*table);
                self.labels_changed |= !self.labels.is_empty()
                    || self.table_paras(*table).iter().any(|b| self.in_list(*b));
            }
            DocOp::SetStyle { .. } | DocOp::SetDefaults(_) | DocOp::SetTheme(_) => {
                self.styles_rev += 1;
                self.touch_all();
            }
            // Paragraphs that get a new list are laid out for that.
            DocOp::SetAbstractNum { .. } | DocOp::SetNum { .. }
                if matches!(
                    inverse,
                    DocOp::SetAbstractNum { def: None, .. } | DocOp::SetNum { def: None, .. }
                ) =>
            {
                self.labels_changed = true;
            }
            DocOp::SetAbstractNum { .. } | DocOp::SetNum { .. } => self.touch_all(),
            DocOp::SetPage(_) => self.headers_changed = true,
            DocOp::SetHyphenation(_) => self.touch_all(),
            DocOp::SetNoteNumbers(_) | DocOp::SetSources { .. } | DocOp::SetMailMerge(_) => {}
            DocOp::SetMedia { .. } | DocOp::SetProperties(_) => {}
        }
    }

    fn touch_table(&mut self, table: BlockId) {
        for b in self.table_paras(table) {
            self.layouts.remove(&b);
        }
        self.touch(table);
    }

    fn map_positions(&mut self, f: impl Fn(Pos) -> Pos) {
        self.sel.anchor = f(self.sel.anchor);
        self.sel.head = f(self.sel.head);
        if let Some((b, r)) = self.composition.clone() {
            let s = f(Pos::new(b, r.start));
            let e = f(Pos::new(b, r.end));
            self.composition = (s.block == e.block && s.offset <= e.offset)
                .then_some((s.block, s.offset..e.offset));
        }
    }

    /// Puts positions that no longer exist on the nearest that does.
    pub(crate) fn repair_positions(&mut self) {
        self.sel.anchor = self.valid(self.sel.anchor);
        self.sel.head = self.valid(self.sel.head);
        if let Some((b, r)) = &self.composition {
            let ok = self.doc.paragraph(*b).is_some_and(|p| {
                r.end <= p.text.len()
                    && p.text.text.is_char_boundary(r.start)
                    && p.text.text.is_char_boundary(r.end)
            });
            if !ok {
                self.composition = None;
            }
        }
    }

    /// `p` if it is a place in a paragraph with a place, else the nearest
    /// such place.
    pub(crate) fn valid(&self, p: Pos) -> Pos {
        if let Some(para) = self.doc.paragraph(p.block)
            && self.item_of(p.block).is_some()
        {
            let t = &para.text.text;
            let mut o = p.offset.min(t.len());
            while !t.is_char_boundary(o) {
                o -= 1;
            }
            return Pos::new(p.block, o);
        }
        let first = self.first_para().unwrap_or(p.block);
        Pos::new(first, 0)
    }

    pub(crate) fn first_para(&self) -> Option<BlockId> {
        self.items.iter().find_map(|it| self.first_in_item(it.id))
    }

    fn first_in_item(&self, id: BlockId) -> Option<BlockId> {
        match self.doc.block(id)? {
            Block::Paragraph(_) => Some(id),
            Block::Table(_) => self.table_paras(id).first().copied(),
            Block::Opaque(_) => None,
        }
    }

    fn last_in_item(&self, id: BlockId) -> Option<BlockId> {
        match self.doc.block(id)? {
            Block::Paragraph(_) => Some(id),
            Block::Table(_) => self.table_paras(id).last().copied(),
            Block::Opaque(_) => None,
        }
    }

    /// The paragraph after `id` in reading order, of those that show.
    pub(crate) fn next_para(&self, id: BlockId) -> Option<BlockId> {
        let step = |b: &BlockId| self.para_after(*b);
        std::iter::successors(step(&id), step).find(|b| !self.is_unseen(*b))
    }

    pub(crate) fn prev_para(&self, id: BlockId) -> Option<BlockId> {
        let step = |b: &BlockId| self.para_before(*b);
        std::iter::successors(step(&id), step).find(|b| !self.is_unseen(*b))
    }

    fn para_after(&self, id: BlockId) -> Option<BlockId> {
        let i = self.item_of(id)?;
        let item = self.items[i].id;
        if item != id {
            let order = self.table_paras(item);
            if let Some(k) = order.iter().position(|b| *b == id)
                && let Some(n) = order.get(k + 1)
            {
                return Some(*n);
            }
        }
        self.items[i + 1..]
            .iter()
            .find_map(|it| self.first_in_item(it.id))
    }

    fn para_before(&self, id: BlockId) -> Option<BlockId> {
        let i = self.item_of(id)?;
        let item = self.items[i].id;
        if item != id {
            let order = self.table_paras(item);
            if let Some(k) = order.iter().position(|b| *b == id)
                && k > 0
            {
                return Some(order[k - 1]);
            }
        }
        self.items[..i]
            .iter()
            .rev()
            .find_map(|it| self.last_in_item(it.id))
    }

    /// Sorts positions in reading order.
    pub(crate) fn key(&self, p: Pos) -> (usize, usize, usize) {
        let i = self.item_of(p.block).unwrap_or(0);
        let item = self.items.get(i).map(|it| it.id);
        let sub = if item == Some(p.block) {
            0
        } else {
            item.map_or(0, |t| {
                self.table_paras(t)
                    .iter()
                    .position(|b| *b == p.block)
                    .unwrap_or(0)
            })
        };
        (i, sub, p.offset)
    }

    /// The selection's start and end in reading order.
    pub(crate) fn ordered(&self) -> (Pos, Pos) {
        let (a, h) = (self.sel.anchor, self.sel.head);
        if let Some(corners) = self.cell_corners(a.block, h.block) {
            return corners;
        }
        if self.key(a) <= self.key(h) {
            (a, h)
        } else {
            (h, a)
        }
    }

    pub(crate) fn para_text(&self, id: BlockId) -> &str {
        self.doc.paragraph(id).map_or("", |p| p.text.text.as_str())
    }

    /// Paragraphs from `a`'s to `b`'s in reading order, both included.
    pub(crate) fn paras_between(&self, a: BlockId, b: BlockId) -> Vec<BlockId> {
        let (Some(i), Some(j)) = (self.item_of(a), self.item_of(b)) else {
            return vec![a];
        };
        let mut out: Vec<BlockId> = Vec::new();
        for item in self.items.get(i..=j).unwrap_or_default() {
            match self.doc.block(item.id) {
                Some(Block::Table(_)) => out.extend(self.table_paras(item.id)),
                Some(Block::Paragraph(_)) => out.push(item.id),
                _ => {}
            }
        }
        let start = out.iter().position(|x| *x == a).unwrap_or(0);
        let end = out.iter().rposition(|x| *x == b).unwrap_or(out.len());
        out.truncate(end + 1);
        out.drain(..start.min(out.len()));
        if out.is_empty() { vec![a] } else { out }
    }

    /// The part of every paragraph between two positions; for a selection
    /// of whole cells, the paragraphs in them.
    pub(crate) fn ranges_between(&self, a: Pos, b: Pos) -> Vec<(BlockId, Range<usize>)> {
        let len = |b: BlockId| self.para_text(b).len();
        if let Some(cells) = self.chosen_paras(a.block, b.block) {
            let paras = cells.into_iter().flatten();
            return paras.map(|b| (b, 0..len(b))).collect();
        }
        let paras = self.paras_between(a.block, b.block).into_iter();
        paras
            .map(|id| {
                let start = if id == a.block { a.offset } else { 0 };
                let end = if id == b.block { b.offset } else { len(id) };
                (id, start.min(end)..end)
            })
            .collect()
    }

    /// Every paragraph of the body that has a place.
    pub(crate) fn body_paras(&self) -> Vec<BlockId> {
        let items = self.body.as_ref().map_or(&self.items, |b| &b.items);
        items.iter().flat_map(|it| self.item_paras(it.id)).collect()
    }

    pub(crate) fn body_layout(&self, id: BlockId) -> Option<&ParaLayout> {
        let layouts = self.body.as_ref().map_or(&self.layouts, |b| &b.layouts);
        layouts.get(&id)
    }

    /// Plain text between two positions, paragraphs ending with `\n`.
    pub(crate) fn text_between(&self, a: Pos, b: Pos) -> String {
        let (a, b) = if self.key(a) <= self.key(b) {
            (a, b)
        } else {
            (b, a)
        };
        if a.block == b.block {
            return self.para_text(a.block)[a.offset..b.offset].to_string();
        }
        let paras = self.paras_between(a.block, b.block);
        let mut out = String::new();
        for (k, id) in paras.iter().enumerate() {
            let t = self.para_text(*id);
            let s = if k == 0 { a.offset } else { 0 };
            let e = if k + 1 == paras.len() {
                b.offset
            } else {
                t.len()
            };
            out.push_str(&t[s.min(e)..e]);
            if k + 1 < paras.len() {
                out.push('\n');
            }
        }
        out
    }

    /// The selected text; whole cells row by row, with tabs between them.
    pub(crate) fn selected_text(&self) -> String {
        let (a, b) = self.ordered();
        let Some(cells) = self.chosen_paras(a.block, b.block) else {
            return self.text_between(a, b);
        };
        let mut out = String::new();
        let mut row = None;
        for cell in &cells {
            let first = cell.first().and_then(|b| self.doc.parent(*b));
            let table = self.table_of(a.block).and_then(|t| self.doc.table(t));
            let at = match (first, table) {
                (Some(Container::Cell(c)), Some(t)) => t.locate(c).map(|x| x.0),
                _ => None,
            };
            if row.is_some() {
                out.push(if row == Some(at) { '\t' } else { '\n' });
            }
            row = Some(at);
            let text: Vec<&str> = cell.iter().map(|b| self.para_text(*b)).collect();
            out.push_str(&text.join(" "));
        }
        out
    }

    // ---- UTF-16 offsets for the input method ----

    fn para_len16(&self, id: BlockId) -> usize {
        self.para_text(id).encode_utf16().count()
    }

    pub(crate) fn to_utf16(&self, p: Pos) -> usize {
        let i = self.item_of(p.block).unwrap_or(0);
        let mut u = self.units.prefix(i) as usize;
        let item = self.items.get(i).map(|it| it.id);
        if item != Some(p.block)
            && let Some(t) = item
        {
            for b in self.table_paras(t) {
                if b == p.block {
                    break;
                }
                u += self.para_len16(b) + 1;
            }
        }
        let t = self.para_text(p.block);
        u + t[..p.offset.min(t.len())].encode_utf16().count()
    }

    /// Clamped to the document; inside a surrogate pair goes to the start of
    /// its character.
    pub(crate) fn pos_at_utf16(&self, u: usize) -> Pos {
        let total = self.units.total().max(1) as usize;
        let u = u.min(total - 1);
        let i = self.units.find(u as i64);
        let mut rem = u - self.units.prefix(i) as usize;
        let id = self.items[i].id;
        let paras = match self.doc.block(id) {
            Some(Block::Paragraph(_)) => vec![id],
            Some(Block::Table(_)) => self.table_paras(id),
            _ => Vec::new(),
        };
        for b in &paras {
            let n = self.para_len16(*b);
            if rem <= n {
                return Pos::new(*b, utf16_to_byte(self.para_text(*b), rem));
            }
            rem -= n + 1;
        }
        // An opaque block or an empty table: the next place after it.
        match self.items[i + 1..]
            .iter()
            .find_map(|it| self.first_in_item(it.id))
        {
            Some(b) => Pos::new(b, 0),
            None => {
                let last = self.items[..i]
                    .iter()
                    .rev()
                    .find_map(|it| self.last_in_item(it.id))
                    .or_else(|| self.first_para())
                    .unwrap_or(id);
                Pos::new(last, self.para_text(last).len())
            }
        }
    }

    // ---- Layout ----

    /// Lays out paragraph `id` at `width` if needed.
    pub(crate) fn ensure_para(
        &mut self,
        id: BlockId,
        width: f32,
        shown: (usize, usize),
        under: Option<&Under>,
    ) {
        self.with_shown_theme(|c| c.lay_out_para(id, width, shown, under));
    }

    fn lay_out_para(
        &mut self,
        id: BlockId,
        width: f32,
        shown: (usize, usize),
        under: Option<&Under>,
    ) {
        let below = under.and_then(|u| u.ink);
        let depth = match under {
            None => self.outline_depth(id),
            Some(_) => None,
        };
        let fits = |l: &ParaLayout| l.wrap_width == width || !super::equation::fills(&l.paints);
        let same = |l: &&mut ParaLayout| l.ink == below && l.depth == depth && fits(l);
        if let Some(l) = self.layouts.get_mut(&id).filter(same) {
            if l.wrap_width != width {
                let text = self.doc.paragraph(id).map_or("", |p| p.text.text.as_str());
                l.wrap(text, width);
            }
            return;
        }
        let Some(p) = self.doc.paragraph(id) else {
            return;
        };
        let note = match self.doc.story(id) {
            Some(Container::Note(n)) => Some(n),
            _ => None,
        };
        let format = self.markup.para_format(&p.format);
        let resolved = runs::resolve_para(&self.doc, format, under);
        let ink = match resolved.shading.as_ref().filter(|c| **c != Color::Auto) {
            Some(c) => ink_on(self.doc.color_rgb(c)),
            None => below.or_else(|| self.box_ink_of(id)),
        };
        let shown = &Shown {
            page: shown,
            numbers: self.numbers_in(id),
            notes: &self.note_labels,
            note,
            markup: &self.markup,
            ink,
        };
        let built = runs::build(
            &self.doc,
            &self.shaper,
            &mut self.fonts,
            p,
            width,
            shown,
            under,
        );
        let unseen = self.is_unseen(id);
        let label = self.labels.get(&id).cloned().filter(|_| !unseen);
        let label = label.map(|l| {
            signs::sign_label(&self.doc, &self.shaper, &mut self.fonts, &resolved).unwrap_or(l)
        });
        let mark = if label.is_some() {
            runs::label_style(&self.doc, &self.shaper, &mut self.fonts, p, &resolved, ink)
        } else {
            built.mark.clone()
        };
        let mut geometry = Geometry::of(&resolved);
        geometry.narrows = self.doc.word_version() >= 15;
        if let Some(depth) = depth {
            geometry.stand_at(Self::outline_left(depth));
        }
        let level = resolved.list_level.unwrap_or(0);
        let level = resolved.list.and_then(|n| self.doc.list_level(n, level));
        if let Some(level) = level.filter(|_| label.is_some()) {
            geometry.label = LabelPlace {
                align: level.align.clone(),
                end: level.end,
                lifts: true,
            };
        }
        let mut layout = ParaLayout::new(
            &self.shaper,
            &p.text.text,
            &built.runs,
            built.paints,
            mark,
            label,
            geometry,
            width,
        );
        self.divide_words(
            &mut layout,
            id,
            &built.runs,
            resolved.no_hyphens == Some(true),
        );
        if layout.label.is_some() {
            // The mark keeps its own extents for empty lines.
            let _ = built.mark;
        }
        self.shaped += 1;
        layout.flowed_at = None;
        layout.ink = below;
        layout.depth = depth;
        if unseen {
            layout.hide();
        }
        self.layouts.insert(id, layout);
    }

    /// Lays out and places item `i` at its current position if needed.
    pub(crate) fn ensure_item(&mut self, i: usize) {
        if self.is_folded(self.items[i].id) {
            return;
        }
        if self.columned && self.story == Container::Body {
            self.balance_before(i);
        }
        let y = self.item_top(i);
        let before = i.checked_sub(1).map(|i| &self.items[i]);
        let foot = before.map_or(Default::default(), |b| b.foot);
        let ties = self.ties(i);
        if self.items[i].placed == Some((y, self.sheets_rev, foot, ties)) && self.same_objects(i, y)
        {
            self.count_missing(i);
            return;
        }
        self.place_item(i, y, foot);
        self.count_missing(i);
        // Page fields may change without the item moving.
        if self.items[i].shown.is_none() {
            // It may only now have been laid out.
            let ties = self.ties(i);
            self.items[i].placed = Some((y, self.sheets_rev, foot, ties));
        }
        self.settle_objects(i);
    }

    fn place_item(&mut self, i: usize, y: f64, foot: Foot) {
        let part = self.part_index(i);
        let sheet = self.parts[part].sheet;
        let mut pages = sheet.pages;
        if foot != Foot::default() {
            pages.foot = foot;
        }
        let id = self.items[i].id;
        let shown = self.shown.unwrap_or_else(|| {
            (
                pages.number(pages.page_of(pages.fit(y, 1.0))),
                self.pages_total(),
            )
        });
        if self.items[i].shown.is_some_and(|s| s != shown) {
            self.items[i].geom = None;
            self.items[i].flowed_at = None;
            for b in self.item_paras(id) {
                if self.has_page_field(b) {
                    self.layouts.remove(&b);
                }
            }
        }
        if self.items[i].geom.is_none() {
            let fields = self.item_paras(id).iter().any(|b| self.has_page_field(*b));
            self.items[i].shown = fields.then_some(shown);
        } else if self.items[i].edited.iter().any(|b| self.has_page_field(*b)) {
            self.items[i].shown = Some(shown);
        }
        let height = match self.doc.block(id) {
            Some(Block::Paragraph(_)) => {
                self.ensure_para(id, sheet.column, shown, None);
                self.items[i].geom = Some(Geom::Para);
                let width = self.width_at(part, y);
                let feet = self.feet(id, width);
                let ties = self.ties(i);
                let l = self.layouts.get_mut(&id).expect("laid out above");
                l.set_ties(ties);
                self.items[i].after = l.after;
                if self.beside_objects(i)
                    || self.layouts.get(&id).is_some_and(|l| l.around)
                    || self.parts[part].uneven()
                {
                    match self.flow_beside(i, y, &pages, feet) {
                        Some(height) => height,
                        None => return,
                    }
                } else {
                    let l = self.layouts.get_mut(&id).expect("laid out above");
                    if l.flowed_at == Some((y, pages)) && l.feet == feet {
                        return;
                    }
                    l.feet = feet;
                    let height = l.flow(y, &pages);
                    self.items[i].foot = l.foot;
                    height
                }
            }
            Some(Block::Table(_)) => {
                let edited = std::mem::take(&mut self.items[i].edited);
                let width = self.width_at(part, y);
                if self.items[i].geom.is_none()
                    || self.items[i].width != width
                    || !self.layout_rows_of(i, &edited, shown)
                {
                    self.layout_table(i, width, shown);
                }
                let feet = self.row_feet(i, width);
                let same = |g: &TableGeom| g.feet == feet;
                if self.items[i].flowed_at == Some((y, pages))
                    && self.same_objects(i, y)
                    && matches!(&self.items[i].geom, Some(Geom::Table(g)) if same(g))
                {
                    return;
                }
                // Rows broken for another place are whole again first.
                let split = match &self.items[i].geom {
                    Some(Geom::Table(g)) => {
                        (0..g.rows.len()).filter(|r| g.rows[*r].split).collect()
                    }
                    _ => Vec::new(),
                };
                if !self.layout_rows(i, split, shown) {
                    self.layout_table(i, width, shown);
                }
                if let Some(Geom::Table(g)) = &mut self.items[i].geom {
                    g.feet = feet;
                }
                match self.beside_objects(i) {
                    true => self.flow_table_beside(i, y, pages),
                    false => self.flow_table(i, y, pages),
                }
            }
            _ => {
                if self.items[i].geom.is_none() {
                    let label = match self.doc.block(id) {
                        Some(Block::Opaque(o)) => runs::opaque_label(&o.kind, &o.text),
                        _ => String::new(),
                    };
                    let shaped = self.shaper.shape_runs(
                        &label,
                        &[StyledRun {
                            len: label.len(),
                            style: RunStyle::new(12.0),
                        }],
                    );
                    self.items[i].geom = Some(Geom::Opaque {
                        label: shaped,
                        top: 0.0,
                    });
                }
                if self.items[i].flowed_at == Some((y, pages)) {
                    return;
                }
                let top = pages.fit(y + 4.0, OPAQUE_HEIGHT as f64);
                if let Some(Geom::Opaque { top: t, .. }) = &mut self.items[i].geom {
                    *t = (top - y) as f32;
                }
                self.items[i].flowed_at = Some((y, pages));
                self.items[i].foot = pages.foot;
                (top - y) as f32 + OPAQUE_HEIGHT + 4.0
            }
        };
        self.heights.set(i, height as f64);
        if self.story == Container::Body {
            self.items[i].lines = None;
        }
        if part + 1 < self.parts.len() && !self.balancing {
            self.place_parts(part + 1, false);
        }
    }

    pub(crate) fn item_paras(&self, id: BlockId) -> Vec<BlockId> {
        match self.doc.block(id) {
            Some(Block::Table(_)) => self.table_paras(id),
            _ => vec![id],
        }
    }

    /// How page numbers are written in paragraph `id`.
    fn numbers_in(&self, id: BlockId) -> PageNumbers {
        if !self.has_page_field(id) {
            return PageNumbers::Decimal;
        }
        let section = self.doc.section_of(id);
        let page = section.and_then(|s| self.doc.section_page(s));
        page.map_or(self.numbers_as, |p| p.number_format)
    }

    pub(crate) fn has_page_field(&self, id: BlockId) -> bool {
        self.doc
            .paragraph(id)
            .is_some_and(|p| p.text.objects.iter().any(|o| o.page_field().is_some()))
    }

    /// Lays out the item holding `id` and returns the paragraph's top left,
    /// absolute, with x from the page's left edge.
    pub(crate) fn origin(&mut self, id: BlockId) -> (f32, f64) {
        let Some(i) = self.item_of(id) else {
            return (self.sheet(0).left, self.base());
        };
        self.ensure_item(i);
        let left = self.sheet(i).left;
        let top = self.item_top(i);
        if self.items[i].id == id {
            return (left + self.cap_shift(id), top);
        }
        match &self.items[i].geom {
            Some(Geom::Table(g)) => {
                let (x, y) = g.place(id);
                (left + x, top + y as f64)
            }
            _ => (left, top),
        }
    }

    /// The layout of paragraph `id`, laid out and placed.
    pub(crate) fn layout(&mut self, id: BlockId) -> Option<&ParaLayout> {
        self.origin(id);
        self.layouts.get(&id)
    }

    /// Absolute caret box: x from the page's left, top, height.
    pub(crate) fn caret(&mut self, p: Pos, upstream: bool) -> (f32, f64, f32) {
        let (x, y, h) = self.flow_caret(p, upstream);
        let (dx, y) = self.to_page(y);
        (x + dx, y, h)
    }

    /// The same where the flow is, without columns.
    pub(crate) fn flow_caret(&mut self, p: Pos, upstream: bool) -> (f32, f64, f32) {
        let (ox, oy) = self.origin(p.block);
        let text = self.para_text(p.block).to_string();
        let Some(l) = self.layouts.get(&p.block) else {
            return (ox, oy, 16.0);
        };
        let k = l.line_index(p.offset, upstream);
        let line = &l.lines[k];
        (
            ox + l.line_x(&text, k, p.offset),
            oy + line.top as f64,
            line.height,
        )
    }

    /// The place nearest to absolute point (x from the page's left, y).
    pub(crate) fn hit(&mut self, x: f32, y: f64) -> (Pos, bool) {
        let (x, y) = self.to_text(x, y);
        let rel = y - self.base();
        let i = if rel <= 0.0 {
            0
        } else {
            self.heights.find(rel)
        };
        self.ensure_item(i);
        let top = self.item_top(i);
        let left = self.sheet(i).left;
        if let Some(cap) = self.cap_under(x, y, i) {
            let (left, top) = self.origin(cap);
            return self.hit_para(cap, x - left, (y - top) as f32);
        }
        let id = self.items[i].id;
        match self.doc.block(id) {
            Some(Block::Paragraph(_)) => self.hit_para(id, x - left, (y - top) as f32),
            Some(Block::Table(_)) => match self.table_hit(i, x - left, (y - top) as f32) {
                Some((b, x, y)) => self.hit_para(b, x, y),
                None => self.hit_beside(i),
            },
            _ => self.hit_beside(i),
        }
    }

    fn hit_beside(&mut self, i: usize) -> (Pos, bool) {
        let next = self.items[i + 1..]
            .iter()
            .find_map(|it| self.first_in_item(it.id));
        match next {
            Some(b) => (Pos::new(b, 0), false),
            None => {
                let prev = self.items[..i]
                    .iter()
                    .rev()
                    .find_map(|it| self.last_in_item(it.id));
                match prev {
                    Some(b) => (Pos::new(b, self.para_text(b).len()), false),
                    None => (self.valid(Pos::new(self.items[i].id, 0)), false),
                }
            }
        }
    }

    /// Hit in paragraph `id` at x from its column's left, y from its top.
    fn hit_para(&mut self, id: BlockId, x: f32, y: f32) -> (Pos, bool) {
        let text = self.para_text(id).to_string();
        let Some(l) = self.layout(id) else {
            return (self.valid(Pos::new(id, 0)), false);
        };
        let k = l.line_at(x, y);
        let (off, up) = l.hit(&text, k, x);
        (Pos::new(id, off), up)
    }

    // ---- Scrolling ----

    pub(crate) fn scroll_y(&self) -> f64 {
        self.body_heights().prefix(self.scroll_item) + self.scroll_off
    }

    /// Absolute y of the viewport's top.
    pub(crate) fn view_top(&self) -> f64 {
        let top = self.body_base() + self.scroll_y();
        match self.columned {
            true => self.body_on_page(top),
            false => top,
        }
    }

    pub(crate) fn content_height(&self) -> f64 {
        let last = self.pages_total() - 1;
        let pages = self.body_parts()[0].sheet.pages;
        if !pages.height.is_finite() {
            return self.body_base() + self.body_heights().total() + self.tail + pages.bottom;
        }
        self.page_top(last) + self.page_sheet(last).pages.stride()
    }

    fn max_scroll_y(&self) -> f64 {
        (self.content_height() - self.base() - self.view_height as f64).max(-self.base())
    }

    pub(crate) fn scroll_by(&mut self, dy: f64) {
        self.in_body(|c| c.scroll_body(dy));
        self.place_editing();
    }

    fn scroll_body(&mut self, dy: f64) {
        if !dy.is_finite() {
            return;
        }
        if self.columned {
            return self.scroll_columns(dy);
        }
        let vh = self.view_height as f64;
        if dy.abs() > (4.0 * vh).max(2000.0) {
            // A long jump: go by the estimates instead of laying out every
            // item passed over.
            let y = (self.scroll_y() + dy).clamp(-self.base(), self.max_scroll_y());
            self.set_scroll_y(y);
        } else if dy < 0.0 {
            self.scroll_up(-dy);
        } else {
            self.scroll_off += dy;
        }
        self.settle_body();
    }

    pub(crate) fn set_scroll_y(&mut self, y: f64) {
        if y < 0.0 {
            self.scroll_item = 0;
            self.scroll_off = y;
        } else {
            self.scroll_item = self.heights.find(y);
            self.scroll_off = (y - self.heights.prefix(self.scroll_item)).max(0.0);
        }
    }

    fn scroll_up(&mut self, d: f64) {
        self.scroll_off -= d;
        while self.scroll_off < 0.0 && self.scroll_item > 0 {
            self.scroll_item -= 1;
            self.ensure_item(self.scroll_item);
            self.scroll_off += self.heights.get(self.scroll_item);
        }
        self.scroll_off = self.scroll_off.max(if self.scroll_item == 0 {
            -self.base()
        } else {
            0.0
        });
    }

    /// Lay out what is visible, move the anchor to the item it points into,
    /// and scroll back if there is empty space below the end.
    pub(crate) fn settle(&mut self) {
        self.sync();
        self.in_body(|c| {
            if !c.columned {
                c.settle_page();
            }
            c.settle_floats();
            c.settle_body();
            c.settle_lines();
            if c.columned {
                c.settle_columns();
            }
        });
        self.place_endnotes(false);
        self.place_editing();
    }

    /// Item `i`, or the next one that is not folded away.
    pub(crate) fn shown_from(&self, i: usize) -> usize {
        match self.items.get(i) {
            Some(item) if self.is_folded(item.id) => {
                let next = self.heights.find(self.heights.prefix(i));
                // The last one is folded away, too.
                if self.is_folded(self.items[next].id) {
                    return self.items.len();
                }
                next.max(i)
            }
            _ => i,
        }
    }

    fn settle_body(&mut self) {
        let n = self.items.len();
        if self.scroll_item >= n {
            self.scroll_item = n - 1;
            self.scroll_off = 0.0;
        }
        if self.scroll_off.is_nan() {
            self.scroll_off = 0.0;
        }
        if self.scroll_off < 0.0 && self.scroll_item > 0 {
            self.scroll_up(0.0);
        }
        loop {
            self.ensure_item(self.scroll_item);
            let h = self.heights.get(self.scroll_item);
            if self.scroll_off >= h && self.scroll_item + 1 < n {
                let next = self.shown_from(self.scroll_item + 1);
                if next >= n {
                    break;
                }
                self.scroll_off -= h;
                self.scroll_item = next;
            } else {
                break;
            }
        }
        if self.columned {
            return;
        }
        let vh = self.view_height as f64;
        let mut y = -self.scroll_off;
        let mut k = self.scroll_item;
        while k < n && y < vh {
            self.ensure_item(k);
            y += self.heights.get(k);
            k = self.shown_from(k + 1);
        }
        let max = self.max_scroll_y();
        if self.scroll_y() > max + 0.5 {
            let over = self.scroll_y() - max;
            self.scroll_up(over);
        }
    }

    /// Scroll as little as possible to show the caret's line. The scroll
    /// position is set from the caret's own block, laying out what is above
    /// it, so estimates there cannot push the caret out of view again.
    pub(crate) fn reveal(&mut self) {
        self.sync();
        self.unfold_for(self.sel.head.block);
        self.settle();
        if self.reveal_object() {
            return;
        }
        if self.columned {
            return self.reveal_in_columns();
        }
        let (_, top, h) = self.caret(self.sel.head, self.upstream);
        let vh = self.view_height as f64;
        let view = self.view_top();
        let h = h as f64;
        if top >= view && top + h <= view + vh {
            return;
        }
        if self.body.is_some() {
            // Pages laid out on the way there move the caret's page.
            for _ in 0..8 {
                let (_, top, h) = self.caret(self.sel.head, self.upstream);
                let (view, h) = (self.view_top(), h as f64);
                if top >= view && top + h <= view + vh {
                    return;
                }
                self.scroll_by(if top < view {
                    top - 4.0 - view
                } else {
                    top + h + 4.0 - view - vh
                });
                self.settle();
            }
            return;
        }
        let i = self.item_of(self.sel.head.block).unwrap_or(0);
        let rel = top - self.item_top(i);
        if top < view {
            if i == 0 && rel <= 60.0 && self.base() + rel + h <= vh {
                // Near the start: show the space above the first line too.
                self.scroll_item = 0;
                self.scroll_off = -self.base();
            } else {
                self.scroll_item = i;
                self.scroll_off = rel - 4.0;
                if self.scroll_off < 0.0 {
                    let up = -self.scroll_off;
                    self.scroll_off = 0.0;
                    self.scroll_up(up);
                }
            }
        } else {
            let off = rel + h + 4.0 - vh;
            self.scroll_item = i;
            self.scroll_off = off.max(0.0);
            if off < 0.0 {
                self.scroll_up(-off);
            }
        }
        self.settle();
    }
}

/// The block a text, paragraph or table operation changes.
fn op_block(op: &DocOp) -> Option<BlockId> {
    match op {
        DocOp::InsertText { at, .. }
        | DocOp::DeleteText { at, .. }
        | DocOp::FormatText { at, .. }
        | DocOp::SetSpans { at, .. }
        | DocOp::Split { at, .. } => Some(at.block),
        DocOp::FormatParagraph { block, .. } | DocOp::SetParaFormat { block, .. } => Some(*block),
        DocOp::Join { first } | DocOp::MoveBlocks { first, .. } => Some(*first),
        DocOp::InsertRow { table, .. }
        | DocOp::DeleteRow { table, .. }
        | DocOp::InsertColumn { table, .. }
        | DocOp::DeleteColumn { table, .. }
        | DocOp::SetColumnWidths { table, .. } => Some(*table),
        _ => None,
    }
}

/// Every block id in a fragment-carrying operation.
fn block_ids(op: &DocOp) -> Vec<BlockId> {
    match op {
        DocOp::InsertBlocks { blocks, .. } => blocks.blocks.iter().map(|(id, _)| *id).collect(),
        DocOp::MoveBlocks { first, .. } => vec![*first],
        _ => Vec::new(),
    }
}

/// Byte offset of a UTF-16 offset in `text`, clamped, floored to a char.
pub(crate) fn utf16_to_byte(text: &str, u: usize) -> usize {
    let mut acc = 0;
    for (b, ch) in text.char_indices() {
        acc += ch.len_utf16();
        if acc > u {
            return b;
        }
    }
    text.len()
}

impl<S: Shaper> Document for Core<S> {
    type Op = EdOp;
    type Error = DocError;

    fn apply(&mut self, op: &EdOp) -> Result<EdOp, DocError> {
        match op {
            EdOp::Select(s) => {
                self.sync();
                let old = self.sel;
                self.go_to_story_of(s.head.block);
                self.sel = Selection {
                    anchor: self.valid(s.anchor),
                    head: self.valid(s.head),
                };
                self.upstream = false;
                self.goal_x = None;
                Ok(EdOp::Select(old))
            }
            EdOp::Doc(d) => {
                let inverse = self.doc.apply(d)?;
                self.equation.note(d);
                self.after_op(d, &inverse);
                if let Some(log) = &mut self.log {
                    log.push(DocOp::clone(d));
                }
                Ok(EdOp::Doc(Box::new(inverse)))
            }
        }
    }
}

/// Words and UTF-16 length, with its end, of a paragraph.
fn size_of(p: &ed_model::doc::Paragraph) -> (usize, usize) {
    let text = &p.text.text;
    (count_words(text), text.encode_utf16().count() + 1)
}
