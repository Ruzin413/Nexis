use ed_ai_tools::{TOOL_NAMES, Tools, definitions};
use ed_formula::DateTime;
use ed_model::history::History;
use ed_model::sheet::{Cell, CellRange, CellRef, CellValue, Sheet, Style, StyleId, Workbook};
use ed_model::suggest::Suggestions;
use serde_json::{Value, json};

const NOW: DateTime = DateTime {
    year: 2026,
    month: 12,
    day: 16,
    hour: 10,
    minute: 0,
    second: 0,
};

fn at(a1: &str) -> CellRef {
    let split = a1.find(|c: char| c.is_ascii_digit()).unwrap();
    CellRef {
        row: a1[split..].parse::<u32>().unwrap() - 1,
        col: ed_formula::parse_column(&a1[..split]).unwrap(),
    }
}

fn num(n: f64) -> Cell {
    Cell {
        value: CellValue::Number(n),
        ..Cell::default()
    }
}

fn text(s: &str) -> Cell {
    Cell {
        value: CellValue::Text(s.to_owned()),
        ..Cell::default()
    }
}

fn formula(f: &str, value: f64) -> Cell {
    Cell {
        value: CellValue::Number(value),
        formula: Some(f.to_owned()),
        ..Cell::default()
    }
}

fn sheet(name: &str, cells: Vec<(&str, Cell)>) -> Sheet {
    Sheet {
        name: name.to_owned(),
        cells: cells.into_iter().map(|(a, c)| (at(a), c)).collect(),
        ..Sheet::default()
    }
}

/// Sales: header row, three data rows and a total; Notes: Devanagari text.
fn workbook() -> Workbook {
    Workbook {
        sheets: vec![
            sheet(
                "Sales",
                vec![
                    ("A1", text("Item")),
                    ("B1", text("Amount")),
                    ("A2", text("Tea")),
                    ("B2", num(120.0)),
                    ("A3", text("Coffee")),
                    ("B3", num(80.5)),
                    ("A4", text("चिया")),
                    ("B4", num(42.0)),
                    ("A5", text("Total")),
                    ("B5", formula("SUM(B2:B4)", 242.5)),
                ],
            ),
            sheet("My Notes", vec![("A1", text("नमस्ते संसार"))]),
        ],
        styles: vec![Style::default()],
        date1904: false,
        ..Workbook::default()
    }
}

struct Fixture {
    original: Workbook,
    suggestions: Suggestions<Workbook>,
}

impl Fixture {
    fn new() -> Self {
        Self::with(workbook())
    }

    fn with(original: Workbook) -> Self {
        Self {
            original,
            suggestions: Suggestions::new(),
        }
    }

    fn tools(&mut self) -> Tools<'_> {
        Tools::new(self.original.clone(), &mut self.suggestions, "AI", 0, NOW)
    }
}

fn ok(tools: &mut Tools<'_>, name: &str, args: Value) -> Value {
    match tools.call(name, &args.to_string()) {
        Ok(value) => value,
        Err(error) => panic!("{name} {args} failed: {error}"),
    }
}

fn err(tools: &mut Tools<'_>, name: &str, args: Value) -> String {
    let before = tools.scratch().clone();
    let count = tools.proposals().len();
    let error = match tools.call(name, &args.to_string()) {
        Ok(value) => panic!("{name} {args} should fail, gave {value}"),
        Err(error) => error,
    };
    assert_eq!(*tools.scratch(), before, "a failed call changed the copy");
    assert_eq!(tools.proposals().len(), count, "a failed call proposed");
    error
}

fn cell<'w>(wb: &'w Workbook, sheet: usize, a1: &str) -> Option<&'w Cell> {
    wb.sheets[sheet].cells.get(&at(a1))
}

#[test]
fn outline_describes_sheets() {
    let mut f = Fixture::new();
    let mut tools = f.tools();
    let outline = ok(&mut tools, "get_outline", json!({}));
    let sales = &outline["sheets"][0];
    assert_eq!(sales["name"], "Sales");
    assert_eq!(sales["used_range"], "A1:B5");
    assert_eq!(sales["cells"], 10);
    assert_eq!(sales["formulas"], 1);
    assert_eq!(sales["header_row"], 1);
    assert_eq!(sales["headers"], json!({"A": "Item", "B": "Amount"}));
    assert_eq!(sales["sample_rows"].as_array().unwrap().len(), 4);
    assert_eq!(
        sales["sample_rows"][0],
        json!({"row": 2, "cells": {"A": "Tea", "B": 120}})
    );
    assert_eq!(
        sales["sample_rows"][3]["cells"]["B"],
        json!({"value": 242.5, "formula": "=SUM(B2:B4)"})
    );
    assert_eq!(
        outline["sheets"][1]["sample_rows"][0]["cells"]["A"],
        "नमस्ते संसार"
    );
    assert_eq!(outline["active_sheet"], "Sales");
    assert!(outline.get("proposed_in_this_request").is_none());
    // Also accepts null and no arguments; refuses unknown ones.
    assert!(tools.call("get_outline", "").is_ok());
    assert!(tools.call("get_outline", "null").is_ok());
    let error = err(&mut tools, "get_outline", json!({"x": 1}));
    assert!(error.contains("unknown field"), "{error}");
}

