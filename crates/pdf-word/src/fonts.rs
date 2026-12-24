//! Names and measures of fonts, and the colours that Word marks text with.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, RwLock};

use ed_model::doc::Highlight;
use ed_pdf_read::{FontFile, FontRequest};

use crate::Fonts;
use crate::page::Look;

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

/// Measures of other fonts, read from the files of those that are installed.
static READ: RwLock<BTreeMap<String, (f32, f32)>> = RwLock::new(BTreeMap::new());

/// Notes how high the lines of a font are.
pub fn learn(family: &str, height: f32, above: f32) {
    let is_sound = (0.5..4.0).contains(&height) && (0.3..=height).contains(&above);
    let is_known = MEASURES.iter().any(|m| m.0.eq_ignore_ascii_case(family));
    if is_sound
        && !is_known
        && let Ok(mut read) = READ.write()
    {
        read.insert(family.to_lowercase(), (height, above));
    }
}

/// The height of a line and the part above the baseline, for size 1.
pub fn measures(family: &str) -> (f32, f32) {
    let read = READ.read().ok();
    if let Some(own) = read.and_then(|read| read.get(&family.to_lowercase()).copied()) {
        return own;
    }
    let known = MEASURES.iter().find(|m| m.0.eq_ignore_ascii_case(family));
    known.map_or((1.2, 0.94), |m| (m.1, m.2))
}

fn squeezed(name: &str) -> String {
    let letters = name.chars().filter(|c| c.is_alphanumeric());
    letters.flat_map(char::to_lowercase).collect()
}

/// A font in one size and shape.
pub type Cut = (Arc<str>, i32, bool, bool);

pub fn cut_of(look: &Look) -> Cut {
    let size = (look.size * 2.0).round() as i32;
    (look.family.clone(), size, look.bold, look.italic)
}

/// Texts in fonts that others stand for, and how wide they are in the file.
#[derive(Default)]
pub struct Samples(BTreeMap<Cut, (f32, String)>);

impl Samples {
    /// Letters for a sound mean.
    const ENOUGH: usize = 3000;

    pub fn add(&mut self, look: &Look, width: f32, text: &str) {
        let own = self.0.entry(cut_of(look)).or_default();
        if own.1.len() < Self::ENOUGH {
            own.0 += width;
            own.1.push_str(text);
        }
    }

    pub fn join(&mut self, other: Samples) {
        for (cut, (width, text)) in other.0 {
            let own = self.0.entry(cut).or_default();
            if own.1.len() < Self::ENOUGH {
                own.0 += width;
                own.1 += &text;
            }
        }
    }

    /// How much further apart, in twips, the letters of each font have to
    /// stand for lines as long as those of the file.
    pub fn fits(&self, fonts: &Fonts) -> BTreeMap<Cut, i16> {
        let mut out = BTreeMap::new();
        for (cut, (width, text)) in &self.0 {
            let (family, half_points, bold, italic) = cut;
            let size = *half_points as f32 / 2.0;
            let count = text.chars().count();
            let own = fonts(&installed(family, *bold, *italic));
            let own = own.and_then(|file| ed_pdf_read::text_width(&file, text));
            let Some((own, _)) = own.filter(|_| count >= 8) else {
                continue;
            };
            let most = size * 20.0 * 0.16;
            let apart = (width - own * size) / count as f32 * 20.0;
            let apart = apart.clamp(-most, most).floor() as i16;
            if apart != 0 {
                out.insert(cut.clone(), apart);
            }
        }
        out
    }
}

/// The widths of letters in the fonts that are there, as they are asked for.
pub struct Rulers {
    fonts: Fonts,
    files: BTreeMap<(Arc<str>, bool, bool), Ruler>,
}

struct Ruler {
    file: Option<FontFile>,
    widths: HashMap<char, Option<f32>>,
}

impl Rulers {
    pub fn new(fonts: Fonts) -> Self {
        Self {
            fonts,
            files: BTreeMap::new(),
        }
    }

    /// How wide a letter is in points. `None` if that cannot be told.
    pub fn width(&mut self, look: &Look, c: char) -> Option<f32> {
        let key = (look.family.clone(), look.bold, look.italic);
        let fonts = &self.fonts;
        let ruler = self.files.entry(key).or_insert_with(|| Ruler {
            file: fonts(&installed(&look.family, look.bold, look.italic)),
            widths: HashMap::new(),
        });
        let file = ruler.file.as_ref()?;
        let own = ruler.widths.entry(c).or_insert_with(|| {
            let mut buffer = [0; 4];
            let text = c.encode_utf8(&mut buffer);
            ed_pdf_read::text_width(file, text).map(|(width, _)| width)
        });
        own.map(|width| width * look.size)
    }
}

