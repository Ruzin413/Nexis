//! Changing tables: rows, columns, merged cells, lines, shading.
//!
//! A command works on a copy of the table and [`Core::swap_table`] turns the
//! difference into operations: whole rows where only rows changed, else the
//! table as a whole.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use ed_model::doc::{
    Block, BlockId, Cell, Container, Fragment, ParaFormat, Paragraph, Pos, Row, Table, Twips,
    VMerge,
};
use ed_model::doc_ops::{DocOp, RowContent};
use ed_render::Point;
use ed_text::Shaper;

use super::core::Core;
use super::edit::Plan;
use super::home::{SortBy, sorted};
use super::look::{VAlign, column_count, columns};
use super::markup::{self, with_property};
use super::table_design::{TableDesign, TablePart, prefix};
use super::{DocEditor, Selection};

pub(super) const CELL_ORDER: [&str; 12] = [
    "cnfStyle",
    "tcW",
    "gridSpan",
    "hMerge",
    "vMerge",
    "tcBorders",
    "shd",
    "noWrap",
    "tcMar",
    "textDirection",
    "tcFitText",
    "vAlign",
];
pub(super) const TABLE_ORDER: [&str; 15] = [
    "tblStyle",
    "tblpPr",
    "tblOverlap",
    "bidiVisual",
    "tblStyleRowBandSize",
    "tblStyleColBandSize",
    "tblW",
    "jc",
    "tblCellSpacing",
    "tblInd",
    "tblBorders",
    "shd",
    "tblLayout",
    "tblCellMar",
    "tblLook",
];
const SIDES: [&str; 4] = ["top", "left", "bottom", "right"];

/// No column gets narrower than this.
const LEAST_COLUMN: Twips = 280;
/// Word's limits.
const MOST_COLUMNS: usize = 63;
const MOST_ROWS: usize = 32767;

/// Whole cells: rows and grid columns.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CellRect {
    pub table: BlockId,
    pub rows: Range<usize>,
    pub cols: Range<usize>,
}

impl CellRect {
    pub fn covers(&self, row: usize, cols: &Range<usize>) -> bool {
        self.rows.contains(&row) && cols.start < self.cols.end && cols.end > self.cols.start
    }
}

/// Which lines of the chosen cells a command draws or takes away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellBorders {
    None,
    All,
    Outside,
    Inside,
    Top,
    Bottom,
    Left,
    Right,
}

/// What lines are drawn with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BorderPen {
    /// Eighths of a point.
    pub width: u32,
    /// 0xRRGGBB, or automatic.
    pub color: Option<u32>,
}

impl Default for BorderPen {
    fn default() -> Self {
        BorderPen {
            width: 4,
            color: None,
        }
    }
}

/// The table the caret is in, for the ribbon.
#[derive(Clone, Debug, PartialEq)]
pub struct TableState {
    pub rows: usize,
    pub columns: usize,
    /// More than one cell is selected.
    pub several: bool,
    /// The parts of the design that are shown.
    pub parts: Vec<TablePart>,
    pub design: Option<TableDesign>,
    /// The first row is repeated on every page.
    pub repeats: bool,
}

/// The line at the right of a table's column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColumnLine {
    table: BlockId,
    /// Columns before the line.
    line: usize,
}

/// The rows and grid columns of cell `k` of row `r` with those merged.
fn region(t: &Table, r: usize, k: usize) -> (Range<usize>, Range<usize>) {
    let start = columns(&t.rows[r])[k];
    let cell = &t.rows[r].cells[k];
    let cols = start..start + cell.span.max(1) as usize;
    let at = |r: usize| -> Option<Option<VMerge>> {
        let row = t.rows.get(r)?;
        let k = columns(row).iter().position(|c| *c == start)?;
        Some(row.cells[k].v_merge)
    };
    let mut rows = r..r + 1;
    if cell.v_merge.is_none() {
        return (rows, cols);
    }
    while at(rows.start) == Some(Some(VMerge::Continue))
        && rows.start > 0
        && at(rows.start - 1).flatten().is_some()
    {
        rows.start -= 1;
    }
    while at(rows.end) == Some(Some(VMerge::Continue)) {
        rows.end += 1;
    }
    (rows, cols)
}

/// Merged cells stay as they are only while there is something to merge.
fn tidy_merges(t: &mut Table) {
    for r in 0..t.rows.len() {
        for (k, c) in columns(&t.rows[r]).into_iter().enumerate() {
            let near = |row: Option<&Row>| {
                row.and_then(|row| {
                    let k = columns(row).iter().position(|x| *x == c)?;
                    row.cells[k].v_merge
                })
            };
            let above = r.checked_sub(1).and_then(|r| near(t.rows.get(r)));
            let goes_on = near(t.rows.get(r + 1)) == Some(VMerge::Continue);
            let cell = &mut t.rows[r].cells[k];
            cell.v_merge = match cell.v_merge {
                Some(VMerge::Continue) if above.is_some() => Some(VMerge::Continue),
                Some(_) if goes_on => Some(VMerge::Restart),
                _ => None,
            };
        }
    }
}

/// Cells say their own width in files; it follows the columns.
fn refresh_widths(t: &mut Table) {
    for row in &mut t.rows {
        for (c, start) in columns(row).into_iter().enumerate() {
            let cell = &mut row.cells[c];
            let span = cell.span.max(1) as usize;
            cell.width = Some(t.grid.iter().skip(start).take(span).sum());
        }
    }
}

/// Every column has a width, and together they are `total`.
fn fit_grid(t: &mut Table, total: Twips) {
    let sum: i64 = t.grid.iter().map(|w| *w as i64).sum();
    if sum > 0 {
        for w in &mut t.grid {
            *w = ((*w as i64 * total as i64) / sum).max(1) as Twips;
        }
    }
}

/// Whether a row is there again on every page.
fn repeats(row: &Row) -> bool {
    let root = row.origin.as_deref().and_then(markup::root);
    let look = root.and_then(|r| r.child("trPr"));
    look.is_some_and(|p| p.on("tblHeader"))
}

