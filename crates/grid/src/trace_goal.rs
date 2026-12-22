//! What a result would be if some cells were different, worked out beside the
//! workbook, and Goal Seek: which value gives the result one wants.

use std::collections::{HashMap, HashSet};

use ed_formula::{
    CellAddr, CellSource, Expr, TableInfo, Value, evaluate, number_to_text, parse, parse_number,
};
use ed_model::sheet::{CellRef, CellValue};
use gpui::{Context, SharedString};

use crate::book::{Book, BookError};
use crate::entry::Entry;
use crate::form::{Control, Dialog, Row, text};
use crate::nav::{Rect, cell_name};
use crate::rules::Seen;
use crate::view::{SheetView, short_message};

/// Formulas between the changed cells and the result.
const MOST_BETWEEN: usize = 100_000;
const MOST_TRIES: usize = 100;

type Place = (usize, CellRef);

fn addr((sheet, at): Place) -> CellAddr {
    CellAddr::new(sheet as u32, at.row, at.col)
}

/// Works out one cell for other values of some cells it depends on.
pub(crate) struct WhatIf<'a> {
    book: &'a Book,
    inputs: Vec<CellAddr>,
    result: CellAddr,
    /// The formulas from the inputs to the result, in the order of
    /// calculation. The result is the last.
    between: Vec<(CellAddr, Expr)>,
}

struct Other<'a> {
    seen: Seen<'a>,
    values: HashMap<CellAddr, Value>,
}

impl CellSource for Other<'_> {
    fn value(&self, at: CellAddr) -> Value {
        match self.values.get(&at) {
            Some(v) => v.clone(),
            None => self.seen.value(at),
        }
    }

    fn sheet_index(&self, name: &str) -> Option<u32> {
        self.seen.sheet_index(name)
    }

    fn sheet_count(&self) -> Option<u32> {
        self.seen.sheet_count()
    }

    fn used_extent(&self, sheet: u32) -> (u32, u32) {
        // An input may be past the last cell with content.
        let inputs = self.values.keys().filter(|a| a.sheet == sheet);
        inputs.fold(self.seen.used_extent(sheet), |(rows, cols), a| {
            (rows.max(a.row + 1), cols.max(a.col + 1))
        })
    }

    fn row_hidden(&self, sheet: u32, row: u32) -> bool {
        self.seen.row_hidden(sheet, row)
    }

    fn row_filtered(&self, sheet: u32, row: u32) -> bool {
        self.seen.row_filtered(sheet, row)
    }

    fn defined_name(&self, sheet: Option<u32>, name: &str) -> Option<&Expr> {
        self.seen.defined_name(sheet, name)
    }

    fn table(&self, name: &str) -> Option<&TableInfo> {
        self.seen.table(name)
    }

    fn table_at(&self, cell: CellAddr) -> Option<&TableInfo> {
        self.seen.table_at(cell)
    }
}