#[test]
fn read_range_values_formulas_and_both() {
    let mut f = Fixture::new();
    let mut tools = f.tools();
    let both = ok(&mut tools, "read_range", json!({"range": "B4:B5"}));
    assert_eq!(both["range"], "Sales!B4:B5");
    assert_eq!(
        both["cells"],
        json!([
            {"cell": "B4", "value": 42},
            {"cell": "B5", "value": 242.5, "formula": "=SUM(B2:B4)"},
        ])
    );
    let values = ok(
        &mut tools,
        "read_range",
        json!({"range": "B5", "content": "values"}),
    );
    assert_eq!(values["cells"], json!([{"cell": "B5", "value": 242.5}]));
    let formulas = ok(
        &mut tools,
        "read_range",
        json!({"range": "A5:B5", "content": "formulas"}),
    );
    assert_eq!(
        formulas["cells"],
        json!([{"cell": "A5", "value": "Total"}, {"cell": "B5", "formula": "=SUM(B2:B4)"}])
    );
    let other = ok(&mut tools, "read_range", json!({"range": "'my notes'!A:A"}));
    assert_eq!(other["range"], "'My Notes'!A1:A1048576");
    assert_eq!(other["cells"][0]["value"], "नमस्ते संसार");

    let empty = ok(&mut tools, "read_range", json!({"range": "D10:E20"}));
    assert_eq!(empty["cells"], json!([]));
    assert!(empty["note"].as_str().unwrap().contains("A1:B5"));

    assert!(
        err(&mut tools, "read_range", json!({"range": "Nope!A1"}))
            .contains("no sheet named 'Nope'")
    );
    assert!(err(&mut tools, "read_range", json!({"range": "A0"})).contains("not a valid address"));
    assert!(err(&mut tools, "read_range", json!({})).contains("missing field `range`"));
    assert!(
        err(
            &mut tools,
            "read_range",
            json!({"range": "A1", "content": "all"})
        )
        .contains("unknown variant")
    );
}

#[test]
fn read_range_is_capped_and_says_how_to_read_the_rest() {
    let cells = (1..=500)
        .map(|r| (CellRef { row: r - 1, col: 0 }, num(f64::from(r))))
        .collect();
    let wb = Workbook {
        sheets: vec![Sheet {
            name: "Data".into(),
            cells,
            ..Sheet::default()
        }],
        ..Workbook::default()
    };
    let mut f = Fixture::with(wb);
    let mut tools = f.tools();
    let first = ok(&mut tools, "read_range", json!({"range": "A:A"}));
    assert_eq!(first["cells"].as_array().unwrap().len(), 400);
    assert_eq!(first["cells"][399], json!({"cell": "A400", "value": 400}));
    let note = first["truncated"].as_str().unwrap();
    assert!(note.contains("read_range on Data!A401:A500"), "{note}");
    let rest = ok(&mut tools, "read_range", json!({"range": "Data!A401:A500"}));
    assert_eq!(rest["cells"].as_array().unwrap().len(), 100);
    assert!(rest.get("truncated").is_none());

    // One row wider than the cap is cut inside the row.
    let cells = (0..450)
        .map(|c| (CellRef { row: 0, col: c }, num(1.0)))
        .chain([(CellRef { row: 1, col: 0 }, num(2.0))])
        .collect();
    let wide = Workbook {
        sheets: vec![Sheet {
            name: "Wide".into(),
            cells,
            ..Sheet::default()
        }],
        ..Workbook::default()
    };
    let mut f = Fixture::with(wide);
    let mut tools = f.tools();
    let first = ok(&mut tools, "read_range", json!({"range": "1:2"}));
    assert_eq!(first["cells"].as_array().unwrap().len(), 400);
    let note = first["truncated"].as_str().unwrap();
    assert!(note.contains("Wide!OK1:QH1, then Wide!A2:QH2"), "{note}");
}

#[test]
fn long_text_is_shortened_except_in_a_single_cell() {
    let long = "क".repeat(1000);
    let wb = Workbook {
        sheets: vec![sheet("S", vec![("A1", text(&long)), ("A2", num(1.0))])],
        ..Workbook::default()
    };
    let mut f = Fixture::with(wb);
    let mut tools = f.tools();
    let many = ok(&mut tools, "read_range", json!({"range": "A1:A2"}));
    let shown = many["cells"][0]["value"].as_str().unwrap();
    assert!(shown.starts_with(&"क".repeat(500)));
    assert!(shown.ends_with("(1000 characters in all)"), "{shown}");
    let one = ok(&mut tools, "read_range", json!({"range": "A1"}));
    assert_eq!(one["cells"][0]["value"], json!(long));
}