/// The request for a font that is there.
pub fn installed(family: &str, bold: bool, italic: bool) -> FontRequest {
    FontRequest {
        family: family.into(),
        bold,
        italic,
        serif: false,
        monospace: false,
        base_font: family.into(),
    }
}

/// Fonts of other makers and what stands for them, by how their names start.
/// The first one that is there is taken.
const STAND_INS: [(&str, &[&str]); 52] = [
    // TeX: signs and letters of formulas before text.
    ("cmsy", &["Cambria Math"]),
    ("cmbsy", &["Cambria Math"]),
    ("cmmi", &["Cambria Math"]),
    ("cmex", &["Cambria Math"]),
    ("msam", &["Cambria Math"]),
    ("msbm", &["Cambria Math"]),
    ("mathematicalpi", &["Cambria Math"]),
    ("cmtt", &["Courier New"]),
    ("sftt", &["Courier New"]),
    ("lmmono", &["Courier New"]),
    ("lmtt", &["Courier New"]),
    ("cmss", &["Arial"]),
    ("sfss", &["Arial"]),
    ("lmsans", &["Arial"]),
    ("lmss", &["Arial"]),
    ("cmr", &["Cambria", "Times New Roman"]),
    ("cmbx", &["Cambria", "Times New Roman"]),
    ("cmti", &["Cambria", "Times New Roman"]),
    ("cmsl", &["Cambria", "Times New Roman"]),
    ("cmcsc", &["Cambria", "Times New Roman"]),
    ("cmu", &["Cambria", "Times New Roman"]),
    ("sfrm", &["Cambria", "Times New Roman"]),
    ("sfbx", &["Cambria", "Times New Roman"]),
    ("sfti", &["Cambria", "Times New Roman"]),
    ("lmroman", &["Cambria", "Times New Roman"]),
    ("lmr", &["Cambria", "Times New Roman"]),
    ("nimbusrom", &["Times New Roman"]),
    ("times", &["Times New Roman"]),
    ("tinos", &["Times New Roman"]),
    ("texgyretermes", &["Times New Roman"]),
    ("liberationserif", &["Times New Roman"]),
    ("freeserif", &["Times New Roman"]),
    ("stix", &["Times New Roman"]),
    ("nimbussan", &["Arial"]),
    ("helvetica", &["Arial"]),
    ("texgyreheros", &["Arial"]),
    ("liberationsans", &["Arial"]),
    ("arimo", &["Arial"]),
    ("freesans", &["Arial"]),
    ("nimbusmon", &["Courier New"]),
    ("courier", &["Courier New"]),
    ("liberationmono", &["Courier New"]),
    ("cousine", &["Courier New"]),
    ("freemono", &["Courier New"]),
    ("carlito", &["Calibri"]),
    ("caladea", &["Cambria"]),
    ("notosansdevanagari", &["Nirmala UI", "Mangal"]),
    ("notoserifdevanagari", &["Nirmala UI", "Mangal"]),
    ("lohitdevanagari", &["Nirmala UI", "Mangal"]),
    (
        "franklingothic",
        &["Franklin Gothic Book", "Franklin Gothic Medium", "Arial"],
    ),
    (
        "itcfranklingothic",
        &["Franklin Gothic Book", "Franklin Gothic Medium", "Arial"],
    ),
    ("futura", &["Century Gothic", "Arial"]),
];

/// A font as the document names it.
#[derive(Clone, Debug, PartialEq)]
pub struct Named {
    pub family: String,
    pub bold: bool,
    pub italic: bool,
    /// Another font than the one of the file, whose letters may be wider.
    pub is_other: bool,
}

/// The parts of a name such as `BdCnIt` or `Semibold-Italic`.
fn words_of(name: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut was_lower = false;
    for c in name.chars() {
        if !c.is_alphabetic() {
            was_lower = false;
            out.push(String::new());
            continue;
        }
        if out.is_empty() || c.is_uppercase() && was_lower {
            out.push(String::new());
        }
        was_lower = c.is_lowercase();
        if let Some(word) = out.last_mut() {
            word.extend(c.to_lowercase());
        }
    }
    out.retain(|word| !word.is_empty());
    out
}

