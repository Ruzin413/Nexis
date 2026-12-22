//! Nothing a file or a keyboard gives may panic, and every range is on
//! character borders.

use ed_spell::{
    AutoCorrect, Checker, Hyphenation, Language, Run, RunLanguage, hyphenate, synonyms,
};
use proptest::prelude::*;

/// Letters, marks and signs that mean something here.
const PIECES: &[&str] = &[
    // Letters and digits that look like marks, or stand between two kinds.
    "\u{2b9}",
    "\u{2ba}",
    "\u{2bb}",
    "\u{2bd}",
    "\u{2be}",
    "\u{2bf}",
    "\u{374}",
    "\u{55a}",
    "\u{5f3}",
    "\u{640}",
    "\u{663}",
    "\u{6f4}",
    "\u{e53}",
    "\u{ff15}",
    "\u{b2}",
    "\u{2167}",
    "a",
    "the",
    "teh",
    "A",
    "I",
    "Zz",
    " ",
    "  ",
    "\u{a0}",
    ".",
    ",",
    "'",
    "’",
    "\"",
    "“",
    "-",
    "--",
    "|",
    "(c)",
    "1/2",
    "1st",
    "of",
    "could",
    "its",
    "é",
    "ß",
    "İ",
    "ǆ",
    "क",
    "्",
    "ा",
    "े",
    "ि",
    "ं",
    "ँ",
    "\u{93c}",
    "\u{200d}",
    "\u{200c}",
    "\u{2bc}",
    "हरु",
    "ले",
    "गर",
    "यो",
    "।",
    "५",
    "न",
    "नु",
    "भाषा",
    "日本",
    "🙂",
    "\u{301}",
    "\u{ad}",
    "\n",
    "@",
    "/",
    "\\",
    "é\u{301}",
    "ﬁ",
    "Ω",
    "\0",
];

fn text() -> impl Strategy<Value = String> {
    let pieces = prop::collection::vec(prop::sample::select(PIECES), 0..40);
    let bytes = prop::collection::vec(any::<u8>(), 0..80);
    prop_oneof![
        pieces.prop_map(|p| p.concat()),
        ".{0,60}",
        bytes.prop_map(|b| String::from_utf8_lossy(&b).into_owned()),
    ]
}

fn language() -> impl Strategy<Value = Language> {
    prop::sample::select(Language::ALL.to_vec())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn checking(text in text(), cut in 0..80usize, language in language()) {
        let runs = [
            Run { range: 0..cut, language: RunLanguage::Is(language) },
            Run { range: cut..cut * 2, language: RunLanguage::Other },
        ];
        let mut end = 0;
        for problem in Checker::default().check(&text, &runs) {
            prop_assert!(problem.range.start >= end && problem.range.end > problem.range.start);
            prop_assert!(text.get(problem.range.clone()).is_some());
            end = problem.range.end;
        }
    }

    #[test]
    fn typing(text in text(), key in prop::sample::select(vec![' ', '.', '\'', '"', '|', ')', '>', 'x', '\n', '।'])) {
        if let Some(found) = AutoCorrect::new().correct(&text, key, RunLanguage::Auto) {
            let mut text = format!("{text}{key}");
            prop_assert!(text.get(found.range.clone()).is_some());
            if let Some(raised) = found.superscript {
                prop_assert!(found.text.get(raised).is_some());
            }
            text.replace_range(found.range, &found.text);
        }
    }

    #[test]
    fn words(text in text(), language in language()) {
        for at in hyphenate(&text, language, Hyphenation { before: 0, after: 0, capitals: true }) {
            prop_assert!(at > 0 && at < text.len() && text.is_char_boundary(at));
        }
        synonyms(&text, language);
        Checker::default().is_right(&text, language);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(60))]

    #[test]
    fn suggesting(text in text(), language in language()) {
        prop_assert!(Checker::default().suggest(&text, language).len() <= 8);
    }
}
