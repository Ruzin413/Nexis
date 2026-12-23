//! Tables on the page: rows and cells, where they break across pages, and
//! painting them.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use ed_model::doc::{Block, BlockId, Container, Pos, Row, Table, VMerge};
use ed_render::{Color, Item as Paint, Point, Rect};
use ed_text::Shaper;

use super::columns::lowered;
use super::core::{Core, Geom, OPAQUE_HEIGHT};
use super::look::{self, CellLook, Edge, Place, TableLook, VAlign};
use super::notes::{NoteLines, fit_with_notes, hold};
use super::paint::{Key, Layers, SELECTION};
use super::para::{Pages, UNSEEN};
use super::runs::{self, twips};
use super::table_edit::CellRect;

/// How near to a line between columns the mouse takes hold of it.
const GRAB: f32 = 3.0;

#[derive(Clone, Debug)]
pub(crate) struct CellGeom {
    /// From the table's left edge.
    pub x: f32,
    pub w: f32,
    /// Grid columns it covers.
    pub columns: Range<usize>,
    /// The row whose cell this one is merged with, else its own.
    pub owner: usize,
    /// Rows it covers.
    pub rows: usize,
    /// Paragraphs and their tops, from the row's top.
    pub paras: Vec<(BlockId, f32)>,
    /// Blocks shown as boxes (nested tables, opaque blocks): top, height.
    pub boxes: Vec<(f32, f32, String)>,
    /// Height of the content with its margins.
    pub tall: f32,
}

#[derive(Clone, Debug)]
pub(crate) struct RowGeom {
    /// From the item's top, after placing on pages.
    pub top: f32,
    pub height: f32,
    pub cells: Vec<CellGeom>,
    /// The first row with a cell that reaches into this one.
    pub reach: usize,
    /// Broken across pages.
    pub split: bool,
    /// Then its piece on every page, top and bottom from the row's top.
    pub pieces: Vec<(f32, f32)>,
}

#[derive(Clone, Debug)]
pub(crate) struct TableGeom {
    pub rows: Vec<RowGeom>,
    /// Row, cell and place in the cell of every paragraph.
    pub places: HashMap<BlockId, (usize, usize, usize)>,
    pub look: Arc<TableLook>,
    /// The table's left edge from the column's.
    pub left: f32,
    /// Where each grid column starts, and the right edge.
    pub grid: Vec<f32>,
    /// Height of the rows repeated on every page.
    pub header: f32,
    /// The footnotes each row refers to; empty without any.
    pub feet: Vec<Vec<NoteLines>>,
}

impl TableGeom {
    /// Top left of a paragraph from the item's top and the column's left.
    pub fn place(&self, id: BlockId) -> (f32, f32) {
        let Some(&(r, c, p)) = self.places.get(&id) else {
            return (0.0, 0.0);
        };
        let cell = &self.rows[r].cells[c];
        let x = self.left + cell.x + self.look.cells[r][c].pad[3];
        (x, self.rows[r].top + cell.paras[p].1)
    }

    fn row_at(&self, y: f32) -> usize {
        self.rows
            .partition_point(|r| r.top <= y)
            .saturating_sub(1)
            .min(self.rows.len().saturating_sub(1))
    }

    /// Row and cell at a point from the item's top and the column's left.
    fn cell_at(&self, x: f32, y: f32) -> Option<(usize, usize)> {
        self.cell_in_row(self.row_at(y), x)
    }

    fn cell_in_row(&self, r: usize, x: f32) -> Option<(usize, usize)> {
        let x = x - self.left;
        let cells = &self.rows.get(r)?.cells;
        let k = cells.iter().rposition(|c| c.x <= x).unwrap_or(0);
        let cell = cells.get(k)?;
        if cell.owner == r {
            return Some((r, k));
        }
        let above = &self.rows[cell.owner].cells;
        let k = above
            .iter()
            .position(|c| c.columns.start == cell.columns.start)?;
        Some((cell.owner, k))
    }

    pub fn bottom(&self) -> f32 {
        self.rows.last().map_or(0.0, |r| r.top + r.height)
    }
}

/// Pages whose text starts lower, below a table's repeated rows.
/// Height of row `r` from its own cells and the rule set for it.
fn row_height(cells: &[CellGeom], r: usize, rule: Option<(f32, bool)>) -> f32 {
    let own = cells.iter().filter(|c| c.owner == r && c.rows == 1);
    let height = own.map(|c| c.tall).fold(8.0, f32::max);
    match rule {
        Some((h, true)) => h.max(UNSEEN),
        Some((h, false)) => height.max(h),
        None => height,
    }
}

