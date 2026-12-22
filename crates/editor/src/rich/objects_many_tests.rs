//! Several objects at once: rows, groups and the list.

use ed_model::doc::*;
use ed_text::FakeShaper;

use super::*;

const CM: i64 = 360_000;

fn shape(name: &str, at: [i64; 2], size: [i64; 2], order: u32) -> Inline {
    Inline::Shape(Shape {
        form: "rect".into(),
        name: name.into(),
        width: size[0] * CM,
        height: size[1] * CM,
        placement: Some(Placement {
            wrap: Wrap::Front,
            from_x: FromX::Page,
            x: Place::At(at[0] * CM),
            from_y: FromY::Page,
            y: Place::At(at[1] * CM),
            order,
            ..Placement::default()
        }),
        ..Shape::default()
    })
}

fn editor(objects: Vec<Inline>) -> DocEditor<FakeShaper> {
    let mut doc = Doc::default();
    let mut text = RichText::plain("Text", CharFormat::default());
    for o in objects {
        text.push_object(o, CharFormat::default());
    }
    let p = Paragraph {
        text,
        ..Paragraph::default()
    };
    doc.append(Container::Body, Block::Paragraph(p)).unwrap();
    let mut e = DocEditor::new(FakeShaper, doc);
    e.set_viewport(2000.0);
    e.lay_out_all();
    e
}

/// Name, and where it is on the page in millimetres: left, top, width and
/// height.
fn places(e: &mut DocEditor<FakeShaper>) -> Vec<(String, [i64; 4])> {
    e.lay_out_all();
    let top = e.core.page_top(0);
    let list = e.object_list();
    let place = |o: ListedObject| {
        let (x, y, w, h) = e.core.object_frame(o.at).unwrap();
        let mm = |v: f64| (v * 25.4 / 96.0).round() as i64;
        let sheet = e.core.page_sheet(0).x;
        let place = [
            mm((x - sheet).into()),
            mm(y - top),
            mm(w.into()),
            mm(h.into()),
        ];
        (o.name, place)
    };
    list.into_iter().map(place).collect()
}

fn select(e: &mut DocEditor<FakeShaper>, names: &[&str]) {
    let list = e.object_list();
    let at = |n: &str| list.iter().find(|o| o.name == n).unwrap().at;
    e.select_object(at(names[0]));
    for n in &names[1..] {
        e.toggle_object(at(n));
    }
}

fn three() -> DocEditor<FakeShaper> {
    editor(vec![
        shape("A", [2, 2], [2, 1], 10),
        shape("B", [5, 5], [4, 2], 30),
        shape("C", [14, 9], [2, 3], 20),
    ])
}

fn found(e: &mut DocEditor<FakeShaper>, name: &str) -> [i64; 4] {
    let all = places(e);
    all.into_iter().find(|p| p.0 == name).unwrap().1
}

#[test]
fn the_one_on_top_is_first_in_the_list() {
    let mut e = three();
    let names: Vec<_> = places(&mut e).into_iter().map(|p| p.0).collect();
    assert_eq!(names, ["B", "C", "A"]);
}

#[test]
fn objects_line_up_with_each_other() {
    let mut e = three();
    select(&mut e, &["A", "B", "C"]);
    assert!(e.align_object(Side::Right));
    assert_eq!(found(&mut e, "A"), [140, 20, 20, 10]);
    assert_eq!(found(&mut e, "B"), [120, 50, 40, 20]);
    assert_eq!(found(&mut e, "C"), [140, 90, 20, 30]);
    assert_eq!(e.chosen_objects().len(), 3, "they stay selected");
    e.undo();
    assert_eq!(found(&mut e, "A"), [20, 20, 20, 10]);
    select(&mut e, &["A", "B"]);
    assert!(e.align_object(Side::Middle));
    // Between 2 and 7 cm.
    assert_eq!(found(&mut e, "A"), [20, 40, 20, 10]);
    assert_eq!(found(&mut e, "B"), [50, 35, 40, 20]);
}

#[test]
fn the_same_room_is_left_between_objects() {
    let mut e = three();
    select(&mut e, &["C", "A", "B"]);
    assert!(e.distribute_objects(true));
    // 14 cm from 2 to 16 hold 8 cm: 3 cm between them.
    assert_eq!(found(&mut e, "A")[0], 20);
    assert_eq!(found(&mut e, "B")[0], 70);
    assert_eq!(found(&mut e, "C")[0], 140);
    assert!(e.distribute_objects(false));
    // 10 cm from 2 to 12 hold 6 cm.
    assert_eq!(found(&mut e, "B")[1], 50);
    select(&mut e, &["A", "B"]);
    assert!(!e.distribute_objects(true));
}

