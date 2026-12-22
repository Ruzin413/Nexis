//! CHOOSECOLS, TOCOL and their kin, which the Excel used for the other tests
//! does not have. What they give is worked out by hand from their
//! documentation by Microsoft.

use crate::common::*;

/// `1 2 3`, `4 _ 6`, `7 x TRUE` in A1:C3.
fn book() -> Book {
    let mut b = Book::new();
    b.set("A1", 1.0).set("B1", 2.0).set("C1", 3.0);
    b.set("A2", 4.0).set("C2", 6.0);
    b.set("A3", 7.0).set("B3", "x").set("C3", true);
    b.store.sheets = vec!["Sheet1".into(), "पाना २".into()];
    b
}

#[track_caller]
fn check(cases: &[(&str, &str)]) {
    let mut b = book();
    let mut wrong = Vec::new();
    for (formula, want) in cases {
        let shown = format!("=ARRAYTOTEXT({formula},1)");
        b.formula("Z99", &shown).recalc(&["Z99"]);
        let got = match b.get("Z99") {
            ed_formula::Value::Text(t) => t,
            ed_formula::Value::Error(k) => k.as_str().to_owned(),
            v => format!("{v:?}"),
        };
        if got != *want {
            wrong.push(format!("{formula}: wanted {want}, got {got}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn lines_are_chosen() {
    check(&[
        ("CHOOSECOLS(A1:C3,3,1)", "{3,1;6,4;TRUE,7}"),
        ("CHOOSECOLS(A1:C3,-1)", "{3;6;TRUE}"),
        (
            "CHOOSECOLS(A1:C3,{2,2;1,3})",
            "{2,2,1,3;,,4,6;\"x\",\"x\",7,TRUE}",
        ),
        ("CHOOSEROWS(A1:C3,2,-3,2)", "{4,,6;1,2,3;4,,6}"),
        ("CHOOSECOLS(A1:C3,4)", "#VALUE!"),
        ("CHOOSECOLS(A1:C3,0)", "#VALUE!"),
        ("CHOOSEROWS(A1:C3,1.9)", "{1,2,3}"),
    ]);
}

#[test]
fn ranges_become_one_line() {
    check(&[
        ("TOCOL(A1:C3,1)", "{1;2;3;4;6;7;\"x\";TRUE}"),
        ("TOCOL(A1:C3,1,TRUE)", "{1;4;7;2;\"x\";3;6;TRUE}"),
        ("TOROW(A1:B2)", "{1,2,4,}"),
        ("TOROW({1,#N/A;3,4},2)", "{1,3,4}"),
        ("TOROW({1,#N/A;3,4},4)", "#VALUE!"),
        ("TOCOL(G1:H9,1)", "#CALC!"),
        ("ROWS(TOCOL(A:A,1))", "{3}"),
    ]);
}

#[test]
fn lists_are_wrapped() {
    check(&[
        ("WRAPROWS(A1:C1,2)", "{1,2;3,#N/A}"),
        ("WRAPROWS(A1:C1,2,\"-\")", "{1,2;3,\"-\"}"),
        ("WRAPCOLS({1,2,3,4,5},2,0)", "{1,3,5;2,4,0}"),
        ("WRAPROWS(A1:A3,5)", "{1,4,7}"),
        ("WRAPROWS(A1:C3,2)", "#VALUE!"),
        ("WRAPROWS(A1:C1,0)", "#NUM!"),
    ]);
}

#[test]
fn arrays_get_larger() {
    check(&[
        (
            "EXPAND(A1:B2,3,3,\"\")",
            "{1,2,\"\";4,,\"\";\"\",\"\",\"\"}",
        ),
        ("EXPAND(A1:B2,,3)", "{1,2,#N/A;4,,#N/A}"),
        ("EXPAND(A1:B2,1,3)", "#VALUE!"),
        ("EXPAND(5,2,2,1)", "{5,1;1,1}"),
    ]);
}

#[test]
fn sheets_are_counted() {
    let mut b = book();
    for (formula, want) in [
        ("=SHEETS()", 2.0),
        ("=SHEET(\"पाना २\")", 2.0),
        ("=SHEET('पाना २'!B7)", 2.0),
        ("=SHEET()", 1.0),
    ] {
        b.formula("Z99", formula).recalc(&["Z99"]);
        assert_eq!(b.get("Z99"), ed_formula::Value::Number(want), "{formula}");
    }
}