#[test]
fn find_text_numbers_and_formulas() {
    let mut f = Fixture::new();
    let mut tools = f.tools();
    let tea = ok(&mut tools, "find", json!({"query": "TEA"}));
    assert_eq!(
        tea["matches"],
        json!([{"cell": "Sales!A2", "value": "Tea"}])
    );
    assert_eq!(tea["total"], 1);
    let none = ok(
        &mut tools,
        "find",
        json!({"query": "TEA", "match_case": true}),
    );
    assert_eq!(none["total"], 0);
    let nepali = ok(&mut tools, "find", json!({"query": "संसार"}));
    assert_eq!(nepali["matches"][0]["cell"], "'My Notes'!A1");
    let number = ok(&mut tools, "find", json!({"query": 80.5}));
    assert_eq!(number["matches"][0]["cell"], "Sales!B3");
    let sum = ok(
        &mut tools,
        "find",
        json!({"query": "sum(", "sheet": "Sales"}),
    );
    assert_eq!(sum["matches"][0]["formula"], "=SUM(B2:B4)");
    let whole = ok(
        &mut tools,
        "find",
        json!({"query": "te", "whole_cell": true}),
    );
    assert_eq!(whole["total"], 0);
    let partial = ok(&mut tools, "find", json!({"query": "te"}));
    assert_eq!(partial["total"], 2, "Item and Tea");

    assert!(err(&mut tools, "find", json!({"query": ""})).contains("non-empty"));
    assert!(err(&mut tools, "find", json!({"query": [1]})).contains("non-empty"));
    assert!(err(&mut tools, "find", json!({"query": "x", "sheet": "Gone"})).contains("'Gone'"));
}

#[test]
fn formulas_may_stand_before_what_they_use() {
    let mut f = Fixture::new();
    let mut tools = f.tools();
    let result = ok(
        &mut tools,
        "set_cells",
        json!({"start": "D1", "rows": [
            ["Share", "=D2/E4"], [30, "=SUM(D2:D3)"], [10, "=E1*100"], ["Total", "=E2"],
        ]}),
    );
    // 30 of 40; E1 uses E4, which uses E2.
    let values: Vec<&Value> = result["formulas"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| &f["value"])
        .collect();
    assert_eq!(values, [&json!(0.75), &json!(40), &json!(75), &json!(40)]);
    let e1 = cell(tools.scratch(), 0, "E1").unwrap();
    assert_eq!(e1.value, CellValue::Number(0.75));
    assert_eq!(result.get("other_formulas_will_show"), None);

    let result = ok(
        &mut tools,
        "set_cells",
        json!({"start": "D1", "rows": [["=E1"], [null], [null], [null], ["=D5"]]}),
    );
    assert!(result["circular"].as_str().unwrap().contains("D5"));
}

#[test]
fn other_formulas_that_change_are_told() {
    let mut f = Fixture::new();
    let mut tools = f.tools();
    // B5 is SUM(B2:B4) of 120, 80.5 and 42.
    let result = ok(
        &mut tools,
        "set_cells",
        json!({"start": "B2", "rows": [[100]]}),
    );
    assert_eq!(
        result["other_formulas_will_show"],
        json!({"Sales!B5": 222.5})
    );
    // The suggestion itself changes only the cell that was asked for.
    let b5 = cell(tools.scratch(), 0, "B5").unwrap();
    assert_eq!(b5.value, CellValue::Number(242.5));
    let result = ok(
        &mut tools,
        "set_cells",
        json!({"start": "A2", "rows": [["Green tea"]]}),
    );
    assert_eq!(result.get("other_formulas_will_show"), None);
}

#[test]
fn set_cells_proposes_and_later_reads_see_it() {
    let mut f = Fixture::new();
    let mut tools = f.tools();
    let result = ok(
        &mut tools,
        "set_cells",
        json!({"start": "C1", "rows": [["Tax"], ["=B2*0.13"], [null], ["'=not a formula"], [true]]}),
    );
    assert_eq!(result["proposed"], "Set Sales!C1:C5");
    assert_eq!(result["cells"], 4);
    assert!(result["status"].as_str().unwrap().contains("not accepted"));
    assert_eq!(
        result["formulas"],
        json!([{"cell": "C2", "formula": "=B2*0.13", "value": 15.600000000000001}])
    );
    let scratch = tools.scratch();
    assert_eq!(cell(scratch, 0, "C1"), Some(&text("Tax")));
    assert_eq!(cell(scratch, 0, "C3"), None);
    assert_eq!(cell(scratch, 0, "C4"), Some(&text("=not a formula")));
    assert_eq!(cell(scratch, 0, "C5").unwrap().value, CellValue::Bool(true));

    let read = ok(&mut tools, "read_range", json!({"range": "B2:C2"}));
    assert_eq!(
        read["cells"],
        json!([
            {"cell": "B2", "value": 120},
            {"cell": "C2", "value": 15.600000000000001, "formula": "=B2*0.13", "proposed": true},
        ])
    );
    assert!(read["note"].as_str().unwrap().contains("not accepted"));
    let outline = ok(&mut tools, "get_outline", json!({}));
    assert_eq!(
        outline["proposed_in_this_request"],
        json!(["Set Sales!C1:C5"])
    );
    assert_eq!(outline["sheets"][0]["proposed_cells"], 4);

    // Later formulas use proposed values; overwriting is reported.
    let total = ok(
        &mut tools,
        "set_cells",
        json!({"start": "Sales!B2", "rows": [[100, "=SUM(B2:B4)"]]}),
    );
    assert_eq!(
        total["overwrites"],
        json!([
            {"cell": "B2", "old": 120, "is": "Tea, Amount"},
            {"cell": "C2", "old": "=B2*0.13", "is": "Tea, Tax"},
        ])
    );
    // B2 is already 100 for the formula next to it: 100 + 80.5 + 42.
    assert_eq!(total["formulas"][0]["value"], json!(222.5));
    drop(tools);
    assert_eq!(f.original, workbook(), "the user's workbook is untouched");
    assert_eq!(f.suggestions.len(), 2);
}

