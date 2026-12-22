use super::*;
use crate::sheet_ops::{PivotArea, PivotSpot};

fn pivot(wb: &Workbook) -> &Pivot {
    &wb.sheets[1].pivots[0]
}

fn names(p: &Pivot, axis: &[PivotAxis]) -> Vec<String> {
    let name = |a: &PivotAxis| match a {
        PivotAxis::Field(f) => p.fields[*f].name.clone(),
        PivotAxis::Values => "*".to_owned(),
    };
    axis.iter().map(name).collect()
}

/// Every result is the sum of the records that are listed for it.
#[test]
fn the_records_of_a_result_add_up_to_it() {
    for spec in [
        "rows=Region,Product\tvalues=Sum:Amount",
        "rows=Region\tcols=Product\tvalues=Sum:Amount\topts=tabular",
        "rows=Region,Product\tcols=Years\tvalues=Sum:Amount\topts=mqy:Date,outline",
        "rows=Months\tcols=Region\tvalues=Sum:Amount\topts=mqy:Date,hide:Region:East",
        "rows=Code\tfilters=Region:West\tvalues=Sum:Amount\topts=steps:Code:0:20:5",
        "rows=Region\tcols=Product\tvalues=Sum:Amount,Count:Amount\topts=valuesonrows",
        "values=Sum:Amount",
    ] {
        let wb = with(spec);
        let p = pivot(&wb);
        let mut checked = 0;
        for row in p.range.top..=p.range.bottom {
            for col in p.range.left..=p.range.right {
                let cell = wb.sheets[1].cells.get(&at(row, col)).map(|c| &c.value);
                let Some(PivotSpot::Value { row: r, column }) = p.spot(at(row, col)) else {
                    continue;
                };
                let found = p.records(r, column, false).unwrap();
                assert_eq!(found.names[4], "Amount");
                let lines = (&p.layout.rows[r], &p.layout.cols[column]);
                let blank_head = matches!(lines.0.kind, LineKind::Group) && cell.is_none();
                if lines.0.value == 1 || lines.1.value == 1 || blank_head {
                    continue;
                }
                let numbers = found.rows.iter().filter_map(|r| match r[4] {
                    CellValue::Number(n) => Some(n),
                    _ => None,
                });
                let sum: f64 = numbers.clone().sum();
                match cell {
                    Some(CellValue::Number(n)) => {
                        assert!((n - sum).abs() < 1e-6, "{spec} {row},{col}: {n} {sum}");
                        checked += 1;
                    }
                    // One record of the source has no amount.
                    None => assert_eq!(numbers.count(), 0, "{spec} {row},{col}"),
                    other => panic!("{spec}: {other:?}"),
                }
            }
        }
        assert!(checked > 0, "{spec}");
    }
}

#[test]
fn cells_know_what_they_are() {
    // B6: the names; C6 on: the columns; below: labels and results.
    let wb = with("rows=Region,Product\tcols=Note\tfilters=Code\tvalues=Sum:Amount");
    let p = pivot(&wb);
    let (region, product) = (field(p, "Region"), field(p, "Product"));
    assert_eq!(p.range.top, 5);
    let code = field(p, "Code");
    let filter = |choice| {
        Some(PivotSpot::Filter {
            field: code,
            choice,
        })
    };
    assert_eq!(p.spot(at(3, 1)), filter(false));
    assert_eq!(p.spot(at(3, 2)), filter(true));
    assert_eq!(p.spot(at(4, 1)), None);
    assert_eq!(p.spot(at(5, 1)), Some(PivotSpot::Blank));
    assert_eq!(p.spot(at(6, 1)), Some(PivotSpot::RowNames(None)));
    let note = PivotAxis::Field(field(p, "Note"));
    assert_eq!(p.spot(at(5, 2)), Some(PivotSpot::ColumnNames(Some(note))));
    let first = p.spot(at(7, 1)).unwrap();
    assert_eq!(first, PivotSpot::Row { line: 0, level: 0 });
    assert_eq!(p.labelled(first), Some((region, text("East").value)));
    assert_eq!(p.folds(first), Some(false));
    let second = p.spot(at(8, 1)).unwrap();
    assert_eq!(second, PivotSpot::Row { line: 1, level: 1 });
    assert_eq!(p.labelled(second).unwrap().0, product);
    assert_eq!(p.folds(second), None);
    let value = PivotSpot::Value { row: 0, column: 0 };
    assert_eq!(p.spot(at(7, 2)), Some(value));
    let last = p.spot(at(p.range.bottom, 1)).unwrap();
    assert_eq!(p.labelled(last), None);

    // A column for each field.
    let wb = with("rows=Region,Product\tvalues=Sum:Amount\topts=tabular");
    let p = pivot(&wb);
    let names = |f| Some(PivotSpot::RowNames(Some(PivotAxis::Field(f))));
    assert_eq!(p.spot(at(5, 1)), names(region));
    assert_eq!(p.spot(at(5, 2)), names(product));
    assert_eq!(p.folds(PivotSpot::Row { line: 0, level: 0 }), Some(false));
    assert_eq!(p.folds(PivotSpot::Row { line: 0, level: 1 }), None);
    // The region stands on its first line only, and so does its box.
    assert_eq!(p.folds(PivotSpot::Row { line: 1, level: 0 }), None);
}