/// What to call a font, by its name and what the file says about it.
/// `families` are the ones that are there; without any only names are changed.
pub fn named(font: &FontRequest, families: &[String]) -> Named {
    let name = match font.base_font.split_once('+') {
        Some((tag, name)) if tag.len() == 6 => name,
        _ => &font.base_font,
    };
    let key = squeezed(name);
    let starts = |parts: &[&str]| parts.iter().any(|part| key.starts_with(part));
    let words = words_of(name);
    let has = |parts: &[&str]| words.iter().any(|word| parts.contains(&word.as_str()));
    let is_tex = key.ends_with(|c: char| c.is_ascii_digit());
    let bold = font.bold
        || has(&[
            "bold",
            "bd",
            "black",
            "blk",
            "heavy",
            "hv",
            "demi",
            "dm",
            "semibold",
            "demibold",
            "sb",
            "extrabold",
            "ultra",
        ])
        || starts(&["nimbus"]) && (has(&["medi"]) || key.contains("medi"))
        || is_tex && starts(&["cmbx", "cmmib", "cmbsy", "sfbx", "cmssbx", "cmb1"]);
    let italic = font.italic
        || has(&[
            "italic", "ital", "it", "oblique", "obl", "slanted", "kursiv",
        ])
        || is_tex && starts(&["cmti", "cmmi", "cmsl", "sfti", "cmbxti"]);
    let family = family_name(font, families);
    let there = |family: &str| families.iter().find(|own| own.eq_ignore_ascii_case(family));
    let as_named = |family: String, is_other: bool| Named {
        family,
        bold,
        italic,
        is_other,
    };
    if there(&family).is_some() {
        return as_named(family, false);
    }
    let known = STAND_INS.iter().find(|(start, _)| key.starts_with(start));
    let is_narrow = has(&[
        "cn",
        "cond",
        "condensed",
        "narrow",
        "cm",
        "compressed",
        "blkcn",
        "bdcn",
    ]);
    if let Some((_, others)) = known {
        if is_narrow && others.contains(&"Arial") && there("Arial Narrow").is_some() {
            return as_named("Arial Narrow".into(), true);
        }
        let own = others.iter().find(|own| there(own).is_some());
        return as_named(own.unwrap_or(&others[0]).to_string(), true);
    }
    if families.is_empty() {
        return as_named(family, false);
    }
    let usual = if key.contains("devanagari") {
        "Nirmala UI"
    } else if font.monospace {
        "Courier New"
    } else if font.serif {
        "Times New Roman"
    } else if is_narrow && there("Arial Narrow").is_some() {
        "Arial Narrow"
    } else {
        "Arial"
    };
    match there(usual) {
        Some(usual) => as_named(usual.clone(), true),
        None => as_named(family, false),
    }
}

/// Whether formulas are written with it.
pub fn is_formula_font(base_font: &str) -> bool {
    let name = base_font
        .split_once('+')
        .map_or(base_font, |(_, name)| name);
    let key = squeezed(name);
    [
        "cmsy",
        "cmbsy",
        "cmmi",
        "cmex",
        "msam",
        "msbm",
        "cambriamath",
        "stixmath",
    ]
    .iter()
    .any(|start| key.starts_with(start))
}

/// The family of a font as programs list it: one of `families` if it is
/// there.
fn family_name(font: &FontRequest, families: &[String]) -> String {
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
    fn fonts_of_print_shops_and_tex_get_a_stand_in() {
        let there: Vec<String> = [
            "Arial",
            "Arial Narrow",
            "Times New Roman",
            "Courier New",
            "Cambria",
            "Cambria Math",
            "Calibri",
        ]
        .map(String::from)
        .into();
        for (base, family, bold, italic) in [
            ("NimbusRomNo9L-Regu", "Times New Roman", false, false),
            ("NimbusRomNo9L-Medi", "Times New Roman", true, false),
            ("NimbusRomNo9L-ReguItal", "Times New Roman", false, true),
            ("NimbusRomNo9L-MediItal", "Times New Roman", true, true),
            ("NimbusSanL-Bold", "Arial", true, false),
            ("NimbusMonL-Regu", "Courier New", false, false),
            ("HelveticaNeueLTStd-Bd", "Arial", true, false),
            ("HelveticaNeueLTStd-BdIt", "Arial", true, true),
            ("HelveticaNeueLTStd-BlkCn", "Arial Narrow", true, false),
            ("HelveticaNeueLTStd-Roman", "Arial", false, false),
            ("ABCDEF+CMR10", "Cambria", false, false),
            ("CMBX12", "Cambria", true, false),
            ("CMTI10", "Cambria", false, true),
            ("CMTT10", "Courier New", false, false),
            ("CMSY10", "Cambria Math", false, false),
            ("CMMI7", "Cambria Math", false, true),
            ("LMRoman10-Bold", "Cambria", true, false),
            ("Raleway-Medium", "Arial", false, false),
            ("Calibri-Bold", "Calibri", true, false),
            ("MediumTitle", "Arial", false, false),
        ] {
            let font = FontRequest {
                family: String::new(),
                bold: false,
                italic: false,
                serif: false,
                monospace: false,
                base_font: base.into(),
            };
            let own = named(&font, &there);
            assert_eq!(
                (own.family.as_str(), own.bold, own.italic),
                (family, bold, italic),
                "{base}"
            );
        }
    }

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
