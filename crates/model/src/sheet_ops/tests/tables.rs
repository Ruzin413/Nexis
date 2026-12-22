use super::*;
use crate::sheet::{Table, TableColumn, Total};

/// The formula crate rewrites formulas for real; here text is enough.
fn rewrite(formula: &str, _: &str, change: &StructureChange<'_>) -> Option<String> {
    let mut text = formula.to_owned();
    match change {
        StructureChange::Tables(changes) => {
            for c in *changes {
                text = match c {
                    TableChange::Renamed { old, new } => text.replace(old, new),
                    TableChange::Removed { name } if text.contains(name) => "#REF!".to_owned(),
                    TableChange::ColumnRenamed { old, new, .. } => {
                        text.replace(&format!("[{old}]"), &format!("[{new}]"))
                    }
                    TableChange::ColumnRemoved { name, .. } if text.contains(name) => {
                        "#REF!".to_owned()
                    }
                    _ => text,
                };
            }
        }
        // `C4` is a relative reference in these tests.
        StructureChange::Copied { rows, .. } => {
            let row: i64 = text.strip_prefix('C')?.parse().ok()?;
            text = format!("C{}", row + rows);
        }
        _ => return None,
    }
    (text != formula).then_some(text)
}

fn text(s: &str) -> Cell {
    Cell {
        value: CellValue::Text(s.to_owned()),
        ..Cell::default()
    }
}

/// `Sales` in B3:E7: Item, Qty, Price, Note, with four rows of data.
fn book() -> Workbook {
    let mut wb = Workbook {
        sheets: vec![sheet("Sheet1", vec![]), sheet("Data", vec![])],
        styles: vec![Style::default(), Style::default()],
        ..Workbook::default()
    };
    let names = ["Item", "Qty", "Price", "Note"];
    for (c, name) in (1..).zip(names) {
        wb.sheets[0].cells.insert(at(2, c), text(name));
        for r in 3..7 {
            wb.sheets[0].cells.insert(at(r, c), num(f64::from(r * c)));
        }
    }
    let mut h = History::new();
    let ops = create_table(&wb, 0, range(2, 1, 6, 4), true, rewrite).unwrap();
    h.apply_ops(&mut wb, "table", &ops).unwrap();
    let ops = [rename_table(&wb, 0, 1, "Sales", rewrite).unwrap()];
    h.apply_ops(&mut wb, "name", &ops).unwrap();
    for (row, f) in (0..).zip(["SUM(Sales[Qty])", "Sales[@Price]", "SUM(Sales)"]) {
        wb.sheets[1].cells.insert(at(row, 0), formula(f));
    }
    wb.names = vec![defined("Total", None, "SUM(Sales[Qty])")];
    wb
}

fn names(t: &Table) -> Vec<&str> {
    t.columns.iter().map(|c| c.name.as_str()).collect()
}

fn formulas(wb: &Workbook) -> Vec<&str> {
    let cells = wb.sheets[1].cells.values();
    cells.filter_map(|c| c.formula.as_deref()).collect()
}

/// Applies the operations, checks that undo and redo are exact, and returns
/// the workbook after them.
#[track_caller]
fn after(wb: &Workbook, ops: &[SheetOp]) -> Workbook {
    if ops.is_empty() {
        return wb.clone();
    }
    let (mut new, mut h) = (wb.clone(), History::new());
    h.apply_ops(&mut new, "edit", ops).unwrap();
    new.check_limits().unwrap();
    for t in &new.sheets[0].tables {
        for (i, c) in t.columns.iter().enumerate() {
            let cell = new.sheets[0]
                .cells
                .get(&at(t.range.top, t.range.left + i as u32));
            let shown = cell.map(|c| c.value.clone());
            assert_eq!(shown, Some(CellValue::Text(c.name.clone())));
        }
    }
    let done = new.clone();
    assert!(h.undo(&mut new).unwrap());
    assert_eq!(&new, wb);
    assert!(h.redo(&mut new).unwrap());
    assert_eq!(new, done);
    new
}

