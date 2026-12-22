//! AutoCorrect: what to replace while somebody types.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::{Arc, LazyLock};

use crate::check::english;
use crate::english::Verdict;
use crate::grammar::is_abbreviation;
use crate::letters::{Case, capital, case_of};
use crate::nepali::rules::normalise;
use crate::token::{is_devanagari, is_joiner, is_latin};
use crate::{Language, RunLanguage};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum Rule {
    /// The user's own pairs and our list of common slips: `teh`, `बिकास`.
    Replace,
    /// `THe` to `The`
    TwoCapitals,
    /// The first word after a full stop.
    SentenceStart,
    /// The first word of a paragraph or cell.
    ParagraphStart,
    /// `monday`, `january`, `i`, `kathmandu`
    Names,
    /// `tHE` to `The`; caps lock was left on.
    CapsLock,
    /// `"` and `'` to “ ” ‘ ’
    Quotes,
    /// `--` to a dash, ` - ` to a short one
    Dashes,
    /// `(c)`, `(r)`, `(tm)`, `...`, `->`, `=>`, `<->`
    Symbols,
    /// `1/2` to ½
    Fractions,
    /// `1st` with a raised `st`
    Ordinals,
    /// `|` after Nepali to `।`, and `.` after a Nepali verb
    FullStop,
    /// The endings of Nepali words: `हरु` to `हरू`, `लाइ` to `लाई`
    NepaliEndings,
}

impl Rule {
    pub const ALL: [Self; 13] = [
        Self::Replace,
        Self::TwoCapitals,
        Self::SentenceStart,
        Self::ParagraphStart,
        Self::Names,
        Self::CapsLock,
        Self::Quotes,
        Self::Dashes,
        Self::Symbols,
        Self::Fractions,
        Self::Ordinals,
        Self::FullStop,
        Self::NepaliEndings,
    ];

    /// What to write next to its check box.
    pub fn name(self) -> &'static str {
        match self {
            Self::Replace => "Replace common misspellings as you type",
            Self::TwoCapitals => "Correct TWo INitial CApitals",
            Self::SentenceStart => "Capitalize the first letter of sentences",
            Self::ParagraphStart => "Capitalize the first letter of paragraphs",
            Self::Names => "Capitalize names of days, months and places",
            Self::CapsLock => "Correct accidental use of cAPS LOCK",
            Self::Quotes => "Straight quotes to “curly quotes”",
            Self::Dashes => "Hyphens (--) to dash (—)",
            Self::Symbols => "Symbols: (c) to ©, -> to →, ... to …",
            Self::Fractions => "Fractions (1/2) to ½",
            Self::Ordinals => "Ordinals (1st) with superscript",
            Self::FullStop => "Nepali full stop: | to ।",
            Self::NepaliEndings => "Nepali word endings: हरु to हरू",
        }
    }
}

/// One replacement. Put the typed character into the document first, then make
/// this change as an undo step of its own: undo then takes back only the
/// replacement and leaves what was typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Correction {
    /// The bytes to replace, counted in the text before the caret with the
    /// typed character at its end.
    pub range: Range<usize>,
    pub text: String,
    pub rule: Rule,
    /// Bytes of `text` to raise: the `st` of `1st`.
    pub superscript: Option<Range<usize>>,
    /// Caps lock was on by mistake; switch it off where that is possible.
    pub turn_off_caps_lock: bool,
}

/// The rules and pairs. Cheap to clone.
#[derive(Clone, Debug, Default)]
pub struct AutoCorrect {
    off: Arc<HashSet<Rule>>,
    pairs: Arc<HashMap<String, String>>,
    never: Arc<HashSet<String>>,
}

/// A longer paragraph is only looked at this far back.
const FAR: usize = 2000;

impl AutoCorrect {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_on(&self, rule: Rule) -> bool {
        !self.off.contains(&rule)
    }

    pub fn set(&mut self, rule: Rule, on: bool) {
        let off = Arc::make_mut(&mut self.off);
        if on {
            off.remove(&rule);
        } else {
            off.insert(rule);
        }
    }

    /// A pair of the user. It goes before our own list; the same word on both
    /// sides, or [`AutoCorrect::never`], switches one of ours off.
    pub fn add_pair(&mut self, typed: &str, with: &str) {
        Arc::make_mut(&mut self.pairs).insert(own_form(typed), with.to_owned());
    }

    pub fn remove_pair(&mut self, typed: &str) {
        Arc::make_mut(&mut self.pairs).remove(&own_form(typed));
    }

