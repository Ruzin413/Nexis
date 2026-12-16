//! Typed entries against what Excel stores.

use ed_grid::entry::{Entry, EntryError, edit_text, parse_entry};
use ed_model::sheet::{Cell, CellValue};

fn value(text: &str) -> (CellValue, Option<&'static str>) {
    match parse_entry(text, false) {
        Ok(Entry::Value { value, format }) => (value, format),
        other => panic!("{text:?} gave {other:?}"),
    }
}

fn number(text: &str) -> (f64, Option<&'static str>) {
    match value(text) {
        (CellValue::Number(n), f) => (n, f),
        other => panic!("{text:?} gave {other:?}"),
    }
}

#[test]
fn numbers_with_the_format_excel_picks() {
    assert_eq!(number("123"), (123.0, None));
    assert_eq!(number("  42 "), (42.0, None));
    assert_eq!(number("-1.5"), (-1.5, None));
    assert_eq!(number("(3)"), (-3.0, None));
    assert_eq!(number("1,234"), (1234.0, Some("#,##0")));
    assert_eq!(number("1,234.5"), (1234.5, Some("#,##0.00")));
    assert_eq!(number("12%"), (0.12, Some("0%")));
    assert_eq!(number("12.5%"), (0.125, Some("0.00%")));
    assert_eq!(number("$5"), (5.0, Some("$#,##0")));
    assert_eq!(number("$5.50"), (5.5, Some("$#,##0.00")));
    assert_eq!(number("1e3"), (1000.0, Some("0.00E+00")));
    // Excel keeps 15 significant digits.
    assert_eq!(number("1234567890123456789").0, 1_234_567_890_123_450_000.0);
}

#[test]
fn dates_and_times_become_serial_numbers() {
    assert_eq!(number("2/14/2008"), (39_492.0, Some("m/d/yyyy")));
    assert_eq!(number("2008-02-14").0, 39_492.0);
    assert_eq!(number("15-Apr-2011"), (40_648.0, Some("d-mmm-yy")));
    assert_eq!(number("4:30 PM"), (0.6875, Some("h:mm AM/PM")));
    assert_eq!(number("16:30:15").1, Some("h:mm:ss"));
    assert_eq!(number("16:30").1, Some("h:mm"));
    assert_eq!(
        number("2/14/2008 16:30"),
        (39_492.687_5, Some("m/d/yyyy h:mm"))
    );
}

#[test]
fn other_kinds() {
    assert_eq!(value("true"), (CellValue::Bool(true), None));
    assert_eq!(value("FALSE"), (CellValue::Bool(false), None));
    assert_eq!(value("#n/a"), (CellValue::Error("#N/A".into()), None));
    assert_eq!(value("'123"), (CellValue::Text("123".into()), None));
    assert_eq!(value("hello"), (CellValue::Text("hello".into()), None));
    assert_eq!(
        value("नमस्ते संसार"),
        (CellValue::Text("नमस्ते संसार".into()), None)
    );
    assert_eq!(
        value("12 apples"),
        (CellValue::Text("12 apples".into()), None)
    );
    assert_eq!(parse_entry("", false), Ok(Entry::Clear));
    assert_eq!(
        parse_entry("=sum(a1:a2)", false),
        Ok(Entry::Formula("SUM(A1:A2)".into()))
    );
    assert!(matches!(
        parse_entry("=1+", false),
        Err(EntryError::Formula { .. })
    ));
    assert!(matches!(
        parse_entry("=SUM(1", false),
        Err(EntryError::Formula { .. })
    ));
    assert_eq!(
        parse_entry(&"x".repeat(32_768), false),
        Err(EntryError::TooLong)
    );
}

fn cell(value: CellValue) -> Cell {
    Cell {
        value,
        ..Cell::default()
    }
}

#[test]
fn edit_text_types_back_to_the_same_content() {
    let text = |v: CellValue, code: &str| edit_text(Some(&cell(v)), code, false);
    assert_eq!(text(CellValue::Text("123".into()), ""), "'123");
    assert_eq!(text(CellValue::Text("TRUE".into()), ""), "'TRUE");
    assert_eq!(text(CellValue::Text("'quoted".into()), ""), "''quoted");
    assert_eq!(text(CellValue::Text("plain".into()), ""), "plain");
    assert_eq!(text(CellValue::Number(39_492.0), "d-mmm-yy"), "2/14/2008");
    assert_eq!(text(CellValue::Number(0.6875), "h:mm"), "4:30:00 PM");
    assert_eq!(text(CellValue::Number(0.125), "0.00%"), "12.5%");
    assert_eq!(text(CellValue::Number(1.0 / 3.0), ""), "0.333333333333333");
    let formula = Cell {
        formula: Some("SUM(A1:A2)".into()),
        ..Cell::default()
    };
    assert_eq!(edit_text(Some(&formula), "", false), "=SUM(A1:A2)");
    for v in ["123", "TRUE", "'x", "=1", "2/14/2008", "plain", "#N/A"] {
        let typed = text(CellValue::Text(v.into()), "");
        assert_eq!(value(&typed).0, CellValue::Text(v.into()), "{v}");
    }
}
