//! The document view: a custom element painting the editor's display list,
//! keyboard actions, mouse handling and the platform input handler.
//!
//! On its own it fills the window (the bare window used for measuring, with
//! the plain-text spike editor). As the Word page it shows a formatted
//! document: the editor lays out pages and paints what is visible, and the
//! view adds the grey area around them and a scroll bar.

use std::{
    ops::Range,
    time::{Duration, Instant},
};

use ed_editor::rich::{AcceptError, Brush, ColumnLine, DocEditor, FindOptions, StyleChoice};
use ed_editor::{Edit, Editor, Motion};
use ed_model::doc::{Align, BlockId, Highlight, Pos};
use ed_model::history::History;
use ed_model::suggest::Proposed;
use ed_render::DisplayList;
use ed_text::Shaper;
use ed_ui::actions::{Bold, Copy, Cut, Italic, Paste, PasteText, Redo, Undo};
use ed_ui::{EditState, FormatCommand, FormatState, ParaAlign, StyleName};
use gpui::{
    App, Bounds, ClipboardItem, ContentMask, Context, CursorStyle, Div, ElementId,
    ElementInputHandler, Entity, EntityInputHandler, FocusHandle, Focusable, GlobalElementId,
    Hitbox, HitboxBehavior, InspectorElementId, KeyBinding, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, ScrollEvent, Style, UTF16Selection, WeakEntity, Window,
    actions, div, fill, point, prelude::*, px, relative, rgb, size,
};

use crate::copied;
use crate::options::Options;
use crate::paint::Painter;

mod bar;
mod commands;
mod comments;
mod counting;
mod design;
pub(crate) mod design_default;
mod design_text;
mod design_themes;
pub(crate) mod equation;
mod headers;
mod home;
mod layout;
mod layout_borders;
mod layout_dialogs;
mod layout_hyphens;
mod navigation;
mod objects;
mod objects_chart;
mod objects_diagram;
pub(crate) mod objects_drawn;
pub(crate) use objects_drawn::{with_density, with_text, write_png};
mod objects_pane;
mod objects_screen;
mod objects_special;
mod pasting;
mod proposals;
mod protect;
mod refs;
mod refs_authorities;
mod refs_dialogs;
mod refs_index;
mod refs_merge;
mod refs_merge_dialogs;
mod refs_merge_finish;
mod refs_merge_list;
mod refs_merge_pages;
mod refs_merge_pane;
mod refs_merge_typed;
mod refs_notes;
pub(crate) mod refs_parts;
mod refs_sources;
mod review;
mod review_access;
mod review_aloud;
mod review_pane;
mod ruler;
pub(crate) mod spell;
pub(crate) mod spell_dialogs;
mod spell_menu;
mod spell_pane;
pub(crate) mod spell_synonyms;
pub(crate) mod spell_words;
mod split;
mod spread;
mod styles;
mod viewing;

pub use proposals::ProposalAsk;
pub use refs_merge_finish::{FinishMail, MailTo, people_text};

pub(crate) use design_themes::kept_fonts;
pub(crate) use objects::{doc_color, new_icon, paint as doc_paint};
pub(crate) use objects_chart::chart_with;

pub const CONTEXT: &str = "Document";

/// Grey space beside the pages when the window is narrow.
const PAGE_GAP: f32 = 20.0;
const SCROLLBAR_WIDTH: f32 = 12.0;
const THUMB_MIN: f32 = 24.0;
const THUMB: u32 = 0xc2c2c2;

// Undo merge keys: consecutive edits with one of these join one step.
const TYPING: u64 = 1;
const BACKSPACE: u64 = 2;
const DELETE: u64 = 3;

/// Lets the window choose the shaper at run time.
pub struct AppShaper(pub Box<dyn Shaper>);

impl Shaper for AppShaper {
    fn shape(&self, text: &str, size: f32) -> ed_text::ShapedText {
        self.0.shape(text, size)
    }
    fn graphemes(&self, text: &str) -> Vec<usize> {
        self.0.graphemes(text)
    }
    fn line_breaks(&self, text: &str) -> Vec<usize> {
        self.0.line_breaks(text)
    }
    fn word_at(&self, text: &str, at: usize) -> Range<usize> {
        self.0.word_at(text, at)
    }
    fn outline(&self, font: ed_render::FontId, glyph: u32, size: f32) -> Vec<ed_render::PathCmd> {
        self.0.outline(font, glyph, size)
    }
    fn shape_runs(&self, text: &str, runs: &[ed_text::StyledRun]) -> ed_text::ShapedText {
        self.0.shape_runs(text, runs)
    }
    fn match_font(&self, name: &str) -> ed_text::FontMatch {
        self.0.match_font(name)
    }
    fn origin(&self, font: ed_text::FontId) -> Option<ed_text::FontOrigin> {
        self.0.origin(font)
    }
    fn share_above(&self, font: ed_text::FontId) -> Option<f32> {
        self.0.share_above(font)
    }
}

macro_rules! motions {
    ($($move:ident $select:ident $key:literal $motion:ident;)*) => {
        actions!(document, [$($move, $select,)*]);

        fn motion_bindings() -> Vec<KeyBinding> {
            vec![$(
                KeyBinding::new($key, $move, Some(CONTEXT)),
                KeyBinding::new(concat!("shift-", $key), $select, Some(CONTEXT)),
            )*]
        }

        fn on_motions(div: Div, cx: &mut Context<DocumentView>) -> Div {
            div $(
                .on_action(cx.listener(|v, _: &$move, w, cx| v.motion(Motion::$motion, false, w, cx)))
                .on_action(cx.listener(|v, _: &$select, w, cx| v.motion(Motion::$motion, true, w, cx)))
            )*
        }

        #[cfg(test)]
        const MOTION_KEYS: &[(&str, Motion)] = &[$(($key, Motion::$motion),)*];
    };
}

motions! {
    MoveLeft SelectLeft "left" Left;
    MoveRight SelectRight "right" Right;
    MoveUp SelectUp "up" Up;
    MoveDown SelectDown "down" Down;
    MoveWordLeft SelectWordLeft "ctrl-left" WordLeft;
    MoveWordRight SelectWordRight "ctrl-right" WordRight;
    MoveLineStart SelectLineStart "home" LineStart;
    MoveLineEnd SelectLineEnd "end" LineEnd;
    MoveDocStart SelectDocStart "ctrl-home" DocStart;
    MoveDocEnd SelectDocEnd "ctrl-end" DocEnd;
}

actions!(
    document,
    [
        Backspace,
        Delete,
        Newline,
        LineBreak,
        Tab,
        BackTab,
        SelectAll,
        Underline,
        AlignLeft,
        AlignCenter,
        AlignRight,
        Justify,
        PageBreak,
        CloseHeader
    ]
);

