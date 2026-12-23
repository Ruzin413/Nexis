//! The fonts that come with the program where those of Office are missing:
//! as wide, as high, and with the same line breaks.

use std::sync::Arc;

use ed_text::{
    ALWAYS, Catalogue, FontId, FontStore, PACKED, RunStyle, ShapedText, Shaper, StyledRun,
    TextShaper, own_faces,
};
use skrifa::{Font, GlyphId};

/// A PC without any font.
fn bare() -> TextShaper {
    let store = FontStore::bundled().unwrap();
    store.set_installed(Catalogue::default());
    TextShaper::with(Arc::new(store))
}

fn set(
    shaper: &TextShaper,
    name: &str,
    bold: bool,
    italic: bool,
    size: f32,
    t: &str,
) -> ShapedText {
    let style = RunStyle {
        family: shaper.match_font(name).family,
        bold,
        italic,
        // As in a new document of Word.
        kern: false,
        ligatures: false,
        ..RunStyle::new(size)
    };
    shaper.shape_runs(
        t,
        &[StyledRun {
            len: t.len(),
            style,
        }],
    )
}

/// Letters whose width is another one, all of them rare.
fn differ(name: &str, bold: bool, italic: bool) -> &'static str {
    match (name, bold, italic) {
        ("Georgia", _, false) => "µ¸",
        ("Georgia", false, true) => "µ¸¼½¾ÓÖ",
        ("Georgia", true, true) => "¢µ¸¼½¾ÌÍÎ",
        ("Cambria", false, true) => "\u{AD}",
        ("Cambria", true, true) => "$`¨\u{AD}¯´·¸¼¾Ð",
        _ => "",
    }
}

#[test]
fn letters_and_lines_have_the_size_of_the_real_fonts() {
    let shaper = bare();
    let mut rows = 0;
    let table = include_str!("data/widths.txt").lines();
    for row in table.filter(|l| !l.starts_with('#')) {
        let parts: Vec<&str> = row.split('\t').collect();
        let (name, bold, italic) = (parts[0], parts[1] == "1", parts[2] == "1");
        let number = |i: usize| parts[i].parse::<f32>().unwrap();
        let em = number(3);
        let found = shaper.match_font(name);
        assert!(found.substituted && found.metric_compatible, "{name}");
        let line = set(&shaper, name, bold, italic, 1.0, "x");
        for (ours, real) in [(line.ascent, number(4)), (line.descent, number(5))] {
            assert!((ours - real / em).abs() < 0.0006, "{name}: {ours} {real}");
        }
        let origin = shaper.fonts().origin(line.glyphs[0].font).unwrap();
        assert!(!origin.installed);
        assert_eq!((origin.weight == 700, origin.italic), (bold, italic));
        let font = Font::new(origin.bytes.as_ref().to_vec(), 0).unwrap();
        let ours = f32::from(font.metrics().units_per_em);
        let chars = ('\u{20}'..='\u{7E}').chain('\u{A0}'..='\u{FF}');
        let widths: Vec<f32> = parts[6].split(' ').map(|w| w.parse().unwrap()).collect();
        assert_eq!(widths.len(), 191);
        let other: String = chars
            .zip(widths)
            .filter(|(c, real)| {
                let glyph = font.charmap().map_unicode(*c).unwrap_or(GlyphId::new(0));
                let width = font.glyph_metrics().h_advance(glyph) / ours;
                (width - real / em).abs() > 0.0006
            })
            .map(|(c, _)| c)
            .collect();
        assert_eq!(other, differ(name, bold, italic), "{name} {bold} {italic}");
        rows += 1;
    }
    assert_eq!(rows, 20);
}

/// The paragraphs of `crates/docx/tests/data/twins.docx`: where Word began new
/// lines, on a PC with the real fonts, in characters.
#[test]
fn lines_break_where_word_breaks_them() {
    const TEXT: &str = "The quick brown fox jumps over 13 lazy dogs, while Zoë and André pay £45 for a café crème at 7:30. Every line of this paragraph must end with the same word as in Word, whether the PC has the font or only its twin; so it is long enough for a few lines (about four), with WAVES of capitals, “quotes” – dashes – and 1,234,567.89 numbers.";
    /// Between the margins, 6.5 inches in points.
    const ROOM: f32 = 468.0;
    let word: [(&str, bool, bool, &[usize]); 12] = [
        ("Times New Roman", false, false, &[86, 179, 275]),
        ("Times New Roman", true, false, &[82, 173, 268]),
        ("Times New Roman", false, true, &[90, 185, 282]),
        ("Times New Roman", true, true, &[86, 179, 275]),
        ("Arial", false, false, &[86, 169, 258]),
        ("Arial", true, false, &[80, 158, 242, 320]),
        ("Courier New", false, false, &[64, 126, 189, 254, 313]),
        ("Courier New", true, false, &[64, 126, 189, 254, 313]),
        ("Georgia", false, false, &[86, 171, 260]),
        ("Georgia", true, false, &[74, 151, 229, 298]),
        // Word has 274: it lets a comma stand 0.32 points out of the line. By
        // the widths of the real Cambria the word goes to the next line.
        ("Cambria", false, false, &[88, 177, 267]),
        ("Cambria", true, false, &[82, 168, 254, 335]),
    ];
    let shaper = bare();
    for (name, bold, italic, lines) in word {
        let text = format!("{name}. {TEXT}");
        let (mut start, mut last, mut ours) = (0, 0, Vec::new());
        for end in shaper.line_breaks(&text) {
            let line = text[start..end].trim_end();
            if set(&shaper, name, bold, italic, 12.0, line).width > ROOM {
                ours.push(text[..last].chars().count());
                start = last;
            }
            last = end;
        }
        assert_eq!(ours, lines, "{name} {bold} {italic}");
    }
}

