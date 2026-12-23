use proptest::prelude::*;

use super::*;
use crate::history::History;
use crate::sheet::{
    Allowed, CellValue, ChartPart, Comment, Compare, Condition, Criteria, Filter, Frozen, Lines,
    Look, Rule, RuleKind, Runs, SheetDrawing, Validation,
};

fn at(row: u32, col: u32) -> CellRef {
    CellRef { row, col }
}

fn num(n: f64) -> Cell {
    Cell {
        value: CellValue::Number(n),
        ..Cell::default()
    }
}

fn formula(text: &str) -> Cell {
    Cell {
        formula: Some(text.to_owned()),
        ..Cell::default()
    }
}

fn sheet(name: &str, cells: Vec<(CellRef, Cell)>) -> Sheet {
    Sheet {
        name: name.to_owned(),
        cells: cells.into_iter().collect(),
        ..Sheet::default()
    }
}

fn workbook() -> Workbook {
    let mut first = sheet(
        "Sheet1",
        vec![
            (at(0, 0), num(1.0)),
            (
                at(1, 0),
                Cell {
                    value: CellValue::Text("नमस्ते".into()),
                    ..Cell::default()
                },
            ),
            (at(4, 0), formula("A1")),
            (at(2, 1), formula("Data!A2")),
            (
                at(6, 2),
                Cell {
                    value: CellValue::Bool(true),
                    style: StyleId(1),
                    ..Cell::default()
                },
            ),
        ],
    );
    first.col_widths.insert(1, 20.0);
    first.col_widths.insert(3, 4.5);
    let data = sheet(
        "Data",
        vec![(at(1, 0), num(5.0)), (at(0, 2), formula("Sheet1!A5"))],
    );
    Workbook {
        sheets: vec![first, data],
        styles: vec![
            Style::default(),
            Style {
                bold: true,
                ..Style::default()
            },
        ],
        date1904: false,
        names: vec![
            defined("Rate", None, "Data!A2"),
            defined("Local", Some(1), "Data!A5"),
        ],
        ..Workbook::default()
    }
}

fn defined(name: &str, sheet: Option<usize>, formula: &str) -> DefinedName {
    DefinedName {
        name: name.into(),
        sheet,
        formula: formula.into(),
        hidden: false,
    }
}

fn rule(ranges: &[CellRange], formula: &str) -> Rule {
    Rule {
        ranges: ranges.to_vec(),
        kind: RuleKind::Formula(formula.into()),
        look: Look::default(),
        stop: false,
    }
}

fn validation(ranges: &[CellRange], formula: &str) -> Validation {
    Validation {
        ranges: ranges.to_vec(),
        kind: Allowed::List(formula.into()),
        ..Validation::default()
    }
}

fn note(text: &str) -> Comment {
    Comment {
        author: "Asha".into(),
        text: text.into(),
        ..Comment::default()
    }
}

fn chart(from: (u32, u32), to: (u32, u32), refs: &[&str]) -> SheetDrawing {
    let corner = |(row, col)| Corner {
        cell: at(row, col),
        dx: 100,
        dy: 200,
    };
    let anchor = Anchor::Cells {
        from: corner(from),
        to: corner(to),
        sized: true,
    };
    let part = ChartPart {
        xml: "<c/>".into(),
        refs: refs.iter().map(|r| r.to_string()).collect(),
    };
    SheetDrawing::new("Chart 1", anchor, DrawingKind::Chart(part))
}

/// Test rewriter for formulas that are one reference such as `A5` or
/// `Data!A5`, with a one-letter column.
fn shift_refs(text: &str, host: &str, change: &StructureChange<'_>) -> Option<String> {
    let (sheet, cell, prefix) = match text.split_once('!') {
        Some((s, c)) => (s, c, format!("{s}!")),
        None => (host, text, String::new()),
    };
    let row = cell.get(1..)?.parse::<u32>().ok()?.checked_sub(1)?;
    let col = cell.get(..1)?;
    let moved = |r: u32| Some(format!("{prefix}{col}{}", r + 1));
    match *change {
        StructureChange::SheetRenamed { old, new } if !prefix.is_empty() && sheet == old => {
            Some(format!("{new}!{cell}"))
        }
        StructureChange::SheetRemoved { name } if sheet == name => Some("#REF!".into()),
        StructureChange::Inserted {
            sheet: s,
            axis: Axis::Rows,
            at,
            count,
        } if s == sheet && row >= at => moved(row + count),
        StructureChange::Deleted {
            sheet: s,
            axis: Axis::Rows,
            at,
            count,
        } if s == sheet && row >= at => {
            if row < at + count {
                Some("#REF!".into())
            } else {
                moved(row - count)
            }
        }
        _ => None,
    }
}

fn formula_at(wb: &Workbook, s: usize, p: CellRef) -> Option<&str> {
    wb.sheets[s].cells.get(&p)?.formula.as_deref()
}

