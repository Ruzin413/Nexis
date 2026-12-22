//! Number formats against what Excel shows.

use ed_grid::format::{Align, format_number, general_number, show};
use ed_model::sheet::CellValue;

fn fmt(n: f64, code: &str) -> String {
    format_number(n, code, false)
        .text
        .unwrap_or_else(|| "####".into())
}

#[test]
fn general_matches_excel_in_a_wide_column() {
    let cases = [
        (1.0 / 3.0, "0.333333333"),
        (-1.0 / 3.0, "-0.33333333"),
        (2.0 / 3.0, "0.666666667"),
        (123_456_789_012.0, "1.23457E+11"),
        (12_345_678_901.0, "12345678901"),
        (0.1 + 0.2, "0.3"),
        (1e-10, "1E-10"),
        (0.000_000_123_4, "1.234E-07"),
        (0.000_000_1, "0.0000001"),
        (1_234_567.891_234, "1234567.891"),
        (0.000_123_456_789, "0.000123457"),
        (100.0, "100"),
        (-1234.5, "-1234.5"),
        (1e15, "1E+15"),
        (1e100, "1E+100"),
        (0.0, "0"),
        (std::f64::consts::PI, "3.141592654"),
    ];
    for (n, want) in cases {
        assert_eq!(general_number(n, 11).as_deref(), Some(want), "{n}");
    }
}

#[test]
fn general_shortens_to_fit_a_narrow_column() {
    assert_eq!(
        general_number(std::f64::consts::PI, 6).as_deref(),
        Some("3.1416")
    );
    assert_eq!(general_number(1.0 / 3.0, 5).as_deref(), Some("0.333"));
    assert_eq!(general_number(123_456_789.0, 6).as_deref(), Some("1E+08"));
    assert_eq!(general_number(123_456_789.0, 4), None);
}

#[test]
fn fixed_decimals_round_half_away_from_zero_like_excel() {
    assert_eq!(fmt(2.5, "0"), "3");
    assert_eq!(fmt(-2.5, "0"), "-3");
    assert_eq!(fmt(0.4, "0"), "0");
    // 2.675 is stored as 2.67499999..., Excel still shows 2.68.
    assert_eq!(fmt(2.675, "0.00"), "2.68");
    assert_eq!(fmt(1.0, "0.00"), "1.00");
    assert_eq!(fmt(0.5, "#.##"), ".5");
    assert_eq!(fmt(1234.5678, "0.0"), "1234.6");
}

#[test]
fn thousands_separators() {
    assert_eq!(fmt(1_234_567.0, "#,##0"), "1,234,567");
    assert_eq!(fmt(999.5, "#,##0"), "1,000");
    assert_eq!(fmt(0.0, "#,##0"), "0");
    assert_eq!(fmt(-1234.0, "#,##0"), "-1,234");
    assert_eq!(fmt(1234.5, "#,##0.00"), "1,234.50");
    assert_eq!(fmt(12.0, "#,##0.00"), "12.00");
    assert_eq!(fmt(1_234_567.0, "#,##0,"), "1,235");
    assert_eq!(fmt(5.0, "$#,##0.00"), "$5.00");
}

#[test]
fn percentages_and_scientific() {
    assert_eq!(fmt(0.125, "0%"), "13%");
    assert_eq!(fmt(0.125, "0.00%"), "12.50%");
    assert_eq!(fmt(1.0, "0%"), "100%");
    assert_eq!(fmt(12345.0, "0.00E+00"), "1.23E+04");
    assert_eq!(fmt(0.000_123, "0.00E+00"), "1.23E-04");
    assert_eq!(fmt(9.999, "0.00E+00"), "1.00E+01");
}

#[test]
fn dates_and_times() {
    assert_eq!(fmt(39_492.0, "m/d/yyyy"), "2/14/2008");
    assert_eq!(fmt(39_492.0, "yyyy-mm-dd"), "2008-02-14");
    assert_eq!(fmt(39_492.0, "d-mmm-yy"), "14-Feb-08");
    assert_eq!(fmt(39_492.0, "mmm-yy"), "Feb-08");
    assert_eq!(
        fmt(39_492.0, "dddd, mmmm d, yyyy"),
        "Thursday, February 14, 2008"
    );
    assert_eq!(fmt(0.5, "h:mm AM/PM"), "12:00 PM");
    assert_eq!(fmt(0.75, "h:mm:ss"), "18:00:00");
    assert_eq!(fmt(39_492.687_5, "m/d/yyyy h:mm"), "2/14/2008 16:30");
    assert_eq!(fmt(1.5, "[h]:mm"), "36:00");
    assert_eq!(fmt(0.000_5, "mm:ss.0"), "00:43.2");
    // The 1900 leap day Excel keeps for Lotus compatibility.
    assert_eq!(fmt(60.0, "m/d/yyyy"), "2/29/1900");
    assert_eq!(fmt(-1.0, "m/d/yyyy"), "####");
    assert_eq!(
        format_number(0.0, "m/d/yyyy", true).text.as_deref(),
        Some("1/1/1904")
    );
}

#[test]
fn sections_and_colours() {
    let f = format_number(-5.0, "#,##0;[Red](#,##0)", false);
    assert_eq!(f.text.as_deref(), Some("(5)"));
    assert_eq!(f.color, Some(0xff0000));
    assert_eq!(fmt(5.0, "#,##0;[Red](#,##0)"), "5");
    assert_eq!(fmt(0.0, "0;-0;\"zero\""), "zero");
    assert_eq!(fmt(-3.0, "0;-0;\"zero\""), "-3");
    assert_eq!(fmt(7.0, "0\" kg\""), "7 kg");
}

#[test]
fn alignment_follows_the_type() {
    let s = show(&CellValue::Number(1.0), "", false);
    assert_eq!((s.text.as_deref(), s.align), (Some("1"), Align::Right));
    let s = show(&CellValue::Text("नमस्ते".into()), "", false);
    assert_eq!((s.text.as_deref(), s.align), (Some("नमस्ते"), Align::Left));
    assert_eq!(show(&CellValue::Bool(true), "", false).align, Align::Center);
    let e = show(&CellValue::Error("#DIV/0!".into()), "", false);
    assert_eq!(
        (e.text.as_deref(), e.align),
        (Some("#DIV/0!"), Align::Center)
    );
    let t = show(&CellValue::Text("abc".into()), "0;-0;0;\"<\"@\">\"", false);
    assert_eq!(t.text.as_deref(), Some("<abc>"));
}