#[test]
fn other_names_of_the_same_fonts_have_the_twin_too() {
    let shaper = bare();
    for (name, twin) in [
        ("Arial MT", "Liberation Sans"),
        ("Helvetica", "Liberation Sans"),
        ("times new roman", "Liberation Serif"),
        ("TimesNewRomanPSMT", "Liberation Serif"),
        ("Times", "Liberation Serif"),
        ("Courier", "Liberation Mono"),
        ("CourierNewPSMT", "Liberation Mono"),
        ("Cambria Math", "Caladea"),
        ("Calibri", "Carlito"),
    ] {
        let found = shaper.match_font(name);
        assert!(found.substituted && found.metric_compatible, "{name}");
        assert_eq!(shaper.fonts().family_name(found.family).unwrap(), twin);
    }
    for name in ALWAYS {
        assert!(shaper.match_font(name).metric_compatible, "{name}");
    }
    // By its own name it is no stand-in.
    assert!(!shaper.match_font("STIX Two Math").substituted);
    assert!(!shaper.match_font("Zyx").metric_compatible);
}

#[test]
fn a_twin_is_read_when_it_is_needed() {
    let shaper = bare();
    let fonts = shaper.fonts();
    let before = fonts.len();
    let family = shaper.match_font("Georgia").family;
    assert_eq!(fonts.len(), before);
    let bold = fonts.face(family, true, false).unwrap();
    assert_eq!(fonts.len(), before + 1);
    assert_eq!(fonts.face(family, true, false), Some(bold));
    assert_eq!(bold, FontId(before as u32));
    // One without a bold face has the same for both.
    let math = shaper.match_font("STIX Two Math").family;
    let plain = fonts.face(math, false, false);
    assert_eq!(fonts.face(math, true, false), plain);
    assert_eq!(fonts.len(), before + 2);
}

/// The one of the PC wins, also when it comes later.
#[test]
fn the_real_font_wins() {
    let folder = std::env::temp_dir().join(format!("nexis-twins-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let real = FontStore::bundled().unwrap();
    let real = real.renamed(FontId(0), "Times New Roman").unwrap();
    std::fs::write(folder.join("times.ttf"), real).unwrap();
    let found = Catalogue::scan(std::slice::from_ref(&folder), &Catalogue::default());
    let shaper = bare();
    assert!(shaper.match_font("Times New Roman").substituted);
    assert!(shaper.fonts().set_installed(found));
    let origin = |name: &str| {
        let shaped = set(&shaper, name, false, false, 1.0, "x");
        shaper.fonts().origin(shaped.glyphs[0].font).unwrap()
    };
    for name in ["Times New Roman", "TimesNewRomanPSMT", "Times"] {
        let origin = origin(name);
        assert!(origin.installed, "{name}");
        assert_eq!(origin.family, "Times New Roman");
    }
    assert!(!shaper.match_font("Times New Roman").substituted);
    assert_eq!(origin("Arial").family, "Liberation Sans");
    std::fs::remove_dir_all(&folder).unwrap();
}

/// The rows of a sheet in Georgia have to be as high as in Excel, so they go by
/// the heights of Georgia, not by those that Gelasio has of its own.
#[test]
fn rows_of_a_sheet_go_by_the_real_font() {
    let shaper = bare();
    let family = shaper.match_font("Georgia").family;
    let font = shaper.fonts().face(family, false, false).unwrap();
    // 1878 and 449 of 2048 for letters of 15 pixels.
    assert_eq!(shaper.fonts().screen_line(font, 15), Some((14.0, 3.0)));
}

#[test]
fn signs_come_from_the_font_for_equations() {
    let shaper = bare();
    let text = set(&shaper, "Times New Roman", false, false, 1.0, "x ⟹ 𝑥 नेपाली");
    assert!(text.glyphs.iter().all(|g| g.id != 0));
    let families = |c: char| {
        let at = "x ⟹ 𝑥 नेपाली".find(c).unwrap();
        let cluster = text.clusters.iter().find(|k| k.text.start == at).unwrap();
        let font = text.glyphs[cluster.glyphs.start].font;
        shaper.fonts().origin(font).unwrap().family
    };
    assert_eq!(families('x'), "Liberation Serif");
    assert_eq!(families('⟹'), "STIX Two Math");
    assert_eq!(families('𝑥'), "STIX Two Math");
    assert_eq!(families('न'), "Noto Sans Devanagari");
}

#[test]
fn each_packed_file_is_the_face_it_is_said_to_be() {
    use skrifa::raw::types::NameId;
    for face in &PACKED {
        let font = Font::new(face.data, 0).unwrap();
        let names = font.names();
        let name = |id| -> String {
            let name = names.get(id).unwrap().english_or_first().unwrap();
            name.name().chars().collect()
        };
        assert_eq!(name(NameId::FAMILY_NAME), face.family);
        let style = match (face.bold, face.italic) {
            (false, false) => "Regular",
            (true, false) => "Bold",
            (false, true) => "Italic",
            (true, true) => "Bold Italic",
        };
        // Caladea calls its bold italic so only in the newer of the two names.
        let newer = names.get(NameId::TYPOGRAPHIC_SUBFAMILY_NAME);
        let id = match newer.and_then(|n| n.english_or_first()) {
            Some(_) => NameId::TYPOGRAPHIC_SUBFAMILY_NAME,
            None => NameId::SUBFAMILY_NAME,
        };
        assert_eq!(name(id), style, "{}", face.family);
    }
    assert_eq!(own_faces("gelasio").count(), 4);
    // The slanted ones of Devanagari are not files.
    assert_eq!(own_faces("Noto Sans Devanagari").count(), 2);
}
