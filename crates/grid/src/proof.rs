//! What the spelling reads of a workbook and changes in it, and what the
//! statistics count.

use std::collections::{BTreeMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use ed_model::sheet::{CellRef, CellValue, DrawingKind, Sheet, SheetPart};
use gpui::{App, Context};
use unicode_segmentation::UnicodeSegmentation;

use crate::book::{Book, BookError};
use crate::edit::LineEdit;
use crate::entry::{Entry, MAX_TEXT};
use crate::nav::{Rect, has_content, last_cell};
use crate::view::{SheetEvent, SheetView, Target, short_message};

/// Where a text is: in a cell, in the note of one, or in an object that
/// begins there. The order is the one they are read in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TextPlace {
    pub sheet: usize,
    pub note: bool,
    /// The place of the object in the pile, and of the paragraph in it.
    pub object: Option<(usize, usize)>,
    pub at: CellRef,
}

/// What to put in place of what was just typed: given the text before the
/// caret without the last letter, and that letter, the bytes of the text with
/// it to replace.
pub type Corrector = Rc<dyn Fn(&str, char, &App) -> Option<(Range<usize>, String)>>;

/// What of the Review tab has a pane or a dialog of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewAsk {
    Spelling,
    Thesaurus,
    Statistics,
    Accessibility,
    Comments,
}

/// What the user does not want to hear of again in this workbook.
#[derive(Default)]
pub(crate) struct Ignored {
    words: Vec<String>,
    once: HashSet<(TextPlace, String)>,
}

/// How much there is in a sheet, or in all of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Bottom right of what is used.
    pub last: CellRef,
    /// Cells with a value or a formula.
    pub cells: usize,
    pub formulas: usize,
    pub tables: usize,
    pub pivots: usize,
    pub charts: usize,
    pub pictures: usize,
    pub shapes: usize,
    pub comments: usize,
    pub notes: usize,
}

impl Counts {
    fn of(s: &Sheet) -> Self {
        let mut n = Counts {
            last: last_cell(&s.cells),
            tables: s.tables.len(),
            pivots: s.pivots.len(),
            ..Counts::default()
        };
        for c in s.cells.values() {
            n.cells += usize::from(has_content(c));
            n.formulas += usize::from(c.formula.is_some());
        }
        for d in &s.drawings {
            match d.kind {
                DrawingKind::Chart(_) => n.charts += 1,
                DrawingKind::Picture(_) => n.pictures += 1,
                DrawingKind::Shape(_) | DrawingKind::Other => n.shapes += 1,
            }
        }
        n.comments = s.comments.values().filter(|c| c.thread.is_some()).count();
        n.notes = s.comments.len() - n.comments;
        n
    }

    fn add(&mut self, o: &Counts) {
        self.cells += o.cells;
        self.formulas += o.formulas;
        self.tables += o.tables;
        self.pivots += o.pivots;
        self.charts += o.charts;
        self.pictures += o.pictures;
        self.shapes += o.shapes;
        self.comments += o.comments;
        self.notes += o.notes;
    }
}

/// `text` with `with` in place of the ranges, which are in order and do not
/// overlap; `None` when one is not in it.
fn with_words(text: &str, ranges: &[Range<usize>], with: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len() + with.len() * ranges.len());
    let mut from = 0;
    for r in ranges {
        out += text.get(from..r.start)?;
        text.get(r.clone())?;
        out += with;
        from = r.end;
    }
    out += text.get(from..)?;
    Some(out)
}

/// Words that nobody looks up when there is another one.
const SMALL_WORDS: &str = "a an the i we you he she it they of to in on at by for and or is are was \
    were be my our your this that र छ हो को मा यो त्यो म";

/// The word at a place of a text or before it, else the first one that says
/// something.
fn word_at(text: &str, at: Option<usize>) -> Option<Range<usize>> {
    let words = text.unicode_word_indices().map(|(i, w)| i..i + w.len());
    let mut words = words.peekable();
    let Some(at) = at else {
        let small = |r: &Range<usize>| {
            let word = &text[r.clone()];
            SMALL_WORDS.split(' ').any(|s| s.eq_ignore_ascii_case(word))
        };
        let first = words.peek().cloned();
        return words.find(|r| !small(r)).or(first);
    };
    words.find(|r| r.start <= at && at <= r.end)
}

