//! The fonts of bullets.

use ed_model::doc::{Color, FontRef, ThemeColor, ThemeFont};
use ed_model::slides::{Bullet, BulletColor, BulletFont, SlideParaProp};

use super::{read_ppr, write_ppr};

/// As PowerPoint writes a square bullet and a number.
const SQUARE: &str = r#"<a:pPr marL="285750" indent="-285750"><a:buFont typeface="Wingdings" panose="05000000000000000000" pitchFamily="2" charset="2"/><a:buChar char="§"/></a:pPr>"#;
const NUMBER: &str =
    r#"<a:pPr><a:buFont typeface="+mj-lt"/><a:buAutoNum type="arabicPeriod"/></a:pPr>"#;

#[test]
fn bullets_have_a_font() {
    let f = read_ppr(SQUARE);
    let wingdings = BulletFont::Named(FontRef::Name("Wingdings".into()));
    assert_eq!(f.bullet, Some(Bullet::Char("§".into())));
    assert_eq!(f.bullet_font, Some(wingdings));
    assert_eq!(write_ppr("a:pPr", &f, None).unwrap(), SQUARE);
    let major = BulletFont::Named(FontRef::Theme(ThemeFont::MajorAscii));
    assert_eq!(read_ppr(NUMBER).bullet_font, Some(major));
    let plain = read_ppr("<a:pPr><a:buFontTx/></a:pPr>");
    assert_eq!(plain.bullet_font, Some(BulletFont::OfText));
}

#[test]
fn another_bullet_is_not_in_the_font_of_the_old_one() {
    let mut f = read_ppr(SQUARE);
    f.apply(&SlideParaProp::Bullet(Some(Bullet::Char("•".into()))));
    assert_eq!(
        write_ppr("a:pPr", &f, None).unwrap(),
        r#"<a:pPr marL="285750" indent="-285750"><a:buFontTx/><a:buChar char="•"/></a:pPr>"#
    );
}

#[test]
fn bullets_have_a_color() {
    let accent =
        r#"<a:pPr><a:buClr><a:schemeClr val="accent2"/></a:buClr><a:buChar char="•"/></a:pPr>"#;
    let mut f = read_ppr(accent);
    let color = Color::Theme {
        color: ThemeColor::Accent2,
        tint: None,
        shade: None,
    };
    assert_eq!(f.bullet_color, Some(BulletColor::Of(color)));
    assert_eq!(write_ppr("a:pPr", &f, None).unwrap(), accent);
    // Another sign keeps it.
    f.apply(&SlideParaProp::Bullet(Some(Bullet::Char("-".into()))));
    let new = write_ppr("a:pPr", &f, None).unwrap();
    assert!(
        new.contains(r#"<a:buClr><a:schemeClr val="accent2"/></a:buClr>"#),
        "{new}"
    );
    let plain = read_ppr("<a:pPr><a:buClrTx/></a:pPr>");
    assert_eq!(plain.bullet_color, Some(BulletColor::OfText));
}