#[test]
fn a_table_gets_names_for_its_columns() {
    let cells = vec![
        (at(0, 0), text("A")),
        (at(0, 1), text("a")),
        (at(0, 3), num(2024.0)),
    ];
    let wb = Workbook {
        sheets: vec![sheet("Sheet1", cells)],
        ..Workbook::default()
    };
    let wb = after(
        &wb,
        &create_table(&wb, 0, range(0, 0, 0, 3), true, rewrite).unwrap(),
    );
    let t = &wb.sheets[0].tables[0];
    assert_eq!(t.name, "Table1");
    assert_eq!(names(t), ["A", "a2", "Column1", "2024"]);
    // A header alone gets a row of data.
    assert_eq!(t.range, range(0, 0, 1, 3));

    // Without a header, a row for it comes in above.
    let again = create_table(&wb, 0, range(4, 0, 5, 1), false, rewrite).unwrap();
    let wb = after(&wb, &again);
    let t = &wb.sheets[0].tables[1];
    assert_eq!((t.name.as_str(), t.range), ("Table2", range(4, 0, 6, 1)));
    assert_eq!(names(t), ["Column1", "Column2"]);
    assert!(create_table(&wb, 0, range(1, 1, 2, 5), true, rewrite).is_err());
}

#[test]
fn names_of_tables_and_columns_change_in_formulas() {
    let wb = book();
    let new = after(&wb, &[rename_table(&wb, 0, 1, "Verkauf", rewrite).unwrap()]);
    let want = ["SUM(Verkauf[Qty])", "Verkauf[@Price]", "SUM(Verkauf)"];
    assert_eq!(formulas(&new), want);
    assert_eq!(new.names[0].formula, "SUM(Verkauf[Qty])");
    for bad in ["A1", "a b", "", "total", "R1C1"] {
        assert!(rename_table(&wb, 0, 1, bad, rewrite).is_err(), "{bad}");
    }

    // Typing into a header, as real Excel does it.
    let typed = |wb: &Workbook, col, cell| {
        let edit = edit_cells(wb, 0, vec![(at(2, col), cell)], rewrite);
        assert!(edit.auto.is_empty());
        after(wb, &edit.typed)
    };
    let new = typed(&wb, 2, Some(text("Amount")));
    assert_eq!(
        names(&new.sheets[0].tables[0]),
        ["Item", "Amount", "Price", "Note"]
    );
    assert_eq!(formulas(&new)[0], "SUM(Sales[Amount])");
    let new = typed(&new, 3, Some(text("Amount")));
    assert_eq!(names(&new.sheets[0].tables[0])[2], "Amount2");
    let new = typed(&new, 3, Some(num(2024.0)));
    assert_eq!(names(&new.sheets[0].tables[0])[2], "2024");
    let new = typed(&new, 3, None);
    assert_eq!(names(&new.sheets[0].tables[0])[2], "Column1");
}

