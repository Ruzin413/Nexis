//! What a sheet has besides cells: merged ranges, row heights, hidden rows
//! and columns, frozen panes and the filter.

use std::collections::BTreeMap;

use super::{
    CellLink, CellRef, Comment, Outline, PageSetup, Pivot, Rule, Screen, SheetDrawing,
    SheetProtection, SheetTab, SparkGroup, Table, Validation,
};
use crate::sheet_ops::{MAX_COLS, MAX_ROWS};

/// A rectangle of cells, bounds inclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct CellRange {
    pub top: u32,
    pub left: u32,
    pub bottom: u32,
    pub right: u32,
}

impl From<CellRef> for CellRange {
    fn from(at: CellRef) -> CellRange {
        CellRange {
            top: at.row,
            left: at.col,
            bottom: at.row,
            right: at.col,
        }
    }
}

impl CellRange {
    pub fn contains(&self, at: CellRef) -> bool {
        (self.top..=self.bottom).contains(&at.row) && (self.left..=self.right).contains(&at.col)
    }

    pub fn intersects(&self, o: &CellRange) -> bool {
        self.top <= o.bottom && o.top <= self.bottom && self.left <= o.right && o.left <= self.right
    }

    pub fn is_cell(&self) -> bool {
        self.top == self.bottom && self.left == self.right
    }

