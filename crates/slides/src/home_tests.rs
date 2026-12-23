use ed_model::slides::ShapeId;
use ed_text::FakeShaper;

use super::*;

const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../pptx/tests/data/");

/// A new slide with this title and these points.
fn deck(title: &str, points: &str) -> (SlideEditor<FakeShaper>, TextLoc, TextLoc) {
    let bytes = std::fs::read(format!("{DATA}powerpoint.pptx")).unwrap();
    let mut e = SlideEditor::new(FakeShaper, ed_pptx::open(&bytes).unwrap().0);
    let layouts = e.layouts();
    let layout = layouts.iter().find(|l| l.1 == "Title and Content");
    e.add_slide(layout.unwrap().0).unwrap();
    let slide = e.current_slide().unwrap();
    let shapes = &e.presentation().slide(slide).unwrap().shapes;
    let [t, b] = [shapes[0].id, shapes[1].id].map(|id| TextLoc::shape(slide, id));
    e.edit_text_at(t.at(0, 0));
    e.type_text(title).unwrap();
    e.edit_text_at(b.at(0, 0));
    e.type_text(points).unwrap();
    e.end_text();
    (e, t, b)
}

fn choose(e: &mut SlideEditor<FakeShaper>, a: TextPos, b: TextPos) {
    e.edit_text_at(a);
    e.deck.view.text = Some((a, b));
}

fn text(e: &SlideEditor<FakeShaper>, loc: TextLoc) -> String {
    e.para_text(loc, 0).to_string()
}

/// Opens what is saved of the presentation, in the file that [`deck`] opened:
/// it has the masters.
fn again(e: &SlideEditor<FakeShaper>) -> SlideEditor<FakeShaper> {
    let bytes = std::fs::read(format!("{DATA}powerpoint.pptx")).unwrap();
    let file = ed_pptx::open(&bytes).unwrap().1;
    let bytes = file.save(e.presentation()).unwrap();
    let mut new = SlideEditor::new(FakeShaper, ed_pptx::open(&bytes).unwrap().0);
    new.go_to(e.current());
    new
}

/// The same place in what was opened again, where shapes have other numbers.
fn there(e: &SlideEditor<FakeShaper>, new: &SlideEditor<FakeShaper>, at: TextLoc) -> TextLoc {
    let shapes = |e: &SlideEditor<FakeShaper>| -> Vec<ShapeId> {
        let slide = e.presentation().slide(e.current_slide().unwrap());
        slide.unwrap().shapes.iter().map(|s| s.id).collect()
    };
    let i = shapes(e).iter().position(|id| *id == at.shape).unwrap();
    TextLoc {
        slide: new.current_slide().unwrap(),
        shape: shapes(new)[i],
        ..at
    }
}

#[test]
fn capitals_change_and_the_selection_stays_on_its_words() {
    let (mut e, t, _) = deck("The straße is नेपाल wide", "x");
    // "straße is नेपाल"
    let end = "The straße is नेपाल".len();
    choose(&mut e, t.at(0, 4), t.at(0, end));
    e.change_case(LetterCase::Upper).unwrap();
    assert_eq!(text(&e, t), "The STRASSE IS नेपाल wide");
    // The sharp s has two bytes, as the two letters it became.
    assert_eq!(e.text_selection(), Some((t.at(0, 4), t.at(0, end))));
    e.undo();
    assert_eq!(text(&e, t), "The straße is नेपाल wide");
    assert_eq!(e.text_selection(), Some((t.at(0, 4), t.at(0, end))));
    // Without a selection the word at the caret changes, and bold stays.
    choose(&mut e, t.at(0, 0), t.at(0, 1));
    e.format_chars("Bold", vec![CharProp::Bold(Some(true))])
        .unwrap();
    choose(&mut e, t.at(0, 1), t.at(0, 1));
    e.change_case(LetterCase::Upper).unwrap();
    assert_eq!(text(&e, t), "THE straße is नेपाल wide");
    let bold = |i| e.presentation().char_format(t.at(0, i)).unwrap().bold;
    assert!(bold(0) && !bold(2));
}