impl<S: Shaper> Core<S> {
    /// The cells between two paragraphs in different cells of a table, with
    /// every merged cell taken whole.
    pub(crate) fn cell_rect(&self, a: BlockId, b: BlockId) -> Option<CellRect> {
        let (Some(Container::Cell(ca)), Some(Container::Cell(cb))) =
            (self.doc.parent(a), self.doc.parent(b))
        else {
            return None;
        };
        let table = self.table_of(a)?;
        if ca == cb || self.doc.cell_table(cb) != Some(table) {
            return None;
        }
        let t = self.doc.table(table)?;
        let mut rect = self.rect_of(table, a)?;
        let (r, k) = t.locate(cb)?;
        let (rows, cols) = region(t, r, k);
        rect.rows = rect.rows.start.min(rows.start)..rect.rows.end.max(rows.end);
        rect.cols = rect.cols.start.min(cols.start)..rect.cols.end.max(cols.end);
        loop {
            let before = rect.clone();
            for r in before.rows.clone() {
                for k in 0..t.rows[r].cells.len() {
                    let (rows, cols) = region(t, r, k);
                    if before.covers(r, &cols) {
                        rect.rows = rect.rows.start.min(rows.start)..rect.rows.end.max(rows.end);
                        rect.cols = rect.cols.start.min(cols.start)..rect.cols.end.max(cols.end);
                    }
                }
            }
            if rect == before {
                return Some(rect);
            }
        }
    }

    /// The cell a paragraph is in.
    fn rect_of(&self, table: BlockId, block: BlockId) -> Option<CellRect> {
        let Some(Container::Cell(c)) = self.doc.parent(block) else {
            return None;
        };
        let t = self.doc.table(table)?;
        let (r, k) = t.locate(c)?;
        let (rows, cols) = region(t, r, k);
        Some(CellRect { table, rows, cols })
    }

    /// The selected cells, or the one the caret is in.
    fn chosen_cells(&self) -> Option<CellRect> {
        let (a, b) = (self.sel.anchor.block, self.sel.head.block);
        self.cell_rect(a, b)
            .or_else(|| self.rect_of(self.table_of(b)?, b))
    }

    /// The cells of `rect` as a table of their own.
    pub(crate) fn cells_alone(&self, rect: &CellRect) -> Option<Table> {
        let mut t = self.doc.table(rect.table)?.clone();
        t.rows = t.rows.get(rect.rows.clone())?.to_vec();
        for row in &mut t.rows {
            let mut starts = columns(row).into_iter();
            row.cells.retain(|c| {
                let start = starts.next().unwrap_or(0);
                rect.cols.start <= start && start + c.span.max(1) as usize <= rect.cols.end
            });
        }
        t.rows.retain(|r| !r.cells.is_empty());
        let end = rect.cols.end.min(t.grid.len());
        t.grid = t.grid[rect.cols.start.min(end)..end].to_vec();
        tidy_merges(&mut t);
        (!t.rows.is_empty()).then_some(t)
    }

    /// The paragraphs of the selected cells, cell by cell; `None` when the
    /// selection is not one of whole cells.
    pub(crate) fn chosen_paras(&self, a: BlockId, b: BlockId) -> Option<Vec<Vec<BlockId>>> {
        let rect = self.cell_rect(a, b)?;
        let t = self.doc.table(rect.table)?;
        let mut out = Vec::new();
        for r in rect.rows.clone() {
            for (cell, start) in t.rows[r].cells.iter().zip(columns(&t.rows[r])) {
                let cols = start..start + cell.span.max(1) as usize;
                if rect.covers(r, &cols) && cell.v_merge != Some(VMerge::Continue) {
                    let paras = cell.blocks.iter().copied();
                    let paras = paras.filter(|b| self.doc.paragraph(*b).is_some());
                    out.push(paras.collect());
                }
            }
        }
        Some(out)
    }

    /// For a selection of whole cells the start of the top left one and the
    /// end of the bottom right one.
    pub(crate) fn cell_corners(&self, a: BlockId, b: BlockId) -> Option<(Pos, Pos)> {
        let rect = self.cell_rect(a, b)?;
        let t = self.doc.table(rect.table)?;
        let corner = |r: usize, c: usize| {
            let k = columns(&t.rows[r]).iter().rposition(|x| *x <= c)?;
            let (rows, cols) = region(t, r, k);
            let row = &t.rows[rows.start];
            let k = columns(row).iter().position(|x| *x == cols.start)?;
            let blocks = row.cells[k].blocks.iter().copied();
            Some(blocks.filter(|b| self.doc.paragraph(*b).is_some()))
        };
        let first = corner(rect.rows.start, rect.cols.start)?.next()?;
        let last = corner(rect.rows.end - 1, rect.cols.end - 1)?.next_back()?;
        let end = self.para_text(last).len();
        Some((Pos::new(first, 0), Pos::new(last, end)))
    }

    /// Operations that empty the selected cells.
    pub(crate) fn clear_cells(&self, a: BlockId, b: BlockId) -> Option<Vec<DocOp>> {
        let rect = self.cell_rect(a, b)?;
        let t = self.doc.table(rect.table)?;
        let mut ops = Vec::new();
        for r in rect.rows.clone() {
            for (cell, start) in t.rows[r].cells.iter().zip(columns(&t.rows[r])) {
                let cols = start..start + cell.span.max(1) as usize;
                if !rect.covers(r, &cols) || cell.v_merge == Some(VMerge::Continue) {
                    continue;
                }
                let keep = cell
                    .blocks
                    .iter()
                    .position(|b| self.doc.paragraph(*b).is_some());
                let Some(keep) = keep else { continue };
                if keep + 1 < cell.blocks.len() {
                    ops.push(DocOp::DeleteBlocks {
                        first: cell.blocks[keep + 1],
                        count: cell.blocks.len() - keep - 1,
                    });
                }
                if keep > 0 {
                    ops.push(DocOp::DeleteBlocks {
                        first: cell.blocks[0],
                        count: keep,
                    });
                }
                let len = self.para_text(cell.blocks[keep]).len();
                if len > 0 {
                    ops.push(DocOp::DeleteText {
                        at: Pos::new(cell.blocks[keep], 0),
                        len,
                    });
                }
            }
        }
        Some(ops)
    }

    /// An empty cell formatted like `like`.
    pub(crate) fn new_cell(&mut self, like: &Cell, fresh: &mut Vec<(BlockId, Block)>) -> Cell {
        let format = like
            .blocks
            .iter()
            .find_map(|b| self.doc.paragraph(*b))
            .map(|p| ParaFormat {
                origin: None,
                change: None,
                comment: None,
                ..p.format.clone()
            })
            .unwrap_or_default();
        let id = self.doc.new_block_id();
        let text = Default::default();
        fresh.push((id, Block::Paragraph(Paragraph { text, format })));
        Cell {
            id: self.doc.new_cell_id(),
            blocks: vec![id],
            v_merge: None,
            ..like.clone()
        }
    }

