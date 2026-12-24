//! The sheet view: formula bar, grid and sheet tabs over a [`Book`].
//! Painting is in `paint.rs`; the logic stays in the book.

use std::ops::Range;

use ed_model::sheet::{Border, CellRef, Frozen, Style};
use ed_model::sheet_ops::{Axis, MAX_COLS, MAX_ROW_HEIGHT, MAX_ROWS};
use gpui::{
    App, Bounds, ClipboardItem, Context, EntityInputHandler, EventEmitter, FocusHandle, Focusable,
    KeyBinding, MouseButton, MouseDownEvent, Pixels, Point, ShapedLine, Size, UTF16Selection,
    Window, actions, div, prelude::*, px, rgb,
};

use crate::book::{Book, BookError, BorderEdges, Stats};
use crate::chart_gallery::Gallery;
use crate::chart_view::Drawings;
use crate::charts::ChartKind;
use crate::clip::{Clip, copy};
use crate::edit::LineEdit;
use crate::entry::EntryError;
use crate::filter::{FilterColumn, Records};
use crate::filter_menu::FilterMenu;
use crate::find_bar::FindBar;
use crate::fonts;
use crate::form::{Form, NextFocus};
use crate::menu::ContextMenu;
use crate::name_box::NameBox;
use crate::nav::{Dir, Rect, Selection};
use crate::objects_type::Key;
use crate::objects_view::Grip;
use crate::paint::{BarElement, GridElement, Layout, MAX_ROW_H, RowHeights, zoomed};
use crate::paste::{PasteSpecial, PasteWhat};
use crate::ranges::lines;
use crate::shape::Merge;
use crate::validate_form::ListMenu;

pub const CONTEXT: &str = "SheetView";
/// The sheet with the panels over it.
const AREA: &str = "SheetArea";

pub(crate) mod theme {
    pub const EXCEL: u32 = 0x107c41;
    pub const SURFACE: u32 = 0xffffff;
    pub const RIBBON: u32 = 0xf5f5f5;
    pub const BORDER: u32 = 0xd4d4d4;
    pub const GRID_LINE: u32 = 0xe1e1e1;
    pub const FREEZE_LINE: u32 = 0x7a7a7a;
    pub const HEADER_TEXT: u32 = 0x444444;
    pub const HEADER_ACTIVE: u32 = 0xcfe8d9;
    pub const TEXT: u32 = 0x242424;
    pub const MUTED: u32 = 0x6b6b6b;
    pub const ERROR: u32 = 0xc42b1c;
    /// The frame around the cells an array formula fills.
    pub const ARRAY: u32 = 0x2f75d6;
    /// Cells with a suggested change.
    pub const PENDING_FILL: u32 = 0xf3eafd;
    /// Rows and columns a proposal takes out.
    pub const GONE_FILL: u32 = 0xfdeaea;
    pub const GONE_LINE: u32 = 0xc4314b;
    /// The corner of a cell with a note.
    pub const NOTE: u32 = 0xd13438;
    pub const COMMENT: u32 = 0x7a3e9d;
    pub const PENDING_BORDER: u32 = 0x8a3ffc;
    pub const PENDING_TEXT: u32 = 0x6929c4;
}

/// Height of the column header row and of every sheet row.
pub(crate) const HEADER_H: f32 = 22.0;
pub(crate) const ROW_H: f32 = 20.0;
const BAR_H: f32 = 30.0;
pub(crate) const TABS_H: f32 = 30.0;
pub use crate::book::DEFAULT_COL_WIDTH as DEFAULT_WIDTH;

/// Column width in pixels from the width in a file: characters of Calibri 11,
/// 7 pixels each, with the padding already in it.
pub fn width_px(chars: f64) -> f32 {
    (chars.max(0.0) * 7.0).round() as f32
}

/// Width in characters from pixels, the inverse of [`width_px`].
pub fn width_chars(px: f32) -> f64 {
    // Files keep 256ths, rounded down.
    (f64::from(px.max(0.0)) / 7.0 * 256.0).floor().min(65_280.0) / 256.0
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
                KeyBinding::new("ctrl-f", Find, Some(AREA)),
                KeyBinding::new("ctrl-h", Replace, Some(AREA)),
                KeyBinding::new("f3", FindNext, Some(AREA)),
                KeyBinding::new("shift-f3", FindBefore, Some(AREA)),
                KeyBinding::new("alt-shift-f1", InsertSheet, Some(CONTEXT)),
            ]);
            crate::field::bind_keys(cx);
            crate::trace_names::bind_keys(cx, CONTEXT);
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
    Find "ctrl-f"; Replace "ctrl-h"; FindNext "f3"; FindBefore "shift-f3";
    FillDown "ctrl-d"; FillRight "ctrl-r"; ToggleFilter "ctrl-shift-l";
    OpenList "alt-down"; EditNote "shift-f2"; AskLink "ctrl-k"; OpenNames "ctrl-f3"; NewTable "ctrl-t"; TotalRow "ctrl-shift-t"; GoTo "f5"; GoToToo "ctrl-g"; InsertChart "alt-f1";
    CheckSpelling "f7"; OpenThesaurus "shift-f7"; SheetBefore "ctrl-pageup"; SheetAfter "ctrl-pagedown"; InsertSheet "shift-f11"; PasteAsk "ctrl-alt-v"; PasteValues "ctrl-shift-v";
}

/// What the user wants with proposals. The numbers are those of the cards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProposalAsk {
    Accept(u64),
    Reject(u64),
    AcceptAll,
    RejectAll,
    /// The user looks at this one now.
    Look(u64),
}

/// What the view tells its parent.
#[derive(Clone, Debug, PartialEq)]
pub enum SheetEvent {
    /// The selection or the sheet shown changed.
    SelectionChanged,
    /// The workbook changed: an edit, undo or redo.
    Changed,
    /// The user wants something with what is proposed.
    Proposal(ProposalAsk),
    /// Someone wants to choose from [`SheetView::chart_tiles`].
    ChartGallery,
    /// Someone wants to move or copy the sheet shown, with
    /// [`SheetView::place_sheet`].
    PlaceSheet,
    /// Someone wants to choose hidden sheets for [`SheetView::show_sheets`].
    HiddenSheets,
    /// Someone wants to choose what to paste, for
    /// [`SheetView::paste_special`].
    PasteSpecial,
    /// Someone wants a pane or dialog of the Review tab.
    Review(crate::proof::ReviewAsk),
    /// Someone wants the list of the selected diagram; a `fresh` one was
    /// just made.
    Diagram { fresh: bool },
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
    /// Every selected range; `rect` is the last one.
    pub ranges: Vec<Rect>,
    pub stats: Stats,
    /// The rows a filter shows, while it leaves some out.
    pub records: Option<Records>,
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
    /// Resizing a row: the row, the pointer's start y and height.
    ResizeRow {
        row: u32,
        start_y: f32,
        start_h: f32,
    },
    Bar,
    /// Dragging the fill handle: what it would fill.
    Fill(Rect),
    /// Dragging the corner of a table: its new cells.
    Table {
        id: u32,
        to: Rect,
    },
    /// Moving, sizing or turning the selected objects: where the pointer
    /// started and how far it went.
    Object {
        grip: Grip,
        from: Point<Pixels>,
        by: Point<Pixels>,
    },
    /// Drawing a new object.
    Pen {
        from: Point<Pixels>,
        to: Point<Pixels>,
    },
    /// Selecting text in a shape.
    Words,
    /// Moving the end of a page in Page Break Preview.
    Page(crate::pages_view::PageDrag),
    /// Pulling the bars that divide the window: which, and where they are,
    /// in pixels from the headings.
    Split {
        across: bool,
        down: bool,
        at: (f32, f32),
    },
}

/// A small button drawn in the grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Button {
    /// Opens the list of a filter column.
    Filter(FilterColumn),
    /// At the corner of the selection, for filling.
    Fill,
    /// At the corner of the table with this id, for its size.
    Table(u32),
    /// At the end of this arrow, for cells on another sheet.
    Trace(usize),
    /// In this cell of a pivot table: folds a group, or chooses items.
    Pivot(CellRef),
    /// Folds or opens a group of rows or columns.
    Group {
        axis: Axis,
        group: ed_model::sheet::LineGroup,
    },
    /// Shows the groups up to a level.
    Level { axis: Axis, level: u8 },
    /// Beside the active cell, for the list it chooses from.
    List,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Place {
    pub sel: Selection,
    /// What else is selected.
    pub more: Vec<Rect>,
    pub top: u32,
    pub left: u32,
    pub parts: crate::split::Parts,
    /// Zoom and bars of the sheet, while another window's are being put in.
    pub screen: Option<(u16, Option<ed_model::sheet::Split>)>,
}

pub(crate) enum Hit {
    /// The bar between columns, the one between rows, or both.
    Bar(bool, bool),
    Corner,
    Col(u32),
    ColBorder(u32),
    Row(u32),
    RowBorder(u32),
    Cell(CellRef),
    Button(Button),
    Drawing(usize, Grip),
    Outside,
}

