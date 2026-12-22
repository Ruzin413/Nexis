//! Evaluation of a formula against cell values supplied by the caller.
//!
//! A formula that gives one value ([`evaluate`]) reduces a range used where
//! one value is expected by implicit intersection with the formula's row or
//! column, as Excel's `@` operator does. Arguments that take arrays, and
//! formulas that may spill ([`evaluate_array`]), work on whole ranges.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::array::{Array, View, combine, common_size, for_each_position};
use crate::ast::{BinaryOp, Expr, RefTarget, Reference, UnaryOp};
use crate::cache::{Cache, ColumnIndex};
use crate::coerce::{compare, join_text, text_eq, to_bool, to_number, to_text};
use crate::date::DateTime;
use crate::functions;
use crate::tables::{TableInfo, TableRef, find_table};
use crate::value::{Area, CellAddr, ErrorKind, MAX_COLS, MAX_ROWS, Value};

/// Read access to cell values, implemented by the caller.
pub trait CellSource {
    /// The current value of a cell; formula cells give their last result.
    fn value(&self, addr: CellAddr) -> Value;

    /// Finds a sheet by name, ignoring case.
    fn sheet_index(&self, name: &str) -> Option<u32>;

    /// How many sheets there are, for SHEETS.
    fn sheet_count(&self) -> Option<u32> {
        None
    }

    /// Rows and columns past which every cell of the sheet is blank. Lets
    /// functions stop scanning a whole column early.
    fn used_extent(&self, _sheet: u32) -> (u32, u32) {
        (MAX_ROWS, MAX_COLS)
    }

    /// True if the row is hidden, by hand or by a filter: SUBTOTAL 101 to 111
    /// leave it out.
    fn row_hidden(&self, _sheet: u32, _row: u32) -> bool {
        false
    }

    /// True if a filter hides the row: SUBTOTAL leaves it out with every
    /// function number.
    fn row_filtered(&self, _sheet: u32, _row: u32) -> bool {
        false
    }

    /// The formula of a cell as text with its `=`, for ISFORMULA and
    /// FORMULATEXT. In a [`crate::DependencyGraph`] the graph's own formulas
    /// are used when this gives `None`.
    fn formula_text(&self, _addr: CellAddr) -> Option<String> {
        None
    }

    /// The definition of a name, ignoring case: of the names that belong to
    /// one sheet when `sheet` is given, otherwise of the workbook's names.
    /// References without `$` are relative to cell A1, as in files.
    fn defined_name(&self, _sheet: Option<u32>, _name: &str) -> Option<&Expr> {
        None
    }

    /// Finds a table by name, ignoring case.
    fn table(&self, _name: &str) -> Option<&TableInfo> {
        None
    }

    /// The table a cell is in, for `[@Amount]` without the table's name.
    fn table_at(&self, _cell: CellAddr) -> Option<&TableInfo> {
        None
    }

    /// True if a formula must not spill into the cell although it is blank,
    /// such as a merged cell. Cells with a value block a spill anyway.
    fn blocks_spill(&self, _addr: CellAddr) -> bool {
        false
    }
}

/// Where a formula sits and the settings it is evaluated with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EvalContext {
    /// The cell holding the formula: its sheet resolves unqualified
    /// references and its position drives implicit intersection.
    pub cell: CellAddr,
    /// The time TODAY and NOW return.
    pub now: DateTime,
    /// True for the 1904 date system.
    pub date1904: bool,
}

/// Evaluates a formula to the one value its cell shows.
pub fn evaluate(expr: &Expr, source: &dyn CellSource, ctx: &EvalContext) -> Value {
    let state = State::new(&NoFormulas, None);
    evaluate_cell(expr, source, ctx, &state)
}

/// Evaluates a formula to all the values it returns, as if it could spill.
pub fn evaluate_array(expr: &Expr, source: &dyn CellSource, ctx: &EvalContext) -> Array {
    let state = State::new(&NoFormulas, None);
    match evaluate_spilling(expr, source, ctx, &state) {
        Ok(a) => a,
        Err(v) => Array::single(v),
    }
}

fn shown(v: Value) -> Value {
    match v {
        Value::Blank => Value::Number(0.0),
        v => v,
    }
}

