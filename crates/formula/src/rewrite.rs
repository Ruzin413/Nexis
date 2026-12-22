//! Reference rewriting for row and column inserts and deletes, sheet renames
//! and deletes, and copying a formula to another cell.

use crate::ast::{
    CellRef, Expr, LineRef, RefTarget, Reference, normalize_area, normalize_lines,
    write_sheet_prefix,
};
use crate::coerce::text_eq;
use crate::eval::unquoted;
use crate::value::{ErrorKind, MAX_COLS, MAX_ROWS};

/// Rows or columns inserted or deleted on one sheet. `at` is zero-based.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StructuralChange {
    InsertRows { at: u32, count: u32 },
    DeleteRows { at: u32, count: u32 },
    InsertColumns { at: u32, count: u32 },
    DeleteColumns { at: u32, count: u32 },
}

/// Calls `f` on the sheet part of every name written as `Sheet1!Rate`.
fn visit_names(expr: &mut Expr, f: &dyn Fn(&str, &str) -> Option<Expr>) {
    match expr {
        Expr::Name(n) => {
            if let Some((sheet, name)) = n.rsplit_once('!')
                && let Some(new) = f(&unquoted(sheet), name)
            {
                *expr = new;
            }
        }
        Expr::Paren(x) | Expr::Unary(_, x) | Expr::Percent(x) => visit_names(x, f),
        Expr::Binary { first, rest } => {
            visit_names(first, f);
            for (_, x) in rest {
                visit_names(x, f);
            }
        }
        Expr::Range(a, b) => {
            visit_names(a, f);
            visit_names(b, f);
        }
        Expr::Call { args, .. } => {
            for a in args {
                visit_names(a, f);
            }
        }
        _ => {}
    }
}

/// Calls `f` on every reference. A reference without a sheet that becomes
/// invalid is replaced by the `#REF!` error.
fn visit(expr: &mut Expr, f: &mut dyn FnMut(&mut Reference)) {
    match expr {
        Expr::Ref(r) => {
            f(r);
            if r.sheet.is_none() && r.target == RefTarget::Invalid {
                *expr = Expr::Error(ErrorKind::Ref);
            }
        }
        Expr::Paren(x) | Expr::Unary(_, x) | Expr::Percent(x) => visit(x, f),
        Expr::Binary { first, rest } => {
            visit(first, f);
            for (_, x) in rest {
                visit(x, f);
            }
        }
        Expr::Range(a, b) => {
            visit(a, f);
            visit(b, f);
        }
        Expr::Call { args, .. } => {
            for a in args {
                visit(a, f);
            }
        }
        _ => {}
    }
}

/// New position of the span `a..=b` after inserting `count` lines at `at`.
fn insert_span(a: u32, b: u32, at: u32, count: u32, max: u32) -> Option<(u32, u32)> {
    let shift = |i: u32| {
        if i >= at {
            u64::from(i) + u64::from(count)
        } else {
            u64::from(i)
        }
    };
    let (na, nb) = (shift(a), shift(b));
    if na >= u64::from(max) {
        return None;
    }
    Some((na as u32, nb.min(u64::from(max) - 1) as u32))
}

/// New position of the span `a..=b` after deleting `count` lines at `at`.
fn delete_span(a: u32, b: u32, at: u32, count: u32) -> Option<(u32, u32)> {
    let end = u64::from(at) + u64::from(count);
    let (a64, b64) = (u64::from(a), u64::from(b));
    if a >= at && b64 < end {
        return None;
    }
    let na = if a < at {
        a64
    } else if a64 >= end {
        a64 - u64::from(count)
    } else {
        u64::from(at)
    };
    let nb = if b < at {
        b64
    } else if b64 >= end {
        b64 - u64::from(count)
    } else {
        u64::from(at) - 1
    };
    Some((na as u32, nb as u32))
}

/// Applies a span mapping to one axis of a reference target.
fn map_axis(
    target: RefTarget,
    rows: bool,
    f: &dyn Fn(u32, u32) -> Option<(u32, u32)>,
) -> RefTarget {
    fn axis(c: &mut CellRef, rows: bool) -> &mut u32 {
        if rows { &mut c.row } else { &mut c.col }
    }
    match target {
        RefTarget::Cell(mut c) => match f(*axis(&mut c, rows), *axis(&mut c, rows)) {
            Some((n, _)) => {
                *axis(&mut c, rows) = n;
                RefTarget::Cell(c)
            }
            None => RefTarget::Invalid,
        },
        RefTarget::Area(mut a, mut b) => match f(*axis(&mut a, rows), *axis(&mut b, rows)) {
            Some((na, nb)) => {
                *axis(&mut a, rows) = na;
                *axis(&mut b, rows) = nb;
                RefTarget::Area(a, b)
            }
            None => RefTarget::Invalid,
        },
        RefTarget::Rows(a, b) if rows => lines(a, b, f, RefTarget::Rows),
        RefTarget::Columns(a, b) if !rows => lines(a, b, f, RefTarget::Columns),
        other => other,
    }
}

fn lines(
    a: LineRef,
    b: LineRef,
    f: &dyn Fn(u32, u32) -> Option<(u32, u32)>,
    make: fn(LineRef, LineRef) -> RefTarget,
) -> RefTarget {
    match f(a.index, b.index) {
        Some((na, nb)) => make(LineRef { index: na, ..a }, LineRef { index: nb, ..b }),
        None => RefTarget::Invalid,
    }
}