/// Moves the content of a cell just filled to where it is aligned.
fn align_cell(rows: &mut [RowGeom], r: usize, c: usize, align: VAlign) {
    let cell = &rows[r].cells[c];
    if align == VAlign::Top {
        return;
    }
    let have: f32 = rows[r..r + cell.rows].iter().map(|r| r.height).sum();
    let free = (have - cell.tall).max(0.0);
    let down = if align == VAlign::Middle {
        free / 2.0
    } else {
        free
    };
    let cell = &mut rows[r].cells[c];
    cell.paras.iter_mut().for_each(|p| p.1 += down);
    cell.boxes.iter_mut().for_each(|b| b.0 += down);
}

/// Column widths in pixels for a table in a column `width` wide.
fn column_widths(t: &Table, width: f32) -> Vec<f32> {
    let cols = look::column_count(t);
    let mut grid: Vec<f32> = (0..cols)
        .map(|k| t.grid.get(k).map_or(0.0, |w| twips(*w).max(0.0)))
        .collect();
    let sum: f32 = grid.iter().sum();
    if sum <= 1.0 || grid.iter().any(|w| *w <= 0.0) {
        grid = vec![width / cols as f32; cols];
    } else if sum > width + 16.0 {
        // Word lets a table stick out by a cell's margins, no further here.
        for w in &mut grid {
            *w *= width / sum;
        }
    }
    grid
}

impl<S: Shaper> Core<S> {
    /// The height set for a row, which is none for a row that is not shown.
    fn row_rule(&self, row: &Row, rule: Option<(f32, bool)>) -> Option<(f32, bool)> {
        match self.markup.hides_row(row) {
            true => Some((UNSEEN, true)),
            false => rule.map(|(h, exact)| (h.max(1.0), exact)),
        }
    }

    /// The table `block` is in, if that has a place on the page.
    pub(crate) fn table_of(&self, block: BlockId) -> Option<BlockId> {
        match self.doc.parent(block)? {
            Container::Cell(c) => self
                .doc
                .cell_table(c)
                .filter(|t| self.item_of(*t).is_some_and(|i| self.items[i].id == *t)),
            _ => None,
        }
    }

    pub(crate) fn table_look(&mut self, id: BlockId, t: &Table) -> Arc<TableLook> {
        if let Some(l) = self.looks.get(&id) {
            return l.clone();
        }
        let l = Arc::new(TableLook::of(&self.doc, t));
        self.looks.insert(id, l.clone());
        l
    }

