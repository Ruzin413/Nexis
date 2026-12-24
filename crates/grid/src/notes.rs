//! Notes on cells: the red corner, the card that shows while the mouse is on
//! the cell, and the dialog to write one.

use ed_model::sheet::{CellRef, Comment, SheetPart};
use gpui::{
    Bounds, Context, Div, IntoElement, PathBuilder, Pixels, Point, SharedString, Styled, Window,
    point, px,
};

use crate::book::{Book, BookError};
use crate::form::{Control, Dialog, Row, text};
use crate::nav::{Rect, cell_name};
use crate::validate_form::{card, card_body};
use crate::view::{Hit, SheetView, short_message};

/// Longest text of a note, as in Excel.
const MAX_NOTE: usize = 32_767;
/// More notes than this in view cannot be told apart.
const MOST_SHOWN: usize = 200;

impl Book {
    pub fn note_at(&self, sheet: usize, at: CellRef) -> Option<&Comment> {
        self.sheet(sheet)?.comments.get(&at)
    }

    /// Writes the note of a cell; without text it is deleted. A note that is
    /// there keeps its author.
    pub fn set_note(
        &mut self,
        sheet: usize,
        at: CellRef,
        text: &str,
        author: &str,
    ) -> Result<(), BookError> {
        let Some(s) = self.sheet(sheet) else {
            return Ok(());
        };
        let old = s.comments.get(&at);
        let label = match (old, text.is_empty()) {
            (None, true) => return Ok(()),
            (Some(c), false) if c.text == text => return Ok(()),
            (Some(_), true) => "Delete note",
            (Some(_), false) => "Edit note",
            (None, false) => "Add note",
        };
        let mut list = s.comments.clone();
        match text.is_empty() {
            true => {
                list.remove(&at);
            }
            false => {
                let note = list.entry(at).or_insert_with(|| Comment {
                    author: author.to_owned(),
                    ..Comment::default()
                });
                note.text = text.to_owned();
            }
        }
        self.set_part(label, sheet, SheetPart::Comments(list))
    }

    /// Deletes the notes in `r`.
    pub fn clear_notes(&mut self, sheet: usize, r: Rect) -> Result<(), BookError> {
        let Some(s) = self.sheet(sheet) else {
            return Ok(());
        };
        if !s.comments.keys().any(|at| r.contains(*at)) {
            return Ok(());
        }
        let mut list = s.comments.clone();
        list.retain(|at, _| !r.contains(*at));
        self.set_part("Delete note", sheet, SheetPart::Comments(list))
    }
}

/// Who wrote a note, unless its text begins with it, as in Excel.
fn note_title(note: &Comment) -> String {
    match note.text.starts_with(&note.author) {
        true => String::new(),
        false => note.author.clone(),
    }
}

/// The mark in the corner of a cell with a note.
pub(crate) fn corner(b: Bounds<Pixels>) -> Option<gpui::Path> {
    let size = px(6.).min(b.size.width).min(b.size.height);
    let at = b.top_right();
    let mut path = PathBuilder::fill();
    path.move_to(at - point(size, px(0.)));
    path.line_to(at);
    path.line_to(at + point(px(0.), size));
    path.close();
    path.build().ok()
}

struct EditNote {
    at: CellRef,
    is_new: bool,
}

impl Dialog for EditNote {
    fn title(&self) -> SharedString {
        format!("Note on {}", cell_name(self.at)).into()
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        vec![Row::new("", [0])]
    }

    fn confirm(&self) -> &'static str {
        "Save"
    }

    fn extras(&self) -> Vec<(&'static str, usize)> {
        match self.is_new {
            true => Vec::new(),
            false => vec![("Delete", 0)],
        }
    }

    fn press(
        &mut self,
        view: &mut SheetView,
        _: &mut Vec<Control>,
        _: usize,
        cx: &mut Context<SheetView>,
    ) -> bool {
        let at = Rect::cell(self.at);
        view.formatting(cx, |book, sheet, _| book.clear_notes(sheet, at));
        true
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let text = text(controls, 0, cx);
        let text = text.trim_end();
        let length = text.encode_utf16().count();
        if length > MAX_NOTE {
            return Err(format!(
                "A note holds {MAX_NOTE} characters, this one has {length}"
            ));
        }
        let author = view.author.clone();
        let result = view.book.set_note(view.sheet, self.at, text, &author);
        result.map_err(|e| short_message(&e))?;
        view.after_book_change(cx);
        Ok(())
    }
}

impl SheetView {
    /// Who new notes are by.
    pub fn set_author(&mut self, name: &str) {
        self.author = name.to_owned();
    }

    /// The active cell, or the first one of its merged cells.
    pub(crate) fn note_cell(&self) -> CellRef {
        let at = self.sel.active;
        let merged = self.book.merge_at(self.sheet, at);
        merged.map_or(at, |m| m.top_left())
    }

    /// A note, not a comment with replies.
    pub fn has_note(&self) -> bool {
        let note = self.book.note_at(self.sheet, self.note_cell());
        note.is_some_and(|c| c.thread.is_none())
    }