#[test]
fn folding_leaves_one_line() {
    let mut wb = with("rows=Region,Product\tvalues=Sum:Amount");
    let mut p = pivot(&wb).clone();
    let lines = p.layout.rows.len();
    let (f, item) = p.labelled(PivotSpot::Row { line: 0, level: 0 }).unwrap();
    p.fold(f, &item, true);
    let update = update_pivot(&wb, 1, p, show).unwrap();
    apply(&mut wb, &update.ops);
    let mut p = pivot(&wb).clone();
    assert!(p.layout.rows.len() < lines);
    assert_eq!(p.folds(PivotSpot::Row { line: 0, level: 0 }), Some(true));
    p.fold(f, &item, false);
    let update = update_pivot(&wb, 1, p, show).unwrap();
    apply(&mut wb, &update.ops);
    assert_eq!(pivot(&wb).layout.rows.len(), lines);
}

#[test]
fn fields_go_where_they_belong() {
    let wb = data();
    let mut p = new_pivot(&wb, "Data!$A$1:$G$61", at(5, 1)).unwrap();
    let (region, product, day, amount) = (0, 1, 2, 4);
    p.place_field(region, false);
    p.place_field(amount, false);
    assert_eq!(names(&p, &p.rows), ["Region"]);
    assert_eq!(p.values[0].name, "Sum of Amount");
    assert!(p.uses(region) && p.uses(amount) && !p.uses(product));
    // Dates of more than one year.
    p.place_field(day, false);
    assert_eq!(
        names(&p, &p.rows),
        ["Region", "Years (Date)", "Quarters (Date)", "Months (Date)"]
    );
    p.drop_field(region);
    p.drop_field(amount);
    assert!(p.values.is_empty());
    assert_eq!(p.rows.len(), 3);
}

#[test]
fn fields_move_between_the_areas() {
    let wb = data();
    let mut p = new_pivot(&wb, "Data!$A$1:$G$61", at(5, 1)).unwrap();
    let put = |p: &mut Pivot, f, area, i| p.put_field(f, area, i, false);
    put(&mut p, 0, PivotArea::Rows, 0);
    put(&mut p, 1, PivotArea::Rows, 0);
    put(&mut p, 6, PivotArea::Rows, 1);
    assert_eq!(names(&p, &p.rows), ["Product", "Note", "Region"]);
    // Before the last one, and behind it.
    put(&mut p, 1, PivotArea::Rows, 2);
    assert_eq!(names(&p, &p.rows), ["Note", "Product", "Region"]);
    put(&mut p, 6, PivotArea::Rows, 3);
    assert_eq!(names(&p, &p.rows), ["Product", "Region", "Note"]);
    put(&mut p, 6, PivotArea::Columns, 0);
    put(&mut p, 0, PivotArea::Filters, 9);
    assert_eq!(names(&p, &p.rows), ["Product"]);
    assert_eq!(
        (names(&p, &p.cols), p.filters.clone()),
        (vec!["Note".to_owned()], vec![0])
    );

    // The names of the values have a place as soon as there are two.
    put(&mut p, 4, PivotArea::Values, 0);
    put(&mut p, 4, PivotArea::Values, 0);
    assert_eq!(names(&p, &p.cols), ["Note", "*"]);
    assert_eq!(p.values[0].name, "Sum of Amount2");
    p.values[0].summary = Summary::Count;
    p.fields[1].sort.by_value = Some(0);
    p.move_value(0, 2);
    assert_eq!(p.values[1].summary, Summary::Count);
    assert_eq!(p.fields[1].sort.by_value, Some(1));
    p.put_values(true, 0);
    assert_eq!(
        (names(&p, &p.rows), names(&p, &p.cols)),
        (
            vec!["*".to_owned(), "Product".to_owned()],
            vec!["Note".to_owned()]
        )
    );
    p.remove_at(PivotArea::Values, 0);
    assert_eq!(names(&p, &p.rows), ["Product"]);
    assert_eq!(p.fields[1].sort.by_value, Some(0));
    p.remove_at(PivotArea::Values, 0);
    assert_eq!(p.fields[1].sort.by_value, None);
}

#[test]
fn a_filter_for_one_item_is_a_choice() {
    let wb = data();
    let mut p = new_pivot(&wb, "Data!$A$1:$G$61", at(5, 1)).unwrap();
    p.put_field(0, PivotArea::Filters, 0, false);
    let items = p.items(0, false);
    let (first, rest) = items.split_first().unwrap();
    p.show_only(0, rest.to_vec(), items.len(), false);
    assert_eq!(p.fields[0].chosen.as_ref(), Some(first));
    assert!(p.shows(0, first) && !p.shows(0, &rest[0]));
    // On the rows the others are hidden.
    p.put_field(0, PivotArea::Rows, 0, false);
    assert_eq!(p.fields[0].chosen, None);
    assert_eq!(p.fields[0].hidden.len(), rest.len());
    p.show_only(0, Vec::new(), items.len(), false);
    assert!(rest.iter().all(|v| p.shows(0, v)));
}