    pub(crate) fn layout_table(&mut self, i: usize, width: f32, shown: (usize, usize)) {
        let id = self.items[i].id;
        let Some(t) = self.doc.table(id).cloned() else {
            return;
        };
        let look = self.table_look(id, &t);
        let widths = column_widths(&t, width);
        let mut grid = Vec::with_capacity(widths.len() + 1);
        let mut x = 0.0;
        for w in &widths {
            grid.push(x);
            x += w;
        }
        grid.push(x);
        let left = match look.place {
            Place::Left(_) if x > width => (width - x) / 2.0,
            Place::Left(indent) => indent,
            Place::Center => (width - x) / 2.0,
            Place::Right => width - x,
        };
        let cols = widths.len();
        // For every grid column the row its merged cell began in.
        let mut open: Vec<usize> = vec![usize::MAX; cols];
        let mut rows: Vec<RowGeom> = Vec::with_capacity(t.rows.len());
        for (r, row) in t.rows.iter().enumerate() {
            let mut cells = Vec::with_capacity(row.cells.len());
            let mut reach = r;
            for ((c, start), cell_look) in
                row.cells.iter().zip(look::columns(row)).zip(&look.cells[r])
            {
                let start = start.min(cols - 1);
                let end = (start + c.span.max(1) as usize).min(cols);
                let owner = match c.v_merge {
                    Some(VMerge::Continue) if open[start] != usize::MAX => open[start],
                    _ => r,
                };
                let begins = if c.v_merge.is_some() {
                    owner
                } else {
                    usize::MAX
                };
                open[start..end].fill(begins);
                reach = reach.min(owner);
                let mut cell = CellGeom {
                    x: grid[start],
                    w: (grid[end] - grid[start]).max(8.0),
                    columns: start..end,
                    owner,
                    rows: 1,
                    paras: Vec::new(),
                    boxes: Vec::new(),
                    tall: 0.0,
                };
                if owner != r {
                    if let Some(first) = rows[owner]
                        .cells
                        .iter_mut()
                        .find(|c| c.columns.start == start)
                    {
                        first.rows = r + 1 - owner;
                    }
                    cells.push(cell);
                    continue;
                }
                self.fill_cell(&mut cell, &c.blocks, &look, cell_look, shown);
                cells.push(cell);
            }
            rows.push(RowGeom {
                top: 0.0,
                height: 0.0,
                cells,
                reach,
                split: false,
                pieces: Vec::new(),
            });
        }
        // What a merged cell needs beyond its rows goes to its last row.
        for r in 0..rows.len() {
            let mut extra = 0.0f32;
            let rule = self.row_rule(&t.rows[r], look.rows[r].height);
            rows[r].height = row_height(&rows[r].cells, r, rule);
            // Every row above has its height by now, so this one knows what
            // is left for cells that end here.
            for k in 0..rows[r].cells.len() {
                let c = &rows[r].cells[k];
                let (owner, start) = (c.owner, c.columns.start);
                let above = &rows[owner].cells;
                let Some(o) = above.iter().position(|c| c.columns.start == start) else {
                    continue;
                };
                if above[o].rows == 1 || owner + above[o].rows != r + 1 {
                    continue;
                }
                let have: f32 = rows[owner..=r].iter().map(|r| r.height).sum();
                extra = extra.max(rows[owner].cells[o].tall - have);
            }
            rows[r].height += extra;
        }
        let mut places = HashMap::new();
        for r in 0..rows.len() {
            for c in 0..rows[r].cells.len() {
                align_cell(&mut rows, r, c, look.cells[r][c].v_align);
                for (p, (b, _)) in rows[r].cells[c].paras.iter().enumerate() {
                    places.insert(*b, (r, c, p));
                }
            }
        }
        let header = rows[..look.headers].iter().map(|r| r.height).sum();
        self.items[i].geom = Some(Geom::Table(Box::new(TableGeom {
            rows,
            places,
            look,
            left,
            grid,
            header,
            feet: Vec::new(),
        })));
        self.items[i].flowed_at = None;
        self.items[i].width = width;
    }

    /// Lays out the blocks of a cell below each other, from the row's top.
    fn fill_cell(
        &mut self,
        cell: &mut CellGeom,
        blocks: &[BlockId],
        look: &TableLook,
        cell_look: &CellLook,
        shown: (usize, usize),
    ) {
        let pad = cell_look.pad;
        let inner = (cell.w - pad[1] - pad[3]).max(4.0);
        let under = &look.under[cell_look.under];
        cell.paras.clear();
        cell.boxes.clear();
        let mut y = pad[0];
        let mut above = 0.0;
        let mut before = None;
        for (k, b) in blocks.iter().enumerate() {
            if self.doc.paragraph(*b).is_some() {
                self.ensure_para(*b, inner, shown, Some(under));
                let next = blocks.get(k + 1).copied();
                let ties = self.space_between(*b, before, next, above);
                let l = self.layouts.get_mut(b).expect("laid out above");
                l.set_ties(ties);
                above = l.after;
                before = Some(*b);
                let h = if l.flowed_at.is_some_and(|f| f.1 == Pages::ENDLESS) {
                    l.height
                } else {
                    l.flow(0.0, &Pages::ENDLESS)
                };
                cell.paras.push((*b, y));
                y += h;
            } else {
                let label = match self.doc.block(*b) {
                    Some(Block::Table(_)) => "table".to_string(),
                    Some(Block::Opaque(o)) => runs::opaque_label(&o.kind, &o.text),
                    _ => String::new(),
                };
                cell.boxes.push((y, OPAQUE_HEIGHT, label));
                y += OPAQUE_HEIGHT;
                above = 0.0;
            }
        }
        cell.tall = y + pad[2];
    }

    /// Lays out again the rows of table item `i` that hold `edited`. When it
    /// returns false the whole table must be laid out.
    pub(crate) fn layout_rows_of(
        &mut self,
        i: usize,
        edited: &[BlockId],
        shown: (usize, usize),
    ) -> bool {
        let Some(Geom::Table(g)) = &self.items[i].geom else {
            return false;
        };
        let rows = edited.iter().map(|b| g.places.get(b).map(|p| p.0));
        let Some(mut rows) = rows.collect::<Option<Vec<usize>>>() else {
            return false;
        };
        rows.sort_unstable();
        rows.dedup();
        self.layout_rows(i, rows, shown)
    }

