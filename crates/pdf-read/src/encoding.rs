//! What the codes of simple fonts stand for.

use crate::tables::{self, GLYPHS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    Standard,
    WinAnsi,
    MacRoman,
    Symbol,
    ZapfDingbats,
}

impl Encoding {
    pub fn named(name: &[u8]) -> Option<Self> {
        match name {
            b"StandardEncoding" => Some(Self::Standard),
            b"WinAnsiEncoding" => Some(Self::WinAnsi),
            b"MacRomanEncoding" => Some(Self::MacRoman),
            _ => None,
        }
    }

    /// The characters of codes 0 to 255.
    pub fn table(self) -> Vec<Option<char>> {
        let ascii = |code: u8| (32..127).contains(&code).then_some(code as char);
        let mut low: Vec<Option<char>> = (0..128).map(ascii).collect();
        let high = match self {
            Self::Standard => {
                low[0x27] = Some('’');
                low[0x60] = Some('‘');
                tables::STANDARD
            }
            Self::WinAnsi => tables::WIN_ANSI,
            Self::MacRoman => tables::MAC_ROMAN,
            Self::Symbol => {
                low.truncate(32);
                low.extend(tables::SYMBOL.chars().map(Some));
                low.push(None);
                tables::SYMBOL_HIGH
            }
            Self::ZapfDingbats => return (0..=255).map(dingbat).collect(),
        };
        let high = high.chars().map(|c| (c != '\u{FFFD}').then_some(c));
        low.into_iter().chain(high).collect()
    }
}

/// Unicode has the dingbats in the order of the font, apart from those that
/// already existed elsewhere.
fn dingbat(code: u8) -> Option<char> {
    let code = u32::from(code);
    let value = match code {
        0x20 => 0x20,
        0x25 => 0x260E,
        0x2A => 0x261B,
        0x2B => 0x261E,
        0x48 => 0x2605,
        0x6C => 0x25CF,
        0x6E => 0x25A0,
        0x73 => 0x25B2,
        0x74 => 0x25BC,
        0x75 => 0x25C6,
        0x77 => 0x25D7,
        0xA8 => 0x2663,
        0xA9 => 0x2666,
        0xAA => 0x2665,
        0xAB => 0x2660,
        0xAC..=0xB5 => 0x2460 + code - 0xAC,
        0xD5 => 0x2192,
        0xD6 => 0x2194,
        0xD7 => 0x2195,
        0x21..=0x7E => 0x2700 + code - 0x20,
        0xA1..=0xEF | 0xF1..=0xFE => 0x2761 + code - 0xA1,
        _ => return None,
    };
    char::from_u32(value)
}

/// The text a glyph name stands for, by the rules of the Adobe Glyph List.
pub fn glyph_text(name: &[u8]) -> Option<String> {
    let name = std::str::from_utf8(name).ok()?;
    let base = name.split('.').next().unwrap_or_default();
    let mut text = String::new();
    for part in base.split('_') {
        if let Ok(index) = GLYPHS.binary_search_by_key(&part, |(name, _)| name) {
            text.push(GLYPHS[index].1);
        } else if let Some(digits) = part.strip_prefix("uni").filter(|d| is_hex(d, 4)) {
            let units: Option<Vec<u16>> = (0..digits.len() / 4)
                .map(|i| u16::from_str_radix(&digits[i * 4..i * 4 + 4], 16).ok())
                .collect();
            text.push_str(&String::from_utf16(&units?).ok()?);
        } else {
            let digits = part.strip_prefix('u').filter(|d| is_hex(d, 1))?;
            if !(4..=6).contains(&digits.len()) {
                return None;
            }
            text.push(char::from_u32(u32::from_str_radix(digits, 16).ok()?)?);
        }
    }
    Some(text)
}

