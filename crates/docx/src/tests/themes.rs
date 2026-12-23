//! Whole themes: in files of their own, and their lines and shadows.

use ed_model::slides::Shadow;

use super::*;
use crate::{read_theme, write_theme};

fn picked() -> Theme {
    let mut theme = Theme::default().with_all(&THEMES[3]);
    theme.minor.cs = "Noto Sans Devanagari".into();
    theme.name = "मेरो \"Facet\" & more".into();
    theme
}

#[test]
fn a_theme_file_reads_back() {
    for i in 0..EFFECT_SETS.len() {
        let theme = picked().with_effects(i);
        assert_eq!(read_theme(&write_theme(&theme).unwrap()).unwrap(), theme);
    }
}

#[test]
fn the_theme_of_a_document_of_word_is_found() {
    let bytes = data_file("word.docx");
    let (doc, _) = open(&bytes).unwrap();
    assert_eq!(read_theme(&bytes).unwrap(), doc.theme);
    assert!(read_theme(b"not a package").is_err());
}

#[test]
fn a_whole_theme_replaces_that_of_a_file() {
    let (mut doc, file) = open(&data_file("word.docx")).unwrap();
    let theme = picked();
    doc.apply(&DocOp::SetTheme(Box::new(theme.clone())))
        .unwrap();
    let (read, _) = open(&file.save(&doc).unwrap()).unwrap();
    assert_eq!(read.theme, theme);
}

/// A shape that says nothing about its line and its shadow has those of the
/// theme, in a new file and in one that was changed.
#[test]
fn shapes_that_follow_the_theme_read_back() {
    let shape = |line: Option<u8>, effect: Option<u8>| Shape {
        line: Some(ShapeLine {
            width: 12_700,
            themed: line,
            ..ShapeLine::default()
        }),
        effect,
        ..Shape::default()
    };
    let only = |doc: &Doc| {
        let s = drawing::shape(doc, 0).1;
        let line = s.line.clone().unwrap();
        (line.width, line.themed, s.effect, s.shadow.clone())
    };
    let mut doc = blank();
    let mut p = RichText::default();
    let new = Inline::Shape(shape(Some(2), Some(3)));
    p.push_object(new, CharFormat::default());
    let first = doc.body()[0];
    let id = doc.new_block_id();
    let new = Paragraph {
        text: p,
        ..Paragraph::default()
    };
    doc.apply(&DocOp::insert_paragraph(
        Container::Body,
        Some(first),
        id,
        new,
    ))
    .unwrap();
    let bytes = save_new(&doc).unwrap();
    let (mut doc, file) = open(&bytes).unwrap();
    assert_eq!(only(&doc), (12_700, Some(2), Some(3), None));

    // A weight and a shadow of its own, then other ones of the theme.
    for (own, line, effect) in [(true, None, None), (false, Some(3), Some(1))] {
        let width = if own { 38_100 } else { 19_050 };
        let (at, mut s) = drawing::shape(&doc, 0);
        let l = s.line.as_mut().unwrap();
        (l.themed, l.width) = (line, width);
        s.shadow = own.then(Shadow::default);
        s.effect = effect;
        drawing::swap(&mut doc, at, Inline::Shape(s));
        let (read, _) = open(&file.save(&doc).unwrap()).unwrap();
        assert_eq!(
            only(&read),
            (width, line, effect, own.then(Shadow::default))
        );
    }
}
