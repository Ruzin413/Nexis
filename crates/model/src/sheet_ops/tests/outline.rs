use super::*;
use crate::sheet::{LineGroup, Outline};

fn change(wb: &mut Workbook, c: OutlineChange) {
    let ops = change_outline(&wb.sheets[0], 0, Axis::Rows, c).unwrap();
    for op in &ops {
        wb.apply(op).unwrap();
    }
}

fn group(first: u32, last: u32) -> OutlineChange {
    OutlineChange::Group { first, last }
}

/// Rows 0 to 19 in two groups of two groups, as Subtotal makes them: 3 and 6
/// are totals of 0-2 and 4-5, 7 is the total of both; the same from 8 on.
fn totals() -> Workbook {
    let mut wb = Workbook {
        sheets: vec![sheet("Sheet1", vec![(at(0, 0), num(1.0))])],
        ..Workbook::default()
    };
    for (a, b) in [(0, 2), (4, 5), (8, 9), (11, 13), (0, 6), (8, 14)] {
        change(&mut wb, group(a, b));
    }
    wb
}

fn shown(wb: &Workbook) -> Vec<u32> {
    let s = &wb.sheets[0];
    (0..=15).filter(|r| !s.hidden_rows.contains(*r)).collect()
}

fn marks(wb: &Workbook) -> Vec<u32> {
    let folded = &wb.sheets[0].outline.rows.folded;
    (0..=15).filter(|r| folded.contains(*r)).collect()
}

fn found(wb: &Workbook, line: u32, level: u8) -> LineGroup {
    wb.sheets[0].outline.rows.group_at(line, level).unwrap()
}

#[test]
fn lines_are_in_groups_inside_groups() {
    let wb = totals();
    let rows = &wb.sheets[0].outline.rows;
    let levels: Vec<u8> = (0..16).map(|r| rows.level(r)).collect();
    assert_eq!(levels, [2, 2, 2, 1, 2, 2, 1, 0, 2, 2, 1, 2, 2, 2, 1, 0]);
    let all: Vec<Vec<(u32, u32)>> = rows
        .groups()
        .iter()
        .map(|l| l.iter().map(|g| (g.first, g.last)).collect())
        .collect();
    assert_eq!(
        all,
        [
            vec![(0, 6), (8, 14)],
            vec![(0, 2), (4, 5), (8, 9), (11, 13)]
        ]
    );
    for g in rows.groups().into_iter().flatten() {
        for line in g.first..=g.last {
            assert_eq!(rows.group_at(line, g.level), Some(g));
        }
    }
    assert_eq!(rows.group_at(3, 2), None);
    assert_eq!(rows.group_at(7, 1), None);
}

#[test]
fn a_folded_group_remembers_the_folded_ones_inside() {
    let mut wb = totals();
    let (inner, outer) = (found(&wb, 1, 2), found(&wb, 1, 1));
    change(&mut wb, OutlineChange::Fold(inner, true));
    assert_eq!(shown(&wb)[..3], [3, 4, 5]);
    assert_eq!(marks(&wb), [3]);
    change(&mut wb, OutlineChange::Fold(outer, true));
    assert_eq!(shown(&wb)[..2], [7, 8]);
    assert_eq!(marks(&wb), [3, 7]);
    change(&mut wb, OutlineChange::Fold(outer, false));
    assert_eq!(shown(&wb)[..3], [3, 4, 5]);
    change(&mut wb, OutlineChange::Fold(inner, false));
    assert_eq!(shown(&wb).len(), 16);
    assert!(marks(&wb).is_empty());
}

#[test]
fn numbers_show_the_totals_of_a_level() {
    let mut wb = totals();
    change(&mut wb, OutlineChange::Level(1));
    assert_eq!(shown(&wb), [7, 15]);
    assert_eq!(marks(&wb), [3, 6, 7, 10, 14, 15]);
    change(&mut wb, OutlineChange::Level(2));
    assert_eq!(shown(&wb), [3, 6, 7, 10, 14, 15]);
    assert_eq!(marks(&wb), [3, 6, 10, 14]);
    change(&mut wb, OutlineChange::Level(3));
    assert_eq!(shown(&wb).len(), 16);
}

#[test]
fn lines_leave_their_groups_and_show_again() {
    let mut wb = totals();
    let leave = OutlineChange::Ungroup { first: 0, last: 2 };
    let mut inner = totals();
    change(&mut inner, OutlineChange::Level(2));
    change(&mut inner, leave);
    assert_eq!(shown(&inner)[..5], [0, 1, 2, 3, 6]);
    change(&mut wb, OutlineChange::Level(1));
    change(&mut wb, leave);
    let rows = &wb.sheets[0].outline.rows;
    assert_eq!((rows.level(0), rows.level(4)), (1, 2));
    // The group around them is folded still.
    assert_eq!(shown(&wb), [7, 15]);
    change(&mut wb, OutlineChange::Clear);
    assert_eq!(wb.sheets[0].outline, Outline::default());
    assert_eq!(shown(&wb).len(), 16);
    let none = OutlineChange::Ungroup { first: 0, last: 9 };
    assert!(change_outline(&wb.sheets[0], 0, Axis::Rows, none).is_err());
    for _ in 0..7 {
        change(&mut wb, group(2, 3));
    }
    assert!(change_outline(&wb.sheets[0], 0, Axis::Rows, group(0, 9)).is_err());
}

#[test]
fn groups_grow_and_shrink_with_their_lines() {
    let mut wb = totals();
    let before = wb.clone();
    let inner = found(&wb, 4, 2);
    change(&mut wb, OutlineChange::Fold(inner, true));
    let folded = wb.clone();
    let undo = wb.apply(&SheetOp::insert(0, Axis::Rows, 5, 2)).unwrap();
    assert_eq!(found(&wb, 4, 2).last, 7);
    assert_eq!(marks(&wb), [8]);
    wb.apply(&undo).unwrap();
    assert_eq!(wb, folded);
    wb.apply(&SheetOp::delete(0, Axis::Rows, 0, 3)).unwrap();
    assert_eq!(
        found(&wb, 1, 2),
        LineGroup {
            level: 2,
            first: 1,
            last: 2
        }
    );
    // Not between two groups.
    let mut wb = before;
    wb.apply(&SheetOp::insert(0, Axis::Rows, 7, 1)).unwrap();
    assert_eq!(wb.sheets[0].outline.rows.level(7), 0);
}
