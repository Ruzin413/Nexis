//! Sorting, filtering, finding, replacing and filling.

use ed_grid::{Book, BookError, Query, Rect, SortKey};
use ed_model::sheet::{CellRef, Compare, Condition, Criteria, DateGroup};

fn at(row: u32, col: u32) -> CellRef {
    CellRef { row, col }
}

fn rect(top: u32, left: u32, bottom: u32, right: u32) -> Rect {
    Rect {
        top,
        left,
        bottom,
        right,
    }
}

fn book(rows: &[&[&str]]) -> Book {
    let mut b = Book::new();
    for (r, row) in rows.iter().enumerate() {
        for (c, t) in row.iter().enumerate() {
            b.enter(0, at(r as u32, c as u32), t).unwrap();
        }
    }
    b
}

fn column(b: &Book, col: u32, rows: std::ops::Range<u32>) -> Vec<String> {
    rows.map(|r| b.edit_text(0, at(r, col))).collect()
}

fn shown(b: &Book, r: u32, c: u32) -> String {
    let s = b.shown(0, at(r, c));
    s.text
        .or(s.general.map(|n| n.to_string()))
        .unwrap_or_default()
}

fn key(col: u32, descending: bool) -> SortKey {
    SortKey { col, descending }
}

#[test]
fn sorting_orders_kinds_as_excel_does_with_blanks_last() {
    let mut b = book(&[
        &["b"],
        &["TRUE"],
        &["10"],
        &[""],
        &["#N/A"],
        &["9"],
        &["A"],
        &["क"],
    ]);
    let before = b.workbook().clone();
    b.sort(0, rect(0, 0, 7, 0), &[key(0, false)], false)
        .unwrap();
    assert_eq!(
        column(&b, 0, 0..8),
        ["9", "10", "A", "b", "क", "TRUE", "#N/A", ""]
    );
    b.undo();
    assert_eq!(*b.workbook(), before);
    b.sort(0, rect(0, 0, 7, 0), &[key(0, true)], false).unwrap();
    assert_eq!(
        column(&b, 0, 0..8),
        ["#N/A", "TRUE", "क", "b", "A", "10", "9", ""]
    );
}

#[test]
fn sorting_by_two_columns_moves_rows_with_their_formulas() {
    let mut b = book(&[
        &["Name", "Amount", "Tax", "Rate"],
        &["Sita", "30", "=B2*D2", "2"],
        &["Hari", "10", "=B3*E9", "3"],
        &["Sita", "20", "=B4*$B$2", "4"],
        &["Total", "=SUM(B2:B4)"],
    ]);
    b.enter(0, at(8, 4), "5").unwrap();
    let (table, header) = b.table_at(0, Rect::cell(at(2, 1)));
    assert_eq!((table, header), (rect(0, 0, 4, 3), true));
    b.sort(0, rect(0, 0, 3, 3), &[key(0, false), key(1, false)], true)
        .unwrap();
    assert_eq!(
        column(&b, 0, 0..5),
        ["Name", "Hari", "Sita", "Sita", "Total"]
    );
    assert_eq!(column(&b, 1, 1..5), ["10", "20", "30", "=SUM(B2:B4)"]);
    // Same row references follow; E9 and $B$2 stay on their cells.
    assert_eq!(column(&b, 2, 1..4), ["=B2*E9", "=B3*$B$2", "=B4*D4"]);
    assert_eq!(
        (shown(&b, 1, 2), shown(&b, 3, 2)),
        ("50".into(), "60".into())
    );
    b.undo();
    assert_eq!(column(&b, 2, 1..4), ["=B2*D2", "=B3*E9", "=B4*$B$2"]);
    assert_eq!(
        (shown(&b, 1, 2), shown(&b, 2, 2)),
        ("60".into(), "50".into())
    );
}

#[test]
fn sorting_leaves_hidden_rows_and_refuses_merged_ones() {
    let mut b = book(&[&["3"], &["9"], &["1"]]);
    b.set_hidden(0, ed_model::sheet_ops::Axis::Rows, 1, 1, true)
        .unwrap();
    b.sort(0, rect(0, 0, 2, 0), &[key(0, false)], false)
        .unwrap();
    assert_eq!(column(&b, 0, 0..3), ["1", "9", "3"]);
    b.merge(0, rect(0, 0, 0, 1), ed_grid::Merge::One).unwrap();
    let r = b.sort(0, rect(0, 0, 2, 0), &[key(0, true)], false);
    assert!(matches!(r, Err(BookError::Refused(_))));
}