    /// Operations that make the table `id` into `new`. `fresh` are the
    /// blocks in it that the document does not have yet.
    pub(crate) fn swap_table(
        &self,
        id: BlockId,
        new: Table,
        fresh: Vec<(BlockId, Block)>,
    ) -> Vec<DocOp> {
        let Some(old) = self.doc.table(id) else {
            return Vec::new();
        };
        let mut pool: HashMap<BlockId, Block> = fresh.into_iter().collect();
        let mut take = |blocks: &mut dyn Iterator<Item = BlockId>| {
            let mut out = Vec::new();
            let mut next: Vec<BlockId> = blocks.collect();
            next.reverse();
            while let Some(b) = next.pop() {
                let Some(block) = pool.remove(&b).or_else(|| self.doc.block(b).cloned()) else {
                    continue;
                };
                if let Block::Table(t) = &block {
                    let cells = t.rows.iter().flat_map(|r| &r.cells);
                    next.extend(cells.flat_map(|c| &c.blocks).copied());
                }
                out.push((b, block));
            }
            out
        };
        if new.origin != old.origin || new.grid.len() != old.grid.len() {
            let Some((parent, index)) = self.sibling_index(id) else {
                return Vec::new();
            };
            let siblings = self.doc.children(parent).unwrap_or_default();
            let cells = new.rows.iter().flat_map(|r| &r.cells);
            let mut blocks = take(&mut cells.flat_map(|c| &c.blocks).copied());
            blocks.push((id, Block::Table(new)));
            return vec![
                DocOp::DeleteBlocks {
                    first: id,
                    count: 1,
                },
                DocOp::InsertBlocks {
                    parent,
                    after: index.checked_sub(1).map(|i| siblings[i]),
                    blocks: Fragment {
                        top: vec![id],
                        blocks,
                    },
                },
            ];
        }
        let pairs = old.rows.iter().zip(&new.rows);
        let head = pairs.take_while(|(a, b)| a == b).count();
        let pairs = old.rows[head..].iter().rev();
        let pairs = pairs.zip(new.rows[head..].iter().rev());
        let tail = pairs.take_while(|(a, b)| a == b).count();
        let mut ops: Vec<DocOp> = (head..old.rows.len() - tail)
            .rev()
            .map(|index| DocOp::DeleteRow { table: id, index })
            .collect();
        if new.grid != old.grid {
            ops.push(DocOp::SetColumnWidths {
                table: id,
                grid: new.grid.clone(),
            });
        }
        let changed = new.rows.len() - tail - head;
        for (index, row) in new.rows.iter().enumerate().skip(head).take(changed) {
            let row = row.clone();
            let blocks = take(&mut row.cells.iter().flat_map(|c| &c.blocks).copied());
            ops.push(DocOp::InsertRow {
                table: id,
                index,
                row: RowContent { row, blocks },
            });
        }
        ops
    }

    /// Start of the first paragraph in the cell of `t` at or before `r`, `c`.
    fn cell_start(&self, t: &Table, r: usize, c: usize) -> Option<Pos> {
        let mut r = r.min(t.rows.len().checked_sub(1)?);
        loop {
            let row = &t.rows[r];
            let k = columns(row).iter().rposition(|x| *x <= c)?;
            if row.cells[k].v_merge == Some(VMerge::Continue) && r > 0 {
                r -= 1;
                continue;
            }
            return row.cells[k].blocks.first().map(|b| Pos::new(*b, 0));
        }
    }

    /// Column width of the section the caret is in.
    pub(super) fn column_twips(&self) -> Twips {
        let i = self.item_of(self.sel.head.block).unwrap_or(0);
        (self.sheet(i).column * 15.0).round() as Twips
    }

    fn plan_insert_table(&mut self, rows: usize, cols: usize) -> Option<Plan> {
        let (rows, cols) = (rows.clamp(1, MOST_ROWS), cols.clamp(1, MOST_COLUMNS));
        let at = self.ordered().0;
        let (parent, index) = self.sibling_index(at.block)?;
        if matches!(parent, Container::Cell(_)) {
            return None;
        }
        let mut ops: Vec<DocOp> = TableDesign::Grid.define(&self.doc).into_iter().collect();
        let p = prefix(&self.doc);
        let mut origin = None;
        let look = format!("<{p}tblLook {p}val=\"04A0\"/>");
        for (name, new) in [
            ("tblStyle", format!("<{p}tblStyle {p}val=\"TableGrid\"/>")),
            ("tblW", format!("<{p}tblW {p}w=\"0\" {p}type=\"auto\"/>")),
            ("tblLook", look),
        ] {
            origin = Some(with_property(
                origin.as_deref(),
                &p,
                ("tbl", "tblPr"),
                &TABLE_ORDER,
                name,
                Some(&new),
            ));
        }
        let width = self.column_twips();
        let mut table = Table {
            grid: vec![(width / cols as Twips).max(LEAST_COLUMN); cols],
            rows: Vec::new(),
            origin: origin.map(Arc::from),
        };
        let mut blocks = Vec::new();
        let blank = Cell {
            width: Some(table.grid[0]),
            ..Cell::new(ed_model::doc::CellId(0))
        };
        for _ in 0..rows {
            let cells = (0..cols).map(|_| self.new_cell(&blank, &mut blocks));
            let cells = cells.collect();
            table.rows.push(Row {
                cells,
                origin: None,
            });
        }
        let first = table.rows[0].cells[0].blocks[0];
        let id = self.doc.new_block_id();
        blocks.push((id, Block::Table(table)));
        let mut top = vec![id];
        let siblings = self.doc.children(parent)?;
        let is_table = |b: Option<&BlockId>| b.is_some_and(|b| self.doc.table(*b).is_some());
        let is_para = |b: Option<&BlockId>| b.is_some_and(|b| self.doc.paragraph(*b).is_some());
        let len = self.para_text(at.block).len();
        let after = if at.offset == 0 {
            // Two tables side by side would be one in Word.
            let before = index.checked_sub(1).map(|i| siblings[i]);
            if is_table(before.as_ref()) {
                let blank = self.doc.new_block_id();
                blocks.push((blank, Block::Paragraph(Paragraph::default())));
                top.insert(0, blank);
            }
            before
        } else {
            if at.offset < len {
                let new_id = self.doc.new_block_id();
                ops.push(DocOp::Split {
                    at,
                    new_id,
                    format: None,
                });
            } else if !is_para(siblings.get(index + 1)) {
                let blank = self.doc.new_block_id();
                blocks.push((blank, Block::Paragraph(Paragraph::default())));
                top.push(blank);
            }
            Some(at.block)
        };
        ops.push(DocOp::InsertBlocks {
            parent,
            after,
            blocks: Fragment { top, blocks },
        });
        Some(Plan::at(ops, Pos::new(first, 0)))
    }

