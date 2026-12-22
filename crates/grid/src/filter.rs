//! Filtering rows by the values of their columns.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use ed_formula::parse_number;
use ed_model::sheet::{
    CellRef, CellValue, Compare, Condition, Criteria, DateGroup, Filter, Lines, Sheet, SheetPart,
    StyleId,
};
use ed_model::sheet_ops::{Formulas, SheetOp};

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

/// Which filter: a sheet has one of its own, and so has every table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FilterOf {
    #[default]
    Sheet,
    /// The table with this id.
    Table(u32),
}

/// A column of a filter, counted from its left. A plain number is one of
/// the sheet's own filter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FilterColumn {
    pub of: FilterOf,
    pub column: u32,
}

impl From<u32> for FilterColumn {
    fn from(column: u32) -> Self {
        FilterColumn {
            of: FilterOf::Sheet,
            column,
        }
    }
}

/// The filters of a sheet.
pub(crate) fn filters(s: &Sheet) -> impl Iterator<Item = (FilterOf, &Filter)> {
    let own = s.filter.as_deref().map(|f| (FilterOf::Sheet, f));
    let tables = s.tables.iter();
    own.into_iter()
        .chain(tables.filter_map(|t| Some((FilterOf::Table(t.id), t.filter.as_deref()?))))
}

