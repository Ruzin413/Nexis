//! Flash Fill: works out from one or two examples how a column is made from
//! the texts beside it, and does the same for the other rows.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};

use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Class {
    Letter,
    Digit,
    Space,
    Other,
}

fn class(g: &str) -> Class {
    match g.chars().next() {
        Some(c) if c.is_numeric() => Class::Digit,
        Some(c) if c.is_alphabetic() => Class::Letter,
        Some(c) if c.is_whitespace() => Class::Space,
        _ => Class::Other,
    }
}

/// What the words of a text are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Words {
    /// Between spaces.
    Spaced,
    /// Letters and digits.
    Mixed,
    Letters,
    Digits,
}

impl Words {
    fn holds(self, g: &str) -> bool {
        match (self, class(g)) {
            (Words::Spaced, c) => c != Class::Space,
            (Words::Mixed, c) => matches!(c, Class::Letter | Class::Digit),
            (Words::Letters, c) => c == Class::Letter,
            (Words::Digits, c) => c == Class::Digit,
        }
    }
}

/// The first is 0; from the end the last one is 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Nth {
    n: usize,
    from_end: bool,
}

impl Nth {
    fn of(self, len: usize) -> Option<usize> {
        match self.from_end {
            true => len.checked_sub(self.n + 1),
            false => Some(self.n).filter(|n| *n < len),
        }
    }

    fn cost(self) -> u32 {
        5 * self.n as u32 + 2 * u32::from(self.from_end)
    }
}

/// A part of one source text.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Pick {
    Whole,
    Word(Words, Nth),
    /// The first letters of a word, or the last.
    Letters(Words, Nth, usize, bool),
    /// Between two of these signs.
    Field(String, Nth),
    /// All before, or all after, one of these signs.
    Before(String, Nth),
    After(String, Nth),
    /// So many letters from a place in the text.
    Cut(Nth, usize),
    /// Only the letters or digits, without what is between.
    Only(Words),
    /// The first letter of every word, with this after each.
    Initials(&'static str, bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Case {
    AsIs,
    Upper,
    Lower,
    /// Each word begins with a capital.
    Title,
}

const CASES: [Case; 4] = [Case::AsIs, Case::Upper, Case::Lower, Case::Title];

impl Case {
    fn apply(self, text: String) -> String {
        match self {
            Case::AsIs => text,
            Case::Upper => text.to_uppercase(),
            Case::Lower => text.to_lowercase(),
            Case::Title => {
                let mut out = String::with_capacity(text.len());
                let mut inside = false;
                for c in text.chars() {
                    match inside {
                        true => out.extend(c.to_lowercase()),
                        false => out.extend(c.to_uppercase()),
                    }
                    inside = c.is_alphanumeric() || inside && matches!(c, '\'' | '’');
                }
                out
            }
        }
    }
}

struct Source<'a> {
    text: &'a str,
    letters: Vec<&'a str>,
}

impl<'a> Source<'a> {
    fn new(text: &'a str) -> Self {
        let text = text.trim();
        Source {
            text,
            letters: text.graphemes(true).collect(),
        }
    }

    /// Where the words are.
    fn words(&self, kind: Words) -> Vec<(usize, usize)> {
        let mut out: Vec<(usize, usize)> = Vec::new();
        let mut open = false;
        for (i, g) in self.letters.iter().enumerate() {
            let holds = kind.holds(g);
            match (holds, open) {
                (true, true) => {
                    if let Some(last) = out.last_mut() {
                        last.1 = i + 1;
                    }
                }
                (true, false) => out.push((i, i + 1)),
                _ => {}
            }
            open = holds;
        }
        out
    }

    fn join(&self, from: usize, to: usize) -> String {
        self.letters[from..to].concat()
    }

    fn signs(&self, sign: &str) -> Vec<usize> {
        let all = self.letters.iter().enumerate();
        all.filter(|(_, g)| **g == sign).map(|(i, _)| i).collect()
    }

