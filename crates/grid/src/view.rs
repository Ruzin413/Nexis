//! The sheet view: formula bar, grid and sheet tabs over a [`Book`].
//! Painting is in `paint.rs`; the logic stays in the book.

use std::ops::Range;

use ed_model::sheet::{Border, CellRef, Style};
use ed_model::sheet_ops::{Axis, MAX_COLS, MAX_ROWS};
use gpui::{
    App, ClipboardItem, Context, EntityInputHandler, EventEmitter, FocusHandle, Focusable,
    FontWeight, KeyBinding, MouseButton, MouseDownEvent, Pixels, Point, ShapedLine, Size,
    UTF16Selection, Window, actions, div, prelude::*, px, rgb,
};

use crate::book::{Book, BookError, BorderEdges, Stats};
use crate::clip::{Clip, copy};
use crate::edit::LineEdit;
use crate::entry::EntryError;
use crate::nav::{Dir, Rect, Selection, last_cell};
use crate::paint::{BarElement, GridElement, Layout, RowHeights, TabEditElement};

pub const CONTEXT: &str = "SheetView";

pub(crate) mod theme {
    pub const EXCEL: u32 = 0x107c41;
    pub const SURFACE: u32 = 0xffffff;
    pub const RIBBON: u32 = 0xf5f5f5;
    pub const BORDER: u32 = 0xd4d4d4;
    pub const GRID_LINE: u32 = 0xe1e1e1;
    pub const HEADER_TEXT: u32 = 0x444444;
    pub const HEADER_ACTIVE: u32 = 0xcfe8d9;
    pub const TEXT: u32 = 0x242424;
    pub const MUTED: u32 = 0x6b6b6b;
    pub const ERROR: u32 = 0xc42b1c;
    /// Cells with a suggested change.
    pub const PENDING_FILL: u32 = 0xf3eafd;
    pub const PENDING_BORDER: u32 = 0x8a3ffc;
    pub const PENDING_TEXT: u32 = 0x6929c4;
}

/// Height of the column header row and of every sheet row.
pub(crate) const HEADER_H: f32 = 22.0;
pub(crate) const ROW_H: f32 = 20.0;
const BAR_H: f32 = 30.0;
const TABS_H: f32 = 30.0;
pub use crate::book::DEFAULT_COL_WIDTH as DEFAULT_WIDTH;

/// Column width in pixels from Excel's width in characters (Calibri 11).
pub fn width_px(chars: f64) -> f32 {
    if chars <= 0.0 {
        0.0
    } else {
        (chars * 7.0 + 5.0).round() as f32
    }
}

/// Width in characters from pixels, the inverse of [`width_px`].
pub fn width_chars(px: f32) -> f64 {
    if px < 5.5 {
        0.0
    } else {
        ((f64::from(px) - 5.0) / 7.0 * 100.0)
            .round()
            .clamp(0.0, 25_500.0)
            / 100.0
    }
}

macro_rules! sheet_actions {
    ($($name:ident $key:literal;)*) => {
        actions!(sheet, [$($name,)*]);

        /// Key bindings for the sheet view. Call once at startup.
        pub fn bind_keys(cx: &mut App) {
            cx.bind_keys([$(KeyBinding::new($key, $name, Some(CONTEXT)),)*]);
            cx.bind_keys([
                KeyBinding::new("ctrl-insert", Copy, Some(CONTEXT)),
                KeyBinding::new("shift-delete", Cut, Some(CONTEXT)),
                KeyBinding::new("shift-insert", Paste, Some(CONTEXT)),
                KeyBinding::new("ctrl-shift-z", Redo, Some(CONTEXT)),
                KeyBinding::new("shift-backspace", Backspace, Some(CONTEXT)),
            ]);
        }
    };
}

sheet_actions! {
    MoveUp "up"; MoveDown "down"; MoveLeft "left"; MoveRight "right";
    SelectUp "shift-up"; SelectDown "shift-down"; SelectLeft "shift-left"; SelectRight "shift-right";
    JumpUp "ctrl-up"; JumpDown "ctrl-down"; JumpLeft "ctrl-left"; JumpRight "ctrl-right";
    SelectJumpUp "ctrl-shift-up"; SelectJumpDown "ctrl-shift-down";
    SelectJumpLeft "ctrl-shift-left"; SelectJumpRight "ctrl-shift-right";
    Home "home"; SelectHome "shift-home"; End "end"; SelectEnd "shift-end";
    DocStart "ctrl-home"; DocEnd "ctrl-end";
    PageUp "pageup"; PageDown "pagedown"; SelectPageUp "shift-pageup"; SelectPageDown "shift-pagedown";
    Enter "enter"; ShiftEnter "shift-enter"; CtrlEnter "ctrl-enter";
    Tab "tab"; ShiftTab "shift-tab"; Escape "escape";
    Delete "delete"; Backspace "backspace"; EditCell "f2"; SelectAll "ctrl-a";
    Copy "ctrl-c"; Cut "ctrl-x"; Paste "ctrl-v"; Undo "ctrl-z"; Redo "ctrl-y";
    Bold "ctrl-b"; Italic "ctrl-i"; AutoSum "alt-=";
}

/// What the view tells its parent.
#[derive(Clone, Debug, PartialEq)]
pub enum SheetEvent {
    /// The selection or the sheet shown changed.
    SelectionChanged,
    /// The workbook changed: an edit, undo or redo.
    Changed,
}

/// A cell with a suggested change that is not accepted yet. The grid tints
/// it and shows `text` in place of its content.
#[derive(Clone, Debug, PartialEq)]
pub struct PendingCell {
    pub sheet: usize,
    pub at: CellRef,
    /// The proposed content as it should read; empty when the cell would be
    /// emptied.
    pub text: String,
    /// Aligned right, as numbers are.
    pub right: bool,
}