#[test]
fn follows_rows_and_columns() {
    let wb = book();
    let change = |op: SheetOp| after(&wb, &[op.rewriting(rewrite)]);
    let table = |wb: &Workbook| wb.sheets[0].tables[0].clone();
    let new = change(SheetOp::insert(0, Axis::Cols, 3, 2));
    let t = table(&new);
    assert_eq!(
        names(&t),
        ["Item", "Qty", "Column1", "Column2", "Price", "Note"]
    );
    assert_eq!(t.range, range(2, 1, 6, 6));
    // Beside the table, nothing joins it.
    assert_eq!(
        table(&change(SheetOp::insert(0, Axis::Cols, 1, 1))).range,
        range(2, 2, 6, 5)
    );
    assert_eq!(
        table(&change(SheetOp::insert(0, Axis::Cols, 5, 1))).range,
        range(2, 1, 6, 4)
    );
    assert_eq!(
        table(&change(SheetOp::insert(0, Axis::Rows, 2, 1))).range,
        range(3, 1, 7, 4)
    );
    assert_eq!(
        table(&change(SheetOp::insert(0, Axis::Rows, 3, 1))).range,
        range(2, 1, 7, 4)
    );
    assert_eq!(
        table(&change(SheetOp::insert(0, Axis::Rows, 7, 1))).range,
        range(2, 1, 6, 4)
    );

    let new = change(SheetOp::delete(0, Axis::Cols, 2, 1));
    assert_eq!(names(&table(&new)), ["Item", "Price", "Note"]);
    assert_eq!(formulas(&new), ["#REF!", "Sales[@Price]", "SUM(Sales)"]);
    assert_eq!(new.names[0].formula, "#REF!");
    let new = change(SheetOp::delete(0, Axis::Cols, 0, 9));
    assert!(new.sheets[0].tables.is_empty());
    assert_eq!(formulas(&new), ["#REF!"; 3]);
    let new = change(SheetOp::delete(0, Axis::Rows, 5, 4));
    assert_eq!(table(&new).range, range(2, 1, 4, 4));

    let new = after(&wb, &[SheetOp::remove_sheet(0).rewriting(rewrite)]);
    assert_eq!(
        new.sheets[0].cells[&at(0, 0)].formula.as_deref(),
        Some("#REF!")
    );

    // The header stays with the table, and so does one row of data.
    for (from, count) in [(2, 1), (3, 4), (0, 6)] {
        let op = SheetOp::delete(0, Axis::Rows, from, count);
        assert!(wb.clone().apply(&op).is_err());
    }
    assert!(delete_rows(&wb, 0, 2, 1, rewrite).is_err());
    let new = after(&wb, &delete_rows(&wb, 0, 3, 5, rewrite).unwrap());
    assert_eq!(table(&new).range, range(2, 1, 3, 4));
    assert_eq!(new.sheets[0].cells.len(), 4);
    let new = after(&wb, &delete_rows(&wb, 0, 0, 9, rewrite).unwrap());
    assert!(new.sheets[0].tables.is_empty());
}

#[test]
fn typing_beside_a_table_makes_it_grow() {
    let mut wb = book();
    wb.sheets[0].cells.get_mut(&at(6, 2)).unwrap().style = StyleId(1);
    let typed = |wb: &Workbook, cells: Vec<(CellRef, Cell)>| {
        let cells = cells.into_iter().map(|(at, c)| (at, Some(c))).collect();
        let edit = edit_cells(wb, 0, cells, rewrite);
        after(&after(wb, &edit.typed), &edit.auto)
    };
    let new = typed(&wb, vec![(at(7, 2), num(5.0))]);
    let s = &new.sheets[0];
    assert_eq!(s.tables[0].range, range(2, 1, 7, 4));
    assert_eq!(
        s.tables[0].filter.as_ref().unwrap().range,
        range(2, 1, 7, 4)
    );
    // It looks like the cell above.
    assert_eq!(
        (&s.cells[&at(7, 2)].value, s.cells[&at(7, 2)].style),
        (&CellValue::Number(5.0), StyleId(1))
    );

    // Several rows pasted, one of them past a gap.
    let rows = [7, 8, 10].map(|r| (at(r, 1), num(1.0)));
    assert_eq!(
        typed(&wb, rows.into()).sheets[0].tables[0].range,
        range(2, 1, 8, 4)
    );
    // Not next to it, or there was something already.
    assert_eq!(
        typed(&wb, vec![(at(7, 5), num(1.0))]).sheets[0].tables[0].range,
        range(2, 1, 6, 4)
    );
    let mut full = wb.clone();
    full.sheets[0].cells.insert(at(7, 4), num(9.0));
    assert_eq!(
        typed(&full, vec![(at(7, 1), num(1.0))]).sheets[0].tables[0].range,
        range(2, 1, 6, 4)
    );

    let new = typed(&wb, vec![(at(2, 5), text("qty"))]);
    let t = &new.sheets[0].tables[0];
    assert_eq!(names(t), ["Item", "Qty", "Price", "Note", "qty2"]);
    let new = typed(&wb, vec![(at(4, 5), num(3.0))]);
    assert_eq!(names(&new.sheets[0].tables[0])[4], "Column1");
}

