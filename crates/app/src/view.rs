//! The document view: a custom element painting the editor's display list,
//! keyboard actions, mouse handling and the platform input handler.
//!
//! On its own it fills the window (the bare window used for measuring). As
//! the Word page it draws the grey area, the page and a scroll bar itself,
//! so only what is visible is laid out and painted.

use std::{
    ops::Range,
    time::{Duration, Instant},
};

use ed_editor::{Edit, Editor, Motion};
use ed_model::history::History;
use ed_render::DisplayList;
use ed_text::Shaper;
use ed_ui::EditState;
use ed_ui::actions::{Copy, Cut, Paste, Redo, Undo};
use gpui::{
    App, Bounds, BoxShadow, ClipboardItem, ContentMask, Context, CursorStyle, Div, ElementId,
    ElementInputHandler, Entity, EntityInputHandler, FocusHandle, Focusable, GlobalElementId,
    Hitbox, HitboxBehavior, InspectorElementId, KeyBinding, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, ScrollEvent, Style, UTF16Selection, Window, actions, div,
    fill, hsla, point, prelude::*, px, relative, rgb, size,
};

use crate::options::Options;
use crate::paint::Painter;

pub const CONTEXT: &str = "Document";

/// Word's A4 page at 96 pixels per inch, with 1 inch margins.
pub const PAGE_WIDTH: f32 = 794.0;
pub const PAGE_HEIGHT: f32 = 1123.0;
pub const PAGE_MARGIN: f32 = 96.0;
/// Grey space around the page.
const PAGE_GAP: f32 = 20.0;
const SCROLLBAR_WIDTH: f32 = 12.0;
const THUMB_MIN: f32 = 24.0;
const CANVAS: u32 = 0xe6e6e6;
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

actions!(document, [Backspace, Delete, Newline, Tab, SelectAll]);

pub fn key_bindings() -> Vec<KeyBinding> {
    let mut v = motion_bindings();
    v.extend([
        KeyBinding::new("backspace", Backspace, Some(CONTEXT)),
        KeyBinding::new("shift-backspace", Backspace, Some(CONTEXT)),
        KeyBinding::new("delete", Delete, Some(CONTEXT)),
        KeyBinding::new("enter", Newline, Some(CONTEXT)),
        KeyBinding::new("shift-enter", Newline, Some(CONTEXT)),
        KeyBinding::new("tab", Tab, Some(CONTEXT)),
        KeyBinding::new("ctrl-a", SelectAll, Some(CONTEXT)),
        KeyBinding::new("ctrl-c", Copy, Some(CONTEXT)),
        KeyBinding::new("ctrl-insert", Copy, Some(CONTEXT)),
        KeyBinding::new("ctrl-x", Cut, Some(CONTEXT)),
        KeyBinding::new("shift-delete", Cut, Some(CONTEXT)),
        KeyBinding::new("ctrl-v", Paste, Some(CONTEXT)),
        KeyBinding::new("shift-insert", Paste, Some(CONTEXT)),
        KeyBinding::new("ctrl-z", Undo, Some(CONTEXT)),
        KeyBinding::new("ctrl-y", Redo, Some(CONTEXT)),
        KeyBinding::new("ctrl-shift-z", Redo, Some(CONTEXT)),
    ]);
    v
}

/// Clipboard text uses `\n` inside the document, whatever the source used.
pub fn normalize_newlines(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n")
}

pub enum Doc {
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

/// Where the page, the text on it and the scroll bar are, in window
/// coordinates, for a page area with `bounds`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageGeometry {
    pub page: Bounds<Pixels>,
    /// Top left of the text: the display list's origin.
    pub text: gpui::Point<Pixels>,
    pub thumb: Option<Bounds<Pixels>>,
}

impl PageGeometry {
    /// `offset` is how far the content is scrolled, `content` its height,
    /// both including the grey gap above and below the page.
    pub fn new(bounds: Bounds<Pixels>, offset: f64, content: f64) -> Self {
        let (w, h) = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
        let left = bounds.origin.x.as_f32() + ((w - PAGE_WIDTH) / 2.0).max(PAGE_GAP);
        let top = bounds.origin.y.as_f32() - offset as f32 + PAGE_GAP;
        let page = Bounds::new(
            point(px(left), px(top)),
            size(px(PAGE_WIDTH), px(content as f32 - 2.0 * PAGE_GAP)),
        );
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
            page,
            text: point(px(left + PAGE_MARGIN), bounds.origin.y),
            thumb,
        }
    }
}

