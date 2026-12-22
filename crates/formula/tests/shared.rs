//! Formulas that read the same column share an index of it, and sums a
//! running total, while they are recalculated together. Each must give what
//! it gives calculated on its own, where nothing is shared.

mod common;

use common::*;
use ed_formula::{CellSource, ErrorKind, Value};
use proptest::prelude::*;

const ROWS: usize = 48;

fn cell() -> impl Strategy<Value = Value> {
    prop_oneof![
        6 => (-3..4i32).prop_map(|i| n(f64::from(i))),
        1 => Just(n(0.1 + 0.2)),
        1 => Just(n(0.3)),
        1 => Just(n(-0.0)),
        2 => prop_oneof![Just("a"), Just("A"), Just("ab"), Just("न"), Just("नि"), Just("ß")]
            .prop_map(t),
        2 => prop_oneof![Just("2"), Just("1e0"), Just("50%"), Just(""), Just("*")].prop_map(t),
        1 => any::<bool>().prop_map(Value::Bool),
        2 => Just(Value::Blank),
    ]
}

fn needle() -> impl Strategy<Value = &'static str> {
    prop_oneof![
        Just("2"),
        Just("0"),
        Just("0.3"),
        Just("7"),
        Just("\"A\""),
        Just("\"a*\""),
        Just("\"~*\""),
        Just("\"न\""),
        Just("\"ß\""),
        Just("\"2\""),
        Just("\"=2\""),
        Just("\">1\""),
        Just("\"<>2\""),
        Just("\"\""),
        Just("TRUE"),
        Just("\"TRUE\""),
        Just("Z9"),
        Just("C1"),
    ]
}

fn formula() -> impl Strategy<Value = String> {
    let one = needle().prop_flat_map(|x| {
        prop_oneof![
            Just(format!("=MATCH({x},A$1:A$48,0)")),
            Just(format!("=VLOOKUP({x},A$1:B$48,2,FALSE)")),
            Just(format!("=XMATCH({x},A$1:A$48)")),
            Just(format!("=XMATCH({x},A$1:A$48,0,-1)")),
            Just(format!("=XLOOKUP({x},A$1:A$48,B$1:B$48,\"none\",-1)")),
            Just(format!("=COUNTIF(A$1:A$48,{x})")),
            Just(format!("=COUNTIF(A:A,{x})")),
            Just(format!("=SUMIF(A$1:A$48,{x},B$1:B$48)")),
            Just(format!("=SUMIFS(B$1:B$48,A$1:A$48,{x},B$1:B$48,\">3\")")),
            Just(format!("=AVERAGEIF(A$1:A$48,{x},B$1)")),
            Just(format!("=MAXIFS(B$1:B$48,A$1:A$48,{x})")),
        ]
    });
    prop_oneof![
        5 => one,
        1 => (1..60u32).prop_map(|r| format!("=SUM(A$1:A{r})")),
        1 => (1..60u32).prop_map(|r| format!("=SUM(B$1:B{r})")),
        1 => Just("=SUM(A:A)".to_string()),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn sharing_changes_no_result(
        values in proptest::collection::vec(cell(), ROWS),
        formulas in proptest::collection::vec(formula(), 40..60),
        changes in proptest::collection::vec((0..ROWS, cell()), 1..4),
        error in proptest::option::of(0..ROWS),
    ) {
        let mut b = Book::new();
        b.column("A1", &values);
        let numbers: Vec<Value> = (0..ROWS).map(|i| n(((i * 7) % 11) as f64 + 0.1)).collect();
        b.column("B1", &numbers);
        if let Some(row) = error {
            b.set(&format!("B{}", row + 1), ErrorKind::Div0);
        }
        b.set("C1", 1.0);
        // Two cells of the column are results themselves.
        let own = [("A5", "=C1+1"), ("A40", "=A5&\"\"")];
        for (at, f) in own {
            b.formula(at, f);
        }
        for (i, f) in formulas.iter().enumerate() {
            b.formula(&format!("E{}", i + 1), f);
        }
        b.recalc_all();
        let check = |b: &Book| {
            for (i, f) in formulas.iter().enumerate() {
                let at = b.addr(&format!("E{}", i + 1));
                prop_assert_eq!(b.store.value(at), b.eval_at(f, at), "{}", f);
            }
            Ok(())
        };
        check(&b)?;
        for (row, v) in &changes {
            let at = format!("A{}", row + 1);
            if own.iter().any(|(a, _)| *a == at) {
                continue;
            }
            b.set(&at, v.clone());
            b.recalc(&[&at]);
            check(&b)?;
        }
        b.set("C1", 2.0).recalc(&["C1"]);
        check(&b)?;
    }
}

/// An array that fills cells of a column others have already looked up.
#[test]
fn arrays_that_fill_a_searched_column() {
    let mut b = Book::new();
    let rows: Vec<Value> = (0..20).map(|i| n(f64::from(i))).collect();
    b.column("A1", &rows);
    b.set("C1", 0.0);
    for r in 1..=20 {
        b.formula(&format!("E{r}"), &format!("=COUNTIF(A$1:A$60,{r})"));
        b.formula(&format!("F{r}"), &format!("=SUM(A$1:A{})", 20 + r));
    }
    b.typed("A30", "=SEQUENCE(C1,1,2,0)");
    b.recalc_all();
    assert_eq!(b.get("E2"), n(1.0));
    b.set("C1", 25.0).recalc(&["C1"]);
    assert_eq!(b.get("E2"), n(26.0));
    assert_eq!(b.get("E3"), n(1.0));
    assert_eq!(b.get("F20"), n(190.0 + 22.0));
    b.set("C1", 3.0).recalc(&["C1"]);
    assert_eq!(b.get("E2"), n(4.0));
    assert_eq!(b.get("F20"), n(196.0));
}