impl<'a> WhatIf<'a> {
    pub fn new(book: &'a Book, inputs: &[Place], result: Place) -> Result<WhatIf<'a>, String> {
        let graph = book.graph();
        let (inputs, result): (Vec<_>, _) =
            (inputs.iter().map(|p| addr(*p)).collect(), addr(result));
        // All that follows from the inputs, and what each is read by.
        let mut read_by: HashMap<CellAddr, Vec<CellAddr>> = HashMap::new();
        let mut open = inputs.clone();
        while let Some(at) = open.pop() {
            if read_by.contains_key(&at) {
                continue;
            }
            if read_by.len() > MOST_BETWEEN {
                return Err("Too many formulas depend on this cell".into());
            }
            let next = graph.dependents(at);
            open.extend(next.iter().copied());
            read_by.insert(at, next);
        }
        if !read_by.contains_key(&result) || inputs.contains(&result) {
            return Err("The result does not depend on this cell".into());
        }
        // Of these, what leads to the result.
        let mut reads: HashMap<CellAddr, Vec<CellAddr>> = HashMap::new();
        for (from, to) in read_by
            .iter()
            .flat_map(|(f, t)| t.iter().map(move |t| (f, t)))
        {
            reads.entry(*to).or_default().push(*from);
        }
        let mut leads = HashSet::from([result]);
        let mut open = vec![result];
        while let Some(at) = open.pop() {
            for from in reads.get(&at).into_iter().flatten() {
                if leads.insert(*from) {
                    open.push(*from);
                }
            }
        }
        let is_input = |at: &CellAddr| inputs.contains(at);
        let mut waits: HashMap<CellAddr, usize> = HashMap::new();
        for at in leads.iter().filter(|at| !is_input(at)) {
            let on = reads.get(at).into_iter().flatten();
            waits.insert(*at, on.filter(|f| leads.contains(f)).count());
        }
        let mut ready = inputs.clone();
        let mut between = Vec::new();
        while let Some(at) = ready.pop() {
            if !is_input(&at) {
                let place = CellRef {
                    row: at.row,
                    col: at.col,
                };
                let cell = book.cell(at.sheet as usize, place);
                let formula = cell.and_then(|c| c.formula.as_deref());
                let expr = formula.and_then(|f| parse(f).ok());
                between.push((at, expr.ok_or("A formula on the way cannot be read")?));
            }
            for next in read_by.get(&at).into_iter().flatten() {
                if let Some(n) = waits.get_mut(next) {
                    *n = n.saturating_sub(1);
                    if *n == 0 {
                        ready.push(*next);
                        waits.remove(next);
                    }
                }
            }
        }
        // What is left waits for itself.
        if !waits.is_empty() {
            return Err("The formulas read their own results".into());
        }
        let place = between.iter().position(|(at, _)| *at == result);
        between.truncate(place.map_or(0, |p| p + 1));
        Ok(WhatIf {
            book,
            inputs,
            result,
            between,
        })
    }

    /// The result when the inputs have these values.
    pub fn result(&self, values: &[Value]) -> Value {
        let inputs = self.inputs.iter().copied();
        let mut other = Other {
            seen: Seen::of(self.book),
            values: inputs.zip(values.iter().cloned()).collect(),
        };
        for (at, expr) in &self.between {
            let place = CellRef {
                row: at.row,
                col: at.col,
            };
            let ctx = self.book.context(at.sheet as usize, place);
            let v = evaluate(expr, &other, &ctx);
            other.values.insert(*at, v);
        }
        other.values.remove(&self.result).unwrap_or_default()
    }
}

/// The best value found for a goal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Goal {
    pub value: f64,
    /// What it gives.
    pub result: f64,
    /// The result is the one wanted, but for the last digits.
    pub reached: bool,
}

/// Looks for the x at which `f` gives `goal`, from `start` on.
fn seek(f: impl Fn(f64) -> Option<f64>, start: f64, goal: f64) -> Option<Goal> {
    let near = 1e-10 * goal.abs().max(1.0);
    let off = |x: f64| f(x).map(|y| y - goal).filter(|y| y.is_finite());
    let mut best: Option<(f64, f64)> = None;
    let mut keep = |x: f64, y: f64| {
        if best.is_none_or(|(_, b)| y.abs() < b.abs()) {
            best = Some((x, y));
        }
        y.abs() <= near
    };
    let step = (start.abs() * 0.01).max(0.01);
    let mut ends: Option<[(f64, f64); 2]> = None;
    let found = 'found: {
        // Along the line through the last two points.
        let (mut a, mut b) = (start, start + step);
        let mut at_a = off(a);
        if at_a.is_some_and(|y| keep(a, y)) {
            break 'found true;
        }
        for _ in 0..MOST_TRIES {
            let at_b = off(b);
            if at_b.is_some_and(|y| keep(b, y)) {
                break 'found true;
            }
            let (Some(ya), Some(yb)) = (at_a, at_b) else {
                break;
            };
            if ya.signum() != yb.signum() {
                ends = Some([(a, ya), (b, yb)]);
            }
            let next = b - yb * (b - a) / (yb - ya);
            if !next.is_finite() || next == b {
                break;
            }
            (a, at_a, b) = (b, at_b, next);
        }
        // Further and further away, for one value above and one below.
        if ends.is_none() {
            let (mut low, mut high) = (off(start).map(|y| (start, y)), None);
            high = high.or(low);
            let mut wide = step;
            for _ in 0..80 {
                for (end, x) in [(&mut low, start - wide), (&mut high, start + wide)] {
                    let Some(y) = off(x) else { continue };
                    if keep(x, y) {
                        break 'found true;
                    }
                    if let Some(before) = *end
                        && before.1.signum() != y.signum()
                    {
                        ends = Some([before, (x, y)]);
                    }
                    *end = Some((x, y));
                }
                if ends.is_some() {
                    break;
                }
                wide *= 1.6;
            }
        }
        let Some([mut a, mut b]) = ends else {
            break 'found false;
        };
        for _ in 0..200 {
            let x = a.0 + (b.0 - a.0) / 2.0;
            let Some(y) = off(x).filter(|_| x != a.0 && x != b.0) else {
                break;
            };
            if keep(x, y) {
                break 'found true;
            }
            if y.signum() == a.1.signum() {
                a = (x, y);
            } else {
                b = (x, y);
            }
        }
        false
    };
    let (mut x, mut y) = best?;
    // Between two neighbouring numbers it does not get nearer.
    let reached = found || y.abs() <= 1e-7 * goal.abs().max(1.0);
    if reached {
        // 5 is better than 4.99999999998.
        for digits in 0..10 {
            let scale = 10f64.powi(digits);
            let round = (x * scale).round() / scale;
            if let Some(v) = off(round)
                && v.abs() <= near.max(y.abs())
            {
                (x, y) = (round, v);
                break;
            }
        }
    }
    Some(Goal {
        value: x,
        result: y + goal,
        reached,
    })
}

