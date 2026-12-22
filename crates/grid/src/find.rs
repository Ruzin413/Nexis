//! Find and replace.

use std::ops::Range;

use ed_model::sheet::{Cell, CellRef, CellValue};
use ed_model::sheet_ops::MAX_COLS;

use crate::book::{Book, BookError, put_entry};
use crate::clip::cell_text;
use crate::entry::{Entry, edit_text, parse_entry};
use crate::format::is_general;
use crate::nav::{Rect, has_content};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    pub text: String,
    pub match_case: bool,
    /// The whole cell must match, not a part of it.
    pub whole_cell: bool,
}

/// What a replacement did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Replaced {
    pub cells: usize,
    /// Cells left alone because the result would be a broken formula.
    pub refused: usize,
}

/// A query ready to be asked of many cells.
#[derive(Clone)]
pub(crate) struct Finder {
    /// The text looked for, in lower case unless case matters.
    text: String,
    chars: Vec<char>,
    /// It can be part of a number shown as General.
    numeric: bool,
    match_case: bool,
    whole_cell: bool,
}

impl Finder {
    pub fn new(q: &Query) -> Option<Finder> {
        let chars: Vec<char> = match q.match_case {
            true => q.text.chars().collect(),
            false => q.text.chars().flat_map(char::to_lowercase).collect(),
        };
        (!chars.is_empty()).then_some(Finder {
            text: match q.match_case {
                true => q.text.clone(),
                false => q.text.to_lowercase(),
            },
            numeric: q.text.chars().all(|c| "0123456789.-+eE".contains(c)),
            chars,
            match_case: q.match_case,
            whole_cell: q.whole_cell,
        })
    }

    /// Whether `text` has a match, without working out where.
    fn found_in(&self, text: &str) -> bool {
        let lower;
        let text = match self.match_case {
            true => text,
            false => {
                lower = text.to_lowercase();
                &lower
            }
        };
        match self.whole_cell {
            true => text == self.text,
            false => text.contains(&self.text),
        }
    }

    /// Where a match that starts at the beginning of `text` ends.
    fn prefix(&self, text: &str) -> Option<usize> {
        let mut wanted = self.chars.iter();
        let mut end = 0;
        for c in text.chars() {
            if wanted.as_slice().is_empty() {
                break;
            }
            end += c.len_utf8();
            if self.match_case {
                if wanted.next() != Some(&c) {
                    return None;
                }
            } else if !c.to_lowercase().all(|c| wanted.next() == Some(&c)) {
                return None;
            }
        }
        wanted.as_slice().is_empty().then_some(end)
    }

    fn find(&self, text: &str, from: usize) -> Option<Range<usize>> {
        if self.whole_cell {
            let end = self.prefix(text).filter(|_| from == 0)?;
            return (end == text.len()).then_some(0..end);
        }
        let rest = text.get(from..)?;
        rest.char_indices().find_map(|(i, _)| {
            let start = from + i;
            Some(start..start + self.prefix(&text[start..])?)
        })
    }

    fn replace(&self, text: &str, with: &str) -> Option<String> {
        let mut out = String::new();
        let mut at = 0;
        while let Some(m) = self.find(text, at) {
            out.push_str(&text[at..m.start]);
            out.push_str(with);
            at = m.end;
        }
        (at > 0).then(|| out + &text[at..])
    }
}

impl Book {
    /// What Find looks at: the text itself, or a formula or value as the
    /// formula bar shows it.
    pub(crate) fn matches(&self, sheet: usize, at: CellRef, f: &Finder) -> bool {
        match self.cell(sheet, at) {
            Some(c) if has_content(c) => self.matches_cell(sheet, at, c, f),
            _ => self.has_value(sheet, at) && f.found_in(&cell_text(self, sheet, at)),
        }
    }

    fn matches_cell(&self, sheet: usize, at: CellRef, c: &Cell, f: &Finder) -> bool {
        match (&c.formula, &c.value) {
            (None, CellValue::Empty) => false,
            (None, CellValue::Text(t)) => f.found_in(t),
            (None, CellValue::Number(_))
                if !f.numeric && is_general(&self.cell_style(sheet, at).number_format) =>
            {
                false
            }
            _ => {
                // The shown text too: dates and amounts are searched for as
                // they are read.
                f.found_in(&self.edit_text(sheet, at)) || f.found_in(&cell_text(self, sheet, at))
            }
        }
    }

