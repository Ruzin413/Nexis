//! What every function does, for people who look for one: in a plain
//! sentence, in English and Nepali, with a line for each argument.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::functions::base_name;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FunctionKind {
    Math,
    Statistical,
    Logical,
    Text,
    Date,
    Lookup,
    Financial,
    Information,
    Engineering,
    Database,
}

impl FunctionKind {
    /// In the order Excel lists them.
    pub const ALL: [FunctionKind; 10] = [
        FunctionKind::Financial,
        FunctionKind::Logical,
        FunctionKind::Text,
        FunctionKind::Date,
        FunctionKind::Lookup,
        FunctionKind::Math,
        FunctionKind::Statistical,
        FunctionKind::Information,
        FunctionKind::Engineering,
        FunctionKind::Database,
    ];

    pub fn name(self) -> &'static str {
        match self {
            FunctionKind::Math => "Math & Trig",
            FunctionKind::Statistical => "Statistical",
            FunctionKind::Logical => "Logical",
            FunctionKind::Text => "Text",
            FunctionKind::Date => "Date & Time",
            FunctionKind::Lookup => "Lookup & Reference",
            FunctionKind::Financial => "Financial",
            FunctionKind::Information => "Information",
            FunctionKind::Engineering => "Engineering",
            FunctionKind::Database => "Database",
        }
    }

    fn read(word: &str) -> Option<Self> {
        Some(match word {
            "Math" => FunctionKind::Math,
            "Statistical" => FunctionKind::Statistical,
            "Logical" => FunctionKind::Logical,
            "Text" => FunctionKind::Text,
            "Date" => FunctionKind::Date,
            "Lookup" => FunctionKind::Lookup,
            "Financial" => FunctionKind::Financial,
            "Information" => FunctionKind::Information,
            "Engineering" => FunctionKind::Engineering,
            "Database" => FunctionKind::Database,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArgumentGuide {
    pub name: &'static str,
    pub help: &'static str,
    /// The formula works without it.
    pub optional: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FunctionGuide {
    pub name: &'static str,
    pub kind: FunctionKind,
    pub help: &'static str,
    pub help_nepali: &'static str,
    words: &'static str,
    pub arguments: Vec<ArgumentGuide>,
    /// How many of the last arguments can be given again and again.
    pub repeats: usize,
    /// The newer function that does the same.
    pub newer: Option<&'static str>,
}

impl FunctionGuide {
    /// The name and help of argument `i`, counted from 0, also when it is
    /// one of those that go on: `criteria3`.
    pub fn argument(&self, i: usize) -> Option<(String, &ArgumentGuide)> {
        let count = self.arguments.len();
        if let Some(a) = self.arguments.get(i) {
            return Some((a.name.to_owned(), a));
        }
        let over = (i - count).checked_rem(self.repeats)?;
        let a = &self.arguments[count - self.repeats + over];
        let times = (i - count) as u32 / self.repeats as u32 + 1;
        let stem = a.name.trim_end_matches(|c: char| c.is_ascii_digit());
        let first: u32 = a.name[stem.len()..].parse().unwrap_or(1);
        Some((format!("{stem}{}", first + times), a))
    }

    /// `SUM(number1, [number2], …)`
    pub fn signature(&self) -> String {
        let one = |a: &ArgumentGuide| match a.optional {
            true => format!("[{}]", a.name),
            false => a.name.to_owned(),
        };
        let mut args: Vec<String> = self.arguments.iter().map(one).collect();
        if self.repeats > 0 {
            args.push("…".to_owned());
        }
        format!("{}({})", self.name, args.join(", "))
    }
}

fn read(text: &'static str) -> Vec<FunctionGuide> {
    let mut out: Vec<FunctionGuide> = Vec::new();
    for line in text.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split('|');
        let name = parts.next().unwrap_or_default();
        let second = parts.next().unwrap_or_default();
        if let Some(newer) = second.strip_prefix('=') {
            let same = out.iter().find(|g| g.name == newer).cloned();
            out.extend(same.map(|g| FunctionGuide {
                name,
                newer: Some(newer),
                ..g
            }));
            continue;
        }
        let Some(kind) = FunctionKind::read(second) else {
            continue;
        };
        let mut next = || parts.next().unwrap_or_default();
        let (help, help_nepali, words) = (next(), next(), next());
        let mut guide = FunctionGuide {
            name,
            kind,
            help,
            help_nepali,
            words,
            arguments: Vec::new(),
            repeats: 0,
            newer: None,
        };
        for part in parts.filter(|p| !p.is_empty()) {
            if let Some(count) = part.strip_prefix("...") {
                guide.repeats = count.parse().unwrap_or(1).min(guide.arguments.len());
                continue;
            }
            let (name, help) = part.split_once(':').unwrap_or((part, ""));
            let bare = name.trim_start_matches('[').trim_end_matches(']');
            guide.arguments.push(ArgumentGuide {
                name: bare,
                help,
                optional: bare != name,
            });
        }
        out.push(guide);
    }
    out
}

/// All functions that can be used.
pub fn function_guides() -> &'static [FunctionGuide] {
    static GUIDES: OnceLock<Vec<FunctionGuide>> = OnceLock::new();
    GUIDES.get_or_init(|| {
        read(concat!(
            include_str!("guide.txt"),
            "\n",
            include_str!("guide_more.txt")
        ))
    })
}

pub fn function_guide(name: &str) -> Option<&'static FunctionGuide> {
    static INDEX: OnceLock<HashMap<&str, &FunctionGuide>> = OnceLock::new();
    let index = INDEX.get_or_init(|| function_guides().iter().map(|g| (g.name, g)).collect());
    index
        .get(base_name(name).to_ascii_uppercase().as_str())
        .copied()
}

/// Words of a question that say nothing about the function.
const EMPTY: [&str; 24] = [
    "a",
    "an",
    "the",
    "of",
    "in",
    "to",
    "for",
    "and",
    "with",
    "my",
    "i",
    "want",
    "how",
    "do",
    "is",
    "are",
    "from",
    "by",
    "on",
    "function",
    "को",
    "का",
    "लाई",
    "मा",
];

/// Functions for a question in plain words, the best first: "add numbers
/// when", "औसत" or the start of a name.
pub fn search_functions(question: &str) -> Vec<&'static FunctionGuide> {
    let question = question.trim().trim_start_matches('=').to_lowercase();
    let words: Vec<&str> = question
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '?' | '(' | ')' | '।'))
        .filter(|w| !w.is_empty())
        .collect();
    let telling: Vec<&str> = words
        .iter()
        .copied()
        .filter(|w| !EMPTY.contains(w))
        .collect();
    let words = if telling.is_empty() { words } else { telling };
    if words.is_empty() {
        return function_guides().iter().collect();
    }
    let mut found: Vec<(u32, &FunctionGuide)> = Vec::new();
    for g in function_guides() {
        let name = g.name.to_lowercase();
        // Text in which a word may stand, and what it counts.
        let texts = [
            (g.words.to_lowercase(), 30),
            (g.help.to_lowercase(), 12),
            (g.help_nepali.to_lowercase(), 12),
        ];
        let mut all = 0;
        let mut hits = 0;
        for w in &words {
            let by_name = match () {
                _ if name == *w => 200,
                _ if name.starts_with(w) => 80,
                _ if w.len() > 2 && name.contains(w) => 40,
                _ => 0,
            };
            let inside = texts.iter().map(|(text, points)| {
                let parts = text.split(|c: char| c.is_whitespace() || ".,:;()".contains(c));
                let fits = |p: &str| match p.strip_prefix(w) {
                    Some("") => *points,
                    Some(_) if w.chars().count() > 2 => points / 2,
                    // "numbers" asks for "number" too.
                    _ if w.strip_suffix('s') == Some(p) && p.len() > 2 => points / 2,
                    _ => 0,
                };
                parts.map(fits).max().unwrap_or(0)
            });
            let best = by_name.max(inside.sum());
            hits += u32::from(best > 0);
            all += best;
        }
        if hits > 0 {
            // Every word that fits counts more than how well one does.
            let older = u32::from(g.newer.is_some()) * 5;
            found.push(((hits * 1000 + all).saturating_sub(older), g));
        }
    }
    let most = found.iter().map(|f| f.0 / 1000).max().unwrap_or(0);
    found.retain(|f| f.0 / 1000 + 1 >= most);
    // The common ones come first in the file.
    found.sort_by_key(|f| std::cmp::Reverse(f.0));
    found.into_iter().map(|f| f.1).collect()
}

