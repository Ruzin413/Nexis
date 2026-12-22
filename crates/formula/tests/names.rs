//! Defined names, and which formulas are recalculated through them.

mod common;

use std::collections::HashMap;

use common::{NOW, err, n};
use ed_formula::{
    CellAddr, CellSource, CellStore, DependencyGraph, ErrorKind, Expr, RecalcOptions, Value,
    is_array_formula, is_array_formula_with_names, parse, to_file_formula, without_file_prefixes,
};

#[derive(Default)]
struct Names {
    cells: HashMap<CellAddr, Value>,
    names: Vec<(Option<u32>, String, Expr)>,
}

impl Names {
    fn define(&mut self, sheet: Option<u32>, name: &str, text: &str) {
        self.names.retain(|(s, n, _)| *s != sheet || n != name);
        self.names
            .push((sheet, name.to_string(), parse(text).unwrap()));
    }
}

impl CellSource for Names {
    fn value(&self, addr: CellAddr) -> Value {
        self.cells.get(&addr).cloned().unwrap_or_default()
    }

    fn sheet_index(&self, name: &str) -> Option<u32> {
        ["sheet1", "my sheet"]
            .iter()
            .position(|s| *s == name.to_lowercase())
            .map(|i| i as u32)
    }

    fn defined_name(&self, sheet: Option<u32>, name: &str) -> Option<&Expr> {
        self.names
            .iter()
            .find(|(s, n, _)| *s == sheet && n.to_lowercase() == name.to_lowercase())
            .map(|(_, _, e)| e)
    }
}

impl CellStore for Names {
    fn set_value(&mut self, addr: CellAddr, value: Value) {
        self.cells.insert(addr, value);
    }
}

const OPTIONS: RecalcOptions = RecalcOptions {
    now: NOW,
    date1904: false,
};

fn at(sheet: u32, row: u32, col: u32) -> CellAddr {
    CellAddr::new(sheet, row, col)
}

/// The value of a formula in Sheet1!Z1000.
fn eval(s: &mut Names, text: &str) -> Value {
    let mut g = DependencyGraph::new();
    let cell = at(0, 999, 25);
    g.set_formula_with_names(cell, parse(text).unwrap(), s);
    g.recalculate_all(s, &OPTIONS);
    s.cells.remove(&cell).unwrap()
}

/// The same names gave these values in real Excel.
fn book() -> Names {
    let mut s = Names::default();
    for (row, x) in [3.0, 1.0, 2.0, 5.0, 4.0].into_iter().enumerate() {
        s.cells.insert(at(0, row as u32, 0), n(x));
    }
    s.define(None, "Rate", "=0.2");
    s.define(None, "Nums", "=Sheet1!$A$1:$A$5");
    s.define(None, "Deep", "=SUM(Nums)*Rate");
    s.define(None, "Arr", "={1,2;3,4}");
    s.define(None, "नाम", "=42");
    s
}

#[test]
fn values_match_excel() {
    let mut s = book();
    assert_eq!(eval(&mut s, "=Rate"), n(0.2));
    assert_eq!(eval(&mut s, "=rate*10"), n(2.0));
    assert_eq!(eval(&mut s, "=SUM(Nums)"), n(15.0));
    assert_eq!(eval(&mut s, "=SUM(Nums*2)"), n(30.0));
    assert_eq!(eval(&mut s, "=Sheet1!Rate"), n(0.2));
    assert_eq!(eval(&mut s, "=Nope"), err(ErrorKind::Name));
    assert_eq!(eval(&mut s, "=Deep"), n(3.0));
    assert_eq!(eval(&mut s, "=INDEX(Arr,2,1)"), n(3.0));
    assert_eq!(eval(&mut s, "=नाम"), n(42.0));
    assert_eq!(eval(&mut s, "=LET(Rate,5,Rate)"), n(5.0));
}

#[test]
fn a_sheet_has_its_own_names() {
    let mut s = book();
    s.define(Some(1), "Rate", "=0.5");
    assert_eq!(eval(&mut s, "=Rate"), n(0.2));
    assert_eq!(eval(&mut s, "='My Sheet'!Rate"), n(0.5));
    let mut g = DependencyGraph::new();
    g.set_formula_with_names(at(1, 0, 0), parse("=Rate").unwrap(), &s);
    g.recalculate_all(&mut s, &OPTIONS);
    assert_eq!(s.value(at(1, 0, 0)), n(0.5));
}

