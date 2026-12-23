//! A text box for the sheet's panels: find, filters, rules and comments.

use std::ops::Range;

use gpui::{
    App, AvailableSpace, Bounds, ClipboardItem, Context, CursorStyle, Element, ElementId,
    ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable,
    GlobalElementId, InspectorElementId, KeyBinding, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, SharedString, Style, TextAlign, TextRun,
    TextStyle, UTF16Selection, UnderlineStyle, Window, WrappedLine, div, fill, point, prelude::*,
    px, relative, rgb, rgba, size,
};

use crate::edit::LineEdit;
use crate::view::{
    Backspace, Copy, CtrlEnter, Cut, Delete, End, Enter, Escape, Home, JumpLeft, JumpRight,
    MoveDown, MoveLeft, MoveRight, MoveUp, Paste, SelectAll, SelectEnd, SelectHome, SelectJumpLeft,
    SelectJumpRight, SelectLeft, SelectRight, ShiftEnter, ShiftTab, Tab, theme,
};

const CONTEXT: &str = "SheetField";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FieldEvent {
    Changed,
    Enter {
        shift: bool,
    },
    Escape,
    Tab {
        back: bool,
    },
    /// An arrow key with nowhere to go in the text.
    Arrow {
        down: bool,
    },
}

pub(crate) struct Field {
    focus: FocusHandle,
    line: LineEdit,
    placeholder: SharedString,
    lines: Vec<WrappedLine>,
    bounds: Option<Bounds<Pixels>>,
    line_height: Pixels,
    /// How far a long single line is scrolled to the left.
    shift: Pixels,
    dragging: bool,
    /// For a password: shows a dot for every letter.
    secret: bool,
}

const DOT: &str = "•";

impl EventEmitter<FieldEvent> for Field {}

impl Focusable for Field {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

pub(crate) fn bind_keys(cx: &mut App) {
    macro_rules! bind {
        ($($key:literal $action:ident,)*) => {
            cx.bind_keys([$(KeyBinding::new($key, $action, Some(CONTEXT)),)*])
        };
    }
    bind![
        "left" MoveLeft, "right" MoveRight, "up" MoveUp, "down" MoveDown,
        "shift-left" SelectLeft, "shift-right" SelectRight,
        "ctrl-left" JumpLeft, "ctrl-right" JumpRight,
        "ctrl-shift-left" SelectJumpLeft, "ctrl-shift-right" SelectJumpRight,
        "home" Home, "end" End, "shift-home" SelectHome, "shift-end" SelectEnd,
        "backspace" Backspace, "shift-backspace" Backspace, "delete" Delete,
        "ctrl-a" SelectAll, "ctrl-c" Copy, "ctrl-x" Cut, "ctrl-v" Paste,
        "enter" Enter, "shift-enter" ShiftEnter, "ctrl-enter" CtrlEnter, "escape" Escape,
        "tab" Tab, "shift-tab" ShiftTab,
    ];
}

impl Field {
    /// One line of text.
    pub fn new(text: &str, placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Field {
            focus: cx.focus_handle(),
            line: LineEdit::new(text),
            placeholder: placeholder.into(),
            lines: Vec::new(),
            bounds: None,
            line_height: px(20.),
            shift: px(0.),
            dragging: false,
            secret: false,
        }
    }

    /// One line of text that others are not to read.
    pub fn secret(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Field {
            secret: true,
            ..Field::new("", placeholder, cx)
        }
    }

    /// Several lines of text, wrapped. Enter starts a new one.
    pub fn with_lines(
        text: &str,
        placeholder: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) -> Self {
        Field {
            line: LineEdit::with_lines(text),
            ..Field::new("", placeholder, cx)
        }
    }

    pub fn has_lines(&self) -> bool {
        self.line.multi
    }

    pub fn move_to_end(&mut self, cx: &mut Context<Self>) {
        self.line.move_to(self.line.text.len());
        cx.notify();
    }

    pub fn text(&self) -> &str {
        &self.line.text
    }

