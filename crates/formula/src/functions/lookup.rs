//! LOOKUP, VLOOKUP, HLOOKUP, XLOOKUP, XMATCH, INDEX, MATCH and CHOOSE.

use std::cmp::Ordering;

use super::text::{folded, wildcard_match, wildcard_pattern};
use super::{FnResult, branch, num, val};
use crate::array::View;
use crate::ast::Expr;
use crate::cache::Key;
use crate::coerce::{compare, num_cmp, text_eq};
use crate::eval::Eval;
use crate::value::{Area, ErrorKind, Value};

/// The sub-grid of one row or all rows, likewise for columns.
fn slice(ev: &Eval, grid: &View, row: Option<u32>, col: Option<u32>) -> FnResult {
    let (rows, cols) = grid.size();
    let (first_row, rows) = row.map_or((0, rows), |r| (r, 1));
    let (first_col, cols) = col.map_or((0, cols), |c| (c, 1));
    grid.part(ev, (first_row, first_col), (rows, cols))
}

fn same_type(a: &Value, b: &Value) -> bool {
    std::mem::discriminant(a) == std::mem::discriminant(b)
}

fn has_wildcards(s: &str) -> bool {
    s.contains(['*', '?', '~'])
}

/// Exact lookup equality: same type, text ignoring case, optional wildcards.
/// Only XLOOKUP and XMATCH pass a blank needle, which finds a blank cell.
fn lookup_eq(needle: &Value, cell: &Value, wildcards: bool) -> bool {
    match (needle, cell) {
        (Value::Blank, Value::Blank) => true,
        (Value::Number(a), Value::Number(b)) => num_cmp(*a, *b).is_eq(),
        (Value::Text(a), Value::Text(b)) if wildcards && has_wildcards(a) => {
            wildcard_match(&wildcard_pattern(a), &folded(b))
        }
        (Value::Text(a), Value::Text(b)) => text_eq(a, b),
        (Value::Bool(a), Value::Bool(b)) => a == b,
        _ => false,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Exact,
    /// Largest value not above the needle, assuming ascending order.
    SortedAsc,
    /// Smallest value not below the needle, assuming descending order.
    SortedDesc,
}

/// The cells a lookup searches: one row or column.
struct Line<'a> {
    ev: &'a Eval<'a>,
    view: &'a View,
    vertical: bool,
}

impl<'a> Line<'a> {
    /// The first column or row of a table.
    fn first(ev: &'a Eval<'a>, view: &'a View, vertical: bool) -> Self {
        Line { ev, view, vertical }
    }

    /// A view of one column or one row.
    fn of(ev: &'a Eval<'a>, view: &'a View) -> Option<Self> {
        let vertical = view.cols() == 1;
        (vertical || view.rows() == 1).then(|| Self::first(ev, view, vertical))
    }

    fn along(&self, (rows, cols): (u32, u32)) -> u32 {
        if self.vertical { rows } else { cols }
    }

    fn len(&self) -> u32 {
        self.along(self.view.size())
    }

    /// Cells worth searching: past them all are blank, or repeat the last.
    fn used(&self) -> u32 {
        self.along(self.view.extent())
    }

    fn get(&self, i: u32) -> Value {
        if self.vertical {
            self.view.get(self.ev, i, 0)
        } else {
            self.view.get(self.ev, 0, i)
        }
    }

    /// The first or last cell equal to the needle.
    fn find(&self, needle: &Value, wildcards: bool, last: bool) -> Result<Option<u32>, ErrorKind> {
        let pattern = matches!(needle, Value::Text(t) if wildcards && has_wildcards(t));
        if self.vertical
            && !pattern
            && let View::Area(a, _) = self.view
            && let Some(key) = Key::new(needle)
            && let Some(index) = self.ev.column_index(&Area {
                last_col: a.first_col,
                ..*a
            })
        {
            let rows = index.rows(&key);
            return Ok(if last { rows.last() } else { rows.first() }.copied());
        }
        let n = self.used();
        self.ev.charge(u64::from(n))?;
        let equal = |i: &u32| lookup_eq(needle, &self.get(*i), wildcards);
        Ok(if last {
            (0..n).rev().find(equal)
        } else {
            (0..n).find(equal)
        })
    }

