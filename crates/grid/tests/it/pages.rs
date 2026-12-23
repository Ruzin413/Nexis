//! Where pages end, against what Excel did with the same sheet and
//! "Microsoft Print to PDF" at 600 dots to an inch.

use ed_grid::{Book, EdgeKind, PageEdge, Rect, SheetPages};
use ed_model::sheet::{Fit, PageSetup, Paper, PrintTitles, SheetPart};
use ed_model::sheet_ops::{Axis, SheetOp};
use ed_text::TextShaper;

/// 26 columns and 200 rows of many sizes.
fn sizes() -> Book {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/pages.xlsx");
    let (mut wb, _) = ed_xlsx::open(&std::fs::read(path).unwrap()).unwrap();
    // Excel printed rows 0.8 % higher than their number of points, because
    // that screen had 120 dots to an inch.
    let mut heights = ed_model::sheet::Runs::default();
    for run in wb.sheets[0].row_heights.runs() {
        heights.push(run.first, run.last, run.value * 1.0083);
    }
    wb.sheets[0].row_heights = heights;
    Book::from_workbook(wb)
}

fn divided(book: &Book) -> SheetPages {
    book.pages(0, &TextShaper::bundled().unwrap())
}

/// Row and column numbers, from 1, that start a new page.
fn breaks(pages: &SheetPages) -> (Vec<u32>, Vec<u32>) {
    let starts = |spans: &[(u32, u32)]| spans.iter().skip(1).map(|s| s.0 + 1).collect();
    (starts(&pages.areas[0].rows), starts(&pages.areas[0].cols))
}

fn with(book: &mut Book, change: impl Fn(&mut PageSetup)) -> SheetPages {
    let mut page = book.sheet(0).unwrap().page.clone();
    change(&mut page);
    let part = SheetPart::PageSetup(Box::new(page));
    let op = SheetOp::SetPart { sheet: 0, part };
    book.apply("Page setup", &[op]).unwrap();
    divided(book)
}

#[test]
fn pages_end_where_they_do_in_excel() {
    let mut book = sizes();
    let pages = divided(&book);
    assert_eq!(breaks(&pages), (vec![51, 92, 129, 168], vec![10, 16, 22]));
    assert_eq!(pages.count(), 20);
    let pages = with(&mut book, |p| p.paper = Paper::LETTER);
    assert_eq!(breaks(&pages), (vec![48, 87, 123, 158], vec![10, 17, 24]));
    let pages = with(&mut book, |p| {
        p.paper = Paper::A4;
        p.scale = 80;
    });
    assert_eq!(pages.count(), 16);
    assert_eq!(with(&mut book, |p| p.scale = 50).count(), 6);
}

#[test]
fn headings_and_titles_take_their_room() {
    let mut book = sizes();
    let pages = with(&mut book, |p| {
        p.landscape = true;
        p.headings = true;
    });
    let rows = vec![33, 64, 88, 112, 136, 160, 192];
    assert_eq!(breaks(&pages), (rows, vec![11, 20]));
    with(&mut book, |p| {
        p.landscape = false;
        p.headings = false;
    });
    let titles = PrintTitles {
        rows: Some((0, 2)),
        cols: Some((0, 0)),
    };
    let names = book.workbook().with_print_titles(0, titles);
    book.apply("Titles", &[SheetOp::SetNames(names)]).unwrap();
    let pages = divided(&book);
    let rows = vec![51, 89, 124, 159];
    assert_eq!(breaks(&pages), (rows, vec![10, 16, 21, 25]));
    let page = pages.page(0).unwrap();
    assert_eq!((page.title_rows, page.title_cols), (None, None));
    let page = pages.page(6).unwrap();
    assert_eq!(
        (page.title_rows, page.title_cols),
        (Some((0, 2)), Some((0, 0)))
    );
    assert_eq!((page.cells.top, page.cells.left), (50, 9));
}

#[test]
fn a_sheet_shrinks_to_so_many_pages() {
    let mut book = sizes();
    let mut fit = |wide, tall| {
        let pages = with(&mut book, |p| {
            p.fit = Fit {
                on: true,
                wide,
                tall,
            }
        });
        ((pages.scale * 100.0).round(), pages.count())
    };
    assert_eq!(fit(1, 0), (27.0, 2));
    assert_eq!(fit(1, 1), (21.0, 1));
    assert_eq!(fit(3, 0), (70.0, 12));
    assert_eq!(fit(0, 2), (43.0, 4));
    assert_eq!(fit(2, 3), (54.0, 6));
}

