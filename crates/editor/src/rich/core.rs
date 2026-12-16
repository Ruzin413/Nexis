//! The document with its layout: which blocks are where, and what changed.

use std::collections::HashMap;
use std::ops::Range;

use ed_model::doc::{Block, BlockId, CharFormat, Container, Doc, DocError, Paragraph, Pos};
use ed_model::doc_ops::DocOp;
use ed_model::history::Document;
use ed_text::{RunStyle, ShapedText, Shaper, StyledRun};

use super::para::{Geometry, Pages, ParaLayout};
use super::runs::{self, FontCache, twips};
use super::{EdOp, Selection};
use crate::fenwick::Fenwick;

/// Grey space above each page and below the last.
pub(crate) const PAGE_GAP: f32 = 20.0;
/// Space between a table cell's edge and its text.
pub(crate) const CELL_PAD_X: f32 = 7.2;
pub(crate) const CELL_PAD_Y: f32 = 1.0;
/// Height of an opaque block's box.
pub(crate) const OPAQUE_HEIGHT: f32 = 26.0;

#[derive(Clone, Debug)]
pub(crate) struct CellGeom {
    pub x: f32,
    pub w: f32,
    /// Paragraphs and their tops, from the row's top.
    pub paras: Vec<(BlockId, f32)>,
    /// Blocks shown as boxes (nested tables, opaque blocks): top, height.
    pub boxes: Vec<(f32, f32, String)>,
}

#[derive(Clone, Debug)]
pub(crate) struct RowGeom {
    /// From the item's top, after placing on pages.
    pub top: f32,
    pub height: f32,
    pub cells: Vec<CellGeom>,
}

#[derive(Clone, Debug)]
pub(crate) enum Geom {
    /// Laid out in [`Core::layouts`].
    Para,
    Table {
        rows: Vec<RowGeom>,
        /// Paragraph positions from the item's top and the column's left.
        places: HashMap<BlockId, (f32, f32)>,
    },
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
    /// Where tables and opaque blocks were last placed.
    pub flowed_at: Option<(f64, Pages)>,
}

pub struct Core<S: Shaper> {
    pub(crate) shaper: S,
    pub(crate) doc: Doc,
    pub(crate) items: Vec<Item>,
    /// Every block that has a place: body blocks and table cell paragraphs,
    /// to the index of the item they are in.
    pub(crate) owner: HashMap<BlockId, usize>,
    pub(crate) layouts: HashMap<BlockId, ParaLayout>,
    pub(crate) units: Fenwick<i64>,
    pub(crate) heights: Fenwick<f64>,
    pub(crate) sel: Selection,
    pub(crate) upstream: bool,
    pub(crate) goal_x: Option<f32>,
    pub(crate) composition: Option<(BlockId, Range<usize>)>,
    /// Formatting for the next typed text, set by a formatting command with
    /// nothing selected. Any movement drops it.
    pub(crate) pending: Option<CharFormat>,
    pub(crate) pages: Pages,
    pub(crate) page_width: f32,
    pub(crate) margin_left: f32,
    pub(crate) column: f32,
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
}

fn count_words(text: &str) -> usize {
    text.split(|c: char| c.is_whitespace() || c == ed_model::doc::OBJECT)
        .filter(|w| !w.is_empty())
        .count()
}

impl<S: Shaper> Core<S> {
    pub fn new(shaper: S, doc: Doc) -> Self {
        let blank = Doc::new();
        let first = Pos::new(blank.body()[0], 0);
        let mut core = Core {
            shaper,
            doc: blank,
            items: Vec::new(),
            owner: HashMap::new(),
            layouts: HashMap::new(),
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
            pages: Pages::ENDLESS,
            page_width: 0.0,
            margin_left: 0.0,
            column: 0.0,
            view_height: 600.0,
            scroll_item: 0,
            scroll_off: 0.0,
            words: 0,
            labels: HashMap::new(),
            fonts: FontCache::default(),
            show_cursor: true,
            shaped: 0,
        };
        core.load(doc);
        core
    }

