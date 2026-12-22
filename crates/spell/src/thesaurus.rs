//! Synonyms for English from the Open English WordNet.

use std::sync::LazyLock;

use crate::Language;
use crate::check::english;
use crate::letters::{Case, capital, case_of};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PartOfSpeech {
    Noun,
    Verb,
    Adjective,
    Adverb,
}

impl PartOfSpeech {
    pub fn name(self) -> &'static str {
        match self {
            Self::Noun => "noun",
            Self::Verb => "verb",
            Self::Adjective => "adjective",
            Self::Adverb => "adverb",
        }
    }
}

/// One meaning of a word, with other words for it, the common ones first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meaning {
    pub part: PartOfSpeech,
    /// What is meant, in a few words.
    pub about: String,
    pub synonyms: Vec<String>,
    /// Words close to it: similar or more general ones.
    pub related: Vec<String>,
    pub opposites: Vec<String>,
}

/// The meanings of a word, the commonest first. `ran` and `houses` are looked
/// up as `run` and `house`. Empty when there is nothing, and for Nepali, which
/// has no free thesaurus. The first call unpacks the data, which can take a tenth
/// of a second: make it in the background.
pub fn synonyms(word: &str, language: Language) -> Vec<Meaning> {
    if !language.is_english() {
        return Vec::new();
    }
    let word = word.trim().replace('\u{2019}', "'");
    let small = word.to_lowercase();
    let found = DATA.find(&small);
    let bases: Vec<&str> = found.iter().map(|(base, _)| *base).collect();
    let first = case_of(&word) == Case::First;
    let words = |list: &str| -> Vec<String> {
        let mut ranked: Vec<(u8, &str)> = list
            .split('|')
            .filter(|other| !other.is_empty() && !bases.contains(other))
            // Spelled as in the other country.
            .filter_map(|other| Some((rank(other, language)?, other)))
            .collect();
        ranked.sort_by_key(|(used, _)| std::cmp::Reverse(*used));
        ranked
            .iter()
            .map(|(_, w)| if first { capital(w) } else { (*w).to_owned() })
            .collect()
    };
    let meaning = |id: usize| {
        let mut parts = DATA.line(id)?.split('\t');
        let part = match parts.next()? {
            "n" => PartOfSpeech::Noun,
            "v" => PartOfSpeech::Verb,
            "a" => PartOfSpeech::Adjective,
            _ => PartOfSpeech::Adverb,
        };
        let meaning = Meaning {
            part,
            about: parts.next()?.to_owned(),
            synonyms: words(parts.next()?),
            related: words(parts.next()?),
            opposites: words(parts.next()?),
        };
        let empty = meaning.synonyms.is_empty()
            && meaning.related.is_empty()
            && meaning.opposites.is_empty();
        (!empty).then_some(meaning)
    };
    found
        .iter()
        .flat_map(|(_, ids)| ids.split(','))
        .filter_map(|id| meaning(id.parse().ok()?))
        .collect()
}

/// How common a word is; the rarest part counts for several words.
fn rank(word: &str, language: Language) -> Option<u8> {
    let english = english(language);
    word.split([' ', '-'])
        .map(|part| english.frequency(part))
        .min()?
}

struct Data {
    text: String,
    /// Where the lines begin. First the meanings, then the words in order.
    lines: Vec<u32>,
    words: usize,
}

static DATA: LazyLock<Data> = LazyLock::new(|| {
    let packed = include_bytes!("../data/en-thesaurus.z");
    let bytes = miniz_oxide::inflate::decompress_to_vec_zlib(packed).unwrap_or_default();
    let text = String::from_utf8(bytes).unwrap_or_default();
    let mut lines = vec![0];
    lines.extend(
        text.bytes()
            .enumerate()
            .filter(|(_, b)| *b == b'\n')
            .map(|(i, _)| i as u32 + 1),
    );
    let count = |line: &str| line.parse().unwrap_or(0);
    // The first line says how many meanings there are.
    let words = text.lines().next().map_or(0, count) + 1;
    Data { text, lines, words }
});

