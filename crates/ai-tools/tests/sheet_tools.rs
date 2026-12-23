//! The tools for a sheet as a whole, against values worked out by hand.

use ed_ai_tools::Tools;
use ed_formula::DateTime;
use ed_model::history::History;
use ed_model::sheet::{
    Allowed, Anchor, Bounds, Cell, CellRange, CellRef, CellValue, DrawingKind, Relation, RuleKind,
    Sheet, Style, StyleId, Workbook,
};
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

fn area(from: &str, to: &str) -> CellRange {
    let (a, b) = (at(from), at(to));
    CellRange {
        top: a.row,
        left: a.col,
        bottom: b.row,
        right: b.col,
    }
}

/// `=` starts a formula, whose value follows after `=>`.
fn cell(text: &str) -> Cell {
    let value = |t: &str| match t.parse::<f64>() {
        Ok(n) => CellValue::Number(n),
        Err(_) if t.starts_with('#') => CellValue::Error(t.to_owned()),
        Err(_) => CellValue::Text(t.to_owned()),
    };
    match text.strip_prefix('=').and_then(|f| f.split_once("=>")) {
        Some((formula, shown)) => Cell {
            value: value(shown),
            formula: Some(formula.to_owned()),
            ..Cell::default()
        },
        None => Cell {
            value: value(text),
            ..Cell::default()
        },
    }
}

fn sheet(name: &str, rows: &[&[&str]]) -> Sheet {
    let mut sheet = Sheet {
        name: name.to_owned(),
        ..Sheet::default()
    };
    for (row, cells) in (0..).zip(rows) {
        for (col, text) in (0..).zip(*cells).filter(|(_, t)| !t.is_empty()) {
            sheet.cells.insert(CellRef { row, col }, cell(text));
        }
    }
    sheet
}

fn book(sheets: Vec<Sheet>) -> Workbook {
    let style = |number_format: &str| Style {
        number_format: number_format.to_owned(),
        ..Style::default()
    };
    Workbook {
        sheets,
        styles: vec![Style::default(), style("yyyy-mm-dd"), style("0%")],
        ..Workbook::default()
    }
}

/// Item, price, count, and the total of the row.
fn shop() -> Workbook {
    book(vec![sheet(
        "Shop",
        &[
            &["Item", "Price", "Count", "Total"],
            &["Tea", "20", "5", "=B2*C2=>100"],
            &["चिया", "15", "2", "=B3*C3=>30"],
            &["Coffee", "80", "1", "=B4*C4=>80"],
            &["bread", "50", "", "=B5*C5=>0"],
        ],
    )])
}

/// Runs calls on a book, checks that accepting everything gives what the
/// tools showed and that undo brings the book back.
fn run(original: &Workbook, calls: &[(&str, Value)]) -> (Workbook, Vec<Value>) {
    let mut suggestions = Suggestions::new();
    let mut tools = Tools::new(original.clone(), &mut suggestions, "AI", 0, NOW);
    let answers = calls
        .iter()
        .map(|(name, args)| match tools.call(name, &args.to_string()) {
            Ok(v) => v,
            Err(e) => panic!("{name} {args}: {e}"),
        })
        .collect();
    let shown = tools.scratch().clone();
    let mut real = original.clone();
    let mut history = History::new();
    suggestions.accept_all(&mut real, &mut history).unwrap();
    assert_eq!(real, shown);
    if history.can_undo() {
        history.undo(&mut real).unwrap();
    }
    assert_eq!(&real, original);
    (shown, answers)
}

fn refused(original: &Workbook, name: &str, args: Value) -> String {
    let mut suggestions = Suggestions::new();
    let mut tools = Tools::new(original.clone(), &mut suggestions, "AI", 0, NOW);
    let error = tools.call(name, &args.to_string()).unwrap_err();
    assert_eq!(tools.scratch(), original);
    error
}

fn value(wb: &Workbook, a1: &str) -> String {
    match wb.sheets[0].cells.get(&at(a1)).map(|c| &c.value) {
        None | Some(CellValue::Empty) => String::new(),
        Some(CellValue::Number(n)) => n.to_string(),
        Some(CellValue::Text(t)) => t.clone(),
        Some(CellValue::Bool(b)) => b.to_string(),
        Some(CellValue::Error(e)) => e.clone(),
    }
}

