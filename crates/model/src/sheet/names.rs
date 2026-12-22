//! Defined names, and the last results of array formulas.

use super::CellValue;

/// A name for a range, a value or a formula.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct DefinedName {
    pub name: String,
    /// The sheet the name belongs to; `None` for the whole workbook.
    pub sheet: Option<usize>,
    /// Without the leading `=`. References name their sheet; without `$`
    /// they are relative to cell A1.
    pub formula: String,
    /// Not listed for the user.
    pub hidden: bool,
}

pub const MAX_NAME: usize = 255;

/// Checks Excel's rules for a name: why it is not allowed, or `None`.
pub fn name_problem(name: &str) -> Option<&'static str> {
    if name.is_empty() {
        return Some("A name cannot be empty.");
    }
    if name.encode_utf16().count() > MAX_NAME {
        return Some("The name is too long.");
    }
    let first = name.starts_with(|c: char| c.is_alphabetic() || matches!(c, '_' | '\\'));
    // Devanagari vowel signs are marks, not letters.
    let inner = |c: char| c.is_alphanumeric() || matches!(c, '_' | '\\' | '.' | '?') || is_mark(c);
    if !first || !name.chars().all(inner) {
        return Some(
            "A name starts with a letter or an underscore and has only letters, digits, \
             underscores and full stops.",
        );
    }
    if is_reference(name) {
        return Some("This name is the address of a cell.");
    }
    None
}

fn is_mark(c: char) -> bool {
    matches!(c, '\u{0300}'..='\u{036F}' | '\u{0900}'..='\u{0903}' | '\u{093A}'..='\u{094F}' | '\u{0951}'..='\u{0957}' | '\u{0962}' | '\u{0963}' | '\u{200C}' | '\u{200D}')
}

/// Whether `name` reads as `AB12`, `R1C1`, `R` or `C`.
fn is_reference(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let letters = upper.bytes().take_while(u8::is_ascii_uppercase).count();
    let (col, row) = upper.split_at(letters);
    let col = col.bytes().fold(0u32, |n, b| {
        n.saturating_mul(26).saturating_add(u32::from(b - b'A') + 1)
    });
    let row_fits = digits(row)
        && row
            .parse::<u32>()
            .is_ok_and(|r| (1..=crate::sheet_ops::MAX_ROWS).contains(&r));
    if (1..=crate::sheet_ops::MAX_COLS).contains(&col) && row_fits {
        return true;
    }
    let optional = |s: &str| s.is_empty() || digits(s);
    if let Some(rest) = upper.strip_prefix('R') {
        return match rest.split_once('C') {
            Some((r, c)) => optional(r) && optional(c),
            None => optional(rest),
        };
    }
    upper.strip_prefix('C').is_some_and(optional)
}

/// All values an array formula gave when it was last calculated.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Spill {
    pub rows: u32,
    pub cols: u32,
    /// Row by row; the first is the value of the formula's own cell. Empty
    /// while the formula fills no other cells.
    pub values: Vec<CellValue>,
}

impl Spill {
    /// The value `row` rows below and `col` columns right of the formula.
    pub fn get(&self, row: u32, col: u32) -> Option<&CellValue> {
        let i = u64::from(row) * u64::from(self.cols) + u64::from(col);
        (row < self.rows && col < self.cols).then(|| self.values.get(i as usize))?
    }

    /// Whether other cells show values of this array.
    pub fn is_wide(&self) -> bool {
        !self.values.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_are_references_or_broken_are_refused() {
        for good in [
            "Rate",
            "_x",
            "tax.2024",
            "ABCD1",
            "XFE1",
            "कर_दर",
            "किराया",
            "R1C1x",
            "Cost",
            "A0",
        ] {
            assert_eq!(name_problem(good), None, "{good}");
        }
        for bad in [
            "",
            "1st",
            "my name",
            "A1",
            "xfd1048576",
            "R1C1",
            "r",
            "C",
            "R5",
            "a-b",
            ".x",
        ] {
            assert!(name_problem(bad).is_some(), "{bad}");
        }
    }

    #[test]
    fn spill_values_are_found_by_place() {
        let n = |v: f64| CellValue::Number(v);
        let s = Spill {
            rows: 2,
            cols: 2,
            values: vec![n(1.0), n(2.0), n(3.0), n(4.0)],
        };
        assert_eq!(s.get(1, 0), Some(&n(3.0)));
        assert_eq!((s.get(0, 2), s.get(2, 0)), (None, None));
    }
}
