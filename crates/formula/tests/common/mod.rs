#![allow(dead_code)]

use std::collections::HashMap;

use ed_formula::{
    Array, CellAddr, CellSource, CellStore, DateTime, DependencyGraph, EvalContext, Expr,
    RecalcOptions, RecalcReport, RefTarget, TableInfo, Value, evaluate, evaluate_array, parse,
};

pub const NOW: DateTime = DateTime {
    year: 2026,
    month: 12,
    day: 16,
    hour: 18,
    minute: 0,
    second: 0,
};

#[derive(Clone, Debug, Default)]
pub struct Store {
    pub sheets: Vec<String>,
    pub cells: HashMap<CellAddr, Value>,
    pub date1904: bool,
    /// Zero-based rows hidden on every sheet.
    pub hidden_rows: Vec<u32>,
    pub filtered_rows: Vec<u32>,
    /// Cells no formula may spill into.
    pub merged: Vec<CellAddr>,
    pub tables: Vec<TableInfo>,
}

impl CellSource for Store {
    fn value(&self, addr: CellAddr) -> Value {
        self.cells.get(&addr).cloned().unwrap_or_default()
    }

    fn sheet_index(&self, name: &str) -> Option<u32> {
        self.sheets
            .iter()
            .position(|s| s.to_lowercase() == name.to_lowercase())
            .map(|i| i as u32)
    }

    fn sheet_count(&self) -> Option<u32> {
        Some(self.sheets.len() as u32)
    }

    fn used_extent(&self, sheet: u32) -> (u32, u32) {
        self.cells
            .keys()
            .filter(|a| a.sheet == sheet)
            .fold((0, 0), |(r, c), a| (r.max(a.row + 1), c.max(a.col + 1)))
    }

    fn row_hidden(&self, _sheet: u32, row: u32) -> bool {
        self.hidden_rows.contains(&row) || self.filtered_rows.contains(&row)
    }

    fn row_filtered(&self, _sheet: u32, row: u32) -> bool {
        self.filtered_rows.contains(&row)
    }

    fn blocks_spill(&self, addr: CellAddr) -> bool {
        self.merged.contains(&addr)
    }

    fn table(&self, name: &str) -> Option<&TableInfo> {
        let name = name.to_lowercase();
        self.tables.iter().find(|t| t.name.to_lowercase() == name)
    }

    fn table_at(&self, cell: CellAddr) -> Option<&TableInfo> {
        self.tables.iter().find(|t| t.area.contains(cell))
    }
}

impl CellStore for Store {
    fn set_value(&mut self, addr: CellAddr, value: Value) {
        if value == Value::Blank {
            self.cells.remove(&addr);
        } else {
            self.cells.insert(addr, value);
        }
    }
}

/// A workbook for tests: cells addressed as `A1` or `Sheet2!B3`.
pub struct Book {
    pub store: Store,
    pub graph: DependencyGraph,
}

impl Book {
    pub fn new() -> Self {
        Self::with_sheets(&["Sheet1"])
    }

    pub fn with_sheets(names: &[&str]) -> Self {
        Book {
            store: Store {
                sheets: names.iter().map(|s| s.to_string()).collect(),
                ..Store::default()
            },
            graph: DependencyGraph::new(),
        }
    }

    pub fn addr(&self, a1: &str) -> CellAddr {
        let Ok(Expr::Ref(r)) = parse(a1) else {
            panic!("not a cell: {a1}")
        };
        let RefTarget::Cell(c) = r.target else {
            panic!("not a cell: {a1}")
        };
        let sheet = r
            .sheet
            .map_or(0, |s| self.store.sheet_index(&s).expect("sheet"));
        CellAddr::new(sheet, c.row, c.col)
    }

    pub fn set(&mut self, a1: &str, v: impl Into<Value>) -> &mut Self {
        let a = self.addr(a1);
        self.graph.remove_formula(a);
        self.store.set_value(a, v.into());
        self
    }

