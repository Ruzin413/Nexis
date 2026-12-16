mod common;

use common::*;
use ed_formula::{CellAddr, CellSource, DependencyGraph, Value, parse};

#[test]
fn recalculates_only_dependents_in_order() {
    let mut b = Book::new();
    b.set("A1", 1.0).set("A2", 2.0).set("D1", 100.0);
    b.formula("B1", "=A1*10")
        .formula("C1", "=B1+A2")
        .formula("E1", "=D1+1")
        .formula("F1", "=C1+E1");
    b.recalc_all();
    assert_eq!(b.get("F1"), n(10.0 + 2.0 + 101.0));

    b.set("A1", 5.0);
    let report = b.recalc(&["A1"]);
    let names: Vec<CellAddr> = ["B1", "C1", "F1"].iter().map(|a| b.addr(a)).collect();
    assert_eq!(report.evaluated, names, "E1 is not touched");
    assert_eq!(b.get("F1"), n(50.0 + 2.0 + 101.0));
    assert!(report.cycles.is_empty());
}

#[test]
fn whole_columns_do_not_expand() {
    let mut b = Book::new();
    b.formula("C1", "=SUM(A:A)").formula("D2", "=SUM(1:1)");
    b.set("A5", 3.0).set("A900000", 4.0);
    b.recalc_all();
    assert_eq!(b.get("C1"), n(7.0));
    b.set("A1048576", 10.0);
    b.recalc(&["A1048576"]);
    assert_eq!(b.get("C1"), n(17.0));
    b.set("B1", 2.0);
    let report = b.recalc(&["B1"]);
    assert_eq!(report.evaluated, vec![b.addr("D2")]);
    assert_eq!(b.get("D2"), n(19.0));
    assert_eq!(b.graph.dependents(b.addr("A700000")), vec![b.addr("C1")]);
}

#[test]
fn cycles_are_reported() {
    let mut b = Book::new();
    b.formula("A1", "=B1+1")
        .formula("B1", "=A1+1")
        .formula("C1", "=C1")
        .formula("D1", "=A1+5");
    let report = b.recalc_all();
    let mut expected = vec![b.addr("A1"), b.addr("B1"), b.addr("C1")];
    expected.sort();
    assert_eq!(report.cycles, expected);
    assert_eq!(b.get("D1"), n(5.0), "cells on a cycle read as 0");

    // Breaking the cycle recomputes the former members.
    b.formula("B1", "=7");
    let report = b.recalc(&["B1"]);
    assert!(!report.cycles.contains(&b.addr("A1")));
    assert_eq!(b.get("A1"), n(8.0));
    assert_eq!(b.get("D1"), n(13.0));
}

#[test]
fn volatile_formulas_always_recompute() {
    let mut b = Book::new();
    b.set("A1", 1.0);
    b.formula("B1", "=TODAY()")
        .formula("C1", "=B1+1")
        .formula("D1", "=A1");
    b.recalc_all();
    b.set("Z9", 1.0);
    let report = b.recalc(&["Z9"]);
    assert_eq!(report.evaluated, vec![b.addr("B1"), b.addr("C1")]);
}

#[test]
fn removing_a_formula_removes_its_edges() {
    let mut g = DependencyGraph::new();
    let a1 = CellAddr::new(0, 0, 0);
    let b1 = CellAddr::new(0, 0, 1);
    g.set_formula(b1, parse("SUM(A1:A100)+A1").unwrap(), &|_| None);
    assert_eq!(g.dependents(a1), vec![b1]);
    g.remove_formula(b1);
    assert!(g.dependents(a1).is_empty());
    assert!(g.dependents(CellAddr::new(0, 50, 0)).is_empty());
}

#[test]
fn cross_sheet_dependencies() {
    let mut b = Book::with_sheets(&["Sheet1", "Data"]);
    b.set("Data!A1", 2.0);
    b.formula("A1", "=Data!A1*3");
    b.recalc_all();
    assert_eq!(b.get("A1"), n(6.0));
    b.set("Data!A1", 4.0);
    b.recalc(&["Data!A1"]);
    assert_eq!(b.get("A1"), n(12.0));
}

#[test]
fn long_chain_does_not_overflow() {
    const N: u32 = 100_000;
    let mut b = Book::new();
    b.set("A1", 1.0);
    for row in 1..N {
        let cell = CellAddr::new(0, row, 0);
        let expr = parse(&format!("A{}+1", row)).unwrap();
        b.graph.set_formula(cell, expr, &|_| None);
    }
    let options = b.options();
    let report = b.graph.recalculate_all(&mut b.store, &options);
    assert_eq!(report.evaluated.len(), (N - 1) as usize);
    assert_eq!(b.store.value(CellAddr::new(0, N - 1, 0)), n(f64::from(N)));

    b.set("A1", 11.0);
    let report = b.recalc(&["A1"]);
    assert_eq!(report.evaluated.len(), (N - 1) as usize);
    assert_eq!(
        b.store.value(CellAddr::new(0, N - 1, 0)),
        n(f64::from(N) + 10.0)
    );

    // A cycle through the whole chain is found without recursion too.
    b.graph.set_formula(
        CellAddr::new(0, 0, 0),
        parse(&format!("A{N}")).unwrap(),
        &|_| None,
    );
    let options = b.options();
    let report = b.graph.recalculate_all(&mut b.store, &options);
    assert_eq!(report.cycles.len(), N as usize);
    assert_eq!(
        b.store.value(CellAddr::new(0, N - 1, 0)),
        Value::Number(0.0)
    );
}
