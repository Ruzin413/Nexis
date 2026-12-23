//! Letters in the styles of mathematics, and what kind of sign each is.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::symbols::{closing, is_closing, is_nary};
use crate::tree::Look;

/// The character that shows `c` in this look: letters that lean, bold ones
/// and the like have places of their own.
pub fn styled(c: char, look: Look) -> char {
    use crate::tree::Script::*;
    use crate::tree::Style::*;
    let style = look.style.unwrap_or(Italic);
    let (bold, italic) = (
        matches!(style, Bold | BoldItalic),
        matches!(style, Italic | BoldItalic),
    );
    if look.words {
        return c;
    }
    let from = |base: u32, i: u32| char::from_u32(base + i).unwrap_or(c);
    // Some letters stood in Unicode before the alphabets did.
    let found = match (look.script, c) {
        (Roman, 'h') if italic && !bold => 'ℎ',
        (Script, 'B') if !bold => 'ℬ',
        (Script, 'E') if !bold => 'ℰ',
        (Script, 'F') if !bold => 'ℱ',
        (Script, 'H') if !bold => 'ℋ',
        (Script, 'I') if !bold => 'ℐ',
        (Script, 'L') if !bold => 'ℒ',
        (Script, 'M') if !bold => 'ℳ',
        (Script, 'R') if !bold => 'ℛ',
        (Script, 'e') if !bold => 'ℯ',
        (Script, 'g') if !bold => 'ℊ',
        (Script, 'o') if !bold => 'ℴ',
        (Fraktur, 'C') if !bold => 'ℭ',
        (Fraktur, 'H') if !bold => 'ℌ',
        (Fraktur, 'I') if !bold => 'ℑ',
        (Fraktur, 'R') if !bold => 'ℜ',
        (Fraktur, 'Z') if !bold => 'ℨ',
        (DoubleStruck, 'C') => 'ℂ',
        (DoubleStruck, 'H') => 'ℍ',
        (DoubleStruck, 'N') => 'ℕ',
        (DoubleStruck, 'P') => 'ℙ',
        (DoubleStruck, 'Q') => 'ℚ',
        (DoubleStruck, 'R') => 'ℝ',
        (DoubleStruck, 'Z') => 'ℤ',
        _ => '\0',
    };
    if found != '\0' {
        return found;
    }
    if c.is_ascii_alphabetic() {
        let i = if c.is_ascii_uppercase() {
            c as u32 - 'A' as u32
        } else {
            c as u32 - 'a' as u32 + 26
        };
        let base = match (look.script, bold, italic) {
            (Roman, false, false) => return c,
            (Roman, true, false) => 0x1D400,
            (Roman, false, true) => 0x1D434,
            (Roman, true, true) => 0x1D468,
            (Script, false, _) => 0x1D49C,
            (Script, true, _) => 0x1D4D0,
            (Fraktur, false, _) => 0x1D504,
            (Fraktur, true, _) => 0x1D56C,
            (DoubleStruck, ..) => 0x1D538,
            // The usual look of letters without feet is upright.
            (SansSerif, false, _) if look.style != Some(Italic) => 0x1D5A0,
            (SansSerif, true, false) => 0x1D5D4,
            (SansSerif, false, _) => 0x1D608,
            (SansSerif, true, true) => 0x1D63C,
            (Monospace, ..) => 0x1D670,
        };
        return from(base, i);
    }
    if c.is_ascii_digit() {
        let i = c as u32 - '0' as u32;
        return match (look.script, bold) {
            (Roman, true) => from(0x1D7CE, i),
            (DoubleStruck, _) => from(0x1D7D8, i),
            (SansSerif, false) => from(0x1D7E2, i),
            (SansSerif, true) => from(0x1D7EC, i),
            (Monospace, _) => from(0x1D7F6, i),
            _ => c,
        };
    }
    if look.script != Roman || !bold && !italic {
        return c;
    }
    // Greek: 26 places for capitals and nabla, 25 for small letters, then
    // the other forms.
    let i = match c {
        'Α'..='Ρ' | 'Σ'..='Ω' => c as u32 - 'Α' as u32,
        'ϴ' => 17,
        '∇' if bold => 25,
        'α'..='ω' => c as u32 - 'α' as u32 + 26,
        '∂' => 51,
        'ϵ' => 52,
        'ϑ' => 53,
        'ϰ' => 54,
        'ϕ' => 55,
        'ϱ' => 56,
        'ϖ' => 57,
        _ => return c,
    };
    let base = match (bold, italic) {
        (true, false) => 0x1D6A8,
        (false, true) => 0x1D6E2,
        _ => 0x1D71C,
    };
    from(base, i)
}

