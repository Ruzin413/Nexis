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