pub fn key_bindings() -> Vec<KeyBinding> {
    let mut v = motion_bindings();
    v.extend([
        KeyBinding::new("backspace", Backspace, Some(CONTEXT)),
        KeyBinding::new("shift-backspace", Backspace, Some(CONTEXT)),
        KeyBinding::new("delete", Delete, Some(CONTEXT)),
        KeyBinding::new("enter", Newline, Some(CONTEXT)),
        KeyBinding::new("shift-enter", LineBreak, Some(CONTEXT)),
        KeyBinding::new("ctrl-enter", PageBreak, Some(CONTEXT)),
        KeyBinding::new("escape", CloseHeader, Some(CONTEXT)),
        KeyBinding::new("tab", Tab, Some(CONTEXT)),
        KeyBinding::new("shift-tab", BackTab, Some(CONTEXT)),
        KeyBinding::new("ctrl-b", Bold, Some(CONTEXT)),
        KeyBinding::new("ctrl-i", Italic, Some(CONTEXT)),
        KeyBinding::new("ctrl-u", Underline, Some(CONTEXT)),
        KeyBinding::new("ctrl-l", AlignLeft, Some(CONTEXT)),
        KeyBinding::new("ctrl-e", AlignCenter, Some(CONTEXT)),
        KeyBinding::new("ctrl-r", AlignRight, Some(CONTEXT)),
        KeyBinding::new("ctrl-j", Justify, Some(CONTEXT)),
        KeyBinding::new("ctrl-a", SelectAll, Some(CONTEXT)),
        KeyBinding::new("ctrl-c", Copy, Some(CONTEXT)),
        KeyBinding::new("ctrl-insert", Copy, Some(CONTEXT)),
        KeyBinding::new("ctrl-x", Cut, Some(CONTEXT)),
        KeyBinding::new("shift-delete", Cut, Some(CONTEXT)),
        KeyBinding::new("ctrl-v", Paste, Some(CONTEXT)),
        KeyBinding::new("ctrl-shift-v", PasteText, Some(CONTEXT)),
        KeyBinding::new("shift-insert", Paste, Some(CONTEXT)),
        KeyBinding::new("ctrl-z", Undo, Some(CONTEXT)),
        KeyBinding::new("ctrl-y", Redo, Some(CONTEXT)),
        KeyBinding::new("ctrl-shift-z", Redo, Some(CONTEXT)),
    ]);
    v.extend(commands::key_bindings());
    v.extend(viewing::key_bindings());
    v.extend(bar::key_bindings());
    v.extend(comments::key_bindings());
    v.extend(proposals::key_bindings());
    v.extend(protect::key_bindings());
    v.extend(objects_diagram::key_bindings());
    v
}

/// Clipboard text uses `\n` inside the document, whatever the source used.
pub fn normalize_newlines(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n")
}

pub enum Doc {
    /// A formatted document on pages: the Word page.
    Word(Box<DocEditor<AppShaper>>),
    /// Plain text filling the window: the bare measuring window.
    Editor(Box<Editor<AppShaper>>),
    /// A fixed display list, for checking painting without the editor.
    Fixed(AppShaper, DisplayList),
}

#[derive(Default)]
struct Timing {
    build: Vec<Duration>,
    paint: Vec<Duration>,
    interval: Vec<Duration>,
    last_paint: Option<Instant>,
    frame: u64,
}

fn summary(name: &str, v: &[Duration]) -> String {
    if v.is_empty() {
        return format!("{name}: none");
    }
    let mut ms: Vec<f64> = v.iter().map(|d| d.as_secs_f64() * 1000.0).collect();
    ms.sort_by(f64::total_cmp);
    let at = |q: f64| ms[((ms.len() - 1) as f64 * q).round() as usize];
    format!(
        "{name}: median {:.2} ms, p95 {:.2} ms, max {:.2} ms",
        at(0.5),
        at(0.95),
        ms[ms.len() - 1]
    )
}

/// Where the pages and the scroll bar are, in window coordinates, for a
/// page area with `bounds`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageGeometry {
    /// Left edge of the pages and the viewport's top: the display list's
    /// origin.
    pub origin: gpui::Point<Pixels>,
    pub page_width: f32,
    pub thumb: Option<Bounds<Pixels>>,
}

impl PageGeometry {
    /// `offset` is how far the content is scrolled and `content` its
    /// height, both including the grey gap above and below the pages.
    pub fn new(bounds: Bounds<Pixels>, page_width: f32, offset: f64, content: f64) -> Self {
        let (w, h) = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
        let left =
            bounds.origin.x.as_f32() + ((w - SCROLLBAR_WIDTH - page_width) / 2.0).max(PAGE_GAP);
        let thumb = (content > h as f64 + 0.5).then(|| {
            let thumb_h = (h * h / content as f32).clamp(THUMB_MIN.min(h), h);
            let range = (content - h as f64).max(1.0);
            let y = (offset / range).clamp(0.0, 1.0) as f32 * (h - thumb_h);
            Bounds::new(
                point(
                    bounds.origin.x + px(w - SCROLLBAR_WIDTH + 2.0),
                    bounds.origin.y + px(y),
                ),
                size(px(SCROLLBAR_WIDTH - 4.0), px(thumb_h)),
            )
        });
        Self {
            origin: point(px(left), bounds.origin.y),
            page_width,
            thumb,
        }
    }

    /// The part of `bounds` the pages take, for the I-beam cursor.
    pub fn page_area(&self, bounds: Bounds<Pixels>) -> Bounds<Pixels> {
        Bounds::new(
            point(self.origin.x, bounds.origin.y),
            size(px(self.page_width), bounds.size.height),
        )
        .intersect(&bounds)
    }
}

/// A scroll bar drag: where the mouse and the scroll offset started.
#[derive(Clone, Copy)]
struct ThumbDrag {
    mouse_y: f32,
    offset: f64,
}

/// What is under the mouse, for its cursor.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Under {
    #[default]
    Text,
    /// A link, with Ctrl held down.
    Link,
    /// The line between two columns of a table.
    ColumnLine,
    /// A picture or shape, or a handle of one.
    Object(CursorStyle),
}

pub struct DocumentView {
    focus: FocusHandle,
    doc: Doc,
    /// Undo for the bare window's plain editor; the Word page's editor
    /// keeps its own.
    history: History<Editor<AppShaper>>,
    /// What was last copied in this window with its formatting, used when
    /// the clipboard still holds its text.
    clip: Option<pasting::Kept>,
    /// Another one for each document that was in this view.
    doc_number: u64,
    painter: Painter,
    options: Options,
    /// Draw the Word page around the text.
    page: bool,
    /// Top left of the text in the window.
    origin: gpui::Point<Pixels>,
    bounds: Bounds<Pixels>,
    viewport: (f32, f32),
    selecting: bool,
    thumb_drag: Option<ThumbDrag>,
    under: Under,
    column_drag: Option<ColumnLine>,
    objects: objects::Mouse,
    charts: objects_chart::Charts,
    /// How much larger than life the page is shown.
    zoom: f32,
    /// How far a page wider than the view is moved to the left.
    pan: f32,
    /// Bring the caret into view sideways, too.
    follow: bool,
    bar: Option<bar::Bar>,
    /// What was looked for last.
    finding: (String, FindOptions),
    painting: Option<commands::Painting>,
    /// The command being carried out is only to be looked at.
    trying: bool,
    /// The pages are being counted.
    counting: bool,
    /// Taken with Ctrl+Shift+C.
    copied_format: Option<Brush>,
    notes: comments::Notes,
    /// What the assistant proposes and the user has not accepted.
    proposals: proposals::OnPage,
    styles: styles::Styles,
    navigation: Option<Entity<navigation::NavigationPane>>,
    ruler: ruler::RulerBar,
    split: Option<split::Split>,
    /// Set while pages stand side by side.
    spread: Option<spread::Spread>,
    protecting: Option<protect::Asking>,
    mail: refs_merge::Mail,
    review_pane: WeakEntity<review_pane::ReviewPane>,
    access_pane: WeakEntity<review_access::AccessPane>,
    proof: spell::Proof,
    spell_pane: WeakEntity<spell_pane::SpellPane>,
    aloud: Option<review_aloud::Aloud>,
    synonym_pane: WeakEntity<spell_synonyms::ThesaurusPane>,
    timing: Timing,
    bench_left: Option<u32>,
}