    fn plan_insert_rows(&mut self, below: bool) -> Option<Plan> {
        let rect = self.chosen_cells()?;
        let mut t = self.doc.table(rect.table)?.clone();
        let (at, like) = match below {
            true => (rect.rows.end, rect.rows.end - 1),
            false => (rect.rows.start, rect.rows.start),
        };
        if t.rows.len() + rect.rows.len() > MOST_ROWS {
            return None;
        }
        let mut fresh = Vec::new();
        let model = t.rows[like].clone();
        for _ in 0..rect.rows.len() {
            let mut row = Row {
                cells: Vec::new(),
                // Only the first rows are repeated on every page.
                origin: model.origin.as_deref().map(|o| {
                    let of = ("tr", "trPr");
                    Arc::from(with_property(Some(o), "", of, &[], "tblHeader", None))
                }),
            };
            for (k, cell) in model.cells.iter().enumerate() {
                let mut cell = self.new_cell(cell, &mut fresh);
                let rows = region(self.doc.table(rect.table)?, like, k).0;
                if rows.start < at && at < rows.end {
                    cell.v_merge = Some(VMerge::Continue);
                }
                row.cells.push(cell);
            }
            t.rows.insert(at, row);
        }
        let after = self.cell_start(&t, at, rect.cols.start)?;
        Some(Plan::at(self.swap_table(rect.table, t, fresh), after))
    }

    fn plan_insert_columns(&mut self, right: bool) -> Option<Plan> {
        let rect = self.chosen_cells()?;
        let mut t = self.doc.table(rect.table)?.clone();
        let count = rect.cols.len();
        if column_count(&t) + count > MOST_COLUMNS {
            return None;
        }
        t.grid.resize(column_count(&t), LEAST_COLUMN);
        let total: Twips = t.grid.iter().sum();
        let at = if right {
            rect.cols.end
        } else {
            rect.cols.start
        };
        let mut fresh = Vec::new();
        for _ in 0..count {
            let like = if right { at - 1 } else { at };
            t.grid.insert(at, t.grid[like]);
            for row in &mut t.rows {
                let starts = columns(row);
                let inside = starts
                    .iter()
                    .zip(&row.cells)
                    .position(|(s, c)| *s < at && at < s + c.span.max(1) as usize);
                if let Some(k) = inside {
                    row.cells[k].span += 1;
                    continue;
                }
                let k = starts.iter().position(|s| *s >= at).unwrap_or(starts.len());
                let near = if right { k.saturating_sub(1) } else { k };
                let Some(near) = row.cells.get(near).or(row.cells.last()).cloned() else {
                    continue;
                };
                let mut cell = self.new_cell(&near, &mut fresh);
                cell.span = 1;
                row.cells.insert(k, cell);
            }
        }
        // The table keeps its width unless there is room for a wider one.
        let new: Twips = t.grid.iter().sum();
        let room = self.column_twips();
        fit_grid(&mut t, new.min(room.max(total)));
        refresh_widths(&mut t);
        tidy_merges(&mut t);
        let after = self.cell_start(&t, rect.rows.start, at)?;
        Some(Plan::at(self.swap_table(rect.table, t, fresh), after))
    }

    /// Where the caret goes when the block `id` goes away, and the
    /// operations for that.
    fn plan_delete_table(&mut self, id: BlockId) -> Option<Plan> {
        let mut ops = vec![DocOp::DeleteBlocks {
            first: id,
            count: 1,
        }];
        let (parent, index) = self.sibling_index(id)?;
        let siblings = self.doc.children(parent)?;
        let near = |i: Option<usize>| {
            let b = *siblings.get(i?)?;
            self.doc.paragraph(b).is_some().then_some(b)
        };
        let after = match near(Some(index + 1)) {
            Some(b) => Pos::new(b, 0),
            None => match near(index.checked_sub(1)) {
                Some(b) => Pos::new(b, self.para_text(b).len()),
                None => {
                    let after = index.checked_sub(1).map(|i| siblings[i]);
                    let id = self.doc.new_block_id();
                    let blank = Paragraph::default();
                    ops.push(DocOp::insert_paragraph(parent, after, id, blank));
                    Pos::new(id, 0)
                }
            },
        };
        Some(Plan::at(ops, after))
    }

    fn plan_sort_rows(&mut self, by: SortBy, falling: bool) -> Option<Plan> {
        let rect = self.chosen_cells()?;
        let head = self.sel.head;
        let at = self.rect_of(rect.table, head.block)?.cols.start;
        let mut t = self.doc.table(rect.table)?.clone();
        let rows = match rect.rows.len() {
            0 | 1 => {
                let parts = Self::table_parts(&t);
                let part = |p| usize::from(parts.contains(&p));
                let heads = t.rows.iter().take_while(|r| repeats(r)).count();
                heads.max(part(TablePart::HeaderRow))..t.rows.len() - part(TablePart::TotalRow)
            }
            _ => rect.rows,
        };
        // Cells that go over several rows hold these together.
        let merged = |r: &Row| r.cells.iter().any(|c| c.v_merge.is_some());
        if rows.len() < 2 || t.rows[rows.clone()].iter().any(merged) {
            return None;
        }
        let text = |r: &Row| -> String {
            let k = columns(r).iter().rposition(|c| *c <= at);
            let blocks = k.map_or(&[][..], |k| &r.cells[k].blocks);
            let texts: Vec<&str> = blocks.iter().map(|b| self.para_text(*b)).collect();
            texts.join(" ")
        };
        let texts: Vec<String> = t.rows[rows.clone()].iter().map(text).collect();
        let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
        let old = t.rows[rows.clone()].to_vec();
        let order = sorted(&texts, by, falling).into_iter();
        t.rows.splice(rows, order.map(|i| old[i].clone()));
        Some(Plan::at(self.swap_table(rect.table, t, Vec::new()), head))
    }

    fn plan_delete_rows(&mut self) -> Option<Plan> {
        let rect = self.chosen_cells()?;
        let mut t = self.doc.table(rect.table)?.clone();
        if rect.rows.len() >= t.rows.len() {
            return self.plan_delete_table(rect.table);
        }
        // The text of a merged cell that goes on below stays.
        for r in rect.rows.clone() {
            for k in 0..t.rows[r].cells.len() {
                let (rows, cols) = region(&t, r, k);
                if rows.start != r || rows.end <= rect.rows.end {
                    continue;
                }
                let blocks = t.rows[r].cells[k].blocks.clone();
                let below = &mut t.rows[rect.rows.end];
                if let Some(k) = columns(below).iter().position(|c| *c == cols.start) {
                    below.cells[k].blocks = blocks;
                }
            }
        }
        t.rows.drain(rect.rows.clone());
        tidy_merges(&mut t);
        let after = self.cell_start(&t, rect.rows.start, rect.cols.start)?;
        Some(Plan::at(self.swap_table(rect.table, t, Vec::new()), after))
    }

