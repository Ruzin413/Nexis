//! Tables and pivot tables. The files come from Excel, which made them
//! through COM; `excel-pivots*.xlsx` have one pivot table on each sheet.

use ed_model::history::History;
use ed_model::sheet::{
    CacheColumn, Filter, Pivot, PivotAxis, PivotGroup, Table, TableColumn, Total, Workbook,
};
use ed_model::sheet_ops::{
    PivotUpdate, SheetOp, StructureChange, change_table, new_pivot, refresh_all, refresh_pivot,
    remove_pivot, update_pivot,
};

use super::*;

const PIVOTS: [&str; 2] = ["excel-pivots.xlsx", "excel-pivots2.xlsx"];

fn show(value: &CellValue, _: &str, _: bool) -> String {
    match value {
        CellValue::Number(n) => {
            let (y, m, d) = ed_formula::date::ymd_from_serial(*n as i64, false).unwrap();
            format!("{y}-{m:02}-{d:02}")
        }
        other => format!("{other:?}"),
    }
}

fn apply(wb: &mut Workbook, ops: &[SheetOp]) {
    History::new().apply_ops(wb, "edit", ops).unwrap();
}

/// An element as text that does not depend on the order of attributes.
fn canon(text: &str, node: &crate::xml::Node, out: &mut String) {
    let mut attrs = crate::xml::tag_attrs(node.tag(text), "test").unwrap();
    attrs.retain(|(k, v)| {
        !k.starts_with("xmlns") && k != "xr:uid"
            // Excel sorts by hand and by a sorted list alike.
            && !(k == "sortType" && v == "ascending")
    });
    for (_, v) in &mut attrs {
        // Excel writes some numbers with more digits than they need.
        if let Some(n) = v.parse::<f64>().ok().filter(|n| n.is_finite()) {
            *v = n.to_string();
        }
    }
    attrs.sort();
    out.push_str(&format!("\n<{} {attrs:?}>", node.local));
    for c in crate::xml::children(text, node, "test").unwrap() {
        if c.local != "extLst" {
            canon(text, &c, out);
        }
    }
}

/// The elements of a part below its root by name, without order of
/// attributes.
fn sections(text: &str) -> BTreeMap<String, String> {
    let root = crate::xml::root(text, "test").unwrap();
    let mut out = BTreeMap::new();
    let mut tag = crate::xml::tag_attrs(root.tag(text), "test").unwrap();
    // Who refreshed the records when, and what Excel fills in itself.
    tag.retain(|(k, _)| !k.starts_with("xmlns") && !k.starts_with("refreshed"));
    tag.sort();
    out.insert("root".to_owned(), format!("{tag:?}"));
    for n in crate::xml::children(text, &root, "test").unwrap() {
        let mut s = String::new();
        canon(text, &n, &mut s);
        out.insert(n.local.clone(), s);
    }
    out.remove("extLst");
    out
}

/// The first line that differs.
fn difference(old: &str, new: &str) -> Option<String> {
    let mut lines = old.lines().zip(new.lines());
    let found = lines
        .find(|(a, b)| a != b)
        .map(|(a, b)| format!("{a}\n    now {b}"));
    let (a, b) = (old.lines().count(), new.lines().count());
    found.or_else(|| (a != b).then(|| format!("{a} lines, now {b}")))
}