    /// The same for the given rows, which are whole afterwards.
    pub(crate) fn layout_rows(
        &mut self,
        i: usize,
        rows: Vec<usize>,
        shown: (usize, usize),
    ) -> bool {
        if rows.is_empty() {
            return true;
        }
        let Some(Geom::Table(mut g)) = self.items[i].geom.take() else {
            return false;
        };
        let id = self.items[i].id;
        let mut moved = false;
        for r in rows {
            match self.layout_row(&mut g, id, r, shown) {
                Some(m) => moved |= m || self.fits_above(&g, i, r),
                None => return false,
            }
        }
        if moved {
            let headers = &g.rows[..g.look.headers];
            g.header = headers.iter().map(|r| r.height).sum();
            self.items[i].flowed_at = None;
        }
        self.items[i].geom = Some(Geom::Table(g));
        true
    }

    /// Lays out row `r` again and says whether its height is another. `None`
    /// when more than the row changes.
    fn layout_row(
        &mut self,
        g: &mut TableGeom,
        table: BlockId,
        r: usize,
        shown: (usize, usize),
    ) -> Option<bool> {
        let look = g.look.clone();
        let mut merged = false;
        let mut same = true;
        for (c, cell) in g.rows[r].cells.iter_mut().enumerate() {
            merged |= cell.rows > 1 || cell.owner != r;
            if cell.owner != r {
                continue;
            }
            let row = self.doc.table(table)?.rows.get(r)?;
            let blocks = row.cells.get(c)?.blocks.clone();
            let before: Vec<BlockId> = cell.paras.iter().map(|p| p.0).collect();
            let tall = cell.tall;
            self.fill_cell(cell, &blocks, &look, &look.cells[r][c], shown);
            if !cell.paras.iter().map(|p| p.0).eq(before) {
                return None;
            }
            same &= cell.tall == tall;
        }
        let row = &mut g.rows[r];
        let height = match (merged, same) {
            (true, false) => return None,
            (true, true) => row.height,
            _ => {
                let of = self.doc.table(table)?.rows.get(r)?;
                row_height(&row.cells, r, self.row_rule(of, look.rows[r].height))
            }
        };
        let moved = row.split || row.height != height;
        row.height = height;
        row.split = false;
        for (c, cell) in look.cells[r].iter().enumerate() {
            align_cell(&mut g.rows, r, c, cell.v_align);
        }
        Some(moved)
    }

    /// Whether row `r`, which went whole to the next page, could begin right
    /// below the row before it by now: at the same height the first lines of
    /// its cells may have moved up.
    fn fits_above(&self, g: &TableGeom, i: usize, r: usize) -> bool {
        let Some((y, pages)) = self.items[i].flowed_at else {
            return false;
        };
        let above = r.checked_sub(1).map(|r| &g.rows[r]);
        let end = above.map_or(0.0, |r| r.top + r.height);
        g.rows[r].top > end + 0.5 && self.starts_fit(g, r, y + f64::from(end), &pages)
    }

    /// The footnotes every row of a table refers to.
    pub(crate) fn row_feet(&mut self, i: usize, column: f32) -> Vec<Vec<NoteLines>> {
        if self.note_refs.is_empty() {
            return Vec::new();
        }
        let Some(Geom::Table(g)) = &self.items[i].geom else {
            return Vec::new();
        };
        let rows = g.rows.len();
        let blocks = self.note_refs.iter().map(|r| r.1);
        let mut places: Vec<_> = blocks
            .filter_map(|b| Some((*g.places.get(&b)?, b)))
            .collect();
        places.sort_unstable();
        places.dedup();
        let mut out = Vec::new();
        for ((r, ..), b) in places {
            let feet = self.feet(b, column);
            if !feet.is_empty() {
                out.resize(rows, Vec::new());
                out[r].extend(feet.into_iter().map(|f| f.1));
            }
        }
        out
    }

