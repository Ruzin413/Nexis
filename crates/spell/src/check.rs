use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::{Arc, LazyLock, Mutex};

use crate::english::{English, Verdict};
use crate::grammar;
use crate::letters::{Case, case_of};
use crate::nepali::engine::Nepali;
use crate::nepali::rules::normalise;
use crate::token::{Script, Word, is_apostrophe, words};
use crate::{Language, Run, RunLanguage};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum ProblemKind {
    /// A word that is not in the dictionary.
    Spelling,
    /// A known word with the wrong small or capital letters: `english`.
    Capitals,
    /// `the the`
    RepeatedWord,
    /// `a apple`, `an book`
    Article,
    /// `word , word`, two spaces, no space after a full stop
    Spacing,
    /// A sentence that begins with a small letter.
    SentenceStart,
    /// A right word in the wrong place: `could of`, `its a`.
    WrongWord,
}

impl ProblemKind {
    pub const ALL: [Self; 7] = [
        Self::Spelling,
        Self::Capitals,
        Self::RepeatedWord,
        Self::Article,
        Self::Spacing,
        Self::SentenceStart,
        Self::WrongWord,
    ];

    /// Whether it gets the red line of spelling, or the blue one of grammar.
    pub fn is_spelling(self) -> bool {
        matches!(self, Self::Spelling | Self::Capitals)
    }

    /// The name of the check, for the settings.
    pub fn name(self) -> &'static str {
        match self {
            Self::Spelling => "Misspelled words",
            Self::Capitals => "Capital letters in names",
            Self::RepeatedWord => "Repeated words",
            Self::Article => "“a” or “an”",
            Self::Spacing => "Spaces",
            Self::SentenceStart => "Capital at the start of a sentence",
            Self::WrongWord => "Commonly confused words",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// The bytes of the checked text it is about.
    pub range: Range<usize>,
    pub kind: ProblemKind,
    pub language: Language,
    /// One short sentence for the user.
    pub message: Cow<'static, str>,
    /// What to put in place of `range`. Always filled for grammar; empty for
    /// [`ProblemKind::Spelling`]: ask [`Checker::suggest`] when somebody
    /// opens the menu or the pane.
    pub suggestions: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// US or UK, for Latin text where the run does not say it.
    pub english: Language,
    /// Kinds of problem that are not looked for.
    pub off: Vec<ProblemKind>,
    /// Also marks Nepali spellings that are widespread but not the ones taught
    /// at school: `हरु` for `हरू`, `रुप` for `रूप`.
    pub strict_nepali: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            english: Language::EnglishUs,
            off: Vec::new(),
            strict_nepali: false,
        }
    }
}

/// Checks paragraphs. Cheap to clone; made for a background thread.
#[derive(Clone, Default)]
pub struct Checker {
    settings: Arc<Settings>,
    /// Words the user added to the dictionary or wants ignored.
    own: Arc<HashSet<String>>,
    /// Unknown names already looked at: whether they are a slip.
    names: Arc<Mutex<HashMap<String, bool>>>,
}

static US: LazyLock<English> = LazyLock::new(|| English::new(Language::EnglishUs));
static UK: LazyLock<English> = LazyLock::new(|| English::new(Language::EnglishUk));
static NEPALI: LazyLock<Nepali> = LazyLock::new(Nepali::default);

pub(crate) fn english(language: Language) -> &'static English {
    if language == Language::EnglishUk {
        &UK
    } else {
        &US
    }
}

const MANY_NAMES: usize = 20_000;

