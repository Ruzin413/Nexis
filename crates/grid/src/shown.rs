//! What cells show: their own content, or a value that an array formula in
//! another cell fills them with. Cells filled that way are not in the
//! workbook, so whatever reads cells asks here.

use std::borrow::Cow;

use ed_formula::{Area, CellAddr};
use ed_model::sheet::{Cell, CellRef, CellValue};

use crate::book::{Book, from_value};
use crate::format::{Shown, show};
use crate::nav::{Dir, Rect, has_content, jump_by, region_by};

fn addr(sheet: usize, at: CellRef) -> CellAddr {
    CellAddr::new(sheet as u32, at.row, at.col)
}

fn rect(a: Area) -> Rect {
    Rect {
        top: a.first_row,
        left: a.first_col,
        bottom: a.last_row,
        right: a.last_col,
    }
}

impl Book {
    /// The value as the cell shows it.
    pub fn shown(&self, sheet: usize, at: CellRef) -> Shown {
        let code = &self.cell_style(sheet, at).number_format;
        show(&self.value_at(sheet, at), code, self.workbook().date1904)
    }

    /// The value a cell shows: its own, or the one an array fills it with.
    pub fn value_at(&self, sheet: usize, at: CellRef) -> Cow<'_, CellValue> {
        match self.cell(sheet, at) {
            Some(c) if has_content(c) => Cow::Borrowed(&c.value),
            _ => Cow::Owned(self.filled_value(sheet, at).unwrap_or_default()),
        }
    }

    fn filled_value(&self, sheet: usize, at: CellRef) -> Option<CellValue> {
        let value = self.graph().spilled_value(addr(sheet, at))?;
        Some(from_value(value.clone()))
    }

    /// The cell as other cells would copy it: one that an array fills has
    /// the array's value and its own style.
    pub fn cell_shown(&self, sheet: usize, at: CellRef) -> Option<Cow<'_, Cell>> {
        let own = self.cell(sheet, at);
        if own.is_some_and(has_content) {
            return own.map(Cow::Borrowed);
        }
        match self.filled_value(sheet, at) {
            Some(value) => Some(Cow::Owned(Cell {
                value,
                style: self.sheet(sheet)?.style_at(at),
                ..Cell::default()
            })),
            None => own.map(Cow::Borrowed),
        }
    }

    /// Whether the cell has content or an array fills it.
    pub(crate) fn has_value(&self, sheet: usize, at: CellRef) -> bool {
        self.cell(sheet, at).is_some_and(has_content)
            || self.graph().spill_anchor(addr(sheet, at)).is_some()
    }

    /// The parts of `r` that arrays fill, the cells of their formulas
    /// included.
    pub(crate) fn arrays_in(&self, sheet: usize, r: Rect) -> impl Iterator<Item = Rect> + use<> {
        let area = Area {
            sheet: sheet as u32,
            first_row: r.top,
            first_col: r.left,
            last_row: r.bottom,
            last_col: r.right,
        };
        let arrays = self.graph().spills_in(area).into_iter();
        arrays.map(move |a| {
            let a = rect(a);
            Rect {
                top: a.top.max(r.top),
                left: a.left.max(r.left),
                bottom: a.bottom.min(r.bottom),
                right: a.right.min(r.right),
            }
        })
    }

    /// The cells of `r` that arrays fill, but for those of the formulas.
    pub(crate) fn filled_in(&self, sheet: usize, r: Rect) -> Vec<CellRef> {
        let mut out = Vec::new();
        for a in self.arrays_in(sheet, r) {
            for row in a.top..=a.bottom {
                let cells = (a.left..=a.right).map(|col| CellRef { row, col });
                out.extend(cells.filter(|at| !self.cell(sheet, *at).is_some_and(has_content)));
            }
        }
        out.sort();
        out
    }

    /// The array that `at` belongs to: the cell of its formula and all it
    /// fills.
    pub fn array_at(&self, sheet: usize, at: CellRef) -> Option<(CellRef, Rect)> {
        let anchor = self.graph().spill_anchor(addr(sheet, at))?;
        let area = self.graph().spill_area(anchor)?;
        Some((rect(area).top_left(), rect(area)))
    }

    /// The rectangle of data around `at` bounded by empty rows and columns.
    pub(crate) fn region(&self, sheet: usize, at: CellRef) -> Rect {
        region_by(at, |row, left, right| {
            let line = Rect {
                top: row,
                left,
                bottom: row,
                right,
            };
            !self.is_blank(sheet, line)
        })
    }

    /// Where Ctrl and an arrow key go.
    pub(crate) fn jump(&self, sheet: usize, from: CellRef, dir: Dir) -> CellRef {
        let Some(s) = self.sheet(sheet) else {
            return from;
        };
        let filled = |at| self.has_value(sheet, at);
        jump_by(&s.cells, from, dir, filled, |r| {
            self.arrays_in(sheet, r).collect()
        })
    }

    /// The bottom-right corner of the used part of a sheet.
    pub(crate) fn last_cell(&self, sheet: usize) -> CellRef {
        let own = self.sheet(sheet).map(|s| crate::nav::last_cell(&s.cells));
        let mut last = own.unwrap_or(CellRef { row: 0, col: 0 });
        for a in self.arrays_in(sheet, Rect::whole_sheet()) {
            last.row = last.row.max(a.bottom);
            last.col = last.col.max(a.right);
        }
        last
    }
}
