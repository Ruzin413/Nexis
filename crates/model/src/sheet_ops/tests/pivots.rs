use std::collections::BTreeMap;
use std::fmt::Write;

use super::*;
use crate::sheet::looks::tests::compare;
use crate::sheet::{
    HAlign, LineKind, PivotAxis, PivotField, PivotForm, PivotGroup, PivotSort, PivotValue, ShowAs,
    Summary, Table, TableColumn, TableLooks, Theme,
};

mod edit;

/// Only the number format of the dates here.
fn show(value: &CellValue, format: &str, _: bool) -> String {
    match value {
        CellValue::Number(n) if format == "yyyy-mm-dd" => day(*n as u32),
        CellValue::Number(n) => n.to_string(),
        other => format!("{other:?}"),
    }
}

/// The date of a serial number after 2020.
fn day(serial: u32) -> String {
    let (mut left, mut year, mut month) = (serial - 43_831, 2020, 0);
    loop {
        let leap = u32::from(year % 4 == 0);
        let days = [31, 28 + leap, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][month];
        if left < days {
            return format!("{year}-{:02}-{:02}", month + 1, left + 1);
        }
        left -= days;
        month = (month + 1) % 12;
        year += u32::from(month == 0);
    }
}

fn value(text: &str) -> CellValue {
    match text.split_once(':') {
        Some(("n" | "d", n)) => CellValue::Number(n.parse().unwrap()),
        Some(("b", b)) => CellValue::Bool(b == "TRUE"),
        Some(("s", t)) => CellValue::Text(t.to_owned()),
        Some(("e", t)) => CellValue::Error(t.to_owned()),
        _ if text.is_empty() => CellValue::Empty,
        _ => CellValue::Text(text.to_owned()),
    }
}

/// The records Excel was given on `Data`, and an empty sheet `Pivot`.
fn data() -> Workbook {
    let mut wb = Workbook {
        sheets: vec![sheet("Data", vec![]), sheet("Pivot", vec![])],
        styles: vec![
            Style::default(),
            Style {
                number_format: "yyyy-mm-dd".to_owned(),
                ..Style::default()
            },
        ],
        ..Workbook::default()
    };
    let text = include_str!("../../../tests/data/pivot-source.tsv");
    for (row, line) in (0..).zip(text.lines()) {
        for (col, v) in (0..).zip(line.split('\t')).filter(|(_, v)| !v.is_empty()) {
            let cell = Cell {
                value: value(v),
                style: StyleId(u32::from(v.starts_with("d:"))),
                ..Cell::default()
            };
            wb.sheets[0].cells.insert(at(row, col), cell);
        }
    }
    wb
}

fn field(p: &Pivot, name: &str) -> usize {
    let long = format!("{name} (Date)");
    let is = |f: &PivotField| f.name == name || f.name == long;
    p.fields.iter().position(is).unwrap()
}

