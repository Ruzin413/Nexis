use super::*;
use ed_text::FakeShaper;

fn editor() -> SlideEditor<FakeShaper> {
    SlideEditor::new(FakeShaper, ed_pptx::blank().unwrap().0)
}

const LISTS: [&str; 4] = [
    "Plan\nBuild\nTest\nRelease",
    "Director\n\tSales and marketing\n\t\tNorth\n\t\tSouth\n\tFinance\nOffice\n\tLetters\nArchive",
    "One\nTwo\nThree\nFour\nFive\nSix\nSeven\nEight\nNine",
    "नेपाली भाषा\n\tक्षेत्र\nअर्को",
];

#[test]
fn the_list_is_read_back_from_the_shapes_of_every_diagram() {
    let mut e = editor();
    let id = e.insert_diagram(Diagram::Process).unwrap();
    for kind in Diagram::all() {
        for text in LISTS {
            for many_colors in [false, true] {
                let list = DiagramList {
                    kind,
                    entries: DiagramList::entries_of(text),
                    many_colors,
                };
                e.set_diagram(id, &list, false).unwrap();
                let (same, mut back) = e.diagram().unwrap();
                assert_eq!(same, id);
                // It has two sides; what is more goes to them in turn.
                let tops = list.entries.iter().filter(|e| e.level == 0).count();
                if kind == Diagram::Balance && tops > 2 {
                    let texts = |l: &DiagramList| {
                        let mut all: Vec<_> = l.entries.iter().map(|e| e.text.clone()).collect();
                        all.sort();
                        all
                    };
                    assert_eq!(texts(&back), texts(&list));
                    back = list.clone();
                }
                assert_eq!(back.to_text(), text, "{}", kind.name());
                assert_eq!(back, list);
            }
        }
    }
}

#[test]
fn a_diagram_survives_a_file_and_is_still_one_there() {
    let (pres, file) = ed_pptx::blank().unwrap();
    let mut e = SlideEditor::new(FakeShaper, pres);
    e.insert_diagram(Diagram::Overlap).unwrap();
    let (id, mut list) = e.diagram().unwrap();
    list.entries = DiagramList::entries_of("One\nTwo & three\nचार");
    e.set_diagram(id, &list, false).unwrap();
    let saved = file.save(e.presentation()).unwrap();
    let (back, _) = ed_pptx::open(&saved).unwrap();
    let mut e = SlideEditor::new(FakeShaper, back);
    let slide = e.current_slide().unwrap();
    let last = e.presentation().slide(slide).unwrap().shapes.last();
    let id = last.unwrap().id;
    e.select_shapes(vec![id]);
    assert_eq!(e.diagram(), Some((id, list)));
    // The circles are still see-through.
    let group = e.presentation().shape(slide, id).unwrap().group.clone();
    let clear = |s: &&Shape| {
        s.fill_detail
            .as_ref()
            .and_then(|d| d.one_color().map(|c| c.1))
    };
    let found: Vec<u32> = group
        .unwrap()
        .shapes
        .iter()
        .filter_map(|s| clear(&s))
        .collect();
    assert_eq!(found, [50_000; 3]);
}

#[test]
fn typing_is_one_step_and_a_colour_given_by_hand_stays() {
    let mut e = editor();
    e.insert_diagram(Diagram::Process).unwrap();
    let (id, mut list) = e.diagram().unwrap();
    let slide = e.current_slide().unwrap();
    let item = |e: &SlideEditor<FakeShaper>, name: &str| {
        let g = e.presentation().shape(slide, id).unwrap().group.clone();
        let mut found = g.unwrap().shapes.into_iter();
        found.find(|s| s.name == name).unwrap()
    };
    let second = item(&e, "Item 2").id;
    e.select_shapes(vec![second]);
    e.set_fill(Some(0xFF0000)).unwrap();
    for text in ["A\nB", "A\nB\nC", "A\nB\nC\nD"] {
        list.entries = DiagramList::entries_of(text);
        e.set_diagram(id, &list, true).unwrap();
    }
    let red = Some(Fill::Solid(Color::Rgb(0xFF0000)));
    assert_eq!(item(&e, "Item 2").fill, red);
    assert_eq!(item(&e, "Item 2").id, second);
    assert_ne!(item(&e, "Item 1").fill, red);
    list.kind = Diagram::Tree;
    e.set_diagram(id, &list, false).unwrap();
    assert_eq!(item(&e, "Item 2").fill, red);
    e.undo();
    assert_eq!(e.diagram().unwrap().1.kind, Diagram::Process);
    e.undo();
    let text = e.diagram().unwrap().1.to_text();
    assert_eq!(text, "First point\nSecond point\nThird point");
    assert_eq!(item(&e, "Item 2").fill, red);
}

