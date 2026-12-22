//! The letters of the English word list.

use crate::token::{is_apostrophe, is_joiner};

pub const ACCENTED: &str = "éèêëáàâäãåíìîïóòôöõøúùûüçñæœßýš";

/// Puts a word into the letters of the word list.
pub fn encode(word: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(word.len());
    for c in word.chars() {
        if c.is_ascii_alphabetic() {
            out.push(c as u8);
        } else if is_apostrophe(c) {
            out.push(b'\'');
        } else if is_joiner(c) || c == '\u{ad}' {
        } else {
            let lower = c.to_lowercase().next()?;
            out.push(ACCENTED.chars().position(|a| a == lower)? as u8 + 1);
        }
    }
    Some(out)
}

pub fn decode(word: &[u8]) -> String {
    let letter = |&b: &u8| match b {
        1..32 => ACCENTED.chars().nth(b as usize - 1).unwrap_or('?'),
        _ => b as char,
    };
    word.iter().map(letter).collect()
}

/// The letter without its accent: `é` is `e`. Other letters stay.
pub fn plain(c: char) -> char {
    match c {
        'é' | 'è' | 'ê' | 'ë' | 'É' => 'e',
        'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'æ' => 'a',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' | 'œ' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        'ñ' => 'n',
        'ý' => 'y',
        'ß' | 'š' => 's',
        _ => c.to_ascii_lowercase(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Case {
    Lower,
    /// Only the first letter is a capital.
    First,
    Upper,
    Mixed,
}

pub fn case_of(word: &str) -> Case {
    let mut upper = 0;
    let mut lower = 0;
    let mut first = false;
    for (i, c) in word.chars().filter(|c| c.is_alphabetic()).enumerate() {
        if c.is_uppercase() {
            upper += 1;
            first |= i == 0;
        } else {
            lower += 1;
        }
    }
    match (upper, lower) {
        (0, _) => Case::Lower,
        (1, 1..) if first => Case::First,
        (_, 0) => Case::Upper,
        _ => Case::Mixed,
    }
}

pub fn capital(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}
