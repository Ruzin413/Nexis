//! The small buttons for numbers, and the list Clear.

use ed_model::sheet::{CellRef, CellValue, NamedStyle, Style};
use gpui::Context;

use crate::book::{Book, BookError};
use crate::nav::Rect;
use crate::table_codes::{Amount, Grouping, MAX_DECIMALS, Negative, step_decimals};
use crate::view::SheetView;

/// What Clear takes away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clear {
    All,
    Looks,
    Contents,
    Notes,
    Links,
}

/// Cells below zero that get a code of their own at most.
const MAX_OWED: usize = 5_000;

impl Book {
    pub(crate) fn clear_parts(
        &mut self,
        sheet: usize,
        ranges: &[Rect],
        what: Clear,
    ) -> Result<(), BookError> {
        self.as_one("Clear", |book| {
            if matches!(what, Clear::Links | Clear::All) {
                book.remove_links(sheet, ranges)?;
            }
            if matches!(what, Clear::Contents | Clear::All) {
                book.clear_all(sheet, ranges)?;
            }
            if matches!(what, Clear::Looks | Clear::All) {
                book.format_ranges(sheet, ranges, "Clear", |s| *s = Style::default())?;
                for r in ranges {
                    book.clear_rules(sheet, *r)?;
                    book.unmerge(sheet, *r)?;
                }
            }
            if matches!(what, Clear::Notes | Clear::All) {
                for r in ranges {
                    book.clear_notes(sheet, *r)?;
                }
            }
            if what == Clear::All {
                for r in ranges {
                    book.set_validation(sheet, *r, None)?;
                }
            }
            Ok(())
        })
    }

    /// One decimal more or less in every cell that shows a number.
    pub(crate) fn step_decimals(
        &mut self,
        sheet: usize,
        ranges: &[Rect],
        active: CellRef,
        more: bool,
    ) -> Result<(), BookError> {
        // Cells without a format follow what the active cell shows.
        let shown = self.shown(sheet, active);
        let shown = shown.general.and(shown.text).unwrap_or_default();
        let now = shown.split_once('.').map_or(0, |(_, after)| {
            after.chars().take_while(char::is_ascii_digit).count()
        });
        let wanted = match more {
            true => (now + 1).min(MAX_DECIMALS),
            false => now.saturating_sub(1),
        };
        let plain = match wanted {
            0 => "0".to_owned(),
            n => format!("0.{}", "0".repeat(n)),
        };
        let label = if more {
            "More decimals"
        } else {
            "Fewer decimals"
        };
        self.format_ranges(sheet, ranges, label, |s| {
            s.number_format = match crate::format::is_general(&s.number_format) {
                true => plain.clone(),
                false => step_decimals(&s.number_format, more),
            };
        })
    }

    /// Writes the amounts of `ranges` as `amount` says.
    pub(crate) fn set_amount(
        &mut self,
        sheet: usize,
        ranges: &[Rect],
        amount: &Amount,
    ) -> Result<(), BookError> {
        let code = amount.code();
        let mut below = Vec::new();
        if amount.grouping == Grouping::Lakhs {
            for r in ranges {
                let cells = self.cells_in(sheet, *r);
                let owed = cells
                    .filter(|(_, c)| matches!(c.value, CellValue::Number(n) if n <= -99_999.0));
                below.extend(owed.map(|(at, _)| Rect::cell(*at)).take(MAX_OWED));
            }
        }
        let other = Amount {
            below_zero: true,
            ..amount.clone()
        };
        let other = other.code();
        self.as_one("Number format", |book| {
            book.format_ranges(sheet, ranges, "Number format", |s| {
                s.number_format.clone_from(&code)
            })?;
            if below.is_empty() {
                return Ok(());
            }
            book.format_ranges(sheet, &below, "Number format", |s| {
                s.number_format.clone_from(&other)
            })
        })
    }
}

impl SheetView {
    pub fn clear(&mut self, what: Clear, cx: &mut Context<Self>) {
        let ranges = self.rects();
        self.formatting(cx, |book, sheet, _| book.clear_parts(sheet, &ranges, what));
    }

    pub fn step_decimals(&mut self, more: bool, cx: &mut Context<Self>) {
        let active = self.sel.active;
        self.formatting_numbers("Decimals", cx, |book, sheet, ranges| {
            book.step_decimals(sheet, ranges, active, more)
        });
    }

    /// Commas between the thousands and two decimals, as the style Comma.
    pub fn comma_style(&mut self, cx: &mut Context<Self>) {
        self.put_cell_style("Comma", cx);
    }

    /// Amounts of money, with the sign at the side of the cell. `lakhs`
    /// groups the digits as in Nepal and India.
    pub fn accounting(&mut self, sign: &str, lakhs: bool, cx: &mut Context<Self>) {
        let amount = Amount {
            decimals: 2,
            grouping: match lakhs {
                true => Grouping::Lakhs,
                false => Grouping::Thousands,
            },
            negative: Negative::Minus,
            sign: sign.to_owned(),
            accounting: true,
            below_zero: false,
            nepali: false,
        };
        self.formatting_numbers("Number format", cx, |book, sheet, ranges| {
            book.set_amount(sheet, ranges, &amount)
        });
    }