#[test]
fn set_and_clear_cell_undo() {
    let mut wb = workbook();
    let mut h = History::new();
    h.apply(&mut wb, "set", &SheetOp::set_cell(0, at(0, 0), num(2.0)))
        .unwrap();
    h.apply(&mut wb, "clear", &SheetOp::clear_cell(0, at(1, 0)))
        .unwrap();
    h.apply(&mut wb, "new", &SheetOp::set_cell(1, at(9, 9), num(3.0)))
        .unwrap();
    assert_eq!(wb.sheets[0].cells[&at(0, 0)], num(2.0));
    assert!(!wb.sheets[0].cells.contains_key(&at(1, 0)));
    while h.undo(&mut wb).unwrap() {}
    assert_eq!(wb, workbook());
}

#[test]
fn set_style_on_empty_cell_creates_it_and_undo_removes_it() {
    let mut wb = workbook();
    let inverse = wb
        .apply(&SheetOp::SetStyle {
            sheet: 0,
            at: at(3, 3),
            style: StyleId(1),
        })
        .unwrap();
    assert_eq!(
        wb.sheets[0].cells[&at(3, 3)],
        Cell {
            style: StyleId(1),
            ..Cell::default()
        }
    );
    wb.apply(&inverse).unwrap();
    assert_eq!(wb, workbook());
    assert_eq!(
        wb.apply(&SheetOp::SetStyle {
            sheet: 0,
            at: at(0, 0),
            style: StyleId(2)
        })
        .unwrap_err(),
        SheetError::NoStyle(2)
    );
}

#[test]
fn styles_add_and_remove() {
    let mut wb = workbook();
    assert_eq!(
        wb.apply(&SheetOp::RemoveLastStyle).unwrap_err(),
        SheetError::StyleInUse(1)
    );
    let inverse = wb
        .apply(&SheetOp::AddStyle(Style {
            italic: true,
            ..Style::default()
        }))
        .unwrap();
    assert_eq!(wb.styles.len(), 3);
    wb.apply(&inverse).unwrap();
    assert_eq!(wb, workbook());
}

#[test]
fn excel_cell_limits() {
    let mut wb = workbook();
    assert!(
        wb.apply(&SheetOp::set_cell(0, at(1_048_575, 16_383), num(1.0)))
            .is_ok()
    );
    assert_eq!(
        wb.apply(&SheetOp::set_cell(0, at(1_048_576, 0), num(1.0)))
            .unwrap_err(),
        SheetError::CellOutOfRange(at(1_048_576, 0))
    );
    assert_eq!(
        wb.apply(&SheetOp::set_cell(0, at(0, 16_384), num(1.0)))
            .unwrap_err(),
        SheetError::CellOutOfRange(at(0, 16_384))
    );
    assert_eq!(
        wb.apply(&SheetOp::SetColWidth {
            sheet: 0,
            col: 16_384,
            width: Some(5.0)
        })
        .unwrap_err(),
        SheetError::ColumnOutOfRange(16_384)
    );
    assert_eq!(
        wb.apply(&SheetOp::SetColWidth {
            sheet: 0,
            col: 0,
            width: Some(255.5)
        })
        .unwrap_err(),
        SheetError::BadWidth(255.5)
    );
    assert_eq!(
        wb.apply(&SheetOp::set_cell(2, at(0, 0), num(1.0)))
            .unwrap_err(),
        SheetError::NoSheet(2)
    );
}

#[test]
fn insert_may_not_push_cells_off_the_sheet() {
    let mut wb = workbook();
    wb.apply(&SheetOp::set_cell(0, at(1_048_575, 0), num(1.0)))
        .unwrap();
    let before = wb.clone();
    assert_eq!(
        wb.apply(&SheetOp::insert(0, Axis::Rows, 3, 1)).unwrap_err(),
        SheetError::PushedOff
    );
    assert_eq!(wb, before);
    // Other sheets are not affected.
    assert!(wb.apply(&SheetOp::insert(1, Axis::Rows, 3, 1)).is_ok());

    let mut wb = workbook();
    wb.apply(&SheetOp::SetColWidth {
        sheet: 0,
        col: 16_382,
        width: Some(3.0),
    })
    .unwrap();
    assert!(wb.apply(&SheetOp::insert(0, Axis::Cols, 0, 1)).is_ok());
    assert_eq!(
        wb.apply(&SheetOp::insert(0, Axis::Cols, 0, 1)).unwrap_err(),
        SheetError::PushedOff
    );

    let mut wb = workbook();
    let err = SheetError::RangeOutOfRange {
        axis: Axis::Rows,
        at: 1_048_570,
        count: 7,
    };
    assert_eq!(
        wb.apply(&SheetOp::insert(0, Axis::Rows, 1_048_570, 7))
            .unwrap_err(),
        err
    );
    let err = SheetError::RangeOutOfRange {
        axis: Axis::Cols,
        at: 0,
        count: 0,
    };
    assert_eq!(
        wb.apply(&SheetOp::delete(0, Axis::Cols, 0, 0)).unwrap_err(),
        err
    );
    assert!(
        wb.apply(&SheetOp::delete(0, Axis::Rows, 0, 1_048_576))
            .is_ok()
    );
    assert!(wb.sheets[0].cells.is_empty());
}

