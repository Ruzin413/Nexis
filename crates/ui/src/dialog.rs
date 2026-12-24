//! The one kind of dialog of the app. A feature says what is asked, and gets
//! the answers:
//!
//! ```ignore
//! Dialog::new("Columns")
//!     .rows([
//!         Row::new("Number", Input::number("count", 2.0).range(1.0, 12.0)),
//!         Row::new("Spacing", Input::length("gap", 36.0).range(0.0, 700.0)),
//!         Row::wide(Input::check("line", "Line between", false)),
//!     ])
//!     .on_change(|form, _changed, _window, cx| { /* show it on the page */ })
//!     .on_cancel(|_form, _window, cx| { /* take that back */ })
//!     .on_ok(|form, _window, cx| {
//!         let count = form.number("count");
//!         Ok(())
//!     })
//!     .open(window, cx);
//! ```
//!
//! The page can be scrolled while a dialog is open, and with
//! [`Dialog::beside_the_page`] worked in as well.

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    AnyElement, AnyWindowHandle, App, Context, DismissEvent, Div, Entity, FocusHandle, Focusable,
    Global, KeyBinding, KeyDownEvent, Keystroke, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, ScrollStrategy, SharedString, Stateful, Subscription,
    UniformListScrollHandle, Window, WindowId, actions, anchored, deferred, div, point, prelude::*,
    px, uniform_list,
};

use crate::color_picker::{ColorPicker, Colors, Picked};
use crate::colors::Paint;
use crate::controls::{icon_button, muted};
use crate::icons::icon;
use crate::names::Named;
use crate::prompt::{Pressed, Prompt};
use crate::theme::{self, rgb};
use crate::units::{self, Unit};

actions!(
    dialog,
    [Confirm, Close, NextField, FieldBefore, NextPage, PageBefore]
);

pub fn bind_keys(cx: &mut App) {
    let c = Some("Dialog");
    cx.bind_keys([
        KeyBinding::new("enter", Confirm, c),
        KeyBinding::new("escape", Close, c),
        KeyBinding::new("tab", NextField, c),
        KeyBinding::new("shift-tab", FieldBefore, c),
        KeyBinding::new("ctrl-tab", NextPage, c),
        KeyBinding::new("ctrl-pagedown", NextPage, c),
        KeyBinding::new("ctrl-shift-tab", PageBefore, c),
        KeyBinding::new("ctrl-pageup", PageBefore, c),
    ]);
}

type Change = Rc<dyn Fn(&mut Form, &str, &mut Window, &mut Context<Form>)>;
type Press = Rc<dyn Fn(&mut Form, &mut Window, &mut Context<Form>)>;
type Enter = Rc<dyn Fn(&mut Window, &mut App)>;
type Answer = Rc<dyn Fn(&mut Form, &mut Window, &mut Context<Form>) -> Result<(), SharedString>>;
type Test = Rc<dyn Fn(&Form) -> bool>;
type Draw = Rc<dyn Fn(&Form, &mut Window, &mut Context<Form>) -> AnyElement>;

/// The height of an entry of a list.
const ENTRY: f32 = 24.;
/// The width of the names at the left of the fields.
const NAMES: f32 = 116.;

enum What {
    Text {
        value: String,
        lines: usize,
    },
    Number {
        /// In `unit`, or in points when it is a length.
        value: Option<f64>,
        unit: Unit,
        length: bool,
        range: (f64, f64),
        step: Option<f64>,
        /// What was typed is no number, or one out of range.
        wrong: Option<SharedString>,
    },
    Pick {
        options: Vec<SharedString>,
        chosen: Option<usize>,
    },
    Choice {
        options: Vec<SharedString>,
        chosen: Option<usize>,
    },
    List {
        options: Vec<SharedString>,
        chosen: Option<usize>,
        height: f32,
        scroll: UniformListScrollHandle,
    },
    Check(Option<bool>),
    Color {
        from: Colors,
        picker: Option<(Entity<ColorPicker>, [Subscription; 2])>,
    },
    Button(Press),
    Own(Draw),
    Note,
}

/// One thing to fill in, choose or press.
pub struct Input {
    id: &'static str,
    /// The words of a check mark, button or note.
    name: SharedString,
    hint: SharedString,
    width: Option<f32>,
    what: What,
    enabled: Option<Test>,
    prompt: Option<Entity<Prompt>>,
    focus: Option<FocusHandle>,
    /// The text put into the box last by the program: another one was typed.
    shown: String,
    _watch: Vec<Subscription>,
}

fn names<S: Into<SharedString>>(options: impl IntoIterator<Item = S>) -> Vec<SharedString> {
    options.into_iter().map(Into::into).collect()
}

impl Input {
    fn of(id: &'static str, name: impl Into<SharedString>, what: What) -> Self {
        Self {
            id,
            name: name.into(),
            hint: SharedString::default(),
            width: None,
            what,
            enabled: None,
            prompt: None,
            focus: None,
            shown: String::new(),
            _watch: Vec::new(),
        }
    }

    pub fn text(id: &'static str, value: impl Into<String>) -> Self {
        let value = value.into();
        Self::of(id, "", What::Text { value, lines: 1 })
    }

    /// Room for several lines of text; Enter begins a new one.
    pub fn lines(mut self, count: usize) -> Self {
        if let What::Text { lines, .. } = &mut self.what {
            *lines = count.max(1);
        }
        self
    }

    /// `None` leaves the box empty, as when the selection has several values.
    pub fn number(id: &'static str, value: impl Into<Option<f64>>) -> Self {
        let what = What::Number {
            value: value.into(),
            unit: Unit::None,
            length: false,
            range: (f64::MIN, f64::MAX),
            step: None,
            wrong: None,
        };
        Self::of(id, "", what).width(96.)
    }

    /// A length in points, shown and typed in the unit of the user.
    pub fn length(id: &'static str, points: impl Into<Option<f64>>) -> Self {
        let mut input = Self::number(id, points);
        if let What::Number { unit, length, .. } = &mut input.what {
            (*unit, *length) = (units::lengths(), true);
        }
        input
    }

    /// A length always shown in points, such as the space after a paragraph.
    pub fn points(id: &'static str, points: impl Into<Option<f64>>) -> Self {
        let mut input = Self::number(id, points).unit(Unit::Point);
        if let What::Number { length, .. } = &mut input.what {
            *length = true;
        }
        input
    }

    pub fn unit(mut self, to: Unit) -> Self {
        if let What::Number { unit, .. } = &mut self.what {
            *unit = to;
        }
        self
    }

    /// The smallest and the largest number allowed, in points for a length.
    pub fn range(mut self, from: f64, to: f64) -> Self {
        if let What::Number { range, .. } = &mut self.what {
            *range = (from, to);
        }
        self
    }

    /// What an arrow adds, in the unit shown.
    pub fn step(mut self, by: f64) -> Self {
        if let What::Number { step, .. } = &mut self.what {
            *step = Some(by);
        }
        self
    }

    /// A drop-down list.
    pub fn pick<S: Into<SharedString>>(
        id: &'static str,
        options: impl IntoIterator<Item = S>,
        chosen: impl Into<Option<usize>>,
    ) -> Self {
        let (options, chosen) = (names(options), chosen.into());
        Self::of(id, "", What::Pick { options, chosen })
    }

    /// A few options side by side.
    pub fn choice<S: Into<SharedString>>(
        id: &'static str,
        options: impl IntoIterator<Item = S>,
        chosen: impl Into<Option<usize>>,
    ) -> Self {
        let (options, chosen) = (names(options), chosen.into());
        Self::of(id, "", What::Choice { options, chosen })
    }

    /// A list that is always open.
    pub fn list<S: Into<SharedString>>(
        id: &'static str,
        options: impl IntoIterator<Item = S>,
        chosen: impl Into<Option<usize>>,
        height: f32,
    ) -> Self {
        let what = What::List {
            options: names(options),
            chosen: chosen.into(),
            height,
            scroll: UniformListScrollHandle::new(),
        };
        Self::of(id, "", what)
    }

    /// `None` shows a dash: some of what is selected has it.
    pub fn check(
        id: &'static str,
        name: impl Into<SharedString>,
        on: impl Into<Option<bool>>,
    ) -> Self {
        Self::of(id, name, What::Check(on.into()))
    }

    /// A colour, chosen from the picker below it.
    pub fn color(id: &'static str, from: Colors) -> Self {
        Self::of(id, "", What::Color { from, picker: None }).width(150.)
    }

