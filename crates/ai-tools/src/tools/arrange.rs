//! Tools for a sheet as a whole: one formula for many cells, sorting,
//! filtering, merged cells, sizes, frozen panes and names.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use ed_formula::{Expr, RefTarget, Reference, column_name, parse, parse_column};
use ed_model::sheet::{
    Cell, CellRange, CellRef, CellValue, Compare, Condition, Criteria, DefinedName, Filter, Lines,
    Sheet, SheetPart, name_problem, usable_merges,
};
use ed_model::sheet_ops::{
    Axis, FormulaText, MAX_COLS, MAX_ROW_HEIGHT, MAX_ROWS, SheetOp, StructureChange,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    MAX_EDIT_CELLS, OUTLINE_TEXT_CHARS, Tools, add_settled, cells_in, clip, has_content, iso_date,
    used_extent, value_json,
};
use crate::address::{
    Range, area_name, cell_name, parse_range, quote_sheet, range_name, sheet_arg,
};
use crate::formula::{Source, check_formula, rewrite_formula};
use crate::recalc::{Place, settle};

const MAX_ITEMS: usize = 200;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FillsArgs {
    fills: Vec<FillArgs>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FillArgs {
    range: String,
    formula: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SortArgs {
    range: String,
    by: Vec<SortBy>,
    #[serde(default)]
    header: Option<bool>,
    #[serde(default)]
    only_these_columns: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SortBy {
    column: String,
    #[serde(default)]
    descending: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FilterArgs {
    range: String,
    #[serde(default)]
    conditions: Vec<FilterBy>,
    #[serde(default)]
    remove: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FilterBy {
    column: String,
    keep: Keep,
    #[serde(default)]
    value: Value,
    #[serde(default)]
    value2: Value,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Keep {
    Equal,
    NotEqual,
    Greater,
    GreaterOrEqual,
    Less,
    LessOrEqual,
    Between,
    Contains,
    NotContains,
    Begins,
    Ends,
    Top,
    Bottom,
    AboveAverage,
    BelowAverage,
    Blank,
    NotBlank,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ArrangeArgs {
    #[serde(default)]
    sheet: Option<String>,
    #[serde(default)]
    merge: Vec<String>,
    #[serde(default)]
    unmerge: Vec<String>,
    #[serde(default)]
    freeze_rows: Option<u32>,
    #[serde(default)]
    freeze_columns: Option<u32>,
    #[serde(default)]
    row_heights: Vec<HeightArgs>,
    #[serde(default)]
    hide: Vec<String>,
    #[serde(default)]
    show: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HeightArgs {
    rows: String,
    height: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NamesArgs {
    names: Vec<NameArgs>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NameArgs {
    name: String,
    refers_to: String,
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
    fn of(value: Option<&CellValue>) -> Key {
        match value {
            None | Some(CellValue::Empty) => Key::Blank,
            Some(CellValue::Number(n)) => Key::Number(*n),
            Some(CellValue::Text(t)) if t.is_empty() => Key::Blank,
            Some(CellValue::Text(t)) => Key::Text(t.to_lowercase()),
            Some(CellValue::Bool(b)) => Key::Bool(*b),
            Some(CellValue::Error(_)) => Key::Error,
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

pub(super) fn cell_range(r: &Range) -> CellRange {
    CellRange {
        top: r.first.row,
        left: r.first.col,
        bottom: r.last.row,
        right: r.last.col,
    }
}

/// Whether the first row of a range is a header: texts only, with something
/// else or another look in the row below.
fn has_header(sheet: &Sheet, range: &Range) -> bool {
    if range.first.row == range.last.row {
        return false;
    }
    let first = Range {
        last: CellRef {
            row: range.first.row,
            ..range.last
        },
        ..*range
    };
    let mut any = false;
    let mut differs = false;
    for (at, cell) in cells_in(sheet, &first).filter(|(_, c)| has_content(c)) {
        if !matches!(cell.value, CellValue::Text(_)) || cell.formula.is_some() {
            return false;
        }
        any = true;
        let below = sheet.cells.get(&CellRef {
            row: at.row + 1,
            ..at
        });
        differs |= below.is_some_and(|b| {
            !matches!(b.value, CellValue::Text(_) | CellValue::Empty) || b.style != cell.style
        });
    }
    any && differs
}

/// The column meant by letters or by the text of its header.
fn column_of(name: &str, sheet: &Sheet, range: &Range, header: bool) -> Result<u32, String> {
    let name = name.trim();
    let inside = range.first.col..=range.last.col;
    let letters = parse_column(name.trim_start_matches('$')).filter(|c| inside.contains(c));
    let titles: Vec<(u32, &str)> = inside
        .filter(|_| header)
        .take(MAX_COLS as usize)
        .filter_map(|col| {
            let at = CellRef {
                row: range.first.row,
                col,
            };
            match &sheet.cells.get(&at)?.value {
                CellValue::Text(t) => Some((col, t.trim())),
                _ => None,
            }
        })
        .collect();
    let named: Vec<u32> = titles
        .iter()
        .filter(|(_, t)| t.to_lowercase() == name.to_lowercase())
        .map(|(c, _)| *c)
        .collect();
    match (letters, named.as_slice()) {
        (Some(c), []) => Ok(c),
        (None, [c]) => Ok(*c),
        (Some(c), [d]) if c == *d => Ok(c),
        (None, []) => {
            let titles: Vec<&str> = titles.iter().map(|(_, t)| *t).take(30).collect();
            Err(format!(
                "There is no column '{name}' in {}. Give a column letter from {} to {}{}.",
                area_name(range.first, range.last),
                column_name(range.first.col),
                column_name(range.last.col),
                match titles.as_slice() {
                    [] => String::new(),
                    t => format!(", or one of the headers {}", t.join(", ")),
                }
            ))
        }
        _ => Err(format!(
            "'{name}' can mean more than one column. Give its letter, from {} to {}.",
            column_name(range.first.col),
            column_name(range.last.col)
        )),
    }
}

/// The rows of `3`, `3:5`, or the columns of `C`, `C:D`.
fn lines(text: &str) -> Option<(Axis, u32, u32)> {
    let (a, b) = text.split_once(':').unwrap_or((text, text));
    let (a, b) = (a.trim(), b.trim());
    let row = |t: &str| t.parse().ok().filter(|r| (1..=MAX_ROWS).contains(r));
    if let (Some(a), Some(b)) = (row(a), row(b)) {
        return Some((Axis::Rows, a.min(b) - 1, a.max(b) - 1));
    }
    let (a, b) = (parse_column(a)?, parse_column(b)?);
    Some((Axis::Cols, a.min(b), a.max(b)))
}

pub(super) fn visit(expr: &mut Expr, f: &mut dyn FnMut(&mut Reference)) {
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

/// The text of a formula that sorting moves from row `old` to row `new`, or
/// `None` when it stays the same. References to its own row, to the rows
/// next to it and to other sorted rows move along, as they do when the user
/// sorts; a reference to a cell outside keeps its cell.
fn moved_formula(text: &str, host: &str, old: u32, new: u32, data: &Range) -> Option<String> {
    if old == new {
        return None;
    }
    let mut expr = parse(text).ok()?;
    let before = expr.clone();
    let shift = |row: u32, abs: bool| {
        let near = row.abs_diff(old) <= 1;
        if abs || !near && !(data.first.row..=data.last.row).contains(&row) {
            return Some(row);
        }
        let to = i64::from(row) + i64::from(new) - i64::from(old);
        u32::try_from(to).ok().filter(|r| *r < MAX_ROWS)
    };
    visit(&mut expr, &mut |r| {
        let other = |s: &String| s.to_lowercase() != host.to_lowercase();
        if r.sheet.as_ref().is_some_and(other) {
            return;
        }
        let moved = match r.target {
            RefTarget::Cell(mut c) => shift(c.row, c.row_abs).map(|row| {
                c.row = row;
                RefTarget::Cell(c)
            }),
            RefTarget::Area(mut a, mut b) => {
                let ends = shift(a.row, a.row_abs).zip(shift(b.row, b.row_abs));
                ends.map(|(x, y)| {
                    (a.row, b.row) = (x, y);
                    if x > y {
                        std::mem::swap(&mut a.row, &mut b.row);
                        std::mem::swap(&mut a.row_abs, &mut b.row_abs);
                    }
                    RefTarget::Area(a, b)
                })
            }
            RefTarget::Rows(mut a, mut b) => {
                let ends = shift(a.index, a.abs).zip(shift(b.index, b.abs));
                ends.map(|(x, y)| {
                    (a.index, b.index) = (x, y);
                    if x > y {
                        std::mem::swap(&mut a, &mut b);
                    }
                    RefTarget::Rows(a, b)
                })
            }
            other => Some(other),
        };
        r.target = moved.unwrap_or(RefTarget::Invalid);
    });
    (expr != before).then(|| expr.to_formula())
}

/// `*`, `?` and `~` in a text to look for stand for themselves.
fn literal(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if matches!(c, '*' | '?' | '~') {
            out.push('~');
        }
        out.push(c);
    }
    out
}

impl FilterBy {
    /// The condition as the file states it, and what it does to a cell.
    fn criteria(&self, date1904: bool) -> Result<Criteria, String> {
        let one = |v: &Value| -> Result<String, String> {
            match v {
                Value::Number(n) => Ok(n.to_string()),
                Value::String(t) if !t.trim().is_empty() => Ok(match iso_date(t, date1904) {
                    Some(day) => day.to_string(),
                    None => literal(t),
                }),
                _ => Err(format!(
                    "The condition on column {} needs a value: a number, a text or a date as YYYY-MM-DD.",
                    self.column
                )),
            }
        };
        let list: Vec<&Value> = match &self.value {
            Value::Array(all) => all.iter().collect(),
            v => vec![v],
        };
        let single = || match list.as_slice() {
            [v] => one(v),
            _ => Err(format!(
                "Several values work with keep equal only. Give the condition on column {} one value.",
                self.column
            )),
        };
        let custom = |op, value| Criteria::Custom {
            first: Condition { op, value },
            second: None,
            both: false,
        };
        let top = |bottom| match single()?.parse::<f64>() {
            Ok(n) if (1.0..=500.0).contains(&n) && n.fract() == 0.0 => Ok(Criteria::Top {
                count: n,
                percent: false,
                bottom,
            }),
            _ => Err("top and bottom take a whole number from 1 to 500 as value.".to_owned()),
        };
        Ok(match self.keep {
            Keep::Equal => match list.as_slice() {
                [v] => custom(Compare::Equal, one(v)?),
                [a, b] => Criteria::Custom {
                    first: Condition {
                        op: Compare::Equal,
                        value: one(a)?,
                    },
                    second: Some(Condition {
                        op: Compare::Equal,
                        value: one(b)?,
                    }),
                    both: false,
                },
                [] => return Err("value is an empty list.".to_owned()),
                all => {
                    let text = |v: &&Value| {
                        match v {
                        Value::String(t) if iso_date(t, date1904).is_none() => Ok(t.clone()),
                        _ => Err("More than two values must be texts. For numbers and dates use between.".to_owned()),
                    }
                    };
                    Criteria::Values {
                        shown: all.iter().map(text).collect::<Result<_, _>>()?,
                        blanks: false,
                        dates: Vec::new(),
                    }
                }
            },
            Keep::NotEqual => custom(Compare::NotEqual, single()?),
            Keep::Greater => custom(Compare::Greater, single()?),
            Keep::GreaterOrEqual => custom(Compare::GreaterOrEqual, single()?),
            Keep::Less => custom(Compare::Less, single()?),
            Keep::LessOrEqual => custom(Compare::LessOrEqual, single()?),
            Keep::Between => Criteria::Custom {
                first: Condition {
                    op: Compare::GreaterOrEqual,
                    value: single()?,
                },
                second: Some(Condition {
                    op: Compare::LessOrEqual,
                    value: one(&self.value2).map_err(|_| {
                        "between needs value for the lower and value2 for the upper end.".to_owned()
                    })?,
                }),
                both: true,
            },
            Keep::Contains => custom(Compare::Equal, format!("*{}*", single()?)),
            Keep::NotContains => custom(Compare::NotEqual, format!("*{}*", single()?)),
            Keep::Begins => custom(Compare::Equal, format!("{}*", single()?)),
            Keep::Ends => custom(Compare::Equal, format!("*{}", single()?)),
            Keep::Top => top(false)?,
            Keep::Bottom => top(true)?,
            Keep::AboveAverage => Criteria::Dynamic("aboveAverage".into()),
            Keep::BelowAverage => Criteria::Dynamic("belowAverage".into()),
            Keep::Blank => Criteria::Values {
                shown: Vec::new(),
                blanks: true,
                dates: Vec::new(),
            },
            Keep::NotBlank => custom(Compare::NotEqual, String::new()),
        })
    }

    /// Whether each cell of the column is kept. `shown` gives the texts the
    /// cells show.
    fn kept(&self, values: &[CellValue], shown: &[String], date1904: bool) -> Vec<bool> {
        let number = |v: &Value| match v {
            Value::Number(n) => n.as_f64(),
            Value::String(t) => iso_date(t, date1904).or_else(|| t.trim().parse().ok()),
            _ => None,
        };
        let text = |v: &Value| match v {
            Value::String(t) => t.to_lowercase(),
            v => v.to_string(),
        };
        let numbers = || {
            values.iter().filter_map(|v| match v {
                CellValue::Number(n) => Some(*n),
                _ => None,
            })
        };
        // A number compares with numbers, a text with texts.
        let order = |i: usize, with: &Value| match (&values[i], number(with)) {
            (CellValue::Number(n), Some(w)) => n.partial_cmp(&w),
            (CellValue::Text(t), None) => Some(t.to_lowercase().cmp(&text(with))),
            _ => None,
        };
        let equal = |i: usize, with: &Value| match (&values[i], number(with)) {
            (CellValue::Number(n), Some(w)) => *n == w,
            _ => shown[i].to_lowercase() == text(with),
        };
        let any = |i: usize| match &self.value {
            Value::Array(all) => all.iter().any(|v| equal(i, v)),
            v => equal(i, v),
        };
        let value = match &self.value {
            Value::Array(all) if all.len() == 1 => &all[0],
            v => v,
        };
        let ends = |bottom: bool| {
            let mut all: Vec<f64> = numbers().collect();
            all.sort_by(|a, b| {
                if bottom {
                    a.total_cmp(b)
                } else {
                    b.total_cmp(a)
                }
            });
            let count = number(value).unwrap_or(1.0).max(1.0) as usize;
            all.get(count.min(all.len()).saturating_sub(1)).copied()
        };
        let limit = match self.keep {
            Keep::Top => ends(false),
            Keep::Bottom => ends(true),
            Keep::AboveAverage | Keep::BelowAverage => {
                let count = numbers().count();
                (count > 0).then(|| numbers().sum::<f64>() / count as f64)
            }
            _ => None,
        };
        let beside = |i: usize| match (&values[i], limit) {
            (CellValue::Number(n), Some(l)) => n.partial_cmp(&l),
            _ => None,
        };
        let has = |i: usize| shown[i].to_lowercase();
        (0..values.len())
            .map(|i| match self.keep {
                Keep::Equal => any(i),
                Keep::NotEqual => !any(i),
                Keep::Greater => order(i, value).is_some_and(Ordering::is_gt),
                Keep::GreaterOrEqual => order(i, value).is_some_and(Ordering::is_ge),
                Keep::Less => order(i, value).is_some_and(Ordering::is_lt),
                Keep::LessOrEqual => order(i, value).is_some_and(Ordering::is_le),
                Keep::Between => {
                    order(i, value).is_some_and(Ordering::is_ge)
                        && order(i, &self.value2).is_some_and(Ordering::is_le)
                }
                Keep::Contains => has(i).contains(&text(value)),
                Keep::NotContains => !has(i).contains(&text(value)),
                Keep::Begins => has(i).starts_with(&text(value)),
                Keep::Ends => has(i).ends_with(&text(value)),
                Keep::Top => beside(i).is_some_and(Ordering::is_ge),
                Keep::Bottom => beside(i).is_some_and(Ordering::is_le),
                Keep::AboveAverage => beside(i).is_some_and(Ordering::is_gt),
                Keep::BelowAverage => beside(i).is_some_and(Ordering::is_lt),
                Keep::Blank => shown[i].is_empty(),
                Keep::NotBlank => !shown[i].is_empty(),
            })
            .collect()
    }
}

impl Tools<'_> {
    /// The text a cell shows.
    fn shown(&self, source: &Source<'_>, sheet: usize, at: CellRef) -> String {
        let Some(cell) = self.scratch.sheets[sheet].cells.get(&at) else {
            return String::new();
        };
        let format = self.scratch.styles.get(cell.style.0 as usize);
        let format = format.map_or("", |s| s.number_format.as_str());
        let plain = || match value_json(&cell.value, usize::MAX) {
            Value::Null => String::new(),
            Value::String(t) => t,
            Value::Bool(b) => b.to_string().to_uppercase(),
            Value::Object(e) => e["error"].as_str().unwrap_or_default().to_owned(),
            v => v.to_string(),
        };
        match &cell.value {
            CellValue::Number(n) if !matches!(format, "" | "General" | "@") => {
                let formula = format!("TEXT({n:?},\"{}\")", format.replace('"', "\"\""));
                match source.evaluate(&formula, sheet, at, self.now) {
                    CellValue::Text(t) => t,
                    _ => plain(),
                }
            }
            _ => plain(),
        }
    }

    pub(super) fn fill_formulas(&mut self, args: FillsArgs) -> Result<Value, String> {
        if args.fills.is_empty() || args.fills.len() > MAX_ITEMS {
            return Err(format!(
                "Give between 1 and {MAX_ITEMS} fills, each with a range and the formula for its first cell."
            ));
        }
        let wb = &self.scratch;
        let mut source = Source::new(wb);
        let mut cells: BTreeMap<(usize, CellRef), Cell> = BTreeMap::new();
        let mut filled = Vec::new();
        let mut ranges = Vec::new();
        let mut names = Vec::new();
        let mut overwritten = Vec::new();
        for fill in &args.fills {
            let range = parse_range(&fill.range, wb, self.default_sheet)?;
            let sheet = &wb.sheets[range.sheet];
            let name = range_name(wb, &range);
            if range.last.row == MAX_ROWS - 1 || range.last.col == MAX_COLS - 1 {
                let used = used_extent(sheet).map_or(String::new(), |(_, last)| {
                    format!(" The last used cell of the sheet is {}.", cell_name(last))
                });
                return Err(format!(
                    "{name} has no first and last cell. Give the cells to fill, without the header, such as E2:E120.{used}"
                ));
            }
            if cells.len() as u64 + range.cell_count() > MAX_EDIT_CELLS {
                return Err(format!(
                    "One call may fill at most {MAX_EDIT_CELLS} cells. Fill fewer at a time."
                ));
            }
            let text = fill.formula.trim();
            if !text.starts_with('=') {
                return Err(format!(
                    "The formula for {name} must start with =. Use set_cells for values."
                ));
            }
            let first = check_formula(text, wb).map_err(|e| format!("{name}: {e}"))?;
            for row in range.first.row..=range.last.row {
                for col in range.first.col..=range.last.col {
                    let at = CellRef { row, col };
                    let by = StructureChange::Copied {
                        rows: i64::from(row - range.first.row),
                        cols: i64::from(col - range.first.col),
                    };
                    let formula =
                        rewrite_formula(&first, &sheet.name, &by).unwrap_or_else(|| first.clone());
                    let old = sheet.cells.get(&at).filter(|c| has_content(c));
                    if old.is_some_and(|c| c.formula.is_none()) {
                        overwritten.push(cell_name(at));
                    }
                    let cell = Cell {
                        value: CellValue::Empty,
                        formula: Some(formula),
                        style: sheet.style_at(at),
                        ..Cell::default()
                    };
                    cells.insert((range.sheet, at), cell);
                }
            }
            ranges.push(range);
            names.push(name);
        }
        let formulas: Vec<(Place, String)> = cells
            .iter()
            .filter_map(|(at, c)| Some((*at, c.formula.clone()?)))
            .collect();
        let places: Vec<Place> = cells.keys().copied().collect();
        let settled = settle(&mut source, wb, &formulas, &places, self.now);
        for (at, cell) in &mut cells {
            cell.value = source.shown(*at);
        }
        for (range, name) in ranges.iter().zip(&names) {
            let told = |at: CellRef| {
                let cell = cells.get(&(range.sheet, at));
                cell.map(|c| {
                    json!({
                        "cell": cell_name(at),
                        "formula": format!("={}", c.formula.as_deref().unwrap_or_default()),
                        "value": value_json(&c.value, OUTLINE_TEXT_CHARS),
                    })
                })
            };
            let mut one =
                json!({"range": name, "first": told(range.first), "last": told(range.last)});
            let within = cells.range((range.sheet, range.first)..=(range.sheet, range.last));
            let errors: Vec<String> = within
                .filter(|((_, at), c)| {
                    range.contains(*at) && matches!(c.value, CellValue::Error(_))
                })
                .map(|((_, at), _)| cell_name(*at))
                .collect();
            if !errors.is_empty() {
                one["cells_with_errors"] = json!(errors.len());
                one["first_errors"] = json!(errors.iter().take(10).collect::<Vec<_>>());
            }
            filled.push(one);
        }
        let count = cells.len();
        let ops = cells
            .into_iter()
            .map(|((sheet, at), cell)| SheetOp::set_cell(sheet, at, cell))
            .collect();
        let label = match names.as_slice() {
            [one] => format!("Fill {one}"),
            [one, ..] => format!("Fill {one} and {} more ranges", names.len() - 1),
            [] => String::new(),
        };
        let mut details = json!({"cells": count, "filled": filled});
        add_settled(&mut details, wb, &settled);
        if !overwritten.is_empty() {
            details["overwrites_values"] = json!(overwritten.len());
            overwritten.truncate(10);
            details["overwritten"] = json!(overwritten);
        }
        let id = self.propose(label.clone(), ops)?;
        Ok(self.proposed(id, &label, details))
    }

    /// The part of `range` that holds something.
    fn filled_part(&self, range: Range) -> Result<Range, String> {
        used_extent(&self.scratch.sheets[range.sheet])
            .and_then(|extent| clip(&range, extent))
            .ok_or_else(|| format!("{} is empty.", range_name(&self.scratch, &range)))
    }

    pub(super) fn sort_range(&mut self, args: SortArgs) -> Result<Value, String> {
        let wb = &self.scratch;
        let range = parse_range(&args.range, wb, self.default_sheet)?;
        if range.cell_count() == 1 {
            return Err(
                "Give the whole range to sort, with all columns that belong to its rows, such as A1:F40."
                    .to_owned(),
            );
        }
        let range = self.filled_part(range)?;
        let sheet = &wb.sheets[range.sheet];
        let header = args.header.unwrap_or_else(|| has_header(sheet, &range));
        if args.by.is_empty() {
            return Err("by needs at least one column to sort by.".to_owned());
        }
        let keys: Vec<(u32, bool)> = args
            .by
            .iter()
            .map(|b| Ok((column_of(&b.column, sheet, &range, header)?, b.descending)))
            .collect::<Result<_, String>>()?;
        let mut data = range;
        data.first.row += u32::from(header);
        if data.first.row > data.last.row {
            return Err("There is no row below the header to sort.".to_owned());
        }
        if !args.only_these_columns {
            self.check_whole_rows(&data, &range)?;
        }
        let area = cell_range(&data);
        if sheet.merges.iter().any(|m| m.intersects(&area)) {
            return Err(
                "Merged cells cannot be sorted. Unmerge them first with arrange_sheet.".to_owned(),
            );
        }
        let wide = |c: &Cell| c.spill.as_ref().is_some_and(|s| s.is_wide());
        if let Some((at, _)) = cells_in(sheet, &data).find(|(_, c)| wide(c)) {
            return Err(format!(
                "The formula in {} fills several cells, so its rows cannot be sorted. Wrap the formula in SORT instead.",
                cell_name(at)
            ));
        }
        let rows: Vec<u32> = (data.first.row..=data.last.row)
            .filter(|row| !sheet.hidden_rows.contains(*row))
            .collect();
        let mut order: Vec<(Vec<Key>, u32)> = rows
            .iter()
            .map(|&row| {
                let value = |&(col, _): &(u32, bool)| {
                    Key::of(sheet.cells.get(&CellRef { row, col }).map(|c| &c.value))
                };
                (keys.iter().map(value).collect(), row)
            })
            .collect();
        order.sort_by(|a, b| {
            let pairs = keys.iter().zip(a.0.iter().zip(&b.0));
            pairs.fold(Ordering::Equal, |o, ((_, descending), (a, b))| {
                o.then_with(|| a.compare(b, *descending))
            })
        });
        let mut from: Vec<u32> = (0..=data.last.row - data.first.row).collect();
        for (to, (_, row)) in rows.iter().zip(&order) {
            from[(to - data.first.row) as usize] = row - data.first.row;
        }
        let name = range_name(wb, &range);
        let moved = (0..).zip(&from).filter(|(i, f)| i != *f).count();
        if moved == 0 {
            return Ok(json!({
                "proposed": "nothing",
                "note": format!("{name} is already in this order, so no suggestion was made."),
            }));
        }
        let mut place = vec![0; from.len()];
        for (new, old) in (0u32..).zip(&from) {
            place[*old as usize] = new;
        }
        let formulas = cells_in(sheet, &data)
            .filter_map(|(at, c)| {
                let to = data.first.row + place[(at.row - data.first.row) as usize];
                let text = moved_formula(c.formula.as_ref()?, &sheet.name, at.row, to, &data)?;
                Some(FormulaText {
                    sheet: data.sheet,
                    at: CellRef { row: to, ..at },
                    text,
                })
            })
            .collect();
        let op = SheetOp::Reorder {
            sheet: data.sheet,
            range: area,
            from,
            formulas,
        };
        let hidden = area.bottom - area.top + 1 - rows.len() as u32;
        let label = format!("Sort {name}");
        let mut details = json!({"header": header, "rows_moved": moved});
        if hidden > 0 {
            details["note"] = json!(format!("{hidden} hidden rows stay where they are."));
        }
        let id = self.propose(label.clone(), vec![op])?;
        Ok(self.proposed(id, &label, details))
    }

    /// Refuses to move part of rows whose other cells would stay behind.
    fn check_whole_rows(&self, data: &Range, range: &Range) -> Result<(), String> {
        let sheet = &self.scratch.sheets[data.sheet];
        let holds = |col: u32| {
            let column = Range {
                first: CellRef {
                    row: data.first.row,
                    col,
                },
                last: CellRef {
                    row: data.last.row,
                    col,
                },
                ..*data
            };
            cells_in(sheet, &column).any(|(_, c)| has_content(c))
        };
        let (mut left, mut right) = (range.first.col, range.last.col);
        while left > 0 && holds(left - 1) {
            left -= 1;
        }
        while right + 1 < MAX_COLS && holds(right + 1) {
            right += 1;
        }
        if (left, right) == (range.first.col, range.last.col) {
            return Ok(());
        }
        let whole = area_name(
            CellRef {
                row: range.first.row,
                col: left,
            },
            CellRef {
                row: range.last.row,
                col: right,
            },
        );
        Err(format!(
            "The columns next to {} hold data of the same rows, which sorting would tear apart. Sort {whole} instead, or set only_these_columns to true if they do not belong together.",
            area_name(range.first, range.last)
        ))
    }

    pub(super) fn filter_range(&mut self, args: FilterArgs) -> Result<Value, String> {
        let wb = &self.scratch;
        let range = parse_range(&args.range, wb, self.default_sheet)?;
        let sheet = &wb.sheets[range.sheet];
        let mut hidden = sheet.hidden_rows.clone();
        // The rows of the old filter show again.
        if let Some(old) = &sheet.filter {
            hidden.set(old.range.top, old.range.bottom, None);
        }
        let on = quote_sheet(&sheet.name);
        if args.remove {
            if sheet.filter.is_none() {
                return Ok(json!({
                    "proposed": "nothing",
                    "note": format!("There is no filter on {on}, so no suggestion was made."),
                }));
            }
            let ops = self.filter_ops(range.sheet, None, hidden);
            let label = format!("Remove the filter on {on}");
            let id = self.propose(label.clone(), ops)?;
            return Ok(self.proposed(id, &label, json!({"note": "All its rows show again."})));
        }
        let range = self.filled_part(range)?;
        if range.first.row == range.last.row {
            return Err(
                "A filter needs a header row and the rows below it, such as A1:F40.".to_owned(),
            );
        }
        let area = cell_range(&range);
        if sheet.tables.iter().any(|t| t.range.intersects(&area)) {
            return Err(format!(
                "{} overlaps a table, which has a filter of its own.",
                range_name(wb, &range)
            ));
        }
        let source = Source::new(wb);
        let mut columns = BTreeMap::new();
        let rows = range.first.row + 1..=range.last.row;
        let mut kept = vec![true; rows.clone().count()];
        for by in &args.conditions {
            let col = column_of(&by.column, sheet, &range, true)?;
            let criteria = by.criteria(wb.date1904)?;
            if columns.insert(col - range.first.col, criteria).is_some() {
                return Err(format!(
                    "Column {} has two conditions. Give one for each column; between covers a lower and an upper end, and equal takes a list.",
                    column_name(col)
                ));
            }
            let at = |row| CellRef { row, col };
            let value = |row| sheet.cells.get(&at(row)).map(|c| c.value.clone());
            let values: Vec<CellValue> = rows
                .clone()
                .map(|row| value(row).unwrap_or_default())
                .collect();
            let shown: Vec<String> = rows
                .clone()
                .map(|row| self.shown(&source, range.sheet, at(row)))
                .collect();
            for (k, now) in kept.iter_mut().zip(by.kept(&values, &shown, wb.date1904)) {
                *k &= now;
            }
        }
        for (row, _) in rows.zip(&kept).filter(|(_, k)| !**k) {
            hidden.set(row, row, Some(()));
        }
        let shown = kept.iter().filter(|k| **k).count();
        let filter = Filter {
            range: area,
            columns,
        };
        let ops = self.filter_ops(range.sheet, Some(filter), hidden);
        if ops.is_empty() {
            return Ok(json!({
                "proposed": "nothing",
                "note": "This filter is already there, so no suggestion was made.",
            }));
        }
        let label = format!("Filter {}", range_name(wb, &range));
        let id = self.propose(label.clone(), ops)?;
        Ok(self.proposed(
            id,
            &label,
            json!({"rows_shown": shown, "rows_hidden": kept.len() - shown}),
        ))
    }

    fn filter_ops(&self, sheet: usize, filter: Option<Filter>, hidden: Lines) -> Vec<SheetOp> {
        let parts = [
            SheetPart::Filter(filter.map(Box::new)),
            SheetPart::HiddenRows(hidden),
        ];
        self.changed_parts(sheet, parts)
    }

    /// Operations for the parts that differ from what the sheet has.
    pub(super) fn changed_parts(
        &self,
        sheet: usize,
        parts: impl IntoIterator<Item = SheetPart>,
    ) -> Vec<SheetOp> {
        let old = &self.scratch.sheets[sheet];
        parts
            .into_iter()
            .filter(|part| old.part(part.kind()) != *part)
            .map(|part| SheetOp::SetPart { sheet, part })
            .collect()
    }

    pub(super) fn arrange_sheet(&mut self, args: ArrangeArgs) -> Result<Value, String> {
        let wb = &self.scratch;
        let index = sheet_arg(wb, args.sheet.as_deref(), self.default_sheet)?;
        let sheet = &wb.sheets[index];
        let on_sheet = |text: &String| {
            let range = parse_range(text, wb, index)?;
            if range.sheet == index {
                return Ok(range);
            }
            Err(format!(
                "{text} is on another sheet than {}. One call arranges one sheet; name it in sheet.",
                quote_sheet(&sheet.name)
            ))
        };
        let mut did = Vec::new();
        let mut merges = sheet.merges.clone();
        for text in &args.unmerge {
            let area = cell_range(&on_sheet(text)?);
            let before = merges.len();
            merges.retain(|m| !m.intersects(&area));
            if merges.len() == before {
                return Err(format!("There are no merged cells in {text}."));
            }
            did.push(format!("unmerge {text}"));
        }
        for text in &args.merge {
            let range = on_sheet(text)?;
            let area = cell_range(&range);
            if area.is_cell() {
                return Err(format!("{text} is one cell; merging needs at least two."));
            }
            if let Some(m) = merges.iter().find(|m| m.intersects(&area) && **m != area) {
                let there = crate::content::cell_range_name(m);
                return Err(format!(
                    "{text} overlaps the merged cells {there}. Unmerge those first."
                ));
            }
            let lost: Vec<String> = cells_in(sheet, &range)
                .filter(|(at, c)| *at != range.first && has_content(c))
                .map(|(at, _)| cell_name(at))
                .take(10)
                .collect();
            if !lost.is_empty() {
                return Err(format!(
                    "Merging {text} would lose the content of {}, as only the top left cell is kept. Move or clear it first.",
                    lost.join(", ")
                ));
            }
            merges.push(area);
            did.push(format!("merge {text}"));
        }
        let mut frozen = sheet.frozen;
        if let Some(rows) = args.freeze_rows {
            frozen.rows = rows;
            did.push(format!("freeze {rows} rows"));
        }
        if let Some(cols) = args.freeze_columns {
            frozen.cols = cols;
            did.push(format!("freeze {cols} columns"));
        }
        if frozen.rows > 100 || frozen.cols > 50 {
            return Err(
                "More than 100 frozen rows or 50 frozen columns leave no room to scroll. Give the number of rows and columns that stay in view, such as freeze_rows 1."
                    .to_owned(),
            );
        }
        let mut heights = sheet.row_heights.clone();
        for h in &args.row_heights {
            let Some((Axis::Rows, first, last)) = lines(&h.rows) else {
                return Err(format!("'{}' are not rows. Use 2 or 2:10.", h.rows));
            };
            let height = match &h.height {
                Value::String(t) if t.trim().eq_ignore_ascii_case("auto") => None,
                v => match v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()) {
                    Some(n) if (1.0..=MAX_ROW_HEIGHT).contains(&n) => Some(n),
                    _ => {
                        return Err(format!(
                            "height is in points, from 1 to {MAX_ROW_HEIGHT}, or \"auto\"."
                        ));
                    }
                },
            };
            heights.set(first, last, height);
            did.push(format!("height of rows {}", h.rows));
        }
        let (mut rows, mut cols) = (sheet.hidden_rows.clone(), sheet.hidden_cols.clone());
        for (list, value, word) in [(&args.hide, Some(()), "hide"), (&args.show, None, "show")] {
            for text in list {
                let (axis, first, last) = lines(text).ok_or_else(|| {
                    format!("'{text}' are not rows or columns. Use 5, 5:8, C or C:E.")
                })?;
                if value.is_some() && last - first + 1 == axis.limit() {
                    return Err("This would hide the whole sheet.".to_owned());
                }
                match axis {
                    Axis::Rows => rows.set(first, last, value),
                    Axis::Cols => cols.set(first, last, value),
                }
                did.push(format!("{word} {text}"));
            }
        }
        if did.is_empty() {
            return Err(
                "Give at least one thing to arrange: merge, unmerge, freeze_rows, freeze_columns, row_heights, hide or show."
                    .to_owned(),
            );
        }
        let ops = self.changed_parts(
            index,
            [
                SheetPart::Merges(usable_merges(merges)),
                SheetPart::RowHeights(heights),
                SheetPart::HiddenRows(rows),
                SheetPart::HiddenCols(cols),
                SheetPart::Frozen(frozen),
            ],
        );
        if ops.is_empty() {
            return Ok(json!({
                "proposed": "nothing",
                "note": "The sheet is already arranged so, so no suggestion was made.",
            }));
        }
        let label = match did.as_slice() {
            [one] => format!("Arrange {}: {one}", quote_sheet(&sheet.name)),
            _ => format!("Arrange {}", quote_sheet(&sheet.name)),
        };
        let id = self.propose(label.clone(), ops)?;
        Ok(self.proposed(id, &label, json!({"changes": did})))
    }

    pub(super) fn define_names(&mut self, args: NamesArgs) -> Result<Value, String> {
        let wb = &self.scratch;
        if args.names.is_empty() || args.names.len() > MAX_ITEMS {
            return Err(format!("Give between 1 and {MAX_ITEMS} names."));
        }
        let mut names = wb.names.clone();
        let mut done = Vec::new();
        for new in &args.names {
            let name = new.name.trim();
            if let Some(problem) = name_problem(name) {
                return Err(format!("'{name}': {problem}"));
            }
            if wb.table(name).is_some() {
                return Err(format!("'{name}' is already the name of a table."));
            }
            let formula = self.name_formula(name, &new.refers_to)?;
            let same =
                |n: &DefinedName| n.sheet.is_none() && n.name.to_lowercase() == name.to_lowercase();
            let mut one = json!({"name": name, "refers_to": format!("={formula}")});
            match names.iter_mut().find(|n| same(n)) {
                Some(old) => {
                    one["before"] = json!(format!("={}", old.formula));
                    old.formula = formula;
                }
                None => names.push(DefinedName {
                    name: name.to_owned(),
                    formula,
                    ..DefinedName::default()
                }),
            }
            done.push(one);
        }
        if names == wb.names {
            return Ok(json!({
                "proposed": "nothing",
                "note": "These names are already there, so no suggestion was made.",
            }));
        }
        let label = match args.names.as_slice() {
            [one] => format!("Name {}", one.name.trim()),
            all => format!("Name {} ranges", all.len()),
        };
        let id = self.propose(label.clone(), vec![SheetOp::SetNames(names)])?;
        Ok(self.proposed(id, &label, json!({"names": done})))
    }

    /// What a name stands for: a range, with its sheet and `$`, or a formula.
    fn name_formula(&self, name: &str, text: &str) -> Result<String, String> {
        let wb = &self.scratch;
        if let Ok(range) = parse_range(text, wb, self.default_sheet) {
            let sheet = wb.sheets[range.sheet].name.replace('\'', "''");
            let corner = |at: CellRef| format!("${}${}", column_name(at.col), at.row + 1);
            let mut area = corner(range.first);
            if range.first != range.last {
                area = format!("{area}:{}", corner(range.last));
            }
            return check_formula(&format!("'{sheet}'!{area}"), wb);
        }
        let formula = check_formula(text, wb).map_err(|e| format!("'{name}': {e}"))?;
        let mut bare = false;
        if let Ok(mut expr) = parse(&formula) {
            visit(&mut expr, &mut |r| bare |= r.sheet.is_none());
        }
        if bare {
            return Err(format!(
                "In the formula of the name '{name}', put the sheet in front of every address, as in Sheet1!$B$2."
            ));
        }
        Ok(formula)
    }
}
