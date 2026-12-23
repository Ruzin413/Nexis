//! The drop-down for a colour: the theme's colours, the standard ones, those
//! used last, and below them any colour by its code or from a square.

use gpui::{
    Bounds, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, SharedString,
    Subscription, Window, canvas, div, linear_color_stop, linear_gradient, prelude::*, px,
};

use crate::colors::{self, Paint};
use crate::controls::{field, small_button};
use crate::icons::icon;
use crate::names::Named;
use crate::prompt::{Pressed, Prompt};
use crate::theme::{self, rgb};

/// What is chosen from.
#[derive(Clone)]
pub struct Colors {
    pub theme: [u32; 12],
    pub now: Paint,
    /// The words for no colour, such as "Automatic" or "No fill". `None`:
    /// there must be one.
    pub clear: Option<SharedString>,
}

impl Colors {
    pub fn new(theme: [u32; 12], now: Paint) -> Self {
        Self {
            theme,
            now,
            clear: None,
        }
    }

    pub fn clear(mut self, words: impl Into<SharedString>) -> Self {
        self.clear = Some(words.into());
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Picked {
    /// The mouse or the arrow keys are on it: show it on the page.
    Try(Paint),
    /// Take back what was shown.
    Leave,
    Choose(Paint),
}

#[derive(Clone, Copy, PartialEq)]
enum Drag {
    Square,
    Hue,
}

pub struct ColorPicker {
    from: Colors,
    focus: FocusHandle,
    code: Entity<Prompt>,
    /// The rows of colours that the arrow keys go through.
    rows: Vec<Vec<Paint>>,
    at: Option<(usize, usize)>,
    tried: bool,
    /// Any colour: hue, saturation and value.
    mixed: (f32, f32, f32),
    mixing: bool,
    drag: Option<Drag>,
    square: Bounds<Pixels>,
    hues: Bounds<Pixels>,
    _watch: [Subscription; 2],
}

impl EventEmitter<Picked> for ColorPicker {}
impl EventEmitter<DismissEvent> for ColorPicker {}

impl Focusable for ColorPicker {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

const TILE: f32 = 20.;
const WIDTH: f32 = 236.;

/// The rows from the top: no colour, the theme with its tints, the standard
/// colours and the recent ones.
fn rows(from: &Colors, recent: &[u32]) -> Vec<Vec<Paint>> {
    let mut rows = Vec::new();
    if from.clear.is_some() {
        rows.push(vec![Paint::Clear]);
    }
    rows.push(
        colors::SHOWN
            .map(|slot| Paint::Theme { slot, tint: 0 })
            .to_vec(),
    );
    for step in 0..5 {
        rows.push(
            colors::SHOWN
                .map(|slot| Paint::Theme {
                    slot,
                    tint: colors::tints(from.theme[usize::from(slot)])[step],
                })
                .to_vec(),
        );
    }
    rows.push(colors::STANDARD.map(|s| Paint::Rgb(s.1)).to_vec());
    if !recent.is_empty() {
        rows.push(recent.iter().map(|c| Paint::Rgb(*c)).collect());
    }
    rows
}

/// Where an arrow key goes. `None`: out at the bottom.
fn moved(rows: &[Vec<Paint>], at: Option<(usize, usize)>, key: &str) -> Option<(usize, usize)> {
    let Some((row, col)) = at else {
        return Some((0, 0));
    };
    let last = |row: usize| rows[row].len() - 1;
    Some(match key {
        "left" if col > 0 => (row, col - 1),
        "left" if row > 0 => (row - 1, last(row - 1)),
        "right" if col < last(row) => (row, col + 1),
        "right" if row + 1 < rows.len() => (row + 1, 0),
        "up" if row > 0 => (row - 1, col.min(last(row - 1))),
        "down" if row + 1 < rows.len() => (row + 1, col.min(last(row + 1))),
        "down" => return None,
        _ => (row, col),
    })
}

impl ColorPicker {
    pub fn new(from: Colors, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let start = from.now.rgb(&from.theme).unwrap_or(0x4472C4);
        let code = cx.new(|cx| {
            let mut p = Prompt::search("#1A2B3C or 26, 43, 60", cx);
            p.set_text(&format!("#{start:06X}"), cx);
            p
        });
        let rows = rows(&from, colors::recent(cx));
        let at = rows
            .iter()
            .enumerate()
            .find_map(|(r, row)| Some((r, row.iter().position(|p| *p == from.now)?)));
        let _watch = [
            cx.observe(&code, |this, code, cx| {
                let Some(color) = colors::read(code.read(cx).text()) else {
                    return;
                };
                if color != this.color() {
                    this.mixed = colors::to_hsv(color);
                    this.attempt(Paint::Rgb(color), cx);
                }
            }),
            cx.subscribe_in(
                &code,
                window,
                |this, _, key: &Pressed, window, cx| match key {
                    Pressed::Enter => this.use_mixed(cx),
                    Pressed::Up => window.focus(&this.focus, cx),
                    Pressed::Down => {}
                },
            ),
        ];
        Self {
            from,
            focus: cx.focus_handle(),
            code,
            rows,
            at,
            tried: false,
            mixed: colors::to_hsv(start),
            mixing: false,
            drag: None,
            square: Bounds::default(),
            hues: Bounds::default(),
            _watch,
        }
    }

    fn color(&self) -> u32 {
        let (h, s, v) = self.mixed;
        colors::from_hsv(h, s, v)
    }

    fn attempt(&mut self, paint: Paint, cx: &mut Context<Self>) {
        self.tried = true;
        cx.emit(Picked::Try(paint));
        cx.notify();
    }

    fn leave(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.tried) {
            cx.emit(Picked::Leave);
        }
    }

    fn choose(&mut self, paint: Paint, cx: &mut Context<Self>) {
        colors::used(paint, cx);
        self.tried = false;
        cx.emit(Picked::Choose(paint));
        cx.emit(DismissEvent);
    }

    fn use_mixed(&mut self, cx: &mut Context<Self>) {
        // What is in the box counts, if it is a colour.
        if let Some(color) = colors::read(self.code.read(cx).text()) {
            self.choose(Paint::Rgb(color), cx);
        }
    }

    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = e.keystroke.key.as_str();
        let here = self.focus.is_focused(window);
        match key {
            "escape" => {
                self.leave(cx);
                cx.emit(DismissEvent);
            }
            "tab" => {
                self.mixing = true;
                if here {
                    let code = self.code.clone();
                    code.update(cx, |p, cx| p.select_all(cx));
                    window.focus(&code.focus_handle(cx), cx);
                } else {
                    window.focus(&self.focus, cx);
                }
            }
            "enter" | "space" if here => {
                if let Some((r, c)) = self.at {
                    self.choose(self.rows[r][c], cx);
                }
            }
            "left" | "right" | "up" | "down" if here => match moved(&self.rows, self.at, key) {
                Some(to) => {
                    self.at = Some(to);
                    self.attempt(self.rows[to.0][to.1], cx);
                }
                None => {
                    self.mixing = true;
                    window.focus(&self.code.focus_handle(cx), cx);
                }
            },
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// The mouse in the square or on the bar of hues.
    fn mix(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let share =
            |at: Pixels, from: Pixels, size: Pixels| ((at - from) / size.max(px(1.))).clamp(0., 1.);
        match self.drag {
            Some(Drag::Square) => {
                let b = self.square;
                self.mixed.1 = share(at.x, b.left(), b.size.width);
                self.mixed.2 = 1. - share(at.y, b.top(), b.size.height);
            }
            // The end of the bar is red again, as the beginning.
            Some(Drag::Hue) => {
                let b = self.hues;
                self.mixed.0 = share(at.x, b.left(), b.size.width).min(0.999);
            }
            None => return,
        }
        let color = self.color();
        self.code
            .update(cx, |p, cx| p.set_text(&format!("#{color:06X}"), cx));
        self.attempt(Paint::Rgb(color), cx);
    }

    fn tile(&self, r: usize, c: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let paint = self.rows[r][c];
        let color = paint.rgb(&self.from.theme).unwrap_or(0xFFFFFF);
        let on = self.at == Some((r, c));
        let now = self.from.now == paint;
        div()
            .id(("color", r * 16 + c))
            .named(paint.name())
            .size(px(TILE))
            .flex()
            .items_center()
            .justify_center()
            .rounded_sm()
            .border_1()
            .border_color(rgb(if on || now {
                theme::FOCUS
            } else {
                theme::PANEL
            }))
            .cursor_pointer()
            .hover(|s| s.border_color(rgb(theme::TEXT)))
            .child(
                div()
                    .size(px(TILE - 4.))
                    .rounded_sm()
                    .border_1()
                    .border_color(rgb(theme::BORDER))
                    // The colour itself, also when the app is dark.
                    .bg(gpui::rgb(color)),
            )
            .tooltip(crate::shell::ribbon::tip(paint.name(), "", ""))
            .on_hover(cx.listener(move |this, inside: &bool, _, cx| {
                if *inside {
                    this.at = Some((r, c));
                    this.attempt(paint, cx);
                } else if this.at == Some((r, c)) {
                    this.at = None;
                    this.leave(cx);
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, _, cx| this.choose(paint, cx)))
    }

    fn mixer(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (h, s, v) = self.mixed;
        let own = cx.entity().downgrade();
        let watch = move |which: Drag| {
            let own = own.clone();
            canvas(
                move |bounds, _, cx| {
                    let _ = own.update(cx, |this, _| match which {
                        Drag::Square => this.square = bounds,
                        Drag::Hue => this.hues = bounds,
                    });
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_full()
        };
        type Press = Box<dyn Fn(&MouseDownEvent, &mut Window, &mut gpui::App)>;
        let press = |which: Drag, cx: &mut Context<Self>| -> Press {
            Box::new(cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                window.prevent_default();
                this.drag = Some(which);
                this.mix(e.position, cx);
            }))
        };
        let knob = |x: f32, y: f32| {
            div()
                .absolute()
                .left(gpui::relative(x))
                .top(gpui::relative(y))
                .ml(px(-5.))
                .mt(px(-5.))
                .size(px(10.))
                .rounded_full()
                .border_2()
                .border_color(gpui::white())
                .shadow_sm()
        };
        let across = |from: gpui::Hsla, to: gpui::Hsla, angle: f32| {
            linear_gradient(
                angle,
                linear_color_stop(from, 0.),
                linear_color_stop(to, 1.),
            )
        };
        let full = |h: f32| gpui::Hsla::from(gpui::rgb(colors::from_hsv(h, 1., 1.)));
        let square = div()
            .id("square")
            .relative()
            .h(px(110.))
            .w_full()
            .cursor_crosshair()
            .child(
                div()
                    .absolute()
                    .size_full()
                    .bg(across(gpui::white(), full(h), 90.)),
            )
            .child(div().absolute().size_full().bg(across(
                gpui::transparent_black(),
                gpui::black(),
                180.,
            )))
            .child(watch(Drag::Square))
            .child(knob(s, 1. - v))
            .on_mouse_down(MouseButton::Left, press(Drag::Square, cx));
        let hues = div()
            .id("hues")
            .relative()
            .flex()
            .h(px(14.))
            .w_full()
            .cursor_crosshair()
            .children((0..6).map(|i| {
                let i = i as f32;
                div()
                    .flex_1()
                    .h_full()
                    .bg(across(full(i / 6.), full((i + 1.) / 6.), 90.))
            }))
            .child(watch(Drag::Hue))
            .child(knob(h, 0.5))
            .on_mouse_down(MouseButton::Left, press(Drag::Hue, cx));
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(square)
            .child(hues)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .size(px(26.))
                            .flex_none()
                            .rounded_sm()
                            .border_1()
                            .border_color(rgb(theme::BORDER))
                            .bg(gpui::rgb(self.color())),
                    )
                    .child(field(self.code.clone()))
                    .child(
                        small_button("use-color", "Use", true)
                            .on_click(cx.listener(|this, _, _, cx| this.use_mixed(cx))),
                    ),
            )
    }
}

impl Render for ColorPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let heading = |text: &'static str| {
            div()
                .pt_1()
                .text_size(px(11.))
                .text_color(rgb(theme::MUTED))
                .child(text)
        };
        let first = usize::from(self.from.clear.is_some());
        let row = |r: usize, cx: &mut Context<Self>| {
            div()
                .flex()
                .justify_between()
                .w_full()
                .children((0..self.rows[r].len()).map(|c| self.tile(r, c, cx)))
        };
        let clear = self.from.clear.clone().map(|words| {
            let on = self.at == Some((0, 0));
            div()
                .id("clear")
                .named(words.clone())
                .flex()
                .items_center()
                .gap_2()
                .px_1()
                .h(px(26.))
                .rounded_sm()
                .cursor_pointer()
                .when(on, |d| d.bg(rgb(theme::SELECTED)))
                .when(!on, |d| d.hover(|s| s.bg(rgb(theme::HOVER))))
                .child(icon("square", 16., theme::MUTED))
                .child(words)
                .on_hover(cx.listener(|this, inside: &bool, _, cx| {
                    if *inside {
                        this.at = Some((0, 0));
                        this.attempt(Paint::Clear, cx);
                    } else {
                        this.at = None;
                        this.leave(cx);
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(|this, _, _, cx| this.choose(Paint::Clear, cx)))
        });
        let theme_rows: Vec<_> = (first + 1..first + 6).map(|r| row(r, cx)).collect();
        let standard = row(first + 6, cx);
        let recent = (self.rows.len() > first + 7).then(|| {
            let r = first + 7;
            div()
                .flex()
                .gap(px((WIDTH - 10. * TILE) / 9.))
                .children((0..self.rows[r].len()).map(|c| self.tile(r, c, cx)))
        });
        div()
            .id("colors")
            .track_focus(&self.focus)
            .key_context("ColorPicker")
            .on_key_down(cx.listener(Self::key))
            .flex()
            .flex_col()
            .gap_0p5()
            .p_2()
            .w(px(WIDTH + 18.))
            .text_size(px(13.))
            .text_color(rgb(theme::TEXT))
            .children(clear)
            .child(heading("Colors of the theme"))
            .child(row(first, cx))
            .child(div().h(px(3.)))
            .children(theme_rows)
            .child(heading("Standard colors"))
            .child(standard)
            .when_some(recent, |d, r| d.child(heading("Used last")).child(r))
            .child(
                div()
                    .id("more-colors")
                    .named("Any other color")
                    .flex()
                    .items_center()
                    .gap_1()
                    .mt_1()
                    .px_1()
                    .h(px(26.))
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(theme::HOVER)))
                    .child(icon(
                        if self.mixing {
                            "chevron-down"
                        } else {
                            "chevron-right"
                        },
                        12.,
                        theme::MUTED,
                    ))
                    .child("Any other color")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.mixing = !this.mixing;
                        cx.notify();
                    })),
            )
            .when(self.mixing, |d| d.child(self.mixer(cx)))
            .when(self.drag.is_some(), |d| {
                d.on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                    if e.pressed_button.is_none() {
                        this.drag = None;
                    }
                    this.mix(e.position, cx);
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseUpEvent, _, cx| {
                        this.drag = None;
                        cx.notify();
                    }),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrow_keys_reach_every_colour() {
        let from = Colors::new(colors::OFFICE, Paint::Clear).clear("Automatic");
        let rows = rows(&from, &[0x123456, 0x654321]);
        assert_eq!(rows.len(), 1 + 6 + 1 + 1);
        assert_eq!(rows[1][4], Paint::Theme { slot: 4, tint: 0 });
        assert_eq!(rows[2][4], Paint::Theme { slot: 4, tint: 80 });
        let go = |at, key| moved(&rows, Some(at), key);
        assert_eq!(moved(&rows, None, "down"), Some((0, 0)));
        assert_eq!(go((0, 0), "down"), Some((1, 0)));
        assert_eq!(go((1, 9), "right"), Some((2, 0)));
        assert_eq!(go((2, 0), "left"), Some((1, 9)));
        assert_eq!(go((7, 8), "down"), Some((8, 1)));
        assert_eq!(go((8, 1), "down"), None);
        assert_eq!(go((1, 6), "up"), Some((0, 0)));
        // Every one is met on the way to the right.
        let mut at = Some((0, 0));
        let mut seen = 1;
        while let Some(next) = moved(&rows, at, "right").filter(|n| Some(*n) != at) {
            at = Some(next);
            seen += 1;
        }
        assert_eq!(seen, rows.iter().map(Vec::len).sum::<usize>());
    }
}