    /// Fills a column downwards from `a1`.
    pub fn column(&mut self, a1: &str, values: &[Value]) -> &mut Self {
        let a = self.addr(a1);
        for (i, v) in values.iter().enumerate() {
            self.store
                .set_value(CellAddr::new(a.sheet, a.row + i as u32, a.col), v.clone());
        }
        self
    }

    pub fn formula(&mut self, a1: &str, text: &str) -> &mut Self {
        let a = self.addr(a1);
        let expr = parse(text).unwrap_or_else(|e| panic!("{text}: {e}"));
        let store = &self.store;
        self.graph
            .set_formula(a, expr, &|name| store.sheet_index(name));
        self
    }

    /// A formula as typed into Excel: it may spill.
    pub fn typed(&mut self, a1: &str, text: &str) -> &mut Self {
        let a = self.addr(a1);
        let expr = parse(text).unwrap_or_else(|e| panic!("{text}: {e}"));
        // A formula replaces the content of its cell.
        self.store.set_value(a, Value::Blank);
        self.graph.set_dynamic_formula(a, expr, &self.store);
        self
    }

    pub fn clear(&mut self, a1: &str) -> &mut Self {
        self.set(a1, Value::Blank)
    }

    /// What a cell shows: its value, or what an array put there.
    pub fn shown(&self, addr: CellAddr) -> Value {
        match self.store.value(addr) {
            Value::Blank => self.graph.spilled_value(addr).cloned().unwrap_or_default(),
            v => v,
        }
    }

    pub fn options(&self) -> RecalcOptions {
        RecalcOptions {
            now: NOW,
            date1904: self.store.date1904,
        }
    }

    pub fn recalc_all(&mut self) -> RecalcReport {
        let options = self.options();
        self.graph.recalculate_all(&mut self.store, &options)
    }

    pub fn recalc(&mut self, changed: &[&str]) -> RecalcReport {
        let changed: Vec<CellAddr> = changed.iter().map(|a| self.addr(a)).collect();
        let options = self.options();
        self.graph.recalculate(&mut self.store, &changed, &options)
    }

    pub fn get(&self, a1: &str) -> Value {
        self.store.value(self.addr(a1))
    }

    /// Evaluates a formula as if typed into Sheet1!Z1000.
    pub fn eval(&self, text: &str) -> Value {
        self.eval_at(text, CellAddr::new(0, 999, 25))
    }

    /// All the values a formula returns, as if typed into Sheet1!Z1000.
    pub fn eval_array(&self, text: &str) -> Array {
        let expr = parse(text).unwrap_or_else(|e| panic!("{text}: {e}"));
        let ctx = EvalContext {
            cell: CellAddr::new(0, 999, 25),
            now: NOW,
            date1904: self.store.date1904,
        };
        evaluate_array(&expr, &self.store, &ctx)
    }

    pub fn eval_at(&self, text: &str, cell: CellAddr) -> Value {
        let expr = parse(text).unwrap_or_else(|e| panic!("{text}: {e}"));
        let ctx = EvalContext {
            cell,
            now: NOW,
            date1904: self.store.date1904,
        };
        evaluate(&expr, &self.store, &ctx)
    }
}

pub fn n(x: f64) -> Value {
    Value::Number(x)
}

pub fn t(s: &str) -> Value {
    Value::Text(s.to_string())
}

pub fn err(k: ed_formula::ErrorKind) -> Value {
    Value::Error(k)
}

/// Evaluates a formula in an empty workbook.
pub fn ev(text: &str) -> Value {
    Book::new().eval(text)
}

#[track_caller]
pub fn assert_close(v: Value, expected: f64, tolerance: f64) {
    match v {
        Value::Number(x) if (x - expected).abs() <= tolerance => {}
        other => panic!("expected {expected} ± {tolerance}, got {other:?}"),
    }
}
