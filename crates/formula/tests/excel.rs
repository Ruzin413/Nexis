//! Compares results with values read from Microsoft Excel 16 (build 20326,
//! US English) over COM. Each file in `tests/excel` lists the cells to fill
//! (`A1 5`, `B2 'text`, `C3 =formula`) and then formulas, each with the
//! result Excel gave when it was typed into Z1000: `n:` a number, `s:` text,
//! `b:` a boolean, `LONG` the length of a long text, or an error.

mod common;

use common::*;
use ed_formula::{ErrorKind, Value};

fn matches(got: &Value, want: &str) -> bool {
    match (got, want.split_once(':'), ErrorKind::from_literal(want)) {
        (Value::Error(e), _, Some(k)) => *e == k,
        (_, _, Some(_)) => false,
        (Value::Number(x), Some(("n", w)), _) => {
            let w: f64 = w.parse().expect("number");
            (x - w).abs() <= (w.abs() * 1e-9).max(1e-9)
        }
        (Value::Text(s), Some(("s", w)), _) => s == w,
        (Value::Text(s), None, _) => want == format!("LONG {}", s.encode_utf16().count()),
        (Value::Bool(b), Some(("b", w)), _) => (w == "TRUE") == *b,
        _ => false,
    }
}

#[track_caller]
fn check(cases: &str) {
    let mut b = Book::new();
    let mut wrong = Vec::new();
    let mut count = 0;
    for line in cases.lines() {
        if line == "1904" {
            b.store.date1904 = true;
        } else if !line.starts_with('=') {
            let (cell, content) = line.split_once(' ').expect("cell and content");
            if content.starts_with('=') {
                b.formula(cell, content);
                b.recalc_all();
            } else if let Some(text) = content.strip_prefix('\'') {
                b.set(cell, text);
            } else if content == "TRUE" {
                b.set(cell, true);
            } else {
                b.set(cell, content.parse::<f64>().expect("number"));
            }
        } else {
            let (formula, want) = line.split_once('\t').expect("formula and result");
            b.formula("Z1000", formula).recalc(&["Z1000"]);
            let got = b.get("Z1000");
            count += 1;
            if !matches(&got, want) {
                wrong.push(format!("{formula}: Excel {want}, here {got:?}"));
            }
        }
    }
    assert!(count > 0);
    assert!(
        wrong.is_empty(),
        "{} of {count} differ:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

#[test]
fn lookup_and_logic() {
    check(include_str!("excel/lookup.tsv"));
}

#[test]
fn conditional() {
    check(include_str!("excel/conditional.tsv"));
}

#[test]
fn text() {
    check(include_str!("excel/text.tsv"));
}

#[test]
fn dates() {
    check(include_str!("excel/dates.tsv"));
}

#[test]
fn dates_1904() {
    check(include_str!("excel/dates1904.tsv"));
}

#[test]
fn maths_statistics_finance() {
    check(include_str!("excel/maths.tsv"));
}

#[test]
fn mixed() {
    check(include_str!("excel/mixed.tsv"));
}