/// The letter and the look that `c` shows, if it is one of the letters that
/// have a look of their own.
fn unstyled(c: char) -> Option<(char, Look)> {
    use crate::tree::{Script, Style};
    static LETTERS: OnceLock<HashMap<char, (char, Look)>> = OnceLock::new();
    if c != 'ℎ' && !('\u{1D400}'..='\u{1D7FF}').contains(&c) {
        return None;
    }
    let all = || {
        let styles = [
            None,
            Some(Style::Bold),
            Some(Style::BoldItalic),
            Some(Style::Plain),
            Some(Style::Italic),
        ];
        let scripts = [
            Script::Roman,
            Script::Script,
            Script::Fraktur,
            Script::DoubleStruck,
            Script::SansSerif,
            Script::Monospace,
        ];
        let letters = ('0'..='9').chain('A'..='Z').chain('a'..='z');
        let letters = letters.chain('Α'..='Ω').chain('α'..='ω');
        let letters: Vec<char> = letters.chain("ϴ∇∂ϵϑϰϕϱϖ".chars()).collect();
        let mut known = HashMap::new();
        for script in scripts {
            for style in styles {
                let look = Look {
                    style,
                    script,
                    ..Look::default()
                };
                for l in &letters {
                    known.entry(styled(*l, look)).or_insert((*l, look));
                }
            }
        }
        known
    };
    LETTERS.get_or_init(all).get(&c).copied()
}

/// Text of a run without a look as plain letters with one, where one look
/// says all of it. PowerPoint and Excel write 𝑥 for x.
pub fn folded(text: &str) -> Option<(String, Look)> {
    let look = text.chars().find_map(unstyled)?.1;
    let plain = text.chars().map(|c| match unstyled(c) {
        Some((plain, of)) => (of == look).then_some(plain),
        None => (styled(c, look) == c).then_some(c),
    });
    Some((plain.collect::<Option<String>>()?, look))
}

/// What a sign is for the space around it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// Letters, figures and all else.
    Usual,
    /// Sums, functions.
    Large,
    /// Plus and the like, between two parts.
    Binary,
    /// Equal and the like, arrows.
    Relation,
    Open,
    Close,
    Comma,
    Inner,
}

pub fn class(c: char) -> Class {
    match c {
        '+' | '-' | '−' | '±' | '∓' | '×' | '÷' | '*' | '⋅' | '·' | '†' | '‡' | '¦' => {
            Class::Binary
        }
        '∖'..='∙'
        | '∧'..='∪'
        | '⊌'..='⊎'
        | '⊓'..='⊡'
        | '⋄'..='⋇'
        | '⋉'..='⋌'
        | '⋎'
        | '⋏'
        | '⋒'
        | '⋓'
        | '≀'
        | '◁'
        | '▷'
        | '⨁'..='⨂'
        | '⨝'
        | '∔'
        | '∸'
        | '△' => {
            if is_nary(c) {
                Class::Large
            } else {
                Class::Binary
            }
        }
        '=' | '<' | '>' | ':' => Class::Relation,
        '←'..='⇿' | '⟰'..='⟿' | '⤀'..='⥿' | '⬀'..='⬑' => Class::Relation,
        '∈'..='∍'
        | '∝'
        | '∣'..='∦'
        | '∴'..='∷'
        | '∹'..='≿'
        | '⊀'..='⊋'
        | '⊏'..='⊒'
        | '⊢'..='⊣'
        | '⊥'..='⊸'
        | '⋈'
        | '⋍'
        | '⋐'
        | '⋑'
        | '⋔'..='⋭'
        | '⩴'..='⫿' => Class::Relation,
        ',' | ';' | '،' => Class::Comma,
        '!' => Class::Close,
        _ if is_nary(c) => Class::Large,
        _ if closing(c).is_some() => Class::Open,
        _ if is_closing(c) => Class::Close,
        _ => Class::Usual,
    }
}