    /// Our own list of slips, to show in the settings.
    pub fn built_in_pairs() -> impl Iterator<Item = (&'static str, &'static str)> {
        BUILT_IN.iter().map(|(&typed, &with)| (typed, with))
    }

    /// Never corrects this word again, for when the user took a replacement
    /// back. The caller stores it.
    pub fn never(&mut self, word: &str) {
        Arc::make_mut(&mut self.never).insert(own_form(word));
    }

    pub fn remove_never(&mut self, word: &str) {
        Arc::make_mut(&mut self.never).remove(&own_form(word));
    }

    /// `before` is the text of the paragraph up to the caret, without the
    /// character that was just typed. Enter is `'\n'`. Do not ask inside code
    /// or while a cell holds a formula.
    pub fn correct(&self, before: &str, typed: char, language: RunLanguage) -> Option<Correction> {
        if language == RunLanguage::Other {
            return None;
        }
        let mut skip = before.len().saturating_sub(FAR);
        while !before.is_char_boundary(skip) {
            skip += 1;
        }
        let text = format!("{}{typed}", &before[skip..]);
        let mut typing = Typing {
            own: self,
            before: &text[..text.len() - typed.len_utf8()],
            text: &text,
            typed,
            english: match language {
                RunLanguage::Is(Language::EnglishUk) => Language::EnglishUk,
                _ => Language::EnglishUs,
            },
            whole: skip == 0,
        };
        let mut found = typing.character().or_else(|| typing.word())?;
        found.range = found.range.start + skip..found.range.end + skip;
        Some(found)
    }
}

fn own_form(word: &str) -> String {
    normalise(word.trim())
        .replace('\u{2019}', "'")
        .to_lowercase()
}

struct Typing<'a> {
    own: &'a AutoCorrect,
    before: &'a str,
    /// `before` and the typed character.
    text: &'a str,
    typed: char,
    english: Language,
    /// `before` goes back to the start of the paragraph.
    whole: bool,
}

fn change(range: Range<usize>, text: impl Into<String>, rule: Rule) -> Option<Correction> {
    Some(Correction {
        range,
        text: text.into(),
        rule,
        superscript: None,
        turn_off_caps_lock: false,
    })
}