#[test]
fn set_cells_failures() {
    let mut f = Fixture::new();
    let mut tools = f.tools();
    let cases = [
        (
            json!({"start": "C1", "rows": [["=SUM(B2:B4"]]}),
            "Cell C1: The formula =SUM(B2:B4 could not be read",
        ),
        (
            json!({"start": "C1", "rows": [["=FROBNICATE(B2)"]]}),
            "function FROBNICATE",
        ),
        (
            json!({"start": "C1", "rows": [[1, "=Missing!A1"]]}),
            "Cell D1: The formula =Missing!A1 refers to sheet 'Missing'",
        ),
        (json!({"start": "C1", "rows": [["=Total*2"]]}), "name Total"),
        (
            json!({"start": "C1:D2", "rows": [[1]]}),
            "must be a single cell",
        ),
        (json!({"start": "Q", "rows": [[1]]}), "not a valid address"),
        (
            json!({"start": "Gone!A1", "rows": [[1]]}),
            "no sheet named 'Gone'",
        ),
        (
            json!({"start": "A1", "rows": [[{"a": 1}]]}),
            "not a list or object",
        ),
        (
            json!({"start": "XFD1", "rows": [[1, 2]]}),
            "past the last row or column",
        ),
        (
            json!({"start": "A1048576", "rows": [[1], [2]]}),
            "past the last row or column",
        ),
        (json!({"start": "A1", "rows": [[null]]}), "Nothing to set"),
        (
            json!({"start": "A1", "rows": ["one row", "or two?"]}),
            "Bad arguments for set_cells",
        ),
        (json!({"start": "A1"}), "missing field `rows`"),
    ];
    for (args, expected) in cases {
        let error = err(&mut tools, "set_cells", args.clone());
        assert!(error.contains(expected), "{args}: {error}");
    }
    let big = vec![vec![json!(1); 100]; 21];
    let error = err(&mut tools, "set_cells", json!({"start": "A1", "rows": big}));
    assert!(
        error.contains("2100 cells is too many") && error.contains("2000"),
        "{error}"
    );
}

#[test]
fn clear_range_keeps_formatting() {
    let mut wb = workbook();
    wb.styles.push(Style {
        bold: true,
        ..Style::default()
    });
    wb.sheets[0].cells.get_mut(&at("A1")).unwrap().style = StyleId(1);
    let mut f = Fixture::with(wb);
    let mut tools = f.tools();
    let result = ok(&mut tools, "clear_range", json!({"range": "A1:B2"}));
    assert_eq!(result["proposed"], "Clear Sales!A1:B2");
    assert_eq!(result["cells_cleared"], 4);
    assert_eq!(
        cell(tools.scratch(), 0, "A1"),
        Some(&Cell {
            style: StyleId(1),
            ..Cell::default()
        })
    );
    assert_eq!(cell(tools.scratch(), 0, "B2"), None);
    let nothing = ok(&mut tools, "clear_range", json!({"range": "A1:B2"}));
    assert_eq!(nothing["proposed"], "nothing");
    assert_eq!(tools.proposals().len(), 1);
    assert!(
        err(&mut tools, "clear_range", json!({"range": "A1:"})).contains("not a valid address")
    );
}

