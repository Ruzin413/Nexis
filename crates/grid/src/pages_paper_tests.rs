use std::rc::Rc;

use ed_model::sheet::{CellRef, Fit, PrintTitles};
use ed_model::sheet_ops::Axis;
use ed_text::TextShaper;

use super::*;
use crate::nav::Rect;

fn at(row: u32, col: u32) -> CellRef {
    CellRef { row, col }
}

/// Numbers in a hundred rows and two columns, on Letter paper.
fn book() -> Book {
    let mut b = Book::new();
    for row in 0..100 {
        b.enter(0, at(row, 0), &row.to_string()).unwrap();
        b.enter(0, at(row, 1), "1").unwrap();
    }
    b.set_page_setup(0, "Paper", |p| {
        p.paper = ed_model::sheet::Paper::numbered(1);
    })
    .unwrap();
    b
}

fn with<T>(b: &Book, f: impl FnOnce(&mut Paper, &mut Sizes<'_>) -> T) -> T {
    let shaper = TextShaper::bundled().unwrap();
    let s = b.sheet(0).unwrap();
    let pages = Rc::new(b.pages(0, &shaper));
    let mut sizes = Sizes::new(b, s, &shaper);
    let mut paper = Paper::new((0, 0), &s.page, pages, &sizes);
    f(&mut paper, &mut sizes)
}

#[test]
fn a_page_has_the_rows_that_are_printed_on_it() {
    let b = book();
    with(&b, |p, s| {
        // 9.5 inches of rows, 121 dots high each: 47 of them.
        assert_eq!(p.page_of(s, Axis::Rows, 46), 0);
        assert_eq!(p.page_of(s, Axis::Rows, 47), 1);
        assert_eq!(p.span(Axis::Rows, 1), Some((47, 93)));
        // The pages of an axis are found when they are first asked for.
        assert_eq!(p.page_of(s, Axis::Cols, 1), 0);
        assert_eq!(p.printed(1, 0), Some(1));
        // The third one is as long as the others, and behind it the paper goes
        // on, but is not printed.
        assert_eq!(p.page_of(s, Axis::Rows, 140), 2);
        assert_eq!(p.printed(2, 0), Some(2));
        assert_eq!(p.page_of(s, Axis::Rows, 200), 4);
        assert_eq!(p.printed(4, 0), None);
        assert_eq!(p.printed(0, 1), None);
    });
}

#[test]
fn lines_start_at_the_margin_and_pages_follow_each_other() {
    let b = book();
    with(&b, |p, s| {
        assert_eq!(p.size(Axis::Rows), 1056.0);
        let (page, from, to) = p.place(s, Axis::Rows, 0);
        assert_eq!((page, from), (0, GAP + 72.0));
        assert!((to - from - 121.0 * 0.16).abs() < 1e-9);
        // The first row of the second page is below its margin.
        let (page, from, _) = p.place(s, Axis::Rows, 47);
        assert_eq!((page, from), (1, GAP + 1056.0 + GAP + 72.0));
        // Columns have the sides of the paper.
        let (_, from, _) = p.place(s, Axis::Cols, 0);
        assert!((from - GAP - 67.2).abs() < 1e-9);
    });
}

#[test]
fn the_sheet_goes_on_to_its_last_row() {
    let b = book();
    with(&b, |p, s| {
        let last = MAX_ROWS - 1;
        let page = p.page_of(s, Axis::Rows, last);
        assert_eq!(p.span(Axis::Rows, page).unwrap().1, last);
        let count = p.find_to(s, Axis::Rows, 0.0);
        assert_eq!(count, Some(page + 1));
        // Every row has one page, and none is left out.
        let mut next = 0;
        for i in 0..=page {
            let (a, z) = p.span(Axis::Rows, i).unwrap();
            assert_eq!(a, next);
            next = z + 1;
        }
        assert_eq!(next, MAX_ROWS);
        let page = p.page_of(s, Axis::Cols, MAX_COLS - 1);
        assert_eq!(p.span(Axis::Cols, page).unwrap().1, MAX_COLS - 1);
    });
}

#[test]
fn breaks_titles_and_scale_show_as_on_paper() {
    let mut b = book();
    b.insert_page_break(0, Rect::cell(at(10, 0))).unwrap();
    b.set_print_titles(
        0,
        PrintTitles {
            rows: Some((0, 1)),
            cols: None,
        },
    )
    .unwrap();
    b.set_page_setup(0, "Scale", |p| p.scale = 50).unwrap();
    with(&b, |p, s| {
        assert_eq!(p.page_of(s, Axis::Rows, 9), 0);
        assert_eq!(p.page_of(s, Axis::Rows, 10), 1);
        let lines = p.lines(s, Axis::Rows, 1);
        let titles: Vec<u32> = lines.titles.iter().map(|t| t.0).collect();
        assert_eq!(titles, [0, 1]);
        // Two half rows are above the first one.
        let half = 61.0 * 0.16;
        assert!((lines.lines[0].1 - 72.0 - 2.0 * half).abs() < 1e-9);
        assert!((lines.lines[0].2 - half).abs() < 1e-9);
    });
}

#[test]
fn hidden_rows_take_no_room() {
    let mut b = book();
    b.set_hidden(0, Axis::Rows, 5, 40, true).unwrap();
    with(&b, |p, s| {
        assert_eq!(p.span(Axis::Rows, 0), None);
        // 47 rows and 36 hidden ones.
        assert_eq!(p.page_of(s, Axis::Rows, 82), 0);
        assert_eq!(p.page_of(s, Axis::Rows, 83), 1);
        let lines = p.lines(s, Axis::Rows, 0);
        assert_eq!(lines.lines.len(), 47);
        assert_eq!(lines.lines[5].0, 41);
        assert_eq!(p.known(Axis::Rows, 10), None);
    });
}

#[test]
fn a_print_area_has_pages_of_its_own() {
    let mut b = book();
    let area = Rect {
        top: 3,
        left: 1,
        bottom: 60,
        right: 1,
    };
    b.set_print_area(0, &[area]).unwrap();
    b.set_page_setup(0, "Fit", |p| {
        p.fit = Fit {
            on: true,
            wide: 1,
            tall: 1,
        };
    })
    .unwrap();
    with(&b, |p, s| {
        assert_eq!(p.page_of(s, Axis::Rows, 2), 0);
        assert_eq!(p.page_of(s, Axis::Rows, 60), 1);
        assert_eq!(p.page_of(s, Axis::Rows, 61), 2);
        assert_eq!(p.page_of(s, Axis::Cols, 1), 1);
        assert_eq!(p.printed(0, 0), None);
        assert_eq!(p.printed(1, 1), Some(0));
    });
}
