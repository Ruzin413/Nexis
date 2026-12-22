//! Filtering rows by the values of their columns.

use std::collections::{HashMap, HashSet};

use ed_formula::parse_number;
use ed_model::sheet::{
    Cell, CellRef, CellValue, Compare, Condition, Criteria, Filter, Lines, SheetPart,
};
use ed_model::sheet_ops::SheetOp;

use crate::book::{Book, BookError};
use crate::clip::cell_text;
use crate::nav::Rect;
use crate::sort::compare_values;

/// A value of a column, as the filter's list shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    /// Empty for blank cells.
    pub shown: String,
    pub count: usize,
}

/// A condition ready to be asked of many cells.
struct Test {
    op: Compare,
    number: Option<f64>,
    /// Lower case; split at `*`, with `None` for `?`.
    pattern: Vec<Vec<Option<char>>>,
    text: String,
}

impl Test {
    fn new(c: &Condition) -> Test {
        let text = c.value.to_lowercase();
        let mut pattern = vec![Vec::new()];
        let mut chars = text.chars();
        while let Some(ch) = chars.next() {
            let one = match ch {
                '*' => {
                    pattern.push(Vec::new());
                    continue;
                }
                '?' => None,
                '~' => Some(chars.next().unwrap_or('~')),
                ch => Some(ch),
            };
            if let Some(last) = pattern.last_mut() {
                last.push(one);
            }
        }
        Test {
            op: c.op,
            number: parse_number(&c.value, false),
            pattern,
            text,
        }
    }

    fn matches(&self, shown: &str) -> bool {
        let text: Vec<char> = shown.to_lowercase().chars().collect();
        let fits = |part: &[Option<char>], at: usize| {
            text.get(at..at + part.len())
                .is_some_and(|t| part.iter().zip(t).all(|(p, c)| p.is_none_or(|p| p == *c)))
        };
        let (first, rest) = self.pattern.split_first().expect("never empty");
        let Some((last, middle)) = rest.split_last() else {
            return text.len() == first.len() && fits(first, 0);
        };
        if !fits(first, 0) {
            return false;
        }
        // The earliest place for each part leaves the most for the others.
        let mut at = first.len();
        for part in middle {
            match (at..=text.len()).find(|&i| fits(part, i)) {
                Some(i) => at = i + part.len(),
                None => return false,
            }
        }
        text.len()
            .checked_sub(last.len())
            .is_some_and(|start| start >= at && fits(last, start))
    }

    fn holds(&self, cell: Option<&Cell>, shown: &str) -> bool {
        let value = cell.map_or(&CellValue::Empty, |c| &c.value);
        let equal = || match (self.number, value) {
            (Some(n), CellValue::Number(v)) => n == *v,
            _ if self.text.trim().is_empty() => shown.is_empty(),
            _ => self.matches(shown),
        };
        let order = || match (self.number, value) {
            (Some(n), CellValue::Number(v)) => v.partial_cmp(&n),
            (None, CellValue::Text(t)) => Some(t.to_lowercase().cmp(&self.text)),
            _ => None,
        };
        match self.op {
            Compare::Equal => equal(),
            Compare::NotEqual => !equal(),
            Compare::Less => order().is_some_and(|o| o.is_lt()),
            Compare::LessOrEqual => order().is_some_and(|o| o.is_le()),
            Compare::Greater => order().is_some_and(|o| o.is_gt()),
            Compare::GreaterOrEqual => order().is_some_and(|o| o.is_ge()),
        }
    }
}

enum Keep {
    Values(HashSet<String>, bool),
    Tests(Test, Option<Test>, bool),
    /// Not known here: rows it hid stay hidden.
    Other,
}

impl Keep {
    fn new(c: &Criteria) -> Keep {
        match c {
            Criteria::Values { shown, blanks } => {
                Keep::Values(shown.iter().map(|s| s.to_lowercase()).collect(), *blanks)
            }
            Criteria::Custom {
                first,
                second,
                both,
            } => Keep::Tests(Test::new(first), second.as_ref().map(Test::new), *both),
            Criteria::Other(_) => Keep::Other,
        }
    }

    fn keeps(&self, cell: Option<&Cell>, shown: &str, hidden: bool) -> bool {
        match self {
            Keep::Values(_, blanks) if shown.is_empty() => *blanks,
            Keep::Values(set, _) => set.contains(&shown.to_lowercase()),
            Keep::Tests(first, None, _) => first.holds(cell, shown),
            Keep::Tests(a, Some(b), true) => a.holds(cell, shown) && b.holds(cell, shown),
            Keep::Tests(a, Some(b), false) => a.holds(cell, shown) || b.holds(cell, shown),
            Keep::Other => !hidden,
        }
    }
}

impl Book {
    pub fn filter(&self, sheet: usize) -> Option<&Filter> {
        self.sheet(sheet)?.filter.as_deref()
    }

    /// Puts a filter on `range`, whose first row is the header, or with
    /// `None` takes it away and shows its rows.
    pub fn set_filter(&mut self, sheet: usize, range: Option<Rect>) -> Result<(), BookError> {
        let new = range.map(|r| Filter {
            range: r.into(),
            columns: Default::default(),
        });
        self.replace_filter(sheet, "Filter", new)
    }

    /// Filters by one column, counted from the left of the filter; `None`
    /// takes its condition away.
    pub fn filter_column(
        &mut self,
        sheet: usize,
        column: u32,
        criteria: Option<Criteria>,
    ) -> Result<(), BookError> {
        let Some(mut f) = self.filter(sheet).cloned() else {
            return Err(BookError::Refused("There is no filter on this sheet"));
        };
        match criteria {
            Some(c) => f.columns.insert(column, c),
            None => f.columns.remove(&column),
        };
        self.replace_filter(sheet, "Filter", Some(f))
    }