fn book(cells: &[(&str, &str)]) -> Book {
    let mut b = Book::new();
    for (at, text) in cells {
        b.enter(0, self::at(at), text).unwrap();
    }
    with(&mut b, |p| p.paper = Paper::A4);
    b
}

fn at(name: &str) -> ed_model::sheet::CellRef {
    let split = name.find(|c: char| c.is_ascii_digit()).unwrap();
    let col = name[..split]
        .bytes()
        .fold(0, |n, b| n * 26 + u32::from(b - b'A') + 1);
    ed_model::sheet::CellRef {
        row: name[split..].parse::<u32>().unwrap() - 1,
        col: col - 1,
    }
}

fn area(book: &mut Book, ranges: &[&str]) -> SheetPages {
    let ranges: Vec<_> = ranges
        .iter()
        .map(|r| {
            let (a, b) = r.split_once(':').unwrap();
            Rect::spanning(at(a), at(b)).into()
        })
        .collect();
    let names = book.workbook().with_print_area(0, &ranges);
    book.apply("Print area", &[SheetOp::SetNames(names)])
        .unwrap();
    divided(book)
}

#[test]
fn what_shows_is_printed() {
    assert_eq!(divided(&Book::new()).count(), 0);
    // Pages without anything between others are printed too.
    assert_eq!(divided(&book(&[("A1", "1"), ("Z200", "1")])).count(), 12);
    // A text goes on over the empty columns after the last one.
    let long = "long text ".repeat(12);
    assert_eq!(divided(&book(&[("H1", &long)])).count(), 2);
    assert_eq!(divided(&book(&[("A1", &long), ("H1", "x")])).count(), 1);
    let mut b = book(&[("A1", "1")]);
    let far = Rect::cell(at("M70"));
    b.format_range(0, far, "Bold", |s| s.bold = true).unwrap();
    assert_eq!(divided(&b).count(), 1);
    b.format_range(0, far, "Fill", |s| s.fill_color = Some(0xff0000))
        .unwrap();
    assert_eq!(divided(&b).count(), 4);
}

#[test]
fn hidden_rows_and_breaks_by_hand() {
    let cells: Vec<String> = (1..=120).map(|r| format!("A{r}")).collect();
    let cells: Vec<_> = cells.iter().map(|c| (c.as_str(), "1")).collect();
    let mut b = book(&cells);
    let mut hidden = ed_model::sheet::Lines::default();
    hidden.set(9, 39, Some(()));
    let part = SheetPart::HiddenRows(hidden);
    b.apply("Hide", &[SheetOp::SetPart { sheet: 0, part }])
        .unwrap();
    let pages = with(&mut b, |p| p.row_breaks = [19].into());
    // The break is among the hidden rows, so the page starts after them.
    assert_eq!(breaks(&pages), (vec![41, 91], vec![]));
}

#[test]
fn areas_have_pages_of_their_own() {
    let cells: Vec<String> = (1..=40).map(|r| format!("J{r}")).collect();
    let cells: Vec<_> = cells.iter().map(|c| (c.as_str(), "1")).collect();
    let mut b = book(&cells);
    let pages = area(&mut b, &["A1:B5", "D1:E60", "G3:G4"]);
    assert_eq!(pages.count(), 4);
    assert_eq!(
        pages.page(2).unwrap().cells,
        Rect::spanning(at("D51"), at("E60"))
    );
    assert_eq!(pages.page_of(at("G4")), Some(3));
    assert_eq!(pages.page_of(at("C1")), None);
    // Titles that start above the area are repeated, also from its middle.
    let titles = PrintTitles {
        rows: Some((0, 2)),
        cols: None,
    };
    let names = b.workbook().with_print_titles(0, titles);
    b.apply("Titles", &[SheetOp::SetNames(names)]).unwrap();
    let pages = area(&mut b, &["A2:C120"]);
    assert_eq!(breaks(&pages).0, [51, 98]);
    assert_eq!(pages.page(0).unwrap().title_rows, Some((0, 0)));
    assert_eq!(breaks(&area(&mut b, &["A10:C120"])).0, [57, 104]);
    // Whole columns end with the last cell.
    assert_eq!(area(&mut b, &["A1:C1048576"]).count(), 1);
}

#[test]
fn pages_go_down_or_across_first() {
    let mut b = book(&[("A1", "1"), ("Z200", "1")]);
    let second = |p: SheetPages| p.page(1).unwrap().cells.top_left();
    assert_eq!(second(divided(&b)), at("A51"));
    assert_eq!(second(with(&mut b, |p| p.across = true)), at("J1"));
}

