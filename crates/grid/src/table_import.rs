//! From Text/CSV: a file of separated texts becomes cells, after a look at
//! what they will be.

use std::sync::Arc;

use ed_model::sheet::{CellRef, CellValue};
use gpui::{AnyElement, Context, IntoElement, SharedString, div, prelude::*, px, rgb};
use unicode_segmentation::UnicodeSegmentation;

use crate::book::{Book, BookError};
use crate::entry::Entry;
use crate::form::{Control, Dialog, Row, checked, choice, chosen, text};
use crate::format;
use crate::nav::Rect;
use crate::table_csv::{
    Coding, DateOrder, Kind, LOOKED_AT, SEPARATORS, Style, entry, guess_separator,
    has_decimal_comma, has_headings, kinds, records, room_below,
};
use crate::view::{SheetView, short_message, theme};

/// The largest file that is read, so that it fits in the memory.
pub const MAX_FILE: u64 = 256 << 20;
/// Rows and columns the preview shows.
const ROWS: usize = 8;
const COLUMNS: usize = 7;
/// Letters after which a column does not get wider.
const WIDEST: usize = 50;

/// How a text is read and where it goes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Reading {
    pub separator: String,
    pub style: Style,
    /// What the user said about a column, by its place.
    pub kinds: Vec<Option<Kind>>,
    pub headings: bool,
    pub table: bool,
}

impl Reading {
    /// What fits the text best.
    pub fn guess(text: &str) -> Reading {
        let separator = SEPARATORS[guess_separator(text)].1;
        let rows = || records(text, separator).take(LOOKED_AT);
        let style = Style {
            decimal_comma: separator != "," && has_decimal_comma(rows()),
            month_first: false,
        };
        let headings = has_headings(rows(), style);
        Reading {
            separator: separator.to_owned(),
            style,
            kinds: Vec::new(),
            headings,
            table: headings,
        }
    }

    /// The kinds of the columns, as said or as the texts are.
    fn kinds(&self, text: &str, most: usize, date1904: bool) -> Vec<Kind> {
        let rows = records(text, &self.separator).skip(usize::from(self.headings));
        let mut found = kinds(rows.take(most), self.style, date1904);
        for (kind, said) in found.iter_mut().zip(&self.kinds) {
            *kind = said.unwrap_or(*kind);
        }
        found
    }
}

impl Book {
    /// Puts the records of `text` into the cells from `to` on, as one undo
    /// step. Returns the cells filled.
    pub(crate) fn import_text(
        &mut self,
        sheet: usize,
        to: CellRef,
        text: &str,
        reading: &Reading,
    ) -> Result<Rect, BookError> {
        const TOO_MUCH: BookError =
            BookError::Refused("The file has more rows or columns than fit on the sheet");
        let date1904 = self.workbook().date1904;
        let kinds = reading.kinds(text, usize::MAX, date1904);
        let shown = kinds.iter().filter(|k| **k != Kind::LeftOut).count() as u32;
        if shown == 0 {
            return Err(BookError::Refused("The file has nothing to read"));
        }
        if to.col + shown > ed_formula::MAX_COLS {
            return Err(TOO_MUCH);
        }
        let mut area = Rect::cell(to);
        let mut entries = Vec::new();
        let mut widths = vec![0; shown as usize];
        for (n, row) in records(text, &reading.separator).enumerate() {
            if n >= room_below(to.row) {
                return Err(TOO_MUCH);
            }
            let heading = reading.headings && n == 0;
            let kept = row.iter().zip(&kinds).filter(|(_, k)| **k != Kind::LeftOut);
            for (i, (text, kind)) in kept.enumerate() {
                let kind = if heading { Kind::Text } else { *kind };
                let entry = entry(text, kind, reading.style, date1904);
                if entry == Entry::Clear {
                    continue;
                }
                widths[i] =
                    widths[i].max(letters(text) + usize::from(heading && reading.table) * 3);
                let at = CellRef {
                    row: to.row + n as u32,
                    col: to.col + i as u32,
                };
                entries.push((at, entry));
            }
            area.bottom = to.row + n as u32;
        }
        area.right = to.col + shown - 1;
        self.as_one("Import text", |book| {
            book.enter_all(sheet, "Import text", entries)?;
            for (i, letters) in widths.iter().enumerate() {
                let col = to.col + i as u32;
                let has = book
                    .sheet(sheet)
                    .and_then(|s| s.col_widths.get(&col).copied());
                let needs = *letters as f64 + 1.71;
                if needs > has.unwrap_or(crate::book::DEFAULT_COL_WIDTH) {
                    book.set_col_width(sheet, col, Some(needs))?;
                }
            }
            if reading.table && area.bottom > area.top {
                return book.create_table(sheet, area, reading.headings, None);
            }
            Ok(area)
        })
    }
}

