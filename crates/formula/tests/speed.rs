//! Recalculation of 100,000 formulas. Run with
//! `cargo test -p ed-formula --test speed -- --ignored --nocapture`.

mod common;

use std::collections::HashMap;
use std::time::Instant;

use common::{NOW, n};
use ed_formula::{CellAddr, CellSource, CellStore, DependencyGraph, RecalcOptions, Value, parse};

const ROWS: u32 = 100_000;

#[derive(Default)]
struct Sheet(HashMap<(u32, u32), Value>);

impl CellSource for Sheet {
    fn value(&self, a: CellAddr) -> Value {
        self.0.get(&(a.row, a.col)).cloned().unwrap_or_default()
    }

    fn sheet_index(&self, _: &str) -> Option<u32> {
        None
    }

    fn used_extent(&self, _: u32) -> (u32, u32) {
        (ROWS, 8)
    }
}

impl CellStore for Sheet {
    fn set_value(&mut self, a: CellAddr, v: Value) {
        self.0.insert((a.row, a.col), v);
    }
}

fn measure(name: &str, formula: impl Fn(u32) -> String, expected: usize) {
    let mut sheet = Sheet::default();
    for r in 0..ROWS {
        sheet.0.insert((r, 0), n(f64::from(r)));
    }
    sheet.0.insert((0, 5), n(2.0));
    let mut g = DependencyGraph::new();
    let start = Instant::now();
    for r in 0..ROWS {
        let expr = parse(&formula(r + 1)).unwrap();
        g.set_formula(CellAddr::new(0, r, 2), expr, &|_| None);
    }
    let built = start.elapsed();
    let options = RecalcOptions {
        now: NOW,
        date1904: false,
    };
    let start = Instant::now();
    let report = g.recalculate_all(&mut sheet, &options);
    let all = start.elapsed();
    assert_eq!(report.evaluated.len(), ROWS as usize);
    let changed = CellAddr::new(0, ROWS / 2, 0);
    sheet.set_value(changed, n(-1.0));
    let start = Instant::now();
    let report = g.recalculate(&mut sheet, &[changed], &options);
    let one = start.elapsed();
    assert_eq!(report.evaluated.len(), expected);
    let start = Instant::now();
    for r in 0..ROWS {
        g.remove_formula(CellAddr::new(0, r, 2));
    }
    let removed = start.elapsed();
    println!("{name}: build {built:?}, all {all:?}, one cell {one:?}, remove {removed:?}");
}

#[test]
#[ignore = "a measurement"]
fn rows_of_arithmetic() {
    measure("A1*2+1", |r| format!("A{r}*2+1"), 1);
}

#[test]
#[ignore = "a measurement"]
fn short_ranges() {
    measure("SUM of 20 cells", |r| format!("SUM(A{r}:A{})", r + 19), 20);
}

#[test]
#[ignore = "a measurement"]
fn shared_cell() {
    measure("A1*$F$1", |r| format!("ROUND(A{r}*$F$1,2)"), 1);
}