#[test]
fn names_can_be_functions() {
    let mut s = book();
    s.define(None, "Dbl", "=LAMBDA(x,x*2)");
    s.define(None, "Fac", "=LAMBDA(n,IF(n<2,1,n*Fac(n-1)))");
    s.define(None, "Endless", "=LAMBDA(n,Endless(n+1))");
    s.define(None, "Circle1", "=Circle2+1");
    s.define(None, "Circle2", "=Circle1+1");
    assert_eq!(eval(&mut s, "=Dbl(4)"), n(8.0));
    assert_eq!(eval(&mut s, "=SUM(MAP(Nums,Dbl))"), n(30.0));
    assert_eq!(eval(&mut s, "=Fac(10)"), n(3_628_800.0));
    // Microsoft: too many recursive calls give #NUM!.
    assert_eq!(eval(&mut s, "=Endless(1)"), err(ErrorKind::Num));
    assert_eq!(eval(&mut s, "=Circle1"), err(ErrorKind::Num));
    // Microsoft: a function that is not called gives #CALC!.
    assert_eq!(eval(&mut s, "=Dbl"), err(ErrorKind::Calc));
}

#[test]
fn cells_behind_a_name_are_dependencies() {
    let mut s = book();
    let mut g = DependencyGraph::new();
    let (total, next, other) = (at(0, 0, 3), at(0, 1, 3), at(0, 2, 3));
    // Relative to A1: the cell to the left.
    s.define(None, "Before", "=XFD1");
    g.set_formula_with_names(total, parse("=Deep").unwrap(), &s);
    g.set_formula_with_names(other, parse("=C3+1").unwrap(), &s);
    g.set_formula_with_names(next, parse("=Before+1").unwrap(), &s);
    g.recalculate_all(&mut s, &OPTIONS);

    s.set_value(at(0, 4, 0), n(14.0));
    let report = g.recalculate(&mut s, &[at(0, 4, 0)], &OPTIONS);
    assert_eq!(report.evaluated, [total]);
    assert_eq!(s.value(total), n(5.0));

    s.set_value(at(0, 1, 2), n(8.0));
    let report = g.recalculate(&mut s, &[at(0, 1, 2)], &OPTIONS);
    assert_eq!(report.evaluated, [next]);
    assert_eq!(s.value(next), n(9.0));

    s.define(None, "Rate", "=Sheet1!$H$1");
    s.set_value(at(0, 0, 7), n(2.0));
    let changed = g.names_changed(&s);
    assert_eq!(changed, [total, next]);
    g.recalculate(&mut s, &changed, &OPTIONS);
    assert_eq!(s.value(total), n(50.0));
    s.set_value(at(0, 0, 7), n(3.0));
    g.recalculate(&mut s, &[at(0, 0, 7)], &OPTIONS);
    assert_eq!(s.value(total), n(75.0));
}

/// Each formula was typed into Microsoft Excel 16 and saved: the file has
/// this text.
#[test]
fn formulas_in_files_are_spelled_as_excel_does() {
    let mut s = book();
    s.define(None, "TextName", "=\"x\"");
    s.define(None, "NumName", "=5");
    s.define(None, "RangeName", "=Sheet1!$A$1:$A$3");
    let mut wrong = Vec::new();
    for line in include_str!("excel/file_text.tsv").lines() {
        let mut parts = line.split('\t');
        let (typed, kind, want) = (
            parts.next().unwrap(),
            parts.next().unwrap(),
            parts.next().unwrap(),
        );
        let expr = parse(typed).unwrap();
        let saved = to_file_formula(&expr, at(0, 9, 9), &s);
        assert_eq!(saved.text, want, "{line}");
        wrong.extend((saved.array != (kind == "array")).then_some(line));
        // Saving what was read changes nothing.
        let mut read = parse(&saved.text).unwrap();
        assert_eq!(to_file_formula(&read, at(0, 9, 9), &s).text, want);
        without_file_prefixes(&mut read);
        assert!(!read.to_formula().to_lowercase().contains("_xl"), "{line}");
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    // Microsoft's file format documentation; this Excel does not have them.
    for (typed, want) in [
        (
            "=MAP(A1:A3,LAMBDA(a,a*2))",
            "_xlfn.MAP(A1:A3,_xlfn.LAMBDA(_xlpm.a,_xlpm.a*2))",
        ),
        ("=VSTACK(A1:A3,B1)", "_xlfn.VSTACK(A1:A3,B1)"),
    ] {
        let expr = parse(typed).unwrap();
        assert_eq!(to_file_formula(&expr, at(0, 9, 9), &s).text, want);
    }
}

/// Each formula was typed into Microsoft Excel 16 and saved; the file says
/// which became array formulas.
#[test]
fn array_formulas_are_those_excel_saves_as_such() {
    let mut s = book();
    s.define(None, "TextName", "=\"x\"");
    s.define(None, "NumName", "=5");
    s.define(None, "RangeName", "=Sheet1!$A$1:$A$3");
    for line in include_str!("excel/saved.tsv").lines() {
        let (text, saved) = line.split_once('\t').unwrap();
        let expr = parse(text).unwrap();
        let got = is_array_formula_with_names(&expr, at(0, 9, 9), &s);
        assert_eq!(got, saved == "array", "{line}");
        // Without the definitions, names count as ranges.
        let named = ["=TextName", "=NumName", "=NumName*2"].contains(&text);
        assert_eq!(is_array_formula(&expr), got || named, "{line}");
    }
}
