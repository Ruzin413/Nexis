use ed_model::doc::{CharFormat, CharProp, Color};
use ed_model::history::Document;
use ed_model::slide_ops::SlideOp;
use ed_model::slides::*;
use ed_opc::Package;

use crate::look_tests::check_package;
use crate::tests::data_file;
use crate::{PptxFile, open};

fn by_name(p: &Presentation, name: &str) -> LayoutId {
    let l = p.layouts.iter().find(|(_, l)| l.name == name);
    *l.unwrap_or_else(|| panic!("no layout {name}")).0
}

fn run(p: &mut Presentation, ops: Vec<SlideOp>) {
    for op in ops {
        p.apply(&op).unwrap();
    }
}

fn reopen(file: &PptxFile, p: &Presentation) -> (Presentation, String) {
    let saved = file.save(p).unwrap();
    check_package(&saved);
    let package = Package::open(&saved).unwrap();
    let part = package.part("/ppt/slides/slide2.xml").unwrap();
    let text = String::from_utf8(part.to_vec()).unwrap();
    (open(&saved).unwrap().0, text)
}

/// Kind, number and text of the placeholders.
fn holders(s: &Slide) -> Vec<(String, u32, String)> {
    let one = |x: &Shape| {
        let p = x.placeholder.as_ref()?;
        let text = x.text().map(TextBody::to_plain).unwrap_or_default();
        Some((p.kind.name().to_string(), p.index, text))
    };
    s.shapes.iter().filter_map(one).collect()
}

