//! Text to Columns: takes the texts of a column apart, at a separator or
//! after so many letters. Also the reading of separated text in files.

use ed_model::sheet::{CellRef, CellValue};
use gpui::{Context, SharedString};
use unicode_segmentation::UnicodeSegmentation;

use crate::book::{Book, BookError};
use crate::clip::cell_text;
use crate::entry::Entry;
use crate::form::{Control, Dialog, Row, checked, choice, chosen, text};
use crate::nav::{Rect, has_content};
use crate::view::{SheetView, short_message};

/// Columns one text can fill.
const MOST_PARTS: usize = 1000;
/// Texts looked at to guess the separator.
const LOOKED_AT: usize = 200;

/// Where texts are cut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cut {
    /// At any of these, unless inside double quotes. `join`: several in a
    /// row count as one.
    At { separators: Vec<String>, join: bool },
    /// After so many letters, counted from the start.
    After(Vec<usize>),
}

impl Cut {
    /// The parts as they go into cells: without the space after a comma.
    fn neat(&self, line: &str) -> Vec<String> {
        let mut parts = self.parts(line);
        for p in &mut parts {
            if p.trim().len() < p.len() {
                *p = p.trim().to_owned();
            }
        }
        parts
    }

    pub fn parts(&self, line: &str) -> Vec<String> {
        match self {
            Cut::At { separators, join } => at_separators(line, separators, *join),
            Cut::After(places) => {
                let mut parts = vec![String::new()];
                for (i, g) in line.graphemes(true).enumerate() {
                    if places.contains(&i) && i > 0 && parts.len() < MOST_PARTS {
                        parts.push(String::new());
                    }
                    if let Some(part) = parts.last_mut() {
                        part.push_str(g);
                    }
                }
                parts.iter().map(|p| p.trim().to_owned()).collect()
            }
        }
    }
}

fn at_separators(line: &str, separators: &[String], join: bool) -> Vec<String> {
    let mut parts = Vec::new();
    let mut part = String::new();
    let mut rest = line;
    let mut quoted = false;
    let mut fresh = true;
    while let Some(c) = rest.chars().next() {
        if quoted {
            rest = &rest[c.len_utf8()..];
            match c {
                '"' if rest.starts_with('"') => {
                    part.push('"');
                    rest = &rest[1..];
                }
                '"' => quoted = false,
                c => part.push(c),
            }
            continue;
        }
        if c == '"' && fresh {
            (quoted, fresh) = (true, false);
            rest = &rest[1..];
            continue;
        }
        let found = separators.iter().find(|s| rest.starts_with(s.as_str()));
        match found.filter(|s| !s.is_empty() && parts.len() + 1 < MOST_PARTS) {
            Some(s) => {
                parts.push(std::mem::take(&mut part));
                fresh = true;
                rest = &rest[s.len()..];
                while join && let Some(s) = separators.iter().find(|s| rest.starts_with(*s)) {
                    if s.is_empty() {
                        break;
                    }
                    rest = &rest[s.len()..];
                }
            }
            None => {
                part.push(c);
                fresh = false;
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    parts.push(part);
    parts
}

/// The separator that cuts most of these texts into equally many parts.
pub fn guess_separator<'a>(lines: impl Iterator<Item = &'a str>) -> Option<&'static str> {
    let lines: Vec<&str> = lines
        .filter(|l| !l.trim().is_empty())
        .take(LOOKED_AT)
        .collect();
    let score = |s: &'static str| {
        let one = [s.to_owned()];
        let mut counts: Vec<usize> = lines
            .iter()
            .map(|l| at_separators(l, &one, s == " ").len())
            .filter(|n| *n > 1)
            .collect();
        counts.sort_unstable();
        let usual = *counts.get(counts.len() / 2)?;
        let alike = counts.iter().filter(|n| **n == usual).count();
        // A comma inside of texts is seldom equally often there.
        Some((alike * 100 / lines.len(), s))
    };
    let all = ["\t", ";", "|", ",", " "];
    let mut best = None;
    for (alike, s) in all.into_iter().filter_map(score) {
        if best.is_none_or(|(most, _)| alike > most) {
            best = Some((alike, s));
        }
    }
    best.map(|(_, s)| s)
}