    /// Opens the note of the active cell, or a new one.
    pub fn edit_note(&mut self, cx: &mut Context<Self>) {
        // A cell has a note or a comment, not both.
        if self.has_talk() {
            return self.write_comment(cx);
        }
        if !self.finish_edit(cx) {
            return;
        }
        let at = self.note_cell();
        let old = self.book.note_at(self.sheet, at);
        let is_new = old.is_none();
        let text = old.map(|n| n.text.clone()).unwrap_or_default();
        let field = self.new_text(&text, "Write a note. Ctrl+Enter saves it.", cx);
        self.hovered = None;
        self.open_form(EditNote { at, is_new }, vec![field], cx);
    }

    /// Deletes the notes of the selected cells.
    pub fn delete_notes(&mut self, cx: &mut Context<Self>) {
        self.hovered = None;
        self.on_each("Delete notes", cx, |book, sheet, r| {
            book.delete_written(sheet, r, false)
        });
    }

    /// Goes to the next cell with a note, row by row, and round again.
    pub fn next_note(&mut self, back: bool, cx: &mut Context<Self>) {
        self.next_written(back, false, cx);
    }

    /// The same for comments with replies.
    pub fn next_comment(&mut self, back: bool, cx: &mut Context<Self>) {
        self.next_written(back, true, cx);
    }

    fn next_written(&mut self, back: bool, comments: bool, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let Some(s) = self.book.sheet(self.sheet) else {
            return;
        };
        let (at, notes) = (self.note_cell(), &s.comments);
        let fits = |(_, c): &(&CellRef, &Comment)| c.thread.is_some() == comments;
        let next = match back {
            false => notes
                .range((std::ops::Bound::Excluded(at), std::ops::Bound::Unbounded))
                .find(fits)
                .or_else(|| notes.iter().find(fits)),
            true => notes
                .range(..at)
                .rfind(fits)
                .or_else(|| notes.iter().rfind(fits)),
        };
        match next.map(|(at, _)| *at) {
            Some(at) => {
                self.go(at, false);
                self.hovered = Some(at);
            }
            None => {
                self.message = Some(match comments {
                    true => "This sheet has no comments".into(),
                    false => "This sheet has no notes".into(),
                });
            }
        }
        self.done(cx);
    }

    /// The mouse is at `pos`, or not on the cells.
    pub(crate) fn hover(&mut self, pos: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        self.hover_proposed(pos, cx);
        let sheet = self.book.sheet(self.sheet);
        let on = match (pos, sheet) {
            (Some(pos), Some(s)) if !s.comments.is_empty() || !s.links.is_empty() => {
                match self.hit(pos) {
                    Hit::Cell(at) => {
                        let merged = self.book.merge_at(self.sheet, at);
                        let at = merged.map_or(at, |m| m.top_left());
                        let linked = || self.book.link_at(self.sheet, at).is_some();
                        (s.comments.contains_key(&at) || linked()).then_some(at)
                    }
                    _ => None,
                }
            }
            _ => None,
        };
        if on != self.hovered {
            self.hovered = on;
            cx.notify();
        }
    }

    /// Shows all notes of the sheets over the cells, until asked again.
    pub fn toggle_all_notes(&mut self, cx: &mut Context<Self>) {
        self.all_notes = !self.all_notes;
        cx.notify();
    }

    pub fn shows_all_notes(&self) -> bool {
        self.all_notes
    }

    /// The notes of the cells in view, placed over the grid.
    pub(crate) fn render_all_notes(&mut self, window: &Window) -> Vec<Div> {
        let bounds = self.layout.as_ref().map(|l| l.bounds);
        let Some(bounds) = bounds.filter(|_| self.all_notes) else {
            return Vec::new();
        };
        // The last frame may have been before scrolling.
        let l = self.compute_layout(bounds, window);
        let Some(s) = self.book.sheet(self.sheet) else {
            return Vec::new();
        };
        let rows = l.rows.iter().map(|r| r.0);
        let (Some(first), Some(end)) = (rows.clone().min(), rows.max()) else {
            return Vec::new();
        };
        let from = CellRef { row: first, col: 0 };
        let to = CellRef {
            row: end,
            col: u32::MAX,
        };
        let notes = s.comments.range(from..=to);
        let notes = notes.filter(|(_, c)| c.thread.is_none());
        let cards = notes.filter_map(|(at, note)| {
            let b = self.shown_bounds(&l, *at)?;
            let pos = b.top_right() - l.bounds.origin + point(px(10.), px(2.));
            let body = card_body(note_title(note), note.text.clone());
            Some(body.max_w(px(200.)).absolute().left(pos.x).top(pos.y))
        });
        cards.take(MOST_SHOWN).collect()
    }

    /// The note the mouse is on.
    pub(crate) fn render_note(&self) -> Option<impl IntoElement + use<>> {
        if self.form.is_some() || self.menu.is_some() || self.filter_menu.is_some() {
            return None;
        }
        let at = self.hovered?;
        let here = self.book.note_at(self.sheet, at);
        if self.all_notes && here.is_some_and(|c| c.thread.is_none()) {
            return None;
        }
        let b = self.shown_bounds(self.layout.as_ref()?, at)?;
        let Some(note) = self.book.note_at(self.sheet, at) else {
            let (title, text) = self.link_card(at)?;
            let pos = b.bottom_left() + point(px(0.), px(4.));
            return Some(card(pos, title, text));
        };
        if let Some((title, text)) = crate::replies::talk_card(note) {
            let pos = b.top_right() + point(px(8.), px(2.));
            return Some(card(pos, title, text));
        }
        let title = note_title(note);
        let pos = b.top_right() + point(px(8.), px(2.));
        Some(card(pos, title, note.text.clone()))
    }
}