#[test]
fn another_layout_survives_a_file() {
    let (mut p, file) = open(&data_file("powerpoint.pptx")).unwrap();
    let slide = p.slide_ids()[1];
    let before = holders(p.slide(slide).unwrap());
    assert_eq!(before[0].2, "Bullets");
    let to = by_name(&p, "Title Slide");
    let ops = p.layout_ops(slide, to).unwrap();
    run(&mut p, ops);
    let want = holders(p.slide(slide).unwrap());
    let kinds: Vec<&str> = want.iter().map(|h| h.0.as_str()).collect();
    assert_eq!(kinds, ["ctrTitle", "subTitle"]);
    assert_eq!(want[1].2, before[1].2);

    let (back, xml) = reopen(&file, &p);
    let s = back.slide(back.slide_ids()[1]).unwrap();
    assert_eq!(back.layouts[&s.layout].name, "Title Slide");
    assert_eq!(holders(s), want);
    assert!(xml.contains(r#"<p:ph type="ctrTitle"/>"#), "{xml}");
    assert!(xml.contains(r#"<p:ph type="subTitle" idx="1"/>"#), "{xml}");
}

#[test]
fn a_reset_slide_has_no_places_and_no_formatting_of_its_own() {
    let (mut p, file) = open(&data_file("powerpoint.pptx")).unwrap();
    let slide = p.slide_ids()[1];
    let body = p.slide(slide).unwrap().shapes[1].id;
    run(
        &mut p,
        vec![
            SlideOp::SetTransform {
                slide,
                shape: body,
                transform: Some(Transform::new(1000, 1000, 500_000, 500_000)),
            },
            SlideOp::SetFill {
                slide,
                shape: body,
                fill: Some(Fill::None),
            },
        ],
    );
    let (moved, xml) = reopen(&file, &p);
    assert!(xml.contains("<a:off x=\"1000\" y=\"1000\"/>"), "{xml}");
    drop(moved);
    let ops = p.reset_ops(slide).unwrap();
    run(&mut p, ops);
    let (back, xml) = reopen(&file, &p);
    let s = back.slide(back.slide_ids()[1]).unwrap();
    assert!(!xml.contains("<a:off x=\"1000\""), "{xml}");
    assert!(!xml.contains("b=\"1\""), "{xml}");
    assert_eq!((s.shapes[1].transform, &s.shapes[1].fill), (None, &None));
    assert_eq!(
        s.shapes[1].text().unwrap().to_plain(),
        "first point\nsecond क्ष\nthird"
    );
}

#[test]
fn sections_survive_a_file() {
    // Its four slides are in two sections, "Intro" and "Details".
    let (mut p, file) = open(&data_file("powerpoint.pptx")).unwrap();
    let op = p.add_section(3, "भाग & part").unwrap();
    run(&mut p, vec![op]);
    let ops = p.move_section(2, 0).unwrap();
    run(&mut p, ops);
    let (back, _) = reopen(&file, &p);
    let lens = |p: &Presentation| -> Vec<(String, String, usize)> {
        let all = p.sections().into_iter();
        all.map(|(s, r)| (s.name.clone(), s.id.clone(), r.len()))
            .collect()
    };
    assert_eq!(lens(&back), lens(&p));
    let names: Vec<(String, usize)> = lens(&back).into_iter().map(|s| (s.0, s.2)).collect();
    let want = [("भाग & part", 1), ("Intro", 2), ("Details", 1)];
    assert_eq!(names, want.map(|(name, len)| (name.to_owned(), len)));
}

#[test]
fn changed_masters_and_layouts_survive_a_file() {
    let (mut p, file) = open(&data_file("powerpoint.pptx")).unwrap();
    let master = *p.masters.keys().next().unwrap();
    let content = by_name(&p, "Title and Content");
    let unused = by_name(&p, "Comparison");
    assert!(!p.layout_used(unused));
    let mut deck = p.master_deck();
    let title = |deck: &Presentation, id: u64| {
        let slide = deck.slide(SlideId(id)).unwrap();
        let of = |s: &&Shape| {
            let p = s.placeholder.as_ref();
            p.is_some_and(|p| p.kind == PlaceholderKind::Title)
        };
        TextLoc::shape(SlideId(id), slide.shapes.iter().find(of).unwrap().id)
    };
    let red = Color::Rgb(0xC00000);
    let mut ops = Vec::new();
    for (id, prop) in [
        (master.0, CharProp::Color(Some(red.clone()))),
        (content.0, CharProp::Size(Some(100))),
    ] {
        let loc = title(&deck, id);
        let len = deck.paragraph(loc, 0).unwrap().text.text.len();
        ops.push(SlideOp::FormatText {
            at: loc.at(0, 0),
            len,
            props: vec![prop],
        });
    }
    ops.push(SlideOp::SetBackground {
        slide: SlideId(content.0),
        background: Background::Solid(Color::Rgb(0xFFF2CC)),
    });
    ops.push(deck.duplicate_slide(SlideId(content.0)).unwrap());
    ops.push(SlideOp::DeleteSlide {
        id: SlideId(unused.0),
    });
    run(&mut deck, ops);
    let op = p.take_master_deck(&deck).unwrap();
    p.apply(&op).unwrap();
    // One slide takes the copy.
    let slide = p.slide_ids()[1];
    let copy = by_name(&p, "1_Title and Content");
    let ops = p.layout_ops(slide, copy).unwrap();
    run(&mut p, ops);

    let saved = file.save(&p).unwrap();
    check_package(&saved);
    let (back, _) = open(&saved).unwrap();
    let names = |p: &Presentation| {
        let m = p.masters.values().next().unwrap();
        let name = |l: &LayoutId| p.layouts[l].name.clone();
        m.layouts.iter().map(name).collect::<Vec<_>>()
    };
    assert_eq!(names(&back), names(&p));
    assert!(!names(&back).contains(&"Comparison".to_string()));
    let s = back.slide(back.slide_ids()[1]).unwrap();
    assert_eq!(back.layouts[&s.layout].name, "1_Title and Content");
    let shown = |p: &Presentation| {
        let slide = p.slide_ids()[1];
        let s = p.slide(slide).unwrap();
        let loc = TextLoc::shape(slide, s.shapes[0].id);
        let f = p.resolve_char(loc, 0, &CharFormat::default());
        (f.color, f.size, p.background(slide))
    };
    let want = Background::Solid(Color::Rgb(0xFFF2CC));
    assert_eq!(shown(&back), (Some(red), Some(100), want));
    assert_eq!(shown(&back), shown(&p));
    let styles = |p: &Presentation| {
        let m = p.masters.values().next().unwrap().clone();
        let bare = |l: &LevelStyle| (l.chars.color.clone(), l.chars.size, l.para.margin_left);
        let of = |s: &ListStyle| s.levels.iter().flatten().map(bare).collect::<Vec<_>>();
        (of(&m.title_style), of(&m.body_style), of(&m.other_style))
    };
    assert_eq!(styles(&back), styles(&p));
}

#[test]
fn another_size_and_a_changed_layout_are_saved_together() {
    let (mut p, file) = open(&data_file("powerpoint.pptx")).unwrap();
    let to = SlideSize::STANDARD;
    let op = p.resize_op(to, false).unwrap();
    p.apply(&op).unwrap();
    let content = by_name(&p, "Title and Content");
    let mut deck = p.master_deck();
    let page = SlideId(content.0);
    let paper = SlideOp::SetBackground {
        slide: page,
        background: Background::Solid(Color::Rgb(0xFFF2CC)),
    };
    run(&mut deck, vec![paper]);
    let op = p.take_master_deck(&deck).unwrap();
    p.apply(&op).unwrap();

    let saved = file.save(&p).unwrap();
    check_package(&saved);
    let (back, _) = open(&saved).unwrap();
    assert_eq!(back.size, to);
    let places = |p: &Presentation, id: LayoutId| {
        let place = |s: &Shape| s.transform.map(|t| (t.x, t.y, t.width, t.height));
        p.layouts[&id].shapes.iter().map(place).collect::<Vec<_>>()
    };
    for name in ["Title and Content", "Two Content"] {
        let (was, is) = (by_name(&p, name), by_name(&back, name));
        assert_eq!(places(&back, is), places(&p, was), "{name}");
    }
    let is = by_name(&back, "Title and Content");
    let paper = Background::Solid(Color::Rgb(0xFFF2CC));
    assert_eq!(back.layouts[&is].background, paper);
}
