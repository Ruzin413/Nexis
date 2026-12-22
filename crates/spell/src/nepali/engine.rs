//! The Nepali dictionary: stems with how often they are used, verb stems, and
//! the rules for what is written onto them.

use std::collections::{HashMap, HashSet};

use super::rules::{self, Conjugation, TOLERATED, decode, encode, normalise};
use crate::dawg::{Dawg, Node};
use crate::fuzzy::{self, Costs};

#[derive(Clone, Copy)]
pub struct Nepali {
    words: Dawg,
    verbs: Dawg,
}

impl Default for Nepali {
    fn default() -> Self {
        let files = crate::data::files();
        Self {
            words: Dawg::new(files.nepali),
            verbs: Dawg::new(files.nepali_verbs),
        }
    }
}

/// How often a word made from a verb stem counts as used.
const VERB_FORM: u8 = 25;
/// A stem that the texts have about a hundred times.
const COMMON: u8 = 35;

/// Endings that make a new word of a common noun: अध्यक्षीय, कार्डधारी.
const DERIVED: [&str; 14] = [
    "ीय",
    "ता",
    "त्व",
    "वाद",
    "वादी",
    "धारी",
    "कारी",
    "कर्ता",
    "शील",
    "शीलता",
    "मय",
    "विद",
    "विद्",
    "पन",
];

impl Nepali {
    pub fn is_right(&self, word: &str, strict: bool) -> bool {
        let word = normalise(word);
        // The sign of the breath at the end is often meant as a colon.
        let word = word.trim_end_matches('ः');
        if word.is_empty() {
            return true;
        }
        (self.used(word).is_some() || self.is_made_of_two(word))
            && !(strict && self.standard(word).is_some())
    }

    /// Whether an unknown word is a slip and not a name, a foreign word or a
    /// rare one: something common is very near.
    pub fn is_slip(&self, word: &str) -> bool {
        let word = normalise(word);
        let word = word.trim_end_matches('ः');
        if is_impossible(word) || quick_variants(word).any(|other| self.used(&other).is_some()) {
            return true;
        }
        let mut near = false;
        let mut parts = 0;
        rules::stems(word, &mut |stem| {
            // Short beginnings are near to everything.
            let count = stem.chars().count();
            if !word.starts_with(stem) || stem != word && count < 4 || parts == 4 {
                return parts == 4;
            }
            parts += 1;
            let limit = match count {
                0..=3 => 4,
                4 => 8,
                5..=8 => 12,
                _ => 14,
            };
            let common = if count > 6 { COMMON - 10 } else { COMMON };
            let letters = encode(stem).unwrap_or_default();
            let close = fuzzy::search(&self.words, &letters, &Slips, limit);
            near = close
                .iter()
                .any(|m| m.value >= common + 3 * m.cost.saturating_sub(4));
            near
        });
        near
    }

    /// A common word with an ending, or two common words written as one.
    fn is_made_of_two(&self, word: &str) -> bool {
        let common = |stem: &str| {
            encode(stem)
                .and_then(|letters| self.words.get(&letters))
                .is_some_and(|used| used >= COMMON)
        };
        rules::stems(word, &mut |stem| {
            if DERIVED.iter().any(|ending| {
                let base = stem.strip_suffix(ending);
                base.is_some_and(|base| base.chars().count() > 2 && common(base))
            }) {
                return true;
            }
            let count = stem.chars().count();
            stem.char_indices()
                .enumerate()
                .filter(|&(i, (_, c))| i > 2 && i + 3 < count && matches!(c, 'अ'..='ह'))
                .any(|(_, (at, _))| {
                    let (left, right) = stem.split_at(at);
                    !left.ends_with('्') && common(left) && common(right)
                })
        })
    }

    /// How often the word it is made of is used, 0 to 127.
    fn used(&self, word: &str) -> Option<u8> {
        let mut used = None;
        rules::stems(word, &mut |stem| {
            used = self.stem(stem);
            used.is_some()
        });
        used
    }

