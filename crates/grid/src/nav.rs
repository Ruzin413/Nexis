//! Selections and keyboard movement over a sheet.

use std::collections::BTreeMap;

use ed_model::sheet::{Cell, CellRange, CellRef, CellValue};
use ed_model::sheet_ops::{MAX_COLS, MAX_ROWS};

/// A rectangle of cells, bounds inclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rect {
    pub top: u32,
    pub left: u32,
    pub bottom: u32,
    pub right: u32,
}

impl From<CellRange> for Rect {
    fn from(r: CellRange) -> Self {
        Rect {
            top: r.top,
            left: r.left,
            bottom: r.bottom,
            right: r.right,
        }
    }
}

impl From<Rect> for CellRange {
    fn from(r: Rect) -> Self {
        CellRange {
            top: r.top,
            left: r.left,
            bottom: r.bottom,
            right: r.right,
        }
    }
}

impl Rect {
    pub fn intersects(&self, o: &Rect) -> bool {
        self.top <= o.bottom && o.top <= self.bottom && self.left <= o.right && o.left <= self.right
    }

    /// The smallest rectangle around both.
    pub fn union(&self, o: &Rect) -> Rect {
        Rect {
            top: self.top.min(o.top),
            left: self.left.min(o.left),
            bottom: self.bottom.max(o.bottom),
            right: self.right.max(o.right),
        }
    }

    pub fn cell(at: CellRef) -> Self {
        Rect {
            top: at.row,
            left: at.col,
            bottom: at.row,
            right: at.col,
        }
    }

    /// The rectangle with `a` and `b` as opposite corners.
    pub fn spanning(a: CellRef, b: CellRef) -> Self {
        Rect {
            top: a.row.min(b.row),
            left: a.col.min(b.col),
            bottom: a.row.max(b.row),
            right: a.col.max(b.col),
        }
    }

    pub fn whole_sheet() -> Self {
        Rect {
            top: 0,
            left: 0,
            bottom: MAX_ROWS - 1,
            right: MAX_COLS - 1,
        }
    }

    pub fn rows(&self) -> u32 {
        self.bottom - self.top + 1
    }

    pub fn cols(&self) -> u32 {
        self.right - self.left + 1
    }

    pub fn contains(&self, at: CellRef) -> bool {
        (self.top..=self.bottom).contains(&at.row) && (self.left..=self.right).contains(&at.col)
    }

    pub fn is_cell(&self) -> bool {
        self.top == self.bottom && self.left == self.right
    }

    /// Every column of these rows is selected.
    pub fn full_rows(&self) -> bool {
        self.left == 0 && self.right == MAX_COLS - 1
    }

    /// Every row of these columns is selected.
    pub fn full_cols(&self) -> bool {
        self.top == 0 && self.bottom == MAX_ROWS - 1
    }

    pub fn top_left(&self) -> CellRef {
        CellRef {
            row: self.top,
            col: self.left,
        }
    }

    /// `A1` or `A1:C3`.
    pub fn name(&self) -> String {
        let a = cell_name(self.top_left());
        if self.is_cell() {
            a
        } else {
            format!(
                "{a}:{}",
                cell_name(CellRef {
                    row: self.bottom,
                    col: self.right
                })
            )
        }
    }
}

pub fn cell_name(at: CellRef) -> String {
    format!("{}{}", ed_formula::column_name(at.col), at.row + 1)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

/// A selected rectangle, from `anchor` to `corner`, and the active cell
/// inside it. As in Excel, Shift moves the far corner while the anchor and
/// the active cell stay put; Enter and Tab move the active cell within it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub active: CellRef,
    pub anchor: CellRef,
    pub corner: CellRef,
}

impl Default for Selection {
    fn default() -> Self {
        Selection::at(CellRef { row: 0, col: 0 })
    }
}

impl Selection {
    pub fn at(at: CellRef) -> Self {
        Selection {
            active: at,
            anchor: at,
            corner: at,
        }
    }

    pub fn rect(&self) -> Rect {
        Rect::spanning(self.anchor, self.corner)
    }

