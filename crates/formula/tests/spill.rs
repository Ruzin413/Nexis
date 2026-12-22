//! Array formulas that fill cells, and the order they are calculated in.

mod common;

use std::collections::BTreeSet;

use common::*;
use ed_formula::{Area, CellAddr, CellSource, ErrorKind, RecalcReport, Value};
use proptest::prelude::*;

fn area(b: &Book, a1: &str) -> Area {
    let (first, last) = a1.split_once(':').unwrap_or((a1, a1));
    let (a, z) = (b.addr(first), b.addr(last));
    Area {
        sheet: a.sheet,
        first_row: a.row,
        first_col: a.col,
        last_row: z.row,
        last_col: z.col,
    }
}

fn shown(b: &Book, a1: &str) -> Vec<Value> {
    let a = area(b, a1);
    (0..a.rows())
        .flat_map(|r| (0..a.cols()).map(move |c| (r, c)))
        .map(|(r, c)| b.shown(a.at(r, c)))
        .collect()
}

fn numbers(v: &[f64]) -> Vec<Value> {
    v.iter().map(|x| n(*x)).collect()
}

fn excel_value(text: &str) -> Value {
    match text.split_once(':') {
        Some(("n", x)) => n(x.parse().unwrap()),
        Some(("s", s)) => t(s),
        Some(("b", b)) => Value::Bool(b == "TRUE"),
        _ if text == "EMPTY" => Value::Blank,
        _ => err(ErrorKind::from_literal(text).unwrap()),
    }
}

/// Steps carried out in Microsoft Excel 16 with what its cells then held.
#[test]
fn spills_like_excel() {
    let mut b = Book::new();
    for line in include_str!("excel/spill.txt").lines() {
        let mut parts = line.splitn(3, ' ');
        let (step, at, rest) = (
            parts.next().unwrap(),
            parts.next().unwrap_or(""),
            parts.next().unwrap_or(""),
        );
        match step {
            "new" => b = Book::new(),
            "set" => {
                match rest.strip_prefix('\'') {
                    Some(text) => b.set(at, text),
                    None if rest.starts_with('=') => b.typed(at, rest),
                    None => b.set(at, rest.parse::<f64>().unwrap()),
                };
                b.recalc(&[at]);
            }
            "clear" => {
                b.clear(at).recalc(&[at]);
            }
            "merge" => {
                let a = area(&b, at);
                b.store.merged = (0..a.count() as u32).map(|c| a.at(0, c)).collect();
            }
            _ => {
                let (first, want) = line.split_once('\t').unwrap();
                let at = first.split(' ').nth(1).unwrap_or("");
                if first.starts_with("circular") {
                    let options = b.options();
                    let cycles = b.graph.recalculate_all(&mut b.store, &options).cycles;
                    let cells: Vec<CellAddr> = match want {
                        "none" => vec![],
                        a1 => vec![b.addr(a1)],
                    };
                    assert_eq!(cycles, cells, "{line}");
                    continue;
                }
                let want = want.trim_matches(['{', '}']).split([';', '|']);
                let want: Vec<Value> = want.map(excel_value).collect();
                assert_eq!(shown(&b, at), want, "{line}");
                // The same state calculated from nothing.
                b.recalc_all();
                assert_eq!(shown(&b, at), want, "all: {line}");
            }
        }
    }
}