/// What parts that look like numbers and dates become.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartsAs {
    /// Numbers, dates and the like, as if they were typed.
    Typed,
    Text,
}

impl Book {
    /// The cells of a column that hold typed text or numbers, and how they
    /// read. Formulas stay whole.
    fn texts_in(&self, sheet: usize, r: Rect) -> impl Iterator<Item = (CellRef, String)> {
        let cells = self.cells_in(sheet, r);
        let cells = cells.filter(|(_, c)| c.formula.is_none() && has_content(c));
        let cells = cells.filter(|(_, c)| !matches!(c.value, CellValue::Error(_)));
        cells.map(move |(at, _)| (*at, cell_text(self, sheet, *at)))
    }

    /// Cuts the texts in the first column of `r` and puts the parts into the
    /// cells from `to` on. Returns the cells filled.
    pub fn split_texts(
        &mut self,
        sheet: usize,
        r: Rect,
        cut: &Cut,
        parts_as: PartsAs,
        to: CellRef,
    ) -> Result<Rect, BookError> {
        let column = Rect { right: r.left, ..r };
        let mut area = Rect::cell(to);
        let mut entries: Vec<(CellRef, String)> = Vec::new();
        for (at, text) in self.texts_in(sheet, column) {
            let row = to.row + (at.row - r.top);
            for (col, part) in (to.col..ed_formula::MAX_COLS).zip(cut.neat(&text)) {
                area.right = area.right.max(col);
                area.bottom = area.bottom.max(row);
                entries.push((CellRef { row, col }, part));
            }
        }
        if area.bottom >= ed_formula::MAX_ROWS {
            return Err(BookError::Refused("The parts do not fit on the sheet"));
        }
        let label = "Text to columns";
        match parts_as {
            PartsAs::Typed => self.enter_many(sheet, label, &entries)?,
            PartsAs::Text => {
                let entry = |text: String| match text.is_empty() {
                    true => Entry::Clear,
                    false => Entry::Value {
                        value: CellValue::Text(text),
                        format: None,
                    },
                };
                let entries = entries.into_iter().map(|(at, t)| (at, entry(t)));
                self.enter_all(sheet, label, entries.collect())?;
            }
        }
        Ok(area)
    }

    /// Whether cells that a split would fill, besides those it reads, hold
    /// something.
    fn split_covers(&self, sheet: usize, r: Rect, area: Rect) -> bool {
        let source = Rect { right: r.left, ..r };
        let mut cells = self.cells_in(sheet, area);
        cells.any(|(at, c)| has_content(c) && !source.contains(*at))
    }
}

const NAMES: [(&str, &str); 6] = [
    ("Tab", "\t"),
    ("Semicolon", ";"),
    ("Comma", ","),
    ("Space", " "),
    ("Vertical bar", "|"),
    ("Line break", "\n"),
];
const OTHER: usize = NAMES.len();
const LETTERS: usize = OTHER + 1;

const SEPARATOR: usize = 0;
const OWN: usize = 1;
const JOIN: usize = 2;
const KIND: usize = 3;
const TO: usize = 4;
/// Texts the dialog shows taken apart.
const SHOWN: usize = 6;

struct Split {
    cells: Rect,
    lines: Vec<String>,
    parts: Vec<Vec<String>>,
    covers: bool,
}

impl Split {
    fn cut(controls: &[Control], cx: &gpui::App) -> Cut {
        let own = text(controls, OWN, cx);
        match chosen(controls, SEPARATOR) {
            LETTERS => {
                let widths = own.split(|c: char| !c.is_ascii_digit());
                let widths = widths.filter_map(|w| w.parse::<usize>().ok());
                let mut place = 0usize;
                let places = widths.map(|w| {
                    place = place.saturating_add(w);
                    place
                });
                Cut::After(places.take(MOST_PARTS).collect())
            }
            which => {
                let named = NAMES.get(which).map(|(_, s)| (*s).to_owned());
                Cut::At {
                    separators: vec![named.unwrap_or(own)],
                    join: checked(controls, JOIN),
                }
            }
        }
    }

