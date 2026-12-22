//! Conditional formatting. The expected cells are those the real Excel
//! coloured for the same rules.

use ed_grid::{Bar, Book, Rect};
use ed_model::sheet::{CellRef, Look, Relation, Rule, RuleKind, Stop, TextTest};

const RED: u32 = 0xff0000;

fn at(row: u32, col: u32) -> CellRef {
    CellRef { row, col }
}

fn column() -> Book {
    let mut b = Book::new();
    let cells = [
        "1", "2", "3", "3", "5", "8", "x", "X x", "", "=TRUE()", "=1/0", "-4", "'5", "x",
    ];
    for (row, text) in cells.iter().enumerate() {
        b.enter(0, at(row as u32, 0), text).unwrap();
    }
    b
}

fn rule(kind: RuleKind) -> Rule {
    Rule {
        ranges: vec![Rect::spanning(at(0, 0), at(13, 0)).into()],
        kind,
        look: Look {
            fill_color: Some(RED),
            ..Look::default()
        },
        stop: false,
    }
}

fn fill(b: &Book, row: u32) -> Option<u32> {
    b.effect(0, at(row, 0)).and_then(|e| e.look.fill_color)
}

/// The rows that get the rule's colour, counted from 1 as in Excel.
fn colored(b: &Book) -> Vec<u32> {
    (1..=14).filter(|r| fill(b, r - 1) == Some(RED)).collect()
}

#[test]
fn conditions_color_the_cells_excel_colors() {
    let compare = |op, a: &str, b: Option<&str>| RuleKind::Compare {
        op,
        a: a.into(),
        b: b.map(Into::into),
    };
    let text = |op| RuleKind::Text {
        op,
        text: "x".into(),
    };
    let top = |count, percent, bottom| RuleKind::Top {
        count,
        percent,
        bottom,
    };
    let average = |below, or_equal| RuleKind::Average {
        below,
        or_equal,
        deviations: 0,
    };
    let cases: Vec<(RuleKind, &[u32])> = vec![
        (compare(Relation::Less, "5", None), &[1, 2, 3, 4, 9, 12]),
        (
            compare(Relation::Greater, "2", None),
            &[3, 4, 5, 6, 7, 8, 10, 13, 14],
        ),
        (compare(Relation::Equal, "5", None), &[5]),
        (
            compare(Relation::NotEqual, "3", None),
            &[1, 2, 5, 6, 7, 8, 9, 10, 12, 13, 14],
        ),
        (compare(Relation::Equal, "0", None), &[9]),
        (compare(Relation::Equal, "\"x\"", None), &[7, 14]),
        (compare(Relation::Between, "5", Some("2")), &[2, 3, 4, 5]),
        (
            compare(Relation::NotBetween, "2", Some("5")),
            &[1, 6, 7, 8, 9, 10, 12, 13, 14],
        ),
        (text(TextTest::Contains), &[7, 8, 14]),
        (
            text(TextTest::NotContains),
            &[1, 2, 3, 4, 5, 6, 9, 10, 11, 12, 13],
        ),
        (RuleKind::Blank(true), &[9]),
        (
            RuleKind::Blank(false),
            &[1, 2, 3, 4, 5, 6, 7, 8, 10, 11, 12, 13, 14],
        ),
        (RuleKind::Error(true), &[11]),
        (
            RuleKind::Error(false),
            &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 12, 13, 14],
        ),
        (RuleKind::Duplicate, &[3, 4, 5, 7, 13, 14]),
        (RuleKind::Unique, &[1, 2, 6, 8, 10, 11, 12]),
        (top(2, false, false), &[5, 6]),
        (top(2, false, true), &[1, 12]),
        (top(50, true, false), &[3, 4, 5, 6]),
        (average(false, false), &[3, 4, 5, 6]),
        (average(true, true), &[1, 2, 12]),
        (RuleKind::Formula("\"yes\"".into()), &[]),
        // Relative to the first cell of the range.
        (RuleKind::Formula("A2=3".into()), &[2, 3]),
    ];
    let mut b = column();
    for (kind, expected) in cases {
        b.set_rules(0, vec![rule(kind.clone())]).unwrap();
        assert_eq!(colored(&b), expected, "{kind:?}");
    }
}

#[test]
fn scales_mix_colors_as_excel_does() {
    let mut b = column();
    let two = RuleKind::Scale(vec![(Stop::Min, 0), (Stop::Max, 0xffffff)]);
    b.set_rules(0, vec![rule(two)]).unwrap();
    let fills =
        |b: &Book, rows: &[u32]| -> Vec<_> { rows.iter().map(|r| fill(b, r - 1)).collect() };
    let seen = [0x6a6a6a, 0x7f7f7f, 0x949494, 0xbfbfbf, 0xffffff, 0].map(Some);
    assert_eq!(fills(&b, &[1, 2, 3, 5, 6, 12]), seen);
    // Text, blank cells and errors have none.
    assert_eq!(fills(&b, &[7, 9, 11]), [None; 3]);
    let three = RuleKind::Scale(vec![
        (Stop::Min, 0xff0000),
        (Stop::Percentile("50".into()), 0x00ff00),
        (Stop::Max, 0x0000ff),
    ]);
    b.set_rules(0, vec![rule(three)]).unwrap();
    let seen = [0x49b600, 0x25da00, 0x00ff00, 0x0000ff, 0xff0000].map(Some);
    assert_eq!(fills(&b, &[1, 2, 3, 6, 12]), seen);
    // All alike get the colour of the largest.
    let mut b = Book::new();
    b.enter(0, at(0, 0), "7").unwrap();
    b.enter(0, at(1, 0), "7").unwrap();
    let two = RuleKind::Scale(vec![(Stop::Min, 0), (Stop::Max, 0xffffff)]);
    b.set_rules(0, vec![rule(two)]).unwrap();
    assert_eq!(fill(&b, 0), Some(0xffffff));
}

