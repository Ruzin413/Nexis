//! Small dialogs over the sheet: rows of boxes, lists to choose from and
//! check marks. What a dialog asks and does is in the module of its feature.

use gpui::{
    AnyElement, Context, Div, Entity, FocusHandle, Focusable, IntoElement, SharedString, Stateful,
    Subscription, Window, anchored, deferred, div, prelude::*, px, rgb,
};

use crate::field::{Field, FieldEvent};
use crate::view::{SheetView, theme};

pub(crate) enum Control {
    Text(Entity<Field>),
    Choice {
        options: Vec<SharedString>,
        chosen: usize,
    },
    Check(bool),
}

/// What a form does. The controls are in the order the form was made with.
pub(crate) trait Dialog: 'static {
    fn title(&self) -> SharedString;

    /// The rows that show, given what the controls say now.
    fn rows(&self, controls: &[Control]) -> Vec<Row>;

    /// The button that carries it out.
    fn confirm(&self) -> &'static str {
        "OK"
    }

    /// Buttons at the left: a name, and what [`Dialog::press`] gets.
    fn extras(&self) -> Vec<(&'static str, usize)> {
        Vec::new()
    }

    /// A list or check mark changed.
    fn changed(&mut self, _view: &SheetView, _controls: &mut Vec<Control>, _which: usize) {}

    /// Something in the form changed: shows on the sheet what it would do.
    fn preview(
        &mut self,
        _view: &mut SheetView,
        _controls: &mut Vec<Control>,
        _cx: &mut Context<SheetView>,
    ) {
    }

    /// Whether it opens at the right, for what is to stay in sight.
    fn beside(&self) -> bool {
        false
    }

    /// An extra button was pressed. `true` closes the form.
    fn press(
        &mut self,
        _view: &mut SheetView,
        _controls: &mut Vec<Control>,
        _which: usize,
        _cx: &mut Context<SheetView>,
    ) -> bool {
        false
    }

    /// The boxes that take cells: what is selected while the dialog is open
    /// goes into the one the caret was in last.
    fn ranges(&self) -> &'static [usize] {
        &[]
    }

    /// Does it, or says what is wrong.
    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String>;
}

pub(crate) struct Row {
    pub label: SharedString,
    pub controls: Vec<usize>,
    /// Pressing the row's cross sends this to [`Dialog::press`].
    pub remove: Option<usize>,
    /// Buttons after the controls: a name, and what [`Dialog::press`] gets.
    pub buttons: Vec<(&'static str, usize)>,
}

impl Row {
    pub fn new(label: impl Into<SharedString>, controls: impl Into<Vec<usize>>) -> Row {
        Row {
            label: label.into(),
            controls: controls.into(),
            remove: None,
            buttons: Vec::new(),
        }
    }
}

pub(crate) struct Form {
    dialog: Box<dyn Dialog>,
    pub controls: Vec<Control>,
    /// The list that is open.
    open: Option<usize>,
    error: Option<String>,
    /// The box the caret was in last.
    current: Option<usize>,
    _watch: Vec<Subscription>,
}

/// The place of the chosen option.
pub(crate) fn chosen(controls: &[Control], i: usize) -> usize {
    match controls.get(i) {
        Some(Control::Choice { chosen, .. }) => *chosen,
        Some(Control::Check(on)) => usize::from(*on),
        _ => 0,
    }
}

pub(crate) fn checked(controls: &[Control], i: usize) -> bool {
    chosen(controls, i) != 0
}

pub(crate) fn text(controls: &[Control], i: usize, cx: &gpui::App) -> String {
    match controls.get(i) {
        Some(Control::Text(f)) => f.read(cx).text().to_owned(),
        _ => String::new(),
    }
}

pub(crate) fn choice(options: &[&str], chosen: usize) -> Control {
    Control::Choice {
        options: options
            .iter()
            .map(|o| SharedString::from(o.to_string()))
            .collect(),
        chosen,
    }
}

pub(crate) fn button(id: impl Into<gpui::ElementId>, label: &str, main: bool) -> Stateful<Div> {
    let (back, front) = match main {
        true => (theme::EXCEL, theme::SURFACE),
        false => (theme::SURFACE, theme::TEXT),
    };
    div()
        .id(id)
        .px_3()
        .py_1()
        .rounded_sm()
        .border_1()
        .border_color(rgb(if main { theme::EXCEL } else { theme::BORDER }))
        .bg(rgb(back))
        .text_color(rgb(front))
        .cursor_pointer()
        .hover(|s| s.opacity(0.85))
        .child(SharedString::from(label.to_owned()))
}

pub(crate) fn check_box(on: bool) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(15.))
        .rounded_sm()
        .border_1()
        .border_color(rgb(if on { theme::EXCEL } else { 0x8a8a8a }))
        .bg(rgb(if on { theme::EXCEL } else { theme::SURFACE }))
        .text_color(rgb(theme::SURFACE))
        .text_size(px(11.))
        .when(on, |d| d.child("✓"))
}