    /// Places the rows on pages and returns the table's height.
    pub(crate) fn flow_table(&mut self, i: usize, y: f64, pages: Pages) -> f32 {
        let Some(Geom::Table(mut g)) = self.items[i].geom.take() else {
            return 1.0;
        };
        let text = pages.height - pages.top - pages.bottom;
        if g.header as f64 > text * 0.6 {
            g.header = 0.0;
        }
        self.items[i].flowed_at = Some((y, pages));
        let mut held = pages;
        let mut cur = y;
        for r in 0..g.rows.len() {
            let notes = g.feet.get(r).cloned().unwrap_or_default();
            let below = if r < g.look.headers { 0.0 } else { g.header };
            let pages = &lowered(held, below);
            let height = g.rows[r].height as f64;
            let mut with = *pages;
            let fitted = fit_with_notes(&mut with, cur, height, &notes);
            let crosses = pages.fit(cur, height) > cur;
            let merged = g.rows[r].cells.iter().any(|c| c.rows > 1 || c.owner != r);
            let too_tall = {
                let p = pages.page_of(fitted);
                fitted + height > pages.text_bottom(p) + 0.5
            };
            let may_split = !merged
                && r >= g.look.headers
                && g.look.rows[r].height.is_none_or(|h| !h.1)
                && (too_tall || crosses && !g.look.rows[r].whole);
            let top = if may_split && self.starts_fit(&g, r, cur, pages) {
                // The rest of the row goes on to the next page.
                self.split_row(&mut g, r, cur, pages);
                cur
            } else if may_split && too_tall {
                self.split_row(&mut g, r, fitted, pages);
                fitted
            } else {
                held.foot = with.foot;
                fitted
            };
            if g.rows[r].split && !notes.is_empty() {
                // Where the row ends.
                let end = top + g.rows[r].height as f64;
                let page = held.page_of(end - 1e-6);
                hold(&mut held, page, end, &notes);
            }
            g.rows[r].top = (top - y) as f32;
            cur = top + g.rows[r].height as f64;
        }
        self.items[i].geom = Some(Geom::Table(g));
        self.items[i].foot = held.foot;
        ((cur - y) as f32).max(1.0)
    }

    /// Whether every cell of row `r` can start at `top` on its page.
    fn starts_fit(&self, g: &TableGeom, r: usize, top: f64, pages: &Pages) -> bool {
        let bottom = pages.text_bottom(pages.page_of(top));
        g.rows[r].cells.iter().all(|c| {
            let first = c.paras.first().and_then(|(b, y)| {
                let line = self.layouts.get(b)?.lines.first()?;
                Some(y + line.top + line.height)
            });
            c.boxes.is_empty() && top + first.unwrap_or(0.0) as f64 <= bottom
        })
    }

    /// Lays the lines of row `r`, which starts at `top`, over the pages.
    fn split_row(&mut self, g: &mut TableGeom, r: usize, top: f64, pages: &Pages) {
        let mut end = top;
        for (cell, look) in g.rows[r].cells.iter_mut().zip(&g.look.cells[r]) {
            let mut y = top + look.pad[0] as f64;
            for (b, at) in &mut cell.paras {
                let Some(l) = self.layouts.get_mut(b) else {
                    continue;
                };
                *at = (y - top) as f32;
                y += l.flow(y, pages) as f64;
            }
            end = end.max(y + look.pad[2] as f64);
        }
        let row = &mut g.rows[r];
        row.height = (end - top) as f32;
        row.split = true;
        row.pieces = (pages.page_of(top)..=pages.page_of(end))
            .map(|p| (top.max(pages.text_top(p)), end.min(pages.text_bottom(p))))
            .filter(|(a, b)| b > a)
            .map(|(a, b)| ((a - top) as f32, (b - top) as f32))
            .collect();
    }

    /// The paragraph of table item `i` at a point from the item's top and
    /// the column's left, with the point from the paragraph's top left.
    pub(crate) fn table_hit(&self, i: usize, x: f32, y: f32) -> Option<(BlockId, f32, f32)> {
        let Some(Geom::Table(g)) = &self.items[i].geom else {
            return None;
        };
        let (r, c) = g.cell_at(x, y)?;
        let in_row = y - g.rows[r].top;
        let paras = &g.rows[r].cells[c].paras;
        let k = paras
            .partition_point(|(_, top)| *top <= in_row)
            .saturating_sub(1);
        let (b, top) = *paras.get(k)?;
        let left = g.left + g.rows[r].cells[c].x + g.look.cells[r][c].pad[3];
        Some((b, x - left, in_row - top))
    }