/// The selection as the ribbon and status bar need it.
#[derive(Clone, Debug, PartialEq)]
pub struct SelectionInfo {
    pub sheet: usize,
    pub sheet_name: String,
    /// `A1`, or `A1:C3` for a range.
    pub name: String,
    pub active: CellRef,
    pub rect: Rect,
    pub stats: Stats,
    pub bold: bool,
    pub italic: bool,
    pub number_format: String,
    /// The active cell's style, with its font and size spelled out.
    pub style: Style,
    pub editing: bool,
    pub can_undo: bool,
    pub can_redo: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Cell(CellRef),
    SheetName(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Started by typing: arrow keys finish the entry and move.
    Enter,
    /// Started with F2 or a double click: arrow keys move the caret.
    Edit,
}

pub(crate) struct Editing {
    pub target: Target,
    pub line: LineEdit,
    pub mode: Mode,
    /// The caret is in the formula bar rather than in the cell.
    pub in_bar: bool,
    /// A reference inserted by clicking cells while typing a formula: its
    /// bytes in the text and the cell the pointing started from.
    pub point: Option<(Range<usize>, CellRef)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Drag {
    None,
    Cells,
    Rows,
    Cols,
    /// Pointing at cells for a formula.
    Point,
    /// Resizing a column: the column, the pointer's start x and width.
    Resize {
        col: u32,
        start_x: f32,
        start_w: f32,
    },
    Bar,
}

#[derive(Clone, Copy, Debug, Default)]
struct Place {
    sel: Selection,
    top: u32,
    left: u32,
}

pub(crate) enum Hit {
    Corner,
    Col(u32),
    ColBorder(u32),
    Row(u32),
    Cell(CellRef),
    Outside,
}

pub struct SheetView {
    pub(crate) book: Book,
    pub(crate) sheet: usize,
    pub(crate) sel: Selection,
    pub(crate) top: u32,
    pub(crate) left: u32,
    places: Vec<Place>,
    scroll_rest: Point<f32>,
    pub(crate) edit: Option<Editing>,
    pub(crate) clip: Option<Clip>,
    pub(crate) message: Option<String>,
    pub(crate) focus: FocusHandle,
    pub(crate) layout: Option<Layout>,
    pub(crate) drag: Drag,
    /// Width in pixels of the column being resized.
    pub(crate) resize_width: Option<(u32, f32)>,
    /// The line holding the caret and where it was painted, for the input
    /// method and for clicks.
    pub(crate) caret_line: Option<(ShapedLine, Point<Pixels>)>,
    pub(crate) bar_line: Option<(ShapedLine, Point<Pixels>)>,
    notified: (usize, Selection),
    pub(crate) pending: Vec<PendingCell>,
    /// Names of the installed fonts, lower case, once a frame needed them.
    pub(crate) fonts: std::cell::OnceCell<std::collections::HashSet<String>>,
    pub(crate) heights: RowHeights,
    /// A row to scroll to in the next frame, which knows the row heights.
    pub(crate) reveal: Option<u32>,
}

impl EventEmitter<SheetEvent> for SheetView {}

impl Focusable for SheetView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl SheetView {
    pub fn new(book: Book, cx: &mut Context<Self>) -> Self {
        let places = vec![Place::default(); book.sheet_count()];
        SheetView {
            book,
            sheet: 0,
            sel: Selection::default(),
            top: 0,
            left: 0,
            places,
            scroll_rest: Point::default(),
            edit: None,
            clip: None,
            message: None,
            focus: cx.focus_handle(),
            layout: None,
            drag: Drag::None,
            resize_width: None,
            caret_line: None,
            bar_line: None,
            notified: (0, Selection::default()),
            pending: Vec::new(),
            fonts: Default::default(),
            heights: RowHeights::default(),
            reveal: None,
        }
    }

    /// Cells to show with a suggested change. Replaces the earlier list.
    pub fn set_pending(&mut self, cells: Vec<PendingCell>, cx: &mut Context<Self>) {
        if self.pending != cells {
            self.pending = cells;
            cx.notify();
        }
    }

    pub fn book(&self) -> &Book {
        &self.book
    }

    /// Shows another workbook, such as one opened from a file, on its first
    /// sheet at A1. A cell being edited, the clipboard mark and suggested
    /// cells belong to the old book and are dropped.
    pub fn set_book(&mut self, book: Book, cx: &mut Context<Self>) {
        self.places = vec![Place::default(); book.sheet_count()];
        self.reveal = None;
        self.book = book;
        self.sheet = 0;
        self.sel = Selection::default();
        self.top = 0;
        self.left = 0;
        self.scroll_rest = Point::default();
        self.edit = None;
        self.clip = None;
        self.message = None;
        self.drag = Drag::None;
        self.resize_width = None;
        self.pending.clear();
        self.after_book_change(cx);
        self.done(cx);
    }

    /// A cell or sheet name is being edited and not entered yet.
    pub fn is_editing(&self) -> bool {
        self.edit.is_some()
    }

    /// Changes the book directly, for example from an AI tool, and redraws.
    pub fn update_book<T>(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Book) -> T) -> T {
        let r = f(&mut self.book);
        self.after_book_change(cx);
        r
    }

    pub fn sheet_index(&self) -> usize {
        self.sheet
    }

    pub fn selection(&self) -> Selection {
        self.sel
    }

    pub fn selection_info(&self) -> SelectionInfo {
        let rect = self.sel.rect();
        let style = self.book.cell_style(self.sheet, self.sel.active);
        SelectionInfo {
            sheet: self.sheet,
            sheet_name: self
                .book
                .sheet(self.sheet)
                .map(|s| s.name.clone())
                .unwrap_or_default(),
            name: rect.name(),
            active: self.sel.active,
            rect,
            stats: self.book.stats(self.sheet, rect),
            bold: style.bold,
            italic: style.italic,
            number_format: style.number_format.clone(),
            style: {
                let (font, size) = self.book.font_of(style);
                Style {
                    font_name: Some(font.to_owned()),
                    font_size: Some(size),
                    ..style.clone()
                }
            },
            editing: self.edit.is_some(),
            can_undo: self.book.can_undo(),
            can_redo: self.book.can_redo(),
        }
    }

    /// Selects a rectangle and scrolls to it, for example to show what an
    /// AI tool changed.
    pub fn select(&mut self, r: Rect, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        self.sel = Selection::at(r.top_left());
        self.sel.select_rect(r);
        self.scroll_to(r.top_left());
        self.done(cx);
    }

    /// Starts editing the active cell, with `text` replacing its content
    /// when given (as typing does) or its content otherwise (as F2 does).
    pub fn start_editing(&mut self, text: Option<&str>, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let mode = if text.is_some() {
            Mode::Enter
        } else {
            Mode::Edit
        };
        self.start_edit(mode, text, false);
        self.done(cx);
    }

    /// Commits the cell being edited, as Ctrl+Enter does. Returns false when
    /// the text cannot be entered, such as a broken formula.
    pub fn commit_edit(&mut self, cx: &mut Context<Self>) -> bool {
        let ok = self.finish_edit(cx);
        self.done(cx);
        ok
    }

    pub fn undo(&mut self, cx: &mut Context<Self>) {
        if self.edit.take().is_some() {
            self.message = None;
        } else if self.book.undo() {
            self.after_book_change(cx);
        }
        self.done(cx);
    }