/// A scroll bar drag: where the mouse and the scroll offset started.
#[derive(Clone, Copy)]
struct ThumbDrag {
    mouse_y: f32,
    offset: f64,
}

pub struct DocumentView {
    focus: FocusHandle,
    doc: Doc,
    history: History<Editor<AppShaper>>,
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
    timing: Timing,
    bench_left: Option<u32>,
}

impl DocumentView {
    pub fn new(doc: Doc, options: Options, page: bool, cx: &mut Context<Self>) -> Self {
        let mut doc = doc;
        if page && let Doc::Editor(e) = &mut doc {
            let inset = PAGE_GAP + PAGE_MARGIN;
            e.set_insets(inset, inset, PAGE_HEIGHT + 2.0 * PAGE_GAP);
        }
        Self {
            focus: cx.focus_handle(),
            doc,
            history: History::new(),
            painter: Painter::new(options.glyphs),
            bench_left: options.bench,
            options,
            page,
            origin: point(px(0.0), px(0.0)),
            bounds: Bounds::default(),
            viewport: (0.0, 0.0),
            selecting: false,
            thumb_drag: None,
            timing: Timing::default(),
        }
    }

    /// The document's text, for the AI.
    pub fn text(&self) -> String {
        match &self.doc {
            Doc::Editor(e) => e.text(),
            Doc::Fixed(..) => String::new(),
        }
    }

