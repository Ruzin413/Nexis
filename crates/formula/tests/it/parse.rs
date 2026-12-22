use crate::common::*;
use ed_formula::{
    BinaryOp, CellRef, ErrorKind, Expr, LineRef, MAX_DEPTH, RefTarget, Reference, UnaryOp, Value,
    parse,
};

fn cell(row: u32, col: u32) -> CellRef {
    CellRef {
        row,
        col,
        row_abs: false,
        col_abs: false,
    }
}

fn roundtrip(text: &str) -> String {
    parse(text)
        .unwrap_or_else(|e| panic!("{text}: {e}"))
        .to_string()
}

#[test]
fn literals() {
    assert_eq!(parse("=1.5").unwrap(), Expr::Number(1.5));
    assert_eq!(parse(".5").unwrap(), Expr::Number(0.5));
    assert_eq!(parse("1E3").unwrap(), Expr::Number(1000.0));
    assert_eq!(parse("\"a\"\"b\"").unwrap(), Expr::Text("a\"b".into()));
    assert_eq!(parse("true").unwrap(), Expr::Bool(true));
    assert_eq!(parse("#n/a").unwrap(), Expr::Error(ErrorKind::NA));
    assert_eq!(parse("#DIV/0!").unwrap(), Expr::Error(ErrorKind::Div0));
}

#[test]
fn references() {
    let r = |sheet: Option<&str>, target| {
        Expr::Ref(Reference {
            sheet: sheet.map(String::from),
            target,
        })
    };
    assert_eq!(
        parse("$B$3").unwrap(),
        r(
            None,
            RefTarget::Cell(CellRef {
                row: 2,
                col: 1,
                row_abs: true,
                col_abs: true
            })
        )
    );
    assert_eq!(
        parse("Sheet1!A1:B2").unwrap(),
        r(Some("Sheet1"), RefTarget::Area(cell(0, 0), cell(1, 1)))
    );
    assert_eq!(
        parse("'My Sheet'!A1:B2").unwrap(),
        r(Some("My Sheet"), RefTarget::Area(cell(0, 0), cell(1, 1)))
    );
    assert_eq!(
        parse("'It''s'!C3").unwrap(),
        r(Some("It's"), RefTarget::Cell(cell(2, 2)))
    );
    let col = |i, abs| LineRef { index: i, abs };
    assert_eq!(
        parse("A:A").unwrap(),
        r(None, RefTarget::Columns(col(0, false), col(0, false)))
    );
    assert_eq!(
        parse("$1:3").unwrap(),
        r(None, RefTarget::Rows(col(0, true), col(2, false)))
    );
    assert_eq!(
        parse("XFD1048576").unwrap(),
        r(None, RefTarget::Cell(cell(1_048_575, 16_383)))
    );
    // Past the last column or row it is a name, as in Excel.
    assert_eq!(parse("XFE1").unwrap(), Expr::Name("XFE1".into()));
    assert_eq!(parse("A1048577").unwrap(), Expr::Name("A1048577".into()));
    // Excel stores ranges top-left first.
    assert_eq!(roundtrip("B2:A1"), "A1:B2");
    assert_eq!(roundtrip("Sheet2!#REF!"), "Sheet2!#REF!");
}

