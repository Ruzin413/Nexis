//! What the window does with tables: making one, its corner, its total row
//! and the menu entries.

use ed_model::sheet::{CellRef, Table, Total};
use gpui::{Bounds, Context, Pixels, SharedString, point, px, size};

use crate::book::BookError;
use crate::filter::FilterOf;
use crate::form::{Control, Dialog, Row, checked, text};
use crate::menu::Item;
use crate::nav::{Dir, Rect};
use crate::paint::Layout;
use crate::view::{Button, SheetView, short_message};

/// The table of the active cell, for the ribbon.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct TableState {
    pub id: u32,
    pub name: String,
    pub style: Option<String>,
    pub header: bool,
    pub totals: bool,
    pub first_col: bool,
    pub last_col: bool,
    pub row_stripes: bool,
    pub col_stripes: bool,
    pub filter: bool,
}

impl From<&Table> for TableState {
    fn from(t: &Table) -> Self {
        TableState {
            id: t.id,
            name: t.name.clone(),
            style: t.style.clone(),
            header: t.header,
            totals: t.totals,
            first_col: t.first_col,
            last_col: t.last_col,
            row_stripes: t.row_stripes,
            col_stripes: t.col_stripes,
            filter: t.filter.is_some(),
        }
    }
}

/// Something about the look of a table that is on or off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TablePart {
    Header,
    Totals,
    FirstColumn,
    LastColumn,
    RowStripes,
    ColumnStripes,
    Filter,
}

/// What a total row offers, in the order Excel lists it.
const TOTALS: [(&str, Total); 9] = [
    ("None", Total::None),
    ("Average", Total::Average),
    ("Count", Total::Count),
    ("Count of numbers", Total::CountNumbers),
    ("Largest", Total::Max),
    ("Smallest", Total::Min),
    ("Sum", Total::Sum),
    ("Standard deviation", Total::StdDev),
    ("Variance", Total::Var),
];

impl SheetView {
    fn active_table(&self) -> Option<&Table> {
        self.book.table_of(self.sheet, self.sel.active)
    }

    pub fn table_state(&self) -> Option<TableState> {
        self.active_table().map(TableState::from)
    }

