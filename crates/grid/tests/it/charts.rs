//! Charts from cells. How a table is split into series was looked up in the
//! real Excel (`Shapes.AddChart2` and the formulas of its series).

use std::sync::Arc;

use ed_chart::{Cell, Chart};
use ed_grid::{Book, ChartEdit, ChartKind, Rect};
use ed_model::sheet::{Anchor, CellRef, DrawingKind, SheetPart};
use ed_model::sheet_ops::{Axis, SheetOp};

const PLACE: Anchor = Anchor::Sheet {
    x: 0,
    y: 0,
    width: 4_572_000,
    height: 2_743_200,
};

fn at(row: u32, col: u32) -> CellRef {
    CellRef { row, col }
}

fn book(rows: &[&[&str]]) -> (Book, Rect) {
    let mut b = Book::new();
    for (r, row) in rows.iter().enumerate() {
        for (c, text) in row.iter().enumerate() {
            b.enter(0, at(r as u32, c as u32), text).unwrap();
        }
    }
    let last = at(rows.len() as u32 - 1, rows[0].len() as u32 - 1);
    (b, Rect::spanning(at(0, 0), last))
}

/// Name, labels and values of each series, as Excel's SERIES formula has
/// them.
fn series(c: &Chart) -> Vec<String> {
    let one = |s: &ed_chart::Series| {
        let name = s.name.as_ref().and_then(|n| n.formula.clone());
        let labels = s.categories.as_ref().and_then(|d| d.formula.clone());
        let parts = [name, labels, s.values.formula.clone()];
        parts
            .map(|p| {
                p.unwrap_or_default()
                    .replace("Sheet1!", "")
                    .replace('$', "")
            })
            .join(",")
    };
    c.plots.iter().flat_map(|p| &p.series).map(one).collect()
}

fn chart(b: &mut Book, r: Rect, kind: ChartKind) -> Arc<Chart> {
    let i = b.add_chart(0, r, kind, PLACE).unwrap();
    b.chart(0, i).unwrap()
}

#[test]
fn tables_split_into_series_as_in_excel() {
    let cases: [(&[&[&str]], &[&str]); 9] = [
        (
            &[
                &["Name", "A", "B"],
                &["x", "1", "2"],
                &["y", "3", "4"],
                &["z", "5", "6"],
            ],
            &["B1,A2:A4,B2:B4", "C1,A2:A4,C2:C4"],
        ),
        (
            &[
                &["", "Q1", "Q2", "Q3", "Q4"],
                &["x", "1", "2", "3", "4"],
                &["y", "3", "4", "5", "6"],
            ],
            &["A2,B1:E1,B2:E2", "A3,B1:E1,B3:E3"],
        ),
        (
            &[&["", "Q1", "Q2"], &["x", "1", "2"], &["y", "3", "4"]],
            &["A2,B1:C1,B2:C2", "A3,B1:C1,B3:C3"],
        ),
        (
            &[&["1", "2", "3"], &["4", "5", "6"], &["7", "8", "9"]],
            &[",,A1:C1", ",,A2:C2", ",,A3:C3"],
        ),
        (
            &[&["1", "2"], &["4", "5"], &["7", "8"]],
            &[",,A1:A3", ",,B1:B3"],
        ),
        (
            &[&["X", "Y"], &["4", "5"], &["7", "8"]],
            &[",A1:B1,A2:B2", ",A1:B1,A3:B3"],
        ),
        (
            &[
                &["", "2023", "2024"],
                &["x", "1", "2"],
                &["y", "3", "4"],
                &["z", "3", "4"],
            ],
            &["B1,A2:A4,B2:B4", "C1,A2:A4,C2:C4"],
        ),
        (
            &[
                &["Day", "Sales"],
                &["1/2/2024", "1"],
                &["1/3/2024", "2"],
                &["1/4/2024", "4"],
            ],
            &["B1,A2:A4,B2:B4"],
        ),
        (
            &[
                &["R", "N", "A"],
                &["n", "x", "1"],
                &["n", "y", "3"],
                &["s", "z", "3"],
                &["s", "w", "3"],
            ],
            &["C1,A2:B5,C2:C5"],
        ),
    ];
    for (rows, expected) in cases {
        let (mut b, r) = book(rows);
        assert_eq!(
            series(&chart(&mut b, r, ChartKind::Column)),
            expected,
            "{rows:?}"
        );
    }
}

