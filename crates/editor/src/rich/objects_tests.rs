//! Pictures and shapes on the page. The numbers are measured in Word, in
//! points; Calibri 11 is as wide as our Carlito.

use std::fmt::Write;

use ed_model::doc::*;
use ed_model::doc_ops::DocOp;
use ed_model::history::Document;
use ed_text::TextShaper;

use super::*;

const PT: f32 = 0.75;

/// A row of text on a page: its bottom, and where its pieces start and end.
#[derive(Clone, Debug)]
struct Row {
    bottom: f32,
    parts: Vec<(f32, f32)>,
}

/// What is printed on each page, and the objects on it as x, y, right and
/// bottom.
type Seen = (Vec<Row>, Vec<[f32; 4]>);

fn seen<S: Shaper>(e: &mut DocEditor<S>) -> Vec<Seen> {
    e.lay_out_all();
    let pages = e.page_list();
    let mut out: Vec<Seen> = Vec::new();
    for (n, p) in pages.iter().enumerate() {
        let mut rows: Vec<(f32, Vec<(f32, f32)>)> = Vec::new();
        for item in &e.print_page(p).items {
            let ed_render::Item::Glyphs { origin, glyphs, .. } = item else {
                continue;
            };
            let y = origin.y * PT;
            let at = match rows.iter().position(|r| (r.0 - y).abs() < 0.3) {
                Some(i) => i,
                None => {
                    rows.push((y, Vec::new()));
                    rows.len() - 1
                }
            };
            rows[at]
                .1
                .extend(glyphs.iter().map(|g| (origin.x + g.x) * PT).map(|x| (x, x)));
        }
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        let rows = rows.into_iter().map(|(y, mut xs)| {
            xs.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut parts: Vec<(f32, f32)> = Vec::new();
            for (x, _) in xs {
                match parts.last_mut() {
                    Some(p) if x - p.1 < 20.0 => p.1 = x,
                    _ => parts.push((x, x)),
                }
            }
            // Calibri reaches a quarter of its size below the line.
            Row {
                bottom: y + 2.75,
                parts,
            }
        });
        let boxes = e.core.floats_on(n);
        let top = e.core.page_top(n);
        let boxes = boxes.iter().map(|f| {
            let (x, y) = (f.x * PT, (f.y - top) as f32 * PT);
            [x, y, x + f.w * PT, y + f.h * PT]
        });
        out.push((rows.collect(), boxes.collect()));
    }
    out
}

/// Lays out every file of a folder and writes what is where, to compare it
/// with Word's PDF of the same file.
#[test]
#[ignore = "compares with files made for it"]
fn compare_with_word() {
    let dir = std::env::temp_dir().join("nexis-wrap");
    let mut out = String::new();
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|f| f.unwrap().path())
        .filter(|f| f.extension().is_some_and(|e| e == "docx"))
        .collect();
    files.sort();
    for f in files {
        let (doc, _) = ed_docx::open(&std::fs::read(&f).unwrap()).unwrap();
        let mut e = DocEditor::new(TextShaper::bundled().unwrap(), doc);
        e.set_viewport(1000.0);
        let _ = writeln!(out, "== {}", f.file_stem().unwrap().to_string_lossy());
        for (n, (rows, boxes)) in seen(&mut e).into_iter().enumerate() {
            for [a, b, c, d] in boxes {
                let _ = writeln!(out, "  obj p{} x {a:.1}..{c:.1} y {b:.1}..{d:.1}", n + 1);
            }
            for r in rows {
                let parts = r.parts.iter().map(|(a, b)| format!("{a:.1}..{b:.1}"));
                let parts = parts.collect::<Vec<_>>().join(" || ");
                let _ = writeln!(out, "  p{} y {:6.1} {parts}", n + 1, r.bottom);
            }
        }
    }
    std::fs::write(dir.join("ours.txt"), out).unwrap();
}

const T: &str = "The quick brown fox jumps over the lazy dog while seven wizards mix a potion of blue ink and silver dust near the old stone bridge. ";

const fn cm(v: f64) -> i64 {
    (v * 360_000.0) as i64
}

