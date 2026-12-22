//! Conditional formatting: what the rules of a sheet make of a cell. A cell
//! is worked out when it is asked for, so only those in view are.

use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::HashMap;
use std::sync::Arc;

use ed_formula::{
    CellAddr, CellSource, EvalContext, Expr, TableInfo, Value, evaluate, evaluate_array, parse,
    parse_number, shift_relative,
};
use ed_model::sheet::{
    CellRange, CellRef, CellValue, Look, Rule, RuleKind, SheetPart, Stop, Style, cut_ranges, origin,
};

use crate::book::{Book, BookError};
use crate::clip::shift_formula;
use crate::format::Shown;
use crate::nav::{Rect, has_content};

/// What the rules change in a cell.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Effect {
    /// The fill color of a scale is in here too.
    pub look: Look,
    pub bar: Option<Bar>,
    pub icon: Option<Icon>,
    /// Only the bar or icon shows.
    pub hide_value: bool,
}

/// A data bar, in parts of the cell's width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub from: f32,
    pub to: f32,
    pub color: u32,
    /// Where zero is, when some bars run left from it.
    pub axis: Option<f32>,
}

/// The place of an icon in a set, 0 for the lowest values.
#[derive(Clone, Debug, PartialEq)]
pub struct Icon {
    pub set: Arc<str>,
    pub place: usize,
}

/// Bars of numbers below zero, as Excel draws them.
const NEGATIVE: u32 = 0xff0000;

/// The numbers of a rule's cells.
struct Numbers {
    sorted: Vec<f64>,
    mean: f64,
    deviation: f64,
}

impl Numbers {
    fn new(mut all: Vec<f64>) -> Numbers {
        all.sort_unstable_by(f64::total_cmp);
        let n = all.len().max(1) as f64;
        let mean = all.iter().sum::<f64>() / n;
        let squares = all.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>();
        Numbers {
            deviation: (squares / n).sqrt(),
            mean,
            sorted: all,
        }
    }

    fn min(&self) -> f64 {
        self.sorted.first().copied().unwrap_or(0.0)
    }

    fn max(&self) -> f64 {
        self.sorted.last().copied().unwrap_or(0.0)
    }

    /// The number that `part` (0 to 1) of the others lie below.
    fn percentile(&self, part: f64) -> f64 {
        let at = part.clamp(0.0, 1.0) * self.sorted.len().saturating_sub(1) as f64;
        let value = |i: f64| self.sorted.get(i as usize).copied().unwrap_or(0.0);
        let (low, high) = (value(at.floor()), value(at.ceil()));
        low + (high - low) * at.fract()
    }

    /// The last of the `count` largest, or smallest, numbers.
    fn limit(&self, count: u32, percent: bool, bottom: bool) -> Option<f64> {
        let len = self.sorted.len();
        let count = match percent {
            true => len * count as usize / 100,
            false => count as usize,
        };
        let at = count.max(1).min(len).checked_sub(1)?;
        Some(self.sorted[if bottom { at } else { len - 1 - at }])
    }
}

/// What makes two cells duplicates.
#[derive(PartialEq, Eq, Hash)]
enum Key {
    Number(u64),
    Text(String),
}

impl Key {
    fn of(v: &CellValue) -> Option<Key> {
        Some(match v {
            CellValue::Empty => return None,
            CellValue::Number(n) => Key::Number((n + 0.0).to_bits()),
            CellValue::Text(t) if t.is_empty() => return None,
            // As COUNTIF sees it, a text that reads as a number is one.
            CellValue::Text(t) => match parse_number(t, false) {
                Some(n) => Key::Number(n.to_bits()),
                None => Key::Text(t.to_lowercase()),
            },
            CellValue::Bool(b) => Key::Text(format!("\0{b}")),
            CellValue::Error(e) => Key::Text(format!("\0{e}")),
        })
    }
}

/// A rule ready to be asked about many cells.
struct Ready {
    rule: Rule,
    origin: CellRef,
    /// The condition, relative to `origin`.
    condition: Option<Expr>,
    numbers: OnceCell<Numbers>,
    counts: OnceCell<HashMap<Key, u32>>,
    /// The values of the stops, in order.
    stops: OnceCell<Vec<f64>>,
    set: Arc<str>,
}