/// Sets up what a line such as `one  rows=Region  values=Sum:Amount` asks for.
fn build(wb: &Workbook, spec: &str) -> Pivot {
    let mut p = new_pivot(wb, "Data!$A$1:$G$61", at(5, 1)).unwrap();
    let part = |name: &str| {
        let found = spec
            .split('\t')
            .find_map(|s| s.strip_prefix(name)?.strip_prefix('='));
        let list = found
            .unwrap_or_default()
            .split(',')
            .filter(|s| !s.is_empty());
        list.map(str::to_owned).collect::<Vec<_>>()
    };
    let opts = part("opts");
    if opts.iter().any(|o| o == "mqy:Date") {
        let date = field(&p, "Date");
        p.group_dates(
            date,
            &[PivotGroup::Months, PivotGroup::Quarters, PivotGroup::Years],
        );
    }
    let axis = |p: &Pivot, name| -> Vec<PivotAxis> {
        let fields = part(name);
        fields
            .iter()
            .map(|f| PivotAxis::Field(field(p, f)))
            .collect()
    };
    p.rows = axis(&p, "rows");
    p.cols = axis(&p, "cols");
    for f in part("filters") {
        let (name, chosen) = f.split_once(':').unwrap_or((&f, ""));
        let i = field(&p, name);
        p.filters.insert(0, i);
        if !chosen.is_empty() {
            p.fields[i].chosen = Some(CellValue::Text(chosen.to_owned()));
        }
    }
    for v in part("values") {
        let mut v = v.split(':');
        let word = v.next().unwrap();
        let name = v.next().unwrap();
        let summary = match word {
            "Sum" => Summary::Sum,
            "Count" => Summary::Count,
            "Average" => Summary::Average,
            "Max" => Summary::Max,
            "Min" => Summary::Min,
            "Product" => Summary::Product,
            "CountNumbers" => Summary::CountNumbers,
            "StdDev" => Summary::StdDev,
            "StdDevP" => Summary::StdDevP,
            "Var" => Summary::Var,
            "VarP" => Summary::VarP,
            other => panic!("{other}"),
        };
        let show = match v.next() {
            None => ShowAs::Value,
            Some("PercentOfTotal") => ShowAs::PercentOfTotal,
            Some("PercentOfRow") => ShowAs::PercentOfRow,
            Some("PercentOfColumn") => ShowAs::PercentOfColumn,
            other => panic!("{other:?}"),
        };
        p.values.push(PivotValue {
            field: field(&p, name),
            name: format!("{word} of {name}"),
            summary,
            show,
            number_format: None,
        });
    }
    let (mut on_rows, mut place) = (false, None);
    for o in &opts {
        let (word, rest) = o.split_once(':').unwrap_or((o, ""));
        let (name, arg) = rest.split_once(':').unwrap_or((rest, ""));
        let item = || CellValue::Text(arg.to_owned());
        match word {
            "mqy" => {}
            "tabular" => p.form = PivotForm::Tabular,
            "outline" => p.form = PivotForm::Outline,
            "valuesonrows" => on_rows = true,
            "valuesfirst" => place = Some(0),
            "valuessecond" => place = Some(1),
            "norowtotal" => p.row_total = false,
            "nocoltotal" => p.col_total = false,
            word => {
                let i = field(&p, name);
                let f = &mut p.fields[i];
                match word {
                    "steps" => {
                        let mut n = arg.split(':').map(|n| n.parse::<f64>().ok());
                        f.group = PivotGroup::Steps {
                            start: n.next().unwrap(),
                            end: n.next().unwrap(),
                            step: n.next().unwrap().unwrap(),
                        };
                    }
                    "hide" => f.hidden.push(item()),
                    "nosub" => f.subtotal = false,
                    "collapse" => f.collapsed.push(item()),
                    "desc" => {
                        f.sort = PivotSort {
                            descending: true,
                            by_value: arg.parse().ok(),
                        }
                    }
                    other => panic!("{other}"),
                }
            }
        }
    }
    if p.values.len() > 1 {
        let axis = if on_rows { &mut p.rows } else { &mut p.cols };
        axis.insert(place.unwrap_or(axis.len()), PivotAxis::Values);
    }
    p
}

fn name_of(p: CellRef) -> String {
    let (mut col, mut name) = (p.col + 1, String::new());
    while col > 0 {
        name.insert(0, char::from(b'A' + ((col - 1) % 26) as u8));
        col = (col - 1) / 26;
    }
    format!("{name}{}", p.row + 1)
}

fn address(r: CellRange) -> String {
    let (a, b) = (at(r.top, r.left), at(r.bottom, r.right));
    format!("{}:{}", name_of(a), name_of(b))
}

fn close(a: &CellValue, b: &CellValue) -> bool {
    match (a, b) {
        (CellValue::Number(a), CellValue::Number(b)) => {
            (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1e-3)
        }
        _ => a == b,
    }
}