#[test]
fn format_range_adds_and_reuses_styles() {
    let mut f = Fixture::with(Workbook {
        styles: Vec::new(),
        ..workbook()
    });
    let mut tools = f.tools();
    let error = err(
        &mut tools,
        "format_range",
        json!({"range": "A1", "bold": true}),
    );
    assert!(error.contains("no style table"), "{error}");
    drop(tools);

    let mut f = Fixture::new();
    let mut tools = f.tools();
    let result = ok(
        &mut tools,
        "format_range",
        json!({"range": "A1:B1", "bold": true, "fill_color": "#ffee00"}),
    );
    assert_eq!(result["proposed"], "Format Sales!A1:B1");
    assert_eq!(
        result["formats"],
        json!([{"range": "Sales!A1:B1", "format": {"bold": true, "fill_color": "#FFEE00"}}])
    );
    let scratch = tools.scratch();
    assert_eq!(scratch.styles.len(), 2);
    assert_eq!(scratch.styles[0], Style::default());
    assert_eq!(cell(scratch, 0, "B1").unwrap().style, StyleId(1));
    let read = ok(&mut tools, "read_range", json!({"range": "A1"}));
    assert_eq!(
        read["cells"][0]["format"],
        json!({"bold": true, "fill_color": "#FFEE00"})
    );

    // A whole column is limited to the rows in use; an existing style is reused.
    let column = ok(
        &mut tools,
        "format_range",
        json!({"range": "C:C", "bold": true, "fill_color": "#FFEE00"}),
    );
    assert_eq!(column["proposed"], "Format Sales!C1:C5");
    assert_eq!(tools.scratch().styles.len(), 2);
    let money = ok(
        &mut tools,
        "format_range",
        json!({"range": "B2:B5", "number_format": "#,##0.00", "font_color": "none"}),
    );
    assert_eq!(money["cells"], 4);
    assert_eq!(tools.scratch().styles[2].number_format, "#,##0.00");
    let same = ok(
        &mut tools,
        "format_range",
        json!({"range": "B2:B5", "number_format": "#,##0.00"}),
    );
    assert_eq!(same["proposed"], "nothing");

    assert!(err(&mut tools, "format_range", json!({"range": "A1"})).contains("at least one"));
    assert!(
        err(
            &mut tools,
            "format_range",
            json!({"range": "A1", "font_color": "reddish"})
        )
        .contains("#RRGGBB")
    );
    assert!(
        err(
            &mut tools,
            "format_range",
            json!({"range": "A1:Z1000", "italic": true})
        )
        .contains("at most 20000")
    );
    assert!(
        err(
            &mut tools,
            "format_range",
            json!({"range": "A1", "bold": "yes"})
        )
        .contains("invalid type")
    );
}

#[test]
fn rows_and_columns_move_cells_and_formulas() {
    let mut f = Fixture::new();
    let mut tools = f.tools();
    ok(
        &mut tools,
        "set_cells",
        json!({"start": "C3", "rows": [["note"]]}),
    );
    let inserted = ok(&mut tools, "insert_rows", json!({"row": 3, "count": 2}));
    assert_eq!(inserted["proposed"], "Insert rows 3 to 4 on Sales");
    let scratch = tools.scratch();
    assert_eq!(cell(scratch, 0, "A5"), Some(&text("Coffee")));
    assert_eq!(
        cell(scratch, 0, "B7").unwrap().formula.as_deref(),
        Some("SUM(B2:B6)")
    );
    // The proposed cell moved with its row and is still marked.
    let read = ok(&mut tools, "read_range", json!({"range": "C5"}));
    assert_eq!(read["cells"][0]["proposed"], true);

    let deleted = ok(
        &mut tools,
        "delete_rows",
        json!({"sheet": "Sales", "row": 5}),
    );
    assert_eq!(deleted["proposed"], "Delete row 5 on Sales");
    assert_eq!(deleted["cells_removed"], 3);
    assert_eq!(
        cell(tools.scratch(), 0, "B6").unwrap().formula.as_deref(),
        Some("SUM(B2:B5)")
    );
    let read = ok(&mut tools, "read_range", json!({"range": "C:C"}));
    assert_eq!(read["cells"], json!([]));

    let cols = ok(&mut tools, "insert_columns", json!({"column": "A"}));
    assert_eq!(cols["proposed"], "Insert column A on Sales");
    assert_eq!(
        cell(tools.scratch(), 0, "C6").unwrap().formula.as_deref(),
        Some("SUM(C2:C5)")
    );
    let gone = ok(
        &mut tools,
        "delete_columns",
        json!({"column": "$A", "count": 2}),
    );
    assert_eq!(gone["proposed"], "Delete columns A to B on Sales");

    assert!(err(&mut tools, "insert_rows", json!({"row": 0})).contains("between 1 and"));
    assert!(
        err(&mut tools, "insert_rows", json!({"row": 2, "count": 0})).contains("count must be")
    );
    assert!(err(&mut tools, "delete_rows", json!({"row": -1})).contains("invalid value"));
    assert!(err(&mut tools, "insert_columns", json!({"column": "3"})).contains("not a column"));
    assert!(
        err(
            &mut tools,
            "delete_columns",
            json!({"column": "XFD", "count": 2})
        )
        .contains("do not fit")
    );
}

