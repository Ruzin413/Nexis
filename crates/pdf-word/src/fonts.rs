//! Names and measures of fonts, and the colours that Word marks text with.

use ed_model::doc::Highlight;
use ed_pdf_read::FontRequest;

/// Names that cannot be told from the ones in the file.
const NAMES: [(&str, &str); 13] = [
    ("timesnewroman", "Times New Roman"),
    ("timesnewromanps", "Times New Roman"),
    ("times", "Times New Roman"),
    ("couriernew", "Courier New"),
    ("couriernewps", "Courier New"),
    ("courier", "Courier New"),
    ("helvetica", "Arial"),
    ("arialnarrow", "Arial Narrow"),
    ("arialunicode", "Arial Unicode MS"),
    ("lucidaconsole", "Lucida Console"),
    ("msgothic", "MS Gothic"),
    ("msmincho", "MS Mincho"),
    ("microsoftsansserif", "Microsoft Sans Serif"),
];

/// Line height and height above the baseline of common fonts, for size 1, as
/// Word uses them.
const MEASURES: [(&str, f32, f32); 29] = [
    ("Calibri", 1.2207, 0.9521),
    ("Calibri Light", 1.2207, 0.9521),
    ("Carlito", 1.2207, 0.9521),
    ("Cambria", 1.1724, 0.9502),
    ("Times New Roman", 1.1499, 0.8911),
    ("Arial", 1.1499, 0.9053),
    ("Arial Narrow", 1.1475, 0.9355),
    ("Courier New", 1.1328, 0.8325),
    ("Consolas", 1.1709, 0.9199),
    ("Verdana", 1.2153, 1.0054),
    ("Georgia", 1.1362, 0.9170),
    ("Tahoma", 1.2070, 1.0005),
    ("Segoe UI", 1.3301, 1.0791),
    ("Nirmala UI", 1.3301, 1.0791),
    ("Mangal", 1.6797, 1.2412),
    ("Kokila", 1.1528, 0.7344),
    ("Aparajita", 1.1816, 0.7568),
    ("Utsaah", 1.1191, 0.7412),
    ("Trebuchet MS", 1.1611, 0.9390),
    ("Garamond", 1.1250, 0.8618),
    ("Bookman Old Style", 1.1738, 0.9419),
    ("Century", 1.2021, 0.9858),
    ("Century Gothic", 1.2261, 1.0059),
    ("Palatino Linotype", 1.3491, 1.0498),
    ("Comic Sans MS", 1.3936, 1.1021),
    ("Constantia", 1.2207, 0.9521),
    ("Candara", 1.2207, 0.9521),
    ("Corbel", 1.2207, 0.9521),
    ("Impact", 1.2197, 1.0088),
];

/// The height of a line and the part above the baseline, for size 1.
pub fn measures(family: &str) -> (f32, f32) {
    let known = MEASURES.iter().find(|m| m.0.eq_ignore_ascii_case(family));
    known.map_or((1.2, 0.94), |m| (m.1, m.2))
}

fn squeezed(name: &str) -> String {
    let letters = name.chars().filter(|c| c.is_alphanumeric());
    letters.flat_map(char::to_lowercase).collect()
}

/// The family of a font as programs list it: one of `families` if it is
/// there.
pub fn family_name(font: &FontRequest, families: &[String]) -> String {
    let name = match font.base_font.split_once('+') {
        Some((tag, name)) if tag.len() == 6 => name,
        _ => &font.base_font,
    };
    // Bold and italic are said elsewhere, but light is a family of its own.
    let mut name = name.replace(',', "-");
    for style in [
        "BoldItalicMT",
        "BoldItalic",
        "BoldOblique",
        "BoldMT",
        "Bold",
        "ItalicMT",
        "Italic",
        "Oblique",
        "Regular",
        "Roman",
        "PSMT",
    ] {
        if let Some(rest) = name.strip_suffix(style)
            && rest.len() > 2
        {
            name = rest.trim_end_matches(['-', ' ', '_']).to_string();
        }
    }
    if name.len() > 4 && !name.ends_with(" MT") {
        name = name
            .trim_end_matches("MT")
            .trim_end_matches('-')
            .to_string();
    }
    let key = squeezed(&name);
    if let Some(family) = families.iter().find(|family| squeezed(family) == key) {
        return family.clone();
    }
    if let Some(known) = NAMES.iter().find(|known| known.0 == key) {
        return known.1.into();
    }
    if let Some(known) = MEASURES.iter().find(|known| squeezed(known.0) == key) {
        return known.0.into();
    }
    // `BookAntiqua` and `Calibri-Light`.
    let mut out = String::new();
    let mut last = ' ';
    for c in name.chars() {
        let c = if matches!(c, '-' | '_') { ' ' } else { c };
        if c.is_uppercase() && last.is_lowercase() {
            out.push(' ');
        }
        if ed_model::doc::allowed_char(c) {
            out.push(c);
        }
        last = c;
    }
    let out = out.trim();
    if out.is_empty() {
        if font.family.is_empty() {
            "Calibri".into()
        } else {
            font.family.clone()
        }
    } else {
        out.chars().take(60).collect()
    }
}

