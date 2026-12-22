//! Sorting rows.

use std::cmp::Ordering;

use ed_formula::{Expr, MAX_ROWS, RefTarget, Reference, parse};
use ed_model::sheet::{CellRef, CellValue};
use ed_model::sheet_ops::{FormulaText, SheetOp};

use crate::book::{Book, BookError, empty_cell};
use crate::nav::{Rect, has_content};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SortKey {
    pub col: u32,
    pub descending: bool,
}

/// What a cell sorts by. Excel's order: numbers, text, logical values,
/// errors; blank cells come last in either direction.
#[derive(Debug, PartialEq)]
enum Key {
    Number(f64),
    Text(String),
    Bool(bool),
    Error,
    Blank,
}

impl Key {
    fn of(value: &CellValue) -> Key {
        match value {
            CellValue::Empty => Key::Blank,
            CellValue::Number(n) => Key::Number(*n),
            CellValue::Text(t) if t.is_empty() => Key::Blank,
            CellValue::Text(t) => Key::Text(t.to_lowercase()),
            CellValue::Bool(b) => Key::Bool(*b),
            CellValue::Error(_) => Key::Error,
        }
    }

    fn rank(&self) -> u8 {
        match self {
            Key::Number(_) => 0,
            Key::Text(_) => 1,
            Key::Bool(_) => 2,
            Key::Error => 3,
            Key::Blank => 4,
        }
    }

    fn compare(&self, other: &Key, descending: bool) -> Ordering {
        let order = match (self, other) {
            (Key::Blank, _) | (_, Key::Blank) => return self.rank().cmp(&other.rank()),
            (Key::Number(a), Key::Number(b)) => a.total_cmp(b),
            (Key::Text(a), Key::Text(b)) => a.cmp(b),
            (Key::Bool(a), Key::Bool(b)) => a.cmp(b),
            _ => self.rank().cmp(&other.rank()),
        };
        if descending { order.reverse() } else { order }
    }
}

/// Orders the values of a list the way sorting does.
pub(crate) fn compare_values(a: &CellValue, b: &CellValue) -> Ordering {
    Key::of(a).compare(&Key::of(b), false)
}

impl Book {
    /// The table a command on `sel` is about, and whether its first row is a
    /// header: the filtered range, the data around one cell, or the selected
    /// rows with every column of that data, so that rows stay whole.
    pub fn table_at(&self, sheet: usize, sel: Rect) -> (Rect, bool) {
        let Some(s) = self.sheet(sheet) else {
            return (sel, false);
        };
        if let Some(t) = s.table_at(sel.top_left()) {
            return (t.filter_range().into(), t.header);
        }
        if let Some(f) = &s.filter {
            let r = Rect::from(f.range);
            if r.intersects(&sel) && (sel.is_cell() || r.contains(sel.top_left())) {
                return (self.filled_down(sheet, r), true);
            }
        }
        // Whole columns and rows count as far as there are cells.
        let mut inside = self.cells_in(sheet, sel).filter(|(_, c)| has_content(c));
        let from = inside.next().map_or(sel.top_left(), |(p, _)| *p);
        let region = self.region(sheet, from);
        let mut r = region;
        if !sel.is_cell() {
            r.left = sel.left.min(region.left);
            if !sel.full_rows() {
                r.right = sel.right.max(region.right);
            }
            let last = s.cells.last_key_value().map_or(0, |(p, _)| p.row);
            r.bottom = sel.bottom.min(last).max(from.row);
            if !sel.full_cols() {
                r.top = sel.top;
            }
        }
        (r, self.has_header(sheet, r))
    }

    /// `r` grown over rows added right below it.
    pub(crate) fn filled_down(&self, sheet: usize, mut r: Rect) -> Rect {
        while r.bottom + 1 < MAX_ROWS {
            let below = Rect {
                top: r.bottom + 1,
                bottom: r.bottom + 1,
                ..r
            };
            if self.is_blank(sheet, below) {
                break;
            }
            r.bottom += 1;
        }
        r
    }

