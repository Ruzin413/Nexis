//! What the model is shown of a workbook before it asks: all of a small one,
//! which saves a round of reading, or the cells around the selection.

use ed_formula::column_name;
use ed_model::sheet::{Cell, CellRange, CellRef, CellValue, Sheet, Workbook};
use serde_json::{Map, Value, json};

use crate::address::{Range, area_name, cell_name, range_name};
use crate::cell_format::formats_json;
use crate::tools::{cells_in, clip, has_content, used_extent, value_json};

/// A file with at most this much text is sent whole.
pub(crate) const SMALL_CHARS: usize = 8_000;
/// And a workbook also has at most this many filled cells.
pub(crate) const SMALL_CELLS: usize = 600;
const SMALL_SHEETS: usize = 20;
const MAX_FORMATS: usize = 60;
const MAX_LISTED: usize = 50;
/// Cells shown around the selection of a larger workbook.
const AROUND_CELLS: usize = 200;
const AROUND_ROWS: u32 = 5;
const AROUND_TEXT: usize = 200;

/// Every sheet with its cells, formats and widths; `None` for a workbook
/// that is not small.
pub(crate) fn workbook_json(wb: &Workbook, active: usize) -> Option<Value> {
    if wb.sheets.len() > SMALL_SHEETS {
        return None;
    }
    let (mut cells, mut chars) = (0, 0);
    for sheet in &wb.sheets {
        for cell in sheet.cells.values().filter(|c| has_content(c)) {
            cells += 1;
            if let CellValue::Text(t) = &cell.value {
                chars += t.chars().take(SMALL_CHARS + 1).count();
            }
            chars += cell.formula.as_ref().map_or(0, |f| f.len());
            if cells > SMALL_CELLS || chars > SMALL_CHARS {
                return None;
            }
        }
    }
    let sheets: Vec<Value> = wb.sheets.iter().map(|s| sheet_json(wb, s)).collect();
    let mut out = json!({"sheets": sheets});
    if let Some(sheet) = wb.sheets.get(active) {
        out["active_sheet"] = json!(sheet.name);
    }
    let names = wb.names.iter().filter(|n| !n.hidden).take(MAX_LISTED);
    let names: Map<String, Value> = names
        .map(|n| (n.name.clone(), json!(format!("={}", n.formula))))
        .collect();
    if !names.is_empty() {
        out["names"] = Value::Object(names);
    }
    Some(out)
}

fn sheet_json(wb: &Workbook, sheet: &Sheet) -> Value {
    let mut out = json!({"name": sheet.name});
    let mut add = |name: &str, value: Value| out[name] = value;
    match used_extent(sheet) {
        None => add("empty", json!(true)),
        Some((first, last)) => {
            add("used_range", json!(area_name(first, last)));
            let cells = sheet.cells.iter().map(|(at, cell)| (*at, cell));
            add("rows", rows_json(cells, usize::MAX));
        }
    }
    let formats = formats_json(wb, sheet, MAX_FORMATS);
    if formats.as_array().is_some_and(|f| !f.is_empty()) {
        add("formats", formats);
    }
    let widths = sheet.col_widths.iter().take(MAX_LISTED);
    let widths: Map<String, Value> = widths
        .map(|(col, width)| (column_name(*col), json!(width.round())))
        .collect();
    if !widths.is_empty() {
        add("column_widths", Value::Object(widths));
    }
    if !sheet.merges.is_empty() {
        let all = sheet.merges.iter().take(MAX_LISTED).map(cell_range_name);
        add("merged", all.collect());
    }
    if sheet.frozen.rows > 0 || sheet.frozen.cols > 0 {
        let frozen = json!({"rows": sheet.frozen.rows, "columns": sheet.frozen.cols});
        add("frozen", frozen);
    }
    if let Some(filter) = &sheet.filter {
        add("filter", json!(cell_range_name(&filter.range)));
    }
    let charts = crate::tools::chart::charts_json(sheet);
    if !charts.is_empty() {
        add("charts", json!(charts));
    }
    for (name, count) in [
        ("conditional_formats", sheet.rules.len()),
        ("data_validations", sheet.validations.len()),
        ("drawings", sheet.drawings.len() - charts.len()),
        ("comments", sheet.comments.len()),
    ] {
        if count > 0 {
            add(name, json!(count));
        }
    }
    out
}

pub(crate) fn cell_range_name(range: &CellRange) -> String {
    let at = |row, col| CellRef { row, col };
    area_name(at(range.top, range.left), at(range.bottom, range.right))
}

/// Filled cells row by row: `{"row": 2, "A": "Rent", "B": 1200}`, formulas
/// with their value.
fn rows_json<'c>(cells: impl Iterator<Item = (CellRef, &'c Cell)>, chars: usize) -> Value {
    let mut rows: Vec<Value> = Vec::new();
    let mut last = None;
    for (at, cell) in cells.filter(|(_, c)| has_content(c)) {
        if last != Some(at.row) {
            rows.push(json!({"row": at.row + 1}));
            last = Some(at.row);
        }
        let mut value = value_json(&cell.value, chars);
        if let Some(f) = &cell.formula {
            value = json!({"formula": format!("={f}"), "value": value});
        }
        if let Some(row) = rows.last_mut() {
            row[column_name(at.col)] = value;
        }
    }
    Value::Array(rows)
}

