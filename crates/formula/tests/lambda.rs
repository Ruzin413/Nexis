//! LET, LAMBDA and the newest array and text functions. Expected values are
//! the examples and rules on Microsoft's support pages, because the Excel the
//! other values come from does not have these functions.

mod common;

use common::*;
use ed_formula::{CellAddr, ErrorKind, Value, parse};

#[track_caller]
fn check(b: &Book, formula: &str, want: &[&[Value]]) {
    let got = b.eval_array(formula);
    let got: Vec<Vec<Value>> = (0..got.rows())
        .map(|r| {
            (0..got.cols())
                .map(|c| got.get(r, c).unwrap().clone())
                .collect()
        })
        .collect();
    assert_eq!(got, want, "{formula}");
}

fn numbers() -> Book {
    let mut b = Book::new();
    for i in 0..6 {
        let cell = CellAddr::new(0, i / 3, i % 3);
        b.store.cells.insert(cell, n(f64::from(i) + 1.0));
    }
    b
}

#[test]
fn lambda_and_let() {
    assert_eq!(ev("=LAMBDA(number, number + 1)(1)"), n(2.0));
    assert_eq!(ev("=LAMBDA(x,y,x*y)(3,4)"), n(12.0));
    assert_eq!(ev("=LAMBDA(x,x+1)"), err(ErrorKind::Calc));
    assert_eq!(ev("=LAMBDA(x,x)(1,2)"), err(ErrorKind::Value));
    assert_eq!(ev("=LAMBDA(x,y,x)(1)"), err(ErrorKind::Value));
    assert_eq!(ev("=LET(x,10,f,LAMBDA(a,a+x),LET(x,1,f(5)))"), n(15.0));
    assert_eq!(ev("=LAMBDA(x,LAMBDA(y,x-y))(10)(3)"), n(7.0));
    // The prefixes files use.
    assert_eq!(ev("=_xlfn.LET(_xlpm.x,5,_xlpm.x*2)"), n(10.0));
}

#[test]
fn functions_over_arrays() {
    let b = numbers();
    check(
        &b,
        "=MAP(A1:C2, LAMBDA(a, IF(a>4,a*a,a)))",
        &[&[n(1.0), n(2.0), n(3.0)], &[n(4.0), n(25.0), n(36.0)]],
    );
    check(&b, "=REDUCE(, A1:C2, LAMBDA(a,b,a+b^2))", &[&[n(91.0)]]);
    let rows: &[&[Value]] = &[&[n(3.0)], &[n(6.0)]];
    check(&b, "=BYROW(A1:C2, LAMBDA(array, MAX(array)))", rows);
    check(&b, "=BYROW(A1:C2, MAX)", rows);
    let cols: &[&[Value]] = &[&[n(4.0), n(5.0), n(6.0)]];
    check(&b, "=BYCOL(A1:C2, LAMBDA(array, MAX(array)))", cols);
    check(&b, "=MAP(A1:C2,LAMBDA(a,b,a))", &[&[err(ErrorKind::Value)]]);
    let calc: &[&[Value]] = &[&[err(ErrorKind::Calc)], &[err(ErrorKind::Calc)]];
    check(&b, "=BYROW(A1:C2,LAMBDA(r,r))", calc);
}

#[test]
fn stacking_and_cutting() {
    let b = numbers();
    let na = || err(ErrorKind::NA);
    check(
        &b,
        "=VSTACK(A1:B2,{7,8,9})",
        &[
            &[n(1.0), n(2.0), na()],
            &[n(4.0), n(5.0), na()],
            &[n(7.0), n(8.0), n(9.0)],
        ],
    );
    check(
        &b,
        "=HSTACK(A1:A2,{7;8;9})",
        &[&[n(1.0), n(7.0)], &[n(4.0), n(8.0)], &[na(), n(9.0)]],
    );
    let nine = "{1,2,3;4,5,6;7,8,9}";
    let f = |call: &str| call.replace("A2:C4", nine);
    check(
        &b,
        &f("=TAKE(A2:C4,,1)"),
        &[&[n(1.0)], &[n(4.0)], &[n(7.0)]],
    );
    check(&b, &f("=TAKE(A2:C4,-1)"), &[&[n(7.0), n(8.0), n(9.0)]]);
    check(
        &b,
        &f("=TAKE(A2:C4,2,2)"),
        &[&[n(1.0), n(2.0)], &[n(4.0), n(5.0)]],
    );
    check(&b, &f("=TAKE(A2:C4,0)"), &[&[err(ErrorKind::Calc)]]);
    check(&b, &f("=DROP(A2:C4,2)"), &[&[n(7.0), n(8.0), n(9.0)]]);
    check(
        &b,
        &f("=DROP(A2:C4,,2)"),
        &[&[n(3.0)], &[n(6.0)], &[n(9.0)]],
    );
    check(&b, &f("=DROP(A2:C4,-2)"), &[&[n(1.0), n(2.0), n(3.0)]]);
    check(&b, &f("=DROP(A2:C4,2,2)"), &[&[n(9.0)]]);
}