#[test]
fn years_are_labels_and_scatter_takes_the_first_column() {
    let years: &[&[&str]] = &[
        &["Year", "Sales"],
        &["2021", "1"],
        &["2022", "2"],
        &["2023", "4"],
    ];
    let (mut b, r) = book(years);
    // Excel plots the years as a second series, which nobody wants.
    let c = chart(&mut b, r, ChartKind::Line);
    assert_eq!(series(&c), ["B1,A2:A4,B2:B4"]);
    let (mut b, r) = book(&[&["1", "2", "3"], &["4", "5", "6"]]);
    let c = chart(&mut b, r, ChartKind::Scatter);
    assert_eq!(series(&c), [",A1:A2,B1:B2", ",A1:A2,C1:C2"]);
    let (mut b, _) = book(&[&["a", "b"], &["c", "d"]]);
    let none = b.add_chart(0, Rect::cell(at(0, 0)), ChartKind::Pie, PLACE);
    assert!(none.is_err());
}

#[test]
fn a_chart_follows_its_cells() {
    let (mut b, _) = book(&[&["Name", "Rs"], &["क", "1"], &["ख", "2"], &["ग", "=B3*2"]]);
    // One cell stands for the table around it.
    let c = chart(&mut b, Rect::cell(at(1, 1)), ChartKind::Column);
    let s = |c: &Chart| c.plots[0].series[0].clone();
    let n = Cell::Number;
    assert_eq!(s(&c).values.cells, [n(1.0), n(2.0), n(4.0)]);
    assert_eq!(s(&c).name.unwrap().text, "Rs");
    let labels = ["क", "ख", "ग"].map(|t| Cell::Text(t.into()));
    assert_eq!(s(&c).categories.unwrap().cells, labels);
    // A cell the chart does not use leaves it as it was drawn.
    b.enter(0, at(9, 9), "5").unwrap();
    assert!(Arc::ptr_eq(&c, &b.chart(0, 0).unwrap()));
    b.enter(0, at(2, 1), "10").unwrap();
    let c = b.chart(0, 0).unwrap();
    assert_eq!(s(&c).values.cells, [n(1.0), n(10.0), n(20.0)]);
    // Hidden rows are left out.
    b.set_hidden(0, Axis::Rows, 1, 1, true).unwrap();
    let c = b.chart(0, 0).unwrap();
    assert_eq!(s(&c).values.cells, [n(10.0), n(20.0)]);
    b.set_hidden(0, Axis::Rows, 1, 1, false).unwrap();
    // It stays with its cells when they move.
    b.insert(0, Axis::Rows, 0, 2).unwrap();
    let c = b.chart(0, 0).unwrap();
    assert_eq!(s(&c).values.cells, [n(1.0), n(10.0), n(20.0)]);
    let DrawingKind::Chart(part) = &b.drawings(0)[0].kind else {
        panic!("not a chart");
    };
    assert_eq!(
        part.refs,
        ["Sheet1!$B$3", "Sheet1!$A$4:$A$6", "Sheet1!$B$4:$B$6"]
    );
    b.rename_sheet(0, "बिक्री data").unwrap();
    let c = b.chart(0, 0).unwrap();
    assert_eq!(s(&c).values.cells, [n(1.0), n(10.0), n(20.0)]);
}

#[test]
fn damaged_charts_and_lost_cells_do_no_harm() {
    let (mut b, r) = book(&[&["a", "1"], &["b", "2"]]);
    chart(&mut b, r, ChartKind::Pie);
    // The cells are gone: the chart stays, without them.
    b.delete(0, Axis::Rows, 0, 2).unwrap();
    b.chart(0, 0);
    let mut list = b.drawings(0).to_vec();
    if let DrawingKind::Chart(part) = &mut list[0].kind {
        part.xml = "<c:chartSpace><c:f>".into();
    }
    let part = SheetPart::Drawings(list);
    b.apply("test", &[SheetOp::SetPart { sheet: 0, part }])
        .unwrap();
    assert!(b.chart(0, 0).is_none());
    assert!(b.chart(0, 7).is_none() && b.chart(3, 0).is_none());
}