fn names() -> Book {
    book(&[
        &["Name", "Amount", "=SUBTOTAL(109,B2:B6)"],
        &["Sita", "10"],
        &["hari", "20"],
        &["Hari Lal", "30"],
        &["", "40"],
        &["Sita", "50"],
    ])
}

fn visible(b: &Book) -> Vec<u32> {
    let s = b.sheet(0).unwrap();
    (1..6).filter(|r| !s.hidden_rows.contains(*r)).collect()
}

fn condition(op: Compare, value: &str) -> Condition {
    Condition {
        op,
        value: value.into(),
    }
}

#[test]
fn filters_by_values_text_and_numbers() {
    let mut b = names();
    b.set_filter(0, Some(rect(0, 0, 5, 1))).unwrap();
    let choices: Vec<(String, usize)> = b
        .filter_choices(0, 0)
        .into_iter()
        .map(|c| (c.shown, c.count))
        .collect();
    let expected = [("hari", 1), ("Hari Lal", 1), ("Sita", 2), ("", 1)];
    assert_eq!(choices, expected.map(|(s, n)| (s.to_owned(), n)));

    let values = Criteria::Values {
        shown: vec!["SITA".into()],
        blanks: true,
        dates: Vec::new(),
    };
    b.filter_column(0, 0, Some(values)).unwrap();
    assert_eq!(visible(&b), [1, 4, 5]);
    // SUBTOTAL follows, and a second column narrows it down.
    assert_eq!(shown(&b, 0, 2), "100");
    let from = |op, v: &str| Criteria::Custom {
        first: condition(op, v),
        second: None,
        both: false,
    };
    b.filter_column(0, 1, Some(from(Compare::GreaterOrEqual, "40")))
        .unwrap();
    assert_eq!(visible(&b), [4, 5]);
    b.undo();
    assert_eq!(visible(&b), [1, 4, 5]);
    assert_eq!(shown(&b, 0, 2), "100");

    b.clear_filter(0).unwrap();
    assert_eq!(visible(&b), [1, 2, 3, 4, 5]);
    b.filter_column(0, 0, Some(from(Compare::Equal, "*LA*")))
        .unwrap();
    assert_eq!(visible(&b), [3]);
    b.filter_column(0, 0, Some(from(Compare::NotEqual, "h?ri")))
        .unwrap();
    assert_eq!(visible(&b), [1, 3, 4, 5]);
    b.filter_column(0, 0, Some(from(Compare::NotEqual, "")))
        .unwrap();
    assert_eq!(visible(&b), [1, 2, 3, 5]);
    b.set_filter(0, None).unwrap();
    assert_eq!(visible(&b), [1, 2, 3, 4, 5]);
}

#[test]
fn a_cell_filters_its_table_by_its_value_in_one_step() {
    let mut b = names();
    let before = b.workbook().clone();
    b.filter_by_cell(0, at(1, 0)).unwrap();
    assert_eq!(visible(&b), [1, 5]);
    b.filter_by_cell(0, at(5, 1)).unwrap();
    assert_eq!(visible(&b), [5]);
    b.undo();
    b.undo();
    assert_eq!(*b.workbook(), before);
    let r = b.filter_by_cell(0, at(0, 0));
    assert!(matches!(r, Err(BookError::Refused(_))));
}

#[test]
fn deleting_filtered_rows_leaves_the_ones_not_shown() {
    let mut b = names();
    b.set_filter(0, Some(rect(0, 0, 5, 1))).unwrap();
    let values = Criteria::Values {
        shown: vec!["Sita".into()],
        blanks: false,
        dates: Vec::new(),
    };
    b.filter_column(0, 0, Some(values)).unwrap();
    b.delete_shown_rows(0, 1, 5).unwrap();
    b.clear_filter(0).unwrap();
    assert_eq!(column(&b, 1, 1..5), ["20", "30", "40", ""]);
}

