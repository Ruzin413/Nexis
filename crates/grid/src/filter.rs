//! Filtering rows by the values of their columns.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use ed_formula::parse_number;
use ed_model::sheet::{
    CellRef, CellValue, Compare, Condition, Criteria, DateGroup, Filter, Lines, SheetPart, StyleId,
};
use ed_model::sheet_ops::SheetOp;

use crate::book::{Book, BookError};
use crate::clip::cell_text;
use crate::dates::{Period, day_of};
use crate::format::{Kind, kind};
use crate::nav::Rect;
use crate::sort::compare_values;

/// A value of a column, as the filter's list shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    /// Empty for blank cells.
    pub shown: String,
    pub count: usize,
    pub number: bool,
    /// The day, for dates. The times of a day are one choice.
    pub date: Option<DateGroup>,
}

/// How many rows below the header show, of how many there are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Records {
    pub shown: u32,
    pub all: u32,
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

    fn holds(&self, value: &CellValue, shown: &dyn Fn() -> String) -> bool {
        let equal = || match (self.number, value) {
            (Some(n), CellValue::Number(v)) => n == *v,
            _ if self.text.trim().is_empty() => shown().is_empty(),
            _ => self.matches(&shown()),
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
    Values(HashSet<String>, bool, HashSet<DateGroup>),
    Tests(Test, Option<Test>, bool),
    /// Numbers on this side of a limit.
    Numbers(Compare, f64),
    Period(Period, bool),
    /// No row at all: the largest of no numbers.
    Nothing,
    /// Not known here: rows it hid stay hidden.
    Other,
}

impl Keep {
    /// `numbers` gives those of the whole column.
    fn new(c: &Criteria, book: &Book, numbers: impl FnOnce() -> Vec<f64>) -> Keep {
        match c {
            Criteria::Values {
                shown,
                blanks,
                dates,
            } => {
                let texts = shown.iter().map(|s| s.to_lowercase()).collect();
                Keep::Values(texts, *blanks, dates.iter().copied().collect())
            }
            Criteria::Custom {
                first,
                second,
                both,
            } => Keep::Tests(Test::new(first), second.as_ref().map(Test::new), *both),
            Criteria::Top {
                count,
                percent,
                bottom,
            } => {
                let mut all = numbers();
                let last = match percent {
                    true => all.len() as f64 * count / 100.0,
                    false => *count,
                };
                if all.is_empty() {
                    return Keep::Nothing;
                }
                let at = (last.max(1.0) as usize).min(all.len()) - 1;
                let (_, limit, _) = all.select_nth_unstable_by(at, |a, b| match bottom {
                    true => a.total_cmp(b),
                    false => b.total_cmp(a),
                });
                let side = match bottom {
                    true => Compare::LessOrEqual,
                    false => Compare::GreaterOrEqual,
                };
                Keep::Numbers(side, *limit)
            }
            Criteria::Dynamic(name) => {
                let side = match name.as_str() {
                    "aboveAverage" => Compare::Greater,
                    "belowAverage" => Compare::Less,
                    name => {
                        let date1904 = book.workbook().date1904;
                        return match Period::new(name, book.today(), date1904) {
                            Some(p) => Keep::Period(p, date1904),
                            None => Keep::Other,
                        };
                    }
                };
                let all = numbers();
                match all.is_empty() {
                    true => Keep::Nothing,
                    false => Keep::Numbers(side, all.iter().sum::<f64>() / all.len() as f64),
                }
            }
            Criteria::Other(_) => Keep::Other,
        }
    }

    /// `day` is asked for cells that show dates.
    fn keeps(
        &self,
        value: &CellValue,
        shown: &dyn Fn() -> String,
        day: impl FnOnce() -> Option<DateGroup>,
        hidden: bool,
    ) -> bool {
        match self {
            Keep::Values(texts, blanks, dates) => {
                if !dates.is_empty()
                    && let Some(d) = day()
                    && [
                        d,
                        DateGroup { day: None, ..d },
                        DateGroup {
                            day: None,
                            month: None,
                            ..d
                        },
                    ]
                    .iter()
                    .any(|d| dates.contains(d))
                {
                    return true;
                }
                let shown = shown();
                match shown.is_empty() {
                    true => *blanks,
                    false => texts.contains(&shown.to_lowercase()),
                }
            }
            Keep::Tests(first, None, _) => first.holds(value, shown),
            Keep::Tests(a, Some(b), true) => a.holds(value, shown) && b.holds(value, shown),
            Keep::Tests(a, Some(b), false) => a.holds(value, shown) || b.holds(value, shown),
            Keep::Numbers(side, limit) => match value {
                CellValue::Number(n) => match side {
                    Compare::Greater => n > limit,
                    Compare::GreaterOrEqual => n >= limit,
                    Compare::Less => n < limit,
                    _ => n <= limit,
                },
                _ => false,
            },
            Keep::Period(p, date1904) => match value {
                CellValue::Number(n) => p.contains(*n, *date1904),
                _ => false,
            },
            Keep::Nothing => false,
            Keep::Other => !hidden,
        }
    }
}

/// Finds the days of cells, looking at each style once.
struct Days<'a> {
    book: &'a Book,
    sheet: usize,
    seen: RefCell<HashMap<StyleId, bool>>,
}

