//! What the tabs of a table do: its style, the fill and the lines of cells,
//! merging and splitting, sizes, and selecting several cells.

use ed_model::doc::{Color, Emu};
use ed_model::slides::{
    BodyProps, Fill, Outline, SlideCell, SlideError, SlidePara, SlideTable, TextAnchor, TextLoc,
};
use ed_render::{Item, Point, Scale};
use ed_text::Shaper;

use crate::editor::{SlideEditor, View};
use crate::table::{MIN_COLUMN, table_ops};
use crate::textedit::SELECTION;

/// Options of a table style, as named in the file.
pub const HEADER_ROW: &str = "firstRow";
pub const TOTAL_ROW: &str = "lastRow";
pub const FIRST_COLUMN: &str = "firstCol";
pub const LAST_COLUMN: &str = "lastCol";
pub const BANDED_ROWS: &str = "bandRow";
pub const BANDED_COLUMNS: &str = "bandCol";

/// Rows and columns, the last ones included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cells {
    pub top: usize,
    pub bottom: usize,
    pub left: usize,
    pub right: usize,
}

impl Cells {
    fn of(a: (usize, usize), b: (usize, usize)) -> Cells {
        Cells {
            top: a.0.min(b.0),
            bottom: a.0.max(b.0),
            left: a.1.min(b.1),
            right: a.1.max(b.1),
        }
    }

    fn all(t: &SlideTable) -> Cells {
        Cells {
            top: 0,
            bottom: t.rows.len().saturating_sub(1),
            left: 0,
            right: t.columns.len().saturating_sub(1),
        }
    }

    pub fn holds(&self, (r, c): (usize, usize)) -> bool {
        (self.top..=self.bottom).contains(&r) && (self.left..=self.right).contains(&c)
    }

    fn places(&self) -> impl Iterator<Item = (usize, usize)> + use<> {
        let across = self.left..=self.right;
        (self.top..=self.bottom).flat_map(move |r| across.clone().map(move |c| (r, c)))
    }

    /// Grown so that it holds merged cells whole.
    fn whole(mut self, t: &SlideTable) -> Cells {
        loop {
            let before = self;
            for (r, c) in before.places() {
                let (top, left) = owner(t, (r, c));
                let Some(o) = t.cell(top, left) else { continue };
                self.top = self.top.min(top);
                self.left = self.left.min(left);
                self.bottom = self.bottom.max(top + o.row_span as usize - 1);
                self.right = self.right.max(left + o.grid_span as usize - 1);
            }
            let edge = Cells::all(t);
            self.bottom = self.bottom.min(edge.bottom);
            self.right = self.right.min(edge.right);
            if self == before {
                return self;
            }
        }
    }
}

/// The cell that shows at a place: itself, or the merged one covering it.
pub(crate) fn owner(t: &SlideTable, at: (usize, usize)) -> (usize, usize) {
    let (mut r, mut c) = at;
    while r > 0 && t.cell(r, c).is_some_and(|x| x.v_merge) {
        r -= 1;
    }
    while c > 0 && t.cell(r, c).is_some_and(|x| x.h_merge) {
        c -= 1;
    }
    (r, c)
}

/// Which lines of the selected cells change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellSides {
    All,
    Outside,
    Inside,
    Top,
    Bottom,
    Left,
    Right,
    InsideAcross,
    InsideDown,
}

/// What the tabs show of the table.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TableState {
    pub style: Option<String>,
    pub options: Vec<String>,
    pub rows: usize,
    pub columns: usize,
    /// Of the first selected cell.
    pub row_height: Emu,
    pub column_width: Emu,
    /// 0xRRGGBB
    pub fill: Option<u32>,
    pub can_merge: bool,
    pub can_split: bool,
    /// The place of the table's box.
    pub width: Emu,
    pub height: Emu,
}

/// Puts the texts of all cells into the first one and spreads that over the
/// others.
fn merge(t: &mut SlideTable, at: Cells) {
    let mut paras: Vec<SlidePara> = Vec::new();
    for (r, c) in at.places() {
        let cell = &t.rows[r].cells[c];
        if !cell.h_merge && !cell.v_merge && !cell.text.to_plain().is_empty() {
            paras.extend(cell.text.paragraphs.iter().cloned());
        }
    }
    let (down, across) = (
        (at.bottom - at.top + 1) as u32,
        (at.right - at.left + 1) as u32,
    );
    for (r, c) in at.places() {
        let first = (r, c) == (at.top, at.left);
        let cell = &mut t.rows[r].cells[c];
        cell.h_merge = c > at.left;
        cell.v_merge = r > at.top;
        cell.grid_span = if c == at.left { across } else { 1 };
        cell.row_span = if r == at.top { down } else { 1 };
        if first {
            if !paras.is_empty() {
                cell.text.paragraphs = std::mem::take(&mut paras);
            }
        } else {
            empty(cell);
        }
    }
}