    fn plan_delete_columns(&mut self) -> Option<Plan> {
        let rect = self.chosen_cells()?;
        let mut t = self.doc.table(rect.table)?.clone();
        for row in &mut t.rows {
            let starts = columns(row);
            let mut k = 0;
            row.cells.retain_mut(|c| {
                let (a, b) = (starts[k], starts[k] + c.span.max(1) as usize);
                k += 1;
                let gone = b.min(rect.cols.end).saturating_sub(a.max(rect.cols.start));
                c.span = (b - a - gone) as u32;
                c.span > 0
            });
        }
        t.rows.retain(|r| !r.cells.is_empty());
        if t.rows.is_empty() {
            return self.plan_delete_table(rect.table);
        }
        let end = rect.cols.end.min(t.grid.len());
        t.grid.drain(rect.cols.start.min(end)..end);
        refresh_widths(&mut t);
        tidy_merges(&mut t);
        let after = self.cell_start(&t, rect.rows.start, rect.cols.start)?;
        Some(Plan::at(self.swap_table(rect.table, t, Vec::new()), after))
    }

    fn plan_merge(&mut self) -> Option<Plan> {
        let rect = self.cell_rect(self.sel.anchor.block, self.sel.head.block)?;
        let mut t = self.doc.table(rect.table)?.clone();
        let mut fresh = Vec::new();
        let mut content: Vec<BlockId> = Vec::new();
        let mut first = None;
        for r in rect.rows.clone() {
            let starts = columns(&t.rows[r]);
            let mut chosen = Vec::new();
            for (k, start) in starts.iter().enumerate() {
                let cell = &t.rows[r].cells[k];
                if rect.covers(r, &(*start..start + cell.span.max(1) as usize)) {
                    chosen.push(k);
                    let shown = cell.v_merge != Some(VMerge::Continue);
                    let has_text = |b: &BlockId| match self.doc.block(*b) {
                        Some(Block::Paragraph(p)) => !p.text.is_empty(),
                        _ => true,
                    };
                    if shown && cell.blocks.iter().any(has_text) {
                        content.extend(&cell.blocks);
                    }
                }
            }
            let Some(&keep) = chosen.first() else {
                continue;
            };
            let mut cell = t.rows[r].cells[keep].clone();
            cell.span = rect.cols.len() as u32;
            if first.is_none() {
                first = Some((r, keep));
                cell.v_merge = Some(VMerge::Restart);
            } else {
                let blank = self.new_cell(&cell, &mut fresh);
                cell.blocks = blank.blocks;
                cell.v_merge = Some(VMerge::Continue);
            }
            t.rows[r].cells[keep] = cell;
            t.rows[r].cells.retain({
                let mut k = 0;
                move |_| {
                    k += 1;
                    k - 1 == keep || !chosen.contains(&(k - 1))
                }
            });
        }
        let (r, k) = first?;
        if !content.is_empty() {
            t.rows[r].cells[k].blocks = content;
        }
        refresh_widths(&mut t);
        tidy_merges(&mut t);
        let after = Pos::new(*t.rows[r].cells[k].blocks.first()?, 0);
        Some(Plan::at(self.swap_table(rect.table, t, fresh), after))
    }

    /// Splits the cell with the caret into `cols` by `rows` cells. One
    /// column and one row take a merged cell apart.
    fn plan_split(&mut self, cols: usize, rows: usize) -> Option<Plan> {
        let head = self.sel.head.block;
        let rect = self.rect_of(self.table_of(head)?, head)?;
        let mut t = self.doc.table(rect.table)?.clone();
        t.grid.resize(column_count(&t), LEAST_COLUMN);
        let whole = cols <= 1 && rows <= 1;
        let (cols, rows) = match whole {
            true => (rect.cols.len(), rect.rows.len()),
            false => (cols.max(1), rows.max(1)),
        };
        if cols == 1 && rows == 1 {
            return None;
        }
        if column_count(&t) + cols > MOST_COLUMNS || t.rows.len() + rows > MOST_ROWS {
            return None;
        }
        // Where the new cells begin, as grid columns; some may be new.
        let mut span = rect.cols.clone();
        let mut starts = vec![span.start];
        if cols == span.len() {
            starts = span.clone().collect();
        } else {
            let width: Twips = t.grid[span.clone()].iter().sum();
            for j in 1..cols {
                let want = width * j as Twips / cols as Twips;
                let mut at = 0;
                let mut k = span.start;
                while k + 1 < span.end && at + t.grid[k] <= want - 30 {
                    at += t.grid[k];
                    k += 1;
                }
                let last = *starts.last().expect("has the first");
                if k > last && (at - want).abs() <= 30 {
                    starts.push(k);
                    continue;
                }
                if (at + t.grid[k] - want).abs() <= 30 && k + 1 < span.end && k >= last {
                    starts.push(k + 1);
                    continue;
                }
                // A new line inside column k.
                let left = (want - at).clamp(1, (t.grid[k] - 1).max(1));
                let right = (t.grid[k] - left).max(1);
                t.grid[k] = left;
                t.grid.insert(k + 1, right);
                for row in &mut t.rows {
                    let begin = columns(row);
                    for (c, s) in row.cells.iter_mut().zip(begin) {
                        if s <= k && k < s + c.span.max(1) as usize {
                            c.span += 1;
                        }
                    }
                }
                span.end += 1;
                starts.push(k + 1);
            }
        }
        let mut fresh = Vec::new();
        for r in rect.rows.clone() {
            let k = columns(&t.rows[r]).iter().position(|c| *c == span.start)?;
            let cell = t.rows[r].cells[k].clone();
            let ends = starts.iter().skip(1).copied().chain([span.end]);
            let spans: Vec<u32> = starts
                .iter()
                .zip(ends)
                .map(|(a, b)| (b - a) as u32)
                .collect();
            let mut new = vec![cell.clone()];
            for _ in 1..spans.len() {
                let mut c = self.new_cell(&cell, &mut fresh);
                c.v_merge = cell.v_merge;
                new.push(c);
            }
            for (c, s) in new.iter_mut().zip(spans) {
                c.span = s;
            }
            t.rows[r].cells.splice(k..k + 1, new);
        }
        let height = rect.rows.len();
        let ours = |start: usize| span.contains(&start);
        if rows > 1 {
            let kept = rows.min(height);
            for j in 0..height {
                let group = |j: usize| j * kept / height;
                let begins = j == 0 || group(j) != group(j - 1);
                let row = &mut t.rows[rect.rows.start + j];
                for (c, s) in columns(row).into_iter().enumerate() {
                    if ours(s) {
                        row.cells[c].v_merge = Some(match begins {
                            true => VMerge::Restart,
                            false => VMerge::Continue,
                        });
                    }
                }
            }
            for _ in height..rows {
                let last = rect.rows.end - 1;
                let model = t.rows[last].clone();
                let mut row = Row {
                    cells: Vec::new(),
                    origin: model.origin.clone(),
                };
                for (k, (c, s)) in model.cells.iter().zip(columns(&model)).enumerate() {
                    let mut cell = self.new_cell(c, &mut fresh);
                    if !ours(s) {
                        cell.v_merge = Some(VMerge::Continue);
                        let above = &mut t.rows[last].cells[k].v_merge;
                        *above = above.or(Some(VMerge::Restart));
                    }
                    row.cells.push(cell);
                }
                t.rows.insert(rect.rows.end, row);
            }
        }
        refresh_widths(&mut t);
        tidy_merges(&mut t);
        let after = self.cell_start(&t, rect.rows.start, span.start)?;
        Some(Plan::at(self.swap_table(rect.table, t, fresh), after))
    }