    fn look(&mut self, view: &SheetView, controls: &[Control], cx: &gpui::App) {
        let cut = Self::cut(controls, cx);
        self.parts = self.lines.iter().map(|l| cut.neat(l)).collect();
        let wide = self.parts.iter().map(Vec::len).max().unwrap_or(1) as u32;
        let to = view.book.cells_named(view.sheet, &text(controls, TO, cx));
        self.covers = to.is_some_and(|(sheet, r)| {
            let area = Rect {
                bottom: r.top + (self.cells.bottom - self.cells.top),
                right: r.left + wide - 1,
                ..r
            };
            let source = match sheet == view.sheet {
                true => self.cells,
                false => Rect::cell(r.top_left()),
            };
            view.book.split_covers(sheet, source, area)
        });
    }
}

impl Dialog for Split {
    fn title(&self) -> SharedString {
        format!("Split {} into columns", self.cells.name()).into()
    }

    fn confirm(&self) -> &'static str {
        "Split"
    }

    fn beside(&self) -> bool {
        true
    }

    fn ranges(&self) -> &'static [usize] {
        &[TO]
    }

    fn rows(&self, controls: &[Control]) -> Vec<Row> {
        let mut rows = vec![Row::new("Cut at", [SEPARATOR])];
        match chosen(controls, SEPARATOR) {
            OTHER => rows.push(Row::new("This text", [OWN])),
            LETTERS => rows.push(Row::new("Letters each", [OWN])),
            _ => {}
        }
        if chosen(controls, SEPARATOR) != LETTERS {
            rows.push(Row::new("Several in a row count as one", [JOIN]));
        }
        rows.push(Row::new("Parts become", [KIND]));
        rows.push(Row::new("Put them in", [TO]));
        let line = |p: &Vec<String>| Row::new(p.join("   │   "), []);
        rows.extend(self.parts.iter().map(line));
        if self.covers {
            rows.push(Row::new("Cells with content will be replaced.", []));
        }
        rows
    }

    fn preview(
        &mut self,
        view: &mut SheetView,
        controls: &mut Vec<Control>,
        cx: &mut Context<SheetView>,
    ) {
        self.look(view, controls, cx);
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let cut = Self::cut(controls, cx);
        let nothing = match &cut {
            Cut::At { separators, .. } => separators.iter().all(String::is_empty),
            Cut::After(places) => places.is_empty(),
        };
        if nothing {
            return Err("Enter where to cut".into());
        }
        let to = text(controls, TO, cx);
        let Some((sheet, to)) = view.book.cells_named(view.sheet, &to) else {
            return Err("Enter the cell for the first part".into());
        };
        if sheet != view.sheet {
            return Err("The parts have to go on the same sheet".into());
        }
        let parts_as = match chosen(controls, KIND) {
            0 => PartsAs::Typed,
            _ => PartsAs::Text,
        };
        let done = view
            .book
            .split_texts(sheet, self.cells, &cut, parts_as, to.top_left());
        let area = done.map_err(|e| short_message(&e))?;
        view.sel.select_rect(area);
        view.after_book_change(cx);
        Ok(())
    }
}