impl Book {
    /// The texts typed into the cells that can be seen, and then those of
    /// the notes. Of the whole sheet when there are no `ranges`.
    pub fn texts<'a>(
        &'a self,
        sheet: usize,
        ranges: &'a [Rect],
    ) -> impl Iterator<Item = (TextPlace, &'a str)> {
        let s = self.sheet(sheet);
        let whole = [Rect::whole_sheet()];
        let areas = match ranges.is_empty() {
            true => whole.to_vec(),
            false => ranges.to_vec(),
        };
        let seen = move |at: &CellRef| {
            s.is_some_and(|s| !s.hidden_rows.contains(at.row) && !s.hidden_cols.contains(at.col))
        };
        let cells = areas.into_iter().flat_map(move |r| self.cells_in(sheet, r));
        let cells = cells.filter_map(move |(at, c)| match &c.value {
            CellValue::Text(t) if c.formula.is_none() && c.spill.is_none() && seen(at) => {
                let place = TextPlace {
                    sheet,
                    at: *at,
                    ..TextPlace::default()
                };
                Some((place, t.as_str()))
            }
            _ => None,
        });
        let notes = s.into_iter().flat_map(|s| &s.comments);
        // What was said in a comment stays as it was said.
        let notes = notes.filter(move |(at, c)| {
            c.thread.is_none() && (ranges.is_empty() || ranges.iter().any(|r| r.contains(**at)))
        });
        cells.chain(notes.map(move |(at, c)| {
            let place = TextPlace {
                sheet,
                note: true,
                at: *at,
                ..TextPlace::default()
            };
            (place, c.text.as_str())
        }))
    }

    /// `None` for one in an object.
    pub fn text_at(&self, place: TextPlace) -> Option<&str> {
        if place.object.is_some() {
            return None;
        }
        let s = self.sheet(place.sheet)?;
        if place.note {
            return Some(&s.comments.get(&place.at)?.text);
        }
        match s.cells.get(&place.at)? {
            c if c.formula.is_some() => None,
            c => match &c.value {
                CellValue::Text(t) => Some(t),
                _ => None,
            },
        }
    }

    /// Puts `with` in all these places, as one undo step. Text stays text,
    /// whatever it looks like then. Returns how many there were.
    pub fn correct_texts(
        &mut self,
        label: &str,
        words: &[(TextPlace, Range<usize>)],
        with: &str,
    ) -> Result<usize, BookError> {
        let mut texts: BTreeMap<TextPlace, Vec<Range<usize>>> = BTreeMap::new();
        for (place, range) in words {
            texts.entry(*place).or_default().push(range.clone());
        }
        let mut cells: BTreeMap<usize, Vec<(CellRef, Entry)>> = BTreeMap::new();
        let mut notes: BTreeMap<usize, Vec<(CellRef, String)>> = BTreeMap::new();
        let mut count = 0;
        for (place, mut ranges) in texts {
            ranges.sort_by_key(|r| r.start);
            ranges.dedup();
            let new = self.text_at(place);
            let new = new.and_then(|t| with_words(t, &ranges, with));
            let Some(new) = new.filter(|t| t.chars().count() <= MAX_TEXT) else {
                continue;
            };
            count += ranges.len();
            if place.note {
                notes.entry(place.sheet).or_default().push((place.at, new));
            } else {
                let value = CellValue::Text(new);
                let entry = Entry::Value {
                    value,
                    format: None,
                };
                cells
                    .entry(place.sheet)
                    .or_default()
                    .push((place.at, entry));
            }
        }
        if count > 0 {
            self.as_one(label, |book| {
                for (sheet, entries) in cells {
                    book.enter_all(sheet, label, entries)?;
                }
                for (sheet, texts) in notes {
                    let Some(s) = book.sheet(sheet) else { continue };
                    let mut all = s.comments.clone();
                    for (at, text) in texts {
                        if let Some(note) = all.get_mut(&at) {
                            note.text = text;
                        }
                    }
                    book.set_part(label, sheet, SheetPart::Comments(all))?;
                }
                Ok(())
            })?;
        }
        Ok(count)
    }

    /// Goes through all cells of the sheet.
    pub fn counts(&self, sheet: usize) -> Counts {
        self.sheet(sheet).map(Counts::of).unwrap_or_default()
    }

    pub fn counts_of_all(&self) -> Counts {
        let mut all = Counts::default();
        for s in &self.workbook().sheets {
            all.add(&Counts::of(s));
        }
        all
    }
}