    /// A first row of texts is a header when the row below has another kind
    /// of content or another look.
    fn has_header(&self, sheet: usize, r: Rect) -> bool {
        if r.top == r.bottom {
            return false;
        }
        let first = Rect { bottom: r.top, ..r };
        let mut differs = false;
        let mut any = false;
        for (p, c) in self.cells_in(sheet, first).filter(|(_, c)| has_content(c)) {
            if !matches!(c.value, CellValue::Text(_)) || c.formula.is_some() {
                return false;
            }
            any = true;
            let below = CellRef {
                row: p.row + 1,
                ..*p
            };
            if let Some(b) = self.cell(sheet, below) {
                let look = |at| {
                    let s = self.cell_style(sheet, at);
                    (s.bold, s.fill_color)
                };
                let text = matches!(b.value, CellValue::Text(_) | CellValue::Empty);
                differs |= !text || look(*p) != look(below);
            }
        }
        any && differs
    }

    /// Sorts the rows of `r` by the values of some columns, the first key
    /// first; equal rows keep their order. Hidden rows stay where they are.
    /// Formulas move with their rows.
    pub fn sort(
        &mut self,
        sheet: usize,
        r: Rect,
        keys: &[SortKey],
        header: bool,
    ) -> Result<(), BookError> {
        let Some(s) = self.sheet(sheet) else {
            return Ok(());
        };
        let mut data = r;
        data.top += u32::from(header);
        // Rows past the last cell are all blank.
        let last = s.cells.last_key_value().map_or(0, |(p, _)| p.row);
        data.bottom = data.bottom.min(last);
        if data.top >= data.bottom || keys.is_empty() {
            return Ok(());
        }
        if self.merges_in(sheet, data).next().is_some() {
            return Err(BookError::Refused(
                "Merged cells cannot be sorted. Unmerge them first",
            ));
        }
        let rows: Vec<u32> = (data.top..=data.bottom)
            .filter(|row| !s.hidden_rows.contains(*row))
            .collect();
        let mut order: Vec<(Vec<Key>, u32)> = rows
            .iter()
            .map(|&row| {
                let key = |k: &SortKey| Key::of(&self.value_at(sheet, CellRef { row, col: k.col }));
                (keys.iter().map(key).collect(), row)
            })
            .collect();
        order.sort_by(|a, b| {
            let mut each = keys.iter().zip(a.0.iter().zip(&b.0));
            each.find_map(|(k, (a, b))| {
                let o = a.compare(b, k.descending);
                (o != Ordering::Equal).then_some(o)
            })
            .unwrap_or(Ordering::Equal)
        });
        let mut from: Vec<u32> = (0..data.rows()).collect();
        for (to, (_, row)) in rows.iter().zip(&order) {
            from[(to - data.top) as usize] = row - data.top;
        }
        if from.iter().enumerate().all(|(i, f)| i as u32 == *f) {
            return Ok(());
        }
        Ok(self.apply("Sort", &self.reordered(sheet, data, from))?)
    }

