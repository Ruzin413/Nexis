//! How a formula comes to its result, step by step: each part with the
//! values it works with and what it gives.

use ed_formula::{CellSource, EvalContext, Expr, RefTarget, Value, evaluate_array, parse};
use ed_model::sheet::CellRef;
use gpui::{Context, SharedString};

use crate::book::Book;
use crate::form::{Control, Dialog, Row};
use crate::nav::{Rect, cell_name};
use crate::rules::Seen;
use crate::view::SheetView;

/// Steps a formula is taken apart into, at most.
const MOST: usize = 200;
/// Steps the dialog shows at once.
const SHOWN: usize = 12;
/// Cells of a range that are written out.
const CELLS: u64 = 8;

/// One part of a formula.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EvalStep {
    pub part: String,
    /// The part with values in place of cells and of the steps before it,
    /// where that says more.
    pub with_values: Option<String>,
    pub result: String,
}

struct Walk<'a> {
    source: &'a dyn CellSource,
    ctx: EvalContext,
    steps: Vec<EvalStep>,
}

pub(crate) fn literal(v: &Value) -> Expr {
    match v {
        Value::Blank => Expr::Number(0.0),
        Value::Number(n) => Expr::Number(*n),
        Value::Text(t) => Expr::Text(t.clone()),
        Value::Bool(b) => Expr::Bool(*b),
        Value::Error(e) => Expr::Error(*e),
    }
}

/// These have variables, which mean nothing outside of them.
pub(crate) fn has_variables(name: &str) -> bool {
    let name = name.trim_start_matches("_XLFN.");
    matches!(
        name,
        "LET" | "LAMBDA" | "MAP" | "REDUCE" | "SCAN" | "MAKEARRAY" | "BYROW" | "BYCOL"
    ) || name == ed_formula::APPLY
}

fn is_plain(e: &Expr) -> bool {
    matches!(
        e,
        Expr::Number(_) | Expr::Text(_) | Expr::Bool(_) | Expr::Error(_) | Expr::Missing
    )
}

impl Walk<'_> {
    /// The value of a part, and how it is written.
    fn value(&self, e: &Expr) -> (Option<Value>, String) {
        let all = evaluate_array(e, self.source, &self.ctx);
        let text = |v: Option<&Value>| literal(v.unwrap_or(&Value::Blank)).to_formula();
        let (rows, cols) = (all.rows(), all.cols());
        if rows == 1 && cols == 1 {
            let v = all.get(0, 0).cloned().unwrap_or(Value::Blank);
            let shown = text(Some(&v));
            return (Some(v), shown);
        }
        if u64::from(rows) * u64::from(cols) > CELLS {
            return (None, format!("{rows} × {cols} values"));
        }
        let row = |r| {
            let cells: Vec<_> = (0..cols).map(|c| text(all.get(r, c))).collect();
            cells.join(",")
        };
        let rows: Vec<_> = (0..rows).map(row).collect();
        (None, format!("{{{}}}", rows.join(";")))
    }

    /// Notes the steps of a part. Returns it with its value in place, where
    /// it is one value.
    fn walk(&mut self, e: &Expr) -> Expr {
        if self.steps.len() >= MOST {
            return e.clone();
        }
        let filled = match e {
            _ if is_plain(e) => return e.clone(),
            Expr::Ref(r) => {
                return match (&r.target, self.value(e).0) {
                    (RefTarget::Cell(_), Some(v)) => literal(&v),
                    _ => e.clone(),
                };
            }
            Expr::Paren(x) => {
                let inner = self.walk(x);
                return match is_plain(&inner) {
                    true => inner,
                    false => Expr::Paren(Box::new(inner)),
                };
            }
            Expr::Unary(op, x) => Expr::Unary(*op, Box::new(self.walk(x))),
            Expr::Percent(x) => Expr::Percent(Box::new(self.walk(x))),
            Expr::Binary { first, rest } => {
                let first = Box::new(self.walk(first));
                let rest = rest.iter().map(|(op, x)| (*op, self.operand(x)));
                Expr::Binary {
                    first,
                    rest: rest.collect(),
                }
            }
            Expr::Call { name, .. } if has_variables(name) => e.clone(),
            Expr::Call { name, args } if name == "IF" && args.len() > 1 => {
                let test = self.walk(&args[0]);
                // Only the way that is taken is gone.
                let taken = match self.value(&args[0]).0 {
                    Some(Value::Bool(false) | Value::Blank) => 2,
                    Some(Value::Number(n)) if n == 0.0 => 2,
                    Some(Value::Error(_)) => 0,
                    _ => 1,
                };
                let mut all = args.clone();
                all[0] = test;
                if taken > 0
                    && let Some(x) = args.get(taken)
                {
                    all[taken] = self.walk(x);
                }
                Expr::Call {
                    name: name.clone(),
                    args: all,
                }
            }
            Expr::Call { name, args } => Expr::Call {
                name: name.clone(),
                args: args.iter().map(|x| self.argument(x)).collect(),
            },
            _ => e.clone(),
        };
        let (value, result) = self.value(e);
        let part = e.to_formula();
        let with_values = Some(filled.to_formula()).filter(|t| *t != part && *t != result);
        self.steps.push(EvalStep {
            part,
            with_values,
            result,
        });
        value.map_or(filled, |v| literal(&v))
    }

    /// After an operator a number below zero stands in brackets.
    fn operand(&mut self, e: &Expr) -> Expr {
        match self.walk(e) {
            Expr::Number(n) if n < 0.0 => Expr::Paren(Box::new(Expr::Number(n))),
            x => x,
        }
    }

    /// Functions may take a cell as a place, so it stays as it is written.
    fn argument(&mut self, e: &Expr) -> Expr {
        match e {
            Expr::Ref(_) | Expr::Name(_) | Expr::Table(_) => e.clone(),
            e => self.walk(e),
        }
    }
}