/// How wide a text is, up to [`WIDEST`].
fn letters(text: &str) -> usize {
    let line = text.lines().next().unwrap_or("");
    match line.is_ascii() {
        true => line.len().min(WIDEST),
        false => line.graphemes(true).take(WIDEST).count(),
    }
}

const SEPARATOR: usize = 0;
const OWN: usize = 1;
const CODING: usize = 2;
const DATES: usize = 3;
const DECIMALS: usize = 4;
const HEADINGS: usize = 5;
const COLUMN: usize = 6;
const KIND: usize = 7;
const TABLE: usize = 8;
const PLACE: usize = 9;
const TO: usize = 10;

const OTHER: usize = SEPARATORS.len();

const KINDS: [(&str, Option<Kind>); 7] = [
    ("As its texts are", None),
    ("Numbers", Some(Kind::Numbers)),
    ("Text", Some(Kind::Text)),
    ("Dates, day first", Some(Kind::Dates(DateOrder::DayFirst))),
    (
        "Dates, month first",
        Some(Kind::Dates(DateOrder::MonthFirst)),
    ),
    ("Dates, year first", Some(Kind::Dates(DateOrder::YearFirst))),
    ("Leave out", Some(Kind::LeftOut)),
];

struct Import {
    name: String,
    bytes: Arc<[u8]>,
    coding: Coding,
    text: String,
    reading: Reading,
    /// The first rows as they will be, and what the columns are.
    shown: Vec<Vec<(SharedString, format::Align)>>,
    found: Vec<Kind>,
    /// Columns there are, and how many were left out of the preview.
    more: usize,
}

impl Import {
    fn separator(controls: &[Control], cx: &gpui::App) -> String {
        match SEPARATORS.get(chosen(controls, SEPARATOR)) {
            Some((_, s)) => (*s).to_owned(),
            None => text(controls, OWN, cx),
        }
    }

    fn column_names(&self) -> Vec<SharedString> {
        let first = records(&self.text, &self.reading.separator).next();
        let first = first.unwrap_or_default();
        let name = |i: usize| {
            let named = first
                .get(i)
                .filter(|t| self.reading.headings && !t.trim().is_empty());
            match named {
                Some(t) => t.trim().graphemes(true).take(40).collect::<String>().into(),
                None => format!("Column {}", i + 1).into(),
            }
        };
        (0..self.found.len().max(1)).map(name).collect()
    }

    /// Reads the first rows anew.
    fn look(&mut self, date1904: bool) {
        self.found = self.reading.kinds(&self.text, LOOKED_AT, date1904);
        let left_out = |i: usize| self.found.get(i) == Some(&Kind::LeftOut);
        self.more = (0..self.found.len()).filter(|i| !left_out(*i)).count();
        self.more = self.more.saturating_sub(COLUMNS);
        let rows = records(&self.text, &self.reading.separator)
            .take(ROWS)
            .enumerate();
        let cell = |heading: bool, i: usize, text: &str| {
            let kind = match heading {
                true => Kind::Text,
                false => self.found.get(i).copied().unwrap_or(Kind::Numbers),
            };
            let (value, code) = match entry(text, kind, self.reading.style, date1904) {
                Entry::Value { value, format } => (value, format.unwrap_or("General")),
                _ => (CellValue::Empty, "General"),
            };
            let shown = format::show(&value, code, date1904);
            let line = shown.text.unwrap_or_default().replace(['\n', '\r'], " ");
            let line: String = line.graphemes(true).take(40).collect();
            (SharedString::from(line), shown.align)
        };
        self.shown = rows
            .map(|(n, row)| {
                let heading = self.reading.headings && n == 0;
                let cells = row.iter().enumerate().filter(|(i, _)| !left_out(*i));
                cells
                    .take(COLUMNS)
                    .map(|(i, t)| cell(heading, i, t))
                    .collect()
            })
            .collect();
    }