#[test]
fn sheets_can_be_added_and_renamed() {
    let mut f = Fixture::new();
    let mut tools = f.tools();
    let added = ok(
        &mut tools,
        "add_sheet",
        json!({"name": "बजेट", "position": 1}),
    );
    assert_eq!(added["proposed"], "Add sheet 'बजेट'");
    assert_eq!(added["position"], 1);
    ok(
        &mut tools,
        "set_cells",
        json!({"start": "'बजेट'!A1", "rows": [["=Sales!B5"]]}),
    );
    assert_eq!(
        cell(tools.scratch(), 0, "A1").unwrap().value,
        CellValue::Number(242.5)
    );
    let outline = ok(&mut tools, "get_outline", json!({}));
    assert_eq!(outline["sheets"][0]["proposed"], "new sheet");
    assert_eq!(outline["sheets"][0]["proposed_cells"], 1);

    let renamed = ok(
        &mut tools,
        "rename_sheet",
        json!({"sheet": "sales", "new_name": "Q1 Sales"}),
    );
    assert_eq!(renamed["proposed"], "Rename sheet Sales to 'Q1 Sales'");
    assert_eq!(
        cell(tools.scratch(), 0, "A1").unwrap().formula.as_deref(),
        Some("'Q1 Sales'!B5")
    );
    let outline = ok(&mut tools, "get_outline", json!({}));
    assert_eq!(outline["sheets"][1]["proposed_rename_from"], "Sales");

    assert!(err(&mut tools, "add_sheet", json!({"name": "q1 sales"})).contains("already exists"));
    assert!(err(&mut tools, "add_sheet", json!({"name": "a/b"})).contains("contains one of"));
    assert!(err(&mut tools, "add_sheet", json!({"name": ""})).contains("is empty"));
    assert!(
        err(&mut tools, "add_sheet", json!({"name": "x", "position": 9}))
            .contains("between 1 and 4")
    );
    assert!(
        err(
            &mut tools,
            "rename_sheet",
            json!({"sheet": "Gone", "new_name": "x"})
        )
        .contains("'Gone'")
    );
}

#[test]
fn unknown_tools_and_bad_json_are_errors() {
    let mut f = Fixture::new();
    let mut tools = f.tools();
    let error = tools.call("delete_everything", "{}").unwrap_err();
    assert!(
        error.contains("no tool named") && error.contains("set_cells"),
        "{error}"
    );
    assert!(
        tools
            .call("read_range", "{not json")
            .unwrap_err()
            .contains("not valid JSON")
    );
}

#[test]
fn accepting_applies_everything_and_one_undo_restores() {
    let mut f = Fixture::new();
    let mut tools = f.tools();
    ok(&mut tools, "add_sheet", json!({"name": "Summary"}));
    ok(
        &mut tools,
        "set_cells",
        json!({"start": "Summary!A1", "rows": [["Total", "=Sales!B5*2"]]}),
    );
    ok(
        &mut tools,
        "format_range",
        json!({"range": "Summary!A1:B1", "bold": true}),
    );
    ok(&mut tools, "insert_rows", json!({"row": 2}));
    let expected = tools.scratch().clone();
    drop(tools);

    let mut real = f.original.clone();
    let mut history = History::new();
    f.suggestions.accept_all(&mut real, &mut history).unwrap();
    assert_eq!(
        real, expected,
        "accepted workbook equals what the tools showed"
    );
    assert!(f.suggestions.is_empty());
    assert!(history.undo(&mut real).unwrap());
    assert_eq!(real, workbook());
}

#[test]
fn a_proposal_that_needs_an_earlier_one_conflicts_alone() {
    let mut f = Fixture::new();
    let mut tools = f.tools();
    ok(&mut tools, "add_sheet", json!({"name": "Summary"}));
    ok(
        &mut tools,
        "set_cells",
        json!({"start": "Summary!A1", "rows": [[1]]}),
    );
    let second = tools.proposals()[1].id;
    drop(tools);
    let mut real = f.original.clone();
    let mut history = History::new();
    assert!(
        f.suggestions
            .accept(second, &mut real, &mut history)
            .is_err()
    );
    assert_eq!(real, workbook());
}

fn full_format() -> Value {
    json!({
        "range": "A1", "number_format": "0.00", "bold": true, "italic": false,
        "underline": true, "strike": false, "font": "Calibri", "size": 12,
        "font_color": "#000000", "fill_color": "none", "align": "center",
        "vertical": "top", "wrap": true, "borders": "all", "border_line": "thin",
        "border_color": "#808080",
    })
}

