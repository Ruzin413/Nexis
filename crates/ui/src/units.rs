//! Lengths as people write them: "2.5 cm", "1/2 in", "12 pt", "२.५ सेमी".
//! Inside the app a length is a number of points.

use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    /// A plain number.
    None,
    Cm,
    Mm,
    Inch,
    Point,
    Pixel,
    Percent,
    Degree,
    Second,
    /// Lines of text, for line spacing.
    Lines,
}

/// Every unit with the words for it. The first is the one shown.
const WORDS: [(Unit, &[&str]); 9] = [
    (Unit::Cm, &["cm", "सेमी", "से.मी.", "सेन्टिमिटर"]),
    (Unit::Mm, &["mm", "मिमी", "मि.मी."]),
    (
        Unit::Inch,
        &["in", "\"", "″", "inch", "inches", "इन्च", "इंच"],
    ),
    (Unit::Point, &["pt", "point", "points", "पोइन्ट"]),
    (Unit::Pixel, &["px"]),
    (Unit::Percent, &["%", "percent", "प्रतिशत"]),
    (Unit::Degree, &["°", "deg", "degrees", "डिग्री"]),
    (Unit::Second, &["s", "sec", "seconds", "सेकेन्ड"]),
    (Unit::Lines, &["lines", "line", "li"]),
];

/// Which unit lengths are shown in: 0 for cm, 1 for inches.
static LENGTHS: AtomicU8 = AtomicU8::new(0);

/// The unit the user has chosen for lengths.
pub fn lengths() -> Unit {
    match LENGTHS.load(Ordering::Relaxed) {
        1 => Unit::Inch,
        2 => Unit::Point,
        3 => Unit::Mm,
        _ => Unit::Cm,
    }
}

pub fn set_lengths(unit: Unit) {
    let n = match unit {
        Unit::Inch => 1,
        Unit::Point => 2,
        Unit::Mm => 3,
        _ => 0,
    };
    LENGTHS.store(n, Ordering::Relaxed);
}

impl Unit {
    /// Points in one of this unit. `None` when it is not a length.
    pub fn points(self) -> Option<f64> {
        Some(match self {
            Unit::Cm => 72.0 / 2.54,
            Unit::Mm => 72.0 / 25.4,
            Unit::Inch => 72.0,
            Unit::Point => 1.0,
            Unit::Pixel => 0.75,
            _ => return None,
        })
    }

    pub fn word(self) -> &'static str {
        WORDS.iter().find(|w| w.0 == self).map_or("", |w| w.1[0])
    }

    /// How much one press of an arrow changes a number of this unit.
    pub fn step(self) -> f64 {
        match self {
            Unit::Cm | Unit::Inch | Unit::Lines | Unit::Second => 0.1,
            Unit::Degree => 15.0,
            Unit::Percent => 5.0,
            _ => 1.0,
        }
    }

    fn decimals(self) -> usize {
        match self {
            Unit::Degree | Unit::Pixel => 0,
            _ => 2,
        }
    }

    /// The number with its unit, without needless zeros.
    pub fn show(self, value: f64) -> String {
        let number = trim(format!("{value:.*}", self.decimals()));
        match self {
            Unit::None => number,
            Unit::Percent | Unit::Degree => format!("{number}{}", self.word()),
            _ => format!("{number} {}", self.word()),
        }
    }
}

fn trim(mut s: String) -> String {
    if s.contains('.') {
        s.truncate(s.trim_end_matches('0').trim_end_matches('.').len());
    }
    if s == "-0" { "0".into() } else { s }
}

/// A length in the user's unit.
pub fn show_length(points: f64) -> String {
    let unit = lengths();
    unit.show(points / unit.points().unwrap_or(1.0))
}

/// Reads what was typed into a box of numbers in `unit`: a number with or
/// without a unit, or a small sum such as "21 cm / 3". The answer is in
/// `unit`. Digits may be Devanagari ones.
pub fn read(text: &str, unit: Unit) -> Option<f64> {
    let mut r = Reader {
        rest: text.trim(),
        unit,
        depth: 0,
    };
    let v = r.sum()?;
    (r.rest.trim().is_empty() && v.is_finite()).then_some(v)
}

struct Reader<'a> {
    rest: &'a str,
    unit: Unit,
    depth: u32,
}