fn formula<'w>(wb: &'w Workbook, a1: &str) -> &'w str {
    let cell = wb.sheets[0].cells.get(&at(a1));
    cell.and_then(|c| c.formula.as_deref()).unwrap_or_default()
}

fn column(wb: &Workbook, col: &str, rows: std::ops::RangeInclusive<u32>) -> Vec<String> {
    rows.map(|r| value(wb, &format!("{col}{r}"))).collect()
}

#[test]
fn a_formula_fills_a_column() {
    let (wb, answers) = run(
        &shop(),
        &[(
            "fill_formulas",
            json!({"fills": [
                {"range": "E2:E5", "formula": "=sum(D$2:D2)"},
                {"range": "F2:F5", "formula": "=E2/$B$2"},
            ]}),
        )],
    );
    assert_eq!(formula(&wb, "E5"), "SUM(D$2:D5)");
    assert_eq!(formula(&wb, "F4"), "E4/$B$2");
    // Running totals of 100, 30, 80 and 0; then each divided by 20.
    assert_eq!(column(&wb, "E", 2..=5), ["100", "130", "210", "210"]);
    assert_eq!(column(&wb, "F", 2..=5), ["5", "6.5", "10.5", "10.5"]);
    assert_eq!(answers[0]["cells"], 8);
    assert_eq!(answers[0]["filled"][0]["last"]["value"], 210);
    // One fill without the list.
    let flat = json!({"range": "D2:D5", "formula": "=C2/B2"});
    let (wb, answers) = run(&shop(), &[("fill_formulas", flat)]);
    assert_eq!(value(&wb, "D2"), "0.25");
    assert_eq!(answers[0]["proposed"], "Fill Shop!D2:D5");
    assert!(answers[0]["overwrites_values"].is_null());
    let (_, answers) = run(
        &shop(),
        &[(
            "fill_formulas",
            json!({"range": "C2:C5", "formula": "=1/0"}),
        )],
    );
    assert_eq!(answers[0]["overwritten"], json!(["C2", "C3", "C4"]));
    assert_eq!(answers[0]["filled"][0]["cells_with_errors"], 4);
    let whole = refused(
        &shop(),
        "fill_formulas",
        json!({"range": "E:E", "formula": "=D2"}),
    );
    assert!(whole.contains("D5"), "{whole}");
    let plain = refused(
        &shop(),
        "fill_formulas",
        json!({"range": "E2:E5", "formula": "12"}),
    );
    assert!(plain.contains("start with ="), "{plain}");
}

#[test]
fn rows_are_sorted_with_their_formulas() {
    for by in ["Price", "B", "price"] {
        let args = json!({"range": "A1:D5", "by": [{"column": by, "descending": true}]});
        let (wb, answers) = run(&shop(), &[("sort_range", args)]);
        assert_eq!(
            column(&wb, "A", 1..=5),
            ["Item", "Coffee", "bread", "Tea", "चिया"]
        );
        assert_eq!(column(&wb, "D", 2..=5), ["80", "0", "100", "30"]);
        assert_eq!(formula(&wb, "D2"), "B2*C2");
        assert_eq!(formula(&wb, "D4"), "B4*C4");
        assert_eq!(answers[0]["header"], true);
    }
    // Case does not count, and blank cells come last both ways.
    let by = |c: &str, d: bool| json!({"range": "A1:D5", "by": {"column": c, "descending": d}});
    let (wb, _) = run(&shop(), &[("sort_range", by("A", false))]);
    assert_eq!(column(&wb, "A", 2..=5), ["bread", "Coffee", "Tea", "चिया"]);
    let (wb, _) = run(&shop(), &[("sort_range", by("Count", true))]);
    assert_eq!(column(&wb, "A", 2..=5), ["Tea", "चिया", "Coffee", "bread"]);
    let (wb, _) = run(&shop(), &[("sort_range", by("Count", false))]);
    assert_eq!(column(&wb, "A", 2..=5), ["Coffee", "चिया", "Tea", "bread"]);
}