#[test]
fn clear_format_and_copy_leave_filtered_out_rows_alone() {
    let mut b = names();
    b.enter(0, at(5, 2), "=B6*2").unwrap();
    b.filter_by_cell(0, at(1, 0)).unwrap();
    let r = rect(1, 0, 5, 2);
    let clip = ed_grid::clip::copy(&b, 0, r, false);
    assert_eq!(clip.text, "Sita\t10\t\r\nSita\t50\t100\r\n");
    let area = b.paste_clip(0, &clip, Rect::cell(at(9, 0))).unwrap();
    assert_eq!(area, rect(9, 0, 10, 2));
    assert_eq!(b.edit_text(0, at(10, 2)), "=B11*2");

    b.format_range(0, r, "Bold", |s| s.bold = true).unwrap();
    let bold = |b: &Book, row| b.cell_style(0, at(row, 1)).bold;
    assert_eq!(
        [1, 2, 3, 4, 5].map(|r| bold(&b, r)),
        [true, false, false, false, true]
    );
    let columns = rect(0, 1, 1_048_575, 1);
    b.format_range(0, columns, "Italic", |s| s.italic = true)
        .unwrap();
    assert!(!b.cell_style(0, at(3, 1)).italic && b.cell_style(0, at(5, 1)).italic);
    b.clear(0, r).unwrap();
    assert_eq!(column(&b, 1, 1..6), ["", "20", "30", "40", ""]);
}

#[test]
fn finds_onward_and_around_and_replaces_in_one_step() {
    let mut b = book(&[
        &["Cat", "=LEN(\"cat\")"],
        &["scatter", "50%"],
        &["काठमाडौं", "dog"],
    ]);
    let q = |text: &str| Query {
        text: text.into(),
        ..Query::default()
    };
    let cat = q("CAT");
    assert_eq!(b.find(0, &cat, at(0, 0), false), Some(at(0, 1)));
    assert_eq!(b.find(0, &cat, at(0, 1), false), Some(at(1, 0)));
    assert_eq!(b.find(0, &cat, at(1, 0), false), Some(at(0, 0)));
    assert_eq!(b.find(0, &cat, at(0, 0), true), Some(at(1, 0)));
    assert_eq!(b.find(0, &q("माडौ"), at(0, 0), false), Some(at(2, 0)));
    assert_eq!(b.find(0, &q("50%"), at(0, 0), false), Some(at(1, 1)));
    assert_eq!(b.find(0, &q("none"), at(0, 0), false), None);
    let whole = Query {
        whole_cell: true,
        ..cat.clone()
    };
    assert_eq!(b.count_matches(0, &whole, None), 1);
    let exact = Query {
        match_case: true,
        ..q("cat")
    };
    assert_eq!(b.count_matches(0, &exact, None), 2);

    let done = b.replace_all(0, &cat, "mouse", None).unwrap();
    assert_eq!((done.cells, done.refused), (3, 0));
    assert_eq!(column(&b, 0, 0..2), ["mouse", "smouseter"]);
    assert_eq!(b.edit_text(0, at(0, 1)), "=LEN(\"mouse\")");
    assert_eq!(shown(&b, 0, 1), "5");
    b.undo();
    assert_eq!(column(&b, 0, 0..2), ["Cat", "scatter"]);
    // A formula that would break is left alone.
    let done = b.replace_all(0, &q(")"), "", None).unwrap();
    assert_eq!((done.cells, done.refused), (0, 1));
}

/// Fills a column of `source` down to seven rows.
fn filled(source: &[&str], extend: bool) -> Vec<String> {
    let rows: Vec<Vec<&str>> = source.iter().map(|s| vec![*s]).collect();
    let rows: Vec<&[&str]> = rows.iter().map(Vec::as_slice).collect();
    let mut b = book(&rows);
    let n = source.len() as u32;
    b.fill(0, rect(0, 0, n - 1, 0), rect(0, 0, 6, 0), extend)
        .unwrap();
    column(&b, 0, n..7)
}