    /// Puts the controls to what was guessed for the text.
    fn show_guess(&self, controls: &mut [Control]) {
        let mut set = |i: usize, to: usize| match controls.get_mut(i) {
            Some(Control::Choice { chosen, .. }) => *chosen = to,
            Some(Control::Check(on)) => *on = to != 0,
            _ => {}
        };
        let r = &self.reading;
        let separator = SEPARATORS.iter().position(|s| s.1 == r.separator);
        set(SEPARATOR, separator.unwrap_or(OTHER));
        set(DECIMALS, usize::from(r.style.decimal_comma));
        set(HEADINGS, usize::from(r.headings));
        set(TABLE, usize::from(r.table));
    }
}

impl Dialog for Import {
    fn title(&self) -> SharedString {
        format!("Import {}", self.name).into()
    }

    fn confirm(&self) -> &'static str {
        "Import"
    }

    fn width(&self) -> f32 {
        680.
    }

    fn rows(&self, controls: &[Control]) -> Vec<Row> {
        let mut rows = vec![Row::new("Columns end at", [SEPARATOR])];
        if chosen(controls, SEPARATOR) == OTHER {
            rows.push(Row::new("This text", [OWN]));
        }
        rows.push(Row::new("Encoding", [CODING]));
        let dates = |k: &Kind| matches!(k, Kind::Dates(o) if *o != DateOrder::YearFirst);
        if self.found.iter().any(dates) {
            rows.push(Row::new("3/4/2024 is", [DATES]));
        }
        if self.reading.separator != "," {
            rows.push(Row::new("Decimals", [DECIMALS]));
        }
        rows.push(Row::new("One column", [COLUMN, KIND]));
        rows.push(Row::new("The first row names the columns", [HEADINGS]));
        rows.push(Row::new("Make it a table, to sort and filter", [TABLE]));
        rows.push(match chosen(controls, PLACE) {
            0 => Row::new("Put it on", [PLACE]),
            _ => Row::new("Put it on", [PLACE, TO]),
        });
        rows
    }

    fn below(&self) -> Option<AnyElement> {
        let headings = self.reading.headings;
        let wide = self.shown.iter().map(Vec::len).max().unwrap_or(0);
        let line = |(n, row): (usize, &Vec<(SharedString, format::Align)>)| {
            let empty = (SharedString::default(), format::Align::Left);
            let cells = (0..wide).map(|i| row.get(i).unwrap_or(&empty).clone());
            div()
                .flex()
                .when(n > 0, |d| d.border_t_1().border_color(rgb(theme::BORDER)))
                .when(headings && n == 0, |d| {
                    d.bg(rgb(theme::RIBBON))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                })
                .children(cells.map(|(text, align)| {
                    div()
                        .flex_1()
                        .min_w_0()
                        .h(px(24.))
                        .px_1p5()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .border_r_1()
                        .border_color(rgb(theme::BORDER))
                        .when(align == format::Align::Right, |d| d.text_right())
                        .child(text)
                }))
        };
        let mut notes = Vec::new();
        if self.found.contains(&Kind::Nepali) {
            notes.push("Dates of the Nepali calendar stay as they are written.".to_owned());
        }
        if self.more > 0 {
            notes.push(format!("{} more columns are not shown here.", self.more));
        }
        Some(
            div()
                .pt_1()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .border_1()
                        .border_color(rgb(theme::BORDER))
                        .children(self.shown.iter().enumerate().map(line)),
                )
                .children(notes.into_iter().map(|n| {
                    div()
                        .text_color(rgb(theme::HEADER_TEXT))
                        .child(SharedString::from(n))
                }))
                .into_any_element(),
        )
    }

    fn changed(&mut self, view: &SheetView, controls: &mut Vec<Control>, which: usize) {
        let date1904 = view.book.workbook().date1904;
        match which {
            CODING => {
                self.coding = Coding::ALL[chosen(controls, CODING).min(Coding::ALL.len() - 1)].0;
                self.text = self.coding.decode(&self.bytes);
                self.reading = Reading::guess(&self.text);
                self.show_guess(controls);
            }
            SEPARATOR => {
                self.reading.kinds.clear();
                if let Some((_, s)) = SEPARATORS.get(chosen(controls, SEPARATOR)) {
                    self.reading.separator = (*s).to_owned();
                }
            }
            HEADINGS => {
                self.reading.headings = checked(controls, HEADINGS);
                self.reading.table &= self.reading.headings;
            }
            TABLE => self.reading.table = checked(controls, TABLE),
            DATES => self.reading.style.month_first = chosen(controls, DATES) == 1,
            DECIMALS => self.reading.style.decimal_comma = chosen(controls, DECIMALS) == 1,
            KIND => {
                let column = chosen(controls, COLUMN);
                let said = &mut self.reading.kinds;
                if said.len() <= column {
                    said.resize(column + 1, None);
                }
                said[column] = KINDS[chosen(controls, KIND).min(KINDS.len() - 1)].1;
            }
            _ => {}
        }
        self.look(date1904);
        let names = self.column_names();
        let column = chosen(controls, COLUMN).min(names.len() - 1);
        let said = self.reading.kinds.get(column).copied().flatten();
        let kind = KINDS.iter().position(|(_, k)| *k == said);
        controls[COLUMN] = Control::Choice {
            options: names,
            chosen: column,
        };
        if let Control::Choice { chosen, .. } = &mut controls[KIND] {
            *chosen = kind.unwrap_or(0);
        }
        self.show_guess(controls);
    }

    fn preview(
        &mut self,
        view: &mut SheetView,
        controls: &mut Vec<Control>,
        cx: &mut Context<SheetView>,
    ) {
        let separator = Self::separator(controls, cx);
        if separator != self.reading.separator {
            self.reading.separator = separator;
            self.look(view.book.workbook().date1904);
        }
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        if self.reading.separator.is_empty() {
            return Err("Enter the text at which a column ends".into());
        }
        let place = match chosen(controls, PLACE) {
            0 => None,
            _ => {
                let to = view.book.cells_named(view.sheet, &text(controls, TO, cx));
                Some(to.ok_or("Enter the first cell, such as A1")?)
            }
        };
        let before = view.book.steps();
        let (sheet, to) = match place {
            Some((sheet, r)) => (sheet, r.top_left()),
            None => {
                let sheet = view.sheet + 1;
                let added = view.book.add_sheet_at(sheet).map_err(|e| e.to_string());
                added?;
                // The name of the file, unless it cannot be one.
                let name = self.name.rsplit_once('.').map_or(&*self.name, |n| n.0);
                let name: String = name.chars().take(31).collect();
                let _ = view.book.rename_sheet(sheet, name.trim());
                (sheet, CellRef { row: 0, col: 0 })
            }
        };
        let area = match view.book.import_text(sheet, to, &self.text, &self.reading) {
            Ok(area) => area,
            Err(e) => {
                while view.book.steps() > before && view.book.undo() {}
                view.after_book_change(cx);
                return Err(short_message(&e));
            }
        };
        view.book.join_steps(before, "Import text");
        view.after_book_change(cx);
        if sheet != view.sheet {
            view.set_sheet(sheet, cx);
        }
        view.sel.select_rect(Rect::cell(area.top_left()));
        view.scroll_to(area.top_left());
        let rows = area.bottom - area.top + 1 - u32::from(self.reading.headings);
        let rows = format::group_thousands(&rows.to_string());
        view.say_done(format!("{rows} rows were read"));
        Ok(())
    }
}