    /// Changes the markup of the chosen cells: `change` gets the cell's rows
    /// and columns, its row and its markup, and returns the new markup.
    fn plan_cells(
        &self,
        rect: &CellRect,
        change: impl Fn(&Range<usize>, &Range<usize>, usize, Option<&str>) -> Option<String>,
    ) -> Option<Vec<DocOp>> {
        let mut t = self.doc.table(rect.table)?.clone();
        let old = self.doc.table(rect.table)?;
        for r in 0..t.rows.len() {
            for k in 0..t.rows[r].cells.len() {
                let (rows, cols) = region(old, r, k);
                let origin = old.rows[r].cells[k].origin.as_deref();
                if let Some(new) = change(&rows, &cols, r, origin) {
                    t.rows[r].cells[k].origin = Some(Arc::from(new));
                }
            }
        }
        Some(self.swap_table(rect.table, t, Vec::new()))
    }

    fn plan_cell_property(&self, name: &str, new: &str) -> Option<Vec<DocOp>> {
        let rect = self.chosen_cells()?;
        let p = prefix(&self.doc);
        self.plan_cells(&rect, |_, cols, r, origin| {
            let of = ("tc", "tcPr");
            rect.covers(r, cols)
                .then(|| with_property(origin, &p, of, &CELL_ORDER, name, Some(new)))
        })
    }

    fn plan_borders(&self, what: CellBorders, pen: BorderPen) -> Option<Vec<DocOp>> {
        let rect = self.chosen_cells()?;
        let p = prefix(&self.doc);
        let markup = |side: &str, on: bool| match on {
            true => {
                let color = pen.color.map_or("auto".into(), |c| format!("{c:06X}"));
                let width = pen.width.clamp(2, 96);
                format!(
                    "<{p}{side} {p}val=\"single\" {p}sz=\"{width}\" {p}space=\"0\" {p}color=\"{color}\"/>"
                )
            }
            false => format!("<{p}{side} {p}val=\"nil\"/>"),
        };
        // Whether the line at `at` between two rows or columns is drawn,
        // taken away or left alone.
        let wanted = |at: usize, range: &Range<usize>, start: CellBorders, end: CellBorders| {
            use CellBorders::*;
            let side = if at == range.start {
                start
            } else if at == range.end {
                end
            } else if range.contains(&at) {
                Inside
            } else {
                return Option::None;
            };
            match what {
                None => Some(false),
                All => Some(true),
                Outside => (side != Inside).then_some(true),
                one => (side == one).then_some(true),
            }
        };
        self.plan_cells(&rect, |rows, cols, r, origin| {
            use CellBorders::{Bottom, Left, Right, Top};
            let in_rows = rect.rows.contains(&r);
            let in_cols = rect.cols.start <= cols.start && cols.end <= rect.cols.end;
            let row_line = |at: usize, real: bool| {
                (in_cols && real).then(|| wanted(at, &rect.rows, Top, Bottom))?
            };
            let col_line = |at: usize| in_rows.then(|| wanted(at, &rect.cols, Left, Right))?;
            let sides = [
                row_line(r, r == rows.start),
                col_line(cols.start),
                row_line(r + 1, r + 1 == rows.end),
                col_line(cols.end),
            ];
            if sides.iter().all(Option::is_none) {
                return None;
            }
            let now = origin.and_then(markup::root);
            let now = now.and_then(|c| c.child("tcPr")?.child("tcBorders"));
            let mut lines = now.map_or(String::new(), |b| b.inner.to_string());
            for (side, on) in SIDES.iter().zip(sides) {
                if let Some(on) = on {
                    lines =
                        markup::set(&lines, &SIDES, side, Some(&markup_line(&markup, side, on)));
                }
            }
            let new = format!("<{p}tcBorders>{lines}</{p}tcBorders>");
            let of = ("tc", "tcPr");
            Some(with_property(
                origin,
                &p,
                of,
                &CELL_ORDER,
                "tcBorders",
                Some(&new),
            ))
        })
    }

    /// Changes a property of the table the caret is in.
    fn plan_table_property(
        &self,
        table: BlockId,
        changes: &[(&str, Option<String>)],
    ) -> Option<Vec<DocOp>> {
        let mut t = self.doc.table(table)?.clone();
        let p = prefix(&self.doc);
        for (name, new) in changes {
            let of = ("tbl", "tblPr");
            let origin = t.origin.as_deref();
            let new = with_property(origin, &p, of, &TABLE_ORDER, name, new.as_deref());
            t.origin = Some(Arc::from(new));
        }
        Some(self.swap_table(table, t, Vec::new()))
    }