impl SheetView {
    /// Opens the dialog that cuts the texts of the selected column.
    pub fn open_split(&mut self, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let r = self.rect();
        let mut cells = Rect { right: r.left, ..r };
        let lines: Vec<String> = {
            let all = self.book.texts_in(self.sheet, cells);
            all.take(LOOKED_AT).map(|(_, t)| t).collect()
        };
        if lines.is_empty() {
            self.message = Some("Select cells with text first".into());
            return self.done(cx);
        }
        let last = self.book.sheet(self.sheet);
        let last = last.and_then(|s| Some(s.cells.last_key_value()?.0.row));
        cells.bottom = cells.bottom.min(last.unwrap_or(cells.bottom));
        let guess = guess_separator(lines.iter().map(String::as_str));
        let guess = NAMES.iter().position(|(_, s)| Some(*s) == guess);
        let mut names: Vec<&str> = NAMES.iter().map(|n| n.0).collect();
        names.extend(["Another text", "So many letters"]);
        let to = Rect::cell(cells.top_left()).name();
        let controls = vec![
            choice(&names, guess.unwrap_or(2)),
            self.new_field("", "such as 3, 2, 2", cx),
            Control::Check(guess == Some(3)),
            choice(&["Numbers and dates where they look so", "Text"], 0),
            self.new_field(&to, "B1", cx),
        ];
        let mut form = Split {
            cells,
            lines: lines.into_iter().take(SHOWN).collect(),
            parts: Vec::new(),
            covers: false,
        };
        form.look(self, &controls, cx);
        self.open_form(form, controls, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str, join: bool) -> Cut {
        Cut::At {
            separators: vec![s.into()],
            join,
        }
    }

    #[test]
    fn texts_are_cut_where_they_say() {
        assert_eq!(at(",", false).parts("a,,b,"), ["a", "", "b", ""]);
        assert_eq!(at(",", true).parts("a,,b"), ["a", "b"]);
        assert_eq!(
            at(",", false).parts("\"Tea, green\",\"5\"\" cup\",3\" pipe"),
            ["Tea, green", "5\" cup", "3\" pipe"]
        );
        assert_eq!(at(", ", false).parts("राम, सीता"), ["राम", "सीता"]);
        // A letter with its signs is one.
        assert_eq!(Cut::After(vec![2, 3]).parts("कि1x9"), ["कि1", "x", "9"]);
        assert_eq!(at("", false).parts("ab"), ["ab"]);
    }

    #[test]
    fn the_separator_is_guessed() {
        let guess = |t: &str| guess_separator(t.lines());
        assert_eq!(guess("a;1,5\nb;2,75\nc;3"), Some(";"));
        assert_eq!(guess("Ram Thapa\nSita Rai"), Some(" "));
        assert_eq!(guess("Ram Thapa, 5\nSita, 7\nHari Lal Rai, 4"), Some(","));
        assert_eq!(guess("one\ntwo"), None);
    }

    #[test]
    fn a_column_is_split_in_one_step() {
        let mut b = Book::new();
        let cell = |row, col| CellRef { row, col };
        b.enter(0, cell(1, 0), "चिया ; 12;2024-05-01").unwrap();
        b.enter(0, cell(3, 0), "Rice;007").unwrap();
        b.enter(0, cell(3, 1), "old").unwrap();
        let r = Rect::spanning(cell(1, 0), cell(4, 0));
        let area = Rect::spanning(cell(1, 0), cell(4, 2));
        assert!(b.split_covers(0, r, area));
        let cut = at(";", false);
        let to = cell(1, 0);
        let done = b.split_texts(0, r, &cut, PartsAs::Typed, to).unwrap();
        assert_eq!(done, Rect::spanning(cell(1, 0), cell(3, 2)));
        let value = |b: &Book, row, col| b.value_at(0, cell(row, col)).into_owned();
        assert_eq!(value(&b, 1, 0), CellValue::Text("चिया".into()));
        assert_eq!(value(&b, 1, 1), CellValue::Number(12.0));
        assert_eq!(value(&b, 1, 2), CellValue::Number(45_413.0));
        assert_eq!(value(&b, 3, 1), CellValue::Number(7.0));
        assert!(b.undo());
        assert_eq!(value(&b, 3, 1), CellValue::Text("old".into()));
        b.split_texts(0, r, &cut, PartsAs::Text, to).unwrap();
        assert_eq!(value(&b, 3, 1), CellValue::Text("007".into()));
    }
}