/// A form of this many centimetres, at a place from the column and the
/// paragraph.
fn form(w: f64, h: f64, x: f64, y: f64, wrap: Wrap) -> Shape {
    Shape {
        width: cm(w),
        height: cm(h),
        placement: Some(Placement {
            wrap,
            x: Place::At(cm(x)),
            y: Place::At(cm(y)),
            ..Placement::default()
        }),
        ..Shape::default()
    }
}

fn paper(paras: &[&str]) -> Doc {
    let mut doc = ed_docx::blank();
    let first = doc.body()[0];
    for t in paras {
        let p = Paragraph::new(t, ParaFormat::default());
        doc.append(Container::Body, Block::Paragraph(p)).unwrap();
    }
    let count = 1;
    doc.apply(&DocOp::DeleteBlocks { first, count }).unwrap();
    doc
}

fn put(doc: &mut Doc, para: usize, offset: usize, shape: Shape) {
    let at = Pos::new(doc.body()[para], offset);
    let (_, ops) = doc.insert_shape(at, shape, None).unwrap();
    ops.iter().for_each(|op| {
        doc.apply(op).unwrap();
    });
}

fn format(doc: &mut Doc, para: usize, props: Vec<ParaProp>) {
    let block = doc.body()[para];
    doc.apply(&DocOp::FormatParagraph { block, props }).unwrap();
}

fn real(doc: Doc) -> DocEditor<TextShaper> {
    let mut e = DocEditor::new(TextShaper::bundled().unwrap(), doc);
    e.set_viewport(1000.0);
    e
}

/// The bottom of a row, and where its pieces start and end.
type Want<'a> = (f32, &'a [(f32, f32)]);

#[track_caller]
fn check(doc: Doc, object: [f32; 4], want: &[Want]) {
    let pages = seen(&mut real(doc));
    let near = |a: f32, b: f32| (a - b).abs() < 0.75;
    let (rows, boxes) = &pages[0];
    let same = boxes[0].iter().zip(&object).all(|(a, b)| near(*a, *b));
    assert!(same, "{:?} is not {object:?}", boxes[0]);
    for (row, (bottom, parts)) in rows.iter().zip(want) {
        let same = near(row.bottom, *bottom)
            && row.parts.len() == parts.len()
            // The last glyph is the space after the text, or its last letter.
            && row.parts.iter().zip(*parts).all(|(a, b)| near(a.0, b.0) && (a.1 - b.1).abs() < 8.0);
        assert!(same, "{row:?} is not {bottom}: {parts:?}\n{rows:#?}");
    }
    assert!(rows.len() >= want.len());
}

#[test]
fn text_goes_around_both_sides() {
    let mut d = paper(&[&T.repeat(4)]);
    put(&mut d, 0, 0, form(4.0, 2.5, 6.0, 0.5, Wrap::Square));
    check(
        d,
        [242.1, 86.1, 355.4, 157.0],
        &[
            (85.2, &[(72.0, 516.2)]),
            (99.7, &[(72.0, 228.9), (364.5, 506.0)]),
            (114.3, &[(72.0, 226.3), (364.5, 510.9)]),
            (128.7, &[(72.0, 206.9), (364.5, 506.0)]),
            (143.2, &[(72.0, 226.3), (364.5, 510.9)]),
            (157.7, &[(72.0, 206.9), (364.5, 506.0)]),
            (172.2, &[(72.0, 493.4)]),
        ],
    );
}

#[test]
fn an_indent_does_not_add_to_an_object() {
    let l = T.repeat(4);
    let mut d = paper(&[&l, &l]);
    put(&mut d, 0, 0, form(4.0, 2.5, 0.0, 0.0, Wrap::Square));
    let props = vec![
        ParaProp::IndentLeft(Some(567)),
        ParaProp::IndentFirst(Some(284)),
    ];
    format(&mut d, 0, props);
    check(
        d,
        [72.0, 72.0, 185.3, 142.8],
        &[
            (85.2, &[(208.6, 518.2)]),
            (99.7, &[(194.4, 512.1)]),
            (114.3, &[(194.4, 509.9)]),
            (128.7, &[(194.4, 508.8)]),
            (143.2, &[(194.4, 519.1)]),
            (157.7, &[(100.3, 521.2)]),
            (172.2, &[(100.3, 427.7)]),
            (194.7, &[(72.0, 516.2)]),
        ],
    );
}