#[test]
fn delete_rows_moves_cells_and_undo_restores_them() {
    let mut wb = workbook();
    let inverse = wb.apply(&SheetOp::delete(0, Axis::Rows, 1, 2)).unwrap();
    let cells: Vec<_> = wb.sheets[0].cells.keys().copied().collect();
    // A1 stays, A2 and B3 go, A5 moves to A3, C7 to C5.
    assert_eq!(cells, vec![at(0, 0), at(2, 0), at(4, 2)]);
    assert_eq!(wb.sheets[0].col_widths, workbook().sheets[0].col_widths);
    wb.apply(&inverse).unwrap();
    assert_eq!(wb, workbook());
}

#[test]
fn delete_cols_moves_widths_and_undo_restores_them() {
    let mut wb = workbook();
    let inverse = wb.apply(&SheetOp::delete(0, Axis::Cols, 1, 1)).unwrap();
    let cells: Vec<_> = wb.sheets[0].cells.keys().copied().collect();
    assert_eq!(cells, vec![at(0, 0), at(1, 0), at(4, 0), at(6, 1)]);
    assert_eq!(wb.sheets[0].col_widths, [(2, 4.5)].into_iter().collect());
    wb.apply(&inverse).unwrap();
    assert_eq!(wb, workbook());

    let inverse = wb.apply(&SheetOp::insert(0, Axis::Cols, 0, 2)).unwrap();
    assert_eq!(
        wb.sheets[0].col_widths,
        [(3, 20.0), (5, 4.5)].into_iter().collect()
    );
    assert_eq!(wb.sheets[0].cells[&at(6, 4)].value, CellValue::Bool(true));
    wb.apply(&inverse).unwrap();
    assert_eq!(wb, workbook());
}

#[test]
fn insert_with_content() {
    let mut wb = workbook();
    let op = SheetOp::Insert {
        sheet: 0,
        axis: Axis::Cols,
        at: 1,
        count: 1,
        cells: vec![(at(0, 1), num(7.0))],
        widths: vec![(1, 9.0)],
        styles: vec![],
        parts: vec![],
        formulas: Formulas::default(),
    };
    let inverse = wb.apply(&op).unwrap();
    assert_eq!(wb.sheets[0].cells[&at(0, 1)], num(7.0));
    assert_eq!(
        wb.sheets[0].col_widths,
        [(1, 9.0), (2, 20.0), (4, 4.5)].into_iter().collect()
    );
    wb.apply(&inverse).unwrap();
    assert_eq!(wb, workbook());

    let outside = SheetOp::Insert {
        sheet: 0,
        axis: Axis::Rows,
        at: 1,
        count: 1,
        cells: vec![(at(2, 0), num(7.0))],
        widths: vec![],
        styles: vec![],
        parts: vec![],
        formulas: Formulas::default(),
    };
    assert_eq!(
        wb.apply(&outside).unwrap_err(),
        SheetError::ContentOutsideRange
    );
}

#[test]
fn formula_hook_on_row_delete_and_undo_restores_text() {
    let mut wb = workbook();
    let mut h = History::new();
    // Delete row 1 (zero-based 0): Sheet1!A1 is gone.
    h.apply(
        &mut wb,
        "delete",
        &SheetOp::delete(0, Axis::Rows, 0, 1).rewriting(shift_refs),
    )
    .unwrap();
    assert_eq!(formula_at(&wb, 0, at(3, 0)), Some("#REF!"));
    assert_eq!(formula_at(&wb, 0, at(1, 1)), Some("Data!A2"));
    assert_eq!(formula_at(&wb, 1, at(0, 2)), Some("Sheet1!A4"));
    h.undo(&mut wb).unwrap();
    assert_eq!(wb, workbook());
    h.redo(&mut wb).unwrap();
    assert_eq!(formula_at(&wb, 1, at(0, 2)), Some("Sheet1!A4"));
    assert_eq!(formula_at(&wb, 0, at(3, 0)), Some("#REF!"));
}

#[test]
fn formula_hook_on_insert_rename_and_remove() {
    let mut wb = workbook();
    let mut h = History::new();
    h.apply(
        &mut wb,
        "insert",
        &SheetOp::insert(0, Axis::Rows, 0, 2).rewriting(shift_refs),
    )
    .unwrap();
    assert_eq!(formula_at(&wb, 0, at(6, 0)), Some("A3"));
    assert_eq!(formula_at(&wb, 1, at(0, 2)), Some("Sheet1!A7"));

    h.apply(
        &mut wb,
        "rename",
        &SheetOp::rename_sheet(1, "आँकडा").rewriting(shift_refs),
    )
    .unwrap();
    assert_eq!(formula_at(&wb, 0, at(4, 1)), Some("आँकडा!A2"));

    h.apply(
        &mut wb,
        "remove",
        &SheetOp::remove_sheet(0).rewriting(shift_refs),
    )
    .unwrap();
    assert_eq!(wb.sheets.len(), 1);
    assert_eq!(formula_at(&wb, 0, at(0, 2)), Some("#REF!"));

    h.undo(&mut wb).unwrap();
    assert_eq!(formula_at(&wb, 1, at(0, 2)), Some("Sheet1!A7"));
    h.undo(&mut wb).unwrap();
    assert_eq!(formula_at(&wb, 0, at(4, 1)), Some("Data!A2"));
    h.undo(&mut wb).unwrap();
    assert_eq!(wb, workbook());
}