    pub fn redo(&mut self, cx: &mut Context<Self>) {
        if self.edit.is_none() && self.book.redo() {
            self.after_book_change(cx);
        }
        self.done(cx);
    }

    pub fn copy(&mut self, cx: &mut Context<Self>) {
        self.copy_or_cut(false, cx);
    }

    pub fn cut(&mut self, cx: &mut Context<Self>) {
        self.copy_or_cut(true, cx);
    }

    pub fn paste(&mut self, cx: &mut Context<Self>) {
        let text = cx.read_from_clipboard().and_then(|i| i.text());
        if let Some(e) = &mut self.edit {
            if let Some(t) = text {
                e.line.insert(&t);
                e.point = None;
            }
            return self.done(cx);
        }
        let Some(text) = text else { return };
        let dest = self.sel.rect();
        let same = |a: &str, b: &str| a.replace("\r\n", "\n") == b.replace("\r\n", "\n");
        let result = match &self.clip {
            Some(clip) if same(&clip.text, &text) => {
                let clip = clip.clone();
                if clip.cut {
                    self.clip = None;
                }
                self.book.paste_clip(self.sheet, &clip, dest)
            }
            _ => self.book.paste_text(self.sheet, &text, dest),
        };
        match result {
            Ok(area) => {
                self.sel.select_rect(area);
                self.sel.active = area.top_left();
                self.message = None;
            }
            Err(e) => self.message = Some(short_message(&e)),
        }
        self.after_book_change(cx);
        self.done(cx);
    }

    pub fn toggle_bold(&mut self, cx: &mut Context<Self>) {
        let bold = !self.book.cell_style(self.sheet, self.sel.active).bold;
        self.format(cx, "Bold", move |s| s.bold = bold);
    }

    pub fn toggle_italic(&mut self, cx: &mut Context<Self>) {
        let italic = !self.book.cell_style(self.sheet, self.sel.active).italic;
        self.format(cx, "Italic", move |s| s.italic = italic);
    }

    /// Sets an Excel number format code, such as `0.00` or `m/d/yyyy`.
    pub fn set_number_format(&mut self, code: &str, cx: &mut Context<Self>) {
        let code = code.to_owned();
        self.format(cx, "Number format", move |s| s.number_format = code.clone());
    }

    /// Changes the style of the selected cells, as one undo step.
    pub fn format_selection(
        &mut self,
        label: &str,
        change: impl Fn(&mut Style),
        cx: &mut Context<Self>,
    ) {
        self.format(cx, label, change);
    }

    /// Draws or removes borders of the selection; see
    /// [`Book::set_borders`].
    pub fn set_borders(
        &mut self,
        edges: BorderEdges,
        line: Option<Border>,
        cx: &mut Context<Self>,
    ) {
        self.formatting(cx, |book, sheet, r| book.set_borders(sheet, r, edges, line));
    }

    /// AutoSum: one cell gets a proposed SUM to confirm with Enter; a range
    /// gets totals.
    pub fn auto_sum(&mut self, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        if self.sel.is_cell() {
            let text = self.book.autosum_formula(self.sheet, self.sel.active);
            let mut line = LineEdit::new(text.clone());
            // Select the proposed range so typing or pointing replaces it.
            if let (Some(open), Some(close)) = (text.find('('), text.rfind(')')) {
                line.sel = open + 1..close;
            }
            self.edit = Some(Editing {
                target: Target::Cell(self.sel.active),
                line,
                mode: Mode::Enter,
                in_bar: false,
                point: None,
            });
        } else {
            match self.book.autosum_rect(self.sheet, self.sel.rect()) {
                Ok(_) => self.after_book_change(cx),
                Err(e) => self.message = Some(short_message(&e)),
            }
        }
        self.done(cx);
    }

    pub fn insert_rows(&mut self, cx: &mut Context<Self>) {
        let r = self.sel.rect();
        self.structural(cx, |b, s| b.insert(s, Axis::Rows, r.top, r.rows()));
    }

    pub fn delete_rows(&mut self, cx: &mut Context<Self>) {
        let r = self.sel.rect();
        self.structural(cx, |b, s| b.delete(s, Axis::Rows, r.top, r.rows()));
    }

    pub fn insert_cols(&mut self, cx: &mut Context<Self>) {
        let r = self.sel.rect();
        self.structural(cx, |b, s| b.insert(s, Axis::Cols, r.left, r.cols()));
    }

    pub fn delete_cols(&mut self, cx: &mut Context<Self>) {
        let r = self.sel.rect();
        self.structural(cx, |b, s| b.delete(s, Axis::Cols, r.left, r.cols()));
    }

    pub fn add_sheet(&mut self, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        match self.book.add_sheet() {
            Ok(i) => {
                self.after_book_change(cx);
                self.set_sheet(i, cx);
            }
            Err(e) => self.message = Some(e.to_string()),
        }
        self.done(cx);
    }

    pub fn set_sheet(&mut self, sheet: usize, cx: &mut Context<Self>) {
        if sheet >= self.book.sheet_count() || sheet == self.sheet {
            return;
        }
        if !self.finish_edit(cx) {
            return;
        }
        self.save_place();
        self.reveal = None;
        self.sheet = sheet;
        let p = self.places.get(sheet).copied().unwrap_or_default();
        self.sel = p.sel;
        self.top = p.top;
        self.left = p.left;
        self.done(cx);
    }

    /// Starts renaming a sheet in its tab.
    pub fn rename_sheet(&mut self, sheet: usize, cx: &mut Context<Self>) {
        let Some(name) = self.book.sheet(sheet).map(|s| s.name.clone()) else {
            return;
        };
        if !self.finish_edit(cx) {
            return;
        }
        let mut line = LineEdit::new(name);
        line.select_all();
        self.edit = Some(Editing {
            target: Target::SheetName(sheet),
            line,
            mode: Mode::Edit,
            in_bar: false,
            point: None,
        });
        self.done(cx);
    }

    fn save_place(&mut self) {
        if self.places.len() < self.book.sheet_count() {
            self.places
                .resize(self.book.sheet_count(), Place::default());
        }
        if let Some(p) = self.places.get_mut(self.sheet) {
            *p = Place {
                sel: self.sel,
                top: self.top,
                left: self.left,
            };
        }
    }

    fn after_book_change(&mut self, cx: &mut Context<Self>) {
        let count = self.book.sheet_count();
        self.places.resize(count, Place::default());
        if self.sheet >= count {
            self.sheet = count - 1;
            let p = self.places[self.sheet];
            self.sel = p.sel;
            self.top = p.top;
            self.left = p.left;
        }
        if let Some(Editing {
            target: Target::SheetName(i),
            ..
        }) = self.edit
            && i >= count
        {
            self.edit = None;
        }
        self.heights = RowHeights::default();
        cx.emit(SheetEvent::Changed);
        cx.notify();
    }

