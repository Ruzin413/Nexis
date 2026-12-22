//! Lines around paragraphs, their colour, the language of text and the
//! version of Word a file is laid out for.

use super::*;
use crate::props::{self, W};
use crate::{settings, xml};

const NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;

fn w() -> W {
    W("w".into())
}

fn para(inner: &str) -> ParaFormat {
    let text = format!("<w:pPr {NS}>{inner}</w:pPr>");
    let mut f = props::read_ppr(&text, &w(), "").unwrap();
    f.origin = Some(text.into());
    f
}

fn line(kind: BorderLine, width: u8, space: u8, color: Option<u32>) -> PageBorder {
    PageBorder {
        line: kind,
        width,
        space,
        color,
        shadow: false,
    }
}

#[test]
fn sides_change_one_at_a_time() {
    let top = r#"<w:top w:val="thinThickSmallGap" w:sz="24" w:space="1" w:color="C00000" w:themeColor="accent2"/>"#;
    let bar = r#"<w:bar w:val="single" w:sz="4" w:space="0" w:color="auto"/>"#;
    let mut f = para(&format!(
        r#"<w:pBdr>{top}<w:left w:val="nil"/><w:bottom w:val="dotted" w:sz="4" w:space="6" w:color="auto"/>{bar}</w:pBdr><w:jc w:val="center"/>"#
    ));
    let read = **f.borders.as_ref().unwrap();
    let first = line(BorderLine::ThinThick, 24, 1, Some(0xC0_0000));
    assert_eq!(read.top, Some(BorderSide::Line(first)));
    assert_eq!(read.left, Some(BorderSide::None));
    let dots = line(BorderLine::Dotted, 4, 6, None);
    assert_eq!(read.lines(), [Some(first), None, Some(dots), None, None]);
    assert_eq!(read.right, None);

    let new = line(BorderLine::Double, 6, 4, Some(0x12_34_56));
    f.apply(&ParaProp::Borders(Some(
        ParaBorders {
            bottom: Some(BorderSide::None),
            right: Some(BorderSide::Line(new)),
            ..read
        }
        .into(),
    )));
    let out = props::write_ppr(&f, &w(), &Doc::new(), &[]).unwrap();
    assert!(
        out.contains(&format!(
            r#"<w:pBdr>{top}<w:left w:val="nil"/><w:bottom w:val="nil"/><w:right w:val="double" w:sz="6" w:space="4" w:color="123456"/>{bar}</w:pBdr><w:jc"#
        )),
        "{out}"
    );
    // The markup that is not known stays when all lines go.
    f.apply(&ParaProp::Borders(None));
    let out = props::write_ppr(&f, &w(), &Doc::new(), &[]).unwrap();
    assert!(out.contains(&format!("<w:pBdr>{bar}</w:pBdr>")), "{out}");
}

#[test]
fn a_style_gives_the_sides_nobody_changed() {
    let one = BorderSide::Line(line(BorderLine::Single, 4, 1, None));
    let style = ParaBorders::boxed(one);
    let own = ParaBorders {
        top: Some(BorderSide::None),
        ..ParaBorders::default()
    };
    let both = style.overlay(&own);
    assert_eq!(both.top, Some(BorderSide::None));
    assert_eq!((both.left, both.bottom), (Some(one), Some(one)));
}