impl Ready {
    fn new(rule: &Rule) -> Ready {
        let origin = origin(&rule.ranges);
        let condition = rule.kind.condition(&Rect::cell(origin).name());
        Ready {
            origin,
            condition: condition.and_then(|c| parse(&c).ok()),
            numbers: OnceCell::new(),
            counts: OnceCell::new(),
            stops: OnceCell::new(),
            set: match &rule.kind {
                RuleKind::Icons { set, .. } => set.as_str().into(),
                _ => "".into(),
            },
            rule: rule.clone(),
        }
    }

    /// Forgets what followed from the values of its cells.
    fn forget(&mut self) {
        self.numbers.take();
        self.counts.take();
    }
}

/// The rules of one sheet and what they made of the cells seen so far.
#[derive(Default)]
pub(crate) struct RuleCache {
    sheet: Option<usize>,
    rules: Vec<Ready>,
    seen: HashMap<CellRef, Option<Arc<Effect>>>,
}

impl RuleCache {
    /// Forgets everything: the rules changed or cells moved.
    pub fn reset(&mut self) {
        *self = RuleCache::default();
    }

    /// Forgets what these changed cells had a part in.
    pub fn changed<'a>(&mut self, cells: impl Iterator<Item = &'a CellAddr> + Clone) {
        self.seen.clear();
        let Some(sheet) = self.sheet else { return };
        for r in &mut self.rules {
            // A stop may be worked out from any cell.
            r.stops.take();
            if r.numbers.get().is_none() && r.counts.get().is_none() {
                continue;
            }
            let inside = |a: &CellAddr| {
                let at = CellRef {
                    row: a.row,
                    col: a.col,
                };
                a.sheet as usize == sheet && r.rule.covers(at)
            };
            if cells.clone().any(inside) {
                r.forget();
            }
        }
    }
}

/// The cells as they show, for formulas that are not in a cell themselves.
pub(crate) struct Seen<'a> {
    book: &'a Book,
    /// A value about to be entered, in place of what the cell has.
    typed: Option<(CellAddr, Value)>,
}

impl<'a> Seen<'a> {
    pub fn of(book: &'a Book) -> Self {
        Seen { book, typed: None }
    }
}

impl CellSource for Seen<'_> {
    fn value(&self, addr: CellAddr) -> Value {
        if let Some((at, v)) = &self.typed
            && *at == addr
        {
            return v.clone();
        }
        match self.book.source().value(addr) {
            Value::Blank => {
                let filled = self.book.graph().spilled_value(addr);
                filled.cloned().unwrap_or_default()
            }
            v => v,
        }
    }

    fn sheet_index(&self, name: &str) -> Option<u32> {
        self.book.source().sheet_index(name)
    }

    fn sheet_count(&self) -> Option<u32> {
        self.book.source().sheet_count()
    }

    fn formula_text(&self, at: CellAddr) -> Option<String> {
        let place = CellRef {
            row: at.row,
            col: at.col,
        };
        let cell = self.book.cell(at.sheet as usize, place)?;
        cell.formula.as_ref().map(|f| format!("={f}"))
    }

    fn used_extent(&self, sheet: u32) -> (u32, u32) {
        self.book.extent(sheet as usize)
    }

    fn row_hidden(&self, sheet: u32, row: u32) -> bool {
        self.book.source().row_hidden(sheet, row)
    }

    fn row_filtered(&self, sheet: u32, row: u32) -> bool {
        self.book.source().row_filtered(sheet, row)
    }

    fn defined_name(&self, sheet: Option<u32>, name: &str) -> Option<&Expr> {
        self.book.name(sheet, name)
    }

    fn table(&self, name: &str) -> Option<&TableInfo> {
        self.book.tables().named(name)
    }

    fn table_at(&self, cell: CellAddr) -> Option<&TableInfo> {
        self.book.tables().at(cell)
    }
}

/// Formulas relative to the cell `from`, written for the cell `to`.
pub(crate) fn move_formulas(formulas: Vec<&mut String>, from: CellRef, to: CellRef) {
    if from == to {
        return;
    }
    let rows = i64::from(to.row) - i64::from(from.row);
    let cols = i64::from(to.col) - i64::from(from.col);
    for f in formulas {
        *f = shift_formula(f, rows, cols);
    }
}