    /// Empties the page and its undo history, for a new document.
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        if let Doc::Editor(e) = &mut self.doc {
            e.select_all();
            e.insert("");
        }
        self.history = History::new();
        cx.notify();
    }

    /// For the title strip, ribbon and status bar.
    pub fn edit_state(&self) -> EditState {
        match &self.doc {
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

    fn editor(&mut self) -> Option<&mut Editor<AppShaper>> {
        match &mut self.doc {
            Doc::Editor(e) => Some(e),
            Doc::Fixed(..) => None,
        }
    }

    fn local(&self, p: gpui::Point<Pixels>) -> ed_render::Point {
        ed_render::Point {
            x: (p.x - self.origin.x).as_f32(),
            y: (p.y - self.origin.y).as_f32(),
        }
    }

    fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn selection_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn motion(&mut self, m: Motion, extend: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(e) = self.editor() {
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
        let e = self.editor()?;
        let (a, h) = e.selection();
        (a != h).then(|| e.text_in(a.min(h)..a.max(h)))
    }

    fn backspace(&mut self, _: &Backspace, w: &mut Window, cx: &mut Context<Self>) {
        self.apply(Edit::Backspace, "Delete", Some(BACKSPACE), w, cx);
    }
    fn delete(&mut self, _: &Delete, w: &mut Window, cx: &mut Context<Self>) {
        self.apply(Edit::DeleteForward, "Delete", Some(DELETE), w, cx);
    }
    fn newline(&mut self, _: &Newline, w: &mut Window, cx: &mut Context<Self>) {
        self.apply(Edit::Insert("\n".into()), "New paragraph", None, w, cx);
    }
    fn tab(&mut self, _: &Tab, w: &mut Window, cx: &mut Context<Self>) {
        self.apply(Edit::Insert("\t".into()), "Typing", Some(TYPING), w, cx);
    }
    fn select_all(&mut self, _: &SelectAll, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(e) = self.editor() {
            e.select_all();
            self.history.end_merge();
            self.selection_changed(w, cx);
        }
    }
    fn undo(&mut self, _: &Undo, w: &mut Window, cx: &mut Context<Self>) {
        if let Doc::Editor(e) = &mut self.doc {
            // Inverses are plain replacements, which always apply.
            let _ = self.history.undo(e.as_mut());
            self.changed(w, cx);
        }
    }
    fn redo(&mut self, _: &Redo, w: &mut Window, cx: &mut Context<Self>) {
        if let Doc::Editor(e) = &mut self.doc {
            let _ = self.history.redo(e.as_mut());
            self.changed(w, cx);
        }
    }
    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.selected_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }
    fn cut(&mut self, _: &Cut, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.selected_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.apply(Edit::Insert(String::new()), "Cut", None, w, cx);
        }
    }
    fn paste(&mut self, _: &Paste, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            let text = normalize_newlines(&text);
            self.apply(Edit::Insert(text), "Paste", None, w, cx);
        }
    }

    fn page_geometry(&self) -> Option<PageGeometry> {
        let Doc::Editor(e) = &self.doc else {
            return None;
        };
        self.page
            .then(|| PageGeometry::new(self.bounds, e.scroll_offset(), e.content_height()))
    }

    fn mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let right = self.bounds.origin.x + self.bounds.size.width;
        if let Some(g) = self.page_geometry()
            && ev.position.x >= right - px(SCROLLBAR_WIDTH)
        {
            if let (Some(thumb), Doc::Editor(e)) = (g.thumb, &mut self.doc) {
                let y = ev.position.y;
                if y < thumb.origin.y || y > thumb.origin.y + thumb.size.height {
                    // Page up or down towards the click.
                    let page = self.viewport.1 * 0.9;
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
        let at = self.local(ev.position);
        self.history.end_merge();
        let Some(e) = self.editor() else { return };
        if ev.click_count >= 2 && !ev.modifiers.shift {
            e.select_word_at(at);
            self.selecting = false;
        } else {
            e.click(at, ev.modifiers.shift);
            self.selecting = true;
        }
        self.selection_changed(window, cx);
    }

    fn mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = false;
        self.thumb_drag = None;
    }

    fn mouse_move(&mut self, ev: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(drag) = self.thumb_drag {
            if ev.pressed_button != Some(MouseButton::Left) {
                self.thumb_drag = None;
                return;
            }
            let h = self.viewport.1;
            if let (Some(g), Doc::Editor(e)) = (self.page_geometry(), &mut self.doc)
                && let Some(thumb) = g.thumb
            {
                let track = (h - thumb.size.height.as_f32()).max(1.0) as f64;
                let range = e.content_height() - h as f64;
                let want =
                    drag.offset + (ev.position.y.as_f32() - drag.mouse_y) as f64 * range / track;
                e.scroll_by((want - e.scroll_offset()) as f32);
                cx.notify();
            }
            return;
        }
        if !self.selecting || ev.pressed_button != Some(MouseButton::Left) {
            self.selecting = false;
            return;
        }
        let at = self.local(ev.position);
        if let Some(e) = self.editor() {
            e.click(at, true);
            self.selection_changed(window, cx);
        }
    }

    fn scroll(&mut self, ev: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        // One wheel line, about one line of text at the default sizes.
        let line = 22.0;
        let dy = ev.delta.pixel_delta(px(line)).y.as_f32();
        if let Some(e) = self.editor() {
            e.scroll_by(-dy);
            cx.notify();
        }
    }

    /// Prepaint: give the editor the element's size and take its display list.
    fn build(&mut self, bounds: Bounds<Pixels>, focused: bool) -> DisplayList {
        let start = Instant::now();
        self.bounds = bounds;
        let width = if self.page {
            PAGE_WIDTH - 2.0 * PAGE_MARGIN
        } else {
            bounds.size.width.as_f32()
        };
        let viewport = (width, bounds.size.height.as_f32());
        let bench = self.bench_left.is_some();
        let resized = viewport != self.viewport;
        self.viewport = viewport;
        let list = match &mut self.doc {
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
        self.origin = self.page_geometry().map_or(bounds.origin, |g| g.text);
        self.timing.build.push(start.elapsed());
        list
    }

    /// The grey area, the page and its shadow.
    fn paint_page(&self, bounds: Bounds<Pixels>, window: &mut Window) -> Option<PageGeometry> {
        let g = self.page_geometry()?;
        window.paint_quad(fill(bounds, rgb(CANVAS)));
        window.paint_drop_shadows(
            g.page,
            Default::default(),
            &[BoxShadow {
                color: hsla(0.0, 0.0, 0.0, 0.18),
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(4.0),
                spread_radius: px(0.0),
                inset: false,
            }],
        );
        window.paint_quad(fill(g.page, rgb(0xffffff)));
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
        let shaper = match &self.doc {
            Doc::Editor(e) => e.shaper(),
            Doc::Fixed(s, _) => s,
        };
        self.painter.paint(list, self.origin, shaper, window, cx);
        if let Some(thumb) = page.and_then(|g| g.thumb) {
            window.paint_quad(fill(thumb, rgb(THUMB)).corner_radii(px(4.0)));
        }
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

impl Focusable for DocumentView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for DocumentView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let d = div()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .size_full()
            .map(|d| {
                if self.page {
                    // The element sets the I-beam over the page itself.
                    d.bg(rgb(CANVAS))
                } else {
                    d.cursor(CursorStyle::IBeam).p(px(16.0)).bg(rgb(0xffffff))
                }
            })
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::tab))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_scroll(cx.listener(Self::scroll));
        on_motions(d, cx).child(DocumentElement { view: cx.entity() })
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
        Some(self.editor()?.text_utf16(range))
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let (range, reversed) = self.editor()?.selection_utf16();
        Some(UTF16Selection { range, reversed })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        match &self.doc {
            Doc::Editor(e) => e.composition_utf16(),
            Doc::Fixed(..) => None,
        }
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(e) = self.editor() {
            e.end_composition();
            self.changed(window, cx);
        }
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
        let origin = self.origin;
        let r = self.editor()?.bounds_utf16(range)?;
        Some(Bounds::new(
            point(origin.x + px(r.x), origin.y + px(r.y)),
            size(px(r.w), px(r.h)),
        ))
    }

    fn character_index_for_point(
        &mut self,
        p: gpui::Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let at = self.local(p);
        Some(self.editor()?.offset_utf16_at(at))
    }
}

