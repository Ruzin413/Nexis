//! Fonts of the PC, made here from the bundled ones, so that the results do
//! not depend on what is installed.

use std::path::PathBuf;
use std::sync::Arc;

use ed_text::{BUNDLED, Catalogue, FontId, FontStore, RunStyle, ShapedText, Shaper, TextShaper};
use ed_text::{FontHint, SYNTHETIC_SLANT, StyledRun};

/// A folder of fonts that is gone after the test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let name = format!("nexis-fonts-{}-{name}", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn with(self, file: &str, data: &[u8]) -> Self {
        std::fs::write(self.0.join(file), data).unwrap();
        self
    }

    fn catalogue(&self) -> Catalogue {
        Catalogue::scan(std::slice::from_ref(&self.0), &Catalogue::default())
    }

    fn shaper(&self) -> TextShaper {
        let store = Arc::new(FontStore::bundled().unwrap());
        store.set_installed(self.catalogue());
        TextShaper::with(store)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Bundled face `i` under another name.
fn named(i: u32, name: &str) -> Vec<u8> {
    FontStore::bundled()
        .unwrap()
        .renamed(FontId(i), name)
        .unwrap()
}

/// Writes numbers of two bytes into a table.
fn patch(font: &mut [u8], table: &[u8; 4], values: &[(usize, i16)]) {
    let at = |b: &[u8], i: usize| u32::from_be_bytes(b[i..i + 4].try_into().unwrap()) as usize;
    let count = usize::from(u16::from_be_bytes([font[4], font[5]]));
    let entry = (0..count)
        .map(|i| 12 + 16 * i)
        .find(|&e| &font[e..e + 4] == table)
        .unwrap();
    let start = at(font, entry + 8);
    for (offset, value) in values {
        font[start + offset..][..2].copy_from_slice(&value.to_be_bytes());
    }
}

/// Sets the heights in `OS/2` and `hhea`: ascent, descent and, of `hhea`,
/// the gap.
fn heights(font: &mut [u8], win: (i16, i16), hhea: (i16, i16, i16)) {
    // Without the bit for the typographic heights.
    patch(font, b"OS/2", &[(62, 0x40), (74, win.0), (76, win.1)]);
    patch(font, b"hhea", &[(4, hhea.0), (6, -hhea.1), (8, hhea.2)]);
}

fn set(shaper: &TextShaper, name: &str, bold: bool, italic: bool, text: &str) -> ShapedText {
    let found = shaper.match_font(name);
    assert!(!found.substituted, "{name} is not there");
    let style = RunStyle {
        family: found.family,
        bold,
        italic,
        ..RunStyle::new(1.0)
    };
    let len = text.len();
    shaper.shape_runs(text, &[StyledRun { len, style }])
}

fn near(a: f32, b: f32) {
    assert!((a - b).abs() < 1e-4, "{a} is not {b}");
}

#[test]
fn a_font_of_the_pc_is_read_when_it_is_needed() {
    let folder = Folder::new("read").with("a.ttf", &named(0, "Somebody's Sans"));
    let shaper = folder.shaper();
    let before = shaper.fonts().len();
    assert!(shaper.match_font("Nobody's Sans").substituted);
    assert_eq!(shaper.fonts().len(), before);
    let own = set(&shaper, "SOMEBODY'S sans", false, false, "Office");
    assert_eq!(shaper.fonts().len(), before + 1);
    let origin = shaper.fonts().origin(own.glyphs[0].font).unwrap();
    assert_eq!(origin.family, "Somebody's Sans");
    assert!(origin.installed);
    // It is Carlito under another name.
    near(
        own.width,
        set(&shaper, "Carlito", false, false, "Office").width,
    );
}

/// The line of Arial at 1 point is 1.1499 high in Word, that of MS Gothic
/// 1.2969, measured in PDF files Word made.
#[test]
fn lines_are_as_high_as_in_word() {
    let mut arial = named(0, "Like Arial");
    heights(&mut arial, (1854, 434), (1854, 434, 67));
    patch(&mut arial, b"OS/2", &[(80, 0)]);
    let mut gothic = named(0, "Like Gothic");
    heights(&mut gothic, (220, 36), (220, 36, 0));
    patch(&mut gothic, b"head", &[(18, 256)]);
    // The upper half of the first number for code pages: Japanese.
    patch(&mut gothic, b"OS/2", &[(78, 2)]);
    let folder = Folder::new("heights")
        .with("arial.ttf", &arial)
        .with("gothic.ttf", &gothic);
    let shaper = folder.shaper();
    let line = set(&shaper, "Like Arial", false, false, "x");
    near(line.ascent + line.descent, 2355.0 / 2048.0);
    near(line.descent, 434.0 / 2048.0);
    let line = set(&shaper, "Like Gothic", false, false, "x");
    near(line.ascent + line.descent, 332.0 / 256.0);
    near(line.descent, 74.0 / 256.0);
}

#[test]
fn a_family_without_bold_and_italic_gets_them_made() {
    let folder = Folder::new("made").with("a.ttf", &named(0, "Only Regular"));
    let shaper = folder.shaper();
    let plain = set(&shaper, "Only Regular", false, false, "H");
    let both = set(&shaper, "Only Regular", true, true, "H");
    let font = |s: &ShapedText| shaper.fonts().origin(s.glyphs[0].font).unwrap();
    assert_eq!((font(&plain).slant, font(&plain).thicker), (0.0, 0.0));
    assert_eq!(font(&both).slant, SYNTHETIC_SLANT);
    assert!(font(&both).thicker > 0.0);
    // Windows does not make the letters wider.
    near(plain.width, both.width);
    let outline = |s: &ShapedText| shaper.outline(s.glyphs[0].font, s.glyphs[0].id, 100.0);
    assert_eq!(outline(&plain).len(), outline(&both).len());
    assert_ne!(outline(&plain), outline(&both));
}

/// Signs with numbers of their own, from U+F020 on, as in Wingdings and in
/// Nepali fonts from before Unicode such as Preeti. The text has them as
/// Latin letters or with the numbers of the font.
#[test]
fn letters_find_the_signs_of_a_symbol_font() {
    let shaper = TextShaper::bundled().unwrap();
    let first = shaper.shape("A", 1.0).glyphs[0].id as u16;
    let delta = first.wrapping_sub(0xF041) as i16;
    let mut font = named(0, "Old Signs");
    let header = [0, 1, 3, 0, 0, 12];
    let map = [4, 32, 0, 4, 4, 1, 0, 0xF05Au16 as i16, -1, 0];
    let rest = [0xF041u16 as i16, -1, delta, 1, 0, 0];
    let values = header.into_iter().chain(map).chain(rest);
    let values: Vec<_> = values.enumerate().map(|(i, v)| (2 * i, v)).collect();
    patch(&mut font, b"cmap", &values);
    let folder = Folder::new("signs").with("a.ttf", &font);
    let family = folder.catalogue();
    assert!(family.find("Old Signs").unwrap().faces[0].symbol);
    let shaper = folder.shaper();
    for text in ["A", "\u{F041}"] {
        let sign = set(&shaper, "Old Signs", false, false, text);
        assert_eq!(sign.glyphs[0].id, u32::from(first), "{text:?}");
        let origin = shaper.fonts().origin(sign.glyphs[0].font).unwrap();
        assert_eq!(origin.family, "Old Signs");
    }
}

/// Nepali in a font that has only Latin letters.
#[test]
fn missing_letters_come_from_the_font_windows_would_take() {
    let deva = BUNDLED.iter().position(|f| f.family.contains("Devanagari"));
    let mangal = named(deva.unwrap() as u32, "Mangal");
    let folder = Folder::new("other").with("a.ttf", &mangal);
    let shaper = folder.shaper();
    let text = set(&shaper, "Carlito", false, false, "Nepal नेपाल");
    let last = text.glyphs.last().unwrap().font;
    assert_eq!(shaper.fonts().origin(last).unwrap().family, "Mangal");
    assert!(text.glyphs.iter().all(|g| g.id != 0));
}

#[test]
fn a_font_that_is_gone_or_damaged_is_replaced() {
    let folder = Folder::new("gone")
        .with("a.ttf", &named(0, "Gone Sans"))
        .with("b.ttf", &named(0, "Broken Sans"));
    let shaper = folder.shaper();
    std::fs::remove_file(folder.0.join("a.ttf")).unwrap();
    std::fs::write(folder.0.join("b.ttf"), b"no font").unwrap();
    for name in ["Gone Sans", "Broken Sans"] {
        let text = set(&shaper, name, false, false, "Office नेपाल");
        assert!(text.width > 1.0, "{name}");
        assert!(text.glyphs.iter().all(|g| g.id != 0), "{name}");
    }
}

/// What Word takes for a font that is not there, read from the fonts in a
/// PDF file it made of 29 such names.
#[test]
fn missing_fonts_get_the_stand_in_of_word() {
    let folder = Folder::new("missing")
        .with("a.ttf", &named(0, "Calibri"))
        .with("b.ttf", &named(0, "Cambria"))
        .with("c.ttf", &named(0, "Georgia"))
        .with("d.ttf", &named(0, "Wingdings"));
    let shaper = folder.shaper();
    let stand_in = |name: &str| {
        let found = shaper.match_font(name);
        assert!(found.substituted && !found.metric_compatible, "{name}");
        shaper.fonts().family_name(found.family).unwrap()
    };
    assert_eq!(stand_in("Zyx"), "Cambria");
    let hint = |other: &[&str], serif, symbol| FontHint {
        other_names: other.iter().map(|n| n.to_string()).collect(),
        serif,
        symbol,
    };
    let fonts = shaper.fonts();
    // What the document says counts also for a name asked for before.
    fonts.describe("Zyx", hint(&[], false, false));
    assert_eq!(stand_in("zyx"), "Calibri");
    fonts.describe("Zyx Roman", hint(&[], true, false));
    assert_eq!(stand_in("Zyx Roman"), "Cambria");
    fonts.describe("Zyx Other", hint(&["Nobody", "Georgia"], false, false));
    assert_eq!(stand_in("Zyx Other"), "Georgia");
    fonts.describe("Zyx Signs", hint(&[], false, true));
    assert_eq!(stand_in("Zyx Signs"), "Wingdings");
}

#[test]
fn a_font_in_a_document_is_used_unless_it_is_installed() {
    let folder = Folder::new("embedded").with("a.ttf", &named(0, "Here Sans"));
    let shaper = folder.shaper();
    let fonts = shaper.fonts();
    let data = named(0, "Own Sans");
    assert!(!fonts.add_embedded(data.clone(), "Here Sans", false, false));
    assert!(shaper.match_font("Own Sans").substituted);
    assert!(fonts.add_embedded(data.clone(), "Own Sans", false, false));
    assert!(!fonts.add_embedded(data, "own sans", false, false));
    let text = set(&shaper, "Own Sans", false, false, "Office");
    let origin = fonts.origin(text.glyphs[0].font).unwrap();
    assert_eq!(
        (origin.family.as_str(), origin.installed),
        ("Own Sans", false)
    );
    assert!(!fonts.add_embedded(b"no font".to_vec(), "Bad Sans", false, false));
}