#[test]
fn sorting_never_tears_rows_apart() {
    let by = json!([{"column": "A"}]);
    let part = refused(&shop(), "sort_range", json!({"range": "A1:B5", "by": by}));
    assert!(part.contains("Sort A1:D5 instead"), "{part}");
    let args = json!({"range": "A2:A5", "by": by, "header": false, "only_these_columns": true});
    let (wb, _) = run(&shop(), &[("sort_range", args)]);
    assert_eq!(column(&wb, "A", 2..=5), ["bread", "Coffee", "Tea", "चिया"]);
    assert_eq!(column(&wb, "B", 2..=5), ["20", "15", "80", "50"]);
    let unknown = refused(
        &shop(),
        "sort_range",
        json!({"range": "A1:D5", "by": [{"column": "Colour"}]}),
    );
    assert!(unknown.contains("Item, Price, Count, Total"), "{unknown}");
    let mut merged = shop();
    merged.sheets[0].merges = vec![area("A2", "A3")];
    let error = refused(&merged, "sort_range", json!({"range": "A1:D5", "by": by}));
    assert!(error.contains("Unmerge"), "{error}");
}

fn hidden(wb: &Workbook) -> Vec<u32> {
    let rows = &wb.sheets[0].hidden_rows;
    (1..=20).filter(|r| rows.contains(r - 1)).collect()
}

#[test]
fn filters_hide_the_other_rows() {
    let filter = |conditions: Value| {
        let args = json!({"range": "A1:D5", "conditions": conditions});
        run(&shop(), &[("filter_range", args)])
    };
    for (condition, expected) in [
        (
            json!({"column": "Price", "keep": "greater", "value": 20}),
            vec![2, 3],
        ),
        (
            json!({"column": "Price", "keep": "between", "value": 20, "value2": 50}),
            vec![3, 4],
        ),
        (
            json!({"column": "Item", "keep": "equal", "value": "TEA"}),
            vec![3, 4, 5],
        ),
        (
            json!({"column": "Item", "keep": "equal", "value": ["tea", "चिया", "bread"]}),
            vec![4],
        ),
        (
            json!({"column": "A", "keep": "contains", "value": "e"}),
            vec![3],
        ),
        (
            json!({"column": "A", "keep": "not_contains", "value": "e"}),
            vec![2, 4, 5],
        ),
        (
            json!({"column": "A", "keep": "begins", "value": "चि"}),
            vec![2, 4, 5],
        ),
        (json!({"column": "Count", "keep": "blank"}), vec![2, 3, 4]),
        (json!({"column": "Count", "keep": "not_blank"}), vec![5]),
        (
            json!({"column": "Price", "keep": "top", "value": 2}),
            vec![2, 3],
        ),
        (
            json!({"column": "Price", "keep": "bottom", "value": 1}),
            vec![2, 4, 5],
        ),
        // The average of 20, 15, 80 and 50 is 41.25.
        (
            json!({"column": "Price", "keep": "above_average"}),
            vec![2, 3],
        ),
    ] {
        let (wb, answers) = filter(json!([condition]));
        assert_eq!(hidden(&wb), expected, "{condition}");
        assert_eq!(answers[0]["rows_hidden"], expected.len(), "{condition}");
        let filter = wb.sheets[0].filter.as_ref().unwrap();
        assert_eq!(filter.range, area("A1", "D5"));
        assert_eq!(filter.columns.len(), 1);
    }
    let both = json!([
        {"column": "Price", "keep": "greater", "value": 15},
        {"column": "Total", "keep": "greater", "value": 0},
    ]);
    let (wb, _) = filter(both);
    assert_eq!(hidden(&wb), [3, 5]);
    let (again, _) = run(
        &wb,
        &[("filter_range", json!({"range": "A1:D5", "remove": true}))],
    );
    assert_eq!(hidden(&again), [0u32; 0]);
    assert!(again.sheets[0].filter.is_none());
    let twice = json!({"range": "A1:D5", "conditions": [
        {"column": "Price", "keep": "greater", "value": 15},
        {"column": "B", "keep": "less", "value": 60},
    ]});
    let error = refused(&shop(), "filter_range", twice);
    assert!(error.contains("two conditions"), "{error}");
}

