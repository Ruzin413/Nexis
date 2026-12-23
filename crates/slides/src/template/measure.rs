//! How much room text needs, a little more than it does: known before a
//! slide is laid out, and the same on every PC.

/// Width of the letters, height of a line.
const FONTS: [(&str, f64, f64); 21] = [
    ("Segoe UI", 1.0, 1.33),
    ("Segoe UI Light", 0.97, 1.33),
    ("Segoe UI Semilight", 0.98, 1.33),
    ("Segoe UI Semibold", 1.05, 1.33),
    ("Segoe UI Black", 1.2, 1.33),
    ("Georgia", 1.03, 1.14),
    ("Verdana", 1.17, 1.22),
    ("Arial", 1.0, 1.15),
    ("Arial Black", 1.22, 1.41),
    ("Bahnschrift", 1.0, 1.2),
    ("Candara", 0.95, 1.22),
    ("Ink Free", 1.02, 1.24),
    ("Palatino Linotype", 1.0, 1.35),
    ("Cambria", 0.98, 1.17),
    ("Calibri", 0.92, 1.22),
    ("Constantia", 0.98, 1.22),
    ("Corbel", 0.94, 1.22),
    ("Franklin Gothic Medium", 0.98, 1.13),
    ("Trebuchet MS", 1.02, 1.16),
    ("Nirmala UI", 1.0, 1.36),
    ("Nirmala UI Semilight", 1.0, 1.36),
];
/// Of Devanagari, in whatever font.
const DEVA: f64 = 1.42;
/// Pixels of a point.
pub(super) const PX: f64 = 4.0 / 3.0;

fn font(name: &str) -> (f64, f64) {
    let known = FONTS.iter().find(|f| f.0.eq_ignore_ascii_case(name));
    known.map_or((1.08, 1.36), |f| (f.1, f.2))
}

fn is_deva(c: char) -> bool {
    ('\u{900}'..='\u{97f}').contains(&c)
}

/// How wide it is, in sizes of the letters.
pub(super) fn wide(text: &str, face: &str, bold: bool) -> f64 {
    let one = |c: char| match c {
        '\u{901}'
        | '\u{902}'
        | '\u{941}'..='\u{943}'
        | '\u{947}'
        | '\u{948}'
        | '\u{94d}'
        | '\u{93c}' => 0.0,
        '\u{93e}'..='\u{940}' | '\u{94b}' | '\u{94c}' | '\u{964}' => 0.3,
        c if is_deva(c) => 0.66,
        ' ' | 'i' | 'l' | 'j' | 't' | 'f' | 'r' | 'I' | '.' | ',' | ':' | ';' | '\'' | '|'
        | '!' | '(' | ')' | '[' | ']' | '-' => 0.33,
        'm' | 'w' | 'M' | 'W' | '@' | '%' => 0.9,
        c if c.is_uppercase() => 0.67,
        c if c > '\u{2e80}' => 1.0,
        _ => 0.56,
    };
    text.chars().map(one).sum::<f64>() * font(face).0 * if bold { 1.07 } else { 1.0 }
}

/// How high a line is, in sizes of the letters.
pub(super) fn line(text: &str, face: &str) -> f64 {
    let high = font(face).1;
    if text.chars().any(is_deva) {
        high.max(DEVA)
    } else {
        high
    }
}

/// How many lines `text` takes in `width` pixels at `size` points.
pub(super) fn lines(text: &str, width: f64, size: f64, face: &str, bold: bool) -> usize {
    let room = (width / (size * PX)).max(0.5);
    let text = text.replace("**", "").replace("__", "");
    let mut n = 0;
    for line in text.split(['\n', '\u{b}']) {
        n += 1;
        let mut at = 0.0;
        for word in line.trim_matches('\t').split(' ') {
            let w = wide(word, face, bold);
            if at > 0.0 && at + 0.33 + w > room {
                (at, n) = (0.0, n + 1);
            }
            at += w + if at > 0.0 { 0.33 } else { 0.0 };
            while at > room {
                (at, n) = (at - room, n + 1);
            }
        }
    }
    n
}

/// How a text is set.
#[derive(Clone, Copy, Debug)]
pub(super) struct Set<'a> {
    pub face: &'a str,
    pub bold: bool,
    /// Lines apart, 1 is single.
    pub line: f64,
    /// Points before every paragraph.
    pub gap: f64,
}

/// Its height in pixels.
pub(super) fn tall(text: &str, width: f64, size: f64, set: Set) -> f64 {
    if text.is_empty() {
        return 0.0;
    }
    let high = line(text, set.face) * size * set.line;
    let n = lines(text, width, size, set.face, set.bold) as f64;
    (n * high + set.gap * text.matches('\n').count() as f64) * PX
}

#[cfg(test)]
mod tests {
    use super::*;

    const SET: Set = Set {
        face: "Segoe UI",
        bold: false,
        line: 1.0,
        gap: 0.0,
    };

    #[test]
    fn lines_break_between_words() {
        assert_eq!(lines("", 100.0, 20.0, "Segoe UI", false), 1);
        assert_eq!(lines("one two", 1000.0, 20.0, "Segoe UI", false), 1);
        assert_eq!(lines("one two", 70.0, 20.0, "Segoe UI", false), 2);
        assert_eq!(lines("one\ntwo", 1000.0, 20.0, "Segoe UI", false), 2);
        // A word wider than the box goes on in the next line.
        assert!(lines("incomprehensible", 60.0, 20.0, "Segoe UI", false) >= 3);
        assert!(lines("a b", 0.0, 20.0, "Segoe UI", false) < 20);
    }

    #[test]
    fn height_goes_with_size_and_lines() {
        // PowerPoint: 20 pt of Segoe UI are 26.6 pt high, 35.5 pixels.
        assert!((tall("one", 500.0, 20.0, SET) - 35.5).abs() < 0.5);
        assert!((tall("one\ntwo", 500.0, 20.0, SET) - 70.9).abs() < 0.5);
        assert_eq!(tall("", 500.0, 20.0, SET), 0.0);
    }

    #[test]
    fn signs_on_a_letter_take_no_room() {
        assert_eq!(
            wide("कु", "Nirmala UI", false),
            wide("क", "Nirmala UI", false)
        );
    }
}