/// Example arguments using every property of each tool's schema.
fn full_example(name: &str) -> Value {
    match name {
        "get_outline" => json!({}),
        "read_range" => json!({"range": "A1:B2", "content": "values"}),
        "find" => {
            json!({"query": "Tea", "sheet": "Sales", "match_case": false, "whole_cell": false})
        }
        "set_cells" => {
            json!({"start": "D1", "rows": [["x", 1, true, null, "=1+1"]], "formats": [full_format()], "column_widths": [{"columns": "A", "width": 12}]})
        }
        "clear_range" => json!({"range": "A1"}),
        "format_range" => {
            json!({"formats": [full_format()], "column_widths": [{"columns": "B:C", "width": "auto"}]})
        }
        "insert_rows" | "delete_rows" => json!({"sheet": "Sales", "row": 2, "count": 1}),
        "insert_columns" | "delete_columns" => json!({"sheet": "Sales", "column": "B", "count": 1}),
        "add_sheet" => json!({"name": "New", "position": 1}),
        "rename_sheet" => json!({"sheet": "Sales", "new_name": "Renamed"}),
        "fill_formulas" => json!({"fills": [{"range": "C2:C4", "formula": "=B2*2"}]}),
        "sort_range" => json!({
            "range": "A1:B4", "by": [{"column": "B", "descending": true}], "header": true,
            "only_these_columns": true,
        }),
        "filter_range" => json!({
            "range": "A1:B4",
            "conditions": [{"column": "Amount", "keep": "between", "value": 50, "value2": 100}],
            "remove": false,
        }),
        "arrange_sheet" => json!({
            "sheet": "Sales", "merge": ["D1:E1"], "unmerge": ["G1:H1"], "freeze_rows": 1,
            "freeze_columns": 0, "row_heights": [{"rows": "1", "height": 24}],
            "hide": ["G:G"], "show": ["9:10"],
        }),
        "define_names" => json!({"names": [{"name": "Rate", "refers_to": "=0.13"}]}),
        "conditional_format" => json!({
            "rules": [{
                "range": "B2:B4", "when": "between", "value": 50, "value2": 100,
                "fill_color": "#FFC7CE", "font_color": "#9C0006", "bold": true,
            }],
            "clear": ["A1:A4"],
        }),
        "validate_cells" => json!({"rules": [{
            "range": "B2:B4", "allow": "decimal", "min": 0, "max": 500, "message": "0 to 500",
        }]}),
        "explain_errors" => json!({"range": "A1:B5"}),
        "insert_charts" => json!({
            "charts": [{
                "kind": "bar", "labels": "A1:A4", "values": ["B1:B4"], "title": "Sales",
                "x_title": "Item", "y_title": "Rs", "place": "D2",
            }],
            "delete": [], "sheet": "Sales",
        }),
        other => panic!("no example for {other}"),
    }
}