/// Takes the text out; the letters typed there next look the same.
fn empty(cell: &mut SlideCell) {
    let first = cell.text.paragraphs.first();
    cell.text.paragraphs = vec![SlidePara {
        text: Default::default(),
        format: first.map(|p| p.format.clone()).unwrap_or_default(),
        end: first.map(|p| p.end.clone()).unwrap_or_default(),
    }];
}

/// Sizes of `n` parts of `all`, as equal as whole numbers can be.
fn shares(all: usize, n: usize) -> impl Iterator<Item = usize> {
    (0..n).map(move |i| all / n + usize::from(i < all % n))
}

/// Divides the column `at` into `n`; cells of other rows stay one cell.
fn divide_column(t: &mut SlideTable, at: usize, n: usize) {
    for r in 0..t.rows.len() {
        let mut first = at;
        while first > 0 && t.rows[r].cells[first].h_merge {
            first -= 1;
        }
        let row = &mut t.rows[r].cells;
        row[first].grid_span += n as u32 - 1;
        let mut more = row[at].clone();
        empty(&mut more);
        more.h_merge = true;
        more.grid_span = 1;
        for _ in 1..n {
            row.insert(at + 1, more.clone());
        }
    }
    let width = t.columns[at];
    t.columns[at] = (width / n as Emu).max(1);
    for _ in 1..n {
        t.columns.insert(at + 1, (width / n as Emu).max(1));
    }
}

/// Divides the row `at` into `n`; cells of other columns stay one cell.
fn divide_row(t: &mut SlideTable, at: usize, n: usize) {
    for c in 0..t.columns.len() {
        let mut first = at;
        while first > 0 && t.rows[first].cells[c].v_merge {
            first -= 1;
        }
        t.rows[first].cells[c].row_span += n as u32 - 1;
    }
    let mut more = t.rows[at].clone();
    more.height = (more.height / n as Emu).max(1);
    t.rows[at].height = more.height;
    for cell in &mut more.cells {
        empty(cell);
        cell.v_merge = true;
        cell.row_span = 1;
    }
    for _ in 1..n {
        t.rows.insert(at + 1, more.clone());
    }
}

/// Makes `rows` by `columns` cells of one.
fn split(t: &mut SlideTable, (r, c): (usize, usize), rows: usize, columns: usize) {
    // Spans in files can go over the edge.
    let (below, right) = (t.rows.len() - r, t.columns.len() - c);
    let across = (t.rows[r].cells[c].grid_span as usize).min(right);
    if across < columns {
        divide_column(t, c + across - 1, columns - across + 1);
    }
    let down = (t.rows[r].cells[c].row_span as usize).min(below);
    if down < rows {
        divide_row(t, r + down - 1, rows - down + 1);
    }
    let whole = t.rows[r].cells[c].clone();
    let (down, across) = (down.max(rows), across.max(columns));
    let mut top = r;
    for h in shares(down, rows) {
        let mut left = c;
        for w in shares(across, columns) {
            for y in top..top + h {
                for x in left..left + w {
                    let cell = &mut t.rows[y].cells[x];
                    let text = std::mem::take(&mut cell.text);
                    *cell = SlideCell {
                        text,
                        grid_span: if x == left { w as u32 } else { 1 },
                        row_span: if y == top { h as u32 } else { 1 },
                        h_merge: x > left,
                        v_merge: y > top,
                        ..whole.clone()
                    };
                }
            }
            left += w;
        }
        top += h;
    }
}

impl<S: Shaper> SlideEditor<S> {
    /// Anchor and head of several cells selected in the current table.
    pub fn cell_selection(&self) -> Option<[(usize, usize); 2]> {
        let v = &self.deck.view;
        v.cells.filter(|_| v.text.is_none())
    }