impl SheetView {
    pub(crate) fn new_field(&self, text: &str, hint: &str, cx: &mut Context<Self>) -> Control {
        let hint = hint.to_owned();
        Control::Text(cx.new(|cx| Field::new(text, hint, cx)))
    }

    /// A box for several lines of text.
    pub(crate) fn new_text(&self, text: &str, hint: &str, cx: &mut Context<Self>) -> Control {
        let hint = hint.to_owned();
        Control::Text(cx.new(|cx| Field::with_lines(text, hint, cx)))
    }

    /// Opens a dialog with the caret in its first box.
    pub(crate) fn open_form(
        &mut self,
        dialog: impl Dialog,
        controls: Vec<Control>,
        cx: &mut Context<Self>,
    ) {
        self.close_panels();
        let mut form = Form {
            dialog: Box::new(dialog),
            controls,
            open: None,
            error: None,
            current: None,
            _watch: Vec::new(),
        };
        let first = form.fields().next();
        self.focus_next = Some(match &first {
            Some(f) => {
                f.update(cx, |f, cx| match f.has_lines() {
                    true => f.move_to_end(cx),
                    false => f.select_all(cx),
                });
                f.focus_handle(cx)
            }
            None => self.focus.clone(),
        });
        form.watch(cx);
        self.form = Some(form);
        self.done(cx);
    }

    pub(crate) fn close_form(&mut self, cx: &mut Context<Self>) {
        self.form = None;
        self.drawings.preview = None;
        self.focus_next = Some(self.focus.clone());
        self.done(cx);
    }

    fn form_event(&mut self, from: &Entity<Field>, e: FieldEvent, cx: &mut Context<Self>) {
        match e {
            FieldEvent::Enter { .. } => self.confirm_form(cx),
            FieldEvent::Escape => self.close_form(cx),
            FieldEvent::Tab { back } => {
                let Some(form) = &self.form else { return };
                let fields: Vec<_> = form.shown_fields();
                let here = fields.iter().position(|f| f == from).unwrap_or(0);
                let step = if back { fields.len() - 1 } else { 1 };
                if let Some(next) = fields.get((here + step) % fields.len().max(1)) {
                    next.update(cx, |f, cx| f.select_all(cx));
                    self.focus_next = Some(next.focus_handle(cx));
                    cx.notify();
                }
            }
            FieldEvent::Changed => self.with_form(cx, |view, form, cx| {
                form.dialog.preview(view, &mut form.controls, cx);
                false
            }),
            FieldEvent::Arrow { .. } => {}
        }
    }

    pub(crate) fn confirm_form(&mut self, cx: &mut Context<Self>) {
        let Some(mut form) = self.form.take() else {
            return;
        };
        match form.dialog.apply(self, &form.controls, cx) {
            Ok(()) => {
                // Unless it opened another one.
                if self.form.is_none() {
                    self.close_form(cx);
                }
            }
            Err(e) => {
                form.error = Some(e);
                self.form = Some(form);
                cx.notify();
            }
        }
    }