#[test]
fn splitting_text() {
    let b = Book::new();
    check(
        &b,
        "=TEXTSPLIT(\"Dakota Lennon Sanchez\",\" \")",
        &[&[t("Dakota"), t("Lennon"), t("Sanchez")]],
    );
    check(
        &b,
        "=TEXTSPLIT(\"1,2,3;4,5,6\",\",\",\";\")",
        &[&[t("1"), t("2"), t("3")], &[t("4"), t("5"), t("6")]],
    );
    check(
        &b,
        "=TEXTSPLIT(\"a,b;c\",\",\",\";\")",
        &[&[t("a"), t("b")], &[t("c"), err(ErrorKind::NA)]],
    );
    check(
        &b,
        "=TEXTSPLIT(\"Do. Or do not. There is no try. -Anonymous\",,{\".\",\"-\"},TRUE)",
        &[
            &[t("Do")],
            &[t(" Or do not")],
            &[t(" There is no try")],
            &[t(" ")],
            &[t("Anonymous")],
        ],
    );
}

#[test]
fn text_before_and_after() {
    let mut b = Book::new();
    b.set("A2", "Little Red Riding Hood's red hood")
        .set("A3", "Little red Riding Hood's red hood")
        .set("B2", "Marcus Aurelius")
        .set("B3", "Socrates");
    let na = err(ErrorKind::NA);
    for (formula, want) in [
        ("=TEXTBEFORE(A2,\"Red\")", t("Little ")),
        ("=TEXTBEFORE(A3,\"Red\")", na.clone()),
        ("=TEXTBEFORE(A3,\"red\",2)", t("Little red Riding Hood's ")),
        ("=TEXTBEFORE(A3,\"red\",-2)", t("Little ")),
        ("=TEXTBEFORE(A3,\"red\",3)", na.clone()),
        ("=TEXTBEFORE(B2,\" \",,,1)", t("Marcus")),
        ("=TEXTBEFORE(B3,\" \",,,0)", na.clone()),
        ("=TEXTBEFORE(B3,\" \",,,1)", t("Socrates")),
        ("=TEXTBEFORE(A2,\"\")", t("")),
        ("=TEXTBEFORE(B3,\"\",-1)", t("Socrates")),
        ("=TEXTBEFORE(A2,\"red\",0)", err(ErrorKind::Value)),
        ("=TEXTAFTER(A2,\"Red\")", t(" Riding Hood's red hood")),
        ("=TEXTAFTER(A2,\"basket\")", na.clone()),
        ("=TEXTAFTER(A3,\"red\",2)", t(" hood")),
        ("=TEXTAFTER(A3,\"red\",-2)", t(" Riding Hood's red hood")),
        ("=TEXTAFTER(A2,\"red\",3)", na),
        ("=TEXTAFTER(B2,\" \",,,1)", t("Aurelius")),
        ("=TEXTAFTER(B3,\" \",,,1)", t("")),
        ("=TEXTAFTER(B3,\"\")", t("Socrates")),
        ("=TEXTAFTER(B3,\"\",-1)", t("")),
    ] {
        assert_eq!(b.eval(formula), want, "{formula}");
    }
}

#[test]
fn hostile_formulas_end() {
    let num = err(ErrorKind::Num);
    assert_eq!(ev("=LET(f,LAMBDA(g,n,g(g,n)),f(f,1))"), num);
    assert_eq!(ev("=SUM(SEQUENCE(1048576,16384))"), num);
    // Step 21 passes the last row of a sheet and gives one #NUM!, which VSTACK
    // stacks like any value: 1000 = 47 * 21 + 13 steps end at 2^13 rows.
    let doubling = "=ROWS(REDUCE(1,SEQUENCE(1000),LAMBDA(a,b,VSTACK(a,a))))";
    assert_eq!(ev(doubling), Value::Number(8192.0));
}

#[test]
fn new_syntax_prints_back() {
    for text in [
        "{1,-2;\"a\",TRUE}",
        "SUM(A1#)",
        "@A1:A9*2",
        "LAMBDA(x,x+1)(5)",
        "'My Sheet'!Rate*2",
        "SUM(Sheet2!B3#)",
    ] {
        assert_eq!(parse(text).unwrap().to_string(), text);
    }
    for text in ["{1;2,3}", "{A1}", "{}", "{1,,2}", "{50%}", "5#"] {
        assert!(parse(text).is_err(), "{text}");
    }
}