#[test]
fn shading_is_one_colour() {
    let read = |attrs: &str| para(&format!("<w:shd {attrs}/>")).shading;
    let rgb = |c| Some(Color::Rgb(c));
    assert_eq!(
        read(r#"w:val="clear" w:color="auto" w:fill="FFF2CC""#),
        rgb(0xFF_F2CC)
    );
    // Word shows a tenth of black over white as grey.
    assert_eq!(
        read(r#"w:val="pct10" w:color="auto" w:fill="auto""#),
        rgb(0xE6_E6E6)
    );
    assert_eq!(
        read(r#"w:val="solid" w:color="FF0000" w:fill="auto""#),
        rgb(0xFF_0000)
    );
    assert_eq!(
        read(r#"w:val="clear" w:color="auto" w:fill="auto""#),
        Some(Color::Auto)
    );
    assert_eq!(read(r#"w:val="nil""#), Some(Color::Auto));
    let mut f = para(
        r#"<w:shd w:val="clear" w:color="auto" w:fill="DEEAF6" w:themeFill="accent5" w:themeFillTint="33"/>"#,
    );
    let theme = |color, tint, shade| Color::Theme { color, tint, shade };
    assert_eq!(
        f.shading,
        Some(theme(ThemeColor::Accent5, Some(0x33), None))
    );
    f.shading = Some(theme(ThemeColor::Accent1, None, Some(0xBF)));
    let mut doc = Doc::new();
    doc.theme.colors[4] = 0x44_72C4;
    let out = props::write_ppr(&f, &w(), &doc, &[]).unwrap();
    // Three quarters as light, as Word has it.
    assert!(out.contains(
        r#"<w:shd w:val="clear" w:color="auto" w:fill="2F5496" w:themeFill="accent1" w:themeFillShade="BF"/>"#
    ), "{out}");
}

#[test]
fn language_leaves_that_of_east_asia_alone() {
    let text = format!(
        r#"<w:rPr {NS}><w:noProof/><w:lang w:val="en-US" w:eastAsia="ja-JP" w:bidi="hi-IN"/></w:rPr>"#
    );
    let mut f = props::read_rpr(&text, &w(), "").unwrap();
    f.origin = Some(text.into());
    assert_eq!(f.language.as_deref(), Some("en-US"));
    assert_eq!(f.language_cs.as_deref(), Some("hi-IN"));
    assert_eq!(f.no_proof, Some(true));
    f.apply(&CharProp::Language(Some("en-GB".into())));
    f.apply(&CharProp::LanguageCs(Some("ne-NP".into())));
    f.apply(&CharProp::NoProof(None));
    let out = props::write_rpr(&f, &w(), &Doc::new()).unwrap();
    assert!(
        out.ends_with(r#"><w:lang w:val="en-GB" w:eastAsia="ja-JP" w:bidi="ne-NP"/></w:rPr>"#)
            && !out.contains("noProof"),
        "{out}"
    );
    f.apply(&CharProp::Language(None));
    f.apply(&CharProp::LanguageCs(None));
    let out = props::write_rpr(&f, &w(), &Doc::new()).unwrap();
    assert!(out.contains(r#"<w:lang w:eastAsia="ja-JP"/>"#), "{out}");
}

#[test]
fn the_version_of_word_is_read_and_set() {
    let doc = blank();
    assert_eq!((doc.compat_mode, doc.word_version()), (Some(15), 15));

    let bytes = fixture();
    let (mut doc, file) = open(&bytes).unwrap();
    assert_eq!((doc.compat_mode, doc.word_version()), (None, 12));
    doc.compat_mode = Some(15);
    let saved = file.save(&doc).unwrap();
    let (doc, file) = open(&saved).unwrap();
    assert_eq!(doc.compat_mode, Some(15));
    assert!(changed_parts(&saved, &file.save(&doc).unwrap()).is_empty());

    // Beside other settings, and changed in its place.
    let old = r#"<w:compat><w:balanceSingleByteDoubleByteWidth/><w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="14"/><w:compatSetting w:name="differentiateMultirowTableHeaders" w:uri="http://schemas.microsoft.com/office/word" w:val="1"/></w:compat>"#;
    let text = format!("<w:settings {NS}>{old}</w:settings>");
    assert_eq!(
        settings::read(&text, &w(), "").unwrap().compat_mode,
        Some(14)
    );
    let root = xml::root(&text, "").unwrap();
    let kids = xml::children(&text, &root, "").unwrap();
    let (_, edit) = settings::set_mode(&text, &kids, 15, &w(), "").unwrap();
    let props::Edit::Element(new) = edit else {
        panic!("the element is replaced");
    };
    assert_eq!(new, old.replace(r#"w:val="14""#, r#"w:val="15""#));
}
