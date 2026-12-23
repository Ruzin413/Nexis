use super::*;
use ed_model::slides::FOREVER;

#[test]
fn every_offered_option_is_known_and_found_again() {
    let mut names = Vec::new();
    for (i, o) in offered().iter().enumerate() {
        names.push(o.name);
        for (k, (option, preset)) in o.options().enumerate() {
            let a = animation(ShapeId(1), preset);
            let a = a.unwrap_or_else(|| panic!("{} {option}", o.name));
            assert_eq!(place_of(&a), Some((i, k)), "{} {option}", o.name);
        }
    }
    let count = names.len();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), count, "a name twice");
}

#[test]
fn effects_take_the_time_they_take_in_powerpoint() {
    // As the real one says for new effects.
    for (preset, ms) in [
        (("entr", 10, 0), 500),
        (("entr", 21, 1), 2000),
        (("entr", 7, 4), 5000),
        (("emph", 8, 0), 2000),
        (("path", 63, 0), 2000),
        (("entr", 1, 0), 0),
    ] {
        assert_eq!(animation(ShapeId(1), preset).unwrap().duration, ms);
    }
}

#[test]
fn a_repeated_effect_takes_longer() {
    let mut a = animation(ShapeId(1), ("emph", 8, 0)).unwrap();
    (a.repeat, a.back) = (3000, true);
    assert_eq!(a.length(), 12_000);
    a.repeat = FOREVER;
    assert_eq!(a.length(), 4_000);
}

#[test]
fn one_of_several_effects_can_be_chosen() {
    let mut e = SlideEditor::new(ed_text::FakeShaper, ed_pptx::blank().unwrap().0);
    let place = |x| ed_render::Rect::new(x, 300.0, 100.0, 60.0);
    let a = e.insert_shape(crate::NewShape::Rect, place(100.0)).unwrap();
    let b = e.insert_shape(crate::NewShape::Rect, place(400.0)).unwrap();
    let (fly, spin, fade) = (("entr", 2, 4), ("emph", 8, 0), ("entr", 10, 0));
    e.select_shapes(vec![a]);
    e.add_effect(fly).unwrap();
    e.add_effect(spin).unwrap();
    e.select_shapes(vec![b]);
    e.add_effect(fade).unwrap();
    // A shape that is clicked has all its effects chosen.
    e.effect_chosen = None;
    e.select_shapes(vec![a]);
    assert_eq!(e.chosen_animations(), [0, 1]);
    e.choose_animation(0);
    assert_eq!(e.current_animation(), Some(0));
    // It stays the chosen one behind the other.
    e.nudge_animation(true).unwrap();
    assert_eq!(e.chosen_animations(), [1]);
    assert_eq!(e.animations()[1].kind, AnimationKind::Entrance);
    // Another effect takes its place only.
    e.choose_effect(fade).unwrap();
    assert_eq!(e.animations().len(), 3);
    assert_eq!(e.animations()[0].kind, AnimationKind::Emphasis);
    e.remove_animations().unwrap();
    let kinds: Vec<_> = e.animations().iter().map(|x| (x.shape, x.kind)).collect();
    assert_eq!(
        kinds,
        [(a, AnimationKind::Emphasis), (b, AnimationKind::Entrance)]
    );
    e.undo();
    assert_eq!(e.animations().len(), 3);
    // The effect of the other shape brings its shape along.
    e.choose_animation(2);
    assert_eq!(e.selected_shapes(), [b]);
}

/// Every effect that is offered, one after another, in a file and back.
#[test]
fn effects_keep_their_names_in_a_file() {
    let (pres, file) = ed_pptx::blank().unwrap();
    let mut e = SlideEditor::new(ed_text::FakeShaper, pres);
    e.insert_diagram(ed_shapes::Diagram::all().next().unwrap())
        .unwrap();
    let mut want = Vec::new();
    for o in offered() {
        for (_, preset) in o.options() {
            e.add_effect(preset).unwrap();
            want.push((preset, o.name));
        }
    }
    let (back, _) = ed_pptx::open(&file.save(e.presentation()).unwrap()).unwrap();
    let slide = back.slide(back.slide_ids()[0]).unwrap();
    assert_eq!(slide.animations.len(), want.len());
    for (a, (preset, name)) in slide.animations.iter().zip(want) {
        assert_eq!(preset_of(a), Some(preset), "{name}");
        if let AnimationEffect::Other { name: read, .. } = &a.effect {
            assert_eq!(read, name);
        }
    }
    let group = |s: &ed_model::slides::Slide| match &s.shapes.last().unwrap().kind {
        ed_model::slides::ShapeKind::Opaque(o) => o.text.clone(),
        _ => String::new(),
    };
    assert_eq!(group(slide), "First point Second point Third point");
    let now = e.presentation();
    assert_eq!(group(now.slide(now.slide_ids()[0]).unwrap()), group(slide));
}

#[test]
fn an_effect_waits_for_a_click_on_a_shape() {
    let mut e = SlideEditor::new(ed_text::FakeShaper, ed_pptx::blank().unwrap().0);
    let place = |x| ed_render::Rect::new(x, 300.0, 100.0, 60.0);
    let a = e.insert_shape(crate::NewShape::Rect, place(100.0)).unwrap();
    let b = e.insert_shape(crate::NewShape::Rect, place(400.0)).unwrap();
    let (fly, spin, fade) = (("entr", 2, 4), ("emph", 8, 0), ("entr", 10, 0));
    e.select_shapes(vec![a]);
    e.add_effect(spin).unwrap();
    e.add_effect(fly).unwrap();
    e.select_shapes(vec![b]);
    e.add_effect(fade).unwrap();
    e.set_animation_start(2, AnimationStart::WithPrevious)
        .unwrap();
    let list = |e: &SlideEditor<_>| -> Vec<_> {
        let all = e.animations().iter();
        all.map(|x| (x.shape, x.kind, x.trigger)).collect()
    };
    let (enter, stay) = (AnimationKind::Entrance, AnimationKind::Emphasis);
    e.choose_animation(0);
    e.set_animation_trigger(Some(b)).unwrap();
    let after = [(a, enter, None), (b, enter, None), (a, stay, Some(b))];
    assert_eq!(list(&e), after);
    // It is still the chosen one, and has nobody to change places with.
    assert_eq!(e.chosen_animations(), [2]);
    e.nudge_animation(false).unwrap();
    assert_eq!(list(&e), after);
    // Another effect in its place waits for the same click.
    e.choose_effect(fade).unwrap();
    assert_eq!(e.animations()[2].trigger, Some(b));
    e.undo();
    // A new one goes with the slide's own.
    e.add_effect(fade).unwrap();
    assert_eq!(e.chosen_animations(), [2]);
    assert_eq!(e.animations()[3].trigger, Some(b));
    e.undo();
    e.undo();
    assert_eq!(
        list(&e),
        [(a, stay, None), (a, enter, None), (b, enter, None)]
    );
    // All of a shape at once, the first of them on the click.
    e.effect_chosen = None;
    e.select_shapes(vec![b]);
    e.set_animation_trigger(Some(b)).unwrap();
    assert_eq!(e.animations()[2].start, AnimationStart::OnClick);
    e.set_animation_trigger(None).unwrap();
    assert!(e.animations().iter().all(|x| x.trigger.is_none()));
}