    /// Selects the cells between two, or puts the caret in when it is one.
    pub fn select_cells(&mut self, table: TextLoc, to: (usize, usize)) {
        let Some(from) = table.cell else { return };
        if from == to {
            if self.cell_selection().is_some() {
                self.edit_text_at(table.at(0, 0));
            }
            return;
        }
        self.deck.view = View {
            slide: Some(table.slide),
            shapes: vec![table.shape],
            text: None,
            cells: Some([from, to]),
        };
        self.reset_typing();
    }

    /// The cells a command is for: the selected ones, the one with the caret,
    /// or all.
    pub fn target_cells(&self) -> Option<Cells> {
        let (id, caret) = self.current_table()?;
        let t = self.deck.pres.shape(self.deck.view.slide?, id)?.table()?;
        t.cell(0, 0)?;
        let at = match (self.cell_selection(), caret) {
            (Some([a, b]), _) => Cells::of(a, b),
            (None, Some(c)) => Cells::of(c, c),
            (None, None) => Cells::all(t),
        };
        Some(at.whole(t))
    }

    fn table(&self) -> Option<&SlideTable> {
        let (id, _) = self.current_table()?;
        self.deck.pres.shape(self.deck.view.slide?, id)?.table()
    }

    pub fn table_state(&self) -> Option<TableState> {
        let (t, at) = (self.table()?, self.target_cells()?);
        let slide = self.deck.view.slide?;
        let (id, caret) = self.current_table()?;
        let place = self.deck.pres.shape_transform(slide, id)?;
        let first = t.cell(at.top, at.left)?;
        let one = at.whole(t) == Cells::of((at.top, at.left), (at.top, at.left)).whole(t);
        Some(TableState {
            style: t.style.clone(),
            options: t.options.clone(),
            rows: t.rows.len(),
            columns: t.columns.len(),
            row_height: t.rows.get(at.top)?.height,
            column_width: *t.columns.get(at.left)?,
            fill: match &first.fill {
                Some(Fill::Solid(c)) => Some(self.deck.pres.rgb(slide, c)),
                _ => None,
            },
            can_merge: !one && self.cell_selection().is_some(),
            can_split: one && (caret.is_some() || self.cell_selection().is_some()),
            width: place.width,
            height: place.height,
        })
    }

    /// Changes the current table; the selection stays where `to` puts it.
    fn change_table(
        &mut self,
        label: &str,
        change: impl FnOnce(&mut SlideTable, Cells),
    ) -> Result<(), SlideError> {
        let (Some(slide), Some((id, _)), Some(at)) = (
            self.deck.view.slide,
            self.current_table(),
            self.target_cells(),
        ) else {
            return Ok(());
        };
        let place = self.deck.pres.shape_transform(slide, id);
        let (Some(old), Some(place)) = (self.table(), place) else {
            return Ok(());
        };
        let mut t = old.clone();
        change(&mut t, at);
        if t == *old {
            return Ok(());
        }
        let caret = self.current_table().and_then(|t| t.1);
        let caret = caret.map(|c| {
            let last = (t.rows.len() - 1, t.columns.len() - 1);
            owner(&t, (c.0.min(last.0), c.1.min(last.1)))
        });
        let same = self.deck.view.text.filter(|(a, _)| a.loc.cell == caret);
        let cells = self.cell_selection();
        let cells = cells.filter(|c| c.iter().all(|c| t.cell(c.0, c.1).is_some()));
        self.history.end_merge();
        self.edit(
            label,
            None,
            table_ops(slide, id, place, t),
            move |pres, v| {
                let start = caret.map(|(r, c)| TextLoc::cell(slide, id, r, c).at(0, 0));
                let good = |(a, h): &(_, _)| {
                    pres.check_text_pos(*a).is_ok() && pres.check_text_pos(*h).is_ok()
                };
                View {
                    text: same.filter(good).or(start.map(|s| (s, s))),
                    cells,
                    ..v.clone()
                }
            },
        )?;
        self.reset_typing();
        Ok(())
    }

    /// A style of the gallery by its id, or no style. What cells have
    /// themselves stays.
    pub fn set_table_style(&mut self, id: Option<&str>) -> Result<(), SlideError> {
        self.change_table("Table Style", |t, _| t.style = id.map(str::to_string))
    }

    /// Turns a part of the style on or off: a header row, bands, ...
    pub fn toggle_table_option(&mut self, name: &str) -> Result<(), SlideError> {
        self.change_table("Table Style Options", |t, _| {
            crate::table::toggle(&mut t.options, name);
        })
    }