/// The filters that leave rows out.
pub(crate) fn active(s: &Sheet) -> impl Iterator<Item = (FilterOf, &Filter)> {
    filters(s).filter(|(_, f)| !f.columns.is_empty())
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

    pub fn filter_of(&self, sheet: usize, of: FilterOf) -> Option<&Filter> {
        filters(self.sheet(sheet)?).find_map(|(o, f)| (o == of).then_some(f))
    }

    /// The filter a command on `at` is about: that of its table, or the
    /// sheet's.
    pub(crate) fn filter_for(&self, sheet: usize, at: CellRef) -> FilterOf {
        let table = self.table_of(sheet, at);
        table.map_or(FilterOf::Sheet, |t| FilterOf::Table(t.id))
    }

    /// Puts a filter on `range`, whose first row is the header, or with
    /// `None` takes it away and shows its rows.
    pub fn set_filter(&mut self, sheet: usize, range: Option<Rect>) -> Result<(), BookError> {
        let new = range.map(|r| Filter {
            range: r.into(),
            columns: Default::default(),
        });
        self.replace_filters(sheet, "Filter", vec![(FilterOf::Sheet, new)])
    }

    /// Shows or hides the filter buttons of a table.
    pub fn set_table_filter(&mut self, sheet: usize, id: u32, on: bool) -> Result<(), BookError> {
        let table = self
            .sheet(sheet)
            .and_then(|s| s.tables.iter().find(|t| t.id == id));
        let new = table.filter(|_| on).map(|t| Filter {
            range: t.filter_range(),
            columns: Default::default(),
        });
        self.replace_filters(sheet, "Filter", vec![(FilterOf::Table(id), new)])
    }

    /// Filters by one column; `None` takes its condition away.
    pub fn filter_column(
        &mut self,
        sheet: usize,
        column: impl Into<FilterColumn>,
        criteria: Option<Criteria>,
    ) -> Result<(), BookError> {
        let FilterColumn { of, column } = column.into();
        let Some(mut f) = self.filter_of(sheet, of).cloned() else {
            return Err(BookError::Refused("There is no filter on this sheet"));
        };
        match criteria {
            Some(c) => f.columns.insert(column, c),
            None => f.columns.remove(&column),
        };
        self.replace_filters(sheet, "Filter", vec![(of, Some(f))])
    }

    /// Shows only the rows with the value of the cell at `at` in its column,
    /// putting a filter on the table around it if there is none.
    pub fn filter_by_cell(&mut self, sheet: usize, at: CellRef) -> Result<(), BookError> {
        let covers = |f: &&Filter| Rect::from(f.range).contains(at);
        let of = self.filter_for(sheet, at);
        let table = self
            .table_of(sheet, at)
            .map(|t| Rect::from(t.filter_range()));
        let mut f = match self.filter_of(sheet, of).filter(covers) {
            Some(f) => f.clone(),
            None => {
                let around = || self.table_at(sheet, Rect::cell(at)).0;
                let range = table.unwrap_or_else(around);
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
        self.replace_filters(sheet, "Filter", vec![(of, Some(f))])
    }

    /// Filters again after cells changed, new rows below included.
    pub fn reapply_filter(&mut self, sheet: usize) -> Result<(), BookError> {
        if let Some(a) = self.advanced(sheet) {
            return self.filter_by_cells(sheet, &a, "Reapply filter");
        }
        let all = self.sheet(sheet).into_iter().flat_map(filters);
        let again = all.map(|(of, f)| (of, Some(f.clone()))).collect();
        self.replace_filters(sheet, "Reapply filter", again)
    }

    /// Shows every row, keeping the buttons of the filters.
    pub fn clear_filter(&mut self, sheet: usize) -> Result<(), BookError> {
        let all = self.sheet(sheet).into_iter().flat_map(active);
        let open = |(of, f): (FilterOf, &Filter)| {
            let f = Filter {
                range: f.range,
                columns: Default::default(),
            };
            (of, Some(f))
        };
        let open = all.map(open).collect();
        self.replace_filters(sheet, "Clear filter", open)
    }

    fn replace_filters(
        &mut self,
        sheet: usize,
        label: &str,
        new: Vec<(FilterOf, Option<Filter>)>,
    ) -> Result<(), BookError> {
        let Some(s) = self.sheet(sheet) else {
            return Ok(());
        };
        let mut hidden = s.hidden_rows.clone();
        let mut filter = s.filter.as_deref().cloned();
        let mut tables = s.tables.clone();
        // The rows of the old filters show again, whatever comes next.
        let mut shown = Vec::new();
        // One by conditions in cells ends with any change to the filters.
        let list = self.advanced_list(sheet);
        if let Some(r) = list {
            hidden.set(r.top, r.bottom, None);
            shown.push(r.into());
        }
        for (of, new) in new {
            if let Some(old) = self.filter_of(sheet, of) {
                hidden.set(old.range.top, old.range.bottom, None);
                shown.push(old.range);
            }
            shown.extend(new.as_ref().map(|f| f.range));
            match of {
                FilterOf::Sheet => {
                    filter = new.map(|f| Filter {
                        range: self.filled_down(sheet, f.range.into()).into(),
                        ..f
                    });
                }
                FilterOf::Table(id) => {
                    if let Some(t) = tables.iter_mut().find(|t| t.id == id) {
                        t.filter = new.map(Box::new);
                    }
                }
            }
        }
        // Filters of tables side by side share rows.
        let shares = |f: &&Filter| {
            let (top, bottom) = (f.range.top, f.range.bottom);
            shown.iter().any(|r| r.top <= bottom && top <= r.bottom)
        };
        let all = tables.iter().filter_map(|t| t.filter.as_deref());
        let all = filter.as_ref().into_iter().chain(all);
        for f in all.filter(|f| !f.columns.is_empty()).filter(shares) {
            hidden = self.left_out(sheet, f, &hidden, None);
        }
        let mut ops = Vec::new();
        if tables != s.tables {
            ops.push(SheetOp::ChangeTables {
                sheet,
                tables,
                formulas: Formulas::default(),
            });
        }
        let mut put = |part: SheetPart| {
            if s.part(part.kind()) != part {
                ops.push(SheetOp::SetPart { sheet, part });
            }
        };
        put(SheetPart::Filter(filter.map(Box::new)));
        put(SheetPart::HiddenRows(hidden));
        if list.is_some() {
            let names = crate::table_criteria::without_list(self.names(), sheet);
            ops.push(SheetOp::SetNames(names));
        }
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
    pub fn filter_choices(&self, sheet: usize, column: impl Into<FilterColumn>) -> Vec<Choice> {
        let FilterColumn { of, column } = column.into();
        let Some(f) = self.filter_of(sheet, of) else {
            return Vec::new();
        };
        let left_out = self.left_out(sheet, f, &Lines::default(), Some(column));
        let days = Days::new(self, sheet);
        type Key = Result<DateGroup, String>;
        let mut found: HashMap<Key, (CellValue, Choice)> = HashMap::new();
        let last = match of {
            FilterOf::Sheet => self.filled_down(sheet, f.range.into()).bottom,
            FilterOf::Table(_) => f.range.bottom,
        };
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
        match active(self.sheet(sheet)?).next() {
            Some((_, f)) => self.records_in(sheet, f.range.into()),
            None => self.advanced_records(sheet),
        }
    }

    /// The same for the filter that `at` is in, or else any.
    pub(crate) fn records_at(&self, sheet: usize, at: CellRef) -> Option<Records> {
        let mut all = active(self.sheet(sheet)?);
        match all.find(|(_, f)| f.range.contains(at)) {
            Some((_, f)) => self.records_in(sheet, f.range.into()),
            None => self.records(sheet),
        }
    }

    /// The same for a list with its headings.
    pub(crate) fn records_in(&self, sheet: usize, list: Rect) -> Option<Records> {
        let s = self.sheet(sheet)?;
        let (first, last) = (list.top + 1, list.bottom);
        let runs = s.hidden_rows.runs();
        let from = runs.partition_point(|r| r.last < first);
        let hidden: u32 = runs[from..]
            .iter()
            .take_while(|r| r.first <= last)
            .map(|r| r.last.min(last) - r.first.max(first) + 1)
            .sum();
        let all = list.bottom - list.top;
        Some(Records {
            shown: all - hidden,
            all,
        })
    }
}
