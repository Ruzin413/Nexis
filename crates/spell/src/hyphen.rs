//! Where a word may be broken at the end of a line.

use std::collections::HashMap;
use std::sync::LazyLock;

use crate::Language;
use crate::letters::{Case, case_of};
use crate::token::{is_apostrophe, is_devanagari, is_joiner};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hyphenation {
    /// The fewest letters before a break.
    pub before: usize,
    /// The fewest letters after a break.
    pub after: usize,
    /// Whether words in capitals are broken.
    pub capitals: bool,
}

impl Default for Hyphenation {
    fn default() -> Self {
        Self {
            before: 2,
            after: 3,
            capitals: true,
        }
    }
}

/// The places where `word` may be broken, as byte offsets into it, in order.
/// Existing hyphens are not among them: a line may break after those anyway.
/// A word in another script than the language's is left whole.
pub fn hyphenate(word: &str, language: Language, options: Hyphenation) -> Vec<usize> {
    if !options.capitals && case_of(word) == Case::Upper {
        return Vec::new();
    }
    match language {
        Language::EnglishUs => US.breaks(word, options),
        Language::EnglishUk => UK.breaks(word, options),
        Language::Nepali => syllables(word, options),
    }
}

static US: LazyLock<Patterns> =
    LazyLock::new(|| Patterns::read(include_str!("../data/hyph-en-us.tex")));
static UK: LazyLock<Patterns> =
    LazyLock::new(|| Patterns::read(include_str!("../data/hyph-en-gb.tex")));

/// Liang's method: every pattern that fits a part of the word votes with a
/// number for each gap, the highest wins, and odd means that a break is good.
struct Patterns {
    votes: HashMap<&'static str, Vec<u8>>,
    longest: usize,
    exceptions: HashMap<String, Vec<usize>>,
}

impl Patterns {
    fn read(tex: &'static str) -> Self {
        let mut patterns = Self {
            votes: HashMap::new(),
            longest: 0,
            exceptions: HashMap::new(),
        };
        let mut part = "";
        for line in tex.lines() {
            let line = line.split('%').next().unwrap_or_default();
            let line = line.replace('{', "{ ").replace('}', " } ");
            for item in line.split_whitespace() {
                match item {
                    "\\patterns{" => part = "patterns",
                    "\\hyphenation{" => part = "exceptions",
                    "}" => part = "",
                    _ if part == "patterns" => patterns.add(item),
                    _ if part == "exceptions" => {
                        let mut at = Vec::new();
                        let mut letters = 0;
                        for piece in item.split('-') {
                            letters += piece.len();
                            at.push(letters);
                        }
                        at.pop();
                        patterns.exceptions.insert(item.replace('-', ""), at);
                    }
                    _ => {}
                }
            }
        }
        patterns
    }

    fn add(&mut self, item: &str) {
        let mut letters = String::new();
        let mut votes = vec![0];
        for c in item.chars() {
            if let Some(vote) = c.to_digit(10) {
                *votes.last_mut().expect("never empty") = vote as u8;
            } else {
                letters.push(c);
                votes.push(0);
            }
        }
        self.longest = self.longest.max(letters.len());
        self.votes.insert(letters.leak(), votes);
    }

    fn breaks(&self, word: &str, options: Hyphenation) -> Vec<usize> {
        // The patterns know plain letters; `é` counts as e for them.
        let mut plain = String::from(".");
        let mut offsets = Vec::new();
        for (at, c) in word.char_indices() {
            if c == '\u{ad}' {
                continue;
            }
            let c = if is_apostrophe(c) {
                '\''
            } else {
                crate::letters::plain(c)
            };
            if !c.is_ascii_alphabetic() && c != '\'' {
                return Vec::new();
            }
            plain.push(c);
            offsets.push(at);
        }
        let count = offsets.len();
        if count < options.before + options.after || count > 60 {
            return Vec::new();
        }
        if let Some(at) = self.exceptions.get(&plain[1..]) {
            let fits = |&&at: &&usize| at >= options.before && count - at >= options.after;
            return at.iter().filter(fits).map(|&at| offsets[at]).collect();
        }
        plain.push('.');
        let mut best = vec![0u8; plain.len() + 1];
        for start in 0..plain.len() {
            for end in start + 1..=plain.len().min(start + self.longest) {
                if let Some(votes) = self.votes.get(&plain[start..end]) {
                    for (i, &vote) in votes.iter().enumerate() {
                        best[start + i] = best[start + i].max(vote);
                    }
                }
            }
        }
        // best[i + 1] is the gap before letter i.
        let first = options.before.max(1);
        let last = (count + 1).saturating_sub(options.after.max(1));
        (first..last)
            .filter(|&i| best[i + 1] % 2 == 1)
            .map(|i| offsets[i])
            .collect()
    }
}