#[test]
fn a_filter_reads_what_cells_show() {
    // 46372 is 16 December 2026.
    let mut wb = book(vec![sheet(
        "Bills",
        &[&["Paid", "Rate"], &["46372", "0.13"], &["46373", "0.05"]],
    )]);
    for (a1, style) in [("A2", 1), ("A3", 1), ("B2", 2), ("B3", 2)] {
        wb.sheets[0].cells.get_mut(&at(a1)).unwrap().style = StyleId(style);
    }
    for (condition, expected) in [
        (
            json!({"column": "Paid", "keep": "equal", "value": "2026-12-16"}),
            [3],
        ),
        (
            json!({"column": "Paid", "keep": "greater", "value": "2026-12-16"}),
            [2],
        ),
        (
            json!({"column": "Rate", "keep": "equal", "value": "13%"}),
            [3],
        ),
        (json!({"column": "Rate", "keep": "less", "value": 0.1}), [2]),
    ] {
        let args = json!({"range": "A1:B3", "conditions": condition});
        let (shown, _) = run(&wb, &[("filter_range", args)]);
        assert_eq!(hidden(&shown), expected, "{condition}");
    }
}

#[test]
fn a_sheet_is_arranged_in_one_suggestion() {
    let mut start = shop();
    start.sheets[0].cells.remove(&at("B1"));
    let args = json!({
        "merge": "A1:B1",
        "freeze_rows": 1,
        "freeze_columns": "1",
        "row_heights": [{"rows": "1", "height": 30}, {"rows": "2:4", "height": 18.5}],
        "hide": ["C", "7:9"],
    });
    let (wb, answers) = run(&start, &[("arrange_sheet", args)]);
    let sheet = &wb.sheets[0];
    assert_eq!(sheet.merges, [area("A1", "B1")]);
    assert_eq!((sheet.frozen.rows, sheet.frozen.cols), (1, 1));
    assert_eq!(sheet.row_heights.get(0), Some(30.0));
    assert_eq!(sheet.row_heights.get(3), Some(18.5));
    assert_eq!(sheet.row_heights.get(4), None);
    assert!(sheet.hidden_cols.contains(2) && !sheet.hidden_cols.contains(3));
    assert_eq!(hidden(&wb), [7, 8, 9]);
    assert!(answers[0]["suggestion"].as_u64().is_some());
    let back = json!({"unmerge": ["A1"], "show": ["C", "8"], "freeze_rows": 0});
    let (wb, _) = run(&wb, &[("arrange_sheet", back)]);
    assert!(wb.sheets[0].merges.is_empty());
    assert_eq!(hidden(&wb), [7, 9]);
    assert_eq!(wb.sheets[0].frozen.rows, 0);

    let lost = refused(&shop(), "arrange_sheet", json!({"merge": ["A1:B1"]}));
    assert!(lost.contains("lose the content of B1"), "{lost}");
    let nothing = refused(&shop(), "arrange_sheet", json!({}));
    assert!(nothing.contains("freeze_rows"), "{nothing}");
}

#[test]
fn names_can_be_used_in_formulas() {
    let (wb, _) = run(
        &shop(),
        &[
            (
                "define_names",
                json!({"names": [
                    {"name": "Totals", "refers_to": "D2:D5"},
                    {"name": "कर_दर", "refers_to": "=0.13"},
                ]}),
            ),
            (
                "set_cells",
                json!({"start": "F1", "rows": [["=SUM(Totals)*कर_दर"]]}),
            ),
        ],
    );
    assert_eq!(wb.names[0].formula, "Shop!$D$2:$D$5");
    assert_eq!(wb.names[1].formula, "0.13");
    // 13% of 210.
    let Some(CellValue::Number(n)) = wb.sheets[0].cells.get(&at("F1")).map(|c| &c.value) else {
        panic!("no number");
    };
    assert!((n - 27.3).abs() < 1e-9);
    for (name, to, why) in [
        ("B2", "D2:D5", "address of a cell"),
        ("Tax rate", "D2:D5", "letters"),
        ("Tax", "=D2*2", "sheet in front"),
    ] {
        let args = json!({"names": [{"name": name, "refers_to": to}]});
        let error = refused(&shop(), "define_names", args);
        assert!(error.contains(why), "{error}");
    }
}