#[test]
fn the_text_of_a_shape_becomes_a_diagram_in_its_place() {
    let mut e = editor();
    let rect = Rect::new(100.0, 100.0, 400.0, 200.0);
    let id = e.insert_shape(crate::NewShape::TextBox, rect).unwrap();
    let slide = e.current_slide().unwrap();
    let body = TextBody::plain("One\nTwo\n\nThree");
    let op = SlideOp::SetText {
        loc: ed_model::slides::TextLoc::shape(slide, id),
        body: Some(Box::new(body)),
    };
    e.edit("text", None, vec![op], |_, v| v.clone()).unwrap();
    let count = e.presentation().slide(slide).unwrap().shapes.len();
    e.select_shapes(vec![id]);
    let made = e.text_to_diagram(Diagram::Pyramid).unwrap();
    assert_eq!(e.diagram().unwrap().1.to_text(), "One\nTwo\nThree");
    let s = e.presentation().slide(slide).unwrap();
    assert_eq!(s.shapes.len(), count);
    let t = s.shape(made).unwrap().transform.unwrap();
    assert_eq!((t.x, t.width), (952_500, 3_810_000));
    e.undo();
    assert!(e.presentation().shape(slide, id).is_some());
}

/// WCAG's formula: black on white is 21 : 1, and white on the yellow of the
/// Office theme, FFC000, is 1.6 : 1.
#[test]
fn text_on_a_bright_colour_is_dark() {
    assert!((contrast(0, 0xFFFFFF) - 21.0).abs() < 0.01);
    assert!((contrast(0xFFFFFF, 0xFFC000) - 1.63).abs() < 0.02);
    let mut e = editor();
    let id = e.insert_diagram(Diagram::Blocks).unwrap();
    let list = DiagramList {
        kind: Diagram::Blocks,
        entries: DiagramList::entries_of("1\n2\n3\n4"),
        many_colors: true,
    };
    e.set_diagram(id, &list, false).unwrap();
    let slide = e.current_slide().unwrap();
    let group = e.presentation().shape(slide, id).unwrap().group.clone();
    for s in group.unwrap().shapes.iter().filter(|s| s.text().is_some()) {
        let Some(Fill::Solid(fill)) = &s.fill else {
            panic!("no fill")
        };
        let text = s.text().unwrap().paragraphs[0].end.color.clone().unwrap();
        let rgb = |c: &Color| e.presentation().rgb(slide, c);
        assert!(contrast(rgb(fill), rgb(&text)) >= CONTRAST, "{}", s.name);
    }
}

/// Every diagram on a slide of its own, to look at in other programs:
/// `NEXIS_OUT` is the file.
#[test]
#[ignore]
fn write_every_diagram() {
    let (pres, file) = ed_pptx::blank().unwrap();
    let mut e = SlideEditor::new(FakeShaper, pres);
    for (i, kind) in Diagram::all().enumerate() {
        if i > 0 {
            let layout = e.layout().unwrap();
            e.add_slide(layout).unwrap();
        }
        e.insert_diagram(kind).unwrap();
        let (id, mut list) = e.diagram().unwrap();
        list.entries = DiagramList::entries_of(LISTS[if i % 2 == 0 { 1 } else { 0 }]);
        list.many_colors = i % 3 == 0;
        e.set_diagram(id, &list, false).unwrap();
    }
    let out = std::env::var("NEXIS_OUT").unwrap();
    std::fs::write(out, file.save(e.presentation()).unwrap()).unwrap();
}