    /// Puts `text` in place of what is there, with the caret at its end.
    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.line = match self.line.multi {
            true => LineEdit::with_lines(text),
            false => LineEdit::new(text),
        };
        self.move_to_end(cx);
        self.changed(cx);
    }

    /// Puts `text` where the caret is, in place of what is selected.
    pub fn insert(&mut self, text: &str, cx: &mut Context<Self>) {
        self.line.insert(text);
        self.changed(cx);
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        self.line.select_all();
        cx.notify();
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        cx.emit(FieldEvent::Changed);
        cx.notify();
    }

    /// Position relative to the text's top left corner.
    fn position(&self, at: usize) -> Point<Pixels> {
        let at = match self.secret {
            true => self.line.text[..at].chars().count() * DOT.len(),
            false => at,
        };
        let (mut start, mut y) = (0, px(0.));
        for line in &self.lines {
            if at <= start + line.len() {
                let p = line
                    .position_for_index(at - start, self.line_height)
                    .unwrap_or_default();
                return point(p.x - self.shift, p.y + y);
            }
            start += line.len() + 1;
            y += line.size(self.line_height).height;
        }
        point(px(0.), px(0.))
    }

    fn index_at(&self, at: Point<Pixels>) -> usize {
        let Some(bounds) = self.bounds.filter(|_| !self.line.text.is_empty()) else {
            return 0;
        };
        let local = at - bounds.origin + point(self.shift, px(0.));
        if local.y < px(0.) {
            return 0;
        }
        let (mut start, mut y) = (0, px(0.));
        for line in &self.lines {
            let height = line.size(self.line_height).height;
            if local.y < y + height {
                let p = point(local.x.max(px(0.)), local.y - y);
                let (Ok(i) | Err(i)) = line.closest_index_for_position(p, self.line_height);
                if self.secret {
                    let mut letters = self.line.text.char_indices();
                    let at = letters.nth(i / DOT.len()).map(|(at, _)| at);
                    return at.unwrap_or(self.line.text.len());
                }
                return start + i;
            }
            start += line.len() + 1;
            y += height;
        }
        self.line.text.len()
    }

    fn vertical(&mut self, down: bool, cx: &mut Context<Self>) {
        let Some(bounds) = self.bounds.filter(|_| self.line.multi) else {
            return cx.emit(FieldEvent::Arrow { down });
        };
        let p = self.position(self.line.cursor());
        let lines = if down { 1.5 } else { -0.5 };
        let at = self.index_at(bounds.origin + point(p.x, p.y + self.line_height * lines));
        self.line.move_to(at);
        cx.notify();
    }

    fn enter(&mut self, shift: bool, cx: &mut Context<Self>) {
        if self.line.multi {
            self.line.insert("\n");
            self.changed(cx);
        } else {
            cx.emit(FieldEvent::Enter { shift });
        }
    }

    fn line_edge(&mut self, end: bool, extend: bool, cx: &mut Context<Self>) {
        let (at, text) = (self.line.cursor(), &self.line.text);
        let to = match end {
            true => text[at..].find('\n').map_or(text.len(), |i| at + i),
            false => text[..at].rfind('\n').map_or(0, |i| i + 1),
        };
        self.line.go(to, extend);
        cx.notify();
    }

    fn copy(&self, cx: &mut Context<Self>) {
        if !self.line.sel.is_empty() && !self.secret {
            let text = self.line.selected().to_owned();
            crate::clipboard::write(cx, ClipboardItem::new_string(text));
        }
    }

