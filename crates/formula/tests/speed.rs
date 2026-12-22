//! Recalculation of 100,000 formulas. Run with
//! `cargo test -p ed-formula --test speed -- --ignored --nocapture`.

mod common;

use std::collections::HashMap;
use std::time::Instant;

use common::{NOW, n};
use ed_formula::{CellAddr, CellSource, CellStore, DependencyGraph, RecalcOptions, Value, parse};

const ROWS: u32 = 100_000;
const OPTIONS: RecalcOptions = RecalcOptions {
    now: NOW,
    date1904: false,
};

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
    let start = Instant::now();
    let report = g.recalculate_all(&mut sheet, &OPTIONS);
    let all = start.elapsed();
    assert_eq!(report.evaluated.len(), ROWS as usize);
    let changed = CellAddr::new(0, ROWS / 2, 0);
    sheet.set_value(changed, n(-1.0));
    let start = Instant::now();
    let report = g.recalculate(&mut sheet, &[changed], &OPTIONS);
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
fn searches_in_one_long_column() {
    let all = ROWS as usize;
    measure(
        "VLOOKUP exact",
        |r| format!("VLOOKUP({},A$1:B$100000,1,FALSE)", (r * 7919) % ROWS),
        all,
    );
    measure(
        "XLOOKUP, whole columns",
        |r| format!("XLOOKUP({},A:A,A:A)", (r * 7919) % ROWS),
        all,
    );
    measure(
        "MATCH sorted",
        |r| format!("MATCH({}.5,A$1:A$100000)", (r * 7919) % ROWS),
        all,
    );
    measure("COUNTIF", |r| format!("COUNTIF(A:A,A{r})"), all);
}

#[test]
#[ignore = "a measurement"]
fn totals_of_one_long_column() {
    measure(
        "running total",
        |r| format!("SUM(A$1:A{r})"),
        ROWS as usize / 2,
    );
    measure(
        "share of the total",
        |r| format!("A{r}/SUM(A$1:A$100000)"),
        ROWS as usize,
    );
}

#[test]
#[ignore = "a measurement"]
fn a_long_chain() {
    let after = ROWS as usize / 2;
    measure(
        "chain",
        |r| {
            if r == 1 {
                "A1".into()
            } else {
                format!("C{}+A{r}", r - 1)
            }
        },
        after,
    );
}

#[test]
#[ignore = "a measurement"]
fn computed_places() {
    measure("OFFSET", |r| format!("OFFSET($A$1,{},0)", r - 1), 1);
}

/// 20 categories: each SUMIF adds 5,000 cells.
#[test]
#[ignore = "a measurement"]
fn sums_by_category() {
    let mut sheet = Sheet::default();
    let mut g = DependencyGraph::new();
    for r in 0..ROWS {
        sheet
            .0
            .insert((r, 0), Value::Text(format!("Category {}", r % 20)));
        sheet.0.insert((r, 1), n(1.0));
        let f = parse(&format!("SUMIFS(B:B,A:A,A{})", r + 1)).unwrap();
        g.set_formula(CellAddr::new(0, r, 2), f, &|_| None);
    }
    let start = Instant::now();
    g.recalculate_all(&mut sheet, &OPTIONS);
    println!("SUMIFS by category: all {:?}", start.elapsed());
    assert_eq!(sheet.0[&(9, 2)], n(f64::from(ROWS) / 20.0));
}

#[test]
#[ignore = "a measurement"]
fn a_long_array() {
    let mut sheet = Sheet::default();
    sheet.0.insert((0, 0), n(1.0));
    let mut g = DependencyGraph::new();
    let anchor = CellAddr::new(0, 0, 2);
    let f = parse("SEQUENCE(100000,1,A1)").unwrap();
    g.set_dynamic_formula(anchor, f, &sheet);
    for r in 0..ROWS {
        let f = parse(&format!("C{}*2", r + 1)).unwrap();
        g.set_formula(CellAddr::new(0, r, 3), f, &|_| None);
    }
    let start = Instant::now();
    g.recalculate_all(&mut sheet, &OPTIONS);
    let all = start.elapsed();
    let first = CellAddr::new(0, 0, 0);
    sheet.set_value(first, n(5.0));
    let start = Instant::now();
    g.recalculate(&mut sheet, &[first], &OPTIONS);
    let again = start.elapsed();
    assert_eq!(sheet.0[&(9, 3)], n(28.0));
    // What painting asks for 2,000 visible cells.
    let start = Instant::now();
    let shown = (50_000..50_100)
        .flat_map(|r| (0..20).map(move |c| CellAddr::new(0, r, c)))
        .filter(|c| g.spilled_value(*c).is_some())
        .count();
    let read = start.elapsed();
    assert_eq!(shown, 100);
    println!(
        "array of 100,000 with a reader each: all {all:?}, again {again:?}, 2,000 cells shown {read:?}"
    );
}

#[test]
#[ignore = "a measurement"]
fn shared_cell() {
    measure("A1*$F$1", |r| format!("ROUND(A{r}*$F$1,2)"), 1);
}