impl SheetView {
    /// Asks how the texts of a file are to be read, with a look at the result.
    pub fn open_import(&mut self, name: &str, bytes: Arc<[u8]>, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let coding = Coding::guess(&bytes);
        let text = coding.decode(&bytes);
        if text.trim().is_empty() {
            self.message = Some(format!("{name} is empty"));
            return self.done(cx);
        }
        let mut form = Import {
            name: name.to_owned(),
            bytes,
            coding,
            reading: Reading::guess(&text),
            text,
            shown: Vec::new(),
            found: Vec::new(),
            more: 0,
        };
        form.look(self.book.workbook().date1904);
        let mut separators: Vec<&str> = SEPARATORS.iter().map(|s| s.0).collect();
        separators.push("Another text");
        let codings: Vec<&str> = Coding::ALL.iter().map(|c| c.1).collect();
        let coding = Coding::ALL.iter().position(|c| c.0 == form.coding);
        let month_first = |k: &Kind| *k == Kind::Dates(DateOrder::MonthFirst);
        let month_first = form.found.iter().any(month_first);
        let kinds: Vec<&str> = KINDS.iter().map(|k| k.0).collect();
        let cell = Rect::cell(self.sel.active).name();
        let mut controls = vec![
            choice(&separators, 0),
            self.new_field("", "such as ::", cx),
            choice(&codings, coding.unwrap_or(0)),
            choice(&["3 April", "March 4"], usize::from(month_first)),
            choice(&["1,234.50", "1.234,50"], 0),
            Control::Check(false),
            Control::Choice {
                options: form.column_names(),
                chosen: 0,
            },
            choice(&kinds, 0),
            Control::Check(false),
            choice(&["A new sheet", "This sheet, from"], 0),
            self.new_field(&cell, "A1", cx),
        ];
        form.show_guess(&mut controls);
        self.open_form(form, controls, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: CellRef = CellRef { row: 0, col: 0 };

    #[test]
    fn a_file_becomes_a_table_in_one_step() {
        let text =
            "नाम,Phone,Date,Amount\nसीता,0984,13/4/2024,\"12,34,567.50\"\nRam,0142,1/5/2024,=1+1\n";
        let mut book = Book::new();
        let reading = Reading::guess(text);
        let area = book.import_text(0, AT, text, &reading).unwrap();
        assert_eq!(area.name(), "A1:D3");
        let shown = |row, col| book.shown(0, CellRef { row, col }).text.unwrap_or_default();
        assert_eq!(shown(0, 0), "नाम");
        assert_eq!(shown(1, 1), "0984");
        assert_eq!(shown(1, 2), "13/04/2024");
        assert_eq!(shown(2, 2), "01/05/2024");
        assert_eq!(shown(1, 3), "1,234,567.50");
        assert_eq!(shown(2, 3), "=1+1");
        assert_eq!(book.sheet(0).unwrap().tables.len(), 1);
        assert!(book.undo());
        assert!(book.sheet(0).unwrap().cells.is_empty());
        assert!(book.sheet(0).unwrap().tables.is_empty());
        assert!(!book.can_undo());
    }

    #[test]
    fn columns_can_be_left_out_or_said_to_be_text() {
        let mut book = Book::new();
        let reading = Reading {
            kinds: vec![Some(Kind::Text), Some(Kind::LeftOut)],
            ..Reading::guess("1;2;3\n4;5;6")
        };
        let to = CellRef { row: 2, col: 1 };
        let area = book.import_text(0, to, "1;2;3\n4;5;6", &reading).unwrap();
        assert_eq!(area.name(), "B3:C4");
        let value = |row, col| book.value_at(0, CellRef { row, col }).into_owned();
        assert_eq!(value(2, 1), CellValue::Text("1".into()));
        assert_eq!(value(3, 2), CellValue::Number(6.0));
    }

    /// Measures a file of 100,000 rows. Run with `--include-ignored`.
    #[test]
    #[ignore = "measures"]
    fn speed_of_a_large_file() {
        let mut text = String::from("Name,Town,Date,Amount,Share\n");
        for i in 0..100_000 {
            let day = i % 28 + 1;
            text += &format!(
                "सीता {i},Pokhara,{day}/5/2024,\"1,{:03}.50\",{}\n",
                i % 1000,
                i % 7
            );
        }
        let start = std::time::Instant::now();
        let reading = Reading::guess(&text);
        let guess = start.elapsed();
        let mut book = Book::new();
        let area = book.import_text(0, AT, &text, &reading).unwrap();
        println!(
            "guess {guess:?}, all {:?}, {}",
            start.elapsed(),
            area.name()
        );
        assert_eq!(area.bottom, 100_000);
    }
}