#[test]
fn the_fill_handle_continues_series_as_excel_does() {
    assert_eq!(filled(&["5"], true), ["5"; 6]);
    assert_eq!(filled(&["5"], false), ["6", "7", "8", "9", "10", "11"]);
    assert_eq!(filled(&["1", "3"], true), ["5", "7", "9", "11", "13"]);
    assert_eq!(filled(&["1", "3"], false), ["1", "3", "1", "3", "1"]);
    assert_eq!(filled(&["1", "2", "4"], true)[0], "5.33333333333333");
    assert_eq!(
        filled(&["Fri"], true),
        ["Sat", "Sun", "Mon", "Tue", "Wed", "Thu"]
    );
    assert_eq!(filled(&["january", "march"], true)[..2], ["may", "july"]);
    assert_eq!(filled(&["शुक्रबार"], true)[..2], ["शनिबार", "आइतबार"]);
    assert_eq!(filled(&["पुष"], true)[..2], ["माघ", "फाल्गुन"]);
    assert_eq!(
        filled(&["असार", "श्रावण"], true)[..3],
        ["भदौ", "असोज", "कार्तिक"]
    );
    assert_eq!(filled(&["चैत"], true)[..2], ["बैशाख", "जेठ"]);
    assert_eq!(filled(&["Asar"], true)[..2], ["Saun", "Bhadau"]);
    assert_eq!(filled(&["शनि"], true)[..2], ["आइत", "सोम"]);
    assert_eq!(filled(&["Item 9"], true)[..2], ["Item 10", "Item 11"]);
    assert_eq!(filled(&["A008", "A010"], true)[..2], ["A012", "A014"]);
    assert_eq!(filled(&["कक्षा ९"], true)[..2], ["कक्षा १०", "कक्षा ११"]);
    assert_eq!(filled(&["x"], true), ["x"; 6]);
    assert_eq!(
        filled(&["12/30/2026"], true)[..2],
        ["12/31/2026", "1/1/2027"]
    );
    assert_eq!(
        filled(&["1/15/2027", "2/15/2027"], true)[..2],
        ["3/15/2027", "4/15/2027"]
    );
}

#[test]
fn copying_down_does_not_continue_a_series() {
    let mut b = book(&[&["Item 1", "=C1"], &[], &["x"]]);
    b.copy_into(0, rect(0, 0, 0, 1), rect(0, 0, 2, 1)).unwrap();
    assert_eq!(column(&b, 0, 0..3), ["Item 1"; 3]);
    assert_eq!(column(&b, 1, 0..3), ["=C1", "=C2", "=C3"]);
}

/// What Excel itself filled from the same cells.
#[test]
fn the_fill_handle_counts_as_excel_was_seen_to() {
    let cases: [(&[&str], &str); 18] = [
        (&["1/31/2027", "2/28/2027"], "3/31/2027 4/30/2027 5/31/2027"),
        (&["1/30/2027", "2/28/2027"], "3/29/2027 4/27/2027 5/26/2027"),
        (&["1/31/2027", "3/31/2027"], "5/31/2027 7/31/2027 9/30/2027"),
        (&["2/28/2027", "3/28/2027"], "4/28/2027 5/28/2027 6/28/2027"),
        (&["1", "x"], "2 x 3 x 4"),
        (&["1", ""], "2  3  4"),
        (&["1", "2", "x"], "3 4 x 5"),
        (&["x", "1", "y", "5"], "x 2 y"),
        (&["1", "Mon"], "2 Tue 3 Wed 4"),
        (&["Q3"], "Q4 Q1 Q2 Q3 Q4 Q1"),
        (&["Qtr 3"], "Qtr 4 Qtr 1 Qtr 2"),
        (&["Q3", "Q1"], "Q3 Q1 Q3"),
        (&["Q5"], "Q6 Q7"),
        (&["Item 3", "Item 1"], "Item 1 Item 3 Item 5"),
        (&["10th"], "11th 12th 13th"),
        (&["21st"], "22nd 23rd 24th 25th"),
        (&["5 apples", "7 apples"], "9 apples 11 apples"),
        (&["Mon", ""], "Tue  Wed  Thu"),
    ];
    for (source, expected) in cases {
        let got = filled(source, true).join(" ");
        assert!(got.starts_with(expected), "{source:?} gave {got}");
    }
    let mut b = book(&[&["9:00"]]);
    b.fill(0, Rect::cell(at(0, 0)), rect(0, 0, 2, 0), true)
        .unwrap();
    assert_eq!([1, 2].map(|r| shown(&b, r, 0)), ["10:00", "11:00"]);
}

#[test]
fn filling_shifts_formulas_and_goes_up_and_left_too() {
    let mut b = book(&[&["1", "=A1*$A$1"], &["2"], &["3"]]);
    assert_eq!(b.fill_down_to(0, Rect::cell(at(0, 1))), rect(0, 1, 2, 1));
    b.fill(0, Rect::cell(at(0, 1)), rect(0, 1, 2, 1), true)
        .unwrap();
    assert_eq!(column(&b, 1, 0..3), ["=A1*$A$1", "=A2*$A$1", "=A3*$A$1"]);
    assert_eq!(shown(&b, 2, 1), "3");
    b.undo();
    assert_eq!(column(&b, 1, 1..3), ["", ""]);

    let mut b = book(&[&[], &[], &["", "", "10", "12"], &["", "", "Mon", "Tue"]]);
    b.fill(0, rect(2, 2, 3, 3), rect(2, 0, 3, 3), true).unwrap();
    assert_eq!(
        (b.edit_text(0, at(2, 0)), b.edit_text(0, at(2, 1))),
        ("6".into(), "8".into())
    );
    assert_eq!(
        (b.edit_text(0, at(3, 0)), b.edit_text(0, at(3, 1))),
        ("Sat".into(), "Sun".into())
    );
}