impl Typing<'_> {
    fn on(&self, rule: Rule) -> bool {
        self.own.is_on(rule)
    }

    /// Changes to the character itself and the signs next to it.
    fn character(&mut self) -> Option<Correction> {
        let at = self.before.len();
        let last = self.before.chars().next_back();
        match self.typed {
            // rock 'n' roll
            '\'' if self.on(Rule::Quotes) && self.before.ends_with(" ‘n") => {
                let start = at - "‘n".len();
                return change(start..self.text.len(), "’n’", Rule::Quotes);
            }
            '"' | '\'' if self.on(Rule::Quotes) => {
                let sign = self.quote(last)?;
                return change(at..self.text.len(), sign, Rule::Quotes);
            }
            '|' if self.on(Rule::FullStop) => {
                let nepali = |text: &str| {
                    text.trim_end().chars().next_back().is_some_and(|c| {
                        is_devanagari(c) || is_joiner(c) || matches!(c, '०'..='९' | '”' | '’' | ')')
                    }) && text.chars().any(is_devanagari)
                };
                if last == Some('।') {
                    return change(at - '।'.len_utf8()..self.text.len(), "॥", Rule::FullStop);
                }
                if nepali(self.before) {
                    return change(at..self.text.len(), "।", Rule::FullStop);
                }
            }
            _ => {}
        }
        if self.on(Rule::Symbols) {
            const SIGNS: [(&str, &str); 9] = [
                ("(c)", "©"),
                ("(C)", "©"),
                ("(r)", "®"),
                ("(R)", "®"),
                ("(tm)", "™"),
                ("(TM)", "™"),
                ("<->", "↔"),
                ("-->", "→"),
                ("...", "…"),
            ];
            for (signs, with) in SIGNS {
                if let Some(start) = self.text.strip_suffix(signs).map(str::len) {
                    // f(c), and the fourth dot of a row.
                    let before = self.text[..start].chars().next_back();
                    if signs.starts_with('(')
                        && before.is_some_and(char::is_alphanumeric)
                        && signs.len() < 4
                        || before == Some('.')
                    {
                        return None;
                    }
                    return change(start..self.text.len(), with, Rule::Symbols);
                }
            }
            for (signs, with) in [("->", "→"), ("=>", "⇒")] {
                if let Some(start) = self.text.strip_suffix(signs).map(str::len)
                    && !self.text[..start].ends_with(['-', '=', '<'])
                {
                    return change(start..self.text.len(), with, Rule::Symbols);
                }
            }
        }
        None
    }

    fn quote(&self, last: Option<char>) -> Option<&'static str> {
        let double = self.typed == '"';
        let opens = match last {
            None => true,
            Some(c) => {
                c.is_whitespace()
                    || matches!(c, '(' | '[' | '{' | '“' | '‘' | '—' | '–' | '/' | '=')
            }
        };
        if last.is_some_and(|c| c.is_ascii_digit()) {
            // 6" is six inches, unless a quotation is open.
            let (open, close) = if double {
                ('“', '”')
            } else {
                ('‘', '’')
            };
            let open = self.before.matches(open).count() > self.before.matches(close).count();
            if !open {
                return None;
            }
        }
        Some(match (double, opens) {
            (true, true) => "“",
            (true, false) => "”",
            (false, true) => "‘",
            (false, false) => "’",
        })
    }

    /// Changes to the word that the typed character ends.
    fn word(&mut self) -> Option<Correction> {
        let ends = self.typed.is_whitespace()
            || matches!(
                self.typed,
                '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '।' | '…' | '|'
            )
            || matches!(self.typed, '"' | '\'' | '”' | '’' | '/' | '-' | '–' | '—');
        if !ends || self.before.is_empty() {
            return None;
        }
        let chunk = self.before.rfind(char::is_whitespace).map_or(0, |at| {
            at + self.before[at..].chars().next().map_or(1, char::len_utf8)
        });
        if chunk == self.before.len() {
            return None;
        }
        self.number(chunk)
            .or_else(|| self.pair(chunk))
            .or_else(|| self.dash(chunk))
            .or_else(|| {
                let start = self.before.rfind(|c| !is_part(c)).map_or(0, |at| {
                    at + self.before[at..].chars().next().map_or(1, char::len_utf8)
                });
                // A dot, a slash or the like inside: an address or a file name.
                let lead = &self.before[chunk..start];
                if start == self.before.len()
                    || lead.contains(['.', '@', '\\', '_', '#', '=', '&', '<', '$'])
                    || lead.contains("//")
                    || matches!(self.typed, '/' | '-') && lead.contains('/')
                {
                    return None;
                }
                let word = &self.before[start..];
                if self.own.never.contains(&own_form(word)) {
                    return None;
                }
                if word.chars().any(is_devanagari) {
                    self.nepali(start, word)
                } else {
                    self.latin(start, word)
                }
            })
    }

    fn number(&self, chunk: usize) -> Option<Correction> {
        let open = self.before[chunk..].trim_start_matches(['(', '[', '“', '‘']);
        let start = self.before.len() - open.len();
        let range = start..self.before.len();
        if self.on(Rule::Fractions) && !matches!(self.typed, '/' | '-') {
            let sign = match open {
                "1/2" => "½",
                "1/4" => "¼",
                "3/4" => "¾",
                "1/3" => "⅓",
                "2/3" => "⅔",
                _ => "",
            };
            if !sign.is_empty() {
                return change(range, sign, Rule::Fractions);
            }
        }
        if self.on(Rule::Ordinals) && open.is_ascii() && open.len() > 2 {
            let (digits, letters) = open.split_at(open.len() - 2);
            if digits.len() < 10 && digits.bytes().all(|b| b.is_ascii_digit()) {
                let teen = digits.len() > 1 && digits.as_bytes()[digits.len() - 2] == b'1';
                let right = match digits.as_bytes()[digits.len() - 1] {
                    b'1' if !teen => "st",
                    b'2' if !teen => "nd",
                    b'3' if !teen => "rd",
                    _ => "th",
                };
                if letters == right {
                    let mut found = change(range, open, Rule::Ordinals)?;
                    found.superscript = Some(digits.len()..open.len());
                    return Some(found);
                }
            }
        }
        None
    }

    /// The user's pairs and ours. They may hold spaces and signs.
    fn pair(&self, chunk: usize) -> Option<Correction> {
        if !self.on(Rule::Replace) {
            return None;
        }
        let mut start = chunk;
        // The last three words, two, one, and one without the marks before it.
        let mut starts = vec![chunk];
        for _ in 0..2 {
            let left = self.before[..start].trim_end();
            if left.is_empty() || left.len() == start {
                break;
            }
            start = left.rfind(char::is_whitespace).map_or(0, |at| {
                at + left[at..].chars().next().map_or(1, char::len_utf8)
            });
            starts.push(start);
        }
        starts.reverse();
        let bare = self.before[chunk..].trim_start_matches(|c: char| !is_part(c));
        starts.push(self.before.len() - bare.len());
        for start in starts {
            let word = &self.before[start..];
            if word.is_empty() || word.len() > 100 {
                continue;
            }
            let key = own_form(word);
            let own = self.own.pairs.get(&key).map(String::as_str);
            let Some(with) = own.or_else(|| BUILT_IN.get(key.as_str()).copied()) else {
                continue;
            };
            if self.own.never.contains(&key) || own_form(with) == key && own.is_some() {
                return None;
            }
            let with = match case_of(word) {
                Case::First => capital(with),
                Case::Upper if word.chars().count() > 1 => with.to_uppercase(),
                _ => with.to_owned(),
            };
            let with = if word.contains('’') {
                with.replace('\'', "’")
            } else {
                with
            };
            let begins = case_of(word) == Case::Lower
                && self
                    .sentence_starts(start)
                    .is_some_and(|rule| self.on(rule));
            let with = if begins { capital(&with) } else { with };
            if with != word {
                return change(start..self.before.len(), with, Rule::Replace);
            }
        }
        None
    }

    fn dash(&self, chunk: usize) -> Option<Correction> {
        if !self.on(Rule::Dashes) {
            return None;
        }
        let word = &self.before[chunk..];
        let letter = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || is_devanagari(c));
        // word--word
        if let Some(at) = word.find("--") {
            let (left, right) = (&word[..at], &word[at + 2..]);
            if letter(left.chars().next_back().filter(|_| !left.starts_with('-')))
                && letter(right.chars().next())
                && !right.contains('-')
            {
                return change(chunk + at..chunk + at + 2, "—", Rule::Dashes);
            }
        }
        // word - word, word -- word; but 5 - 3 is arithmetic.
        let left = self.before[..chunk].trim_end();
        for hyphen in [" --", " -"] {
            if let Some(first) = left.strip_suffix(hyphen) {
                let digit = |c: Option<char>| c.is_some_and(char::is_numeric);
                let (a, b) = (first.chars().next_back(), word.chars().next());
                let sum = digit(a) && digit(b);
                if (letter(a) || matches!(a, Some(')' | '”' | ',' | '’'))) && letter(b) && !sum
                {
                    return change(first.len() + 1..left.len(), "–", Rule::Dashes);
                }
            }
        }
        None
    }

    fn latin(&self, start: usize, word: &str) -> Option<Correction> {
        let range = start..self.before.len();
        let english = english(self.english);
        let known = |w: &str| english.verdict(w) == Verdict::Right;
        let letters = word.chars().count();
        // ‘tis, ‘em: the quote before it was an apostrophe.
        if self.on(Rule::Quotes)
            && self.before[..start].ends_with('‘')
            && matches!(word, "tis" | "twas" | "em" | "til" | "cause" | "cuz" | "n")
        {
            return change(start - '‘'.len_utf8()..start, "’", Rule::Quotes);
        }
        match case_of(word) {
            Case::Mixed if letters >= 3 => {
                if known(word) {
                    return None;
                }
                let small = word.to_lowercase();
                let first = capital(&small);
                let mut chars = word.chars();
                let (a, b) = (chars.next()?, chars.next()?);
                let rest = chars.as_str();
                if self.on(Rule::TwoCapitals)
                    && a.is_uppercase()
                    && b.is_uppercase()
                    && rest.chars().all(|c| !c.is_uppercase())
                    // IDs, PCs
                    && rest != "s"
                    && known(&first)
                {
                    return change(range, first, Rule::TwoCapitals);
                }
                if self.on(Rule::CapsLock)
                    && a.is_lowercase()
                    && word.chars().skip(1).all(|c| !c.is_lowercase())
                    && known(&first)
                {
                    let mut found = change(range, first, Rule::CapsLock)?;
                    found.turn_off_caps_lock = true;
                    return Some(found);
                }
                None
            }
            Case::Lower => {
                // i.e. and e.g. are not the end of the word yet.
                let single = letters == 1;
                if self.on(Rule::Names) && !(single && matches!(self.typed, '.' | ')' | '-' | '/'))
                {
                    if matches!(
                        word,
                        "i" | "i'm" | "i’m" | "i'll" | "i’ll" | "i've" | "i’ve" | "i'd" | "i’d"
                    ) {
                        return change(range, capital(word), Rule::Names);
                    }
                    if letters >= 4
                        && !matches!(self.typed, '/' | '-' | ':')
                        && english.verdict(word) == Verdict::Case
                        && english.frequency(&capital(word)).is_some_and(|f| f >= 14)
                    {
                        return change(range, capital(word), Rule::Names);
                    }
                }
                let rule = self.sentence_starts(start)?;
                if !self.on(rule) || single && word != "a" || matches!(self.typed, '/' | '\'' | '’')
                {
                    return None;
                }
                change(range, capital(word), rule)
            }
            _ => None,
        }
    }

    /// Whether a word at `start` begins a sentence or the paragraph.
    fn sentence_starts(&self, start: usize) -> Option<Rule> {
        let left = self.before[..start].trim_end_matches(['“', '"', '‘', '\'', '(', '[']);
        if left.trim().is_empty() {
            return self.whole.then_some(Rule::ParagraphStart);
        }
        let end = left.trim_end();
        if end.len() == left.len() {
            return None;
        }
        let closed = end.trim_end_matches(['”', '"', '’', '\'', ')', ']']);
        let sentence = closed.strip_suffix(['.', '?', '!'])?;
        if closed.ends_with(['?', '!']) {
            // “Why?” he asked.
            return (closed.len() == end.len()).then_some(Rule::SentenceStart);
        }
        let last = sentence.rsplit(char::is_whitespace).next()?;
        let last = last.trim_start_matches(['(', '[', '“', '‘', '"', '\'']);
        let number = last.chars().all(|c| c.is_numeric() || c == '.');
        // "Dr.", "e.g.", "3." of a list, "wait..."
        (!last.is_empty() && !number && !sentence.ends_with('.') && !is_abbreviation(last))
            .then_some(Rule::SentenceStart)
    }

    fn nepali(&self, start: usize, word: &str) -> Option<Correction> {
        let end = self.before.len();
        if self.on(Rule::NepaliEndings) {
            // The wrong ending, the right one, and what the word must not be.
            for (wrong, right) in ENDINGS {
                let Some(at) = word.rfind(wrong) else {
                    continue;
                };
                let stem = &word[..at];
                // गर्‍यो, पर्‍यो: a verb can be one letter before it.
                let least = if wrong.starts_with('र') { 1 } else { 2 };
                let rest = &word[at + wrong.len()..];
                if stem.chars().count() < least
                    || !after_plural(rest)
                    || *wrong != "हरु" && !rest.is_empty()
                {
                    continue;
                }
                return change(
                    start..end,
                    [stem, right, rest].concat(),
                    Rule::NepaliEndings,
                );
            }
        }
        if self.typed == '.'
            && self.on(Rule::FullStop)
            && VERBS_AT_END.contains(&normalise(word).as_str())
        {
            return change(end..end + 1, "।", Rule::FullStop);
        }
        None
    }
}