#[test]
fn text_goes_on_below() {
    let mut d = paper(&[&T.repeat(4)]);
    put(&mut d, 0, 0, form(4.0, 2.0, 5.0, 0.7, Wrap::TopAndBottom));
    check(
        d,
        [213.7, 91.8, 327.0, 148.4],
        &[
            (85.2, &[(72.0, 516.2)]),
            (161.7, &[(72.0, 521.7)]),
            (176.2, &[(72.0, 507.4)]),
        ],
    );
    // The space above a paragraph comes after an object at its top.
    let l = T.repeat(4);
    let mut d = paper(&[&l, &l]);
    put(&mut d, 1, 0, form(4.0, 1.5, 3.0, 0.0, Wrap::TopAndBottom));
    format(&mut d, 1, vec![ParaProp::SpaceBefore(Some(400))]);
    let pages = seen(&mut real(d));
    let bottoms: Vec<f32> = pages[0].0.iter().map(|r| r.bottom).collect();
    assert!((bottoms[5] - 157.7).abs() < 0.75, "{bottoms:?}");
    assert!((bottoms[6] - 234.6).abs() < 0.75, "{bottoms:?}");
}

#[test]
fn a_later_object_moves_the_text_above_it() {
    let l = T.repeat(4);
    let mut d = paper(&[&l, &l, &l]);
    let mut s = form(5.0, 4.0, 0.0, 0.0, Wrap::Square);
    s.placement = s.placement.map(|p| Placement {
        from_x: FromX::Margin,
        x: Place::End,
        from_y: FromY::Margin,
        y: Place::Start,
        ..p
    });
    put(&mut d, 2, 0, s);
    check(
        d,
        [381.6, 72.0, 523.3, 185.3],
        &[
            (85.2, &[(72.0, 363.1)]),
            (99.7, &[(72.0, 362.9)]),
            (114.3, &[(72.0, 363.1)]),
            (128.7, &[(72.0, 363.1)]),
            (143.2, &[(72.0, 363.1)]),
            (157.7, &[(72.0, 362.9)]),
            (172.2, &[(72.0, 363.1)]),
            (186.6, &[(72.0, 363.0)]),
            (209.2, &[(72.0, 516.2)]),
        ],
    );
}

/// The object stays where it was before the text above made room for it and
/// pushed its paragraph down.
#[test]
fn objects_that_reach_up_stay_while_their_text_moves() {
    let l = T.repeat(4);
    let mut d = paper(&[&l, &l, &l]);
    put(&mut d, 1, 0, form(6.0, 2.5, 5.0, -1.2, Wrap::Square));
    put(&mut d, 2, 0, form(3.0, 2.5, 1.0, -1.0, Wrap::Square));
    let both = [[213.7, 132.9, 383.8, 203.8], [100.3, 262.6, 185.3, 333.4]];
    let rows: &[Want] = &[
        (85.2, &[(72.0, 516.2)]),
        (99.7, &[(72.0, 521.7)]),
        (114.3, &[(72.0, 507.5)]),
        (128.7, &[(72.0, 512.4)]),
        (143.2, &[(72.0, 196.1), (392.8, 501.9)]),
        (157.7, &[(72.0, 197.8), (392.8, 514.0)]),
        (172.2, &[(72.0, 147.6)]),
        (194.7, &[(72.0, 192.7), (392.8, 495.9)]),
        (209.2, &[(72.0, 204.3), (392.8, 518.5)]),
        (223.6, &[(72.0, 516.5)]),
        (238.1, &[(72.0, 506.7)]),
        (252.6, &[(72.0, 499.9)]),
        (267.2, &[(194.3, 509.8)]),
        (281.6, &[(194.3, 415.5)]),
        (304.1, &[(72.0, 88.7), (194.3, 492.5)]),
        (318.6, &[(194.3, 504.3)]),
        (333.0, &[(194.3, 509.8)]),
        (347.6, &[(72.0, 521.6)]),
    ];
    check(d.clone(), both[0], rows);
    let near = |a: &[f32; 4], b: &[f32; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.75);
    let mut e = real(d);
    let first = seen(&mut e);
    assert!(near(&first[0].1[1], &both[1]), "{:?}", first[0].1);

    // The same after typing above and taking it back.
    let top = Pos::new(e.doc().body()[0], 0);
    e.select_range(top, top);
    e.type_text("Some more words that fill a line and one more word for the next. ");
    e.type_text("Some more words that fill a line and one more word for the next. ");
    seen(&mut e);
    while e.undo() {}
    assert_eq!(format!("{:?}", seen(&mut e)), format!("{first:?}"));

    // Dragged, it lies where it was let go.
    e.select_object(Pos::new(e.doc().body()[1], 0));
    e.display_list();
    let was = e.object_state().unwrap().frame;
    assert!(e.grab_object());
    e.drag_object(Drag::Move { dx: 8.0, dy: -12.0 });
    e.display_list();
    assert!(e.drop_object("Move"));
    e.display_list();
    let now = e.object_state().unwrap().frame;
    let by = (now.x - was.x, now.y - was.y);
    assert!(
        (by.0 - 8.0).abs() < 0.2 && (by.1 + 12.0).abs() < 0.2,
        "{by:?}"
    );
}

