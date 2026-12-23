//! Fancy text: the looks of letters (`w14:`) and text bent into a form.

use super::*;
use crate::props::{self, W};
use ed_model::slides::{
    Fill, Glow, GradientShape, LetterFill, LetterLook, Outline, Reflection, ShadowSetting,
};

const NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml""#;
/// As Word writes them for its text effects.
const SHADOW: &str = r#"<w14:shadow w14:blurRad="38100" w14:dist="19050" w14:dir="2700000" w14:sx="100000" w14:sy="100000" w14:kx="0" w14:ky="0" w14:algn="tl"><w14:schemeClr w14:val="dk1"><w14:alpha w14:val="60000"/></w14:schemeClr></w14:shadow>"#;
const OUTLINE: &str = r#"<w14:textOutline w14:w="12700" w14:cap="flat" w14:cmpd="sng" w14:algn="ctr"><w14:solidFill><w14:schemeClr w14:val="accent1"/></w14:solidFill><w14:prstDash w14:val="solid"/><w14:round/></w14:textOutline>"#;
const FILL: &str = r#"<w14:textFill><w14:gradFill><w14:gsLst><w14:gs w14:pos="0"><w14:srgbClr w14:val="FF0000"/></w14:gs><w14:gs w14:pos="100000"><w14:srgbClr w14:val="0000FF"><w14:alpha w14:val="100000"/></w14:srgbClr></w14:gs></w14:gsLst><w14:lin w14:ang="5400000" w14:scaled="0"/></w14:gradFill></w14:textFill>"#;

fn w() -> W {
    W("w".into())
}

fn read(inner: &str) -> CharFormat {
    let text = format!("<w:r {NS}><w:rPr>{inner}</w:rPr></w:r>");
    let mut f = props::read_rpr(&text, &w(), "").unwrap();
    f.origin = Some(text.into());
    f
}

fn write(f: &CharFormat) -> String {
    props::write_rpr(f, &w(), &Doc::new()).unwrap()
}

#[test]
fn the_looks_of_letters_are_read() {
    let f = read(&format!(
        r#"<w:b/>{SHADOW}{OUTLINE}{FILL}<w14:ligatures w14:val="none"/>"#
    ));
    assert_eq!((f.bold, f.ligatures), (Some(true), Some(false)));
    let look = f.look.as_ref().unwrap();
    let Some(ShadowSetting::On(s)) = &look.shadow else {
        panic!("{look:?}");
    };
    // The file says how much shines through.
    assert_eq!((s.alpha, s.blur, s.distance), (40_000, 38_100, 19_050));
    assert_eq!(s.direction, 2_700_000);
    let line = look.outline.as_ref().unwrap();
    let accent = Color::Theme {
        color: ThemeColor::Accent1,
        tint: None,
        shade: None,
    };
    assert_eq!(line.width, Some(12_700));
    assert_eq!(line.fill, Some(Fill::Solid(accent)));
    let Some(LetterFill::Gradient(g)) = &look.fill else {
        panic!("{look:?}");
    };
    let stops: Vec<_> = g.stops.iter().map(|s| (s.position, s.alpha)).collect();
    assert_eq!(stops, [(0, 100_000), (100_000, 0)]);
    assert_eq!(g.shape, GradientShape::Linear { angle: 5_400_000 });
    // What nobody changed stays as it was.
    assert!(write(&f).contains(SHADOW));
}

#[test]
fn another_colour_takes_the_place_of_a_gradient() {
    let glow = r#"<w14:glow w14:rad="63500"><w14:srgbClr w14:val="00FF00"/></w14:glow>"#;
    let inner =
        format!(r#"<w:color w:val="FF0000"/>{glow}{SHADOW}{FILL}<w14:numForm w14:val="lining"/>"#);
    let mut f = read(&inner);
    f.apply(&CharProp::Color(Some(Color::Rgb(0x11_22_33))));
    let out = write(&f);
    assert_eq!(
        out,
        format!(
            r#"<w:rPr><w:color w:val="112233"/>{glow}{SHADOW}<w14:numForm w14:val="lining"/></w:rPr>"#
        )
    );
    // Plain letters have no glow either.
    f.apply(&CharProp::Look(None));
    let out = write(&f);
    assert_eq!(
        out,
        r#"<w:rPr><w:color w:val="112233"/><w14:numForm w14:val="lining"/></w:rPr>"#
    );
}

/// Both as Word 16 wrote them for its own choices "Half, 4 pt" and "Glow 5 pt,
/// Accent 2".
#[test]
fn glow_and_reflection_are_written_as_word_has_them() {
    const GLOW: &str = r#"<w14:glow w14:rad="63500"><w14:schemeClr w14:val="accent2"><w14:alpha w14:val="60000"/></w14:schemeClr></w14:glow>"#;
    const MIRROR: &str = r#"<w14:reflection w14:blurRad="6350" w14:stA="60000" w14:stPos="0" w14:endA="900" w14:endPos="60000" w14:dist="29997" w14:dir="5400000" w14:fadeDir="5400000" w14:sx="100000" w14:sy="-100000" w14:kx="0" w14:ky="0" w14:algn="bl"/>"#;
    let f = read(&format!("{GLOW}{MIRROR}"));
    let look = f.look.clone().unwrap();
    assert_eq!(
        look.glow.as_ref().map(|g| (g.alpha, g.radius)),
        Some((40_000, 63_500))
    );
    let mirror = Reflection {
        blur: 6_350,
        distance: 29_997,
        alpha: 60_000,
        end_alpha: 900,
        size: 60_000,
    };
    assert_eq!(look.reflection, Some(mirror));
    let own = CharFormat {
        look: Some(look),
        ..CharFormat::default()
    };
    let out = write(&own).replace(
        r#" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml""#,
        "",
    );
    assert_eq!(out, format!("<w:rPr>{GLOW}{MIRROR}</w:rPr>"));
}

#[test]
fn looks_made_here_are_read_back() {
    let given = read(&format!("{SHADOW}{OUTLINE}{FILL}"));
    let hollow = LetterLook {
        fill: Some(LetterFill::None),
        outline: Some(Outline {
            width: Some(9_525),
            fill: Some(Fill::Solid(Color::Rgb(0x44_72C4))),
            dash: Some("dash".into()),
            ..Outline::default()
        }),
        shadow: None,
        glow: Some(Glow {
            color: Color::Theme {
                color: ThemeColor::Accent2,
                tint: None,
                shade: None,
            },
            alpha: 40_000,
            radius: 63_500,
        }),
        reflection: Some(Reflection {
            blur: 6_350,
            distance: 29_997,
            alpha: 60_000,
            end_alpha: 900,
            size: 58_000,
        }),
    };
    for look in [given.look.unwrap(), Arc::new(hollow)] {
        let f = CharFormat {
            look: Some(look.clone()),
            size: Some(72),
            ..CharFormat::default()
        };
        let out = write(&f);
        let text = out.replacen("<w:rPr>", &format!("<w:rPr {NS}>"), 1);
        let again = props::read_rpr(&text, &w(), "").unwrap();
        assert_eq!(again.look, Some(look), "{out}");
        assert_eq!(again.size, Some(72));
        // The order of the schema.
        let at = |s: &str| out.find(s).unwrap_or(usize::MAX);
        assert!(at("w:sz") < at("w14:textOutline"));
        assert!(at("w14:textOutline") < at("w14:textFill"), "{out}");
    }
}
