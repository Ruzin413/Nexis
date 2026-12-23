//! Colors with changes.

use std::collections::HashMap;

use ed_model::doc::{Color, Theme};
use ed_model::slides::{ColorMap, resolve_rgb};

use super::{Ctx, color_xml, read_color};

#[test]
fn tint_and_shade_mix_in_linear_light() {
    let theme = Theme::default();
    let slides = HashMap::new();
    let ctx = Ctx {
        theme: &theme,
        map: Default::default(),
        rels: &[],
        part: "",
        slides: &slides,
    };
    // The bands of PowerPoint's table style in its blue: what it shows.
    for (tint, rgb) in [(40_000, 0xCFD5EA), (20_000, 0xE9EBF5)] {
        let color = format!(r#"<a:srgbClr val="4472C4"><a:tint val="{tint}"/></a:srgbClr>"#);
        assert_eq!(read_color(&color, &ctx), Some(Color::Rgb(rgb)));
    }
    // Half the light of white, as sRGB has it.
    let gray = r#"<a:srgbClr val="FFFFFF"><a:shade val="50000"/></a:srgbClr>"#;
    assert_eq!(read_color(gray, &ctx), Some(Color::Rgb(0xBCBCBC)));
}

#[test]
fn a_mixed_color_follows_the_theme() {
    // The gray of subtitles in PowerPoint's own templates.
    let gray = r#"<a:schemeClr val="tx1"><a:tint val="75000"/></a:schemeClr>"#;
    let mut theme = Theme::default();
    theme.colors[0] = 0;
    let slides = HashMap::new();
    let ctx = Ctx {
        theme: &theme,
        map: Default::default(),
        rels: &[],
        part: "",
        slides: &slides,
    };
    let color = read_color(gray, &ctx).unwrap();
    assert_eq!(color_xml(&color), gray);
    // A quarter of the light of white is 137 in sRGB: PowerPoint's 898989.
    let rgb = |theme: &Theme| resolve_rgb(theme, ColorMap::default(), &color);
    assert_eq!(rgb(&theme), 0x898989);
    // The same share of white in the light of 10, 2A and 43.
    let mut other = theme.clone();
    other.colors[0] = 0x102A43;
    assert_eq!(rgb(&other), 0x8A8D93);
}
