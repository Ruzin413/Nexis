//! Tab stops: where text after a tab goes, and what fills the way there.

use ed_model::doc::{Doc, ParaFormat, Pos, TabAlign, TabLeader, TabStop};
use ed_model::doc_ops::DocOp;
use ed_render::Item;
use ed_text::TextShaper;

use super::DocEditor;

/// Left margin of the default page.
const LEFT: f32 = 96.0;

fn with(text: &str, tabs: &[(i32, TabAlign, TabLeader)], first: i32) -> DocEditor<TextShaper> {
    let mut e = DocEditor::new(TextShaper::bundled().unwrap(), Doc::new());
    e.set_viewport(1100.0);
    e.type_text(text);
    let block = e.doc().body()[0];
    let tabs: Vec<TabStop> = tabs
        .iter()
        .map(|&(pos, align, leader)| TabStop { pos, align, leader })
        .collect();
    let format = ParaFormat {
        tabs: Some(tabs.into()),
        indent_left: Some(-first),
        indent_first: Some(first),
        ..ParaFormat::default()
    };
    e.apply_ops("", vec![DocOp::SetParaFormat { block, format }])
        .unwrap();
    e
}

/// x of an offset from the left margin.
fn x(e: &mut DocEditor<TextShaper>, off: usize) -> f32 {
    let at = Pos::new(e.doc().body()[0], off);
    e.select_range(at, at);
    e.caret_box().x - LEFT
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.1
}

#[test]
fn page_numbers_of_a_contents_table_end_at_the_right_stop() {
    use TabAlign::Right;
    for text in ["Introduction\t7", "Introduction\t123", "परिचय र पृष्ठभूमि\t१२"]
    {
        // 9000 twips are 600 px.
        let mut e = with(text, &[(9000, Right, TabLeader::Dot)], 0);
        assert!(near(x(&mut e, text.len()), 600.0), "{text}");
        let tab = text.find('\t').unwrap();
        let (from, to) = (x(&mut e, tab) + LEFT, x(&mut e, tab + 1) + LEFT);
        let dots: Vec<f32> = e
            .display_list()
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Rect { rect, .. } if rect.w < 2.0 && rect.h < 2.0 => Some(rect.x),
                _ => None,
            })
            .collect();
        assert!(dots.len() > 50, "{} dots", dots.len());
        assert!(dots.iter().all(|d| from < *d && *d < to));
    }
}

#[test]
fn text_is_centred_or_has_its_point_at_the_stop() {
    let none = TabLeader::None;
    let mut e = with("\tmiddle", &[(4500, TabAlign::Center, none)], 0);
    let (a, b) = (x(&mut e, 1), x(&mut e, 7));
    assert!(near((a + b) / 2.0, 300.0), "{a} to {b}");
    let mut e = with("\t12.5", &[(4500, TabAlign::Decimal, none)], 0);
    assert!(near(x(&mut e, 3), 300.0));
    // Left stops first, then one every half inch: 48 px.
    let mut e = with("\ta\tb\tc", &[(1500, TabAlign::Left, none)], 0);
    assert!(near(x(&mut e, 1), 100.0));
    assert!(near(x(&mut e, 3), 144.0) && near(x(&mut e, 5), 192.0));
}

#[test]
fn a_hanging_indent_is_a_stop_and_stops_beyond_the_text_are_at_its_edge() {
    // The first line starts 1 cm left of the others: 567 twips.
    let mut e = with("1.\ttext", &[], -567);
    assert!(near(x(&mut e, 0), 0.0) && near(x(&mut e, 3), 37.8));
    let right = TabAlign::Right;
    let mut e = with("a\t9", &[(20_000, right, TabLeader::Dot)], 0);
    // A4 less an inch on both sides is 9026 twips.
    assert!(near(x(&mut e, 3), 9026.0 / 15.0));
    assert_eq!(e.display_list(), e.display_list());
}

#[test]
fn every_line_has_its_own_tabs() {
    let text = "first\t1\nsecond\t22\n\tthird";
    let mut e = with("", &[(3000, TabAlign::Right, TabLeader::None)], 0);
    for (k, l) in text.split('\n').enumerate() {
        if k > 0 {
            e.line_break();
        }
        e.type_text(l);
    }
    assert!(near(x(&mut e, 7), 200.0));
    assert!(near(x(&mut e, 17), 200.0));
    assert!(near(x(&mut e, 24), 200.0));
}