    /// Gives the selected cells the look of a named style.
    pub fn put_cell_style(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(style) = self.cell_styles().into_iter().find(|s| &*s.name == name) else {
            return;
        };
        self.formatting_numbers("Cell style", cx, |book, sheet, ranges| {
            book.format_ranges(sheet, ranges, "Cell style", |s| style.put_on(s))
        });
    }

    /// The styles to choose from: those of the file, then those that every
    /// workbook has.
    pub fn cell_styles(&self) -> Vec<NamedStyle> {
        let book = self.book.workbook();
        let mut all = book.cell_styles.clone();
        for s in NamedStyle::built_in(&book.theme) {
            let known = |n: &NamedStyle| n.name == s.name || n.built_in == s.built_in;
            if !all.iter().any(known) {
                all.push(s);
            }
        }
        all
    }

    /// Which way the text of the selected cells runs. The same way again
    /// takes it back.
    pub fn turn_text(&mut self, turn: ed_model::sheet::Turn, cx: &mut Context<Self>) {
        let style = self.book().cell_style(self.sheet, self.sel.active);
        let to = match style.turn == turn {
            true => ed_model::sheet::Turn::Level,
            false => turn,
        };
        self.format_selection("Turn text", |s| s.turn = to, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: CellRef = CellRef { row: 0, col: 0 };

    fn typed(texts: &[&str]) -> (Book, Rect) {
        let mut b = Book::new();
        for (row, text) in texts.iter().enumerate() {
            let at = CellRef {
                row: row as u32,
                col: 0,
            };
            b.enter(0, at, text).unwrap();
        }
        let r = Rect {
            bottom: texts.len() as u32 - 1,
            ..Rect::cell(AT)
        };
        (b, r)
    }

    fn shown(b: &Book, row: u32) -> String {
        b.shown(0, CellRef { row, col: 0 }).text.unwrap()
    }

    #[test]
    fn decimals_follow_the_active_cell() {
        let (mut b, r) = typed(&["1234.56", "2", "50%", "नेपाल"]);
        b.step_decimals(0, &[r], AT, true).unwrap();
        let all: Vec<String> = (0..4).map(|i| shown(&b, i)).collect();
        assert_eq!(all, ["1234.560", "2.000", "50.0%", "नेपाल"]);
        b.step_decimals(0, &[r], AT, false).unwrap();
        b.step_decimals(0, &[r], AT, false).unwrap();
        assert_eq!(shown(&b, 0), "1234.6");
        b.undo();
        b.undo();
        b.undo();
        assert_eq!(shown(&b, 0), "1234.56");
    }

    #[test]
    fn rupees_in_lakhs_also_below_zero() {
        let (mut b, r) = typed(&["12345678", "-12345678", "-5"]);
        let amount = Amount {
            decimals: 2,
            grouping: Grouping::Lakhs,
            negative: Negative::Minus,
            sign: "Rs. ".into(),
            accounting: false,
            below_zero: false,
            nepali: false,
        };
        b.set_amount(0, &[r], &amount).unwrap();
        assert_eq!(shown(&b, 0), "Rs. 1,23,45,678.00");
        assert_eq!(shown(&b, 1), "-Rs. 1,23,45,678.00");
        assert_eq!(shown(&b, 2), "-Rs. 5.00");
        b.undo();
        assert_eq!(shown(&b, 0), "12345678");
    }

    #[test]
    fn clear_takes_what_it_says_in_one_step() {
        let (mut b, r) = typed(&["1", "राम"]);
        b.format_ranges(0, &[r], "Bold", |s| s.bold = true).unwrap();
        b.clear_parts(0, &[r], Clear::Looks).unwrap();
        assert!(!b.cell_style(0, AT).bold);
        assert_eq!(shown(&b, 1), "राम");
        b.undo();
        assert!(b.cell_style(0, AT).bold);
        b.clear_parts(0, &[r], Clear::All).unwrap();
        assert!(!b.cell_style(0, AT).bold && b.is_blank(0, r));
        b.undo();
        assert_eq!(shown(&b, 1), "राम");
        assert!(b.cell_style(0, AT).bold);
    }

    #[test]
    fn a_style_keeps_what_it_does_not_set() {
        let all = NamedStyle::built_in(&Default::default());
        assert_eq!(all.len(), 47);
        let find = |name: &str| all.iter().find(|s| &*s.name == name).unwrap();
        let mut s = Style {
            number_format: "0.0".into(),
            wrap: true,
            ..Style::default()
        };
        find("Good").put_on(&mut s);
        assert_eq!(
            (s.fill_color, s.font_color),
            (Some(0xC6EFCE), Some(0x006100))
        );
        assert_eq!((s.number_format.as_str(), s.wrap), ("0.0", true));
        find("Percent").put_on(&mut s);
        assert_eq!((s.fill_color, &*s.number_format), (Some(0xC6EFCE), "0%"));
        find("Normal").put_on(&mut s);
        assert_eq!((s.cell_style, s.fill_color), (None, None));
    }
}
