//! The Review tab of a spreadsheet: other words, and how much there is in
//! the workbook.

use std::collections::HashMap;
use std::rc::Rc;

use ed_grid::nav::cell_name;
use ed_grid::{Counts, ReviewAsk, SheetView};
use ed_ui::dialog::{Dialog, Input, Row};
use gpui::{App, Entity, EntityId, Focusable, Global, WeakEntity, Window};

use super::{access, spelling, talks};
use crate::view::spell_synonyms::{self, ThesaurusPane, WordPlace};

pub(super) fn open(sheet: &Entity<SheetView>, what: ReviewAsk, window: &mut Window, cx: &mut App) {
    match what {
        ReviewAsk::Spelling => spelling::open(sheet, window, cx),
        ReviewAsk::Thesaurus => open_thesaurus(sheet, window, cx),
        ReviewAsk::Statistics => open_statistics(sheet, window, cx),
        ReviewAsk::Accessibility => access::toggle(sheet, window, cx),
        ReviewAsk::Comments => talks::toggle(sheet, window, cx),
    }
}

/// The thesaurus of each spreadsheet.
#[derive(Default)]
struct Open(HashMap<EntityId, WeakEntity<ThesaurusPane>>);

impl Global for Open {}

impl WordPlace for Entity<SheetView> {
    fn can_edit(&self, _: &App) -> bool {
        true
    }

    fn put(&self, with: &str, known: &[String], window: &mut Window, cx: &mut App) {
        self.update(cx, |v, cx| v.put_word(with, known, cx));
        window.focus(&self.focus_handle(cx), cx);
    }
}

/// Shift+F7: looks up the word at the caret or in the active cell.
fn open_thesaurus(sheet: &Entity<SheetView>, window: &mut Window, cx: &mut App) {
    let word = sheet.read(cx).word_here().unwrap_or_default();
    let id = sheet.entity_id();
    let old = cx.default_global::<Open>().0.remove(&id);
    let old = old.unwrap_or_else(WeakEntity::new_invalid);
    let new = spell_synonyms::open(&old, word, Rc::new(sheet.clone()), window, cx);
    cx.default_global::<Open>().0.insert(id, new);
}

/// 12345 as "12,345".
pub(super) fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(d);
    }
    out
}

/// What there is, with its number. Kinds that few files have are left out
/// when there are none.
fn lines(n: &Counts) -> Vec<(&'static str, usize)> {
    let mut lines = vec![
        ("Cells with data", n.cells),
        ("Formulas", n.formulas),
        ("Tables", n.tables),
    ];
    let more = [
        ("Pivot tables", n.pivots),
        ("Charts", n.charts),
        ("Pictures", n.pictures),
        ("Shapes", n.shapes),
        ("Comments", n.comments),
        ("Notes", n.notes),
    ];
    lines.extend(more.into_iter().filter(|m| m.1 > 0));
    lines
}

fn open_statistics(sheet: &Entity<SheetView>, window: &mut Window, cx: &mut App) {
    let view = sheet.read(cx);
    let (book, here) = (view.book(), view.sheet_index());
    let one = book.counts(here);
    let name = book.sheet(here).map_or("", |s| &s.name);
    let line = |(name, n): (&'static str, usize)| Row::new(name, Input::note(grouped(n)));
    let mut rows = vec![
        Row::heading(format!("This sheet: {name}")),
        Row::new("End of sheet", Input::note(cell_name(one.last))),
    ];
    rows.extend(lines(&one).into_iter().map(line));
    rows.push(Row::heading("Workbook"));
    rows.push(line(("Sheets", book.sheet_count())));
    rows.extend(lines(&book.counts_of_all()).into_iter().map(line));
    Dialog::new("Workbook Statistics")
        .width(340.)
        .rows(rows)
        .only_close()
        .open(window, cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statistics_leave_out_what_there_is_none_of() {
        let n = Counts {
            cells: 12_345,
            notes: 2,
            ..Counts::default()
        };
        let names: Vec<_> = lines(&n).into_iter().map(|l| l.0).collect();
        assert_eq!(names, ["Cells with data", "Formulas", "Tables", "Notes"]);
        assert_eq!(grouped(12_345), "12,345");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1_000_000), "1,000,000");
    }
}