#[test]
fn pivots_made_in_excel_read() {
    for name in PIVOTS {
        let bytes = data_file(name);
        let (wb, file) = open(&bytes).unwrap();
        for s in wb.sheets.iter().filter(|s| s.name != "Data") {
            let [p] = s.pivots.as_slice() else {
                panic!("{}: {} pivot tables", s.name, s.pivots.len());
            };
            assert_eq!(p.locked, None, "{}", s.name);
            assert_eq!(p.source, "Data!$A$1:$G$61", "{}", s.name);
            assert_eq!(p.cache.records, 60);
        }
        assert!(changed_parts(&bytes, &file.save(&wb).unwrap()).is_empty());
    }
    let (wb, _) = open(&data_file(PIVOTS[0])).unwrap();
    let on = |name: &str| {
        let s = wb.sheets.iter().find(|s| s.name == name).unwrap();
        &s.pivots[0]
    };
    let p = on("years");
    assert_eq!(p.rows, [PivotAxis::Field(0), PivotAxis::Field(1)]);
    assert_eq!(p.cols, [PivotAxis::Field(9), PivotAxis::Values]);
    assert_eq!(p.fields[9].group, PivotGroup::Years);
    assert_eq!(p.fields[9].base, Some(2));
    assert_eq!(p.values[1].name, "Count of Amount");
    let p = on("filter");
    assert_eq!(p.filters, [6, 0]);
    assert_eq!(p.fields[0].chosen, Some(text("East")));
    assert_eq!(on("filterhide").fields[0].hidden, [text("East")]);
    assert_eq!(on("collapsed").fields[0].collapsed, [text("East")]);
    let sort = on("sorted").fields[1].sort;
    assert_eq!((sort.descending, sort.by_value), (true, Some(0)));
}