/// A break is good before a consonant or vowel that begins a new syllable: not
/// after a halant, inside a conjunct, before a sign or before a last lone
/// consonant, which is read with the letter before it (घर is one syllable).
fn syllables(word: &str, options: Hyphenation) -> Vec<usize> {
    let word = word.trim_end_matches(is_joiner);
    // The beginning of every letter group that is written as one.
    let mut groups: Vec<usize> = Vec::new();
    let mut joined = false;
    for (at, c) in word.char_indices() {
        if !is_devanagari(c) && !is_joiner(c) {
            return Vec::new();
        }
        let base =
            matches!(c, 'अ'..='ह' | 'ऄ' | 'ॐ' | '\u{958}'..='\u{961}' | '\u{972}'..='\u{97f}');
        if (base && !joined) || groups.is_empty() {
            groups.push(at);
        }
        joined = c == '्' || is_joiner(c) && joined;
    }
    let bare = |i: usize| {
        let end = groups.get(i + 1).copied().unwrap_or(word.len());
        word[groups[i]..end].chars().nth(1).is_none()
            && !word[groups[i]..].starts_with(['अ', 'आ', 'इ', 'ई', 'उ', 'ऊ', 'ए', 'ऐ', 'ओ', 'औ'])
    };
    let halant = |i: usize| {
        let end = groups.get(i + 1).copied().unwrap_or(word.len());
        word[groups[i]..end].ends_with('्')
    };
    let count = groups.len();
    (options.before.max(1)..count)
        .filter(|&i| count - i >= options.after.clamp(1, 2))
        .filter(|&i| !(i + 1 == count && (bare(i) || halant(i))))
        .map(|i| groups[i])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(word: &str, language: Language) -> String {
        let mut out = String::new();
        let mut from = 0;
        for at in hyphenate(word, language, Hyphenation::default()) {
            out += &word[from..at];
            out.push('-');
            from = at;
        }
        out + &word[from..]
    }

    #[test]
    fn english_breaks_are_those_of_tex() {
        // What TeX itself gives with these patterns (The TeXbook, appendix H).
        for right in [
            "hy-phen-ation",
            "con-cate-na-tion",
            "su-per-cal-ifrag-ilis-tic",
            "ta-ble",
            "present",
        ] {
            assert_eq!(shown(&right.replace('-', ""), Language::EnglishUs), right);
        }
        // Division by sound in the US, by origin in the UK.
        assert_eq!(shown("photography", Language::EnglishUs), "pho-tog-ra-phy");
        assert_ne!(shown("photography", Language::EnglishUk), "pho-tog-ra-phy");
        assert_eq!(shown("a", Language::EnglishUs), "a");
        assert_eq!(shown("don't", Language::EnglishUs), "don't");
        assert_eq!(shown("नेपाल", Language::EnglishUs), "नेपाल");
    }

    #[test]
    fn capitals_can_be_left_whole() {
        let options = Hyphenation {
            capitals: false,
            ..Hyphenation::default()
        };
        assert!(hyphenate("HYPHENATION", Language::EnglishUs, options).is_empty());
        assert!(!hyphenate("Hyphenation", Language::EnglishUs, options).is_empty());
        assert!(!hyphenate("HYPHENATION", Language::EnglishUs, Hyphenation::default()).is_empty());
    }

    #[test]
    fn nepali_breaks_between_syllables() {
        assert_eq!(shown("काठमाडौँ", Language::Nepali), "काठ-माडौँ");
        assert_eq!(shown("घर", Language::Nepali), "घर");
        for word in [
            "विद्यार्थीहरूलाई",
            "राष्ट्रिय",
            "गर्‍यो",
            "स्वतन्त्रता",
            "कार्यक्रम",
            "संविधानसभा",
        ] {
            for at in hyphenate(
                word,
                Language::Nepali,
                Hyphenation {
                    before: 1,
                    after: 1,
                    capitals: true,
                },
            ) {
                let next = word[at..].chars().next().unwrap();
                assert!(matches!(next, 'अ'..='ह'), "{word}: {next}");
                assert!(
                    !word[..at].ends_with(['्', '\u{200d}', '\u{200c}']),
                    "{word} at {at}"
                );
            }
        }
    }
}
