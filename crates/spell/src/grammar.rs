//! A few rules that are practically always right. Each one gives up as soon
//! as there is a sensible reading of what stands there.

use std::ops::Range;

use crate::check::english;
use crate::english::Verdict;
use crate::letters::{Case, capital, case_of};
use crate::token::{Script, Word};
use crate::{Language, Problem, ProblemKind};

struct Found<'a> {
    text: &'a str,
    out: &'a mut Vec<Problem>,
}

impl Found<'_> {
    fn add(
        &mut self,
        range: Range<usize>,
        kind: ProblemKind,
        language: Language,
        message: &'static str,
        with: String,
    ) {
        // "The" where "the" was corrected.
        let old = &self.text[range.clone()];
        let with = if case_of(old.split(' ').next().unwrap_or(old)) == Case::First
            || old.starts_with(char::is_uppercase)
        {
            capital(&with)
        } else {
            with
        };
        let suggestions = vec![with];
        self.out.push(Problem {
            range,
            kind,
            language,
            message: message.into(),
            suggestions,
        });
    }
}

pub fn check(
    text: &str,
    words: &[Word],
    language: impl Fn(&Word) -> Option<Language>,
    out: &mut Vec<Problem>,
) {
    let mut found = Found { text, out };
    for (at, word) in words.iter().enumerate() {
        let Some(language) = language(word) else {
            continue;
        };
        if word.skip {
            continue;
        }
        if let Some(next) = words
            .get(at + 1)
            .filter(|next| !next.skip && next.script == word.script)
        {
            repeated(&mut found, text, words, at, next, language);
            spaces(&mut found, text, word, next, language);
            if language.is_english() {
                article(&mut found, text, words, at, next, language);
            }
        }
        if language.is_english() {
            phrase(&mut found, text, words, at, language);
            sentence_start(&mut found, text, words, at, language);
        }
        space_before_mark(&mut found, text, word, language);
    }
}

fn one_space(between: &str) -> bool {
    matches!(between, " " | "\u{a0}" | "  ")
}

fn repeated(
    found: &mut Found,
    text: &str,
    words: &[Word],
    at: usize,
    next: &Word,
    language: Language,
) {
    const TWICE: [&str; 24] = [
        "had", "that", "so", "very", "no", "bye", "ha", "he", "hey", "ho", "now", "there", "yes",
        "oh", "really", "many", "far", "la", "knock", "tut", "blah", "well", "please", "night",
    ];
    // Nepali repeats words on purpose (घर घर, बिस्तारै बिस्तारै); not these.
    const ONCE: [&str; 16] = [
        "र",
        "पनि",
        "भने",
        "तर",
        "हो",
        "थियो",
        "थिए",
        "छन्",
        "भएको",
        "गरेको",
        "लागि",
        "तथा",
        "हुन्छ",
        "गर्न",
        "भन्ने",
        "छ",
    ];
    let word = &words[at];
    if !one_space(&text[word.range.end..next.range.start]) {
        return;
    }
    let (a, b) = (&text[word.range.clone()], &text[next.range.clone()]);
    let once = match language {
        Language::Nepali => a == b && ONCE.contains(&a),
        _ => {
            let small = a.to_lowercase();
            // Not names (Duran Duran), nor "one-to-one one".
            a.eq_ignore_ascii_case(b)
                && case_of(b) == Case::Lower
                && !TWICE.contains(&small.as_str())
                && !text[..word.range.start].ends_with('-')
                && !text[next.range.end..].starts_with('-')
                && (small.len() > 1 || small == "a" || small == "i")
        }
    };
    if once {
        let range = word.range.start..next.range.end;
        found.add(
            range,
            ProblemKind::RepeatedWord,
            language,
            "This word is there twice.",
            a.to_owned(),
        );
    }
}