#[test]
fn a_formula_fills_its_column() {
    let mut wb = book();
    let table_col = |wb: &Workbook, col| -> Vec<String> {
        let cell = |r| {
            wb.sheets[0]
                .cells
                .get(&at(r, col))
                .and_then(|c| c.formula.clone())
        };
        let t = &wb.sheets[0].tables[0];
        (3..=t.range.bottom)
            .map(|r| cell(r).unwrap_or_default())
            .collect()
    };
    let typed = |wb: &Workbook, p, cell| {
        let edit = edit_cells(wb, 0, vec![(p, Some(cell))], rewrite);
        after(&after(wb, &edit.typed), &edit.auto)
    };
    // Over numbers, only the one cell.
    let new = typed(&wb, at(4, 2), formula("C5"));
    assert_eq!(table_col(&new, 2), ["", "C5", "", ""]);
    // Beside the table, the new column is filled.
    wb = typed(&wb, at(4, 5), formula("C5"));
    assert_eq!(table_col(&wb, 5), ["C4", "C5", "C6", "C7"]);
    assert_eq!(
        wb.sheets[0].tables[0].columns[4].formula.as_deref(),
        Some("C4")
    );
    // A new row gets the formula too, and so does an inserted one.
    wb = typed(&wb, at(7, 1), num(1.0));
    assert_eq!(table_col(&wb, 5), ["C4", "C5", "C6", "C7", "C8"]);
    let cells = inserted_rows(&wb, 0, 4, 2, rewrite);
    let of = |r| {
        cells
            .iter()
            .find(|(p, _)| *p == at(r, 5))
            .unwrap()
            .1
            .formula
            .clone()
    };
    assert_eq!(
        (of(4).unwrap(), of(5).unwrap()),
        ("C5".to_owned(), "C6".to_owned())
    );
    // Another formula takes the place of all of them.
    let new = typed(&wb, at(5, 5), formula("Sales[@Qty]"));
    assert_eq!(table_col(&new, 5), ["Sales[@Qty]"; 5]);
}

#[test]
fn total_row() {
    let mut wb = book();
    wb.sheets[0].cells.insert(at(7, 2), num(1.0));
    let ops = show_totals(&wb, 0, 1, true, "Total", rewrite).unwrap();
    let new = after(&wb, &ops);
    let s = &new.sheets[0];
    assert_eq!(s.tables[0].range, range(2, 1, 7, 4));
    assert_eq!(s.cells[&at(7, 1)], text("Total"));
    assert_eq!(
        s.cells[&at(7, 4)].formula.as_deref(),
        Some("SUBTOTAL(109,Sales[Note])")
    );
    assert!(s.cells.contains_key(&at(8, 2)), "what was below moved down");

    let ops = set_total(&new, 0, 1, 2, Total::Average, rewrite).unwrap();
    let new = after(&new, &ops);
    let cell = &new.sheets[0].cells[&at(7, 2)];
    assert_eq!(cell.formula.as_deref(), Some("SUBTOTAL(101,Sales[Qty])"));
    let typed = |f| {
        let edit = edit_cells(&new, 0, vec![(at(7, 3), Some(f))], rewrite);
        after(&new, &edit.typed).sheets[0].tables[0].columns[2]
            .total
            .clone()
    };
    assert_eq!(typed(formula("subtotal(104,Sales[Price])")), Total::Max);
    assert_eq!(typed(formula("1+1")), Total::Custom("1+1".to_owned()));
    assert_eq!(typed(text("so")), Total::Label("so".to_owned()));

    // A row added at the end goes above the totals.
    let new = after(&new, &add_table_row(&new, 0, 1, rewrite).unwrap());
    assert_eq!(new.sheets[0].tables[0].data(), range(3, 1, 7, 4));
    let new = after(&new, &show_totals(&new, 0, 1, false, "", rewrite).unwrap());
    assert_eq!(new.sheets[0].tables[0].range, range(2, 1, 7, 4));
    assert_eq!(new.sheets[0].tables[0].columns[1].total, Total::Average);
}

