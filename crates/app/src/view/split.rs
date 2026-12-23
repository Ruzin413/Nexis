//! The window in two parts, to see two places of one document at once.

use ed_editor::rich::{PageView, ViewPlace};
use ed_ui::names::Named;
use ed_ui::theme::{self, rgb};
use gpui::{
    Bounds, Context, CursorStyle, Div, MouseButton, MouseMoveEvent, Pixels, Point, SharedString,
    Stateful, div, prelude::*, px, relative,
};

use super::{DocumentElement, DocumentView};

/// Height of the bar between the parts.
const BAR: f32 = 7.0;
/// A part less high than this is closed when the bar is let go.
const LEAST: f32 = 60.0;

/// The part of the view that is not the one worked in.
pub(super) struct Split {
    /// How much of the height the upper part has.
    share: f32,
    /// The part worked in is the lower one.
    lower: bool,
    place: ViewPlace,
    bounds: Bounds<Pixels>,
    viewport: (f32, f32),
    origin: Point<Pixels>,
    pan: f32,
    dragging: bool,
    /// The other part is in the fields for a moment.
    lent: bool,
}

impl DocumentView {
    /// Two parts instead of one, or one again: the part worked in.
    pub(super) fn toggle_split(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        if self.split.take().is_some() {
            return;
        }
        self.end_spread();
        let half = self.viewport.1 / 2.0;
        let (bounds, viewport) = (self.bounds, (self.viewport.0, half));
        let (origin, pan, zoom) = (self.origin, self.pan, self.zoom);
        let Some(e) = self.word_mut() else { return };
        if e.page_view() == PageView::Read {
            e.set_page_view(PageView::Print);
        }
        // The lower part begins where the upper one ends: nothing moves.
        let mut place = e.view_place();
        e.swap_scroll(&mut place);
        e.scroll_by(half / zoom);
        e.swap_scroll(&mut place);
        self.split = Some(Split {
            share: 0.5,
            lower: false,
            place,
            bounds,
            viewport,
            origin,
            pan,
            dragging: false,
            lent: false,
        });
    }

    /// Makes the other part the one in the fields.
    fn swap_part(&mut self) {
        let Some(mut other) = self.split.take() else {
            return;
        };
        std::mem::swap(&mut self.bounds, &mut other.bounds);
        std::mem::swap(&mut self.viewport, &mut other.viewport);
        std::mem::swap(&mut self.origin, &mut other.origin);
        std::mem::swap(&mut self.pan, &mut other.pan);
        if let Some(e) = self.word_mut() {
            e.swap_scroll(&mut other.place);
        }
        other.lower = !other.lower;
        self.split = Some(other);
    }

    /// Runs `f` with the upper or the lower part in the fields.
    pub(super) fn in_part<R>(&mut self, lower: bool, f: impl FnOnce(&mut Self) -> R) -> R {
        if self.split.as_ref().is_none_or(|s| s.lower == lower) {
            return f(self);
        }
        self.swap_part();
        self.lend(true);
        // Only the part worked in goes to the caret.
        let follow = std::mem::take(&mut self.follow);
        let r = f(self);
        self.follow = follow;
        self.lend(false);
        self.swap_part();
        r
    }

    fn lend(&mut self, on: bool) {
        if let Some(s) = &mut self.split {
            s.lent = on;
        }
    }

    /// Whether this is the part worked in.
    pub(super) fn works_in(&self, lower: bool) -> bool {
        self.split
            .as_ref()
            .is_none_or(|s| s.lower == lower && !s.lent)
    }

    /// Whether the lower part is the one worked in.
    pub(super) fn lower_part(&self) -> bool {
        self.split.as_ref().is_some_and(|s| s.lower)
    }

    /// The part `at` is in.
    pub(super) fn part_at(&self, at: Point<Pixels>) -> bool {
        match &self.split {
            Some(s) if s.bounds.contains(&at) => !s.lower,
            Some(s) => s.lower,
            None => false,
        }
    }

    /// A press works in the part it is in from now on.
    pub(super) fn enter_part(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        if self.part_at(at) != self.lower_part() {
            self.swap_part();
            cx.notify();
        }
    }

    fn drag_split(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        let (now, lower) = (self.bounds, self.lower_part());
        let Some(s) = self.split.as_mut().filter(|s| s.dragging) else {
            return;
        };
        if ev.pressed_button != Some(MouseButton::Left) {
            return self.end_split_drag(cx);
        }
        let (above, below) = if lower {
            (s.bounds, now)
        } else {
            (now, s.bounds)
        };
        let top = above.origin.y;
        let all = (below.origin.y + below.size.height - top).as_f32() - BAR;
        let to = (ev.position.y - top).as_f32() - BAR / 2.0;
        s.share = (to / all.max(1.0)).clamp(0.0, 1.0);
        cx.notify();
    }

    fn end_split_drag(&mut self, cx: &mut Context<Self>) {
        let lower = self.lower_part();
        let Some(s) = self.split.as_mut().filter(|s| s.dragging) else {
            return;
        };
        s.dragging = false;
        let (mine, other) = (self.viewport.1, s.viewport.1);
        if mine.min(other) < LEAST {
            // The part that was pushed out goes, whichever it is.
            if mine < other {
                self.swap_part();
            }
            self.split = None;
        } else {
            s.lower = lower;
        }
        cx.notify();
    }

    /// The text: one part, or two with a bar between them.
    pub(super) fn render_parts(&self, cx: &mut Context<Self>) -> Div {
        let part = |lower| DocumentElement {
            view: cx.entity(),
            lower,
        };
        let Some(split) = &self.split else {
            return div()
                .size_full()
                .capture_any_mouse_down(cx.listener(|v, ev: &gpui::MouseDownEvent, _, _| {
                    v.come_to(ev.position);
                }))
                .child(part(false));
        };
        let bar: Stateful<Div> = div()
            .id("split-bar")
            .flex_none()
            .w_full()
            .h(px(BAR))
            .bg(rgb(theme::PANEL))
            .border_t_1()
            .border_b_1()
            .border_color(rgb(theme::BORDER))
            .cursor(CursorStyle::ResizeUpDown)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|v, ev: &gpui::MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if ev.click_count >= 2 {
                        return v.toggle_split(cx);
                    }
                    if let Some(s) = &mut v.split {
                        s.dragging = true;
                    }
                }),
            );
        let share = split.share;
        div()
            .size_full()
            .flex()
            .flex_col()
            .capture_any_mouse_down(cx.listener(|v, ev: &gpui::MouseDownEvent, _, cx| {
                v.enter_part(ev.position, cx);
            }))
            .on_mouse_move(cx.listener(|v, ev, _, cx| v.drag_split(ev, cx)))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|v, _, _, cx| v.end_split_drag(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|v, _, _, cx| v.end_split_drag(cx)),
            )
            .child(
                div()
                    .flex_none()
                    .w_full()
                    .h(relative(share))
                    .max_h_full()
                    .overflow_hidden()
                    .child(part(false)),
            )
            .child(bar.named(SharedString::from("Bar between the two parts")))
            .child(div().flex_1().min_h_0().w_full().child(part(true)))
    }
}