impl Checker {
    pub fn new(settings: Settings) -> Self {
        Self {
            settings: Arc::new(settings),
            ..Self::default()
        }
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// The same checker with other settings; keeps the user's words.
    pub fn with_settings(&self, settings: Settings) -> Self {
        Self {
            settings: Arc::new(settings),
            own: self.own.clone(),
            names: Arc::default(),
        }
    }

    /// Adds words that are right from now on, "Add to dictionary" as well as
    /// "Ignore all". A word in small letters is also right with capitals; a
    /// Nepali word also with everything that is written onto it. The caller
    /// stores the words and gives them in again at the next start.
    pub fn add_words<S: AsRef<str>>(&mut self, words: impl IntoIterator<Item = S>) {
        let own = Arc::make_mut(&mut self.own);
        own.extend(
            words
                .into_iter()
                .map(|word| own_form(word.as_ref()))
                .filter(|w| !w.is_empty()),
        );
    }

    pub fn remove_word(&mut self, word: &str) {
        Arc::make_mut(&mut self.own).remove(&own_form(word));
    }

    /// The problems of one paragraph, in order. `runs` says which bytes are in
    /// which language; what no run covers is [`RunLanguage::Auto`].
    pub fn check(&self, text: &str, runs: &[Run]) -> Vec<Problem> {
        let words = words(text);
        let mut out = Vec::new();
        if !self.settings.off.contains(&ProblemKind::Spelling)
            || !self.settings.off.contains(&ProblemKind::Capitals)
        {
            for (i, word) in words.iter().enumerate() {
                if !word.skip
                    && let Some(language) = self.language(word, runs)
                {
                    out.extend(self.word_problem(text, &words, i, language));
                }
            }
        }
        grammar::check(text, &words, |word| self.language(word, runs), &mut out);
        out.retain(|problem| !self.settings.off.contains(&problem.kind));
        out.sort_by_key(|problem| (problem.range.start, problem.range.end));
        // One line under a word is enough.
        out.dedup_by(|b, a| b.range.start < a.range.end);
        out
    }

    /// Whether one word is right by itself.
    pub fn is_right(&self, word: &str, language: Language) -> bool {
        let list = words(word);
        list.iter().all(|part| {
            let text = &word[part.range.clone()];
            part.skip || self.is_own(text) || self.is_known(text, part.script, language)
        })
    }

    /// Words to put in place of a wrong one, the likeliest first; at most
    /// eight. Works for any word, also for one that is right.
    pub fn suggest(&self, word: &str, language: Language) -> Vec<String> {
        const MOST: usize = 8;
        let word = word.trim_matches(|c: char| c.is_whitespace());
        let nepali = word.chars().any(crate::token::is_devanagari);
        if nepali {
            return NEPALI.suggest(word, MOST);
        }
        let language = if language.is_english() {
            language
        } else {
            self.settings.english
        };
        let mut out = english(language).suggest(word, MOST);
        if word.contains('\u{2019}') {
            out.iter_mut()
                .for_each(|w| *w = w.replace('\'', "\u{2019}"));
        }
        out
    }

    fn is_known(&self, word: &str, script: Script, language: Language) -> bool {
        match script {
            Script::Devanagari => NEPALI.is_right(word, self.settings.strict_nepali),
            Script::Latin => {
                let language = if language.is_english() {
                    language
                } else {
                    self.settings.english
                };
                english(language).verdict(word) == Verdict::Right
            }
            Script::Other => true,
        }
    }

    /// The language to check a word in, if we have one for it.
    fn language(&self, word: &Word, runs: &[Run]) -> Option<Language> {
        let at = word.range.start;
        // Runs are in order nearly always; do not depend on it.
        let run = runs.iter().find(|run| run.range.contains(&at));
        let given = match run.map_or(RunLanguage::Auto, |run| run.language) {
            RunLanguage::Auto => None,
            RunLanguage::Is(language) => Some(language),
            RunLanguage::Other => return None,
        };
        match word.script {
            Script::Latin => Some(
                given
                    .filter(|l| l.is_english())
                    .unwrap_or(self.settings.english),
            ),
            Script::Devanagari => Some(Language::Nepali),
            Script::Other => None,
        }
    }

    fn is_own(&self, word: &str) -> bool {
        if self.own.is_empty() {
            return false;
        }
        let form = own_form(word);
        if self.own.contains(&form) {
            return true;
        }
        if word.chars().any(crate::token::is_devanagari) {
            return crate::nepali::rules::stems(&form, &mut |stem| self.own.contains(stem));
        }
        let base = form.strip_suffix("'s").unwrap_or(&form);
        if self.own.contains(base) {
            return true;
        }
        // At the start of a sentence or in capitals.
        matches!(case_of(base), Case::First | Case::Upper)
            && self.own.contains(&base.to_lowercase())
    }

    fn word_problem(
        &self,
        text: &str,
        words: &[Word],
        at: usize,
        language: Language,
    ) -> Option<Problem> {
        let word = &words[at];
        let typed = &text[word.range.clone()];
        let problem = |kind, message: String, suggestions| {
            let range = word.range.clone();
            Some(Problem {
                range,
                kind,
                language,
                message: message.into(),
                suggestions,
            })
        };
        if language == Language::Nepali {
            let strict = self.settings.strict_nepali;
            if NEPALI.is_right(typed, strict)
                || self.is_own(typed)
                || !self.remember(typed, |word| {
                    NEPALI.is_slip(word) || strict && NEPALI.is_right(word, false)
                })
            {
                return None;
            }
            return problem(
                ProblemKind::Spelling,
                format!("“{typed}” is not in the dictionary."),
                Vec::new(),
            );
        }
        let other = match language {
            Language::EnglishUk => Language::EnglishUs,
            _ => Language::EnglishUk,
        };
        let english = english(language);
        let verdict = english.verdict(typed);
        if verdict == Verdict::Right || self.is_own(typed) || is_foreign_part(typed) {
            return None;
        }
        let case = case_of(typed);
        if case != Case::Mixed && self::english(other).verdict(typed) == Verdict::Right {
            // A name inside a sentence: the Labour party, Lincoln Center.
            if case == Case::First && !starts_sentence(text, words, at) {
                return None;
            }
            let country = match other {
                Language::EnglishUk => "UK",
                _ => "US",
            };
            return problem(
                ProblemKind::Spelling,
                format!("“{typed}” is the {country} spelling."),
                Vec::new(),
            );
        }
        let unknown = || {
            problem(
                ProblemKind::Spelling,
                format!("“{typed}” is not in the dictionary."),
                Vec::new(),
            )
        };
        match verdict {
            Verdict::Right => None,
            Verdict::Case => {
                let first = match case {
                    Case::Lower if typed.chars().count() >= 4 => match english.name(typed, 14) {
                        Some(name) => name,
                        // `cant`: there are people called Cant.
                        None if self.is_slip(typed, false, english) => return unknown(),
                        None => return None,
                    },
                    // `THe`, `tHE`
                    Case::Mixed if held_shift(typed) && typed.chars().count() > 3 => {
                        let small = typed.to_lowercase();
                        if typed.starts_with(char::is_uppercase) {
                            crate::letters::capital(&small)
                        } else {
                            small
                        }
                    }
                    _ => return None,
                };
                let suggestions = vec![first.clone()];
                problem(
                    ProblemKind::Capitals,
                    format!("Usually written “{first}”."),
                    suggestions,
                )
            }
            Verdict::Unknown => {
                if part_of_compound(text, words, at, english) {
                    return None;
                }
                let slip = match case {
                    Case::Lower => typed.chars().count() > 1,
                    // Names of programs, chemical formulas, code.
                    Case::Mixed => false,
                    Case::Upper => self.is_slip(typed, false, english),
                    // Rosário, Vladimír
                    Case::First if !typed.chars().all(|c| c.is_ascii() || is_apostrophe(c)) => {
                        false
                    }
                    Case::First => self.is_slip(typed, starts_sentence(text, words, at), english),
                };
                slip.then(unknown).flatten()
            }
        }
    }

    /// An unknown word with a capital is a name, unless a common word is very
    /// near.
    fn is_slip(&self, word: &str, starts: bool, english: &English) -> bool {
        let letters = word.chars().filter(|&c| !is_apostrophe(c)).count();
        let near = match (letters, starts) {
            (0..=2, _) => 0,
            (3, true) | (5 | 6, false) => 6,
            (4..=6, true) | (7, false) => 8,
            (4, false) if word.starts_with(char::is_lowercase) => 6,
            (3 | 4, false) => 0,
            _ => 10,
        };
        near > 0
            && self.remember(&format!("{word}{}", if starts { "." } else { "" }), |_| {
                english.nearest(word, 18).is_some_and(|cost| cost <= near)
                    // Names are misspelled as well: `Guatamala`.
                    || letters >= 7 && english.nearest(word, 13).is_some_and(|cost| cost <= 8)
            })
    }

    /// Looks for a common word near an unknown one, once for each word.
    fn remember(&self, key: &str, look: impl FnOnce(&str) -> bool) -> bool {
        if let Ok(names) = self.names.lock()
            && let Some(&slip) = names.get(key)
        {
            return slip;
        }
        let slip = look(key);
        if let Ok(mut names) = self.names.lock() {
            if names.len() >= MANY_NAMES {
                names.clear();
            }
            names.insert(key.to_owned(), slip);
        }
        slip
    }
}

/// Small words in names, and French and Italian ones that keep their
/// apostrophe: Ludwig van Beethoven, c’est, l’amour.
pub(crate) fn is_foreign_part(word: &str) -> bool {
    const PARTS: [&str; 21] = [
        "vis", "von", "van", "der", "den", "ibn", "bin", "bint", "al", "el", "la", "le", "les",
        "de", "du", "des", "di", "da", "del", "della", "dos",
    ];
    if PARTS.contains(&word) {
        return true;
    }
    let mut parts = word.splitn(2, is_apostrophe);
    let first = parts.next().unwrap_or_default().to_lowercase();
    let rest = parts.next().unwrap_or_default();
    rest.chars().count() > 2
        && rest != "you"
        && matches!(
            first.as_str(),
            "l" | "d" | "c" | "j" | "qu" | "dell" | "all"
        )
}

/// Whether the shift key was held too long, or caps lock was on.
fn held_shift(word: &str) -> bool {
    let capital: Vec<bool> = word
        .chars()
        .filter(|c| c.is_alphabetic())
        .map(char::is_uppercase)
        .collect();
    match capital[..] {
        [true, true, ref rest @ ..] => !rest.is_empty() && !rest.contains(&true),
        [false, ref rest @ ..] => rest.len() > 1 && !rest.contains(&false),
        _ => false,
    }
}

/// The form in which the user's own words are kept and looked up.
fn own_form(word: &str) -> String {
    normalise(word.trim()).replace('\u{2019}', "'")
}

/// Whether only closing or opening marks stand between the word and the end of
/// the sentence before it.
pub(crate) fn starts_sentence(text: &str, words: &[Word], at: usize) -> bool {
    let Some(before) = at.checked_sub(1).map(|i| &words[i]) else {
        return true;
    };
    let between = &text[before.range.end..words[at].range.start];
    between.contains(['.', '!', '?', '।', '\n', '\u{b}', '•']) || between.contains(": ")
}

/// Pieces of hyphenated words that are no words alone: `co-operate`.
fn part_of_compound(text: &str, words: &[Word], at: usize, english: &English) -> bool {
    const PIECES: [&str; 44] = [
        "co", "pre", "re", "un", "ex", "sub", "mid", "de", "pro", "trans", "intra", "infra",
        "poly", "mono", "tri", "bi", "di", "quasi", "proto", "post", "hetero", "homo", "psycho",
        "socio", "politico", "franco", "anglo", "indo", "sino", "afro", "euro", "tibeto", "austro",
        "non", "ultra", "hydro", "thermo", "photo", "agri", "ethno", "techno", "macro", "bio",
        "en",
    ];
    let word = &words[at];
    let typed = text[word.range.clone()].to_lowercase();
    let after = text[word.range.end..].starts_with('-');
    let before = text[..word.range.start].ends_with('-');
    if after && (PIECES.contains(&typed.as_str()) || typed.ends_with('o') && typed.len() > 3) {
        return true;
    }
    // The whole word with its hyphen, or without: `e-mail`, `tee-shirt`.
    let joined = |a: &Word, b: &Word| {
        let whole = format!("{}{}", &text[a.range.clone()], &text[b.range.clone()]);
        english.verdict(&whole) == Verdict::Right
    };
    after && words.get(at + 1).is_some_and(|next| joined(word, next))
        || before && at > 0 && joined(&words[at - 1], word)
}
