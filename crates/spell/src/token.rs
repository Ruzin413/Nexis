//! Splits text into words, and leaves out what is not prose: links, e-mail
//! addresses, file names, code, numbers.

use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Script {
    Latin,
    Devanagari,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word {
    pub range: Range<usize>,
    pub script: Script,
    /// Part of a link, a file name, code or a number: never a problem.
    pub skip: bool,
}

pub fn is_joiner(c: char) -> bool {
    matches!(c, '\u{200c}' | '\u{200d}')
}

pub fn is_apostrophe(c: char) -> bool {
    matches!(c, '\'' | '\u{2019}' | '\u{2bc}')
}

/// Letters and signs of Devanagari; not its digits and full stops.
pub fn is_devanagari(c: char) -> bool {
    matches!(c, '\u{900}'..='\u{963}' | '\u{971}'..='\u{97f}')
}

pub fn is_latin(c: char) -> bool {
    c.is_ascii_alphabetic()
        || matches!(c, '\u{c0}'..='\u{24f}' | '\u{1e00}'..='\u{1eff}') && c.is_alphabetic()
}

fn script(c: char) -> Script {
    if is_latin(c) {
        Script::Latin
    } else if is_devanagari(c) {
        Script::Devanagari
    } else {
        Script::Other
    }
}

/// Marks that belong to the letter before them in any script.
fn is_mark(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36f}' | '\u{ad}') || is_joiner(c)
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || is_mark(c) || is_devanagari(c)
}

/// The words of a text, in order. An apostrophe inside a word belongs to it, a
/// hyphen does not. Letters of two scripts next to each other are two words.
pub fn words(text: &str) -> Vec<Word> {
    let mut out = Vec::new();
    let mut at = 0;
    for chunk in text.split_inclusive(char::is_whitespace) {
        let trimmed = chunk.trim_end();
        if !trimmed.is_empty() {
            chunk_words(text, at..at + trimmed.len(), &mut out);
        }
        at += chunk.len();
    }
    out
}

fn chunk_words(text: &str, chunk: Range<usize>, out: &mut Vec<Word>) {
    let first = out.len();
    let part = &text[chunk.clone()];
    let mut chars = part.char_indices().peekable();
    while let Some(&(start, c)) = chars.peek() {
        // U+02BC is a letter for Unicode, and an apostrophe begins no word.
        if !is_word_char(c) || is_mark(c) || is_apostrophe(c) {
            chars.next();
            continue;
        }
        let kind = script(c);
        let mut end = start;
        // 3rd, 2x4, २०७७मा: what follows a digit belongs to the number.
        let number = c.is_numeric();
        let mut digit = false;
        while let Some(&(at, c)) = chars.peek() {
            let inside = if is_apostrophe(c) {
                let next = part[at + c.len_utf8()..].chars().next();
                kind == Script::Latin && next.is_some_and(is_latin)
            } else {
                is_mark(c) || is_word_char(c) && (number || script(c) == kind || c.is_numeric())
            };
            if !inside {
                break;
            }
            digit |= c.is_numeric();
            end = at + c.len_utf8();
            chars.next();
        }
        // A joiner at the end is not part of what is wrong or right.
        let word = part[start..end].trim_end_matches(|c| is_joiner(c) || c == '\u{ad}');
        out.push(Word {
            range: chunk.start + start..chunk.start + start + word.len(),
            script: kind,
            skip: digit,
        });
    }
    if out.len() > first && is_code(part) {
        out[first..].iter_mut().for_each(|word| word.skip = true);
    }
}

/// Links, addresses, paths, file names and pieces of code.
fn is_code(chunk: &str) -> bool {
    let inner = chunk.trim_matches(|c: char| {
        matches!(
            c,
            '(' | ')' | '[' | ']' | '"' | '\'' | '“' | '”' | '‘' | '’'
        ) || matches!(c, ',' | ';' | ':' | '!' | '?' | '.' | '।' | '…')
    });
    if inner.is_empty() {
        return false;
    }
    if inner.contains(['@', '\\', '_', '=', '{', '}', '<', '>', '|', '~', '^', '`'])
        || inner.contains("://")
        || inner.contains("::")
        || inner.contains("()")
        || inner.starts_with(['#', '$', '%', '/', '-'])
        || inner
            .get(..4)
            .is_some_and(|start| start.eq_ignore_ascii_case("www."))
    {
        return !inner.chars().all(|c| is_devanagari(c) || c == '-');
    }
    // A dot or colon between letters: `readme.txt`, `nexis.com`, `U.S.A`. A
    // missing space ("end.Then") is told apart by the capital after the dot.
    let bytes = inner.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b != b'.' || i == 0 || i + 1 == bytes.len() {
            continue;
        }
        let (before, after) = (bytes[i - 1], bytes[i + 1]);
        if !before.is_ascii_alphanumeric() || !after.is_ascii_alphanumeric() {
            continue;
        }
        let sentence = before.is_ascii_lowercase()
            && after.is_ascii_uppercase()
            && bytes.get(i + 2).is_some_and(|b| b.is_ascii_lowercase());
        if !sentence {
            return true;
        }
    }
    // More than one slash is a path; one is "and/or".
    bytes.iter().filter(|&&b| b == b'/').count() > 1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(text: &str) -> Vec<&str> {
        let words = words(text).into_iter().filter(|w| !w.skip);
        words.map(|w| &text[w.range]).collect()
    }

    #[test]
    fn words_and_their_marks_stay_together() {
        assert_eq!(
            kept("Don’t stop, it's well-known."),
            ["Don’t", "stop", "it's", "well", "known"]
        );
        assert_eq!(
            kept("the dogs' 'quoted' words"),
            ["the", "dogs", "quoted", "words"]
        );
        assert_eq!(kept("नेपालमा ५ जना र्‍यो।"), ["नेपालमा", "जना", "र्‍यो"]);
        assert_eq!(kept("Wordमा file"), ["Word", "मा", "file"]);
        assert_eq!(kept("and/or"), ["and", "or"]);
        assert_eq!(kept("the end.Then we"), ["the", "end", "Then", "we"]);
        assert_eq!(
            kept("ʼ ʼtis camʼon камʼя 'ʼ'"),
            ["tis", "camʼon", "кам", "я"]
        );
    }

    #[test]
    fn code_and_addresses_are_left_out() {
        for text in [
            "https://nexis.example/helo",
            "(www.exampel.com)",
            "ram@exmple.com.np,",
            "C:\\Usres\\file",
            "/usr/lcoal/bin",
            "raedme.txt",
            "snake_csae",
            "foo::baar",
            "#hashtga",
            "a=bb",
            "H2O",
            "3rd",
            "2x4",
            "e.g.",
            "U.S.A.",
        ] {
            assert_eq!(kept(text), Vec::<&str>::new(), "{text}");
        }
    }
}