    fn stem(&self, stem: &str) -> Option<u8> {
        let letters = encode(stem)?;
        self.words.get(&letters).or_else(|| {
            let positive = letters.strip_prefix(&[0x28]).filter(|rest| rest.len() > 1);
            (self.is_verb(stem, &letters)
                || positive.is_some_and(|rest| self.is_verb(&stem['न'.len_utf8()..], rest)))
            .then_some(VERB_FORM)
        })
    }

    fn is_verb(&self, form: &str, letters: &[u8]) -> bool {
        let mut node: Node = Dawg::ROOT;
        for (at, &letter) in letters.iter().enumerate() {
            let Some(next) = self.verbs.child(node, letter) else {
                return false;
            };
            node = next;
            let Some(kinds) = self.verbs.value(node) else {
                continue;
            };
            // Every letter of the Devanagari block has three bytes.
            let ending = &form[(at + 1) * 3..];
            let fits = |kind: Conjugation| {
                kinds & 1 << kind as u8 != 0 && rules::is_verb_ending(kind, ending)
            };
            if Conjugation::ALL.into_iter().any(fits) {
                return true;
            }
        }
        false
    }

    /// The school spelling of a word in one of the widespread other ones.
    fn standard(&self, word: &str) -> Option<String> {
        TOLERATED.iter().find_map(|(wide, standard)| {
            let at = word.rfind(wide)?;
            let other = [&word[..at], standard, &word[at + wide.len()..]].concat();
            self.used(&other).map(|_| other)
        })
    }

    pub fn suggest(&self, word: &str, most: usize) -> Vec<String> {
        let word = normalise(word);
        let mut found: HashMap<String, i32> = HashMap::new();
        let add = |found: &mut HashMap<String, i32>, text: String, cost: u8, used: u8| {
            // घर was meant more often than घरै, which stresses it.
            let stress = text.ends_with('ै') && !word.ends_with('ै');
            let score = i32::from(cost) * 100 - i32::from(used) * 14 + if stress { 500 } else { 0 };
            let known = found.entry(text).or_insert(score);
            *known = (*known).min(score);
        };
        if let Some(standard) = self.standard(&word) {
            add(&mut found, standard, 0, 127);
        }
        for (variant, cost) in sound_variants(&word) {
            if let Some(used) = self.used(&variant) {
                add(&mut found, variant, cost, used);
            }
        }
        let mut parts: Vec<(String, String)> = Vec::new();
        rules::stems(&word, &mut |stem| {
            if word.starts_with(stem) && parts.len() < 5 {
                parts.push((stem.to_owned(), word[stem.len()..].to_owned()));
            }
            false
        });
        for (stem, rest) in parts {
            let Some(letters) = encode(&stem) else {
                continue;
            };
            let limit = match letters.len() {
                0..=2 => 8,
                3 | 4 => 12,
                _ => 20,
            };
            for close in fuzzy::search(&self.words, &letters, &Slips, limit) {
                add(
                    &mut found,
                    decode(&close.word) + &rest,
                    close.cost,
                    close.value,
                );
            }
        }
        if found.len() < 2 {
            for (variant, cost) in one_letter_away(&word) {
                if let Some(used) = self.used(&variant) {
                    add(&mut found, variant, cost, used);
                }
            }
        }
        found.remove(&word);
        let mut ranked: Vec<(String, i32)> = found.into_iter().collect();
        ranked.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
        // The strict spelling is the better offer of two.
        ranked.truncate(most);
        ranked.into_iter().map(|(text, _)| text).collect()
    }
}

fn is_sign(c: char) -> bool {
    matches!(c, 'ा'..='ौ' | '्')
}

