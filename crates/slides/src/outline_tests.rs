use ed_model::slides::TextPos;
use ed_text::FakeShaper;

use super::*;

const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../pptx/tests/data/");

/// A slide for each title, with these points and their levels.
fn deck(slides: &[(&str, &[(u8, &str)])]) -> SlideEditor<FakeShaper> {
    let bytes = std::fs::read(format!("{DATA}powerpoint.pptx")).unwrap();
    let pres = ed_pptx::open(&bytes).unwrap().0;
    let mut e = SlideEditor::new(FakeShaper, pres);
    let layouts = e.layouts();
    let layout = layouts.iter().find(|l| l.1 == "Title and Content");
    let layout = layout.unwrap().0;
    while e.slide_count() > 0 {
        e.delete_slide().unwrap();
    }
    for (title, points) in slides {
        e.add_slide(layout).unwrap();
        let slide = e.current_slide().unwrap();
        let shapes = &e.presentation().slide(slide).unwrap().shapes;
        let [t, b] = [shapes[0].id, shapes[1].id].map(|id| TextLoc::shape(slide, id));
        let para = |(level, text): &(u8, &str)| {
            let mut p = SlidePara::new(text);
            p.format.level = Some(*level).filter(|l| *l > 0);
            p
        };
        let body = TextBody {
            paragraphs: points.iter().map(para).collect(),
            ..TextBody::default()
        };
        let set = |loc, body| SlideOp::SetText {
            loc,
            body: Some(Box::new(body)),
        };
        let mut ops = vec![set(t, TextBody::plain(title))];
        if !points.is_empty() {
            ops.push(set(b, body));
        }
        e.edit("Fill", None, ops, |_, v| v.clone()).unwrap();
    }
    e
}

/// The outline as text: titles, and points with a dash for each level.
fn shown(e: &SlideEditor<FakeShaper>) -> Vec<String> {
    let pres = e.presentation();
    let mut out = Vec::new();
    for id in pres.slide_ids() {
        for s in texts(pres, *id) {
            for p in &s.text().unwrap().paragraphs {
                let dashes = match is_title(s) {
                    true => 0,
                    false => usize::from(p.format.level.unwrap_or(0)) + 1,
                };
                if dashes == 0 || !p.text.is_empty() {
                    out.push("-".repeat(dashes) + &p.text.text);
                }
            }
        }
    }
    out
}

fn put(e: &mut SlideEditor<FakeShaper>, slide: usize, text: usize, para: usize, offset: usize) {
    let id = e.presentation().slide_ids()[slide];
    let shape = texts(e.presentation(), id)[text].id;
    e.edit_text_at(TextLoc::shape(id, shape).at(para, offset));
}

const TWO: &[(&str, &[(u8, &str)])] = &[
    ("One", &[(0, "a"), (1, "b"), (0, "ग")]),
    ("Two", &[(0, "c"), (1, "d")]),
];

#[test]
fn a_title_becomes_a_point_and_a_point_a_title() {
    let mut e = deck(TWO);
    put(&mut e, 1, 0, 0, 2);
    e.outline_deeper().unwrap();
    assert_eq!(shown(&e), ["One", "-a", "--b", "-ग", "-Two", "--c", "---d"]);
    // The caret is still in the same word.
    let at: TextPos = e.text_selection().unwrap().1;
    assert_eq!((at.para, at.offset), (3, 2));
    e.outline_higher().unwrap();
    let start = ["One", "-a", "--b", "-ग", "Two", "-c", "--d"];
    assert_eq!(shown(&e), start);
    assert!(e.undo() && e.undo());
    assert_eq!(shown(&e), start);
    put(&mut e, 0, 1, 0, 0);
    e.outline_higher().unwrap();
    assert_eq!(shown(&e), ["One", "a", "-b", "-ग", "Two", "-c", "--d"]);
}

