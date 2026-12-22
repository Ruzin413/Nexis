//! Compares results with values read from Microsoft Excel 16 (build 20326,
//! US English) over COM. Each file in `tests/excel` lists the cells to fill
//! (`A1 5`, `B2 'text`, `C3 =formula`) and then formulas, each with the
//! result Excel gave when it was typed into Z1000: `n:` a number, `s:` text,
//! `b:` a boolean, `LONG` the length of a long text, or an error.

use crate::common::*;
use ed_formula::{Area, ErrorKind, Value};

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

/// Files read with `Range.Formula2`: formulas may return arrays, written as
/// `{row 1;row 2}` with `|` between columns. Array formulas are compared with
/// what Excel spilled from Z1000, at most the first 40 rows.
#[track_caller]
fn check_arrays(cases: &str) {
    let mut b = Book::new();
    let mut wrong = Vec::new();
    let mut count = 0;
    for line in cases.lines() {
        if !line.starts_with('=') {
            let (cell, content) = line.split_once(' ').expect("cell and content");
            match content.strip_prefix('\'') {
                Some(text) => b.set(cell, text),
                None if content == "TRUE" => b.set(cell, true),
                None => b.set(cell, content.parse::<f64>().expect("number")),
            };
            continue;
        }
        let (formula, want) = line.split_once('\t').expect("formula and result");
        let got = b.eval_array(formula);
        count += 1;
        let rows: Vec<Vec<&str>> = match want.strip_prefix('{').and_then(|w| w.strip_suffix('}')) {
            Some(w) if formula.contains("&\"|\"") => vec![w.split("||").collect()],
            Some(w) => w.split(';').map(|r| r.split('|').collect()).collect(),
            None => vec![vec![want]],
        };
        let shape_ok = (got.rows() as usize == rows.len() || rows.len() == 40)
            && got.cols() as usize == rows[0].len();
        let value_ok = |r: usize, c: usize| {
            let v = match got.get(r as u32, c as u32) {
                Some(Value::Blank) => Value::Number(0.0),
                Some(v) => v.clone(),
                None => return false,
            };
            matches(&v, rows[r][c])
        };
        let all = (0..rows.len()).all(|r| (0..rows[r].len()).all(|c| value_ok(r, c)));
        if !shape_ok || !(all || formula.contains("&\"|\"")) {
            let first: Vec<_> = (0..got.rows().min(6))
                .map(|r| {
                    (0..got.cols().min(6))
                        .map(|c| got.get(r, c).unwrap())
                        .collect::<Vec<_>>()
                })
                .collect();
            wrong.push(format!(
                "{formula}: Excel {want}, here {}x{} {first:?}",
                got.rows(),
                got.cols()
            ));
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

/// Like [`check_arrays`], with the formulas typed into Z1000 of a workbook
/// that recalculates and spills.
#[track_caller]
fn check_typed(cases: &str) {
    let mut b = Book::new();
    let mut wrong = Vec::new();
    let mut count = 0;
    for line in cases.lines() {
        if !line.starts_with('=') {
            let (cell, content) = line.split_once(' ').expect("cell and content");
            match content.strip_prefix('\'') {
                Some(text) => b.set(cell, text),
                None if content == "TRUE" => b.set(cell, true),
                None if content.starts_with('=') => b.typed(cell, content),
                None => b.set(cell, content.parse::<f64>().expect("number")),
            };
            b.recalc(&[cell]);
            continue;
        }
        let (formula, want) = line.split_once('\t').expect("formula and result");
        b.typed("Z1000", formula).recalc(&["Z1000"]);
        let at = b.addr("Z1000");
        let area = b.graph.spill_area(at).unwrap_or(Area::cell(at));
        let rows: Vec<Vec<&str>> = match want.strip_prefix('{').and_then(|w| w.strip_suffix('}')) {
            Some(w) => w.split(';').map(|r| r.split('|').collect()).collect(),
            None => vec![vec![want]],
        };
        let got: Vec<Vec<Value>> = (0..area.rows())
            .map(|r| (0..area.cols()).map(|c| b.shown(area.at(r, c))).collect())
            .collect();
        let same = got.len() == rows.len()
            && got.iter().zip(&rows).all(|(got, want)| {
                got.len() == want.len() && got.iter().zip(want).all(|(g, w)| matches(g, w))
            });
        count += 1;
        if !same {
            wrong.push(format!("{formula}: Excel {want}, here {got:?}"));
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
fn statistics_references_and_whole_numbers() {
    check_typed(include_str!("../excel/functions1.tsv"));
}

#[test]
fn dates_money_and_basic_maths() {
    check_typed(include_str!("../excel/functions2.tsv"));
}

#[test]
fn functions_over_ranges() {
    check_typed(include_str!("../excel/functions3.tsv"));
}

#[test]
fn rarer_functions() {
    check(include_str!("../excel/functions4.tsv"));
}

/// What binary search finds in data out of order.
#[test]
fn sorted_searches() {
    check_typed(include_str!("../excel/search.tsv"));
}

#[test]
fn arrays() {
    check_arrays(include_str!("../excel/arrays.tsv"));
    check_arrays(include_str!("../excel/arrays2.tsv"));
}

#[test]
fn dynamic_array_functions() {
    check_arrays(include_str!("../excel/dynamic.tsv"));
}

#[test]
fn computed_references() {
    check_arrays(include_str!("../excel/references.tsv"));
}

#[test]
fn text_to_number_and_long_text() {
    check_arrays(include_str!("../excel/coercion.tsv"));
}

#[test]
fn lookup_and_logic() {
    check(include_str!("../excel/lookup.tsv"));
}

#[test]
fn conditional() {
    check(include_str!("../excel/conditional.tsv"));
}

#[test]
fn text() {
    check(include_str!("../excel/text.tsv"));
}

#[test]
fn dates() {
    check(include_str!("../excel/dates.tsv"));
}

#[test]
fn dates_1904() {
    check(include_str!("../excel/dates1904.tsv"));
}

#[test]
fn maths_statistics_finance() {
    check(include_str!("../excel/maths.tsv"));
}

#[test]
fn mixed() {
    check(include_str!("../excel/mixed.tsv"));
}
