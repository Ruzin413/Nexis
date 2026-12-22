//! Styles and themes.

use super::*;

fn run(doc: &mut Doc, ops: &[DocOp]) {
    let before = doc.clone();
    let mut after = doc.clone();
    let inverses: Vec<DocOp> = ops.iter().map(|op| after.apply(op).unwrap()).collect();
    *doc = after.clone();
    for i in inverses.iter().rev() {
        after.apply(i).unwrap();
    }
    assert_eq!(after, before);
}

fn set(doc: &mut Doc, style: Style) {
    let id = style.id.clone();
    let style = Some(style);
    run(doc, &[DocOp::SetStyle { id, style }]);
}

fn style_of(doc: &Doc, block: BlockId) -> Option<&str> {
    doc.paragraph(block)?.format.style.as_deref()
}

#[test]
fn a_style_is_made_used_renamed_and_deleted() {
    let mut doc = sample();
    let first = doc.body()[0];
    let mut mine = doc
        .new_style("मेरो Style, no", StyleKind::Paragraph, None)
        .map(|_| ())
        .unwrap_err();
    assert_eq!(mine, DocError::StyleName("मेरो Style, no".into()));
    mine = doc
        .new_style("HEADING 1", StyleKind::Paragraph, None)
        .unwrap_err();
    assert_eq!(mine, DocError::StyleName("HEADING 1".into()));

    let mut style = doc
        .new_style(" My Note ", StyleKind::Paragraph, Some("Heading1"))
        .unwrap();
    assert_eq!(
        (style.id.as_str(), style.name.as_str()),
        ("MyNote", "My Note")
    );
    style.chars.color = Some(Color::Rgb(0xFF));
    style.next = Some("MyNote".into());
    set(&mut doc, style);
    // The same letters in another name make another id.
    let other = doc
        .new_style("My-Note", StyleKind::Paragraph, None)
        .unwrap();
    assert_eq!(other.id, "MyNote1");
    assert_eq!(other.based_on.as_deref(), Some("Normal"));

    let mut child = doc
        .new_style("Child", StyleKind::Paragraph, Some("MyNote"))
        .unwrap();
    child.next = Some("MyNote".into());
    set(&mut doc, child);
    let props = vec![ParaProp::Style(Some("MyNote".into()))];
    run(
        &mut doc,
        &[DocOp::FormatParagraph {
            block: first,
            props,
        }],
    );
    assert_eq!(doc.char_format(Pos::new(first, 0)).unwrap().size, 32);

    let ops = doc.rename_style("MyNote", "Remark").unwrap();
    run(&mut doc, &ops);
    assert_eq!(doc.style_named("remark").unwrap().id, "MyNote");
    assert!(doc.rename_style("MyNote", "child").is_err());
    assert!(doc.rename_style("Heading1", "Mine").is_err());

    let ops = doc.delete_style("MyNote").unwrap();
    run(&mut doc, &ops);
    assert_eq!(style_of(&doc, first), Some("Heading1"));
    let child = &doc.styles["Child"];
    assert_eq!(child.based_on.as_deref(), Some("Heading1"));
    assert_eq!(child.next, None);
    // Based on the default one: then it needs no name.
    let ops = doc.delete_style("Heading1").unwrap();
    run(&mut doc, &ops);
    assert_eq!(style_of(&doc, first), None);
    assert!(doc.delete_style("Normal").is_err());
    assert!(doc.delete_style("Heading1").is_err());
}

#[test]
fn a_character_style_goes_from_the_text() {
    let mut doc = sample();
    let first = doc.body()[0];
    let props = vec![CharProp::Style(Some("Strong".into()))];
    let at = Pos::new(first, 2);
    run(&mut doc, &[DocOp::FormatText { at, len: 7, props }]);
    let ops = doc.delete_style("Strong").unwrap();
    assert_eq!(ops.len(), 3, "two runs and the style");
    run(&mut doc, &ops);
    let p = doc.paragraph(first).unwrap();
    assert!(p.text.spans.iter().all(|s| s.format.style.is_none()));
}

#[test]
fn a_style_takes_the_look_of_a_paragraph() {
    let mut doc = sample();
    let first = doc.body()[0];
    let len = doc.paragraph(first).unwrap().text.len();
    let at = Pos::new(first, 0);
    run(
        &mut doc,
        &[
            DocOp::FormatText {
                at,
                len,
                props: vec![CharProp::Size(Some(40)), CharProp::Italic(Some(true))],
            },
            DocOp::FormatParagraph {
                block: first,
                props: vec![
                    ParaProp::Align(Some(Align::Center)),
                    ParaProp::Style(Some("Heading1".into())),
                ],
            },
        ],
    );
    let made = doc.style_from(first, "Centred").unwrap();
    assert_eq!(made.based_on.as_deref(), Some("Heading1"));
    assert_eq!(made.para.align, Some(Align::Center));
    assert_eq!((made.chars.size, made.chars.italic), (Some(40), Some(true)));
    // Only its second half is bold.
    assert_eq!(made.chars.bold, None);

    let look = |doc: &Doc, at: usize| {
        let c = doc.char_format(Pos::new(first, at)).unwrap();
        (c.size, c.italic, c.bold)
    };
    let was = (look(&doc, 0), look(&doc, len));
    let ops = doc.update_style_from(first).unwrap();
    run(&mut doc, &ops);
    assert_eq!((look(&doc, 0), look(&doc, len)), was);
    assert_eq!(doc.styles["Heading1"].chars.size, Some(40));
    let p = doc.paragraph(first).unwrap();
    assert_eq!(p.format.align, None);
    assert!(p.text.spans.iter().all(|s| s.format.size.is_none()));
    assert_eq!(doc.para_format(first).unwrap().align, Some(Align::Center));
}

#[test]
fn another_theme_changes_what_refers_to_it() {
    let mut doc = sample();
    let blue = Color::Theme {
        color: ThemeColor::Accent1,
        tint: None,
        shade: None,
    };
    let (name, colors) = COLOR_SETS[1];
    let (fonts, headings, text) = FONT_SETS[1];
    let mut theme = doc.theme.with_colors(name, colors);
    theme = theme.with_fonts(fonts, headings, text);
    run(&mut doc, &[DocOp::SetTheme(Box::new(theme))]);
    assert_eq!(doc.color_rgb(&blue), 0x4F81BD);
    assert_eq!(doc.theme_font(ThemeFont::MajorAscii), "Cambria");
    let at = Pos::new(doc.body()[0], 0);
    assert_eq!(doc.char_format(at).unwrap().font, "Calibri");
    // A theme of Word names the font of each script.
    doc.theme
        .minor
        .scripts
        .insert("Deva".into(), "Mangal".into());
    assert_eq!(doc.theme_font(ThemeFont::MinorBidi), "Mangal");
    doc.theme.minor.cs = "Kokila".into();
    assert_eq!(doc.theme_font(ThemeFont::MinorBidi), "Kokila");
}