    /// The parts of its design table `t` shows, as bits.
    fn table_parts(t: &Table) -> Vec<TablePart> {
        let root = t.origin.as_deref().and_then(markup::root);
        let look = root.and_then(|r| r.child("tblPr")?.child("tblLook"));
        let val = look.as_ref().and_then(|l| l.attr("val"));
        let bits = val.and_then(|v| u32::from_str_radix(v, 16).ok());
        let bits = bits.unwrap_or(0x04A0);
        let shown = |part: &TablePart| {
            let (bit, name) = part.code();
            let on = match look.as_ref().and_then(|l| l.attr(name)) {
                Some(v) => matches!(v, "1" | "true" | "on"),
                None => bits & bit != 0,
            };
            on != (*part == TablePart::Bands)
        };
        TablePart::ALL.into_iter().filter(shown).collect()
    }

    /// The cell after or before the caret's, or `None` past the last or
    /// before the first.
    fn next_cell(&self, back: bool) -> Option<Option<(Pos, Pos)>> {
        let head = self.sel.head.block;
        let table = self.table_of(head)?;
        let Some(Container::Cell(c)) = self.doc.parent(head) else {
            return None;
        };
        let t = self.doc.table(table)?;
        let mut cells: Vec<&Cell> = t
            .rows
            .iter()
            .flat_map(|r| &r.cells)
            .filter(|c| c.v_merge != Some(VMerge::Continue))
            .collect();
        if back {
            cells.reverse();
        }
        let at = cells.iter().position(|x| x.id == c)?;
        Some(cells.get(at + 1).and_then(|c| {
            let mut paras = c
                .blocks
                .iter()
                .filter(|b| self.doc.paragraph(**b).is_some());
            let first = *paras.clone().next()?;
            let last = *paras.next_back()?;
            let end = Pos::new(last, self.para_text(last).len());
            Some((Pos::new(first, 0), end))
        }))
    }
}

/// The markup of one side; apart so that it can be named in a loop.
fn markup_line(of: &dyn Fn(&str, bool) -> String, side: &str, on: bool) -> String {
    of(side, on)
}

impl<S: Shaper> DocEditor<S> {
    fn table_step(&mut self, label: &str, plan: Option<Plan>) -> bool {
        let Some(plan) = plan.filter(|p| !p.ops.is_empty()) else {
            return false;
        };
        self.core.composition = None;
        self.history.end_merge();
        let done = self.run(label, None, plan).is_ok();
        self.history.end_merge();
        done
    }

    /// As [`Self::table_step`] with the selection kept.
    fn table_ops(&mut self, label: &str, ops: Option<Vec<DocOp>>) -> bool {
        let after = self.core.sel;
        self.table_step(label, ops.map(|ops| Plan::new(ops, after)))
    }

    /// Whether a table can go where the caret is.
    pub fn can_insert_table(&self) -> bool {
        let parent = self.core.doc.parent(self.core.sel.head.block);
        !matches!(parent, Some(Container::Cell(_)) | None)
    }

    /// Inserts a table as wide as the text at the caret.
    pub fn insert_table(&mut self, rows: usize, cols: usize) -> bool {
        let plan = self.core.plan_insert_table(rows, cols);
        self.table_step("Table", plan)
    }

    /// The table the caret is in.
    pub fn table_state(&self) -> Option<TableState> {
        let core = &self.core;
        let head = core.sel.head.block;
        let table = core.table_of(head)?;
        let t = core.doc.table(table)?;
        let root = t.origin.as_deref().and_then(markup::root);
        let style = root.and_then(|r| r.child("tblPr")?.child("tblStyle")?.attr("val"));
        Some(TableState {
            rows: t.rows.len(),
            columns: t.grid.len().max(1),
            several: core.cell_rect(core.sel.anchor.block, head).is_some(),
            parts: Core::<S>::table_parts(t),
            design: TableDesign::ALL.into_iter().find(|d| Some(d.id()) == style),
            repeats: t.rows.first().is_some_and(repeats),
        })
    }

    /// As many rows as are selected, above or below them.
    pub fn insert_rows(&mut self, below: bool) -> bool {
        let plan = self.core.plan_insert_rows(below);
        self.table_step("Insert rows", plan)
    }

    pub fn insert_columns(&mut self, right: bool) -> bool {
        let plan = self.core.plan_insert_columns(right);
        self.table_step("Insert columns", plan)
    }

    /// Sorts the selected rows, or all below the first, by the column with
    /// the caret.
    pub(super) fn sort_rows(&mut self, by: SortBy, falling: bool) -> bool {
        match self.core.plan_sort_rows(by, falling) {
            Some(plan) => plan.ops.is_empty() || self.table_step("Sort", Some(plan)),
            None => false,
        }
    }

    pub fn delete_rows(&mut self) -> bool {
        let plan = self.core.plan_delete_rows();
        self.table_step("Delete rows", plan)
    }

    pub fn delete_columns(&mut self) -> bool {
        let plan = self.core.plan_delete_columns();
        self.table_step("Delete columns", plan)
    }

    pub fn delete_table(&mut self) -> bool {
        let table = self.core.table_of(self.core.sel.head.block);
        let plan = table.and_then(|t| self.core.plan_delete_table(t));
        self.table_step("Delete table", plan)
    }

    pub fn merge_cells(&mut self) -> bool {
        let plan = self.core.plan_merge();
        self.table_step("Merge cells", plan)
    }

    /// Splits the caret's cell; 1 by 1 undoes a merge.
    pub fn split_cell(&mut self, cols: usize, rows: usize) -> bool {
        let plan = self.core.plan_split(cols, rows);
        self.table_step("Split cell", plan)
    }

    /// 0xRRGGBB, or `None` for no colour.
    pub fn set_cell_fill(&mut self, rgb: Option<u32>) -> bool {
        let p = prefix(&self.core.doc);
        let fill = rgb.map_or("auto".into(), |c| format!("{c:06X}"));
        let new = format!("<{p}shd {p}val=\"clear\" {p}color=\"auto\" {p}fill=\"{fill}\"/>");
        let ops = self.core.plan_cell_property("shd", &new);
        self.table_ops("Shading", ops)
    }

    pub fn set_cell_align(&mut self, align: VAlign) -> bool {
        let p = prefix(&self.core.doc);
        let val = match align {
            VAlign::Top => "top",
            VAlign::Middle => "center",
            VAlign::Bottom => "bottom",
        };
        let new = format!("<{p}vAlign {p}val=\"{val}\"/>");
        let ops = self.core.plan_cell_property("vAlign", &new);
        self.table_ops("Align cells", ops)
    }

    pub fn set_cell_borders(&mut self, what: CellBorders, pen: BorderPen) -> bool {
        let ops = self.core.plan_borders(what, pen);
        self.table_ops("Borders", ops)
    }