#[test]
fn bars_start_at_zero_and_icons_at_their_stops() {
    let mut b = Book::new();
    for (row, n) in ["-5", "0", "5", "15"].iter().enumerate() {
        b.enter(0, at(row as u32, 0), n).unwrap();
    }
    let bar = |min, max| RuleKind::Bar {
        min,
        max,
        color: 0x638ec6,
        show_value: false,
    };
    b.set_rules(0, vec![rule(bar(Stop::Auto, Stop::Auto))])
        .unwrap();
    let bars = |b: &Book| [0, 2, 3].map(|r| b.effect(0, at(r, 0)).unwrap().bar.unwrap());
    let part = |from, to, color| Bar {
        from,
        to,
        color,
        axis: Some(0.25),
    };
    let expected = [
        part(0.0, 0.25, 0xff0000),
        part(0.25, 0.5, 0x638ec6),
        part(0.25, 1.0, 0x638ec6),
    ];
    assert_eq!(bars(&b), expected);
    assert!(b.effect(0, at(0, 0)).unwrap().hide_value);

    let icons = RuleKind::Icons {
        set: "3Arrows".into(),
        stops: ["0", "33", "67"].map(|p| Stop::Percent(p.into())).into(),
        reverse: false,
        show_value: true,
    };
    b.set_rules(0, vec![rule(icons)]).unwrap();
    // A third of the way from -5 to 15 is 1.6, two thirds 8.4.
    let places = [0, 1, 2, 3].map(|r| b.effect(0, at(r, 0)).unwrap().icon.clone().unwrap().place);
    assert_eq!(places, [0, 0, 1, 2]);
}

#[test]
fn earlier_rules_win_and_can_stop_the_others() {
    let mut b = column();
    let over = |n: &str| RuleKind::Compare {
        op: Relation::Greater,
        a: n.into(),
        b: None,
    };
    let bold = Rule {
        look: Look {
            bold: Some(true),
            fill_color: Some(1),
            ..Look::default()
        },
        ..rule(over("1"))
    };
    let first = |stop| Rule {
        stop,
        ..rule(over("2"))
    };
    b.set_rules(0, vec![first(false), bold.clone()]).unwrap();
    let look = |b: &Book, row| b.effect(0, at(row, 0)).unwrap().look.clone();
    assert_eq!(
        (look(&b, 2).fill_color, look(&b, 2).bold),
        (Some(RED), Some(true))
    );
    assert_eq!(
        (look(&b, 1).fill_color, look(&b, 1).bold),
        (Some(1), Some(true))
    );
    b.set_rules(0, vec![first(true), bold]).unwrap();
    assert_eq!(look(&b, 2).bold, None);
}

#[test]
fn rules_follow_the_values_and_the_undo_history() {
    let mut b = column();
    let top = RuleKind::Top {
        count: 1,
        percent: false,
        bottom: false,
    };
    b.add_rule(0, rule(top)).unwrap();
    assert_eq!(colored(&b), [6]);
    b.enter(0, at(0, 0), "=B1").unwrap();
    b.enter(0, at(0, 1), "99").unwrap();
    assert_eq!(colored(&b), [1]);
    b.undo();
    assert_eq!(colored(&b), [6]);
    // A cell outside the range that a formula reads.
    b.set_rules(0, vec![rule(RuleKind::Formula("A1>$B$1".into()))])
        .unwrap();
    b.enter(0, at(0, 1), "4").unwrap();
    assert!(colored(&b).starts_with(&[5, 6]));
    b.undo();
    b.undo();
    assert_eq!(colored(&b), [6]);
}

#[test]
fn taking_rules_off_the_first_cells_keeps_formulas_in_step() {
    let mut b = column();
    let next_is_3 = RuleKind::Formula("A2=3".into());
    b.set_rules(0, vec![rule(next_is_3)]).unwrap();
    b.clear_rules(0, Rect::spanning(at(0, 0), at(1, 0)))
        .unwrap();
    assert_eq!(colored(&b), [3]);
    let left = &b.workbook().sheets[0].rules[0];
    assert_eq!(left.kind, RuleKind::Formula("A4=3".into()));
    b.clear_rules(0, Rect::whole_sheet()).unwrap();
    assert!(b.workbook().sheets[0].rules.is_empty());
}