    pub fn button(
        id: &'static str,
        name: impl Into<SharedString>,
        press: impl Fn(&mut Form, &mut Window, &mut Context<Form>) + 'static,
    ) -> Self {
        Self::of(id, name, What::Button(Rc::new(press)))
    }

    /// Something drawn from what the form says now, such as a sample.
    pub fn own<E: IntoElement>(
        draw: impl Fn(&Form, &mut Window, &mut Context<Form>) -> E + 'static,
    ) -> Self {
        let draw: Draw = Rc::new(move |form, window, cx| draw(form, window, cx).into_any_element());
        Self::of("", "", What::Own(draw))
    }

    pub fn note(text: impl Into<SharedString>) -> Self {
        Self::of("", text, What::Note)
    }

    /// Shown in an empty box.
    pub fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = hint.into();
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    /// Grey unless this holds.
    pub fn enabled(mut self, test: impl Fn(&Form) -> bool + 'static) -> Self {
        self.enabled = Some(Rc::new(test));
        self
    }

    fn unit_scale(unit: Unit, length: bool) -> f64 {
        match length {
            true => unit.points().unwrap_or(1.0),
            false => 1.0,
        }
    }

    /// The value as it stands in the box.
    pub(crate) fn written(&self) -> String {
        match &self.what {
            What::Text { value, .. } => value.clone(),
            What::Number {
                value: Some(v),
                unit,
                length,
                ..
            } => unit.show(v / Self::unit_scale(*unit, *length)),
            _ => String::new(),
        }
    }

    /// Takes over what was typed. `false`: it changes nothing.
    pub(crate) fn typed(&mut self, text: &str) -> bool {
        match &mut self.what {
            What::Text { value, .. } => {
                let new = value != text;
                *value = text.to_owned();
                new
            }
            What::Number {
                value,
                unit,
                length,
                range,
                wrong,
                ..
            } => {
                let scale = Self::unit_scale(*unit, *length);
                let read = units::read(text, *unit).map(|v| v * scale);
                *wrong = match read {
                    // A hint says what an empty box means.
                    None if text.trim().is_empty() => {
                        self.hint.is_empty().then(|| "Give a number.".into())
                    }
                    None => {
                        Some(format!("This is no number. Write it as {}.", unit.show(2.5)).into())
                    }
                    // Rounding when shown must not make a limit unreachable.
                    Some(v) if v < range.0 - 0.01 * scale || v > range.1 + 0.01 * scale => {
                        Some(between(*unit, range.0 / scale, range.1 / scale).into())
                    }
                    Some(_) => None,
                };
                if wrong.is_some() {
                    return false;
                }
                let read = read.map(|v| v.clamp(range.0, range.1));
                let new = *value != read;
                *value = read;
                new
            }
            _ => false,
        }
    }

    /// The number after a press of an arrow.
    pub(crate) fn stepped(&self, up: bool) -> Option<f64> {
        let What::Number {
            value,
            unit,
            length,
            range,
            step,
            ..
        } = &self.what
        else {
            return None;
        };
        let scale = Self::unit_scale(*unit, *length);
        let step = step.unwrap_or(unit.step());
        let at = value.unwrap_or(0.0) / scale / step;
        // To the next whole step: 2.54 goes to 2.6, not to 2.64.
        let next = match up {
            true => (at + 1e-6).floor() + 1.0,
            false => (at - 1e-6).ceil() - 1.0,
        };
        Some((next * step * scale).clamp(range.0, range.1))
    }

    pub(crate) fn value(&self) -> Option<f64> {
        match self.what {
            What::Number { value, .. } => value,
            _ => None,
        }
    }

    pub(crate) fn put(&mut self, to: f64) {
        if let What::Number { value, wrong, .. } = &mut self.what {
            (*value, *wrong) = (Some(to), None);
        }
    }

    /// What is wrong with the number typed.
    pub(crate) fn wrong(&self) -> Option<SharedString> {
        match &self.what {
            What::Number { wrong, .. } => wrong.clone(),
            _ => None,
        }
    }

    fn options(&self) -> &[SharedString] {
        match &self.what {
            What::Pick { options, .. }
            | What::Choice { options, .. }
            | What::List { options, .. } => options,
            _ => &[],
        }
    }

    fn chosen(&self) -> Option<usize> {
        match &self.what {
            What::Pick { chosen, .. } | What::Choice { chosen, .. } | What::List { chosen, .. } => {
                *chosen
            }
            _ => None,
        }
    }

    fn choose(&mut self, to: Option<usize>) {
        let to = to.filter(|i| *i < self.options().len());
        if let What::Pick { chosen, .. } | What::Choice { chosen, .. } | What::List { chosen, .. } =
            &mut self.what
        {
            *chosen = to;
        }
        if let (What::List { scroll, .. }, Some(i)) = (&self.what, to) {
            scroll.scroll_to_item(i, ScrollStrategy::Nearest);
        }
    }
}

fn between(unit: Unit, from: f64, to: f64) -> String {
    match (from > f64::MIN / 1e6, to < f64::MAX / 1e6) {
        (true, true) => format!("This goes from {} to {}.", unit.show(from), unit.show(to)),
        (true, false) => format!("This cannot be less than {}.", unit.show(from)),
        _ => format!("This cannot be more than {}.", unit.show(to)),
    }
}

/// A line of a dialog.
pub struct Row {
    label: SharedString,
    inputs: Vec<Input>,
    /// Without room for a name at the left.
    wide: bool,
    heading: bool,
    shown: Option<Test>,
}

impl Row {
    pub fn new(label: impl Into<SharedString>, input: Input) -> Self {
        Self::of(label, [input])
    }

    /// Several fields after one name.
    pub fn of(label: impl Into<SharedString>, inputs: impl IntoIterator<Item = Input>) -> Self {
        Self {
            label: label.into(),
            inputs: inputs.into_iter().collect(),
            wide: false,
            heading: false,
            shown: None,
        }
    }

    /// From the left edge, for check marks, lists and samples.
    pub fn wide(input: Input) -> Self {
        Self {
            wide: true,
            ..Self::new("", input)
        }
    }

    pub fn wides(inputs: impl IntoIterator<Item = Input>) -> Self {
        Self {
            wide: true,
            ..Self::of("", inputs)
        }
    }

    /// The name of the lines below it.
    pub fn heading(text: impl Into<SharedString>) -> Self {
        Self {
            heading: true,
            ..Self::of(text, [])
        }
    }

    pub fn note(text: impl Into<SharedString>) -> Self {
        Self::wide(Input::note(text))
    }

    /// Only there while this holds.
    pub fn when(mut self, test: impl Fn(&Form) -> bool + 'static) -> Self {
        self.shown = Some(Rc::new(test));
        self
    }
}

struct Page {
    name: SharedString,
    rows: Vec<Row>,
}

/// What a dialog asks and does.
pub struct Dialog {
    title: SharedString,
    pages: Vec<Page>,
    page: usize,
    width: f32,
    confirm: Option<SharedString>,
    buttons: Vec<(SharedString, Press)>,
    change: Option<Change>,
    ok: Option<Answer>,
    cancel: Option<Press>,
    enter: Option<Enter>,
    beside: bool,
}