/// Lays `over` on a look: what is set already stays.
fn add_look(look: &mut Look, over: &Look) {
    look.bold = look.bold.or(over.bold);
    look.italic = look.italic.or(over.italic);
    look.underline = look.underline.or(over.underline);
    look.strike = look.strike.or(over.strike);
    look.font_color = look.font_color.or(over.font_color);
    look.fill_color = look.fill_color.or(over.fill_color);
    if look.number_format.is_none() {
        look.number_format.clone_from(&over.number_format);
    }
    look.borders = look.borders.or(over.borders);
}

/// A cell's style with the look its rules give it.
pub(crate) fn with_look<'a>(style: &'a Style, effect: Option<&Effect>) -> Cow<'a, Style> {
    let Some(look) = effect.map(|e| &e.look) else {
        return Cow::Borrowed(style);
    };
    let mut borders = style.borders;
    if let Some(b) = look.borders {
        borders.left = b.left.or(borders.left);
        borders.right = b.right.or(borders.right);
        borders.top = b.top.or(borders.top);
        borders.bottom = b.bottom.or(borders.bottom);
    }
    Cow::Owned(Style {
        bold: look.bold.unwrap_or(style.bold),
        italic: look.italic.unwrap_or(style.italic),
        underline: look.underline.unwrap_or(style.underline),
        strike: look.strike.unwrap_or(style.strike),
        font_color: look.font_color.or(style.font_color),
        fill_color: look.fill_color.or(style.fill_color),
        borders,
        ..style.clone()
    })
}

/// `part` of the way from one color to the other.
fn mix(a: u32, b: u32, part: f64) -> u32 {
    let channel = |shift: u32| {
        let (a, b) = (f64::from(a >> shift & 0xff), f64::from(b >> shift & 0xff));
        ((a + ((b - a) * part).trunc()) as u32) << shift
    };
    channel(16) | channel(8) | channel(0)
}

impl Book {
    /// Evaluates a formula as if it were in the cell `at`.
    pub(crate) fn evaluate_at(&self, sheet: usize, at: CellRef, e: &Expr) -> Value {
        let seen = Seen {
            book: self,
            typed: None,
        };
        evaluate(e, &seen, &self.context(sheet, at))
    }

    pub(crate) fn context(&self, sheet: usize, at: CellRef) -> EvalContext {
        EvalContext {
            cell: CellAddr::new(sheet as u32, at.row, at.col),
            now: self.now(),
            date1904: self.workbook().date1904,
        }
    }

    /// Evaluates a formula in `at` as if the cell held `value`.
    pub(crate) fn evaluate_typed(
        &self,
        sheet: usize,
        at: CellRef,
        e: &Expr,
        value: Value,
    ) -> Value {
        let ctx = self.context(sheet, at);
        let seen = Seen {
            book: self,
            typed: Some((ctx.cell, value)),
        };
        evaluate(e, &seen, &ctx)
    }

    /// Every value a formula in `at` gives, row by row.
    pub(crate) fn evaluate_many(&self, sheet: usize, at: CellRef, e: &Expr) -> Vec<Value> {
        let seen = Seen {
            book: self,
            typed: None,
        };
        let array = evaluate_array(e, &seen, &self.context(sheet, at));
        let cells = (0..array.rows()).flat_map(|r| (0..array.cols()).map(move |c| (r, c)));
        cells
            .filter_map(|(r, c)| array.get(r, c).cloned())
            .collect()
    }

    /// Evaluates a formula written for the cell `from` as if it were copied
    /// to `at`.
    pub(crate) fn evaluate_from(
        &self,
        sheet: usize,
        e: &Expr,
        from: CellRef,
        at: CellRef,
    ) -> Value {
        let rows = i64::from(at.row) - i64::from(from.row);
        let cols = i64::from(at.col) - i64::from(from.col);
        if (rows, cols) == (0, 0) {
            return self.evaluate_at(sheet, at, e);
        }
        let mut e = e.clone();
        shift_relative(&mut e, rows, cols);
        self.evaluate_at(sheet, at, &e)
    }

    /// What the sheet's rules make of a cell; `None` where none applies.
    pub fn effect(&self, sheet: usize, at: CellRef) -> Option<Arc<Effect>> {
        let rules = &self.sheet(sheet)?.rules;
        if rules.is_empty() {
            return None;
        }
        let mut cache = self.rule_cache().borrow_mut();
        let cache = &mut *cache;
        if cache.sheet != Some(sheet) {
            *cache = RuleCache {
                sheet: Some(sheet),
                rules: rules.iter().map(Ready::new).collect(),
                seen: HashMap::new(),
            };
        }
        if let Some(e) = cache.seen.get(&at) {
            return e.clone();
        }
        let e = self.work_out(sheet, at, &cache.rules);
        cache.seen.insert(at, e.clone());
        e
    }