const MARKERS: [Highlight; 15] = [
    Highlight::Yellow,
    Highlight::Green,
    Highlight::Cyan,
    Highlight::Magenta,
    Highlight::Blue,
    Highlight::Red,
    Highlight::DarkBlue,
    Highlight::DarkCyan,
    Highlight::DarkGreen,
    Highlight::DarkMagenta,
    Highlight::DarkRed,
    Highlight::DarkYellow,
    Highlight::DarkGray,
    Highlight::LightGray,
    Highlight::Black,
];

/// How bright a colour is, from 0 to 1, as the eye sees it.
fn brightness(color: u32) -> f32 {
    let part = |shift: u32| {
        let value = ((color >> shift) & 255) as f32 / 255.0;
        value * value
    };
    0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0)
}

/// Whether text in one colour can be read on the other.
pub fn is_readable(text: u32, behind: u32) -> bool {
    let (a, b) = (brightness(text), brightness(behind));
    (a.max(b) + 0.05) / (a.min(b) + 0.05) > 1.6
}

/// The marker colour nearest to `behind` on which `text` can be read.
pub fn marker_behind(behind: u32, text: u32) -> Highlight {
    let far = |rgb: u32| -> u32 {
        let part = |shift: u32| ((rgb >> shift) & 255).abs_diff((behind >> shift) & 255);
        part(0).pow(2) + part(8).pow(2) + part(16).pow(2)
    };
    let all = MARKERS
        .into_iter()
        .filter_map(|marker| Some((marker, marker.rgb()?)));
    let readable = all.filter(|(_, rgb)| is_readable(text, *rgb));
    let best = readable.min_by_key(|(_, rgb)| far(*rgb));
    best.map_or(Highlight::Black, |(marker, _)| marker)
}

/// Word's marker colour for 0xRRGGBB.
pub fn highlight(color: u32) -> Option<Highlight> {
    let mut markers = MARKERS.into_iter();
    markers.find(|highlight| {
        highlight.rgb().is_some_and(|rgb| {
            let far = |shift: u32| ((rgb >> shift) & 255).abs_diff((color >> shift) & 255);
            far(0) <= 2 && far(8) <= 2 && far(16) <= 2
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn families_get_the_names_that_programs_list() {
        let name = |base_font: &str| {
            let font = FontRequest {
                family: String::new(),
                bold: false,
                italic: false,
                serif: false,
                monospace: false,
                base_font: base_font.into(),
            };
            family_name(&font, &["Noto Sans Devanagari".into()])
        };
        for (base, family) in [
            ("BCDEEE+Calibri-Light", "Calibri Light"),
            ("BCDKEE+TimesNewRomanPSMT", "Times New Roman"),
            ("BCDKEE+TimesNewRomanPS-BoldItalicMT", "Times New Roman"),
            ("ArialMT", "Arial"),
            ("Arial-BoldMT", "Arial"),
            ("ABCDEF+Calibri,Bold", "Calibri"),
            ("ABCDEF+NirmalaUI-Bold", "Nirmala UI"),
            ("NotoSansDevanagari-Regular", "Noto Sans Devanagari"),
            ("BookAntiqua", "Book Antiqua"),
            ("", "Calibri"),
        ] {
            assert_eq!(name(base), family, "{base}");
        }
    }

    #[test]
    fn white_text_gets_a_marker_that_shows_it() {
        assert!(!is_readable(0xFFFFFF, 0xF2F2F2));
        assert!(is_readable(0xFFFFFF, 0x4472C4));
        assert_eq!(marker_behind(0x000000, 0xFFFFFF), Highlight::Black);
        assert_eq!(marker_behind(0x1F2A7A, 0xFFFFFF), Highlight::DarkBlue);
        // On a light box white can only stand on something darker.
        let own = marker_behind(0xEEEEEE, 0xFFFFFF).rgb().unwrap();
        assert!(is_readable(0xFFFFFF, own));
    }

    #[test]
    fn marker_colours_are_those_of_word() {
        assert_eq!(highlight(0xFFFF00), Some(Highlight::Yellow));
        assert_eq!(highlight(0xD9D9D9), None);
    }
}