impl Dialog {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            pages: Vec::new(),
            page: 0,
            width: 440.,
            confirm: Some("OK".into()),
            buttons: Vec::new(),
            change: None,
            ok: None,
            cancel: None,
            enter: None,
            beside: false,
        }
    }

    /// The lines of a dialog without pages.
    pub fn rows(self, rows: impl IntoIterator<Item = Row>) -> Self {
        self.page("", rows)
    }

    /// A page with its name on a tab; call it once for each.
    pub fn page(
        mut self,
        name: impl Into<SharedString>,
        rows: impl IntoIterator<Item = Row>,
    ) -> Self {
        self.pages.push(Page {
            name: name.into(),
            rows: rows.into_iter().collect(),
        });
        self
    }

    /// Opens with this page.
    pub fn first_page(mut self, page: usize) -> Self {
        self.page = page;
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// The word on the button that does it, instead of "OK".
    pub fn confirm(mut self, word: impl Into<SharedString>) -> Self {
        self.confirm = Some(word.into());
        self
    }

    /// Only a Close button: everything is done at once by the inputs.
    pub fn only_close(mut self) -> Self {
        self.confirm = None;
        self
    }

    /// One more button, at the left. The dialog stays open unless `press`
    /// calls [`Form::close`].
    pub fn button(
        mut self,
        name: impl Into<SharedString>,
        press: impl Fn(&mut Form, &mut Window, &mut Context<Form>) + 'static,
    ) -> Self {
        self.buttons.push((name.into(), Rc::new(press)));
        self
    }

    /// Called with the input's id when the user changed it and it is right,
    /// with every letter typed: the place to show the change on the page.
    pub fn on_change(
        mut self,
        f: impl Fn(&mut Form, &str, &mut Window, &mut Context<Form>) + 'static,
    ) -> Self {
        self.change = Some(Rc::new(f));
        self
    }

    /// Does it. An error is shown, and the dialog stays open.
    pub fn on_ok(
        mut self,
        f: impl Fn(&mut Form, &mut Window, &mut Context<Form>) -> Result<(), SharedString> + 'static,
    ) -> Self {
        self.ok = Some(Rc::new(f));
        self
    }

    /// Closed without OK: takes back what `on_change` showed.
    pub fn on_cancel(
        mut self,
        f: impl Fn(&mut Form, &mut Window, &mut Context<Form>) + 'static,
    ) -> Self {
        self.cancel = Some(Rc::new(f));
        self
    }

    /// Enter does this instead of pressing the last button, for a dialog
    /// whose content has a main button of its own.
    pub fn on_enter(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.enter = Some(Rc::new(f));
        self
    }

    /// The page can be worked in while this is open, as with Find.
    pub fn beside_the_page(mut self) -> Self {
        self.beside = true;
        self
    }

    /// The lines and pages without title and buttons, to be shown in a pane:
    /// everything is done at once by `on_change`.
    pub fn docked(mut self, window: &mut Window, cx: &mut App) -> Entity<Form> {
        self.beside = true;
        self.confirm = None;
        cx.new(|cx| {
            let mut form = Form::new(self, None, window, cx);
            form.docked = true;
            form
        })
    }

    /// Shows it over the page, with the keyboard in its first field. One with
    /// the same title that is open is replaced.
    pub fn open(self, window: &mut Window, cx: &mut App) -> Entity<Form> {
        let layer = layer(window, cx);
        let back = window.focused(cx);
        let form = cx.new(|cx| Form::new(self, back, window, cx));
        layer.update(cx, |layer, cx| {
            let title = form.read(cx).title.clone();
            layer.forms.retain(|f| f.read(cx).title != title);
            layer.forms.push(form.clone());
            cx.notify();
        });
        form.update(cx, |form, cx| form.focus_first(window, cx));
        form
    }
}

/// A dialog that is open.
pub struct Form {
    title: SharedString,
    pages: Vec<Page>,
    page: usize,
    width: f32,
    confirm: Option<SharedString>,
    buttons: Vec<(SharedString, Press)>,
    change: Option<Change>,
    ok: Option<Answer>,
    cancel: Option<Press>,
    enter: Option<Enter>,
    beside: bool,
    /// Drawn in a pane, which it cannot close.
    docked: bool,
    error: Option<SharedString>,
    /// The drop-down that is open and the entry marked in it.
    open: Option<(&'static str, usize)>,
    list: UniformListScrollHandle,
    /// Letters typed to find an entry.
    typed: (String, Option<std::time::Instant>),
    focus: FocusHandle,
    /// Of the pages' tabs, the extra buttons, Cancel and OK.
    tabs_focus: FocusHandle,
    button_focus: Vec<FocusHandle>,
    /// Where the keyboard was before.
    back: Option<FocusHandle>,
    moved: Point<Pixels>,
    grabbed: Option<(Point<Pixels>, Point<Pixels>)>,
}

impl Focusable for Form {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// What the user gave, and ways to change it from the program. An id that is
/// not in the dialog gives an empty answer.
impl Form {
    fn input(&self, id: &str) -> Option<&Input> {
        self.pages
            .iter()
            .flat_map(|p| &p.rows)
            .flat_map(|r| &r.inputs)
            .find(|i| i.id == id && !id.is_empty())
    }

    fn input_mut(&mut self, id: &str) -> Option<&mut Input> {
        self.pages
            .iter_mut()
            .flat_map(|p| &mut p.rows)
            .flat_map(|r| &mut r.inputs)
            .find(|i| i.id == id && !id.is_empty())
    }

    pub fn text(&self, id: &str) -> &str {
        match self.input(id).map(|i| &i.what) {
            Some(What::Text { value, .. }) => value,
            _ => "",
        }
    }

    /// In points for a length. `None`: the box is empty.
    pub fn number(&self, id: &str) -> Option<f64> {
        match self.input(id).map(|i| &i.what) {
            Some(What::Number { value, .. }) => *value,
            _ => None,
        }
    }

    /// The place of the chosen option.
    pub fn chosen(&self, id: &str) -> Option<usize> {
        self.input(id)?.chosen()
    }

    pub fn is_on(&self, id: &str) -> bool {
        self.check(id) == Some(true)
    }

    /// `None`: a mixed one that was not touched.
    pub fn check(&self, id: &str) -> Option<bool> {
        match self.input(id).map(|i| &i.what) {
            Some(What::Check(on)) => *on,
            _ => None,
        }
    }

    pub fn paint(&self, id: &str) -> Paint {
        match self.input(id).map(|i| &i.what) {
            Some(What::Color { from, .. }) => from.now,
            _ => Paint::Clear,
        }
    }

    pub fn set_paint(&mut self, id: &str, to: Paint, cx: &mut Context<Self>) {
        if let Some(What::Color { from, .. }) = self.input_mut(id).map(|i| &mut i.what) {
            from.now = to;
            cx.notify();
        }
    }

    pub fn set_text(&mut self, id: &str, text: &str, cx: &mut Context<Self>) {
        if let Some(input) = self.input_mut(id) {
            if let What::Text { value, .. } = &mut input.what {
                *value = text.to_owned();
            }
            write(input, cx);
            cx.notify();
        }
    }

    pub fn set_number(&mut self, id: &str, to: Option<f64>, cx: &mut Context<Self>) {
        if let Some(input) = self.input_mut(id) {
            if let What::Number { value, wrong, .. } = &mut input.what {
                (*value, *wrong) = (to, None);
            }
            write(input, cx);
            cx.notify();
        }
    }

    pub fn set_chosen(&mut self, id: &str, to: Option<usize>, cx: &mut Context<Self>) {
        if let Some(input) = self.input_mut(id) {
            input.choose(to);
            cx.notify();
        }
    }

    pub fn set_check(&mut self, id: &str, to: Option<bool>, cx: &mut Context<Self>) {
        if let Some(What::Check(on)) = self.input_mut(id).map(|i| &mut i.what) {
            *on = to;
            cx.notify();
        }
    }

    /// Other options for a drop-down, choice or list.
    pub fn set_options<S: Into<SharedString>>(
        &mut self,
        id: &str,
        to: impl IntoIterator<Item = S>,
        chosen: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        if let Some(input) = self.input_mut(id) {
            if let What::Pick { options, .. }
            | What::Choice { options, .. }
            | What::List { options, .. } = &mut input.what
            {
                *options = names(to);
            }
            input.choose(chosen);
            cx.notify();
        }
    }

    /// Other lines on a page, as when one more sort level is added. What the
    /// old ones said is gone: put it into the new ones.
    pub fn set_rows(
        &mut self,
        page: usize,
        rows: impl IntoIterator<Item = Row>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(to) = self.pages.get_mut(page) else {
            return;
        };
        to.rows = rows.into_iter().collect();
        for input in to.rows.iter_mut().flat_map(|r| &mut r.inputs) {
            prepare(input, window, cx);
        }
        self.open = None;
        if self.focused(window).is_none() {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    /// Says what is wrong, above the buttons.
    pub fn set_error(&mut self, error: Option<SharedString>, cx: &mut Context<Self>) {
        self.error = error;
        cx.notify();
    }

    /// Goes away without asking `on_cancel`.
    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.docked {
            return;
        }
        // Only if the keyboard is here: the user may be typing in the page.
        let here = self.focus.contains_focused(window, cx) || window.focused(cx).is_none();
        if let Some(back) = self.back.take().filter(|_| here) {
            window.focus(&back, cx);
        }
        let own = cx.entity();
        let layer = layer(window, cx);
        // The layer may be the one that draws this now.
        window.defer(cx, move |_, cx| {
            layer.update(cx, |layer, cx| {
                layer.forms.retain(|f| *f != own);
                cx.notify();
            })
        });
    }

    pub fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(cancel) = self.cancel.clone() {
            cancel(self, window, cx);
        }
        self.close(window, cx);
    }