/// Every pivot table of the file as Excel shows it: places, words, numbers,
/// number formats and indents.
#[test]
fn as_excel_shows_them() {
    let wb = data();
    let text = include_str!("../../../tests/data/pivots.tsv");
    let mut wrong = String::new();
    let mut count = 0;
    for block in text.split("\n# ") {
        let mut lines = block.lines();
        let spec = lines.next().unwrap();
        if !spec.contains('=') {
            continue;
        }
        count += 1;
        let pivot = build(&wb, spec);
        let update = match update_pivot(&wb, 1, pivot, show) {
            Ok(u) => u,
            Err(e) => {
                writeln!(wrong, "{spec}: {e}").unwrap();
                continue;
            }
        };
        assert!(!update.overwrites);
        let (mut new, mut h) = (wb.clone(), History::new());
        h.apply_ops(&mut new, "pivot", &update.ops).unwrap();
        new.check_limits().unwrap();
        let p = &new.sheets[1].pivots[0];
        let mut found = Vec::new();
        let ranges: Vec<&str> = lines.next().unwrap().split('\t').collect();
        if ranges[1..] != [address(p.range), address(p.full_range())] {
            let (a, b) = (address(p.range), address(p.full_range()));
            found.push(format!("range {a} {b}, not {ranges:?}"));
        }
        let mut cells: BTreeMap<String, &Cell> = new.sheets[1]
            .cells
            .iter()
            .map(|(at, c)| (name_of(*at), c))
            .collect();
        for line in lines {
            let mut parts = line.split('\t');
            let place = parts.next().unwrap();
            let want = value(parts.next().unwrap());
            let format = parts.next().unwrap_or_default();
            let indent: u32 = parts.next().unwrap_or_default().parse().unwrap_or(0);
            let Some(cell) = cells.remove(place) else {
                found.push(format!("{place} should be {want:?}"));
                continue;
            };
            if !close(&cell.value, &want) {
                found.push(format!("{place} is {:?}, not {want:?}", cell.value));
            }
            let style = &new.styles[cell.style.0 as usize];
            // Excel formats the words of totals like the dates above them.
            let words = matches!(want, CellValue::Text(_)) && format == "yyyy-mm-dd";
            if (!words && style.number_format != format) || style.indent != indent {
                let is = (&style.number_format, style.indent);
                found.push(format!(
                    "{place} looks like {is:?}, not {:?}",
                    (format, indent)
                ));
            }
        }
        found.extend(
            cells
                .iter()
                .map(|(at, c)| format!("{at} should be empty: {:?}", c.value)),
        );
        if !found.is_empty() {
            let few: Vec<_> = found.iter().take(6).collect();
            writeln!(wrong, "{spec}: {} {few:#?}", found.len()).unwrap();
        }
        assert!(h.undo(&mut new).unwrap());
        assert_eq!(new, wb);
    }
    assert!(count > 60, "{count}");
    assert!(wrong.is_empty(), "{wrong}");
}

fn apply(wb: &mut Workbook, ops: &[SheetOp]) {
    let before = wb.clone();
    let mut h = History::new();
    h.apply_ops(wb, "pivot", ops).unwrap();
    wb.check_limits().unwrap();
    let done = wb.clone();
    assert!(h.undo(wb).unwrap());
    assert_eq!(*wb, before);
    assert!(h.redo(wb).unwrap());
    assert_eq!(*wb, done);
}

fn with(spec: &str) -> Workbook {
    let mut wb = data();
    let update = update_pivot(&wb, 1, build(&wb, spec), show).unwrap();
    apply(&mut wb, &update.ops);
    wb
}

fn number(wb: &Workbook, row: u32, col: u32) -> f64 {
    match wb.sheets[1].cells.get(&at(row, col)).map(|c| &c.value) {
        Some(CellValue::Number(n)) => *n,
        other => panic!("{other:?}"),
    }
}

#[test]
fn refresh_reads_the_data_again() {
    let mut wb = with("rows=Region\tvalues=Sum:Amount");
    let same = refresh_pivot(&wb, 1, 1, show).unwrap();
    assert_eq!(same.ops.len(), 1, "only the pivot table itself");
    // East becomes an item of its own that sorts before the others.
    let sum = number(&wb, 6, 2);
    wb.sheets[0].cells.insert(at(3, 0), text("Centre"));
    let update = refresh_pivot(&wb, 1, 1, show).unwrap();
    apply(&mut wb, &update.ops);
    assert_eq!(wb.sheets[1].cells[&at(6, 1)].value, text("Centre").value);
    assert_eq!(number(&wb, 6, 2), 92.56);
    assert!((number(&wb, 7, 2) - (sum - 92.56)).abs() < 1e-9);
    assert_eq!(address(wb.sheets[1].pivots[0].range), "B6:C13");
    // And back: the last row is cleared.
    wb.sheets[0].cells.insert(at(3, 0), text("East"));
    let update = refresh_pivot(&wb, 1, 1, show).unwrap();
    apply(&mut wb, &update.ops);
    assert_eq!(wb.sheets[1].cells.get(&at(12, 1)), None);
}

fn text_cell(s: &str) -> Cell {
    text(s)
}