/// The space between two neighbours in 18ths of an em, and whether it is
/// also there in scripts. The table of the TeXbook, chapter 18.
pub fn space(left: Class, right: Class) -> (f32, bool) {
    // 1 thin, 2 medium, 3 thick; from 4 on the same, but not in scripts.
    const TABLE: [[u8; 8]; 8] = [
        // Usual, Large, Binary, Relation, Open, Close, Comma, Inner
        [0, 1, 5, 6, 0, 0, 0, 4],
        [1, 1, 0, 6, 0, 0, 0, 4],
        [5, 5, 0, 0, 5, 0, 0, 5],
        [6, 6, 0, 0, 6, 0, 0, 6],
        [0, 0, 0, 0, 0, 0, 0, 0],
        [0, 1, 5, 6, 0, 0, 0, 4],
        [4, 4, 0, 4, 4, 4, 4, 4],
        [4, 1, 5, 6, 4, 0, 4, 4],
    ];
    match TABLE[left as usize][right as usize] {
        0 => (0.0, true),
        1 => (3.0, true),
        n => (f32::from(n) - 1.0, false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::{Script, Style};

    #[test]
    fn letters_with_a_look_of_their_own_become_plain_ones() {
        let bold = Look {
            style: Some(Style::Bold),
            ..Look::default()
        };
        let usual = Look::default();
        assert_eq!(folded("2𝑥+ℎ"), Some(("2x+h".into(), usual)));
        assert_eq!(folded("𝛼𝜕"), Some(("α∂".into(), usual)));
        assert_eq!(folded("𝐀𝟏"), Some(("A1".into(), bold)));
        // Two looks, or an upright letter beside one that leans.
        assert_eq!(folded("𝑥𝐀"), None);
        assert_eq!(folded("𝑥y"), None);
        assert_eq!(folded("x=ℝ"), None);
    }

    #[test]
    fn letters_get_their_style() {
        let look = |style, script| Look {
            style,
            script,
            ..Look::default()
        };
        let usual = Look::default();
        // From the code charts of Unicode.
        assert_eq!(styled('x', usual), '𝑥');
        assert_eq!(styled('h', usual), 'ℎ');
        assert_eq!(styled('A', usual), '𝐴');
        assert_eq!(styled('α', usual), '𝛼');
        assert_eq!(styled('ω', usual), '𝜔');
        assert_eq!(styled('Ω', usual), '𝛺');
        assert_eq!(styled('ϕ', usual), '𝜙');
        assert_eq!(styled('2', usual), '2');
        assert_eq!(styled('क', usual), 'क');
        assert_eq!(styled('x', look(Some(Style::Plain), Script::Roman)), 'x');
        assert_eq!(styled('v', look(Some(Style::Bold), Script::Roman)), '𝐯');
        assert_eq!(styled('9', look(Some(Style::Bold), Script::Roman)), '𝟗');
        assert_eq!(
            styled('β', look(Some(Style::BoldItalic), Script::Roman)),
            '𝜷'
        );
        assert_eq!(styled('R', look(None, Script::DoubleStruck)), 'ℝ');
        assert_eq!(styled('k', look(None, Script::DoubleStruck)), '𝕜');
        assert_eq!(styled('L', look(None, Script::Script)), 'ℒ');
        assert_eq!(styled('g', look(None, Script::Fraktur)), '𝔤');
    }

    #[test]
    fn signs_have_their_class() {
        let all = [
            ('+', Class::Binary),
            ('∘', Class::Binary),
            ('∪', Class::Binary),
            ('=', Class::Relation),
            ('≤', Class::Relation),
            ('→', Class::Relation),
            ('∈', Class::Relation),
            ('∑', Class::Large),
            ('⋃', Class::Large),
            ('∫', Class::Large),
            ('(', Class::Open),
            ('⟩', Class::Close),
            (',', Class::Comma),
            ('x', Class::Usual),
            ('∞', Class::Usual),
            ('∂', Class::Usual),
            ('∀', Class::Usual),
            ('∅', Class::Usual),
        ];
        for (c, wanted) in all {
            assert_eq!(class(c), wanted, "{c}");
        }
    }
}