    /// Emits a selection event when needed and redraws.
    pub(crate) fn done(&mut self, cx: &mut Context<Self>) {
        let now = (self.sheet, self.sel);
        if now != self.notified {
            self.notified = now;
            cx.emit(SheetEvent::SelectionChanged);
        }
        cx.notify();
    }

    fn format(&mut self, cx: &mut Context<Self>, label: &str, f: impl Fn(&mut Style)) {
        self.formatting(cx, |book, sheet, r| book.format_range(sheet, r, label, f));
    }

    fn formatting(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Book, usize, Rect) -> Result<(), BookError>,
    ) {
        if !self.finish_edit(cx) {
            return;
        }
        if let Err(e) = f(&mut self.book, self.sheet, self.sel.rect()) {
            self.message = Some(short_message(&e));
        }
        self.after_book_change(cx);
        self.done(cx);
    }

    fn structural(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Book, usize) -> Result<(), ed_model::sheet_ops::SheetError>,
    ) {
        if !self.finish_edit(cx) {
            return;
        }
        match f(&mut self.book, self.sheet) {
            Ok(()) => {
                self.clip = None;
                self.message = None;
            }
            Err(e) => self.message = Some(e.to_string()),
        }
        self.after_book_change(cx);
        self.done(cx);
    }

    fn copy_or_cut(&mut self, cut: bool, cx: &mut Context<Self>) {
        if let Some(e) = &mut self.edit {
            let text = e.line.selected().to_owned();
            if !text.is_empty() {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                if cut {
                    e.line.insert("");
                }
            }
            return self.done(cx);
        }
        let clip = copy(&self.book, self.sheet, self.sel.rect(), cut);
        cx.write_to_clipboard(ClipboardItem::new_string(clip.text.clone()));
        self.clip = Some(clip);
        self.done(cx);
    }

    /// Starts editing the active cell: `text` replaces it when given,
    /// otherwise its content is edited.
    pub(crate) fn start_edit(&mut self, mode: Mode, text: Option<&str>, in_bar: bool) {
        let at = self.sel.active;
        let text = text.map_or_else(|| self.book.edit_text(self.sheet, at), str::to_owned);
        self.edit = Some(Editing {
            target: Target::Cell(at),
            line: LineEdit::new(text),
            mode,
            in_bar,
            point: None,
        });
        self.message = None;
        self.scroll_to(at);
    }

    /// Commits the edit, if any. Returns false when it cannot be committed,
    /// such as a formula with a syntax error: editing goes on.
    pub(crate) fn finish_edit(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(edit) = self.edit.take() else {
            return true;
        };
        let result = match edit.target {
            Target::Cell(at) => self.enter_text(at, &edit.line.text),
            Target::SheetName(i) => {
                let name = edit.line.text.trim();
                let same = self.book.sheet(i).is_some_and(|s| s.name == name);
                if same {
                    Ok(())
                } else {
                    self.book.rename_sheet(i, name).map_err(BookError::Sheet)
                }
            }
        };
        match result {
            Ok(()) => {
                self.message = None;
                if matches!(edit.target, Target::Cell(_))
                    && self.clip.as_ref().is_some_and(|c| !c.cut)
                {
                    self.clip = None;
                }
                self.after_book_change(cx);
                true
            }
            Err(e) => {
                let mut edit = edit;
                if let BookError::Entry(EntryError::Formula { position, .. }) = &e {
                    edit.line.move_to(*position);
                }
                edit.point = None;
                self.message = Some(short_message(&e));
                self.edit = Some(edit);
                cx.notify();
                false
            }
        }
    }

    /// Enters text, closing parentheses left open as Excel does.
    fn enter_text(&mut self, at: CellRef, text: &str) -> Result<(), BookError> {
        let first = self.book.enter(self.sheet, at, text);
        if let Err(BookError::Entry(EntryError::Formula { .. })) = &first {
            let open = text.matches('(').count();
            let close = text.matches(')').count();
            if open > close {
                let fixed = format!("{text}{}", ")".repeat(open - close));
                if self.book.enter(self.sheet, at, &fixed).is_ok() {
                    return Ok(());
                }
            }
        }
        first
    }

    pub(crate) fn cancel_edit(&mut self) {
        self.edit = None;
        self.message = None;
    }

    // Navigation

    fn rows_on_screen(&self) -> u32 {
        self.layout.as_ref().map_or(20, |l| l.full_rows.max(1))
    }

    /// Scrolls so that `at` is on screen.
    pub(crate) fn scroll_to(&mut self, at: CellRef) {
        if at.row < self.top {
            self.top = at.row;
        }
        self.reveal = Some(at.row);
        if at.col < self.left {
            self.left = at.col;
            return;
        }
        // Before the first frame, assume a typical width.
        let avail = self.layout.as_ref().map_or(1000.0, |l| l.cells_width());
        let mut used = 0.0;
        let mut c = self.left;
        while c < at.col && used <= avail {
            used += self.col_px(c);
            c += 1;
        }
        if used + self.col_px(at.col) > avail {
            // Fit as many columns as possible ending with `at`.
            let mut left = at.col;
            let mut used = self.col_px(at.col);
            while left > 0 && used + self.col_px(left - 1) <= avail {
                left -= 1;
                used += self.col_px(left);
            }
            self.left = left;
        }
    }

    pub(crate) fn col_px(&self, col: u32) -> f32 {
        if let Some((c, w)) = self.resize_width
            && c == col
        {
            return w;
        }
        let chars = self
            .book
            .sheet(self.sheet)
            .and_then(|s| s.col_widths.get(&col).copied())
            .unwrap_or(DEFAULT_WIDTH);
        width_px(chars)
    }

    fn moved(&mut self, extend: bool, cx: &mut Context<Self>) {
        let at = if extend {
            self.sel.corner
        } else {
            self.sel.active
        };
        self.scroll_to(at);
        self.done(cx);
    }

    fn arrow(&mut self, dir: Dir, ctrl: bool, extend: bool, cx: &mut Context<Self>) {
        if let Some(e) = &mut self.edit {
            let caret_moves = e.mode == Mode::Edit || matches!(e.target, Target::SheetName(_));
            if caret_moves {
                match dir {
                    Dir::Left => e.line.left(extend, ctrl),
                    Dir::Right => e.line.right(extend, ctrl),
                    Dir::Up | Dir::Down => {}
                }
                e.point = None;
                return self.done(cx);
            }
            if !self.finish_edit(cx) {
                return;
            }
        }
        let cells = &self.book.sheet(self.sheet).map(|s| &s.cells);
        if let Some(cells) = cells {
            self.sel.arrow(cells, dir, ctrl, extend);
        }
        self.moved(extend, cx);
    }

    fn advance(&mut self, dir: Dir, cx: &mut Context<Self>) {
        let renaming = matches!(
            self.edit.as_ref().map(|e| e.target),
            Some(Target::SheetName(_))
        );
        if !self.finish_edit(cx) {
            return;
        }
        if !renaming {
            self.sel.advance(dir);
        }
        self.moved(false, cx);
    }

    fn page(&mut self, down: bool, extend: bool, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let rows = self.rows_on_screen();
        self.sel.page(down, rows, extend);
        self.top = if down {
            (self.top + rows).min(MAX_ROWS - rows.min(MAX_ROWS))
        } else {
            self.top.saturating_sub(rows)
        };
        self.moved(extend, cx);
    }

    fn line_edge(&mut self, end: bool, extend: bool, cx: &mut Context<Self>) {
        if let Some(e) = &mut self.edit {
            let at = if end { e.line.text.len() } else { 0 };
            e.line.go(at, extend);
            return self.done(cx);
        }
        if !end {
            let to = CellRef {
                row: if extend {
                    self.sel.corner.row
                } else {
                    self.sel.active.row
                },
                col: 0,
            };
            self.sel.go(to, extend);
            self.moved(extend, cx);
        }
    }

    fn doc_edge(&mut self, end: bool, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let to = if end {
            self.book
                .sheet(self.sheet)
                .map_or(CellRef { row: 0, col: 0 }, |s| last_cell(&s.cells))
        } else {
            CellRef { row: 0, col: 0 }
        };
        self.sel = Selection::at(to);
        self.moved(false, cx);
    }

    fn delete_key(&mut self, cx: &mut Context<Self>) {
        if let Some(e) = &mut self.edit {
            e.line.delete();
            e.point = None;
            return self.done(cx);
        }
        if let Err(e) = self.book.clear(self.sheet, self.sel.rect()) {
            self.message = Some(short_message(&e));
        }
        self.after_book_change(cx);
        self.done(cx);
    }

    fn backspace(&mut self, cx: &mut Context<Self>) {
        if let Some(e) = &mut self.edit {
            e.line.backspace();
            e.point = None;
            return self.done(cx);
        }
        // As in Excel: clear the active cell and start typing into it.
        self.start_edit(Mode::Enter, Some(""), false);
        self.done(cx);
    }

    fn f2(&mut self, cx: &mut Context<Self>) {
        match &mut self.edit {
            Some(e) => {
                e.mode = match e.mode {
                    Mode::Enter => Mode::Edit,
                    Mode::Edit => Mode::Enter,
                }
            }
            None => self.start_edit(Mode::Edit, None, false),
        }
        self.done(cx);
    }

    fn escape(&mut self, cx: &mut Context<Self>) {
        if self.edit.is_some() {
            self.cancel_edit();
        } else {
            self.clip = None;
            self.message = None;
        }
        self.done(cx);
    }

    fn select_all(&mut self, cx: &mut Context<Self>) {
        if let Some(e) = &mut self.edit {
            e.line.select_all();
            return self.done(cx);
        }
        if let Some(s) = self.book.sheet(self.sheet) {
            self.sel.select_all(&s.cells);
        }
        self.done(cx);
    }

    // Mouse

    pub(crate) fn hit(&self, pos: Point<Pixels>) -> Hit {
        let Some(l) = &self.layout else {
            return Hit::Outside;
        };
        let local = pos - l.bounds.origin;
        let (x, y) = (f32::from(local.x), f32::from(local.y));
        if x < 0.0
            || y < 0.0
            || x > f32::from(l.bounds.size.width)
            || y > f32::from(l.bounds.size.height)
        {
            return Hit::Outside;
        }
        if y < HEADER_H {
            if x < l.header_w {
                return Hit::Corner;
            }
            for &(col, cx, w) in &l.cols {
                if (x - (cx + w)).abs() <= 3.0 {
                    return Hit::ColBorder(col);
                }
            }
            return Hit::Col(l.col_at(x));
        }
        let row = l.row_at(y);
        if x < l.header_w {
            return Hit::Row(row);
        }
        Hit::Cell(CellRef {
            row,
            col: l.col_at(x),
        })
    }

    /// The cell under `pos`, clamped to the grid, scrolling one step when
    /// the pointer is past an edge during a drag.
    fn cell_toward(&mut self, pos: Point<Pixels>) -> CellRef {
        let Some(l) = &self.layout else {
            return self.sel.corner;
        };
        let local = pos - l.bounds.origin;
        let (x, y) = (f32::from(local.x), f32::from(local.y));
        let (w, h) = (
            f32::from(l.bounds.size.width),
            f32::from(l.bounds.size.height),
        );
        let mut row = l.row_at(y.clamp(HEADER_H, h - 1.0));
        let mut col = l.col_at(x.clamp(l.header_w, w - 1.0));
        let (last_row, last_col) = (l.last_full_row(), l.last_full_col());
        if y >= h && last_row + 1 < MAX_ROWS {
            self.top += 1;
            row = last_row + 1;
        } else if y < HEADER_H && self.top > 0 {
            self.top -= 1;
            row = self.top;
        }
        if x >= w && last_col + 1 < MAX_COLS {
            self.left += 1;
            col = last_col + 1;
        } else if x < l.header_w && self.left > 0 {
            self.left -= 1;
            col = self.left;
        }
        CellRef { row, col }
    }

    pub(crate) fn mouse_down(
        &mut self,
        e: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        if e.button != MouseButton::Left {
            return;
        }
        let hit = self.hit(e.position);
        if let Hit::Cell(at) = hit
            && let Some(edit) = &mut self.edit
            && edit.target == Target::Cell(at)
            && !edit.in_bar
        {
            // A click in the cell being edited moves the caret.
            if let Some((line, origin)) = &self.caret_line {
                let i = line.closest_index_for_x(e.position.x - origin.x);
                edit.line.go(i, e.modifiers.shift);
                edit.mode = Mode::Edit;
                edit.point = None;
            }
            return self.done(cx);
        }
        if let Hit::Cell(at) = hit
            && self.try_point(at, e.modifiers.shift)
        {
            self.drag = Drag::Point;
            return self.done(cx);
        }
        if matches!(hit, Hit::Outside) {
            return;
        }
        if let Hit::ColBorder(col) = hit {
            if e.click_count >= 2 {
                self.autofit(col, window, cx);
            } else {
                self.drag = Drag::Resize {
                    col,
                    start_x: f32::from(e.position.x),
                    start_w: self.col_px(col),
                };
                self.resize_width = Some((col, self.col_px(col)));
            }
            return cx.notify();
        }
        if !self.finish_edit(cx) {
            return;
        }
        let shift = e.modifiers.shift;
        match hit {
            Hit::Cell(at) => {
                if e.click_count >= 2 && !shift {
                    self.sel = Selection::at(at);
                    self.start_edit(Mode::Edit, None, false);
                    self.drag = Drag::None;
                } else {
                    self.sel.go(at, shift);
                    self.drag = Drag::Cells;
                }
            }
            Hit::Col(col) => {
                let from = if shift { self.sel.anchor.col } else { col };
                self.select_cols(from, col);
                self.drag = Drag::Cols;
            }
            Hit::Row(row) => {
                let from = if shift { self.sel.anchor.row } else { row };
                self.select_rows(from, row);
                self.drag = Drag::Rows;
            }
            Hit::Corner => self.sel.select_rect(Rect::whole_sheet()),
            Hit::ColBorder(_) | Hit::Outside => {}
        }
        self.done(cx);
    }

    fn select_cols(&mut self, from: u32, to: u32) {
        let active = CellRef {
            row: self.top,
            col: from,
        };
        self.sel = Selection {
            active,
            anchor: CellRef { row: 0, col: from },
            corner: CellRef {
                row: MAX_ROWS - 1,
                col: to,
            },
        };
    }

    fn select_rows(&mut self, from: u32, to: u32) {
        self.sel = Selection {
            active: CellRef {
                row: from,
                col: self.left,
            },
            anchor: CellRef { row: from, col: 0 },
            corner: CellRef {
                row: to,
                col: MAX_COLS - 1,
            },
        };
    }

    /// Clicking a cell while typing a formula inserts its reference.
    fn try_point(&mut self, at: CellRef, extend: bool) -> bool {
        let Some(e) = &mut self.edit else {
            return false;
        };
        if !matches!(e.target, Target::Cell(_)) || !e.line.text.starts_with('=') {
            return false;
        }
        let name = Rect::cell(at).name();
        match &e.point {
            Some((range, anchor)) => {
                let range = range.clone();
                let anchor = if extend { *anchor } else { at };
                let name = Rect::spanning(anchor, at).name();
                e.line.replace(range.clone(), &name);
                e.point = Some((range.start..range.start + name.len(), anchor));
                true
            }
            None => {
                let before = e.line.text[..e.line.sel.start].trim_end();
                let open = before.ends_with([
                    '=', '(', ',', '+', '-', '*', '/', '^', '&', '<', '>', ':', ';',
                ]);
                if !open {
                    return false;
                }
                let start = e.line.sel.start;
                e.line.insert(&name);
                e.point = Some((start..start + name.len(), at));
                true
            }
        }
    }

    pub(crate) fn mouse_move(&mut self, pos: Point<Pixels>, pressed: bool, cx: &mut Context<Self>) {
        if !pressed {
            if self.drag != Drag::None {
                self.mouse_up(cx);
            }
            return;
        }
        match self.drag {
            Drag::None => {}
            Drag::Cells => {
                let at = self.cell_toward(pos);
                if at != self.sel.corner {
                    self.sel.corner = at;
                    self.done(cx);
                }
            }
            Drag::Point => {
                let at = self.cell_toward(pos);
                if let Some(e) = &mut self.edit
                    && let Some((range, anchor)) = e.point.clone()
                {
                    let name = Rect::spanning(anchor, at).name();
                    e.line.replace(range.clone(), &name);
                    e.point = Some((range.start..range.start + name.len(), anchor));
                    self.done(cx);
                }
            }
            Drag::Rows => {
                let at = self.cell_toward(pos);
                self.sel.corner = CellRef {
                    row: at.row,
                    col: MAX_COLS - 1,
                };
                self.done(cx);
            }
            Drag::Cols => {
                let at = self.cell_toward(pos);
                self.sel.corner = CellRef {
                    row: MAX_ROWS - 1,
                    col: at.col,
                };
                self.done(cx);
            }
            Drag::Resize {
                col,
                start_x,
                start_w,
            } => {
                let w = (start_w + f32::from(pos.x) - start_x).clamp(0.0, width_px(255.0));
                self.resize_width = Some((col, w));
                cx.notify();
            }
            Drag::Bar => {
                if let (Some(e), Some((line, origin))) = (&mut self.edit, &self.bar_line) {
                    let i = line.closest_index_for_x(pos.x - origin.x);
                    e.line.select_to(i);
                    cx.notify();
                }
            }
        }
    }

    pub(crate) fn mouse_up(&mut self, cx: &mut Context<Self>) {
        if let Drag::Resize { col, .. } = self.drag
            && let Some((_, w)) = self.resize_width.take()
        {
            let chars = width_chars(w);
            let width = ((chars - DEFAULT_WIDTH).abs() > 0.005).then_some(chars);
            let _ = self.book.set_col_width(self.sheet, col, width);
            self.after_book_change(cx);
        }
        self.drag = Drag::None;
        cx.notify();
    }

    /// Double click on a column border: width to fit the widest content.
    fn autofit(&mut self, col: u32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sheet) = self.book.sheet(self.sheet) else {
            return;
        };
        let cells: Vec<CellRef> = sheet
            .cells
            .keys()
            .filter(|p| p.col == col)
            .take(10_000)
            .copied()
            .collect();
        let mut widest = 0.0f32;
        for at in cells {
            let shown = self.book.shown(self.sheet, at);
            let style = self.book.cell_style(self.sheet, at);
            if let Some(text) = shown.text.filter(|t| !t.is_empty()) {
                let line = self
                    .cell_font(window, style)
                    .shape(window, &text, theme::TEXT);
                widest = widest.max(f32::from(line.width));
            }
        }
        let width = (widest > 0.0).then(|| width_chars(widest + 8.0).min(255.0));
        let _ = self.book.set_col_width(self.sheet, col, width);
        self.after_book_change(cx);
    }

    pub(crate) fn scroll(&mut self, delta: Point<Pixels>, shift: bool, cx: &mut Context<Self>) {
        let (mut dx, mut dy) = (f32::from(delta.x), f32::from(delta.y));
        if shift && dx == 0.0 {
            dx = dy;
            dy = 0.0;
        }
        self.scroll_rest.y -= dy;
        self.scroll_rest.x -= dx;
        while self.scroll_rest.y >= ROW_H {
            self.scroll_rest.y -= ROW_H;
            self.top = (self.top + 1).min(MAX_ROWS - 1);
        }
        while self.scroll_rest.y <= -ROW_H {
            self.scroll_rest.y += ROW_H;
            self.top = self.top.saturating_sub(1);
        }
        loop {
            let w = self.col_px(self.left).max(16.0);
            if self.scroll_rest.x >= w {
                self.scroll_rest.x -= w;
                self.left = (self.left + 1).min(MAX_COLS - 1);
            } else if self.scroll_rest.x <= -w {
                self.scroll_rest.x += w;
                if self.left == 0 {
                    self.scroll_rest.x = 0.0;
                    break;
                }
                self.left -= 1;
            } else {
                break;
            }
        }
        if self.top == 0 && self.scroll_rest.y < 0.0 {
            self.scroll_rest.y = 0.0;
        }
        cx.notify();
    }

    pub(crate) fn bar_mouse_down(
        &mut self,
        pos: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        if self
            .edit
            .as_ref()
            .is_none_or(|e| !matches!(e.target, Target::Cell(_)))
        {
            if !self.finish_edit(cx) {
                return;
            }
            self.start_edit(Mode::Edit, None, true);
        }
        if let Some(e) = &mut self.edit {
            e.in_bar = true;
            e.mode = Mode::Edit;
            e.point = None;
            if let Some((line, origin)) = &self.bar_line {
                let i = line.closest_index_for_x(pos.x - origin.x);
                e.line.move_to(i);
            }
        }
        self.drag = Drag::Bar;
        cx.notify();
    }

    fn tab_mouse_down(
        &mut self,
        sheet: usize,
        e: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        if self
            .edit
            .as_ref()
            .is_some_and(|ed| ed.target == Target::SheetName(sheet))
        {
            return;
        }
        if e.click_count >= 2 {
            self.set_sheet(sheet, cx);
            self.rename_sheet(sheet, cx);
        } else {
            self.set_sheet(sheet, cx);
        }
    }

    // Text input

    fn input_line(&mut self) -> Option<&mut LineEdit> {
        self.edit.as_mut().map(|e| &mut e.line)
    }

    /// Typing while not editing starts an entry in the active cell.
    fn typing_target(&mut self) -> &mut Editing {
        if self.edit.is_none() {
            self.clip = self.clip.take().filter(|c| c.cut);
            self.start_edit(Mode::Enter, Some(""), false);
        }
        self.edit.as_mut().expect("editing was just started")
    }

    fn render_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let name = if matches!(self.drag, Drag::Cells) && !self.sel.is_cell() {
            let r = self.sel.rect();
            format!("{}R x {}C", r.rows(), r.cols())
        } else {
            crate::nav::cell_name(self.sel.active)
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(BAR_H))
            .border_b_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::SURFACE))
            .child(
                div()
                    .flex_none()
                    .w(px(96.))
                    .h_full()
                    .flex()
                    .items_center()
                    .px_2()
                    .border_r_1()
                    .border_color(rgb(theme::BORDER))
                    .child(name),
            )
            .child(
                div()
                    .flex_none()
                    .px_3()
                    .italic()
                    .text_color(rgb(theme::MUTED))
                    .child("fx"),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .border_l_1()
                    .border_color(rgb(theme::BORDER))
                    .child(BarElement { view: cx.entity() }),
            )
    }

    fn render_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.book.sheet_count();
        let tabs = (0..count).map(|i| {
            let name = self
                .book
                .sheet(i)
                .map(|s| s.name.clone())
                .unwrap_or_default();
            let active = i == self.sheet;
            let renaming = self
                .edit
                .as_ref()
                .is_some_and(|e| e.target == Target::SheetName(i));
            let tab = div()
                .id(("sheet-tab", i))
                .flex()
                .items_center()
                .h_full()
                .px_3()
                .border_b_2()
                .border_color(rgb(if active { theme::EXCEL } else { theme::RIBBON }))
                .when(active, |d| {
                    d.bg(rgb(theme::SURFACE))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(theme::EXCEL))
                })
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                        this.tab_mouse_down(i, e, window, cx)
                    }),
                );
            if renaming {
                tab.child(
                    div()
                        .w(px(120.))
                        .h(px(20.))
                        .child(TabEditElement { view: cx.entity() }),
                )
            } else {
                tab.child(name)
            }
        });
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(TABS_H))
            .px_2()
            .gap_1()
            .bg(rgb(theme::RIBBON))
            .border_t_1()
            .border_color(rgb(theme::BORDER))
            .children(tabs)
            .child(
                div()
                    .id("add-sheet")
                    .px_2()
                    .text_size(px(16.))
                    .text_color(rgb(theme::MUTED))
                    .cursor_pointer()
                    .hover(|s| s.text_color(rgb(theme::EXCEL)))
                    .child("+")
                    .on_click(cx.listener(|this, _, _, cx| this.add_sheet(cx))),
            )
    }
}