#[test]
fn rules_format_cells_by_value() {
    let args = json!({"rules": [
        {"range": "D2:D5", "when": "greater", "value": 50, "fill_color": "#C6EFCE"},
        {"range": "A2:D5", "when": "formula", "value": "=$C2=\"\""},
        {"range": "B2:B5", "when": "color_scale"},
        {"range": "A2:A5", "when": "equal", "value": "Tea"},
        {"range": "C2:C5", "when": "top", "value": 3},
    ]});
    let (wb, answers) = run(&shop(), &[("conditional_format", args)]);
    let rules = &wb.sheets[0].rules;
    let kinds: Vec<&RuleKind> = rules.iter().map(|r| &r.kind).collect();
    let compare = |op, a: &str| RuleKind::Compare {
        op,
        a: a.to_owned(),
        b: None,
    };
    assert_eq!(*kinds[0], compare(Relation::Greater, "50"));
    assert_eq!(*kinds[1], RuleKind::Formula("$C2=\"\"".into()));
    assert!(matches!(kinds[2], RuleKind::Scale(points) if points.len() == 3));
    assert_eq!(*kinds[3], compare(Relation::Equal, "\"Tea\""));
    assert!(matches!(
        kinds[4],
        RuleKind::Top {
            count: 3,
            percent: false,
            bottom: false
        }
    ));
    assert_eq!(rules[0].look.fill_color, Some(0xC6EFCE));
    assert_eq!(rules[1].look.fill_color, Some(0xFFC7CE));
    assert_eq!(rules[0].ranges, [area("D2", "D5")]);
    assert_eq!(answers[0]["rules"][0]["relative_to"], "D2");
    // A formula follows the first cell of what is left.
    let (wb, _) = run(&wb, &[("conditional_format", json!({"clear": ["A1:D3"]}))]);
    let left = wb.sheets[0]
        .rules
        .iter()
        .find(|r| matches!(r.kind, RuleKind::Formula(_)));
    let left = left.unwrap();
    assert_eq!(left.ranges, [area("A4", "D5")]);
    assert_eq!(left.kind, RuleKind::Formula("$C4=\"\"".into()));
    let missing = json!({"rules": [{"range": "A1", "when": "between", "value": 3}]});
    let error = refused(&shop(), "conditional_format", missing);
    assert!(error.contains("value2 is missing"), "{error}");
}

#[test]
fn entries_can_be_limited() {
    let args = json!({"rules": [
        {"range": "E2:E5", "allow": "list", "values": ["Yes", "No", "सायद"]},
        {"range": "F2:F5", "allow": "list", "list_range": "A2:A5"},
        {"range": "C2:C5", "allow": "whole", "min": 0, "max": 100, "message": "From 0 to 100."},
        {"range": "G2:G5", "allow": "date", "min": "2026-12-16"},
    ]});
    let (wb, _) = run(&shop(), &[("validate_cells", args)]);
    let all = &wb.sheets[0].validations;
    assert_eq!(all[0].kind, Allowed::List("\"Yes,No,सायद\"".into()));
    assert_eq!(all[1].kind, Allowed::List("Shop!$A$2:$A$5".into()));
    assert_eq!(
        all[2].kind,
        Allowed::Whole(Bounds {
            op: Relation::Between,
            a: "0".into(),
            b: Some("100".into())
        })
    );
    assert_eq!(all[2].error.as_ref().unwrap().text, "From 0 to 100.");
    assert_eq!(
        all[3].kind,
        Allowed::Date(Bounds {
            op: Relation::GreaterOrEqual,
            a: "46372".into(),
            b: None
        })
    );
    assert!(all.iter().all(|v| v.checks && v.dropdown && v.allow_blank));
    // A new rule takes the place of the old one in its cells only.
    let (wb, _) = run(
        &wb,
        &[(
            "validate_cells",
            json!({"rules": [{"range": "E2:E3", "allow": "anything"}]}),
        )],
    );
    assert_eq!(wb.sheets[0].validations[0].ranges, [area("E4", "E5")]);
    let comma = json!({"rules": [{"range": "E2", "allow": "list", "values": ["1,5", "2"]}]});
    let error = refused(&shop(), "validate_cells", comma);
    assert!(error.contains("list_range"), "{error}");
}

fn why(wb: &Workbook) -> Vec<Value> {
    let (same, answers) = run(wb, &[("explain_errors", json!({}))]);
    assert_eq!(&same, wb);
    answers[0]["errors"].as_array().unwrap().clone()
}

