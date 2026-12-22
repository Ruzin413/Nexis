//! The English dictionary: which words are right, and what a wrong one was
//! meant to be.

use crate::Language;
use crate::dawg::{Dawg, Node};
use crate::fuzzy::{self, Costs, LONGEST};
use crate::letters::{ACCENTED, Case, capital, case_of, decode, encode};

/// Values of the word list: spelled so everywhere, only in the US, only in the
/// UK; each with 42 steps of how often the word is used. Step 0 is a word that
/// is right but never suggested.
pub const STEPS: u8 = 42;
const US_ONLY: u8 = 1;
const UK_ONLY: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Right,
    /// The word exists, but not with these small and capital letters.
    Case,
    Unknown,
}

/// Parts that make new words with nearly any other.
const PREFIXES: [&str; 24] = [
    "non", "anti", "multi", "micro", "mini", "super", "hyper", "cyber", "eco", "bio", "geo",
    "neuro", "nano", "mega", "meta", "inter", "semi", "pseudo", "auto", "electro", "crypto",
    "tele", "ultra", "agro",
];

#[derive(Clone, Copy)]
pub struct English {
    dawg: Dawg,
    language: Language,
}

impl English {
    pub fn new(language: Language) -> Self {
        Self {
            dawg: Dawg::new(crate::data::files().english),
            language,
        }
    }

    fn step(&self, value: u8) -> Option<u8> {
        let only = value / STEPS;
        let here = match self.language {
            Language::EnglishUk => only != US_ONLY,
            _ => only != UK_ONLY,
        };
        here.then_some(value % STEPS)
    }

    /// How often a word is used, 0 to 41, when it is spelled right.
    pub fn frequency(&self, word: &str) -> Option<u8> {
        self.step(self.dawg.get(&encode(word)?)?)
    }

    pub fn verdict(&self, word: &str) -> Verdict {
        let Some(letters) = encode(word) else {
            // A letter no English word has: a foreign name.
            return Verdict::Right;
        };
        let case = case_of(word);
        let verdict = self.whole(&letters, case);
        if verdict == Verdict::Right {
            return verdict;
        }
        if let Some(owner) = letters
            .strip_suffix(b"'s")
            .or_else(|| letters.strip_suffix(b"'S"))
        {
            let owner_case = case_of(&decode(owner));
            return self.whole(owner, owner_case);
        }
        if verdict == Verdict::Unknown && letters.len() >= 7 && case != Case::Upper {
            let lower = letters.to_ascii_lowercase();
            for prefix in PREFIXES {
                if let Some(rest) = lower.strip_prefix(prefix.as_bytes())
                    && rest.len() >= 4
                    && self
                        .dawg
                        .get(rest)
                        .and_then(|v| self.step(v))
                        .is_some_and(|f| f >= 12)
                {
                    return Verdict::Right;
                }
            }
        }
        verdict
    }

    fn whole(&self, letters: &[u8], case: Case) -> Verdict {
        let mut verdict = Verdict::Unknown;
        self.any_case(Dawg::ROOT, letters, 0, true, case, &mut verdict);
        verdict
    }

    /// Follows the word in small and capital letters. `fits` says whether the
    /// capitals so far are allowed.
    fn any_case(
        &self,
        node: Node,
        letters: &[u8],
        at: usize,
        fits: bool,
        case: Case,
        verdict: &mut Verdict,
    ) {
        if *verdict == Verdict::Right {
            return;
        }
        let Some(&typed) = letters.get(at) else {
            if self.dawg.value(node).and_then(|v| self.step(v)).is_some() {
                *verdict = if fits { Verdict::Right } else { Verdict::Case };
            }
            return;
        };
        if let Some(next) = self.dawg.child(node, typed) {
            self.any_case(next, letters, at + 1, fits, case, verdict);
        }
        if typed.is_ascii_uppercase() {
            if let Some(next) = self.dawg.child(node, typed.to_ascii_lowercase()) {
                let fits = fits && (at == 0 || case == Case::Upper);
                self.any_case(next, letters, at + 1, fits, case, verdict);
            }
        } else if typed.is_ascii_lowercase()
            && let Some(next) = self.dawg.child(node, typed.to_ascii_uppercase())
        {
            self.any_case(next, letters, at + 1, false, case, verdict);
        }
    }

    /// The common name that a word in small letters stands for: `Nepal` for
    /// `nepal`, but not `HTTP` for `http`.
    pub fn name(&self, word: &str, least_used: u8) -> Option<String> {
        let name = capital(word);
        let used = self.frequency(&name).or_else(|| {
            let owner = name.strip_suffix("'s").or(name.strip_suffix("’s"));
            self.frequency(owner?)
        });
        used.filter(|&f| f >= least_used).map(|_| name)
    }