    fn work_out(&self, sheet: usize, at: CellRef, rules: &[Ready]) -> Option<Arc<Effect>> {
        let mut out = Effect::default();
        for r in rules.iter().filter(|r| r.rule.covers(at)) {
            if self.meets(sheet, at, r, &mut out) {
                add_look(&mut out.look, &r.rule.look);
                if r.rule.stop {
                    break;
                }
            }
        }
        (out != Effect::default()).then(|| Arc::new(out))
    }

    /// Whether the cell meets the rule. Scales, bars and icons are put in
    /// `out` right away.
    fn meets(&self, sheet: usize, at: CellRef, r: &Ready, out: &mut Effect) -> bool {
        let value = self.value_at(sheet, at);
        let failed = matches!(*value, CellValue::Error(_));
        if let Some(c) = &r.condition
            && !(failed && r.rule.kind == RuleKind::Blank(false))
        {
            return match self.evaluate_from(sheet, c, r.origin, at) {
                Value::Bool(b) => b,
                Value::Number(n) => n != 0.0,
                _ => false,
            };
        }
        let numbers = || {
            r.numbers
                .get_or_init(|| Numbers::new(self.numbers_in(sheet, &r.rule.ranges)))
        };
        let same = |v: &CellValue| {
            let counts = r.counts.get_or_init(|| self.count_same(sheet, r));
            Key::of(v).and_then(|k| counts.get(&k).copied())
        };
        match (&r.rule.kind, &*value) {
            // An error is not blank, which its formula could not say.
            (RuleKind::Blank(false), CellValue::Error(_)) => return true,
            (RuleKind::Duplicate, v) => return same(v).is_some_and(|n| n > 1),
            (RuleKind::Unique, v) => return same(v) == Some(1),
            (
                RuleKind::Top {
                    count,
                    percent,
                    bottom,
                },
                CellValue::Number(n),
            ) => {
                let limit = numbers().limit(*count, *percent, *bottom);
                return limit.is_some_and(|l| if *bottom { *n <= l } else { *n >= l });
            }
            (
                RuleKind::Average {
                    below,
                    or_equal,
                    deviations,
                },
                CellValue::Number(n),
            ) => {
                let all = numbers();
                let away = all.deviation * f64::from(*deviations);
                let limit = if *below {
                    all.mean - away
                } else {
                    all.mean + away
                };
                return *or_equal && *n == limit || if *below { *n < limit } else { *n > limit };
            }
            (RuleKind::Scale(stops), CellValue::Number(n)) => {
                let at = self.stops(sheet, r, numbers(), stops.iter().map(|s| &s.0));
                // The first stop above the number, and the one before.
                let next = at.iter().position(|s| n < s).unwrap_or(at.len());
                let color = |i: usize| stops.get(i).map(|s| s.1);
                let fill = match (next.checked_sub(1), next) {
                    (None, _) => color(0),
                    (Some(last), next) if next == at.len() => color(last),
                    (Some(a), b) => {
                        let part = (n - at[a]) / (at[b] - at[a]);
                        color(a).zip(color(b)).map(|(a, b)| mix(a, b, part))
                    }
                };
                out.look.fill_color = out.look.fill_color.or(fill);
                return true;
            }
            (
                RuleKind::Bar {
                    min,
                    max,
                    color,
                    show_value,
                },
                CellValue::Number(n),
            ) if out.bar.is_none() => {
                let at = self.stops(sheet, r, numbers(), [min, max].into_iter());
                let (min, max) = (at[0], at[1]);
                if max <= min {
                    return true;
                }
                let zero = 0.0_f64.clamp(min, max);
                let place = |x: f64| ((x - min) / (max - min)).clamp(0.0, 1.0) as f32;
                let (zero, end) = (place(zero), place(*n));
                out.bar = Some(Bar {
                    from: zero.min(end),
                    to: zero.max(end),
                    color: if *n < 0.0 { NEGATIVE } else { *color },
                    axis: (zero > 0.0).then_some(zero),
                });
                out.hide_value |= !show_value;
                return true;
            }
            (
                RuleKind::Icons {
                    stops,
                    reverse,
                    show_value,
                    ..
                },
                CellValue::Number(n),
            ) if out.icon.is_none() => {
                let at = self.stops(sheet, r, numbers(), stops.iter());
                let place = at.iter().skip(1).take_while(|s| n >= s).count();
                let last = stops.len().saturating_sub(1);
                out.icon = Some(Icon {
                    set: r.set.clone(),
                    place: if *reverse { last - place } else { place },
                });
                out.hide_value |= !show_value;
                return true;
            }
            _ => {}
        }
        false
    }