impl Book {
    /// The steps from the formula of a cell to its result, the last one
    /// giving the result itself.
    pub fn evaluation(&self, sheet: usize, at: CellRef) -> Vec<EvalStep> {
        let formula = self.cell(sheet, at).and_then(|c| c.formula.as_deref());
        let Some(expr) = formula.and_then(|f| parse(f).ok()) else {
            return Vec::new();
        };
        let source = Seen::of(self);
        let mut walk = Walk {
            source: &source,
            ctx: self.context(sheet, at),
            steps: Vec::new(),
        };
        walk.walk(&expr);
        if walk.steps.is_empty() {
            let result = walk.value(&expr).1;
            walk.steps.push(EvalStep {
                part: expr.to_formula(),
                with_values: None,
                result,
            });
        }
        walk.steps
    }
}

struct Steps {
    cell: (usize, CellRef),
    steps: Vec<EvalStep>,
    from: usize,
}

const BACK: usize = 0;
const ON: usize = 1;

impl Dialog for Steps {
    fn title(&self) -> SharedString {
        format!("How {} comes to its result", cell_name(self.cell.1)).into()
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        let shown = self.steps.iter().enumerate().skip(self.from).take(SHOWN);
        let line = |(i, s): (usize, &EvalStep)| {
            let middle = s.with_values.iter().map(|v| format!("  =  {v}"));
            let middle: String = middle.collect();
            Row::new(
                format!("{}.  {}{middle}  =  {}", i + 1, s.part, s.result),
                [],
            )
        };
        shown.map(line).collect()
    }

    fn confirm(&self) -> &'static str {
        "Close"
    }

    fn extras(&self) -> Vec<(&'static str, usize)> {
        let mut out = Vec::new();
        if self.from > 0 {
            out.push(("Before", BACK));
        }
        if self.from + SHOWN < self.steps.len() {
            out.push(("Next steps", ON));
        }
        out
    }

    fn press(
        &mut self,
        _: &mut SheetView,
        _: &mut Vec<Control>,
        which: usize,
        _: &mut Context<SheetView>,
    ) -> bool {
        self.from = match which {
            BACK => self.from.saturating_sub(SHOWN),
            _ => self.from + SHOWN,
        };
        false
    }

    fn apply(
        &self,
        view: &mut SheetView,
        _: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        view.go_to(self.cell.0, Rect::cell(self.cell.1), cx);
        Ok(())
    }
}

impl SheetView {
    /// Shows how the active cell comes to its result.
    pub fn evaluate_formula(&mut self, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let cell = (self.sheet, self.sel.active);
        let steps = self.book.evaluation(cell.0, cell.1);
        if steps.is_empty() {
            self.message = Some("This cell has no formula".into());
            return self.done(cx);
        }
        let steps = Steps {
            cell,
            steps,
            from: 0,
        };
        self.open_form(steps, Vec::new(), cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steps(cells: &[(&str, &str)], formula: &str) -> Vec<String> {
        let mut b = Book::new();
        for (name, text) in cells {
            let (_, r) = b.cells_named(0, name).unwrap();
            b.enter(0, r.top_left(), text).unwrap();
        }
        let at = CellRef { row: 0, col: 9 };
        b.enter(0, at, formula).unwrap();
        let line = |s: EvalStep| {
            let middle = s.with_values.map(|v| format!(" = {v}")).unwrap_or_default();
            format!("{}{middle} = {}", s.part, s.result)
        };
        b.evaluation(0, at).into_iter().map(line).collect()
    }

    #[test]
    fn each_part_shows_what_it_gives() {
        let cells = [("A1", "5"), ("A2", "-3"), ("A3", "yes")];
        assert_eq!(
            steps(&cells, "=IF(SUM(A1:A2)>1,A1*A2,A3)"),
            [
                "SUM(A1:A2) = 2",
                "SUM(A1:A2)>1 = 2>1 = TRUE",
                "A1*A2 = 5*(-3) = -15",
                "IF(SUM(A1:A2)>1,A1*A2,A3) = IF(TRUE,-15,A3) = -15",
            ]
        );
        assert_eq!(steps(&cells, "=A3"), ["A3 = \"yes\""]);
        assert_eq!(
            steps(&cells, "=(A1+1)*2"),
            ["A1+1 = 5+1 = 6", "(A1+1)*2 = 6*2 = 12"]
        );
        assert_eq!(steps(&cells, "=A1:A2*2"), ["A1:A2*2 = {10;-6}"]);
        assert_eq!(steps(&cells, "=1/0"), ["1/0 = #DIV/0!"]);
        assert_eq!(steps(&cells, "=LET(x,A1,x*x)"), ["LET(x,A1,x*x) = 25"]);
    }

    #[test]
    fn long_formulas_end() {
        let formula = format!("={}", vec!["(1+1)"; 600].join("+"));
        assert!(steps(&[], &formula).len() <= MOST + 1);
    }
}
