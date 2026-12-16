//! Generated documents for trying the editor.

const ENGLISH: &[&str] = &[
    "The quick brown fox jumps over the lazy dog.",
    "Editing should feel native, even in a very long document.",
    "Each paragraph is shaped once and cached until it changes.",
    "Selection, copy and paste work across both scripts.",
    "Numbers like 3.14159 and 2,048 stay on one line where they can.",
    "A keystroke must reach the screen within one frame.",
];

const DEVANAGARI: &[&str] = &[
    "नेपाल हिमालको देश हो।",
    "क्षत्रिय, त्रिशूल, ज्ञान, श्रम र कर्म।",
    "हामी नेपाली भाषामा लेख्छौं र पढ्छौं।",
    "विद्यार्थीहरूले पुस्तकालयमा अध्ययन गर्छन्।",
    "धर्म, मर्म र गर्व शब्दमा रेफ देखिन्छ।",
    "काठमाडौं उपत्यकामा तीन ऐतिहासिक दरबार क्षेत्र छन्।",
];

pub const SAMPLE: &str = "\
Type here. English and देवनागरी share one document.
Conjuncts and reph: क्ष त्र ज्ञ श्र र्म — क्षत्रिय, विद्या, धर्म।
Arrows, Ctrl+arrows, Home/End and Ctrl+Home/End move; Shift extends.
Double-click selects a word; Ctrl+C, Ctrl+X and Ctrl+V use the clipboard.";

/// `paragraphs` paragraphs separated by `\n`, mixing English and Devanagari.
pub fn generate(paragraphs: usize) -> String {
    let mut seed = 0x9e37_79b9_u32;
    let mut next = move |n: usize| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as usize % n
    };
    let mut out = String::new();
    for i in 0..paragraphs {
        if i > 0 {
            out.push('\n');
        }
        out.push_str(&format!("{}. ", i + 1));
        let sentences = 2 + next(5);
        for s in 0..sentences {
            if s > 0 {
                out.push(' ');
            }
            // Alternate scripts so every paragraph has both.
            let pool = if (i + s) % 2 == 0 {
                ENGLISH
            } else {
                DEVANAGARI
            };
            out.push_str(pool[next(pool.len())]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_devanagari(c: char) -> bool {
        ('\u{0900}'..='\u{097F}').contains(&c)
    }

    #[test]
    fn ten_thousand_mixed_paragraphs() {
        let text = generate(10_000);
        let paragraphs: Vec<&str> = text.split('\n').collect();
        assert_eq!(paragraphs.len(), 10_000);
        assert!(paragraphs[0].starts_with("1. "));
        assert!(paragraphs[9_999].starts_with("10000. "));
        for p in &paragraphs {
            assert!(p.chars().any(is_devanagari), "{p}");
            assert!(p.chars().any(|c| c.is_ascii_alphabetic()), "{p}");
        }
        assert!(!text.contains('\r'));
    }

    #[test]
    fn deterministic() {
        assert_eq!(generate(50), generate(50));
        assert_eq!(generate(0), "");
    }

    #[test]
    fn sample_has_conjuncts() {
        for conjunct in ["क्ष", "त्र", "ज्ञ", "श्र", "र्म"] {
            assert!(SAMPLE.contains(conjunct));
        }
    }
}