    /// Shows `doc` from its start, forgetting the one shown before.
    pub(crate) fn load(&mut self, mut doc: Doc) {
        if !doc.body().iter().any(|b| doc.paragraph(*b).is_some()) {
            let _ = doc.append(Container::Body, Block::Paragraph(Paragraph::default()));
        }
        self.doc = doc;
        self.items.clear();
        self.owner.clear();
        self.layouts.clear();
        self.heights = Fenwick::default();
        self.units = Fenwick::default();
        self.fonts.clear();
        self.composition = None;
        self.pending = None;
        self.goal_x = None;
        self.upstream = false;
        self.pages = Pages::ENDLESS;
        self.column = 0.0;
        self.set_page();
        self.rebuild_items();
        self.labels = self.compute_labels();
        let first = self.first_para().unwrap_or(self.doc.body()[0]);
        self.sel = Selection {
            anchor: Pos::new(first, 0),
            head: Pos::new(first, 0),
        };
        self.scroll_item = 0;
        self.scroll_off = -self.base();
    }

    /// Reads the page size and margins from the document.
    pub(crate) fn set_page(&mut self) {
        let p = &self.doc.page;
        let (w, h) = (twips(p.width), twips(p.height));
        let pages = Pages {
            gap: PAGE_GAP as f64,
            height: h.max(48.0) as f64,
            top: twips(p.top.abs()).min(h / 3.0) as f64,
            bottom: twips(p.bottom.abs()).min(h / 3.0) as f64,
        };
        let left = twips(p.left + p.gutter).min(w / 3.0);
        let right = twips(p.right).min(w / 3.0);
        let column = (w - left - right).max(48.0);
        if pages != self.pages || column != self.column || left != self.margin_left {
            self.pages = pages;
            self.page_width = w.max(96.0);
            self.margin_left = left;
            self.column = column;
            for item in &mut self.items {
                item.geom = None;
                item.flowed_at = None;
            }
            for l in self.layouts.values_mut() {
                l.flowed_at = None;
            }
        }
    }

    /// Absolute y of the first item's top.
    pub(crate) fn base(&self) -> f64 {
        self.pages.text_top(0)
    }

    pub(crate) fn item_top(&self, i: usize) -> f64 {
        self.base() + self.heights.prefix(i)
    }

    // ---- Items ----

    fn new_item(&self, id: BlockId) -> Item {
        let (words, len16) = self.measure(id);
        Item {
            id,
            words,
            len16,
            geom: None,
            flowed_at: None,
        }
    }

    /// Words and UTF-16 length (each paragraph + 1) of a body block.
    fn measure(&self, id: BlockId) -> (usize, usize) {
        match self.doc.block(id) {
            Some(Block::Paragraph(p)) => (
                count_words(&p.text.text),
                p.text.text.encode_utf16().count() + 1,
            ),
            Some(Block::Table(_)) => {
                let mut words = 0;
                let mut len = 0;
                for b in self.table_paras(id) {
                    if let Some(p) = self.doc.paragraph(b) {
                        words += count_words(&p.text.text);
                        len += p.text.text.encode_utf16().count() + 1;
                    }
                }
                (words, len.max(1))
            }
            _ => (0, 1),
        }
    }

    /// The paragraphs of a table, in reading order. Paragraphs of tables
    /// nested in it are not included.
    pub(crate) fn table_paras(&self, table: BlockId) -> Vec<BlockId> {
        let Some(t) = self.doc.table(table) else {
            return Vec::new();
        };
        t.rows
            .iter()
            .flat_map(|r| &r.cells)
            .flat_map(|c| &c.blocks)
            .copied()
            .filter(|b| self.doc.paragraph(*b).is_some())
            .collect()
    }

    fn estimate(&self, id: BlockId) -> f64 {
        let line = 20.0;
        match self.doc.block(id) {
            Some(Block::Paragraph(p)) => {
                if let Some(l) = self.layouts.get(&id) {
                    return l.plain_height() as f64;
                }
                let w = p.text.text.chars().count() as f32 * 7.0;
                (w / self.column).ceil().max(1.0) as f64 * line + 10.0
            }
            Some(Block::Table(t)) => t.rows.len().max(1) as f64 * (line + 4.0),
            _ => OPAQUE_HEIGHT as f64,
        }
    }