    /// As if OK was pressed.
    pub fn accept(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.confirm.is_none() {
            return self.close(window, cx);
        }
        if let Some((page, id)) = self.wrong() {
            self.page = page;
            self.focus_input(id, window, cx);
            return cx.notify();
        }
        let answer = match self.ok.clone() {
            Some(ok) => ok(self, window, cx),
            None => Ok(()),
        };
        match answer {
            Ok(()) => self.close(window, cx),
            Err(e) => self.set_error(Some(e), cx),
        }
    }
}

/// Puts the value into the box.
fn write(input: &mut Input, cx: &mut Context<Form>) {
    let text = input.written();
    if let Some(prompt) = input.prompt.clone() {
        input.shown = text.clone();
        prompt.update(cx, |p, cx| {
            if p.text() != text {
                p.set_text(&text, cx)
            }
        });
    }
}

fn prepare(input: &mut Input, window: &mut Window, cx: &mut Context<Form>) {
    let lines = match input.what {
        What::Text { lines, .. } => lines,
        What::Number { .. } => 1,
        What::Own(_) | What::Note => return,
        _ => {
            input.focus = Some(cx.focus_handle());
            return;
        }
    };
    let (id, hint, text) = (input.id, input.hint.clone(), input.written());
    let prompt = cx.new(|cx| {
        let mut p = match lines {
            1 => Prompt::search(hint, cx),
            _ => Prompt::new(hint, cx).keeps_enter(),
        };
        p.set_text(&text, cx);
        p
    });
    let focus = prompt.focus_handle(cx);
    input.shown = text;
    input._watch = vec![
        cx.observe_in(&prompt, window, move |form, prompt, window, cx| {
            let text = prompt.read(cx).text().to_owned();
            let Some(input) = form.input_mut(id) else {
                return;
            };
            if input.shown == text {
                return;
            }
            input.shown = text.clone();
            let new = input.typed(&text);
            form.error = None;
            if new {
                form.changed(id, window, cx);
            }
            cx.notify();
        }),
        cx.subscribe_in(
            &prompt,
            window,
            move |form, _, key: &Pressed, window, cx| match key {
                Pressed::Enter => form.accept(window, cx),
                Pressed::Up => form.step(id, true, window, cx),
                Pressed::Down => form.step(id, false, window, cx),
            },
        ),
        // "3" becomes "3 cm" when the field is left.
        cx.on_blur(&focus, window, move |form, _, cx| {
            if let Some(input) = form.input_mut(id)
                && matches!(input.what, What::Number { wrong: None, .. })
            {
                write(input, cx);
            }
        }),
    ];
    input.focus = Some(focus);
    input.prompt = Some(prompt);
}

impl Form {
    fn new(
        dialog: Dialog,
        back: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut pages = dialog.pages;
        for input in pages
            .iter_mut()
            .flat_map(|p| &mut p.rows)
            .flat_map(|r| &mut r.inputs)
        {
            prepare(input, window, cx);
        }
        let buttons = dialog.buttons.len() + 2;
        Self {
            page: dialog.page.min(pages.len().saturating_sub(1)),
            title: dialog.title,
            pages,
            width: dialog.width,
            confirm: dialog.confirm,
            buttons: dialog.buttons,
            change: dialog.change,
            ok: dialog.ok,
            cancel: dialog.cancel,
            enter: dialog.enter,
            beside: dialog.beside,
            docked: false,
            error: None,
            open: None,
            list: UniformListScrollHandle::new(),
            typed: (String::new(), None),
            focus: cx.focus_handle(),
            tabs_focus: cx.focus_handle(),
            button_focus: (0..buttons).map(|_| cx.focus_handle()).collect(),
            back,
            moved: Point::default(),
            grabbed: None,
        }
    }

    fn changed(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.error = None;
        if let Some(change) = self.change.clone() {
            change(self, id, window, cx);
        }
        cx.notify();
    }

    fn step(&mut self, id: &str, up: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = self.input_mut(id) else {
            return;
        };
        let (Some(to), What::Number { value, .. }) = (input.stepped(up), &input.what) else {
            return;
        };
        if *value != Some(to) {
            self.set_number(id, Some(to), cx);
            self.changed(id, window, cx);
        }
    }

    fn is_enabled(&self, input: &Input) -> bool {
        input.enabled.as_ref().is_none_or(|test| test(self))
    }

    /// The inputs of the page that can be used now.
    fn usable(&self, page: usize) -> impl Iterator<Item = &Input> {
        self.pages
            .get(page)
            .into_iter()
            .flat_map(|p| &p.rows)
            .filter(|r| r.shown.as_ref().is_none_or(|test| test(self)))
            .flat_map(|r| &r.inputs)
            .filter(|i| i.focus.is_some() && self.is_enabled(i))
    }

    /// The first field with something wrong in it.
    fn wrong(&self) -> Option<(usize, &'static str)> {
        (0..self.pages.len()).find_map(|page| {
            self.usable(page)
                .find(|i| matches!(i.what, What::Number { wrong: Some(_), .. }))
                .map(|i| (page, i.id))
        })
    }

    /// Everything the Tab key goes to, in order.
    fn stops(&self) -> Vec<FocusHandle> {
        let tabs = (self.pages.len() > 1).then(|| self.tabs_focus.clone());
        let skip = usize::from(self.confirm.is_none());
        tabs.into_iter()
            .chain(self.usable(self.page).filter_map(|i| i.focus.clone()))
            .chain(
                self.button_focus[..self.button_focus.len() - skip]
                    .iter()
                    .cloned(),
            )
            .collect()
    }

    fn focused(&self, window: &Window) -> Option<usize> {
        self.stops().iter().position(|f| f.is_focused(window))
    }

    /// What has the keyboard may have become grey by its own use, such as
    /// Delete with nothing left; the dialog itself has it then.
    fn keep_focus(&self, window: &mut Window, cx: &mut App) {
        let inputs = self.pages.iter().flat_map(|p| &p.rows);
        let lost = inputs
            .flat_map(|r| &r.inputs)
            .filter(|i| !self.is_enabled(i))
            .any(|i| i.focus.as_ref().is_some_and(|f| f.is_focused(window)));
        if lost {
            window.focus(&self.focus, cx);
        }
    }

    fn focus_input(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = self.input(id) else { return };
        if let Some(focus) = input.focus.clone() {
            window.focus(&focus, cx);
        }
        if let Some(prompt) = &input.prompt {
            prompt.clone().update(cx, |p, cx| p.select_all(cx));
        }
    }

    /// The place of the page that is seen.
    pub fn seen_page(&self) -> usize {
        self.page
    }

    /// Puts the keyboard into an input of the page that is seen.
    pub fn focus_on(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.usable(self.page).any(|i| i.id == id) {
            self.focus_input(id, window, cx);
        }
    }

    fn focus_first(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let first = self.usable(self.page).next().map(|i| i.id);
        match first {
            Some(id) => self.focus_input(id, window, cx),
            None => {
                let main = self.button_focus.len() - 1 - usize::from(self.confirm.is_none());
                window.focus(&self.button_focus[main], cx)
            }
        }
    }

    fn go(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.open = None;
        let stops = self.stops();
        let to = match (self.focused(window), back) {
            (Some(i), false) => (i + 1) % stops.len(),
            (Some(i), true) => (i + stops.len() - 1) % stops.len(),
            (None, false) => 0,
            (None, true) => stops.len() - 1,
        };
        window.focus(&stops[to], cx);
        let id = self
            .usable(self.page)
            .find(|i| i.focus.as_ref() == Some(&stops[to]))
            .map(|i| i.id);
        if let Some(id) = id {
            self.focus_input(id, window, cx);
        }
        cx.notify();
    }

    fn turn_to(&mut self, page: usize, window: &mut Window, cx: &mut Context<Self>) {
        if page != self.page && page < self.pages.len() {
            self.page = page;
            self.open = None;
            if !self.tabs_focus.is_focused(window) {
                self.focus_first(window, cx);
            }
            cx.notify();
        }
    }

    fn turn(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let n = self.pages.len();
        let to = if back {
            self.page + n - 1
        } else {
            self.page + 1
        };
        self.turn_to(to % n.max(1), window, cx);
    }