    /// Does something to the table of the active cell.
    fn with_table(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut crate::Book, usize, u32) -> Result<(), BookError>,
    ) {
        let id = self.active_table().map(|t| t.id);
        self.structural(cx, |book, sheet| match id {
            Some(id) => f(book, sheet, id),
            None => Err(BookError::Refused("Select a cell in a table first")),
        });
    }

    /// Asks what the new table is to cover, with a good guess filled in.
    pub fn open_new_table(&mut self, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        if self.active_table().is_some() {
            self.message = Some("This cell is in a table already".into());
            return self.done(cx);
        }
        let (r, header) = self.book.table_guess(self.sheet, self.rect());
        let controls = vec![
            self.new_field(&r.name(), "Such as A1:D20", cx),
            Control::Check(header),
        ];
        self.open_form(NewTable { style: None }, controls, cx);
    }

    /// Gives the table of the selection a style, or makes one of the cells.
    /// Without a question when it is clear which cells and which header.
    pub fn format_as_table(&mut self, style: &str, cx: &mut Context<Self>) {
        if self.active_table().is_some() {
            return self.set_table_style(Some(style), cx);
        }
        if !self.finish_edit(cx) {
            return;
        }
        let (r, header) = self.book.table_guess(self.sheet, self.rect());
        if header {
            if let Err(e) = self.make_table(r, true, Some(style), cx) {
                self.message = Some(e);
            }
            return self.done(cx);
        }
        let controls = vec![
            self.new_field(&r.name(), "Such as A1:D20", cx),
            Control::Check(false),
        ];
        let dialog = NewTable {
            style: Some(style.to_owned()),
        };
        self.open_form(dialog, controls, cx);
    }

    fn make_table(
        &mut self,
        r: Rect,
        header: bool,
        style: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let made = self.book.create_table(self.sheet, r, header, style);
        let made = made.map_err(|e| short_message(&e))?;
        self.message = None;
        self.clip = None;
        if !made.contains(self.sel.active) {
            self.go(made.top_left(), false);
        }
        self.after_book_change(cx);
        Ok(())
    }

    /// Shows the table, or the cells that would be one, in a style without
    /// changing anything. `None` ends that.
    pub fn try_table_style(&mut self, style: Option<&str>, cx: &mut Context<Self>) {
        let trial = style.map(|style| {
            let mut t = self.active_table().cloned().unwrap_or_else(|| {
                let (r, header) = self.book.table_guess(self.sheet, self.rect());
                Table {
                    range: r.into(),
                    header,
                    row_stripes: true,
                    ..Table::default()
                }
            });
            t.style = Some(style.to_owned());
            (self.sheet, t)
        });
        self.book.try_look(trial);
        cx.notify();
    }

    pub fn set_table_style(&mut self, style: Option<&str>, cx: &mut Context<Self>) {
        let style = style.map(str::to_owned);
        self.with_table(cx, |book, sheet, id| {
            book.change_table(sheet, id, "Table style", |t| t.style = style)
        });
    }

    pub fn toggle_table_part(&mut self, part: TablePart, cx: &mut Context<Self>) {
        let Some(now) = self.table_state() else {
            return;
        };
        let look = |f: fn(&mut Table)| {
            move |book: &mut crate::Book, sheet, id| book.change_table(sheet, id, "Table look", f)
        };
        match part {
            TablePart::Totals => {
                self.with_table(cx, |b, s, id| b.show_totals(s, id, !now.totals));
            }
            TablePart::Header => {
                self.with_table(cx, |b, s, id| b.show_header(s, id, !now.header));
            }
            TablePart::Filter => {
                self.with_table(cx, |b, s, id| b.set_table_filter(s, id, !now.filter));
            }
            TablePart::FirstColumn => self.with_table(cx, look(|t| t.first_col = !t.first_col)),
            TablePart::LastColumn => self.with_table(cx, look(|t| t.last_col = !t.last_col)),
            TablePart::RowStripes => self.with_table(cx, look(|t| t.row_stripes = !t.row_stripes)),
            TablePart::ColumnStripes => {
                self.with_table(cx, look(|t| t.col_stripes = !t.col_stripes));
            }
        }
    }

    pub fn toggle_totals(&mut self, cx: &mut Context<Self>) {
        self.toggle_table_part(TablePart::Totals, cx);
    }

    /// Asks for another name for the table.
    pub fn open_table_name(&mut self, cx: &mut Context<Self>) {
        let Some(t) = self.table_state() else { return };
        if self.finish_edit(cx) {
            let controls = vec![self.new_field(&t.name, "Such as Sales", cx)];
            self.open_form(TableName { id: t.id }, controls, cx);
        }
    }

    /// Asks for the cells the table is to cover.
    pub fn open_table_size(&mut self, cx: &mut Context<Self>) {
        let Some((id, r)) = self.active_table().map(|t| (t.id, Rect::from(t.range))) else {
            return;
        };
        if self.finish_edit(cx) {
            let controls = vec![self.new_field(&r.name(), "Such as A1:D20", cx)];
            self.open_form(TableSize { id }, controls, cx);
        }
    }

    pub(crate) fn resize_table(&mut self, id: u32, to: Rect, cx: &mut Context<Self>) {
        let same = |t: &Table| t.id == id && Rect::from(t.range) == to;
        let sheet = self.book.sheet(self.sheet);
        if sheet.is_some_and(|s| s.tables.iter().any(same)) {
            return self.done(cx);
        }
        self.structural(cx, |book, sheet| book.resize_table(sheet, id, to));
    }

    /// Closes an open dialog before a command of the ribbon does something
    /// else with the cells.
    pub fn leave_dialog(&mut self, cx: &mut Context<Self>) {
        if self.form.is_some() {
            self.close_form(cx);
        }
    }

    /// Makes plain cells of the table.
    pub fn table_to_range(&mut self, cx: &mut Context<Self>) {
        self.with_table(cx, |book, sheet, id| book.table_to_range(sheet, id));
    }

    /// Selects the data of the table, and all of it when that is selected.
    pub fn select_table(&mut self, cx: &mut Context<Self>) {
        let Some(t) = self.active_table() else { return };
        let (data, all) = (Rect::from(t.data()), Rect::from(t.range));
        let next = if self.rect() == data { all } else { data };
        let active = self.sel.active;
        self.sel.select_rect(next);
        if next.contains(active) {
            self.sel.active = active;
        }
        self.done(cx);
    }

    /// The menu entries for a cell in a table.
    pub(crate) fn table_items(&self) -> Vec<Item> {
        let Some(t) = self.active_table() else {
            return Vec::new();
        };
        let totals = match t.totals {
            true => "Take the total row away",
            false => "Show a total row",
        };
        vec![
            None,
            Some(("Select the table", |v, cx| v.select_table(cx))),
            Some((totals, |v, cx| v.toggle_totals(cx))),
            Some(("Turn the table into plain cells", |v, cx| {
                v.table_to_range(cx)
            })),
        ]
    }

    // Moving about

    /// Tab in the last column goes on with the next row, and in the last
    /// cell with a new one.
    pub(crate) fn advance_in_table(&mut self, dir: Dir) -> bool {
        let at = self.sel.active;
        let Some(t) = self.active_table() else {
            return false;
        };
        let (r, data, id) = (t.range, t.data(), t.id);
        let to = match dir {
            Dir::Right if at.col == r.right => CellRef {
                row: at.row + 1,
                col: r.left,
            },
            Dir::Left if at.col == r.left && at.row > r.top => CellRef {
                row: at.row - 1,
                col: r.right,
            },
            _ => return false,
        };
        if dir == Dir::Right && at.row == data.bottom {
            if let Err(e) = self.book.add_table_row(self.sheet, id) {
                self.message = Some(short_message(&e));
                return false;
            }
        } else if to.row > r.bottom {
            return false;
        }
        let to = self.book.visible(self.sheet, to, Dir::Down);
        self.go(to, false);
        true
    }

    // The total row

    /// The active cell when it is one of a total row.
    pub(crate) fn total_at_selection(&self) -> Option<(u32, CellRef)> {
        let at = self.sel.active;
        let t = self.active_table()?;
        (t.total_row() == Some(at.row)).then_some((t.id, at))
    }

    pub(crate) fn open_totals(&mut self, cx: &mut Context<Self>) {
        let at = self.sel.active;
        let now = self.active_table().and_then(|t| t.column_at(at.col));
        let now = now.map(|c| c.total.clone()).unwrap_or_default();
        if !self.finish_edit(cx) {
            return;
        }
        let names = TOTALS.iter().map(|(name, _)| (*name).to_owned());
        self.show_list(names.collect(), cx);
        if let Some(l) = &mut self.list {
            l.totals = true;
            l.chosen = TOTALS.iter().position(|(_, t)| *t == now).unwrap_or(0);
        }
    }

    pub(crate) fn choose_total(&mut self, which: usize, cx: &mut Context<Self>) {
        let (Some((_, total)), Some((id, at))) = (TOTALS.get(which), self.total_at_selection())
        else {
            return;
        };
        let result = self.book.set_total(self.sheet, id, at.col, total.clone());
        self.message = result.err().map(|e| short_message(&e));
        self.after_book_change(cx);
    }

    // Painting

    /// The table whose column names stand in place of the letters: that of
    /// the active cell, when its header scrolled out of sight.
    pub(crate) fn table_header_gone(&self, l: &Layout) -> Option<&Table> {
        let t = self.active_table()?;
        let row = t.header_row()?;
        let shows = |row: u32| l.rows.iter().any(|r| r.0 == row);
        let first = l.rows.iter().map(|r| r.0).find(|r| t.range.top < *r)?;
        (!shows(row) && first <= t.range.bottom).then_some(t)
    }

    /// The corners tables are pulled at.
    pub(crate) fn table_corners(&self, l: &Layout, out: &mut Vec<(Button, Bounds<Pixels>)>) {
        let Some(s) = self.book.sheet(self.sheet) else {
            return;
        };
        for t in s.tables.iter().filter(|t| !t.totals) {
            let last = CellRef {
                row: t.range.bottom,
                col: t.range.right,
            };
            let Some(b) = l.cell_bounds(last) else {
                continue;
            };
            let side = px(7.);
            let corner = b.bottom_right() - point(side, side);
            // The fill handle is there already.
            if !out.iter().any(|(_, b)| b.contains(&corner)) {
                out.push((Button::Table(t.id), Bounds::new(corner, size(side, side))));
            }
        }
    }
}