#[test]
fn formula_set_list_must_name_formula_cells() {
    let mut wb = workbook();
    let set = |sheet, p| {
        Formulas::Set(vec![FormulaText {
            sheet,
            at: p,
            text: "X".into(),
        }])
    };
    let op = SheetOp::Delete {
        sheet: 0,
        axis: Axis::Rows,
        at: 0,
        count: 1,
        styles: vec![],
        parts: vec![],
        formulas: set(0, at(0, 0)),
    };
    assert_eq!(
        wb.apply(&op).unwrap_err(),
        SheetError::NoFormula {
            sheet: 0,
            at: at(0, 0)
        }
    );
    // After deleting row 0, A5 sits at A4.
    let op = SheetOp::Delete {
        sheet: 0,
        axis: Axis::Rows,
        at: 0,
        count: 1,
        styles: vec![],
        parts: vec![],
        formulas: set(0, at(3, 0)),
    };
    wb.apply(&op).unwrap();
    assert_eq!(formula_at(&wb, 0, at(3, 0)), Some("X"));
}

#[test]
fn sheet_names_follow_excel_rules() {
    let mut wb = workbook();
    for bad in [
        "",
        "a:b",
        "a\\b",
        "a/b",
        "a?b",
        "a*b",
        "a[b",
        "a]b",
        "'quoted'",
        "x".repeat(32).as_str(),
    ] {
        let err = wb.apply(&SheetOp::add_sheet(0, bad)).unwrap_err();
        assert!(
            matches!(err, SheetError::BadSheetName { .. }),
            "{bad:?}: {err:?}"
        );
    }
    assert_eq!(
        wb.apply(&SheetOp::add_sheet(0, "SHEET1")).unwrap_err(),
        SheetError::DuplicateSheetName("SHEET1".into())
    );
    assert_eq!(
        wb.apply(&SheetOp::rename_sheet(1, "sheet1")).unwrap_err(),
        SheetError::DuplicateSheetName("sheet1".into())
    );
    // A sheet may change the case of its own name.
    assert!(wb.apply(&SheetOp::rename_sheet(0, "SHEET1")).is_ok());
    // 31 characters, counted as Excel counts them, not as bytes.
    let devanagari = "क".repeat(31);
    assert_eq!(devanagari.len(), 93);
    assert!(
        wb.apply(&SheetOp::add_sheet(2, devanagari.as_str()))
            .is_ok()
    );
    assert!(wb.apply(&SheetOp::add_sheet(0, "क".repeat(32))).is_err());
    assert!(wb.apply(&SheetOp::add_sheet(9, "Far")).is_err());
    assert_eq!(workbook().check_limits(), Ok(()));
}

#[test]
fn add_remove_and_move_sheets() {
    let mut wb = workbook();
    let mut h = History::new();
    h.apply(&mut wb, "add", &SheetOp::add_sheet(1, "बिक्री"))
        .unwrap();
    let names = |wb: &Workbook| wb.sheets.iter().map(|s| s.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&wb), ["Sheet1", "बिक्री", "Data"]);
    h.apply(&mut wb, "move", &SheetOp::MoveSheet { from: 0, to: 2 })
        .unwrap();
    assert_eq!(names(&wb), ["बिक्री", "Data", "Sheet1"]);
    h.apply(&mut wb, "remove", &SheetOp::remove_sheet(1))
        .unwrap();
    assert_eq!(names(&wb), ["बिक्री", "Sheet1"]);
    while h.undo(&mut wb).unwrap() {}
    assert_eq!(wb, workbook());
}

fn cell_strategy() -> impl Strategy<Value = Cell> {
    let value = prop_oneof![
        Just(CellValue::Empty),
        (-5i32..5).prop_map(|n| CellValue::Number(f64::from(n) / 2.0)),
        prop::sample::select(vec!["x", "नमस्ते", "क्ष"]).prop_map(|s| CellValue::Text(s.into())),
        any::<bool>().prop_map(CellValue::Bool),
        Just(CellValue::Error("#DIV/0!".into())),
    ];
    let formula = prop::option::of(prop::sample::select(vec![
        "A1",
        "A5",
        "B3",
        "Data!A2",
        "Sheet1!A7",
        "1+1",
    ]));
    (value, formula, 0u32..3).prop_map(|(value, formula, style)| Cell {
        value,
        formula: formula.map(str::to_owned),
        style: StyleId(style),
        ..Cell::default()
    })
}

fn range(top: u32, left: u32, bottom: u32, right: u32) -> CellRange {
    CellRange {
        top,
        left,
        bottom,
        right,
    }
}

fn lines(list: &[(u32, u32)]) -> Lines {
    let mut l = Lines::default();
    for &(a, b) in list {
        l.set(a, b, Some(()));
    }
    l
}