impl<'a> Days<'a> {
    fn new(book: &'a Book, sheet: usize) -> Self {
        Days {
            book,
            sheet,
            seen: RefCell::default(),
        }
    }

    fn day(&self, at: CellRef, value: &CellValue) -> Option<DateGroup> {
        let CellValue::Number(n) = value else {
            return None;
        };
        let id = self.book.sheet(self.sheet)?.style_at(at);
        let is_date = *self.seen.borrow_mut().entry(id).or_insert_with(|| {
            let code = &self.book.cell_style(self.sheet, at).number_format;
            matches!(kind(code), Kind::Date { date: true, .. })
        });
        is_date.then(|| day_of(*n, self.book.workbook().date1904))?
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
        let day = Days::new(self, sheet).day(at, &self.value_at(sheet, at));
        let text = !blanks && day.is_none();
        let criteria = Criteria::Values {
            shown: text.then_some(shown).into_iter().collect(),
            blanks,
            dates: day.into_iter().collect(),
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
            .map(|(c, k)| {
                let col = f.range.left + c;
                let numbers = || {
                    (f.range.top + 1..=f.range.bottom)
                        .filter_map(|row| match *self.value_at(sheet, CellRef { row, col }) {
                            CellValue::Number(n) => Some(n),
                            _ => None,
                        })
                        .collect()
                };
                (col, Keep::new(k, self, numbers))
            })
            .collect();
        let days = Days::new(self, sheet);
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
                let value = self.value_at(sheet, at);
                let shown = || cell_text(self, sheet, at);
                keep.keeps(&value, &shown, || days.day(at, &value), was)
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
        let days = Days::new(self, sheet);
        type Key = Result<DateGroup, String>;
        let mut found: HashMap<Key, (CellValue, Choice)> = HashMap::new();
        let last = self.filled_down(sheet, f.range.into()).bottom;
        for row in f.range.top + 1..=last {
            if left_out.contains(row) {
                continue;
            }
            let at = CellRef {
                row,
                col: f.range.left + column,
            };
            let value = self.value_at(sheet, at);
            let date = days.day(at, &value);
            // Every time of a day is the day itself.
            let known = date.and_then(|d| found.get_mut(&Ok(d)));
            if let Some((_, choice)) = known {
                choice.count += 1;
                continue;
            }
            let shown = cell_text(self, sheet, at);
            let key = date.ok_or_else(|| shown.to_lowercase());
            let number = matches!(*value, CellValue::Number(_));
            let (_, choice) = found.entry(key).or_insert_with(|| {
                let choice = Choice {
                    shown,
                    count: 0,
                    number,
                    date,
                };
                (value.into_owned(), choice)
            });
            choice.count += 1;
        }
        let mut list: Vec<_> = found.into_values().collect();
        list.sort_by(|(a, x), (b, y)| {
            let blank = x.shown.is_empty().cmp(&y.shown.is_empty());
            blank
                .then_with(|| compare_values(a, b))
                .then_with(|| x.shown.cmp(&y.shown))
        });
        list.into_iter().map(|(_, choice)| choice).collect()
    }

    /// How many rows the filter shows; `None` while it leaves nothing out.
    pub fn records(&self, sheet: usize) -> Option<Records> {
        let s = self.sheet(sheet)?;
        let f = s.filter.as_ref().filter(|f| !f.columns.is_empty())?;
        let (first, last) = (f.range.top + 1, f.range.bottom);
        let runs = s.hidden_rows.runs();
        let from = runs.partition_point(|r| r.last < first);
        let hidden: u32 = runs[from..]
            .iter()
            .take_while(|r| r.first <= last)
            .map(|r| r.last.min(last) - r.first.max(first) + 1)
            .sum();
        let all = f.range.bottom - f.range.top;
        Some(Records {
            shown: all - hidden,
            all,
        })
    }
}