/// One line for the message under the formula bar.
fn short_message(e: &BookError) -> String {
    let s = e.to_string();
    match s.split_once(" at byte ") {
        Some((head, _)) => head.to_owned(),
        None => s,
    }
}

impl Render for SheetView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Set again by whichever element paints the caret this frame.
        self.caret_line = None;
        let message = self.message.clone();
        div()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .font_family("Segoe UI")
            .text_size(px(13.))
            .text_color(rgb(theme::TEXT))
            .bg(rgb(theme::SURFACE))
            .on_action(cx.listener(|v, _: &MoveUp, _, cx| v.arrow(Dir::Up, false, false, cx)))
            .on_action(cx.listener(|v, _: &MoveDown, _, cx| v.arrow(Dir::Down, false, false, cx)))
            .on_action(cx.listener(|v, _: &MoveLeft, _, cx| v.arrow(Dir::Left, false, false, cx)))
            .on_action(cx.listener(|v, _: &MoveRight, _, cx| v.arrow(Dir::Right, false, false, cx)))
            .on_action(cx.listener(|v, _: &SelectUp, _, cx| v.arrow(Dir::Up, false, true, cx)))
            .on_action(cx.listener(|v, _: &SelectDown, _, cx| v.arrow(Dir::Down, false, true, cx)))
            .on_action(cx.listener(|v, _: &SelectLeft, _, cx| v.arrow(Dir::Left, false, true, cx)))
            .on_action(
                cx.listener(|v, _: &SelectRight, _, cx| v.arrow(Dir::Right, false, true, cx)),
            )
            .on_action(cx.listener(|v, _: &JumpUp, _, cx| v.arrow(Dir::Up, true, false, cx)))
            .on_action(cx.listener(|v, _: &JumpDown, _, cx| v.arrow(Dir::Down, true, false, cx)))
            .on_action(cx.listener(|v, _: &JumpLeft, _, cx| v.arrow(Dir::Left, true, false, cx)))
            .on_action(cx.listener(|v, _: &JumpRight, _, cx| v.arrow(Dir::Right, true, false, cx)))
            .on_action(cx.listener(|v, _: &SelectJumpUp, _, cx| v.arrow(Dir::Up, true, true, cx)))
            .on_action(
                cx.listener(|v, _: &SelectJumpDown, _, cx| v.arrow(Dir::Down, true, true, cx)),
            )
            .on_action(
                cx.listener(|v, _: &SelectJumpLeft, _, cx| v.arrow(Dir::Left, true, true, cx)),
            )
            .on_action(
                cx.listener(|v, _: &SelectJumpRight, _, cx| v.arrow(Dir::Right, true, true, cx)),
            )
            .on_action(cx.listener(|v, _: &Home, _, cx| v.line_edge(false, false, cx)))
            .on_action(cx.listener(|v, _: &SelectHome, _, cx| v.line_edge(false, true, cx)))
            .on_action(cx.listener(|v, _: &End, _, cx| v.line_edge(true, false, cx)))
            .on_action(cx.listener(|v, _: &SelectEnd, _, cx| v.line_edge(true, true, cx)))
            .on_action(cx.listener(|v, _: &DocStart, _, cx| v.doc_edge(false, cx)))
            .on_action(cx.listener(|v, _: &DocEnd, _, cx| v.doc_edge(true, cx)))
            .on_action(cx.listener(|v, _: &PageUp, _, cx| v.page(false, false, cx)))
            .on_action(cx.listener(|v, _: &PageDown, _, cx| v.page(true, false, cx)))
            .on_action(cx.listener(|v, _: &SelectPageUp, _, cx| v.page(false, true, cx)))
            .on_action(cx.listener(|v, _: &SelectPageDown, _, cx| v.page(true, true, cx)))
            .on_action(cx.listener(|v, _: &Enter, _, cx| v.advance(Dir::Down, cx)))
            .on_action(cx.listener(|v, _: &ShiftEnter, _, cx| v.advance(Dir::Up, cx)))
            .on_action(cx.listener(|v, _: &CtrlEnter, _, cx| {
                v.finish_edit(cx);
                v.done(cx)
            }))
            .on_action(cx.listener(|v, _: &Tab, _, cx| v.advance(Dir::Right, cx)))
            .on_action(cx.listener(|v, _: &ShiftTab, _, cx| v.advance(Dir::Left, cx)))
            .on_action(cx.listener(|v, _: &Escape, _, cx| v.escape(cx)))
            .on_action(cx.listener(|v, _: &Delete, _, cx| v.delete_key(cx)))
            .on_action(cx.listener(|v, _: &Backspace, _, cx| v.backspace(cx)))
            .on_action(cx.listener(|v, _: &EditCell, _, cx| v.f2(cx)))
            .on_action(cx.listener(|v, _: &SelectAll, _, cx| v.select_all(cx)))
            .on_action(cx.listener(|v, _: &Copy, _, cx| v.copy(cx)))
            .on_action(cx.listener(|v, _: &Cut, _, cx| v.cut(cx)))
            .on_action(cx.listener(|v, _: &Paste, _, cx| v.paste(cx)))
            .on_action(cx.listener(|v, _: &Undo, _, cx| v.undo(cx)))
            .on_action(cx.listener(|v, _: &Redo, _, cx| v.redo(cx)))
            .on_action(cx.listener(|v, _: &Bold, _, cx| v.toggle_bold(cx)))
            .on_action(cx.listener(|v, _: &Italic, _, cx| v.toggle_italic(cx)))
            .on_action(cx.listener(|v, _: &AutoSum, _, cx| v.auto_sum(cx)))
            .child(self.render_bar(cx))
            .when_some(message, |d, m| {
                d.child(
                    div()
                        .flex_none()
                        .px_3()
                        .py_0p5()
                        .bg(rgb(0xfde7e9))
                        .text_color(rgb(theme::ERROR))
                        .text_size(px(12.))
                        .child(m),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(GridElement {
                        view: cx.entity(),
                        borders: Vec::new(),
                    }),
            )
            .child(self.render_tabs(cx))
    }
}

