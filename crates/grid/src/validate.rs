//! Data validation: which entries a cell takes, and the list it offers.

use std::borrow::Cow;

use ed_formula::{Expr, Value, parse, shift_relative};
use ed_model::sheet::{
    Allowed, CellRef, CellValue, Relation, SheetPart, Validation, cut_ranges, origin,
};

use crate::book::{Book, BookError};
use crate::clip::cell_text;
use crate::entry::{Entry, parse_entry};
use crate::nav::Rect;
use crate::rules::move_formulas;

/// Most entries a drop-down list shows.
const MAX_LIST: usize = 32_767;

impl Book {
    /// What a cell takes; `None` for anything.
    pub fn validation_at(&self, sheet: usize, at: CellRef) -> Option<&Validation> {
        self.sheet(sheet)?.validations.iter().find(|v| v.covers(at))
    }

    /// The rule that typing `text` in the cell would break, if any.
    pub fn refused_by(&self, sheet: usize, at: CellRef, text: &str) -> Option<&Validation> {
        let v = self.validation_at(sheet, at).filter(|v| v.checks)?;
        let entry = parse_entry(text, self.workbook().date1904).ok()?;
        let value = match entry {
            Entry::Clear => Value::Blank,
            Entry::Value { value, .. } => match value {
                CellValue::Empty => Value::Blank,
                CellValue::Number(n) => Value::Number(n),
                CellValue::Text(t) => Value::Text(t),
                CellValue::Bool(b) => Value::Bool(b),
                CellValue::Error(_) => return Some(v),
            },
            Entry::Formula(f) => self.evaluate_at(sheet, at, &parse(&f).ok()?),
        };
        (!self.allows(sheet, at, v, &value)).then_some(v)
    }

    fn allows(&self, sheet: usize, at: CellRef, v: &Validation, value: &Value) -> bool {
        if matches!(v.kind, Allowed::Any) {
            return true;
        }
        if matches!(value, Value::Blank) {
            return v.allow_blank;
        }
        let from = origin(&v.ranges);
        let bound = |f: &str| {
            let e = parse(f).ok()?;
            match self.evaluate_from(sheet, &e, from, at) {
                Value::Number(0.0) if self.is_blank_cell(sheet, at, from, &e) => Some(Value::Blank),
                v => Some(v),
            }
        };
        let number = |whole: bool| match value {
            Value::Number(n) if !whole || n.fract() == 0.0 => Some(*n),
            // Excel puts them after every number.
            Value::Bool(_) => Some(f64::INFINITY),
            _ => None,
        };
        let (value, bounds) = match &v.kind {
            Allowed::Any => return true,
            Allowed::List(source) => return self.in_list(sheet, at, from, source, value),
            Allowed::Custom(f) => {
                let Ok(mut e) = parse(f) else {
                    return true;
                };
                let rows = i64::from(at.row) - i64::from(from.row);
                let cols = i64::from(at.col) - i64::from(from.col);
                shift_relative(&mut e, rows, cols);
                // The formula reads the cell as if the value were in it.
                return match self.evaluate_typed(sheet, at, &e, value.clone()) {
                    Value::Bool(b) => b,
                    Value::Number(n) => n != 0.0,
                    _ => false,
                };
            }
            Allowed::Whole(b) => (number(true), b),
            Allowed::Decimal(b) | Allowed::Date(b) | Allowed::Time(b) => (number(false), b),
            Allowed::TextLength(b) => {
                let text = match value {
                    Value::Text(t) => t.clone(),
                    Value::Number(n) => ed_formula::number_to_text(*n),
                    Value::Bool(b) => b.to_string(),
                    _ => return false,
                };
                (Some(text.encode_utf16().count() as f64), b)
            }
        };
        let Some(value) = value else {
            return false;
        };
        let limit = |f: Option<&String>| match f.and_then(|f| bound(f)) {
            Some(Value::Number(n)) => Some(n),
            // An empty cell to compare with stands for zero, or for nothing.
            Some(Value::Blank) if !v.allow_blank => Some(0.0),
            _ => None,
        };
        let a = limit(Some(&bounds.a));
        let b = limit(bounds.b.as_ref());
        let Some(a) = a else {
            return v.allow_blank;
        };
        let inside = || b.is_none_or(|b| a.min(b) <= value && value <= a.max(b));
        match bounds.op {
            Relation::Equal => value == a,
            Relation::NotEqual => value != a,
            Relation::Less => value < a,
            Relation::LessOrEqual => value <= a,
            Relation::Greater => value > a,
            Relation::GreaterOrEqual => value >= a,
            Relation::Between => inside(),
            Relation::NotBetween => !inside(),
        }
    }

    fn in_list(
        &self,
        sheet: usize,
        at: CellRef,
        from: CellRef,
        source: &str,
        value: &Value,
    ) -> bool {
        let text = match value {
            Value::Number(n) => Cow::Owned(ed_formula::number_to_text(*n)),
            Value::Text(t) => Cow::Borrowed(t.as_str()),
            Value::Bool(true) => Cow::Borrowed("TRUE"),
            Value::Bool(false) => Cow::Borrowed("FALSE"),
            _ => return false,
        };
        if let Some(items) = typed_list(source) {
            // Typed lists look at the case, lists in cells do not.
            let text = text.trim();
            let date1904 = self.workbook().date1904;
            let same = |item: &str| {
                item == text
                    || matches!(
                        (parse_entry(item, date1904), value),
                        (Ok(Entry::Value { value: CellValue::Number(a), .. }), Value::Number(b))
                            if a == *b
                    )
            };
            return items.iter().any(|i| same(i));
        }
        let Ok(e) = parse(source) else {
            return true;
        };
        let same = |v: &Value| match (v, value) {
            (Value::Text(a), Value::Text(b)) => a.to_lowercase() == b.to_lowercase(),
            (a, b) => a == b,
        };
        self.values_of(sheet, at, from, &e).iter().any(same)
    }