/// Refreshed here, the pivot tables stay as Excel left them: the same
/// lines, and not one cell to write but for the last digit of a sum.
#[test]
fn a_refresh_changes_nothing_that_excel_made() {
    let mut wrong = Vec::new();
    for name in PIVOTS {
        let (wb, _) = open(&data_file(name)).unwrap();
        for (i, s) in wb.sheets.iter().enumerate().skip(1) {
            let old = &s.pivots[0];
            let PivotUpdate { ops, overwrites } = refresh_pivot(&wb, i, old.id, show).unwrap();
            assert!(!overwrites, "{}", s.name);
            let mut new = wb.clone();
            apply(&mut new, &ops);
            let now = &new.sheets[i].pivots[0];
            if now.layout != old.layout {
                let pairs = now.layout.rows.iter().zip(&old.layout.rows);
                let pairs = pairs.chain(now.layout.cols.iter().zip(&old.layout.cols));
                let first = pairs.clone().find(|(a, b)| a != b);
                wrong.push(format!("{}: lines, {first:?}", s.name));
            }
            if (now.range, &now.fields, &now.order_of_axes())
                != (old.range, &old.fields, &old.order_of_axes())
            {
                wrong.push(format!("{}: fields", s.name));
            }
            for op in &ops {
                let SheetOp::SetCell { at, cell, .. } = op else {
                    continue;
                };
                let close = match (
                    cell.as_ref().map(|c| &c.value),
                    s.cells.get(at).map(|c| &c.value),
                ) {
                    (Some(CellValue::Number(a)), Some(CellValue::Number(b))) => {
                        (a - b).abs() <= 1e-9 * b.abs()
                    }
                    (a, b) => a == b,
                };
                let style = |wb: &Workbook, c: Option<&Cell>| {
                    let c = c.unwrap();
                    let s = &wb.styles[c.style.0 as usize];
                    (s.number_format.clone(), s.h_align, s.indent)
                };
                if !close {
                    wrong.push(format!(
                        "{} {at:?}: {cell:?}, was {:?}",
                        s.name,
                        s.cells.get(at)
                    ));
                } else if style(&new, cell.as_ref()) != style(&wb, s.cells.get(at)) {
                    wrong.push(format!("{} {at:?}: style", s.name));
                }
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} {:#?}",
        wrong.len(),
        &wrong[..20.min(wrong.len())]
    );
}

trait Axes {
    fn order_of_axes(&self) -> (Vec<PivotAxis>, Vec<PivotAxis>, Vec<usize>);
}

impl Axes for Pivot {
    fn order_of_axes(&self) -> (Vec<PivotAxis>, Vec<PivotAxis>, Vec<usize>) {
        (self.rows.clone(), self.cols.clone(), self.filters.clone())
    }
}

/// Written anew, the parts say what Excel wrote.
#[test]
fn pivots_are_written_as_excel_writes_them() {
    let mut wrong = Vec::new();
    for name in PIVOTS {
        let bytes = data_file(name);
        let (original, file) = open(&bytes).unwrap();
        let old = parts(&bytes);
        for i in 1..original.sheets.len() {
            // The same place in other words, so that everything is written.
            let mut wb = original.clone();
            wb.sheets[i].pivots[0].source = "Data!A1:G61".to_owned();
            let sheet = &wb.sheets[i].name;
            let saved = file.save(&wb).unwrap();
            let changed = changed_parts(&bytes, &saved);
            assert!(!changed.is_empty(), "{sheet}");
            let new = parts(&saved);
            for part in &changed {
                let part = part.as_str();
                let kinds = ["pivotTables/pivotTable", "pivotCacheDefinition"];
                assert!(part.contains("/pivot"), "{sheet}: {part}");
                if part.contains("_rels") || !kinds.iter().any(|k| part.contains(k)) {
                    continue;
                }
                let text = |b: &[u8]| std::str::from_utf8(b).unwrap().to_owned();
                let (old, new) = (sections(&text(&old[part])), sections(&text(&new[part])));
                for (section, old) in &old {
                    // Excel still lists a field that was on an axis before.
                    if sheet == "functions2" && section.ends_with("Fields") {
                        continue;
                    }
                    let new = new.get(section).map_or("", String::as_str);
                    if let Some(d) = difference(&tidy(old), &tidy(new)) {
                        wrong.push(format!("{sheet} {section}: {d}"));
                    }
                }
                for section in new.keys().filter(|k| !old.contains_key(*k)) {
                    wrong.push(format!("{sheet} {section} is new"));
                }
            }
            let (again, _) = open(&saved).unwrap();
            assert_eq!(again.sheets[i].pivots, original.sheets[i].pivots, "{sheet}");
        }
    }
    assert!(
        wrong.is_empty(),
        "{} {}",
        wrong.len(),
        wrong[..30.min(wrong.len())].join("\n")
    );
}

/// Without the names of the first and last group, which follow the language.
fn tidy(section: &str) -> String {
    let named = |l: &&str| {
        ["<", ">"]
            .iter()
            .any(|c| l.starts_with(&format!("<s [(\"v\", \"{c}")))
    };
    let lines = section.lines().filter(|l| !named(l));
    lines.map(|l| format!("{l}\n")).collect()
}

fn sample() -> Workbook {
    let mut wb = Workbook::default();
    let mut data = Sheet {
        name: "डाटा 1".to_owned(),
        ..Sheet::default()
    };
    let rows = [
        ["Region", "Day", "Amount"],
        ["पूर्व", "45300", "10"],
        ["West & co", "45400", "20.5"],
        ["पूर्व", "45700", "30"],
        ["", "45701", "-5"],
    ];
    for (r, row) in (0..).zip(rows) {
        for (c, v) in (0..).zip(row) {
            let value = match v.parse() {
                Ok(n) => CellValue::Number(n),
                Err(_) if v.is_empty() => continue,
                Err(_) => text(v),
            };
            let style = StyleId(u32::from(r > 0 && c == 1));
            let cell = Cell {
                value,
                style,
                ..Cell::default()
            };
            data.cells.insert(CellRef { row: r, col: c }, cell);
        }
    }
    wb.sheets = vec![
        data,
        Sheet {
            name: "Pivot".to_owned(),
            ..Sheet::default()
        },
    ];
    wb.styles = vec![
        Style {
            number_format: "General".to_owned(),
            ..Style::default()
        },
        Style {
            number_format: "yyyy-mm-dd".to_owned(),
            ..Style::default()
        },
    ];
    wb
}

fn with_pivots() -> Workbook {
    let mut wb = sample();
    for (n, col) in [0, 6].into_iter().enumerate() {
        let source = "'डाटा 1'!$A$1:$C$5";
        let mut p = new_pivot(&wb, source, CellRef { row: 2, col }).unwrap();
        let groups = p.group_dates(1, &[PivotGroup::Quarters, PivotGroup::Years]);
        p.rows = vec![PivotAxis::Field(0)];
        if n == 1 {
            p.cols = vec![PivotAxis::Field(groups[1])];
            p.filters = vec![groups[0]];
        }
        p.add_value(2);
        let update = update_pivot(&wb, 1, p, show).unwrap();
        apply(&mut wb, &update.ops);
    }
    wb
}

#[test]
fn new_pivots_are_written_and_read() {
    let wb = with_pivots();
    let bytes = save_new(&wb).unwrap();
    assert_consistent(&bytes);
    let names = parts(&bytes);
    let count = |what: &str| {
        names
            .keys()
            .filter(|n| n.contains(what) && !n.contains("_rels"))
            .count()
    };
    // Both use the same records, which are listed for one and the other.
    assert_eq!(
        (
            count("pivotTable"),
            count("CacheDefinition"),
            count("CacheRecords")
        ),
        (2, 1, 1)
    );
    let (again, file) = open(&bytes).unwrap();
    assert_eq!(again.sheets[1].pivots, wb.sheets[1].pivots);
    assert_eq!(again.sheets[1].cells.len(), wb.sheets[1].cells.len());

    // One goes on with new data, the other keeps the old.
    let mut wb = again;
    wb.sheets[0].cells.get_mut(&at("C2")).unwrap().value = CellValue::Number(1_000.0);
    let update = refresh_pivot(&wb, 1, 1, show).unwrap();
    apply(&mut wb, &update.ops);
    let saved = file.save(&wb).unwrap();
    assert_consistent(&saved);
    let changed = parts(&saved);
    assert_eq!(
        changed
            .keys()
            .filter(|n| n.contains("CacheRecords"))
            .count(),
        2
    );
    let (again, file) = open(&saved).unwrap();
    assert_eq!(again.sheets[1].pivots, wb.sheets[1].pivots);

    // Both take the new data, and share it.
    let mut wb = again;
    let (update, refused) = refresh_all(&wb, show);
    assert!(refused.is_empty());
    apply(&mut wb, &update.ops);
    let saved = file.save(&wb).unwrap();
    assert_consistent(&saved);
    assert_eq!(
        parts(&saved)
            .keys()
            .filter(|n| n.contains("CacheRecords"))
            .count(),
        1
    );
    let (again, file) = open(&saved).unwrap();
    assert_eq!(again.sheets[1].pivots, wb.sheets[1].pivots);

    // Without pivot tables nothing of them is left.
    let mut wb = again;
    for id in [1, 2] {
        let ops = remove_pivot(&wb, 1, id).unwrap();
        apply(&mut wb, &ops);
    }
    let saved = file.save(&wb).unwrap();
    assert_consistent(&saved);
    assert!(!parts(&saved).keys().any(|n| n.contains("pivot")));
    assert!(!part_text(&saved, "/xl/workbook.xml").contains("pivot"));
}

#[test]
fn pivots_follow_their_data() {
    let bytes = save_new(&with_pivots()).unwrap();
    let (mut wb, file) = open(&bytes).unwrap();
    wb.sheets[1].pivots[1].locked = Some("for the test".to_owned());
    for p in &mut wb.sheets[1].pivots {
        p.source = "New!$B$1:$D$5".to_owned();
    }
    wb.sheets[0].name = "New".to_owned();
    let saved = file.save(&wb).unwrap();
    assert_consistent(&saved);
    let (again, _) = open(&saved).unwrap();
    for p in &again.sheets[1].pivots {
        assert_eq!(p.source, "New!$B$1:$D$5");
    }
}

#[test]
fn tables_made_in_excel_read() {
    let bytes = data_file("excel-tables2.xlsx");
    let (wb, file) = open(&bytes).unwrap();
    let t = &wb.sheets[0].tables[0];
    assert_eq!((t.name.as_str(), t.range), ("Sales", area("B3:E9")));
    let names: Vec<&str> = t.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Item", "Qty", "Price", "Note"]);
    assert_eq!(t.columns[0].total, Total::Label("Total".to_owned()));
    assert_eq!(t.columns[3].total, Total::Var);
    assert_eq!(t.columns[2].formula.as_deref(), Some("Sales[@Qty]*2"));
    assert_eq!(t.style.as_deref(), Some("TableStyleMedium2"));
    assert!(t.header && !t.totals && t.row_stripes && !t.col_stripes);
    assert_eq!(t.filter.as_ref().map(|f| f.range), Some(area("B3:E9")));
    assert!(changed_parts(&bytes, &file.save(&wb).unwrap()).is_empty());

    let bytes = data_file("excel-tables.xlsx");
    let (wb, file) = open(&bytes).unwrap();
    assert!(changed_parts(&bytes, &file.save(&wb).unwrap()).is_empty());
    // Written into a file of its own and read again it is the same.
    let (again, _) = open(&save_new(&wb).unwrap()).unwrap();
    for (a, b) in again.sheets.iter().zip(&wb.sheets) {
        assert_eq!(a.tables, b.tables);
        let formulas = |s: &Sheet| -> Vec<(CellRef, Option<String>)> {
            s.cells
                .iter()
                .map(|(at, c)| (*at, c.formula.clone()))
                .collect()
        };
        assert_eq!(formulas(a), formulas(b));
    }
}

fn unchanged(_: &str, _: &str, _: &StructureChange<'_>) -> Option<String> {
    None
}

fn with_table() -> Workbook {
    let mut wb = sample();
    let mut t = Table {
        id: 7,
        name: "बिक्री".to_owned(),
        range: area("A1:C6"),
        header: true,
        totals: true,
        style: Some("TableStyleLight9".to_owned()),
        first_col: true,
        col_stripes: true,
        filter: Some(Box::new(Filter {
            range: area("A1:C5"),
            columns: BTreeMap::new(),
        })),
        ..Table::default()
    };
    let totals = [
        Total::Label("Sum & more".to_owned()),
        Total::Custom("MAX(बिक्री[Day])+1".to_owned()),
        Total::Sum,
    ];
    for (id, (name, total)) in (1..).zip(["Region", "Day", "Amount"].into_iter().zip(totals)) {
        t.columns.push(TableColumn {
            id,
            name: name.to_owned(),
            total,
            formula: None,
        });
    }
    t.columns[2].formula = Some("बिक्री[@Day]*FILTER(1,1)".to_owned());
    wb.sheets[0].tables.push(t);
    let cell = |formula: &str| Cell {
        formula: Some(formula.to_owned()),
        value: CellValue::Number(0.0),
        ..Cell::default()
    };
    wb.sheets[0].cells.insert(at("C2"), cell("बिक्री[@Day]*2"));
    let total = Cell {
        value: text("Sum & more"),
        ..Cell::default()
    };
    let totals = [
        ("A6", total),
        ("B6", cell("MAX(बिक्री[Day])+1")),
        ("C6", cell("SUBTOTAL(109,बिक्री[Amount])")),
    ];
    for (place, cell) in totals {
        wb.sheets[0].cells.insert(at(place), cell);
    }
    wb.sheets[1]
        .cells
        .insert(at("A1"), cell("SUM(बिक्री)+SUM(बिक्री[#Totals])"));
    wb
}

/// Excel crashes on a total with a formula whose cell has none.
#[test]
fn a_total_without_its_cell_is_not_written() {
    let mut wb = with_table();
    wb.sheets[0].cells.remove(&at("B6"));
    let (again, _) = open(&save_new(&wb).unwrap()).unwrap();
    assert_eq!(again.sheets[0].tables[0].columns[1].total, Total::None);
    let (mut wb, file) = open(&save_new(&with_table()).unwrap()).unwrap();
    wb.sheets[0].cells.remove(&at("B6"));
    let (again, _) = open(&file.save(&wb).unwrap()).unwrap();
    assert_eq!(again.sheets[0].tables[0].columns[1].total, Total::None);
    assert_eq!(again.sheets[0].tables[0].columns[2].total, Total::Sum);
}

#[test]
fn tables_are_written_and_read() {
    let wb = with_table();
    let bytes = save_new(&wb).unwrap();
    assert_consistent(&bytes);
    let xml = part_text(&bytes, "/xl/tables/table1.xml");
    assert!(
        xml.contains("बिक्री[[#This Row],[Day]]*_xlfn._xlws.FILTER(1,1)"),
        "{xml}"
    );
    let sheet = part_text(&bytes, "/xl/worksheets/sheet1.xml");
    assert!(
        sheet.contains("<f>बिक्री[[#This Row],[Day]]*2</f>"),
        "{sheet}"
    );
    assert!(sheet.contains("<tablePart r:id="));
    let (again, _) = open(&bytes).unwrap();
    assert_eq!(again.sheets[0].tables, wb.sheets[0].tables);
    let formula = |wb: &Workbook, s: usize, n: &str| wb.sheets[s].cells[&at(n)].formula.clone();
    assert_eq!(formula(&again, 0, "C2").as_deref(), Some("बिक्री[@Day]*2"));
    assert_eq!(formula(&again, 1, "A1"), formula(&wb, 1, "A1"));

    // A change goes into the part, and what this program does not know stays.
    let odd = |s: &str| {
        s.replace(
            "<tableColumn id=\"1\"",
            "<tableColumn dataDxfId=\"0\" id=\"1\"",
        )
    };
    let mut package = Package::open(&bytes).unwrap();
    let ct = "application/vnd.openxmlformats-officedocument.spreadsheetml.table+xml";
    package
        .set_part("/xl/tables/table1.xml", ct, odd(&xml))
        .unwrap();
    let bytes = package.save().unwrap();
    let (mut wb, file) = open(&bytes).unwrap();
    let op = change_table(&wb, 0, 7, unchanged, |t| {
        t.style = None;
        t.columns[0].total = Total::Count;
    });
    let op = op.unwrap();
    apply(&mut wb, &[op]);
    let saved = file.save(&wb).unwrap();
    assert_consistent(&saved);
    let xml = part_text(&saved, "/xl/tables/table1.xml");
    assert!(
        xml.contains("dataDxfId=\"0\"") && xml.contains("totalsRowFunction=\"count\""),
        "{xml}"
    );
    assert_eq!(
        open(&saved).unwrap().0.sheets[0].tables,
        wb.sheets[0].tables
    );

    // Without the table its part goes.
    let (mut wb, file) = open(&saved).unwrap();
    wb.sheets[0].tables.clear();
    wb.sheets[1].cells.clear();
    let saved = file.save(&wb).unwrap();
    assert_consistent(&saved);
    assert!(!parts(&saved).keys().any(|n| n.contains("table")));
    assert!(!part_text(&saved, "/xl/worksheets/sheet1.xml").contains("tablePart"));
}

#[test]
fn columns_with_an_at_sign_are_not_this_row() {
    for (file, user) in [
        ("SUM(Odd[@])", "SUM(Odd['@])"),
        ("Odd[@a]&\"[@a]\"", "Odd['@a]&\"[@a]\""),
        ("Odd[['[@a]:[b]]", "Odd[['[@a]:[b]]"),
        ("Odd[[#This Row],[@a]]", "Odd[@['@a]]"),
    ] {
        assert_eq!(crate::formulas::shown(file.to_owned()), user);
    }
}

/// A table on the sheet that contradicts itself stays in the file.
#[test]
fn a_table_that_makes_no_sense_is_kept_but_not_shown() {
    let bytes = data_file("excel-tables2.xlsx");
    let mut package = Package::open(&bytes).unwrap();
    let xml = part_text(&bytes, "/xl/tables/table1.xml").replace("ref=\"B3:E9\"", "ref=\"B3:F9\"");
    let ct = package
        .content_type("/xl/tables/table1.xml")
        .unwrap()
        .to_owned();
    package.set_part("/xl/tables/table1.xml", &ct, xml).unwrap();
    let bytes = package.save().unwrap();
    let (wb, file) = open(&bytes).unwrap();
    assert!(wb.sheets[0].tables.is_empty());
    assert!(changed_parts(&bytes, &file.save(&wb).unwrap()).is_empty());
}

/// Columns with all kinds of values, and pivot tables with each of them in
/// the rows.
fn with_mixed_columns() -> Workbook {
    let mut wb = sample();
    let (yes, no, error) = (
        CellValue::Bool(true),
        CellValue::Bool(false),
        CellValue::Error("#N/A".to_owned()),
    );
    let (n, t) = (CellValue::Number, text);
    let columns = [
        (
            "Bool",
            vec![yes.clone(), no.clone(), yes.clone(), CellValue::Empty],
        ),
        ("All", vec![yes, n(1.5), t("x"), error.clone()]),
        (
            "Dates",
            vec![n(45_300.0), CellValue::Empty, n(45_400.25), n(45_300.0)],
        ),
        (
            "Big",
            vec![n(1e12), n(-3.0), n(0.1 + 0.2), CellValue::Empty],
        ),
        (
            "Text",
            vec![t("TRUE"), t(" a "), t("1"), t("_x000a_\n<&\"")],
        ),
        ("Mixed", vec![n(45_300.0), t("later"), n(45_301.0), no]),
        ("Errors", vec![error, n(1.0), CellValue::Empty, n(2.0)]),
        ("Blank", vec![CellValue::Empty; 4]),
    ];
    let data = &mut wb.sheets[0];
    data.cells.clear();
    for (col, (name, values)) in (0..).zip(&columns) {
        let all = [t(name)].into_iter().chain(values.iter().cloned());
        for (row, value) in (0..).zip(all) {
            let date = row > 0 && matches!(*name, "Dates" | "Mixed");
            let cell = Cell {
                value,
                style: StyleId(u32::from(date)),
                ..Cell::default()
            };
            data.cells.insert(CellRef { row, col }, cell);
        }
    }
    for field in 0..columns.len() as u32 {
        let place = CellRef {
            row: 2,
            col: field * 4,
        };
        let mut p = new_pivot(&wb, "'डाटा 1'!$A$1:$H$5", place).unwrap();
        p.rows = vec![PivotAxis::Field(field as usize)];
        if columns[field as usize].0 == "Dates" {
            let groups = p.group_dates(2, &[PivotGroup::Months, PivotGroup::Years]);
            p.rows = groups.into_iter().rev().map(PivotAxis::Field).collect();
        }
        p.add_value(3);
        p.add_value(4);
        p.cols = vec![PivotAxis::Values];
        let update = update_pivot(&wb, 1, p, show).unwrap();
        apply(&mut wb, &update.ops);
    }
    wb
}

#[test]
fn all_kinds_of_values_are_written_and_read() {
    let wb = with_mixed_columns();
    let bytes = save_new(&wb).unwrap();
    assert_consistent(&bytes);
    let (again, _) = open(&bytes).unwrap();
    // Values of columns that nothing shows can be numbered in another order.
    let records = |p: &Pivot| -> Vec<Vec<CellValue>> {
        let columns = p.cache.columns.iter();
        let value = |c: &CacheColumn, i: &u32| c.items[*i as usize].clone();
        columns
            .map(|c| c.index.iter().map(|i| value(c, i)).collect())
            .collect()
    };
    let rest = |p: &Pivot| Pivot {
        cache: Default::default(),
        ..p.clone()
    };
    for (a, b) in again.sheets[1].pivots.iter().zip(&wb.sheets[1].pivots) {
        assert_eq!(records(a), records(b));
        assert_eq!(rest(a), rest(b));
    }
    assert_eq!(again.sheets[1].pivots.len(), 8);
}

/// Files to try in Excel, see `write_samples_for_external_check`.
pub(super) fn samples(dir: &std::path::Path) {
    let write = |name: &str, bytes: Vec<u8>| std::fs::write(dir.join(name), bytes).unwrap();
    write("table.xlsx", save_new(&with_table()).unwrap());
    let bytes = save_new(&with_pivots()).unwrap();
    write("pivot.xlsx", bytes.clone());
    write("mixed.xlsx", save_new(&with_mixed_columns()).unwrap());
    let (mut wb, file) = open(&bytes).unwrap();
    wb.sheets[0].cells.get_mut(&at("C2")).unwrap().value = CellValue::Number(1_000.0);
    let update = refresh_pivot(&wb, 1, 1, show).unwrap();
    apply(&mut wb, &update.ops);
    write("pivot-own-cache.xlsx", file.save(&wb).unwrap());
    // Everything that Excel can arrange, with other data; as a change of its
    // file and as a file of our own.
    for name in PIVOTS {
        let (mut wb, file) = open(&data_file(name)).unwrap();
        wb.sheets[0].cells.get_mut(&at("A2")).unwrap().value = text("Újra & 1");
        let amounts = wb.sheets[0].cells.iter_mut();
        for (at, c) in amounts.filter(|(at, _)| at.row > 0 && at.row % 7 == 3) {
            if let CellValue::Number(n) = &mut c.value {
                *n += f64::from(at.col);
            }
        }
        let (update, refused) = refresh_all(&wb, show);
        assert!(refused.is_empty(), "{refused:?}");
        apply(&mut wb, &update.ops);
        write(&format!("changed-{name}"), file.save(&wb).unwrap());
        write(&format!("own-{name}"), save_new(&wb).unwrap());
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    /// Damage anywhere in these parts gives an error or a workbook that can
    /// be refreshed and saved, never a panic.
    #[test]
    fn damaged_tables_and_pivots(
        which in 0..5usize,
        offset in any::<prop::sample::Index>(),
        junk in prop_oneof![
            prop::collection::vec(any::<u8>(), 0..6),
            "[0-9]{1,12}".prop_map(String::into_bytes),
        ],
        cut in 0..4usize,
    ) {
        thread_local! {
            static FILES: [Vec<u8>; 2] = [save_new(&with_pivots()).unwrap(), data_file("excel-tables2.xlsx")];
        }
        let name = [
            "/xl/pivotTables/pivotTable2.xml",
            "/xl/pivotCache/pivotCacheDefinition1.xml",
            "/xl/pivotCache/pivotCacheRecords1.xml",
            "/xl/pivotTables/pivotTable1.xml",
            "/xl/tables/table1.xml",
        ][which];
        let bytes = FILES.with(|f| f[usize::from(which == 4)].clone());
        let mut package = Package::open(&bytes).unwrap();
        let mut part = package.part(name).unwrap().to_vec();
        let from = offset.index(part.len());
        let to = (from + cut).min(part.len());
        part.splice(from..to, junk);
        let ct = package.content_type(name).unwrap().to_owned();
        package.set_part(name, &ct, part).unwrap();
        if let Ok((mut wb, file)) = open(&package.save().unwrap()) {
            let (update, _) = refresh_all(&wb, |v, _, _| format!("{v:?}"));
            History::new().apply_ops(&mut wb, "edit", &update.ops).ok();
            file.save(&wb).ok();
        }
    }
}

/// `python tools/check.py test ed-xlsx -- pivots::speed --include-ignored --nocapture`
#[test]
#[ignore = "a measurement"]
fn speed() {
    let mut wb = sample();
    for row in 1..=100_000u32 {
        let mix = u64::from(row).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 40;
        let values = [
            text(&format!("Region {}", mix % 40)),
            CellValue::Number(45_000.0 + (mix % 1_500) as f64),
            CellValue::Number((mix % 100_000) as f64 / 100.0),
        ];
        for (col, value) in (0..).zip(values) {
            let cell = Cell {
                value,
                ..Cell::default()
            };
            wb.sheets[0].cells.insert(CellRef { row, col }, cell);
        }
    }
    let time = |what: &str, f: &mut dyn FnMut()| {
        let took = (0..5).map(|_| {
            let start = std::time::Instant::now();
            f();
            start.elapsed().as_secs_f64() * 1000.0
        });
        println!("{what}: {:.0} ms", took.fold(f64::MAX, f64::min));
    };
    let plain = save_new(&wb).unwrap();
    let source = "'डाटा 1'!$A$1:$C$100001";
    let mut p = new_pivot(&wb, source, at("A3")).unwrap();
    p.rows = vec![PivotAxis::Field(0)];
    p.add_value(2);
    let update = update_pivot(&wb, 1, p, show).unwrap();
    apply(&mut wb, &update.ops);
    let bytes = save_new(&wb).unwrap();
    time("open 100,000 rows", &mut || drop(open(&plain).unwrap()));
    time("open them with a pivot table", &mut || {
        drop(open(&bytes).unwrap());
    });
    let (mut wb, file) = open(&bytes).unwrap();
    time("save, nothing changed", &mut || {
        file.save(&wb).unwrap();
    });
    wb.sheets[0].cells.get_mut(&at("C2")).unwrap().value = CellValue::Number(-1.0);
    time("save, one cell changed", &mut || {
        file.save(&wb).unwrap();
    });
    let update = refresh_pivot(&wb, 1, 1, show).unwrap();
    apply(&mut wb, &update.ops);
    time("save after a refresh", &mut || {
        file.save(&wb).unwrap();
    });
}