#[test]
fn several_move_together() {
    let mut e = three();
    select(&mut e, &["B", "A"]);
    let cm = 96.0 / 2.54;
    assert!(e.grab_object());
    e.drag_object(Drag::Move {
        dx: cm,
        dy: 2.0 * cm,
    });
    assert!(e.drop_object("Move"));
    assert_eq!(found(&mut e, "A"), [30, 40, 20, 10]);
    assert_eq!(found(&mut e, "B"), [60, 70, 40, 20]);
    assert_eq!(found(&mut e, "C"), [140, 90, 20, 30]);
    e.undo();
    assert_eq!(found(&mut e, "A"), [20, 20, 20, 10]);
    assert_eq!(found(&mut e, "B"), [50, 50, 40, 20]);
}

#[test]
fn a_group_is_where_its_parts_were_and_comes_apart_again() {
    let mut e = three();
    let before = places(&mut e);
    select(&mut e, &["C", "A"]);
    assert!(e.can_group() && !e.can_ungroup());
    assert!(e.group_objects());
    let all = places(&mut e);
    assert_eq!(all.len(), 2);
    assert_eq!(found(&mut e, "Group 1"), [20, 20, 140, 100]);
    assert!(e.can_ungroup());
    let Some(Inline::Shape(s)) = e.selected_object() else {
        panic!("a group is selected");
    };
    let g = s.group.as_ref().unwrap();
    let parts: Vec<_> = g.parts.iter().map(|p| (p.x / CM, p.y / CM)).collect();
    assert_eq!(parts, [(0, 0), (12, 7)], "A lies under C");
    assert!(e.ungroup_object());
    assert_eq!(e.chosen_objects().len(), 2);
    let mut after = places(&mut e);
    let mut before = before;
    before.sort();
    after.sort();
    assert_eq!(after, before);
    e.undo();
    e.undo();
    let mut back = places(&mut e);
    back.sort();
    assert_eq!(back, before);
}

#[test]
fn parts_of_a_turned_group_stay_turned() {
    let mut e = three();
    select(&mut e, &["A", "C"]);
    e.group_objects();
    // A quarter: the group lies from 2, 2 to 16, 12 around 9, 7.
    assert!(e.turn_object(90));
    assert!(e.ungroup_object());
    // The middle of A was 6 cm left of and 4.5 cm above that: now 4.5 cm
    // right of it and 6 cm above.
    let [x, y, w, h] = found(&mut e, "A");
    assert_eq!([x + w / 2, y + h / 2, w, h], [135, 10, 20, 10]);
    let Some(Inline::Shape(s)) = e.selected_object() else {
        panic!("a shape is selected");
    };
    assert_eq!(s.rotation, 90 * 60_000);
}

#[test]
fn several_are_deleted_and_come_back() {
    let mut e = three();
    select(&mut e, &["C", "A"]);
    e.delete_forward();
    let names = |e: &DocEditor<FakeShaper>| e.object_list().len();
    assert_eq!(names(&e), 1);
    assert!(e.chosen_objects().is_empty());
    e.insert_text("!", "Type");
    e.undo();
    e.undo();
    assert_eq!(names(&e), 3);
}

#[test]
fn hidden_objects_stay_in_the_list() {
    let mut e = three();
    select(&mut e, &["A"]);
    let at = e.object_list()[0].at;
    assert!(e.show_objects(&[at], false));
    assert!(e.object_list()[0].hidden);
    assert!(e.object_list()[2].chosen, "A stays selected");
    assert!(!e.show_objects(&[at], false), "nothing to change");
    assert!(e.rename_object(at, "  चित्र "));
    assert_eq!(e.object_list()[0].name, "चित्र");
    assert!(!e.rename_object(at, " "));
    let all: Vec<_> = e.object_list().iter().map(|o| o.at).collect();
    assert!(e.show_objects(&all, true));
    assert!(e.object_list().iter().all(|o| !o.hidden));
}

#[test]
fn what_is_selected_beside_the_first_is_forgotten() {
    let mut e = three();
    select(&mut e, &["A", "B"]);
    assert_eq!(e.chosen_objects().len(), 2);
    let list = e.object_list();
    e.toggle_object(list[2].at);
    assert_eq!(e.chosen_objects(), [list[0].at], "A is out");
    e.toggle_object(list[0].at);
    assert_eq!(e.chosen_objects().len(), 1, "one stays");
    e.toggle_object(list[2].at);
    e.move_cursor(Motion::Left, false);
    assert!(e.chosen_objects().is_empty());
}

#[test]
fn text_does_not_go_around_what_is_hidden() {
    let page = |objects: Vec<Inline>| {
        let mut e = editor(objects);
        let first = Pos::new(e.doc().body()[0], 0);
        e.select_range(first, first);
        e.insert_text(&"many words to go around it ".repeat(40), "Type");
        super::columns_tests::pieces(&mut e)
    };
    let around = |hidden| {
        let mut o = shape("A", [5, 3], [4, 4], 1);
        if let Inline::Shape(s) = &mut o {
            s.hidden = hidden;
            s.placement.as_mut().unwrap().wrap = Wrap::Square;
        }
        o
    };
    let without = page(Vec::new());
    assert_ne!(page(vec![around(false)]), without);
    assert_eq!(page(vec![around(true)]), without);
}
