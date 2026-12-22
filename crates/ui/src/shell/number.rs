//! Numbers in the ribbon: a small box with a unit and arrows, such as the
//! space before a paragraph.
//!
//! ```ignore
//! .rows([
//!     vec![Number::points("space-before", "Before", state.before)
//!         .range(0.0, 1584.0)
//!         .step(6.0)
//!         .help("Space above the paragraph.")
//!         .does(|points| WordCommand::SpaceBefore(points).into())
//!         .into()],
//! ])
//! ```
//!
//! Enter, an arrow and leaving the box do it; Esc leaves the old number.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    Context, Div, Entity, Focusable, KeyDownEvent, MouseButton, SharedString, Subscription, Window,
    anchored, deferred, div, prelude::*, px,
};

use super::ribbon::{Act, Button, Small, tip};
use super::{DISABLED, Shell, column};
use crate::dialog::Input;
use crate::icons::icon;
use crate::prompt::{Pressed, Prompt};
use crate::theme::{self, rgb};
use crate::units::Unit;

type Does = Rc<dyn Fn(f64) -> Act>;

/// See the top of this file.
#[derive(Clone)]
pub struct Number {
    pub(super) button: Button,
    /// The name in front of the box.
    name: Option<SharedString>,
    /// Without the name.
    width: f32,
    input: Rc<RefCell<Input>>,
    does: Option<Does>,
}

impl Number {
    fn of(id: &'static str, label: impl Into<SharedString>, input: Input) -> Self {
        let label = label.into();
        Self {
            button: Button::new(id, "hash", label.clone()),
            name: Some(label),
            width: 74.,
            input: Rc::new(RefCell::new(input)),
            does: None,
        }
    }

    /// `None`: what is selected has several values.
    pub fn new(
        id: &'static str,
        label: impl Into<SharedString>,
        value: impl Into<Option<f64>>,
        unit: Unit,
    ) -> Self {
        Self::of(id, label, Input::number(id, value).unit(unit))
    }

    /// A length in points, shown in the unit the user has chosen.
    pub fn length(
        id: &'static str,
        label: impl Into<SharedString>,
        points: impl Into<Option<f64>>,
    ) -> Self {
        Self::of(id, label, Input::length(id, points))
    }

    /// A length always shown in points.
    pub fn points(
        id: &'static str,
        label: impl Into<SharedString>,
        points: impl Into<Option<f64>>,
    ) -> Self {
        Self::of(id, label, Input::points(id, points))
    }

    fn with(self, f: impl FnOnce(Input) -> Input) -> Self {
        let empty = Input::note("");
        let input = self.input.replace(empty);
        self.input.replace(f(input));
        self
    }

    /// In points for a length.
    pub fn range(self, from: f64, to: f64) -> Self {
        self.with(|i| i.range(from, to))
    }

    /// What an arrow adds, in the unit shown.
    pub fn step(self, by: f64) -> Self {
        self.with(|i| i.step(by))
    }

    /// The width of the box.
    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// Only the box; the name is in its tooltip.
    pub fn bare(mut self) -> Self {
        self.name = None;
        self
    }

    pub fn help(mut self, help: impl Into<SharedString>) -> Self {
        self.button = self.button.help(help);
        self
    }

    pub fn letters(mut self, letters: &'static str) -> Self {
        self.button = self.button.letters(letters);
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.button = self.button.enabled(enabled);
        self
    }

    /// What is done with a new number, which is in points for a length.
    pub fn does(mut self, does: impl Fn(f64) -> Act + 'static) -> Self {
        self.does = Some(Rc::new(does));
        let id: SharedString = self.button.id.into();
        // For the keyboard: Alt and its letters go into the box.
        self.button = self.button.does(Act::run(move |shell, window, cx| {
            shell.enter_number(&id, window, cx)
        }));
        self
    }

    pub(super) fn full_width(&self, width: impl Fn(&str) -> f32) -> f32 {
        let name = self.name.as_ref().map_or(0., |n| width(n) + 6.);
        name + self.width
    }
}

impl From<Number> for Small {
    fn from(number: Number) -> Self {
        Small::Number(number)
    }
}

/// A box as it stands between two drawings.
pub(super) struct NumberBox {
    prompt: Entity<Prompt>,
    /// The text for the number the document has.
    written: String,
    wrong: Option<SharedString>,
    now: Number,
    _watch: [Subscription; 2],
}

impl Shell {
    /// Puts the keyboard into the box, with everything in it selected.
    fn enter_number(&mut self, id: &SharedString, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(b) = self.ribbon.numbers.get(id) {
            window.focus(&b.prompt.focus_handle(cx), cx);
            b.prompt.update(cx, |p, cx| p.select_all(cx));
        }
    }

    /// Does what was typed. `false`: it is no number that can be used.
    fn take_number(
        &mut self,
        id: &SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(b) = self.ribbon.numbers.get_mut(id) else {
            return true;
        };
        let text = b.prompt.read(cx).text().to_owned();
        if text == b.written {
            return true;
        }
        let mut input = b.now.input.borrow_mut();
        let new = input.typed(&text);
        b.wrong = input.wrong();
        if b.wrong.is_some() {
            cx.notify();
            return false;
        }
        let value = input.value().filter(|_| new);
        // What is drawn next is what the document says then.
        b.written = text;
        drop(input);
        let act = value.and_then(|v| b.now.does.as_ref().map(|does| does(v)));
        if let Some(act) = act {
            self.act(&act, window, cx);
        }
        cx.notify();
        true
    }