/// Makes a correction in what is typed, `typed` being the last letter, or
/// the next one with `ahead`. The caret stays behind the same letter.
fn correct_line(
    line: &mut LineEdit,
    typed: char,
    ahead: bool,
    f: impl FnOnce(&str) -> Option<(Range<usize>, String)>,
) -> bool {
    let caret = line.cursor();
    let done = &line.text[..caret];
    let before = match ahead {
        true => Some(done),
        false => done.strip_suffix(typed),
    };
    // Not in a formula, and not while an input method is composing.
    let plain = |t: &&str| !t.trim_start().starts_with(['=', '+', '@']);
    let Some(before) = before.filter(plain).filter(|_| line.marked.is_none()) else {
        return false;
    };
    let Some((range, with)) = f(before) else {
        return false;
    };
    if done.get(range.clone()).is_none() {
        return false;
    }
    let after = caret - range.end;
    let to = range.start + with.len() + after;
    line.replace(range, &with);
    line.move_to(to);
    true
}

impl SheetView {
    /// Corrects what is typed into cells.
    pub fn set_corrector(&mut self, f: Corrector) {
        self.corrector = Some(f);
    }

    pub(crate) fn correct_typing(&mut self, typed: char, ahead: bool, cx: &App) {
        if let (Some(f), Some(e)) = (&self.corrector, &mut self.edit)
            && matches!(e.target, Target::Cell(_))
        {
            correct_line(&mut e.line, typed, ahead, |before| f(before, typed, cx));
        }
    }

    /// Asks the window for a pane or dialog of the Review tab.
    pub fn ask_review(&mut self, what: ReviewAsk, cx: &mut Context<Self>) {
        // The word at the caret is looked up while it is written.
        if what == ReviewAsk::Thesaurus || self.finish_edit(cx) {
            cx.emit(SheetEvent::Review(what));
        }
        self.done(cx);
    }

    /// The cells the spelling is asked for: those selected, when it is more
    /// than one.
    pub fn ranges_to_check(&self) -> Vec<Rect> {
        let info = self.selection_info();
        let one = info.ranges.len() < 2
            && (info.rect.is_cell()
                || self.book.merge_at(self.sheet, info.active) == Some(info.rect));
        match one {
            true => Vec::new(),
            false => info.ranges,
        }
    }

    /// Selects the cell of a text; a note shows then.
    pub fn go_to_text(&mut self, place: TextPlace, cx: &mut Context<Self>) {
        self.set_sheet(place.sheet, cx);
        if self.sheet != place.sheet {
            return;
        }
        if let Some((i, _)) = place.object {
            self.scroll_to(place.at);
            self.choose(vec![i]);
            return self.done(cx);
        }
        self.select(Rect::cell(place.at), cx);
        self.hovered = place.note.then_some(place.at);
        cx.notify();
    }

    /// See [`Book::correct_texts`]. Says so when the sheet is protected.
    pub fn correct_texts(
        &mut self,
        words: &[(TextPlace, Range<usize>)],
        with: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.finish_edit(cx) {
            return false;
        }
        const LABEL: &str = "Spelling";
        let drawings = match self.objects_corrected(words, with) {
            Ok(list) => list,
            Err(e) => {
                self.warn(e, cx);
                return false;
            }
        };
        let done = self.book.as_one(LABEL, |book| {
            book.correct_texts(LABEL, words, with)?;
            for (sheet, list) in drawings {
                book.set_drawings(LABEL, sheet, list)?;
            }
            Ok(())
        });
        if let Err(e) = &done {
            self.warn(short_message(e), cx);
        }
        self.after_book_change(cx);
        self.done(cx);
        done.is_ok()
    }

    fn active_text(&self) -> TextPlace {
        TextPlace {
            sheet: self.sheet,
            at: self.sel.active,
            ..TextPlace::default()
        }
    }