#[test]
fn precedence_matches_excel() {
    // Negation binds tighter than ^, and ^ is left-associative.
    assert_eq!(ev("=-2^2"), n(4.0));
    assert_eq!(ev("=2^3^2"), n(64.0));
    assert_eq!(ev("=0-2^2"), n(-4.0));
    assert_eq!(ev("=2+3*4"), n(14.0));
    assert_eq!(ev("=(2+3)*4"), n(20.0));
    assert_eq!(ev("=10-4-3"), n(3.0));
    assert_eq!(ev("=\"a\"&1+2"), t("a3"));
    assert_eq!(ev("=1+2=3"), Value::Bool(true));
    assert_eq!(ev("=50%^2"), n(0.25));
    assert_eq!(ev("=2^-1"), n(0.5));
    match parse("-2^2").unwrap() {
        Expr::Binary { first, rest } => {
            assert!(matches!(*first, Expr::Unary(UnaryOp::Minus, _)));
            assert_eq!(rest[0].0, BinaryOp::Pow);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn function_calls_and_empty_arguments() {
    assert_eq!(
        parse("if(A1,,1)").unwrap(),
        Expr::Call {
            name: "IF".into(),
            args: vec![
                Expr::Ref(Reference {
                    sheet: None,
                    target: RefTarget::Cell(cell(0, 0))
                }),
                Expr::Missing,
                Expr::Number(1.0)
            ]
        }
    );
    assert_eq!(
        parse("NOW()").unwrap(),
        Expr::Call {
            name: "NOW".into(),
            args: vec![]
        }
    );
    assert_eq!(roundtrip("SUM(,)"), "SUM(,)");
    assert_eq!(
        roundtrip("_xlfn.XLOOKUP(1,A:A,B:B)"),
        "_XLFN.XLOOKUP(1,A:A,B:B)"
    );
}

#[test]
fn prints_back() {
    for (input, expected) in [
        ("=SUM( A1 : B2 , 3 )", "SUM(A1:B2,3)"),
        ("=-(1+2)%", "-(1+2)%"),
        ("='My Sheet'!$A$1&\"x\"\"y\"", "'My Sheet'!$A$1&\"x\"\"y\""),
        ("=Sheet1!A:A", "Sheet1!A:A"),
        ("='A1'!B1", "'A1'!B1"),
        ("='नेपाल'!B1", "'नेपाल'!B1"),
        ("=1E+300*1E-300", "1E+300*1E-300"),
        ("=A1:INDEX(B:B,3)", "A1:INDEX(B:B,3)"),
        ("=1<>2", "1<>2"),
        ("=+A1", "+A1"),
        (
            "=SUM( A1:B9   Sales!$B$2  C:C )",
            "SUM(A1:B9 Sales!$B$2 C:C)",
        ),
        ("=(A1 B1):C3 Rate", "(A1 B1):C3 Rate"),
    ] {
        assert_eq!(roundtrip(input), expected, "{input}");
        assert_eq!(parse(expected).unwrap(), parse(input).unwrap());
    }
}

#[test]
fn rejects_bad_input() {
    for bad in [
        "",
        "=",
        "1+",
        "(1",
        "1)",
        "SUM(1",
        "\"abc",
        "'Sheet!A1",
        "#FOO",
        "1 2",
        "1 A1",
        "A1 TRUE",
        "A1 2",
        "A1:",
        "1:A",
        "Sheet1!",
        "{1,2",
        "@",
        "$A$1(2)",
    ] {
        assert!(parse(bad).is_err(), "{bad} should not parse");
    }
}

#[test]
fn nesting_is_limited() {
    let deep = format!("{}1{}", "(".repeat(100_000), ")".repeat(100_000));
    assert!(parse(&deep).is_err());
    let minus = format!("{}1", "-".repeat(5000));
    assert!(parse(&minus).is_err());
    let percent = format!("1{}", "%".repeat(5000));
    assert!(parse(&percent).is_err());
    assert!(
        parse(&format!(
            "{}1{}",
            "(".repeat(MAX_DEPTH),
            ")".repeat(MAX_DEPTH)
        ))
        .is_ok()
    );
}

#[test]
fn deepest_formula_runs_on_a_small_stack() {
    // Each level is a function call wrapping parentheses and a unary minus.
    let levels = MAX_DEPTH / 3;
    let mut text = "1".to_string();
    for _ in 0..levels {
        text = format!("SUM((-{text}))");
    }
    let handle = std::thread::Builder::new()
        .stack_size(1 << 20)
        .spawn(move || {
            let expr = parse(&text).unwrap();
            let printed = expr.to_string();
            assert_eq!(parse(&printed).unwrap(), expr);
            ev(&text)
        })
        .unwrap();
    let expected = if levels.is_multiple_of(2) { 1.0 } else { -1.0 };
    assert_eq!(handle.join().unwrap(), n(expected));
}

#[test]
fn long_operator_chains_do_not_nest() {
    let text = format!("1{}", "+1".repeat(4000));
    assert_eq!(ev(&text), n(4001.0));
    assert_eq!(parse(&text).unwrap().to_string(), text);
    assert!(
        parse(&"+1".repeat(5000)).is_err(),
        "longer than 8192 characters"
    );
}