    /// Excel's binary search for the last value not above the needle. Cells
    /// of another type are left out. In data out of order it finds what Excel
    /// finds, which some formulas count on, such as `LOOKUP(2,1/(A1:A9<>""),…)`.
    fn find_sorted(&self, needle: &Value) -> Result<Option<u32>, ErrorKind> {
        let used = self.used();
        let (mut low, mut high) = (0, self.len());
        let mut best = None;
        while low < high {
            let middle = low + (high - 1 - low) / 2;
            let mut i = middle.saturating_add(1).min(used);
            let mut found = None;
            while i > low && found.is_none() {
                i -= 1;
                self.ev.charge(1)?;
                found = Some(self.get(i)).filter(|v| same_type(v, needle));
            }
            match found.map(|v| compare(&v, needle)) {
                Some(Ordering::Equal) => {
                    let more = self.run(high.min(used) - 1 - i, &|k| i + k, needle)?;
                    return Ok(Some(i + more));
                }
                Some(Ordering::Greater) => high = i,
                Some(Ordering::Less) => {
                    best = Some(i);
                    low = middle + 1;
                }
                None => low = middle + 1,
            }
        }
        Ok(best)
    }

    /// How many of the next `most` cells equal the needle, with `at` giving
    /// their places. Long runs are taken to be sorted.
    fn run(&self, most: u32, at: &dyn Fn(u32) -> u32, needle: &Value) -> Result<u32, ErrorKind> {
        const STEPS: u32 = 32;
        let equal = |k: u32| {
            let v = self.get(at(k));
            same_type(&v, needle) && compare(&v, needle).is_eq()
        };
        self.ev.charge(u64::from(2 * STEPS))?;
        let near = (1..=most.min(STEPS)).take_while(|k| equal(*k)).count() as u32;
        if near < STEPS {
            return Ok(near);
        }
        let (mut low, mut high) = (near, most);
        while low < high {
            let middle = low + (high - low).div_ceil(2);
            if equal(middle) {
                low = middle;
            } else {
                high = middle - 1;
            }
        }
        Ok(low)
    }

    /// The first value below the needle ends the search.
    fn find_descending(&self, needle: &Value) -> Result<Option<u32>, ErrorKind> {
        let mut best = None;
        for i in 0..self.used() {
            self.ev.charge(1)?;
            let v = self.get(i);
            if !same_type(&v, needle) {
                continue;
            }
            match compare(&v, needle) {
                Ordering::Less => break,
                Ordering::Equal => return Ok(Some(i)),
                Ordering::Greater => best = Some(i),
            }
        }
        Ok(best)
    }

    fn search(&self, needle: &Value, mode: Mode) -> Result<u32, ErrorKind> {
        match mode {
            Mode::Exact => self.find(needle, true, false),
            Mode::SortedAsc => self.find_sorted(needle),
            Mode::SortedDesc => self.find_descending(needle),
        }?
        .ok_or(ErrorKind::NA)
    }