    fn shape(&self, width: Option<Pixels>, style: &TextStyle, window: &Window) -> Vec<WrappedLine> {
        let empty = self.line.text.is_empty();
        let text: SharedString = match empty {
            true => self.placeholder.clone(),
            false if self.secret => DOT.repeat(self.line.text.chars().count()).into(),
            false => self.line.text.clone().into(),
        };
        let run = |len: usize, marked: bool| TextRun {
            len,
            font: style.font(),
            color: if empty {
                rgb(0x9a9a9a).into()
            } else {
                style.color
            },
            background_color: None,
            underline: marked.then(|| UnderlineStyle {
                thickness: px(1.),
                ..Default::default()
            }),
            strikethrough: None,
        };
        let marked = self.line.marked.clone();
        let marked = marked.filter(|_| !empty && !self.secret).unwrap_or(0..0);
        let runs = [
            run(marked.start, false),
            run(marked.len(), true),
            run(text.len() - marked.end, false),
        ];
        let font_size = style.font_size.to_pixels(window.rem_size());
        let width = width.filter(|_| self.line.multi);
        window
            .text_system()
            .shape_text(text, font_size, &runs, width, None)
            .map(|lines| lines.into_vec())
            .unwrap_or_default()
    }
}

impl EntityInputHandler for Field {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.line.range_from_utf16(&range);
        *actual = Some(self.line.range_to_utf16(&range));
        Some(self.line.text[range].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.line.range_to_utf16(&self.line.sel),
            reversed: self.line.reversed,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let marked = self.line.marked.as_ref()?;
        Some(self.line.range_to_utf16(marked))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.line.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.line.replace_utf16(range, text);
        self.changed(cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.line.replace_and_mark(range, text, selected);
        self.changed(cx);
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let p = self.position(self.line.range_from_utf16(&range).start);
        Some(Bounds::new(
            bounds.origin + p,
            size(px(1.), self.line_height),
        ))
    }

    fn character_index_for_point(
        &mut self,
        at: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.line.to_utf16(self.index_at(at)))
    }
}

impl Render for Field {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let border = match self.focus.is_focused(window) {
            true => theme::EXCEL,
            false => theme::BORDER,
        };
        let edit = |f: fn(&mut LineEdit)| {
            move |this: &mut Self, cx: &mut Context<Self>| {
                f(&mut this.line);
                cx.notify();
            }
        };
        macro_rules! on {
            ($d:expr, $($action:ident => $f:expr,)*) => {
                $d$(.on_action(cx.listener(move |this, _: &$action, _, cx| $f(this, cx))))*
            };
        }
        let d = div()
            .id("field")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .w_full()
            .px_1p5()
            .py_1()
            .border_1()
            .border_color(rgb(border))
            .rounded_sm()
            .bg(rgb(theme::SURFACE))
            .overflow_hidden()
            .line_height(px(20.))
            .text_size(px(13.))
            .when(self.line.multi, |d| {
                d.min_h(px(86.)).max_h(px(300.)).overflow_y_scroll()
            });
        let d = on![d,
            MoveLeft => edit(|l| l.left(false, false)),
            MoveRight => edit(|l| l.right(false, false)),
            SelectLeft => edit(|l| l.left(true, false)),
            SelectRight => edit(|l| l.right(true, false)),
            JumpLeft => edit(|l| l.left(false, true)),
            JumpRight => edit(|l| l.right(false, true)),
            SelectJumpLeft => edit(|l| l.left(true, true)),
            SelectJumpRight => edit(|l| l.right(true, true)),
            SelectAll => edit(LineEdit::select_all),
            MoveUp => |this: &mut Self, cx| this.vertical(false, cx),
            MoveDown => |this: &mut Self, cx| this.vertical(true, cx),
            Home => |this: &mut Self, cx| this.line_edge(false, false, cx),
            End => |this: &mut Self, cx| this.line_edge(true, false, cx),
            SelectHome => |this: &mut Self, cx| this.line_edge(false, true, cx),
            SelectEnd => |this: &mut Self, cx| this.line_edge(true, true, cx),
            Enter => |this: &mut Self, cx| this.enter(false, cx),
            ShiftEnter => |this: &mut Self, cx| this.enter(true, cx),
            CtrlEnter => |_: &mut Self, cx: &mut Context<Self>| {
                cx.emit(FieldEvent::Enter { shift: false })
            },
            Escape => |_: &mut Self, cx: &mut Context<Self>| cx.emit(FieldEvent::Escape),
            Tab => |_: &mut Self, cx: &mut Context<Self>| cx.emit(FieldEvent::Tab { back: false }),
            ShiftTab => |_: &mut Self, cx: &mut Context<Self>| cx.emit(FieldEvent::Tab { back: true }),
            Backspace => |this: &mut Self, cx| {
                this.line.backspace();
                this.changed(cx);
            },
            Delete => |this: &mut Self, cx| {
                this.line.delete();
                this.changed(cx);
            },
            Copy => |this: &mut Self, cx| this.copy(cx),
            Cut => |this: &mut Self, cx: &mut Context<Self>| {
                this.copy(cx);
                this.line.insert("");
                this.changed(cx);
            },
            Paste => |this: &mut Self, cx: &mut Context<Self>| {
                if let Some(text) = crate::clipboard::read(cx).and_then(|i| i.text()) {
                    this.line.insert(&text);
                    this.changed(cx);
                }
            },
        ];
        d.on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, e: &MouseDownEvent, window, cx| {
                window.focus(&this.focus, cx);
                this.dragging = true;
                let at = this.index_at(e.position);
                match e.click_count {
                    2.. => this.line.select_all(),
                    _ => this.line.go(at, e.modifiers.shift),
                }
                cx.notify();
            }),
        )
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, _: &MouseUpEvent, _, _| this.dragging = false),
        )
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(|this, _: &MouseUpEvent, _, _| this.dragging = false),
        )
        .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
            if this.dragging && e.pressed_button == Some(MouseButton::Left) {
                this.line.select_to(this.index_at(e.position));
                cx.notify();
            }
        }))
        .child(FieldText(cx.entity()))
    }
}

