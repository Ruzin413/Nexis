use super::*;
use ed_pdf_read::{TextGlyph, TextRun};

const PAGE: (f64, f64) = (600.0, 800.0);

fn place() -> Placement {
    let file = b"%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n\
        2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n\
        3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 600 800]>>endobj\n\
        trailer<</Root 1 0 R>>\n";
    super::super::file::PdfFile::open(file.to_vec())
        .unwrap()
        .pages[0]
}

/// Text at a place from the top left, each letter half the size wide.
fn run(x: f64, y: f64, size: f64, text: &str) -> TextRun {
    let glyphs = text.char_indices().enumerate().map(|(i, (at, c))| {
        let start = [x + i as f64 * size / 2.0, PAGE.1 - y];
        TextGlyph {
            text: at..at + c.len_utf8(),
            start,
            end: [start[0] + size / 2.0, start[1]],
        }
    });
    TextRun {
        text: text.into(),
        glyphs: glyphs.collect(),
        font: "F".into(),
        size,
        invisible: false,
    }
}

fn words(runs: Vec<TextRun>) -> Words {
    let page = PageText {
        runs,
        truncated: false,
    };
    Words::new(&page, &place())
}

#[test]
fn text_is_read_from_top_to_bottom_whatever_was_drawn_first() {
    let w = words(vec![
        run(50.0, 700.0, 10.0, "footer"),
        run(50.0, 100.0, 10.0, "First line"),
        run(105.0, 100.0, 10.0, "goes on"),
        run(50.0, 114.0, 10.0, "second"),
    ]);
    assert_eq!(w.text, "First line goes on\nsecond\nfooter\n");
}

#[test]
fn columns_of_text_are_read_one_after_the_other() {
    let mut runs = vec![run(200.0, 40.0, 20.0, "A heading over both")];
    for (i, (a, b)) in [
        ("the left column has text", "the right column has some"),
        ("that goes on and on here", "other text that goes on too"),
        ("until its end comes here", "for a few lines, and then"),
        ("and ends.", "it ends as well, right here"),
    ]
    .iter()
    .enumerate()
    {
        let y = 100.0 + 12.0 * i as f64;
        runs.push(run(50.0, y, 10.0, a));
        runs.push(run(300.0, y, 10.0, b));
    }
    let text = words(runs).text;
    let order = [
        "heading",
        "left column",
        "that goes on and",
        "and ends.",
        "right column",
        "it ends",
    ];
    let at: Vec<usize> = order.iter().map(|part| text.find(part).unwrap()).collect();
    assert!(at.is_sorted(), "{text}");
}

#[test]
fn a_table_is_read_row_by_row() {
    let mut runs = Vec::new();
    for (i, (name, price)) in [
        ("Rice", "120"),
        ("Lentils", "95"),
        ("Oil", "310"),
        ("Salt", "20"),
    ]
    .iter()
    .enumerate()
    {
        let y = 100.0 + 14.0 * i as f64;
        runs.push(run(300.0, y, 10.0, price));
        runs.push(run(50.0, y, 10.0, name));
    }
    assert_eq!(
        words(runs).text,
        "Rice\t120\nLentils\t95\nOil\t310\nSalt\t20\n"
    );
}

#[test]
fn a_gap_without_a_space_glyph_is_a_space() {
    let w = words(vec![
        run(50.0, 100.0, 10.0, "two"),
        run(68.0, 100.0, 10.0, "words"),
    ]);
    assert_eq!(w.text, "two words\n");
    let w = words(vec![
        run(50.0, 100.0, 10.0, "wo"),
        run(60.0, 100.0, 10.0, "rd"),
    ]);
    assert_eq!(w.text, "word\n");
}