impl DocumentView {
    pub fn new(mut doc: Doc, options: Options, page: bool, cx: &mut Context<Self>) -> Self {
        if let Doc::Word(e) = &mut doc {
            // For tracked changes and comments.
            let name = std::env::var("USERNAME").unwrap_or_default();
            e.set_author(if name.is_empty() { "Author" } else { &name });
            e.set_local_offset(review::local_ahead() as i32);
            e.set_divider(layout_hyphens::divider());
            cx.observe_global::<spell_words::Speller>(|_, cx| cx.notify())
                .detach();
        }
        Self {
            focus: cx.focus_handle(),
            doc,
            history: History::new(),
            clip: None,
            doc_number: 0,
            painter: Painter::new(options.glyphs),
            bench_left: options.bench,
            options,
            page,
            origin: point(px(0.0), px(0.0)),
            bounds: Bounds::default(),
            viewport: (0.0, 0.0),
            selecting: false,
            thumb_drag: None,
            under: Under::default(),
            column_drag: None,
            objects: objects::Mouse::default(),
            charts: objects_chart::Charts::default(),
            zoom: 1.0,
            pan: 0.0,
            follow: false,
            bar: None,
            finding: Default::default(),
            painting: None,
            trying: false,
            counting: false,
            copied_format: None,
            notes: Default::default(),
            proposals: Default::default(),
            styles: styles::Styles::default(),
            navigation: None,
            ruler: ruler::RulerBar::default(),
            split: None,
            spread: None,
            protecting: None,
            mail: refs_merge::Mail::default(),
            review_pane: WeakEntity::new_invalid(),
            access_pane: WeakEntity::new_invalid(),
            proof: spell::Proof::default(),
            spell_pane: WeakEntity::new_invalid(),
            aloud: None,
            synonym_pane: WeakEntity::new_invalid(),
            timing: Timing::default(),
        }
    }

    /// The Word page's editor.
    pub fn word(&self) -> Option<&DocEditor<AppShaper>> {
        match &self.doc {
            Doc::Word(e) => Some(e),
            _ => None,
        }
    }

    pub fn word_mut(&mut self) -> Option<&mut DocEditor<AppShaper>> {
        match &mut self.doc {
            Doc::Word(e) => Some(e),
            _ => None,
        }
    }

    /// Puts `doc` on the page with an empty undo history.
    pub fn set_document(&mut self, mut doc: ed_model::doc::Doc, cx: &mut Context<Self>) {
        spell_words::Speller::new_language(&mut doc, cx);
        self.doc_number += 1;
        match &mut self.doc {
            Doc::Word(e) => e.set_document(doc),
            Doc::Editor(e) => {
                e.select_all();
                e.insert("");
            }
            Doc::Fixed(..) => {}
        }
        self.history = History::new();
        self.bar = None;
        self.painting = None;
        self.protecting = None;
        self.mail.forget();
        self.notes = Default::default();
        self.forget_ignored();
        self.stop_reading(cx);
        self.pan = 0.0;
        cx.notify();
    }

    /// Applies suggested operations as one undo step, or says in plain
    /// words why the document was left as it is.
    pub fn accept_proposed(
        &mut self,
        label: &str,
        ops: &[&Proposed<ed_model::doc::Doc>],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let Some(e) = self.word_mut() else {
            return Err("There is no document to change.".into());
        };
        let result = e.accept_proposed(label, ops);
        self.changed(window, cx);
        result.map_err(|e| match e {
            AcceptError::Conflict(_) => {
                "Not accepted: the text changed since this was suggested.".to_owned()
            }
            AcceptError::Failed(e) => format!("Not accepted: {e}."),
        })
    }

    pub fn contents_are_right(&mut self) -> bool {
        self.word_mut().is_some_and(|e| e.contents_are_right())
    }

    /// A table of contents follows what was accepted last, in the same step
    /// to undo.
    pub fn renew_contents(
        &mut self,
        busy: &[ed_model::doc_ops::DocTarget],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(e) = self.word_mut() {
            e.renew_contents(busy);
            self.changed(window, cx);
        }
    }

    /// Selects the paragraph `block` and scrolls to it. Returns false when
    /// there is none.
    pub fn show_block(
        &mut self,
        block: BlockId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(e) = self.word_mut() else {
            return false;
        };
        let Some(len) = e.doc().paragraph(block).map(|p| p.text.len()) else {
            return false;
        };
        e.select_range(Pos::new(block, 0), Pos::new(block, len));
        self.selection_changed(window, cx);
        true
    }

    /// For the title strip, ribbon and status bar.
    pub fn edit_state(&self) -> EditState {
        match &self.doc {
            Doc::Word(e) => EditState {
                can_undo: e.can_undo(),
                can_redo: e.can_redo(),
                has_selection: e.has_selection(),
                words: Some(e.word_count()),
            },
            Doc::Editor(e) => {
                let (a, h) = e.selection();
                EditState {
                    can_undo: self.history.can_undo(),
                    can_redo: self.history.can_redo(),
                    has_selection: a != h,
                    words: Some(e.word_count()),
                }
            }
            Doc::Fixed(..) => EditState::default(),
        }
    }

    /// Formatting at the caret, for the ribbon.
    pub fn format_state(&self) -> FormatState {
        let Doc::Word(e) = &self.doc else {
            return FormatState::default();
        };
        let c = e.char_state();
        let p = e.para_state();
        FormatState {
            bold: c.bold,
            italic: c.italic,
            underline: c.underline,
            strike: c.strike,
            align: match p.align {
                Some(Align::Center) => ParaAlign::Center,
                Some(Align::Right) => ParaAlign::Right,
                Some(Align::Justify | Align::Distribute) => ParaAlign::Justify,
                _ => ParaAlign::Left,
            },
            style: p.style.map(|(_, name)| name),
            bullets: p.bullets,
            numbers: p.numbers,
            size: c.size,
            font: c.font,
            color: c.color,
        }
    }

    /// "Page 2 of 5" for the status bar.
    pub fn page_status(&mut self) -> Option<String> {
        if !self.on_paper() {
            return None;
        }
        let (page, pages) = self.word_mut()?.page_info();
        Some(format!("Page {page} of {pages}"))
    }

    /// Carries out a formatting command from the ribbon or a key.
    pub fn format(&mut self, command: FormatCommand, window: &mut Window, cx: &mut Context<Self>) {
        let Doc::Word(e) = &mut self.doc else {
            return;
        };
        match command {
            FormatCommand::Bold => e.toggle_bold(),
            FormatCommand::Italic => e.toggle_italic(),
            FormatCommand::Underline => e.toggle_underline(),
            FormatCommand::Strike => e.toggle_strike(),
            FormatCommand::Align(a) => e.set_align(match a {
                ParaAlign::Left => Align::Left,
                ParaAlign::Center => Align::Center,
                ParaAlign::Right => Align::Right,
                ParaAlign::Justify => Align::Justify,
            }),
            FormatCommand::Bullets => e.toggle_bullets(),
            FormatCommand::Numbers => e.toggle_numbers(),
            FormatCommand::Indent(more) => e.indent(more),
            FormatCommand::Style(s) => e.apply_style(match s {
                StyleName::Normal => StyleChoice::Normal,
                StyleName::Heading1 => StyleChoice::Heading1,
                StyleName::Heading2 => StyleChoice::Heading2,
                StyleName::Title => StyleChoice::Title,
            }),
            FormatCommand::Size(pt) => e.set_size(pt),
            FormatCommand::Grow(up) => {
                let now = e.char_state().size.unwrap_or(11.0);
                e.set_size(next_size(now, up));
            }
            FormatCommand::Font(name) => e.set_font(&name),
            FormatCommand::Color(c) => e.set_color(c),
            FormatCommand::Highlight(h) => e.set_highlight(h.map(highlight_of)),
            FormatCommand::LineSpacing(l) => e.set_line_spacing(l),
            FormatCommand::ParaSpacing(before, after) => e.set_spacing(before, after),
        }
        self.changed(window, cx);
    }