    fn choose(&mut self, id: &str, to: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.open = None;
        if let Some(input) = self.input_mut(id)
            && input.chosen() != Some(to)
        {
            input.choose(Some(to));
            self.changed(id, window, cx);
        }
        cx.notify();
    }

    fn unfold(&mut self, id: &'static str, cx: &mut Context<Self>) {
        let at = self.chosen(id).unwrap_or(0);
        self.open = Some((id, at));
        self.list = UniformListScrollHandle::new();
        self.list.scroll_to_item(at, ScrollStrategy::Center);
        cx.notify();
    }

    fn press(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        match self.input_mut(id).map(|i| &mut i.what) {
            Some(What::Check(on)) => {
                *on = Some(*on != Some(true));
                self.changed(id, window, cx);
            }
            Some(What::Button(press)) => {
                let press = press.clone();
                press(self, window, cx);
            }
            Some(What::Color { .. }) => self.pick_color(id, window, cx),
            _ => {}
        }
        cx.notify();
    }

    fn pick_color(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = self.input_mut(id) else {
            return;
        };
        let (id, focus) = (input.id, input.focus.clone());
        let What::Color { from, picker } = &mut input.what else {
            return;
        };
        if picker.take().is_some() {
            return;
        }
        let from = from.clone();
        let was = from.now;
        let view = cx.new(|cx| ColorPicker::new(from, window, cx));
        // The colour is shown while the mouse is on it, and put back if it
        // is not taken.
        let set = move |form: &mut Self, to: Paint, window: &mut Window, cx: &mut Context<Self>| {
            if form.paint(id) != to {
                form.set_paint(id, to, cx);
                form.changed(id, window, cx);
            }
        };
        let watch = [
            cx.subscribe_in(
                &view,
                window,
                move |form, _, picked: &Picked, window, cx| match *picked {
                    Picked::Try(paint) | Picked::Choose(paint) => set(form, paint, window, cx),
                    Picked::Leave => set(form, was, window, cx),
                },
            ),
            cx.subscribe_in(
                &view,
                window,
                move |form, _, _: &DismissEvent, window, cx| {
                    form.fold_colors();
                    if let Some(focus) = &focus {
                        window.focus(focus, cx);
                    }
                    cx.notify();
                },
            ),
        ];
        window.focus(&view.focus_handle(cx), cx);
        if let Some(What::Color { picker, .. }) = self.input_mut(id).map(|i| &mut i.what) {
            *picker = Some((view, watch));
        }
    }

    fn fold_colors(&mut self) {
        for input in self
            .pages
            .iter_mut()
            .flat_map(|p| &mut p.rows)
            .flat_map(|r| &mut r.inputs)
        {
            if let What::Color { picker, .. } = &mut input.what {
                *picker = None;
            }
        }
    }