/// Two vowel signs on one letter, or one without a letter: `माा`, `खेलद्ा`.
fn is_impossible(word: &str) -> bool {
    let mut before = '्';
    word.chars().any(|c| {
        let bad = is_sign(c) && (is_sign(before) || matches!(before, 'अ'..='औ'));
        before = c;
        bad
    })
}

/// The commonest slips of all, one at a time: a long or short vowel, ब for व,
/// श for स, and a halant left out: `छन` for `छन्`.
fn quick_variants(word: &str) -> impl Iterator<Item = String> + '_ {
    const PAIRS: [(char, char); 6] = [
        ('ि', 'ी'),
        ('ु', 'ू'),
        ('इ', 'ई'),
        ('उ', 'ऊ'),
        ('ब', 'व'),
        ('श', 'स'),
    ];
    let other = |c: char| {
        PAIRS.iter().find_map(|&(a, b)| match c {
            _ if c == a => Some(b),
            _ if c == b => Some(a),
            _ => None,
        })
    };
    let swapped = word.char_indices().filter_map(move |(at, c)| {
        let c_after = &word[at + c.len_utf8()..];
        Some(format!("{}{}{c_after}", &word[..at], other(c)?))
    });
    let halant = word.char_indices().skip(1).filter_map(move |(at, c)| {
        let (left, right) = word.split_at(at);
        let letters = matches!(c, 'क'..='ह') && left.ends_with(|c| matches!(c, 'क'..='ह'));
        letters.then(|| format!("{left}्{right}"))
    });
    let last = word.ends_with(|c| matches!(c, 'क'..='ह'));
    swapped.chain(halant).chain(last.then(|| format!("{word}्")))
}

/// What is mixed up because it sounds the same, or nearly.
const ALIKE: &[(char, char, u8)] = &[
    ('ि', 'ी', 3),
    ('ु', 'ू', 3),
    ('इ', 'ई', 3),
    ('उ', 'ऊ', 3),
    ('श', 'स', 4),
    ('ष', 'श', 4),
    ('ष', 'स', 4),
    ('ब', 'व', 4),
    ('ण', 'न', 4),
    ('ं', 'ँ', 3),
    ('ट', 'त', 7),
    ('ठ', 'थ', 7),
    ('ड', 'द', 7),
    ('ढ', 'ध', 7),
    ('ङ', 'ं', 4),
    ('ए', 'य', 6),
    ('े', 'ै', 6),
    ('ो', 'ौ', 6),
    ('क', 'ख', 8),
    ('ग', 'घ', 8),
    ('च', 'छ', 8),
    ('ज', 'झ', 8),
    ('प', 'फ', 8),
    ('ब', 'भ', 8),
    ('त', 'थ', 8),
    ('द', 'ध', 8),
    ('ट', 'ठ', 8),
    ('ड', 'ढ', 8),
];

/// The same with more than one letter.
const ALIKE_GROUPS: &[(&str, &str, u8)] = &[
    ("क्ष", "छ", 5),
    ("छ", "क्ष", 6),
    ("क्ष्य", "क्ष", 4),
    ("क्ष", "क्ष्य", 5),
    ("ज्ञ", "ग्य", 5),
    ("ग्य", "ज्ञ", 4),
    ("रि", "ऋ", 6),
    ("ऋ", "रि", 6),
    ("्रि", "ृ", 5),
    ("ृ", "्रि", 5),
    ("ध्य", "द्य", 5),
    ("ध", "द्ध", 5),
    ("द्ध", "ध", 6),
    ("ध्द", "द्ध", 3),
    ("द्व", "द्ध", 5),
    ("ध", "द्य", 6),
    ("त्त", "त्", 6),
    ("त्व", "त्त्व", 5),
    ("ंग", "ङ्ग", 3),
    ("ंक", "ङ्क", 3),
    ("ंघ", "ङ्घ", 3),
    ("ंच", "ञ्च", 3),
    ("ंज", "ञ्ज", 3),
    ("ंट", "ण्ट", 3),
    ("ंड", "ण्ड", 3),
    ("ंत", "न्त", 3),
    ("ंद", "न्द", 3),
    ("ंध", "न्ध", 3),
    ("ंप", "म्प", 3),
    ("ंब", "म्ब", 3),
    ("ंव", "म्ब", 4),
    ("ंभ", "म्भ", 3),
    ("न्ड", "ण्ड", 3),
    ("न्ट", "ण्ट", 4),
    ("यी", "ई", 5),
    ("ई", "यी", 5),
    ("यो", "एको", 8),
];