impl EntityInputHandler for SheetView {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let line = self.input_line()?;
        let r = line.range_from_utf16(&range);
        *actual = Some(line.range_to_utf16(&r));
        Some(line.text[r].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        match self.input_line() {
            Some(line) => Some(UTF16Selection {
                range: line.range_to_utf16(&line.sel),
                reversed: line.reversed,
            }),
            None => Some(UTF16Selection {
                range: 0..0,
                reversed: false,
            }),
        }
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let line = &self.edit.as_ref()?.line;
        line.marked.as_ref().map(|r| line.range_to_utf16(r))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(line) = self.input_line() {
            line.marked = None;
        }
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let starting = self.edit.is_none();
        let e = self.typing_target();
        let range = if starting { None } else { range };
        e.line.replace_utf16(range, text);
        e.point = None;
        self.done(cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let starting = self.edit.is_none();
        let e = self.typing_target();
        let range = if starting { None } else { range };
        e.line.replace_and_mark(range, text, selected);
        e.point = None;
        self.done(cx);
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: gpui::Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<gpui::Bounds<Pixels>> {
        let line = self.edit.as_ref().map(|e| &e.line);
        match (&self.caret_line, line) {
            (Some((shaped, origin)), Some(line)) => {
                let at = line.range_from_utf16(&range).start;
                let x = shaped.x_for_index(at);
                Some(gpui::Bounds::new(
                    *origin + gpui::point(x, px(0.)),
                    Size {
                        width: px(1.),
                        height: px(ROW_H),
                    },
                ))
            }
            // Not editing yet: the candidate window goes by the active cell.
            _ => {
                let l = self.layout.as_ref()?;
                let b = l.cell_bounds(self.sel.active)?;
                Some(gpui::Bounds::new(
                    b.origin,
                    Size {
                        width: px(1.),
                        height: px(ROW_H),
                    },
                ))
            }
        }
    }

    fn character_index_for_point(
        &mut self,
        at: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let (shaped, origin) = self.caret_line.as_ref()?;
        let i = shaped.closest_index_for_x(at.x - origin.x);
        let line = &self.edit.as_ref()?.line;
        Some(line.to_utf16(i))
    }
}