    /// Keys of what is no text box. `true`: it was for the input.
    fn input_key(
        &mut self,
        id: &'static str,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(input) = self.input(id) else {
            return false;
        };
        let key = event.keystroke.key.as_str();
        let m = event.keystroke.modifiers;
        let n = input.options().len();
        if n == 0 {
            if key == "space" && !m.modified() {
                self.press(id, window, cx);
                return true;
            }
            return false;
        }
        if m.control || m.platform {
            return false;
        }
        let is_pick = matches!(input.what, What::Pick { .. });
        let open = self.open.filter(|(open, _)| *open == id);
        if is_pick && (key == "f4" || m.alt && matches!(key, "up" | "down")) {
            match open {
                Some(_) => self.open = None,
                None => self.unfold(id, cx),
            }
            cx.notify();
            return true;
        }
        let at = open.map(|o| o.1).or(input.chosen());
        let to = match key {
            "down" | "right" => Some(at.map_or(0, |i| (i + 1).min(n - 1))),
            "up" | "left" => Some(at.map_or(0, |i| i.saturating_sub(1))),
            "pagedown" => Some(at.map_or(0, |i| (i + 8).min(n - 1))),
            "pageup" => Some(at.map_or(0, |i| i.saturating_sub(8))),
            "home" => Some(0),
            "end" => Some(n - 1),
            "space" if is_pick => {
                match open {
                    Some((_, at)) => self.choose(id, at, window, cx),
                    None => self.unfold(id, cx),
                }
                return true;
            }
            _ => {
                let Some(typed) = event
                    .keystroke
                    .key_char
                    .clone()
                    .filter(|c| !m.alt && !c.chars().any(char::is_control))
                else {
                    return false;
                };
                let now = std::time::Instant::now();
                let old = self
                    .typed
                    .1
                    .is_none_or(|t| now.duration_since(t).as_millis() > 900);
                if old {
                    self.typed.0.clear();
                }
                self.typed.0.push_str(&typed.to_lowercase());
                self.typed.1 = Some(now);
                let found = find(
                    self.input(id).map_or(&[], Input::options),
                    &self.typed.0,
                    at,
                );
                if found.is_none() {
                    return true;
                }
                found
            }
        };
        let Some(to) = to else { return false };
        match open {
            Some(_) => {
                self.open = Some((id, to));
                self.list.scroll_to_item(to, ScrollStrategy::Nearest);
                cx.notify();
            }
            None => self.choose(id, to, window, cx),
        }
        true
    }
}

/// The entry that begins with what was typed. The same letter again goes to
/// the next one with it.
fn find(options: &[SharedString], typed: &str, at: Option<usize>) -> Option<usize> {
    let first = typed.chars().next()?;
    let again = typed.chars().count() > 1 && typed.chars().all(|c| c == first);
    let hits = |word: &str, from: usize| {
        (0..options.len())
            .map(|i| (i + from) % options.len())
            .find(|i| options[*i].to_lowercase().starts_with(word))
    };
    let here = at.unwrap_or(0);
    let next = at.map_or(0, |i| i + 1);
    if again {
        return hits(typed, here).or_else(|| hits(&first.to_string(), next));
    }
    match typed.chars().count() {
        1 => hits(typed, next),
        _ => hits(typed, here),
    }
}

fn frame(on: bool, wrong: bool) -> Div {
    div()
        .flex()
        .items_center()
        .min_w_0()
        .min_h(px(26.))
        .rounded_sm()
        .border_1()
        .border_color(rgb(match (wrong, on) {
            (true, _) => theme::BAD,
            (_, true) => theme::FOCUS,
            _ => theme::BORDER,
        }))
        .bg(rgb(theme::SURFACE))
}

impl Form {
    fn draw_input(&self, input: &Input, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let id = input.id;
        let enabled = self.is_enabled(input);
        let on = input.focus.as_ref().is_some_and(|f| f.is_focused(window));
        let sized = |d: Div| match input.width {
            Some(w) => d.w(px(w)).flex_none(),
            None => d.flex_1(),
        };
        let body: AnyElement = match &input.what {
            What::Own(draw) => return draw(self, window, cx),
            What::Note => {
                return muted(input.name.clone())
                    .flex_1()
                    .min_w_0()
                    .into_any_element();
            }
            What::Text { lines, .. } => sized(frame(on, false))
                .id((id, 2usize))
                .named_as(gpui::Role::TextInput, input.name.clone())
                .px_1p5()
                .when(*lines > 1, |d| {
                    d.items_start().h(px(*lines as f32 * 20. + 8.)).py_1()
                })
                .children(input.prompt.clone().filter(|_| enabled))
                .when(!enabled, |d| d.child(input.written()))
                .into_any_element(),
            What::Number { wrong, .. } => {
                let arrow = |up: bool, cx: &mut Context<Self>| {
                    let name = if up { "chevron-up" } else { "chevron-down" };
                    div()
                        .id((id, usize::from(up)))
                        .flex()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .w(px(18.))
                        .hover(|s| s.bg(rgb(theme::HOVER)))
                        .child(icon(name, 10., theme::MUTED))
                        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                        .on_click(
                            cx.listener(move |form, _, window, cx| form.step(id, up, window, cx)),
                        )
                };
                sized(frame(on, wrong.is_some()))
                    .id((id, 2usize))
                    .named_as(gpui::Role::SpinButton, input.name.clone())
                    .pl_1p5()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .children(input.prompt.clone().filter(|_| enabled))
                            .when(!enabled, |d| d.child(input.written())),
                    )
                    .when(enabled, |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_col()
                                .h(px(24.))
                                .child(arrow(true, cx))
                                .child(arrow(false, cx)),
                        )
                    })
                    .into_any_element()
            }
            What::Pick { options, chosen } => {
                let open = self.open.filter(|(open, _)| *open == id && enabled);
                let label = chosen.and_then(|i| options.get(i)).cloned();
                self.keyed(sized(frame(on, false)), input, cx)
                    .relative()
                    .px_1p5()
                    .gap_1()
                    .child(div().flex_1().min_w_0().truncate().children(label))
                    .child(icon("chevron-down", 12., theme::MUTED))
                    .when(enabled, |d| {
                        d.cursor_pointer()
                            .on_click(cx.listener(move |form, _, window, cx| {
                                let was = form.open.is_some_and(|o| o.0 == id);
                                form.focus_input(id, window, cx);
                                match was {
                                    true => form.open = None,
                                    false => form.unfold(id, cx),
                                }
                                cx.notify();
                            }))
                    })
                    .children(open.map(|(_, at)| self.drop_down(input, at, cx)))
                    .into_any_element()
            }
            What::Choice { options, chosen } => {
                let parts = options.iter().enumerate().map(|(i, name)| {
                    let is = *chosen == Some(i);
                    crate::controls::choice((id, i), name.clone(), is)
                        .px_2()
                        .py_0p5()
                        .when(enabled, |d| {
                            d.on_click(cx.listener(move |form, _, window, cx| {
                                form.choose(id, i, window, cx)
                            }))
                        })
                });
                let parts: Vec<_> = parts.collect();
                self.keyed(sized(div()).flex().flex_wrap().gap_1(), input, cx)
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(if on { theme::FOCUS } else { theme::PANEL }))
                    .children(parts)
                    .into_any_element()
            }
            What::List {
                options,
                chosen,
                height,
                scroll,
            } => {
                let at = *chosen;
                let list = self.entries(input, at, options.len(), scroll, cx);
                self.keyed(sized(frame(on, false)), input, cx)
                    .items_start()
                    .h(px(*height))
                    .child(list.h_full())
                    .into_any_element()
            }
            What::Check(ticked) => {
                let sign = match ticked {
                    Some(true) => Some("check"),
                    Some(false) => None,
                    None => Some("minus"),
                };
                self.keyed(div(), input, cx)
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_2()
                    .min_h(px(22.))
                    .when(enabled, |d| {
                        d.cursor_pointer().on_click(
                            cx.listener(move |form, _, window, cx| form.press(id, window, cx)),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .size(px(16.))
                            .rounded_sm()
                            .border_1()
                            .border_color(rgb(if on || sign.is_some() {
                                theme::FOCUS
                            } else {
                                theme::MUTED
                            }))
                            .bg(rgb(if sign.is_some() {
                                theme::FOCUS
                            } else {
                                theme::SURFACE
                            }))
                            .children(sign.map(|s| icon(s, 12., theme::ON_FOCUS))),
                    )
                    .child(input.name.clone())
                    .into_any_element()
            }
            What::Color { from, picker } => {
                let shown = from.now.rgb(&from.theme);
                let name = match from.now {
                    Paint::Clear => from.clear.clone().unwrap_or_default(),
                    paint => paint.name().into(),
                };
                let below = picker.as_ref().map(|(view, _)| {
                    let view = view.clone();
                    let panel = div()
                        .occlude()
                        .rounded_md()
                        .border_1()
                        .border_color(rgb(theme::BORDER))
                        .bg(rgb(theme::PANEL))
                        .shadow_lg()
                        .child(view)
                        .on_mouse_down_out(cx.listener(move |_, _, window, cx| {
                            // After the click, which may be on the field.
                            let own = cx.entity();
                            window.defer(cx, move |_, cx| {
                                own.update(cx, |form, cx| {
                                    form.fold_colors();
                                    cx.notify();
                                })
                            });
                        }));
                    deferred(
                        anchored()
                            .snap_to_window_with_margin(px(8.))
                            .offset(point(px(-7.), px(14.)))
                            .child(panel),
                    )
                    .with_priority(2)
                });
                self.keyed(sized(frame(on || picker.is_some(), false)), input, cx)
                    .relative()
                    .px_1p5()
                    .gap_2()
                    .child(
                        div()
                            .size(px(16.))
                            .flex_none()
                            .rounded_sm()
                            .border_1()
                            .border_color(rgb(theme::BORDER))
                            .when_some(shown, |d, c| d.bg(gpui::rgb(c))),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(name))
                    .child(icon("chevron-down", 12., theme::MUTED))
                    .when(enabled, |d| {
                        d.cursor_pointer().on_click(
                            cx.listener(move |form, _, window, cx| form.press(id, window, cx)),
                        )
                    })
                    .children(below)
                    .into_any_element()
            }
            What::Button(_) => self
                .keyed(push_button(input.name.clone(), false, on), input, cx)
                .when(enabled, |d| {
                    d.cursor_pointer()
                        .hover(|s| s.bg(rgb(theme::HOVER)))
                        .on_click(
                            cx.listener(move |form, _, window, cx| form.press(id, window, cx)),
                        )
                })
                .into_any_element(),
        };
        match enabled {
            true => body,
            false => {
                // It keeps the width of what is in it.
                let d = div().flex().min_w_0().opacity(0.45).child(body);
                match input.width {
                    None if !matches!(input.what, What::Check(_) | What::Button(_)) => d.flex_1(),
                    _ => d,
                }
                .into_any_element()
            }
        }
    }

    /// Lets something that is no text box take the keyboard.
    fn keyed(&self, d: Div, input: &Input, cx: &mut Context<Self>) -> Stateful<Div> {
        let id = input.id;
        let role = match input.what {
            What::Check(_) => gpui::Role::CheckBox,
            What::Button(_) => gpui::Role::Button,
            What::List { .. } => gpui::Role::ListBox,
            What::Choice { .. } => gpui::Role::RadioGroup,
            _ => gpui::Role::ComboBox,
        };
        let d = d.id(id).named_as(role, input.name.clone());
        let Some(focus) = input.focus.clone().filter(|_| self.is_enabled(input)) else {
            return d;
        };
        d.track_focus(&focus)
            .on_key_down(cx.listener(move |form, e, window, cx| {
                if form.input_key(id, e, window, cx) {
                    cx.stop_propagation();
                }
            }))
    }

    fn entries(
        &self,
        input: &Input,
        at: Option<usize>,
        count: usize,
        scroll: &UniformListScrollHandle,
        cx: &mut Context<Self>,
    ) -> gpui::UniformList {
        let id = input.id;
        let own = cx.entity().downgrade();
        uniform_list(
            (id, count),
            count,
            move |range: Range<usize>, _: &mut Window, cx: &mut App| {
                let Some(form) = own.upgrade() else {
                    return Vec::new();
                };
                let names: Vec<_> = {
                    let options = form.read(cx).input(id).map_or(&[][..], Input::options);
                    range
                        .filter_map(|i| Some((i, options.get(i)?.clone())))
                        .collect()
                };
                names
                    .into_iter()
                    .map(|(i, name)| {
                        let form = form.clone();
                        div()
                            .id(i)
                            .flex()
                            .items_center()
                            .w_full()
                            .h(px(ENTRY))
                            .px_2()
                            .cursor_pointer()
                            .map(|d| match at == Some(i) {
                                true => d.bg(rgb(theme::SELECTED)),
                                false => d.hover(|s| s.bg(rgb(theme::HOVER))),
                            })
                            .named_as(gpui::Role::ListBoxOption, name.clone())
                            .child(div().truncate().child(name))
                            .on_click(move |_, window, cx| {
                                cx.stop_propagation();
                                form.update(cx, |form, cx| form.choose(id, i, window, cx))
                            })
                    })
                    .collect()
            },
        )
        .w_full()
        .track_scroll(scroll)
    }

    fn drop_down(&self, input: &Input, at: usize, cx: &mut Context<Self>) -> AnyElement {
        let id = input.id;
        let count = input.options().len();
        let height = (count as f32 * ENTRY).min(ENTRY * 11.5);
        let width = input.width.unwrap_or(self.width - NAMES - 48.).max(140.);
        let list = self.entries(input, Some(at), count, &self.list, cx);
        let shown = div()
            .occlude()
            .w(px(width))
            .h(px(height + 10.))
            .p_1()
            .rounded_md()
            .border_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::SURFACE))
            .shadow_lg()
            .child(list.h(px(height)))
            .on_mouse_down_out(cx.listener(move |form, _, window, cx| {
                // After the click on the field itself, which folds it too.
                let own = cx.entity();
                window.defer(cx, move |_, cx| {
                    own.update(cx, |form, cx| {
                        form.open = form.open.filter(|o| o.0 != id);
                        cx.notify();
                    })
                });
                cx.notify();
                let _ = form;
            }));
        deferred(
            anchored()
                .snap_to_window_with_margin(px(8.))
                .offset(point(px(-7.), px(14.)))
                .child(shown),
        )
        .with_priority(2)
        .into_any_element()
    }

    fn draw_row(&self, row: &Row, window: &mut Window, cx: &mut Context<Self>) -> Div {
        if row.heading {
            return div()
                .pt_2()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(row.label.clone());
        }
        let mut wrong = None;
        let inputs: Vec<_> = row
            .inputs
            .iter()
            .map(|input| {
                if let What::Number { wrong: Some(w), .. } = &input.what
                    && self.is_enabled(input)
                {
                    wrong = Some(w.clone());
                }
                self.draw_input(input, window, cx)
            })
            .collect();
        let line = div()
            .flex()
            .items_center()
            .gap_2()
            .when(!row.wide, |d| {
                d.child(
                    div()
                        .flex_none()
                        .w(px(NAMES))
                        .text_color(rgb(theme::TEXT))
                        .child(row.label.clone()),
                )
            })
            .children(inputs);
        div()
            .flex()
            .flex_col()
            .gap_0p5()
            .child(line)
            .children(wrong.map(|w| {
                div()
                    .when(!row.wide, |d| d.pl(px(NAMES + 8.)))
                    .text_size(px(12.))
                    .text_color(rgb(theme::BAD))
                    .child(w)
            }))
    }

    fn draw_tabs(&self, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let here = self.tabs_focus.is_focused(window);
        div()
            .id("dialog-tabs")
            .track_focus(&self.tabs_focus)
            .on_key_down(cx.listener(|form, e: &KeyDownEvent, window, cx| {
                match e.keystroke.key.as_str() {
                    "left" | "up" => form.turn(true, window, cx),
                    "right" | "down" => form.turn(false, window, cx),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .flex()
            .flex_none()
            .gap_1()
            .px_3()
            .border_b_1()
            .border_color(rgb(theme::BORDER))
            .children(self.pages.iter().enumerate().map(|(i, page)| {
                let is = i == self.page;
                div()
                    .id(("page", i))
                    .named_as(gpui::Role::Tab, page.name.clone())
                    .px_2()
                    .py_1()
                    .cursor_pointer()
                    .border_b_2()
                    .border_color(rgb(match (is, here) {
                        (true, _) => theme::FOCUS,
                        _ => theme::PANEL,
                    }))
                    .when(is && here, |d| d.bg(rgb(theme::SELECTED)))
                    .when(!is, |d| {
                        d.text_color(rgb(theme::MUTED))
                            .hover(|s| s.text_color(rgb(theme::TEXT)))
                    })
                    .child(page.name.clone())
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(cx.listener(move |form, _, window, cx| form.turn_to(i, window, cx)))
            }))
    }

    fn draw_buttons(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let extra = self.buttons.len();
        let button = |i: usize, name: SharedString, main: bool| {
            let focus = &self.button_focus[i];
            let named = name.clone();
            push_button(name, main, focus.is_focused(window))
                .id(("dialog-button", i))
                .named(named)
                .track_focus(focus)
                .cursor_pointer()
                .hover(move |s| match main {
                    true => s.opacity(0.9),
                    false => s.bg(rgb(theme::HOVER)),
                })
                .on_key_down(cx.listener(move |form, e: &KeyDownEvent, window, cx| {
                    if matches!(e.keystroke.key.as_str(), "space") {
                        cx.stop_propagation();
                        form.push(i, window, cx);
                    }
                }))
                .on_click(cx.listener(move |form, _, window, cx| form.push(i, window, cx)))
        };
        let extras: Vec<_> = self
            .buttons
            .iter()
            .enumerate()
            .map(|(i, (name, _))| button(i, name.clone(), false))
            .collect();
        let no = if self.confirm.is_some() {
            "Cancel"
        } else {
            "Close"
        };
        div()
            .flex()
            .flex_none()
            .gap_2()
            .px_3()
            .pb_3()
            .pt_2()
            .children(extras)
            .child(div().flex_1())
            .children(
                self.confirm
                    .clone()
                    .map(|word| button(extra + 1, word, true)),
            )
            .child(button(extra, no.into(), false))
    }

    fn push(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let extra = self.buttons.len();
        if i < extra {
            let press = self.buttons[i].1.clone();
            press(self, window, cx);
        } else if i == extra {
            self.dismiss(window, cx);
        } else {
            self.accept(window, cx);
        }
    }

    /// Enter: what the keyboard is on, or OK.
    /// The page that is seen, for a pane.
    fn draw_docked(
        &self,
        rows: Vec<Div>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tabs = (self.pages.len() > 1).then(|| self.draw_tabs(window, cx));
        div()
            .id("docked-form")
            .key_context("Dialog")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .text_color(rgb(theme::TEXT))
            .text_size(px(13.))
            .on_action(cx.listener(|form, _: &Confirm, window, cx| form.enter(window, cx)))
            .on_action(cx.listener(|form, _: &Close, _, cx| {
                // Without a list to close, the pane has the key.
                if form.open.take().is_none() {
                    cx.propagate();
                }
                cx.notify();
            }))
            .on_action(cx.listener(|form, _: &NextField, window, cx| form.go(false, window, cx)))
            .on_action(cx.listener(|form, _: &FieldBefore, window, cx| form.go(true, window, cx)))
            .on_action(cx.listener(|form, _: &NextPage, window, cx| form.turn(false, window, cx)))
            .on_action(cx.listener(|form, _: &PageBefore, window, cx| form.turn(true, window, cx)))
            .children(tabs)
            .child(
                div()
                    .id(("docked-page", self.page))
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .children(rows),
            )
            .into_any_element()
    }

    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((id, at)) = self.open {
            return self.choose(id, at, window, cx);
        }
        if let Some(i) = self.button_focus.iter().position(|f| f.is_focused(window)) {
            return self.push(i, window, cx);
        }
        let button = self
            .usable(self.page)
            .find(|i| {
                matches!(i.what, What::Button(_))
                    && i.focus.as_ref().is_some_and(|f| f.is_focused(window))
            })
            .map(|i| i.id);
        match button {
            Some(id) => self.press(id, window, cx),
            None => match self.enter.clone() {
                Some(enter) => enter(window, cx),
                None => self.accept(window, cx),
            },
        }
    }
}

fn push_button(name: SharedString, main: bool, on: bool) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .min_w(px(76.))
        .min_h(px(26.))
        .px_3()
        .rounded_md()
        .border_1()
        .map(|d| match main {
            true => d
                .bg(rgb(theme::FOCUS))
                .text_color(rgb(theme::ON_FOCUS))
                .border_color(rgb(if on { theme::TEXT } else { theme::FOCUS })),
            false => d.bg(rgb(theme::SURFACE)).border_color(rgb(if on {
                theme::FOCUS
            } else {
                theme::BORDER
            })),
        })
        .child(name)
}

impl Render for Form {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.keep_focus(window, cx);
        // Windows gives a window that was never shown a size far below zero.
        let room = window.viewport_size().map(|side| side.max(px(0.)));
        let width = px(self.width).min(room.width - px(24.)).max(px(0.));
        // It never leaves the window: its title can always be reached.
        let left = (room.width - width) / 2.;
        let top = px(96.).min(room.height / 8.);
        self.moved.x = self.moved.x.clamp(-left, left.max(px(0.)));
        self.moved.y = self
            .moved
            .y
            .clamp(-top, (room.height - top - px(60.)).max(px(0.)));
        let rows: Vec<_> = self
            .pages
            .get(self.page)
            .into_iter()
            .flat_map(|p| &p.rows)
            .filter(|r| r.shown.as_ref().is_none_or(|test| test(self)))
            .map(|r| self.draw_row(r, window, cx))
            .collect();
        if self.docked {
            return self.draw_docked(rows, window, cx);
        }
        let title = div()
            .id("dialog-title")
            .flex()
            .flex_none()
            .items_center()
            .px_3()
            .py_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(15.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(self.title.clone()),
            )
            .child(
                icon_button("dialog-close", "x")
                    .on_click(cx.listener(|form, _, window, cx| form.dismiss(window, cx))),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|form, e: &MouseDownEvent, window, _| {
                    window.prevent_default();
                    form.grabbed = Some((e.position, form.moved));
                }),
            );
        let tabs = (self.pages.len() > 1).then(|| self.draw_tabs(window, cx));
        let error = self.error.clone().map(|e| {
            div()
                .flex_none()
                .px_3()
                .pt_1()
                .text_color(rgb(theme::BAD))
                .child(e)
        });
        let buttons = self.draw_buttons(window, cx);
        div()
            .id("dialog")
            .key_context("Dialog")
            .track_focus(&self.focus)
            .occlude()
            .absolute()
            .left(left + self.moved.x)
            .top(top + self.moved.y)
            .w(width)
            .max_h(room.height - (top + self.moved.y).max(px(8.)) - px(8.))
            .flex()
            .flex_col()
            .rounded_lg()
            .border_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::PANEL))
            .text_color(rgb(theme::TEXT))
            .text_size(px(13.))
            .shadow_xl()
            .on_action(cx.listener(|form, _: &Confirm, window, cx| form.enter(window, cx)))
            .on_action(cx.listener(|form, _: &Close, window, cx| {
                if form.open.take().is_none() {
                    form.dismiss(window, cx);
                }
                cx.notify();
            }))
            .on_action(cx.listener(|form, _: &NextField, window, cx| form.go(false, window, cx)))
            .on_action(cx.listener(|form, _: &FieldBefore, window, cx| form.go(true, window, cx)))
            .on_action(cx.listener(|form, _: &NextPage, window, cx| form.turn(false, window, cx)))
            .on_action(cx.listener(|form, _: &PageBefore, window, cx| form.turn(true, window, cx)))
            .child(title)
            .children(tabs)
            .child(
                div()
                    .id(("dialog-page", self.page))
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .children(rows),
            )
            .children(error)
            .child(buttons)
            .into_any_element()
    }
}