    /// `None`: no fill. The style's own comes back with
    /// [`Self::clear_cells`].
    pub fn set_cell_fill(&mut self, color: Option<Color>) -> Result<(), SlideError> {
        self.change_table("Shading", |t, at| {
            for (r, c) in at.places() {
                t.rows[r].cells[c].fill = Some(match &color {
                    Some(c) => Fill::Solid(c.clone()),
                    None => Fill::None,
                });
            }
        })
    }

    /// Lets the style decide again about fills and lines.
    pub fn clear_cells(&mut self) -> Result<(), SlideError> {
        self.change_table("Clear Cell Formats", |t, at| {
            for (r, c) in at.places() {
                let cell = &mut t.rows[r].cells[c];
                cell.fill = None;
                cell.lines = Default::default();
            }
        })
    }

    /// `None` takes the lines away.
    pub fn set_cell_lines(
        &mut self,
        sides: CellSides,
        line: Option<Outline>,
    ) -> Result<(), SlideError> {
        use CellSides as S;
        let line = line.unwrap_or(Outline {
            fill: Some(Fill::None),
            ..Outline::default()
        });
        self.change_table("Borders", |t, at| {
            let rows = t.rows.len();
            let columns = t.columns.len();
            // The line above row `r`, on both cells that touch it.
            for r in at.top..=at.bottom + 1 {
                let edge = r == at.top || r == at.bottom + 1;
                let wanted = match sides {
                    S::All => true,
                    S::Outside => edge,
                    S::Inside | S::InsideAcross => !edge,
                    S::Top => r == at.top,
                    S::Bottom => r == at.bottom + 1,
                    _ => false,
                };
                for c in at.left..=at.right {
                    let merged = r < rows && !edge && t.rows[r].cells[c].v_merge;
                    if !wanted || merged {
                        continue;
                    }
                    if r < rows {
                        t.rows[r].cells[c].lines.top = Some(line.clone());
                    }
                    if let Some(above) = r.checked_sub(1) {
                        t.rows[above].cells[c].lines.bottom = Some(line.clone());
                    }
                }
            }
            for c in at.left..=at.right + 1 {
                let edge = c == at.left || c == at.right + 1;
                let wanted = match sides {
                    S::All => true,
                    S::Outside => edge,
                    S::Inside | S::InsideDown => !edge,
                    S::Left => c == at.left,
                    S::Right => c == at.right + 1,
                    _ => false,
                };
                for row in &mut t.rows[at.top..=at.bottom] {
                    let merged = c < columns && !edge && row.cells[c].h_merge;
                    if !wanted || merged {
                        continue;
                    }
                    if c < columns {
                        row.cells[c].lines.left = Some(line.clone());
                    }
                    if let Some(before) = c.checked_sub(1) {
                        row.cells[before].lines.right = Some(line.clone());
                    }
                }
            }
            // What shows of a merged cell is written on its first one.
            for (r, c) in at.places() {
                let cell = &t.rows[r].cells[c];
                if cell.h_merge || cell.v_merge {
                    continue;
                }
                let (down, across) = (cell.row_span as usize, cell.grid_span as usize);
                if (down, across) == (1, 1) {
                    continue;
                }
                let last = t.cell(r + down - 1, c + across - 1);
                let last = last.map(|l| l.lines.clone()).unwrap_or_default();
                let lines = &mut t.rows[r].cells[c].lines;
                lines.bottom = last.bottom;
                lines.right = last.right;
            }
        })
    }

    /// Takes the text out of the selected cells.
    pub(crate) fn empty_cells(&mut self) -> Result<(), SlideError> {
        self.change_table("Delete", |t, at| {
            for (r, c) in at.places() {
                empty(&mut t.rows[r].cells[c]);
            }
        })
    }

