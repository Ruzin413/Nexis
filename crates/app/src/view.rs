//! The document view: a custom element painting the editor's display list,
//! keyboard actions, mouse handling and the platform input handler.

use std::{
    ops::Range,
    time::{Duration, Instant},
};

use ed_editor::{Editor, Motion};
use ed_render::DisplayList;
use ed_text::Shaper;
use gpui::{
    App, Bounds, ClipboardItem, ContentMask, Context, CursorStyle, Div, ElementId,
    ElementInputHandler, Entity, EntityInputHandler, FocusHandle, Focusable, GlobalElementId,
    InspectorElementId, KeyBinding, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, ScrollEvent, Style, UTF16Selection, Window, actions, div, point,
    prelude::*, px, relative, rgb, size,
};

use crate::options::Options;
use crate::paint::Painter;

pub const CONTEXT: &str = "Document";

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

actions!(
    document,
    [Backspace, Delete, Newline, Tab, SelectAll, Copy, Cut, Paste]
);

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

pub struct DocumentView {
    focus: FocusHandle,
    doc: Doc,
    painter: Painter,
    options: Options,
    origin: gpui::Point<Pixels>,
    viewport: (f32, f32),
    selecting: bool,
    timing: Timing,
    bench_left: Option<u32>,
}

impl DocumentView {
    pub fn new(doc: Doc, options: Options, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            doc,
            painter: Painter::new(options.glyphs),
            bench_left: options.bench,
            options,
            origin: point(px(0.0), px(0.0)),
            viewport: (0.0, 0.0),
            selecting: false,
            timing: Timing::default(),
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
            self.selection_changed(window, cx);
        }
    }

    fn edit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Editor<AppShaper>),
    ) {
        if let Some(e) = self.editor() {
            f(e);
            self.changed(window, cx);
        }
    }

    fn selected_text(&mut self) -> Option<String> {
        let e = self.editor()?;
        let (a, h) = e.selection();
        (a != h).then(|| e.text_in(a.min(h)..a.max(h)))
    }

    fn backspace(&mut self, _: &Backspace, w: &mut Window, cx: &mut Context<Self>) {
        self.edit(w, cx, |e| e.backspace());
    }
    fn delete(&mut self, _: &Delete, w: &mut Window, cx: &mut Context<Self>) {
        self.edit(w, cx, |e| e.delete_forward());
    }
    fn newline(&mut self, _: &Newline, w: &mut Window, cx: &mut Context<Self>) {
        self.edit(w, cx, |e| e.insert("\n"));
    }
    fn tab(&mut self, _: &Tab, w: &mut Window, cx: &mut Context<Self>) {
        self.edit(w, cx, |e| e.insert("\t"));
    }
    fn select_all(&mut self, _: &SelectAll, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(e) = self.editor() {
            e.select_all();
            self.selection_changed(w, cx);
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
            self.edit(w, cx, |e| e.insert(""));
        }
    }
    fn paste(&mut self, _: &Paste, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            let text = normalize_newlines(&text);
            self.edit(w, cx, |e| e.insert(&text));
        }
    }

    fn mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let at = self.local(ev.position);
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
    }

    fn mouse_move(&mut self, ev: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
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
        let line = self.options.font_size * 1.4;
        let dy = ev.delta.pixel_delta(px(line)).y.as_f32();
        if let Some(e) = self.editor() {
            e.scroll_by(-dy);
            cx.notify();
        }
    }

    /// Prepaint: give the editor the element's size and take its display list.
    fn build(&mut self, bounds: Bounds<Pixels>) -> DisplayList {
        let start = Instant::now();
        let viewport = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
        let bench = self.bench_left.is_some();
        let resized = viewport != self.viewport;
        self.viewport = viewport;
        let list = match &mut self.doc {
            Doc::Editor(e) => {
                if resized {
                    e.set_viewport(viewport.0, viewport.1);
                }
                if bench && self.timing.frame > 0 {
                    e.scroll_by(97.0);
                }
                e.display_list()
            }
            Doc::Fixed(_, list) => list.clone(),
        };
        self.timing.build.push(start.elapsed());
        list
    }

    fn paint_list(
        &mut self,
        list: &DisplayList,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.origin = bounds.origin;
        let start = Instant::now();
        let shaper = match &self.doc {
            Doc::Editor(e) => e.shaper(),
            Doc::Fixed(s, _) => s,
        };
        self.painter.paint(list, bounds.origin, shaper, window, cx);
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
            "bench: glyphs={:?}, {} frames, {} glyphs in last frame",
            self.options.glyphs, t.frame, self.painter.stats.glyphs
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
            .cursor(CursorStyle::IBeam)
            .size_full()
            .p(px(16.0))
            .bg(rgb(0xffffff))
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::tab))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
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
        self.edit(window, cx, |e| e.end_composition());
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit(window, cx, |e| e.replace_utf16(range, text));
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit(window, cx, |e| e.compose_utf16(range, text, selected));
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        element: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let r = self.editor()?.bounds_utf16(range)?;
        Some(Bounds::new(
            point(element.origin.x + px(r.x), element.origin.y + px(r.y)),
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
    type PrepaintState = DisplayList;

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
        _: &mut Window,
        cx: &mut App,
    ) -> DisplayList {
        self.view.update(cx, |v, _| v.build(bounds))
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        list: &mut DisplayList,
        window: &mut Window,
        cx: &mut App,
    ) {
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
        ] {
            let want: String = gpui::Keystroke::parse(k)
                .unwrap()
                .unparse(gpui::OperatingSystem::Windows);
            assert!(all.contains(&want), "{k} not bound; have {all:?}");
        }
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