    pub fn is_cell(&self) -> bool {
        self.anchor == self.corner
    }

    /// Arrow keys: one cell, or with Ctrl to the edge of the data. With
    /// `extend` the far corner moves instead of the active cell.
    pub fn arrow(&mut self, cells: &BTreeMap<CellRef, Cell>, dir: Dir, ctrl: bool, extend: bool) {
        let from = if extend { self.corner } else { self.active };
        let to = if ctrl {
            jump(cells, from, dir)
        } else {
            step(from, dir, 1)
        };
        self.go(to, extend);
    }

    /// Page Up and Page Down by `rows`.
    pub fn page(&mut self, down: bool, rows: u32, extend: bool) {
        let from = if extend { self.corner } else { self.active };
        let dir = if down { Dir::Down } else { Dir::Up };
        self.go(step(from, dir, rows.max(1)), extend);
    }

    pub fn go(&mut self, to: CellRef, extend: bool) {
        if extend {
            self.anchor = self.active;
            self.corner = to;
        } else {
            *self = Selection::at(to);
        }
    }

    /// Enter and Tab: inside a multi-cell selection the active cell cycles
    /// through it (Enter down the columns, Tab along the rows); otherwise it
    /// moves one cell.
    pub fn advance(&mut self, dir: Dir) {
        let r = self.rect();
        if r.is_cell() {
            *self = Selection::at(step(self.active, dir, 1));
            return;
        }
        let a = self.active;
        let (row, col) = match dir {
            Dir::Down => match (a.row < r.bottom, a.col < r.right) {
                (true, _) => (a.row + 1, a.col),
                (false, true) => (r.top, a.col + 1),
                (false, false) => (r.top, r.left),
            },
            Dir::Up => match (a.row > r.top, a.col > r.left) {
                (true, _) => (a.row - 1, a.col),
                (false, true) => (r.bottom, a.col - 1),
                (false, false) => (r.bottom, r.right),
            },
            Dir::Right => match (a.col < r.right, a.row < r.bottom) {
                (true, _) => (a.row, a.col + 1),
                (false, true) => (a.row + 1, r.left),
                (false, false) => (r.top, r.left),
            },
            Dir::Left => match (a.col > r.left, a.row > r.top) {
                (true, _) => (a.row, a.col - 1),
                (false, true) => (a.row - 1, r.right),
                (false, false) => (r.bottom, r.right),
            },
        };
        self.active = CellRef { row, col };
    }

    /// Ctrl+A: the data region around the active cell, then the whole sheet.
    pub fn select_all(&mut self, cells: &BTreeMap<CellRef, Cell>) {
        let region = current_region(cells, self.active);
        let current = self.rect();
        let target = if region.is_cell() || current == region {
            Rect::whole_sheet()
        } else {
            region
        };
        self.select_rect(target);
    }

    /// Selects `r`, keeping the active cell if it lies inside.
    pub fn select_rect(&mut self, r: Rect) {
        let active = if r.contains(self.active) {
            self.active
        } else {
            r.top_left()
        };
        *self = Selection {
            active,
            anchor: r.top_left(),
            corner: CellRef {
                row: r.bottom,
                col: r.right,
            },
        };
    }
}

/// `count` cells in `dir`, stopping at the sheet's edge.
pub fn step(at: CellRef, dir: Dir, count: u32) -> CellRef {
    match dir {
        Dir::Up => CellRef {
            row: at.row.saturating_sub(count),
            ..at
        },
        Dir::Down => CellRef {
            row: at.row.saturating_add(count).min(MAX_ROWS - 1),
            ..at
        },
        Dir::Left => CellRef {
            col: at.col.saturating_sub(count),
            ..at
        },
        Dir::Right => CellRef {
            col: at.col.saturating_add(count).min(MAX_COLS - 1),
            ..at
        },
    }
}

/// A cell counts as data when it has a value or a formula.
pub fn filled(cells: &BTreeMap<CellRef, Cell>, at: CellRef) -> bool {
    cells.get(&at).is_some_and(has_content)
}

pub fn has_content(c: &Cell) -> bool {
    c.formula.is_some() || c.value != CellValue::Empty
}