    /// What the thesaurus is asked for: the word at the caret, or the first
    /// one in the active cell.
    pub fn word_here(&self) -> Option<String> {
        if let Some(e) = &self.edit {
            let text = &e.line.text;
            return Some(text[word_at(text, Some(e.line.cursor()))?].to_owned());
        }
        let text = self.book.text_at(self.active_text())?;
        Some(text[word_at(text, None)?].to_owned())
    }

    /// Puts another word in place of the one of [`SheetView::word_here`] if
    /// that is one of `known`, else at the caret or behind the text.
    pub fn put_word(&mut self, with: &str, known: &[String], cx: &mut Context<Self>) {
        let is_known = |text: &str, r: &Range<usize>| known.iter().any(|k| *k == text[r.clone()]);
        if let Some(e) = &mut self.edit {
            let here = word_at(&e.line.text, Some(e.line.cursor()));
            match here.filter(|r| is_known(&e.line.text, r)) {
                Some(range) => e.line.replace(range, with),
                None => e.line.insert(with),
            }
            return self.done(cx);
        }
        let place = self.active_text();
        let text = self.book.text_at(place).unwrap_or_default();
        let known = text.unicode_word_indices().map(|(i, w)| i..i + w.len());
        let Some(range) = known.into_iter().find(|r| is_known(text, r)) else {
            return self.insert_text(with, cx);
        };
        self.formatting(cx, |book, _, _| {
            book.correct_texts("Synonym", &[(place, range)], with)?;
            Ok(())
        });
    }

    /// The words that are right in this workbook, whatever the dictionary
    /// says.
    pub fn ignored_words(&self) -> &[String] {
        &self.ignored.words
    }

    pub fn ignore_word(&mut self, word: &str) {
        self.ignored.words.push(word.to_owned());
    }

    pub fn ignore_word_at(&mut self, place: TextPlace, word: &str) {
        self.ignored.once.insert((place, word.to_owned()));
    }

