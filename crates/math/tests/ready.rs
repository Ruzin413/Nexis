//! What the galleries offer builds, is laid out, and survives a file.

mod common;

use common::*;
use ed_math::*;

fn all() -> impl Iterator<Item = &'static Ready> {
    let structures = STRUCTURES.iter().flat_map(|g| g.items);
    EQUATIONS.iter().chain(structures)
}

#[test]
fn all_survive_a_file_and_the_linear_form() {
    let mut wrong = Vec::new();
    for r in all() {
        let row = r.row();
        assert_eq!(read(&write(&row, "")).unwrap(), row, "{}", r.label);
        let text = to_linear(&row);
        let again = from_linear(&text);
        if again != row {
            wrong.push(format!("{}: {text}\n  {row:?}\n  {again:?}", r.label));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn equations_are_whole_and_structures_have_room() {
    fn empty(row: &Row) -> usize {
        let inner = row.iter().flat_map(Node::slots).map(empty).sum::<usize>();
        inner + usize::from(row.is_empty())
    }
    for r in EQUATIONS {
        assert_eq!(empty(&r.row()), 0, "{}", r.label);
    }
    let count = |label: &str| empty(&all().find(|r| r.label == label).unwrap().row());
    assert_eq!(count("Fraction"), 2);
    assert_eq!(count("Subscript and superscript"), 3);
    assert_eq!(count("Scripts on the left"), 3);
    assert_eq!(count("Root with degree"), 2);
    assert_eq!(count("Sum with limits"), 3);
    assert_eq!(count("Limits below and above"), 3);
    assert_eq!(count("Round brackets"), 1);
    assert_eq!(count("Absolute value"), 1);
    assert_eq!(count("Two parts"), 2);
    assert_eq!(count("Binomial"), 2);
    assert_eq!(count("Inverse sine"), 1);
    assert_eq!(count("Limit"), 2);
    assert_eq!(count("Brace above with text"), 2);
    assert_eq!(count("2 by 2 in square brackets"), 4);
    assert_eq!(count("3 by 3"), 9);
}

#[test]
fn all_can_be_drawn() {
    let Some(font) = cambria() else {
        return;
    };
    for r in all() {
        let l = laid(&font, &r.row(), true);
        assert!(l.width > 0.0 && l.ascent > 0.0, "{}", r.label);
        assert!(l.width < 400.0, "{}: {}", r.label, l.width);
    }
}