#[test]
fn the_grid_can_ask_about_spills() {
    let mut b = Book::new();
    b.typed("B2", "=SEQUENCE(3,2)");
    let report = b.recalc_all();
    let filled = area(&b, "B2:C4");
    assert_eq!(report.spilled, [filled]);
    assert_eq!(b.graph.spill_area(b.addr("B2")), Some(filled));
    assert_eq!(b.graph.spill_area(b.addr("B3")), None);
    assert_eq!(b.graph.spill_anchor(b.addr("C4")), Some(b.addr("B2")));
    assert_eq!(b.graph.spill_anchor(b.addr("D4")), None);
    assert_eq!(b.graph.spilled_value(b.addr("C4")), Some(&n(6.0)));
    assert_eq!(b.graph.spills_in(area(&b, "C4:Z99")), [filled]);
    assert_eq!(b.graph.spills_in(area(&b, "D1:Z99")), []);

    b.set("C3", "in the way");
    let report = b.recalc(&["C3"]);
    assert_eq!(report.spilled, [filled], "to be painted without its values");
    assert_eq!(b.get("B2"), err(ErrorKind::Spill));
    assert_eq!(b.graph.spill_area(b.addr("B2")), None);
    assert_eq!(b.graph.blocked_spill(b.addr("B2")), Some(filled));
    assert_eq!(b.graph.spilled_value(b.addr("B4")), None);

    // Taking the formula away.
    b.clear("C3").recalc(&["C3"]);
    b.typed("E1", "=SUM(B2:C9)");
    b.recalc(&["E1"]);
    assert_eq!(b.get("E1"), n(21.0));
    b.clear("B2");
    let report = b.recalc(&["B2"]);
    assert_eq!(report.spilled, [filled]);
    assert_eq!(b.get("E1"), n(0.0));
}

#[test]
fn readers_of_spilled_cells_follow_changes() {
    let mut b = Book::new();
    b.set("A1", 2.0);
    // Written before the array they read, and in cells calculated earlier.
    b.typed("A5", "=C3+1").typed("A6", "=SUM(C1:C9)");
    b.typed("A7", "=A5*2").typed("C1", "=SEQUENCE(A1)*10");
    b.recalc_all();
    assert_eq!(shown(&b, "A5:A7"), numbers(&[1.0, 30.0, 2.0]));
    b.set("A1", 4.0);
    b.recalc(&["A1"]);
    assert_eq!(shown(&b, "A5:A7"), numbers(&[31.0, 100.0, 62.0]));
    b.set("A1", 1.0);
    b.recalc(&["A1"]);
    assert_eq!(shown(&b, "A5:A7"), numbers(&[1.0, 10.0, 2.0]));
    assert_eq!(shown(&b, "C1:C3"), [n(10.0), Value::Blank, Value::Blank]);
}

#[test]
fn an_array_whose_size_depends_on_itself_is_circular() {
    let mut b = Book::new();
    b.typed("A1", "=SEQUENCE(5-A3)").typed("C1", "=A2+1");
    let report = b.recalc_all();
    // Excel reports the same circle.
    assert_eq!(report.cycles, [b.addr("A1")]);
    assert_eq!(b.get("A1"), n(0.0));
    assert_eq!(b.get("C1"), n(1.0));
    b.typed("A1", "=SEQUENCE(3)");
    assert!(b.recalc(&["A1"]).cycles.is_empty());
    assert_eq!(b.get("C1"), n(3.0));
}

#[test]
fn computed_references_are_followed() {
    let mut b = Book::new();
    b.column("A1", &numbers(&[1.0, 2.0, 3.0, 4.0, 5.0]));
    b.set("C1", 2.0).set("D1", "A5");
    b.typed("E1", "=SUM(OFFSET(A1,0,0,C1))")
        .typed("E2", "=INDIRECT(D1)")
        .typed("E3", "=E1+E2")
        .typed("E4", "=LAMBDA(first,last,SUM(first:last))(A1,A3)");
    b.recalc_all();
    assert_eq!(shown(&b, "E1:E4"), numbers(&[3.0, 5.0, 8.0, 6.0]));

    // Cells the formulas do not name.
    b.set("A5", 50.0);
    let report = b.recalc(&["A5"]);
    assert_eq!(report.evaluated, [b.addr("E2"), b.addr("E3")]);
    b.set("A2", 20.0);
    let mut evaluated = b.recalc(&["A2"]).evaluated;
    evaluated.sort();
    assert_eq!(evaluated, [b.addr("E1"), b.addr("E3"), b.addr("E4")]);
    assert_eq!(shown(&b, "E1:E4"), numbers(&[21.0, 50.0, 71.0, 24.0]));

    // Once they look elsewhere, the old cells no longer matter.
    b.set("D1", "A4").set("C1", 1.0);
    b.recalc(&["D1", "C1"]);
    assert_eq!(shown(&b, "E1:E3"), numbers(&[1.0, 4.0, 5.0]));
    b.set("A5", 0.0);
    assert_eq!(b.recalc(&["A5"]).evaluated, []);
}

