//! Colors with changes.

use std::collections::HashMap;

use ed_model::doc::{Color, Theme};

use super::{Ctx, read_color};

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