#[test]
fn errors_are_traced_to_their_cause() {
    let wb = book(vec![
        sheet(
            "Orders",
            &[
                &["Item", "Count", "Price", "Total"],
                &[
                    "Suger",
                    "2",
                    "=VLOOKUP(A2,Prices!A1:B4,2,FALSE)=>#N/A",
                    "=B2*C2=>#N/A",
                ],
                &[
                    "Tea",
                    "two",
                    "=VLOOKUP(A3,Prices!A1:B4,2,FALSE)=>20",
                    "=B3*C3=>#VALUE!",
                ],
                &["", "", "", "=SUM(D2:D3)=>#N/A"],
                &["", "0", "=C3/B5=>#DIV/0!", ""],
                &["104", "", "=MATCH(A6,Prices!A1:A4,0)=>#N/A", ""],
            ],
        ),
        sheet(
            "Prices",
            &[
                &["Sugar", "90"],
                &["Tea", "20"],
                &["Salt", "=1/0=>#DIV/0!"],
                &["x104", "7"],
            ],
        ),
    ]);
    let mut wb = wb;
    wb.sheets[1].cells.get_mut(&at("A4")).unwrap().value = CellValue::Text("104".into());
    let all = why(&wb);
    let of = |name: &str| {
        let one = all.iter().find(|e| e["cell"] == name);
        one.unwrap_or_else(|| panic!("{name} is not in {all:?}"))
    };
    let lookup = of("Orders!C2");
    assert_eq!(lookup["looked_for"], "Suger");
    assert_eq!(lookup["looked_in"], "Prices!A1:A4");
    assert_eq!(
        lookup["closest"][0],
        json!({"cell": "Prices!A1", "value": "Sugar"})
    );
    // The total of the row and the sum below it are not causes.
    assert_eq!(lookup["breaks"], json!(["Orders!D2", "Orders!D4"]));
    let text = of("Orders!D3");
    assert!(
        text["because"]
            .as_str()
            .unwrap()
            .contains("B3 is the text \"two\"")
    );
    let zero = of("Orders!C5");
    assert!(zero["because"].as_str().unwrap().contains("B5 is 0"));
    assert_eq!(zero["values"], json!({"C3": 20, "B5": 0}));
    let kind = of("Orders!C6");
    assert!(
        kind["because"]
            .as_str()
            .unwrap()
            .contains("a number and the one there is text")
    );
    assert_eq!(all.len(), 5);
    assert!(why(&shop()).is_empty());
}

#[test]
fn unusual_errors_are_explained() {
    let wb = book(vec![sheet(
        "Sums",
        &[
            &["=1+SUMM(B1)=>#NAME?", "=B2+#REF!=>#REF!", "#N/A"],
            &[
                "=IF(TRUE,A9/B9,1/0)=>#DIV/0!",
                "",
                "=IFERROR(1/0,2)+LET(x,0,1/x)=>#DIV/0!",
            ],
        ],
    )]);
    let all = why(&wb);
    let of = |name: &str| all.iter().find(|e| e["cell"] == name).unwrap();
    let because = |name: &str| of(name)["because"].as_str().unwrap().to_owned();
    assert_eq!(of("Sums!A1")["failing_part"], "SUMM(B1)");
    assert!(because("Sums!A1").contains("spelling"));
    assert!(because("Sums!B1").contains("deleted"));
    assert!(because("Sums!C1").contains("no formula"));
    assert_eq!(of("Sums!A2")["failing_part"], "A9/B9");
    assert_eq!(of("Sums!C2")["failing_part"], "LET(x,0,1/x)");
}

fn charts(wb: &Workbook) -> Vec<(String, String, Vec<String>)> {
    let all = wb.sheets[0].drawings.iter();
    all.map(|d| {
        let DrawingKind::Chart(part) = &d.kind else {
            panic!("{d:?}")
        };
        (d.name.clone(), part.xml.to_string(), part.refs.clone())
    })
    .collect()
}

/// Every tag is closed in its order.
fn well_formed(xml: &str) {
    let mut open: Vec<&str> = Vec::new();
    for part in xml.split('<').skip(1) {
        let (tag, _) = part.split_once('>').unwrap();
        let name = tag.split_whitespace().next().unwrap();
        if let Some(name) = name.strip_prefix('/') {
            assert_eq!(open.pop(), Some(name));
        } else if !tag.ends_with(['/', '?']) {
            open.push(name);
        }
    }
    assert!(open.is_empty(), "{open:?}");
}