    /// The next match after `from`, or before it, row by row and around the
    /// end of the sheet. Hidden rows are left out.
    pub fn find(&self, sheet: usize, q: &Query, from: CellRef, back: bool) -> Option<CellRef> {
        let f = Finder::new(q)?;
        let s = self.sheet(sheet)?;
        let hit = |(at, c): (&CellRef, &Cell)| {
            let shows = !s.hidden_rows.contains(at.row) && !s.hidden_cols.contains(at.col);
            (shows && self.matches_cell(sheet, *at, c, &f)).then_some(*at)
        };
        // Cells that arrays fill, in the order the search reaches them.
        let filled = self.filled_in(sheet, Rect::whole_sheet()).into_iter();
        let filled = filled.filter(|at| {
            let shows = !s.hidden_rows.contains(at.row) && !s.hidden_cols.contains(at.col);
            shows && self.matches(sheet, *at, &f)
        });
        let own = if back {
            let mut before = s
                .cells
                .range(..from)
                .rev()
                .chain(s.cells.range(from..).rev());
            before.find_map(hit)
        } else {
            let after = CellRef {
                row: from.row,
                col: from.col + 1,
            };
            let mut after = s.cells.range(after..).chain(s.cells.range(..after));
            after.find_map(hit)
        };
        let all = own.into_iter().chain(filled);
        match back {
            true => all.min_by_key(|at| (*at >= from, std::cmp::Reverse(*at))),
            false => all.min_by_key(|at| (*at <= from, *at)),
        }
    }

    /// How many cells match, in `area` or in the whole sheet.
    pub fn count_matches(&self, sheet: usize, q: &Query, area: Option<Rect>) -> usize {
        self.all_matches(sheet, q, area).len()
    }

    /// The matches in rows and columns that show, in order.
    pub(crate) fn matches_shown(
        &self,
        sheet: usize,
        q: &Query,
        area: Option<Rect>,
    ) -> Vec<CellRef> {
        let mut found = self.all_matches(sheet, q, area);
        if let Some(s) = self.sheet(sheet) {
            found.retain(|p| !s.hidden_rows.contains(p.row) && !s.hidden_cols.contains(p.col));
        }
        found
    }

    fn all_matches(&self, sheet: usize, q: &Query, area: Option<Rect>) -> Vec<CellRef> {
        let Some(f) = Finder::new(q) else {
            return Vec::new();
        };
        let area = area.unwrap_or(Rect::whole_sheet());
        debug_assert!(area.right < MAX_COLS);
        let own = self.cells_in(sheet, area);
        let own = own.filter(|(at, c)| self.matches_cell(sheet, **at, c, &f));
        let mut found: Vec<CellRef> = own.map(|(at, _)| *at).collect();
        let filled = self.filled_in(sheet, area);
        if !filled.is_empty() {
            found.extend(filled.iter().filter(|at| self.matches(sheet, **at, &f)));
            found.sort();
        }
        found
    }

    /// Replaces every match in `area` or in the whole sheet, as one undo
    /// step. Formulas are changed in their text, other cells as if the new
    /// text were typed.
    pub fn replace_all(
        &mut self,
        sheet: usize,
        q: &Query,
        with: &str,
        area: Option<Rect>,
    ) -> Result<Replaced, BookError> {
        let Some(f) = Finder::new(q) else {
            return Ok(Replaced::default());
        };
        let date1904 = self.workbook().date1904;
        let mut done = Replaced::default();
        let mut entries: Vec<(CellRef, Entry)> = Vec::new();
        for (at, c) in self.cells_in(sheet, area.unwrap_or(Rect::whole_sheet())) {
            let plain = matches!((&c.formula, &c.value), (None, CellValue::Text(_)));
            let text = match (&c.formula, &c.value) {
                (None, CellValue::Empty) => continue,
                (None, CellValue::Text(t)) => std::borrow::Cow::Borrowed(t.as_str()),
                _ => {
                    let code = &self.cell_style(sheet, *at).number_format;
                    edit_text(Some(c), code, date1904).into()
                }
            };
            if !f.found_in(&text) {
                continue;
            }
            let Some(new) = f.replace(&text, with) else {
                continue;
            };
            // A text that is not a number stays a text, even with a `=`.
            let entry = match parse_entry(&new, date1904) {
                Ok(Entry::Formula(_)) if plain => Ok(Entry::Value {
                    value: CellValue::Text(new),
                    format: None,
                }),
                other => other,
            };
            match entry {
                Ok(e) => entries.push((*at, e)),
                Err(_) => done.refused += 1,
            }
        }
        done.cells = entries.len();
        self.transact("Replace", |tx| {
            for (at, entry) in entries {
                put_entry(tx, sheet, at, entry)?;
            }
            Ok(())
        })?;
        Ok(done)
    }
}