fn text(s: &str) -> Cell {
    Cell {
        value: CellValue::Text(s.to_owned()),
        ..Cell::default()
    }
}

#[test]
fn formatting_follows_the_items() {
    let mut wb = with("rows=Region\tvalues=Sum:Amount");
    let ops = [
        SheetOp::AddStyle(Style {
            bold: true,
            number_format: "0.0".to_owned(),
            ..Style::default()
        }),
        SheetOp::SetStyle {
            sheet: 1,
            at: at(6, 2),
            style: StyleId(wb.styles.len() as u32),
        },
    ];
    apply(&mut wb, &ops);
    wb.sheets[0].cells.insert(at(1, 0), text("Centre"));
    let update = refresh_pivot(&wb, 1, 1, show).unwrap();
    apply(&mut wb, &update.ops);
    let bold = |row| wb.styles[wb.sheets[1].cells[&at(row, 2)].style.0 as usize].bold;
    assert_eq!((bold(6), bold(7), bold(8)), (false, true, false));
}

#[test]
fn fields_follow_their_columns() {
    let mut wb = with("rows=Region,Years\tvalues=Sum:Amount,Sum:Units\topts=mqy:Date");
    // Another column in front, and Units gets another name.
    let sheet = &mut wb.sheets[0];
    let cells = std::mem::take(&mut sheet.cells);
    sheet.cells = cells
        .into_iter()
        .map(|(p, c)| (at(p.row, p.col + 1), c))
        .collect();
    for row in 0..61 {
        let first = if row == 0 { text("New") } else { num(1.0) };
        sheet.cells.insert(at(row, 0), first);
    }
    sheet.cells.insert(at(0, 4), text("Pieces"));
    let update = refresh_pivot(&wb, 1, 1, show).unwrap();
    apply(&mut wb, &update.ops);
    let p = &wb.sheets[1].pivots[0];
    let names: Vec<&str> = p.fields.iter().map(|f| f.name.as_str()).collect();
    // The range has seven columns still, so Note is outside.
    let want = [
        "New",
        "Region",
        "Product",
        "Date",
        "Pieces",
        "Amount",
        "Code",
        "Months (Date)",
        "Quarters (Date)",
        "Years (Date)",
    ];
    assert_eq!(names, want);
    assert_eq!(p.rows, [PivotAxis::Field(1), PivotAxis::Field(9)]);
    assert_eq!(p.fields[9].base, Some(3));
    let values: Vec<_> = p
        .values
        .iter()
        .map(|v| (v.field, v.name.as_str()))
        .collect();
    assert_eq!(values, [(5, "Sum of Amount")]);
}

#[test]
fn the_source_can_be_a_table_or_a_name() {
    let mut wb = data();
    let mut table = Table {
        id: 1,
        name: "Sales".to_owned(),
        range: range(0, 0, 60, 6),
        ..Table::default()
    };
    table.header = true;
    for name in [
        "Region", "Product", "Date", "Units", "Amount", "Code", "Note",
    ] {
        table.columns.push(TableColumn {
            id: table.columns.len() as u32 + 1,
            name: name.to_owned(),
            ..TableColumn::default()
        });
    }
    wb.sheets[0].tables.push(table);
    wb.names.push(defined("Everything", None, "Data!$A:$G"));
    wb.names.push(defined("Loop", None, "Loop"));
    for source in [
        "Sales",
        "sales",
        "Everything",
        "'Data'!A1:G61",
        "data!$A$1:$G$2000",
    ] {
        let mut p = new_pivot(&wb, source, at(0, 0)).unwrap();
        p.rows = vec![PivotAxis::Field(0)];
        p.add_value(4);
        p.add_value(0);
        p.cols = vec![PivotAxis::Values];
        assert_eq!(p.values[1].name, "Count of Region");
        let update = update_pivot(&wb, 1, p, show).unwrap();
        let mut wb = wb.clone();
        apply(&mut wb, &update.ops);
        let cells = &wb.sheets[1].cells;
        assert_eq!(cells[&at(0, 1)].value, text("Sum of Amount").value);
        assert!((number(&wb, 6, 1) - 28_094.89).abs() < 1e-6, "{source}");
        assert_eq!(number(&wb, 6, 2), 59.0);
    }
    for source in [
        "",
        "Loop",
        "Nothing",
        "Gone!A1:B2",
        "Data!$A$1:$G$1",
        "Data!$A$1:$H$9",
    ] {
        assert!(new_pivot(&wb, source, at(0, 0)).is_err(), "{source}");
    }
}