/// Ctrl+arrow, as Excel moves: from data with data next to it, to the last
/// cell of that run; otherwise to the next cell with data, or the sheet's
/// edge when there is none.
pub fn jump(cells: &BTreeMap<CellRef, Cell>, at: CellRef, dir: Dir) -> CellRef {
    let edge = step(at, dir, u32::MAX);
    if edge == at {
        return at;
    }
    // Positions along the line, ordered in the direction of travel.
    let line = |p: CellRef| match dir {
        Dir::Up | Dir::Down => p.row,
        Dir::Left | Dir::Right => p.col,
    };
    let make = |v: u32| match dir {
        Dir::Up | Dir::Down => CellRef {
            row: v,
            col: at.col,
        },
        Dir::Left | Dir::Right => CellRef {
            row: at.row,
            col: v,
        },
    };
    let mut ahead: Vec<u32> = match dir {
        Dir::Left | Dir::Right => cells
            .range(
                CellRef {
                    row: at.row,
                    col: 0,
                }..=CellRef {
                    row: at.row,
                    col: MAX_COLS,
                },
            )
            .filter(|(_, c)| has_content(c))
            .map(|(p, _)| p.col)
            .collect(),
        Dir::Up | Dir::Down => cells
            .iter()
            .filter(|(p, c)| p.col == at.col && has_content(c))
            .map(|(p, _)| p.row)
            .collect(),
    };
    let here = line(at);
    let forward = matches!(dir, Dir::Down | Dir::Right);
    if forward {
        ahead.retain(|&v| v > here);
    } else {
        ahead.retain(|&v| v < here);
        ahead.reverse();
    }
    let next = if forward { here + 1 } else { here - 1 };
    let in_run = filled(cells, at) && ahead.first() == Some(&next);
    if in_run {
        let mut last = next;
        for &v in &ahead[1..] {
            let follows = if forward {
                v == last + 1
            } else {
                v + 1 == last
            };
            if !follows {
                break;
            }
            last = v;
        }
        make(last)
    } else {
        ahead.first().map_or(edge, |&v| make(v))
    }
}

/// The rectangle of data around `at` bounded by empty rows and columns.
pub fn current_region(cells: &BTreeMap<CellRef, Cell>, at: CellRef) -> Rect {
    let row_has = |row: u32, left: u32, right: u32| {
        let line = CellRef { row, col: left }..=CellRef { row, col: right };
        cells.range(line).any(|(_, c)| has_content(c))
    };
    let mut r = Rect::cell(at);
    // Each edge moves out while the line past it has data, corners
    // included. A wider rectangle may let the other edges move again.
    loop {
        let before = r;
        let wide = |r: &Rect| (r.left.saturating_sub(1), (r.right + 1).min(MAX_COLS - 1));
        let (left, right) = wide(&r);
        while r.bottom + 1 < MAX_ROWS && row_has(r.bottom + 1, left, right) {
            r.bottom += 1;
        }
        while r.top > 0 && row_has(r.top - 1, left, right) {
            r.top -= 1;
        }
        let rows = r.top.saturating_sub(1)..=(r.bottom + 1).min(MAX_ROWS - 1);
        while r.right + 1 < MAX_COLS && rows.clone().any(|w| row_has(w, r.right + 1, r.right + 1)) {
            r.right += 1;
        }
        while r.left > 0 && rows.clone().any(|w| row_has(w, r.left - 1, r.left - 1)) {
            r.left -= 1;
        }
        if r == before {
            return r;
        }
    }
}

/// The bottom-right corner of the used part of a sheet (Ctrl+End).
pub fn last_cell(cells: &BTreeMap<CellRef, Cell>) -> CellRef {
    let row = cells
        .iter()
        .filter(|(_, c)| has_content(c))
        .map(|(p, _)| p.row)
        .max()
        .unwrap_or(0);
    let col = cells
        .iter()
        .filter(|(_, c)| has_content(c))
        .map(|(p, _)| p.col)
        .max()
        .unwrap_or(0);
    CellRef { row, col }
}
