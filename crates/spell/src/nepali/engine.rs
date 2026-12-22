//! The Nepali dictionary: stems with how often they are used, verb stems, and
//! the rules for what is written onto them.

pub mod rules;

use std::collections::{HashMap, HashSet};

use crate::dawg::{Dawg, Node};
use crate::fuzzy::{self, Costs};
use rules::{Conjugation, TOLERATED, decode, encode, normalise};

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

impl Nepali {
    pub fn is_right(&self, word: &str, strict: bool) -> bool {
        let word = normalise(word);
        self.used(&word).is_some() && !(strict && self.standard(&word).is_some())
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
        let mut add = |text: String, cost: u8, used: u8| {
            let score = i32::from(cost) * 100 - i32::from(used) * 14;
            let known = found.entry(text).or_insert(score);
            *known = (*known).min(score);
        };
        if let Some(standard) = self.standard(&word) {
            add(standard, 0, 127);
        }
        for (variant, cost) in sound_variants(&word) {
            if let Some(used) = self.used(&variant) {
                add(variant, cost, used);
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
                add(decode(&close.word) + &rest, close.cost, close.value);
            }
        }
        if found.len() < 2 {
            for (variant, cost) in one_letter_away(&word) {
                if let Some(used) = self.used(&variant) {
                    add(variant, cost, used);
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