/// The function and argument that a place in a formula being typed is in:
/// `=IF(A1>1,|` is argument 1 of `IF`.
pub fn argument_at(formula: &str, at: usize) -> Option<(&str, usize)> {
    let mut open: Vec<Option<(&str, usize)>> = Vec::new();
    let mut word = 0;
    let mut quote = None;
    for (i, c) in formula.char_indices().take_while(|(i, _)| *i < at) {
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
            word = i + c.len_utf8();
            continue;
        }
        match c {
            '"' | '\'' => quote = Some(c),
            '(' => {
                let name = &formula[word..i];
                open.push((!name.is_empty()).then_some((name, 0)));
            }
            '{' | '[' => open.push(None),
            ')' | '}' | ']' => {
                open.pop();
            }
            ',' => {
                if let Some(Some((_, n))) = open.last_mut() {
                    *n += 1;
                }
            }
            _ => {}
        }
        if !(c.is_alphanumeric() || matches!(c, '.' | '_')) {
            word = i + c.len_utf8();
        }
    }
    // Brackets around a part of an argument belong to it.
    open.into_iter().rev().flatten().next()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::functions::limits;

    #[test]
    fn every_function_has_a_guide_with_its_arguments() {
        let hidden = |n: &str| {
            let odd = |c: char| !(c.is_ascii_alphanumeric() || c == '.');
            n.contains(odd) || ["ANCHORARRAY", "SINGLE"].contains(&n)
        };
        let mut wrong = Vec::new();
        for (name, min, max) in limits().filter(|l| !hidden(l.0)) {
            let Some(g) = function_guide(name) else {
                wrong.push(format!("{name}: no guide"));
                continue;
            };
            let needed = g.arguments.iter().filter(|a| !a.optional).count();
            let most = if g.repeats > 0 {
                255
            } else {
                g.arguments.len()
            };
            if (needed, most) != (min, max.min(255)) {
                wrong.push(format!("{name}: {needed} to {most}, takes {min} to {max}"));
            }
            if g.help.is_empty() || g.help_nepali.is_empty() {
                wrong.push(format!("{name}: no help"));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
        for g in function_guides() {
            assert!(limits().any(|l| l.0 == g.name), "{} is unknown", g.name);
        }
    }

    #[test]
    fn functions_are_found_by_what_they_do() {
        for (question, wanted) in [
            ("add numbers", "SUM"),
            ("average", "AVERAGE"),
            ("औसत", "AVERAGE"),
            ("जोड", "SUM"),
            ("remove duplicates", "UNIQUE"),
            ("loan payment", "PMT"),
            ("ऋणको किस्ता", "PMT"),
            ("today", "TODAY"),
            ("आज", "TODAY"),
            ("vlook", "VLOOKUP"),
            ("days between two dates", "DAYS"),
            ("join text", "CONCAT"),
            ("count cells that are empty", "COUNTBLANK"),
            ("random number", "RAND"),
            ("largest", "MAX"),
        ] {
            let found = search_functions(question);
            let first: Vec<_> = found.iter().take(4).map(|g| g.name).collect();
            assert!(first.contains(&wanted), "{question}: {first:?}");
        }
        assert_eq!(search_functions("sumif")[0].name, "SUMIF");
        assert!(search_functions("qwxyz").is_empty());
        assert_eq!(search_functions(" ").len(), function_guides().len());
    }

    #[test]
    fn arguments_that_go_on_are_counted() {
        let name = |f: &str, i| {
            let g = function_guide(f).unwrap();
            g.argument(i).map(|a| a.0)
        };
        assert_eq!(name("sumifs", 2).as_deref(), Some("criteria1"));
        assert_eq!(name("sumifs", 3).as_deref(), Some("criteria_range2"));
        assert_eq!(name("sumifs", 6).as_deref(), Some("criteria3"));
        assert_eq!(name("SUM", 4).as_deref(), Some("number5"));
        assert_eq!(name("ABS", 1), None);
        let left = function_guide("_xlfn.LEFT").unwrap();
        assert_eq!(left.signature(), "LEFT(text, [num_chars])");
    }

    #[test]
    fn the_argument_at_the_caret_is_known() {
        for (typed, wanted) in [
            ("=SUM(", Some(("SUM", 0))),
            ("=IF(A1>1,", Some(("IF", 1))),
            ("=IF(SUM(A1,B1),2", Some(("IF", 1))),
            ("=IF(SUM(A1,", Some(("SUM", 1))),
            ("=IF(A1=\"a,(b\",", Some(("IF", 1))),
            ("=ROUND((A1+B1", Some(("ROUND", 0))),
            ("=SUM({1,2,3},", Some(("SUM", 1))),
            ("=1+2", None),
            ("=SUM(1)", None),
            ("=NORM.DIST(1,", Some(("NORM.DIST", 1))),
        ] {
            assert_eq!(argument_at(typed, typed.len()), wanted, "{typed}");
        }
    }
}