    fn page_break(&mut self, _: &PageBreak, w: &mut Window, cx: &mut Context<Self>) {
        self.word_edit(w, cx, |e| e.page_break());
    }

    fn close_header(&mut self, _: &CloseHeader, w: &mut Window, cx: &mut Context<Self>) {
        self.escape(w, cx);
    }

    fn editor(&mut self) -> Option<&mut Editor<AppShaper>> {
        match &mut self.doc {
            Doc::Editor(e) => Some(e),
            _ => None,
        }
    }

    fn local(&self, p: gpui::Point<Pixels>) -> ed_render::Point {
        ed_render::Point {
            x: (p.x - self.origin.x).as_f32() / self.zoom,
            y: (p.y - self.origin.y).as_f32() / self.zoom,
        }
    }

    fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.notify_text_input_changed(&self.focus);
        self.follow = true;
        self.drop_counts();
        cx.notify();
    }

    fn selection_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.notify_text_selection_changed(&self.focus);
        self.follow = true;
        cx.notify();
    }

    fn motion(&mut self, m: Motion, extend: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.turn_by_key(m, cx) {
            return;
        }
        if let Doc::Word(e) = &mut self.doc {
            e.move_cursor(m, extend);
            self.selection_changed(window, cx);
        } else if let Some(e) = self.editor() {
            e.move_cursor(m, extend);
            self.history.end_merge();
            self.selection_changed(window, cx);
        }
    }

    /// Apply `edit` as an undo step, joining the previous step if that had
    /// the same `merge` key and nothing came between.
    fn apply(
        &mut self,
        edit: Edit,
        label: &str,
        merge: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Doc::Editor(e) = &mut self.doc else {
            return;
        };
        let (a, h) = e.selection();
        if a != h {
            // Typing over a selection starts a new step.
            self.history.end_merge();
        }
        let run = |tx: &mut ed_model::history::Transaction<'_, _>| tx.apply(&edit);
        // `NoChange` leaves no step; the selection may still have moved.
        let _ = match merge {
            Some(key) => self.history.transact_merging(e.as_mut(), label, key, run),
            None => self.history.transact(e.as_mut(), label, run),
        };
        self.changed(window, cx);
    }

    fn selected_text(&mut self) -> Option<String> {
        if let Doc::Word(e) = &self.doc {
            return e.has_selection().then(|| e.selected_text());
        }
        let e = self.editor()?;
        let (a, h) = e.selection();
        (a != h).then(|| e.text_in(a.min(h)..a.max(h)))
    }

    /// Runs `f` on the Word editor, then reports the change.
    fn word_edit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut DocEditor<AppShaper>),
    ) -> bool {
        let Doc::Word(e) = &mut self.doc else {
            return false;
        };
        if self.trying {
            e.try_out(f);
            cx.notify();
            return true;
        }
        e.end_trial();
        f(e);
        self.changed(window, cx);
        true
    }

    fn backspace(&mut self, _: &Backspace, w: &mut Window, cx: &mut Context<Self>) {
        if !self.word_edit(w, cx, |e| e.backspace()) {
            self.apply(Edit::Backspace, "Delete", Some(BACKSPACE), w, cx);
        }
    }
    fn delete(&mut self, _: &Delete, w: &mut Window, cx: &mut Context<Self>) {
        if !self.word_edit(w, cx, |e| e.delete_forward()) {
            self.apply(Edit::DeleteForward, "Delete", Some(DELETE), w, cx);
        }
    }
    fn newline(&mut self, _: &Newline, w: &mut Window, cx: &mut Context<Self>) {
        self.correct_typing('\n', true, cx);
        if !self.word_edit(w, cx, |e| e.newline()) {
            self.apply(Edit::Insert("\n".into()), "New paragraph", None, w, cx);
        }
    }
    fn line_break(&mut self, _: &LineBreak, w: &mut Window, cx: &mut Context<Self>) {
        if !self.word_edit(w, cx, |e| e.line_break()) {
            self.apply(Edit::Insert("\n".into()), "New paragraph", None, w, cx);
        }
    }
    fn tab(&mut self, _: &Tab, w: &mut Window, cx: &mut Context<Self>) {
        if !self.word_edit(w, cx, |e| e.tab(false)) {
            self.apply(Edit::Insert("\t".into()), "Typing", Some(TYPING), w, cx);
        }
    }
    fn back_tab(&mut self, _: &BackTab, w: &mut Window, cx: &mut Context<Self>) {
        self.word_edit(w, cx, |e| e.tab(true));
    }
    fn bold(&mut self, _: &Bold, w: &mut Window, cx: &mut Context<Self>) {
        self.format(FormatCommand::Bold, w, cx);
    }
    fn italic(&mut self, _: &Italic, w: &mut Window, cx: &mut Context<Self>) {
        self.format(FormatCommand::Italic, w, cx);
    }
    fn underline(&mut self, _: &Underline, w: &mut Window, cx: &mut Context<Self>) {
        self.format(FormatCommand::Underline, w, cx);
    }
    fn align_left(&mut self, _: &AlignLeft, w: &mut Window, cx: &mut Context<Self>) {
        self.format(FormatCommand::Align(ParaAlign::Left), w, cx);
    }
    fn align_center(&mut self, _: &AlignCenter, w: &mut Window, cx: &mut Context<Self>) {
        self.format(FormatCommand::Align(ParaAlign::Center), w, cx);
    }
    fn align_right(&mut self, _: &AlignRight, w: &mut Window, cx: &mut Context<Self>) {
        self.format(FormatCommand::Align(ParaAlign::Right), w, cx);
    }
    fn justify(&mut self, _: &Justify, w: &mut Window, cx: &mut Context<Self>) {
        self.format(FormatCommand::Align(ParaAlign::Justify), w, cx);
    }
    fn select_all(&mut self, _: &SelectAll, w: &mut Window, cx: &mut Context<Self>) {
        if let Doc::Word(e) = &mut self.doc {
            e.select_all();
            self.selection_changed(w, cx);
        } else if let Some(e) = self.editor() {
            e.select_all();
            self.history.end_merge();
            self.selection_changed(w, cx);
        }
    }
    fn undo(&mut self, _: &Undo, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(word) = self.corrected_last() {
            cx.global_mut::<spell_words::Speller>().never(&word);
        }
        match &mut self.doc {
            Doc::Word(e) => {
                e.undo();
            }
            Doc::Editor(e) => {
                // Inverses are plain replacements, which always apply.
                let _ = self.history.undo(e.as_mut());
            }
            Doc::Fixed(..) => return,
        }
        self.changed(w, cx);
    }
    fn redo(&mut self, _: &Redo, w: &mut Window, cx: &mut Context<Self>) {
        match &mut self.doc {
            Doc::Word(e) => {
                e.redo();
            }
            Doc::Editor(e) => {
                let _ = self.history.redo(e.as_mut());
            }
            Doc::Fixed(..) => return,
        }
        self.changed(w, cx);
    }
    /// Copies the selection: plain text for other programs, and the
    /// formatting kept here for pasting in Nexis.
    fn copy_selection(&mut self, cx: &mut Context<Self>) -> bool {
        if let Doc::Word(e) = &self.doc {
            let Some(clip) = e.copy() else {
                return false;
            };
            let content = e.content_of(&clip);
            let part = e.copy_along().map(std::sync::Arc::new);
            let mark = part.as_ref().map(|_| copied::mark());
            let html = copied::html(&content, ed_html::Kind::Text, mark.as_deref());
            let picture = copied::lone_picture(&content);
            let text =
                Some(clipboard_text(&clip.text)).filter(|t| picture.is_none() || !t.is_empty());
            let number = copied::put(text, html, picture.map(|p| (p, 1.0)), None, cx);
            if let (Some(part), Some(mark)) = (part.clone(), mark) {
                let write = move || {
                    let part = ed_editor::rich::part_to_save(&part)?;
                    ed_docx::save_new(&part).ok()
                };
                copied::leave(&mark, "docx", write, cx);
            }
            self.clip = Some(pasting::Kept {
                number,
                doc: self.doc_number,
                clip,
                part,
            });
            return true;
        }
        match self.selected_text() {
            Some(text) => {
                ed_ui::clipboard::write(cx, ClipboardItem::new_string(text));
                true
            }
            None => false,
        }
    }
    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        self.copy_selection(cx);
    }
    fn cut(&mut self, _: &Cut, w: &mut Window, cx: &mut Context<Self>) {
        if !self.copy_selection(cx) {
            return;
        }
        if !self.word_edit(w, cx, |e| e.delete_selection("Cut")) {
            self.apply(Edit::Insert(String::new()), "Cut", None, w, cx);
        }
    }

    fn page_geometry(&self) -> Option<PageGeometry> {
        let Doc::Word(e) = &self.doc else {
            return None;
        };
        let z = self.zoom;
        if let Some((top, all)) = self.spread_scrolled() {
            let wide = self.bounds.size.width.as_f32();
            let g = PageGeometry::new(self.bounds, wide, f64::from(top), f64::from(all));
            return Some(PageGeometry {
                origin: self.bounds.origin,
                ..g
            });
        }
        let page = e.page_width() * z;
        let (offset, content) = (e.scroll_offset(), e.content_height());
        let (offset, content) = (offset * f64::from(z), content * f64::from(z));
        let mut g = PageGeometry::new(self.bounds, page, offset, content);
        let free = self.bounds.size.width.as_f32() - SCROLLBAR_WIDTH;
        if !self.on_paper() {
            g.origin.x = self.bounds.origin.x;
        } else if self.notes.shown {
            g.origin.x = self.bounds.origin.x + px(self.left_with_cards(free, page));
        }
        g.origin.x -= px(self.pan.min(self.most_pan()));
        Some(g)
    }

    /// How far a page wider than the view can be moved.
    fn most_pan(&self) -> f32 {
        let page = self.word().map_or(0.0, |e| e.page_width()) * self.zoom;
        let free = self.bounds.size.width.as_f32() - SCROLLBAR_WIDTH;
        if !self.on_paper() {
            return (page - self.view_room()).max(0.0);
        }
        (page + 2.0 * PAGE_GAP - free).max(0.0)
    }

    /// Moves the page sideways until the caret is in view.
    fn bring_caret(&mut self) {
        let most = self.most_pan();
        self.pan = self.pan.clamp(0.0, most);
        if !std::mem::take(&mut self.follow) || most == 0.0 {
            return;
        }
        let (z, bounds) = (self.zoom, self.bounds);
        let Some(page) = self.page_geometry() else {
            return;
        };
        let Some(e) = self.word_mut() else { return };
        let x = (page.origin.x - bounds.origin.x).as_f32() + e.caret_box().x * z;
        let right = bounds.size.width.as_f32() - SCROLLBAR_WIDTH - PAGE_GAP;
        let off = (x - right).max(0.0) + (x - PAGE_GAP).min(0.0);
        self.pan = (self.pan + off).clamp(0.0, most);
    }

    fn mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let right = self.bounds.origin.x + self.bounds.size.width;
        if let Some(g) = self.page_geometry()
            && ev.position.x >= right - px(SCROLLBAR_WIDTH)
        {
            if let (Some((top, _)), Some(thumb)) = (self.spread_scrolled(), g.thumb) {
                let y = ev.position.y;
                let step = self.viewport.1 * 0.9;
                let top = match thumb.contains(&point(thumb.origin.x, y)) {
                    true => top,
                    false if y < thumb.origin.y => (top - step).max(0.0),
                    false => top + step,
                };
                self.scroll_spread(top, cx);
                self.thumb_drag = Some(ThumbDrag {
                    mouse_y: y.as_f32(),
                    offset: f64::from(top),
                });
                return;
            }
            if let (Some(thumb), Doc::Word(e)) = (g.thumb, &mut self.doc) {
                let y = ev.position.y;
                if y < thumb.origin.y || y > thumb.origin.y + thumb.size.height {
                    // Page up or down towards the click.
                    let page = self.viewport.1 * 0.9 / self.zoom;
                    e.scroll_by(if y < thumb.origin.y { -page } else { page });
                }
                self.thumb_drag = Some(ThumbDrag {
                    mouse_y: y.as_f32(),
                    offset: e.scroll_offset(),
                });
                cx.notify();
            }
            return;
        }
        if self.object_down(ev, window, cx) {
            return;
        }
        let at = self.local(ev.position);
        if let Doc::Word(e) = &mut self.doc {
            // Links are only opened this way, never by themselves.
            if ev.modifiers.control {
                if let Some(url) = e.link_under(at) {
                    ed_ui::outside::open_url(&url, cx);
                    return;
                }
                if e.follow_link(at) {
                    return self.selection_changed(window, cx);
                }
            }
            if let Some(line) = e.column_line(at) {
                self.column_drag = Some(line);
                e.drag_column(line, at.x);
                cx.notify();
                return;
            }
            if ev.click_count >= 2 && !ev.modifiers.shift {
                match ev.click_count {
                    2 => e.double_click(at),
                    _ => e.select_paragraph_at(at),
                }
                self.selecting = false;
            } else {
                e.click(at, ev.modifiers.shift);
                self.selecting = true;
            }
            self.selection_changed(window, cx);
            return;
        }
        self.history.end_merge();
        let Some(e) = self.editor() else { return };
        if ev.click_count >= 2 && !ev.modifiers.shift {
            match ev.click_count {
                2 => e.select_word_at(at),
                _ => e.select_paragraph_at(at),
            }
            self.selecting = false;
        } else {
            e.click(at, ev.modifiers.shift);
            self.selecting = true;
        }
        self.selection_changed(window, cx);
    }

    fn mouse_up(&mut self, ev: &MouseUpEvent, w: &mut Window, cx: &mut Context<Self>) {
        if self.object_up(ev.modifiers.shift, w, cx) {
            return;
        }
        if let Some(line) = self.column_drag.take() {
            let x = self.local(ev.position).x;
            self.word_edit(w, cx, |e| {
                e.move_column(line, x);
            });
        }
        if self.painting.is_some() && self.thumb_drag.is_none() {
            self.paint_selection(w, cx);
        }
        self.selecting = false;
        self.thumb_drag = None;
    }

    /// Notes what is under the mouse while no button is down.
    fn hover(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        let at = self.local(ev.position);
        let object = self.object_cursor(at);
        let Some(e) = self.word_mut() else { return };
        let mut linked = || e.link_under(at).is_some() || e.link_place(at).is_some();
        let under = if ev.modifiers.control && linked() {
            Under::Link
        } else if let Some(cursor) = object {
            Under::Object(cursor)
        } else if e.column_line(at).is_some() {
            Under::ColumnLine
        } else {
            Under::Text
        };
        if self.under != under {
            self.under = under;
            cx.notify();
        }
    }

    fn mouse_move(&mut self, ev: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(drag) = self.thumb_drag {
            if ev.pressed_button != Some(MouseButton::Left) {
                self.thumb_drag = None;
                return;
            }
            let h = self.viewport.1;
            if let Some((_, all)) = self.spread_scrolled() {
                let thumb = self.page_geometry().and_then(|g| g.thumb);
                let long = thumb.map_or(0.0, |t| t.size.height.as_f32());
                let moved = ev.position.y.as_f32() - drag.mouse_y;
                let to = drag.offset as f32 + moved * (all - h) / (h - long).max(1.0);
                return self.scroll_spread(to, cx);
            }
            if let (Some(g), Doc::Word(e)) = (self.page_geometry(), &mut self.doc)
                && let Some(thumb) = g.thumb
            {
                let track = (h - thumb.size.height.as_f32()).max(1.0) as f64;
                let range = e.content_height() - (h / self.zoom) as f64;
                let moved = (ev.position.y.as_f32() - drag.mouse_y) as f64;
                let want = drag.offset + moved * range / track;
                e.scroll_by((want - e.scroll_offset()) as f32);
                cx.notify();
            }
            return;
        }
        self.come_to(ev.position);
        if self.object_move(ev, cx) {
            return;
        }
        if let Some(line) = self.column_drag {
            let at = self.local(ev.position);
            if let Some(e) = self.word_mut() {
                if ev.pressed_button == Some(MouseButton::Left) {
                    e.drag_column(line, at.x);
                } else {
                    e.end_drag();
                    self.column_drag = None;
                }
                cx.notify();
            }
            return;
        }
        if ev.pressed_button.is_none() {
            let part = self.part_at(ev.position);
            self.in_part(part, |v| v.hover(ev, cx));
        }
        if !self.selecting || ev.pressed_button != Some(MouseButton::Left) {
            self.selecting = false;
            return;
        }
        let at = self.local(ev.position);
        if let Doc::Word(e) = &mut self.doc {
            e.click(at, true);
            self.selection_changed(window, cx);
        } else if let Some(e) = self.editor() {
            e.click(at, true);
            self.selection_changed(window, cx);
        }
    }

    fn scroll(&mut self, ev: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let part = self.part_at(ev.position);
        self.in_part(part, |v| v.scroll_part(ev, cx));
    }

    fn scroll_part(&mut self, ev: &ScrollEvent, cx: &mut Context<Self>) {
        // One wheel line, about one line of text at the default sizes.
        let line = 22.0;
        let delta = ev.delta.pixel_delta(px(line));
        let (dx, dy) = (delta.x.as_f32(), delta.y.as_f32());
        if self.word().is_some() && ev.modifiers.control {
            let y = (ev.position.y - self.bounds.origin.y).as_f32();
            // One notch of the wheel is a tenth.
            let step = if dy > 0.0 { 0.1 } else { -0.1 };
            if dy != 0.0 {
                let zoom = ((self.zoom + step) * 10.0).round() / 10.0;
                self.set_zoom(zoom, Some(y), cx);
            }
            return;
        }
        if let Some((top, _)) = self.spread_scrolled() {
            return self.scroll_spread(top - dy, cx);
        }
        if self.reads() {
            if let Some(e) = self.word_mut().filter(|_| dy != 0.0) {
                e.turn_page(dy < 0.0);
            }
            return cx.notify();
        }
        let most = self.most_pan();
        if let Doc::Word(e) = &mut self.doc {
            let (dx, dy) = match ev.modifiers.shift && dx == 0.0 {
                true => (dy, 0.0),
                false => (dx, dy),
            };
            self.pan = (self.pan - dx).clamp(0.0, most);
            e.scroll_by(-dy / self.zoom);
            cx.notify();
        } else if let Some(e) = self.editor() {
            e.scroll_by(-dy);
            cx.notify();
        }
    }

    /// Prepaint: give the editor the element's size and take its display list.
    /// `pixel` is the size of one on the screen.
    fn build(
        &mut self,
        bounds: Bounds<Pixels>,
        focused: bool,
        pixel: f32,
        lower: bool,
    ) -> DisplayList {
        let start = Instant::now();
        self.bounds = bounds;
        let viewport = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
        let bench = self.bench_left.is_some();
        let resized = viewport != self.viewport;
        self.viewport = viewport;
        let z = self.zoom;
        let room = self.view_room();
        let reads = self.reads();
        let works = self.works_in(lower);
        let spread = self.spread.is_some();
        if spread && let Doc::Word(e) = &mut self.doc {
            e.set_cursor_visible(focused || bench);
        }
        if let Doc::Word(e) = &mut self.doc {
            e.hold_proposals(spread);
        }
        let drawn = spread.then(|| self.build_spread(bounds));
        let mut list = match &mut self.doc {
            _ if drawn.is_some() => drawn.unwrap_or_default(),
            Doc::Word(e) => {
                e.set_view_width(room / z);
                e.set_further_part(lower);
                e.set_viewport(viewport.1 / z);
                e.set_cursor_visible((focused || bench) && !reads && works);
                if bench && self.timing.frame > 0 {
                    e.scroll_by(97.0);
                }
                e.display_list()
            }
            Doc::Editor(e) => {
                if resized {
                    e.set_viewport(viewport.0, viewport.1);
                }
                e.set_cursor_visible(focused || bench);
                if bench && self.timing.frame > 0 {
                    e.scroll_by(97.0);
                }
                e.display_list()
            }
            Doc::Fixed(_, list) => list.clone(),
        };
        if !spread {
            self.object_marks(&mut list.items);
        }
        if z != 1.0 && !spread {
            let scale = ed_render::Scale {
                s: z,
                dx: 0.0,
                dy: 0.0,
            };
            for item in &mut list.items {
                *item = scale.item(item);
            }
        }
        // A thinner line would be gone where it falls between two pixels.
        for item in &mut list.items {
            if let ed_render::Item::Line { width, .. } = item {
                *width = width.max(pixel);
            }
        }
        if spread {
            self.notes.cards.clear();
            self.notes.shown = false;
            self.find_proposals();
        } else {
            if works {
                self.find_cards();
                self.find_proposals();
            }
            self.bring_caret();
        }
        if self.page && crate::dark::pages() {
            crate::dark::darken(&mut list);
        }
        if !spread {
            self.origin = self.page_geometry().map_or(bounds.origin, |g| g.origin);
        }
        self.timing.build.push(start.elapsed());
        list
    }

    /// The grey area around the pages; the editor paints the pages.
    fn paint_page(&self, bounds: Bounds<Pixels>, window: &mut Window) -> Option<PageGeometry> {
        let g = self.page_geometry()?;
        window.paint_quad(fill(bounds, ed_ui::theme::rgb(ed_ui::theme::CANVAS)));
        Some(g)
    }

    fn paint_list(
        &mut self,
        list: &DisplayList,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let start = Instant::now();
        let page = self.paint_page(bounds, window);
        let (shaper, media) = match &self.doc {
            Doc::Word(e) => (e.shaper(), Some(&e.shown_doc().media)),
            Doc::Editor(e) => (e.shaper(), None),
            Doc::Fixed(s, _) => (s, None),
        };
        self.painter
            .paint(list, self.origin, shaper, media, window, cx);
        if let Some(thumb) = page.and_then(|g| g.thumb) {
            window.paint_quad(fill(thumb, rgb(THUMB)).corner_radii(px(4.0)));
        }
        self.check_shown(cx);
        let paint = start.elapsed();
        let now = Instant::now();
        let t = &mut self.timing;
        if let Some(last) = t.last_paint.replace(now) {
            t.interval.push(now - last);
        }
        t.paint.push(paint);
        t.frame += 1;
        if self.options.timing {
            let ms = |d: Option<&Duration>| d.map_or(0.0, |d| d.as_secs_f64() * 1000.0);
            eprintln!(
                "frame {}: build {:.2} ms, paint {:.2} ms, since last {:.2} ms, {} glyphs, {} rasterised, scale {}",
                t.frame,
                ms(t.build.last()),
                ms(Some(&paint)),
                ms(t.interval.last()),
                self.painter.stats.glyphs,
                self.painter.stats.rasterised,
                window.scale_factor(),
            );
        }
        if let Some(left) = self.bench_left {
            if left > 1 {
                self.bench_left = Some(left - 1);
                window.request_animation_frame();
            } else {
                self.bench_left = None;
                self.print_summary();
                cx.quit();
            }
        }
    }

    fn print_summary(&self) {
        let t = &self.timing;
        // The first frame includes filling the glyph caches.
        let skip = |v: &[Duration]| v.get(1..).unwrap_or_default().to_vec();
        println!(
            "bench: glyphs={:?}, {}, {} frames, {} glyphs in last frame",
            self.options.glyphs,
            if self.page { "page" } else { "bare" },
            t.frame,
            self.painter.stats.glyphs
        );
        println!(
            "  first frame: build {:.2} ms, paint {:.2} ms",
            t.build.first().copied().unwrap_or_default().as_secs_f64() * 1000.0,
            t.paint.first().copied().unwrap_or_default().as_secs_f64() * 1000.0
        );
        println!("  {}", summary("build", &skip(&t.build)));
        println!("  {}", summary("paint", &skip(&t.paint)));
        println!("  {}", summary("frame interval", &t.interval));
    }
}