    /// Whether a formula is only a reference to a blank cell.
    fn is_blank_cell(&self, sheet: usize, at: CellRef, from: CellRef, e: &Expr) -> bool {
        let mut e = e.clone();
        shift_relative(
            &mut e,
            i64::from(at.row) - i64::from(from.row),
            i64::from(at.col) - i64::from(from.col),
        );
        let Expr::Ref(r) = &e else {
            return false;
        };
        let area = r.area(sheet as u32, &|n| self.sheet_named(n));
        area.is_some_and(|a| {
            let at = CellRef {
                row: a.first_row,
                col: a.first_col,
            };
            !self.has_value(a.sheet as usize, at)
        })
    }

    fn values_of(&self, sheet: usize, at: CellRef, from: CellRef, e: &Expr) -> Vec<Value> {
        let mut e = e.clone();
        let rows = i64::from(at.row) - i64::from(from.row);
        let cols = i64::from(at.col) - i64::from(from.col);
        shift_relative(&mut e, rows, cols);
        self.evaluate_many(sheet, at, &e)
    }

    /// What the drop-down list of a cell offers.
    pub fn list_at(&self, sheet: usize, at: CellRef) -> Option<Vec<String>> {
        let v = self.validation_at(sheet, at).filter(|v| v.dropdown)?;
        let Allowed::List(source) = &v.kind else {
            return None;
        };
        if let Some(items) = typed_list(source) {
            return Some(items);
        }
        let from = origin(&v.ranges);
        let mut e = parse(source).ok()?;
        let rows = i64::from(at.row) - i64::from(from.row);
        let cols = i64::from(at.col) - i64::from(from.col);
        shift_relative(&mut e, rows, cols);
        // Cells show in the list as they do in the sheet.
        let named = match &e {
            Expr::Name(n) => {
                let own = self.name(Some(sheet as u32), n);
                own.or_else(|| self.name(None, n)).cloned()
            }
            _ => None,
        };
        let cells = match named.as_ref().unwrap_or(&e) {
            Expr::Ref(r) => r.area(sheet as u32, &|n| self.sheet_named(n)),
            _ => None,
        };
        let mut items: Vec<String> = match cells {
            Some(a) => {
                let of = a.sheet as usize;
                let last = a.last_row.min(self.extent(of).0.saturating_sub(1));
                (a.first_row..=last.max(a.first_row))
                    .flat_map(|row| (a.first_col..=a.last_col).map(move |col| CellRef { row, col }))
                    .take(MAX_LIST)
                    .map(|at| cell_text(self, of, at))
                    .collect()
            }
            None => {
                let text = |v: Value| match v {
                    Value::Number(n) => ed_formula::number_to_text(n),
                    Value::Text(t) => t,
                    Value::Bool(b) => b.to_string().to_uppercase(),
                    _ => String::new(),
                };
                let all = self.evaluate_many(sheet, at, &e);
                all.into_iter().take(MAX_LIST).map(text).collect()
            }
        };
        items.retain(|i| !i.is_empty());
        Some(items)
    }

    /// Lets the cells of `r` take only what `v` says; `None` lets them take
    /// anything.
    pub fn set_validation(
        &mut self,
        sheet: usize,
        r: Rect,
        v: Option<Validation>,
    ) -> Result<(), BookError> {
        let Some(s) = self.sheet(sheet) else {
            return Ok(());
        };
        let mut list = s.validations.clone();
        for old in &mut list {
            let from = origin(&old.ranges);
            cut_ranges(&mut old.ranges, r.into());
            let to = origin(&old.ranges);
            move_formulas(old.formulas_mut(), from, to);
        }
        list.retain(|v| !v.ranges.is_empty());
        list.extend(v.map(|v| Validation {
            ranges: vec![r.into()],
            ..v
        }));
        self.set_part("Data validation", sheet, SheetPart::Validations(list))
    }

    /// The different texts of the filled cells right above and below `at`,
    /// sorted.
    pub(crate) fn column_texts(&self, sheet: usize, at: CellRef) -> Vec<String> {
        let mut found = std::collections::BTreeMap::new();
        let mut look = |mut row: u32, down: bool| {
            for _ in 0..MAX_LIST {
                let next = if down {
                    row.checked_add(1)
                } else {
                    row.checked_sub(1)
                };
                let Some(next) = next else { return };
                row = next;
                match &*self.value_at(sheet, CellRef { row, ..at }) {
                    CellValue::Empty => return,
                    CellValue::Text(t) => {
                        found.entry(t.to_lowercase()).or_insert_with(|| t.clone());
                    }
                    _ => {}
                }
            }
        };
        look(at.row, false);
        look(at.row, true);
        found.into_values().collect()
    }

    pub(crate) fn sheet_named(&self, name: &str) -> Option<u32> {
        ed_formula::CellSource::sheet_index(&self.source(), name)
    }
}

/// The entries of a list written out in the rule, `"a,b,c"`.
fn typed_list(source: &str) -> Option<Vec<String>> {
    match parse(source).ok()? {
        Expr::Text(t) => Some(
            t.split(',')
                .map(|i| i.trim().to_owned())
                .filter(|i| !i.is_empty())
                .collect(),
        ),
        _ => None,
    }
}