fn filter(range: CellRange, column: u32) -> SheetPart {
    let first = Condition {
        op: Compare::Greater,
        value: "3".into(),
    };
    let criteria = Criteria::Custom {
        first,
        second: None,
        both: false,
    };
    SheetPart::Filter(Some(Box::new(Filter {
        range,
        columns: [(column, criteria)].into(),
    })))
}

fn part_strategy() -> impl Strategy<Value = SheetPart> {
    let r = (0u32..9, 0u32..6, 0u32..4, 0u32..3).prop_map(|(t, l, h, w)| range(t, l, t + h, l + w));
    let text = prop::sample::select(vec!["A1", "A5", "Data!A2", "Sheet1!A7"]);
    let set = prop::collection::vec((0u32..12, 0u32..4), 0..4)
        .prop_map(|v| lines(&v.iter().map(|(a, n)| (*a, a + n)).collect::<Vec<_>>()));
    prop_oneof![
        prop::collection::vec(r.clone(), 0..4).prop_map(|v| SheetPart::Merges(usable_merges(v))),
        (r.clone(), r.clone()).prop_map(|(a, b)| SheetPart::Merges(vec![a, b])),
        (0u32..12, 0u32..4, 0u32..3).prop_map(|(a, n, h)| {
            let mut runs = Runs::default();
            runs.set(a, a + n, Some(f64::from(h) * 200.0));
            SheetPart::RowHeights(runs)
        }),
        set.clone().prop_map(SheetPart::HiddenRows),
        set.prop_map(SheetPart::HiddenCols),
        (0u32..3, 0u32..3).prop_map(|(rows, cols)| SheetPart::Frozen(Frozen { rows, cols })),
        (r.clone(), 0u32..3).prop_map(|(r, c)| filter(r, c)),
        (prop::collection::vec(r.clone(), 0..3), text.clone()).prop_map(|(v, f)| SheetPart::Rules(
            vec![rule(&v, f), rule(&[range(1, 1, 5, 1)], "B3")]
        )),
        (r.clone(), text.clone())
            .prop_map(|(r, f)| SheetPart::Validations(vec![validation(&[r], f)])),
        prop::collection::btree_map((0u32..12, 0u32..4), "[a-c]", 0..5).prop_map(|m| {
            SheetPart::Comments(
                m.into_iter()
                    .map(|((r, c), t)| (at(r, c), note(&t)))
                    .collect(),
            )
        }),
        (r.clone(), text.clone()).prop_map(|(r, f)| {
            let place = extras::link(r, &format!("#{f}"));
            SheetPart::Links(vec![place, extras::link(range(2, 1, 2, 1), "https://a.b")])
        }),
        (0u32..12, 0u32..4, text.clone()).prop_map(|(r, c, f)| {
            SheetPart::Sparks(vec![extras::sparks(&[(at(r, c), f), (at(5, 5), "A5")])])
        }),
        (r, text).prop_map(|(r, f)| {
            SheetPart::Drawings(vec![chart(
                (r.top, r.left),
                (r.bottom, r.right),
                &[f, "Data!A2"],
            )])
        }),
        Just(SheetPart::Filter(None)),
    ]
}

fn op_strategy() -> impl Strategy<Value = SheetOp> {
    prop_oneof![
        8 => plain_op_strategy(),
        1 => prop::collection::vec(plain_op_strategy(), 0..4).prop_map(SheetOp::Batch),
    ]
}