#[cfg(test)]
impl DocumentView {
    /// What it shows beside the document, for the test of all buttons.
    pub(crate) fn seen(&self) -> String {
        let e = self.word();
        format!(
            "{:?}",
            (
                (self.zoom, self.pan, self.bar.is_some()),
                (self.painting.is_some(), self.objects.is_busy()),
                (self.navigation.is_some(), self.protecting.is_some()),
                (self.styles.pane, self.aloud.is_some()),
                e.map(|e| e.selection()),
            )
        )
    }
}

impl Focusable for DocumentView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for DocumentView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.follow_speller(cx);
        let menu = self.render_menu(cx);
        let bar = self.render_bar(cx);
        let aloud = self.render_aloud(cx);
        let styles = self.render_styles(cx);
        let protect = self.render_protect(cx);
        let numbers = self.render_numbers(cx);
        let proposed = self.render_proposals(cx);
        let d = div()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .size_full()
            .map(|d| {
                if self.page {
                    // The element sets the I-beam over the page itself.
                    d.bg(ed_ui::theme::rgb(ed_ui::theme::CANVAS))
                } else {
                    d.cursor(CursorStyle::IBeam).p(px(16.0)).bg(rgb(0xffffff))
                }
            })
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::line_break))
            .on_action(cx.listener(Self::page_break))
            .on_action(cx.listener(Self::close_header))
            .on_action(cx.listener(Self::tab))
            .on_action(cx.listener(Self::back_tab))
            .on_action(cx.listener(Self::bold))
            .on_action(cx.listener(Self::italic))
            .on_action(cx.listener(Self::underline))
            .on_action(cx.listener(Self::align_left))
            .on_action(cx.listener(Self::align_center))
            .on_action(cx.listener(Self::align_right))
            .on_action(cx.listener(Self::justify))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::paste_ours))
            .on_action(cx.listener(Self::paste_theirs))
            .on_action(cx.listener(Self::paste_text))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::right_click))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_scroll(cx.listener(Self::scroll))
            .can_drop(|dragged, _, _| objects::are_pictures(dragged))
            .on_drop(cx.listener(Self::drop_files));
        let d = Self::on_commands(d, cx);
        let d = Self::on_home_keys(d, cx);
        let d = Self::on_view_keys(d, cx);
        let d = Self::on_proposal_keys(d, cx);
        let page = on_motions(d, cx).child(self.render_parts(cx));
        if !self.page {
            return page;
        }
        // The bar and the cards are beside the text, not in it: what is
        // typed in their boxes must not reach the document's keys.
        let page = div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(page)
            .child(comments::CommentLayer { view: cx.entity() })
            .child(proposals::ProposalLayer { view: cx.entity() })
            .children(menu);
        let page = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .children(self.render_ruler(cx))
            .child(page);
        div()
            .size_full()
            .flex()
            .flex_col()
            .children(protect)
            .children(bar)
            .children(aloud)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .children(self.navigation.clone())
                    .child(page)
                    .children(styles),
            )
            .children(proposed)
            .children(numbers)
    }
}

