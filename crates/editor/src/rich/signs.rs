//! Signs from fonts that have them in the places of letters, such as Symbol
//! and Wingdings: bullets, and those of Word's Insert Symbol.

use ed_model::doc::{Doc, NumFormat, Opaque, ParaFormat, bullet_char};
use ed_text::{RunStyle, Shaper};

use super::runs::{FontCache, level_font};

/// Fonts that have signs in the places of letters.
pub fn is_sign_font(name: &str) -> bool {
    [
        "Symbol",
        "Wingdings",
        "Wingdings 2",
        "Wingdings 3",
        "Webdings",
    ]
    .iter()
    .any(|n| n.eq_ignore_ascii_case(name))
}

/// Whether text in the font `name` is signs, and they can be drawn. If not,
/// [`bullet_char`] has others like them.
pub fn has_signs<S: Shaper>(shaper: &S, fonts: &mut FontCache, name: &str) -> bool {
    is_sign_font(name) && !fonts.get(shaper, name).substituted
}

/// The bullet of a paragraph as its file has it, when its font of signs is
/// there to draw it with.
pub(crate) fn sign_label<S: Shaper>(
    doc: &Doc,
    shaper: &S,
    fonts: &mut FontCache,
    resolved: &ParaFormat,
) -> Option<String> {
    let level = doc.list_level(resolved.list?, resolved.list_level.unwrap_or(0))?;
    let bullet = level.format == NumFormat::Bullet;
    let name = level_font(doc, resolved).filter(|_| bullet)?;
    has_signs(shaper, fonts, &name).then(|| level.text.clone())
}

/// The kind of a sign put in with Word's Insert Symbol.
pub(super) const SYMBOL: &str = "symbol";

/// Such a sign and the style to draw it in: its markup has the font.
pub(super) fn inserted<S: Shaper>(
    shaper: &S,
    fonts: &mut FontCache,
    sign: &Opaque,
    mut style: RunStyle,
) -> (String, RunStyle) {
    let name = sign.raw.split_once(":font=\"").map(|(_, rest)| rest);
    let name = name.and_then(|rest| rest.split_once('"')).map(|(n, _)| n);
    let name = name.unwrap_or_default();
    if is_sign_font(name) && !has_signs(shaper, fonts, name) {
        return (sign.text.chars().map(bullet_char).collect(), style);
    }
    if !name.is_empty() {
        style.family = fonts.get(shaper, name).family;
    }
    (sign.text.clone(), style)
}

#[cfg(test)]
mod tests {
    use ed_text::TextShaper;

    use super::*;

    #[test]
    fn inserted_signs_are_drawn_with_others_like_them() {
        // The tick as Word writes it. The fonts of the tests have no Wingdings.
        let shaper = TextShaper::bundled().unwrap();
        let mut fonts = FontCache::default();
        let mut shown = |font: &str, sign: &str| {
            let sign = Opaque {
                kind: SYMBOL.into(),
                text: sign.into(),
                raw: format!(r#"<w:sym w:font="{font}" w:char="F0FC"/>"#).into(),
            };
            inserted(&shaper, &mut fonts, &sign, RunStyle::new(16.0)).0
        };
        assert_eq!(shown("Wingdings", "\u{F0FC}"), "✓");
        assert_eq!(shown("Carlito", "é"), "é");
    }
}