impl Book {
    /// The value of the cell `change` with which the formula in `result`
    /// gives `goal`. Nothing is changed.
    pub fn goal_seek(&self, result: Place, goal: f64, change: Place) -> Result<Goal, String> {
        let formula = |(sheet, at)| self.cell(sheet, at).is_some_and(|c| c.formula.is_some());
        if !formula(result) {
            return Err(format!("{} has no formula", cell_name(result.1)));
        }
        if formula(change) {
            return Err(format!(
                "{} has a formula: choose a cell with a value",
                cell_name(change.1)
            ));
        }
        let what_if = WhatIf::new(self, &[change], result)?;
        let start = match *self.value_at(change.0, change.1) {
            CellValue::Number(n) => n,
            _ => 0.0,
        };
        let f = |x| match what_if.result(&[Value::Number(x)]) {
            Value::Number(y) => Some(y),
            _ => None,
        };
        // At 0 many formulas divide by it.
        let found = seek(f, start, goal).or_else(|| seek(f, 1.0, goal));
        found.ok_or_else(|| format!("{} does not become a number", cell_name(result.1)))
    }
}

const RESULT: usize = 0;
const GOAL: usize = 1;
const CHANGE: usize = 2;

struct Seek {
    found: Option<Result<Goal, String>>,
}

impl Seek {
    fn cell(view: &SheetView, controls: &[Control], i: usize, cx: &gpui::App) -> Option<Place> {
        let (sheet, r) = view.book.cells_named(view.sheet, &text(controls, i, cx))?;
        Some((sheet, r.top_left()))
    }

    fn look(&mut self, view: &SheetView, controls: &[Control], cx: &gpui::App) {
        let cell = |i| Self::cell(view, controls, i, cx);
        let goal = parse_number(text(controls, GOAL, cx).trim(), false);
        self.found = match (cell(RESULT), goal, cell(CHANGE)) {
            (Some(result), Some(goal), Some(change)) => {
                Some(view.book.goal_seek(result, goal, change))
            }
            _ => None,
        };
    }
}

impl Dialog for Seek {
    fn title(&self) -> SharedString {
        "Which value gives this result?".into()
    }

    fn confirm(&self) -> &'static str {
        "Use it"
    }

    fn beside(&self) -> bool {
        true
    }

    fn ranges(&self) -> &'static [usize] {
        &[RESULT, CHANGE]
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        let mut rows = vec![
            Row::new("The result in", [RESULT]),
            Row::new("should be", [GOAL]),
            Row::new("by changing", [CHANGE]),
        ];
        let said = match &self.found {
            None => return rows,
            Some(Ok(g)) if g.reached => format!("The value has to be {}.", number_to_text(g.value)),
            Some(Ok(g)) => format!(
                "It cannot get there. The nearest found is {}, which gives {}.",
                number_to_text(g.value),
                number_to_text(g.result)
            ),
            Some(Err(e)) => format!("{e}."),
        };
        rows.push(Row::new(said, []));
        rows
    }

    fn preview(
        &mut self,
        view: &mut SheetView,
        controls: &mut Vec<Control>,
        cx: &mut Context<SheetView>,
    ) {
        self.look(view, controls, cx);
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let change = Self::cell(view, controls, CHANGE, cx);
        let (Some((sheet, at)), Some(found)) = (change, &self.found) else {
            return Err("Enter both cells and the result you want".into());
        };
        let value = CellValue::Number(found.clone()?.value);
        let entry = Entry::Value {
            value,
            format: None,
        };
        let done = view.book.enter_all(sheet, "Goal seek", vec![(at, entry)]);
        done.map_err(|e: BookError| short_message(&e))?;
        view.after_book_change(cx);
        Ok(())
    }
}