    fn step_number(
        &mut self,
        id: &SharedString,
        up: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // From what is typed now, not from what was there before.
        if !self.take_number(id, window, cx) {
            return;
        }
        let Some(b) = self.ribbon.numbers.get_mut(id) else {
            return;
        };
        let mut input = b.now.input.borrow_mut();
        let Some(to) = input.stepped(up).filter(|to| input.value() != Some(*to)) else {
            return;
        };
        input.put(to);
        let text = input.written();
        drop(input);
        b.written = text.clone();
        b.prompt.update(cx, |p, cx| p.set_text(&text, cx));
        if let Some(act) = b.now.does.as_ref().map(|does| does(to)) {
            self.act(&act, window, cx);
        }
        cx.notify();
    }

    fn make_number(
        &mut self,
        number: &Number,
        id: &SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let written = number.input.borrow().written();
        let prompt = cx.new(|cx| {
            let mut p = Prompt::search("", cx);
            p.set_text(&written, cx);
            p
        });
        let (keys, left) = (id.clone(), id.clone());
        let _watch = [
            cx.subscribe_in(
                &prompt,
                window,
                move |shell, _, key: &Pressed, window, cx| match key {
                    Pressed::Enter => {
                        if shell.take_number(&keys, window, cx) {
                            shell.focus_editor(window, cx);
                        }
                    }
                    Pressed::Up => shell.step_number(&keys, true, window, cx),
                    Pressed::Down => shell.step_number(&keys, false, window, cx),
                },
            ),
            cx.on_blur(
                &prompt.focus_handle(cx),
                window,
                move |shell, window, cx| {
                    if !shell.take_number(&left, window, cx)
                        && let Some(b) = shell.ribbon.numbers.get_mut(&left)
                    {
                        // It cannot be used: the old one comes back.
                        b.wrong = None;
                        let text = b.written.clone();
                        b.prompt.update(cx, |p, cx| p.set_text(&text, cx));
                    }
                },
            ),
        ];
        self.ribbon.numbers.insert(
            id.clone(),
            NumberBox {
                prompt,
                written,
                wrong: None,
                now: number.clone(),
                _watch,
            },
        );
    }

    pub(super) fn number(
        &mut self,
        number: &Number,
        letters: Option<Div>,
        marked: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let id: SharedString = number.button.id.into();
        if !self.ribbon.numbers.contains_key(&id) {
            self.make_number(number, &id, window, cx);
        }
        let Some(b) = self.ribbon.numbers.get_mut(&id) else {
            return div();
        };
        // The document changed: the box follows, unless something was typed.
        let written = number.input.borrow().written();
        let typing = b.prompt.read(cx).text() != b.written;
        let here = b.prompt.focus_handle(cx).is_focused(window);
        if !typing && written != b.written {
            b.prompt.update(cx, |p, cx| p.set_text(&written, cx));
            b.written = written;
        }
        b.now = number.clone();
        let wrong = b.wrong.clone();
        let prompt = b.prompt.clone();
        let live = number.button.enabled && number.does.is_some();
        let arrow = |up: bool, cx: &mut Context<Self>| {
            let id = id.clone();
            div()
                .id((number.button.id, usize::from(up)))
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .w(px(14.))
                .hover(|s| s.bg(rgb(theme::HOVER)))
                .child(icon(
                    if up { "chevron-up" } else { "chevron-down" },
                    8.,
                    theme::MUTED,
                ))
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .on_click(
                    cx.listener(move |shell, _, window, cx| shell.step_number(&id, up, window, cx)),
                )
        };
        let border = match (&wrong, here || marked) {
            (Some(_), _) => theme::BAD,
            (_, true) => theme::FOCUS,
            _ => theme::BORDER,
        };
        let look = div()
            .id(id.clone())
            .flex()
            .items_center()
            .w(px(number.width))
            .h(px(super::ribbon::LINE))
            .pl_1()
            .rounded_sm()
            .border_1()
            .border_color(rgb(border))
            .bg(rgb(theme::SURFACE))
            .overflow_hidden()
            .tooltip(tip(
                number.button.label.clone(),
                number.button.keys.clone(),
                number.button.help.clone(),
            ))
            .on_key_down(cx.listener(|shell, e: &KeyDownEvent, window, cx| {
                if e.keystroke.key == "escape" {
                    cx.stop_propagation();
                    for b in shell.ribbon.numbers.values_mut() {
                        b.wrong = None;
                        let text = b.written.clone();
                        b.prompt.update(cx, |p, cx| {
                            if p.text() != text {
                                p.set_text(&text, cx)
                            }
                        });
                    }
                    shell.focus_editor(window, cx);
                }
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .when(live, |d| d.child(prompt.clone()))
                    .when(!live, |d| d.child(prompt.read(cx).text().to_owned())),
            )
            .when(live, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .h_full()
                        .child(arrow(true, cx))
                        .child(arrow(false, cx)),
                )
            });
        let says = wrong.map(|why| {
            deferred(
                anchored().snap_to_window_with_margin(px(8.)).child(
                    div()
                        .mt_1()
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .border_1()
                        .border_color(rgb(theme::BORDER))
                        .bg(rgb(theme::SURFACE))
                        .shadow_md()
                        .text_color(rgb(theme::BAD))
                        .child(why),
                ),
            )
        });
        div()
            .flex()
            .items_center()
            .gap_1p5()
            .when(!live, |d| d.opacity(DISABLED))
            .children(
                number
                    .name
                    .clone()
                    .map(|n| div().flex_none().whitespace_nowrap().child(n)),
            )
            .child(
                column()
                    .relative()
                    .child(look)
                    .children(letters)
                    .children(says),
            )
    }
}