#[test]
fn refuses_what_is_in_the_way() {
    let mut wb = with("rows=Region\tvalues=Sum:Amount");
    let second = build(&wb, "rows=Region\tvalues=Sum:Amount");
    assert_eq!((second.id, second.name.as_str()), (2, "PivotTable2"));
    assert!(update_pivot(&wb, 1, second.clone(), show).is_err());
    let mut beside = second.clone();
    beside.range = range(5, 4, 5, 4);
    wb.sheets[1].cells.insert(at(7, 5), num(1.0));
    let update = update_pivot(&wb, 1, beside.clone(), show).unwrap();
    assert!(update.overwrites);
    beside.name = "pivottable1".to_owned();
    assert!(update_pivot(&wb, 1, beside, show).is_err());
    let mut outside = second.clone();
    outside.range = range(MAX_ROWS - 3, 4, MAX_ROWS - 3, 4);
    assert!(update_pivot(&wb, 1, outside, show).is_err());
    let mut locked = wb.sheets[1].pivots[0].clone();
    locked.locked = Some("Calculated fields".to_owned());
    assert!(update_pivot(&wb, 1, locked, show).is_err());
    let mut twice = second;
    twice.cols = twice.rows.clone();
    twice.range = range(5, 8, 5, 8);
    assert!(update_pivot(&wb, 1, twice, show).is_err());

    let ops = remove_pivot(&wb, 1, 1).unwrap();
    apply(&mut wb, &ops);
    assert!(wb.sheets[1].pivots.is_empty());
    assert_eq!(wb.sheets[1].cells.len(), 1);
}

#[test]
fn refresh_all_goes_on_after_one_that_fails() {
    let mut wb = with("rows=Region\tvalues=Sum:Amount");
    let mut other = build(&wb, "rows=Product\tvalues=Sum:Units");
    other.range = range(5, 5, 5, 5);
    let update = update_pivot(&wb, 1, other, show).unwrap();
    apply(&mut wb, &update.ops);
    wb.sheets[1].pivots[0].source = "Gone".to_owned();
    wb.sheets[0].cells.insert(at(1, 3), num(1_000.0));
    let before = number(&wb, 12, 6);
    let (update, refused) = refresh_all(&wb, show);
    apply(&mut wb, &update.ops);
    assert_eq!(number(&wb, 12, 6), before + 998.0);
    let refused: Vec<&str> = refused.iter().map(|r| r.0.as_str()).collect();
    assert_eq!(refused, ["PivotTable1"]);
}

/// The lines are what files and the painting of a pivot table go by.
#[test]
fn lines_tell_what_they_are_for() {
    let wb = with("rows=Region,Product\tvalues=Sum:Amount\topts=collapse:Region:East");
    let layout = &wb.sheets[1].pivots[0].layout;
    assert_eq!((layout.header_rows, layout.header_cols), (1, 1));
    let kinds: Vec<_> = layout
        .rows
        .iter()
        .map(|l| (l.kind, l.items.len()))
        .collect();
    assert_eq!(
        kinds[..3],
        [
            (LineKind::Group, 1),
            (LineKind::Group, 1),
            (LineKind::Item, 2)
        ]
    );
    assert_eq!(kinds.last(), Some(&(LineKind::GrandTotal, 0)));
    let style = wb.styles[wb.sheets[1].cells[&at(8, 1)].style.0 as usize].clone();
    assert_eq!((style.h_align, style.indent), (HAlign::Left, 1));
}