#[test]
fn another_size_and_back_to_cells() {
    let wb = book();
    let new = after(
        &wb,
        &resize_table(&wb, 0, 1, range(2, 2, 8, 5), rewrite).unwrap(),
    );
    let t = &new.sheets[0].tables[0];
    assert_eq!(names(t), ["Qty", "Price", "Note", "Column1"]);
    assert!(resize_table(&wb, 0, 1, range(3, 1, 6, 4), rewrite).is_err());

    let to_cells = |f: &str, sheet: usize, at: CellRef| {
        f.contains("Sales").then(|| format!("{sheet}/{}", at.row))
    };
    let new = after(&wb, &table_to_range(&wb, 0, 1, rewrite, &to_cells).unwrap());
    assert!(new.sheets[0].tables.is_empty());
    assert_eq!(formulas(&new), ["1/0", "1/1", "1/2"]);

    // The colours stay, but not over those a cell has of its own.
    let mut wb = wb;
    wb.styles.push(Style {
        fill_color: Some(0x00FF00),
        ..Style::default()
    });
    let own = StyleId(wb.styles.len() as u32 - 1);
    wb.sheets[0].tables[0].style = Some("TableStyleMedium2".to_owned());
    wb.sheets[0].tables[0].row_stripes = true;
    let r = wb.sheets[0].tables[0].range;
    let at = |down: u32, right: u32| CellRef {
        row: r.top + down,
        col: r.left + right,
    };
    let green = Cell {
        style: own,
        ..Cell::default()
    };
    wb.sheets[0].cells.insert(at(1, 1), green);
    let new = after(&wb, &table_to_range(&wb, 0, 1, rewrite, &to_cells).unwrap());
    let style = |at: CellRef| new.styles[new.sheets[0].style_at(at).0 as usize].clone();
    let head = style(at(0, 0));
    assert_eq!(
        (head.bold, head.fill_color, head.font_color),
        (true, Some(0x4472C4), Some(0xFFFFFF))
    );
    assert_eq!(style(at(1, 0)).fill_color, Some(0xD9E1F2));
    assert_eq!(style(at(1, 1)).fill_color, Some(0x00FF00));
    assert_eq!(style(at(2, 0)).fill_color, None);
    assert_eq!(formulas(&new), ["1/0", "1/1", "1/2"]);
}

#[test]
fn broken_tables_are_refused() {
    let wb = book();
    let refuse = |f: &dyn Fn(&mut Vec<Table>)| {
        let mut tables = wb.sheets[0].tables.clone();
        f(&mut tables);
        let part = SheetPart::Tables(tables.clone());
        assert!(
            wb.clone()
                .apply(&SheetOp::SetPart { sheet: 0, part })
                .is_err()
        );
        let formulas = Formulas::default();
        let op = SheetOp::ChangeTables {
            sheet: 0,
            tables,
            formulas,
        };
        assert!(wb.clone().apply(&op).is_err());
    };
    refuse(&|t| t[0].columns[1].name = "ITEM".to_owned());
    refuse(&|t| t[0].columns[1].id = 1);
    refuse(&|t| t[0].columns.truncate(2));
    refuse(&|t| t[0].range.bottom = MAX_ROWS);
    refuse(&|t| t[0].range = range(6, 1, 2, 4));
    refuse(&|t| t[0].name.clear());
    refuse(&|t| t.push(t[0].clone()));
    let sheet = Box::new(Sheet {
        name: "Copy".to_owned(),
        ..wb.sheets[0].clone()
    });
    let op = SheetOp::AddSheet {
        index: 0,
        sheet,
        formulas: Vec::new(),
    };
    assert_eq!(
        wb.clone().apply(&op).unwrap_err(),
        SheetError::DuplicateTable("Sales".to_owned())
    );
    assert_eq!(free_table_name(&wb, "Sales"), "Sales2");
}