    /// The paragraph above or below the cell `block` is in, at `x` from the
    /// column's left; outside the table, `None`.
    pub(crate) fn beside_cell(&self, block: BlockId, down: bool, x: f32) -> Option<BlockId> {
        let i = self.item_of(block)?;
        let Some(Geom::Table(g)) = &self.items[i].geom else {
            return None;
        };
        let &(r, c, _) = g.places.get(&block)?;
        let next = if down {
            r + g.rows[r].cells[c].rows
        } else {
            r.checked_sub(1)?
        };
        let (r, c) = g.cell_in_row(next, x)?;
        let paras = &g.rows[r].cells[c].paras;
        let p = if down { paras.first() } else { paras.last() };
        p.map(|p| p.0)
    }

    /// The paragraph a caret coming from above or below enters table item
    /// `i` at.
    pub(crate) fn enter_table(&self, i: usize, down: bool, x: f32) -> Option<BlockId> {
        let Some(Geom::Table(g)) = &self.items[i].geom else {
            return None;
        };
        let row = if down {
            0
        } else {
            g.rows.len().checked_sub(1)?
        };
        let (r, c) = g.cell_in_row(row, x)?;
        let paras = &g.rows[r].cells[c].paras;
        let p = if down { paras.first() } else { paras.last() };
        p.map(|p| p.0)
    }

    /// The table and the line between its columns at a point: x from the
    /// page's left, absolute y. The line is given by the number of columns
    /// before it, at least one.
    pub(crate) fn column_line_at(&mut self, x: f32, y: f64) -> Option<(BlockId, usize)> {
        let (x, y) = self.to_text(x, y);
        let rel = y - self.base();
        if rel < 0.0 {
            return None;
        }
        let i = self.heights.find(rel);
        self.ensure_item(i);
        let (top, left) = (self.item_top(i), self.sheet(i).left);
        let Some(Geom::Table(g)) = &self.items[i].geom else {
            return None;
        };
        let (x, y) = (x - left - g.left, (y - top) as f32);
        if y > g.bottom() {
            return None;
        }
        let row = &g.rows[g.row_at(y)];
        row.cells
            .iter()
            .find(|c| (c.x + c.w - x).abs() <= GRAB)
            .map(|c| (self.items[i].id, c.columns.end))
    }

    /// Left edge, right edge and top of a table's column lines, x from the
    /// page's left.
    pub(crate) fn column_lines(&mut self, table: BlockId) -> Option<Vec<f32>> {
        let i = self.item_of(table)?;
        self.ensure_item(i);
        let left = self.sheet(i).left + self.to_page(self.item_top(i)).0;
        match &self.items[i].geom {
            Some(Geom::Table(g)) => Some(g.grid.iter().map(|x| left + g.left + x).collect()),
            _ => None,
        }
    }