    /// Lets the dialog look at the view while it changes its own controls.
    fn with_form(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Self, &mut Form, &mut Context<Self>) -> bool,
    ) {
        let Some(mut form) = self.form.take() else {
            return;
        };
        form.error = None;
        if f(self, &mut form, cx) {
            return self.close_form(cx);
        }
        // Unless it opened another one.
        if self.form.is_none() {
            form.watch(cx);
            self.form = Some(form);
        }
        cx.notify();
    }

    fn set_control(&mut self, i: usize, to: usize, cx: &mut Context<Self>) {
        self.with_form(cx, |view, form, cx| {
            match form.controls.get_mut(i) {
                Some(Control::Choice { chosen, .. }) => *chosen = to,
                Some(Control::Check(on)) => *on = to != 0,
                _ => {}
            }
            form.open = None;
            form.dialog.changed(view, &mut form.controls, i);
            form.dialog.preview(view, &mut form.controls, cx);
            false
        });
    }

    fn press_extra(&mut self, which: usize, cx: &mut Context<Self>) {
        self.with_form(cx, |view, form, cx| {
            form.open = None;
            form.dialog.press(view, &mut form.controls, which, cx)
        });
    }

    pub(crate) fn render_form(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let form = self.form.as_ref()?;
        let rows: Vec<AnyElement> = form
            .dialog
            .rows(&form.controls)
            .into_iter()
            .map(|row| self.form_row(form, row, cx))
            .collect();
        let extras = form.dialog.extras().into_iter().map(|(name, which)| {
            button(("form-extra", which), name, false)
                .on_click(cx.listener(move |v, _, _, cx| v.press_extra(which, cx)))
        });
        let extras: Vec<_> = extras.collect();
        let cancel = button("form-cancel", "Cancel", false)
            .on_click(cx.listener(|v, _, _, cx| v.close_form(cx)));
        let ok = button("form-ok", form.dialog.confirm(), true)
            .on_click(cx.listener(|v, _, _, cx| v.confirm_form(cx)));
        Some(
            div()
                .absolute()
                .top(px(64.))
                .left_0()
                .right_0()
                .flex()
                .map(|d| match form.dialog.beside() {
                    true => d.justify_end().pr_4(),
                    false => d.justify_center(),
                })
                .child(
                    div()
                        .id("sheet-form")
                        .occlude()
                        .w(px(if form.dialog.beside() { 380. } else { 460. }))
                        .p_4()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .rounded_md()
                        .border_1()
                        .border_color(rgb(theme::BORDER))
                        .bg(rgb(theme::SURFACE))
                        .shadow_lg()
                        .child(
                            div()
                                .text_size(px(15.))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(form.dialog.title()),
                        )
                        .children(rows)
                        .children(form.error.clone().map(|e| {
                            div()
                                .text_color(rgb(theme::ERROR))
                                .child(SharedString::from(e))
                        }))
                        .child(
                            div()
                                .flex()
                                .pt_2()
                                .gap_2()
                                .children(extras)
                                .child(div().flex_1())
                                // What only tells something has nothing to cancel.
                                .when(form.dialog.confirm() != "Close", |d| d.child(cancel))
                                .child(ok),
                        ),
                ),
        )
    }

    fn form_row(&self, form: &Form, row: Row, cx: &mut Context<Self>) -> AnyElement {
        let remove = row.remove.map(|which| {
            div()
                .id(("form-remove", which))
                .px_1()
                .text_color(rgb(theme::MUTED))
                .cursor_pointer()
                .hover(|s| s.text_color(rgb(theme::ERROR)))
                .child("✕")
                .on_click(cx.listener(move |v, _, _, cx| v.press_extra(which, cx)))
        });
        let buttons = row.buttons.iter().map(|&(name, which)| {
            let button = div().id(("form-button", which)).px_1().min_w(px(20.));
            if name.is_empty() {
                return button;
            }
            button
                .text_color(rgb(theme::EXCEL))
                .cursor_pointer()
                .hover(|s| s.opacity(0.7))
                .child(name)
                .on_click(cx.listener(move |v, _, _, cx| v.press_extra(which, cx)))
        });
        let buttons: Vec<_> = buttons.collect();
        let controls: Vec<AnyElement> = row
            .controls
            .iter()
            .filter_map(|&i| Some(self.form_control(form, i, form.controls.get(i)?, &row, cx)))
            .collect();
        let check = matches!(
            row.controls.first().and_then(|i| form.controls.get(*i)),
            Some(Control::Check(_))
        );
        div()
            .flex()
            .items_center()
            .gap_2()
            .when(!check && !row.label.is_empty(), |d| {
                let label = div()
                    .text_color(rgb(theme::HEADER_TEXT))
                    .child(row.label.clone());
                d.child(match row.controls.is_empty() {
                    true => label.flex_1().min_w_0(),
                    false => label.w(px(110.)).flex_none(),
                })
            })
            .children(controls)
            .children(buttons)
            .children(remove)
            .into_any_element()
    }

    fn form_control(
        &self,
        form: &Form,
        i: usize,
        control: &Control,
        row: &Row,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match control {
            Control::Text(field) => div()
                .flex_1()
                .min_w_0()
                .child(field.clone())
                .into_any_element(),
            Control::Check(on) => {
                let to = usize::from(!on);
                div()
                    .id(("form-check", i))
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .child(check_box(*on))
                    .child(row.label.clone())
                    .on_click(cx.listener(move |v, _, _, cx| v.set_control(i, to, cx)))
                    .into_any_element()
            }
            Control::Choice { options, chosen } => {
                let shown = options.get(*chosen).cloned().unwrap_or_default();
                let open = form.open == Some(i);
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .id(("form-choice", i))
                            .flex()
                            .items_center()
                            .justify_between()
                            .px_1p5()
                            .py_0p5()
                            .h(px(26.))
                            .border_1()
                            .border_color(rgb(if open { theme::EXCEL } else { theme::BORDER }))
                            .rounded_sm()
                            .cursor_pointer()
                            .child(
                                div()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(shown),
                            )
                            .child(div().text_color(rgb(theme::MUTED)).child("▾"))
                            .on_click(cx.listener(move |v, _, _, cx| {
                                if let Some(f) = &mut v.form {
                                    f.open = (f.open != Some(i)).then_some(i);
                                }
                                cx.notify();
                            })),
                    )
                    .when(open, |d| {
                        d.child(self.form_options(i, options, *chosen, cx))
                    })
                    .into_any_element()
            }
        }
    }

    fn form_options(
        &self,
        i: usize,
        options: &[SharedString],
        chosen: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let list: Vec<_> = options
            .iter()
            .enumerate()
            .map(|(n, o)| {
                div()
                    .id(("form-option", n))
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .when(n == chosen, |d| d.bg(rgb(theme::RIBBON)))
                    .hover(|s| s.bg(rgb(theme::HEADER_ACTIVE)))
                    .child(o.clone())
                    .on_click(cx.listener(move |v, _, _, cx| v.set_control(i, n, cx)))
            })
            .collect();
        let list = crate::menu::popup()
            .min_w(px(180.))
            .max_h(px(260.))
            .overflow_y_scroll()
            .children(list)
            .on_mouse_down_out(cx.listener(|v, _, _, cx| {
                if let Some(f) = &mut v.form {
                    f.open = None;
                }
                cx.notify();
            }));
        deferred(anchored().snap_to_window().child(list)).with_priority(2)
    }

    /// Remembers which box has the caret, and marks the cells in the boxes
    /// that take some.
    pub(crate) fn look_at_form(&mut self, window: &Window, cx: &Context<Self>) {
        self.marks.clear();
        let Some(form) = &mut self.form else { return };
        for &i in form.dialog.ranges() {
            let Some(Control::Text(f)) = form.controls.get(i) else {
                continue;
            };
            if f.focus_handle(cx).is_focused(window) {
                form.current = Some(i);
            }
            let cells = self.book.cells_named(self.sheet, f.read(cx).text());
            let here = cells.filter(|(sheet, _)| *sheet == self.sheet);
            self.marks.extend(here.map(|(_, r)| r));
        }
        let focused = form
            .fields_at()
            .find(|(_, f)| f.focus_handle(cx).is_focused(window))
            .map(|(at, _)| at);
        self.paper.field = focused.or(self.paper.field);
        if focused.is_some_and(|at| !form.dialog.ranges().contains(&at)) {
            form.current = None;
        }
    }

    /// Puts the selected cells into the box of the dialog that takes some.
    pub(crate) fn pick_for_form(&mut self, cx: &mut Context<Self>) {
        let name = self.rect().name();
        let Some(form) = &self.form else { return };
        let Some(i) = form.current else { return };
        if let Some(Control::Text(f)) = form.controls.get(i) {
            f.update(cx, |f, cx| f.set_text(&name, cx));
            self.focus_next = Some(f.focus_handle(cx));
        }
    }

    /// Closes what floats over the sheet, the find bar aside.
    pub(crate) fn close_panels(&mut self) {
        self.gallery = None;
        self.drawings.preview = None;
        self.menu = None;
        self.form = None;
        self.filter_menu = None;
        self.list = None;
        self.name_box = None;
    }

    /// Moves the focus where the last command asked for.
    pub(crate) fn move_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(to) = self.focus_next.take() {
            window.focus(&to, cx);
        }
    }
}

impl Form {
    fn fields(&self) -> impl Iterator<Item = Entity<Field>> {
        self.controls.iter().filter_map(|c| match c {
            Control::Text(f) => Some(f.clone()),
            _ => None,
        })
    }

    fn fields_at(&self) -> impl Iterator<Item = (usize, &Entity<Field>)> {
        let all = self.controls.iter().enumerate();
        all.filter_map(|(i, c)| match c {
            Control::Text(f) => Some((i, f)),
            _ => None,
        })
    }

    /// The boxes in the rows that show.
    fn shown_fields(&self) -> Vec<Entity<Field>> {
        self.dialog
            .rows(&self.controls)
            .iter()
            .flat_map(|r| r.controls.clone())
            .filter_map(|i| match self.controls.get(i) {
                Some(Control::Text(f)) => Some(f.clone()),
                _ => None,
            })
            .collect()
    }

    fn watch(&mut self, cx: &mut Context<SheetView>) {
        self._watch = self
            .fields()
            .map(|f| cx.subscribe(&f, |v: &mut SheetView, f, e, cx| v.form_event(&f, *e, cx)))
            .collect();
    }
}

/// Where the focus goes when a panel closes.
pub(crate) type NextFocus = Option<FocusHandle>;
