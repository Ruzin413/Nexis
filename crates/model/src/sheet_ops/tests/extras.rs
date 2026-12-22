//! Links, sparklines and protection follow the cells.

use super::*;
use crate::sheet::{BookProtection, CellLink, EditRange, Spark, SparkGroup, SparkKind};

pub(super) fn link(range: CellRange, target: &str) -> CellLink {
    CellLink {
        range,
        target: target.into(),
        tip: String::new(),
    }
}

pub(super) fn sparks(list: &[(CellRef, &str)]) -> SparkGroup {
    let spark = |(at, source): &(CellRef, &str)| Spark {
        at: *at,
        source: (*source).into(),
    };
    SparkGroup::new(SparkKind::Line, list.iter().map(spark).collect())
}

#[test]
fn links_and_sparklines_move_with_the_cells() {
    let mut wb = workbook();
    let s = &mut wb.sheets[0];
    s.links = vec![
        link(range(1, 0, 1, 0), "#Sheet1!A9"),
        link(range(4, 0, 5, 0), "https://example.com"),
        link(range(8, 0, 8, 0), "https://example.com/#A9"),
    ];
    s.sparks = vec![
        sparks(&[(at(4, 6), "Sheet1!A5"), (at(7, 6), "Sheet1!A8")]),
        sparks(&[(at(5, 6), "Sheet1!A6")]),
    ];
    s.protection.edit_ranges = vec![EditRange {
        name: "Notes".into(),
        ranges: vec![range(3, 0, 9, 0)],
        password: None,
    }];
    let start = wb.clone();
    let mut h = History::new();
    let delete = SheetOp::delete(0, Axis::Rows, 4, 2).rewriting(shift_refs);
    h.apply(&mut wb, "delete", &delete).unwrap();
    let s = &wb.sheets[0];
    assert_eq!(
        s.links,
        [
            link(range(1, 0, 1, 0), "#Sheet1!A7"),
            link(range(6, 0, 6, 0), "https://example.com/#A9"),
        ]
    );
    assert_eq!(s.sparks, [sparks(&[(at(5, 6), "Sheet1!A6")])]);
    assert_eq!(s.protection.edit_ranges[0].ranges, [range(3, 0, 7, 0)]);
    assert!(h.undo(&mut wb).unwrap());
    assert_eq!(wb, start);
}

#[test]
fn sorting_takes_the_links_of_single_cells_along() {
    let mut wb = workbook();
    let whole = link(range(0, 0, 2, 0), "https://example.com/all");
    let one = link(range(0, 1, 0, 1), "https://example.com/one");
    wb.sheets[0].links = vec![whole.clone(), one];
    let start = wb.clone();
    let order = SheetOp::Reorder {
        sheet: 0,
        range: range(0, 0, 2, 1),
        from: vec![2, 0, 1],
        formulas: Vec::new(),
    };
    let back = wb.apply(&order).unwrap();
    let moved = link(range(1, 1, 1, 1), "https://example.com/one");
    assert_eq!(wb.sheets[0].links, [whole, moved]);
    wb.apply(&back).unwrap();
    assert_eq!(wb, start);
}

#[test]
fn what_no_file_can_hold_is_refused() {
    let mut wb = workbook();
    let mut refused = |part| {
        let r = wb.apply(&SheetOp::SetPart { sheet: 0, part });
        assert!(matches!(r, Err(SheetError::BadPart(_))), "{r:?}");
    };
    refused(SheetPart::Links(vec![link(range(0, 0, 0, 0), "")]));
    let twice = sparks(&[(at(0, 0), "A1"), (at(0, 0), "A2")]);
    refused(SheetPart::Sparks(vec![twice]));
    refused(SheetPart::Sparks(vec![sparks(&[])]));
}

#[test]
fn protecting_the_workbook_is_undone() {
    let mut wb = workbook();
    let on = BookProtection {
        structure: true,
        ..BookProtection::default()
    };
    let back = wb
        .apply(&SheetOp::SetBookProtection(Box::new(on.clone())))
        .unwrap();
    assert_eq!(wb.protection, on);
    wb.apply(&back).unwrap();
    assert_eq!(wb.protection, BookProtection::default());
}