    pub(crate) fn paint_table(
        &mut self,
        i: usize,
        view_top: f64,
        sel: Option<(Pos, Pos)>,
        active: bool,
        out: &mut Layers,
    ) {
        let Some(Geom::Table(g)) = self.items[i].geom.take() else {
            return;
        };
        let item_top = self.item_top(i);
        let sheet = self.sheet(i);
        let (seen, end_seen) = self.seen(view_top);
        let top = (seen - item_top) as f32;
        let first = g.row_at(top);
        let first = g.rows.get(first).map_or(0, |r| r.reach);
        let inside = |p: &Pos| g.places.contains_key(&p.block);
        let chosen = sel
            .filter(|(a, b)| inside(a) && inside(b))
            .and_then(|(a, b)| self.cell_rect(a.block, b.block));
        // Whole cells are marked instead of their text.
        let sel = sel.filter(|_| chosen.is_none());
        let sel = sel.map(|(a, b)| ((a, b), (self.key(a), self.key(b))));
        let at = sheet.left;
        for r in first..g.rows.len() {
            let row = &g.rows[r];
            if item_top + row.top as f64 > end_seen {
                break;
            }
            let y = item_top + row.top as f64;
            self.paint_row(&g, r, y, at, view_top, chosen.as_ref(), sel, active, out);
        }
        // The rows that every page starts with.
        if g.header > 0.0 && g.look.headers > 0 {
            let pages = sheet.pages;
            let end = item_top + g.bottom() as f64;
            let start = pages.page_of(item_top + g.rows[0].top as f64);
            let from = pages.page_of(seen).max(start + 1);
            let last = pages.page_of(end_seen.min(end - 1.0));
            for p in from..=last {
                // Long footnotes may leave no room for rows on a page.
                let row = &g.rows[g.row_at((pages.page_bottom(p) - item_top) as f32)];
                let top = pages.page_top(p) - item_top - f64::from(row.top);
                let ends = row
                    .pieces
                    .iter()
                    .map(|p| p.1)
                    .rfind(|y| f64::from(*y) > top);
                if f64::from(row.height) <= top || row.split && ends.is_none() {
                    continue;
                }
                let mut y = pages.text_top(p);
                for r in 0..g.look.headers {
                    self.paint_row(&g, r, y, at, view_top, None, None, false, out);
                    y += g.rows[r].height as f64;
                }
            }
        }
        self.items[i].geom = Some(Geom::Table(g));
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_row(
        &mut self,
        g: &TableGeom,
        r: usize,
        // Absolute top of the row.
        row_top: f64,
        // Left edge of the column.
        left: f32,
        view_top: f64,
        chosen: Option<&CellRect>,
        sel: Option<((Pos, Pos), (Key, Key))>,
        active: bool,
        out: &mut Layers,
    ) {
        let row = &g.rows[r];
        if row.height <= UNSEEN {
            return;
        }
        let whole = [(0.0, row.height)];
        let pieces = if row.split { &row.pieces[..] } else { &whole };
        for (cell, look) in row.cells.iter().zip(&g.look.cells[r]) {
            let x = left + g.left + cell.x;
            let selected = chosen.is_some_and(|s| s.covers(r, &cell.columns));
            // All of a merged cell has the colour of its first row.
            let own = &g.rows[cell.owner].cells;
            let own = own
                .iter()
                .position(|c| c.columns.start == cell.columns.start);
            let fill = own.map_or(look.fill, |k| g.look.cells[cell.owner][k].fill);
            let first = cell.paras.first().and_then(|p| self.doc.parent(p.0));
            let tracked = match first {
                Some(Container::Cell(c)) => self.doc.cell(c),
                _ => None,
            };
            let tracked = tracked.filter(|c| !self.printing && c.tracked.is_some());
            let fill = tracked.and_then(|c| self.markup.cell_color(c)).or(fill);
            for (y0, y1) in pieces {
                let y = (row_top - view_top) as f32 + y0;
                let rect = Rect::new(x, y, cell.w, y1 - y0);
                if let Some(fill) = fill {
                    out.back.push(Paint::Rect {
                        rect,
                        color: Color((fill << 8) | 0xFF),
                    });
                }
                if selected {
                    out.select.push(Paint::Rect {
                        rect,
                        color: SELECTION,
                    });
                }
                paint_edges(rect, &look.edges, &mut out.lines);
            }
            if cell.owner != r {
                continue;
            }
            let px = x + look.pad[3];
            for (b, py) in &cell.paras {
                let y = row_top + *py as f64;
                let (sel, keys) = (sel.map(|s| s.0), sel.map(|s| s.1));
                self.paint_para(*b, px, y, view_top, sel, keys, active, out);
            }
            for (by, bh, label) in &cell.boxes {
                let r = Rect {
                    x: px,
                    y: (row_top - view_top) as f32 + by,
                    w: (cell.w - look.pad[1] - look.pad[3]).max(4.0),
                    h: *bh - 2.0,
                };
                self.paint_box(r, label, out);
            }
        }
    }
}

fn paint_edges(rect: Rect, edges: &[Option<Edge>; 4], out: &mut Vec<Paint>) {
    let Rect { x, y, w, h } = rect;
    let ends = [
        (x, y, x + w, y),
        (x + w, y, x + w, y + h),
        (x, y + h, x + w, y + h),
        (x, y, x, y + h),
    ];
    for (edge, (x0, y0, x1, y1)) in edges.iter().zip(ends) {
        let Some(e) = edge else { continue };
        let mut line = |d: f32| {
            let (dx, dy) = if x0 == x1 { (d, 0.0) } else { (0.0, d) };
            out.push(Paint::Line {
                from: Point {
                    x: x0 + dx,
                    y: y0 + dy,
                },
                to: Point {
                    x: x1 + dx,
                    y: y1 + dy,
                },
                width: e.width,
                color: Color((e.color << 8) | 0xFF),
            });
        };
        if e.double {
            line(-e.width);
            line(e.width);
        } else {
            line(0.0);
        }
    }
}
