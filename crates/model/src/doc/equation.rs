//! Equations in the text: objects that hold their markup, `m:oMath` in a
//! line of text or `m:oMathPara` on a line of its own. Their size and colour
//! are those of the text they stand in.

use std::sync::Arc;

use super::{Inline, OBJECT, Opaque, is_break};

/// [`Opaque::kind`] of an equation.
pub const EQUATION: &str = "equation";

impl Opaque {
    pub fn is_equation(&self) -> bool {
        self.kind == EQUATION && self.raw.starts_with('<')
    }
}

impl Inline {
    /// `shown` is what it says as text, for other programs and for reading
    /// aloud.
    pub fn new_equation(shown: String, raw: &str) -> Inline {
        Inline::Opaque(Opaque {
            kind: EQUATION.to_string(),
            text: shown,
            raw: Arc::from(raw),
        })
    }

    pub fn equation(&self) -> Option<&Opaque> {
        match self {
            Inline::Opaque(o) if o.is_equation() => Some(o),
            _ => None,
        }
    }
}

/// Whether nothing but objects and blanks stands on the same line as the
/// object at `at`.
pub fn stands_alone(text: &str, at: usize) -> bool {
    let Some((before, after)) = text.split_at_checked(at) else {
        return false;
    };
    let is_nothing = |c: &char| *c == OBJECT || *c == ' ';
    let ends = |c: Option<char>| c.is_none_or(is_break);
    ends(before.chars().rev().find(|c| !is_nothing(c)))
        && ends(after.chars().find(|c| !is_nothing(c)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_of_its_own() {
        for (text, at, alone) in [
            ("\u{FFFC}", 0, true),
            (" \u{FFFC} ", 1, true),
            ("so \u{FFFC}", 3, false),
            ("\u{FFFC}.", 0, false),
            ("so\n\u{FFFC}\n.", 3, true),
            ("क\u{FFFC}", 3, false),
        ] {
            assert_eq!(stands_alone(text, at), alone, "{text:?}");
        }
    }
}
