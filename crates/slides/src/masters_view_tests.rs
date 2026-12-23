use ed_model::doc::{CharFormat, CharProp, Color};
use ed_model::slides::TextLoc;
use ed_text::FakeShaper;

use super::*;

const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../pptx/tests/data/");

fn open() -> SlideEditor<FakeShaper> {
    let bytes = std::fs::read(format!("{DATA}powerpoint.pptx")).unwrap();
    let pres = ed_pptx::open(&bytes).unwrap().0;
    let mut e = SlideEditor::new(FakeShaper, pres);
    e.go_to(1);
    e
}

/// The title of the page shown, selected as a shape.
fn pick_title(shown: &mut SlideEditor<FakeShaper>) -> TextLoc {
    let page = shown.current_slide().unwrap();
    let slide = shown.presentation().slide(page).unwrap();
    let id = slide.shapes.iter().find(|s| is_title(s)).unwrap().id;
    shown.select_shapes(vec![id]);
    TextLoc::shape(page, id)
}

fn title_color(e: &SlideEditor<FakeShaper>) -> Option<Color> {
    let pres = e.presentation();
    let slide = pres.slide_ids()[1];
    let title = pres.slide(slide).unwrap().shapes[0].id;
    let loc = TextLoc::shape(slide, title);
    pres.resolve_char(loc, 0, &CharFormat::default()).color
}

#[test]
fn the_view_opens_at_the_layout_and_gives_the_presentation_back() {
    let mut e = open();
    let before = e.presentation().clone();
    let count = before.layouts.len() + before.masters.len();
    let view = MasterView::open(&mut e, FakeShaper);
    assert_eq!(e.slide_count(), count);
    assert_eq!(view.state(&e).name, "Title and Text");
    assert!(!view.can_delete(&e));
    assert_eq!(view.status(&e), "Title and Text layout, used by 1 slide");
    view.close(&mut e);
    assert!(*e.presentation() == before);
    assert_eq!(e.current(), 1);
    assert!(!e.can_undo());
}

#[test]
fn a_change_on_the_master_shows_on_slides_and_is_undone_in_one_step() {
    let mut e = open();
    let before = e.presentation().clone();
    let mut view = MasterView::open(&mut e, FakeShaper);
    e.go_to(0);
    assert!(view.state(&e).master);
    let red = Color::Rgb(0xC00000);
    let loc = pick_title(&mut e);
    e.format_chars("Color", vec![CharProp::Color(Some(red.clone()))])
        .unwrap();
    view.sync(&mut e);
    assert_eq!(title_color(&view.real), Some(red));
    // The selection stays, and the text shows its color from the style.
    assert_eq!(e.selected_shapes(), [loc.shape]);
    let shown = e.presentation().char_format(loc.at(0, 0)).unwrap();
    assert_eq!(shown.color, Some(0xC00000));
    e.go_to(3);
    assert!(view.undo(&mut e));
    assert_eq!(e.current(), 0);
    assert!(*view.real.presentation() == before);
    assert!(view.redo(&mut e));
    view.close(&mut e);
    assert!(e.undo());
    assert!(*e.presentation() == before);
}

#[test]
fn layouts_are_added_named_and_deleted() {
    let mut e = open();
    let before = e.presentation().clone();
    let mut view = MasterView::open(&mut e, FakeShaper);
    let count = e.slide_count();
    let at = e.current();
    view.insert_layout(&mut e).unwrap();
    assert_eq!((e.slide_count(), e.current()), (count + 1, at + 1));
    let s = view.state(&e);
    assert_eq!(s.name, "Custom Layout");
    assert!(s.title && s.footers);
    view.rename(&mut e, " मेरो layout ").unwrap();
    let area = ed_render::Rect::new(100.0, 200.0, 300.0, 150.0);
    view.insert_placeholder(&mut e, PlaceholderKind::Picture, area)
        .unwrap();
    let id = e.selected_shapes()[0];
    let slide = e.current_slide().unwrap();
    let place = e.presentation().shape_transform(slide, id);
    assert_eq!(
        place,
        Some(Transform::new(952_500, 1_905_000, 2_857_500, 1_428_750))
    );
    view.toggle_title(&mut e).unwrap();
    view.toggle_footers(&mut e).unwrap();
    let s = view.state(&e);
    assert_eq!(s.name, "मेरो layout");
    assert!(!s.title && !s.footers);
    let real = view.real.presentation();
    let new = real.layouts.values().find(|l| l.name == "मेरो layout");
    assert_eq!(new.unwrap().shapes.len(), 1);
    assert!(view.can_delete(&e));
    view.delete(&mut e).unwrap();
    assert_eq!(e.slide_count(), count);
    for _ in 0..6 {
        assert!(view.undo(&mut e));
    }
    assert!(!view.undo(&mut e));
    assert!(*view.real.presentation() == before);
}

#[test]
fn undo_goes_to_the_layout_that_changed() {
    let mut e = open();
    let mut view = MasterView::open(&mut e, FakeShaper);
    let at = e.current();
    view.hide_shapes(&mut e).unwrap();
    assert!(view.state(&e).hidden_shapes);
    e.go_to(at + 2);
    assert!(view.undo(&mut e));
    assert_eq!(e.current(), at);
    assert!(!view.state(&e).hidden_shapes);
}

#[test]
fn layouts_move_and_a_used_one_stays() {
    let mut e = open();
    let mut view = MasterView::open(&mut e, FakeShaper);
    let page = e.current_slide().unwrap();
    e.delete_slide().unwrap();
    view.sync(&mut e);
    assert!(e.presentation().slide(page).is_some());
    let op = e.presentation().move_slide_op(page, 1).unwrap();
    e.edit("Move", None, vec![op], |_, v| v.clone()).unwrap();
    view.sync(&mut e);
    let m = view.real.presentation().masters.values().next().unwrap();
    assert_eq!(m.layouts[0].0, page.0);
}

/// Work per key press in the view, on 200 slides.
#[test]
#[ignore = "measures"]
fn speed_of_a_key_in_the_view() {
    let mut e = open();
    let layout = e.layout().unwrap();
    for _ in 0..200 {
        e.add_slide(layout).unwrap();
    }
    let mut view = MasterView::open(&mut e, FakeShaper);
    e.go_to(0);
    let loc = pick_title(&mut e);
    let at = loc.at(0, 0);
    e.deck.view.text = Some((at, at));
    let start = std::time::Instant::now();
    for _ in 0..100 {
        e.type_text("क").unwrap();
        view.sync(&mut e);
    }
    println!("one key: {:?}", start.elapsed() / 100);
}