    /// Bounds in order and inside the sheet.
    pub fn is_valid(&self) -> bool {
        self.top <= self.bottom
            && self.left <= self.right
            && self.bottom < MAX_ROWS
            && self.right < MAX_COLS
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Run<T> {
    pub first: u32,
    pub last: u32,
    pub value: T,
}

/// Values of rows or columns, stored as runs: a height for a million rows is
/// one entry. Sorted; neighbours with the same value are joined, so equal
/// contents compare equal.
#[derive(Clone, Debug, PartialEq)]
pub struct Runs<T>(Vec<Run<T>>);

/// A set of rows or columns.
pub type Lines = Runs<()>;

impl<T> Default for Runs<T> {
    fn default() -> Self {
        Runs(Vec::new())
    }
}

impl<T: Copy + PartialEq> Runs<T> {
    pub fn runs(&self) -> &[Run<T>] {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Index of the first run that ends at or after `i`.
    fn from(&self, i: u32) -> usize {
        self.0.partition_point(|r| r.last < i)
    }

    pub fn get(&self, i: u32) -> Option<T> {
        let r = self.0.get(self.from(i))?;
        (r.first <= i).then_some(r.value)
    }

    pub fn contains(&self, i: u32) -> bool {
        self.get(i).is_some()
    }

    /// Adds a run after all others. Building a list in order this way takes
    /// no searching.
    pub fn push(&mut self, first: u32, last: u32, value: T) {
        match self.0.last_mut() {
            Some(r) if r.value == value && r.last.checked_add(1) == Some(first) => r.last = last,
            _ => self.0.push(Run { first, last, value }),
        }
    }

    /// Sets `first..=last`, or clears it with `None`.
    pub fn set(&mut self, first: u32, last: u32, value: Option<T>) {
        let from = self.from(first);
        let to = self.0.partition_point(|r| r.first <= last);
        let mut middle = Runs(Vec::new());
        if let Some(r) = self.0[from..to].first().filter(|r| r.first < first) {
            middle.push(r.first, first - 1, r.value);
        }
        if let Some(v) = value {
            middle.push(first, last, v);
        }
        if let Some(r) = self.0[from..to].last().filter(|r| r.last > last) {
            middle.push(last + 1, r.last, r.value);
        }
        // Take in the neighbours, which may join.
        let start = from.saturating_sub(1);
        let end = (to + 1).min(self.0.len());
        let mut new = Runs(Vec::new());
        let around = self.0[start..from]
            .iter()
            .chain(&middle.0)
            .chain(&self.0[to..end]);
        for r in around {
            new.push(r.first, r.last, r.value);
        }
        self.0.splice(start..end, new.0);
    }

    /// The first line from `i` on without a value.
    pub fn next_free(&self, mut i: u32) -> u32 {
        for r in &self.0[self.from(i)..] {
            if r.first > i {
                break;
            }
            i = r.last.saturating_add(1);
        }
        i
    }

    /// The last line up to `i` without a value.
    pub fn prev_free(&self, mut i: u32) -> Option<u32> {
        let end = self.0.partition_point(|r| r.first <= i);
        for r in self.0[..end].iter().rev() {
            if r.last < i {
                break;
            }
            i = r.first.checked_sub(1)?;
        }
        Some(i)
    }

    /// Makes room for `count` lines at `at`; what passes `limit` is dropped.
    pub fn insert_lines(&mut self, at: u32, count: u32, limit: u32) {
        let mut new = Runs(Vec::new());
        for r in &self.0 {
            if r.first < at {
                new.push(r.first, r.last.min(at - 1), r.value);
            }
            if r.last >= at {
                let first = r.first.max(at).saturating_add(count);
                let last = r.last.saturating_add(count).min(limit - 1);
                if first <= last {
                    new.push(first, last, r.value);
                }
            }
        }
        *self = new;
    }

    pub fn delete_lines(&mut self, at: u32, count: u32) {
        let end = at.saturating_add(count);
        let mut new = Runs(Vec::new());
        for r in &self.0 {
            if r.first < at {
                new.push(r.first, r.last.min(at - 1), r.value);
            }
            if r.last >= end {
                new.push(r.first.max(end) - count, r.last - count, r.value);
            }
        }
        *self = new;
    }

    /// Whether the runs are in order, apart and end before `limit`.
    pub(crate) fn is_valid(&self, limit: u32) -> bool {
        self.0.iter().all(|r| r.first <= r.last && r.last < limit)
            && self.0.windows(2).all(|w| w[0].last < w[1].first)
    }
}

/// Rows and columns that stay in view, counted from the top left.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Frozen {
    pub rows: u32,
    pub cols: u32,
}

/// The filter of a sheet. Rows it leaves out are in `Sheet::hidden_rows`.
#[derive(Clone, Debug, PartialEq)]
pub struct Filter {
    /// The header row and the rows below it.
    pub range: CellRange,
    /// By column, counted from the left of `range`.
    pub columns: BTreeMap<u32, Criteria>,
}

/// Which cells of a column a filter keeps.
#[derive(Clone, Debug, PartialEq)]
pub enum Criteria {
    /// Cells that show one of these texts, ignoring case, and those with a
    /// date in one of `dates`.
    Values {
        shown: Vec<String>,
        blanks: bool,
        dates: Vec<DateGroup>,
    },
    Custom {
        first: Condition,
        second: Option<Condition>,
        /// Both conditions must hold, instead of one.
        both: bool,
    },
    /// The largest numbers of the column, or the smallest.
    Top {
        count: f64,
        /// `count` is a percentage of the numbers.
        percent: bool,
        bottom: bool,
    },
    /// What a name of the file format stands for: `aboveAverage`,
    /// `lastMonth`, `Q2`.
    Dynamic(String),
    /// A kind this program does not evaluate, as the file writes it.
    Other(String),
}

/// A year, a month of it or a day.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DateGroup {
    pub year: i32,
    pub month: Option<u8>,
    /// Only with a month.
    pub day: Option<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Condition {
    pub op: Compare,
    /// A number, or a text in which `*` and `?` stand for any text and any
    /// character, and `~` takes the meaning from the one after it.
    pub value: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compare {
    Equal,
    NotEqual,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
}

/// The usable ones of these merged ranges, in order: at least two cells,
/// inside the sheet, none overlapping an earlier one.
pub fn usable_merges(mut list: Vec<CellRange>) -> Vec<CellRange> {
    list.retain(|m| m.is_valid() && !m.is_cell());
    list.sort_unstable();
    // Ranges that may reach the current row, by left column. They never
    // share a column, because an ended one is taken out before another
    // takes its place.
    let mut open: BTreeMap<u32, (u32, u32)> = BTreeMap::new();
    list.retain(|m| {
        while let Some((&left, &(right, bottom))) = open.range(..=m.right).next_back() {
            if right < m.left {
                break;
            }
            if bottom >= m.top {
                return false;
            }
            open.remove(&left);
        }
        open.insert(m.left, (m.right, m.bottom));
        true
    });
    list
}

/// One thing a sheet has besides cells, as [`crate::sheet_ops::SheetOp`]
/// replaces it.
#[derive(Clone, Debug, PartialEq)]
pub enum SheetPart {
    Merges(Vec<CellRange>),
    RowHeights(Runs<f64>),
    HiddenRows(Lines),
    HiddenCols(Lines),
    Frozen(Frozen),
    Filter(Option<Box<Filter>>),
    Rules(Vec<Rule>),
    Validations(Vec<Validation>),
    Comments(BTreeMap<CellRef, Comment>),
    Drawings(Vec<SheetDrawing>),
    Tables(Vec<Table>),
    Pivots(Vec<Pivot>),
    Outline(Box<Outline>),
    PageSetup(Box<PageSetup>),
    Screen(Screen),
    Tab(SheetTab),
    Links(Vec<CellLink>),
    Sparks(Vec<SparkGroup>),
    Protection(Box<SheetProtection>),
    Scenarios(Box<super::Scenarios>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PartKind {
    Merges,
    RowHeights,
    HiddenRows,
    HiddenCols,
    Frozen,
    Filter,
    Rules,
    Validations,
    Comments,
    Drawings,
    Tables,
    Pivots,
    Outline,
    PageSetup,
    Screen,
    Tab,
    Links,
    Sparks,
    Protection,
    Scenarios,
}

impl PartKind {
    pub const ALL: [PartKind; 20] = [
        PartKind::Merges,
        PartKind::RowHeights,
        PartKind::HiddenRows,
        PartKind::HiddenCols,
        PartKind::Frozen,
        PartKind::Filter,
        PartKind::Rules,
        PartKind::Validations,
        PartKind::Comments,
        PartKind::Drawings,
        PartKind::Tables,
        PartKind::Pivots,
        PartKind::Outline,
        PartKind::PageSetup,
        PartKind::Screen,
        PartKind::Tab,
        PartKind::Links,
        PartKind::Sparks,
        PartKind::Protection,
        PartKind::Scenarios,
    ];
}

impl SheetPart {
    pub fn kind(&self) -> PartKind {
        match self {
            SheetPart::Merges(_) => PartKind::Merges,
            SheetPart::RowHeights(_) => PartKind::RowHeights,
            SheetPart::HiddenRows(_) => PartKind::HiddenRows,
            SheetPart::HiddenCols(_) => PartKind::HiddenCols,
            SheetPart::Frozen(_) => PartKind::Frozen,
            SheetPart::Filter(_) => PartKind::Filter,
            SheetPart::Rules(_) => PartKind::Rules,
            SheetPart::Validations(_) => PartKind::Validations,
            SheetPart::Comments(_) => PartKind::Comments,
            SheetPart::Drawings(_) => PartKind::Drawings,
            SheetPart::Tables(_) => PartKind::Tables,
            SheetPart::Pivots(_) => PartKind::Pivots,
            SheetPart::Outline(_) => PartKind::Outline,
            SheetPart::PageSetup(_) => PartKind::PageSetup,
            SheetPart::Screen(_) => PartKind::Screen,
            SheetPart::Tab(_) => PartKind::Tab,
            SheetPart::Links(_) => PartKind::Links,
            SheetPart::Sparks(_) => PartKind::Sparks,
            SheetPart::Protection(_) => PartKind::Protection,
            SheetPart::Scenarios(_) => PartKind::Scenarios,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runs(list: &[(u32, u32, i32)]) -> Runs<i32> {
        let mut r = Runs::default();
        for &(a, b, v) in list {
            r.push(a, b, v);
        }
        r
    }

    #[test]
    fn runs_split_join_and_answer() {
        let mut r = runs(&[(2, 5, 1), (9, 9, 2)]);
        r.set(4, 4, Some(3));
        assert_eq!(r, runs(&[(2, 3, 1), (4, 4, 3), (5, 5, 1), (9, 9, 2)]));
        r.set(4, 4, Some(1));
        assert_eq!(r, runs(&[(2, 5, 1), (9, 9, 2)]));
        r.set(6, 8, Some(2));
        assert_eq!(r, runs(&[(2, 5, 1), (6, 9, 2)]));
        assert_eq!((r.get(1), r.get(5), r.get(6)), (None, Some(1), Some(2)));
        assert_eq!((r.next_free(1), r.next_free(2)), (1, 10));
        assert_eq!((r.prev_free(9), r.prev_free(10)), (Some(1), Some(10)));
        r.set(0, 7, None);
        assert_eq!(r, runs(&[(8, 9, 2)]));
        assert_eq!(runs(&[(0, 3, 1)]).prev_free(2), None);
    }

    #[test]
    fn runs_move_with_lines() {
        let mut r = runs(&[(2, 5, 1), (18, 19, 2)]);
        r.insert_lines(4, 3, 20);
        assert_eq!(r, runs(&[(2, 3, 1), (7, 8, 1)]));
        r.delete_lines(4, 3);
        assert_eq!(r, runs(&[(2, 5, 1)]));
        r.delete_lines(0, 3);
        assert_eq!(r, runs(&[(0, 2, 1)]));
    }

    #[test]
    fn overlapping_and_single_merges_are_dropped() {
        let m = |top, left, bottom, right| CellRange {
            top,
            left,
            bottom,
            right,
        };
        let good = [m(0, 0, 0, 3), m(1, 0, 4, 1), m(1, 2, 2, 5), m(3, 2, 3, 3)];
        let mut list = good.to_vec();
        list.reverse();
        list.extend([m(4, 1, 5, 6), m(7, 7, 7, 7), m(3, 3, 9, 3), m(9, 9, 8, 9)]);
        assert_eq!(usable_merges(list), good);
    }
}