/// The cells selected in a larger workbook and those in the rows around
/// them; `None` where there are none.
pub(crate) fn around_json(wb: &Workbook, selected: &Range) -> Option<Value> {
    let sheet = wb.sheets.get(selected.sheet)?;
    let extent = used_extent(sheet)?;
    let near = Range {
        first: CellRef {
            row: selected.first.row.saturating_sub(AROUND_ROWS),
            col: 0,
        },
        last: CellRef {
            row: selected.last.row.saturating_add(AROUND_ROWS),
            col: u32::MAX,
        },
        ..*selected
    };
    let area = clip(&near, extent)?;
    let cells = cells_in(sheet, &area).filter(|(_, c)| has_content(c));
    let mut cells: Vec<(CellRef, &Cell)> = cells.take(AROUND_CELLS + 1).collect();
    let mut out = Map::new();
    if cells.len() > AROUND_CELLS {
        cells.pop();
        let last = cells.last().map(|(at, _)| cell_name(*at));
        out.insert("shown_up_to".into(), json!(last));
    }
    if cells.is_empty() {
        return None;
    }
    out.insert("range".into(), json!(range_name(wb, &area)));
    out.insert("rows".into(), rows_json(cells.into_iter(), AROUND_TEXT));
    Some(Value::Object(out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_model::sheet::Style;

    fn book(cells: &[(u32, u32, CellValue, Option<&str>)]) -> Workbook {
        let mut sheet = Sheet {
            name: "Budget".into(),
            ..Sheet::default()
        };
        for (row, col, value, formula) in cells {
            let cell = Cell {
                value: value.clone(),
                formula: formula.map(Into::into),
                ..Cell::default()
            };
            let at = CellRef {
                row: *row,
                col: *col,
            };
            sheet.cells.insert(at, cell);
        }
        Workbook {
            sheets: vec![sheet],
            styles: vec![Style::default()],
            ..Workbook::default()
        }
    }

    #[test]
    fn a_small_workbook_is_shown_whole() {
        let mut wb = book(&[
            (0, 0, CellValue::Text("किराया".into()), None),
            (0, 1, CellValue::Number(1200.0), None),
            (3, 1, CellValue::Number(2400.0), Some("B1*2")),
        ]);
        wb.sheets[0].col_widths.insert(0, 21.7);
        wb.sheets[0].merges.push(CellRange {
            top: 4,
            left: 0,
            bottom: 4,
            right: 2,
        });
        let shown = workbook_json(&wb, 0).unwrap();
        let expected = json!({
            "active_sheet": "Budget",
            "sheets": [{
                "name": "Budget",
                "used_range": "A1:B4",
                "rows": [
                    {"row": 1, "A": "किराया", "B": 1200},
                    {"row": 4, "B": {"formula": "=B1*2", "value": 2400}},
                ],
                "column_widths": {"A": 22.0},
                "merged": ["A5:C5"],
            }],
        });
        assert_eq!(shown, expected);
    }

    #[test]
    fn a_larger_workbook_is_not() {
        let numbers = |n: u32| -> Vec<_> {
            let cell = |i| (i / 10, i % 10, CellValue::Number(1.0), None);
            (0..n).map(cell).collect()
        };
        assert!(workbook_json(&book(&numbers(600)), 0).is_some());
        assert!(workbook_json(&book(&numbers(601)), 0).is_none());
        let text = |n: usize| book(&[(0, 0, CellValue::Text("क".repeat(n)), None)]);
        assert!(workbook_json(&text(8_000), 0).is_some());
        assert!(workbook_json(&text(8_001), 0).is_none());
    }

    #[test]
    fn rows_around_the_selection() {
        let cells: Vec<_> = (0..1000)
            .map(|row| (row, 2, CellValue::Number(f64::from(row)), None))
            .collect();
        let wb = book(&cells);
        let at = |first, last| Range {
            sheet: 0,
            first: CellRef { row: first, col: 0 },
            last: CellRef { row: last, col: 0 },
        };
        let shown = around_json(&wb, &at(99, 99)).unwrap();
        assert_eq!(shown["range"], "Budget!C95:C105");
        assert_eq!(shown["rows"].as_array().unwrap().len(), 11);
        assert_eq!(shown["rows"][0], json!({"row": 95, "C": 94}));
        let shown = around_json(&wb, &at(0, 1_048_575)).unwrap();
        assert_eq!(shown["rows"].as_array().unwrap().len(), 200);
        assert_eq!(shown["shown_up_to"], "C200");
        assert_eq!(around_json(&wb, &at(5000, 5000)), None);
    }
}