pub(crate) fn evaluate_cell(
    expr: &Expr,
    source: &dyn CellSource,
    ctx: &EvalContext,
    state: &State,
) -> Value {
    shown(Eval::new(source, ctx, state, false).value(expr))
}

/// The array a formula returns, or the plain value of any other formula.
pub(crate) fn evaluate_spilling(
    expr: &Expr,
    source: &dyn CellSource,
    ctx: &EvalContext,
    state: &State,
) -> Result<Array, Value> {
    let ev = Eval::new(source, ctx, state, true);
    match ev.eval(expr) {
        Operand::Array(a) => Ok(Rc::unwrap_or_clone(a)),
        Operand::Ref(a) if a.rows() > 1 || a.cols() > 1 => View::of(&ev, Operand::Ref(a))
            .to_array(&ev)
            .map_err(Value::Error),
        op => Err(shown(ev.deref(op))),
    }
}

/// A formula part after evaluation: a plain value, a reference, an array or
/// a function made by LAMBDA.
#[derive(Clone)]
pub(crate) enum Operand {
    Value(Value),
    Ref(Area),
    Array(Rc<Array>),
    Lambda(Rc<Lambda>),
}

impl Operand {
    pub fn is_many(&self) -> bool {
        match self {
            Operand::Value(_) | Operand::Lambda(_) => false,
            Operand::Ref(a) => a.rows() > 1 || a.cols() > 1,
            Operand::Array(a) => a.rows() > 1 || a.cols() > 1,
        }
    }
}

pub(crate) struct Lambda {
    pub params: Vec<Rc<str>>,
    pub body: Expr,
    pub env: Env,
    pub in_name: bool,
}

/// The variables of LET and LAMBDA, innermost first.
pub(crate) type Env = Option<Rc<Binding>>;

pub(crate) struct Binding {
    pub name: Rc<str>,
    pub value: Operand,
    pub parent: Env,
}

impl Drop for Binding {
    // Without recursion: a formula can chain thousands of variables.
    fn drop(&mut self) {
        let mut next = self.parent.take();
        while let Some(b) = next.and_then(|rc| Rc::try_unwrap(rc).ok()) {
            let mut b = b;
            next = b.parent.take();
        }
    }
}

/// Drops the prefix files put before the variables of LET and LAMBDA.
pub(crate) fn variable_name(name: &str) -> &str {
    match name.get(..6) {
        Some(p) if p.eq_ignore_ascii_case("_xlpm.") => &name[6..],
        _ => name,
    }
}

/// Work one formula may do, counted in values read or made, so that a hostile
/// formula ends in an error instead of running for hours.
const MAX_WORK: u64 = 1 << 29;
/// Bytes of text one formula may put into arrays.
const MAX_TEXT_BYTES: u64 = 1 << 28;
/// Stack the evaluation of one formula may use. The main thread of a Windows
/// program has 1 MB in all.
const MAX_STACK: usize = 450 << 10;
/// Deepest evaluation, nested functions and recursive LAMBDA calls together.
const MAX_EVAL_DEPTH: u32 = 8192;
/// Most separate ranges a formula may reach through OFFSET and INDIRECT.
const MAX_FOUND: usize = 100_000;

/// What one evaluation counts and collects, and what the graph knows.
pub(crate) struct State<'a> {
    work: Cell<u64>,
    text: Cell<u64>,
    depth: Cell<u32>,
    stack: Cell<usize>,
    /// Ranges read that the formula's text does not show.
    pub found: RefCell<Vec<Area>>,
    pub formulas: &'a dyn Formulas,
    /// What formulas calculated from the same cells share.
    pub cache: Option<&'a Cache>,
}

/// What functions ask about the formulas of other cells.
pub(crate) trait Formulas {
    /// SUBTOTAL skips cells that are subtotals themselves.
    fn is_subtotal(&self, _cell: CellAddr) -> bool {
        false
    }

    /// The cells an array formula filled, for `A1#`.
    fn spill(&self, _cell: CellAddr) -> Option<Area> {
        None
    }

    fn text(&self, _cell: CellAddr) -> Option<String> {
        None
    }
}

pub(crate) struct NoFormulas;
impl Formulas for NoFormulas {}