struct DocumentElement {
    view: Entity<DocumentView>,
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
        let list = self.view.update(cx, |v, _| v.build(bounds, focused));
        let page = self.view.read(cx).page_geometry().map(|g| {
            let visible = g.page.intersect(&bounds);
            window.insert_hitbox(visible, HitboxBehavior::Normal)
        });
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
            window.set_cursor_style(CursorStyle::IBeam, page);
        }
        let focus = self.view.read(cx).focus.clone();
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.view.clone()),
            cx,
        );
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            self.view
                .update(cx, |v, cx| v.paint_list(list, bounds, window, cx));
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
    fn page_is_centred_with_its_margins() {
        // Content: 20 gap + 1123 page + 20 gap.
        let g = PageGeometry::new(area(100.0, 50.0, 1000.0, 600.0), 0.0, 1163.0);
        assert_eq!(g.page, area(203.0, 70.0, 794.0, 1123.0));
        assert_eq!(g.text, point(px(299.0), px(50.0)));
        // A narrow area keeps the page 20 px from the left edge.
        let g = PageGeometry::new(area(0.0, 0.0, 500.0, 600.0), 0.0, 1163.0);
        assert_eq!(g.page.origin.x, px(20.0));
        // Scrolled 300 px.
        let g = PageGeometry::new(area(0.0, 0.0, 1000.0, 600.0), 300.0, 1163.0);
        assert_eq!(g.page.origin.y, px(-280.0));
    }

    #[test]
    fn scroll_thumb_shows_position_and_proportion() {
        let bounds = area(0.0, 10.0, 1000.0, 600.0);
        assert_eq!(PageGeometry::new(bounds, 0.0, 600.0).thumb, None);
        let thumb = |offset| PageGeometry::new(bounds, offset, 1200.0).thumb.unwrap();
        assert_eq!(thumb(0.0), area(990.0, 10.0, 8.0, 300.0));
        assert_eq!(thumb(600.0).origin.y, px(310.0));
        assert_eq!(thumb(300.0).origin.y, px(160.0));
        // A very long document keeps a thumb that can be grabbed.
        let g = PageGeometry::new(bounds, 0.0, 10_000_000.0);
        assert_eq!(g.thumb.unwrap().size.height, px(THUMB_MIN));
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
