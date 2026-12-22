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
