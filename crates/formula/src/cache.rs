//! What formulas that read the same column share during a recalculation.
//!
//! A hundred thousand lookups in one column would each read all of it. After
//! a few of them the column gets an index of its values, and sums that start
//! at the same cell share a running total. The caller clears the cache before
//! the cells in it change.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::coerce::{fold_char, parse_number, round15};
use crate::functions::forecast::{Series, Source};
use crate::value::{Area, CellAddr, ErrorKind, Value};

/// Formulas that read a column before it is worth an index.
const WORTH_IT: u32 = 3;
/// Shorter columns are read faster than looked up.
const SHORT: u32 = 32;
/// Most cells the totals of one cache hold.
const MAX_CELLS: usize = 1 << 22;
/// An indexed cell takes the memory of this many cells of a total.
const INDEX_COST: usize = 4;

/// A value as lookups and criteria compare it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Key {
    Number(u64),
    Text(Box<str>),
    /// Text that reads as this number.
    NumberText(u64),
    Bool(bool),
}

fn number_bits(n: f64) -> u64 {
    // Whole numbers of up to 15 digits are as they are; adding 0 turns -0
    // into 0.
    let n = if n.fract() == 0.0 && n.abs() < 1e15 {
        n
    } else {
        round15(n)
    };
    (n + 0.0).to_bits()
}

impl Key {
    pub fn new(v: &Value) -> Option<Key> {
        match v {
            Value::Number(n) => Some(Key::Number(number_bits(*n))),
            Value::Text(t) => Some(Key::Text(t.chars().map(fold_char).collect())),
            Value::Bool(b) => Some(Key::Bool(*b)),
            Value::Blank | Value::Error(_) => None,
        }
    }

    pub fn number_text(n: f64) -> Key {
        Key::NumberText(number_bits(n))
    }
}

#[derive(Debug)]
enum Rows {
    One(u32),
    Many(Vec<u32>),
}

/// The rows of a column by the values in them.
#[derive(Debug, Default)]
pub(crate) struct ColumnIndex(HashMap<Key, Rows>);

impl ColumnIndex {
    fn new(rows: u32, date1904: bool, cell: &dyn Fn(u32) -> Value) -> Self {
        let mut index = ColumnIndex::default();
        for row in 0..rows {
            let v = cell(row);
            if let Value::Text(t) = &v
                && let Some(n) = parse_number(t, date1904)
            {
                index.add(Key::number_text(n), row);
            }
            if let Some(key) = Key::new(&v) {
                index.add(key, row);
            }
        }
        index
    }

    fn add(&mut self, key: Key, row: u32) {
        match self.0.entry(key) {
            std::collections::hash_map::Entry::Vacant(e) => {
                e.insert(Rows::One(row));
            }
            std::collections::hash_map::Entry::Occupied(mut e) => match e.get_mut() {
                Rows::One(first) => {
                    let first = *first;
                    e.insert(Rows::Many(vec![first, row]));
                }
                Rows::Many(rows) => rows.push(row),
            },
        }
    }

    /// The rows with a value, from the top.
    pub fn rows(&self, key: &Key) -> &[u32] {
        match self.0.get(key) {
            None => &[],
            Some(Rows::One(row)) => std::slice::from_ref(row),
            Some(Rows::Many(rows)) => rows,
        }
    }
}

/// Sums of the cells from one cell down.
#[derive(Default)]
struct Totals {
    sums: Vec<f64>,
    /// The first error ends the sums.
    error: Option<ErrorKind>,
}

/// What SUMIFS and its kin find in the cells that pass their tests.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Tally {
    pub sum: f64,
    pub count: u64,
    pub least: f64,
    pub greatest: f64,
}

/// The ranges and criteria of a SUMIFS, and the range it adds up.
pub(crate) type Question = (Vec<(Area, Key)>, Option<Area>);

#[derive(Default)]
struct Shared {
    /// How often each column was wanted, and its index once it has one.
    columns: HashMap<Area, (u32, Option<Rc<ColumnIndex>>)>,
    totals: HashMap<CellAddr, (u32, Totals)>,
    tallies: HashMap<Question, Tally>,
    series: HashMap<Source, Result<Rc<Series>, ErrorKind>>,
    cells: usize,
}