fn plain_op_strategy() -> impl Strategy<Value = SheetOp> {
    let sheet = 0usize..3;
    let row = prop_oneof![6 => 0u32..10, 1 => MAX_ROWS - 3..MAX_ROWS + 1];
    let col = prop_oneof![6 => 0u32..6, 1 => MAX_COLS - 3..MAX_COLS + 1];
    let cell_ref = (row, col.clone()).prop_map(|(row, col)| CellRef { row, col });
    let axis = prop_oneof![Just(Axis::Rows), Just(Axis::Cols)];
    let name = prop::sample::select(vec!["Data", "data", "New", "बिक्री", "Bad:Name", ""]);
    let width = prop::option::of(prop::sample::select(vec![8.5, 0.0, 300.0]));
    let band = (
        sheet.clone(),
        axis,
        prop_oneof![4 => 0u32..10, 1 => MAX_COLS - 3..MAX_COLS],
        0u32..4,
        any::<bool>(),
    );
    let order = (0u32..8, 0u32..4, 0u32..4, 0usize..6).prop_flat_map(|(t, l, w, rows)| {
        Just((0..=rows as u32).collect::<Vec<_>>())
            .prop_shuffle()
            .prop_map(move |from| (range(t, l, t + rows as u32, l + w), from))
    });
    prop_oneof![
        5 => (sheet.clone(), part_strategy()).prop_map(|(sheet, part)| SheetOp::SetPart { sheet, part }),
        3 => (sheet.clone(), order).prop_map(|(sheet, (range, from))| SheetOp::Reorder {
            sheet,
            range,
            from,
            formulas: vec![],
        }),
        4 => (sheet.clone(), cell_ref.clone(), prop::option::of(cell_strategy()))
            .prop_map(|(sheet, at, cell)| SheetOp::SetCell { sheet, at, cell }),
        2 => (sheet.clone(), cell_ref, 0u32..3)
            .prop_map(|(sheet, at, s)| SheetOp::SetStyle { sheet, at, style: StyleId(s) }),
        1 => Just(SheetOp::AddStyle(Style { italic: true, ..Style::default() })),
        1 => Just(SheetOp::RemoveLastStyle),
        1 => (sheet.clone(), col, width).prop_map(|(sheet, col, width)| SheetOp::SetColWidth { sheet, col, width }),
        2 => (band.clone(), prop::option::of(0u32..3)).prop_map(|((sheet, axis, i, _, end), s)| {
            let index = if end { axis.limit() - 1 - i % 5 } else { i };
            SheetOp::SetBandStyle { sheet, axis, index, style: s.map(StyleId) }
        }),
        2 => band.clone().prop_map(|(s, axis, at, n, rw)| {
            let op = SheetOp::insert(s, axis, at, n);
            if rw { op.rewriting(shift_refs) } else { op }
        }),
        2 => band.prop_map(|(s, axis, at, n, rw)| {
            let op = SheetOp::delete(s, axis, at, n);
            if rw { op.rewriting(shift_refs) } else { op }
        }),
        1 => (0usize..4, name.clone()).prop_map(|(i, n)| SheetOp::add_sheet(i, n)),
        1 => (sheet.clone(), any::<bool>()).prop_map(|(i, rw)| {
            let op = SheetOp::remove_sheet(i);
            if rw { op.rewriting(shift_refs) } else { op }
        }),
        1 => (sheet.clone(), name).prop_map(|(i, n)| SheetOp::rename_sheet(i, n).rewriting(shift_refs)),
        1 => (sheet.clone(), sheet.clone()).prop_map(|(from, to)| SheetOp::MoveSheet { from, to }),
        2 => (prop::option::of(sheet), prop::sample::select(vec!["A5", "Data!A2", "Sheet1!A7"]))
            .prop_map(|(sheet, f)| {
                SheetOp::SetNames(vec![defined("Rate", None, "Sheet1!A5"), defined("X", sheet, f)])
            }),
    ]
}

#[test]
fn rules_notes_and_charts_move_with_the_cells() {
    let mut wb = workbook();
    let s = &mut wb.sheets[0];
    s.rules = vec![
        rule(&[range(2, 0, 8, 1), range(4, 3, 5, 3)], "Data!A2"),
        rule(&[range(4, 0, 5, 9)], "A5"),
    ];
    s.validations = vec![validation(&[range(0, 0, 9, 0)], "A9")];
    s.comments = [
        (at(3, 0), note("x")),
        (at(4, 1), note("y")),
        (at(9, 2), note("z")),
    ]
    .into();
    s.drawings = vec![
        chart((1, 1), (6, 4), &["Sheet1!A9"]),
        chart((4, 1), (5, 4), &["Sheet1!A5"]),
        chart((8, 0), (10, 2), &["Data!A2"]),
    ];
    let start = wb.clone();
    let mut h = History::new();
    let delete = SheetOp::delete(0, Axis::Rows, 4, 2).rewriting(shift_refs);
    h.apply(&mut wb, "delete", &delete).unwrap();
    let s = &wb.sheets[0];
    assert_eq!(s.rules, [rule(&[range(2, 0, 6, 1)], "Data!A2")]);
    assert_eq!(s.validations, [validation(&[range(0, 0, 7, 0)], "A7")]);
    assert_eq!(
        s.comments,
        [(at(3, 0), note("x")), (at(7, 2), note("z"))].into()
    );
    let place = |d: &SheetDrawing| match d.anchor {
        Anchor::Cells { from, to, .. } => (from.cell, from.dy, to.cell, to.dy),
        _ => unreachable!(),
    };
    let places: Vec<_> = s.drawings.iter().map(place).collect();
    let expected = [
        (at(1, 1), 200, at(4, 4), 200),
        // Its rows are gone, its size is not.
        (at(4, 1), 0, at(5, 4), 200),
        (at(6, 0), 200, at(8, 2), 200),
    ];
    assert_eq!(places, expected);
    let refs = |i: usize| match &wb.sheets[0].drawings[i].kind {
        DrawingKind::Chart(c) => c.refs[0].clone(),
        _ => unreachable!(),
    };
    assert_eq!((refs(0), refs(1)), ("Sheet1!A7".into(), "#REF!".into()));
    assert!(h.undo(&mut wb).unwrap());
    assert_eq!(wb, start);
    assert!(h.redo(&mut wb).unwrap());
    assert_eq!(wb.sheets[0].comments.len(), 2);
}