/// Groups of numbers, as Excel makes them: the last one ends with the last
/// number when the steps come out even.
#[test]
fn groups_of_numbers() {
    let all = |from: i32, to: i32| -> Vec<f64> { (from..=to).map(f64::from).collect() };
    for (numbers, start, end, step, want, last) in [
        (
            all(1, 41),
            None,
            None,
            10.0,
            "1-10=10 11-20=10 21-30=10 31-41=11",
            ">41",
        ),
        (
            all(1, 40),
            None,
            None,
            10.0,
            "1-10=10 11-20=10 21-30=10 31-40=10",
            ">41",
        ),
        (
            all(0, 41),
            None,
            None,
            10.0,
            "0-9=10 10-19=10 20-29=10 30-39=10 40-49=2",
            ">50",
        ),
        (
            all(-5, 55),
            Some(0.0),
            Some(40.0),
            10.0,
            "<0=5 0-9=10 10-19=10 20-29=10 30-40=11 >40=15",
            ">40",
        ),
        (
            all(-5, 55),
            Some(0.0),
            Some(39.0),
            10.0,
            "<0=5 0-9=10 10-19=10 20-29=10 30-39=10 >40=16",
            ">40",
        ),
        (
            all(-5, 55),
            Some(0.0),
            Some(41.0),
            10.0,
            "<0=5 0-9=10 10-19=10 20-29=10 30-39=10 40-49=2 >50=14",
            ">50",
        ),
        (all(1, 3), None, None, 1.0, "1-1=1 2-3=2", ">3"),
        (vec![1.0, 1.5, 4.0], None, None, 1.0, "1-2=2 3-4=1", ">4"),
        (
            vec![0.5, 1.0, 2.5],
            None,
            None,
            1.0,
            "0.5-1.5=2 1.5-2.5=1",
            ">2.5",
        ),
        (vec![0.0, 10.0], None, None, 10.0, "0-10=2", ">10"),
        (vec![5.0, 5.0], None, None, 10.0, "5-14=2", ">15"),
    ] {
        let mut wb = data();
        wb.sheets[0].cells.clear();
        wb.sheets[0].cells.insert(at(0, 0), text_cell("N"));
        for (row, n) in (1..).zip(&numbers) {
            wb.sheets[0].cells.insert(at(row, 0), num(*n));
        }
        let source = format!("Data!$A$1:$A${}", numbers.len() + 1);
        let mut p = new_pivot(&wb, &source, at(0, 0)).unwrap();
        p.fields[0].group = PivotGroup::Steps { start, end, step };
        assert_eq!(p.groups(0, false).last().unwrap().1, last, "{want}");
        p.rows = vec![PivotAxis::Field(0)];
        p.add_value(0);
        p.values[0].summary = Summary::Count;
        let update = update_pivot(&wb, 1, p, show).unwrap();
        apply(&mut wb, &update.ops);
        let cell = |row, col| match &wb.sheets[1].cells[&at(row, col)].value {
            CellValue::Text(t) => t.clone(),
            other => match other {
                CellValue::Number(n) => n.to_string(),
                other => format!("{other:?}"),
            },
        };
        let rows = wb.sheets[1].pivots[0].range.bottom;
        let shown: Vec<String> = (1..rows)
            .map(|row| format!("{}={}", cell(row, 0), cell(row, 1)))
            .collect();
        assert_eq!(shown.join(" "), want);
    }
}

