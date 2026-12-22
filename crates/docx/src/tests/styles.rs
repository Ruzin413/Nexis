//! Styles and themes in files.

use super::*;

fn run(doc: &mut Doc, ops: Vec<DocOp>) {
    for op in ops {
        doc.apply(&op).unwrap();
    }
}

fn put(doc: &mut Doc, style: Style) {
    let id = style.id.clone();
    let style = Some(style);
    run(doc, vec![DocOp::SetStyle { id, style }]);
}

const STYLES_PART: &str = "/word/styles.xml";
const THEME_PART: &str = "/word/theme/theme1.xml";

/// Word's file with a style made, one changed, one deleted, and other
/// colours and fonts.
pub(super) fn made_here() -> Vec<u8> {
    let (mut doc, file) = open(&data_file("word.docx")).unwrap();
    let ids = paragraphs(&doc);
    let mut mine = doc
        .new_style("मेरो Note", StyleKind::Paragraph, None)
        .unwrap();
    mine.chars.color = Some(Color::Theme {
        color: ThemeColor::Accent2,
        tint: None,
        shade: Some(0xBF),
    });
    mine.chars.size = Some(28);
    mine.next = Some(mine.id.clone());
    let id = mine.id.clone();
    put(&mut doc, mine);
    let block = ids[1];
    let props = vec![ParaProp::Style(Some(id))];
    run(&mut doc, vec![DocOp::FormatParagraph { block, props }]);
    let mut heading = doc.style_named("heading 1").unwrap().clone();
    heading.chars.size = Some(60);
    put(&mut doc, heading);
    let ops = doc.delete_style("Hyperlink").unwrap();
    run(&mut doc, ops);
    let (name, colors) = COLOR_SETS[2];
    let theme = doc.theme.with_colors(name, colors);
    let theme = theme.with_fonts("Georgia", "Georgia", "Georgia");
    run(&mut doc, vec![DocOp::SetTheme(Box::new(theme))]);
    file.save(&doc).unwrap()
}

#[test]
fn styles_and_theme_are_changed_in_place() {
    let bytes = data_file("word.docx");
    let saved = made_here();
    assert_eq!(
        changed_parts(&bytes, &saved),
        ["/word/document.xml", STYLES_PART, THEME_PART]
    );
    let (doc, _) = open(&saved).unwrap();
    let mine = doc.style_named("मेरो note").unwrap();
    assert!(mine.in_gallery);
    assert_eq!(mine.next.as_ref(), Some(&mine.id));
    let second = paragraphs(&doc)[1];
    let look = doc.char_format(Pos::new(second, 0)).unwrap();
    assert_eq!((look.size, look.font.as_str()), (28, "Georgia"));
    // Grayscale's accent 2, B2B2B2, at three quarters.
    assert_eq!(look.color, Some(0x858585));
    assert!(!doc.styles.contains_key("Hyperlink"));
    assert_eq!(doc.theme.color_name, "Grayscale");
    let styles = part_text(&saved, STYLES_PART);
    assert_eq!(styles.matches(r#"w:customStyle="1""#).count(), {
        let before = part_text(&bytes, STYLES_PART);
        before.matches(r#"w:customStyle="1""#).count() + 1
    });
    // The effects of the theme are the file's.
    let effects = |t: &str| {
        let at = t.find("<a:fmtScheme").unwrap();
        t[at..].to_string()
    };
    assert_eq!(
        effects(&part_text(&saved, THEME_PART)),
        effects(&part_text(&bytes, THEME_PART))
    );
}

#[test]
fn a_theme_is_made_where_there_is_none() {
    let doc = blank();
    let saved = save_new(&doc).unwrap();
    let (mut doc, _) = open(&saved).unwrap();
    assert_eq!(doc.theme, blank().theme);
    let at = Pos::new(doc.body()[0], 0);
    let look = doc.char_format(at).unwrap();
    assert_eq!(look.font, "Carlito");
    assert_eq!(look.font_cs, "Noto Sans Devanagari");

    let mut p = Package::open(&saved).unwrap();
    p.remove_part(THEME_PART);
    let bare = p.save().unwrap();
    let (_, file) = open(&bare).unwrap();
    doc.theme = doc.theme.with_fonts("Mine", "A & B", "C");
    let (again, _) = open(&file.save(&doc).unwrap()).unwrap();
    assert_eq!(again.theme, doc.theme);
}