impl<'a> State<'a> {
    pub fn new(formulas: &'a dyn Formulas, cache: Option<&'a Cache>) -> Self {
        State {
            work: Cell::new(MAX_WORK),
            text: Cell::new(MAX_TEXT_BYTES),
            depth: Cell::new(0),
            stack: Cell::new(0),
            found: RefCell::new(Vec::new()),
            formulas,
            cache,
        }
    }
}

pub(crate) fn number_value(n: f64) -> Value {
    if n.is_finite() {
        Value::Number(n)
    } else {
        Value::Error(ErrorKind::Num)
    }
}

/// `a^b` with Excel's rules: `0^0` is `#NUM!` and odd roots of negatives work.
pub(crate) fn power(a: f64, b: f64) -> Result<f64, ErrorKind> {
    if a == 0.0 && b == 0.0 {
        return Err(ErrorKind::Num);
    }
    if a == 0.0 && b < 0.0 {
        return Err(ErrorKind::Div0);
    }
    let r = if a < 0.0 && b.fract() != 0.0 {
        let inverse = 1.0 / b;
        let odd = inverse.round();
        if (inverse - odd).abs() < 1e-10 && odd % 2.0 != 0.0 {
            -(-a).powf(b)
        } else {
            return Err(ErrorKind::Num);
        }
    } else {
        a.powf(b)
    };
    if r.is_finite() {
        Ok(r)
    } else {
        Err(ErrorKind::Num)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Eval<'a> {
    pub src: &'a dyn CellSource,
    pub ctx: &'a EvalContext,
    pub state: &'a State<'a>,
    /// Operators and functions work on whole ranges and arrays.
    pub array: bool,
    /// Values standing in for [`Eval::placeholder`] arguments.
    pub slots: &'a [Operand],
    pub env: &'a Env,
    /// Inside a defined name, where relative references move with the cell.
    pub in_name: bool,
    /// Inside the text given to INDIRECT: references are reported.
    pub report: bool,
}

/// Starts the name of a placeholder; no name in a formula can hold it.
const PLACEHOLDER: char = '\0';

/// Most times a repeated blank result is handed to a function.
const MAX_REPEATS: u64 = 1 << 22;

/// Where a value given to a function came from. Excel treats text and
/// booleans in cells and arrays differently from typed ones.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum From {
    Typed,
    Cell,
    Array,
}

impl<'a> Eval<'a> {
    pub fn new(
        src: &'a dyn CellSource,
        ctx: &'a EvalContext,
        state: &'a State<'a>,
        array: bool,
    ) -> Self {
        Eval {
            src,
            ctx,
            state,
            array,
            slots: &[],
            env: &None,
            in_name: false,
            report: false,
        }
    }
}