/// The colours and lines of pivot tables with several styles.
#[test]
fn pivots_look_as_in_excel() {
    let text = include_str!("../../../tests/data/pivot-looks.txt");
    let mut blocks = text.split("\n# ");
    let head: Vec<&str> = blocks.next().unwrap().lines().collect();
    let mut wb = data();
    let rows = [
        "F A B C X Y V",
        "f a1 b1 c1 x1 y1 1",
        "f a1 b1 c2 x1 y2 2",
        "f a1 b2 c1 x2 y1 3",
        "f a2 b1 c1 x2 y2 4",
        "f a2 b2 c1 x1 y1 5",
        "f a2 b2 c2 x2 y1 6",
    ];
    wb.sheets[0].cells.clear();
    for (r, line) in (0..).zip(rows) {
        for (c, word) in (0..).zip(line.split(' ')) {
            let cell = word.parse().map_or_else(|_| text_cell(word), num);
            wb.sheets[0].cells.insert(at(r, c), cell);
        }
    }
    let mut made = Vec::new();
    for line in head.iter().filter_map(|l| l.strip_prefix("conf\t")) {
        let (spec, range) = line.split_once('\t').unwrap().1.split_once('\t').unwrap();
        let spec: Vec<&str> = spec.split('|').collect();
        let mut p = new_pivot(&wb, "Data!$A$1:$G$7", at(5, 1)).unwrap();
        p.form = match spec[0] {
            "compact" => PivotForm::Compact,
            "outline" => PivotForm::Outline,
            _ => PivotForm::Tabular,
        };
        let axis = |names: &str| -> Vec<PivotAxis> {
            let names = names.split(',').filter(|n| !n.is_empty());
            names.map(|n| PivotAxis::Field(field(&p, n))).collect()
        };
        (p.rows, p.cols) = (axis(spec[1]), axis(spec[2]));
        for _ in 0..spec[3].parse().unwrap() {
            p.add_value(6);
        }
        if p.values.len() > 1 {
            p.cols.push(PivotAxis::Values);
        }
        if !spec[4].is_empty() {
            p.filters.push(0);
        }
        let mut wb = wb.clone();
        let update = update_pivot(&wb, 1, p, show).unwrap();
        apply(&mut wb, &update.ops);
        let p = wb.sheets[1].pivots.remove(0);
        assert_eq!(address(p.full_range()), range);
        made.push(p);
    }
    let mut wrong = Vec::new();
    for block in blocks {
        let mut lines = block.lines();
        let title = lines.next().unwrap();
        let words: Vec<&str> = title.split('\t').collect();
        let mut p = made[words[2].parse::<usize>().unwrap() - 1].clone();
        p.row_stripes = words[1].starts_with('1');
        p.col_stripes = words[1].ends_with('1');
        let looks = TableLooks::new(words[0], &Theme::default()).unwrap();
        let look = |row, col| looks.pivot(&p, at(row, col));
        let corner = (p.full_range().top, p.full_range().left);
        compare(title, corner, lines, look, &mut wrong);
    }
    let few = &wrong[..60.min(wrong.len())];
    assert!(wrong.is_empty(), "{} {few:#?}", wrong.len());
}

