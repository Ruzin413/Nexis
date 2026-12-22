//! Not in the module tree yet: waits for `ed_spell::hyphenate`.

use std::sync::Arc;

use ed_editor::rich::Divide;

/// Where words can be divided, by the rules of the language they are in.
pub(super) fn divider() -> Divide {
    use ed_spell::{Language, hyphenate};
    Arc::new(|word: &str| {
        let nepali = word.chars().any(|c| ('\u{900}'..='\u{97f}').contains(&c));
        let language = match nepali {
            true => Language::Nepali,
            false => Language::EnglishUs,
        };
        hyphenate(word, language, Default::default())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_of_both_languages_are_divided() {
        let divide = divider();
        assert_eq!(divide("hyphenation"), [2, 6]);
        assert!(!divide("विश्वविद्यालय").is_empty());
        for at in divide("विश्वविद्यालय") {
            assert!("विश्वविद्यालय".is_char_boundary(at));
        }
    }
}