#[derive(Default)]
pub(crate) struct Cache(RefCell<Shared>);

impl Cache {
    pub fn clear(&self) {
        let mut shared = self.0.borrow_mut();
        if !shared.columns.is_empty()
            || !shared.totals.is_empty()
            || !shared.tallies.is_empty()
            || !shared.series.is_empty()
        {
            *shared = Shared::default();
        }
    }

    /// The answer to a question some formula asked before.
    pub fn tally(&self, q: &Question) -> Option<Tally> {
        self.0.borrow().tallies.get(q).copied()
    }

    pub fn remember(&self, q: Question, answer: Tally) {
        const COST: usize = 32;
        let mut shared = self.0.borrow_mut();
        if shared.cells + COST <= MAX_CELLS {
            shared.cells += COST;
            shared.tallies.insert(q, answer);
        }
    }

    /// The series some formula made of the same cells.
    pub fn series(&self, s: &Source) -> Option<Result<Rc<Series>, ErrorKind>> {
        self.0.borrow().series.get(s).cloned()
    }

    pub fn remember_series(&self, s: Source, made: &Result<Rc<Series>, ErrorKind>) {
        let mut shared = self.0.borrow_mut();
        let cost = made.as_ref().map_or(32, |s| s.size());
        if shared.cells + cost <= MAX_CELLS {
            shared.cells += cost;
            shared.series.insert(s, made.clone());
        }
    }

    /// The index of the first `rows` cells of a column, if it is worth one.
    /// `charge` is told the cells read to make it.
    pub fn column(
        &self,
        column: Area,
        rows: u32,
        date1904: bool,
        cell: &dyn Fn(u32) -> Value,
        charge: &dyn Fn(u64) -> Result<(), ErrorKind>,
    ) -> Option<Rc<ColumnIndex>> {
        if rows < SHORT {
            return None;
        }
        let mut shared = self.0.borrow_mut();
        let full = shared.cells + INDEX_COST * rows as usize > MAX_CELLS;
        let (wanted, index) = shared.columns.entry(column).or_default();
        if index.is_none() {
            *wanted += 1;
            if *wanted < WORTH_IT || full || charge(u64::from(rows)).is_err() {
                return None;
            }
            *index = Some(Rc::new(ColumnIndex::new(rows, date1904, cell)));
            let index = index.clone();
            shared.cells += INDEX_COST * rows as usize;
            return index;
        }
        index.clone()
    }

    /// The sum of the numbers in `rows` cells from `first` down, added from
    /// the top as a plain sum would, if others have started there.
    pub fn sum(
        &self,
        first: CellAddr,
        rows: u32,
        cell: &dyn Fn(u32) -> Value,
        charge: &dyn Fn(u64) -> Result<(), ErrorKind>,
    ) -> Option<Result<f64, ErrorKind>> {
        if rows < SHORT {
            return None;
        }
        let mut shared = self.0.borrow_mut();
        let left = MAX_CELLS - shared.cells.min(MAX_CELLS);
        let (wanted, totals) = shared.totals.entry(first).or_default();
        *wanted += 1;
        let known = totals.sums.len();
        let missing = (rows as usize).saturating_sub(known);
        if *wanted < WORTH_IT || missing > left || charge(missing as u64).is_err() {
            return None;
        }
        let mut sum = totals.sums.last().copied().unwrap_or(0.0);
        for row in known..rows as usize {
            if totals.error.is_some() {
                break;
            }
            match cell(row as u32) {
                Value::Number(n) => sum += n,
                Value::Error(k) => {
                    totals.error = Some(k);
                    break;
                }
                _ => {}
            }
            totals.sums.push(sum);
        }
        let result = match totals.sums.get(rows as usize - 1) {
            Some(sum) => Ok(*sum),
            None => Err(totals.error.unwrap_or(ErrorKind::Num)),
        };
        let added = totals.sums.len() - known;
        shared.cells += added;
        Some(result)
    }
}