#[test]
fn all_text_of_selected_shapes_changes_case() {
    let (mut e, t, b) = deck("one two", "three four");
    e.select_shapes(vec![t.shape, b.shape]);
    e.change_case(LetterCase::Words).unwrap();
    assert_eq!(text(&e, t), "One Two");
    assert_eq!(text(&e, b), "Three Four");
    e.undo();
    assert_eq!(text(&e, b), "three four");
    e.change_case(LetterCase::Lower).unwrap();
    assert!(!e.can_redo() || text(&e, t) == "one two");
}

#[test]
fn the_box_of_a_text_is_changed_saved_and_given_back() {
    let (mut e, _, b) = deck("Title", "one");
    e.select_shapes(vec![b.shape]);
    let old = e.home_state();
    assert_eq!((old.text, old.columns), (true, 1));
    e.set_text_anchor(TextAnchor::Bottom).unwrap();
    e.set_text_direction("vert270").unwrap();
    e.set_text_columns(2, Some(360_000)).unwrap();
    let new = e.home_state();
    assert_eq!(new.anchor, Some(TextAnchor::Bottom));
    assert_eq!(new.direction, "vert270");
    assert_eq!((new.columns, new.column_gap), (2, 360_000));
    let mut back = again(&e);
    back.select_shapes(vec![there(&e, &back, b).shape]);
    assert_eq!(back.home_state(), new);
    for _ in 0..3 {
        e.undo();
    }
    assert_eq!(e.home_state(), old);
}

#[test]
fn cells_of_a_selected_table_are_changed_together() {
    let (mut e, _, _) = deck("Title", "one");
    let table: ShapeId = e.insert_table(2, 3).unwrap();
    e.end_text();
    e.select_shapes(vec![table]);
    assert_eq!(e.bodies().len(), 6);
    e.set_text_anchor(TextAnchor::Middle).unwrap();
    // Text in cells has no columns.
    e.set_text_columns(2, None).unwrap();
    let slide = e.current_slide().unwrap();
    let last = TextLoc::cell(slide, table, 1, 2);
    let props =
        |e: &SlideEditor<FakeShaper>, at: TextLoc| e.presentation().text(at).unwrap().props.clone();
    assert_eq!(props(&e, last).anchor, Some(TextAnchor::Middle));
    assert_eq!(props(&e, last).columns, None);
    let back = again(&e);
    let same = props(&back, there(&e, &back, last));
    assert_eq!(same.anchor, Some(TextAnchor::Middle));
}

#[test]
fn letters_get_room_highlight_and_height_and_lose_them() {
    let (mut e, t, _) = deck("Some words", "x");
    choose(&mut e, t.at(0, 0), t.at(0, 4));
    let plain = e.home_state();
    e.set_letter_spacing(300).unwrap();
    e.set_highlight(Some(Highlight::Yellow)).unwrap();
    e.toggle_raised(true).unwrap();
    let state = e.home_state();
    assert_eq!(state.letter_spacing, 300);
    assert_eq!(state.highlight, Some(0xFFFF00));
    assert_eq!(state.raised, Some(true));
    let mut back = again(&e);
    let same = there(&e, &back, t);
    choose(&mut back, same.at(0, 0), same.at(0, 4));
    assert_eq!(back.home_state(), state);
    e.toggle_raised(true).unwrap();
    assert_eq!(e.home_state().raised, None);
    e.clear_format().unwrap();
    assert_eq!(e.home_state(), plain);
    e.undo();
    assert_eq!(e.home_state().letter_spacing, 300);
}

#[test]
fn numbers_of_a_paragraph_are_set_where_they_differ() {
    let (mut e, _, b) = deck("Title", "one\ntwo");
    choose(&mut e, b.at(1, 0), b.at(1, 0));
    let old = e.para_numbers().unwrap();
    let mut new = old.clone();
    new.align = Align::Right;
    new.margin_left = 720_000;
    new.indent = -360_000;
    new.before = Spacing::Points(1200);
    new.lines = Spacing::Percent(150_000);
    e.set_para_numbers(&old, &new).unwrap();
    assert_eq!(e.para_numbers().unwrap(), new);
    let first = e.presentation().para_format(b, 0).unwrap();
    assert_eq!(first.margin_left, old.margin_left);
    e.undo();
    assert_eq!(e.para_numbers().unwrap(), old);
}
