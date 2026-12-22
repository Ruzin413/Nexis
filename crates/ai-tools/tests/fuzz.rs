//! Random tool calls never panic and never change the user's workbook.

use std::collections::HashMap;

use ed_ai_tools::{TOOL_NAMES, Tools};
use ed_formula::DateTime;
use ed_model::history::History;
use ed_model::sheet::{Cell, CellRef, CellValue, Sheet, Style, Workbook};
use ed_model::suggest::Suggestions;
use proptest::prelude::*;
use serde_json::{Map, Value, json};

const NOW: DateTime = DateTime {
    year: 2026,
    month: 12,
    day: 16,
    hour: 10,
    minute: 0,
    second: 0,
};

fn workbook() -> Workbook {
    let cell = |row, col, value: CellValue, formula: Option<&str>| {
        (
            CellRef { row, col },
            Cell {
                value,
                formula: formula.map(str::to_owned),
                ..Cell::default()
            },
        )
    };
    let sales = Sheet {
        name: "Sales".into(),
        cells: [
            cell(0, 0, CellValue::Text("Item".into()), None),
            cell(0, 1, CellValue::Text("Amount".into()), None),
            cell(1, 0, CellValue::Text("चिया".into()), None),
            cell(1, 1, CellValue::Number(120.0), None),
            cell(2, 1, CellValue::Number(80.0), None),
            cell(3, 1, CellValue::Number(200.0), Some("SUM(B2:B3)")),
            cell(3, 2, CellValue::Number(400.0), Some("'My Notes'!A1*2")),
        ]
        .into_iter()
        .collect(),
        ..Sheet::default()
    };
    let notes = Sheet {
        name: "My Notes".into(),
        cells: [cell(0, 0, CellValue::Number(200.0), None)]
            .into_iter()
            .collect(),
        ..Sheet::default()
    };
    Workbook {
        sheets: vec![sales, notes],
        styles: vec![
            Style::default(),
            Style {
                bold: true,
                ..Style::default()
            },
        ],
        date1904: false,
        ..Workbook::default()
    }
}

const KEYS: [&str; 22] = [
    "formats",
    "column_widths",
    "range",
    "start",
    "rows",
    "content",
    "query",
    "sheet",
    "match_case",
    "whole_cell",
    "number_format",
    "bold",
    "italic",
    "font_color",
    "fill_color",
    "row",
    "column",
    "count",
    "name",
    "position",
    "new_name",
    "bogus",
];

const STRINGS: [&str; 26] = [
    "A1",
    "B2:C3",
    "Sales!A1:B5",
    "'My Notes'!A1",
    "A:A",
    "1:3",
    "XFD1048576",
    "A1048576",
    "=SUM(B2:B4)",
    "=1/0",
    "=FOO(",
    "=Sales!B4*2",
    "=Nope!A1",
    "",
    "none",
    "#FF0000",
    "बजेट",
    "x/y",
    "Sales",
    "My Notes",
    "values",
    "formulas",
    "both",
    "0.00%",
    "'=text",
    "C",
];

fn leaf() -> impl Strategy<Value = Value> {
    prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(|n| json!(n)),
        (-5i64..2_000_000).prop_map(|n| json!(n)),
        any::<f64>()
            .prop_filter("finite", |n| n.is_finite())
            .prop_map(|n| json!(n)),
        prop::sample::select(STRINGS.to_vec()).prop_map(|s| json!(s)),
        "\\PC{0,12}".prop_map(Value::String),
    ]
}

fn value() -> impl Strategy<Value = Value> {
    leaf().prop_recursive(3, 40, 6, |inner| {
        prop_oneof![
            prop::collection::vec(prop::collection::vec(inner.clone(), 0..6), 0..6)
                .prop_map(|rows| json!(rows)),
            prop::collection::vec(inner, 0..4).prop_map(Value::Array),
        ]
    })
}

/// The required and optional keys of each tool.
fn keys_of(name: &str) -> (&'static [&'static str], &'static [&'static str]) {
    match name {
        "read_range" => (&["range"], &["content"]),
        "find" => (&["query"], &["sheet", "match_case", "whole_cell"]),
        "set_cells" => (&["start", "rows"], &["formats", "column_widths"]),
        "clear_range" => (&["range"], &[]),
        "format_range" => (&["formats"], &["column_widths"]),
        "one format" => (
            &["range"],
            &[
                "number_format",
                "bold",
                "italic",
                "underline",
                "font",
                "size",
                "font_color",
                "fill_color",
                "align",
                "vertical",
                "wrap",
                "borders",
                "border_line",
                "border_color",
            ],
        ),
        "one width" => (&["columns", "width"], &[]),
        "insert_rows" | "delete_rows" => (&["row"], &["sheet", "count"]),
        "insert_columns" | "delete_columns" => (&["column"], &["sheet", "count"]),
        "add_sheet" => (&["name"], &["position"]),
        "rename_sheet" => (&["sheet", "new_name"], &[]),
        _ => (&[], &KEYS),
    }
}