#[test]
fn schemas_match_what_the_tools_accept() {
    let defs = definitions();
    let names: Vec<&str> = defs.iter().map(|d| d.function.name.as_str()).collect();
    assert_eq!(names, TOOL_NAMES);
    for def in &defs {
        let name = def.function.name.as_str();
        let schema = &def.function.parameters;
        assert_eq!(schema["type"], "object", "{name}");
        assert_eq!(schema["additionalProperties"], false, "{name}");
        let properties = schema["properties"].as_object().unwrap();
        let required: Vec<&str> = schema["required"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        let example = full_example(name);
        let keys: Vec<&String> = example.as_object().unwrap().keys().collect();
        assert_eq!(
            keys,
            properties.keys().collect::<Vec<_>>(),
            "{name}: example covers the schema"
        );

        if let Some(fields) = schema["properties"]["formats"]["items"]["properties"].as_object() {
            let format = full_format();
            let keys: Vec<&String> = format.as_object().unwrap().keys().collect();
            assert_eq!(keys, fields.keys().collect::<Vec<_>>(), "{name}");
        }

        // Every property in the schema is accepted.
        let mut f = Fixture::new();
        f.original.sheets[0].merges = vec![CellRange {
            top: 0,
            left: 6,
            bottom: 0,
            right: 7,
        }];
        let mut tools = f.tools();
        if name == "conditional_format" {
            // So that there is something to clear.
            let mut rule = example["rules"][0].clone();
            rule["range"] = json!("A1:A4");
            ok(&mut tools, name, json!({"rules": [rule]}));
        }
        if let Err(error) = tools.call(name, &example.to_string()) {
            panic!("{name} rejected its full example: {error}");
        }
        // Where nothing is required, something must be given all the same.
        if ["arrange_sheet", "conditional_format", "insert_charts"].contains(&name) {
            assert!(
                required.is_empty() && tools_call_fails(name, &json!({})),
                "{name}"
            );
            continue;
        }
        // Only the required ones are enough.
        let least = schema["minProperties"].as_u64().unwrap_or(0) as usize;
        let mut minimal: serde_json::Map<String, Value> = example
            .as_object()
            .unwrap()
            .iter()
            .filter(|(k, _)| required.contains(&k.as_str()))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        for (k, v) in example.as_object().unwrap() {
            if minimal.len() < least {
                minimal.entry(k.clone()).or_insert_with(|| v.clone());
            }
        }
        // Fewer properties than minProperties are refused.
        if least > required.len() {
            let only_required: serde_json::Map<String, Value> = minimal
                .iter()
                .filter(|(k, _)| required.contains(&k.as_str()))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            assert!(
                tools_call_fails(name, &Value::Object(only_required)),
                "{name}"
            );
        }
        let mut f = Fixture::new();
        let mut tools = f.tools();
        if let Err(error) = tools.call(name, &Value::Object(minimal).to_string()) {
            panic!("{name} rejected its required arguments: {error}");
        }
        // Each required one is needed, and nothing outside the schema passes.
        for missing in &required {
            let mut args = example.clone();
            args.as_object_mut().unwrap().remove(*missing);
            let error = tools.call(name, &args.to_string()).unwrap_err();
            assert!(
                error.contains(&format!("missing field `{missing}`")),
                "{name}: {error}"
            );
        }
        let mut extra = example.clone();
        extra["surprise"] = json!(1);
        let error = tools.call(name, &extra.to_string()).unwrap_err();
        assert!(
            error.contains("unknown field `surprise`"),
            "{name}: {error}"
        );
    }
}

fn tools_call_fails(name: &str, args: &Value) -> bool {
    let mut f = Fixture::new();
    let mut tools = f.tools();
    tools.call(name, &args.to_string()).is_err()
}

#[test]
fn a_table_with_its_look_is_one_call() {
    let mut f = Fixture::new();
    let mut tools = f.tools();
    let result = ok(
        &mut tools,
        "set_cells",
        json!({
            "start": "'My Notes'!A3",
            "rows": [["Guest", "Paid on", "Amount"], ["Sita", "2026-12-16", "1200"], ["Hari", null, "1,200"]],
            // Addresses are on the sheet of the start.
            "formats": [
                {"range": "A3:C3", "bold": true, "fill_color": "navy", "font_color": "#FFF"},
                {"range": "C4:C5", "number_format": "#,##0"},
            ],
            "column_widths": [{"columns": "A:B", "width": 18}, {"columns": "C", "width": "auto"}],
        }),
    );
    assert_eq!(result["proposed"], "Set 'My Notes'!A3:C5");
    assert_eq!(result["cells"], 8);
    assert!(
        result["kept_as_text"].as_str().unwrap().starts_with("C5 "),
        "{result}"
    );
    assert_eq!(tools.proposals().len(), 1);
    let wb = tools.scratch();
    let style = |a1: &str| &wb.styles[cell(wb, 1, a1).unwrap().style.0 as usize];
    assert!(style("B3").bold);
    assert_eq!(style("B3").fill_color, Some(0x000080));
    assert_eq!(style("B3").font_color, Some(0xFFFFFF));
    assert_eq!(style("C4").number_format, "#,##0");
    // 1200 in quotes is a number, and the date a real one: 16 December 2026
    // is day 46372 in Excel.
    assert_eq!(cell(wb, 1, "C4").unwrap().value, CellValue::Number(1200.0));
    assert_eq!(cell(wb, 1, "B4").unwrap().value, CellValue::Number(46372.0));
    assert!(style("B4").number_format.contains("yy"));
    assert_eq!(
        cell(wb, 1, "C5"),
        Some(&Cell {
            style: cell(wb, 1, "C4").unwrap().style,
            ..text("1,200")
        })
    );
    let widths = &wb.sheets[1].col_widths;
    assert_eq!((widths[&0], widths[&1]), (18.0, 18.0));
    assert_eq!(cell(wb, 0, "A3"), Some(&text("Coffee")));

    // Nothing of a call is done when a part of it is wrong.
    let error = err(
        &mut tools,
        "set_cells",
        json!({"start": "A1", "rows": [[1]], "formats": [{"range": "A1:", "bold": true}]}),
    );
    assert!(error.contains("not a valid address"), "{error}");
}

#[test]
fn clear_meaning_in_other_words_is_understood() {
    let cases = [
        (
            "SetCells",
            r#"{"start": "=\"Sales\"!C1", "rows": "[[5]]"}"#,
            "Set Sales!C1",
        ),
        (
            "set_cells",
            r#"{"start": "'sales'!C1", "rows": 5}"#,
            "Set Sales!C1",
        ),
        (
            "clear_range",
            r#"{"range": "Sales!A1:Sales!B2"}"#,
            "Clear Sales!A1:B2",
        ),
        (
            "clear_range",
            r#"{"range": "'Sales!A1:B2'"}"#,
            "Clear Sales!A1:B2",
        ),
        (
            "clear_range",
            r#"{"range": "My Notes!$A$1"}"#,
            "Clear 'My Notes'!A1",
        ),
        (
            "format_range",
            r#"{"range": "A1", "Bold": "true"}"#,
            "Format Sales!A1",
        ),
        (
            "insert_rows",
            r#"{"row": "3", "count": 2.0}"#,
            "Insert rows 3 to 4 on Sales",
        ),
    ];
    for (name, args, label) in cases {
        let mut f = Fixture::new();
        let mut tools = f.tools();
        match tools.call(name, args) {
            Ok(done) => {
                let proposed = done["proposed"].as_str().unwrap();
                assert!(proposed.starts_with(label), "{args}: {proposed}");
            }
            Err(e) => panic!("{name} {args}: {e}"),
        }
    }
    let mut f = Fixture::new();
    let mut tools = f.tools();
    let all = ok(&mut tools, "read_range", json!({"range": "My Notes"}));
    assert_eq!(all["cells"], json!([{"cell": "A1", "value": "नमस्ते संसार"}]));
    // The name of a sheet alone is not enough to change something.
    for range in ["My Notes", "Sales!A1:'My Notes'!B2", "A:A10", "B2:B", "B"] {
        let error = err(&mut tools, "clear_range", json!({ "range": range }));
        assert!(
            error.contains("not a valid address") || error.contains("two sheets"),
            "{range}: {error}"
        );
    }
}