struct NewTable {
    style: Option<String>,
}

/// The cells typed into a box of a dialog.
pub(crate) fn cells_in_box(
    view: &SheetView,
    controls: &[Control],
    i: usize,
    cx: &gpui::App,
) -> Result<Rect, String> {
    let typed = text(controls, i, cx);
    match view.book.cells_named(view.sheet, &typed) {
        Some((sheet, r)) if sheet == view.sheet => Ok(r),
        Some(_) => Err("These cells must be on this sheet".into()),
        None => Err("Enter cells such as A1:D20, or select them on the sheet".into()),
    }
}

impl Dialog for NewTable {
    fn title(&self) -> SharedString {
        "New table".into()
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        vec![
            Row::new("Cells", [0]),
            Row::new("The first row holds the names of the columns", [1]),
        ]
    }

    fn confirm(&self) -> &'static str {
        "Create"
    }

    fn ranges(&self) -> &'static [usize] {
        &[0]
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let mut r = cells_in_box(view, controls, 0, cx)?;
        if r.full_rows() || r.full_cols() {
            r = view.book.table_guess(view.sheet, r).0;
        }
        view.make_table(r, checked(controls, 1), self.style.as_deref(), cx)
    }
}

struct TableSize {
    id: u32,
}

impl Dialog for TableSize {
    fn title(&self) -> SharedString {
        "Size of the table".into()
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        vec![
            Row::new("Cells", [0]),
            Row::new(
                "The header stays in its row, and the cells must overlap.",
                [],
            ),
        ]
    }

    fn ranges(&self) -> &'static [usize] {
        &[0]
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let r = cells_in_box(view, controls, 0, cx)?;
        let done = view.book.resize_table(view.sheet, self.id, r);
        done.map_err(|e| short_message(&e))?;
        view.after_book_change(cx);
        Ok(())
    }
}

struct TableName {
    id: u32,
}

impl Dialog for TableName {
    fn title(&self) -> SharedString {
        "Name of the table".into()
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        vec![
            Row::new("Name", [0]),
            Row::new("Formulas use it, as in =SUM(Sales[Amount]).", []),
        ]
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let name = text(controls, 0, cx);
        let done = view.book.rename_table(view.sheet, self.id, name.trim());
        done.map_err(|e| short_message(&e))?;
        view.after_book_change(cx);
        Ok(())
    }
}

impl SheetView {
    /// Whether the active cell's list has filter buttons on.
    pub fn has_filter(&self) -> bool {
        let of: FilterOf = self.book.filter_for(self.sheet, self.sel.active);
        self.book.filter_of(self.sheet, of).is_some()
    }
}