fn pick(options: &[&'static str]) -> BoxedStrategy<Value> {
    prop::sample::select(options.to_vec())
        .prop_map(|s| json!(s))
        .boxed()
}

/// Values that fit a key most of the time.
fn value_for(key: &str) -> BoxedStrategy<Value> {
    let fitting = match key {
        "start" => pick(&[
            "A1",
            "C2",
            "Sales!D1",
            "'My Notes'!B2",
            "B5",
            "A1048576",
            "XFD1",
            "B2:C3",
        ]),
        "range" => pick(&[
            "A1",
            "B2:C3",
            "Sales!A1:B5",
            "'My Notes'!A1",
            "A:A",
            "1:3",
            "C2",
            "Sales!D1",
            "A1048576",
            "XFD1",
            "B:B",
            "2:2",
            "'My Notes'!B2:C4",
        ]),
        "sheet" => pick(&["Sales", "My Notes", "sales", "Nope"]),
        "column" => pick(&["A", "B", "C", "XFD", "$B"]),
        "name" | "new_name" => pick(&["New", "बजेट", "Sales", "x/y", "", "Summary", "'q'"]),
        "content" => pick(&["values", "formulas", "both"]),
        "align" => pick(&["left", "center", "right", "justify", "general", "middle"]),
        "vertical" => pick(&["top", "center", "bottom"]),
        "borders" => pick(&["all", "outside", "top", "bottom", "none"]),
        "border_line" => pick(&["thin", "medium", "thick", "double"]),
        "font" => pick(&["Calibri", "Kokila", ""]),
        "size" => (0i64..500).prop_map(|n| json!(n)).boxed(),
        "columns" => pick(&["A", "B:D", "XFD", "D:B", "Sales!C", "5"]),
        "width" => prop_oneof![(0i64..300).prop_map(|n| json!(n)), Just(json!("auto"))].boxed(),
        "formats" => list_of("one format"),
        "column_widths" => list_of("one width"),
        "font_color" | "fill_color" | "border_color" => pick(&["#FF0000", "none", "00ff00", "red"]),
        "number_format" => pick(&["0.00", "General", "#,##0", "yyyy-mm-dd"]),
        "bold" | "italic" | "underline" | "wrap" | "match_case" | "whole_cell" => {
            any::<bool>().prop_map(Value::Bool).boxed()
        }
        "row" | "count" | "position" => (0i64..30).prop_map(|n| json!(n)).boxed(),
        "rows" => prop::collection::vec(prop::collection::vec(leaf(), 1..5), 1..5)
            .prop_map(|rows| json!(rows))
            .boxed(),
        _ => leaf().boxed(),
    };
    prop_oneof![6 => fitting, 1 => leaf(), 1 => value()].boxed()
}

/// One to three objects with the keys of `name`.
fn list_of(name: &'static str) -> BoxedStrategy<Value> {
    let (required, optional) = keys_of(name);
    let one = prop::sample::subsequence(optional.to_vec(), 0..=optional.len())
        .prop_flat_map(move |chosen| fields(required.iter().copied().chain(chosen).collect()))
        .prop_map(|pairs| pairs.into_iter().collect::<HashMap<_, _>>());
    prop::collection::vec(one, 1..4)
        .prop_map(|all| json!(all))
        .boxed()
}

fn fields(keys: Vec<&'static str>) -> impl Strategy<Value = Vec<(&'static str, Value)>> {
    keys.into_iter()
        .map(|k| value_for(k).prop_map(move |v| (k, v)))
        .collect::<Vec<_>>()
}

fn object(pairs: Vec<(&'static str, Value)>) -> String {
    Value::Object(
        pairs
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect::<Map<_, _>>(),
    )
    .to_string()
}

fn call() -> impl Strategy<Value = (String, String)> {
    tool_name().prop_flat_map(|name| {
        let (required, optional) = keys_of(&name);
        let all: Vec<&'static str> = required.iter().chain(optional).copied().collect();
        let usual = prop::sample::subsequence(optional.to_vec(), 0..=optional.len())
            .prop_flat_map(move |chosen| fields(required.iter().copied().chain(chosen).collect()))
            .prop_map(object);
        let any_keys = prop::sample::subsequence(all.clone(), 0..=all.len())
            .prop_flat_map(fields)
            .prop_map(object);
        let stray = prop::collection::btree_map(prop::sample::select(KEYS.to_vec()), value(), 0..4)
            .prop_map(|map| object(map.into_iter().collect()));
        let args = prop_oneof![
            12 => usual,
            2 => any_keys,
            1 => stray,
            1 => "\\PC{0,20}",
        ];
        (Just(name), args)
    })
}

fn tool_name() -> impl Strategy<Value = String> {
    prop_oneof![
        9 => prop::sample::select(TOOL_NAMES.to_vec()).prop_map(str::to_owned),
        1 => "[a-z_]{0,12}",
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn random_calls_never_panic_or_touch_the_workbook(
        calls in prop::collection::vec(call(), 1..8),
    ) {
        let original = workbook();
        let mut suggestions = Suggestions::new();
        let mut tools = Tools::new(original.clone(), &mut suggestions, "AI", 0, NOW);
        for (name, args) in &calls {
            let before = tools.scratch().clone();
            let proposals = tools.proposals().len();
            match tools.call(name, args) {
                Ok(result) => prop_assert!(result.is_object()),
                Err(message) => {
                    prop_assert!(!message.is_empty());
                    prop_assert_eq!(tools.scratch(), &before);
                    prop_assert_eq!(tools.proposals().len(), proposals);
                }
            }
        }
        let shown = tools.scratch().clone();
        drop(tools);
        prop_assert_eq!(&original, &workbook());

        // Accepting every proposal gives exactly what the tools showed, and
        // one undo brings the original back.
        let mut real = original.clone();
        let mut history = History::new();
        suggestions.accept_all(&mut real, &mut history).unwrap();
        prop_assert_eq!(&real, &shown);
        history.undo(&mut real).unwrap();
        prop_assert_eq!(&real, &original);
    }
}