/// The word with up to three such mix-ups put right.
fn sound_variants(word: &str) -> Vec<(String, u8)> {
    let mut out: Vec<(String, u8)> = vec![(word.to_owned(), 0)];
    let mut known: HashSet<String> = HashSet::from([word.to_owned()]);
    let mut from = 0;
    for _ in 0..3 {
        let to = out.len();
        for i in from..to {
            let (base, cost) = out[i].clone();
            for (at, c) in base.char_indices() {
                let mut put = |len: usize, with: &str, more: u8| {
                    if out.len() < 1500 {
                        let text = [&base[..at], with, &base[at + len..]].concat();
                        if known.insert(text.clone()) {
                            out.push((text, cost + more));
                        }
                    }
                };
                for &(a, b, more) in ALIKE {
                    if c == a || c == b {
                        let other = if c == a { b } else { a };
                        put(c.len_utf8(), other.encode_utf8(&mut [0; 4]), more);
                    }
                }
                for (typed, right, more) in ALIKE_GROUPS {
                    if base[at..].starts_with(typed) {
                        put(typed.len(), right, *more);
                    }
                }
            }
        }
        from = to;
        if out.len() > 400 {
            break;
        }
    }
    out
}

fn one_letter_away(word: &str) -> Vec<(String, u8)> {
    let letters: Vec<char> = word.chars().collect();
    if letters.len() > 24 || letters.len() < 3 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let all = || ('\u{901}'..='\u{903}').chain('अ'..='ह').chain('ा'..='्');
    for at in 0..=letters.len() {
        let (left, right) = letters.split_at(at);
        let join = |middle: &[char], right: &[char]| {
            left.iter().chain(middle).chain(right).collect::<String>()
        };
        for c in all() {
            out.push((join(&[c], right), 10));
            if let [_, rest @ ..] = right {
                out.push((join(&[c], rest), 11));
            }
        }
        if let [_, rest @ ..] = right {
            out.push((join(&[], rest), 10));
        }
        if let [a, b, rest @ ..] = right {
            out.push((join(&[*b, *a], rest), 8));
        }
    }
    out
}

struct Slips;

fn sign(label: u8) -> bool {
    // Vowel signs, nasal signs and the halant.
    matches!(label, 0x01..=0x03 | 0x3e..=0x4d)
}

impl Costs for Slips {
    fn replaced(&self, typed: u8, right: u8) -> u8 {
        let letter = |label: u8| char::from_u32(0x900 + u32::from(label)).unwrap_or(' ');
        let (a, b) = (letter(typed), letter(right));
        let alike = ALIKE
            .iter()
            .find(|p| p.0 == a && p.1 == b || p.0 == b && p.1 == a);
        match alike {
            Some(pair) => pair.2,
            None if sign(typed) && sign(right) => 9,
            None if sign(typed) != sign(right) => 14,
            None => 12,
        }
    }

    fn missing(&self, before: u8, right: u8) -> u8 {
        match right {
            _ if before == right => 6,
            0x01..=0x03 => 6,
            0x4d => 6,
            _ if sign(right) => 9,
            _ if before == 0 => 13,
            _ => 10,
        }
    }

    fn extra(&self, before: u8, typed: u8) -> u8 {
        self.missing(before, typed)
    }

    fn swapped(&self, _: u8, _: u8) -> u8 {
        7
    }
}