    /// What the word was meant to be, the likeliest first.
    pub fn suggest(&self, word: &str, most: usize) -> Vec<String> {
        let mut ranked = self.ranked(word, 24);
        if ranked.is_empty() && word.len() > 7 {
            ranked = self.ranked(word, 36);
        }
        let mut out: Vec<String> = Vec::new();
        let small = word.to_lowercase().replace('\u{2019}', "'");
        if let Some(meant) = crate::autocorrect::known_slip(&small)
            && meant.split(' ').all(|w| self.verdict(w) == Verdict::Right)
        {
            out.push(match case_of(word) {
                Case::Upper => meant.to_uppercase(),
                Case::First => capital(meant),
                _ => meant.to_owned(),
            });
        }
        for (text, _) in ranked {
            if text != word && !out.contains(&text) {
                out.push(text);
                if out.len() == most {
                    break;
                }
            }
        }
        out
    }

    /// The cost of the nearest common word, for deciding whether an unknown
    /// name is a slip. Capitals do not count.
    pub fn nearest(&self, word: &str, least_used: u8) -> Option<u8> {
        let letters = encode(word)?;
        let letters = letters.to_ascii_lowercase();
        let found = fuzzy::search(&self.dawg, &letters, &Slips { caps: true }, 10);
        let used = found
            .iter()
            .filter(|m| self.step(m.value).is_some_and(|f| f >= least_used));
        used.map(|m| m.cost).min()
    }

    fn ranked(&self, word: &str, limit: u8) -> Vec<(String, i32)> {
        let Some(letters) = encode(word) else {
            return Vec::new();
        };
        let case = case_of(word);
        let (base, owner) = match letters.strip_suffix(b"'s") {
            Some(base) if base.len() > 1 => (base.to_vec(), "'s"),
            _ => (letters, ""),
        };
        if base.is_empty() || base.len() > LONGEST {
            return Vec::new();
        }
        let typed = base.to_ascii_lowercase();
        let caps = matches!(case, Case::First | Case::Upper);
        let slips = Slips { caps };
        // One slip in a word of three letters already leaves little of it.
        let limit = limit.min(match typed.len() {
            0..=2 => 10,
            3 => 12,
            4 => 17,
            5 => 20,
            _ => u8::MAX,
        });
        let mut best: Vec<(String, i32)> = Vec::new();
        let mut add = |word: String, score: i32| match best.iter_mut().find(|(w, _)| *w == word) {
            Some(known) => known.1 = known.1.min(score),
            None => best.push((word, score)),
        };
        let score = |cost: u8, step: u8| i32::from(cost) * 100 + i32::from(STEPS - step) * 38;
        let mut take = |typed: &[u8], limit: u8, extra: u8| {
            for found in fuzzy::search(&self.dawg, typed, &slips, limit) {
                if let Some(step) = self.step(found.value).filter(|&f| f > 0) {
                    add(decode(&found.word), score(found.cost + extra, step));
                }
            }
        };
        take(&typed, limit, 0);
        for (variant, cost) in sounds(&typed) {
            if limit > cost {
                take(&variant, (limit - cost).min(10), cost);
            }
        }
        // Two words written as one; not often what was meant.
        for at in 1..typed.len() {
            let (left, right) = typed.split_at(at);
            let used = |part: &[u8]| {
                let short = part.len() == 1 && part != b"a" && part != b"i";
                self.dawg
                    .get(part)
                    .and_then(|v| self.step(v))
                    .filter(|&f| !short && f >= 20)
            };
            if let (Some(a), Some(b)) = (used(left), used(right)) {
                add(
                    format!("{} {}", decode(left), decode(right)),
                    score(12, a.min(b)),
                );
            }
        }
        best.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
        best.truncate(24);
        for (text, _) in &mut best {
            *text = match case {
                Case::Upper if word.chars().count() > 1 => text.to_uppercase(),
                Case::First => capital(text),
                _ => std::mem::take(text),
            } + owner;
        }
        best
    }
}