fn any_value() -> impl Strategy<Value = CellValue> {
    prop_oneof![
        Just(CellValue::Empty),
        (0..5i32).prop_map(|n| CellValue::Number(f64::from(n) * 0.5)),
        (43_000..46_000i32).prop_map(|n| CellValue::Number(f64::from(n))),
        any::<f64>().prop_map(CellValue::Number),
        "[a-cA-C]{0,2}|क|ख".prop_map(CellValue::Text),
        any::<bool>().prop_map(CellValue::Bool),
        Just(CellValue::Error("#N/A".to_owned())),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    /// Any arrangement of any data gives a table whose grand total is that
    /// of all records, and which can be undone.
    #[test]
    fn any_arrangement_adds_up(
        records in prop::collection::vec(prop::collection::vec(any_value(), 4), 1..30),
        places in prop::collection::vec(0..4u8, 5),
        groups in prop::collection::vec(0..6u8, 4),
        form in 0..3u8,
        flags in prop::collection::vec(any::<bool>(), 8),
        two in any::<bool>(),
    ) {
        let mut wb = data();
        wb.sheets[0].cells.clear();
        for (c, name) in (0..).zip(["A", "B", "C", "D"]) {
            wb.sheets[0].cells.insert(at(0, c), text(name));
        }
        for (r, record) in (1..).zip(&records) {
            for (c, v) in (0..).zip(record) {
                wb.sheets[0].cells.insert(at(r, c), Cell { value: v.clone(), ..Cell::default() });
            }
        }
        let source = format!("Data!$A$1:$D${}", records.len() + 1);
        let mut p = new_pivot(&wb, &source, at(3, 1)).unwrap();
        for (f, g) in groups.iter().enumerate() {
            p.fields[f].group = match g {
                1 => PivotGroup::Months,
                2 => PivotGroup::Years,
                3 => PivotGroup::Days,
                4 => PivotGroup::Steps { start: Some(1.0), end: Some(9.0), step: 2.5 },
                _ => PivotGroup::None,
            };
            p.fields[f].subtotal = flags[f];
            p.fields[f].sort.descending = flags[f + 4];
        }
        p.fields[0].collapsed.push(records[0][0].clone());
        p.form = [PivotForm::Compact, PivotForm::Outline, PivotForm::Tabular][form as usize];
        let count = PivotValue {
            field: 3,
            name: "N".to_owned(),
            summary: Summary::Count,
            show: ShowAs::Value,
            number_format: None,
        };
        p.values.push(count.clone());
        if two {
            p.values.push(PivotValue { name: "V".to_owned(), summary: Summary::VarP, ..count });
        }
        for (f, place) in places.iter().enumerate() {
            let axis = match f { 4 => PivotAxis::Values, f => PivotAxis::Field(f) };
            match place {
                0 => p.rows.push(axis),
                1 => p.cols.push(axis),
                2 if f < 4 => p.filters.push(f),
                _ => {}
            }
        }
        let fit = (0..4).all(|f| p.can_group(f, false));
        let update = update_pivot(&wb, 1, p, show);
        prop_assert_eq!(update.is_ok(), fit);
        let Ok(update) = update else {
            return Ok(());
        };
        apply(&mut wb, &update.ops);
        let p = &wb.sheets[1].pivots[0];
        let any = records.iter().filter(|r| r[3] != CellValue::Empty).count();
        let layout = &p.layout;
        let last = |lines: &[crate::sheet::PivotLine]| {
            let line = lines.iter().rposition(|l| l.items.is_empty() && l.value == 0);
            line.map(|i| i as u32)
        };
        let (Some(row), Some(col)) = (last(&layout.rows), last(&layout.cols)) else {
            return Err(TestCaseError::fail("no totals"));
        };
        let total = at(p.range.top + layout.header_rows + row, p.range.left + layout.header_cols + col);
        let got = wb.sheets[1].cells.get(&total).map(|c| c.value.clone());
        let want = (any > 0).then_some(CellValue::Number(any as f64));
        prop_assert_eq!(got, want);
        let again = refresh_pivot(&wb, 1, 1, show).unwrap();
        prop_assert_eq!(again.ops.len(), 1);
    }
}

/// `python tools/check.py test ed-model -- pivots::speed --include-ignored --nocapture`
#[test]
#[ignore = "a measurement"]
fn speed() {
    let mut wb = data();
    let mut cells: Vec<(CellRef, Cell)> = Vec::new();
    for (c, name) in (0..).zip(["Region", "Product", "Date", "Units", "Amount", "Order"]) {
        cells.push((at(0, c), text(name)));
    }
    let mut n: u64 = 7;
    let mut next = |max: u64| {
        n = n
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (n >> 33) % max
    };
    for r in 1..=100_000 {
        cells.push((
            at(r, 0),
            text(["North", "South", "East", "West", "पूर्व"][next(5) as usize]),
        ));
        cells.push((at(r, 1), text(&format!("Product {}", next(200)))));
        cells.push((at(r, 2), num(44_000.0 + next(1_500) as f64)));
        cells.push((at(r, 3), num(next(50) as f64)));
        cells.push((at(r, 4), num(next(100_000) as f64 / 100.0)));
        cells.push((at(r, 5), num(f64::from(r))));
    }
    wb.sheets[0].cells = cells.into_iter().collect();
    let time = |what: &str, f: &mut dyn FnMut()| {
        let mut best = f64::MAX;
        for _ in 0..5 {
            let start = std::time::Instant::now();
            f();
            best = best.min(start.elapsed().as_secs_f64() * 1000.0);
        }
        println!("{what}: {best:.1} ms");
    };
    time("read 100,000 records", &mut || {
        new_pivot(&wb, "Data!$A$1:$F$100001", at(3, 1)).unwrap();
    });
    let mut p = new_pivot(&wb, "Data!$A$1:$F$100001", at(3, 1)).unwrap();
    p.group_dates(2, &[PivotGroup::Quarters, PivotGroup::Years]);
    p.add_value(4);
    let mut small = p.clone();
    small.rows = vec![PivotAxis::Field(0)];
    small.cols = vec![PivotAxis::Field(7)];
    let mut middle = small.clone();
    middle.rows = vec![PivotAxis::Field(0), PivotAxis::Field(1)];
    middle.cols = vec![PivotAxis::Field(7), PivotAxis::Field(6)];
    let mut large = p;
    large.rows = vec![PivotAxis::Field(5)];
    for (name, p) in [
        ("5 x 5", small),
        ("1000 x 20", middle),
        ("100,000 rows", large),
    ] {
        time(name, &mut || {
            update_pivot(&wb, 1, p.clone(), show).unwrap();
        });
        let mut wb = wb.clone();
        let update = update_pivot(&wb, 1, p, show).unwrap();
        apply(&mut wb, &update.ops);
        time(&format!("{name}, refresh with reading"), &mut || {
            refresh_pivot(&wb, 1, 1, show).unwrap();
        });
    }
}