impl Data {
    fn line(&self, index: usize) -> Option<&str> {
        let start = *self.lines.get(index)? as usize;
        self.text[start..].lines().next()
    }

    /// The word itself and its base form, with the numbers of their meanings.
    fn find(&self, word: &str) -> Vec<(&str, &str)> {
        let own = self.look_up(word);
        // An irregular form: `ran` stands there with `=run`.
        if let Some(base) = own.and_then(|(_, ids)| ids.strip_prefix('=')) {
            return self.look_up(base).into_iter().collect();
        }
        // `stopped` is an adjective as well as a form of `stop`.
        let form = own.is_none() || word.ends_with("ed") || word.ends_with("ing");
        let base = form.then(|| self.base_form(word)).flatten();
        own.into_iter().chain(base).collect()
    }

    fn base_form(&self, word: &str) -> Option<(&str, &str)> {
        const ENDINGS: [(&str, &str); 14] = [
            ("ies", "y"),
            ("es", ""),
            ("es", "e"),
            ("s", ""),
            ("ied", "y"),
            ("ed", ""),
            ("ed", "e"),
            ("ing", ""),
            ("ing", "e"),
            ("ier", "y"),
            ("iest", "y"),
            ("er", ""),
            ("est", ""),
            ("'s", ""),
        ];
        ENDINGS.iter().find_map(|(ending, with)| {
            let stem = word.strip_suffix(ending).filter(|stem| stem.len() > 1)?;
            let doubled = stem.is_ascii() && stem.len() > 2 && {
                let bytes = stem.as_bytes();
                bytes[bytes.len() - 1] == bytes[bytes.len() - 2]
            };
            let base = format!("{stem}{with}");
            let whole = self
                .look_up(&base)
                .filter(|found| !found.1.starts_with('='));
            whole.or_else(|| {
                let single = doubled && with.is_empty();
                let found = single
                    .then(|| self.look_up(&stem[..stem.len() - 1]))
                    .flatten();
                found.filter(|found| !found.1.starts_with('='))
            })
        })
    }

    fn look_up(&self, word: &str) -> Option<(&str, &str)> {
        let words = self.lines.get(self.words..)?;
        let key = |at: u32| {
            self.text[at as usize..]
                .split(['\t', '\n'])
                .next()
                .unwrap_or_default()
        };
        let index = words.binary_search_by(|&at| key(at).cmp(word)).ok()?;
        self.line(self.words + index)?.split_once('\t')
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn has(word: &str, other: &str) -> bool {
        synonyms(word, Language::EnglishUs)
            .iter()
            .any(|m| m.synonyms.iter().any(|s| s == other))
    }

    #[test]
    fn known_synonyms_are_found() {
        for (word, other) in [
            ("big", "large"),
            ("car", "automobile"),
            ("begin", "start"),
            ("quickly", "rapidly"),
        ] {
            assert!(has(word, other), "{word}: {other}");
        }
        assert!(has("Houses", "Firm") || has("houses", "firm"));
        assert!(has("ran", "operate"));
        assert!(has("stopped", "halt"));
        let hot = synonyms("hot", Language::EnglishUs);
        assert!(hot.iter().any(|m| m.opposites.iter().any(|o| o == "cold")));
        assert_eq!(hot[0].part, PartOfSpeech::Adjective);
        assert!(synonyms("qwzx", Language::EnglishUs).is_empty());
        assert!(synonyms("घर", Language::Nepali).is_empty());
        assert!(synonyms("", Language::EnglishUs).is_empty());
    }

    #[test]
    fn spelling_follows_the_country() {
        let all = |language| -> Vec<String> {
            synonyms("tint", language)
                .into_iter()
                .flat_map(|m| [m.synonyms, m.related].concat())
                .collect()
        };
        assert!(!all(Language::EnglishUs).contains(&"colour".to_owned()));
        assert!(!all(Language::EnglishUk).contains(&"color".to_owned()));
    }
}