pub struct SheetView {
    pub(crate) book: Book,
    pub(crate) sheet: usize,
    pub(crate) sel: Selection,
    pub(crate) others: crate::ranges::Others,
    pub(crate) top: u32,
    pub(crate) left: u32,
    pub(crate) places: Vec<Place>,
    pub(crate) tabs: crate::tabs::TabBar,
    pub(crate) scroll_rest: Point<f32>,
    pub(crate) edit: Option<Editing>,
    pub(crate) clip: Option<Clip>,
    /// Of the copy that `clip` is.
    clip_number: u64,
    /// What the format painter puts on the next cells selected.
    painter: Option<Clip>,
    /// Cells shown in a font that is not chosen yet.
    tried_font: Option<(Vec<Rect>, String)>,
    pub(crate) message: Option<String>,
    pub(crate) focus: FocusHandle,
    pub(crate) layout: Option<Layout>,
    pub(crate) drag: Drag,
    /// Width in pixels of the column being resized.
    pub(crate) resize_width: Option<(u32, f32)>,
    /// Height in pixels of the row being resized.
    pub(crate) resize_height: Option<(u32, f32)>,
    /// The right-click menu and where it opened.
    pub(crate) menu: Option<(ContextMenu, Point<Pixels>)>,
    /// The line holding the caret and where it was painted, for the input
    /// method and for clicks.
    pub(crate) caret_line: Option<(ShapedLine, Point<Pixels>)>,
    pub(crate) bar_line: Option<(ShapedLine, Point<Pixels>)>,
    pub(crate) notified: (usize, Selection),
    pub(crate) pending: Vec<PendingCell>,
    /// What waits to be accepted, in a second book.
    pub(crate) proposed: Option<Box<crate::proposals::Proposals>>,
    /// The same while a frame is drawn from that book, and the sheet of the
    /// workbook that shows.
    pub(crate) lent: Option<(Box<crate::proposals::Proposals>, usize)>,
    /// Cells of the last frame that are not as in the workbook.
    pub(crate) tinted: Vec<CellRef>,
    /// Those of rows and columns that would go.
    pub(crate) struck: Vec<CellRef>,
    /// Rows and columns in it that the workbook does not have yet.
    pub(crate) unreal: Vec<Bounds<Pixels>>,
    /// Names of the installed fonts, lower case, once a frame needed them.
    pub(crate) fonts: std::cell::OnceCell<std::collections::HashSet<String>>,
    pub(crate) tiles: crate::table_patterns::Tiles,
    pub(crate) heights: RowHeights,
    /// A row to scroll to in the next frame, which knows the row heights.
    pub(crate) reveal: Option<u32>,
    /// Buttons in the grid and where they are, from the last frame.
    pub(crate) buttons: Vec<(Button, Bounds<Pixels>)>,
    pub(crate) find: Option<FindBar>,
    pub(crate) form: Option<Form>,
    pub(crate) filter_menu: Option<FilterMenu>,
    pub(crate) list: Option<ListMenu>,
    pub(crate) gallery: Option<Gallery>,
    pub(crate) formula_bar: bool,
    /// The next frame zooms to the selection.
    pub(crate) fit_zoom: bool,
    pub(crate) name_box: Option<NameBox>,
    /// The cell with a note the mouse is on.
    pub(crate) hovered: Option<CellRef>,
    /// The cell the mouse button went down on, and when.
    pub(crate) pressed: Option<(CellRef, std::time::Instant)>,
    pub(crate) drawings: Drawings,
    /// Who new notes are by.
    pub(crate) author: String,
    pub(crate) focus_next: NextFocus,
    pub(crate) paper: crate::page_layout::PageView,
    pub(crate) paged: crate::pages_view::PagesShown,
    /// Cells the open dialog is about.
    pub(crate) marks: Vec<Rect>,
    pub(crate) pivots: crate::pivot_view::Pivots,
    pub(crate) groups: crate::outline_view::Groups,
    pub(crate) traces: crate::trace::Traces,
    pub(crate) watches: crate::watch::Watches,
    pub(crate) ignored: crate::proof::Ignored,
    pub(crate) all_notes: bool,
    pub(crate) corrector: Option<crate::proof::Corrector>,
    pub(crate) parts: crate::split::Parts,
    pub(crate) windows: crate::windows::Windows,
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
        let tabs = crate::tabs::TabBar::of(&book);
        SheetView {
            sheet: book.shown_sheet(0),
            book,
            sel: Selection::default(),
            others: Default::default(),
            top: 0,
            left: 0,
            places,
            tabs,
            scroll_rest: Point::default(),
            edit: None,
            clip: None,
            clip_number: 0,
            painter: None,
            tried_font: None,
            message: None,
            focus: cx.focus_handle(),
            layout: None,
            drag: Drag::None,
            resize_width: None,
            resize_height: None,
            menu: None,
            caret_line: None,
            bar_line: None,
            notified: (0, Selection::default()),
            pending: Vec::new(),
            proposed: None,
            lent: None,
            tinted: Vec::new(),
            struck: Vec::new(),
            unreal: Vec::new(),
            fonts: Default::default(),
            tiles: Default::default(),
            heights: RowHeights::default(),
            reveal: None,
            buttons: Vec::new(),
            find: None,
            form: None,
            filter_menu: None,
            list: None,
            gallery: None,
            formula_bar: true,
            fit_zoom: false,
            name_box: None,
            hovered: None,
            pressed: None,
            drawings: Drawings::default(),
            author: String::new(),
            focus_next: None,
            paper: Default::default(),
            paged: Default::default(),
            marks: Vec::new(),
            pivots: Default::default(),
            groups: Default::default(),
            traces: Default::default(),
            watches: Default::default(),
            ignored: Default::default(),
            all_notes: false,
            corrector: None,
            parts: Default::default(),
            windows: Default::default(),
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

    /// Shows another workbook, such as one opened from a file, as it was
    /// when it was saved. A cell being edited, the clipboard mark and suggested
    /// cells belong to the old book and are dropped.
    pub fn set_book(&mut self, book: Book, cx: &mut Context<Self>) {
        self.places = vec![Place::default(); book.sheet_count()];
        self.reveal = None;
        self.sheet = book.shown_sheet(0);
        self.tabs = crate::tabs::TabBar::of(&book);
        self.book = book;
        self.sel = Selection::default();
        self.top = 0;
        self.left = 0;
        self.parts = Default::default();
        self.recall();
        self.scroll_rest = Point::default();
        self.edit = None;
        self.clip = None;
        self.painter = None;
        self.message = None;
        self.drag = Drag::None;
        self.resize_width = None;
        self.resize_height = None;
        self.close_panels();
        self.find = None;
        self.drawings.clear();
        self.pending.clear();
        self.proposed = None;
        self.tinted.clear();
        self.struck.clear();
        self.unreal.clear();
        self.traces.clear();
        self.ignored = Default::default();
        self.groups = Default::default();
        let open = self.watches.open;
        self.watches = Default::default();
        self.watches.open = open;
        self.after_book_change(cx);
        self.reset_windows();
        self.done(cx);
    }

    /// A cell or sheet name is being edited and not entered yet.
    pub fn is_editing(&self) -> bool {
        let typing = self.drawings.objects.typing.as_ref();
        self.edit.is_some()
            || typing.is_some_and(|t| t.stage.is_modified())
            || self.header_typing().is_some()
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

    /// The selected cells, merged cells whole.
    pub(crate) fn rect(&self) -> Rect {
        self.book.with_merges(self.sheet, self.sel.rect())
    }

    /// One cell is selected; a merged cell counts as one.
    pub(crate) fn is_single(&self) -> bool {
        let cell = || self.book.merge_at(self.sheet, self.sel.active) == Some(self.rect());
        self.others().is_empty() && (self.sel.is_cell() || cell())
    }

    pub(crate) fn frozen(&self) -> Frozen {
        if self.on_paper() {
            // Pages scroll as a whole.
            return Frozen::default();
        }
        self.book
            .sheet(self.sheet)
            .map_or(Default::default(), |s| s.frozen)
    }

    pub fn selection_info(&self) -> SelectionInfo {
        let rect = self.rect();
        let ranges = self.rects();
        let style = self.book.cell_style(self.sheet, self.sel.active);
        SelectionInfo {
            sheet: self.sheet,
            sheet_name: self
                .book
                .sheet(self.sheet)
                .map(|s| s.name.clone())
                .unwrap_or_default(),
            name: crate::ranges::name(&ranges),
            active: self.sel.active,
            rect,
            stats: self.book.stats_of(self.sheet, &ranges),
            ranges,
            records: self.book.records_at(self.sheet, self.sel.active),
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
            // Undo gives up what is being typed.
            can_undo: self.edit.is_some() || self.book.can_undo(),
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
        if !self.stops_typing(cx) {
            self.start_edit(mode, text, false);
        }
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
        if self.object_key(Key::Undo, cx) {
            return;
        }
        if self.edit.take().is_some() {
            self.message = None;
        } else if self.step_history(Book::undo) {
            self.message = None;
            self.after_book_change(cx);
            self.show_change(cx);
        }
        self.done(cx);
    }

    pub fn redo(&mut self, cx: &mut Context<Self>) {
        if self.object_key(Key::Redo, cx) {
            return;
        }
        if self.edit.is_none() && self.step_history(Book::redo) {
            self.message = None;
            self.after_book_change(cx);
            self.show_change(cx);
        }
        self.done(cx);
    }

    /// Undoes or redoes a step. Selected objects stay selected while the
    /// sheet has the same objects as before.
    fn step_history(&mut self, step: fn(&mut Book) -> bool) -> bool {
        let names = |view: &Self| -> Vec<String> {
            let all = view.book.drawings(view.sheet).iter();
            all.map(|d| d.name.clone()).collect()
        };
        let before = self.drawings.picked.map(|_| names(self));
        let done = step(&mut self.book);
        if done && before.is_some_and(|b| b != names(self)) {
            self.drawings.picked = None;
        }
        done
    }

    pub fn copy(&mut self, cx: &mut Context<Self>) {
        self.copy_or_cut(false, cx);
    }

    pub fn cut(&mut self, cx: &mut Context<Self>) {
        self.copy_or_cut(true, cx);
    }

    /// Whether cells copied here are on the clipboard, for a choice of what
    /// to paste.
    pub fn has_copied(&self) -> bool {
        self.clip.as_ref().is_some_and(|c| !c.cut)
    }

    /// Pastes copied cells in the way `how` says. Text from another program
    /// is only text.
    pub fn paste_special(&mut self, how: PasteSpecial, cx: &mut Context<Self>) {
        self.paste_by(cx, |book, sheet, clip, dest| {
            book.paste_special(sheet, clip, dest, how)
        });
    }

    /// Pastes formulas that show the copied cells.
    pub fn paste_link(&mut self, cx: &mut Context<Self>) {
        self.paste_by(cx, Book::paste_link);
    }

    pub fn paste(&mut self, cx: &mut Context<Self>) {
        self.paste_by(cx, Book::paste_clip);
    }

    /// Asks the window for the dialog with every way to paste.
    pub fn ask_to_paste(&mut self, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        match self.has_copied() {
            true => cx.emit(SheetEvent::PasteSpecial),
            false => self.message = Some("Copy cells first, then choose what to paste.".into()),
        }
        self.done(cx);
    }

    fn paste_by(
        &mut self,
        cx: &mut Context<Self>,
        put: impl FnOnce(&mut Book, usize, &Clip, Rect) -> Result<Rect, BookError>,
    ) {
        let found = crate::clipboard::read_all(cx);
        let text = found.item.as_ref().and_then(|i| i.text());
        if let Some(e) = &mut self.edit {
            if let Some(t) = text {
                e.line.insert(&t);
                e.point = None;
            }
            return self.done(cx);
        }
        if self.is_typing_in_shape() {
            return self.typed(cx, |e| e.paste_text(&text.unwrap_or_default(), None));
        }
        if self.paste_objects(cx) {
            return;
        }
        let dest = self.rect();
        let same = |a: &str, b: &str| a.replace("\r\n", "\n") == b.replace("\r\n", "\n");
        let ours = |c: &&Clip| {
            let text = text.as_deref().is_some_and(|t| same(&c.text, t));
            text && found.ours == Some(self.clip_number)
        };
        let result = match self.clip.as_ref().filter(ours) {
            Some(clip) => {
                let clip = clip.clone();
                if clip.cut {
                    self.clip = None;
                }
                put(&mut self.book, self.sheet, &clip, dest)
            }
            None => {
                let part = found.part.as_ref();
                let part = part.and_then(|p| self.book.clip_from_part(self.sheet, p));
                let clip = part.or_else(|| {
                    let content = found.content()?;
                    self.book.clip_from(self.sheet, &content, dest)
                });
                match (clip, text) {
                    (Some(clip), _) => put(&mut self.book, self.sheet, &clip, dest),
                    (None, Some(text)) => self.book.paste_text(self.sheet, &text, dest),
                    (None, None) => return,
                }
            }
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
        if self.has_drawing() {
            return self.edit_objects("Bold", cx, |e| e.toggle_bold());
        }
        let bold = !self.book.cell_style(self.sheet, self.sel.active).bold;
        self.format(cx, "Bold", move |s| s.bold = bold);
    }

    pub fn toggle_italic(&mut self, cx: &mut Context<Self>) {
        if self.has_drawing() {
            return self.edit_objects("Italic", cx, |e| e.toggle_italic());
        }
        let italic = !self.book.cell_style(self.sheet, self.sel.active).italic;
        self.format(cx, "Italic", move |s| s.italic = italic);
    }

    /// Sets an Excel number format code, such as `0.00` or `m/d/yyyy`.
    pub fn set_number_format(&mut self, code: &str, cx: &mut Context<Self>) {
        let code = code.to_owned();
        self.formatting_numbers("Number format", cx, |book, sheet, ranges| {
            book.format_ranges(sheet, ranges, "Number format", |s| {
                s.number_format.clone_from(&code)
            })
        });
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
        let ranges = self.rects();
        self.formatting(cx, |book, sheet, _| {
            book.set_borders_on(sheet, &ranges, edges, line)
        });
    }

    /// AutoSum: one cell gets a proposed SUM to confirm with Enter; a range
    /// gets totals.
    pub fn auto_sum(&mut self, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        if self.is_single() {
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
            self.on_each("AutoSum", cx, |book, sheet, r| {
                book.autosum_rect(sheet, r).map(|_| ())
            });
        }
        self.done(cx);
    }

    pub fn insert_rows(&mut self, cx: &mut Context<Self>) {
        let rows = lines(&self.rects(), Axis::Rows);
        self.on_lines("Insert rows", rows, cx, |b, s, first, last| {
            Ok(b.insert(s, Axis::Rows, first, last - first + 1)?)
        });
    }

    /// Deletes the selected rows, but for those the filter leaves out.
    pub fn delete_rows(&mut self, cx: &mut Context<Self>) {
        let rows = lines(&self.rects(), Axis::Rows);
        self.on_lines("Delete rows", rows, cx, |b, s, first, last| {
            b.delete_shown_rows(s, first, last)
        });
    }

    pub fn insert_cols(&mut self, cx: &mut Context<Self>) {
        let cols = lines(&self.rects(), Axis::Cols);
        self.on_lines("Insert columns", cols, cx, |b, s, first, last| {
            Ok(b.insert(s, Axis::Cols, first, last - first + 1)?)
        });
    }

    pub fn delete_cols(&mut self, cx: &mut Context<Self>) {
        let cols = lines(&self.rects(), Axis::Cols);
        self.on_lines("Delete columns", cols, cx, |b, s, first, last| {
            Ok(b.delete(s, Axis::Cols, first, last - first + 1)?)
        });
    }

    /// Hides the selected rows or columns, or shows the hidden ones among
    /// and right beside them.
    pub fn set_hidden(&mut self, axis: Axis, hide: bool, cx: &mut Context<Self>) {
        let all = lines(&self.rects(), axis);
        let label = match (axis, hide) {
            (Axis::Rows, true) => "Hide rows",
            (Axis::Rows, false) => "Unhide rows",
            (Axis::Cols, true) => "Hide columns",
            (Axis::Cols, false) => "Unhide columns",
        };
        self.formatting(cx, |book, sheet, _| {
            book.as_one(label, |book| {
                all.iter().try_for_each(|&(mut first, mut last)| {
                    if !hide && first == last {
                        // A row or column next to a gap opens the gap.
                        first = first.saturating_sub(1);
                        last = (last + 1).min(axis.limit() - 1);
                    }
                    book.set_hidden(sheet, axis, first, last, hide)
                })
            })
        });
        if hide {
            // Stay on a cell that shows.
            let at = self.book.visible(self.sheet, self.sel.active, Dir::Down);
            self.sel = Selection::at(at);
            self.done(cx);
        }
    }

    /// Merges the selected cells, or splits them when they are merged.
    pub fn merge(&mut self, how: Merge, cx: &mut Context<Self>) {
        let r = self.rect();
        if self.book.merges_in(self.sheet, r).next() == Some(r) {
            return self.unmerge(cx);
        }
        let mut lost = 0;
        self.on_each("Merge cells", cx, |book, sheet, r| {
            lost += book.merge(sheet, r, how)?;
            Ok(())
        });
        if lost > 0 {
            let s = if lost == 1 { "cell" } else { "cells" };
            self.message = Some(format!(
                "Merging kept the first value and removed {lost} other {s}. Ctrl+Z brings them back."
            ));
        }
    }

    pub fn unmerge(&mut self, cx: &mut Context<Self>) {
        self.on_each("Unmerge cells", cx, |book, sheet, r| book.unmerge(sheet, r));
    }

    /// Freezes the rows above and the columns left of the active cell.
    pub fn freeze_at_selection(&mut self, cx: &mut Context<Self>) {
        let at = self.sel.active;
        let (rows, cols) = match self.sel.rect() {
            r if r.full_rows() => (r.top, 0),
            r if r.full_cols() => (0, r.left),
            // From A1 there is nothing above: keep the header row.
            _ if at.row == 0 && at.col == 0 => (1, 0),
            _ => (at.row, at.col),
        };
        self.freeze(rows, cols, cx);
    }

    pub fn freeze(&mut self, rows: u32, cols: u32, cx: &mut Context<Self>) {
        self.formatting(cx, |book, sheet, _| book.freeze(sheet, rows, cols));
    }

    /// Gives the selected rows the height their content needs.
    pub fn fit_rows(&mut self, cx: &mut Context<Self>) {
        self.on_each("Row height", cx, |book, sheet, r| {
            book.set_row_height(sheet, r.top, r.bottom, None)
        });
    }

    pub fn set_sheet(&mut self, sheet: usize, cx: &mut Context<Self>) {
        self.leave_proposed();
        if sheet >= self.book.sheet_count() || sheet == self.sheet {
            return;
        }
        if !self.finish_edit(cx) {
            return;
        }
        self.save_place();
        self.reveal = None;
        self.message = None;
        self.sheet = sheet;
        self.load_place();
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

    pub(crate) fn save_place(&mut self) {
        if self.places.len() < self.book.sheet_count() {
            self.places
                .resize(self.book.sheet_count(), Place::default());
        }
        self.save_place_as(self.sheet);
    }

    /// Keeps where the view is now as the place in `sheet`.
    pub(crate) fn save_place_as(&mut self, sheet: usize) {
        let more = self.others().to_vec();
        if let Some(p) = self.places.get_mut(sheet) {
            *p = Place {
                sel: self.sel,
                more,
                top: self.top,
                left: self.left,
                parts: self.parts,
                screen: p.screen,
            };
        }
    }

    /// Goes where the view was last in the sheet it shows.
    pub(crate) fn load_place(&mut self) {
        let p = self.places.get(self.sheet).cloned().unwrap_or_default();
        (self.sel, self.top, self.left) = (p.sel, p.top, p.left);
        self.parts = p.parts;
        self.select_too(p.more);
    }

    pub(crate) fn after_book_change(&mut self, cx: &mut Context<Self>) {
        self.follow_sheets();
        let count = self.book.sheet_count();
        if let Some(Editing {
            target: Target::SheetName(i),
            ..
        }) = self.edit
            && i >= count
        {
            self.edit = None;
        }
        self.heights = RowHeights::default();
        self.follow_design();
        self.traces.follow(&self.book);
        cx.emit(SheetEvent::Changed);
        cx.notify();
    }

    /// Emits a selection event when needed and redraws.
    pub(crate) fn done(&mut self, cx: &mut Context<Self>) {
        let now = (self.sheet, self.sel);
        self.drop_others();
        if now != self.notified {
            self.notified = now;
            self.drawings.picked = None;
            self.pick_for_form(cx);
            cx.emit(SheetEvent::SelectionChanged);
        }
        self.know_chosen();
        cx.notify();
    }

    /// Shows the selected cells in a font without changing them; `None` ends
    /// that.
    pub fn try_font(&mut self, name: Option<&str>, cx: &mut Context<Self>) {
        self.tried_font = name.map(|n| (self.rects(), n.to_owned()));
        cx.notify();
    }

    pub(crate) fn font_tried(&self, at: CellRef) -> Option<&str> {
        let (ranges, name) = self.tried_font.as_ref()?;
        let there = ranges.iter().any(|r| r.contains(at));
        there.then_some(name.as_str())
    }

    fn format(&mut self, cx: &mut Context<Self>, label: &str, f: impl Fn(&mut Style)) {
        self.tried_font = None;
        let ranges = self.rects();
        self.formatting(cx, |book, sheet, _| {
            book.format_ranges(sheet, &ranges, label, f)
        });
    }

    pub(crate) fn formatting(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Book, usize, Rect) -> Result<(), BookError>,
    ) {
        if !self.finish_edit(cx) {
            return;
        }
        let r = self.rect();
        if let Err(e) = f(&mut self.book, self.sheet, r) {
            self.message = Some(short_message(&e));
        }
        self.after_book_change(cx);
        self.done(cx);
    }

    /// Runs `f` for sorted groups of rows or columns, the last ones first so
    /// that it does not move the others, as one undo step.
    fn on_lines(
        &mut self,
        label: &str,
        groups: Vec<(u32, u32)>,
        cx: &mut Context<Self>,
        mut f: impl FnMut(&mut Book, usize, u32, u32) -> Result<(), BookError>,
    ) {
        self.structural(cx, |book, sheet| match groups[..] {
            [(first, last)] => f(book, sheet, first, last),
            _ => book.as_one(label, |book| {
                let mut back = groups.iter().rev();
                back.try_for_each(|&(first, last)| f(book, sheet, first, last))
            }),
        });
    }

    pub(crate) fn structural(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Book, usize) -> Result<(), BookError>,
    ) {
        if !self.finish_edit(cx) {
            return;
        }
        match f(&mut self.book, self.sheet) {
            Ok(()) => {
                self.clip = None;
                self.message = None;
            }
            Err(e) => self.message = Some(short_message(&e)),
        }
        self.after_book_change(cx);
        self.done(cx);
    }

    fn copy_or_cut(&mut self, cut: bool, cx: &mut Context<Self>) {
        if self.copy_typed(cut, cx) || self.copy_objects(cut, cx) {
            return;
        }
        if let Some(e) = &mut self.edit {
            let text = e.line.selected().to_owned();
            if !text.is_empty() {
                crate::clipboard::write(cx, ClipboardItem::new_string(text));
                if cut {
                    e.line.insert("");
                }
            }
            return self.done(cx);
        }
        if !self.others().is_empty() {
            self.message = Some("Copy one range at a time.".into());
            return self.done(cx);
        }
        let clip = copy(&self.book, self.sheet, self.rect(), cut);
        let html = self.book.content_from(&clip).map(|content| {
            let page = ed_html::write(&content, ed_html::Kind::Sheet, &mut |_, _| None);
            ed_html::wrap(&page)
        });
        let item = ClipboardItem::new_string(clip.text.clone());
        self.clip_number = crate::clipboard::write_all(cx, item, html, self.book.part(&clip));
        self.clip = Some(clip);
        self.done(cx);
    }

    /// Starts editing the active cell: `text` replaces it when given,
    /// otherwise its content is edited.
    pub(crate) fn start_edit(&mut self, mode: Mode, text: Option<&str>, in_bar: bool) {
        self.drawings.picked = None;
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
        self.finish_with(true, cx)
    }

    /// Enters what is being typed although the cell should not take it.
    pub(crate) fn keep_entry(&mut self, cx: &mut Context<Self>) {
        self.finish_with(false, cx);
    }

    fn finish_with(&mut self, check: bool, cx: &mut Context<Self>) -> bool {
        self.end_typing(cx);
        if !self.finish_header(cx) {
            return false;
        }
        if check && self.edit.as_ref().is_some_and(|e| e.mode == Mode::Enter) {
            self.correct_typing('\n', true, cx);
        }
        let Some(edit) = self.edit.take() else {
            return true;
        };
        if let Target::Cell(at) = edit.target
            && check
            && let Some(v) = self.book.refused_by(self.sheet, at, &edit.line.text)
        {
            let v = v.clone();
            self.edit = Some(edit);
            // Asked once, until it is answered.
            if self.form.is_none() {
                self.refuse(&v, cx);
            }
            return false;
        }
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
                if let Target::Cell(at) = edit.target {
                    self.link_typed(at);
                }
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
        if self.on_paper() {
            self.paged.paper.reveal = Some(at);
            return;
        }
        self.in_active_part(|v| v.scroll_part_to(at));
    }

    fn scroll_part_to(&mut self, at: CellRef) {
        let frozen = self.frozen();
        if at.row >= frozen.rows {
            if at.row < self.top {
                self.top = at.row;
            }
            self.reveal = Some(at.row);
        }
        if at.col < frozen.cols {
            return;
        }
        if at.col < self.left {
            self.left = at.col;
            return;
        }
        // Before the first frame, assume a typical width.
        let avail = self.layout.as_ref().map_or(1000.0, |l| l.cells_width());
        let mut used = 0.0;
        let mut c = self.left;
        while c < at.col && used <= avail {
            used += self.col_w(c);
            c += 1;
        }
        if used + self.col_w(at.col) > avail {
            // Fit as many columns as possible ending with `at`.
            let mut left = at.col;
            let mut used = self.col_w(at.col);
            while left > frozen.cols && used + self.col_w(left - 1) <= avail {
                left -= 1;
                used += self.col_w(left);
            }
            self.left = left;
        }
    }

    /// The width of a column on the screen.
    pub(crate) fn col_w(&self, col: u32) -> f32 {
        if let Some(w) = self.paper_line(Axis::Cols, col) {
            return w;
        }
        zoomed(self.col_px(col), self.zoom())
    }

    /// The width of a column at 100%.
    pub(crate) fn col_px(&self, col: u32) -> f32 {
        if let Some((c, w)) = self.resize_width
            && c == col
        {
            return w;
        }
        let Some(s) = self.book.sheet(self.sheet) else {
            return 0.0;
        };
        if s.hidden_cols.contains(col) {
            return 0.0;
        }
        // Formulas need more room than their results.
        let times = if s.screen.formulas { 2.0 } else { 1.0 };
        let digit = self.digit();
        let own = s.col_widths.get(&col);
        times * own.map_or_else(|| fonts::default_px(digit), |w| fonts::px(*w, digit))
    }

    /// Pixels of a digit of the workbook's font, in which columns are measured.
    pub(crate) fn digit(&self) -> f64 {
        let (name, points) = self.book.default_font();
        fonts::digit(name, points)
    }

    /// Goes to `to`, or to the merged cell it lies in.
    pub(crate) fn go(&mut self, to: CellRef, extend: bool) {
        let merged = self.book.merge_at(self.sheet, to).filter(|_| !extend);
        let to = merged.map_or(to, |m| m.top_left());
        if !self.book.can_select(self.sheet, to) {
            return;
        }
        match extend {
            true => self.resizing(|v| v.sel.go(to, true)),
            false => self.sel.go(to, false),
        }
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
        match dir {
            Dir::Up | Dir::Down if self.list_step(dir == Dir::Down, cx) => return,
            _ => self.list = None,
        }
        if self.object_key(Key::Arrow { dir, ctrl, extend }, cx) {
            return;
        }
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
        let from = if extend {
            self.sel.corner
        } else {
            self.sel.active
        };
        let to = match ctrl {
            true => {
                let to = self.book.jump(self.sheet, from, dir);
                self.book.visible(self.sheet, to, dir)
            }
            false => self.book.step(self.sheet, from, dir, 1),
        };
        self.go(to, extend);
        self.moved(extend, cx);
    }

    fn advance(&mut self, dir: Dir, cx: &mut Context<Self>) {
        if matches!(dir, Dir::Up | Dir::Down) && self.list_choose(None, cx) {
            return;
        }
        let key = match dir {
            Dir::Down => Key::Enter { shift: false },
            Dir::Up => Key::Enter { shift: true },
            Dir::Right => Key::Tab { back: false },
            Dir::Left => Key::Tab { back: true },
        };
        if self.object_key(key, cx) {
            return;
        }
        let renaming = matches!(
            self.edit.as_ref().map(|e| e.target),
            Some(Target::SheetName(_))
        );
        if !self.finish_edit(cx) {
            return;
        }
        if !renaming {
            self.advance_cell(dir);
        }
        self.moved(false, cx);
    }

    /// Enter and Tab: to the next visible cell, inside the selection when it
    /// has several.
    fn advance_cell(&mut self, dir: Dir) {
        if !self.others().is_empty() {
            return self.advance_among(dir);
        }
        if self.is_single() {
            if self.advance_in_table(dir) {
                return;
            }
            // Through the cells to be filled in, as Tab goes through a form.
            if matches!(dir, Dir::Left | Dir::Right) && self.book.is_protected(self.sheet) {
                let next = self
                    .book
                    .next_unlocked(self.sheet, self.sel.active, dir == Dir::Left);
                if let Some(to) = next {
                    return self.go(to, false);
                }
            }
            let to = self.book.step(self.sheet, self.sel.active, dir, 1);
            return self.go(to, false);
        }
        let active = self.sel.active;
        self.sel.select_rect(self.rect());
        self.sel.active = active;
        for _ in 0..1000 {
            self.sel.advance(dir);
            let at = self.sel.active;
            let shown = self.book.visible(self.sheet, at, dir) == at;
            let merged = self.book.merge_at(self.sheet, at);
            if shown && merged.is_none_or(|m| m.top_left() == at) {
                break;
            }
        }
    }

    fn page(&mut self, down: bool, extend: bool, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let rows = self.rows_on_screen();
        let dir = if down { Dir::Down } else { Dir::Up };
        let from = if extend {
            self.sel.corner
        } else {
            self.sel.active
        };
        self.go(self.book.step(self.sheet, from, dir, rows), extend);
        self.in_active_part(|v| {
            let top = CellRef {
                row: v.top,
                col: MAX_COLS - 1,
            };
            v.top = v.book.step(v.sheet, top, dir, rows).row;
        });
        self.moved(extend, cx);
    }

    fn line_edge(&mut self, end: bool, extend: bool, cx: &mut Context<Self>) {
        if self.object_key(Key::Line { end, extend }, cx) {
            return;
        }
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
            let to = self.book.visible(self.sheet, to, Dir::Right);
            self.go(to, extend);
            self.moved(extend, cx);
        }
    }

    fn doc_edge(&mut self, end: bool, cx: &mut Context<Self>) {
        if self.object_key(Key::Doc { end }, cx) {
            return;
        }
        if !self.finish_edit(cx) {
            return;
        }
        let to = if end {
            self.book.last_cell(self.sheet)
        } else {
            // With frozen panes, the first cell that scrolls.
            let Frozen { rows, cols } = self.frozen();
            CellRef {
                row: rows,
                col: cols,
            }
        };
        let to = self.book.visible(self.sheet, to, Dir::Down);
        self.go(to, false);
        self.moved(false, cx);
    }

    fn delete_key(&mut self, cx: &mut Context<Self>) {
        if self.form_has_keys() || self.object_key(Key::Delete, cx) {
            return;
        }
        if let Some(e) = &mut self.edit {
            e.line.delete();
            e.point = None;
            return self.done(cx);
        }
        if self.has_drawing() {
            return self.delete_drawing(cx);
        }
        let ranges = self.rects();
        if let Err(e) = self.book.clear_all(self.sheet, &ranges) {
            self.message = Some(short_message(&e));
        }
        self.after_book_change(cx);
        self.done(cx);
    }

    fn backspace(&mut self, cx: &mut Context<Self>) {
        if self.form_has_keys() {
            return;
        }
        if self.object_key(Key::Backspace, cx) {
            return;
        }
        if let Some(e) = &mut self.edit {
            e.line.backspace();
            e.point = None;
            return self.done(cx);
        }
        if self.has_drawing() {
            return self.delete_drawing(cx);
        }
        // As in Excel: clear the active cell and start typing into it.
        if !self.stops_typing(cx) {
            self.start_edit(Mode::Enter, Some(""), false);
        }
        self.done(cx);
    }

    fn f2(&mut self, cx: &mut Context<Self>) {
        if self.has_drawing() {
            return self.write_in_object(cx);
        }
        if let Some(e) = &mut self.edit {
            e.mode = match e.mode {
                Mode::Enter => Mode::Edit,
                Mode::Edit => Mode::Enter,
            };
        } else if !self.stops_typing(cx) {
            self.start_edit(Mode::Edit, None, false);
        }
        self.done(cx);
    }

    fn escape(&mut self, cx: &mut Context<Self>) {
        let panel = self.menu.is_some() || self.form.is_some() || self.filter_menu.is_some();
        if panel || self.list.is_some() {
            self.close_panels();
        } else if matches!(self.drag, Drag::Object { .. }) {
            self.drag = Drag::None;
            self.forget_trial();
        } else if self.object_key(Key::Escape, cx) {
            // Out of the text, or without drawing anything.
        } else if self.edit.is_some() {
            self.cancel_edit();
        } else if self.painter.take().is_some() {
            // The mouse only selects again.
        } else if self.drawings.picked.take().is_some() {
            // Back to the cells.
        } else if self.find.take().is_none() {
            self.clip = None;
            self.message = None;
        }
        self.done(cx);
    }

    fn select_all(&mut self, cx: &mut Context<Self>) {
        if self.object_key(Key::All, cx) {
            return;
        }
        if let Some(e) = &mut self.edit {
            e.line.select_all();
            return self.done(cx);
        }
        let region = self.book.region(self.sheet, self.sel.active);
        self.sel.select_region(region);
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
        if let (across, down) = l.bar_at(x, y)
            && (across || down)
        {
            return Hit::Bar(across, down);
        }
        if self.unreal.iter().any(|b| b.contains(&pos)) {
            return Hit::Outside;
        }
        let button = self.buttons.iter().find(|(_, b)| b.contains(&pos));
        if let Some((button, _)) = button {
            return Hit::Button(*button);
        }
        if let Some((index, grip)) = self.drawing_at(pos) {
            return Hit::Drawing(index, grip);
        }
        if x < l.gutter.0 || y < l.gutter.1 {
            return Hit::Outside;
        }
        if y < l.header_h {
            if x < l.header_w {
                return Hit::Corner;
            }
            for &(col, cx, w) in l.ends_of_cols() {
                if (x - (cx + w)).abs() <= 3.0 {
                    return Hit::ColBorder(col);
                }
            }
            return Hit::Col(l.col_at(x));
        }
        if !l.on_cells(x, y) {
            return Hit::Outside;
        }
        let row = l.row_at(y);
        if x < l.header_w {
            for &(row, ry, h) in l.ends_of_rows() {
                if (y - (ry + h)).abs() <= 2.0 {
                    return Hit::RowBorder(row);
                }
            }
            return Hit::Row(row);
        }
        Hit::Cell(CellRef {
            row,
            col: l.col_at(x),
        })
    }

    /// The cell under `pos`, clamped to the grid, scrolling one step when
    /// the pointer is past an edge during a drag.
    pub(crate) fn cell_toward(&mut self, pos: Point<Pixels>) -> CellRef {
        let Some(l) = &self.layout else {
            return self.sel.corner;
        };
        let local = pos - l.bounds.origin;
        let (x, y) = (f32::from(local.x), f32::from(local.y));
        let (w, h) = (
            f32::from(l.bounds.size.width),
            f32::from(l.bounds.size.height),
        );
        let mut row = l.row_at(y.clamp(l.header_h, h - 1.0));
        let mut col = l.col_at(x.clamp(l.header_w, w - 1.0));
        let (last_row, last_col) = (l.last_full_row(), l.last_full_col());
        let (header_w, header_h) = (l.header_w, l.header_h);
        let frozen = self.frozen();
        let (sheet, at) = (self.sheet, |row, col| CellRef { row, col });
        let next = |a: CellRef, dir| self.book.visible(sheet, a, dir);
        if y >= h && last_row + 1 < MAX_ROWS {
            row = next(at(last_row + 1, 0), Dir::Down).row;
            self.top = next(at(self.top + 1, 0), Dir::Down).row;
        } else if y < header_h {
            row = self.in_part((false, true), |v| {
                if v.top > frozen.rows {
                    let before = at(v.top - 1, 0);
                    v.top = v.book.visible(sheet, before, Dir::Up).row;
                    return v.top;
                }
                row
            });
        }
        let next = |a: CellRef, dir| self.book.visible(sheet, a, dir);
        if x >= w && last_col + 1 < MAX_COLS {
            col = next(at(0, last_col + 1), Dir::Right).col;
            self.left = next(at(0, self.left + 1), Dir::Right).col;
        } else if x < header_w {
            col = self.in_part((true, false), |v| {
                if v.left > frozen.cols {
                    let before = at(0, v.left - 1);
                    v.left = v.book.visible(sheet, before, Dir::Left).col;
                    return v.left;
                }
                col
            });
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
        self.menu = None;
        self.name_box = None;
        if e.button == MouseButton::Right {
            return self.open_menu(e.position, cx);
        }
        if e.button != MouseButton::Left {
            return;
        }
        if self.drawings.objects.pen.is_some() {
            let on = self.layout.as_ref().map(|l| l.bounds);
            if on.is_some_and(|b| b.contains(&e.position)) {
                let (from, to) = (e.position, e.position);
                self.drag = Drag::Pen { from, to };
            }
            return cx.notify();
        }
        let hit = match self.hit(e.position) {
            // A merged cell is hit anywhere in it.
            Hit::Cell(at) if !e.modifiers.shift => {
                let merged = self.book.merge_at(self.sheet, at);
                Hit::Cell(merged.map_or(at, |m| m.top_left()))
            }
            hit => hit,
        };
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
            && self.try_point(at, e.modifiers.shift, e.modifiers.control)
        {
            self.drag = Drag::Point;
            return self.done(cx);
        }
        if self.press_paper(e, cx)
            || matches!(hit, Hit::Outside)
            || self.take_page_edge(e.position, cx)
        {
            return;
        }
        if let Hit::Bar(across, down) = hit {
            if e.click_count >= 2 {
                self.remove_bar(across, down, cx);
            } else if let Some(at) = self.bars() {
                self.drag = Drag::Split { across, down, at };
            }
            return cx.notify();
        }
        self.press_part(e.position);
        if let Hit::Drawing(index, grip) = hit {
            return self.press_object(index, grip, e, cx);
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
        if let Hit::RowBorder(row) = hit {
            if e.click_count >= 2 {
                let (first, last) = self.lines_to_size(Axis::Rows, row);
                self.set_row_height(first, last, None, cx);
            } else {
                let start_h = self.row_px(row, window);
                self.drag = Drag::ResizeRow {
                    row,
                    start_y: f32::from(e.position.y),
                    start_h,
                };
                self.resize_height = Some((row, start_h));
            }
            return cx.notify();
        }
        if !self.finish_edit(cx) {
            return;
        }
        let shift = e.modifiers.shift;
        let more = e.modifiers.control && !shift && e.click_count < 2;
        self.drawings.picked = None;
        match hit {
            Hit::Button(Button::Fill) => {
                let r = self.rect();
                if e.click_count >= 2 {
                    self.drag = Drag::None;
                    let to = self.book.fill_down_to(self.sheet, r);
                    return self.fill(to, true, cx);
                }
                self.drag = Drag::Fill(r);
            }
            Hit::Button(Button::Table(id)) => {
                let table = self.book.sheet(self.sheet);
                let table = table.and_then(|s| s.tables.iter().find(|t| t.id == id));
                if let Some(t) = table {
                    let to = t.range.into();
                    self.drag = Drag::Table { id, to };
                }
            }
            Hit::Button(Button::List) => return self.open_list(cx),
            Hit::Button(Button::Pivot(at)) => {
                let button = self.buttons.iter().find(|b| b.0 == Button::Pivot(at));
                let pos = button.map_or(e.position, |(_, b)| b.bottom_left());
                return self.press_pivot(at, pos, cx);
            }
            Hit::Button(Button::Trace(i)) => return self.press_trace(i, cx),
            Hit::Button(button @ (Button::Group { .. } | Button::Level { .. })) => {
                return self.press_group(button, cx);
            }
            Hit::Button(Button::Filter(column)) => {
                let button = self.buttons.iter().find(|b| b.0 == Button::Filter(column));
                let pos = button.map_or(e.position, |(_, b)| b.bottom_left());
                return self.open_filter(column, pos, cx);
            }
            Hit::Cell(at) => {
                if e.click_count >= 2 && !shift && self.follow_arrow(e.position, cx) {
                    return;
                }
                if e.click_count >= 2 && !shift && self.pivot_opened(at, cx) {
                    return;
                }
                if e.click_count >= 2 && !shift {
                    if !self.book.can_select(self.sheet, at) {
                        return;
                    }
                    self.sel = Selection::at(at);
                    if !self.stops_typing(cx) {
                        self.start_edit(Mode::Edit, None, false);
                    }
                    self.drag = Drag::None;
                } else {
                    if !self.book.can_select(self.sheet, at) {
                        return;
                    }
                    match (more, shift) {
                        (true, _) => self.one_more(Some(at), |v| v.sel.go(at, false)),
                        (_, true) => self.resizing(|v| v.sel.go(at, true)),
                        _ => self.sel.go(at, false),
                    }
                    self.pressed = (!more && !shift).then(|| (at, std::time::Instant::now()));
                    self.drag = Drag::Cells;
                }
            }
            Hit::Col(col) => {
                let from = if shift { self.sel.anchor.col } else { col };
                match (more, shift) {
                    (true, _) => self.one_more(None, |v| v.select_cols(from, col)),
                    (_, true) => self.resizing(|v| v.select_cols(from, col)),
                    _ => self.select_cols(from, col),
                }
                self.drag = Drag::Cols;
            }
            Hit::Row(row) => {
                let from = if shift { self.sel.anchor.row } else { row };
                match (more, shift) {
                    (true, _) => self.one_more(None, |v| v.select_rows(from, row)),
                    (_, true) => self.resizing(|v| v.select_rows(from, row)),
                    _ => self.select_rows(from, row),
                }
                self.drag = Drag::Rows;
            }
            Hit::Corner => self.sel.select_rect(Rect::whole_sheet()),
            Hit::ColBorder(_)
            | Hit::RowBorder(_)
            | Hit::Drawing(..)
            | Hit::Bar(..)
            | Hit::Outside => {}
        }
        self.done(cx);
    }

    /// The rows or columns a drag of the border of `i` sizes: all selected
    /// ones when it is among them.
    fn lines_to_size(&self, axis: Axis, i: u32) -> (u32, u32) {
        let r = self.sel.rect();
        let (whole, first, last) = match axis {
            Axis::Rows => (r.full_rows(), r.top, r.bottom),
            Axis::Cols => (r.full_cols(), r.left, r.right),
        };
        if whole && (first..=last).contains(&i) {
            (first, last)
        } else {
            (i, i)
        }
    }

    fn set_row_height(
        &mut self,
        first: u32,
        last: u32,
        height: Option<f64>,
        cx: &mut Context<Self>,
    ) {
        let result = self.book.set_row_height(self.sheet, first, last, height);
        self.message = result.err().map(|e| short_message(&e));
        self.after_book_change(cx);
    }

    pub(crate) fn select_cols(&mut self, from: u32, to: u32) {
        let active = CellRef {
            row: self.part_start().row,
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

    pub(crate) fn select_rows(&mut self, from: u32, to: u32) {
        self.sel = Selection {
            active: CellRef {
                row: from,
                col: self.part_start().col,
            },
            anchor: CellRef { row: from, col: 0 },
            corner: CellRef {
                row: to,
                col: MAX_COLS - 1,
            },
        };
    }

    /// Clicking a cell while typing a formula inserts its reference.
    /// With `more` it adds one, after a comma.
    fn try_point(&mut self, at: CellRef, extend: bool, more: bool) -> bool {
        let Some(e) = &mut self.edit else {
            return false;
        };
        if !matches!(e.target, Target::Cell(_)) || !e.line.text.starts_with('=') {
            return false;
        }
        let Target::Cell(host) = e.target else {
            return false;
        };
        let name = self.book.pointed(self.sheet, host, Rect::cell(at));
        if more && let Some((range, _)) = e.point.take() {
            e.line.go(range.end, false);
            e.line.insert(",");
        }
        match &e.point {
            Some((range, anchor)) => {
                let range = range.clone();
                let anchor = if extend { *anchor } else { at };
                let r = Rect::spanning(anchor, at);
                let name = self.book.pointed(self.sheet, host, r);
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
                self.mouse_up(false, cx);
            }
            return;
        }
        match self.drag {
            Drag::None => {}
            Drag::Page(drag) => self.drag_page_edge(drag, pos, cx),
            Drag::Split { .. } => self.drag_split(pos, cx),
            Drag::Cells => {
                let at = self.cell_toward(pos);
                if at != self.sel.corner {
                    self.resizing(|v| v.sel.corner = at);
                    self.done(cx);
                }
            }
            Drag::Point => {
                let at = self.cell_toward(pos);
                if let Some(e) = &mut self.edit
                    && let Target::Cell(host) = e.target
                    && let Some((range, anchor)) = e.point.clone()
                {
                    let r = Rect::spanning(anchor, at);
                    let name = self.book.pointed(self.sheet, host, r);
                    e.line.replace(range.clone(), &name);
                    e.point = Some((range.start..range.start + name.len(), anchor));
                    self.done(cx);
                }
            }
            Drag::Rows => {
                let at = self.cell_toward(pos);
                let (row, col) = (at.row, MAX_COLS - 1);
                self.resizing(|v| v.sel.corner = CellRef { row, col });
                self.done(cx);
            }
            Drag::Cols => {
                let at = self.cell_toward(pos);
                let (row, col) = (MAX_ROWS - 1, at.col);
                self.resizing(|v| v.sel.corner = CellRef { row, col });
                self.done(cx);
            }
            Drag::Resize {
                col,
                start_x,
                start_w,
            } => {
                let by = (f32::from(pos.x) - start_x) / self.zoom();
                let w = (start_w + by.round()).clamp(0.0, fonts::px(255.0, self.digit()));
                self.resize_width = Some((col, w));
                cx.notify();
            }
            Drag::ResizeRow {
                row,
                start_y,
                start_h,
            } => {
                let by = (f32::from(pos.y) - start_y) / self.zoom();
                let h = (start_h + by.round()).clamp(0.0, MAX_ROW_H);
                self.resize_height = Some((row, h));
                cx.notify();
            }
            Drag::Object { grip, from, by } => self.drag_object(grip, from, by, pos, cx),
            Drag::Pen { from, .. } => {
                self.drag = Drag::Pen { from, to: pos };
                cx.notify();
            }
            Drag::Words => {
                self.caret_to(pos, true, 1);
                cx.notify();
            }
            Drag::Fill(shown) => {
                let at = self.cell_toward(pos);
                let to = fill_area(self.rect(), at);
                if to != shown {
                    self.drag = Drag::Fill(to);
                    cx.notify();
                }
            }
            Drag::Table { id, to } => {
                let at = self.cell_toward(pos);
                let corner = CellRef {
                    row: at.row.max(to.top + 1),
                    col: at.col.max(to.left),
                };
                let new = Rect::spanning(to.top_left(), corner);
                if new != to {
                    self.drag = Drag::Table { id, to: new };
                    cx.notify();
                }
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

    /// Fills from the selection to `to` and selects it.
    fn fill(&mut self, to: Rect, extend: bool, cx: &mut Context<Self>) {
        let from = self.rect();
        if to != from {
            self.formatting(cx, |book, sheet, r| book.fill(sheet, r, to, extend));
            let active = self.sel.active;
            self.sel.select_rect(to);
            self.sel.active = active;
        }
        self.done(cx);
    }

    /// `ctrl`: filling copies instead of going on, and the other way round.
    pub(crate) fn mouse_up(&mut self, ctrl: bool, cx: &mut Context<Self>) {
        if let Drag::Object { grip, from, by } = self.drag {
            self.drag = Drag::None;
            self.drop_object(grip, from, by, cx);
            return self.forget_trial();
        }
        if let Drag::Pen { from, to } = self.drag {
            self.drag = Drag::None;
            return self.lift_pen(from, to, cx);
        }
        if matches!(self.drag, Drag::Split { .. }) {
            return self.drop_split(cx);
        }
        if let Drag::Page(drag) = self.drag {
            self.drag = Drag::None;
            return self.drop_page_edge(drag, cx);
        }
        if let Drag::Table { id, to } = self.drag {
            self.drag = Drag::None;
            return self.resize_table(id, to, cx);
        }
        if let Drag::Fill(to) = self.drag {
            self.drag = Drag::None;
            return self.fill(to, !ctrl, cx);
        }
        if let Drag::Resize { col, start_w, .. } = self.drag
            && let Some((_, w)) = self.resize_width.take()
            && w != start_w
        {
            let (first, last) = self.lines_to_size(Axis::Cols, col);
            let formulas = self.formulas_show();
            let digit = self.digit();
            let w = if formulas { w / 2.0 } else { w };
            let chars = fonts::width(w, digit);
            let width = (w != fonts::default_px(digit)).then_some(chars);
            let result = match chars > 0.0 {
                true => self.book.set_col_widths(self.sheet, first, last, width),
                false => self
                    .book
                    .set_hidden(self.sheet, Axis::Cols, first, last, true),
            };
            self.message = result.err().map(|e| short_message(&e));
            self.after_book_change(cx);
        }
        if let Drag::ResizeRow { row, start_h, .. } = self.drag
            && let Some((_, h)) = self.resize_height.take()
            && h != start_h
        {
            let (first, last) = self.lines_to_size(Axis::Rows, row);
            let points = (f64::from(h) * 0.75).min(MAX_ROW_HEIGHT);
            if points >= 0.75 {
                self.set_row_height(first, last, Some(points), cx);
            } else {
                let hidden = self
                    .book
                    .set_hidden(self.sheet, Axis::Rows, first, last, true);
                self.message = hidden.err().map(|e| short_message(&e));
                self.after_book_change(cx);
            }
        }
        let selected = matches!(self.drag, Drag::Cells | Drag::Rows | Drag::Cols);
        self.drag = Drag::None;
        if selected {
            self.range_done();
            self.done(cx);
            self.click_link(ctrl, cx);
        }
        if selected && let Some(from) = self.painter.take() {
            self.paint_on_selection(&from, cx);
        }
        cx.notify();
    }

    /// Takes the format of the selected cells for the cells selected next,
    /// or lets go of it.
    pub fn paint_format(&mut self, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        self.painter = match self.painter {
            Some(_) => None,
            None => Some(copy(&self.book, self.sheet, self.rect(), false)),
        };
        cx.notify();
    }

    pub(crate) fn forget_painter(&mut self) {
        self.painter = None;
    }

    /// The format painter holds a format.
    pub fn is_painting(&self) -> bool {
        self.painter.is_some()
    }

    fn paint_on_selection(&mut self, from: &Clip, cx: &mut Context<Self>) {
        let how = PasteSpecial {
            what: PasteWhat::Formats,
            ..PasteSpecial::default()
        };
        let done = self.book.paste_special(self.sheet, from, self.rect(), how);
        match done {
            Ok(area) => {
                self.sel.select_rect(area);
                self.sel.active = area.top_left();
            }
            Err(e) => self.message = Some(short_message(&e)),
        }
        self.after_book_change(cx);
        self.done(cx);
    }

    /// Double click on a column border: width to fit the widest content.
    fn autofit(&mut self, col: u32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sheet) = self.book.sheet(self.sheet) else {
            return;
        };
        let own = sheet.cells.keys().filter(|p| p.col == col).copied();
        let whole = Rect {
            left: col,
            right: col,
            ..Rect::whole_sheet()
        };
        let filled = self.book.filled_in(self.sheet, whole);
        let cells: Vec<CellRef> = own.chain(filled).take(10_000).collect();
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
        let digit = self.digit();
        let width = (widest > 0.0).then(|| fonts::width(widest + 8.0, digit).min(255.0));
        let _ = self.book.set_col_width(self.sheet, col, width);
        self.after_book_change(cx);
    }

    /// Scrolls the part of the window under the mouse.
    pub(crate) fn scroll_at(
        &mut self,
        pos: Point<Pixels>,
        delta: Point<Pixels>,
        shift: bool,
        cx: &mut Context<Self>,
    ) {
        self.in_part(self.part_under(pos), |v| v.scroll(delta, shift, cx));
    }

    /// Scrolls by `delta`, as the wheel does.
    pub fn scroll(&mut self, delta: Point<Pixels>, shift: bool, cx: &mut Context<Self>) {
        let (mut dx, mut dy) = (f32::from(delta.x), f32::from(delta.y));
        if shift && dx == 0.0 {
            dx = dy;
            dy = 0.0;
        }
        if self.on_paper() {
            self.scroll_paper(dx, dy);
            return cx.notify();
        }
        self.scroll_rest.y -= dy;
        self.scroll_rest.x -= dx;
        let frozen = self.frozen();
        let row_h = zoomed(ROW_H, self.zoom());
        while self.scroll_rest.y >= row_h {
            self.scroll_rest.y -= row_h;
            let next = self.next_row(self.top + 1);
            self.top = if next < MAX_ROWS { next } else { self.top };
        }
        while self.scroll_rest.y <= -row_h {
            self.scroll_rest.y += row_h;
            let before = self.top.checked_sub(1).and_then(|r| self.row_before(r));
            self.top = before.unwrap_or(0).max(frozen.rows);
        }
        loop {
            let w = self.col_w(self.left).max(16.0);
            if self.scroll_rest.x >= w {
                self.scroll_rest.x -= w;
                self.left = (self.left + 1).min(MAX_COLS - 1);
            } else if self.scroll_rest.x <= -w {
                self.scroll_rest.x += w;
                if self.left <= frozen.cols {
                    self.scroll_rest.x = 0.0;
                    break;
                }
                self.left -= 1;
            } else {
                break;
            }
        }
        if self.top <= frozen.rows && self.scroll_rest.y < 0.0 {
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
            if !self.finish_edit(cx) || self.stops_typing(cx) {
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
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(BAR_H))
            .border_b_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::SURFACE))
            .child(self.render_name_box(cx))
            .child(
                div()
                    .id("insert-function")
                    .flex_none()
                    .px_3()
                    .italic()
                    .text_color(rgb(theme::MUTED))
                    .cursor_pointer()
                    .hover(|s| s.text_color(rgb(theme::EXCEL)))
                    .child("fx")
                    .on_click(cx.listener(|v, _, _, cx| v.insert_function(None, cx))),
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
}

/// What dragging the fill handle of `from` to `at` fills: along the row or
/// the column, whichever goes further.
fn fill_area(from: Rect, at: CellRef) -> Rect {
    let up = from.top.saturating_sub(at.row);
    let down = at.row.saturating_sub(from.bottom);
    let left = from.left.saturating_sub(at.col);
    let right = at.col.saturating_sub(from.right);
    let mut to = from;
    if up.max(down) >= left.max(right) {
        to.top -= up;
        to.bottom += down;
    } else {
        to.left -= left;
        to.right += right;
    }
    to
}

/// One line for the message under the formula bar.
pub(crate) fn short_message(e: &BookError) -> String {
    let s = e.to_string();
    match s.split_once(" at byte ") {
        Some((head, _)) => head.to_owned(),
        None => s,
    }
}

impl Render for SheetView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.move_focus(window, cx);
        self.look_at_form(window, cx);
        self.fit_selection(window, cx);
        // Set again by whichever element paints the caret this frame.
        self.caret_line = None;
        let message = self.message.clone();
        let told = message.is_some() && self.groups.told == message;
        let find = self.render_find(cx);
        // A sheet that is only proposed takes no keys.
        let keys = match self.is_viewing_proposed() {
            true => "ProposedSheet",
            false => CONTEXT,
        };
        let sheet = div()
            .key_context(keys)
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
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
            .on_action(cx.listener(|v, _: &Enter, _, cx| match v.form_has_keys() {
                true => v.confirm_form(cx),
                false => v.advance(Dir::Down, cx),
            }))
            .on_action(cx.listener(|v, _: &ShiftEnter, _, cx| v.advance(Dir::Up, cx)))
            .on_action(cx.listener(|v, _: &CtrlEnter, _, cx| {
                v.enter_everywhere(cx);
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
            .on_action(cx.listener(|v, _: &FillDown, _, cx| {
                if !v.duplicate_objects(cx) {
                    v.fill_into_selection(Dir::Down, cx);
                }
            }))
            .on_action(cx.listener(|v, _: &FillRight, _, cx| v.fill_into_selection(Dir::Right, cx)))
            .on_action(cx.listener(|v, _: &ToggleFilter, _, cx| v.toggle_filter(cx)))
            .on_action(cx.listener(|v, _: &OpenList, _, cx| v.open_list(cx)))
            .on_action(cx.listener(|v, _: &InsertChart, _, cx| {
                v.insert_chart(ChartKind::Column, cx);
            }))
            .on_action(cx.listener(|v, _: &OpenNames, _, cx| v.open_names(cx)))
            .on_action(cx.listener(|v, _: &CheckSpelling, _, cx| {
                v.ask_review(crate::proof::ReviewAsk::Spelling, cx);
            }))
            .on_action(cx.listener(|v, _: &OpenThesaurus, _, cx| {
                v.ask_review(crate::proof::ReviewAsk::Thesaurus, cx);
            }))
            .on_action(cx.listener(|v, _: &NewTable, _, cx| v.open_new_table(cx)))
            .on_action(cx.listener(|v, _: &TotalRow, _, cx| v.toggle_totals(cx)))
            .on_action(cx.listener(|v, _: &GoTo, _, cx| v.open_name_box(cx)))
            .on_action(cx.listener(|v, _: &GoToToo, _, cx| v.open_name_box(cx)))
            .on_action(cx.listener(|v, _: &EditNote, _, cx| v.edit_note(cx)))
            .on_action(cx.listener(|v, _: &AskLink, _, cx| v.ask_link(cx)))
            .on_action(cx.listener(|v, _: &SheetBefore, _, cx| v.step_sheet(false, cx)))
            .on_action(cx.listener(|v, _: &SheetAfter, _, cx| v.step_sheet(true, cx)))
            .on_action(cx.listener(|v, _: &InsertSheet, _, cx| v.insert_sheet(cx)))
            .on_action(cx.listener(|v, _: &PasteAsk, _, cx| v.ask_to_paste(cx)))
            .on_action(cx.listener(|v, _: &PasteValues, _, cx| {
                let what = PasteWhat::Values;
                v.paste_special(
                    PasteSpecial {
                        what,
                        ..Default::default()
                    },
                    cx,
                );
            }))
            .map(|d| self.formula_keys(d, cx))
            .when(self.formula_bar, |d| d.child(self.render_bar(cx)))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .overflow_hidden()
                    .child(
                        div()
                            .relative()
                            .overflow_hidden()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .child(GridElement {
                                view: cx.entity(),
                                borders: Vec::new(),
                                row_borders: Vec::new(),
                                buttons: Vec::new(),
                                drawings: Vec::new(),
                                page_edges: Vec::new(),
                                bars: Vec::new(),
                            })
                            .children(self.render_all_notes(window)),
                    )
                    .children(self.render_objects_pane(cx))
                    .children(self.render_fields(cx)),
            )
            // Below the cells, so that none moves under the mouse.
            .when_some(message, |d, m| {
                d.child(
                    div()
                        .flex_none()
                        .px_3()
                        .py_0p5()
                        .map(|d| match told {
                            true => d.bg(rgb(0xe8f3ec)).text_color(rgb(theme::TEXT)),
                            false => d.bg(rgb(0xfde7e9)).text_color(rgb(theme::ERROR)),
                        })
                        .text_size(px(12.))
                        .child(m),
                )
            })
            .child(self.render_tabs(cx));
        div()
            .key_context(AREA)
            .relative()
            .size_full()
            .font_family("Segoe UI")
            .text_size(px(13.))
            .text_color(rgb(theme::TEXT))
            .on_action(cx.listener(|v, _: &Find, _, cx| v.open_find(false, cx)))
            .on_action(cx.listener(|v, _: &Replace, _, cx| v.open_find(true, cx)))
            .on_action(cx.listener(|v, _: &FindNext, _, cx| v.find_next(false, cx)))
            .on_action(cx.listener(|v, _: &FindBefore, _, cx| v.find_next(true, cx)))
            .child(sheet)
            .children(find)
            .children(self.render_form(window, cx))
            .children(self.render_menu(cx))
            .children(self.render_items(cx))
            .children(self.render_typing_help())
            .children(self.render_header(window))
            .children(self.render_watches(cx))
            .children(self.render_filter(cx))
            .children(self.render_list(cx))
            .children(self.render_prompt())
            .children(self.render_note())
            .children(self.render_before())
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
        if let Some(t) = &self.drawings.objects.typing {
            *actual = Some(range.clone());
            return Some(t.stage.text_utf16(range));
        }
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
        if let Some(t) = &self.drawings.objects.typing {
            let (range, reversed) = t.stage.selection_utf16()?;
            return Some(UTF16Selection { range, reversed });
        }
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
        if let Some(t) = &self.drawings.objects.typing {
            return t.stage.composition_utf16();
        }
        let line = &self.edit.as_ref()?.line;
        line.marked.as_ref().map(|r| line.range_to_utf16(r))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(t) = &mut self.drawings.objects.typing {
            t.stage.end_composition();
        }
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
        if self.form_has_keys() {
            return;
        }
        if self.edit.is_none() {
            let began = !self.is_typing_in_shape();
            if self.type_in_shape() {
                let range = range.filter(|_| !began);
                return self.typed(cx, |e| e.replace_utf16(range, text));
            }
            if self.stops_typing(cx) {
                return;
            }
        }
        let starting = self.edit.is_none();
        let e = self.typing_target();
        let range = if starting { None } else { range };
        e.line.replace_utf16(range, text);
        e.point = None;
        let mut letters = text.chars();
        if let (Some(c), None) = (letters.next(), letters.next()) {
            self.correct_typing(c, false, cx);
        }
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
        if self.form_has_keys() {
            return;
        }
        if self.edit.is_none() {
            let began = !self.is_typing_in_shape();
            if self.type_in_shape() {
                let range = range.filter(|_| !began);
                return self.typed(cx, |e| e.compose_utf16(range, text, selected));
            }
            if self.stops_typing(cx) {
                return;
            }
        }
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
        if let Some(b) = self.typed_bounds(range.clone()) {
            return Some(b);
        }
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
                let b = self.shown_bounds(l, self.sel.active)?;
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
        if self.is_typing_in_shape() {
            return self.typed_offset(at);
        }
        let (shaped, origin) = self.caret_line.as_ref()?;
        let i = shaped.closest_index_for_x(at.x - origin.x);
        let line = &self.edit.as_ref()?.line;
        Some(line.to_utf16(i))
    }
}