#[test]
fn names_follow_rows_and_sheets() {
    let mut wb = workbook();
    let start = wb.clone();
    let mut h = History::new();
    let ops = [
        SheetOp::insert(1, Axis::Rows, 0, 3).rewriting(shift_refs),
        SheetOp::MoveSheet { from: 1, to: 0 },
        SheetOp::rename_sheet(0, "Prices").rewriting(shift_refs),
    ];
    h.apply_ops(&mut wb, "edit", &ops).unwrap();
    let expected = [
        defined("Rate", None, "Prices!A5"),
        defined("Local", Some(0), "Prices!A8"),
    ];
    assert_eq!(wb.names, expected);
    let remove = SheetOp::remove_sheet(0).rewriting(shift_refs);
    h.apply(&mut wb, "remove", &remove).unwrap();
    assert_eq!(wb.names, [defined("Rate", None, "#REF!")]);
    assert!(h.undo(&mut wb).unwrap());
    assert_eq!(wb.names, expected);
    assert!(h.undo(&mut wb).unwrap());
    assert_eq!(wb, start);
    let twice = SheetOp::SetNames(vec![defined("a", None, "1"), defined("A", None, "2")]);
    assert_eq!(
        wb.apply(&twice).unwrap_err(),
        SheetError::BadName("A".into())
    );
    let nowhere = SheetOp::SetNames(vec![defined("a", Some(2), "1")]);
    assert!(wb.apply(&nowhere).is_err());
}

#[test]
fn a_batch_applies_all_or_nothing() {
    let mut wb = workbook();
    let good = SheetOp::set_cell(0, at(0, 0), num(9.0));
    let bad = SheetOp::set_cell(7, at(0, 0), num(9.0));
    assert!(wb.apply(&SheetOp::Batch(vec![good.clone(), bad])).is_err());
    assert_eq!(wb, workbook());
    let op = SheetOp::Batch(vec![good, SheetOp::set_cell(1, at(0, 0), num(8.0))]);
    let names = |t: &SheetTarget| matches!(t, SheetTarget::SheetName(_));
    assert_eq!(wb.targets(&op).iter().filter(|t| names(t)).count(), 2);
    wb.apply(&op).unwrap();
    assert_eq!(wb.sheets[1].cells[&at(0, 0)], num(8.0));
}

#[test]
fn band_styles_move_with_their_rows_and_come_back() {
    let mut wb = workbook();
    let set = |index, style| SheetOp::SetBandStyle {
        sheet: 0,
        axis: Axis::Cols,
        index,
        style: Some(StyleId(style)),
    };
    for (index, style) in [(2, 1), (5, 1), (MAX_COLS - 1, 1)] {
        wb.apply(&set(index, style)).unwrap();
    }
    let cols = |wb: &Workbook| -> Vec<u32> { wb.sheets[0].col_styles.keys().copied().collect() };
    // Style 1 is used by columns, so it cannot go.
    assert!(wb.apply(&SheetOp::RemoveLastStyle).is_err());
    assert_eq!(wb.sheets[0].style_at(at(900, 5)), StyleId(1));
    assert_eq!(wb.sheets[0].style_at(at(900, 6)), StyleId(0));

    let before = wb.clone();
    let undo = wb.apply(&SheetOp::insert(0, Axis::Cols, 3, 2)).unwrap();
    assert_eq!(cols(&wb), [2, 7]);
    wb.apply(&undo).unwrap();
    assert_eq!(wb, before);
    let undo = wb.apply(&SheetOp::delete(0, Axis::Cols, 1, 2)).unwrap();
    assert_eq!(cols(&wb), [3, MAX_COLS - 3]);
    wb.apply(&undo).unwrap();
    assert_eq!(wb, before);

    assert!(wb.apply(&set(MAX_COLS, 1)).is_err());
    assert!(wb.apply(&set(0, 9)).is_err());
}

#[test]
fn parts_move_with_rows_and_columns_and_come_back() {
    let mut wb = workbook();
    let mut heights = Runs::default();
    heights.set(4, 5, Some(30.0));
    for part in [
        SheetPart::Merges(vec![range(1, 1, 3, 2), range(6, 0, 7, 0)]),
        SheetPart::RowHeights(heights),
        SheetPart::HiddenRows(lines(&[(3, 4)])),
        SheetPart::HiddenCols(lines(&[(2, 2)])),
        filter(range(1, 1, 9, 3), 1),
    ] {
        wb.apply(&SheetOp::SetPart { sheet: 0, part }).unwrap();
    }
    let before = wb.clone();

    let undo = wb.apply(&SheetOp::insert(0, Axis::Rows, 2, 2)).unwrap();
    let s = &wb.sheets[0];
    assert_eq!(s.merges, [range(1, 1, 5, 2), range(8, 0, 9, 0)]);
    assert_eq!(
        (s.row_heights.get(5), s.row_heights.get(6)),
        (None, Some(30.0))
    );
    assert_eq!(s.hidden_rows, lines(&[(5, 6)]));
    assert_eq!(s.filter.as_ref().unwrap().range, range(1, 1, 11, 3));
    wb.apply(&undo).unwrap();
    assert_eq!(wb, before);

    // Deleting column B and one row of the second merge.
    let undo_col = wb.apply(&SheetOp::delete(0, Axis::Cols, 1, 1)).unwrap();
    let undo_row = wb.apply(&SheetOp::delete(0, Axis::Rows, 7, 1)).unwrap();
    let s = &wb.sheets[0];
    assert_eq!(s.merges, [range(1, 1, 3, 1)]);
    assert_eq!(s.hidden_cols, lines(&[(1, 1)]));
    let f = s.filter.as_ref().unwrap();
    assert_eq!(f.range, range(1, 1, 8, 2));
    assert_eq!(f.columns.keys().copied().collect::<Vec<_>>(), [0]);
    wb.apply(&undo_row).unwrap();
    wb.apply(&undo_col).unwrap();
    assert_eq!(wb, before);

    // Without its header row a filter goes, and its rows show.
    let undo = wb.apply(&SheetOp::delete(0, Axis::Rows, 1, 1)).unwrap();
    assert_eq!(wb.sheets[0].filter, None);
    assert!(wb.sheets[0].hidden_rows.is_empty());
    wb.apply(&undo).unwrap();
    assert_eq!(wb, before);
}