#[test]
fn computed_references_to_formulas_not_yet_calculated() {
    let mut b = Book::new();
    // B1 reads C1 through text, and C1 comes after it.
    b.set("A1", 1.0)
        .set("D1", "C1")
        .typed("B1", "=INDIRECT(D1)+1")
        .typed("C1", "=A1*10");
    b.recalc_all();
    assert_eq!(b.get("B1"), n(11.0));
    b.set("A1", 2.0).recalc(&["A1"]);
    assert_eq!(b.get("B1"), n(21.0));

    // A circle through text, and out of it again.
    b.typed("C1", "=B1+1");
    let cycles = b.recalc(&["C1"]).cycles;
    assert_eq!(cycles, [b.addr("B1"), b.addr("C1")]);
    b.set("D1", "A1");
    assert!(b.recalc(&["D1"]).cycles.is_empty());
    assert_eq!(shown(&b, "B1:C1"), numbers(&[3.0, 4.0]));

    // The other cell now reads this one: no circle, though B1 read C1 before.
    b.set("D1", "C1").typed("C1", "=A1");
    b.recalc(&["D1", "C1"]);
    b.set("D1", "A1").typed("C1", "=B1");
    assert!(b.recalc(&["D1", "C1"]).cycles.is_empty());
    assert_eq!(shown(&b, "B1:C1"), numbers(&[3.0, 3.0]));
}

#[test]
fn offset_reads_what_an_array_fills() {
    let mut b = Book::new();
    b.set("A1", 3.0)
        .typed("B1", "=SUM(OFFSET(D1,0,0,5))")
        .typed("B2", "=SUM(INDIRECT(\"D1#\"))")
        .typed("D1", "=SEQUENCE(A1)");
    b.recalc_all();
    assert_eq!(shown(&b, "B1:B2"), numbers(&[6.0, 6.0]));
    b.set("A1", 5.0).recalc(&["A1"]);
    assert_eq!(shown(&b, "B1:B2"), numbers(&[15.0, 15.0]));
}

#[test]
fn formulas_about_formulas() {
    let mut b = Book::new();
    b.typed("A1", "=1+1")
        .typed("B1", "=ISFORMULA(A1)")
        .typed("C1", "=FORMULATEXT(A1)");
    b.recalc_all();
    assert_eq!(shown(&b, "B1:C1"), [Value::Bool(true), t("=1+1")]);
    b.set("A1", 5.0).recalc(&["A1"]);
    assert_eq!(shown(&b, "B1:C1"), [Value::Bool(false), err(ErrorKind::NA)]);
    // Asking whether a cell has a formula does not read its value.
    b.typed("A1", "=C2").typed("C2", "=IF(ISFORMULA(A1),1,2)");
    assert!(b.recalc(&["A1", "C2"]).cycles.is_empty());
    assert_eq!(b.get("A1"), n(1.0));
}

/// Values Excel gave with row 3 hidden by hand and row 2 by a filter.
#[test]
fn subtotal_tells_filtered_from_hidden_rows() {
    let mut b = Book::new();
    b.column("A2", &numbers(&[1.0, 2.0, 4.0, 8.0, 16.0]));
    let formulas = [
        ("B8", "=SUBTOTAL(9,A2:A6)"),
        ("C8", "=SUBTOTAL(109,A2:A6)"),
        ("D8", "=SUBTOTAL(3,A2:A6)"),
        ("E8", "=SUBTOTAL(103,A2:A6)"),
    ];
    for (cell, f) in formulas {
        b.typed(cell, f);
    }
    b.recalc_all();
    assert_eq!(shown(&b, "B8:E8"), numbers(&[31.0, 31.0, 5.0, 5.0]));
    b.store.hidden_rows = vec![2];
    let changed = b.graph.hidden_rows_changed();
    let recalc = |b: &mut Book| -> RecalcReport {
        let options = b.options();
        b.graph.recalculate(&mut b.store, &changed, &options)
    };
    assert_eq!(recalc(&mut b).evaluated.len(), 4);
    assert_eq!(shown(&b, "B8:E8"), numbers(&[31.0, 29.0, 5.0, 4.0]));
    b.store.hidden_rows.clear();
    b.store.filtered_rows = vec![1];
    recalc(&mut b);
    assert_eq!(shown(&b, "B8:E8"), numbers(&[30.0, 30.0, 4.0, 4.0]));
}