/// Whether a word begins with the sound of a vowel; `None` when unsure.
fn vowel_sound(word: &str) -> Option<bool> {
    const SAY_YOU: [&str; 16] = [
        "uni", "use", "usa", "usu", "uti", "ubi", "ure", "ute", "eu", "ewe", "ufo", "ura", "uro",
        "uku", "one", "once",
    ];
    const SAY_UN: [&str; 6] = ["unin", "unim", "unid", "unil", "unig", "unis"];
    const SILENT_H: [&str; 5] = ["hour", "honest", "honor", "honour", "heir"];
    const UNSURE: [&str; 8] = [
        "herb", "histor", "hotel", "habitual", "heroic", "hyster", "hallucin", "homage",
    ];
    let small = word.to_lowercase();
    let begins = |list: &[&str]| list.iter().any(|b| small.starts_with(b));
    match case_of(word) {
        Case::Lower | Case::First => {}
        // A, E, I and O are vowels as letters and as sounds; U and F are not.
        _ => return small.starts_with(['a', 'e', 'i', 'o']).then_some(true),
    }
    if begins(&UNSURE) {
        return None;
    }
    if begins(&SILENT_H) {
        return Some(true);
    }
    if begins(&SAY_YOU) {
        // unimportant and unidentified, but unilateral and unison.
        let un = begins(&SAY_UN)
            && !["unilat", "unison", "unidir", "unisex", "unilin"]
                .iter()
                .any(|b| small.starts_with(b));
        let one = small.starts_with("one")
            && !matches!(small.as_str(), "one" | "ones" | "oneself")
            && !small.starts_with("one-");
        return if un || one { None } else { Some(false) };
    }
    let first = small.chars().next()?;
    match first {
        'a' | 'e' | 'i' | 'o' | 'u' => Some(true),
        'b'..='z' if first != 'y' && first != 'x' => Some(false),
        _ => None,
    }
}

fn article(
    found: &mut Found,
    text: &str,
    words: &[Word],
    at: usize,
    next: &Word,
    language: Language,
) {
    let word = &words[at];
    let typed = &text[word.range.clone()];
    if !matches!(typed, "a" | "A" | "an" | "An")
        || !one_space(&text[word.range.end..next.range.start])
    {
        return;
    }
    let before = text[..word.range.start].trim_end_matches(' ');
    // "Plan A is", "(a) is", "a = b", "vitamin a".
    let starts = before.is_empty() || before.ends_with(['.', '!', '?', '“', '"', '\n', ':']);
    if typed == "A" && !starts
        || text[..word.range.start].ends_with(['-', '(', '\'', '’', '/', '.'])
    {
        return;
    }
    let follows = &text[next.range.clone()];
    const NOT_A_NOUN: [&str; 16] = [
        "is", "are", "and", "or", "in", "on", "as", "at", "of", "if", "it", "to", "was", "i", "a",
        "with",
    ];
    // Frankfurt an der Oder.
    if crate::check::is_foreign_part(follows)
        || NOT_A_NOUN.contains(&follows.to_lowercase().as_str())
        || follows.chars().count() < 2
        || english(language).verdict(follows) == Verdict::Unknown
    {
        return;
    }
    let range = word.range.clone();
    let kind = ProblemKind::Article;
    match (vowel_sound(follows), typed.len()) {
        (Some(true), 1) => found.add(
            range,
            kind,
            language,
            "Use “an” before the sound of a vowel.",
            "an".into(),
        ),
        (Some(false), 2) => found.add(
            range,
            kind,
            language,
            "Use “a” before the sound of a consonant.",
            "a".into(),
        ),
        _ => {}
    }
}

fn spaces(found: &mut Found, text: &str, word: &Word, next: &Word, language: Language) {
    let range = word.range.end..next.range.start;
    let between = &text[range.clone()];
    let kind = ProblemKind::Spacing;
    // More than three are there to line something up.
    if matches!(between, "  " | "   ") {
        found.add(
            range,
            kind,
            language,
            "There is more than one space here.",
            " ".into(),
        );
    } else if between == "," && word.range.len() > 1 && next.range.len() > 1 {
        found.add(
            range,
            kind,
            language,
            "A space is missing after the comma.",
            ", ".into(),
        );
    } else if between == "." && language.is_english() {
        // The words of `node.js` are skipped before this.
        let known = |w: &Word| english(language).verdict(&text[w.range.clone()]) == Verdict::Right;
        if word.range.len() > 1 && next.range.len() > 1 && known(word) && known(next) {
            found.add(
                range,
                kind,
                language,
                "A space is missing after the full stop.",
                ". ".into(),
            );
        }
    }
}