#[test]
fn enter_in_a_title_starts_a_slide() {
    let mut e = deck(TWO);
    put(&mut e, 0, 0, 0, 2);
    e.outline_enter().unwrap();
    assert_eq!(e.current(), 1);
    assert_eq!(
        shown(&e),
        ["On", "-a", "--b", "-ग", "e", "Two", "-c", "--d"]
    );
    e.type_text("x").unwrap();
    assert_eq!(shown(&e)[4], "xe");
    e.outline_next().unwrap();
    e.type_text("point").unwrap();
    assert_eq!(shown(&e)[5], "-point");
    for _ in 0..3 {
        assert!(e.undo());
    }
    assert_eq!(shown(&e)[0], "One");
    // In a point it is a new line.
    put(&mut e, 1, 1, 0, 1);
    e.outline_enter().unwrap();
    assert_eq!(e.slide_count(), 2);
}

#[test]
fn a_slide_with_a_picture_does_not_become_text() {
    let mut e = deck(TWO);
    e.go_to(1);
    let slide = e.current_slide().unwrap();
    let id = e.deck.pres.new_shape_id();
    let shape = Shape::text_box(id, Transform::new(0, 0, 10, 10), "not in the outline");
    let op = SlideOp::InsertShape {
        slide,
        index: 0,
        shape: Box::new(shape),
    };
    e.edit("Insert", None, vec![op], |_, v| v.clone()).unwrap();
    put(&mut e, 1, 0, 0, 0);
    e.outline_deeper().unwrap();
    assert_eq!(e.slide_count(), 2);
}

#[test]
fn the_caret_goes_from_text_to_text() {
    let mut e = deck(TWO);
    let mut o = Outline::default();
    e.update_outline(&mut o, 300.0);
    put(&mut e, 0, 1, 2, 0);
    let at = e.text_selection().unwrap().1;
    let x = o.caret(at).unwrap().x;
    let down = o.step(at, OutlineStep::Down, x).unwrap();
    assert_eq!(e.presentation().slide_index(down.loc.slide), Some(1));
    assert_eq!(o.step(down, OutlineStep::Up, x), Some(at));
    let end = o.step(down, OutlineStep::Before, x).unwrap();
    assert_eq!((end.para, end.offset), (2, "ग".len()));
    assert_eq!(o.step(end, OutlineStep::After, x), Some(down.loc.at(0, 0)));
    // A press on what is drawn there leads to the same place.
    let r = o.caret(down).unwrap();
    let p = Point::new(r.x + 1.0, r.y + r.h / 2.0);
    assert_eq!(o.hit(p), Some(OutlineHit::Text(down)));
    assert_eq!(o.hit(Point::new(5.0, p.y)), Some(OutlineHit::Slide(1)));
}

#[test]
fn titles_only_hides_the_points() {
    let mut e = deck(TWO);
    let mut o = Outline::default();
    e.update_outline(&mut o, 300.0);
    let all = o.height();
    o.titles_only = true;
    e.update_outline(&mut o, 300.0);
    assert!(o.height() < all * 0.6);
    assert_eq!(o.seen(0.0, o.height()), 0..2);
}

/// Work per key press in the outline, on 200 slides.
#[test]
#[ignore = "measures"]
fn speed_of_a_key_in_the_outline() {
    let points: Vec<(u8, &str)> = (0..8).map(|_| (0, "Some words, केही शब्दहरू")).collect();
    let slides = vec![("A title of a slide", points.as_slice()); 200];
    let mut e = deck(&slides);
    let mut o = Outline::default();
    let start = std::time::Instant::now();
    e.update_outline(&mut o, 300.0);
    println!("the first time: {:?}", start.elapsed());
    put(&mut e, 100, 1, 3, 2);
    let start = std::time::Instant::now();
    for _ in 0..100 {
        e.type_text("x").unwrap();
        e.update_outline(&mut o, 300.0);
    }
    println!("one key: {:?}", start.elapsed() / 100);
}