impl SheetView {
    /// Opens the dialog that finds the value for a result.
    pub fn open_goal_seek(&mut self, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let at = self.sel.active;
        let formula = self.book.cell(self.sheet, at);
        let formula = formula.is_some_and(|c| c.formula.is_some());
        let (result, change) = match formula {
            true => (cell_name(at), String::new()),
            false => (String::new(), Rect::cell(at).name()),
        };
        let controls = vec![
            self.new_field(&result, "the cell with the formula", cx),
            self.new_field("", "such as 1000", cx),
            self.new_field(&change, "the cell to change", cx),
        ];
        self.open_form(Seek { found: None }, controls, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book(cells: &[(&str, &str)]) -> Book {
        let mut b = Book::new();
        for (name, text) in cells {
            b.enter(0, place(&b, name).1, text).unwrap();
        }
        b
    }

    fn place(b: &Book, name: &str) -> Place {
        let (sheet, r) = b.cells_named(0, name).unwrap();
        (sheet, r.top_left())
    }

    fn goal(cells: &[(&str, &str)], goal: f64) -> Result<Goal, String> {
        let b = book(cells);
        b.goal_seek(place(&b, "C1"), goal, place(&b, "A1"))
    }

    #[test]
    fn values_for_a_result() {
        let value = |cells: &[(&str, &str)], g| {
            let found = goal(cells, g).unwrap();
            assert!(found.reached, "{found:?}");
            found.value
        };
        assert_eq!(value(&[("A1", "1"), ("C1", "=A1*3+4")], 19.0), 5.0);
        assert_eq!(value(&[("C1", "=B1+7"), ("B1", "=A1*A1")], 16.0).abs(), 3.0);
        assert_eq!(value(&[("C1", "=100/A1")], 8.0), 12.5);
        // The rate at which 200,000 over 360 months cost 1,000 each, as
        // RATE(360,-1000,200000) in Excel.
        let loan = [("A1", "1%"), ("C1", "=PMT(A1,360,-200000)")];
        let rate = value(&loan, 1000.0);
        assert!((rate - 0.003_655_928).abs() < 1e-9, "{rate}");
        // Only steps, no slope.
        let steps = [("A1", "0"), ("C1", "=IF(A1<50,1,2)*A1")];
        assert_eq!(value(&steps, 120.0), 60.0);
    }

    #[test]
    fn what_cannot_be_reached_is_said() {
        let found = goal(&[("A1", "3"), ("C1", "=A1^2+5")], 1.0).unwrap();
        assert!(!found.reached);
        assert!((found.result - 5.0).abs() < 0.01, "{found:?}");
        assert!(goal(&[("A1", "3"), ("C1", "=B1")], 1.0).is_err());
        assert!(goal(&[("A1", "=2"), ("C1", "=A1")], 1.0).is_err());
        assert!(goal(&[("A1", "3"), ("C1", "=A1+B1"), ("B1", "=C1")], 1.0).is_err());
    }

    #[test]
    fn other_values_go_through_all_formulas_between() {
        let b = book(&[
            ("A1", "2"),
            ("B1", "=A1*2"),
            ("B2", "=B1+A1"),
            ("C1", "=SUM(B1:B2)+D1"),
            ("D1", "100"),
        ]);
        let w = WhatIf::new(&b, &[place(&b, "A1"), place(&b, "D1")], place(&b, "C1")).unwrap();
        let n = Value::Number;
        assert_eq!(w.result(&[n(2.0), n(100.0)]), n(110.0));
        assert_eq!(w.result(&[n(10.0), n(0.0)]), n(50.0));
        assert_eq!(*b.value_at(0, place(&b, "C1").1), CellValue::Number(110.0));
    }
}