impl Reader<'_> {
    fn take(&mut self, signs: &[char]) -> Option<char> {
        let rest = self.rest.trim_start();
        let c = rest.chars().next().filter(|c| signs.contains(c))?;
        self.rest = &rest[c.len_utf8()..];
        Some(c)
    }

    fn sum(&mut self) -> Option<f64> {
        let mut v = self.product()?;
        while let Some(sign) = self.take(&['+', '-', '\u{2212}']) {
            let b = self.product()?;
            v = if sign == '+' { v + b } else { v - b };
        }
        Some(v)
    }

    fn product(&mut self) -> Option<f64> {
        // "2 cm * 3" is three times 2 cm, and "1/2 in" half an inch: one unit
        // is for all of it, wherever it stands.
        let (mut v, mut factor) = self.number()?;
        while let Some(sign) = self.take(&['*', '\u{d7}', '/', '\u{f7}']) {
            let (b, second) = self.number()?;
            if factor.is_some() && second.is_some() {
                return None;
            }
            factor = factor.or(second);
            v = if matches!(sign, '*' | '\u{d7}') {
                v * b
            } else {
                v / b
            };
        }
        // "(1 + 2) in"
        if factor.is_none() {
            factor = self.factor()?;
        }
        Some(v * factor.unwrap_or(1.0))
    }

    /// A number, and what its unit multiplies it with if it has one.
    fn number(&mut self) -> Option<(f64, Option<f64>)> {
        if self.depth > 20 {
            return None;
        }
        if let Some(sign) = self.take(&['-', '\u{2212}', '+', '(']) {
            self.depth += 1;
            let v = match sign {
                '(' => {
                    let v = self.sum()?;
                    self.take(&[')'])?;
                    (v, None)
                }
                '+' => self.number()?,
                _ => {
                    let (v, factor) = self.number()?;
                    (-v, factor)
                }
            };
            self.depth -= 1;
            return Some(v);
        }
        self.rest = self.rest.trim_start();
        let mut digits = String::new();
        let mut end = 0;
        for (i, c) in self.rest.char_indices() {
            match c {
                '0'..='9' => digits.push(c),
                '\u{966}'..='\u{96f}' => digits.push((b'0' + (c as u32 - 0x966) as u8) as char),
                // Half of the world writes 2,5.
                '.' | ',' if !digits.contains('.') => digits.push('.'),
                _ => break,
            }
            end = i + c.len_utf8();
        }
        if !digits.contains(|c: char| c.is_ascii_digit()) {
            return None;
        }
        self.rest = &self.rest[end..];
        Some((digits.parse().ok()?, self.factor()?))
    }

    /// Reads a unit if there is one: what the number before it is multiplied
    /// with to be in the unit of the box. `None` for one that does not fit.
    fn factor(&mut self) -> Option<Option<f64>> {
        let rest = self.rest.trim_start();
        let lower = rest.to_lowercase();
        let found = WORDS
            .iter()
            .flat_map(|(u, words)| words.iter().map(move |w| (*u, *w)))
            .filter(|(_, w)| lower.starts_with(w))
            .max_by_key(|(_, w)| w.len());
        let Some((unit, word)) = found else {
            return Some(None);
        };
        let after = rest.get(word.len()..)?;
        if word.ends_with(char::is_alphabetic) && after.starts_with(char::is_alphabetic) {
            return None;
        }
        self.rest = after;
        if unit == self.unit {
            return Some(Some(1.0));
        }
        Some(Some(unit.points()? / self.unit.points()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(text: &str, unit: Unit, want: f64) {
        let got = read(text, unit).unwrap_or_else(|| panic!("{text} is not read"));
        assert!((got - want).abs() < 1e-6, "{text}: {got}, not {want}");
    }

    #[test]
    fn numbers_are_read_with_and_without_a_unit() {
        close("2.5", Unit::Cm, 2.5);
        close(" 2,5 cm ", Unit::Cm, 2.5);
        close("1 in", Unit::Cm, 2.54);
        close("1\"", Unit::Point, 72.0);
        close("1/2 in", Unit::Point, 36.0);
        close("25.4 MM", Unit::Inch, 1.0);
        close("-3 pt", Unit::Point, -3.0);
        close("50 %", Unit::Percent, 50.0);
        close("90°", Unit::Degree, 90.0);
        close("1.15 lines", Unit::Lines, 1.15);
    }

    #[test]
    fn devanagari_digits_and_units_are_read() {
        close("२.५ सेमी", Unit::Cm, 2.5);
        close("१२", Unit::Point, 12.0);
        close("१ इन्च", Unit::Point, 72.0);
    }

    #[test]
    fn small_sums_are_worked_out() {
        close("21 cm / 3", Unit::Cm, 7.0);
        close("1 in + 1 cm", Unit::Cm, 3.54);
        close("(21 - 2 * 2.5) / 2", Unit::Cm, 8.0);
        close("2 * 3 cm", Unit::Cm, 6.0);
        close("(1 + 2) / 2 in", Unit::Point, 108.0);
        close("(1/4) in", Unit::Point, 18.0);
        close("-1/2 in", Unit::Point, -36.0);
    }

    #[test]
    fn what_is_no_number_is_refused() {
        for text in [
            "", "cm", "abc", "2 cats", "2 2", "1/0", "3 pt", "(1", "1 +", ".",
        ] {
            assert_eq!(read(text, Unit::Degree), None, "{text:?}");
        }
        assert_eq!(read("2 cm * 3 cm", Unit::Cm), None);
        assert_eq!(read(&"(".repeat(100_000), Unit::Cm), None);
        assert_eq!(read(&"-".repeat(100_000), Unit::Cm), None);
    }

    #[test]
    fn numbers_are_shown_without_needless_zeros() {
        assert_eq!(Unit::Cm.show(2.5), "2.5 cm");
        assert_eq!(Unit::Cm.show(2.539999), "2.54 cm");
        assert_eq!(Unit::Point.show(12.0), "12 pt");
        assert_eq!(Unit::Percent.show(100.0), "100%");
        assert_eq!(Unit::None.show(-0.001), "0");
        assert_eq!(show_length(72.0), "2.54 cm");
    }
}