    /// The parts of its design that the table at the caret shows.
    pub fn shown_table_parts(&self) -> Vec<TablePart> {
        let core = &self.core;
        let table = core.table_of(core.sel.head.block);
        let table = table.and_then(|t| core.doc.table(t));
        table.map(Core::<S>::table_parts).unwrap_or_default()
    }

    pub fn set_table_design(&mut self, design: TableDesign) -> bool {
        let core = &self.core;
        let ops = core.table_of(core.sel.head.block).and_then(|t| {
            let p = prefix(&core.doc);
            let style = format!("<{p}tblStyle {p}val=\"{}\"/>", design.id());
            let mut ops: Vec<DocOp> = design.define(&core.doc).into_iter().collect();
            // Lines given to the table itself would hide those of the design.
            let changes = [("tblStyle", Some(style)), ("tblBorders", None)];
            ops.extend(core.plan_table_property(t, &changes)?);
            Some(ops)
        });
        self.table_ops("Table design", ops)
    }

    /// Shows a part of the table in its own way, or no longer.
    pub fn toggle_table_part(&mut self, part: TablePart) -> bool {
        let core = &self.core;
        let ops = core.table_of(core.sel.head.block).and_then(|id| {
            let mut parts = Core::<S>::table_parts(core.doc.table(id)?);
            match parts.iter().position(|p| *p == part) {
                Some(k) => drop(parts.remove(k)),
                None => parts.push(part),
            }
            let p = prefix(&core.doc);
            let mut bits = 0x400;
            let mut names = String::new();
            for part in TablePart::ALL {
                let (bit, name) = part.code();
                let on = parts.contains(&part) != (part == TablePart::Bands);
                bits |= if on { bit } else { 0 };
                names.push_str(&format!(" {p}{name}=\"{}\"", on as u8));
            }
            let look = format!("<{p}tblLook {p}val=\"{bits:04X}\"{names} {p}noVBand=\"1\"/>");
            core.plan_table_property(id, &[("tblLook", Some(look))])
        });
        self.table_ops("Table design", ops)
    }

    /// Shows the first row, or the first ones if several are chosen, again
    /// on every page, or no longer.
    pub fn toggle_repeated_rows(&mut self) -> bool {
        let on = !self.table_state().is_some_and(|s| s.repeats);
        let core = &self.core;
        let ops = core.chosen_cells().and_then(|rect| {
            let mut t = core.doc.table(rect.table)?.clone();
            let p = prefix(&core.doc);
            let new = on.then(|| format!("<{p}tblHeader/>"));
            let heads = match rect.rows.start {
                0 => rect.rows.end,
                _ => 1,
            };
            for (r, row) in t.rows.iter_mut().enumerate() {
                if (on && r < heads) || (!on && row.origin.is_some()) {
                    let of = ("tr", "trPr");
                    let origin = row.origin.as_deref();
                    let new = with_property(origin, &p, of, &[], "tblHeader", new.as_deref());
                    row.origin = Some(Arc::from(new));
                }
            }
            Some(core.swap_table(rect.table, t, Vec::new()))
        });
        self.table_ops("Repeat header rows", ops)
    }

    /// Gives every column of the table the same width.
    pub fn even_columns(&mut self) -> bool {
        let core = &self.core;
        let ops = core.table_of(core.sel.head.block).and_then(|id| {
            let mut t = core.doc.table(id)?.clone();
            let cols = column_count(&t);
            let total: Twips = t.grid.iter().sum();
            let total = if total > 0 {
                total
            } else {
                core.column_twips()
            };
            t.grid = vec![(total / cols as Twips).max(1); cols];
            refresh_widths(&mut t);
            Some(core.swap_table(id, t, Vec::new()))
        });
        self.table_ops("Even columns", ops)
    }

    /// Tab in a table: the next cell, a new row after the last one.
    /// Returns false outside tables.
    pub fn tab_cell(&mut self, back: bool) -> bool {
        match self.core.next_cell(back) {
            None => false,
            Some(Some((a, b))) => {
                self.select(Selection { anchor: a, head: b });
                true
            }
            Some(None) if back => true,
            Some(None) => {
                let first = |e: &Self| {
                    let t = e.core.table_of(e.core.sel.head.block)?;
                    let t = e.core.doc.table(t)?;
                    e.core.cell_start(t, t.rows.len() - 1, 0)
                };
                self.core.sel.anchor = self.core.sel.head;
                self.insert_rows(true);
                if let Some(p) = first(self) {
                    self.select(Selection { anchor: p, head: p });
                }
                true
            }
        }
    }

    // ---- Dragging column lines ----

    /// The line between columns near a point, for the mouse.
    pub fn column_line(&mut self, at: Point) -> Option<ColumnLine> {
        let (table, line) = self.seen(|e| {
            let y = e.core.view_top() + at.y as f64;
            e.core.column_line_at(at.x, y)
        })?;
        // One that is only proposed has no lines to move yet.
        let same = self.core.doc.table(table)? == self.shown_doc().table(table)?;
        same.then_some(ColumnLine { table, line })
    }

    /// Shows where a dragged line would go: x from the page's left edge.
    /// Returns where it is allowed to go.
    pub fn drag_column(&mut self, line: ColumnLine, x: f32) -> f32 {
        let x = self.column_target(line, x).unwrap_or(x);
        self.core.guide = Some(x);
        x
    }

    pub fn end_drag(&mut self) {
        self.core.guide = None;
    }

    /// The nearest place to `x` where both columns keep some width.
    fn column_target(&mut self, line: ColumnLine, x: f32) -> Option<f32> {
        let lines = self.core.column_lines(line.table)?;
        let least = LEAST_COLUMN as f32 / 15.0;
        let from = lines.get(line.line.checked_sub(1)?)? + least;
        let to = lines.get(line.line + 1).map_or(f32::MAX, |x| x - least);
        Some(x.min(to).max(from))
    }

    /// Moves the line between two columns to `x`; the table keeps its
    /// width, unless it is its last line.
    pub fn move_column(&mut self, line: ColumnLine, x: f32) -> bool {
        self.core.guide = None;
        let plan = self.column_target(line, x).and_then(|x| {
            let mut lines = self.core.column_lines(line.table)?;
            *lines.get_mut(line.line)? = x;
            let core = &self.core;
            let mut t = core.doc.table(line.table)?.clone();
            t.grid = lines
                .windows(2)
                .map(|w| ((w[1] - w[0]) * 15.0).round().max(1.0) as Twips)
                .collect();
            refresh_widths(&mut t);
            Some(core.swap_table(line.table, t, Vec::new()))
        });
        self.table_ops("Column width", plan)
    }
}