/// What is a letter of a word for the purpose of correcting it.
fn is_part(c: char) -> bool {
    is_latin(c) || is_devanagari(c) || is_joiner(c) || matches!(c, '\'' | '’') || c.is_numeric()
}

fn after_plural(rest: &str) -> bool {
    rest.is_empty()
        || crate::nepali::rules::stems(&format!("घर{rest}"), &mut |stem| stem == "घर")
}

/// Endings that no right word has. गर्यो is read as `gar-yo` with a joined र;
/// the verb is written गर्‍यो.
const ENDINGS: &[(&str, &str)] = &[
    ("हरु", "हरू"),
    ("लाइ", "लाई"),
    ("र्यो", "र्‍यो"),
    ("र्यौं", "र्‍यौं"),
    ("र्यौ", "र्‍यौ"),
];

/// A full stop after these ends a sentence and is no abbreviation.
const VERBS_AT_END: [&str; 40] = [
    "छ",
    "छन्",
    "छु",
    "छौं",
    "छैन",
    "छैनन्",
    "हो",
    "होइन",
    "हुन्",
    "थियो",
    "थिए",
    "थिएन",
    "भयो",
    "भए",
    "भएन",
    "हुन्छ",
    "हुँदैन",
    "हुनेछ",
    "गर्छ",
    "गर्छन्",
    "गर्छु",
    "गर्यो",
    "गरे",
    "गरेन",
    "गर्दैन",
    "गर्नेछ",
    "रह्यो",
    "आयो",
    "गयो",
    "दियो",
    "लियो",
    "भन्यो",
    "भने",
    "बताए",
    "पर्छ",
    "पर्यो",
    "सक्छ",
    "सकिन्छ",
    "गरिन्छ",
    "गरियो",
];

/// What a well-known slip in small letters was meant to be.
pub(crate) fn known_slip(word: &str) -> Option<&'static str> {
    BUILT_IN.get(word).copied()
}

static BUILT_IN: LazyLock<HashMap<&'static str, &'static str>> = LazyLock::new(|| {
    let list = include_str!("../data/autocorrect.txt");
    let line = |line: &'static str| line.split_once('\t').filter(|_| !line.starts_with('#'));
    list.lines().filter_map(line).collect()
});