fn space_before_mark(found: &mut Found, text: &str, word: &Word, language: Language) {
    let rest = &text[word.range.end..];
    let after = rest.trim_start_matches(' ');
    let blanks = rest.len() - after.len();
    if blanks == 0 || blanks > 3 {
        return;
    }
    let mut chars = after.chars();
    let mark = chars.next();
    let ends = chars.next().is_none_or(char::is_whitespace);
    // Before ।, ? and ! a space is common in Nepali print.
    let wrong = match mark {
        Some(',') => true,
        Some(';' | '?' | '!') => language.is_english(),
        Some('.') => language.is_english(),
        _ => false,
    };
    if wrong && ends {
        let range = word.range.end..word.range.end + blanks;
        let message = "There should be no space before this mark.";
        found.add(
            range,
            ProblemKind::Spacing,
            language,
            message,
            String::new(),
        );
    }
}

/// Abbreviations with a full stop that do not end a sentence.
const SHORT: [&str; 96] = [
    "oz", "lb", "lbs", "ft", "hr", "hrs", "km", "kg", "cm", "mm", "mr", "mrs", "ms", "dr", "prof",
    "rev", "hon", "st", "sr", "jr", "vs", "etc", "eg", "ie", "cf", "al", "no", "nos", "vol", "fig",
    "figs", "pp", "ed", "eds", "ch", "sec", "art", "dept", "inc", "ltd", "co", "corp", "pvt",
    "bros", "rs", "nrs", "govt", "approx", "est", "min", "max", "avg", "tel", "ext", "ref", "gen",
    "col", "lt", "sgt", "capt", "maj", "gov", "sen", "rep", "pres", "jan", "feb", "mar", "apr",
    "jun", "jul", "aug", "sep", "sept", "oct", "nov", "dec", "mon", "tue", "wed", "thu", "fri",
    "sat", "sun", "ave", "blvd", "rd", "ph", "viz", "ca", "op", "cit", "incl", "excl", "misc",
    "temp",
];

/// Whether the full stop after this word may belong to an abbreviation.
pub fn is_abbreviation(word: &str) -> bool {
    let small = word.to_lowercase();
    // Initials and "e.g."; only the word I ends a sentence.
    small.chars().count() < 2 && small != "i"
        || small.contains('.')
        || SHORT.contains(&small.as_str())
}

fn sentence_start(found: &mut Found, text: &str, words: &[Word], at: usize, language: Language) {
    let word = &words[at];
    let typed = &text[word.range.clone()];
    let Some(before) = at.checked_sub(1).map(|i| &words[i]) else {
        return;
    };
    if case_of(typed) != Case::Lower
        || !matches!(&text[before.range.end..word.range.start], ". " | ".  ")
        || before.skip
        || before.script != Script::Latin
        || is_abbreviation(&text[before.range.clone()])
        || text[..before.range.start].ends_with('.')
        || typed.chars().count() < 2 && typed != "a" && typed != "i"
    {
        return;
    }
    let english = english(language);
    let known = |w: &str| english.verdict(w) == Verdict::Right;
    if known(typed) && known(&text[before.range.clone()]) {
        let message = "A sentence begins with a capital letter.";
        found.add(
            word.range.clone(),
            ProblemKind::SentenceStart,
            language,
            message,
            capital(typed),
        );
    }
}