    fn pick(&self, pick: &Pick) -> Option<String> {
        if self.letters.is_empty() {
            return None;
        }
        let len = self.letters.len();
        let text = match pick {
            Pick::Whole => self.text.to_owned(),
            Pick::Word(kind, nth) => {
                let words = self.words(*kind);
                let (a, b) = words[nth.of(words.len())?];
                self.join(a, b)
            }
            Pick::Letters(kind, nth, count, last) => {
                let words = self.words(*kind);
                let (a, b) = words[nth.of(words.len())?];
                let count = (*count).min(b - a);
                match last {
                    true => self.join(b - count, b),
                    false => self.join(a, a + count),
                }
            }
            Pick::Field(sign, nth) => {
                let signs = self.signs(sign);
                let i = nth.of(signs.len() + 1)?;
                if signs.is_empty() {
                    return None;
                }
                let from = i.checked_sub(1).map_or(0, |i| signs[i] + 1);
                self.join(from, signs.get(i).copied().unwrap_or(len))
            }
            Pick::Before(sign, nth) => {
                let signs = self.signs(sign);
                self.join(0, signs[nth.of(signs.len())?])
            }
            Pick::After(sign, nth) => {
                let signs = self.signs(sign);
                self.join(signs[nth.of(signs.len())?] + 1, len)
            }
            Pick::Cut(nth, count) => {
                let from = nth.of(len)?;
                let to = (from + count).min(len);
                self.join(from, to)
            }
            Pick::Only(kind) => {
                let kept = self.letters.iter().filter(|g| kind.holds(g));
                kept.copied().collect()
            }
            Pick::Initials(after, last_too) => {
                let words = self.words(Words::Spaced);
                let mut out = String::new();
                for (i, (a, _)) in words.iter().enumerate() {
                    out += self.letters[*a];
                    if *last_too || i + 1 < words.len() {
                        out += after;
                    }
                }
                out
            }
        };
        // Spaces around a field are not part of it.
        Some(text.trim().to_owned()).filter(|t| !t.is_empty())
    }

    /// All parts that may be meant, for looking them up in an example.
    fn picks(&self) -> Vec<Pick> {
        let mut out = vec![
            Pick::Whole,
            Pick::Only(Words::Digits),
            Pick::Only(Words::Letters),
        ];
        out.push(Pick::Only(Words::Mixed));
        for after in ["", ".", ". ", " "] {
            out.extend([true, false].map(|last| Pick::Initials(after, last)));
        }
        let nths = |len: usize| {
            let ends = [false, true];
            let all =
                (0..len.min(MOST_WORDS)).flat_map(move |n| ends.map(|from_end| (n, from_end)));
            all.map(|(n, from_end)| Nth { n, from_end })
        };
        for kind in [Words::Spaced, Words::Mixed, Words::Letters, Words::Digits] {
            let words = self.words(kind);
            for nth in nths(words.len()) {
                out.push(Pick::Word(kind, nth));
                let long = nth.of(words.len()).map_or(0, |i| words[i].1 - words[i].0);
                for count in 1..long.min(MOST_LETTERS) {
                    out.push(Pick::Letters(kind, nth, count, false));
                    out.push(Pick::Letters(kind, nth, count, true));
                }
            }
        }
        let mut signs: Vec<&str> = Vec::new();
        for g in &self.letters {
            if matches!(class(g), Class::Other | Class::Space) && !signs.contains(g) {
                signs.push(g);
            }
        }
        for sign in signs.into_iter().take(8) {
            let count = self.signs(sign).len();
            out.extend(nths(count + 1).map(|n| Pick::Field(sign.to_owned(), n)));
            for nth in nths(count) {
                out.push(Pick::Before(sign.to_owned(), nth));
                out.push(Pick::After(sign.to_owned(), nth));
            }
        }
        let len = self.letters.len();
        for nth in nths(len.min(MOST_LETTERS)) {
            let from = nth.of(len).unwrap_or(0);
            let counts = 1..=(len - from).min(MOST_LETTERS);
            out.extend(counts.map(|count| Pick::Cut(nth, count)));
        }
        out
    }
}

/// Words of a text that are looked at.
const MOST_WORDS: usize = 12;
/// Letters that are counted off.
const MOST_LETTERS: usize = 12;
/// Columns that are looked at.
pub(crate) const MOST_COLS: usize = 20;
/// Letters an example may have.
const LONGEST: usize = 500;