struct FieldText(Entity<Field>);

impl Element for FieldText {
    type RequestLayoutState = ();
    type PrepaintState = ();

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
        _: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        let field = self.0.clone();
        // Measuring happens later, when the styles around this are gone.
        let (text, line_height) = (window.text_style(), window.line_height());
        let layout = window.request_measured_layout(style, move |known, available, window, cx| {
            let width = known.width.or(match available.width {
                AvailableSpace::Definite(w) => Some(w),
                _ => None,
            });
            let lines = field.read(cx).shape(width, &text, window);
            let height = lines
                .iter()
                .fold(px(0.), |h, l| h + l.size(line_height).height)
                .max(line_height);
            size(width.unwrap_or(px(0.)), height)
        });
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let line_height = window.line_height();
        self.0.update(cx, |f, _| {
            f.lines = f.shape(Some(bounds.size.width), &window.text_style(), window);
            f.bounds = Some(bounds);
            f.line_height = line_height;
            f.shift = px(0.);
            if !f.line.multi && !f.line.text.is_empty() {
                let caret = f.position(f.line.cursor()).x;
                f.shift = (caret - bounds.size.width + px(2.)).max(px(0.));
            }
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.0.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.0.clone()), cx);

        let field = self.0.read(cx);
        let line_height = field.line_height;
        let selected = field.line.sel.clone();
        let cursor = field.position(field.line.cursor());
        let shift = field.shift;
        if !selected.is_empty() {
            let (a, b) = (field.position(selected.start), field.position(selected.end));
            let mut y = a.y;
            while y <= b.y {
                let left = if y == a.y { a.x } else { px(0.) };
                let right = if y == b.y { b.x } else { bounds.size.width };
                window.paint_quad(fill(
                    Bounds::from_corners(
                        bounds.origin + point(left, y),
                        bounds.origin + point(right, y + line_height),
                    ),
                    rgba(0x0078d440),
                ));
                y += line_height;
            }
        }
        let lines = self.0.update(cx, |f, _| std::mem::take(&mut f.lines));
        let mut origin = bounds.origin - point(shift, px(0.));
        for line in &lines {
            let _ = line.paint(origin, line_height, TextAlign::Left, None, window, cx);
            origin.y += line.size(line_height).height;
        }
        self.0.update(cx, |f, _| f.lines = lines);
        if focus.is_focused(window) && selected.is_empty() {
            window.paint_quad(fill(
                Bounds::new(bounds.origin + cursor, size(px(1.5), line_height)),
                rgb(theme::TEXT),
            ));
        }
    }
}