#[test]
fn a_chart_changes_its_type_title_and_legend() {
    let (mut b, r) = book(&[
        &["Name", "A", "B"],
        &["x", "1", "2"],
        &["y", "3", "4"],
        &["z", "5", "6"],
    ]);
    chart(&mut b, r, ChartKind::Column);
    let before = series(&b.chart(0, 0).unwrap());
    let edit = ChartEdit {
        kind: Some(ChartKind::Line),
        title: Some("बिक्री <2026>".into()),
        legend: Some("r"),
    };
    b.edit_chart(0, 0, &edit).unwrap();
    let c = b.chart(0, 0).unwrap();
    assert!(matches!(c.plots[0].kind, ed_chart::PlotKind::Line { .. }));
    assert_eq!(series(&c), before);
    let title = |c: &Chart| c.title.as_ref().map(|t| t.text.clone().unwrap().text);
    assert_eq!(title(&c).as_deref(), Some("बिक्री <2026>"));
    let legend = |c: &Chart| c.legend.as_ref().map(|l| l.position);
    assert_eq!(legend(&c), Some(ed_chart::LegendPosition::Right));
    // The title stays when only the type changes.
    let edit = ChartEdit {
        kind: Some(ChartKind::Bar),
        legend: Some(""),
        ..ChartEdit::default()
    };
    b.edit_chart(0, 0, &edit).unwrap();
    let c = b.chart(0, 0).unwrap();
    assert_eq!(
        (title(&c).as_deref(), legend(&c)),
        (Some("बिक्री <2026>"), None)
    );
    assert!(b.undo() && b.undo());
    let c = b.chart(0, 0).unwrap();
    assert!(matches!(
        c.plots[0].kind,
        ed_chart::PlotKind::Bar {
            horizontal: false,
            ..
        }
    ));
    assert_eq!(c.title_shown().as_deref(), Some("Chart Title"));
}

#[test]
fn recommended_charts_suit_the_cells() {
    use ed_chart::{Kind as K, Stacking::Beside};
    let first = |rows: &[&[&str]]| {
        let (b, r) = book(rows);
        let all = b.recommended_charts(0, r).unwrap();
        assert!((3..=5).contains(&all.len()), "{all:?}");
        for (i, kind) in all.iter().enumerate() {
            assert!(!all[..i].contains(kind), "{kind:?} twice");
        }
        all
    };
    // Parts of a whole.
    let shares = first(&[&["", "Sold"], &["चाय", "5"], &["Coffee", "3"]]);
    assert!(shares.contains(&K::Pie));
    // Parts of a whole cannot be below zero.
    let losses = first(&[&["", "Won"], &["a", "5"], &["b", "-3"], &["c", "1"]]);
    assert!(!losses.contains(&K::Pie) && !losses.contains(&K::Doughnut));
    // Time runs from left to right.
    let days = first(&[
        &["Day", "Sold"],
        &["2026-01-01", "5"],
        &["2026-01-02", "3"],
        &["2026-01-03", "4"],
    ]);
    assert_eq!(days[0], K::Line(Beside));
    // A share beside large amounts needs an axis of its own.
    let mixed = first(&[
        &["", "Sales", "Share"],
        &["a", "50000", "0.1"],
        &["b", "70000", "0.2"],
        &["c", "60000", "0.3"],
    ]);
    assert_eq!(mixed[0], K::ColumnLineSecond);
    // Long names read best beside bars.
    let long = first(&[
        &["", "People"],
        &["Department of agriculture", "5"],
        &["Department of education", "3"],
        &["Department of public health", "4"],
    ]);
    assert_eq!(long[0], K::Bar(Beside));
}

#[test]
fn every_kind_of_chart_comes_back_from_a_file() {
    // Enough numbers for each kind: the largest takes five columns.
    let (mut b, r) = book(&[
        &["Day", "Volume", "Open", "High", "Low", "Close"],
        &["Mon", "900", "10", "14", "9", "12"],
        &["मंगल", "700", "12", "15", "11", "14"],
        &["Wed", "800", "14", "16", "12", "13"],
        &["Thu", "950", "13", "18", "13", "17"],
    ]);
    let narrow = |right| Rect { right, ..r };
    let mut kinds = Vec::new();
    for (_, group) in ed_chart::KINDS {
        for &(kind, name) in group {
            // As many columns as the kind asks for, five or less.
            let made = (1..=5).rev().any(|right| {
                let place = Anchor::Sheet {
                    x: (kinds.len() as i64 % 4) * 4_600_000,
                    y: 1_200_000 + (kinds.len() as i64 / 4) * 2_800_000,
                    width: 4_500_000,
                    height: 2_700_000,
                };
                b.add_chart(0, narrow(right), kind, place).is_ok()
            });
            assert!(made, "no {name}");
            kinds.push((kind, name));
        }
    }
    let bytes = ed_xlsx::save_new(b.workbook()).unwrap();
    if let Ok(dir) = std::env::var("ED_GRID_SAMPLES") {
        std::fs::write(std::path::Path::new(&dir).join("kinds.xlsx"), &bytes).unwrap();
    }
    let (wb, _) = ed_xlsx::open(&bytes).unwrap();
    let back = Book::from_workbook(wb);
    for (i, (kind, name)) in kinds.into_iter().enumerate() {
        let c = back.chart(0, i).expect(name);
        assert_eq!(ed_chart::Kind::of(&c), Some(kind), "{name}");
        assert_eq!(series(&c), series(&b.chart(0, i).unwrap()), "{name}");
    }
}