impl Eval<'_> {
    /// An argument that evaluates to `slots[i]`.
    pub fn placeholder(i: usize) -> Expr {
        Expr::Name(format!("{PLACEHOLDER}{i}"))
    }

    fn slot(&self, name: &str) -> Option<Operand> {
        let i: usize = name.strip_prefix(PLACEHOLDER)?.parse().ok()?;
        self.slots.get(i).cloned()
    }

    /// Counts work against the limit for one formula.
    pub fn charge(&self, work: u64) -> Result<(), ErrorKind> {
        let left = self.state.work.get();
        self.state.work.set(left.saturating_sub(work));
        if left < work {
            Err(ErrorKind::Num)
        } else {
            Ok(())
        }
    }

    /// Fails if this much work would go past the limit.
    pub fn can_afford(&self, work: u64) -> Result<(), ErrorKind> {
        if work > self.state.work.get() {
            Err(ErrorKind::Num)
        } else {
            Ok(())
        }
    }

    pub fn charge_text(&self, bytes: usize) -> Result<(), ErrorKind> {
        let left = self.state.text.get();
        self.state.text.set(left.saturating_sub(bytes as u64));
        if left < bytes as u64 {
            Err(ErrorKind::Num)
        } else {
            Ok(())
        }
    }

    pub fn date1904(&self) -> bool {
        self.ctx.date1904
    }

    pub fn resolve(&self, r: &Reference) -> Result<Area, ErrorKind> {
        let moved;
        let r = if self.in_name {
            moved = Reference {
                sheet: r.sheet.clone(),
                target: relative_to(r.target, self.ctx.cell),
            };
            &moved
        } else {
            r
        };
        let area = r
            .area(self.ctx.cell.sheet, &|name| self.src.sheet_index(name))
            .ok_or(ErrorKind::Ref)?;
        if self.report {
            self.found(area)?;
        }
        Ok(area)
    }

    /// Reports a range the formula depends on without naming it.
    pub fn found(&self, area: Area) -> Result<(), ErrorKind> {
        let mut found = self.state.found.borrow_mut();
        if found.last() == Some(&area) {
            return Ok(());
        }
        if found.len() >= MAX_FOUND {
            found.sort();
            found.dedup();
            if found.len() > MAX_FOUND / 2 {
                return Err(ErrorKind::Num);
            }
        }
        found.push(area);
        Ok(())
    }

    /// The value of a LET or LAMBDA variable.
    pub fn variable(&self, name: &str) -> Option<&Operand> {
        let name = variable_name(name);
        let mut at = self.env.as_ref();
        while let Some(b) = at {
            if b.name.eq_ignore_ascii_case(name) || text_eq(&b.name, name) {
                return Some(&b.value);
            }
            at = b.parent.as_ref();
        }
        None
    }

    fn name(&self, name: &str) -> Operand {
        if let Some(op) = self.slot(name) {
            return op;
        }
        if let Some(op) = self.variable(name) {
            return op.clone();
        }
        match find_name(self.src, self.ctx.cell.sheet, name) {
            Some(definition) => Eval {
                array: true,
                slots: &[],
                env: &None,
                in_name: true,
                ..*self
            }
            .eval(definition),
            None => match self.src.table(name) {
                Some(t) => self.read(t.data()),
                None => Operand::Value(Value::Error(ErrorKind::Name)),
            },
        }
    }

    fn table(&self, r: &TableRef) -> Operand {
        let Some(t) = find_table(self.src, r, self.ctx.cell) else {
            return Operand::Value(Value::Error(ErrorKind::Ref));
        };
        match t.resolve(r, self.ctx.cell) {
            Ok(area) => self.read(area),
            Err(k) => Operand::Value(Value::Error(k)),
        }
    }

    fn read(&self, area: Area) -> Operand {
        match self.report.then(|| self.found(area)) {
            Some(Err(k)) => Operand::Value(Value::Error(k)),
            _ => Operand::Ref(area),
        }
    }

    pub fn eval(&self, e: &Expr) -> Operand {
        let v = match e {
            Expr::Number(n) => Value::Number(*n),
            Expr::Text(s) => Value::Text(s.clone()),
            Expr::Bool(b) => Value::Bool(*b),
            Expr::Error(k) => Value::Error(*k),
            Expr::Missing => Value::Blank,
            Expr::Ref(r) => match self.resolve(r) {
                Ok(area) => return Operand::Ref(area),
                Err(k) => Value::Error(k),
            },
            Expr::Table(r) => return self.table(r),
            Expr::Paren(inner) | Expr::Unary(UnaryOp::Plus, inner) => return self.eval(inner),
            _ => return self.eval_nested(e),
        };
        Operand::Value(v)
    }

    /// Evaluates a part that can hold others, within the limits on depth.
    fn eval_nested(&self, e: &Expr) -> Operand {
        let marker = 0u8;
        let here = std::ptr::from_ref(&marker) as usize;
        let state = self.state;
        let depth = state.depth.get();
        if depth == 0 {
            state.stack.set(here);
        }
        if depth >= MAX_EVAL_DEPTH
            || state.stack.get().abs_diff(here) > MAX_STACK
            || self.charge(1).is_err()
        {
            return Operand::Value(Value::Error(ErrorKind::Num));
        }
        state.depth.set(depth + 1);
        let result = match e {
            Expr::Name(name) => self.name(name),
            Expr::Unary(_, inner) => self.map(self.eval_part(inner), |n| -n),
            Expr::Percent(inner) => self.map(self.eval_part(inner), |n| n / 100.0),
            Expr::Binary { first, rest } => {
                let mut acc = self.eval_part(first);
                for (op, rhs) in rest {
                    let r = self.eval_part(rhs);
                    acc = self.operate(*op, acc, r);
                }
                acc
            }
            Expr::Range(a, b) => self.range(a, b),
            Expr::Call { name, args } => functions::call(self, name, args),
            e => self.eval(e),
        };
        state.depth.set(depth);
        result
    }

    /// An operand of an operator: one value unless arrays are wanted.
    fn eval_part(&self, e: &Expr) -> Operand {
        let op = self.eval(e);
        if self.array && op.is_many() {
            op
        } else {
            Operand::Value(self.deref(op))
        }
    }

    fn range(&self, a: &Expr, b: &Expr) -> Operand {
        let error = |k| Operand::Value(Value::Error(k));
        match (self.eval(a), self.eval(b)) {
            (Operand::Ref(x), Operand::Ref(y)) if x.sheet == y.sheet => {
                let area = x.hull(&y);
                match self.found(area) {
                    Ok(()) => Operand::Ref(area),
                    Err(k) => error(k),
                }
            }
            (Operand::Value(Value::Error(k)), _) | (_, Operand::Value(Value::Error(k))) => error(k),
            _ => error(ErrorKind::Value),
        }
    }

    fn map(&self, op: Operand, f: fn(f64) -> f64) -> Operand {
        let one = |v: &Value| match to_number(v, self.date1904()) {
            Ok(n) => number_value(f(n)),
            Err(k) => Value::Error(k),
        };
        if let Operand::Value(v) = &op {
            return Operand::Value(one(v));
        }
        let v = [View::of(self, op)];
        self.finish(combine(self, &v, &mut |r, c| {
            Ok(one(&v[0].get(self, r, c)))
        }))
    }

    pub fn finish(&self, result: Result<Array, ErrorKind>) -> Operand {
        match result {
            Ok(a) => a.operand(),
            Err(k) => Operand::Value(Value::Error(k)),
        }
    }

    fn operate(&self, op: BinaryOp, l: Operand, r: Operand) -> Operand {
        if let (Operand::Value(a), Operand::Value(b)) = (&l, &r) {
            return Operand::Value(self.binary(op, a, b));
        }
        let v = [View::of(self, l), View::of(self, r)];
        self.finish(combine(self, &v, &mut |r, c| {
            Ok(self.binary(op, &v[0].broadcast(self, r, c), &v[1].broadcast(self, r, c)))
        }))
    }

    pub fn binary(&self, op: BinaryOp, l: &Value, r: &Value) -> Value {
        if let Value::Error(k) = l {
            return Value::Error(*k);
        }
        if let Value::Error(k) = r {
            return Value::Error(*k);
        }
        let numbers = || -> Result<(f64, f64), ErrorKind> {
            Ok((
                to_number(l, self.date1904())?,
                to_number(r, self.date1904())?,
            ))
        };
        let arith = |f: fn(f64, f64) -> Result<f64, ErrorKind>| match numbers()
            .and_then(|(a, b)| f(a, b))
        {
            Ok(n) => number_value(n),
            Err(k) => Value::Error(k),
        };
        match op {
            BinaryOp::Add => arith(|a, b| Ok(a + b)),
            BinaryOp::Sub => arith(|a, b| Ok(a - b)),
            BinaryOp::Mul => arith(|a, b| Ok(a * b)),
            BinaryOp::Div => arith(|a, b| {
                if b == 0.0 {
                    Err(ErrorKind::Div0)
                } else {
                    Ok(a / b)
                }
            }),
            BinaryOp::Pow => arith(power),
            BinaryOp::Concat => match to_text(l).and_then(|a| Ok(join_text(a, &to_text(r)?))) {
                Ok(s) => Value::Text(s),
                Err(k) => Value::Error(k),
            },
            _ => {
                let ord = compare(l, r);
                Value::Bool(match op {
                    BinaryOp::Eq => ord.is_eq(),
                    BinaryOp::Ne => ord.is_ne(),
                    BinaryOp::Lt => ord.is_lt(),
                    BinaryOp::Le => ord.is_le(),
                    BinaryOp::Gt => ord.is_gt(),
                    _ => ord.is_ge(),
                })
            }
        }
    }

    /// The cell of a range in the formula's own row or column, as `@` picks it.
    pub fn intersect(&self, a: &Area) -> Value {
        let pick = |first: u32, last: u32, own: u32| {
            if first == last {
                Some(first)
            } else if (first..=last).contains(&own) {
                Some(own)
            } else {
                None
            }
        };
        let cell = self.ctx.cell;
        match (
            pick(a.first_row, a.last_row, cell.row),
            pick(a.first_col, a.last_col, cell.col),
        ) {
            (Some(row), Some(col)) => self.src.value(CellAddr {
                sheet: a.sheet,
                row,
                col,
            }),
            _ => Value::Error(ErrorKind::Value),
        }
    }

    /// Reduces to one value: a range by implicit intersection, or to its
    /// first cell where arrays are wanted, and an array to its first value.
    pub fn deref(&self, op: Operand) -> Value {
        match op {
            Operand::Value(v) => v,
            Operand::Ref(a) if self.array => self.src.value(a.at(0, 0)),
            Operand::Ref(a) => self.intersect(&a),
            Operand::Array(a) => a.get(0, 0).cloned().unwrap_or_default(),
            Operand::Lambda(_) => Value::Error(ErrorKind::Calc),
        }
    }

    /// Evaluates an argument that takes a range or an array.
    pub fn operand(&self, e: &Expr) -> Operand {
        Eval {
            array: true,
            ..*self
        }
        .eval(e)
    }

    pub fn value(&self, e: &Expr) -> Value {
        self.deref(self.eval(e))
    }

    pub fn number(&self, e: &Expr) -> Result<f64, ErrorKind> {
        to_number(&self.value(e), self.date1904())
    }

    pub fn text(&self, e: &Expr) -> Result<String, ErrorKind> {
        to_text(&self.value(e))
    }

    pub fn boolean(&self, e: &Expr) -> Result<bool, ErrorKind> {
        to_bool(&self.value(e))
    }

    /// An optional number: `default` when absent, 0 when left empty.
    pub fn opt_number(&self, e: Option<&Expr>, default: f64) -> Result<f64, ErrorKind> {
        e.map_or(Ok(default), |e| self.number(e))
    }

    /// An optional flag: `default` when absent, FALSE when left empty.
    pub fn opt_bool(&self, e: Option<&Expr>, default: bool) -> Result<bool, ErrorKind> {
        e.map_or(Ok(default), |e| self.boolean(e))
    }

    /// Rows and columns of an area worth reading; the rest is blank.
    pub fn extent(&self, a: &Area) -> (u32, u32) {
        let (rows, cols) = self.src.used_extent(a.sheet);
        (
            a.rows().min(rows.saturating_sub(a.first_row)),
            a.cols().min(cols.saturating_sub(a.first_col)),
        )
    }

    pub fn cell(&self, addr: CellAddr) -> Value {
        if addr.row >= MAX_ROWS || addr.col >= MAX_COLS {
            return Value::Blank;
        }
        self.src.value(addr)
    }

    pub fn for_each_cell(
        &self,
        a: &Area,
        f: &mut dyn FnMut(Value) -> Result<(), ErrorKind>,
    ) -> Result<(), ErrorKind> {
        let (rows, cols) = self.extent(a);
        self.charge(u64::from(rows) * u64::from(cols))?;
        for r in 0..rows {
            for c in 0..cols {
                f(self.src.value(a.at(r, c)))?;
            }
        }
        Ok(())
    }

    /// An index of the values in a column, once enough formulas read it.
    pub fn column_index(&self, a: &Area) -> Option<Rc<ColumnIndex>> {
        let cache = self.state.cache.filter(|_| a.cols() == 1)?;
        let rows = self.extent(a).0;
        let cell = |r| self.src.value(a.at(r, 0));
        cache.column(*a, rows, self.date1904(), &cell, &|n| self.charge(n))
    }

    /// The sum of a column from a cell where many sums start.
    pub fn shared_sum(&self, a: &Area) -> Option<Result<f64, ErrorKind>> {
        let cache = self.state.cache.filter(|_| a.cols() == 1)?;
        let rows = self.extent(a).0;
        let cell = |r| self.src.value(a.at(r, 0));
        cache.sum(a.at(0, 0), rows, &cell, &|n| self.charge(n))
    }

    /// Visits every value in the arguments and says where it came from.
    pub fn for_each(
        &self,
        args: &[Expr],
        f: &mut dyn FnMut(Value, From) -> Result<(), ErrorKind>,
    ) -> Result<(), ErrorKind> {
        for a in args {
            match self.operand(a) {
                Operand::Value(v) => f(v, From::Typed)?,
                Operand::Ref(area) => self.for_each_cell(&area, &mut |v| f(v, From::Cell))?,
                Operand::Lambda(_) => return Err(ErrorKind::Value),
                op @ Operand::Array(_) => {
                    let v = [View::of(self, op)];
                    let (size, distinct) = common_size(&v);
                    for_each_position(self, size, distinct, &mut |r, c, times| {
                        if times > MAX_REPEATS {
                            return Err(ErrorKind::Num);
                        }
                        self.charge(times)?;
                        let value = v[0].get(self, r, c);
                        (1..times).try_for_each(|_| f(value.clone(), From::Array))?;
                        f(value, From::Array)
                    })?;
                }
            }
        }
        Ok(())
    }

    /// Numbers for SUM-like functions. Typed-in text and booleans are
    /// converted; in references only numbers count. Errors propagate.
    pub fn numbers(&self, args: &[Expr]) -> Result<Vec<f64>, ErrorKind> {
        let mut out = Vec::new();
        self.for_each_number(args, &mut |n| out.push(n))?;
        Ok(out)
    }

    pub fn for_each_number(&self, args: &[Expr], f: &mut dyn FnMut(f64)) -> Result<(), ErrorKind> {
        self.for_each(args, &mut |v, from| {
            match v {
                Value::Number(n) => f(n),
                Value::Error(k) => return Err(k),
                _ if from != From::Typed => {}
                other => f(to_number(&other, self.date1904())?),
            }
            Ok(())
        })
    }
}