#[test]
fn text_follows_an_outline() {
    let mut d = paper(&[&T.repeat(4)]);
    let mut s = form(5.0, 4.0, 0.0, 0.0, Wrap::Tight);
    s.form = "rtTriangle".into();
    put(&mut d, 0, 0, s);
    check(
        d,
        [72.0, 72.0, 213.7, 185.3],
        &[
            (85.2, &[(97.8, 515.8)]),
            (99.7, &[(115.9, 508.3)]),
            (114.3, &[(134.1, 508.8)]),
            (128.7, &[(152.2, 515.8)]),
            (143.2, &[(170.3, 515.0)]),
            (157.7, &[(188.4, 508.9)]),
            (172.2, &[(206.6, 322.4)]),
        ],
    );
}

#[test]
fn justified_pieces_fill_their_room() {
    let mut d = paper(&[&T.repeat(4)]);
    put(&mut d, 0, 0, form(4.0, 2.5, 5.0, 1.0, Wrap::Square));
    format(&mut d, 0, vec![ParaProp::Align(Some(Align::Justify))]);
    check(
        d,
        [213.7, 100.3, 327.0, 171.1],
        &[
            (85.2, &[(72.0, 523.2)]),
            (99.7, &[(72.0, 523.2)]),
            (114.3, &[(72.0, 204.8), (336.1, 523.4)]),
            (128.7, &[(72.0, 204.7), (336.1, 523.4)]),
            (143.2, &[(72.0, 204.7), (336.1, 523.4)]),
            (157.7, &[(72.0, 204.7), (336.1, 523.5)]),
            (172.2, &[(72.0, 204.7), (336.1, 367.4)]),
        ],
    );
}

#[test]
fn an_object_goes_to_the_next_page_with_its_paragraph() {
    // Too low for the page, it is pushed up; Word measured both.
    let lines: Vec<String> = (0..23).map(|i| format!("Line {i}.")).collect();
    let l = T.repeat(4);
    let mut all: Vec<&str> = lines.iter().map(String::as_str).collect();
    all.push(&l);
    let mut d = paper(&all);
    put(&mut d, 23, 0, form(4.0, 5.0, 3.0, 3.0, Wrap::Square));
    let pages = seen(&mut real(d));
    let b = pages[0].1.first().copied().unwrap_or_default();
    assert!(
        (b[1] - 628.2).abs() < 0.75 && (b[3] - 769.9).abs() < 0.75,
        "{b:?}"
    );
}

