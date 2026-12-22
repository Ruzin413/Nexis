//! Random edits: incremental recalculation agrees with a full one, and
//! undoing every edit restores the workbook exactly, computed values too.
//! Parsers get random input and must not panic.

use ed_formula::DateTime;
use ed_grid::clip::{copy, parse_tsv};
use ed_grid::format::{format_number, general_number, show};
use ed_grid::nav::Rect;
use ed_grid::{Book, parse_entry};
use ed_model::sheet::{CellRef, CellValue, Sheet, Style, Workbook};
use ed_model::sheet_ops::Axis;
use proptest::prelude::*;

fn clock() -> DateTime {
    DateTime {
        year: 2026,
        month: 12,
        day: 16,
        hour: 12,
        minute: 0,
        second: 0,
    }
}

#[derive(Clone, Debug)]
enum Action {
    Enter(u32, u32, String),
    Clear(u32, u32, u32, u32),
    Insert(bool, u32, u32),
    Delete(bool, u32, u32),
    Bold(u32, u32, u32, u32),
    Paste(u32, u32, u32, u32, bool),
    Undo,
}

fn reference() -> impl Strategy<Value = String> {
    (0u32..4, 0u32..6).prop_map(|(c, r)| format!("{}{}", ed_formula::column_name(c), r + 1))
}

fn entry() -> impl Strategy<Value = String> {
    prop_oneof![
        (-50i32..50).prop_map(|n| n.to_string()),
        Just("".to_owned()),
        Just("text".to_owned()),
        Just("50%".to_owned()),
        Just("=TODAY()".to_owned()),
        (reference(), reference()).prop_map(|(a, b)| format!("={a}+{b}")),
        (reference(), reference()).prop_map(|(a, b)| format!("=SUM({a}:{b})")),
        reference().prop_map(|a| format!("={a}*2")),
        reference().prop_map(|a| format!("=Sheet2!{a}-1")),
        reference().prop_map(|a| format!("=1/{a}")),
    ]
}

fn action() -> impl Strategy<Value = Action> {
    let small = 0u32..6;
    prop_oneof![
        4 => (0u32..6, 0u32..4, entry()).prop_map(|(r, c, t)| Action::Enter(r, c, t)),
        1 => (small.clone(), 0u32..4, 0u32..3, 0u32..3)
            .prop_map(|(r, c, h, w)| Action::Clear(r, c, h, w)),
        1 => (any::<bool>(), small.clone(), 1u32..3).prop_map(|(a, at, n)| Action::Insert(a, at, n)),
        1 => (any::<bool>(), small.clone(), 1u32..3).prop_map(|(a, at, n)| Action::Delete(a, at, n)),
        1 => (small.clone(), 0u32..4, 0u32..2, 0u32..2)
            .prop_map(|(r, c, h, w)| Action::Bold(r, c, h, w)),
        1 => (small.clone(), 0u32..4, small.clone(), 0u32..4, any::<bool>())
            .prop_map(|(r, c, r2, c2, cut)| Action::Paste(r, c, r2, c2, cut)),
        1 => Just(Action::Undo),
    ]
}

fn p(row: u32, col: u32) -> CellRef {
    CellRef { row, col }
}

fn rect(r: u32, c: u32, h: u32, w: u32) -> Rect {
    Rect::spanning(p(r, c), p(r + h, c + w))
}

fn start() -> Book {
    let wb = Workbook {
        sheets: vec![
            Sheet {
                name: "Sheet1".into(),
                ..Sheet::default()
            },
            Sheet {
                name: "Sheet2".into(),
                ..Sheet::default()
            },
        ],
        styles: vec![Style::default()],
        date1904: false,
        ..Workbook::default()
    };
    let mut b = Book::with_clock(wb, clock);
    for (r, c, t) in [
        (0, 0, "1"),
        (1, 0, "2"),
        (2, 0, "=A1+A2"),
        (0, 1, "=SUM(A1:A3)"),
        (3, 3, "=B1*Sheet2!A1"),
    ] {
        b.enter(0, p(r, c), t).unwrap();
    }
    b.enter(1, p(0, 0), "7").unwrap();
    b.enter(1, p(1, 0), "=Sheet1!A3").unwrap();
    // A fresh history, so undoing every action stops at this state.
    Book::with_clock(b.workbook().clone(), clock)
}

fn run(b: &mut Book, a: &Action) {
    // Edits that the model refuses are fine; they must leave no trace.
    let _ = match a {
        Action::Enter(r, c, t) => b.enter(0, p(*r, *c), t).map(drop).map_err(drop),
        Action::Clear(r, c, h, w) => b.clear(0, rect(*r, *c, *h, *w)).map_err(drop),
        Action::Insert(rows, at, n) => {
            let axis = if *rows { Axis::Rows } else { Axis::Cols };
            b.insert(0, axis, *at, *n).map_err(drop)
        }
        Action::Delete(rows, at, n) => {
            let axis = if *rows { Axis::Rows } else { Axis::Cols };
            b.delete(0, axis, *at, *n).map_err(drop)
        }
        Action::Bold(r, c, h, w) => b
            .format_range(0, rect(*r, *c, *h, *w), "Bold", |s| s.bold = !s.bold)
            .map_err(drop),
        Action::Paste(r, c, r2, c2, cut) => {
            let clip = copy(b, 0, rect(*r, *c, 1, 1), *cut);
            b.paste_clip(0, &clip, Rect::cell(p(*r2, *c2)))
                .map(drop)
                .map_err(drop)
        }
        Action::Undo => {
            b.undo();
            Ok(())
        }
    };
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn undo_restores_and_recalc_agrees(actions in prop::collection::vec(action(), 1..14)) {
        let mut b = start();
        let original = b.workbook().clone();
        for a in &actions {
            run(&mut b, a);
            let full = Book::with_clock(b.workbook().clone(), clock);
            prop_assert_eq!(full.workbook(), b.workbook(), "after {:?}", a);
        }
        while b.undo() {}
        prop_assert_eq!(b.workbook(), &original);
        while b.redo() {}
        let full = Book::with_clock(b.workbook().clone(), clock);
        prop_assert_eq!(full.workbook(), b.workbook());
    }

    #[test]
    fn random_text_never_panics(s in "\\PC{0,40}", bytes in prop::collection::vec(any::<u8>(), 0..64)) {
        let lossy = String::from_utf8_lossy(&bytes).into_owned();
        for text in [&s, &lossy] {
            let _ = parse_entry(text, false);
            let _ = parse_tsv(text);
            for n in [0.0, -1.5, 39_492.25, 1e300, -1e-300, f64::MAX] {
                let _ = format_number(n, text, false);
                let _ = show(&CellValue::Text(text.clone()), text, true);
            }
        }
    }

    #[test]
    fn general_never_exceeds_its_width(n in any::<f64>(), width in 1usize..12) {
        if let Some(s) = general_number(n, width) {
            prop_assert!(s.chars().count() <= width, "{} in {}: {}", n, width, s);
        }
    }
}
