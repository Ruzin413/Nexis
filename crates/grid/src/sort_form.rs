//! The dialog that sorts by several columns.

use gpui::{Context, SharedString};

use crate::form::{Control, Dialog, Row, checked, choice, chosen};
use crate::nav::Rect;
use crate::sort::SortKey;
use crate::view::{SheetView, short_message};

/// As many as Excel takes.
const MAX_LEVELS: usize = 64;
const ADD: usize = usize::MAX;
const ORDERS: [&str; 2] = ["A to Z, smallest first", "Z to A, largest first"];

struct Sort {
    table: Rect,
}

impl Sort {
    fn levels(controls: &[Control]) -> usize {
        (controls.len() - 1) / 2
    }

    /// The table's columns by their header, or by their letter.
    fn columns(&self, view: &SheetView, header: bool) -> Vec<SharedString> {
        (self.table.left..=self.table.right)
            .take(1000)
            .map(|col| {
                let letter = ed_formula::column_name(col);
                let at = ed_model::sheet::CellRef {
                    row: self.table.top,
                    col,
                };
                let name = crate::clip::cell_text(&view.book, view.sheet, at);
                match header && !name.trim().is_empty() {
                    true => name.into(),
                    false => format!("Column {letter}").into(),
                }
            })
            .collect()
    }

    fn level(&self, view: &SheetView, header: bool, column: usize, down: bool) -> [Control; 2] {
        let options = self.columns(view, header);
        let column = Control::Choice {
            chosen: column.min(options.len().saturating_sub(1)),
            options,
        };
        [column, choice(&ORDERS, usize::from(down))]
    }
}

impl Dialog for Sort {
    fn title(&self) -> SharedString {
        format!("Sort {}", self.table.name()).into()
    }

    fn confirm(&self) -> &'static str {
        "Sort"
    }

    fn rows(&self, controls: &[Control]) -> Vec<Row> {
        let levels = Self::levels(controls);
        let mut rows: Vec<Row> = (0..levels)
            .map(|i| Row {
                label: if i == 0 { "Sort by" } else { "Then by" }.into(),
                controls: vec![1 + 2 * i, 2 + 2 * i],
                remove: (levels > 1).then_some(i),
                buttons: Vec::new(),
            })
            .collect();
        rows.push(Row::new("The first row is a header", [0]));
        rows
    }

    fn extras(&self) -> Vec<(&'static str, usize)> {
        vec![("Add column", ADD)]
    }

    fn changed(&mut self, view: &SheetView, controls: &mut Vec<Control>, which: usize) {
        if which != 0 {
            return;
        }
        let names = self.columns(view, checked(controls, 0));
        for c in controls.iter_mut().skip(1).step_by(2) {
            if let Control::Choice { options, .. } = c {
                *options = names.clone();
            }
        }
    }

    fn press(
        &mut self,
        view: &mut SheetView,
        controls: &mut Vec<Control>,
        which: usize,
        _: &mut Context<SheetView>,
    ) -> bool {
        let levels = Self::levels(controls);
        if which < levels {
            controls.drain(1 + 2 * which..3 + 2 * which);
        } else if which == ADD && levels < MAX_LEVELS {
            let used: Vec<usize> = (0..levels).map(|i| chosen(controls, 1 + 2 * i)).collect();
            let free = (0..self.table.cols() as usize).find(|c| !used.contains(c));
            let header = checked(controls, 0);
            controls.extend(self.level(view, header, free.unwrap_or(0), false));
        }
        false
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let mut keys: Vec<SortKey> = Vec::new();
        for i in 0..Self::levels(controls) {
            let col = self.table.left + chosen(controls, 1 + 2 * i) as u32;
            // A column again changes nothing.
            if keys.iter().all(|k| k.col != col) {
                let descending = chosen(controls, 2 + 2 * i) == 1;
                keys.push(SortKey { col, descending });
            }
        }
        let header = checked(controls, 0);
        view.book
            .sort(view.sheet, self.table, &keys, header)
            .map_err(|e| short_message(&e))?;
        view.sel.select_rect(self.table);
        view.after_book_change(cx);
        Ok(())
    }
}

impl SheetView {
    /// Opens the dialog that sorts the table around the selection.
    pub fn open_sort(&mut self, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let (table, header) = self.book.table_at(self.sheet, self.rect());
        if self.book.is_blank(self.sheet, table) {
            self.message = Some("There is nothing to sort here. Select a cell in a table".into());
            return self.done(cx);
        }
        let dialog = Sort { table };
        let at = self.sel.active.col.clamp(table.left, table.right) - table.left;
        let level = dialog.level(self, header, at as usize, false);
        let controls = std::iter::once(Control::Check(header))
            .chain(level)
            .collect();
        self.open_form(dialog, controls, cx);
    }
}