impl EntityInputHandler for DocumentView {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        _adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        match &self.doc {
            Doc::Word(e) => Some(e.text_utf16(range)),
            Doc::Editor(e) => Some(e.text_utf16(range)),
            Doc::Fixed(..) => None,
        }
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let (range, reversed) = match &self.doc {
            Doc::Word(e) => e.selection_utf16(),
            Doc::Editor(e) => e.selection_utf16(),
            Doc::Fixed(..) => return None,
        };
        Some(UTF16Selection { range, reversed })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        match &self.doc {
            Doc::Word(e) => e.composition_utf16(),
            Doc::Editor(e) => e.composition_utf16(),
            Doc::Fixed(..) => None,
        }
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &mut self.doc {
            Doc::Word(e) => e.end_composition(),
            Doc::Editor(e) => e.end_composition(),
            Doc::Fixed(..) => return,
        }
        self.changed(window, cx);
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.reads() {
            if text == " " {
                self.turn_by_key(Motion::Down, cx);
            }
            return;
        }
        if let Doc::Word(e) = &mut self.doc {
            e.replace_utf16(range, text);
            if let Some(typed) = text.chars().next_back() {
                self.correct_typing(typed, false, cx);
            }
            self.changed(window, cx);
            return;
        }
        let edit = Edit::ReplaceUtf16 {
            range,
            text: text.into(),
        };
        self.apply(edit, "Typing", Some(TYPING), window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Doc::Word(e) = &mut self.doc {
            e.compose_utf16(range, text, selected);
            self.changed(window, cx);
            return;
        }
        let edit = Edit::ComposeUtf16 {
            range,
            text: text.into(),
            selected,
        };
        self.apply(edit, "Typing", Some(TYPING), window, cx);
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let (origin, z) = (self.origin, self.zoom);
        let r = match &mut self.doc {
            Doc::Word(e) => e.bounds_utf16(range)?,
            Doc::Editor(e) => e.bounds_utf16(range)?,
            Doc::Fixed(..) => return None,
        };
        Some(Bounds::new(
            point(origin.x + px(r.x * z), origin.y + px(r.y * z)),
            size(px(r.w * z), px(r.h * z)),
        ))
    }