    /// The binary search of XLOOKUP and XMATCH, over cells of all types.
    fn find_binary(
        &self,
        needle: &Value,
        match_mode: f64,
        descending: bool,
    ) -> Result<Option<u32>, ErrorKind> {
        let (mut low, mut high) = (0, self.len());
        while low < high {
            let middle = low + (high - low - 1) / 2;
            self.ev.charge(1)?;
            let order = sorted_cmp(&self.get(middle), needle);
            if order.is_eq() {
                return Ok(Some(if descending {
                    middle + self.run(high - 1 - middle, &|k| middle + k, needle)?
                } else {
                    middle - self.run(middle - low, &|k| middle - k, needle)?
                }));
            }
            if order.is_lt() != descending {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        // `low` is the first place past the needle.
        let after = (low < self.len()).then_some(low);
        let before = low.checked_sub(1);
        Ok(if match_mode == 0.0 {
            None
        } else if (match_mode > 0.0) != descending {
            after
        } else {
            before
        })
    }
}

/// The order of cells in sorted data: blank ones come last.
fn sorted_cmp(a: &Value, b: &Value) -> Ordering {
    match (a, b) {
        (Value::Blank, Value::Blank) => Ordering::Equal,
        (Value::Blank, _) => Ordering::Greater,
        (_, Value::Blank) => Ordering::Less,
        _ => compare(a, b),
    }
}

fn needle(ev: &Eval, e: &Expr) -> Result<Value, ErrorKind> {
    match ev.value(e) {
        Value::Error(k) => Err(k),
        v => Ok(v),
    }
}

/// The needle of MATCH, VLOOKUP and HLOOKUP, where a blank cell means 0.
fn needle_or_zero(ev: &Eval, e: &Expr) -> Result<Value, ErrorKind> {
    Ok(match needle(ev, e)? {
        Value::Blank => Value::Number(0.0),
        v => v,
    })
}

fn table_lookup(ev: &Eval, args: &[Expr], vertical: bool) -> FnResult {
    let needle = needle_or_zero(ev, &args[0])?;
    let grid = View::new(ev, &args[1])?;
    let index = ev.number(&args[2])?.trunc();
    let width = if vertical { grid.cols() } else { grid.rows() };
    if index < 1.0 {
        return Err(ErrorKind::Value);
    }
    if index > f64::from(width) {
        return Err(ErrorKind::Ref);
    }
    let index = index as u32 - 1;
    let mode = if ev.opt_bool(args.get(3), true)? {
        Mode::SortedAsc
    } else {
        Mode::Exact
    };
    let i = Line::first(ev, &grid, vertical).search(&needle, mode)?;
    val(if vertical {
        grid.get(ev, i, index)
    } else {
        grid.get(ev, index, i)
    })
}

pub fn vlookup(ev: &Eval, args: &[Expr]) -> FnResult {
    table_lookup(ev, args, true)
}

pub fn hlookup(ev: &Eval, args: &[Expr]) -> FnResult {
    table_lookup(ev, args, false)
}

pub fn match_(ev: &Eval, args: &[Expr]) -> FnResult {
    let needle = needle_or_zero(ev, &args[0])?;
    let grid = View::new(ev, &args[1])?;
    let kind = ev.opt_number(args.get(2), 1.0)?;
    let mode = if kind > 0.0 {
        Mode::SortedAsc
    } else if kind < 0.0 {
        Mode::SortedDesc
    } else {
        Mode::Exact
    };
    let line = Line::of(ev, &grid).ok_or(ErrorKind::NA)?;
    num(f64::from(line.search(&needle, mode)? + 1))
}

/// The last value not above the needle in a sorted line, or in the longer
/// side of a table, and what stands at its place in the result.
pub fn lookup(ev: &Eval, args: &[Expr]) -> FnResult {
    let needle = needle_or_zero(ev, &args[0])?;
    let keys = View::new(ev, &args[1])?;
    let results = match args.get(2) {
        Some(e) => View::new(ev, e)?,
        None => keys.clone(),
    };
    let vertical = keys.rows() >= keys.cols();
    let i = Line::first(ev, &keys, vertical).search(&needle, Mode::SortedAsc)?;
    // Without a line of results, the last one of the table.
    let down = if args.len() < 3 {
        vertical
    } else {
        results.rows() >= results.cols()
    };
    let (row, col) = if down {
        (i, results.cols() - 1)
    } else {
        (results.rows() - 1, i)
    };
    if row >= results.rows() || col >= results.cols() {
        return Err(ErrorKind::NA);
    }
    slice(ev, &results, Some(row), Some(col))
}

pub fn index(ev: &Eval, args: &[Expr]) -> FnResult {
    let grid = View::new(ev, &args[0])?;
    if let Some(area) = args.get(3)
        && ev.number(area)?.trunc() != 1.0
    {
        return Err(ErrorKind::Ref);
    }
    let first = ev.number(&args[1])?.trunc();
    let (row, col) = match args.get(2) {
        None if grid.rows() == 1 && grid.cols() > 1 => (1.0, first),
        None if grid.cols() > 1 => return Err(ErrorKind::Ref),
        None => (first, 0.0),
        Some(e) => (first, ev.number(e)?.trunc()),
    };
    if row < 0.0 || col < 0.0 {
        return Err(ErrorKind::Value);
    }
    if row > f64::from(grid.rows()) || col > f64::from(grid.cols()) {
        return Err(ErrorKind::Ref);
    }
    let pick = |n: f64| (n > 0.0).then(|| n as u32 - 1);
    slice(ev, &grid, pick(row), pick(col))
}

/// The search shared by XLOOKUP and XMATCH.
fn xfind(
    ev: &Eval,
    needle: &Value,
    keys: &View,
    match_mode: Option<&Expr>,
    search_mode: Option<&Expr>,
) -> Result<Option<u32>, ErrorKind> {
    let line = Line::of(ev, keys).ok_or(ErrorKind::Value)?;
    let match_mode = ev.opt_number(match_mode, 0.0)?.trunc();
    let search_mode = ev.opt_number(search_mode, 1.0)?.trunc();
    if ![-1.0, 0.0, 1.0, 2.0].contains(&match_mode)
        || ![-2.0, -1.0, 1.0, 2.0].contains(&search_mode)
        || (match_mode == 2.0 && search_mode.abs() == 2.0)
    {
        return Err(ErrorKind::Value);
    }
    if search_mode.abs() == 2.0 {
        return line.find_binary(needle, match_mode, search_mode < 0.0);
    }
    let (scanned, length) = (line.used(), line.len());
    let backwards = search_mode < 0.0;
    let blank_tail = *needle == Value::Blank && matches!(keys, View::Area(..)) && scanned < length;
    if blank_tail && backwards {
        return Ok(Some(length - 1));
    }
    let found = line.find(needle, match_mode == 2.0, backwards)?;
    if found.is_some() || match_mode == 0.0 || match_mode == 2.0 {
        return Ok(found.or(blank_tail.then_some(scanned)));
    }
    ev.charge(u64::from(scanned))?;
    let mut best: Option<(u32, Value)> = None;
    for n in 0..scanned {
        let i = if backwards { scanned - 1 - n } else { n };
        let v = line.get(i);
        if !same_type(&v, needle) {
            continue;
        }
        let wanted = if match_mode < 0.0 {
            Ordering::Less
        } else {
            Ordering::Greater
        };
        if compare(&v, needle) != wanted {
            continue;
        }
        let better = best
            .as_ref()
            .is_none_or(|(_, b)| compare(&v, b) == wanted.reverse());
        if better {
            best = Some((i, v));
        }
    }
    if blank_tail {
        return Ok(Some(scanned));
    }
    Ok(best.map(|(i, _)| i))
}

pub fn xlookup(ev: &Eval, args: &[Expr]) -> FnResult {
    let needle = needle(ev, &args[0])?;
    let keys = View::new(ev, &args[1])?;
    let results = View::new(ev, &args[2])?;
    let vertical = keys.cols() == 1;
    let same_length = if vertical {
        keys.rows() == results.rows()
    } else {
        keys.cols() == results.cols()
    };
    if !same_length {
        return Err(ErrorKind::Value);
    }
    match xfind(ev, &needle, &keys, args.get(4), args.get(5))? {
        Some(i) if vertical => slice(ev, &results, Some(i), None),
        Some(i) => slice(ev, &results, None, Some(i)),
        None => match args.get(3) {
            Some(e) if *e != Expr::Missing => branch(ev, e),
            _ => Err(ErrorKind::NA),
        },
    }
}

pub fn xmatch(ev: &Eval, args: &[Expr]) -> FnResult {
    let needle = needle(ev, &args[0])?;
    let keys = View::new(ev, &args[1])?;
    let found = xfind(ev, &needle, &keys, args.get(2), args.get(3))?;
    num(f64::from(found.ok_or(ErrorKind::NA)? + 1))
}

pub fn choose(ev: &Eval, args: &[Expr]) -> FnResult {
    let i = ev.number(&args[0])?.trunc();
    if i < 1.0 || i >= args.len() as f64 {
        return Err(ErrorKind::Value);
    }
    branch(ev, &args[i as usize])
}
