//! Labels of lists: bullets and numbers at the start of paragraphs.

use ed_model::doc::NumFormat;

#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    Bullet(char),
    Number {
        /// What the number may be: `i` is a letter and a Roman number.
        values: Vec<(NumFormat, u32)>,
        /// What stands around it, such as `(` and `)`.
        before: &'static str,
        after: &'static str,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Label {
    pub mark: Mark,
    /// Its length in the text, with the space behind it.
    pub len: usize,
}

const BULLETS: &str = "•●○◦▪■□▫➢➤►✓✔❖◆◇·∙⁃‣–—-*";

/// The label that the text starts with.
pub fn label(text: &str) -> Option<Label> {
    let word = text.split(' ').next()?;
    let rest = &text[word.len()..];
    let len = text.len() - rest.trim_start().len();
    // A label alone still is one: its text may stand behind a gap.
    let mut chars = word.chars();
    let first = chars.next()?;
    let is_private = matches!(first, '\u{F020}'..='\u{F0FF}');
    if chars.next().is_none() && (is_private || BULLETS.contains(first)) {
        // The letters of Symbol and Wingdings.
        let bullet = match first {
            '\u{F0B7}' => '•',
            '\u{F0A7}' => '▪',
            '\u{F0D8}' => '➢',
            '\u{F0FC}' => '✓',
            '\u{F076}' => '❖',
            c => c,
        };
        return Some(Label {
            mark: Mark::Bullet(bullet),
            len,
        });
    }
    let (before, inner) = match word.strip_prefix('(') {
        Some(inner) => ("(", inner),
        None => ("", word),
    };
    let (after, inner) = if let Some(inner) = inner.strip_suffix(')') {
        (")", inner)
    } else if let (Some(inner), "") = (inner.strip_suffix('.'), before) {
        (".", inner)
    } else {
        return None;
    };
    let values = values(inner);
    (!values.is_empty()).then_some(Label {
        mark: Mark::Number {
            values,
            before,
            after,
        },
        len,
    })
}

fn values(text: &str) -> Vec<(NumFormat, u32)> {
    let mut out = Vec::new();
    let count = text.chars().count();
    if count == 0 || count > 6 {
        return out;
    }
    if count <= 3 {
        if text.chars().all(|c| c.is_ascii_digit()) {
            out.extend(text.parse().ok().map(|n| (NumFormat::Decimal, n)));
            return out;
        }
        let digits = text
            .chars()
            .map(|c| (c as u32).checked_sub(0x966).filter(|d| *d < 10));
        if let Some(digits) = digits.collect::<Option<Vec<u32>>>() {
            let number = digits.iter().fold(0, |n, digit| n * 10 + digit);
            out.push((NumFormat::Devanagari, number));
            return out;
        }
    }
    let is_lower = text.chars().all(|c| c.is_ascii_lowercase());
    if !is_lower && !text.chars().all(|c| c.is_ascii_uppercase()) {
        return out;
    }
    let lower = text.to_ascii_lowercase();
    if count == 1 {
        let number = u32::from(lower.as_bytes()[0] - b'a' + 1);
        out.push((
            if is_lower {
                NumFormat::LowerLetter
            } else {
                NumFormat::UpperLetter
            },
            number,
        ));
    }
    let roman =
        (1..=100).find(|n| ed_model::doc::format_number(*n, &NumFormat::LowerRoman) == lower);
    if let Some(number) = roman {
        out.push((
            if is_lower {
                NumFormat::LowerRoman
            } else {
                NumFormat::UpperRoman
            },
            number,
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_are_told_from_words() {
        let number = |values: &[(NumFormat, u32)], before, after, len| {
            Some(Label {
                mark: Mark::Number {
                    values: values.to_vec(),
                    before,
                    after,
                },
                len,
            })
        };
        use NumFormat::{Decimal, Devanagari, LowerLetter, LowerRoman, UpperRoman};
        assert_eq!(label("12. Text"), number(&[(Decimal, 12)], "", ".", 4));
        assert_eq!(label("(b) Text"), number(&[(LowerLetter, 2)], "(", ")", 4));
        assert_eq!(
            label("i) Text"),
            number(&[(LowerLetter, 9), (LowerRoman, 1)], "", ")", 3)
        );
        assert_eq!(label("IV. Text"), number(&[(UpperRoman, 4)], "", ".", 4));
        assert_eq!(label("३. पाठ"), number(&[(Devanagari, 3)], "", ".", 5));
        let bullet = Some(Label {
            mark: Mark::Bullet('•'),
            len: 4,
        });
        assert_eq!(label("\u{F0B7} Text"), bullet);
        for text in [
            "Text",
            "2024. Text",
            "1.5 m",
            "Mr. X",
            "-5 degrees",
            "",
            "अ. क",
        ] {
            assert_eq!(label(text), None, "{text}");
        }
    }
}