fn refers_to(r: &Reference, formula_sheet: &str, sheet: &str) -> bool {
    text_eq(r.sheet.as_deref().unwrap_or(formula_sheet), sheet)
}

/// Rewrites a formula that lives on `formula_sheet` after rows or columns
/// change on `changed_sheet`. Both absolute and relative references move;
/// ranges grow and shrink, and references to deleted cells become `#REF!`.
pub fn apply_structural_change(
    expr: &mut Expr,
    formula_sheet: &str,
    changed_sheet: &str,
    change: StructuralChange,
) {
    visit(expr, &mut |r| {
        if !refers_to(r, formula_sheet, changed_sheet) {
            return;
        }
        r.target = match change {
            StructuralChange::InsertRows { at, count } => map_axis(r.target, true, &|a, b| {
                insert_span(a, b, at, count, MAX_ROWS)
            }),
            StructuralChange::DeleteRows { at, count } => {
                map_axis(r.target, true, &|a, b| delete_span(a, b, at, count))
            }
            StructuralChange::InsertColumns { at, count } => map_axis(r.target, false, &|a, b| {
                insert_span(a, b, at, count, MAX_COLS)
            }),
            StructuralChange::DeleteColumns { at, count } => {
                map_axis(r.target, false, &|a, b| delete_span(a, b, at, count))
            }
        };
    });
}

/// Points references at a renamed sheet. Names compare ignoring case.
pub fn rename_sheet(expr: &mut Expr, old_name: &str, new_name: &str) {
    visit(expr, &mut |r| {
        if r.sheet.as_deref().is_some_and(|s| text_eq(s, old_name)) {
            r.sheet = Some(new_name.to_string());
        }
    });
    visit_names(expr, &|sheet, name| {
        text_eq(sheet, old_name).then(|| {
            let mut text = String::new();
            let _ = write_sheet_prefix(&mut text, new_name);
            Expr::Name(text + name)
        })
    });
}

/// Turns references to a deleted sheet into `#REF!`.
pub fn delete_sheet(expr: &mut Expr, name: &str) {
    visit(expr, &mut |r| {
        if r.sheet.as_deref().is_some_and(|s| text_eq(s, name)) {
            r.sheet = None;
            r.target = RefTarget::Invalid;
        }
    });
    visit_names(expr, &|sheet, _| {
        text_eq(sheet, name).then_some(Expr::Error(ErrorKind::Ref))
    });
}

fn shift(i: u32, by: i64, abs: bool, max: u32) -> Option<u32> {
    if abs {
        return Some(i);
    }
    let n = i64::from(i) + by;
    (0..i64::from(max)).contains(&n).then_some(n as u32)
}

fn shift_cell(c: CellRef, rows: i64, cols: i64) -> Option<CellRef> {
    Some(CellRef {
        row: shift(c.row, rows, c.row_abs, MAX_ROWS)?,
        col: shift(c.col, cols, c.col_abs, MAX_COLS)?,
        ..c
    })
}

fn shift_line(l: LineRef, by: i64, max: u32) -> Option<LineRef> {
    Some(LineRef {
        index: shift(l.index, by, l.abs, max)?,
        ..l
    })
}

/// Moves relative references by the distance a formula is copied or filled,
/// as Excel does. References pushed off the sheet become `#REF!`.
pub fn shift_relative(expr: &mut Expr, rows: i64, cols: i64) {
    visit(expr, &mut |r| {
        let target = match r.target {
            RefTarget::Cell(c) => shift_cell(c, rows, cols).map(RefTarget::Cell),
            RefTarget::Area(a, b) => match (shift_cell(a, rows, cols), shift_cell(b, rows, cols)) {
                (Some(a), Some(b)) => {
                    let (a, b) = normalize_area(a, b);
                    Some(RefTarget::Area(a, b))
                }
                _ => None,
            },
            RefTarget::Columns(a, b) => {
                match (shift_line(a, cols, MAX_COLS), shift_line(b, cols, MAX_COLS)) {
                    (Some(a), Some(b)) => {
                        let (a, b) = normalize_lines(a, b);
                        Some(RefTarget::Columns(a, b))
                    }
                    _ => None,
                }
            }
            RefTarget::Rows(a, b) => {
                match (shift_line(a, rows, MAX_ROWS), shift_line(b, rows, MAX_ROWS)) {
                    (Some(a), Some(b)) => {
                        let (a, b) = normalize_lines(a, b);
                        Some(RefTarget::Rows(a, b))
                    }
                    _ => None,
                }
            }
            RefTarget::Invalid => Some(RefTarget::Invalid),
        };
        r.target = target.unwrap_or(RefTarget::Invalid);
    });
}

/// Calls `f` on an expression and on every part of it, from left to right.
pub fn visit_parts<'e>(expr: &'e Expr, f: &mut dyn FnMut(&'e Expr)) {
    f(expr);
    match expr {
        Expr::Paren(x) | Expr::Unary(_, x) | Expr::Percent(x) => visit_parts(x, f),
        Expr::Binary { first, rest } => {
            visit_parts(first, f);
            rest.iter().for_each(|(_, x)| visit_parts(x, f));
        }
        Expr::Range(a, b) => {
            visit_parts(a, f);
            visit_parts(b, f);
        }
        Expr::Call { args, .. } => args.iter().for_each(|x| visit_parts(x, f)),
        _ => {}
    }
}