    /// The steps that put the rows of `data` in another order: `from` has the
    /// place in `data` that each row comes from.
    pub(crate) fn reordered(&self, sheet: usize, data: Rect, from: Vec<u32>) -> Vec<SheetOp> {
        let Some(s) = self.sheet(sheet) else {
            return Vec::new();
        };
        // An array over several rows is worked out anew where it is, so its
        // values follow the rows they are made from.
        let arrays = self.cells_in(sheet, data).filter(|(at, c)| {
            let array = || self.array_at(sheet, **at);
            c.formula.is_some() && array().is_some_and(|(_, a)| a.rows() > 1)
        });
        let arrays: Vec<_> = arrays.map(|(at, c)| (*at, c.clone())).collect();
        let mut ops: Vec<SheetOp> = Vec::new();
        for (at, c) in &arrays {
            let cell = empty_cell(self.workbook(), sheet, *at, c.style);
            ops.push(SheetOp::SetCell {
                sheet,
                at: *at,
                cell,
            });
        }
        let mut formulas = Vec::new();
        for (to, from) in (data.top..).zip(&from) {
            let old = data.top + from;
            let line = Rect {
                top: old,
                bottom: old,
                ..data
            };
            for (p, c) in self.cells_in(sheet, line) {
                let Some(f) = &c.formula else { continue };
                if arrays.binary_search_by_key(p, |a| a.0).is_ok() {
                    continue;
                }
                if let Some(text) = moved_formula(f, &s.name, old, to, &data) {
                    let at = CellRef { row: to, ..*p };
                    formulas.push(FormulaText { sheet, at, text });
                }
            }
        }
        ops.push(SheetOp::Reorder {
            sheet,
            range: data.into(),
            from,
            formulas,
        });
        let back = arrays.into_iter();
        ops.extend(back.map(|(at, c)| SheetOp::set_cell(sheet, at, c)));
        ops
    }
}

/// The text of a formula that sorting moves from row `old` to row `new`, or
/// `None` when it stays the same. References to its own row, to the rows
/// next to it and to other rows of the sorted ones move along; a reference
/// to a cell outside keeps its cell, where Excel would lose it.
fn moved_formula(text: &str, host: &str, old: u32, new: u32, data: &Rect) -> Option<String> {
    if old == new {
        return None;
    }
    let mut expr = parse(text).ok()?;
    let before = expr.clone();
    let shift = |row: u32, abs: bool| {
        let near = row.abs_diff(old) <= 1;
        if abs || !near && !(data.top..=data.bottom).contains(&row) {
            return Some(row);
        }
        let to = i64::from(row) + i64::from(new) - i64::from(old);
        u32::try_from(to).ok().filter(|r| *r < MAX_ROWS)
    };
    visit(&mut expr, &mut |r| {
        let here = r.sheet.as_ref();
        if here.is_some_and(|s| s.to_lowercase() != host.to_lowercase()) {
            return;
        }
        let moved =
            match r.target {
                RefTarget::Cell(mut c) => shift(c.row, c.row_abs).map(|row| {
                    c.row = row;
                    RefTarget::Cell(c)
                }),
                RefTarget::Area(mut a, mut b) => shift(a.row, a.row_abs)
                    .zip(shift(b.row, b.row_abs))
                    .map(|(x, y)| {
                        (a.row, b.row) = (x, y);
                        if x > y {
                            std::mem::swap(&mut a.row, &mut b.row);
                            std::mem::swap(&mut a.row_abs, &mut b.row_abs);
                        }
                        RefTarget::Area(a, b)
                    }),
                RefTarget::Rows(mut a, mut b) => shift(a.index, a.abs)
                    .zip(shift(b.index, b.abs))
                    .map(|(x, y)| {
                        (a.index, b.index) = (x, y);
                        if x > y {
                            std::mem::swap(&mut a, &mut b);
                        }
                        RefTarget::Rows(a, b)
                    }),
                other => Some(other),
            };
        r.target = moved.unwrap_or(RefTarget::Invalid);
    });
    (expr != before).then(|| expr.to_formula())
}

fn visit(expr: &mut Expr, f: &mut dyn FnMut(&mut Reference)) {
    match expr {
        Expr::Ref(r) => f(r),
        Expr::Paren(x) | Expr::Unary(_, x) | Expr::Percent(x) => visit(x, f),
        Expr::Binary { first, rest } => {
            visit(first, f);
            rest.iter_mut().for_each(|(_, x)| visit(x, f));
        }
        Expr::Range(a, b) => {
            visit(a, f);
            visit(b, f);
        }
        Expr::Call { args, .. } => args.iter_mut().for_each(|a| visit(a, f)),
        _ => {}
    }
}