#[test]
fn a_wide_sheet_of_arrays() {
    // Each array starts from the last value of the one before, written in
    // the order that is worst to calculate.
    let mut b = Book::new();
    b.set("A1", 1.0);
    for row in (1..300).rev() {
        let f = format!("=SEQUENCE(1,3,C{row}+1)");
        b.typed(&format!("A{}", row + 1), &f);
    }
    b.typed("B1", "=SEQUENCE(1,2,A1+1)");
    b.recalc_all();
    assert_eq!(b.shown(b.addr("C300")), n(900.0));
    b.set("A1", 11.0).recalc(&["A1"]);
    assert_eq!(b.shown(b.addr("C300")), n(910.0));
}

/// Formulas for a small sheet in which arrays grow into each other, look at
/// each other through text, and run in circles.
fn formula() -> impl Strategy<Value = String> {
    let cell = || (0..5u8, 1..6u8).prop_map(|(c, r)| format!("{}{r}", (b'A' + c) as char));
    prop_oneof![
        (cell(), 0..4u8).prop_map(|(a, k)| format!("={a}+{k}")),
        cell().prop_map(|a| format!("=SEQUENCE({a})")),
        (1..4u8, 1..3u8, cell()).prop_map(|(r, c, a)| format!("=SEQUENCE({r},{c},{a})")),
        (cell(), cell()).prop_map(|(a, b)| format!("=SUM({a}:{b})")),
        (cell(), cell()).prop_map(|(a, b)| format!("={a}:{b}*2")),
        (cell(), cell()).prop_map(|(a, b)| format!("=IFERROR(SUM(OFFSET({a},{b},0)),9)")),
        cell().prop_map(|a| format!("=IFERROR(INDIRECT(\"B\"&{a}),7)")),
        cell().prop_map(|a| format!("=IFERROR(SUM({a}#),5)")),
        (1..5u8).prop_map(|k| k.to_string()),
        Just(String::new()),
    ]
}

fn put(b: &mut Book, at: &str, content: &str) {
    if content.starts_with('=') {
        b.typed(at, content);
    } else if content.is_empty() {
        b.clear(at);
    } else {
        b.set(at, content.parse::<f64>().unwrap());
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1500))]

    /// After any edits, every formula that is not on a circle holds what it
    /// gives for the cells as they are now: nothing is stale.
    #[test]
    fn nothing_is_stale(
        steps in proptest::collection::vec(
            proptest::collection::vec((0..5u8, 1..6u8, formula()), 1..4), 1..8)
    ) {
        let mut b = Book::new();
        let mut circular = BTreeSet::new();
        for step in &steps {
            let mut changed = Vec::new();
            for (c, r, content) in step {
                let at = format!("{}{r}", (b'A' + c) as char);
                put(&mut b, &at, content);
                changed.push(at);
            }
            let changed: Vec<&str> = changed.iter().map(String::as_str).collect();
            let report = b.recalc(&changed);
            circular.retain(|c| {
                !report.evaluated.contains(c) && b.graph.formula(*c).is_some()
            });
            circular.extend(report.cycles);
            let before: Vec<Value> = shown(&b, "A1:H12");
            // Calculating a formula again from the final cells must change
            // nothing; circles are left out with all that hangs on them.
            if !circular.is_empty() {
                continue;
            }
            let mut cells: Vec<CellAddr> = b.graph.formula_cells().collect();
            cells.sort();
            for cell in cells {
                let options = b.options();
                let again = b.graph.recalculate(&mut b.store, &[cell], &options);
                if again.cycles.is_empty() {
                    let after = shown(&b, "A1:H12");
                    prop_assert_eq!(&after, &before, "{:?} after {:?}", cell, steps);
                } else {
                    break;
                }
            }
        }
    }
}

#[test]
fn a_blank_store_reads_as_blank() {
    // `Book::shown` relies on it.
    assert_eq!(
        Book::new().store.value(CellAddr::new(0, 3, 3)),
        Value::Blank
    );
}