/// A card of a page, over the whole window: the page may be narrower than it.
pub fn over_window(card: impl IntoElement, window: &Window) -> AnyElement {
    let room = window.viewport_size();
    let cover = div()
        .w(room.width)
        .h(room.height)
        .flex()
        .items_center()
        .justify_center()
        .occlude()
        .child(card);
    let place = gpui::anchored().position(point(px(0.), px(0.)));
    deferred(place.child(cover))
        .with_priority(1)
        .into_any_element()
}

/// The dialogs of a window, over everything else in it.
pub struct Layer {
    forms: Vec<Entity<Form>>,
}

#[derive(Default)]
struct Layers(HashMap<WindowId, Entity<Layer>>);

impl Global for Layers {}

/// The layer of a window, to be drawn last by its root.
pub fn layer(window: &Window, cx: &mut App) -> Entity<Layer> {
    let handle: AnyWindowHandle = window.window_handle();
    let id = handle.window_id();
    if let Some(layer) = cx.default_global::<Layers>().0.get(&id) {
        return layer.clone();
    }
    let layer = cx.new(|_| Layer { forms: Vec::new() });
    // Those of closed windows go with the next new one.
    let open: Vec<_> = cx.windows().iter().map(|w| w.window_id()).collect();
    let layers = &mut cx.default_global::<Layers>().0;
    layers.retain(|w, _| open.contains(w));
    layers.insert(id, layer.clone());
    layer
}

