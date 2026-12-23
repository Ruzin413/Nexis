use ed_text::FakeShaper;

use super::*;

const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../pptx/tests/data/");

fn deck() -> (ed_pptx::PptxFile, SlideEditor<FakeShaper>) {
    let bytes = std::fs::read(format!("{DATA}powerpoint.pptx")).unwrap();
    let (pres, file) = ed_pptx::open(&bytes).unwrap();
    let mut e = SlideEditor::new(FakeShaper, pres);
    e.go_to(1);
    (file, e)
}

fn names(e: &SlideEditor<FakeShaper>) -> Vec<(String, bool)> {
    let list = e.shape_list().into_iter();
    list.map(|s| (s.name, s.hidden)).collect()
}

#[test]
fn a_hidden_and_renamed_shape_is_saved_and_not_drawn() {
    let (file, mut e) = deck();
    let before = names(&e);
    let drawn = |e: &mut SlideEditor<FakeShaper>| e.scene(1).unwrap().shapes.len();
    let count = drawn(&mut e);
    let top = e.shape_list()[0].id;
    e.rename_shape(top, "मुख्य & main").unwrap();
    e.show_shapes(&[top], false).unwrap();
    assert_eq!(names(&e)[0], ("मुख्य & main".to_string(), true));
    assert_eq!(drawn(&mut e), count - 1);
    // Ctrl+A leaves it out, a click in the pane does not.
    e.select_all_shapes();
    assert_eq!(e.selected_shapes().len(), before.len() - 1);
    e.select_shapes(vec![top]);
    assert!(e.shape_list()[0].chosen);

    let bytes = file.save(e.presentation()).unwrap();
    let (pres, file) = ed_pptx::open(&bytes).unwrap();
    let mut back = SlideEditor::new(FakeShaper, pres);
    back.go_to(1);
    assert_eq!(names(&back), names(&e));
    let top = back.shape_list()[0].id;
    back.show_shapes(&[top], true).unwrap();
    let bytes = file.save(back.presentation()).unwrap();
    let last = SlideEditor::new(FakeShaper, ed_pptx::open(&bytes).unwrap().0);
    let pres = last.presentation();
    let shown = &pres.slide(pres.slide_ids()[1]).unwrap().shapes;
    assert!(shown.iter().all(|s| !s.hidden));

    e.undo();
    e.undo();
    assert_eq!(names(&e), before);
}

#[test]
fn shapes_move_one_step_and_stay_beside_each_other() {
    let (_, mut e) = deck();
    for _ in 0..2 {
        let id = e.shape_list()[0].id;
        e.select_shapes(vec![id]);
        let copy = e.copy_shapes();
        e.paste_shapes(&copy).unwrap();
    }
    let order = |e: &SlideEditor<FakeShaper>| -> Vec<ShapeId> {
        e.shape_list().iter().rev().map(|s| s.id).collect()
    };
    let was = order(&e);
    let n = was.len();
    assert!(n >= 4, "{n}");
    e.select_shapes(vec![was[0], was[1]]);
    e.step_shapes(true).unwrap();
    assert_eq!(order(&e)[..3], [was[2], was[0], was[1]]);
    e.step_shapes(false).unwrap();
    assert_eq!(order(&e), was);
    // At the end already: nothing to do.
    let changes = e.changes();
    e.step_shapes(false).unwrap();
    assert_eq!(e.changes(), changes);
}

#[test]
fn a_click_selects_a_shape_without_words() {
    let (_, mut e) = deck();
    // Its title is an ordinary placeholder: a click types.
    let title = e.shape_list().last().unwrap().id;
    assert!(e.click_types(title));
    e.go_to(2);
    let named = |e: &SlideEditor<FakeShaper>, name: &str| {
        let mut list = e.shape_list().into_iter();
        list.find(|s| s.name == name).unwrap().id
    };
    let (still, animated) = (named(&e, "Still"), named(&e, "Animated"));
    // The middle of the circle: 6,858,000 and 1,016,000 EMU.
    let scene = e.scene(2).unwrap();
    let hit = scene.shape_at(ed_render::Point::new(720.0, 106.7), 1.0);
    assert_eq!(hit.unwrap().id, still);
    assert!(!e.click_types(still));
    assert!(e.click_types(animated));
    let slide = e.current_slide().unwrap();
    e.edit_text_at(ed_model::slides::TextLoc::shape(slide, still).at(0, 0));
    e.type_text("गोलो").unwrap();
    assert!(e.click_types(still));
}