    fn character_index_for_point(
        &mut self,
        p: gpui::Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let at = self.local(p);
        match &mut self.doc {
            Doc::Word(e) => Some(e.offset_utf16_at(at)),
            Doc::Editor(e) => Some(e.offset_utf16_at(at)),
            Doc::Fixed(..) => None,
        }
    }
}

/// The next size in Word's list of font sizes, up or down.
pub fn next_size(now: f32, up: bool) -> f32 {
    const SIZES: [f32; 16] = [
        8.0, 9.0, 10.0, 10.5, 11.0, 12.0, 14.0, 16.0, 18.0, 20.0, 24.0, 28.0, 36.0, 48.0, 72.0,
        96.0,
    ];
    if up {
        SIZES
            .iter()
            .copied()
            .find(|s| *s > now + 0.01)
            .unwrap_or((now + 10.0).min(1638.0))
    } else {
        SIZES
            .iter()
            .rev()
            .copied()
            .find(|s| *s < now - 0.01)
            .unwrap_or((now - 1.0).max(1.0))
    }
}

/// The Word highlight colour of 0xRRGGBB, yellow if it is none of them.
fn highlight_of(rgb: u32) -> Highlight {
    use Highlight::*;
    [
        Yellow,
        Green,
        Cyan,
        Magenta,
        Blue,
        Red,
        DarkBlue,
        DarkCyan,
        DarkGreen,
        DarkMagenta,
        DarkRed,
        DarkYellow,
        DarkGray,
        LightGray,
        Black,
        White,
    ]
    .into_iter()
    .find(|h| h.rgb() == Some(rgb))
    .unwrap_or(Yellow)
}

