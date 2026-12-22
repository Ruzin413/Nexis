//! Data validation. The allowed entries are those the real Excel calls
//! valid (`Range.Validation.Value`) for the same rules.

use ed_grid::{Book, Rect};
use ed_model::sheet::{Allowed, Bounds, CellRef, Relation, Validation};
use ed_model::sheet_ops::Axis;

fn at(row: u32, col: u32) -> CellRef {
    CellRef { row, col }
}

fn rule(kind: Allowed) -> Validation {
    Validation {
        kind,
        dropdown: true,
        checks: true,
        ..Validation::default()
    }
}

fn book() -> Book {
    let mut b = Book::new();
    for (row, text) in ["Yes", "no", "7", "'5"].iter().enumerate() {
        b.enter(0, at(row as u32, 3), text).unwrap();
    }
    b
}

fn set(b: &mut Book, cell: CellRef, v: Validation) {
    b.set_validation(0, Rect::cell(cell), Some(v)).unwrap();
}

#[test]
fn entries_are_allowed_as_in_excel() {
    let entries = [
        "Yes",
        "yes",
        "5",
        "'5",
        "5.5",
        "0",
        "-1",
        "10",
        "11",
        "'",
        "=TRUE()",
        "=1/0",
        "1/2/2024",
        "=\"\"",
        "abc",
        "नमस्ते",
        " Yes",
    ];
    let bounds = |op, a: &str, b: Option<&str>| Bounds {
        op,
        a: a.into(),
        b: b.map(Into::into),
    };
    use Relation::*;
    let cases: [(Allowed, &[&str]); 11] = [
        (
            Allowed::List("\"Yes, No, 5\"".into()),
            &["Yes", "5", "'5", " Yes"],
        ),
        (Allowed::List("$D$1:$D$4".into()), &["Yes", "yes", "'5"]),
        (
            Allowed::Whole(bounds(Between, "1", Some("10"))),
            &["5", "10"],
        ),
        (
            Allowed::Whole(bounds(GreaterOrEqual, "5", None)),
            &["5", "10", "11", "=TRUE()", "1/2/2024"],
        ),
        (
            Allowed::Decimal(bounds(NotBetween, "1", Some("10"))),
            &["0", "-1", "11", "=TRUE()", "1/2/2024"],
        ),
        (
            Allowed::Decimal(bounds(LessOrEqual, "5.5", None)),
            &["5", "5.5", "0", "-1"],
        ),
        (
            Allowed::Date(bounds(GreaterOrEqual, "45292", None)),
            &["=TRUE()", "1/2/2024"],
        ),
        (
            Allowed::TextLength(bounds(Between, "1", Some("3"))),
            &["Yes", "yes", "5", "'5", "5.5", "0", "-1", "10", "11", "abc"],
        ),
        (Allowed::TextLength(bounds(Equal, "6", None)), &["नमस्ते"]),
        (
            Allowed::Custom("ISTEXT(A1)".into()),
            &["Yes", "yes", "'5", "'", "=\"\"", "abc", "नमस्ते", " Yes"],
        ),
        (
            Allowed::Custom("A1*2>9".into()),
            &["5", "'5", "5.5", "10", "11", "1/2/2024"],
        ),
    ];
    for (kind, allowed) in cases {
        let mut b = book();
        set(&mut b, at(0, 0), rule(kind.clone()));
        let found: Vec<_> = entries
            .into_iter()
            .filter(|e| b.refused_by(0, at(0, 0), e).is_none())
            .collect();
        assert_eq!(found, allowed, "{kind:?}");
    }
}

#[test]
fn formulas_are_relative_to_the_first_cell() {
    let mut b = Book::new();
    b.enter(0, at(0, 1), "10").unwrap();
    b.enter(0, at(1, 1), "20").unwrap();
    // A1:A2 may not be more than the cell beside them.
    let v = rule(Allowed::Decimal(Bounds {
        op: Relation::LessOrEqual,
        a: "B1".into(),
        b: None,
    }));
    let r = Rect::spanning(at(0, 0), at(1, 0));
    b.set_validation(0, r, Some(v)).unwrap();
    assert!(b.refused_by(0, at(0, 0), "15").is_some());
    assert!(b.refused_by(0, at(1, 0), "15").is_none());
    assert!(b.refused_by(0, at(2, 0), "99").is_none());
    // Taking the rule from the first cell leaves the second one's as it was.
    b.set_validation(0, Rect::cell(at(0, 0)), None).unwrap();
    assert!(b.refused_by(0, at(0, 0), "15").is_none());
    assert!(b.refused_by(0, at(1, 0), "15").is_none());
    assert!(b.refused_by(0, at(1, 0), "21").is_some());
    assert!(b.undo());
    assert!(b.refused_by(0, at(0, 0), "15").is_some());
}

#[test]
fn lists_offer_what_is_typed_or_in_the_cells() {
    let mut b = book();
    set(&mut b, at(0, 0), rule(Allowed::List("\"हो, होइन\"".into())));
    let list = |b: &Book| b.list_at(0, at(0, 0)).unwrap();
    assert_eq!(list(&b), ["हो", "होइन"]);
    set(&mut b, at(0, 0), rule(Allowed::List("$D$1:$D$9".into())));
    assert_eq!(list(&b), ["Yes", "no", "7", "5"]);
    // A cell of the list that changes changes what is offered.
    b.enter(0, at(1, 3), "maybe").unwrap();
    assert_eq!(list(&b), ["Yes", "maybe", "7", "5"]);
    assert!(b.refused_by(0, at(0, 0), "MAYBE").is_none());
    assert!(b.refused_by(0, at(0, 0), "no").is_some());
}

#[test]
fn blank_entries_and_silent_rules() {
    let mut b = Book::new();
    let whole = Allowed::Whole(Bounds {
        op: Relation::Equal,
        a: "1".into(),
        b: None,
    });
    let mut v = rule(whole);
    v.allow_blank = true;
    set(&mut b, at(0, 0), v.clone());
    assert!(b.refused_by(0, at(0, 0), "").is_none());
    assert!(b.refused_by(0, at(0, 0), "2").is_some());
    v.checks = false;
    set(&mut b, at(0, 0), v);
    assert!(b.refused_by(0, at(0, 0), "2").is_none());
}

#[test]
fn deleting_the_first_cells_keeps_the_formulas() {
    let mut b = Book::new();
    for row in 0..5 {
        b.enter(0, at(row, 1), &format!("{}", 10 * (row + 1)))
            .unwrap();
    }
    let v = rule(Allowed::Decimal(Bounds {
        op: Relation::LessOrEqual,
        a: "B1".into(),
        b: None,
    }));
    let r = Rect::spanning(at(0, 0), at(4, 0));
    b.set_validation(0, r, Some(v)).unwrap();
    // Rows 1 and 2 go; A1 is what A3 was, beside 30.
    b.delete(0, Axis::Rows, 0, 2).unwrap();
    assert!(b.refused_by(0, at(0, 0), "30").is_none());
    assert!(b.refused_by(0, at(0, 0), "31").is_some());
    assert!(b.refused_by(0, at(2, 0), "50").is_none());
    assert!(b.undo());
    assert!(b.refused_by(0, at(0, 0), "11").is_some());
    assert!(b.refused_by(0, at(4, 0), "50").is_none());
}