/// The definition a name in a formula on `sheet` stands for. `Sheet1!Rate`
/// asks for the name of that sheet; the workbook's names come last.
pub(crate) fn find_name<'s>(src: &'s dyn CellSource, sheet: u32, name: &str) -> Option<&'s Expr> {
    let (sheet, name) = match name.rsplit_once('!') {
        Some((s, n)) => (src.sheet_index(&unquoted(s))?, n),
        None => (sheet, name),
    };
    src.defined_name(Some(sheet), name)
        .or_else(|| src.defined_name(None, name))
}

pub(crate) fn unquoted(sheet: &str) -> String {
    match sheet.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        Some(s) => s.replace("''", "'"),
        None => sheet.to_string(),
    }
}

/// Moves the relative parts of a reference written for cell A1 to `cell`,
/// going around the edges of the sheet as Excel does for names.
pub(crate) fn relative_to(target: RefTarget, cell: CellAddr) -> RefTarget {
    let row = |i: u32, abs: bool| if abs { i } else { (i + cell.row) % MAX_ROWS };
    let col = |i: u32, abs: bool| if abs { i } else { (i + cell.col) % MAX_COLS };
    let corner = |c: crate::ast::CellRef| crate::ast::CellRef {
        row: row(c.row, c.row_abs),
        col: col(c.col, c.col_abs),
        ..c
    };
    let line = |l: crate::ast::LineRef, index: u32| crate::ast::LineRef { index, ..l };
    match target {
        RefTarget::Cell(c) => RefTarget::Cell(corner(c)),
        RefTarget::Area(a, b) => {
            let (a, b) = crate::ast::normalize_area(corner(a), corner(b));
            RefTarget::Area(a, b)
        }
        RefTarget::Columns(a, b) => {
            let (a, b) = crate::ast::normalize_lines(
                line(a, col(a.index, a.abs)),
                line(b, col(b.index, b.abs)),
            );
            RefTarget::Columns(a, b)
        }
        RefTarget::Rows(a, b) => {
            let (a, b) = crate::ast::normalize_lines(
                line(a, row(a.index, a.abs)),
                line(b, row(b.index, b.abs)),
            );
            RefTarget::Rows(a, b)
        }
        RefTarget::Invalid => RefTarget::Invalid,
    }
}