fn drag(book: &mut Book, kind: EdgeKind, axis: Axis, to: u32) -> SheetPages {
    let shaper = TextShaper::bundled().unwrap();
    let pages = divided(book);
    let edge = PageEdge {
        area: 0,
        axis,
        kind,
    };
    book.move_page_edge(0, &pages, edge, to, &shaper).unwrap();
    divided(book)
}

#[test]
fn page_ends_are_moved_with_the_mouse() {
    let mut book = sizes();
    let page = |b: &Book| b.sheet(0).unwrap().page.clone();
    // Up: the page ends earlier, and those after it start anew.
    let pages = drag(&mut book, EdgeKind::Break(50), Axis::Rows, 40);
    assert_eq!(breaks(&pages).0[0], 41);
    assert_eq!(page(&book).row_breaks, [40].into());
    assert_eq!(page(&book).scale, 100);
    // Down again, further than fits: everything gets smaller, just enough.
    let pages = drag(&mut book, EdgeKind::Break(40), Axis::Rows, 60);
    assert_eq!(breaks(&pages).0[0], 61);
    let small = page(&book).scale;
    assert!((60..100).contains(&small), "{small}");
    let larger = with(&mut book, |p| p.scale = small + 1);
    assert_ne!(breaks(&larger).0[0], 61);
    book.undo();
    // Over the next break: that one goes.
    book.undo();
    drag(&mut book, EdgeKind::Break(40), Axis::Rows, 45);
    book.set_page_setup(0, "", |p| p.row_breaks = [20, 30].into())
        .unwrap();
    drag(&mut book, EdgeKind::Break(30), Axis::Rows, 10);
    assert_eq!(page(&book).row_breaks, [10].into());
    // Out of the sheet: it goes too.
    drag(&mut book, EdgeKind::Break(10), Axis::Rows, 0);
    assert!(page(&book).row_breaks.is_empty());
    // The last side changes what is printed.
    let pages = drag(&mut book, EdgeKind::End(26), Axis::Cols, 5);
    assert_eq!(
        (pages.areas[0].range.left, pages.areas[0].range.right),
        (0, 4)
    );
    let area = book.workbook().print_area(0).unwrap();
    assert_eq!((area[0].right, area[0].bottom), (4, 199));
}

/// The copy that is printed is not calculated, but shows what arrays fill.
#[test]
fn what_an_array_fills_is_on_the_paper() {
    let mut book = Book::new();
    let at = |row, col| ed_model::sheet::CellRef { row, col };
    book.enter(0, at(0, 0), "=SEQUENCE(3,2)").unwrap();
    book.enter(0, at(4, 0), "last").unwrap();
    let paper = Book::as_it_is(book.workbook().clone());
    for (row, col, text) in [(0, 0, "1"), (0, 1, "2"), (2, 0, "5"), (2, 1, "6")] {
        let shown = paper.shown(0, at(row, col));
        assert_eq!(shown.text.as_deref(), Some(text), "row {row}, column {col}");
    }
    let shaper = TextShaper::bundled().unwrap();
    let glyphs = |book: &Book| {
        let pages = book.pages(0, &shaper);
        let page = book.draw_page(0, &pages, 0, &Default::default(), &shaper);
        let items = page.unwrap().list.items;
        let count = items.iter().map(|i| match i {
            ed_render::Item::Glyphs { glyphs, .. } => glyphs.len(),
            _ => 0,
        });
        count.sum::<usize>()
    };
    // Six figures and the word.
    assert_eq!((glyphs(&paper), glyphs(&book)), (10, 10));
}

#[test]
#[ignore = "measures"]
fn speed_of_pages_of_many_rows() {
    let mut wb = Book::new().workbook().clone();
    for row in 0..100_000 {
        for col in 0..5 {
            let value = ed_model::sheet::CellValue::Number(f64::from(row * col));
            let cell = ed_model::sheet::Cell {
                value,
                ..Default::default()
            };
            wb.sheets[0]
                .cells
                .insert(ed_model::sheet::CellRef { row, col }, cell);
        }
    }
    let book = Book::as_it_is(wb);
    let shaper = TextShaper::bundled().unwrap();
    let start = std::time::Instant::now();
    let pages = book.pages(0, &shaper);
    println!("{} pages in {:?}", pages.count(), start.elapsed());
    let start = std::time::Instant::now();
    for i in 0..20 {
        book.draw_page(0, &pages, i * 50, &Default::default(), &shaper);
    }
    println!("20 pages drawn in {:?}", start.elapsed());
}