    /// Makes the items follow the body again, keeping what is known of
    /// blocks still there.
    pub(crate) fn rebuild_items(&mut self) {
        let mut old: HashMap<BlockId, (Item, f64)> = HashMap::new();
        let heights = self.heights.vals().to_vec();
        for (k, item) in std::mem::take(&mut self.items).into_iter().enumerate() {
            let h = heights.get(k).copied().unwrap_or(20.0);
            old.insert(item.id, (item, h));
        }
        let body: Vec<BlockId> = self.doc.body().to_vec();
        let mut items = Vec::with_capacity(body.len());
        let mut hs = Vec::with_capacity(body.len());
        for id in body {
            match old.remove(&id) {
                Some((item, h)) => {
                    items.push(item);
                    hs.push(h);
                }
                None => {
                    hs.push(self.estimate(id));
                    items.push(self.new_item(id));
                }
            }
        }
        for (id, _) in old {
            self.layouts.remove(&id);
        }
        self.items = items;
        self.owner.clear();
        for (i, item) in self.items.iter().enumerate() {
            self.owner.insert(item.id, i);
            if self.doc.table(item.id).is_some() {
                for b in self.table_paras(item.id) {
                    self.owner.insert(b, i);
                }
            }
        }
        self.units = Fenwick::new(self.items.iter().map(|it| it.len16 as i64).collect());
        self.heights = Fenwick::new(hs);
        self.words = self.items.iter().map(|it| it.words).sum();
        self.layouts.retain(|id, _| self.owner.contains_key(id));
    }

    /// The content of the item holding `block` changed.
    pub(crate) fn touch(&mut self, block: BlockId) {
        self.layouts.remove(&block);
        let Some(&i) = self.owner.get(&block) else {
            return;
        };
        let id = self.items[i].id;
        let (words, len16) = self.measure(id);
        let item = &mut self.items[i];
        self.words = self.words - item.words + words;
        item.words = words;
        item.len16 = len16;
        item.geom = None;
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
        self.fonts.clear();
        for item in &mut self.items {
            item.geom = None;
            item.flowed_at = None;
        }
        self.labels = self.compute_labels();
    }