/// Paragraph breaks as Windows programs expect them on the clipboard.
fn clipboard_text(text: &str) -> String {
    text.replace('\n', "\r\n")
}

struct DocumentElement {
    view: Entity<DocumentView>,
    /// The lower part of a view in two.
    lower: bool,
}

impl Element for DocumentElement {
    type RequestLayoutState = ();
    type PrepaintState = (DisplayList, Option<Hitbox>);

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> (DisplayList, Option<Hitbox>) {
        let focused = self.view.read(cx).focus.is_focused(window);
        let pixel = 1.0 / window.scale_factor();
        let lower = self.lower;
        let (list, area) = self.view.update(cx, |v, _| {
            v.in_part(lower, |v| {
                let list = v.build(bounds, focused, pixel, lower);
                (list, v.page_geometry().map(|g| g.page_area(bounds)))
            })
        });
        let word = self.view.read(cx).word();
        if word.is_some_and(|e| e.is_counting_lines()) {
            let view = self.view.clone();
            window.on_next_frame(move |_, cx| view.update(cx, |_, cx| cx.notify()));
        }
        let page = area.map(|area| window.insert_hitbox(area, HitboxBehavior::Normal));
        (list, page)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        (list, page): &mut (DisplayList, Option<Hitbox>),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(page) = page {
            let cursor = match self.view.read(cx).under {
                Under::Text => CursorStyle::IBeam,
                Under::Link => CursorStyle::PointingHand,
                Under::ColumnLine => CursorStyle::ResizeLeftRight,
                Under::Object(cursor) => cursor,
            };
            window.set_cursor_style(cursor, page);
        }
        let lower = self.lower;
        if self.view.read(cx).works_in(lower) {
            let focus = self.view.read(cx).focus.clone();
            window.handle_input(
                &focus,
                ElementInputHandler::new(bounds, self.view.clone()),
                cx,
            );
        }
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            self.view.update(cx, |v, cx| {
                v.in_part(lower, |v| v.paint_list(list, bounds, window, cx));
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newlines_are_normalized() {
        assert_eq!(normalize_newlines("a\r\nb\rc\nd"), "a\nb\nc\nd");
        assert_eq!(normalize_newlines("नमस्ते\r\n"), "नमस्ते\n");
    }

    #[test]
    fn every_required_key_is_bound() {
        let keys: Vec<&str> = MOTION_KEYS.iter().map(|(k, _)| *k).collect();
        for k in [
            "left",
            "right",
            "up",
            "down",
            "ctrl-left",
            "ctrl-right",
            "home",
            "end",
            "ctrl-home",
            "ctrl-end",
        ] {
            assert!(keys.contains(&k), "{k}");
        }
        let all: Vec<String> = key_bindings()
            .iter()
            .map(|b| {
                b.keystrokes()
                    .iter()
                    .map(|k| k.unparse(gpui::OperatingSystem::Windows))
                    .collect()
            })
            .collect();
        for k in [
            "shift-left",
            "shift-ctrl-end",
            "backspace",
            "delete",
            "enter",
            "tab",
            "ctrl-a",
            "ctrl-c",
            "ctrl-x",
            "ctrl-v",
            "ctrl-z",
            "ctrl-y",
            "ctrl-enter",
            "escape",
        ] {
            let want: String = gpui::Keystroke::parse(k)
                .unwrap()
                .unparse(gpui::OperatingSystem::Windows);
            assert!(all.contains(&want), "{k} not bound; have {all:?}");
        }
    }

    fn area(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }

    #[test]
    fn pages_are_centred_beside_the_scroll_bar() {
        // 1000 wide less the 12 px bar: (988 - 794) / 2 = 97.
        let g = PageGeometry::new(area(100.0, 50.0, 1000.0, 600.0), 794.0, 0.0, 1163.0);
        assert_eq!(g.origin, point(px(197.0), px(50.0)));
        // A narrow area keeps the pages 20 px from the left edge.
        let g = PageGeometry::new(area(0.0, 0.0, 500.0, 600.0), 794.0, 0.0, 1163.0);
        assert_eq!(g.origin.x, px(20.0));
        assert_eq!(
            g.page_area(area(0.0, 0.0, 500.0, 600.0)),
            area(20.0, 0.0, 480.0, 600.0)
        );
    }

    #[test]
    fn scroll_thumb_shows_position_and_proportion() {
        let bounds = area(0.0, 10.0, 1000.0, 600.0);
        assert_eq!(PageGeometry::new(bounds, 794.0, 0.0, 600.0).thumb, None);
        let thumb = |offset| {
            PageGeometry::new(bounds, 794.0, offset, 1200.0)
                .thumb
                .unwrap()
        };
        assert_eq!(thumb(0.0), area(990.0, 10.0, 8.0, 300.0));
        assert_eq!(thumb(600.0).origin.y, px(310.0));
        assert_eq!(thumb(300.0).origin.y, px(160.0));
        // A very long document keeps a thumb that can be grabbed.
        let g = PageGeometry::new(bounds, 794.0, 0.0, 10_000_000.0);
        assert_eq!(g.thumb.unwrap().size.height, px(THUMB_MIN));
    }

    #[test]
    fn font_sizes_step_through_words_list() {
        assert_eq!(next_size(11.0, true), 12.0);
        assert_eq!(next_size(11.0, false), 10.5);
        assert_eq!(next_size(13.0, true), 14.0);
        assert_eq!(next_size(96.0, true), 106.0);
        assert_eq!(next_size(8.0, false), 7.0);
    }

    #[test]
    fn clipboard_uses_windows_line_ends_and_reads_back() {
        assert_eq!(clipboard_text("a\nb"), "a\r\nb");
        assert_eq!(
            normalize_newlines(&clipboard_text("a\nनेपाली\n")),
            "a\nनेपाली\n"
        );
        assert_eq!(highlight_of(0x00FF00), Highlight::Green);
        assert_eq!(highlight_of(0x123456), Highlight::Yellow);
    }

    #[test]
    fn timing_summary_uses_sorted_values() {
        let v: Vec<Duration> = [5, 1, 3, 2, 4]
            .iter()
            .map(|&ms| Duration::from_millis(ms))
            .collect();
        assert_eq!(
            summary("x", &v),
            "x: median 3.00 ms, p95 5.00 ms, max 5.00 ms"
        );
        assert_eq!(summary("x", &[]), "x: none");
    }
}