    fn stops<'r, 's>(
        &self,
        sheet: usize,
        r: &'r Ready,
        all: &Numbers,
        stops: impl Iterator<Item = &'s Stop>,
    ) -> &'r [f64] {
        let number = |f: &str| {
            let value = parse(f).ok().map(|e| self.evaluate_at(sheet, r.origin, &e));
            match value {
                Some(Value::Number(n)) => n,
                _ => 0.0,
            }
        };
        let bar = matches!(r.rule.kind, RuleKind::Bar { .. });
        let mut first = true;
        let mut value = |s: &Stop| {
            let lowest = std::mem::take(&mut first);
            match s {
                Stop::Min => all.min(),
                Stop::Max => all.max(),
                // Bars start at zero when they can.
                Stop::Auto if lowest && bar => all.min().min(0.0),
                Stop::Auto if bar => all.max().max(0.0),
                Stop::Auto if lowest => all.min(),
                Stop::Auto => all.max(),
                Stop::Number(f) | Stop::Formula(f) => number(f),
                Stop::Percent(f) => all.min() + (all.max() - all.min()) * number(f) / 100.0,
                Stop::Percentile(f) => all.percentile(number(f) / 100.0),
            }
        };
        r.stops.get_or_init(|| stops.map(&mut value).collect())
    }

    /// Calls `f` with the value of every cell in the ranges that has one.
    fn each_value(&self, sheet: usize, ranges: &[CellRange], mut f: impl FnMut(&CellValue)) {
        for r in ranges.iter().map(|r| Rect::from(*r)) {
            for (_, c) in self.cells_in(sheet, r).filter(|(_, c)| has_content(c)) {
                f(&c.value);
            }
            for at in self.filled_in(sheet, r) {
                f(&self.value_at(sheet, at));
            }
        }
    }

    fn numbers_in(&self, sheet: usize, ranges: &[CellRange]) -> Vec<f64> {
        let mut out = Vec::new();
        self.each_value(sheet, ranges, |v| {
            if let CellValue::Number(n) = v {
                out.push(*n);
            }
        });
        out
    }

    fn count_same(&self, sheet: usize, r: &Ready) -> HashMap<Key, u32> {
        let mut counts = HashMap::new();
        self.each_value(sheet, &r.rule.ranges, |v| {
            if let Some(k) = Key::of(v) {
                *counts.entry(k).or_insert(0) += 1;
            }
        });
        counts
    }

    /// The cell's text with the number format its rules give it.
    pub(crate) fn shown_with(&self, sheet: usize, at: CellRef, effect: Option<&Effect>) -> Shown {
        match effect.and_then(|e| e.look.number_format.as_ref()) {
            Some(code) => {
                let value = self.value_at(sheet, at);
                crate::format::show(&value, code, self.workbook().date1904)
            }
            None => self.shown(sheet, at),
        }
    }

    /// Adds a rule in front of the others.
    pub fn add_rule(&mut self, sheet: usize, rule: Rule) -> Result<(), BookError> {
        let old = self.sheet(sheet).map(|s| s.rules.clone());
        let rules = std::iter::once(rule).chain(old.unwrap_or_default());
        self.set_rules(sheet, rules.collect())
    }

    pub fn set_rules(&mut self, sheet: usize, rules: Vec<Rule>) -> Result<(), BookError> {
        self.set_part("Conditional formatting", sheet, SheetPart::Rules(rules))
    }

    /// Takes the rules off the cells of `r`.
    pub fn clear_rules(&mut self, sheet: usize, r: Rect) -> Result<(), BookError> {
        let Some(s) = self.sheet(sheet) else {
            return Ok(());
        };
        let mut rules = s.rules.clone();
        for rule in &mut rules {
            let from = origin(&rule.ranges);
            cut_ranges(&mut rule.ranges, r.into());
            let to = origin(&rule.ranges);
            move_formulas(rule.formulas_mut(), from, to);
        }
        rules.retain(|r| !r.ranges.is_empty());
        self.set_rules(sheet, rules)
    }
}