    /// Shows only the rows with the value of the cell at `at` in its column,
    /// putting a filter on the table around it if there is none.
    pub fn filter_by_cell(&mut self, sheet: usize, at: CellRef) -> Result<(), BookError> {
        let covers = |f: &&Filter| Rect::from(f.range).contains(at);
        let mut f = match self.filter(sheet).filter(covers) {
            Some(f) => f.clone(),
            None => {
                let (range, _) = self.table_at(sheet, Rect::cell(at));
                Filter {
                    range: range.into(),
                    columns: Default::default(),
                }
            }
        };
        if at.row <= f.range.top || at.row > f.range.bottom {
            return Err(BookError::Refused("Select a cell below the header first"));
        }
        let shown = cell_text(self, sheet, at);
        let blanks = shown.is_empty();
        let criteria = Criteria::Values {
            shown: if blanks { Vec::new() } else { vec![shown] },
            blanks,
        };
        f.columns.insert(at.col - f.range.left, criteria);
        self.replace_filter(sheet, "Filter", Some(f))
    }

    /// Filters again after cells changed, new rows below included.
    pub fn reapply_filter(&mut self, sheet: usize) -> Result<(), BookError> {
        let f = self.filter(sheet).cloned();
        self.replace_filter(sheet, "Reapply filter", f)
    }

    /// Shows every row, keeping the filter's buttons.
    pub fn clear_filter(&mut self, sheet: usize) -> Result<(), BookError> {
        let Some(mut f) = self.filter(sheet).cloned() else {
            return Ok(());
        };
        f.columns.clear();
        self.replace_filter(sheet, "Clear filter", Some(f))
    }

    fn replace_filter(
        &mut self,
        sheet: usize,
        label: &str,
        mut filter: Option<Filter>,
    ) -> Result<(), BookError> {
        let Some(s) = self.sheet(sheet) else {
            return Ok(());
        };
        if let Some(f) = &mut filter {
            f.range = self.filled_down(sheet, f.range.into()).into();
        }
        let mut hidden = s.hidden_rows.clone();
        // The rows of the old filter show again, whatever comes next.
        if let Some(old) = &s.filter {
            hidden.set(old.range.top, old.range.bottom, None);
        }
        if let Some(f) = filter.as_ref().filter(|f| !f.columns.is_empty()) {
            hidden = self.left_out(sheet, f, &hidden, None);
        }
        let mut ops = Vec::new();
        let mut put = |part: SheetPart| {
            if s.part(part.kind()) != part {
                ops.push(SheetOp::SetPart { sheet, part });
            }
        };
        put(SheetPart::Filter(filter.map(Box::new)));
        put(SheetPart::HiddenRows(hidden));
        Ok(self.apply(label, &ops)?)
    }

    /// `hidden` with the rows that `f` leaves out, leaving the condition of
    /// column `but` aside.
    fn left_out(&self, sheet: usize, f: &Filter, hidden: &Lines, but: Option<u32>) -> Lines {
        let conditions: Vec<(u32, Keep)> = f
            .columns
            .iter()
            .filter(|(c, _)| Some(**c) != but)
            .map(|(c, k)| (f.range.left + c, Keep::new(k)))
            .collect();
        let was_hidden = self.sheet(sheet).map(|s| &s.hidden_rows);
        let mut out = Lines::default();
        let (first, last) = (f.range.top + 1, f.range.bottom);
        for r in hidden.runs().iter().take_while(|r| r.first < first) {
            out.push(r.first, r.last.min(first - 1), ());
        }
        for row in first..=last {
            let was = was_hidden.is_some_and(|h| h.contains(row));
            let keep = conditions.iter().all(|(col, keep)| {
                let at = CellRef { row, col: *col };
                keep.keeps(self.cell(sheet, at), &cell_text(self, sheet, at), was)
            });
            if !keep || hidden.contains(row) {
                out.push(row, row, ());
            }
        }
        for r in hidden.runs().iter().filter(|r| r.last > last) {
            out.push(r.first.max(last + 1), r.last, ());
        }
        out
    }

    /// The different values of a column among the rows the other columns
    /// keep, sorted, blanks last.
    pub fn filter_choices(&self, sheet: usize, column: u32) -> Vec<Choice> {
        let Some(f) = self.filter(sheet) else {
            return Vec::new();
        };
        let left_out = self.left_out(sheet, f, &Lines::default(), Some(column));
        let mut found: HashMap<String, (usize, CellValue, String)> = HashMap::new();
        let last = self.filled_down(sheet, f.range.into()).bottom;
        for row in f.range.top + 1..=last {
            if left_out.contains(row) {
                continue;
            }
            let at = CellRef {
                row,
                col: f.range.left + column,
            };
            let shown = cell_text(self, sheet, at);
            let entry = found.entry(shown.to_lowercase()).or_insert_with(|| {
                let value = self.cell(sheet, at).map(|c| c.value.clone());
                (0, value.unwrap_or_default(), shown)
            });
            entry.0 += 1;
        }
        let mut list: Vec<_> = found.into_values().collect();
        list.sort_by(|a, b| {
            let blank = a.2.is_empty().cmp(&b.2.is_empty());
            blank
                .then_with(|| compare_values(&a.1, &b.1))
                .then_with(|| a.2.cmp(&b.2))
        });
        list.into_iter()
            .map(|(count, _, shown)| Choice { shown, count })
            .collect()
    }
}