/// What is written, what is meant, and words after it that make it right.
const PHRASES: &[(&str, &str, &[&str])] = &[
    ("could of", "could have", &["course"]),
    ("should of", "should have", &["course"]),
    ("would of", "would have", &["course"]),
    ("might of", "might have", &["course"]),
    ("must of", "must have", &["course"]),
    ("couldn't of", "couldn't have", &["course"]),
    ("shouldn't of", "shouldn't have", &["course"]),
    ("wouldn't of", "wouldn't have", &["course"]),
    ("its a", "it's a", &[]),
    ("its an", "it's an", &[]),
    ("its the", "it's the", &[]),
    ("its been", "it's been", &[]),
    ("its not", "it's not", &[]),
    ("its because", "it's because", &[]),
    ("its going to", "it's going to", &[]),
    ("it's own", "its own", &[]),
    ("it's self", "itself", &[]),
    ("you're own", "your own", &[]),
    (
        "your welcome",
        "you're welcome",
        &[
            "speech", "email", "e-mail", "letter", "message", "page", "party", "package", "note",
            "gift", "pack", "kit", "screen", "back", "bonus",
        ],
    ),
    ("there own", "their own", &[]),
    ("they're own", "their own", &[]),
    ("who's own", "whose own", &[]),
    ("rather then", "rather than", &[]),
    ("different then", "different from", &[]),
    ("other then", "other than", &[]),
    ("more then one", "more than one", &[]),
    ("more then a", "more than a", &[]),
    ("less then a", "less than a", &[]),
    ("less then one", "less than one", &[]),
    ("better then ever", "better than ever", &[]),
    ("per say", "per se", &[]),
    ("case and point", "case in point", &[]),
    ("one in the same", "one and the same", &[]),
    (
        "for all intensive purposes",
        "for all intents and purposes",
        &[],
    ),
    ("have went", "have gone", &[]),
    ("has went", "has gone", &[]),
    ("had went", "had gone", &[]),
    ("could have went", "could have gone", &[]),
    ("should have went", "should have gone", &[]),
    ("have came", "have come", &[]),
    ("has came", "has come", &[]),
    ("did went", "did go", &[]),
    ("didn't went", "didn't go", &[]),
    ("does not has", "does not have", &[]),
    ("doesn't has", "doesn't have", &[]),
    ("did not had", "did not have", &[]),
    ("didn't had", "didn't have", &[]),
    ("in the mean time", "in the meantime", &["period"]),
    ("a lots of", "a lot of", &[]),
    ("lot's of", "lots of", &[]),
    ("each others", "each other's", &[]),
    ("should had", "should have", &[]),
    ("can able to", "can", &[]),
    ("can not able to", "cannot", &[]),
    ("discuss about", "discuss", &[]),
];

fn phrase(found: &mut Found, text: &str, words: &[Word], at: usize, language: Language) {
    let small = |word: &Word| {
        text[word.range.clone()]
            .to_lowercase()
            .replace('\u{2019}', "'")
    };
    let first = small(&words[at]);
    let mut best: Option<(usize, &str)> = None;
    for (wrong, right, unless) in PHRASES {
        let mut parts = wrong.split(' ');
        if parts.next() != Some(first.as_str()) {
            continue;
        }
        let mut last = at;
        let fits = parts.all(|part| {
            let space = words.get(last + 1).is_some_and(|next| {
                one_space(&text[words[last].range.end..next.range.start]) && small(next) == part
            });
            last += 1;
            space
        });
        let excused = words
            .get(last + 1)
            .is_some_and(|next| unless.contains(&small(next).as_str()));
        if fits && !excused && best.is_none_or(|(known, _)| last > known) {
            best = Some((last, right));
        }
    }
    if let Some((last, right)) = best {
        // "Its a": also the note, "in its A major".
        let range = words[at].range.start..words[last].range.end;
        let end = &text[words[last].range.clone()];
        if last > at && end == "A"
            || text[..range.start].ends_with('-')
            || text[range.end..].starts_with('-')
        {
            return;
        }
        let mut with = right.to_owned();
        if text[range.clone()].contains('\u{2019}') {
            with = with.replace('\'', "\u{2019}");
        }
        let message = "This is probably meant differently.";
        found.add(range, ProblemKind::WrongWord, language, message, with);
    }
}