fn is_hex(digits: &str, multiple: usize) -> bool {
    !digits.is_empty()
        && digits.len().is_multiple_of(multiple)
        && digits.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The width of a character in one of the 14 standard fonts, for files that
/// leave the widths out.
pub fn standard_width(font: &str, c: char) -> Option<u16> {
    let has = |part: &str| font.contains(part);
    let bold = has("Bold");
    let italic = has("Italic") || has("Oblique");
    let table = if has("Courier") {
        return Some(600);
    } else if has("Helvetica") || has("Arial") {
        if bold {
            &tables::HELVETICA_BOLD
        } else {
            &tables::HELVETICA
        }
    } else if has("Times") {
        match (bold, italic) {
            (false, false) => &tables::TIMES,
            (true, false) => &tables::TIMES_BOLD,
            (false, true) => &tables::TIMES_ITALIC,
            (true, true) => &tables::TIMES_BOLD_ITALIC,
        }
    } else {
        return None;
    };
    let index = match c {
        ' '..='~' => c as usize - 32,
        _ => 95 + tables::WIDTH_EXTRA.chars().position(|extra| extra == c)?,
    };
    table.get(index).copied()
}

/// The codes of TeX's fonts of signs, such as CMSY10.
const TEX_SYMBOLS: [&str; 128] = [
    "−", "·", "×", "∗", "÷", "⋄", "±", "∓", "⊕", "⊖", "⊗", "⊘", "⊙", "◯", "∘", "•", "≍", "≡", "⊆",
    "⊇", "≤", "≥", "⪯", "⪰", "∼", "≈", "⊂", "⊃", "≪", "≫", "≺", "≻", "←", "→", "↑", "↓", "↔", "↗",
    "↘", "≃", "⇐", "⇒", "⇑", "⇓", "⇔", "↖", "↙", "∝", "′", "∞", "∈", "∋", "△", "▽", "̸", "↦", "∀",
    "∃", "¬", "∅", "ℜ", "ℑ", "⊤", "⊥", "ℵ", "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K",
    "L", "M", "N", "O", "P", "Q", "R", "S", "T", "U", "V", "W", "X", "Y", "Z", "∪", "∩", "⊎", "∧",
    "∨", "⊢", "⊣", "⌊", "⌋", "⌈", "⌉", "{", "}", "⟨", "⟩", "|", "∥", "↕", "⇕", "\\", "≀", "√", "∐",
    "∇", "∫", "⊔", "⊓", "⊑", "⊒", "§", "†", "‡", "¶", "♣", "♢", "♡", "♠",
];

/// The codes of TeX's fonts of formula letters, such as CMMI10.
const TEX_LETTERS: [&str; 128] = [
    "Γ", "Δ", "Θ", "Λ", "Ξ", "Π", "Σ", "Υ", "Φ", "Ψ", "Ω", "α", "β", "γ", "δ", "ϵ", "ζ", "η", "θ",
    "ι", "κ", "λ", "μ", "ν", "ξ", "π", "ρ", "σ", "τ", "υ", "ϕ", "χ", "ψ", "ω", "ε", "ϑ", "ϖ", "ϱ",
    "ς", "φ", "↼", "↽", "⇀", "⇁", "↩", "↪", "▷", "◁", "0", "1", "2", "3", "4", "5", "6", "7", "8",
    "9", ".", ",", "<", "/", ">", "⋆", "∂", "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K",
    "L", "M", "N", "O", "P", "Q", "R", "S", "T", "U", "V", "W", "X", "Y", "Z", "♭", "♮", "♯", "⌣",
    "⌢", "ℓ", "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q",
    "r", "s", "t", "u", "v", "w", "x", "y", "z", "ı", "ȷ", "℘", "⃗", "⁀",
];

/// The codes of TeX's oldest fonts for text, such as CMR10.
const TEX_TEXT: [&str; 128] = [
    "Γ", "Δ", "Θ", "Λ", "Ξ", "Π", "Σ", "Υ", "Φ", "Ψ", "Ω", "ff", "fi", "fl", "ffi", "ffl", "ı",
    "ȷ", "`", "´", "ˇ", "˘", "¯", "˚", "¸", "ß", "æ", "œ", "ø", "Æ", "Œ", "Ø", " ", "!", "”", "#",
    "$", "%", "&", "’", "(", ")", "*", "+", ",", "-", ".", "/", "0", "1", "2", "3", "4", "5", "6",
    "7", "8", "9", ":", ";", "¡", "=", "¿", "?", "@", "A", "B", "C", "D", "E", "F", "G", "H", "I",
    "J", "K", "L", "M", "N", "O", "P", "Q", "R", "S", "T", "U", "V", "W", "X", "Y", "Z", "[", "“",
    "]", "ˆ", "˙", "‘", "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o",
    "p", "q", "r", "s", "t", "u", "v", "w", "x", "y", "z", "–", "—", "˝", "˜", "¨",
];

/// The text of a code in the fonts of TeX, whose files seldom say what their
/// codes mean. `name` is the one in the file.
pub fn tex_text(name: &str, code: u8) -> Option<&'static str> {
    let name = name.split_once('+').map_or(name, |(_, name)| name);
    let name = name.to_ascii_lowercase();
    let starts = |parts: &[&str]| parts.iter().any(|part| name.starts_with(part));
    // Only names such as CMR10: a number of points ends them.
    if !name.ends_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let code = usize::from(code);
    if starts(&["cmsy", "cmbsy"]) {
        return TEX_SYMBOLS.get(code).copied();
    }
    if starts(&["cmmi"]) {
        return TEX_LETTERS.get(code).copied();
    }
    if starts(&["cmex"]) {
        // The signs that grow with what is in them.
        return Some(match code {
            0 | 16 | 18 | 32 => "(",
            1 | 17 | 19 | 33 => ")",
            2 | 20 | 34 | 104 => "[",
            3 | 21 | 35 | 105 => "]",
            8 | 26 | 40 | 110 => "{",
            9 | 27 | 41 | 111 => "}",
            12 => "|",
            80 | 88 => "∑",
            81 | 89 => "∏",
            82 | 90 => "∫",
            83 | 91 => "⋃",
            84 | 92 => "⋂",
            112..=118 => "√",
            _ => return None,
        });
    }
    let is_text = starts(&[
        "cmr", "cmbx", "cmti", "cmsl", "cmss", "cmcsc", "cmb1", "cmu",
    ]);
    TEX_TEXT.get(code).copied().filter(|_| is_text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_are_complete_and_sorted() {
        assert!(GLYPHS.is_sorted_by(|a, b| a.0 < b.0));
        for encoding in [
            Encoding::Standard,
            Encoding::WinAnsi,
            Encoding::MacRoman,
            Encoding::Symbol,
            Encoding::ZapfDingbats,
        ] {
            assert_eq!(encoding.table().len(), 256);
        }
        // The number of characters in the font, from its Adobe metrics file.
        let count = |e: Encoding| e.table().iter().flatten().count();
        assert_eq!(count(Encoding::Standard), 149);
        assert_eq!(count(Encoding::Symbol), 189);
        assert_eq!(count(Encoding::ZapfDingbats), 188);
    }

    #[test]
    fn known_codes() {
        // PDF 32000-1, annex D (codes in octal there).
        for (encoding, code, c) in [
            (Encoding::Standard, 0o341, 'Æ'),
            (Encoding::Standard, 0o256, 'ﬁ'),
            (Encoding::Standard, 0o251, '\''),
            (Encoding::MacRoman, 0o256, 'Æ'),
            (Encoding::MacRoman, 0o212, 'ä'),
            (Encoding::MacRoman, 0o333, '¤'),
            (Encoding::WinAnsi, 0o200, '€'),
            (Encoding::WinAnsi, 0o222, '’'),
            (Encoding::WinAnsi, 0o344, 'ä'),
            (Encoding::Symbol, 0o141, 'α'),
            (Encoding::Symbol, 0o345, '∑'),
            (Encoding::Symbol, 0o362, '∫'),
            (Encoding::ZapfDingbats, 0o063, '✓'),
            (Encoding::ZapfDingbats, 0o324, '➔'),
            (Encoding::ZapfDingbats, 0o376, '➾'),
        ] {
            assert_eq!(encoding.table()[code], Some(c), "{encoding:?} {code:o}");
        }
    }

    #[test]
    fn glyph_names() {
        for (name, text) in [
            ("A", "A"),
            ("quotesingle", "'"),
            ("eacute", "é"),
            ("Euro.oldstyle", "€"),
            ("f_f_i", "ffi"),
            ("uni0915094D", "क्"),
            ("u1F600", "😀"),
            ("kadeva", "क"),
            ("uni0915_ssadeva.half", "कष"),
        ] {
            assert_eq!(glyph_text(name.as_bytes()).as_deref(), Some(text));
        }
        for name in [
            "", ".notdef", "g12", "uniD800", "uni123", "u12", "unique", "\u{915}",
        ] {
            assert_eq!(glyph_text(name.as_bytes()), None, "{name}");
        }
    }

    #[test]
    fn tex_codes() {
        assert_eq!(tex_text("ABCDEF+CMSY10", 2), Some("×"));
        assert_eq!(tex_text("CMSY10", b'f'), Some("{"));
        assert_eq!(tex_text("CMSY8", 0x70), Some("√"));
        assert_eq!(tex_text("CMMI10", 11), Some("α"));
        assert_eq!(tex_text("CMMI7", 0x19), Some("π"));
        assert_eq!(tex_text("CMMI7", b'x'), Some("x"));
        assert_eq!(tex_text("CMR10", 12), Some("fi"));
        assert_eq!(tex_text("CMR10", 0x7B), Some("–"));
        assert_eq!(tex_text("CMEX10", 88), Some("∑"));
        assert_eq!(tex_text("Cambria", 2), None);
    }
}