/// How far a part is from what people mean most often.
fn cost(pick: &Pick) -> u32 {
    match pick {
        Pick::Whole => 20,
        Pick::Word(Words::Spaced, n) => 30 + n.cost(),
        Pick::Word(_, n) => 32 + n.cost(),
        Pick::Letters(_, n, count, last) => {
            40 + n.cost() + 3 * *count as u32 + 5 * u32::from(*last)
        }
        Pick::Field(_, n) => 31 + n.cost(),
        Pick::Before(_, n) | Pick::After(_, n) => 36 + n.cost(),
        Pick::Cut(n, count) => 55 + n.cost() + *count as u32,
        Pick::Only(_) => 38,
        Pick::Initials(..) => 44,
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Piece {
    Text(String),
    Part { col: usize, pick: Pick, case: Case },
}

/// How a text is put together.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Recipe(Vec<Piece>);

/// Letters that stay the same in every row are taken for such only when
/// nothing else explains them; signs between parts are usual.
fn cost_of_text(text: &str) -> u32 {
    let mut before = None;
    let one = |g: &str| {
        let now = class(g);
        let goes_on = before.replace(now) == Some(now);
        match now {
            Class::Space => 4,
            Class::Other => 6,
            _ if goes_on => 5,
            Class::Letter => 70,
            // Digits stand for data more often than words do.
            Class::Digit => 120,
        }
    };
    10 + text.graphemes(true).map(one).sum::<u32>()
}

/// Parts seldom meet in the middle of a word or number.
fn cost_of_seam(before: &str, after: &str) -> u32 {
    let (before, after) = (
        before.graphemes(true).next_back(),
        after.graphemes(true).next(),
    );
    let (Some(a), Some(b)) = (before.map(class), after.map(class)) else {
        return 0;
    };
    match a == b && matches!(a, Class::Letter | Class::Digit) {
        true => 60,
        false => 0,
    }
}

impl Recipe {
    /// The simplest way to make each example from the texts of its row.
    pub fn find(examples: &[(Vec<String>, String)]) -> Option<Recipe> {
        let (first, wanted) = examples.first()?;
        let long = |t: &String| t.trim().is_empty() || t.graphemes(true).count() > LONGEST;
        if examples.iter().any(|(_, w)| long(w)) {
            return None;
        }
        let sources: Vec<Vec<Source>> = examples
            .iter()
            .map(|(row, _)| row.iter().take(MOST_COLS).map(|t| Source::new(t)).collect())
            .collect();
        // Parts that give the same in every example count once, the most
        // likely one.
        let mut parts: HashMap<Vec<String>, (u32, Piece)> = HashMap::new();
        for col in 0..first.len().min(MOST_COLS) {
            for pick in sources[0][col].picks() {
                let made: Option<Vec<String>> = sources
                    .iter()
                    .map(|row| row.get(col)?.pick(&pick))
                    .collect();
                let Some(made) = made else { continue };
                for case in CASES {
                    let cased: Vec<String> = made.iter().map(|t| case.apply(t.clone())).collect();
                    let cost = cost(&pick) + if case == Case::AsIs { 0 } else { 6 };
                    if (case != Case::AsIs && cased == made) || !wanted.contains(&cased[0]) {
                        continue;
                    }
                    let known = parts.get(&cased).is_some_and(|(c, _)| *c <= cost);
                    if !known {
                        let pick = pick.clone();
                        parts.insert(cased, (cost, Piece::Part { col, pick, case }));
                    }
                }
            }
        }
        let mut parts: Vec<(Vec<String>, u32, Piece)> =
            parts.into_iter().map(|(t, (c, p))| (t, c, p)).collect();
        parts.sort_by(|a, b| (a.1, &a.0).cmp(&(b.1, &b.0)));
        search(examples, &parts)
    }

    /// What it makes of a row; `None` when a part is not there.
    pub fn make(&self, row: &[String]) -> Option<String> {
        let mut out = String::new();
        for piece in &self.0 {
            match piece {
                Piece::Text(t) => out += t,
                Piece::Part { col, pick, case } => {
                    let source = Source::new(row.get(*col)?);
                    out += &case.apply(source.pick(pick)?);
                }
            }
        }
        Some(out)
    }
}

/// The cheapest way through all examples at once: a place says how much of
/// each is made, and at the end whether anything came from the rows.
fn search(
    examples: &[(Vec<String>, String)],
    parts: &[(Vec<String>, u32, Piece)],
) -> Option<Recipe> {
    let wanted: Vec<&str> = examples.iter().map(|(_, w)| w.as_str()).collect();
    let end: Vec<usize> = wanted.iter().map(|w| w.len()).chain([1]).collect();
    let start = vec![0; end.len()];
    let mut came: HashMap<Vec<usize>, (u32, Vec<usize>, Piece)> = HashMap::new();
    let mut done: HashSet<Vec<usize>> = HashSet::new();
    let mut open = BinaryHeap::from([Reverse((0u32, start.clone()))]);
    while let Some(Reverse((cost, at))) = open.pop() {
        if !done.insert(at.clone()) {
            continue;
        }
        if at == end {
            let mut pieces = Vec::new();
            let mut at = at;
            while at != start {
                let (_, from, piece) = came.remove(&at)?;
                pieces.push(piece);
                at = from;
            }
            pieces.reverse();
            return Some(Recipe(pieces));
        }
        if done.len() > 5000 {
            return None;
        }
        let rest: Vec<&str> = wanted.iter().zip(&at).map(|(w, i)| &w[*i..]).collect();
        let seam = cost_of_seam(&wanted[0][..at[0]], rest[0]);
        let mut step = |by: Vec<usize>, more: u32, piece: Piece| {
            let mut to: Vec<usize> = at.iter().zip(&by).map(|(a, b)| a + b).collect();
            to.push(at[by.len()].max(usize::from(matches!(piece, Piece::Part { .. }))));
            let cost = cost + more + seam;
            if done.contains(&to) || came.get(&to).is_some_and(|(c, ..)| *c <= cost) {
                return;
            }
            came.insert(to.clone(), (cost, at.clone(), piece));
            open.push(Reverse((cost, to)));
        };
        for (made, cost, piece) in parts {
            if made.iter().zip(&rest).all(|(m, r)| r.starts_with(m)) {
                let by = made.iter().map(String::len).collect();
                // One more part is one more thing to be wrong about.
                step(by, cost + 5, piece.clone());
            }
        }
        let mut same = 0;
        for g in rest[0].graphemes(true) {
            let to = same + g.len();
            if !rest.iter().all(|r| r.get(same..to) == Some(g)) {
                break;
            }
            same = to;
            let text = &rest[0][..same];
            step(
                vec![same; rest.len()],
                cost_of_text(text),
                Piece::Text(text.into()),
            );
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fills `rows` after the example given for the first ones.
    fn fill(rows: &[&[&str]], examples: &[&str]) -> Vec<String> {
        let rows: Vec<Vec<String>> = rows
            .iter()
            .map(|r| r.iter().map(|t| (*t).to_owned()).collect())
            .collect();
        let known = rows.iter().zip(examples);
        let known: Vec<_> = known.map(|(r, e)| (r.clone(), (*e).to_owned())).collect();
        let Some(recipe) = Recipe::find(&known) else {
            return Vec::new();
        };
        let rest = rows[examples.len()..].iter();
        rest.map(|r| recipe.make(r).unwrap_or_default()).collect()
    }

    #[test]
    fn names_are_taken_apart() {
        let names: &[&[&str]] = &[
            &["Ram Thapa"],
            &["Sita Kumari Rai"],
            &["सुनीता शर्मा"],
            &["Hari"],
        ];
        assert_eq!(fill(names, &["Ram"]), ["Sita", "सुनीता", "Hari"]);
        assert_eq!(fill(names, &["Thapa"]), ["Rai", "शर्मा", "Hari"]);
        assert_eq!(fill(names, &["RT"]), ["SKR", "सुश", "H"]);
        assert_eq!(fill(names, &["R.T."]), ["S.K.R.", "सु.श.", "H."]);
        assert_eq!(
            fill(names, &["Thapa, Ram"]),
            ["Rai, Sita", "शर्मा, सुनीता", "Hari, Hari"]
        );
        assert_eq!(
            fill(names, &["RAM THAPA"]),
            ["SITA KUMARI RAI", "सुनीता शर्मा", "HARI"]
        );
        assert_eq!(fill(names, &["R. Thapa"])[0], "S. Rai");
    }

    #[test]
    fn columns_are_put_together() {
        let rows: &[&[&str]] = &[
            &["Ram", "Thapa", "Pokhara"],
            &["Sita", "Rai", "Butwal"],
            &["आशा", "गुरुङ", "पोखरा"],
        ];
        assert_eq!(fill(rows, &["Ram Thapa"]), ["Sita Rai", "आशा गुरुङ"]);
        assert_eq!(
            fill(rows, &["ram.thapa@example.com"])[0],
            "sita.rai@example.com"
        );
        assert_eq!(
            fill(rows, &["Thapa (Pokhara)"]),
            ["Rai (Butwal)", "गुरुङ (पोखरा)"]
        );
    }

    #[test]
    fn numbers_get_another_form() {
        let phones: &[&[&str]] = &[&["9841234567"], &["9801112223"]];
        assert_eq!(fill(phones, &["984-123-4567"]), ["980-111-2223"]);
        let phones: &[&[&str]] = &[&["(984) 123-4567"], &["(980) 111-2223"]];
        assert_eq!(fill(phones, &["9841234567"]), ["9801112223"]);
        let codes: &[&[&str]] = &[&["AB-1204-X"], &["C-77-YZ"]];
        assert_eq!(fill(codes, &["1204"]), ["77"]);
        assert_eq!(fill(codes, &["X"]), ["YZ"]);
        let mails: &[&[&str]] = &[&["ram.thapa@example.com"], &["sita@mail.example.org"]];
        assert_eq!(fill(mails, &["ram.thapa"]), ["sita"]);
        assert_eq!(fill(mails, &["example.com"]), ["mail.example.org"]);
        let dates: &[&[&str]] = &[&["2024-05-17"], &["2023-11-02"]];
        assert_eq!(fill(dates, &["17/05/2024"]), ["02/11/2023"]);
    }

    #[test]
    fn words_of_ones_own_go_between() {
        let rows: &[&[&str]] = &[&["Ram", "24"], &["Sita", "7"]];
        assert_eq!(
            fill(rows, &["Ram is 24 years old"]),
            ["Sita is 7 years old"]
        );
        assert_eq!(fill(rows, &["ID-24"]), ["ID-7"]);
        assert_eq!(fill(rows, &["Mr. Ram"]), ["Mr. Sita"]);
        let rows: &[&[&str]] = &[&["Ram Thapa"], &["Sita Rai"]];
        assert_eq!(fill(rows, &["rthapa"]), ["srai"]);
        assert_eq!(fill(rows, &["Dear Ram,"]), ["Dear Sita,"]);
        let rows: &[&[&str]] = &[&["report_2024.xlsx"], &["my notes.docx"]];
        assert_eq!(fill(rows, &["report_2024"]), ["my notes"]);
        assert_eq!(fill(rows, &["xlsx"]), ["docx"]);
    }

    #[test]
    fn a_second_example_settles_it() {
        let rows: &[&[&str]] = &[&["Ram Thapa"], &["Sita Kumari Rai"], &["Om Bir Pun"]];
        // The second word, not the last.
        assert_eq!(fill(rows, &["Thapa", "Kumari"]), ["Bir"]);
        assert!(fill(rows, &["Thapa", "nothing like it"]).is_empty());
        assert!(fill(rows, &["xyz"]).is_empty());
    }

    #[test]
    fn long_texts_do_not_take_long() {
        let text = "word and more, ".repeat(30);
        let rows: &[&[&str]] = &[&[text.as_str(), &text], &["a b", "c d"]];
        let begun = std::time::Instant::now();
        fill(rows, &[&text]);
        assert!(begun.elapsed().as_secs() < 5);
    }
}