#[test]
fn points_lead_to_places_and_back_to_boxes() {
    let w = words(vec![
        run(50.0, 100.0, 10.0, "abcd"),
        run(50.0, 120.0, 10.0, "efgh"),
    ]);
    // The letters are 5 wide: c covers 60 to 65.
    assert_eq!(w.hit(Point::new(61.0, 98.0)), 2);
    assert_eq!(w.hit(Point::new(64.0, 98.0)), 3);
    assert_eq!(w.hit(Point::new(500.0, 98.0)), 4);
    assert_eq!(w.hit(Point::new(0.0, 119.0)), 5);
    let boxes = w.rects(2..7);
    assert_eq!(boxes.len(), 2);
    assert_eq!((boxes[0].x, boxes[0].w), (60.0, 10.0));
    assert_eq!((boxes[1].x, boxes[1].w), (50.0, 10.0));
    assert!(boxes[0].y < 100.0 && boxes[0].y + boxes[0].h > 100.0);
    assert!(w.over(Point::new(52.0, 98.0)) && !w.over(Point::new(200.0, 98.0)));
    assert_eq!(Words::default().hit(Point::new(1.0, 1.0)), 0);
    assert!(w.rects(4..5).is_empty());
}

#[test]
fn devanagari_is_selected_by_cluster() {
    // क्षेत्र: two clusters.
    let w = words(vec![run(50.0, 100.0, 10.0, "क्षेत्र")]);
    assert_eq!(w.marks.len(), 2);
    let first = "क्षे".len();
    assert_eq!(w.hit(Point::new(80.0, 98.0)), "क्षेत्र".len());
    assert_eq!(w.rects(0..1), w.rects(0..first));
    let w = words(vec![run(50.0, 100.0, 10.0, "यो नेपाली हो।")]);
    let at = w.text.find("पा").unwrap();
    assert_eq!(&w.text[w.word_at(at)], "नेपाली");
    assert_eq!(&w.text[w.line_at(at)], "यो नेपाली हो।");
}

#[test]
fn a_vowel_sign_drawn_first_moves_behind_its_consonants() {
    assert_eq!(words(vec![run(50.0, 100.0, 10.0, "िकताब")]).text, "किताब\n");
    assert_eq!(words(vec![run(50.0, 100.0, 10.0, "िस्थत")]).text, "स्थित\n");
    assert_eq!(words(vec![run(50.0, 100.0, 10.0, "किताब")]).text, "किताब\n");
}

#[test]
fn finding_goes_over_line_ends_case_and_forms() {
    let text = "The Quick\nbrown ﬁsh, क़लम and don\u{2019}t";
    let find = |needle: &str| -> Vec<&str> {
        let found = Folded::new(text).find(&Folded::new(needle));
        found.into_iter().map(|r| &text[r]).collect()
    };
    assert_eq!(find("quick BROWN"), ["Quick\nbrown"]);
    assert_eq!(find("fish"), ["ﬁsh"]);
    assert_eq!(find("क\u{93c}लम"), ["क़लम"]);
    assert_eq!(find("don't"), ["don\u{2019}t"]);
    assert!(find("  ").is_empty() && find("cat").is_empty());
    assert_eq!(Folded::new("aAa").find(&Folded::new("a")).len(), 3);
}

#[test]
fn strange_positions_do_no_harm() {
    let mut odd = run(50.0, 100.0, 10.0, "odd");
    odd.glyphs[1].start = [f64::NAN, f64::INFINITY];
    odd.size = 1e300;
    let mut down = run(50.0, 100.0, 10.0, "down");
    for (i, g) in down.glyphs.iter_mut().enumerate() {
        g.start = [300.0, 500.0 - 5.0 * i as f64];
        g.end = [300.0, 495.0 - 5.0 * i as f64];
    }
    let w = words(vec![odd, down, run(1e30, -1e30, 1e-9, "x")]);
    assert!(w.text.contains("down"));
    for at in 0..=w.text.len() + 3 {
        w.rects(0..at);
        w.word_at(at);
        w.slice(at, at + 2);
        w.line_at(at);
    }
}