/// Bikram's ledger: names, amounts and days, with 22 December 2026 as today.
fn ledger() -> Book {
    let empty = Book::new().workbook().clone();
    let mut b = Book::with_clock(empty, || ed_formula::DateTime {
        year: 2026,
        month: 12,
        day: 22,
        hour: 9,
        minute: 0,
        second: 0,
    });
    let rows = [
        ["Name", "Amount", "Day"],
        ["Asha", "10", "12/22/2026"],
        ["Bina", "20", "12/1/2026"],
        ["Chet", "30", "11/30/2026 18:00"],
        ["Dev", "40", "11/30/2026"],
        ["Esha", "100", "1/5/2025"],
        ["Fani", "none", ""],
    ];
    for (r, row) in rows.iter().enumerate() {
        for (c, text) in row.iter().enumerate() {
            b.enter(0, at(r as u32, c as u32), text).unwrap();
        }
    }
    b.set_filter(0, Some(rect(0, 0, 6, 2))).unwrap();
    b
}

fn rows_shown(b: &Book) -> Vec<u32> {
    let hidden = &b.workbook().sheets[0].hidden_rows;
    (1..=6).filter(|r| !hidden.contains(*r)).collect()
}

#[test]
fn filters_know_the_largest_the_average_and_the_calendar() {
    let mut b = ledger();
    let top = |count, percent, bottom| Criteria::Top {
        count,
        percent,
        bottom,
    };
    let named = |name: &str| Criteria::Dynamic(name.into());
    let cases = [
        (1, top(2.0, false, false), vec![4, 5]),
        (1, top(1.0, false, true), vec![1]),
        // 40% of five numbers are two.
        (1, top(40.0, true, false), vec![4, 5]),
        // At least one.
        (1, top(1.0, true, false), vec![5]),
        (1, top(99.0, false, false), vec![1, 2, 3, 4, 5]),
        // The average is 40.
        (1, named("aboveAverage"), vec![5]),
        (1, named("belowAverage"), vec![1, 2, 3]),
        (2, named("today"), vec![1]),
        (2, named("thisMonth"), vec![1, 2]),
        (2, named("lastMonth"), vec![3, 4]),
        (2, named("lastYear"), vec![5]),
        (2, named("Q1"), vec![5]),
        (0, top(3.0, false, false), vec![]),
    ];
    for (column, criteria, expected) in cases {
        b.filter_column(0, column, Some(criteria.clone())).unwrap();
        assert_eq!(rows_shown(&b), expected, "{criteria:?}");
        let records = b.records(0).unwrap();
        assert_eq!((records.shown, records.all), (expected.len() as u32, 6));
        b.undo();
        assert_eq!(b.records(0), None);
    }
}

#[test]
fn days_are_chosen_whole_whatever_their_time() {
    let mut b = ledger();
    let days: Vec<_> = b
        .filter_choices(0, 2)
        .iter()
        .map(|c| (c.date.map(|d| (d.year, d.month, d.day)), c.count))
        .collect();
    let day = |y, m, d| Some((y, Some(m), Some(d)));
    let expected = [
        (day(2025, 1, 5), 1),
        (day(2026, 11, 30), 2),
        (day(2026, 12, 1), 1),
        (day(2026, 12, 22), 1),
        (None, 1),
    ];
    assert_eq!(days, expected);
    let group = |year, month, day| DateGroup { year, month, day };
    let keep = Criteria::Values {
        shown: Vec::new(),
        blanks: true,
        dates: vec![group(2025, None, None), group(2026, Some(11), Some(30))],
    };
    b.filter_column(0, 2, Some(keep)).unwrap();
    assert_eq!(rows_shown(&b), [3, 4, 5, 6]);
    b.filter_by_cell(0, at(3, 2)).unwrap();
    assert_eq!(rows_shown(&b), [3, 4]);
}