    /// Updates the layout after `op` was applied; `inverse` is its undo.
    fn after_op(&mut self, op: &DocOp, inverse: &DocOp) {
        match op {
            DocOp::InsertText { at, text } => {
                self.touch(at.block);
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
                self.touch(at.block);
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
            DocOp::FormatText { at, .. } | DocOp::SetSpans { at, .. } => self.touch(at.block),
            DocOp::FormatParagraph { block, .. } | DocOp::SetParaFormat { block, .. } => {
                self.touch(*block);
                self.refresh_labels();
            }
            DocOp::Split { at, new_id, .. } => {
                self.touch(at.block);
                self.structure_changed();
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
                self.layouts.remove(&second);
                let f = *first;
                self.map_positions(|p| {
                    if p.block == second {
                        Pos::new(f, p.offset + len)
                    } else {
                        p
                    }
                });
                self.structure_changed();
            }
            DocOp::InsertBlocks { parent, .. } => {
                if let Container::Cell(c) = parent
                    && let Some(t) = self.doc.cell_table(*c)
                {
                    self.touch_table(t);
                }
                self.structure_changed();
            }
            DocOp::DeleteBlocks { .. } | DocOp::MoveBlocks { .. } => {
                for b in block_ids(inverse) {
                    if let Some(&i) = self.owner.get(&b) {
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
                self.structure_changed();
            }
            DocOp::InsertRow { table, .. }
            | DocOp::DeleteRow { table, .. }
            | DocOp::InsertColumn { table, .. }
            | DocOp::DeleteColumn { table, .. }
            | DocOp::SetColumnWidths { table, .. } => {
                self.touch_table(*table);
                self.structure_changed();
            }
            DocOp::SetStyle { .. }
            | DocOp::SetDefaults(_)
            | DocOp::SetAbstractNum { .. }
            | DocOp::SetNum { .. } => self.touch_all(),
            DocOp::SetPage(_) => self.set_page(),
            DocOp::SetMedia { .. } => {}
        }
        self.repair_positions();
    }

    fn touch_table(&mut self, table: BlockId) {
        for b in self.table_paras(table) {
            self.layouts.remove(&b);
        }
        self.touch(table);
    }

    /// Blocks came or went: items, owners and list labels follow.
    fn structure_changed(&mut self) {
        self.rebuild_items();
        for item in 0..self.items.len() {
            if self.items[item].geom.is_none() {
                continue;
            }
            if matches!(self.items[item].geom, Some(Geom::Table { .. })) {
                // A cell's paragraphs may have changed without a touch.
                let id = self.items[item].id;
                let (words, len16) = self.measure(id);
                if words != self.items[item].words || len16 != self.items[item].len16 {
                    self.touch(id);
                }
            }
        }
        self.refresh_labels();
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
            && self.owner.contains_key(&p.block)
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

    /// The paragraph after `id` in reading order.
    pub(crate) fn next_para(&self, id: BlockId) -> Option<BlockId> {
        let i = *self.owner.get(&id)?;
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

    pub(crate) fn prev_para(&self, id: BlockId) -> Option<BlockId> {
        let i = *self.owner.get(&id)?;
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
        let i = self.owner.get(&p.block).copied().unwrap_or(0);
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
        let mut out = vec![a];
        let mut cur = a;
        while cur != b {
            match self.next_para(cur) {
                Some(n) => {
                    out.push(n);
                    cur = n;
                }
                None => break,
            }
        }
        out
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

    // ---- UTF-16 offsets for the input method ----

    fn para_len16(&self, id: BlockId) -> usize {
        self.para_text(id).encode_utf16().count()
    }

    pub(crate) fn to_utf16(&self, p: Pos) -> usize {
        let i = self.owner.get(&p.block).copied().unwrap_or(0);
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
    pub(crate) fn ensure_para(&mut self, id: BlockId, width: f32) {
        if let Some(l) = self.layouts.get_mut(&id) {
            if l.wrap_width != width {
                let text = self.doc.paragraph(id).map_or("", |p| p.text.text.as_str());
                l.wrap(text, width);
            }
            return;
        }
        let Some(p) = self.doc.paragraph(id) else {
            return;
        };
        let built = runs::build(&self.doc, &self.shaper, &mut self.fonts, p, width);
        let resolved = self.doc.resolve_para(&p.format);
        let label = self.labels.get(&id).cloned();
        let mark = if label.is_some() {
            runs::label_style(&self.doc, &self.shaper, &mut self.fonts, p, &resolved)
        } else {
            built.mark.clone()
        };
        let mut layout = ParaLayout::new(
            &self.shaper,
            &p.text.text,
            &built.runs,
            built.paints,
            mark,
            label,
            Geometry::of(&resolved),
            width,
        );
        if layout.label.is_some() {
            // The mark keeps its own extents for empty lines.
            let _ = built.mark;
        }
        self.shaped += 1;
        layout.flowed_at = None;
        self.layouts.insert(id, layout);
    }

    /// Lays out and places item `i` at its current position if needed.
    pub(crate) fn ensure_item(&mut self, i: usize) {
        let y = self.item_top(i);
        let pages = self.pages;
        let id = self.items[i].id;
        let height = match self.doc.block(id) {
            Some(Block::Paragraph(_)) => {
                self.ensure_para(id, self.column);
                self.items[i].geom = Some(Geom::Para);
                let l = self.layouts.get_mut(&id).expect("laid out above");
                if l.flowed_at == Some((y, pages)) {
                    return;
                }
                l.flow(y, &pages)
            }
            Some(Block::Table(_)) => {
                if self.items[i].geom.is_none() {
                    self.layout_table(i);
                }
                if self.items[i].flowed_at == Some((y, pages)) {
                    return;
                }
                self.flow_table(i, y)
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
                (top - y) as f32 + OPAQUE_HEIGHT + 4.0
            }
        };
        self.heights.set(i, height as f64);
    }

    fn layout_table(&mut self, i: usize) {
        let id = self.items[i].id;
        let Some(t) = self.doc.table(id).cloned() else {
            return;
        };
        let width = self.column;
        let cols = t
            .rows
            .iter()
            .map(|r| {
                r.cells
                    .iter()
                    .map(|c| c.span.max(1) as usize)
                    .sum::<usize>()
            })
            .max()
            .unwrap_or(1)
            .max(t.grid.len())
            .max(1);
        let mut grid: Vec<f32> = (0..cols)
            .map(|k| t.grid.get(k).map_or(0.0, |w| twips(*w).max(0.0)))
            .collect();
        let sum: f32 = grid.iter().sum();
        if sum <= 1.0 || grid.iter().any(|w| *w <= 0.0) {
            grid = vec![width / cols as f32; cols];
        } else if sum > width {
            for w in &mut grid {
                *w *= width / sum;
            }
        }
        let mut rows = Vec::with_capacity(t.rows.len());
        let mut places = HashMap::new();
        for row in &t.rows {
            let mut x = 0.0;
            let mut col = 0;
            let mut cells = Vec::with_capacity(row.cells.len());
            let mut height = 0.0f32;
            for cell in &row.cells {
                let span = cell.span.max(1) as usize;
                let w: f32 = grid[col.min(cols)..(col + span).min(cols)]
                    .iter()
                    .sum::<f32>()
                    .max(8.0);
                col += span;
                let inner = (w - 2.0 * CELL_PAD_X).max(4.0);
                let mut y = CELL_PAD_Y;
                let mut paras = Vec::new();
                let mut boxes = Vec::new();
                for b in &cell.blocks {
                    if self.doc.paragraph(*b).is_some() {
                        self.ensure_para(*b, inner);
                        let l = self.layouts.get_mut(b).expect("laid out above");
                        let h = if l.flowed_at.is_some_and(|f| f.1 == Pages::ENDLESS) {
                            l.height
                        } else {
                            l.flow(0.0, &Pages::ENDLESS)
                        };
                        paras.push((*b, y));
                        y += h;
                    } else {
                        let label = match self.doc.block(*b) {
                            Some(Block::Table(_)) => "table".to_string(),
                            Some(Block::Opaque(o)) => runs::opaque_label(&o.kind, &o.text),
                            _ => String::new(),
                        };
                        boxes.push((y, OPAQUE_HEIGHT, label));
                        y += OPAQUE_HEIGHT;
                    }
                }
                height = height.max(y + CELL_PAD_Y);
                cells.push(CellGeom { x, w, paras, boxes });
                x += w;
            }
            rows.push(RowGeom {
                top: 0.0,
                height: height.max(8.0),
                cells,
            });
        }
        for row in &rows {
            for cell in &row.cells {
                for (b, _) in &cell.paras {
                    places.insert(*b, (cell.x + CELL_PAD_X, 0.0));
                }
            }
        }
        self.items[i].geom = Some(Geom::Table { rows, places });
        self.items[i].flowed_at = None;
    }

    fn flow_table(&mut self, i: usize, y: f64) -> f32 {
        let pages = self.pages;
        let Some(Geom::Table { rows, places, .. }) = &mut self.items[i].geom else {
            return 1.0;
        };
        let mut cur = y + 4.0;
        for row in rows.iter_mut() {
            let top = pages.fit(cur, row.height as f64);
            row.top = (top - y) as f32;
            cur = top + row.height as f64;
            for cell in &row.cells {
                for (b, py) in &cell.paras {
                    places.insert(*b, (cell.x + CELL_PAD_X, row.top + py));
                }
            }
        }
        cur += 6.0;
        self.items[i].flowed_at = Some((y, pages));
        ((cur - y) as f32).max(1.0)
    }

    /// Lays out the item holding `id` and returns the paragraph's top left,
    /// absolute, with x from the page's left edge.
    pub(crate) fn origin(&mut self, id: BlockId) -> (f32, f64) {
        let Some(&i) = self.owner.get(&id) else {
            return (self.margin_left, self.base());
        };
        self.ensure_item(i);
        let top = self.item_top(i);
        if self.items[i].id == id {
            return (self.margin_left, top);
        }
        match &self.items[i].geom {
            Some(Geom::Table { places, .. }) => {
                let (x, y) = places.get(&id).copied().unwrap_or((0.0, 0.0));
                (self.margin_left + x, top + y as f64)
            }
            _ => (self.margin_left, top),
        }
    }

    /// The layout of paragraph `id`, laid out and placed.
    pub(crate) fn layout(&mut self, id: BlockId) -> Option<&ParaLayout> {
        self.origin(id);
        self.layouts.get(&id)
    }

    /// Absolute caret box: x from the page's left, top, height.
    pub(crate) fn caret(&mut self, p: Pos, upstream: bool) -> (f32, f64, f32) {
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
        let rel = y - self.base();
        let i = if rel <= 0.0 {
            0
        } else {
            self.heights.find(rel)
        };
        self.ensure_item(i);
        let top = self.item_top(i);
        let id = self.items[i].id;
        match self.doc.block(id) {
            Some(Block::Paragraph(_)) => self.hit_para(id, x - self.margin_left, (y - top) as f32),
            Some(Block::Table(_)) => {
                let Some(Geom::Table { rows, .. }) = &self.items[i].geom else {
                    return (self.valid(Pos::new(id, 0)), false);
                };
                let ry = (y - top) as f32;
                let cx = x - self.margin_left;
                let row = rows
                    .iter()
                    .rposition(|r| r.top <= ry)
                    .unwrap_or(0)
                    .min(rows.len().saturating_sub(1));
                let Some(row) = rows.get(row) else {
                    return self.hit_beside(i);
                };
                let cell = row
                    .cells
                    .iter()
                    .rposition(|c| c.x <= cx)
                    .unwrap_or(0)
                    .min(row.cells.len().saturating_sub(1));
                let Some(cell) = row.cells.get(cell) else {
                    return self.hit_beside(i);
                };
                let in_row = ry - row.top;
                let para = cell
                    .paras
                    .iter()
                    .rposition(|(_, py)| *py <= in_row)
                    .unwrap_or(0);
                let Some(&(b, py)) = cell.paras.get(para) else {
                    return self.hit_beside(i);
                };
                let px = cell.x + CELL_PAD_X;
                self.hit_para(b, cx - px, in_row - py)
            }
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
        let k = l.line_at_y(y);
        let (off, up) = l.hit(&text, k, x);
        (Pos::new(id, off), up)
    }

    // ---- Scrolling ----

    pub(crate) fn scroll_y(&self) -> f64 {
        self.heights.prefix(self.scroll_item) + self.scroll_off
    }

    /// Absolute y of the viewport's top.
    pub(crate) fn view_top(&self) -> f64 {
        self.base() + self.scroll_y()
    }

    pub(crate) fn pages_total(&self) -> usize {
        let end = self.base() + self.heights.total();
        self.pages.page_of(end - 1e-6) + 1
    }

    pub(crate) fn content_height(&self) -> f64 {
        if !self.pages.height.is_finite() {
            return self.base() + self.heights.total();
        }
        self.pages.page_top(self.pages_total()) + self.pages.gap
    }

    fn max_scroll_y(&self) -> f64 {
        (self.content_height() - self.base() - self.view_height as f64).max(-self.base())
    }

    pub(crate) fn scroll_by(&mut self, dy: f64) {
        if !dy.is_finite() {
            return;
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
        self.settle();
    }

    fn set_scroll_y(&mut self, y: f64) {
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
                self.scroll_off -= h;
                self.scroll_item += 1;
            } else {
                break;
            }
        }
        let vh = self.view_height as f64;
        let mut y = -self.scroll_off;
        let mut k = self.scroll_item;
        while k < n && y < vh {
            self.ensure_item(k);
            y += self.heights.get(k);
            k += 1;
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
        self.settle();
        let (_, top, h) = self.caret(self.sel.head, self.upstream);
        let vh = self.view_height as f64;
        let view = self.view_top();
        let h = h as f64;
        if top >= view && top + h <= view + vh {
            return;
        }
        let i = self.owner.get(&self.sel.head.block).copied().unwrap_or(0);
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
                let old = self.sel;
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
                self.after_op(d, &inverse);
                Ok(EdOp::Doc(Box::new(inverse)))
            }
        }
    }
}