#[test]
fn a_chart_is_made_of_cells() {
    let chart = json!({"charts": [{
        "kind": "column", "labels": "A1:A5", "values": ["D1:D5", "B1:B5"],
        "title": "Tea & more", "y_title": "Rs",
    }]});
    let (wb, answers) = run(&shop(), &[("insert_charts", chart)]);
    assert_eq!(answers[0]["proposed"], "Insert a column chart “Tea & more”");
    assert_eq!(answers[0]["charts"][0]["series"], json!(["Total", "Price"]));
    let all = charts(&wb);
    let (name, xml, refs) = &all[0];
    assert_eq!(name, "Chart 1");
    // Headings are the names of the series, not values.
    let expect = [
        "Shop!$D$1",
        "Shop!$A$2:$A$5",
        "Shop!$D$2:$D$5",
        "Shop!$B$1",
        "Shop!$A$2:$A$5",
        "Shop!$B$2:$B$5",
    ];
    assert_eq!(refs, &expect);
    // The formulas in the file are the same, in the same order.
    let inside = xml.split("<c:f>").skip(1);
    let inside: Vec<&str> = inside.map(|f| f.split_once('<').unwrap().0).collect();
    assert_eq!(inside, expect);
    assert!(xml.contains("<a:t>Tea &amp; more</a:t>") && xml.contains("<a:t>Rs</a:t>"));
    assert!(xml.contains("<c:barDir val=\"col\"/>") && xml.contains("<c:legend>"));
    well_formed(xml);
    // Column F is the second one after the cells.
    let Anchor::Cell { from, .. } = wb.sheets[0].drawings[0].anchor else {
        panic!()
    };
    assert_eq!(from.cell, at("F1"));
}

#[test]
fn every_kind_of_chart_is_sound() {
    for kind in [
        "column",
        "stacked_column",
        "bar",
        "stacked_bar",
        "line",
        "area",
        "pie",
        "doughnut",
    ] {
        let chart = json!({"charts": [{"kind": kind, "labels": "A2:A5", "values": "D1:D5"}]});
        let (wb, _) = run(&shop(), &[("insert_charts", chart)]);
        let (_, xml, refs) = &charts(&wb)[0];
        well_formed(xml);
        assert_eq!(
            refs,
            &["Shop!$D$1", "Shop!$A$2:$A$5", "Shop!$D$2:$D$5"],
            "{kind}"
        );
    }
    let chart = json!({"charts": [{"kind": "scatter", "labels": "B2:B5", "values": ["D2:D5"]}]});
    let (wb, _) = run(&shop(), &[("insert_charts", chart)]);
    let (_, xml, refs) = &charts(&wb)[0];
    well_formed(xml);
    assert!(
        xml.contains("<c:xVal><c:numRef><c:f>Shop!$B$2:$B$5</c:f>"),
        "{xml}"
    );
    assert_eq!(refs, &["Shop!$B$2:$B$5", "Shop!$D$2:$D$5"]);
}

#[test]
fn years_over_a_table_are_headings() {
    let rows: [&[&str]; 3] = [
        &["", "2024", "2025"],
        &["Tea", "120", "150"],
        &["Milk", "80", "95"],
    ];
    let wb = book(vec![sheet("It's", &rows)]);
    let chart = json!({"charts": [{"kind": "line", "labels": "A2:A3", "values": ["B1:C3"]}]});
    let (wb, _) = run(&wb, &[("insert_charts", chart)]);
    let expect = [
        "'It''s'!$B$1",
        "'It''s'!$A$2:$A$3",
        "'It''s'!$B$2:$B$3",
        "'It''s'!$C$1",
        "'It''s'!$A$2:$A$3",
        "'It''s'!$C$2:$C$3",
    ];
    assert_eq!(charts(&wb)[0].2, expect);
}