#[test]
fn parts_that_do_not_fit_are_refused() {
    let mut wb = workbook();
    let mut high = Runs::default();
    high.set(0, 0, Some(MAX_ROW_HEIGHT + 1.0));
    let mut past = Lines::default();
    past.push(MAX_COLS - 1, MAX_COLS, ());
    for part in [
        SheetPart::Merges(vec![range(0, 0, 1, 1), range(1, 1, 2, 2)]),
        SheetPart::Merges(vec![range(0, 0, 0, 0)]),
        SheetPart::RowHeights(high),
        SheetPart::HiddenCols(past),
        filter(range(0, 0, 3, 1), 2),
    ] {
        let kind = part.kind();
        let r = wb.apply(&SheetOp::SetPart { sheet: 0, part });
        assert_eq!(r.unwrap_err(), SheetError::BadPart(kind));
    }
    assert_eq!(wb, workbook());
}

#[test]
fn reorder_moves_only_the_range_and_sets_formulas() {
    let mut wb = workbook();
    let op = |from: Vec<u32>| SheetOp::Reorder {
        sheet: 0,
        range: range(0, 0, 4, 0),
        from,
        formulas: vec![FormulaText {
            sheet: 0,
            at: at(0, 0),
            text: "A5".into(),
        }],
    };
    let undo = wb.apply(&op(vec![4, 1, 2, 3, 0])).unwrap();
    assert_eq!(formula_at(&wb, 0, at(0, 0)), Some("A5"));
    assert_eq!(wb.sheets[0].cells[&at(4, 0)], num(1.0));
    assert_eq!(formula_at(&wb, 0, at(2, 1)), Some("Data!A2"));
    wb.apply(&undo).unwrap();
    assert_eq!(wb, workbook());
    for bad in [vec![0, 1, 2, 3], vec![0, 1, 2, 3, 3], vec![4, 1, 2, 3, 5]] {
        assert_eq!(wb.apply(&op(bad)).unwrap_err(), SheetError::BadOrder);
    }
    assert_eq!(wb, workbook());
}

#[test]
fn undo_restores_what_shifting_back_would_not() {
    let mut wb = workbook();
    let column = range(0, 0, MAX_ROWS - 1, 0);
    let mut drawing = chart((7, 0), (8, 0), &[]);
    if let Anchor::Cells { to, .. } = &mut drawing.anchor {
        to.dy = 0;
    }
    for part in [
        SheetPart::Rules(vec![rule(&[column], "A1>1")]),
        SheetPart::Drawings(vec![drawing]),
    ] {
        wb.apply(&SheetOp::SetPart { sheet: 0, part }).unwrap();
    }
    let before = wb.clone();
    // The rule still covers the column, and the drawing stays where it is.
    for op in [
        SheetOp::insert(0, Axis::Rows, 3, 2),
        SheetOp::delete(0, Axis::Rows, 8, 1),
    ] {
        let undo = wb.apply(&op).unwrap();
        let after = wb.clone();
        let redo = wb.apply(&undo).unwrap();
        assert_eq!(wb, before);
        wb.apply(&redo).unwrap();
        assert_eq!(wb, after);
        wb.apply(&undo).unwrap();
        assert_eq!(wb, before);
    }
}

proptest! {
    #[test]
    fn undo_all_then_redo_all_is_exact(
        groups in prop::collection::vec(prop::collection::vec(op_strategy(), 1..4), 1..25)
    ) {
        let mut wb = workbook();
        let mut h = History::new();
        let mut states = vec![wb.clone()];
        for ops in &groups {
            let before = wb.clone();
            match h.apply_ops(&mut wb, "edit", ops) {
                Ok(()) => states.push(wb.clone()),
                // A failed transaction leaves no trace.
                Err(_) => prop_assert_eq!(&wb, &before),
            }
            prop_assert_eq!(h.is_modified(), states.len() > 1);
        }
        for expected in states.iter().rev().skip(1) {
            prop_assert!(h.undo(&mut wb).unwrap());
            prop_assert_eq!(&wb, expected);
        }
        prop_assert!(!h.can_undo());
        prop_assert!(!h.is_modified());
        for expected in states.iter().skip(1) {
            prop_assert!(h.redo(&mut wb).unwrap());
            prop_assert_eq!(&wb, expected);
        }
        prop_assert!(!h.can_redo());
    }
}

mod extras;
mod outline;
mod pivots;
mod sheets;
mod tables;
