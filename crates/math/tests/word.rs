//! Equations that Word built from their linear form: `data/word.txt` has the
//! text and the markup that Word made of it.

use ed_math::*;

fn samples() -> Vec<(&'static str, &'static str)> {
    let lines = include_str!("data/word.txt").lines();
    lines.filter_map(|l| l.split_once('\t')).collect()
}

#[test]
fn letters_with_a_look_are_the_same_typed_and_read() {
    let row = from_linear("𝐀[¡");
    let markup = write(&row, "");
    assert!(markup.contains(r#"<m:sty m:val="b"/>"#), "{markup}");
    let back = read(&markup).unwrap();
    assert_eq!(back, row);
    assert_eq!(write(&back, ""), markup);
}

/// Only what the structure is, not how the letters look.
fn bare(mut row: Row) -> Row {
    fn plain(row: &mut Row) {
        for n in row.iter_mut() {
            n.format = None;
            if let Kind::Text(t) = &mut n.kind {
                t.look = Look::default();
                t.text = t.text.replace(' ', "");
            }
            for slot in n.slots_mut() {
                plain(slot);
            }
        }
    }
    plain(&mut row);
    tidy(&mut row);
    row
}

#[test]
fn the_linear_form_builds_as_in_word() {
    let mut wrong = Vec::new();
    for (linear, markup) in samples() {
        // Word gives scripts in front of their base an empty base of their
        // own; here they belong to the letter.
        if linear == "_1^2 H" {
            let row = from_linear(linear);
            assert!(matches!(&row[..], [n] if matches!(n.kind, Kind::Before { .. })));
            continue;
        }
        let (ours, word) = (bare(from_linear(linear)), bare(read(markup).unwrap()));
        if ours != word {
            wrong.push(format!("{linear}\n  ours {ours:?}\n  Word {word:?}"));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} differ:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

#[test]
fn nothing_changes_when_saved() {
    for (linear, markup) in samples() {
        let row = read(markup).unwrap();
        assert_eq!(read(&write(&row, "")).unwrap(), row, "{linear}");
        let row = from_linear(linear);
        assert_eq!(read(&write(&row, "")).unwrap(), row, "{linear}");
    }
}

#[test]
fn the_linear_form_and_latex_come_back() {
    let mut wrong = Vec::new();
    for (linear, markup) in samples() {
        let row = bare(read(markup).unwrap());
        let text = to_linear(&row);
        let again = bare(from_linear(&text));
        if again != row {
            wrong.push(format!("{linear} -> {text}\n  {row:?}\n  {again:?}"));
        }
        // LaTeX has no fractions with a slanted line, and no empty base.
        if ["_1^2 H", "x⁄y+x∕y"].contains(&linear) {
            continue;
        }
        let text = to_latex(&row);
        let again = bare(from_latex(&text));
        if again != row {
            wrong.push(format!("{linear} -> {text}\n  {row:?}\n  {again:?}"));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} differ:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}