    /// The selected cells, marked.
    pub(crate) fn cells_overlay(&mut self, scale: f32, origin: Point) -> Vec<Item> {
        let (Some(slide), Some(at), Some((id, _))) = (
            self.cell_selection().and(self.deck.view.slide),
            self.target_cells(),
            self.current_table(),
        ) else {
            return Vec::new();
        };
        let index = self.deck.pres.slide_index(slide).unwrap_or(0);
        let Some(scene) = self.scene(index) else {
            return Vec::new();
        };
        let Some(b) = scene.shape(id) else {
            return Vec::new();
        };
        let picked = b.cells.iter().filter(|c| {
            let cell = c.loc.and_then(|l| l.cell);
            cell.is_some_and(|c| at.holds(c))
        });
        let items = picked.map(|c| Item::Rect {
            rect: c.frame,
            color: SELECTION,
        });
        let (dx, dy) = (origin.x, origin.y);
        Scale { s: scale, dx, dy }.items(&items.collect::<Vec<_>>())
    }

    pub fn merge_cells(&mut self) -> Result<(), SlideError> {
        let Some(at) = self.target_cells() else {
            return Ok(());
        };
        if self.cell_selection().is_none() || (at.top, at.left) == (at.bottom, at.right) {
            return Ok(());
        }
        let Some((id, _)) = self.current_table() else {
            return Ok(());
        };
        self.change_table("Merge Cells", merge)?;
        if let Some(slide) = self.deck.view.slide {
            self.edit_text_at(TextLoc::cell(slide, id, at.top, at.left).at(0, 0));
        }
        Ok(())
    }

    /// Makes `rows` by `columns` cells of the one with the caret.
    pub fn split_cell(&mut self, rows: usize, columns: usize) -> Result<(), SlideError> {
        let most = crate::table::MAX_SIDE;
        if rows == 0 || columns == 0 || rows > most || columns > most {
            return Ok(());
        }
        self.change_table("Split Cells", |t, at| {
            split(t, (at.top, at.left), rows, columns);
        })
    }

    /// How high the selected rows are; text makes them higher.
    pub fn set_row_height(&mut self, height: Emu) -> Result<(), SlideError> {
        self.change_table("Row Height", |t, at| {
            for row in &mut t.rows[at.top..=at.bottom] {
                row.height = height.max(0);
            }
        })
    }

    pub fn set_column_width(&mut self, width: Emu) -> Result<(), SlideError> {
        self.change_table("Column Width", |t, at| {
            t.columns[at.left..=at.right].fill(width.max(MIN_COLUMN));
        })
    }

    /// Rows of the same height, or else columns of the same width.
    pub fn even_cells(&mut self, rows: bool) -> Result<(), SlideError> {
        let label = if rows {
            "Distribute Rows"
        } else {
            "Distribute Columns"
        };
        // One cell stands for the whole table.
        let one = self.cell_selection().is_none();
        self.change_table(label, |t, at| {
            let at = if one { Cells::all(t) } else { at };
            if rows {
                let own = &mut t.rows[at.top..=at.bottom];
                let all: Emu = own.iter().map(|r| r.height).sum();
                let each = all / own.len() as Emu;
                own.iter_mut().for_each(|r| r.height = each);
            } else {
                let own = &mut t.columns[at.left..=at.right];
                let all: Emu = own.iter().sum();
                own.fill((all / own.len() as Emu).max(MIN_COLUMN));
            }
        })
    }

    /// The room between the text and the lines of the cell: left and right,
    /// top and bottom.
    pub fn set_cell_margins(&mut self, across: Emu, down: Emu) -> Result<(), SlideError> {
        self.change_boxes("Cell Margins", move |p: &mut BodyProps| {
            p.inset_left = Some(across);
            p.inset_right = Some(across);
            p.inset_top = Some(down);
            p.inset_bottom = Some(down);
        })
    }

    pub fn set_cell_anchor(&mut self, to: TextAnchor) -> Result<(), SlideError> {
        self.set_text_anchor(to)
    }

    /// Selects the rows or the columns of the caret, or all cells.
    pub fn select_table_part(&mut self, rows: bool, columns: bool) {
        let (Some(slide), Some((id, _)), Some(at)) = (
            self.deck.view.slide,
            self.current_table(),
            self.target_cells(),
        ) else {
            return;
        };
        let Some(all) = self.table().map(Cells::all) else {
            return;
        };
        let (left, right) = if rows {
            (all.left, all.right)
        } else {
            (at.left, at.right)
        };
        let (top, bottom) = if columns {
            (all.top, all.bottom)
        } else {
            (at.top, at.bottom)
        };
        let first = TextLoc::cell(slide, id, top, left);
        self.select_cells(first, (bottom, right));
    }
}

#[cfg(test)]
#[path = "table_look_tests.rs"]
mod tests;