#[test]
fn charts_stand_apart_and_can_be_changed_and_deleted() {
    let one = |kind: &str| json!({"kind": kind, "labels": "A2:A5", "values": ["D2:D5"]});
    let two = json!({"charts": [one("bar"), one("pie")]});
    let (wb, _) = run(&shop(), &[("insert_charts", two)]);
    let rows: Vec<u32> = wb.sheets[0]
        .drawings
        .iter()
        .map(|d| match d.anchor {
            Anchor::Cell { from, .. } => from.cell.row,
            _ => panic!(),
        })
        .collect();
    // A chart is 288 pixels high, a row 20.
    assert!(rows[1] >= rows[0] + 15, "{rows:?}");
    let mut line = one("line");
    line["replaces"] = json!("chart 1");
    let change = json!({"charts": [line], "delete": ["Chart 2"]});
    let (new, answers) = run(&wb, &[("insert_charts", change)]);
    assert_eq!(
        answers[0]["proposed"],
        "Change a line chart; Delete a chart"
    );
    let all = charts(&new);
    assert_eq!((all.len(), all[0].0.as_str()), (1, "Chart 1"));
    assert!(all[0].1.contains("<c:lineChart>"));
    assert_eq!(
        new.sheets[0].drawings[0].anchor,
        wb.sheets[0].drawings[0].anchor
    );
    let e = refused(&wb, "insert_charts", json!({"delete": ["Sales"]}));
    assert!(e.contains("Chart 1, Chart 2"), "{e}");
}

#[test]
fn charts_that_would_show_nothing_are_refused() {
    let wb = shop();
    for (chart, expect) in [
        (
            json!({"kind": "pie", "values": ["A2:A5"]}),
            "holds no numbers",
        ),
        (
            json!({"kind": "pie", "labels": "A2:A5", "values": ["B2:D5"]}),
            "one series",
        ),
        (
            json!({"kind": "bar", "labels": "A2:A3", "values": ["B2:B5"]}),
            "same rows",
        ),
        (json!({"kind": "scatter", "values": ["B2:B5"]}), "x values"),
        (
            json!({"kind": "scatter", "labels": "A2:A5", "values": ["B2:B5"]}),
            "must be numbers",
        ),
        (json!({"kind": "bar", "values": ["H1:H9"]}), "empty"),
        (json!({"kind": "bar", "values": []}), "empty"),
        (
            json!({"kind": "bar", "labels": "A2:B5", "values": ["D2:D5"]}),
            "one column or one row",
        ),
    ] {
        let e = refused(&wb, "insert_charts", json!({"charts": [chart]}));
        assert!(e.contains(expect), "{chart}: {e}");
    }
}

/// A budget came with a pie at A28 and columns at J28: a hole of five
/// columns, and three pages wide in print.
#[test]
fn charts_stand_in_a_row_and_a_new_sheet_prints_one_page_wide() {
    let empty = book(vec![sheet("Budget", &[])]);
    let cells = json!({"start": "A1", "rows": [["Part", "Cost"], ["Food", 170000], ["Hall", 60000]],
        "column_widths": [{"columns": "A", "width": 22}]});
    let chart = |place: &str| json!({"kind": "column", "values": "B1:B3", "labels": "A2:A3", "place": place});
    let charts = json!({"charts": [chart("A28"), chart("J28"), chart("A50")]});
    let (wb, _) = run(
        &empty,
        &[
            ("set_cells", cells.clone()),
            ("insert_charts", charts.clone()),
        ],
    );
    let s = &wb.sheets[0];
    let from = |i: usize| match s.drawings[i].anchor {
        Anchor::Cell { from, .. } => from,
        other => panic!("{other:?}"),
    };
    // The first is 480 pixels wide: A with 159 and five columns with 64
    // take 479. After a gap of 12.6 the second begins in G.
    let (first, second) = (from(0), from(1));
    assert_eq!((first.cell, second.cell), (at("A28"), at("G28")));
    assert_eq!(second.dx, (480 - 159 - 5 * 64) * 9_525 + 120_000);
    assert_eq!(from(2).cell, at("A50"));
    assert!(s.page.fit.on && s.page.landscape);
    assert_eq!((s.page.fit.wide, s.page.fit.tall), (1, 0));
    // The user's own sheet keeps its page.
    let (wb, _) = run(
        &shop(),
        &[(
            "insert_charts",
            json!({"charts": [
        {"kind": "column", "values": "B1:B3", "place": "A28"}]}),
        )],
    );
    assert!(!wb.sheets[0].page.fit.on);
}