impl Layer {
    /// Something is asked that must be answered first.
    pub fn blocks(&self, cx: &App) -> bool {
        self.forms.iter().any(|f| !f.read(cx).beside)
    }

    pub fn is_empty(&self) -> bool {
        self.forms.is_empty()
    }

    /// Keys that would change the page behind an open dialog. Call it before
    /// key bindings are looked at; `true` takes the key away.
    pub fn takes_key(&self, key: &Keystroke, cx: &App) -> bool {
        if !self.blocks(cx) {
            return false;
        }
        let m = key.modifiers;
        let name = key.key.as_str();
        if m.alt {
            return !matches!(name, "f4" | "up" | "down") && !m.control;
        }
        let function = name.len() > 1 && name.starts_with('f') && name[1..].parse::<u8>().is_ok();
        if function {
            return name != "f4";
        }
        m.control
            && !matches!(
                name,
                "a" | "c"
                    | "v"
                    | "x"
                    | "z"
                    | "left"
                    | "right"
                    | "home"
                    | "end"
                    | "backspace"
                    | "delete"
                    | "tab"
                    | "pageup"
                    | "pagedown"
                    | "enter"
            )
    }
}

impl Render for Layer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let blocks = self.blocks(cx);
        let grabbed = self.forms.iter().any(|f| f.read(cx).grabbed.is_some());
        let last = self.forms.len().saturating_sub(1);
        let forms = self.forms.iter().enumerate().map(|(i, form)| {
            // What is asked last is answered first.
            let cover = blocks && i == last;
            div()
                .absolute()
                .size_full()
                .when(cover, |d| {
                    d.block_mouse_except_scroll()
                        .on_any_mouse_down(|_, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                        })
                })
                .child(form.clone())
        });
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .children(forms.collect::<Vec<_>>())
            .when(grabbed, |d| {
                d.on_mouse_move(cx.listener(|layer, e: &MouseMoveEvent, _, cx| {
                    for form in &layer.forms {
                        form.update(cx, |form, cx| {
                            if let Some((from, moved)) = form.grabbed {
                                form.moved = moved + (e.position - from);
                                if e.pressed_button.is_none() {
                                    form.grabbed = None;
                                }
                                cx.notify();
                            }
                        });
                    }
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|layer, _: &MouseUpEvent, _, cx| {
                        for form in &layer.forms {
                            form.update(cx, |form, _| form.grabbed = None);
                        }
                        cx.notify();
                    }),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(input: &Input) -> Option<f64> {
        match input.what {
            What::Number { value, .. } => value,
            _ => None,
        }
    }

    fn wrong(input: &Input) -> String {
        match &input.what {
            What::Number { wrong: Some(w), .. } => w.to_string(),
            _ => String::new(),
        }
    }

    #[test]
    fn a_length_is_points_inside_and_the_users_unit_outside() {
        let mut gap = Input::length("gap", 36.0).range(0.0, 720.0);
        assert_eq!(gap.written(), "1.27 cm");
        assert!(gap.typed("1 in"));
        assert_eq!(number(&gap), Some(72.0));
        assert_eq!(gap.written(), "2.54 cm");
        assert!(!gap.typed("30 cm"));
        assert_eq!(wrong(&gap), "This goes from 0 cm to 25.4 cm.");
        assert_eq!(number(&gap), Some(72.0), "the last right one stays");
        assert!(!gap.typed("wide"));
        assert_eq!(wrong(&gap), "This is no number. Write it as 2.5 cm.");
        assert!(gap.typed("25.4"), "the limit itself is allowed");
        assert_eq!(number(&gap), Some(720.0));
    }

    #[test]
    fn an_empty_box_is_an_answer_only_with_a_hint() {
        let mut plain = Input::number("n", 1.0);
        plain.typed("");
        assert_eq!(wrong(&plain), "Give a number.");
        let mut auto = Input::number("n", 1.0).hint("Automatic");
        assert!(auto.typed(" "));
        assert_eq!((number(&auto), wrong(&auto)), (None, String::new()));
    }

    #[test]
    fn arrows_go_to_whole_steps_and_stop_at_the_limits() {
        let mut n = Input::length("n", 72.0).range(0.0, 74.0);
        let cm = 72.0 / 2.54;
        assert!((n.stepped(true).unwrap() - 2.6 * cm).abs() < 1e-6);
        assert!((n.stepped(false).unwrap() - 2.5 * cm).abs() < 1e-6);
        n.typed("2.6 cm");
        assert_eq!(n.stepped(true), Some(74.0));
        let spin = Input::number("a", 0.0).unit(Unit::Degree);
        assert_eq!(spin.stepped(true), Some(15.0));
    }

    #[test]
    fn letters_find_an_entry() {
        let options = names(["Arial", "Calibri", "Cambria", "Candara", "नोटो", "नेपाली"]);
        assert_eq!(find(&options, "c", None), Some(1));
        assert_eq!(find(&options, "c", Some(1)), Some(2));
        assert_eq!(find(&options, "cc", Some(2)), Some(3));
        assert_eq!(find(&options, "ccc", Some(3)), Some(1));
        assert_eq!(find(&options, "can", Some(1)), Some(3));
        assert_eq!(find(&options, "ने", Some(0)), Some(5));
        assert_eq!(find(&options, "x", Some(0)), None);
    }
}
