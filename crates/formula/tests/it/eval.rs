//! Operators, coercion, comparison and error propagation. Expected values
//! are Excel's documented or long-known behaviour.

use crate::common::*;
use ed_formula::{CellAddr, ErrorKind, Value, number_to_text, parse_number};

#[test]
fn arithmetic_and_errors() {
    assert_eq!(ev("=1/0"), err(ErrorKind::Div0));
    assert_eq!(ev("=\"abc\"+1"), err(ErrorKind::Value));
    assert_eq!(ev("=\"3\"+1"), n(4.0));
    assert_eq!(ev("=TRUE+1"), n(2.0));
    assert_eq!(ev("=\"TRUE\"+0"), err(ErrorKind::Value));
    assert_eq!(ev("=5%"), n(0.05));
    assert_eq!(ev("=#N/A+1"), err(ErrorKind::NA));
    // The left operand's error wins.
    assert_eq!(ev("=#N/A+#DIV/0!"), err(ErrorKind::NA));
    assert_eq!(ev("=0^0"), err(ErrorKind::Num));
    assert_eq!(ev("=(-8)^(1/3)"), n(-2.0));
    assert_eq!(ev("=(-4)^0.5"), err(ErrorKind::Num));
    assert_eq!(ev("=1E+308*10"), err(ErrorKind::Num));
    assert_eq!(ev("=UNKNOWNFN(1)"), err(ErrorKind::Name));
    assert_eq!(ev("=some_name"), err(ErrorKind::Name));
    assert_eq!(ev("=ROUND(1)"), err(ErrorKind::Value), "too few arguments");
}

#[test]
fn comparison_order_and_case() {
    assert_eq!(
        ev("=1<\"a\""),
        Value::Bool(true),
        "numbers sort before text"
    );
    assert_eq!(
        ev("=\"z\"<TRUE"),
        Value::Bool(true),
        "text sorts before booleans"
    );
    assert_eq!(ev("=99999<FALSE"), Value::Bool(true));
    assert_eq!(ev("=\"A\"=\"a\""), Value::Bool(true));
    assert_eq!(ev("=\"apple\"<\"Banana\""), Value::Bool(true));
    assert_eq!(ev("=\"1\"=1"), Value::Bool(false));
    assert_eq!(ev("=0.1+0.2=0.3"), Value::Bool(true));
    assert_eq!(ev("=#REF!=1"), err(ErrorKind::Ref));
}

#[test]
fn blank_cells() {
    let b = Book::new();
    assert_eq!(b.eval("=A1"), n(0.0), "a blank shown by a formula is 0");
    assert_eq!(b.eval("=A1=0"), Value::Bool(true));
    assert_eq!(b.eval("=A1=\"\""), Value::Bool(true));
    assert_eq!(b.eval("=A1=FALSE"), Value::Bool(true));
    assert_eq!(b.eval("=A1&\"x\""), t("x"));
    assert_eq!(b.eval("=A1+1"), n(1.0));
}

#[test]
fn concatenation_formats_numbers() {
    assert_eq!(ev("=1/3&\"\""), t("0.333333333333333"));
    assert_eq!(ev("=0.1+0.2&\"\""), t("0.3"));
    assert_eq!(ev("=-1.5&\"\""), t("-1.5"));
    assert_eq!(ev("=123456789&\"\""), t("123456789"));
    assert_eq!(ev("=TRUE&\"\""), t("TRUE"));
    assert_eq!(number_to_text(1e15), "1E+15");
    assert_eq!(number_to_text(123456789012345678.0), "1.23456789012346E+17");
    assert_eq!(number_to_text(0.5), "0.5");
}

#[test]
fn text_to_number() {
    assert_eq!(parse_number("$1,000", false), Some(1000.0));
    assert_eq!(parse_number(" 12.5 ", false), Some(12.5));
    assert_eq!(parse_number("50%", false), Some(0.5));
    assert_eq!(parse_number("(3)", false), Some(-3.0));
    assert_eq!(parse_number("1e3", false), Some(1000.0));
    assert_eq!(parse_number("1,00", false), None);
    assert_eq!(parse_number("abc", false), None);
    assert_eq!(parse_number("inf", false), None);
    assert_eq!(parse_number("12:00", false), Some(0.5));
    assert_eq!(parse_number("6:00 PM", false), Some(0.75));
    assert_eq!(parse_number("1/1/2008", false), Some(39448.0));
    assert_eq!(parse_number("2008-01-01", false), Some(39448.0));
    assert_eq!(parse_number("15-Apr-2011", false), Some(40648.0));
    assert_eq!(parse_number("1/1/2008 12:00", false), Some(39448.5));
}

#[test]
fn text_inside_a_range_differs_from_typed_text() {
    let mut b = Book::new();
    b.set("A5", "5").set("A6", true);
    // Microsoft's SUM examples.
    assert_eq!(b.eval("=SUM(3, 2)"), n(5.0));
    assert_eq!(b.eval("=SUM(\"5\", 15, TRUE)"), n(21.0));
    assert_eq!(b.eval("=SUM(A5,A6,2)"), n(2.0));
    assert_eq!(b.eval("=SUM(\"x\")"), err(ErrorKind::Value));
}

#[test]
fn implicit_intersection() {
    let mut b = Book::new();
    b.column("A1", &[n(10.0), n(20.0), n(30.0)]);
    let at = |row| CellAddr::new(0, row, 3);
    assert_eq!(b.eval_at("=A1:A3", at(1)), n(20.0));
    assert_eq!(b.eval_at("=A1:A3*2", at(2)), n(60.0));
    assert_eq!(b.eval_at("=A1:A3", at(5)), err(ErrorKind::Value));
    assert_eq!(b.eval_at("=SUM(A1:A3)", at(5)), n(60.0));
}

#[test]
fn a_space_gives_the_cells_in_common() {
    let mut b = Book::with_sheets(&["Sheet1", "My Sheet"]);
    b.column("B1", &[n(1.0), n(2.0), n(3.0), n(4.0)]);
    b.set("C3", 30.0);
    assert_eq!(b.eval("=B1:B4 A3:C3"), n(3.0));
    assert_eq!(b.eval("=SUM(B2:C9 A3:C4)*2"), n(74.0));
    assert_eq!(b.eval("=SUM(B:B  A2:C3 B3:D9)"), n(3.0));
    assert_eq!(b.eval("=-B1:B4 B2^2"), n(4.0));
    assert_eq!(b.eval("=B1:B4 C3"), err(ErrorKind::Null));
    assert_eq!(b.eval("=B1:B4 'My Sheet'!B1"), err(ErrorKind::Null));
    assert_eq!(b.eval("=B1 nothing"), err(ErrorKind::Name));
}

#[test]
fn sheet_references() {
    let mut b = Book::with_sheets(&["Sheet1", "My Sheet"]);
    b.set("'My Sheet'!B2", 7.0);
    assert_eq!(b.eval("='my sheet'!B2*2"), n(14.0));
    assert_eq!(b.eval("=SUM('My Sheet'!A1:C3)"), n(7.0));
    assert_eq!(b.eval("=Missing!A1"), err(ErrorKind::Ref));
    assert_eq!(b.eval("=Sheet1!#REF!"), err(ErrorKind::Ref));
}

#[test]
fn range_operator() {
    let mut b = Book::new();
    b.column("B1", &[n(1.0), n(2.0), n(3.0), n(4.0)]);
    assert_eq!(b.eval("=SUM(B1:INDEX(B:B,3))"), n(6.0));
}