/// How a word is misspelled by sound: what was typed, what is right, the cost.
const SOUNDS: [(&str, &str, u8); 58] = [
    ("f", "ph", 6),
    ("ph", "f", 7),
    ("f", "gh", 9),
    ("k", "ch", 8),
    ("k", "que", 8),
    ("shun", "tion", 7),
    ("shun", "sion", 8),
    ("tion", "sion", 6),
    ("sion", "tion", 6),
    ("cion", "tion", 6),
    ("tion", "ssion", 8),
    ("cian", "tion", 8),
    ("tian", "tion", 6),
    ("sh", "ti", 8),
    ("sh", "ci", 8),
    ("ant", "ent", 5),
    ("ent", "ant", 5),
    ("ance", "ence", 5),
    ("ence", "ance", 5),
    ("able", "ible", 5),
    ("ible", "able", 5),
    ("er", "re", 6),
    ("el", "le", 6),
    ("al", "le", 7),
    ("ley", "ly", 7),
    ("ly", "lly", 5),
    ("y", "ey", 7),
    ("y", "ie", 8),
    ("ys", "ies", 6),
    ("ie", "y", 8),
    ("ei", "ie", 5),
    ("ie", "ei", 5),
    ("oo", "ou", 7),
    ("u", "ou", 7),
    ("ow", "ou", 7),
    ("ou", "ow", 7),
    ("ee", "ea", 6),
    ("ea", "ee", 6),
    ("ay", "ai", 7),
    ("ai", "ei", 7),
    ("i", "igh", 8),
    ("ite", "ight", 7),
    ("aut", "aught", 8),
    ("ot", "ought", 9),
    ("n", "kn", 7),
    ("r", "wr", 8),
    ("w", "wh", 5),
    ("s", "ps", 9),
    ("s", "sc", 6),
    ("k", "ck", 6),
    ("c", "ck", 6),
    ("x", "cks", 9),
    ("kw", "qu", 7),
    ("j", "dge", 9),
    ("ge", "dge", 6),
    ("ch", "tch", 6),
    ("us", "ous", 6),
    ("yze", "ize", 7),
];

fn sounds(typed: &[u8]) -> Vec<(Vec<u8>, u8)> {
    let mut out = Vec::new();
    for (wrong, right, cost) in SOUNDS {
        for at in 0..typed.len() {
            if typed[at..].starts_with(wrong.as_bytes()) {
                let mut variant = typed[..at].to_vec();
                variant.extend_from_slice(right.as_bytes());
                variant.extend_from_slice(&typed[at + wrong.len()..]);
                // "phph" for "ph": the rule would run into itself.
                if variant.len() <= LONGEST && !typed[at..].starts_with(right.as_bytes()) {
                    out.push((variant, cost));
                }
            }
        }
    }
    out
}

struct Slips {
    /// The word was typed with a capital: a name costs nothing more.
    caps: bool,
}

const KEYS: [&[u8]; 3] = [b"qwertyuiop", b"asdfghjkl", b"zxcvbnm"];

fn place(key: u8) -> Option<(i32, i32)> {
    KEYS.iter().zip(0..).find_map(|(row, y)| {
        let x = row.iter().position(|&k| k == key)? as i32;
        Some((x * 2 + y, y))
    })
}

fn neighbours(a: u8, b: u8) -> bool {
    match (place(a), place(b)) {
        (Some(a), Some(b)) => (a.0 - b.0).abs() <= 2 && (a.1 - b.1).abs() <= 1,
        _ => false,
    }
}

fn is_vowel(b: u8) -> bool {
    matches!(b, b'a' | b'e' | b'i' | b'o' | b'u' | b'y')
}

/// The plain letter of one with an accent, in small letters.
fn plain(b: u8) -> u8 {
    match b {
        1..32 => crate::letters::plain(ACCENTED.chars().nth(b as usize - 1).unwrap_or('?')) as u8,
        _ => b.to_ascii_lowercase(),
    }
}

fn alike(a: u8, b: u8) -> bool {
    const PAIRS: [&[u8; 2]; 14] = [
        b"ck", b"cs", b"sz", b"gj", b"fv", b"mn", b"dt", b"bp", b"qk", b"xs", b"iy", b"uw", b"vw",
        b"gk",
    ];
    PAIRS
        .iter()
        .any(|p| p[0] == a && p[1] == b || p[1] == a && p[0] == b)
}

impl Costs for Slips {
    fn replaced(&self, typed: u8, right: u8) -> u8 {
        let (a, b) = (plain(typed), plain(right));
        if a == b {
            // Another case or an accent.
            return if right.is_ascii_uppercase() && self.caps {
                0
            } else {
                2
            };
        }
        let cost = if is_vowel(a) && is_vowel(b) {
            7
        } else if alike(a, b) {
            8
        } else if neighbours(a, b) {
            9
        } else {
            12
        };
        cost + if right.is_ascii_uppercase() && !self.caps {
            2
        } else {
            0
        }
    }

    fn missing(&self, before: u8, right: u8) -> u8 {
        match right {
            b'\'' => 2,
            _ if before == 0 => 13,
            _ if plain(before) == plain(right) => 5,
            _ if is_vowel(plain(right)) => 8,
            _ => 10,
        }
    }

    fn extra(&self, before: u8, typed: u8) -> u8 {
        match typed {
            b'\'' => 2,
            _ if before == 0 => 12,
            _ if plain(before) == plain(typed) => 5,
            _ if is_vowel(plain(typed)) => 9,
            _ => 10,
        }
    }

    fn swapped(&self, _: u8, _: u8) -> u8 {
        6
    }
}