/// Something a user does near the table, by number.
fn act(wb: &Workbook, what: u32, r: u32, c: u32, n: u32) -> Vec<SheetOp> {
    let id = wb.sheets[0].tables.first().map_or(0, |t| t.id);
    let ops = match what {
        0 => create_table(
            wb,
            0,
            range(r, c, r + n, c + n),
            n.is_multiple_of(2),
            rewrite,
        ),
        1 => show_totals(wb, 0, id, n.is_multiple_of(2), "Total", rewrite),
        2 => resize_table(wb, 0, id, range(r, c, r + n, c + n), rewrite),
        3 => add_table_row(wb, 0, id, rewrite),
        4 => delete_rows(wb, 0, r, n + 1, rewrite),
        5 => set_total(wb, 0, id, c, Total::Sum, rewrite),
        6 => rename_table(wb, 0, id, ["Sales", "T2", "Item"][n as usize % 3], rewrite)
            .map(|op| vec![op]),
        7 | 8 => {
            let axis = [Axis::Rows, Axis::Cols][what as usize - 7];
            Ok(vec![
                SheetOp::insert(0, axis, [r, c][what as usize - 7], n + 1).rewriting(rewrite),
            ])
        }
        9 => Ok(vec![
            SheetOp::delete(0, Axis::Cols, c, n + 1).rewriting(rewrite),
        ]),
        _ => {
            let cell = |i: u32| match (r + i) % 4 {
                0 => None,
                1 => Some(text("Qty")),
                2 => Some(formula("C4")),
                _ => Some(num(1.0)),
            };
            let cells = (0..=n).map(|i| (at(r + i, c), cell(i))).collect();
            let edit = edit_cells(wb, 0, cells, rewrite);
            Ok(edit.typed.into_iter().chain(edit.auto).collect())
        }
    };
    ops.unwrap_or_default()
}

proptest! {
    #[test]
    fn tables_stay_whole(
        steps in prop::collection::vec((0u32..16, 0u32..10, 0u32..7, 0u32..4), 1..25)
    ) {
        let mut wb = book();
        let mut h = History::new();
        let mut states = vec![wb.clone()];
        for (what, r, c, n) in steps {
            let ops = act(&wb, what, r, c, n);
            if ops.is_empty() || h.apply_ops(&mut wb, "edit", &ops).is_err() {
                continue;
            }
            prop_assert!(wb.check_limits().is_ok(), "{ops:?}");
            for t in &wb.sheets[0].tables {
                for (i, col) in t.columns.iter().enumerate() {
                    let cell = &wb.sheets[0].cells.get(&at(t.range.top, t.range.left + i as u32));
                    let shown = cell.map(|c| c.value.clone());
                    prop_assert_eq!(shown, Some(CellValue::Text(col.name.clone())), "{:?}", ops);
                }
            }
            states.push(wb.clone());
        }
        for expected in states.iter().rev().skip(1) {
            prop_assert!(h.undo(&mut wb).unwrap());
            prop_assert_eq!(&wb, expected);
        }
        for expected in states.iter().skip(1) {
            prop_assert!(h.redo(&mut wb).unwrap());
            prop_assert_eq!(&wb, expected);
        }
    }
}

#[test]
fn a_column_reads_its_own_name() {
    let column = TableColumn {
        name: "A[b]#'@c".to_owned(),
        ..TableColumn::default()
    };
    let f = Total::Sum.formula("Sales", &column.name);
    assert_eq!(f.as_deref(), Some("SUBTOTAL(109,Sales[A'[b']'#'''@c])"));
}