    pub fn is_ignored_at(&self, place: TextPlace, word: &str) -> bool {
        let once = &self.ignored.once;
        !once.is_empty() && once.contains(&(place, word.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(row: u32, col: u32) -> CellRef {
        CellRef { row, col }
    }

    fn cell(sheet: usize, row: u32, col: u32) -> TextPlace {
        TextPlace {
            sheet,
            at: at(row, col),
            ..TextPlace::default()
        }
    }

    fn book() -> Book {
        let mut b = Book::new();
        b.add_sheet().unwrap();
        for (sheet, place, text) in [
            (0, at(0, 0), "teh shop"),
            (0, at(0, 1), "12"),
            (0, at(1, 0), "=\"teh \"&A1"),
            (0, at(2, 0), "teh teh"),
            (0, at(3, 0), "नमस्ते teh"),
            (1, at(0, 0), "teh"),
        ] {
            b.enter(sheet, place, text).unwrap();
        }
        b.set_note(0, at(0, 1), "teh note", "A").unwrap();
        b
    }

    #[test]
    fn texts_are_the_typed_ones_in_order() {
        let b = book();
        let all: Vec<_> = b.texts(0, &[]).collect();
        let note = TextPlace {
            note: true,
            ..cell(0, 0, 1)
        };
        assert_eq!(
            all,
            [
                (cell(0, 0, 0), "teh shop"),
                (cell(0, 2, 0), "teh teh"),
                (cell(0, 3, 0), "नमस्ते teh"),
                (note, "teh note"),
            ]
        );
        assert!(all.is_sorted_by_key(|t| t.0));
        let part = [Rect::spanning(at(2, 0), at(2, 3))];
        let part: Vec<_> = b.texts(0, &part).collect();
        assert_eq!(part, [(cell(0, 2, 0), "teh teh")]);
    }

    #[test]
    fn a_word_is_corrected_everywhere_in_one_step() {
        let mut b = book();
        let steps = b.steps();
        let words: Vec<_> = (0..2)
            .flat_map(|sheet| b.texts(sheet, &[]).collect::<Vec<_>>())
            .flat_map(|(p, t)| t.match_indices("teh").map(move |m| (p, m.0..m.0 + 3)))
            .collect();
        assert_eq!(words.len(), 6);
        assert_eq!(b.correct_texts("Spelling", &words, "the").unwrap(), 6);
        let text = |b: &Book, p| b.text_at(p).map(str::to_owned);
        assert_eq!(text(&b, cell(0, 0, 0)).as_deref(), Some("the shop"));
        assert_eq!(text(&b, cell(0, 2, 0)).as_deref(), Some("the the"));
        assert_eq!(text(&b, cell(0, 3, 0)).as_deref(), Some("नमस्ते the"));
        assert_eq!(text(&b, cell(1, 0, 0)).as_deref(), Some("the"));
        assert_eq!(b.note_at(0, at(0, 1)).unwrap().text, "the note");
        // A formula is left as it is, but follows its cells.
        let formula = b.cell(0, at(1, 0)).unwrap();
        assert_eq!(formula.value, CellValue::Text("teh the shop".into()));
        assert_eq!(b.steps(), steps + 1);
        b.undo();
        assert_eq!(text(&b, cell(1, 0, 0)).as_deref(), Some("teh"));
        assert_eq!(b.note_at(0, at(0, 1)).unwrap().text, "teh note");
    }

    #[test]
    fn a_corrected_text_stays_text() {
        let mut b = Book::new();
        b.enter(0, at(0, 0), "l2").unwrap();
        b.correct_texts("Spelling", &[(cell(0, 0, 0), 0..1)], "1")
            .unwrap();
        assert_eq!(b.text_at(cell(0, 0, 0)), Some("12"));
        // A range that is not in the text, or in the middle of a letter.
        b.enter(0, at(0, 0), "नम").unwrap();
        assert_eq!(
            b.correct_texts("Spelling", &[(cell(0, 0, 0), 1..2)], "x")
                .unwrap(),
            0
        );
        assert_eq!(
            b.correct_texts("Spelling", &[(cell(0, 0, 0), 3..99)], "x")
                .unwrap(),
            0
        );
        assert_eq!(b.text_at(cell(0, 0, 0)), Some("नम"));
    }

    #[test]
    fn the_word_at_the_caret_is_found() {
        let text = "big नमस्ते, house";
        let word = |at| word_at(text, at).map(|r| &text[r]);
        assert_eq!(word(None), Some("big"));
        assert_eq!(word_at("The happy cat", None), Some(4..9));
        assert_eq!(word_at("It is", None), Some(0..2));
        assert_eq!(word(Some(3)), Some("big"));
        assert_eq!(word(Some(4)), Some("नमस्ते"));
        assert_eq!(word(Some(text.len())), Some("house"));
        assert_eq!(word_at(", ", Some(1)), None);
        assert_eq!(word_at("", None), None);
    }

    #[test]
    fn a_correction_leaves_the_caret_behind_the_same_letter() {
        let teh = |before: &str| {
            let start = before.strip_suffix("teh")?.len();
            Some((start..start + 3, "the".to_owned()))
        };
        let mut line = LineEdit::new("नमस्ते teh end");
        let caret = "नमस्ते teh ".len();
        line.move_to(caret);
        assert!(correct_line(&mut line, ' ', false, teh));
        assert_eq!((line.text.as_str(), line.cursor()), ("नमस्ते the end", caret));
        let mut line = LineEdit::new("teh");
        assert!(correct_line(&mut line, '\n', true, |_| Some((
            0..3,
            "those".into()
        ))));
        assert_eq!((line.text.as_str(), line.cursor()), ("those", 5));
        // A formula, and a range past the caret.
        let mut line = LineEdit::new("=teh ");
        assert!(!correct_line(&mut line, ' ', false, teh));
        let mut line = LineEdit::new("teh ");
        assert!(!correct_line(&mut line, ' ', false, |_| Some((
            0..9,
            "x".into()
        ))));
        assert_eq!(line.text, "teh ");
    }

    #[test]
    fn counts_are_those_of_the_sheet() {
        let b = book();
        let one = b.counts(0);
        assert_eq!((one.cells, one.formulas, one.notes), (5, 1, 1));
        assert_eq!(one.last, at(3, 1));
        let all = b.counts_of_all();
        assert_eq!((all.cells, all.formulas, all.comments), (6, 1, 0));
    }
}