#[test]
fn moving_a_picture_is_one_step_and_undo_brings_it_back() {
    let mut d = paper(&["one", "two"]);
    put(&mut d, 0, 1, form(4.0, 2.5, 6.0, 0.5, Wrap::Square));
    let before = d.clone();
    let mut e = real(d);
    e.display_list();
    let at = Pos::new(e.doc().body()[0], 1);
    e.select_object(at);
    e.display_list();
    let s = e.object_state().unwrap();
    assert_eq!(s.sort, ObjectSort::Shape);
    assert!(e.grab_object());
    // In steps, as the mouse moves.
    for i in 1..=4 {
        let d = i as f32 * 10.0;
        e.drag_object(Drag::Move { dx: d, dy: d });
        e.display_list();
    }
    assert_eq!(*e.doc(), before);
    assert!(e.drop_object("Move"));
    e.display_list();
    let to = e.object_state().unwrap();
    assert!((to.frame.x - s.frame.x - 40.0).abs() < 0.1, "{to:?} {s:?}");
    assert!((to.frame.y - s.frame.y - 40.0).abs() < 0.1, "{to:?} {s:?}");
    assert!(e.undo());
    assert!(!e.can_undo());
    assert_eq!(*e.doc(), before);
}

#[test]
fn objects_are_put_over_and_under_each_other() {
    let mut d = paper(&["one"]);
    for i in 0..3u32 {
        let mut s = form(4.0, 2.5, 1.0, 0.5, Wrap::Front);
        s.placement = s.placement.map(|p| Placement { order: i, ..p });
        s.description = i.to_string();
        put(&mut d, 0, 0, s);
    }
    let mut e = real(d);
    e.display_list();
    let stack = |e: &DocEditor<TextShaper>| {
        let p = e.doc().paragraph(e.doc().body()[0]).unwrap();
        let mut all: Vec<(u32, String)> = p
            .text
            .objects
            .iter()
            .filter_map(|o| match o {
                Inline::Shape(s) => Some((s.placement?.order, s.description.clone())),
                _ => None,
            })
            .collect();
        all.sort();
        all.into_iter().map(|a| a.1).collect::<String>()
    };
    assert_eq!(stack(&e), "012");
    // The first in the text was put in last.
    e.select_object(Pos::new(e.doc().body()[0], 0));
    assert!(e.order_object(Order::Backward));
    assert_eq!(stack(&e), "021");
    assert!(e.order_object(Order::ToBack));
    assert_eq!(stack(&e), "201");
    assert!(!e.order_object(Order::ToBack));
    assert!(e.order_object(Order::ToFront));
    assert_eq!(stack(&e), "012");
    assert!(e.undo() && e.undo() && e.undo());
    assert_eq!(stack(&e), "012");
    assert!(!e.can_undo());
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig::with_cases(24))]

    /// Whatever stands wherever: every letter is laid out once and in order,
    /// and laying out again changes nothing.
    #[test]
    fn no_text_is_lost_beside_objects(
        shapes in proptest::collection::vec(
            (0.0..18.0f64, 0.0..25.0f64, -3.0..16.0f64, -3.0..20.0f64, 0usize..6, 0usize..4),
            1..5,
        ),
    ) {
        const WRAPS: [Wrap; 6] = [
            Wrap::Square,
            Wrap::Tight,
            Wrap::Through,
            Wrap::TopAndBottom,
            Wrap::Front,
            Wrap::Behind,
        ];
        let l = T.repeat(3);
        let mut d = paper(&[&l, "नमस्ते संसार", "", &l]);
        for (w, h, x, y, wrap, para) in shapes {
            put(&mut d, para, 0, form(w, h, x, y, WRAPS[wrap]));
        }
        let mut e = DocEditor::new(ed_text::FakeShaper, d);
        e.set_viewport(1000.0);
        let first = seen(&mut e);
        for b in e.doc().body().to_vec() {
            let l = &e.core.layouts[&b];
            let len = e.doc().paragraph(b).unwrap().text.len();
            let mut at = 0;
            for line in &l.lines {
                proptest::prop_assert_eq!(line.start, at);
                at = line.end;
            }
            proptest::prop_assert_eq!(at, len);
        }
        let again = seen(&mut e);
        proptest::prop_assert_eq!(format!("{first:?}"), format!("{again:?}"));
    }
}
